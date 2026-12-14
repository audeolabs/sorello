import DictationCore
import DictionaryKit
import Foundation
import MacPlatform
import Observation
import Persistence
import SorelloUI
import SpeechEngine
import Synchronization
import Testing
import VoiceIsolation
@testable import SorelloApp

// Fakes for every adapter the composition is built from. None of them touches the keyboard, the pasteboard, the
// microphone, the screen or a permission.

/// A microphone whose audio the test hands over.
final class FakeCapture: AudioCapturing {
    final class Capture: AudioCapture {
        let events: AsyncStream<CaptureEvent>
        let continuation: AsyncStream<CaptureEvent>.Continuation

        init() { (events, continuation) = AsyncStream.makeStream() }

        func stop() async { continuation.finish() }
        func abort() { continuation.finish() }
    }

    private let current = Mutex<[Capture]>([])
    private let asked = Mutex<[CaptureRequest]>([])

    func start(_ request: CaptureRequest) async throws -> any AudioCapture {
        let capture = Capture()
        current.withLock { $0.append(capture) }
        asked.withLock { $0.append(request) }
        return capture
    }

    /// What each start asked for, in order.
    var requests: [CaptureRequest] { asked.withLock { $0 } }

    var starts: Int { current.withLock { $0.count } }

    /// Sends `event` from the newest capture, as the microphone would.
    func send(_ event: CaptureEvent) {
        current.withLock { $0.last }?.continuation.yield(event)
    }

    /// Delivers `seconds` of quiet speech-like audio to the newest capture.
    func deliver(seconds: Double, at time: TimeInterval) {
        let samples = (0..<Int(seconds * AudioFormat.sampleRate)).map { Float(sin(Double($0) * 0.05) * 0.2) }
        current.withLock { $0.last }?.continuation.yield(.chunk(AudioChunk(samples: samples, time: time)))
    }
}

/// Pastes nothing: composes for the destination the test chose and records what would have been pasted.
final class FakeInserter: AppInserting {
    private struct State {
        var destination: InsertionDestination = .cursor(context: nil, field: nil)
        var composed: [ComposedInsertion] = []
        var idleWaits = 0
        var neverIdle = false
        var stuck: [CheckedContinuation<Void, Never>] = []
        var holdsClipboard = false
        var clipboardWaiters: [CheckedContinuation<Void, Never>] = []
        var clipboardWrites = 0
        var sequences: [[PastePiece]] = []
        var sequenceOutcome: PasteSequenceOutcome = .pasted
        var holdsSequence = false
        var sequenceWaiters: [CheckedContinuation<Void, Never>] = []
        var failure: InsertionFailure?
    }

    private let state = Mutex(State())

    var destination: InsertionDestination {
        get { state.withLock { $0.destination } }
        set { state.withLock { $0.destination = newValue } }
    }
    var composed: [ComposedInsertion] { state.withLock { $0.composed } }
    var idleWaits: Int { state.withLock { $0.idleWaits } }
    /// What every insertion fails with, once composed; nil pastes.
    var failure: InsertionFailure? {
        get { state.withLock { $0.failure } }
        set { state.withLock { $0.failure = newValue } }
    }

    func insert(restoreClipboard: Bool,
                compose: @escaping @Sendable (InsertionDestination) async -> ComposedInsertion) async -> InsertionOutcome {
        let destination = self.destination
        let insertion = await compose(destination)
        if let failure = state.withLock({ state in
            state.composed.append(insertion)
            return state.failure
        }) { return .failed(failure) }
        if case .clipboard(let reason) = destination { return .leftOnClipboard(reason) }
        return insertion.text.isEmpty && !insertion.pressEnter ? .nothingToInsert : .inserted
    }

    /// A clipboard restore that never finishes, as a stuck transaction would. Its wait ignores cancellation, as the
    /// real inserter's does.
    var neverIdle: Bool {
        get { state.withLock { $0.neverIdle } }
        set { state.withLock { $0.neverIdle = newValue } }
    }

    /// An insertion holding the clipboard: a write of the app's own waits for `releaseClipboard()`.
    func holdClipboard() { state.withLock { $0.holdsClipboard = true } }

    func releaseClipboard() {
        let waiting = state.withLock { state in
            state.holdsClipboard = false
            defer { state.clipboardWaiters = [] }
            return state.clipboardWaiters
        }
        for waiter in waiting { waiter.resume() }
    }

    var clipboardWrites: Int { state.withLock { $0.clipboardWrites } }

    func beginClipboardWrite() async -> Bool {
        await withCheckedContinuation { continuation in
            let now = state.withLock { state -> Bool in
                guard state.holdsClipboard else { return true }
                state.clipboardWaiters.append(continuation)
                return false
            }
            if now { continuation.resume() }
        }
        state.withLock { $0.clipboardWrites += 1 }
        return true
    }

    func endClipboardWrite() async {}

    /// Every sequence asked to be pasted, in order.
    var sequences: [[PastePiece]] { state.withLock { $0.sequences } }
    /// What a sequence that is not cancelled returns.
    var sequenceOutcome: PasteSequenceOutcome {
        get { state.withLock { $0.sequenceOutcome } }
        set { state.withLock { $0.sequenceOutcome = newValue } }
    }

    /// A sequence pastes until `releaseSequence()`, as a long one would.
    func holdSequence() { state.withLock { $0.holdsSequence = true } }

    func releaseSequence() {
        let waiting = state.withLock { state in
            state.holdsSequence = false
            defer { state.sequenceWaiters = [] }
            return state.sequenceWaiters
        }
        for waiter in waiting { waiter.resume() }
    }

    func pasteSequence(_ pieces: [PastePiece], restoring: Bool) async -> PasteSequenceOutcome {
        state.withLock { $0.sequences.append(pieces) }
        await withCheckedContinuation { continuation in
            let now = state.withLock { state -> Bool in
                guard state.holdsSequence else { return true }
                state.sequenceWaiters.append(continuation)
                return false
            }
            if now { continuation.resume() }
        }
        if Task.isCancelled { return .stopped(pasted: 0, why: .cancelled) }
        return sequenceOutcome
    }

    func waitUntilIdle() async {
        let stuck = state.withLock { state in
            state.idleWaits += 1
            return state.neverIdle
        }
        guard stuck else { return }
        await withCheckedContinuation { continuation in state.withLock { $0.stuck.append(continuation) } }
    }

    /// Lets every stuck wait finish.
    func becomeIdle() {
        let waiting = state.withLock { state in
            defer { state.stuck = [] }
            return state.stuck
        }
        for continuation in waiting { continuation.resume() }
    }
}

struct GrantedMicrophone: MicrophoneAuthorizing {
    func current() -> MicrophoneAccess { .granted }
    func request() async -> MicrophoneAccess { .granted }
}

@MainActor
final class FakeFrontmost: FrontmostAppReading {
    var app: AppIdentity? = AppIdentity(bundleID: "com.example.fieldnotes", name: "Field Notes")
    func frontmostApp() -> AppIdentity? { app }
}

final class FakeReader: TextFieldReading {
    func isTrusted() -> Bool { false }
    func captureFocusedTextField() -> TextFieldTarget? { nil }
    func check(_ target: TextFieldTarget) -> TextFieldCheck { .failed }
    func characterCount(_ target: TextFieldTarget) -> Int? { nil }
    func selectedRange(_ target: TextFieldTarget) -> TextFieldRange? { nil }
    func string(_ target: TextFieldTarget, range: TextFieldRange) -> String? { nil }
}

final class FakeTrust: AccessibilityTrust {
    private let trusted: Mutex<Bool>
    init(_ trusted: Bool) { self.trusted = Mutex(trusted) }
    var isTrusted: Bool { trusted.withLock { $0 } }
    func set(_ value: Bool) { trusted.withLock { $0 = value } }
    func changes() -> AsyncStream<Bool> {
        let value = isTrusted
        return AsyncStream { $0.yield(value) }
    }
}

@MainActor
@Observable
final class FakeShortcuts: ShortcutService {
    var status: ShortcutMonitor.Status = .stopped
    @ObservationIgnored var startStatus: ShortcutMonitor.Status = .running
    @ObservationIgnored weak var handler: (any TriggerHandling)?
    @ObservationIgnored var pollsSecureInputWhenIdle = false
    @ObservationIgnored var bindings: [[ShortcutAction: ShortcutBinding]] = []
    @ObservationIgnored var starts = 0
    @ObservationIgnored var stops = 0
    @ObservationIgnored var cancels = 0
    @ObservationIgnored var nextRecording: ShortcutBinding?
    @ObservationIgnored private var recording: CheckedContinuation<ShortcutBinding?, Never>?

    func start() {
        starts += 1
        status = startStatus
    }

    func stop() {
        stops += 1
        status = .stopped
    }

    func setBindings(_ bindings: [ShortcutAction: ShortcutBinding]) { self.bindings.append(bindings) }

    func recordBinding() async -> ShortcutBinding? {
        recording?.resume(returning: nil)
        return await withCheckedContinuation { recording = $0 }
    }

    /// Ends the recording in progress with `binding`.
    func press(_ binding: ShortcutBinding?) {
        recording?.resume(returning: binding)
        recording = nil
    }

    var isRecording: Bool { recording != nil }

    func cancelRecording() {
        cancels += 1
        press(nil)
    }
}

@MainActor
@Observable
final class FakeLoginItem: LoginItemControlling {
    var state: LoginItem.State = .disabled
    func refresh() {}
    func setEnabled(_ enabled: Bool) throws { state = enabled ? .enabled : .disabled }
    func openSystemSettings() {}
}

struct FakeMicrophones: MicrophoneListing {
    static let desk = [AudioInputDevice(id: "built-in", name: "Desk Microphone", isDefault: true, transport: .builtIn)]
    var devices = FakeMicrophones.desk
    func current() -> [AudioInputDevice] { devices }
    func changes() -> AsyncStream<[AudioInputDevice]> {
        let devices = self.devices
        return AsyncStream { $0.yield(devices) }
    }
}

/// An updater that checks nothing and records what it was asked. Observable, as the real one is, so the menu and
/// General follow it.
@MainActor
@Observable
final class FakeUpdater: Updating {
    var canCheck = true
    var foundUnseen = false
    var checksAutomatically = true
    @ObservationIgnored var starts = 0
    @ObservationIgnored var checks = 0
    /// Runs as the updater starts, to see what the app had done by then.
    @ObservationIgnored var onStart: () -> Void = {}

    func start() {
        starts += 1
        onStart()
    }

    func checkForUpdates() { checks += 1 }
}

/// Records what the pill was shown.
@MainActor
final class FakePill: PillPresenting {
    var onStop: () -> Void = {}
    var onCancel: () -> Void = {}
    var onNoticeAction: (UInt64, String) -> Void = { _, _ in }
    private(set) var shown: [PillDisplay] = []

    func show(_ display: PillDisplay) {
        if shown.last != display { shown.append(display) }
    }

    var current: PillDisplay { shown.last ?? .hidden }
}

/// What the windows asked the system to do.
@MainActor
final class SystemLog {
    var copied: [String] = []
    var opened: [URL] = []
    var grants = 0
    /// How many times the microphone's pane of System Settings was opened.
    var microphoneSettings = 0
}

/// The fakes together, and the composition over them in temporary directories.
@MainActor
final class Harness {
    let capture = FakeCapture()
    let speech: FakeSpeech
    let inserter = FakeInserter()
    let frontmost = FakeFrontmost()
    let shortcuts = FakeShortcuts()
    let login = FakeLoginItem()
    let pill = FakePill()
    let trust: FakeTrust
    let clock: ManualClock
    let system = SystemLog()
    let app: AppComposition
    let windows: WindowModels

    /// `model`: a model directory for the vocabulary (`makeModelDirectory`); without one the dictionary cannot be
    /// edited and nothing is kept for a suggestion. `fontLicence`: where the app says the display font's licence is;
    /// `thirdPartyNotices`: where it says its notices file is; `modelNoticesDirectory` and
    /// `voiceIsolationNoticesDirectory`: where it says the models' notices are.
    /// `compute`: where the fake engine says it runs.
    /// `download`: the model's download, when the app has a pin; `readiness`: the engine's at launch.
    /// `microphone`: the microphone's permission, granted unless a test needs to ask.
    /// `updater`: the app's updater, in a build with an update feed; none otherwise.
    /// `microphones`: the input devices the platform lists, and their changes. `meeting`: meeting transcripts' adapters;
    /// without them the app has no meeting at all.
    init(directory: URL, defaults: UserDefaults, model: URL? = nil, trusted: Bool = true, fontLicence: URL? = nil,
         thirdPartyNotices: URL? = nil, modelNoticesDirectory: URL? = nil, voiceIsolationNoticesDirectory: URL? = nil,
         compute: SpeechCompute = .neuralEngine, download: FakeDownload? = nil, readiness: EngineReadiness = .ready,
         microphone: any MicrophoneAuthorizing = GrantedMicrophone(), updater: FakeUpdater? = nil,
         microphones: any MicrophoneListing = FakeMicrophones(), screenNotes: ScreenNotePlatform? = nil,
         meeting: MeetingPlatform? = nil, clock: ManualClock = ManualClock(),
         voiceIsolation: VoiceIsolationDependencies? = nil,
         keyboard: @escaping @MainActor () -> ShortcutFormatter = { ShortcutFormatter(layout: NoKeys()) }) {
        self.clock = clock
        let trust = FakeTrust(trusted)
        self.trust = trust
        speech = FakeSpeech(compute: compute, readiness: readiness)
        let info = AppInfo(name: "Sorello Test", version: "0.0.1", build: "1", modelDirectory: model,
                           modelName: model.flatMap(AppInfo.modelName(in:)),
                           modelNoticesDirectory: modelNoticesDirectory,
                           voiceIsolationNoticesDirectory: voiceIsolationNoticesDirectory,
                           thirdPartyNotices: thirdPartyNotices, fontLicence: fontLicence)
        let system = self.system
        let platform = AppPlatform(
            capture: capture, microphone: microphone, frontmostApp: frontmost, inserter: inserter,
            fieldReader: FakeReader(), accessibility: trust, shortcuts: shortcuts, loginItem: login,
            microphones: microphones, keyboard: keyboard, clock: clock,
            system: SystemActions(open: { system.opened.append($0) }, copy: { system.copied.append($0) },
                                  chooseApp: { nil }, grantAccessibility: { _ in system.grants += 1 },
                                  openMicrophoneSettings: { system.microphoneSettings += 1 }))
        let speech = self.speech
        app = AppComposition(info: info, storage: AppStorage(paths: AppPaths(root: directory), defaults: defaults),
                             platform: platform, speech: { _ in speech }, download: download, updater: updater,
                             pill: pill, levels: LevelFeed(), screenNotes: screenNotes, meeting: meeting,
                             voiceIsolation: voiceIsolation)
        windows = WindowModels(app: app)
    }

    /// Holds Hold to Talk, speaks `seconds` of audio, and lets go.
    func dictate(seconds: Double = 1.2) async {
        app.relay.handle(.holdPressed, at: clock.now)
        await eventually { if case .recording = self.app.runtime.state.capture { true } else { false } }
        capture.deliver(seconds: seconds, at: clock.now)
        clock.advance(by: seconds)
        app.relay.handle(.holdReleased(.keyUp), at: clock.now)
    }
}

/// A keyboard layout that types nothing.
struct NoKeys: KeyboardLayout {
    func characters(forKeyCode code: UInt16) -> String? { nil }
}
