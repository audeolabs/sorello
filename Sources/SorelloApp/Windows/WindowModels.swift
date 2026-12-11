import DictationCore
import FileTranscription
import Foundation
import MacPlatform
import Persistence
import SorelloUI
import TextRules

/// Every window's model, connected to the stores and the session (ARCHITECTURE.md, section 8, "Windows"). SorelloUI
/// draws plain values and reports actions through closures; this fills the values from the app's state, keeps them
/// current as it changes, and gives each closure its meaning. One instance for the app's life, made by the shell.
@MainActor
final class WindowModels {
    let menu: StatusMenuModel
    let main: MainWindowModel
    let setup: SetupModel
    /// The Transcribe screen's model, which runs its transcriptions.
    let transcribe: TranscribeBinding
    /// The Meeting screen's binding; nil when the app has no meeting.
    let meeting: MeetingBinding?

    enum BindingScope {
        case menu, main, setup
    }

    let app: AppComposition
    let player = RunLogPlayer()
    private let pauseClosedWindows: Bool
    private var menuFollowing: [Following] = []
    private var mainFollowing: [Following] = []
    private var setupFollowing: [Following] = []
    /// Counts shortcut recordings, so a recording that ends late cannot end the one after it.
    var recordingNumber: UInt64 = 0
    /// The shortcut recording in progress, if any.
    var recording: Task<Void, Never>?

    init(app: AppComposition, pauseClosedWindows: Bool = false) {
        self.app = app
        self.pauseClosedWindows = pauseClosedWindows
        let status = AppStatus(engine: app.runtime.engine, microphone: app.runtime.microphone,
                               download: app.download?.current, modelSize: app.download?.size ?? 0,
                               accessibilityTrusted: app.live.accessibilityTrusted,
                               shortcuts: app.platform.shortcuts.status)
        menu = StatusMenuModel(appName: app.info.name, status: status, shortcuts: [:], hasLastDictation: false)
        let speech = app.speech
        transcribe = TranscribeBinding(
            appName: app.info.name, transcriber: app.files,
            rules: { TextRulesSnapshot(settings: app.settings, macros: app.macros.macros).options },
            ports: TranscribePorts(show: { app.navigation.openMain(.transcribe) },
                                   chooseFile: { app.navigation.chooseAudioFile($0) },
                                   save: { app.navigation.saveText($0, $1) { _ in } },
                                   copy: { app.platform.system.copy($0) },
                                   openGeneral: { app.navigation.openMain(.general) },
                                   prepareModel: { await speech.prepare() }))
        meeting = app.meeting.map { runtime in
            MeetingBinding(appName: app.info.name, runtime: runtime, ports: MeetingScreenPorts(
                copy: { app.platform.system.copy($0) }, save: { app.navigation.saveText($0, $1, $2) },
                openScreenRecordingSettings: { app.meetingPlatform?.permission.openSettings() },
                openMicrophoneSettings: { app.platform.system.openMicrophoneSettings() },
                openGeneral: { app.navigation.openMain(.general) }, retryModel: { app.runtime.retryPreparation() }))
        }
        main = MainWindowModel(
            general: GeneralModel(modelName: "", status: status, microphones: [], selectedMicrophoneID: nil,
                                  defaultMicrophoneName: nil, toggles: [:]),
            shortcuts: ShortcutsModel(recorders: [:], doubleTap: .handsFree, promptTag: ""),
            dictionary: DictionaryModel(words: [], ignored: [], knownApps: []),
            macros: MacrosModel(macros: []),
            transcribe: transcribe.model,
            meeting: meeting?.model,
            runLog: RunLogModel(items: []),
            about: AboutModel(appName: app.info.name, version: app.info.version, build: app.info.build,
                              copyright: app.info.copyright, modelNotice: Self.modelNotice(app.info),
                              thirdPartyNotices: Self.thirdPartyNotices, checksForUpdates: app.updater != nil))
        setup = SetupModel(appName: app.info.name, microphone: status.microphone, accessibility: status.accessibility,
                           model: status.model, modelSize: app.download?.size ?? 0,
                           holdToTalk: ShortcutRecorderState(keys: .function))
        connectMenu()
        connectGeneral()
        connectShortcuts()
        connectDictionary()
        connectMacros()
        connectRunLog()
        connectLabs()
        connectMeeting()
        connectAbout()
        connectSetup()
        player.onStop = { [weak self] in self?.app.live.playingID = nil }
    }

    /// A window has opened. Resumes its live bindings so it reflects current state immediately; for the main window,
    /// also lets the Transcribe screen take files.
    func windowOpened(_ window: AppWindow) {
        switch window {
        case .main:
            app.refreshAccessibility()
            for loop in mainFollowing { loop.resume() }
            transcribe.windowOpened()
        case .setup:
            app.refreshAccessibility()
            for loop in setupFollowing { loop.resume() }
        case .notice:
            break
        }
    }

    /// A window has closed. Pauses its live bindings when `pauseClosedWindows` is enabled; for the main window, also
    /// stops what the Transcribe screen is doing and forgets its text.
    func windowClosed(_ window: AppWindow) {
        switch window {
        case .main:
            if pauseClosedWindows { for loop in mainFollowing { loop.pause() } }
            transcribe.windowClosed()
            // Labs is in the main window: an enrollment does not record with nobody reading the passage.
            app.voiceIsolation?.cancelEnrollment()
        case .setup:
            if pauseClosedWindows { for loop in setupFollowing { loop.pause() } }
        case .notice:
            break
        }
    }

    /// Refreshes the menu model synchronously before AppKit builds its items.
    func refreshMenu() {
        app.refreshAccessibility()
        for loop in menuFollowing { loop.refresh() }
    }

    /// The status menu opened: keep its items live while open.
    func menuOpened() {
        app.refreshAccessibility()
        for loop in menuFollowing { loop.resume() }
    }

    /// The status menu closed: pause its observation loop while closed.
    func menuClosed() {
        guard pauseClosedWindows else { return }
        for loop in menuFollowing { loop.pause() }
    }

    /// Stops keeping the models current, as the app quits, and any file being transcribed.
    func stop() {
        transcribe.windowClosed()
        for loop in menuFollowing + mainFollowing + setupFollowing { loop.stop() }
        menuFollowing = []
        mainFollowing = []
        setupFollowing = []
        player.stop()
        app.platform.shortcuts.cancelRecording()
    }

    /// Keeps `apply` current with whatever it reads, scoped to `scope` so closed windows can be paused.
    func follow(for scope: BindingScope, _ apply: @escaping @MainActor () -> Void) {
        let loop = Following(apply, paused: pauseClosedWindows)
        switch scope {
        case .menu: menuFollowing.append(loop)
        case .main: mainFollowing.append(loop)
        case .setup: setupFollowing.append(loop)
        }
    }

    /// The status every window shows, from the session's engine and microphone readiness, the model's download,
    /// Accessibility and the shortcuts. Reading `engine` and `microphone` rather than `state` avoids waking windows
    /// on every dictation phase transition.
    var status: AppStatus {
        AppStatus(engine: app.runtime.engine, microphone: app.runtime.microphone, download: app.live.modelDownload,
                  modelSize: app.download?.size ?? 0, accessibilityTrusted: app.live.accessibilityTrusted,
                  shortcuts: app.platform.shortcuts.status)
    }

    /// Key caps for the current keyboard layout.
    var formatter: ShortcutFormatter { app.platform.keyboard() }

    // MARK: - Menu

    private func connectMenu() {
        let menu = self.menu, app = self.app, transcribe = self.transcribe
        follow(for: .menu) { [unowned self] in
            menu.status = status
            menu.shortcuts = KeyCombo.all(app.settings.shortcutBindings, formatter: formatter)
            menu.hasLastDictation = app.runtime.hasLastText
            menu.updates = Updates.row(app.updater)
        }
        menu.actions = StatusMenuActions(
            copyLastDictation: { if let text = app.runtime.state.lastText { app.platform.system.copy(text) } },
            transcribeFile: { transcribe.open() },
            openMeeting: { app.navigation.openMain(.meeting) },
            retryModel: { app.runtime.retryPreparation() },
            openGeneral: { app.navigation.openMain(.general) },
            openShortcuts: { app.navigation.openMain(.shortcuts) },
            openDictionary: { app.navigation.openMain(.dictionary) },
            openRunLog: { app.navigation.openMain(.runLog) },
            openSettings: { app.navigation.openMain(nil) },
            checkForUpdates: { app.updater?.checkForUpdates() },
            quit: { app.navigation.quit() })
    }

    // MARK: - Meeting

    /// Meeting, while the app has a meeting and the experiment is on: the section, the menu's row, and the screen,
    /// which follows the meeting. Closing the main window leaves the meeting as it is.
    private func connectMeeting() {
        let main = self.main, menu = self.menu, app = self.app
        follow(for: .main) { main.showsMeeting = app.meeting != nil && app.settings.meetingTranscripts }
        follow(for: .menu) {
            guard let meeting = app.meeting, app.settings.meetingTranscripts else { return menu.meetingListening = nil }
            if case .live = meeting.state.capture { menu.meetingListening = true } else { menu.meetingListening = false }
        }
        if let meeting { follow(for: .main) { meeting.refresh() } }
    }

    // MARK: - About

    private func connectAbout() {
        let app = self.app
        main.about.showNotice = { id in
            switch id {
            case "model":
                app.navigation.showNotice(app.info.modelName ?? String(localized: "Speech model"), app.info.modelNotices)
            case "urbanist":
                app.navigation.showNotice("Urbanist", app.info.fontLicence.map { [$0] } ?? [])
            case "sparkle":
                app.navigation.showNotice("Sparkle", app.info.thirdPartyNotices.map { [$0] } ?? [])
            case "voice-isolation":
                app.navigation.showNotice(String(localized: "Voice isolation models"), app.info.voiceIsolationNotices)
            default:
                app.navigation.showNotice(String(localized: "Permission card"),
                                          app.info.thirdPartyNotices.map { [$0] } ?? [])
            }
        }
    }

    /// The model's notice, first on About.
    static func modelNotice(_ info: AppInfo) -> NoticeItem {
        NoticeItem(id: "model", title: info.modelName ?? String(localized: "Speech model"),
                   detail: String(localized: "Derived from NVIDIA Parakeet v2, CC-BY-4.0. Licence and attribution.",
                                  comment: "About: the speech model's notice"))
    }

    /// Everyone else's work the app includes (ThirdPartyNotices.md).
    static var thirdPartyNotices: [NoticeItem] {
        [NoticeItem(id: "urbanist", title: "Urbanist",
                    detail: String(localized: "The Urbanist Project Authors, SIL Open Font License 1.1.",
                                   comment: "About: the display font's notice")),
         NoticeItem(id: "permission-card", title: String(localized: "Permission card"),
                    detail: String(localized: "Adapted from Scrawl and AskForPermission, MIT License.",
                                   comment: "About: the permission card's notice")),
         NoticeItem(id: "sparkle", title: "Sparkle",
                    detail: String(localized: "Andy Matuschak and the Sparkle Project, MIT License.",
                                   comment: "About: the updater's notice")),
         NoticeItem(id: "voice-isolation", title: String(localized: "Voice isolation models"),
                    detail: String(localized: "pyannote (MIT), WeSpeaker and LibriSpeech (CC-BY-4.0), MossFormer2 (Apache-2.0).",
                                   comment: "About: Labs' optional voice-isolation models' notice"))]
    }
}
