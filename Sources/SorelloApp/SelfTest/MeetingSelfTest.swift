import AppKit
import DictationCore
import Foundation
import MeetingTranscription
import Persistence
import SorelloUI
import SpeechEngine

/// `Sorello --self-test --meeting [--model <dir>] [--cpu] <me.wav> <them.wav>` (ARCHITECTURE.md, section 11): the app's
/// own composition, with the real meeting runtime, turn detector and engine, and the Meeting screen's own model, off
/// screen. The two recordings are played as the meeting's two sides at the pace they were spoken, in place of
/// ScreenCaptureKit's stream, and both permissions are granted, so it asks for nothing. Once the engine has prepared,
/// Start is pressed on the screen; each stage the screen passes through and each line as it gets its text are printed;
/// once both recordings have played, Stop; then what Copy would write. It exits 0 when each speaker has a line, and 1
/// otherwise.
///
/// Like `--transcribe`, it keeps nothing: settings, macros, the dictionary and the Run Log live in a temporary
/// directory, removed at the end, with default settings and the experiment on. The model is found as `--transcribe`
/// finds it.
@MainActor
enum MeetingSelfTest {
    /// How long the meeting may take to end: the model's first preparation on a Mac can take minutes.
    static let limit: TimeInterval = 1800

    static func run(me: URL, them: URL, model: URL?, forcesCPU: Bool) -> Never {
        let application = NSApplication.shared
        application.setActivationPolicy(.prohibited)
        Resources.registerFonts()
        Task {
            let passed = await MeetingSelfTestRun(me: me, them: them, model: model, forcesCPU: forcesCPU).run()
            exit(passed ? 0 : 1)
        }
        application.run()
        exit(1)
    }
}

/// One run.
@MainActor
private final class MeetingSelfTestRun {
    private let files: (me: URL, them: URL)
    private let info: AppInfo
    private let forcesCPU: Bool
    private let directory = FileManager.default.temporaryDirectory
        .appendingPathComponent("sorello-self-test-\(UUID().uuidString)", isDirectory: true)
    private let defaultsName = "sorello-self-test-\(UUID().uuidString)"
    private let started = ContinuousClock.now

    init(me: URL, them: URL, model: URL?, forcesCPU: Bool) {
        files = (me, them)
        self.forcesCPU = forcesCPU
        let bundled = AppInfo.main()
        info = model.map { bundled.withModel(at: $0) } ?? bundled
    }

    func run() async -> Bool {
        defer {
            UserDefaults.standard.removePersistentDomain(forName: defaultsName)
            try? FileManager.default.removeItem(at: directory)
        }
        guard let defaults = UserDefaults(suiteName: defaultsName) else {
            Console.error("self-test: no settings domain")
            return false
        }
        guard let me = read(files.me), let them = read(files.them) else { return false }
        Console.line("\(info.name) \(info.version) (\(info.build)) self-test, Meeting, model "
            + (info.modelName ?? "none"))
        Console.line("settings: defaults; nothing is heard, asked for, kept or saved")
        Console.line("Me: \(files.me.lastPathComponent), Them: \(files.them.lastPathComponent)")

        let modelStore = info.bundleIdentifier.flatMap { try? AppPaths(bundleIdentifier: $0) }?.modelsDirectory
            ?? directory.appendingPathComponent("Models", isDirectory: true)
        let info = self.info
        let model = info.pin.map {
            PinnedModel(pin: $0, storeDirectory: modelStore, carriedDirectory: info.modelDirectory)
        }
        let compute = forcesCPU ? SpeechCompute.cpu : .forThisMac()
        Console.error("encoder: \(compute) (\(forcesCPU ? "forced by --cpu" : "this Mac's hardware"))")
        let clock = SystemSessionClock(), capture = PlayedMeeting(me: me, them: them)
        let app = AppComposition(
            info: info, storage: AppStorage(paths: AppPaths(root: directory), defaults: defaults),
            platform: .quiet(capture: FileCapture(clock: clock), inserter: RecordingInserter(), trusted: false,
                             clock: clock),
            speech: { store in
                SpeechEngine.forApp(info, model: model, store: modelStore, compute: compute,
                                    dictionary: { store.snapshot(for: $0) })
            },
            modelFitsThisMac: model.map { $0.build != nil } ?? true, pill: NoPillShown(), levels: LevelFeed(),
            meeting: MeetingPlatform(capture: capture, permission: GrantedScreenRecording()))
        app.settings.setupCompleted = true
        app.settings.meetingTranscripts = true
        let models = WindowModels(app: app)
        guard let screen = models.meeting, let meeting = app.meeting else { return false }
        screen.shown = { [unowned self] in report($0) }

        app.start()
        // Start once the engine has prepared, so that each line shows as it is written while the meeting is heard; a
        // model still preparing would hold every line until it is ready.
        guard await wait(until: { app.runtime.engine != .preparing }) else {
            return await finish(app, models, passed: false)
        }
        Console.line("engine: \(app.runtime.engine == .ready ? "ready" : "failed")  [\(elapsed)]")
        screen.model.perform(.start)
        // Until both recordings have played, unless the meeting stopped by itself first.
        guard await wait(until: { capture.played || meeting.state.capture == .idle }) else {
            return await finish(app, models, passed: false)
        }
        if meeting.state.capture != .idle { screen.model.perform(.stop) }
        guard await wait(until: {
            meeting.state.capture == .idle && (meeting.state.meeting?.lines ?? []).allSatisfy { $0.text != nil }
                && screen.model.stage != .listening && screen.model.rows.allSatisfy { $0.text != nil }
        }) else { return await finish(app, models, passed: false) }

        let voices = Set(screen.model.rows.map(\.voice))
        if let copied = screen.transcript?.text {
            Console.line("copy:")
            Console.line(copied.trimmingCharacters(in: .newlines))
        }
        return await finish(app, models, passed: voices == [.me, .them])
    }

    // MARK: - Reporting

    private var lastStage: MeetingStage?
    private var lastProblem: MeetingProblem?
    private var written: Set<UInt64> = []

    /// Each stage the screen passes through, a problem it shows, and each line as it gets its text.
    private func report(_ model: MeetingModel) {
        if model.stage != lastStage {
            lastStage = model.stage
            Console.line("screen: \(Self.describe(model.stage))  [\(elapsed)]")
        }
        if model.problem != lastProblem {
            lastProblem = model.problem
            if let problem = model.problem { Console.line("problem: \(MeetingWords.problem(problem))") }
        }
        for row in model.rows where !written.contains(row.id) {
            guard let text = row.text else { continue }
            written.insert(row.id)
            Console.line("[\(row.time)] \(MeetingWords.name(row.voice)): \(text)")
        }
    }

    private var elapsed: String { SelfTestTiming.seconds(ContinuousClock.now - started) }

    private static func describe(_ stage: MeetingStage) -> String {
        switch stage {
        case .empty: "empty"
        case .starting: "starting"
        case .listening: "listening: \(MeetingWords.listening)"
        case .stopped: "stopped: \(MeetingWords.stopped)"
        }
    }

    // MARK: - Parts

    private func read(_ file: URL) -> [Float]? {
        do {
            return try AudioFileReader.samples(contentsOf: file)
        } catch {
            Console.line("\(file.lastPathComponent): could not be read")
            return nil
        }
    }

    private func wait(until condition: @MainActor () -> Bool) async -> Bool {
        let deadline = ContinuousClock.now + .seconds(MeetingSelfTest.limit)
        while !condition() {
            guard ContinuousClock.now < deadline else {
                Console.line("screen: still busy after \(Int(MeetingSelfTest.limit)) s")
                return false
            }
            try? await Task.sleep(for: .milliseconds(10))
        }
        return true
    }

    private func finish(_ app: AppComposition, _ models: WindowModels, passed: Bool) async -> Bool {
        models.meeting?.shown = nil
        models.stop()
        await app.shutdown(limit: 1)
        Console.line(passed ? "self-test passed" : "self-test FAILED")
        return passed
    }
}
