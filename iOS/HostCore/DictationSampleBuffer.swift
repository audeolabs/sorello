import Foundation
import Synchronization

/// Collects 16 kHz mono samples for the one request that is recording. The audio tap appends from
/// its own thread for the whole session; anything it delivers while no request is recording is
/// dropped on the spot and never retained. One lock owns all sample mutation; whether a request is recording is
/// also published lock-free, so the tap's idle path takes no lock.
///
/// A voice note's recording keeps no samples (ARCHITECTURE.md, "Recording"): it feeds its stream, measures the level
/// and counts, and has no cap, so `finishRecording` hands back only the stream.
final class DictationSampleBuffer: @unchecked Sendable {
    enum AppendOutcome: Equatable, Sendable {
        case dropped
        /// The first samples of this recording: the request can move from starting to recording.
        case started(generation: UInt64)
        case accepted
        /// This append filled the buffer to `maxDuration` (reported once, taking precedence over
        /// `started`); later appends are dropped until the host finishes the request.
        case reachedLimit(generation: UInt64)
    }

    static let sampleRate: Double = 16_000

    let maxSampleCount: Int

    private let lock = NSLock()
    private var requestID: UUID?
    private var currentGeneration: UInt64 = 0
    /// The recording token, 0 while idle (generations start at 1). Written under the lock whenever `requestID` or
    /// `currentGeneration` changes, so a load that sees 0 is as current as a locked read.
    private let liveToken = Atomic<UInt64>(0)
    private var samples: [Float] = []
    /// Samples accepted for the recording, kept or not.
    private var count = 0
    /// False for a voice note's recording: nothing is kept and there is no cap.
    private var keepsSamples = true
    /// Fed every accepted sample of the recording, in order, under the lock; cancelled whenever the
    /// recording is discarded or replaced, and handed over with the samples by `finishRecording`.
    private var stream: SpeechStream?
    private var meter = LevelMeter()
    private let hostClock: @Sendable () -> UInt64
    private var beginHostTime: UInt64 = 0
    private var endHostTime: UInt64?

    /// `hostClock` is the capture clock (`mach_absolute_time`, the clock of `AVAudioTime.hostTime`); tests
    /// inject their own.
    init(maxDuration: TimeInterval = DictationProtocol.maxDictationDuration,
         hostClock: @escaping @Sendable () -> UInt64 = { mach_absolute_time() }) {
        maxSampleCount = max(0, Int(maxDuration * Self.sampleRate))
        self.hostClock = hostClock
    }

    /// The request being recorded, if any.
    var recordingRequestID: UUID? { locked { requestID } }

    /// Increases with every `begin`, so asynchronous completions can tell recordings apart.
    var generation: UInt64 { locked { currentGeneration } }

    /// The recording token: the current generation while a request is recording, nil while idle. Capture
    /// reads it before converting a buffer and hands it back to `append(_:token:)`, which drops the
    /// samples unless it still matches under the lock. Converted audio therefore never crosses a
    /// boundary, even when finish, cancel or begin runs during the conversion.
    var recordingToken: UInt64? {
        let token = liveToken.load(ordering: .acquiring)
        return token == 0 ? nil : token
    }

    /// The recording token with its capture-time boundaries, read in one step. Capture keeps only frames
    /// captured at or after `begin` and, once the recording is closing, before `end`.
    /// Lock-free while idle.
    var recordingWindow: RecordingWindow? {
        guard liveToken.load(ordering: .acquiring) != 0 else { return nil }
        return locked { requestID == nil ? nil : RecordingWindow(token: currentGeneration, begin: beginHostTime, end: endHostTime) }
    }

    var recordedDuration: TimeInterval { locked { Double(count) / Self.sampleRate } }

    var hasReachedLimit: Bool { locked { requestID != nil && keepsSamples && count >= maxSampleCount } }

    /// Normalized input level in 0...1 while recording, otherwise 0.
    var level: Float { locked { requestID == nil ? 0 : meter.level } }

    /// Starts accepting samples for `requestID`, discarding anything held for an earlier request. `stream`,
    /// if given, receives exactly the samples `finishRecording` will return. Without `keepsSamples` (a voice note) the
    /// stream receives every sample and nothing is kept or capped.
    @discardableResult
    func begin(requestID: UUID, stream: SpeechStream? = nil, keepsSamples: Bool = true) -> UInt64 {
        locked {
            reset()
            self.requestID = requestID
            self.stream = stream
            self.keepsSamples = keepsSamples
            currentGeneration += 1
            liveToken.store(currentGeneration, ordering: .releasing)
            beginHostTime = hostClock()
            if keepsSamples { samples.reserveCapacity(min(maxSampleCount, Int(30 * Self.sampleRate))) }
            return currentGeneration
        }
    }

    @discardableResult
    func append<Samples: Collection>(_ newSamples: Samples) -> AppendOutcome where Samples.Element == Float {
        let rms = LevelMeter.rms(of: newSamples)
        return locked {
            appendLocked(newSamples, rms: rms)
        }
    }

    /// Appends only if `token` (read from `recordingToken` before converting) still names the recording.
    @discardableResult
    func append<Samples: Collection>(_ newSamples: Samples, token: UInt64) -> AppendOutcome where Samples.Element == Float {
        guard liveToken.load(ordering: .acquiring) == token else { return .dropped }
        // Measured before taking the lock, which the main thread also takes.
        let rms = LevelMeter.rms(of: newSamples)
        return locked {
            guard requestID != nil, currentGeneration == token else { return .dropped }
            return appendLocked(newSamples, rms: rms)
        }
    }

    /// Marks the end of `requestID`'s audio at the current capture time. Appends still land, trimmed to
    /// frames captured before the end, until `finish` drains: audio captured just before the user stopped
    /// is still in flight. False, changing nothing, unless `requestID` is recording and not yet closing.
    @discardableResult
    func close(requestID: UUID) -> Bool {
        locked {
            guard self.requestID == requestID, endHostTime == nil else { return false }
            endHostTime = hostClock()
            return true
        }
    }

    /// Stops accepting and drains in one step, so no tap callback can append after the snapshot.
    /// Returns nil, changing nothing, unless `requestID` is the one recording.
    func finish(requestID: UUID) -> [Float]? {
        let audio = finishRecording(requestID: requestID)
        audio?.stream?.cancel()
        return audio?.samples
    }

    /// As `finish(requestID:)`, with the stream that was fed exactly the returned samples.
    func finishRecording(requestID: UUID) -> RecordedAudio? {
        locked {
            guard self.requestID == requestID else { return nil }
            let audio = RecordedAudio(samples: samples, stream: stream)
            stream = nil
            reset()
            return audio
        }
    }

    /// Discards the recording for `requestID`; returns false, changing nothing, for any other request.
    @discardableResult
    func cancel(requestID: UUID) -> Bool {
        locked {
            guard self.requestID == requestID else { return false }
            reset()
            return true
        }
    }

    /// Discards whatever is recording, for example when the session ends.
    func cancelAll() {
        locked { reset() }
    }

    /// `rms` is that of all of `newSamples`; only the append that reaches the cap measures again.
    private func appendLocked<Samples: Collection>(_ newSamples: Samples, rms: Float) -> AppendOutcome where Samples.Element == Float {
        guard requestID != nil, !newSamples.isEmpty, !keepsSamples || count < maxSampleCount else { return .dropped }
        let isFirst = count == 0
        let accepted: [Float]
        let acceptedRMS: Float
        if !keepsSamples || newSamples.count <= maxSampleCount - count {
            // The tap's own array, shared rather than copied.
            accepted = newSamples as? [Float] ?? Array(newSamples)
            acceptedRMS = rms
        } else {
            accepted = Array(newSamples.prefix(maxSampleCount - count))
            acceptedRMS = LevelMeter.rms(of: accepted)
        }
        if keepsSamples { samples.append(contentsOf: accepted) }
        count += accepted.count
        stream?.append(accepted)
        meter.update(rms: acceptedRMS, count: accepted.count)
        if keepsSamples, count >= maxSampleCount { return .reachedLimit(generation: currentGeneration) }
        return isFirst ? .started(generation: currentGeneration) : .accepted
    }

    private func reset() {
        stream?.cancel()
        stream = nil
        requestID = nil
        liveToken.store(0, ordering: .releasing)
        endHostTime = nil
        samples = []
        count = 0
        keepsSamples = true
        meter = LevelMeter()
    }

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }
}
