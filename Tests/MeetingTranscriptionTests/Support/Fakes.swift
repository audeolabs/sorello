import DictationCore
import Foundation
import MeetingTranscription
import Synchronization
import Testing

// Fakes for the meeting's ports. Each records what was asked of it, and the ones whose answers take time let the test
// decide when, and how, they answer. `ManualClock`, `eventually` and `settle` mirror DictationCoreTests' own.

// MARK: - Clock

/// A clock that moves only when the test advances it.
final class ManualClock: SessionClock {
    private struct Sleeper {
        let id: UInt64
        let deadline: TimeInterval
        let continuation: CheckedContinuation<Void, any Error>
    }

    private struct State {
        var now: TimeInterval
        var nextID: UInt64 = 0
        var sleepers: [Sleeper] = []
        var cancelledBeforeSleeping: Set<UInt64> = []
    }

    private let state: Mutex<State>

    init(now: TimeInterval = 1000) { state = Mutex(State(now: now)) }

    var now: TimeInterval { state.withLock { $0.now } }

    /// How many sleepers are waiting.
    var sleepers: Int { state.withLock { $0.sleepers.count } }

    func sleep(for seconds: TimeInterval) async throws {
        let id = state.withLock { state in
            state.nextID += 1
            return state.nextID
        }
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
                let cancelled = state.withLock { state in
                    if state.cancelledBeforeSleeping.remove(id) != nil { return true }
                    state.sleepers.append(Sleeper(id: id, deadline: state.now + seconds, continuation: continuation))
                    return false
                }
                if cancelled { continuation.resume(throwing: CancellationError()) }
            }
        } onCancel: {
            let sleeper = state.withLock { state -> Sleeper? in
                guard let index = state.sleepers.firstIndex(where: { $0.id == id }) else {
                    state.cancelledBeforeSleeping.insert(id)
                    return nil
                }
                return state.sleepers.remove(at: index)
            }
            sleeper?.continuation.resume(throwing: CancellationError())
        }
    }

    /// Moves time forward and wakes every sleeper whose deadline has come, earliest first.
    func advance(by seconds: TimeInterval) {
        let due = state.withLock { state -> [Sleeper] in
            state.now += seconds
            let now = state.now
            let due = state.sleepers.filter { $0.deadline <= now }.sorted { $0.deadline < $1.deadline }
            state.sleepers.removeAll { $0.deadline <= now }
            return due
        }
        for sleeper in due { sleeper.continuation.resume() }
    }
}

// MARK: - Capture

/// Starts fake captures. By default a start succeeds at once; with `holdStarts` each start waits for the test.
final class FakeCapturing: MeetingAudioCapturing {
    private struct State {
        var holdStarts = false
        var failNext: MeetingCaptureFailure?
        var requests: [MeetingCaptureRequest] = []
        var captures: [FakeCapture] = []
        var waiting: [CheckedContinuation<FakeCapture, Never>] = []
    }

    private let state = Mutex(State())

    var holdStarts: Bool {
        get { state.withLock { $0.holdStarts } }
        set { state.withLock { $0.holdStarts = newValue } }
    }

    var requests: [MeetingCaptureRequest] { state.withLock { $0.requests } }
    var captures: [FakeCapture] { state.withLock { $0.captures } }
    var waitingStarts: Int { state.withLock { $0.waiting.count } }

    /// The next start throws this.
    func failNextStart(_ failure: MeetingCaptureFailure) { state.withLock { $0.failNext = failure } }

    func start(_ request: MeetingCaptureRequest) async throws(MeetingCaptureFailure) -> any MeetingAudioCapture {
        let immediate = state.withLock { state -> Result<FakeCapture, MeetingCaptureFailure>? in
            state.requests.append(request)
            if let failure = state.failNext {
                state.failNext = nil
                return .failure(failure)
            }
            guard !state.holdStarts else { return nil }
            let capture = FakeCapture()
            state.captures.append(capture)
            return .success(capture)
        }
        if let immediate { return try immediate.get() }
        return await withCheckedContinuation { continuation in state.withLock { $0.waiting.append(continuation) } }
    }

    /// Answers the oldest waiting start with a live capture. Like a real adapter that finished its work just as the
    /// caller was cancelled, it returns the capture even to a cancelled caller.
    func finishStart() -> FakeCapture? {
        let (continuation, capture) = state.withLock { state -> (CheckedContinuation<FakeCapture, Never>?, FakeCapture) in
            let capture = FakeCapture()
            guard !state.waiting.isEmpty else { return (nil, capture) }
            state.captures.append(capture)
            return (state.waiting.removeFirst(), capture)
        }
        guard let continuation else { return nil }
        continuation.resume(returning: capture)
        return capture
    }
}

/// One running fake capture. The test delivers audio; `stop` delivers the queued tail and finishes; `end` is the
/// capture stopping by itself.
final class FakeCapture: MeetingAudioCapture {
    private struct State {
        var stops = 0
        var finished = false
        var tail: [MeetingAudio] = []
    }

    let audio: AsyncStream<MeetingAudio>
    private let continuation: AsyncStream<MeetingAudio>.Continuation
    private let state = Mutex(State())

    init() { (audio, continuation) = AsyncStream<MeetingAudio>.makeStream() }

    var stops: Int { state.withLock { $0.stops } }
    /// The microphone and the stream were let go, by a stop.
    var isReleased: Bool { stops > 0 }

    /// Audio `stop` delivers before it finishes, like a converter's tail.
    func queueTail(_ audio: [MeetingAudio]) { state.withLock { $0.tail = audio } }

    func deliver(_ audio: MeetingAudio) {
        if !state.withLock({ $0.finished }) { continuation.yield(audio) }
    }

    /// Delivers each speaker's signal from `time` on in 0.1 s chunks, the speakers taking turns, as a real capture's
    /// buffers arrive.
    func play(me: Signal? = nil, them: Signal? = nil, from time: TimeInterval = 0) {
        let step = index(0.1)
        let longest = max(me?.samples.count ?? 0, them?.samples.count ?? 0)
        for start in stride(from: 0, to: longest, by: step) {
            for (speaker, signal) in [(MeetingSpeaker.me, me), (.them, them)] {
                guard let samples = signal?.samples, start < samples.count else { continue }
                deliver(MeetingAudio(speaker: speaker, samples: Array(samples[start..<min(start + step, samples.count)]),
                                     time: time + Double(start) / rate))
            }
        }
    }

    /// The capture stops by itself: its audio finishes without a stop.
    func end() {
        state.withLock { $0.finished = true }
        continuation.finish()
    }

    func stop() async {
        let tail = state.withLock { state -> [MeetingAudio] in
            state.stops += 1
            defer { state.tail = [] }
            if state.finished { return [] }
            state.finished = true
            return state.tail
        }
        for audio in tail { continuation.yield(audio) }
        continuation.finish()
    }
}

// MARK: - Speech

/// Transcribes turns with the text `answer` gives at once, or, when it gives nil, holds the call until the test
/// completes it. Records each call, and each call whose task was cancelled; a held call is not answered by its
/// cancellation, so a test can deliver a result that arrives anyway.
final class FakeSpeech: MeetingSpeech {
    struct Call: Equatable {
        var speaker: MeetingSpeaker
        var samples: Int
    }

    private struct State {
        var calls: [Call] = []
        var cancelled = 0
        var waiting: [CheckedContinuation<Result<String, SpeechFailure>, Never>] = []
        var answer: @Sendable (MeetingSpeaker) -> Result<String, SpeechFailure>? = { speaker in
            .success(speaker == .me ? "Hello from me." : "Hello from them.")
        }
    }

    private let state = Mutex(State())

    var calls: [Call] { state.withLock { $0.calls } }
    var cancelled: Int { state.withLock { $0.cancelled } }
    var waiting: Int { state.withLock { $0.waiting.count } }

    /// What each call answers from now on; nil holds it.
    func answer(_ answer: @escaping @Sendable (MeetingSpeaker) -> Result<String, SpeechFailure>?) {
        state.withLock { $0.answer = answer }
    }

    /// Answers the oldest held call.
    func complete(_ result: Result<String, SpeechFailure>) {
        let next = state.withLock { $0.waiting.isEmpty ? nil : $0.waiting.removeFirst() }
        next?.resume(returning: result)
    }

    func transcribe(_ samples: [Float], speaker: MeetingSpeaker) async throws(SpeechFailure) -> String {
        let immediate = state.withLock { state in
            state.calls.append(Call(speaker: speaker, samples: samples.count))
            return state.answer(speaker)
        }
        if let immediate { return try immediate.get() }
        let result = await withTaskCancellationHandler {
            await withCheckedContinuation { continuation in state.withLock { $0.waiting.append(continuation) } }
        } onCancel: {
            state.withLock { $0.cancelled += 1 }
        }
        return try result.get()
    }
}

// MARK: - Waiting

/// Lets the runtime's tasks run until `condition` holds, or records an issue after two seconds of real time.
@MainActor
func eventually(_ what: String = "condition", sourceLocation: SourceLocation = #_sourceLocation,
                _ condition: @MainActor () -> Bool) async {
    let deadline = Date().addingTimeInterval(2)
    while !condition() {
        if Date() > deadline {
            Issue.record("timed out waiting for \(what)", sourceLocation: sourceLocation)
            return
        }
        await Task.yield()
        try? await Task.sleep(for: .milliseconds(1))
    }
}

/// Lets every task that can make progress do so, for checks that something did not happen.
@MainActor
func settle() async {
    for _ in 0..<50 {
        await Task.yield()
        try? await Task.sleep(for: .milliseconds(1))
    }
}
