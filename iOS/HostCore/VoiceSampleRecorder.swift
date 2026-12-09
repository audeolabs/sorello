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
    /// Runs `body` on main once `interval` has passed, unless the returned closure cancels it first.
    typealias ScheduleTimeout = @MainActor (_ interval: TimeInterval, _ body: @escaping @MainActor @Sendable () -> Void)
        -> @MainActor () -> Void

    /// The duration cap was reached: the owner should call `finish()`.
    var onLimit: (@MainActor () -> Void)?
    /// The input was lost (interruption, media reset, an engine that cannot restart): the recording is
    /// discarded.
    var onInterrupted: (@MainActor () -> Void)?

    private let buffer = DictationSampleBuffer(maxDuration: VoiceSampleRecorder.maxDuration)
    private let makeCapture: MakeCapture
    private let scheduleTimeout: ScheduleTimeout
    private var capture: HostCapture?
    private var requestID: UUID?
    private var generation: UInt64 = 0
    /// Numbers each engine restart, so only the latest one's report counts.
    private var restarts = 0
    private var tailWaiter: CheckedContinuation<Void, Never>?

    init(makeCapture: @escaping MakeCapture, scheduleTimeout: @escaping ScheduleTimeout) {
        self.makeCapture = makeCapture
        self.scheduleTimeout = scheduleTimeout
    }

    var level: Float { buffer.level }

    /// Returns once the microphone runs and the recording has begun; throws if it could not start, or if `cancel()`
    /// came first.
    func start(useBuiltInMicrophone: Bool) async throws {
        cancel()
        let capture = makeCapture(buffer, useBuiltInMicrophone) { [weak self] report in self?.handle(report) }
        // Held while it starts, so a `cancel()` meanwhile stops it.
        self.capture = capture
        let running = await withCheckedContinuation { continuation in
            capture.start { continuation.resume(returning: $0) }
        }
        guard self.capture === capture else { throw StartFailure() }
        // An engine that stopped while it started (a configuration change, reported before the start was) never
        // records: this recording has no supervision to rebuild it.
        guard running, capture.isRunning else {
            stopCapture()
            throw StartFailure()
        }
        let id = UUID()
        generation = buffer.begin(requestID: id)
        capture.recordingBoundary()
        requestID = id
    }

    /// Stops at the current capture time and returns the samples once the tail has arrived, or nil when
    /// nothing is recording.
    func finish() async -> [Float]? {
        guard let id = requestID, buffer.close(requestID: id) else { return nil }
        if !buffer.hasReachedLimit, capture?.isRunning == true {
            await withCheckedContinuation { continuation in
                tailWaiter = continuation
                _ = scheduleTimeout(Self.tailTimeout) { [weak self] in self?.resumeTailWaiter() }
            }
        }
        // A cancel during the wait has already discarded everything.
        guard requestID == id else { return nil }
        let samples = buffer.finish(requestID: id)
        stopCapture()
        return samples
    }

    /// Discards the recording and releases the microphone. Idempotent.
    func cancel() {
        buffer.cancelAll()
        stopCapture()
        resumeTailWaiter()
    }

    private func stopCapture() {
        requestID = nil
        guard let capture else { return }
        capture.recordingBoundary()
        capture.stop()
        self.capture = nil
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
        case .reachedLimit(let generation) where generation == self.generation && requestID != nil:
            onLimit?()
        case .tailComplete(let generation) where generation == self.generation:
            resumeTailWaiter()
        case .conversionFailed(let generation, _) where generation == self.generation && requestID != nil:
            interrupted()
        default:
            break
        }
    }

    /// A configuration change in the foreground: one new engine inside the same audio session, as the
    /// session core does; if that fails, the recording ends.
    private func engineFailed(_ engineGeneration: UInt64) {
        guard let capture, requestID != nil, engineGeneration == capture.engineGeneration else { return }
        restarts &+= 1
        let restart = restarts
        capture.restart { [weak self] running in
            // A later restart replaced this one, which then reports false: only the latest one's failure counts.
            guard !running, let self, self.capture === capture, self.restarts == restart else { return }
            self.interrupted()
        }
    }

    /// While the microphone starts too: its report then says it failed.
    private func interrupted() {
        guard capture != nil else { return }
        cancel()
        onInterrupted?()
    }

    private struct StartFailure: Error {}

    private func resumeTailWaiter() {
        tailWaiter?.resume()
        tailWaiter = nil
    }
}
