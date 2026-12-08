import Foundation
import Synchronization

/// One input buffer from the capture thread: its frames and when they were captured.
protocol CaptureInput {
    var frameCount: Int { get }
    /// The input's own sample rate; frame offsets are in it.
    var sampleRate: Double { get }
    /// Host time (`mach_absolute_time`) of the first frame, if known.
    var hostTime: UInt64? { get }
    /// Sample time of the first frame on the input's own timeline, if known: the fallback timestamp.
    var sampleTime: Int64? { get }
    /// Only `frames`, for conversion. Timestamps are not used afterwards.
    func slice(_ frames: Range<Int>) -> Self?
}

/// Turns one recording's input buffers into 16 kHz mono samples. It may keep state derived from earlier input (a
/// resampler's filter history), so `CapturePipeline` makes a new one for every recording and releases it at the
/// recording's boundary: that state never outlives the recording. Used from one thread at a time.
protocol SampleConverter: AnyObject {
    associatedtype Input: CaptureInput
    /// Nil when the buffer cannot be converted.
    func convert(_ input: Input) -> [Float]?
}

/// The capture thread's side of the dictation boundary, shared by the microphone and the synthetic
/// input. For each input buffer it:
/// - records the arrival time, for capture liveness;
/// - drops the buffer unconverted while idle, taking no lock;
/// - trims, before conversion, the frames captured before the recording's begin or after its end
///   (`CaptureTiming`), so idle audio never enters a dictation even with long buffers;
/// - appends with the token it read with the window, so samples whose recording ended or was replaced
///   during the conversion are dropped under the buffer's lock;
/// - reports when a closing recording's tail has fully arrived, and repeated conversion failures.
///
/// Converter state never outlives a recording: the first buffer converted for a recording makes a converter for it,
/// and `boundaryPassed()` (begin, drain, discard) releases the converter at once, or, if a conversion is running, as
/// soon as it returns, without waiting for another buffer. Converters are made and released outside the lock, which
/// guards only which one is current. `process` must be called serially, as an audio tap does.
final class CapturePipeline<Converter: SampleConverter>: @unchecked Sendable {
    let clock = BufferClock()
    private let buffer: DictationSampleBuffer
    private let makeConverter: () -> Converter?
    private let deliver: @Sendable (CaptureEvent) -> Void
    private let hostClock: @Sendable () -> UInt64
    private let ticksPerSecond: Double

    // Guarded by `lock`, which is never held across a conversion or while a converter is made or released.
    private let lock = NSLock()
    /// The current recording's converter; nil until its first conversion, and after a boundary.
    private var converter: Converter?
    /// The recording `converter` belongs to.
    private var convertedToken: UInt64?
    /// The capture thread holds the converter for a conversion: a boundary leaves `releasePending` for it instead.
    private var converting = false
    private var releasePending = false
    private var engine: UInt64
    /// `converter != nil`, readable without the lock. Only the capture thread ever makes it true, so when the capture
    /// thread reads false there is nothing to release.
    private let holdsConverter = Atomic<Bool>(false)

    // Confined to the capture thread.
    private var consecutiveFailures = 0
    private var tailReported: UInt64?
    private var anchor: (hostTime: UInt64, sampleTime: Int64)?

    /// `makeConverter` is called on the capture thread, once per recording; nil counts as a failed conversion.
    /// `engineGeneration` names the engine this pipeline converts for, in its conversion-failure reports.
    init(buffer: DictationSampleBuffer, makeConverter: @escaping () -> Converter?, engineGeneration: UInt64 = 0,
         ticksPerSecond: Double = CaptureTiming.hostTicksPerSecond,
         hostClock: @escaping @Sendable () -> UInt64 = { mach_absolute_time() },
         deliver: @escaping @Sendable (CaptureEvent) -> Void) {
        self.buffer = buffer
        self.makeConverter = makeConverter
        engine = engineGeneration
        self.ticksPerSecond = ticksPerSecond
        self.hostClock = hostClock
        self.deliver = deliver
    }

    func process(_ input: Converter.Input) {
        clock.mark()
        let deliveredAt = hostClock()
        let start = timestamp(of: input)
        guard let window = buffer.recordingWindow else {
            // Idle: nothing converted, nothing allocated, and no lock unless a converter is still held.
            if holdsConverter.load(ordering: .acquiring) { releaseConverter() }
            return
        }
        let decision = CaptureTiming.decide(start: start, frameCount: input.frameCount, sampleRate: input.sampleRate,
                                            ticksPerSecond: ticksPerSecond, window: window, deliveredAt: deliveredAt)
        if !decision.keep.isEmpty, let frames = input.slice(decision.keep), let held = beginConversion(for: window.token) {
            let converter = held ?? makeConverter()
            let samples = converter?.convert(frames)
            endConversion(converter)
            if let samples {
                consecutiveFailures = 0
                if let event = CaptureEvent(buffer.append(samples, token: window.token)) { deliver(event) }
            } else {
                consecutiveFailures += 1
                if consecutiveFailures == HostSessionPolicy.maxConsecutiveConversionFailures {
                    deliver(.conversionFailed(generation: window.token, engine: engineGeneration))
                }
            }
        }
        if decision.reachesEnd, tailReported != window.token {
            tailReported = window.token
            deliver(.tailComplete(generation: window.token))
        }
    }

    /// A recording began, was drained or was discarded. Called on main.
    func boundaryPassed() {
        let released = lock.withLock { () -> Converter? in
            guard !converting else {
                releasePending = true   // the running conversion releases it when it returns
                return nil
            }
            return takeConverter()
        }
        withExtendedLifetime(released) {}   // released here, outside the lock
    }

    /// The engine this pipeline now converts for, when one pipeline outlives several engines.
    var engineGeneration: UInt64 {
        get { lock.lock(); defer { lock.unlock() }; return engine }
        set { lock.lock(); engine = newValue; lock.unlock() }
    }

    /// Forgets the arrival time, when the engine that fed this pipeline stops.
    func resetClock() { clock.reset() }

    // MARK: Private

    /// Marks a conversion as running and hands over the recording's converter, nil (as `.some(nil)`) when it needs a
    /// new one; nil if a boundary passed since the window was read, so the buffer is dropped unconverted.
    private func beginConversion(for token: UInt64) -> Converter?? {
        let claim = lock.withLock { () -> (current: Converter?, released: Converter?, isNewRecording: Bool)? in
            // Read under the lock (an atomic load), so a boundary after it finds the conversion running and leaves
            // the release to it.
            guard buffer.recordingToken == token else { return nil }
            let isNewRecording = convertedToken != token || releasePending
            let released = isNewRecording ? takeConverter() : nil
            if isNewRecording { convertedToken = token }
            converting = true
            return (converter, released, isNewRecording)
        }
        guard let claim else { return nil }
        if claim.isNewRecording { consecutiveFailures = 0 }
        withExtendedLifetime(claim.released) {}   // a previous recording's converter, released outside the lock
        return .some(claim.current)
    }

    /// Keeps `converter` for the recording's next buffer, unless a boundary passed during the conversion.
    private func endConversion(_ converter: Converter?) {
        let released = lock.withLock { () -> Converter? in
            converting = false
            guard !releasePending else { return takeConverter() }
            self.converter = converter
            holdsConverter.store(converter != nil, ordering: .releasing)
            return nil
        }
        withExtendedLifetime(released) {}   // the caller releases `converter` itself, after this returns
    }

    /// The idle path's cleanup, for a recording that ended without a boundary call.
    private func releaseConverter() {
        let released = lock.withLock { converting ? nil : takeConverter() }
        withExtendedLifetime(released) {}
    }

    /// Under the lock: forgets the current converter and hands it to the caller to release after unlocking.
    private func takeConverter() -> Converter? {
        let taken = converter
        converter = nil
        convertedToken = nil
        releasePending = false
        holdsConverter.store(false, ordering: .releasing)
        return taken
    }

    /// The host time of the first frame: given, or estimated from the sample time and the last buffer
    /// that had both.
    private func timestamp(of input: Converter.Input) -> UInt64? {
        if let hostTime = input.hostTime {
            if let sampleTime = input.sampleTime { anchor = (hostTime, sampleTime) }
            return hostTime
        }
        guard let sampleTime = input.sampleTime, let anchor else { return nil }
        return CaptureTiming.estimatedStart(sampleTime: sampleTime, anchorHostTime: anchor.hostTime,
                                            anchorSampleTime: anchor.sampleTime, sampleRate: input.sampleRate,
                                            ticksPerSecond: ticksPerSecond)
    }
}

/// When the latest input buffer arrived: written on the capture thread, read on main. Lock-free.
final class BufferClock: @unchecked Sendable {
    /// `Date.timeIntervalSinceReferenceDate`'s bits, or `none`.
    private let last = Atomic<UInt64>(BufferClock.none)
    /// A NaN's bits, which no date has.
    private static let none = UInt64.max

    var lastBufferAt: Date? {
        let bits = last.load(ordering: .relaxed)
        return bits == Self.none ? nil : Date(timeIntervalSinceReferenceDate: Double(bitPattern: bits))
    }

    func mark(_ now: Date = Date()) {
        last.store(now.timeIntervalSinceReferenceDate.bitPattern, ordering: .relaxed)
    }

    func reset() {
        last.store(Self.none, ordering: .relaxed)
    }
}
