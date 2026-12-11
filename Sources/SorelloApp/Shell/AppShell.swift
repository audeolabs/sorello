import AppKit
import DictationCore
import Persistence
import SorelloUI
import SpeechEngine
import VoiceIsolation

/// The menu-bar app (ARCHITECTURE.md, section 8, "Windows"): a status item with its menu, the main window and setup,
/// one running instance, and a Dock icon only while one of its windows is open. It builds the composition at launch,
/// starts the model's preparation, takes permission changes made in System Settings without a relaunch, opens the main
/// window at Transcribe with an audio or video file opened with Sorello from the Finder or dropped on its Dock icon, and lets go of the microphone and any stream before it quits, whether by Quit, `osascript … quit` or
/// SIGTERM.
@MainActor
final class AppShell: NSObject, NSApplicationDelegate {
    private let showsSetup: Bool
    private var app: AppComposition?
    private var models: WindowModels?
    private var statusItem: StatusItemController?
    private let windows = WindowPresenter(dock: SystemDock())
    private var overlay: PillOverlayController?
    private var terminationSignal: (any DispatchSourceSignal)?
    /// The shutdown, once something asked the app to quit.
    private var shutdown: Task<Void, Never>?
    /// The shutdown has finished: the next request to terminate goes ahead at once.
    private var shutDown = false
    /// AppKit is waiting for `reply(toApplicationShouldTerminate:)`.
    private var replyPending = false
    private var decidingQuit = false
    /// Files opened with Sorello before it had finished launching, as when opening one is what launched it.
    private var filesToOpen = OpenedFiles()
    /// Whether the status menu is open, so secure-input polling runs while status UI is visible and stops when idle.
    private var menuOpen = false

    private init(showsSetup: Bool) {
        self.showsSetup = showsSetup
    }

    /// Runs the app until it quits.
    static func run(showsSetup: Bool) -> Never {
        let application = NSApplication.shared
        let shell = AppShell(showsSetup: showsSetup)
        application.delegate = shell
        // A copy run outside its bundle has no LSUIElement; the app starts as a menu-bar app either way, and is in the
        // Dock only while one of its windows is open.
        application.setActivationPolicy(.accessory)
        // No window of Sorello's has tabs, so the Window menu offers none.
        NSWindow.allowsAutomaticWindowTabbing = false
        application.run()
        exit(0)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let info = AppInfo.main()
        guard let identifier = info.bundleIdentifier, let paths = try? AppPaths(bundleIdentifier: identifier) else {
            Console.error("Sorello runs from its app bundle: build it with `make app`, then open the app.")
            exit(64)
        }
        // One running instance: a second launch brings the first one's window forward and leaves.
        let others = NSRunningApplication.runningApplications(withBundleIdentifier: identifier)
            .filter { $0.processIdentifier != ProcessInfo.processInfo.processIdentifier }
        if let running = others.first {
            running.activate()
            exit(0)
        }

        Resources.registerFonts()
        let menus = MainMenu.make(appName: info.name, target: self)
        NSApp.mainMenu = menus.bar
        NSApp.windowsMenu = menus.window
        let platform = AppPlatform.system()
        let levels = LevelFeed()
        let clock = platform.clock
        let overlay = PillOverlayController(levels: levels, clock: { clock.now })
        self.overlay = overlay
        // The engine and the download are made together, from the same pinned model, so they mean the same build.
        let model = info.pin.map {
            PinnedModel(pin: $0, storeDirectory: paths.modelsDirectory, carriedDirectory: info.modelDirectory)
        }
        let app = AppComposition(
            info: info, storage: AppStorage(paths: paths, defaults: .standard), platform: platform,
            speech: { store in
                SpeechEngine.forApp(info, model: model, store: paths.modelsDirectory, compute: .forThisMac(),
                                    dictionary: { store.snapshot(for: $0) })
            },
            download: model.map { PinnedDownload(model: $0, version: info.version) },
            // Only a build with an update feed has an updater; it starts with the app.
            updater: Updates.updater(for: info) { SparkleUpdater(info: $0) },
            modelFitsThisMac: model.map { $0.build != nil } ?? true, pill: overlay, levels: levels,
            screenNotes: .system(), meeting: .system(), voiceIsolation: Self.voiceIsolation(info: info, paths: paths))
        self.app = app
        let models = WindowModels(app: app, pauseClosedWindows: true)
        self.models = models
        app.navigation = Navigation(
            openMain: { [weak self] section in self?.showMain(at: section) },
            openSetup: { [weak self] in self?.showSetup() },
            closeSetup: { [weak self] in self?.windows.closeSetup() },
            chooseAudioFile: { [weak self] chosen in self?.panels.chooseFile(chosen) },
            saveText: { [weak self] text, name, done in self?.panels.save(text, name: name, completed: done) },
            bringBack: { [weak self] window in self?.windows.bringBack(window) },
            showNotice: { [weak self] title, files in self?.windows.showNotice(title: title, files: files) },
            alert: { title, message in
                let alert = NSAlert()
                alert.messageText = title
                alert.informativeText = message
                NSApp.activate()
                alert.runModal()
            },
            quit: { [weak self] in self?.quit(nil) })
        windows.onOpen = { [weak self, weak models] window in
            models?.windowOpened(window)
            self?.updateSecureInputPolling()
        }
        windows.onClose = { [weak self, weak models] window in
            models?.windowClosed(window)
            self?.updateSecureInputPolling()
        }
        statusItem = StatusItemController(
            model: models.menu, appName: info.name,
            onWillUpdate: { [weak models] in models?.refreshMenu() },
            onOpenChanged: { [weak self, weak models] open in
                self?.menuOpen = open
                if open { models?.menuOpened() } else { models?.menuClosed() }
                self?.updateSecureInputPolling()
            })
        app.start()
        watchActivation(app)
        watchFrontApps()
        catchTermination()
        if showsSetup && models.setupIsNeeded { showSetup() }
        if let draft = app.meeting?.state.meeting {
            offerRecovery(began: draft.began, count: draft.lines.count)
        }
        // A file whose opening launched the app, after the launch the app always has, setup included.
        if let file = filesToOpen.launched() { models.transcribe.open(file: file) }
    }

    /// An audio or video file opened with Sorello from the Finder, dropped on its Dock icon, or given to `open`: the
    /// first one goes to the main window's Transcribe screen, which takes one file at a time. One that arrives before the launch has
    /// finished waits for it.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard let file = filesToOpen.opened(urls) else { return }
        models?.transcribe.open(file: file)
    }

    /// Clicking the Dock icon, or opening the app again from Finder, Spotlight or `open`, brings the open windows
    /// forward, minimised ones too, and opens the main window only when none is open. The presenter does all of it,
    /// so AppKit is told to do nothing more.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        guard let models, let app else { return false }
        windows.reopen(main: models.main, title: app.info.name)
        return false
    }

    /// A quit the system asks for (an Apple event: `osascript … quit`, logging out) waits for the shutdown. AppKit
    /// waits in a loop of its own that still runs the main queue, so the shutdown can finish inside it.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if shutDown || app == nil { return .terminateNow }
        replyPending = true
        quit(nil)
        return .terminateLater
    }

    /// Both the menu and AppKit must be able to cancel before we tear down bindings, shortcuts or the engine.
    @objc func quit(_ sender: Any?) {
        guard !decidingQuit else { return }
        decidingQuit = true
        Task {
            if let meeting = models?.meeting, !(await meeting.prepareToQuit(
                choose: quitChoice, save: panels.saveModal,
                finishing: { self.showMain(at: .meeting) },
                timedOut: { [weak self] in
                    self?.app?.navigation.alert(String(localized: "The meeting is still finishing"),
                                                String(localized: "Try quitting again when the last words appear."))
                })) {
                decidingQuit = false
                if replyPending {
                    replyPending = false
                    NSApp.reply(toApplicationShouldTerminate: false)
                }
                return
            }
            await shutDownOnce().value
            finishedShuttingDown()
        }
    }

    private func quitChoice() async -> MeetingBinding.QuitChoice {
        let alert = NSAlert()
        alert.messageText = String(localized: "Save your meeting transcript before quitting?")
        alert.informativeText = String(localized: "Discard removes unsaved text and any recovery copy.")
        alert.addButton(withTitle: String(localized: "Save…"))
        alert.addButton(withTitle: String(localized: "Cancel")).keyEquivalent = "\u{1b}"
        alert.addButton(withTitle: String(localized: "Discard")).hasDestructiveAction = true
        let response: NSApplication.ModalResponse
        if windows.isOpen(.main), let window = windows.window(.main) {
            windows.bringBack(.main)
            guard window.attachedSheet == nil else { return .cancel }
            response = await alert.beginSheetModal(for: window)
        } else {
            NSApp.activate()
            response = alert.runModal()
        }
        switch response {
        case .alertFirstButtonReturn: return .save
        case .alertThirdButtonReturn: return .discard
        default: return .cancel
        }
    }

    private func offerRecovery(began: Date, count: Int) {
        let alert = NSAlert()
        alert.messageText = String(localized: "Recover interrupted meeting?")
        let date = began.formatted(date: .abbreviated, time: .shortened)
        alert.informativeText = String(localized: "Started \(date). Recovered lines: \(count). Listening is stopped.")
        alert.addButton(withTitle: String(localized: "Recover"))
        alert.addButton(withTitle: String(localized: "Save As…"))
        alert.addButton(withTitle: String(localized: "Discard")).hasDestructiveAction = true
        NSApp.activate()
        let response = alert.runModal()
        if response == .alertThirdButtonReturn {
            app?.meeting?.clear()
        } else {
            showMain(at: .meeting)
            if response == .alertSecondButtonReturn {
                _ = models?.meeting?.saveUnsavedText(using: panels.saveModal)
            }
        }
    }

    /// Lets go of everything, once, however many ways the app was asked to quit.
    private func shutDownOnce() -> Task<Void, Never> {
        if let shutdown { return shutdown }
        models?.stop()
        statusItem?.close()
        let app = self.app
        let task = Task<Void, Never> {
            if let app { await app.shutdown() }
        }
        shutdown = task
        return task
    }

    private func finishedShuttingDown() {
        guard !shutDown else { return }
        shutDown = true
        if replyPending {
            replyPending = false
            NSApp.reply(toApplicationShouldTerminate: true)
        } else {
            NSApp.terminate(nil)
        }
    }

    // MARK: - Windows

    private func showMain(at section: MainSection?) {
        guard let models, let app else { return }
        windows.showMain(models.main, section: section, title: app.info.name)
    }

    /// The open and save panels, as sheets on the main window, where the Transcribe screen is.
    private var panels: TranscribePanels {
        TranscribePanels(window: { [weak self] in self?.windows.window(.main) })
    }

    private func showSetup() {
        guard let models, let app else { return }
        models.prepareSetup(alreadyOpen: windows.isOpen(.setup))
        windows.showSetup(models.setup, title: app.info.name)
    }

    // MARK: - Menu commands

    @objc func showAbout(_ sender: Any?) { showMain(at: .about) }

    @objc func showSettings(_ sender: Any?) { showMain(at: nil) }

    // MARK: - The system

    /// Polls secure input while the menu, main window or setup is visible; idle in the menu bar runs no timer.
    private func updateSecureInputPolling() {
        app?.platform.shortcuts.pollsSecureInputWhenIdle = menuOpen || windows.isOpen(.main) || windows.isOpen(.setup)
    }

    /// A permission granted in System Settings takes effect when the user comes back to Sorello.
    private func watchActivation(_ app: AppComposition) {
        NotificationCenter.default.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil,
                                               queue: .main) { _ in
            MainActor.assumeIsolated { app.becameActive() }
        }
    }

    /// Tells the presenter which app comes to the front, starting with the one in front at launch, so that when
    /// Sorello's last window closes the front can go back to the app the user was in before.
    private func watchFrontApps() {
        let workspace = NSWorkspace.shared
        if let front = workspace.frontmostApplication { windows.appCameToFront(front) }
        workspace.notificationCenter.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil,
                                                 queue: .main) { [weak self] notification in
            let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            MainActor.assumeIsolated {
                if let app { self?.windows.appCameToFront(app) }
            }
        }
    }

    /// A noninteractive stop cannot wait for a choice. Keep any local draft and use the bounded shutdown.
    private func catchTermination() {
        signal(SIGTERM, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
        source.setEventHandler { [weak self] in
            Task { @MainActor in
                guard let self, self.shutdown == nil else { return }
                self.decidingQuit = true
                await self.shutDownOnce().value
                self.finishedShuttingDown()
            }
        }
        source.resume()
        terminationSignal = source
    }
}

extension AppShell {
    /// Labs' "Only my voice": the profile, the Core ML runtime over the pinned models' store, their download, and the
    /// engine that isolates a dictation. Nothing is downloaded or loaded until the user acts in Labs.
    ///
    /// The download's store is a folder of its own, so its clean-up never touches models put in the models folder by
    /// hand; and only a development build, which has no update feed, reads `SORELLO_VOICE_ISOLATION_DIR`.
    static func voiceIsolation(info: AppInfo, paths: AppPaths) -> VoiceIsolationDependencies {
        let pinned = info.voiceIsolationPin.map {
            PinnedModel(pin: $0, storeDirectory: paths.voiceIsolationPinnedModelsDirectory)
        }
        let (bundleCorrupt, corrupted) = AsyncStream<Void>.makeStream()
        // The runtime hands the profile each cohort it loads, in order and on its own thread, as it loads it.
        let profile = VoiceProfile()
        let quick: (@Sendable () -> URL?)? = pinned.map { pinned in { @Sendable in pinned.storedDirectory } }
        let verify: (@Sendable () -> URL?)? = pinned.map { pinned in { @Sendable in pinned.verifiedStoredDirectory() } }
        let runtime = CoreMLVoiceIsolationRuntime(
            appModelsDirectory: paths.voiceIsolationModelsDirectory,
            environment: info.updateFeed == nil ? ProcessInfo.processInfo.environment : [:], quickPinnedDirectory: quick,
            verifyPinnedDirectory: verify,
            onCohortReloaded: { @Sendable cohort in profile.updateCohort(cohort) },
            onPinnedBundleCorrupt: { @Sendable in corrupted.yield() })
        return VoiceIsolationDependencies(
            profile: profile, store: VoiceProfileStore(fileURL: paths.voiceProfileFile), runtime: runtime,
            download: pinned.map { PinnedDownload(model: $0, version: info.version) }, bundleCorrupt: bundleCorrupt)
    }
}

/// Files opened with Sorello, held until the app has finished launching (ARCHITECTURE.md, section 8, "Windows").
/// AppKit hands over the file whose opening launched the app before the launch has finished, when there is no window
/// to show it in yet; the app's ordinary launch runs first and the file goes to the Transcribe screen after it. Only
/// the first file of each opening counts, since the screen takes one file at a time.
nonisolated struct OpenedFiles {
    private var waiting: URL?
    private var hasLaunched = false

    /// Hears an opening. Returns the file to show now, or nil when there is none or it must wait for the launch.
    mutating func opened(_ urls: [URL]) -> URL? {
        guard let file = urls.first(where: \.isFileURL) else { return nil }
        guard hasLaunched else {
            if waiting == nil { waiting = file }
            return nil
        }
        return file
    }

    /// The launch has finished. Returns the file that was waiting for it, if any; later openings go straight through.
    mutating func launched() -> URL? {
        hasLaunched = true
        defer { waiting = nil }
        return waiting
    }
}
