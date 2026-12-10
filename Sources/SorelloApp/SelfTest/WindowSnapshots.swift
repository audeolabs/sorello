import AppKit
import DesignCore
import DictationCore
import DictionaryKit
import FileTranscription
import Foundation
import MacPlatform
import MeetingTranscription
import Persistence
import SorelloUI
import SpeechEngine
import SwiftUI
import TextRules

/// `Sorello --snapshots <dir>`: the menu-bar item, every main window section and every setup step as
/// the app draws them, wired to real stores, rendered to PNG files, and the menu-bar item's menu as the app builds it, listed as
/// text in `app-menu.txt` (the system draws the menu, so there is no picture of it), with the app's own menus, which
/// show only while one of its windows is open, in `app-main-menu.txt`. SorelloUI's own snapshots draw
/// invented models; these draw the models the app builds, so what is reviewed is what ships. It also builds setup and
/// the main window as the app shows them, never on screen, and fails if one loses its chrome's size or minimum. Meeting
/// transcripts are on, so the Meeting section is drawn as the app wires it; nothing is heard or asked for.
///
/// The stores are real and live in a temporary directory, filled with invented words, macros and Run Log entries,
/// and one dictation is run through the session so the menu's Copy Last Dictation is available. The engine and the
/// platform are stand-ins that report ready and granted, and the model's download is one that says the model is here
/// and is as large as the app's own pin says, so the pictures show the app as it is when all is well. A build with an
/// update feed gets a stand-in updater that is idle, with its daily check on, so the menu and General show what that
/// build shows; Sparkle is never started.
@MainActor
enum WindowSnapshots {
    static func run(into directory: URL) -> Never {
        let application = NSApplication.shared
        application.setActivationPolicy(.prohibited)
        Resources.registerFonts()
        Task {
            let passed = await render(into: directory)
            exit(passed ? 0 : 1)
        }
        application.run()
        exit(1)
    }

    private static func render(into output: URL) async -> Bool {
        let data = FileManager.default.temporaryDirectory
            .appendingPathComponent("sorello-snapshots-\(UUID().uuidString)", isDirectory: true)
        let defaultsName = "sorello-snapshots-\(UUID().uuidString)"
        defer {
            UserDefaults.standard.removePersistentDomain(forName: defaultsName)
            try? FileManager.default.removeItem(at: data)
        }
        guard let defaults = UserDefaults(suiteName: defaultsName) else { return false }
        do {
            try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
        } catch {
            Console.error("snapshots: cannot write to the output directory")
            return false
        }

        let clock = SystemSessionClock()
        let capture = FileCapture(clock: clock)
        let microphones = [AudioInputDevice(id: "built-in", name: "MacBook Pro Microphone", isDefault: true),
                           AudioInputDevice(id: "studio", name: "Studio Headset", isDefault: false)]
        let info = AppInfo.main()
        let app = AppComposition(
            info: info, storage: AppStorage(paths: AppPaths(root: data), defaults: defaults),
            platform: .quiet(capture: capture, inserter: RecordingInserter(), trusted: true,
                             microphones: microphones, clock: clock),
            speech: { _ in ReadySpeech(transcript: "Meet Okonkwo by the north gate at nine.") },
            download: HeldDownload(info), updater: Updates.updater(for: info) { _ in IdleUpdater() },
            pill: NoPill(), levels: LevelFeed(),
            meeting: MeetingPlatform(capture: PlayedMeeting(me: [], them: []), permission: GrantedScreenRecording()))
        let models = WindowModels(app: app)
        await fill(app, capture: capture, clock: clock)
        // Let the models follow what changed.
        try? await Task.sleep(for: .milliseconds(200))

        var scenes: [SnapshotScene] = [
            SnapshotScene(name: "app-menu-bar", size: CGSize(width: 220, height: 24 * 2 + 12), background: Palette.screen) {
                MenuBarStrip()
            },
        ]
        let size = WindowChrome.Kind.main.defaultSize
        for section in models.main.sections {
            scenes.append(SnapshotScene(name: "app-main-\(slug(section))", size: size) {
                models.main.section = section
                return NSHostingView(rootView: MainWindowView(model: models.main)
                    .environment(\.frozenAnimationPhase, ScreenSnapshots.frozenPhase)
                    .frame(width: size.width, height: size.height).preferredColorScheme(.dark))
            })
        }
        // Every step, the model's included, as a setup that opens without the model has them.
        models.setup.steps = SetupStep.allCases
        for step in SetupStep.allCases {
            scenes.append(SnapshotScene(name: "app-setup-\(slug(step))", size: WindowChrome.Kind.setup.defaultSize) {
                models.setup.step = step
                return NSHostingView(rootView: SetupView(model: models.setup)
                    .environment(\.frozenAnimationPhase, ScreenSnapshots.frozenPhase)
                    .frame(width: WindowChrome.Kind.setup.defaultSize.width,
                           height: WindowChrome.Kind.setup.defaultSize.height)
                    .preferredColorScheme(.dark))
            })
        }
        var passed = true
        let menu = StatusMenuController(model: models.menu)
        // The app's own menus show only while a window is open, so they are listed too; nothing here installs them.
        let menus = MainMenu.make(appName: app.info.name, target: nil)
        for (name, text) in [("app-menu.txt", menu.text), ("app-main-menu.txt", MainMenu.text(of: menus.bar))] {
            if (try? text.write(to: output.appendingPathComponent(name), atomically: true, encoding: .utf8)) != nil {
                Console.line(name)
            } else {
                Console.line("FAILED \(name)")
                passed = false
            }
        }
        for scene in scenes {
            guard let png = SnapshotRenderer.png(of: scene),
                  (try? png.write(to: output.appendingPathComponent(scene.name + ".png"))) != nil else {
                Console.line("FAILED \(scene.name)")
                passed = false
                continue
            }
            Console.line(scene.name)
        }
        // After the pictures, so stepping the real windows cannot change one.
        if await !checkWindowSizes(models, title: app.info.name) { passed = false }
        models.stop()
        await app.shutdown(limit: 1)
        return passed
    }

    /// Builds setup and the main window with the functions the app shows them with, never on screen, takes setup
    /// through every step, the main window through every section, its Transcribe screen through every kind of state,
    /// a long transcript and a long file name included, and its Meeting screen through every stage, and prints a line
    /// naming the window wherever one does not have its chrome's size and minimum (ARCHITECTURE.md, section 8,
    /// "Windows").
    private static func checkWindowSizes(_ models: WindowModels, title: String) async -> Bool {
        var failures: [String] = []
        let setup = WindowPresenter.setupWindow(models.setup, title: title)
        for step in SetupStep.allCases {
            models.setup.step = step
            if let failure = await sizeFailure(of: setup, .setup) {
                failures.append("window-setup at \(slug(step)): \(failure)")
            }
        }
        setup.close()
        let main = WindowPresenter.mainWindow(models.main, title: title)
        for section in models.main.sections {
            models.main.section = section
            if let failure = await sizeFailure(of: main, .main) {
                failures.append("window-main at \(slug(section)): \(failure)")
            }
        }
        let model = models.transcribe.model
        let shown = model.state
        models.main.section = .transcribe
        for (name, state) in transcribeStates {
            model.state = state
            if let failure = await sizeFailure(of: main, .main) {
                failures.append("window-main at transcribe, \(name): \(failure)")
            }
        }
        model.state = shown
        if let meeting = models.meeting?.model {
            let shown = (meeting.stage, meeting.rows, meeting.problem)
            models.main.section = .meeting
            for (name, stage, rows, problem) in meetingStages {
                (meeting.stage, meeting.rows, meeting.problem) = (stage, rows, problem)
                if let failure = await sizeFailure(of: main, .main) {
                    failures.append("window-main at meeting, \(name): \(failure)")
                }
            }
            (meeting.stage, meeting.rows, meeting.problem) = shown
        }
        main.close()
        guard failures.isEmpty else {
            failures.forEach { Console.line("FAILED \($0)") }
            return false
        }
        Console.line("window-setup \(describe(.setup)) at every step")
        Console.line("window-main \(describe(.main)) at every section, at Transcribe in every kind of state, "
            + "and at Meeting in every stage")
        return true
    }

    /// One of each kind of state the Transcribe screen can be in, with the longest text and name it is likely to show.
    private static var transcribeStates: [(String, TranscribeState)] {
        let name = "Quillon Bay harbour committee, second reading of the north gate proposal, full session.mov"
        let text = Array(repeating: "Pack my box with five dozen liquor jugs, then carry it up the hill.", count: 2000)
            .joined(separator: " ")
        var states: [(String, TranscribeState)] = [
            ("empty", .empty), ("preparing", .preparing(file: name)),
            ("transcribing", .transcribing(file: name, read: 4410, length: 4682)),
            ("done", .done(file: name, text: text)), ("nothing heard", .nothingHeard(file: name)),
        ]
        states += TranscribeFailure.allCases.map { ("failed \($0)", .failed(file: name, reason: $0)) }
        return states
    }

    /// Each stage of the Meeting screen, with a problem where one can show and the longest transcript it is likely to
    /// hold: a whole afternoon, with a line still being written.
    private static var meetingStages: [(String, MeetingStage, [MeetingRow], MeetingProblem?)] {
        let said = "We planned twenty five thousand dollars for the first quarter, and the harbour committee agreed."
        let rows = (0..<600).map {
            MeetingRow(id: UInt64($0), time: MeetingText.clock(Double($0) * 23), voice: $0 % 2 == 0 ? .me : .them,
                       text: said)
        }
        let writing = rows + [MeetingRow(id: 600, time: "3:50:00", voice: .them, text: nil)]
        return [("empty", .empty, [], .screenRecording), ("starting", .starting, [], nil),
                ("listening", .listening, writing, nil), ("stopped", .stopped, rows, .reachedLimit),
                ("resuming", .starting, rows, nil)]
    }

    /// What is wrong with `window`'s size once the run loop has turned, when the window's content may have asked it
    /// for another; nil when it has the size and minimum its chrome gives it.
    private static func sizeFailure(of window: NSWindow, _ kind: WindowChrome.Kind) async -> String? {
        try? await Task.sleep(for: .milliseconds(200))
        window.layoutIfNeeded()
        let size = window.contentRect(forFrameRect: window.frame).size
        guard size != kind.defaultSize || window.contentMinSize != kind.minimumSize else { return nil }
        return "\(points(size)), minimum \(points(window.contentMinSize)), not \(describe(kind))"
    }

    private static func describe(_ kind: WindowChrome.Kind) -> String {
        "\(points(kind.defaultSize)), minimum \(points(kind.minimumSize))"
    }

    private static func points(_ size: CGSize) -> String { "\(Int(size.width)) x \(Int(size.height))" }

    /// Invented words, macros and dictations, put in through the stores the way the windows and the session do.
    private static func fill(_ app: AppComposition, capture: FileCapture, clock: SystemSessionClock) async {
        app.start()
        app.settings.tapToToggleShortcut = .key(code: 49, modifiers: [.control, .option])
        app.settings.setupCompleted = true
        app.settings.meetingTranscripts = true
        _ = try? app.macros.add(command: "sign off", text: "Warm regards,\nAda")
        _ = try? app.macros.add(command: "my address", text: "14 Larkspur Lane, Northwind")
        if app.dictionary.canEdit, let notes = DictionaryApp(id: "com.example.fieldnotes", name: "Field Notes") {
            try? app.dictionary.register(notes)
            try? app.dictionary.save(text: "Okonkwo", strength: 2, soundsLike: ["Okonquo", "oh conquer"], apps: [],
                                     replacing: nil)
            try? app.dictionary.save(text: "Vexlimer", strength: 1.41, apps: [notes.id], replacing: nil)
            try? app.dictionary.save(text: "Quillon Bay", strength: 1, apps: [], replacing: nil)
            try? app.dictionary.ignore(DictionaryKey("okay quo"))
        }
        let tone = (0..<Int(AudioFormat.sampleRate * 2)).map { Float(sin(Double($0) * 0.04) * 0.15) }
        let now = Date()
        for (offset, heard, text, outcome) in [
            (5400.0, "order twenty three crates of pears", "Order 23 crates of pears.", DictationOutcome.inserted),
            (1800.0, "send it press enter", "Send it.", .inserted),
            (600.0, "the meeting moved to thursday", "The meeting moved to Thursday.", .leftOnClipboard),
        ] {
            await app.history.record(HistoryDraft(date: now.addingTimeInterval(-offset), heard: heard, text: text,
                                                  outcome: outcome, samples: tone))
        }
        // One dictation through the session, so the menu's Copy Last Dictation is available.
        guard await waitFor({ app.runtime.state.engine == .ready }) else { return }
        capture.queue(tone)
        app.relay.handle(.holdPressed, at: clock.now)
        guard await waitFor({ if case .recording = app.runtime.state.capture { true } else { false } }) else { return }
        await capture.waitUntilPlayed()
        app.relay.handle(.holdReleased(.keyUp), at: clock.now)
        _ = await waitFor({ app.runtime.state.lastText != nil && app.history.entries.count == 4 })
    }

    private static func waitFor(_ condition: @MainActor () -> Bool) async -> Bool {
        let deadline = ContinuousClock.now + .seconds(10)
        while !condition() {
            guard ContinuousClock.now < deadline else { return false }
            try? await Task.sleep(for: .milliseconds(10))
        }
        return true
    }

    private static func slug(_ section: MainSection) -> String {
        switch section {
        case .general: "general"
        case .shortcuts: "shortcuts"
        case .dictionary: "dictionary"
        case .macros: "macros"
        case .transcribe: "transcribe"
        case .meeting: "meeting"
        case .runLog: "runlog"
        case .labs: "labs"
        case .about: "about"
        }
    }

    private static func slug(_ step: SetupStep) -> String {
        switch step {
        case .welcome: "welcome"
        case .model: "model"
        case .microphone: "microphone"
        case .accessibility: "accessibility"
        case .shortcut: "shortcut"
        case .test: "test"
        }
    }
}

/// The status item as it sits in a dark and a light menu bar: the system tints the template image.
private struct MenuBarStrip: View {
    var body: some View {
        VStack(spacing: 4) {
            bar(background: Color(white: 0.12), ink: .white)
            bar(background: Color(white: 0.93), ink: .black)
        }
        .padding(4)
    }

    private func bar(background: Color, ink: Color) -> some View {
        HStack(spacing: 14) {
            Image(systemName: "wifi").foregroundStyle(ink)
            Image(nsImage: SorelloMarkImages.menuBarIcon()).renderingMode(.template).foregroundStyle(ink)
            Image(systemName: "battery.75percent").foregroundStyle(ink)
            Text("9:41").font(.system(size: 13, weight: .medium)).foregroundStyle(ink)
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.horizontal, 10)
        .frame(height: 24)
        .background(background)
    }
}

/// An engine that is ready on the Neural Engine and hears one sentence.
nonisolated private struct ReadySpeech: AppSpeech {
    let transcript: String
    let compute = SpeechCompute.neuralEngine

    struct Stream: SpeechStreaming {
        let transcript: String
        func append(_ samples: [Float]) {}
        func finish() async throws -> SpeechResult { SpeechResult(text: transcript) }
        func cancel() {}
    }

    func prepare() async {}
    func readiness() -> AsyncStream<EngineReadiness> { AsyncStream { $0.yield(.ready) } }
    func openStream(_ options: SpeechStreamOptions) -> any SpeechStreaming { Stream(transcript: transcript) }
    func transcribe(_ samples: [Float], appBundleID: String?) async throws(SpeechFailure) -> String { transcript }
    func correctionCheck(typed: String, edited: String, correctionID: UInt64, ignore: Set<DictionaryKey>,
                         isLast: Bool) -> @Sendable () async -> DictionarySuggestion? { { nil } }
    func releaseCorrection(_ correctionID: UInt64) {}
    func discardCorrection() {}
    func fileTranscriber(modelFitsThisMac: Bool) -> any FileTranscribing { HeardFile(transcript: transcript) }
}

/// Files as the pictures have them: each is heard as the same sentence, at once. Only the window's empty state is
/// drawn, so nothing here is ever asked.
nonisolated private struct HeardFile: FileTranscribing {
    let transcript: String

    func transcribe(_ file: URL, rules: TextRuleOptions?,
                    progress: @escaping @Sendable (FileTranscriptionProgress) -> Void)
        async throws(FileTranscriptionFailure) -> String { transcript }
}

/// An updater that checks nothing: idle, ready to be asked, with its daily check on, as a build with a feed starts.
@MainActor
@Observable
private final class IdleUpdater: Updating {
    let canCheck = true
    let foundUnseen = false
    var checksAutomatically = true
    func start() {}
    func checkForUpdates() {}
}

/// No pill: the snapshots draw windows only.
@MainActor
private final class NoPill: PillPresenting {
    var onStop: () -> Void = {}
    var onCancel: () -> Void = {}
    var onNoticeAction: (UInt64, String) -> Void = { _, _ in }
    func show(_ display: PillDisplay) {}
}

/// The model's download as the pictures have it: the model is here, so nothing is offered or started, and its size is
/// the one the app's own pin gives this Mac, which setup's model step states. The vocabulary is the carried model's,
/// when the app carries one, as it is without a download.
nonisolated private final class HeldDownload: ModelDownloading {
    let size: Int64
    private let encoder: BPEEncoder?

    init(_ info: AppInfo) {
        size = info.pin?.build(for: .current())?.bytes ?? 0
        encoder = info.modelDirectory.flatMap {
            try? BPEEncoder(vocabularyFile: $0.appendingPathComponent("vocabulary.json"))
        }
    }

    var current: ModelDownloadState { .installed }

    func states() -> AsyncStream<ModelDownloadState> {
        AsyncStream { continuation in
            continuation.yield(.installed)
            continuation.finish()
        }
    }

    func start() {}
    func cancel() {}
    func refresh() {}
    func vocabulary() -> BPEEncoder? { encoder }
}
