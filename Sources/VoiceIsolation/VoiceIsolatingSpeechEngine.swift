import DictationCore
import Foundation
import Synchronization

/// "Only My Voice" in front of the dictation engine. The activation is read once a stream; when isolation is off or
/// no session can be made (not enrolled, models not loaded), the inner engine's own stream is returned untouched.
/// Otherwise the audio goes through the session while it is recorded, and the inner engine hears only what the
/// session keeps. A suppressed dictation returns empty text without running speech recognition. `onReport` hears
/// every isolated dictation that returns text, suppressed ones included, stamped with the activation's dictation; it
/// hears none that is cancelled or whose speech recognition fails. Without `onReport` no report is delivered, and a
/// deferred one is never made.
public final class VoiceIsolatingSpeechEngine: SpeechTranscribing {
    private let inner: any SpeechTranscribing
    private let activation: @Sendable () -> VoiceIsolationActivation
    private let sessionFactory: @Sendable (String, Bool) -> (any VoiceIsolationChunkSession)?
    private let onReport: (@Sendable (VoiceIsolationReport) -> Void)?

    /// `sessionFactory(micID, separateOverlaps)` returns nil when isolation cannot run for this dictation. `onReport`
    /// nil wants no reports at all.
    public init(inner: any SpeechTranscribing, activation: @escaping @Sendable () -> VoiceIsolationActivation,
                sessionFactory: @escaping @Sendable (String, Bool) -> (any VoiceIsolationChunkSession)?,
                onReport: (@Sendable (VoiceIsolationReport) -> Void)?) {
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
    private let onReport: (@Sendable (VoiceIsolationReport) -> Void)?
    private let audio: AsyncStream<[Float]>.Continuation
    private let pump: Task<Void, Never>

    private enum Phase { case recording, finishing, cancelled, done }

    private let phase = Mutex(Phase.recording)

    init(inner: any SpeechStreaming, session: any VoiceIsolationChunkSession, dictationID: DictationID?,
         onReport: (@Sendable (VoiceIsolationReport) -> Void)?) {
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
        if phase.withLock({ $0 == .recording }) { stop() }
    }

    func append(_ samples: [Float]) {
        guard !samples.isEmpty else { return }
        // Yielded under the lock, so the queue keeps the order of the calls and nothing follows the end.
        phase.withLock { if $0 == .recording { audio.yield(samples) } }
    }

    func finish() async throws -> SpeechResult {
        let accepted = phase.withLock { phase in
            guard phase == .recording else { return false }
            phase = .finishing
            audio.finish()
            return true
        }
        guard accepted else { throw SpeechFailure.cancelled }
        return try await withTaskCancellationHandler {
            try await complete()
        } onCancel: {
            cancel()
        }
    }

    func cancel() {
        let first = phase.withLock { phase in
            guard phase == .recording || phase == .finishing else { return false }
            phase = .cancelled
            return true
        }
        if first { stop() }
    }

    private func stop() {
        audio.finish()
        pump.cancel()
        inner.cancel()
        let session = session
        Task { await session.cancel() }
    }

    /// Lets the session hear the last samples and hands the inner engine only what it has not heard yet. A `cancel`
    /// on the way makes it throw `cancelled`; a failure ends the stream as a result does, so a later `cancel` is a
    /// no-op. The whole-recording report, when deferred, is built off this task.
    private func complete() async throws -> SpeechResult {
        defer { phase.withLock { if $0 == .finishing { $0 = .done } } }
        await pump.value
        guard isFinishing else { throw SpeechFailure.cancelled }
        let finished = await session.finish()
        guard isFinishing else { throw SpeechFailure.cancelled }
        let result: SpeechResult
        if case .suppressed = finished.decision {
            inner.cancel()
            result = SpeechResult(text: "")
        } else {
            if !finished.tailSamples.isEmpty { inner.append(finished.tailSamples) }
            do { result = try await inner.finish() } catch { throw isFinishing ? error : SpeechFailure.cancelled }
        }
        let completed = phase.withLock { phase in
            guard phase == .finishing else { return false }
            phase = .done
            return true
        }
        guard completed else { throw SpeechFailure.cancelled }
        guard let onReport else { return result }
        let dictationID = dictationID
        let deliver: @Sendable (VoiceIsolationReport) -> Void = { report in
            var report = report
            report.dictationID = dictationID
            onReport(report)
        }
        switch finished.report {
        case .immediate(let report): deliver(report)
        case .deferred(let makeReport): Task.detached(priority: .utility) { deliver(await makeReport()) }
        case nil: break
        }
        return result
    }

    private var isFinishing: Bool { phase.withLock { $0 == .finishing } }
}
