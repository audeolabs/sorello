import Foundation

/// What a voice sample's capture reports, on main.
enum VoiceSampleCaptureReport: Equatable, Sendable {
    /// From the capture thread's pipeline.
    case event(CaptureEvent)
    /// The input was lost: an interruption or a media services reset.
    case inputLost
    /// Engine `generation` stopped or its configuration changed, within a surviving audio session.
    case engineFailed(generation: UInt64)
}

/// "Find strength": one sentence from the microphone, at most `maxDuration`, kept in memory only
/// (invariant 1). It has its own capture and `DictationSampleBuffer`, so it runs only while no dictation
/// session holds the microphone, and only in the foreground. The app makes the capture on the microphone
/// (`VoiceSampleRecorder()`); tests pass a fake capture and fire the timeouts themselves.
///
/// Every report, timeout and restart completion names the recording it belongs to (its capture, or the buffer's
/// generation) and changes nothing unless that recording is still the current one.
@MainActor
final class VoiceSampleRecorder {
    static let maxDuration: TimeInterval = 15
    /// How long `finish()` waits for audio captured before Done that is still in flight.
    static let tailTimeout: TimeInterval = 0.5

    /// Makes the capture for one recording over `buffer`, with the input choice applied. It reports through
    /// `report` on main.
    typealias MakeCapture = @MainActor (_ buffer: DictationSampleBuffer, _ useBuiltInMicrophone: Bool,
                                        _ report: @escaping @MainActor @Sendable (VoiceSampleCaptureReport) -> Void)
        -> HostCapture
    /// Runs `body` on main once `interval` has passed, never before it returns, unless the returned closure cancels
    /// it first.
    typealias ScheduleTimeout = @MainActor (_ interval: TimeInterval, _ body: @escaping @MainActor @Sendable () -> Void)
        -> @MainActor () -> Void

    /// The duration cap was reached: the owner should call `finish()`.
    var onLimit: (@MainActor () -> Void)?
    /// The input was lost (interruption, media reset, an engine that cannot restart): the recording is
    /// discarded.
    var onInterrupted: (@MainActor () -> Void)?

    /// One recording, from the buffer's `begin` until `finish()` collects it or it is discarded.
    private struct Recording {
        let capture: HostCapture
        let requestID: UUID
        /// The buffer's generation for it, which its capture events carry.
        let generation: UInt64
        /// Numbers each engine restart, so only the latest one's report counts.
        var restarts = 0
    }

    /// `finish()` waiting for a closing recording's tail. Its tail report, its own timeout or a cancel ends it.
    private struct TailWait {
        let waiter: CheckedContinuation<Void, Never>
        let cancelTimeout: @MainActor () -> Void
    }

    private enum State {
        case idle
        /// The microphone is starting. Held, so a `cancel()` meanwhile stops it.
        case starting(HostCapture)
        case recording(Recording)
        /// `finish()` closed the recording and collects it once the tail has arrived. `tail` is the wait, nil once it
        /// is over or when there was nothing to wait for.
        case closingTail(Recording, tail: TailWait?)
    }

    private let buffer = DictationSampleBuffer(maxDuration: VoiceSampleRecorder.maxDuration)
    private let makeCapture: MakeCapture
    private let scheduleTimeout: ScheduleTimeout
    private var state = State.idle

    init(makeCapture: @escaping MakeCapture, scheduleTimeout: @escaping ScheduleTimeout) {
        self.makeCapture = makeCapture
        self.scheduleTimeout = scheduleTimeout
    }

    var level: Float { buffer.level }

    /// Returns once the microphone runs and the recording has begun; throws if it could not start, or if `cancel()`
    /// came first.
    func start(useBuiltInMicrophone: Bool) async throws {
        cancel()
        // Each capture's reports count only while it is the current one: an earlier capture's engine numbers repeat.
        let source = ReportSource()
        let capture = makeCapture(buffer, useBuiltInMicrophone) { [weak self] report in
            guard let self, let sender = source.capture, sender === self.capture else { return }
            self.handle(report)
        }
        source.capture = capture
        state = .starting(capture)
        let running = await withCheckedContinuation { continuation in
            capture.start { continuation.resume(returning: $0) }
        }
        guard case .starting(let current) = state, current === capture else { throw StartFailure() }
        // An engine that stopped while it started (a configuration change, reported before the start was) never
        // records: this recording has no supervision to rebuild it.
        guard running, capture.isRunning else {
            end()
            throw StartFailure()
        }
        let id = UUID()
        let generation = buffer.begin(requestID: id)
        capture.recordingBoundary()
        state = .recording(Recording(capture: capture, requestID: id, generation: generation))
    }

    /// Stops at the current capture time and returns the samples once the tail has arrived, or nil when
    /// nothing is recording.
    func finish() async -> [Float]? {
        guard case .recording(let recording) = state, buffer.close(requestID: recording.requestID) else { return nil }
        state = .closingTail(recording, tail: nil)
        if !buffer.hasReachedLimit, recording.capture.isRunning {
            let generation = recording.generation
            await withCheckedContinuation { waiter in
                let cancelTimeout = scheduleTimeout(Self.tailTimeout) { [weak self] in self?.endTailWait(generation) }
                state = .closingTail(recording, tail: TailWait(waiter: waiter, cancelTimeout: cancelTimeout))
            }
        }
        // A cancel, or a start, during the wait has already discarded everything.
        guard case .closingTail(let closing, _) = state, closing.generation == recording.generation else { return nil }
        let samples = buffer.finish(requestID: recording.requestID)
        end()
        return samples
    }

    /// Discards the recording and releases the microphone. Idempotent.
    func cancel() {
        buffer.cancelAll()
        end()
    }

    /// Back to idle: releases the microphone and ends a tail wait.
    private func end() {
        let ended = state
        state = .idle
        switch ended {
        case .idle:
            break
        case .starting(let capture):
            release(capture)
        case .recording(let recording):
            release(recording.capture)
        case .closingTail(let recording, let tail):
            release(recording.capture)
            tail?.cancelTimeout()
            tail?.waiter.resume()
        }
    }

    private func release(_ capture: HostCapture) {
        capture.recordingBoundary()
        capture.stop()
    }

    /// The capture starting or recording, nil while idle.
    private var capture: HostCapture? {
        switch state {
        case .starting(let capture): capture
        case .recording(let recording), .closingTail(let recording, _): recording.capture
        case .idle: nil
        }
    }

    /// The recording begun and not yet collected or discarded.
    private var recording: Recording? {
        switch state {
        case .recording(let recording), .closingTail(let recording, _): recording
        case .idle, .starting: nil
        }
    }

    /// Recording `generation`'s tail arrived, or its timeout passed. Anything else's (an earlier recording's
    /// timeout or report) changes nothing.
    private func endTailWait(_ generation: UInt64) {
        guard case .closingTail(let recording, let tail?) = state, recording.generation == generation else { return }
        state = .closingTail(recording, tail: nil)
        tail.cancelTimeout()
        tail.waiter.resume()
    }

    private func handle(_ report: VoiceSampleCaptureReport) {
        switch report {
        case .event(let event): handle(event)
        case .inputLost: interrupted()
        case .engineFailed(let generation): engineFailed(generation)
        }
    }

    private func handle(_ event: CaptureEvent) {
        switch event {
        case .reachedLimit(let generation) where generation == recording?.generation:
            onLimit?()
        case .tailComplete(let generation):
            endTailWait(generation)
        case .conversionFailed(let generation, _) where generation == recording?.generation:
            interrupted()
        default:
            break
        }
    }

    /// A configuration change in the foreground: one new engine inside the same audio session, as the
    /// session core does; if that fails, the recording ends.
    private func engineFailed(_ engineGeneration: UInt64) {
        guard var recording, engineGeneration == recording.capture.engineGeneration else { return }
        recording.restarts &+= 1
        switch state {
        case .recording: state = .recording(recording)
        case .closingTail(_, let tail): state = .closingTail(recording, tail: tail)
        case .idle, .starting: return
        }
        let capture = recording.capture
        let restart = recording.restarts
        capture.restart { [weak self] running in
            // A later restart replaced this one, which then reports false: only the latest one's failure counts.
            guard !running, let self, let current = self.recording, current.capture === capture,
                  current.restarts == restart else { return }
            self.interrupted()
        }
    }

    /// While the microphone starts too: its report then says it failed.
    private func interrupted() {
        if case .idle = state { return }
        cancel()
        onInterrupted?()
    }

    private struct StartFailure: Error {}

    /// Names the capture a report closure belongs to, which exists only once the closure has been handed over.
    @MainActor
    private final class ReportSource {
        weak var capture: HostCapture?
    }
}
