import DictationCore
import Foundation
import Synchronization

/// "Only My Voice" in front of the dictation engine. The activation is read once a stream; when isolation is off or
/// no session can be made (not enrolled, models not loaded), the inner engine's own stream is returned untouched.
/// Otherwise the audio goes through the session while it is recorded, and the inner engine hears only what the
/// session keeps. A suppressed dictation returns empty text without running speech recognition. `onReport` hears
/// every isolated dictation that returns text, suppressed ones included, stamped with the activation's dictation; it
/// hears none that is cancelled or whose speech recognition fails.
public final class VoiceIsolatingSpeechEngine: SpeechTranscribing {
    private let inner: any SpeechTranscribing
    private let activation: @Sendable () -> VoiceIsolationActivation
    private let sessionFactory: @Sendable (String, Bool) -> (any VoiceIsolationChunkSession)?
    private let onReport: @Sendable (VoiceIsolationReport) -> Void

    /// `sessionFactory(micID, separateOverlaps)` returns nil when isolation cannot run for this dictation.
    public init(inner: any SpeechTranscribing, activation: @escaping @Sendable () -> VoiceIsolationActivation,
                sessionFactory: @escaping @Sendable (String, Bool) -> (any VoiceIsolationChunkSession)?,
                onReport: @escaping @Sendable (VoiceIsolationReport) -> Void) {
        self.inner = inner
        self.activation = activation
        self.sessionFactory = sessionFactory
        self.onReport = onReport
    }

    public func prepare() async { await inner.prepare() }
    public func readiness() -> AsyncStream<EngineReadiness> { inner.readiness() }

    public func openStream(_ options: SpeechStreamOptions) -> any SpeechStreaming {
        let current = activation()
        guard current.isEnabled, let session = sessionFactory(current.micID, current.separateOverlaps) else {
            return inner.openStream(options)
        }
        return IsolatingStream(inner: inner.openStream(options), session: session, dictationID: current.dictationID,
                               onReport: onReport)
    }
}

/// One isolated dictation. `append` queues samples for a single task that hands them to the session in order and
/// passes on what the session has settled, so `append` never waits on Core ML.
final class IsolatingStream: SpeechStreaming {
    let progress: AsyncStream<SpeechProgress>?
    private let inner: any SpeechStreaming
    private let session: any VoiceIsolationChunkSession
    private let dictationID: DictationID?
    private let onReport: @Sendable (VoiceIsolationReport) -> Void
    private let audio: AsyncStream<[Float]>.Continuation
    private let pump: Task<Void, Never>

    private enum Phase { case recording, finishing, cancelled, done }

    private struct State {
        var phase = Phase.recording
        var waiter: CheckedContinuation<SpeechResult, any Error>?
    }

    private let state = Mutex(State())

    init(inner: any SpeechStreaming, session: any VoiceIsolationChunkSession, dictationID: DictationID?,
         onReport: @escaping @Sendable (VoiceIsolationReport) -> Void) {
        self.inner = inner
        self.session = session
        self.dictationID = dictationID
        self.onReport = onReport
        progress = inner.progress
        let (chunks, continuation) = AsyncStream<[Float]>.makeStream()
        audio = continuation
        pump = Task {
            for await chunk in chunks {
                if Task.isCancelled { break }
                let settled = await session.appendAndDrain(chunk)
                if !settled.isEmpty, !Task.isCancelled { inner.append(settled) }
            }
        }
    }

    deinit {
        // Dropped without `finish` or `cancel`: let nothing run on.
        if state.withLock({ $0.phase == .recording }) { stop() }
    }

    func append(_ samples: [Float]) {
        guard !samples.isEmpty else { return }
        // Yielded under the lock, so the queue keeps the order of the calls and nothing follows the end.
        state.withLock { if $0.phase == .recording { audio.yield(samples) } }
    }

    func finish() async throws -> SpeechResult {
        let accepted = state.withLock { state in
            guard state.phase == .recording else { return false }
            state.phase = .finishing
            audio.finish()
            return true
        }
        guard accepted else { throw SpeechFailure.cancelled }
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                let waiting = state.withLock { state in
                    guard state.phase == .finishing else { return false }
                    state.waiter = continuation
                    return true
                }
                guard waiting else { return continuation.resume(throwing: SpeechFailure.cancelled) }
                Task { await self.complete() }
            }
        } onCancel: {
            cancel()
        }
    }

    func cancel() {
        let (first, waiter) = state.withLock { state -> (Bool, CheckedContinuation<SpeechResult, any Error>?) in
            guard state.phase == .recording || state.phase == .finishing else { return (false, nil) }
            state.phase = .cancelled
            defer { state.waiter = nil }
            return (true, state.waiter)
        }
        guard first else { return }
        stop()
        waiter?.resume(throwing: SpeechFailure.cancelled)
    }

    private func stop() {
        audio.finish()
        pump.cancel()
        inner.cancel()
        let session = session
        Task { await session.cancel() }
    }

    /// Lets the session hear the last samples and hands the inner engine only what it has not heard yet. The
    /// whole-recording report, when deferred, is built after the text is returned.
    private func complete() async {
        await pump.value
        guard isFinishing else { return }
        let finished = await session.finish()
        guard isFinishing else { return }
        let result: Result<SpeechResult, any Error>
        if case .suppressed = finished.decision {
            inner.cancel()
            result = .success(SpeechResult(text: ""))
        } else {
            if !finished.tailSamples.isEmpty { inner.append(finished.tailSamples) }
            do { result = .success(try await inner.finish()) } catch { result = .failure(error) }
        }
        let waiter = state.withLock { state -> CheckedContinuation<SpeechResult, any Error>? in
            guard state.phase == .finishing else { return nil }
            state.phase = .done
            defer { state.waiter = nil }
            return state.waiter
        }
        guard let waiter else { return }
        guard case .success = result else { return waiter.resume(with: result) }
        let dictationID = dictationID, onReport = onReport
        if var report = finished.immediateReport {
            report.dictationID = dictationID
            onReport(report)
        }
        waiter.resume(with: result)
        if finished.immediateReport == nil, let deferred = finished.deferredReport {
            Task.detached(priority: .utility) {
                var report = await deferred()
                report.dictationID = dictationID
                onReport(report)
            }
        }
    }

    private var isFinishing: Bool { state.withLock { $0.phase == .finishing } }
}
