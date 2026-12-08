#if SORELLO_KEYBOARD_DICTATION
import Foundation
import TextRules
import UIKit

/// The in-keyboard dictation of one keyboard instance (ARCHITECTURE.md, "In-keyboard dictation (experiment)"): it feeds
/// `KeyboardDictationMachine` the user's taps, the capture's messages, the transcription's reports and the clock, and
/// carries out the effects it returns, in order: capture (`WebAudioCapture`), the audio pipeline, the transcription
/// (`KeyboardSpeech`) and `keyboard-dictation.json`. The decisions are the machine's.
@MainActor
final class KeyboardLocalDictation {
    /// What it needs from the dictation client.
    struct Hooks {
        /// The view the capture's web view is added to while it runs.
        var container: () -> UIView?
        /// A freshly read status shows the host owning the microphone (`KeyboardDictationRoute.hostOwnsMicrophone`).
        var hostOwnsMicrophone: () -> Bool
        /// The text rules' options, as the host uses them, from the shared settings.
        var ruleOptions: () -> TextRuleOptions
        /// Nothing was heard: go on as a host tap would, if the keyboard still shows the tap's field (its identity given).
        var handToHost: (UUID) -> Void
        /// "No speech detected".
        var noSpeech: () -> Void
        /// A chunk's level, for the wave.
        var level: (Float) -> Void
        /// The mode or the waiting text may have changed.
        var changed: () -> Void
    }

    /// A random id of this keyboard process, in memory only, naming nothing (the record's `processID`).
    static let processID = UUID()

    private let store: SharedDictationStore
    private let speech: KeyboardSpeech
    /// Identifies this controller to the shared `KeyboardSpeech` (never reused across deallocations).
    private let speechOwner = UUID()
    private let hooks: Hooks
    /// Nil in the keyboard, which takes the page for "Use iPhone microphone" at each tap; a verification harness, never
    /// the keyboard, passes a synthetic source.
    private let capturePageOverride: String?
    /// The page the current attempt's capture loads, chosen at its tap.
    private var capturePage = CapturePage.html
    private var machine = KeyboardDictationMachine()
    private var capture: WebAudioCapture?
    /// The held microphone (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Capture, Held microphone): a capture
    /// opened before the tap, posting nothing until the tap's dictation takes it. Its token names it to its own grants.
    private var heldCapture: WebAudioCapture?
    private var heldToken: UUID?
    /// Warm standby (Capture, Warm standby): a preloaded `WKWebView` with no microphone open, taken at the tap (or
    /// promoted to a hold when Bluetooth headphones appear).
    private var standbyCapture: WebAudioCapture?
    private var standbyToken: UUID?
    /// The current dictation's capture is the held one it took at its tap, so it may give it back at its stop.
    private var captureTookHold = false
    /// The current dictation's capture came from a held or standby web view: if it fails before any audio arrives,
    /// retry once with a fresh web view for the same attempt.
    private var captureTookPrewarmed = false
    /// A held capture reported something since the keyboard appeared: no holding again until it next appears.
    private(set) var heldCaptureReported = false
    /// A standby web view failed or was released on a memory warning since the keyboard appeared.
    private(set) var standbyUnavailable = false
    private var pipeline: KeyboardAudioPipeline?
    private var transcription: KeyboardTranscription?
    private var timer: Timer?
    /// The last attempt's record, as this keyboard last wrote it, with its monotonic tap and stop.
    private var record: KeyboardDictationRecord?
    private var tappedAt: TimeInterval = 0
    private var stoppedAt: TimeInterval?
    private var schedule = KeyboardDictationRecordSchedule()

    init(store: SharedDictationStore, modelDirectory: URL, hooks: Hooks, capturePage: String? = nil) {
        self.store = store
        capturePageOverride = capturePage
        speech = KeyboardSpeech.shared(for: modelDirectory)
        self.hooks = hooks
    }

    deinit {
        let speech = self.speech
        let owner = self.speechOwner
        let transcription = self.transcription
        Task { @MainActor in
            if let transcription {
                speech.attemptEnding(after: transcription.cancel(), owner: owner)
            }
            speech.relinquish(owner: owner)
        }
    }

    private static var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    var isRunning: Bool { machine.isRunning }
    /// The held microphone is open.
    var isHolding: Bool { heldCapture != nil }
    /// When a dictation's capture last closed, on the monotonic clock; nil if none has.
    private(set) var captureClosedAt: TimeInterval?
    /// A dictation's capture is open: it is starting or recording.
    var isCapturing: Bool { machine.isCaptureOpen }
    var runningAttemptID: UUID? { machine.runningAttemptID }
    var lastEndedCaptureUnavailable: Bool { machine.lastEndedCaptureUnavailable }
    /// The top row's mode for it, or nil when the host's applies.
    var mode: KeyboardMode? { machine.mode(at: Self.now, wallNow: Date()) }
    /// The unbound text the chip may offer.
    var offeredText: DictationResult? { machine.offeredText }
    /// The oldest bound text still fresh: the next to insert, then taken by its id (`takeBoundText(_:)`).
    var nextBoundText: DictationResult? { machine.boundText(at: Self.now) }

    // MARK: Inputs

    /// `useBuiltInMicrophone`: the shared setting, read at this tap (ARCHITECTURE.md, "In-keyboard dictation
    /// (experiment)", Capture).
    func start(documentID: UUID?, useBuiltInMicrophone: Bool) {
        capturePage = capturePageOverride ?? CapturePage.page(useBuiltInMicrophone: useBuiltInMicrophone)
        handle(.tap(attempt: UUID(), documentID: documentID))
    }

    /// Stop on the attempt the bar showed. Returns whether the machine took it, after judging the clock: it sealed the
    /// recording, or cancelled an attempt that had heard nothing.
    @discardableResult
    func stop(_ attemptID: UUID) -> Bool {
        let effects = handle(.stop(attempt: attemptID))
        return effects.contains(.seal(attemptID)) || effects.contains(.outcome(.cancelled, attemptID))
    }

    func cancel(_ attemptID: UUID) { handle(.cancel(attempt: attemptID)) }

    /// Opens or closes the held microphone, as `KeyboardMicrophoneHold.shouldHold` judged at this pass. Never while a
    /// dictation's capture is open, and never with a harness's page. Promotes an open standby web view when available.
    func hold(_ shouldHold: Bool) {
        guard shouldHold, !machine.isCaptureOpen, !heldCaptureReported, capturePageOverride == nil else { return releaseHold() }
        guard heldCapture == nil else { return }
        let token = UUID()
        let handlers = heldHandlers(token)
        if let standby = standbyCapture, standby.isOpen {
            standbyCapture = nil
            standbyToken = nil
            heldCapture = standby
            heldToken = token
            standby.handOver(script: CapturePage.holdBuiltInScript, mayGrantMicrophone: handlers.mayGrantMicrophone,
                             onMessage: handlers.onMessage)
            return
        }
        releaseStandby()
        guard let container = hooks.container() else { return }
        let held = WebAudioCapture(page: CapturePage.heldMicrophoneHTML, mayGrantMicrophone: handlers.mayGrantMicrophone,
                                   onMessage: handlers.onMessage)
        heldCapture = held
        heldToken = token
        held.open(in: container)
    }

    /// Opens or closes the warm standby web view (no microphone open), as `KeyboardMicrophoneHold.shouldWarmStandby`
    /// judged at this pass. Never while a dictation is running or a Bluetooth hold is open, and never with a harness's
    /// page.
    func warmStandby(_ shouldWarm: Bool) {
        guard shouldWarm, !machine.isRunning, heldCapture == nil, !standbyUnavailable, capturePageOverride == nil else {
            return releaseStandby()
        }
        guard standbyCapture == nil, let container = hooks.container() else { return }
        let token = UUID()
        let standby = WebAudioCapture(page: CapturePage.standbyHTML, mayGrantMicrophone: { false }) { [weak self] _ in
            guard let self, standbyToken == token else { return }
            standbyUnavailable = true
            releaseStandby()
        }
        standbyCapture = standby
        standbyToken = token
        standby.open(in: container)
    }

    /// A held capture's grants and messages, under its token.
    private func heldHandlers(_ token: UUID)
        -> (mayGrantMicrophone: () -> Bool, onMessage: (CaptureMessageReader.Message) -> Void) {
        ({ [weak self] in
            guard let self else { return false }
            return heldToken == token && !machine.isCaptureOpen && !hooks.hostOwnsMicrophone()
        }, { [weak self] message in
            // Held, the page posts no audio, beyond what it posted before a dictation gave it back, which goes;
            // anything else it reports ends the hold until the keyboard next appears.
            guard let self, heldToken == token else { return }
            if case .audio = message { return }
            heldCaptureReported = true
            releaseHold()
        })
    }

    /// The dictation that took the held capture stopped recording: the hold takes it back, so the next tap records at
    /// once, and the next pass judges it as an open hold. No capture closed, so the reopen delay does not apply. False
    /// if it cannot be held again; the caller then closes it.
    private func giveCaptureBack() -> Bool {
        guard captureTookHold, let capture, capture.isOpen, heldCapture == nil, !heldCaptureReported,
              capturePageOverride == nil else { return false }
        let token = UUID()
        let handlers = heldHandlers(token)
        heldCapture = capture
        heldToken = token
        guard capture.hold(mayGrantMicrophone: handlers.mayGrantMicrophone, onMessage: handlers.onMessage) else {
            heldCapture = nil
            heldToken = nil
            return false
        }
        self.capture = nil
        captureTookHold = false
        captureTookPrewarmed = false
        return true
    }

    private func releaseHold() {
        heldCapture?.close()
        heldCapture = nil
        heldToken = nil
    }

    private func releaseStandby() {
        standbyCapture?.close()
        standbyCapture = nil
        standbyToken = nil
    }

    /// The keyboard is hiding: the dictation ends, its text goes, and the shared engine is released once its work has
    /// ended if no other controller holds it.
    func hide() {
        releaseHold()
        releaseStandby()
        heldCaptureReported = false
        standbyUnavailable = false
        handle(.hide)
        timer?.invalidate()
        timer = nil
        speech.relinquish(owner: speechOwner)
    }

    func focus(_ documentID: UUID?) { handle(.focus(documentID: documentID)) }

    func hostOwnsMicrophone() { handle(.hostOwnsMicrophone) }

    /// A memory warning always releases any idle standby web view and any held Bluetooth capture (suppressing both
    /// until the keyboard next appears); while a dictation runs it is counted and does not end the dictation,
    /// otherwise the shared engine is released if no other controller is running a dictation.
    func memoryWarning() {
        standbyUnavailable = true
        releaseStandby()
        heldCaptureReported = true
        releaseHold()
        guard machine.isRunning, var record else { return speech.releaseIfIdle() }
        record.memoryWarnings = (record.memoryWarnings ?? 0) + 1
        self.record = record
        schedule.figuresChanged()
        writeIfDue()
    }

    /// The bound text of `attemptID`, for insertion now: taken at most once, and never past `resultTTL`.
    func takeBoundText(_ attemptID: UUID) -> DictationResult? {
        defer { scheduleTimer() }
        return machine.takeBoundText(attemptID, at: Self.now)
    }

    /// The chip's text, if it still waits under the id the chip showed.
    func takeOfferedText(_ attemptID: UUID) -> DictationResult? {
        defer { scheduleTimer() }
        return machine.takeOfferedText(attemptID, at: Self.now)
    }

    /// The host owns the microphone as a text would be delivered: it is dropped, never inserted.
    func dropText(_ attemptID: UUID) {
        for effect in machine.dropText(attemptID) { apply(effect) }
        scheduleTimer()
        hooks.changed()
    }

    /// The text of `attemptID` went into the field.
    func inserted(_ attemptID: UUID) {
        let now = Self.now
        guard record?.attemptID == attemptID else { return }
        if let stoppedAt { record?.stopToInsertionMilliseconds = (now - stoppedAt) * 1_000 }
        reach(.inserted, at: now)
    }

    // MARK: The machine

    @discardableResult
    private func handle(_ event: KeyboardDictationMachine.Event) -> [KeyboardDictationMachine.Effect] {
        let effects = machine.handle(event, at: Self.now)
        for effect in effects { apply(effect) }
        scheduleTimer()
        if !effects.isEmpty || event == .tick { hooks.changed() }
        return effects
    }

    private func apply(_ effect: KeyboardDictationMachine.Effect) {
        let now = Self.now
        switch effect {
        case .step(let step, let id):
            if step == .tapped { begin(id, at: now) }
            guard record?.attemptID == id else { return }
            if step == .stopped { stoppedAt = now }
            if step == .transcribed, let stoppedAt { record?.stopToTextMilliseconds = (now - stoppedAt) * 1_000 }
            reach(step, at: now)
        case .outcome(let outcome, let id):
            guard record?.attemptID == id else { return }
            record?.end(outcome, milliseconds: (now - tappedAt) * 1_000, memory: KeyboardMemory.sample())
            write()
        case .openCapture(let id):
            openCapture(id)
        case .reopenCapture(let id):
            reopenCapture(id)
        case .loadModel(let id):
            loadModel(id)
        case .seal:
            if !giveCaptureBack() { closeCapture() }
            pipeline?.seal()
        case .tearDown:
            tearDown()
        case .handToHost(let documentID):
            hooks.handToHost(documentID)
        case .noSpeech:
            hooks.noSpeech()
        }
    }

    /// The tap: a new record, with a new attempt id, over the last one.
    private func begin(_ id: UUID, at now: TimeInterval) {
        tappedAt = now
        stoppedAt = nil
        schedule = KeyboardDictationRecordSchedule()
        record = KeyboardDictationRecord(attemptID: id, processID: Self.processID, tappedAt: Date(),
                                         iosVersion: UIDevice.current.systemVersion, warm: speech.isWarm)
    }

    private func openCapture(_ id: UUID) {
        // Its reports come on the main queue, in order.
        let pipeline = KeyboardAudioPipeline { [weak self] report in
            MainActor.assumeIsolated { self?.piped(report, for: id) }
        }
        self.pipeline = pipeline
        let handlers = attemptHandlers(id)
        // The held microphone chose the iPhone's as the built-in page would: the tap's dictation takes it and records
        // from now on (from when its page has loaded).
        if let held = heldCapture, held.isOpen, capturePage == CapturePage.builtInMicrophoneHTML {
            heldCapture = nil
            heldToken = nil
            releaseStandby()
            held.handOver(script: CapturePage.recordScript, mayGrantMicrophone: handlers.mayGrantMicrophone,
                          onMessage: handlers.onMessage)
            capture = held
            captureTookHold = true
            captureTookPrewarmed = true
            return
        }
        // Otherwise take the warm standby web view when one is open, skipping web-view creation and load latency.
        if let standby = standbyCapture, standby.isOpen, capturePageOverride == nil {
            standbyCapture = nil
            standbyToken = nil
            releaseHold()
            let script = CapturePage.startScript(useBuiltInMicrophone: capturePage == CapturePage.builtInMicrophoneHTML)
            standby.handOver(script: script, mayGrantMicrophone: handlers.mayGrantMicrophone, onMessage: handlers.onMessage)
            capture = standby
            captureTookHold = false
            captureTookPrewarmed = true
            return
        }
        releaseHold()
        releaseStandby()
        captureTookHold = false
        captureTookPrewarmed = false
        guard openFreshCapture(handlers: handlers) else {
            DispatchQueue.main.async { [weak self] in self?.handle(.captureFailed(attempt: id)) }
            return
        }
    }

    private func attemptHandlers(_ id: UUID)
        -> (mayGrantMicrophone: () -> Bool, onMessage: (CaptureMessageReader.Message) -> Void) {
        ({ [weak self] in
            guard let self else { return false }
            return machine.runningAttemptID == id && machine.isCaptureOpen && !hooks.hostOwnsMicrophone()
        }, { [weak self] message in self?.received(message, for: id) })
    }

    private func openFreshCapture(
        handlers: (mayGrantMicrophone: () -> Bool, onMessage: (CaptureMessageReader.Message) -> Void)
    ) -> Bool {
        let capture = WebAudioCapture(page: capturePage, mayGrantMicrophone: handlers.mayGrantMicrophone,
                                      onMessage: handlers.onMessage)
        self.capture = capture
        guard let container = hooks.container() else {
            self.capture = nil
            return false
        }
        capture.open(in: container)
        return true
    }

    /// A held or standby web view failed or ended before any audio arrived: disable that warm path until the keyboard
    /// next appears and open one fresh web view for the same attempt.
    private func reopenCapture(_ id: UUID) {
        if captureTookHold {
            heldCaptureReported = true
        } else {
            standbyUnavailable = true
        }
        closeCapture()
        guard openFreshCapture(handlers: attemptHandlers(id)) else {
            DispatchQueue.main.async { [weak self] in self?.handle(.captureFailed(attempt: id)) }
            return
        }
    }

    private func loadModel(_ id: UUID) {
        guard let pipeline else { return }
        speech.beginAttempt(owner: speechOwner)
        let transcription = KeyboardTranscription(speech: speech, owner: speechOwner, pipeline: pipeline) { [weak self] report in
            self?.reported(report, for: id)
        }
        self.transcription = transcription
        transcription.start()
    }

    /// A message from the page, on the main thread, where the machine takes it at once; a chunk's samples are decoded,
    /// metered and converted off it, by the pipeline (`piped`).
    private func received(_ message: CaptureMessageReader.Message, for id: UUID) {
        guard machine.runningAttemptID == id, machine.isCaptureOpen else { return }
        switch message {
        case let .audio(chunk):
            // The machine judges the clock first: a chunk after the maximum duration or the audio gap finds capture
            // closed and is not kept.
            handle(.audio(attempt: id))
            guard machine.runningAttemptID == id, machine.isCaptureOpen else { return }
            guard let pipeline, pipeline.accept(chunk) else { handle(.captureFailed(attempt: id)); return }
        case .failed, .ended, .malformed:
            captureEnded(for: id)
        }
    }

    /// What the pipeline reports, in the order its chunks were accepted, on the main thread.
    private func piped(_ report: KeyboardAudioPipeline.Report, for id: UUID) {
        switch report {
        case let .heard(level, input):
            // The chunk was kept, even if Stop came since: the microphone it named counts.
            if let input, machine.runningAttemptID == id, record?.attemptID == id { record?.captureInput = input }
            if machine.runningAttemptID == id, machine.isCaptureOpen {
                handle(.level(attempt: id, level: level))
                if machine.runningAttemptID == id, machine.isCaptureOpen { hooks.level(level) }
            }
            converted(id)
        case .malformed:
            guard machine.runningAttemptID == id, machine.isCaptureOpen else { return }
            captureEnded(for: id)
        case let .sealed(seconds, rate, loudestDBFS, typicalDBFS):
            guard machine.runningAttemptID == id, record?.attemptID == id else { return }
            record?.audioSeconds = seconds
            record?.captureSampleRate = rate
            record?.inputLoudestDBFS = loudestDBFS
            record?.inputTypicalDBFS = typicalDBFS
        }
    }

    /// The page could not capture, a track ended, or a message or chunk was malformed.
    private func captureEnded(for id: UUID) {
        if hooks.hostOwnsMicrophone() {
            handle(.hostOwnsMicrophone)
            return
        }
        handle(.captureFailed(attempt: id, mayRetry: captureTookPrewarmed))
    }

    /// A chunk was converted: the memory then, written at most once a second when it changed.
    private func converted(_ id: UUID) {
        guard machine.runningAttemptID == id, record?.attemptID == id else { return }
        if record?.note(KeyboardMemory.sample()) == true { schedule.figuresChanged() }
        writeIfDue()
    }

    private func reported(_ report: KeyboardTranscription.Report, for id: UUID) {
        guard machine.runningAttemptID == id else { return }
        switch report {
        case .modelLoading:
            handle(.modelLoading(attempt: id))
        case .modelReady(let milliseconds):
            record?.preparationMilliseconds = milliseconds
            handle(.modelReady(attempt: id))
        case .modelFailed:
            handle(.modelFailed(attempt: id))
        case .firstChunkDecoded:
            handle(.firstChunkDecoded(attempt: id))
        case .failed:
            handle(.transcriptionFailed(attempt: id))
        case .transcribed(let text, let source):
            // Checked again before the text is delivered: the host may have taken the microphone meanwhile.
            guard !hooks.hostOwnsMicrophone() else { handle(.hostOwnsMicrophone); return }
            if let transcription {
                speech.attemptEnding(after: transcription.ended(), owner: speechOwner)
            } else {
                speech.endAttempt(owner: speechOwner)
            }
            transcription = nil
            pipeline = nil
            record?.textSource = source
            let processed = DictationRules.process(text, options: hooks.ruleOptions(), promptStyle: false)
            let result = DictationResult(requestID: id, hostRunID: Self.processID, text: processed.text,
                                         pressEnter: processed.pressEnter, createdAt: Date())
            handle(.transcribed(attempt: id, result: result))
        }
    }

    /// Every end: capture torn down at once, the recording dropped, the transcription cancelled.
    private func tearDown() {
        closeCapture()
        pipeline?.cancel()
        pipeline = nil
        if let transcription {
            speech.attemptEnding(after: transcription.cancel(), owner: speechOwner)
        } else {
            speech.endAttempt(owner: speechOwner)
        }
        transcription = nil
    }

    private func closeCapture() {
        guard let capture else { return }
        capture.close()
        self.capture = nil
        captureTookHold = false
        captureTookPrewarmed = false
        captureClosedAt = Self.now
    }

    // MARK: The record

    private func reach(_ step: KeyboardDictationRecord.Step, at now: TimeInterval) {
        record?.reach(step, milliseconds: (now - tappedAt) * 1_000, memory: KeyboardMemory.sample())
        if step == .tapped {
            // Only the tap starts a record; a failed write does not affect the dictation.
            if let record { try? store.writeKeyboardDictation(record) }
            schedule.wrote(at: now)
        } else {
            write()
        }
    }

    /// Every write after the tap's replaces the record only while it is still this attempt's and not abandoned.
    private func write() {
        guard let record else { return }
        store.replaceKeyboardDictation(record)
        schedule.wrote(at: Self.now)
    }

    private func writeIfDue() {
        guard machine.phase == .recording, schedule.isDue(at: Self.now), let record else { return }
        store.replaceKeyboardDictation(record)
    }

    // MARK: The clock

    private func scheduleTimer() {
        timer?.invalidate()
        timer = nil
        guard let deadline = machine.nextDeadline else { return }
        timer = Timer.mainLoop(after: max(deadline - Self.now, 0) + 0.01) { [weak self] _ in
            self?.handle(.tick)
        }
    }
}
#endif
