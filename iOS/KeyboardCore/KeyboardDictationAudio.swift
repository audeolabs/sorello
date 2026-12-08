#if SORELLO_KEYBOARD_DICTATION
import Accelerate
import Foundation

/// Converts mono audio at the capture's rate to the engine's 16 kHz, a chunk at a time (ARCHITECTURE.md, "In-keyboard
/// dictation (experiment)", Capture). A windowed-sinc low-pass interpolator: it filters out what 16 kHz cannot hold
/// before taking each output sample, so speech keeps its sound and nothing above 8 kHz folds back into it. Chunked
/// input gives the same output as the whole at once; `flush` gives the tail.
struct StreamingResampler: Sendable {
    static let outputRate = 16_000.0
    /// Kernel half-width in zero crossings, and the kernel's phases per input sample.
    private static let zeroCrossings = 8
    private static let phases = 256

    let inputRate: Double
    /// Input samples per output sample.
    private let step: Double
    /// Taps on each side of the output's position, in input samples.
    private let halfWidth: Int
    /// `phases + 1` rows of `2 * halfWidth` taps: row p holds the kernel for an output p/phases of a sample past an
    /// input sample, taps for inputs `-halfWidth + 1 ... halfWidth` around it, each row summing to 1.
    private let kernel: [Float]
    /// Input, `history[0]` being input sample `historyStart`; what comes before `history[head]` no output needs.
    private var history: [Float] = []
    private var historyStart = 0
    private var head = 0
    private var inputCount = 0
    private var produced = 0

    init(inputRate: Double) {
        precondition(inputRate.isFinite && inputRate > 0)
        self.inputRate = inputRate
        step = inputRate / Self.outputRate
        // The cutoff, in cycles per input sample: just below the lower of the two Nyquist frequencies.
        let cutoff = 0.45 * min(1, Self.outputRate / inputRate)
        let halfWidth = Int((Double(Self.zeroCrossings) / (2 * cutoff)).rounded(.up))
        self.halfWidth = halfWidth
        var kernel = [Float](repeating: 0, count: (Self.phases + 1) * 2 * halfWidth)
        for phase in 0 ... Self.phases {
            let fraction = Double(phase) / Double(Self.phases)
            var row = [Double](repeating: 0, count: 2 * halfWidth)
            for tap in 0 ..< 2 * halfWidth {
                // The input's offset from the output's position.
                let distance = Double(tap - halfWidth + 1) - fraction
                let x = 2 * cutoff * distance
                let sinc = x == 0 ? 1 : sin(.pi * x) / (.pi * x)
                let windowPosition = distance / Double(halfWidth)
                let window = abs(windowPosition) >= 1 ? 0
                    : 0.42 + 0.5 * cos(.pi * windowPosition) + 0.08 * cos(2 * .pi * windowPosition)
                row[tap] = sinc * window
            }
            let sum = row.reduce(0, +)
            for tap in 0 ..< 2 * halfWidth { kernel[phase * 2 * halfWidth + tap] = Float(row[tap] / sum) }
        }
        self.kernel = kernel
    }

    /// The output samples `input` completes; the rest wait for more input or `flush`.
    mutating func process(_ input: [Float]) -> [Float] {
        guard !input.isEmpty else { return [] }
        if inputRate == Self.outputRate {
            inputCount += input.count
            produced += input.count
            return input
        }
        history.append(contentsOf: input)
        inputCount += input.count
        return produce(upTo: Int((Double(inputCount) / step).rounded(.down)), padded: false)
    }

    /// The tail: every output sample the input so far makes, `inputCount × 16 kHz / rate` of them in all.
    mutating func flush() -> [Float] {
        guard inputRate != Self.outputRate else { return [] }
        return produce(upTo: Int((Double(inputCount) / step).rounded(.down)), padded: true)
    }

    /// Outputs until `total` have been made, each once the input it needs has arrived (or, `padded`, as if silence
    /// followed). Drops the history no later output needs.
    private mutating func produce(upTo total: Int, padded: Bool) -> [Float] {
        var output: [Float] = []
        if produced < total { output.reserveCapacity(total - produced) }
        let taps = 2 * halfWidth
        history.withUnsafeBufferPointer { history in
            kernel.withUnsafeBufferPointer { kernel in
                while produced < total {
                    let position = Double(produced) * step
                    let base = Int(position.rounded(.down))
                    guard padded || base + halfWidth < inputCount else { break }
                    var phase = Int(((position - Double(base)) * Double(Self.phases)).rounded())
                    var center = base
                    if phase == Self.phases { phase = 0; center += 1 }
                    // The taps that fall on kept input: all of them but at the very start, or past the end when
                    // padded, where the rest are silence.
                    let first = center - halfWidth + 1 - historyStart
                    let low = max(0, -first), high = min(taps, history.count - first)
                    var sum: Float = 0
                    if low < high, let samples = history.baseAddress, let row = kernel.baseAddress {
                        vDSP_dotpr(samples + (first + low), 1, row + (phase * taps + low), 1, &sum, vDSP_Length(high - low))
                    }
                    output.append(sum)
                    produced += 1
                }
            }
        }
        // What no later output needs is skipped by moving the read head; the buffer is compacted only once the
        // skipped part outgrows what is still kept, so each input sample is moved at most about once.
        let keepFrom = Int((Double(produced) * step).rounded(.down)) - halfWidth
        if keepFrom > historyStart + head { head = min(keepFrom - historyStart, history.count) }
        if head > 0, head >= history.count - head {
            history.removeFirst(head)
            historyStart += head
            head = 0
        }
        return output
    }
}

/// What the capture page posts, as Swift accepts it (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Capture).
/// Only well-formed chunks of at most `maxChunkDuration`, in order, at one rate, are audio; anything else is malformed.
/// Reading judges everything the text shows, its length included; the samples themselves are decoded later, off the
/// main thread (`CaptureChunk.decode`), and a chunk whose text then proves not to be base64 is malformed there.
struct CaptureMessageReader: Sendable {
    enum Message: Equatable, Sendable {
        /// One chunk, not yet decoded.
        case audio(CaptureChunk)
        /// The page could not capture (getUserMedia refused or failed).
        case failed
        /// A track ended by itself.
        case ended
        case malformed
    }

    static let rateRange: ClosedRange<Double> = 8_000 ... 192_000
    private var nextSequence = 0
    private(set) var rate: Double?

    /// Reads one message body (`WKScriptMessage.body`: a dictionary of strings and numbers).
    mutating func read(_ body: Any) -> Message {
        guard let message = body as? [String: Any], let kind = message["kind"] as? String else { return .malformed }
        switch kind {
        case "failed": return .failed
        case "ended": return .ended
        case "audio": break
        default: return .malformed
        }
        guard let sequence = Self.integer(message["seq"]), sequence == nextSequence,
              let rate = Self.number(message["rate"]), rate == rate.rounded(), Self.rateRange.contains(rate),
              self.rate == nil || self.rate == rate, let encoded = message["pcm"] as? String
        else { return .malformed }
        var input: KeyboardDictationRecord.CaptureInput?
        if let mic = message["mic"] {
            guard let word = mic as? String, let named = KeyboardDictationRecord.CaptureInput(rawValue: word) else {
                return .malformed
            }
            input = named
        }
        // At most `maxChunkDuration` of samples, judged on the text before anything is decoded.
        let maxBytes = 2 * Int((rate * KeyboardDictationTiming.maxChunkDuration).rounded(.down))
        let utf8 = encoded.utf8
        guard utf8.count <= (maxBytes + 2) / 3 * 4, utf8.count % 4 == 0 else { return .malformed }
        let padding = utf8.reversed().prefix { $0 == UInt8(ascii: "=") }.count
        let bytes = utf8.count / 4 * 3 - padding
        guard padding <= 2, bytes > 0, bytes % 2 == 0, bytes <= maxBytes else { return .malformed }
        nextSequence += 1
        self.rate = rate
        return .audio(CaptureChunk(encoded: encoded, rate: rate, input: input, sampleCount: bytes / 2))
    }

    private static func number(_ value: Any?) -> Double? {
        guard let number = value as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID() else { return nil }
        let double = number.doubleValue
        return double.isFinite ? double : nil
    }

    private static func integer(_ value: Any?) -> Int? {
        guard let double = number(value), double == double.rounded(), abs(double) < 1e9 else { return nil }
        return Int(double)
    }
}

/// One chunk the reader took, as the page posted it: base64 of little-endian 16-bit samples, mono, at `rate`, and the
/// microphone the page believed it recorded from, if it said.
struct CaptureChunk: Equatable, Sendable {
    fileprivate let encoded: String
    let rate: Double
    let input: KeyboardDictationRecord.CaptureInput?
    /// How many samples its text holds, if it is base64.
    let sampleCount: Int

    var seconds: Double { Double(sampleCount) / rate }

    /// The samples, from -1 to just under 1; nil when the text is not base64.
    func decode() -> [Float]? {
        guard let data = Data(base64Encoded: encoded), data.count == 2 * sampleCount else { return nil }
        var pcm = [Int16](repeating: 0, count: data.count / 2)
        _ = pcm.withUnsafeMutableBytes { data.copyBytes(to: $0) }
        #if _endian(big)
        for index in pcm.indices { pcm[index] = Int16(littleEndian: pcm[index]) }
        #endif
        return PCM16.floats(pcm[...])
    }
}

/// Audio kept as 16-bit samples, the page's own precision, at half the memory of `Float` (ARCHITECTURE.md, "In-keyboard
/// dictation (experiment)", Capture): `Float` samples from -1 to 1 are kept to the nearest 1/32,768, clipped to the
/// 16-bit range, and read back as `Float`.
struct PCM16: Equatable, Sendable {
    private(set) var values: [Int16] = []

    var count: Int { values.count }
    var isEmpty: Bool { values.isEmpty }
    /// The memory its samples take.
    var byteCount: Int { values.count * MemoryLayout<Int16>.stride }

    /// Room for `count` samples in all, set aside once so the samples are never copied to grow: the pages are touched
    /// only as samples arrive.
    mutating func reserve(_ count: Int) {
        values.reserveCapacity(count)
    }

    mutating func append<Samples: Collection<Float>>(_ samples: Samples) {
        guard !samples.isEmpty else { return }
        var scaled = [Float](samples)
        var scale: Float = 32_768, low: Float = -32_768, high: Float = 32_767
        let count = vDSP_Length(scaled.count)
        scaled.withUnsafeMutableBufferPointer { buffer in
            let base = buffer.baseAddress!
            vDSP_vsmul(base, 1, &scale, base, 1, count)
            vDSP_vclip(base, 1, &low, &high, base, 1, count)
        }
        let start = values.count
        values.append(contentsOf: repeatElement(0, count: scaled.count))
        values.withUnsafeMutableBufferPointer { buffer in
            vDSP_vfixr16(scaled, 1, buffer.baseAddress! + start, 1, count)
        }
    }

    /// The samples from `start` on, as `Float`.
    func floats(from start: Int = 0) -> [Float] {
        Self.floats(values[min(max(start, 0), values.count)...])
    }

    fileprivate static func floats(_ pcm: ArraySlice<Int16>) -> [Float] {
        guard !pcm.isEmpty else { return [] }
        var output = [Float](repeating: 0, count: pcm.count)
        var scale: Float = 1 / 32_768
        let count = vDSP_Length(pcm.count)
        pcm.withUnsafeBufferPointer { pcm in
            output.withUnsafeMutableBufferPointer { output in
                vDSP_vflt16(pcm.baseAddress!, 1, output.baseAddress!, 1, count)
                vDSP_vsmul(output.baseAddress!, 1, &scale, output.baseAddress!, 1, count)
            }
        }
        return output
    }
}

/// One in-keyboard dictation's audio at 16 kHz, in memory only, at most `maxDictationDuration` of it, as `PCM16`
/// (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Capture and Transcription). Chunks are converted as they are
/// accepted; the seal converts the tail, once, and after it nothing more is kept. The stream takes what it has not had
/// yet: all of it, once, the first time, then each converted chunk.
struct KeyboardRecording: Sendable {
    static let maxSamples = Int(DictationProtocol.maxDictationDuration * StreamingResampler.outputRate)

    private var resampler: StreamingResampler?
    private(set) var samples = PCM16()
    private(set) var isSealed = false
    /// Samples already handed to the stream.
    private var streamed = 0

    /// The capture's rate, once the first chunk set it.
    var captureRate: Double? { resampler?.inputRate }
    var seconds: Double { Double(samples.count) / StreamingResampler.outputRate }

    /// Converts and keeps a chunk at `rate`. False, keeping nothing, when sealed or at a rate other than the first.
    @discardableResult
    mutating func append(_ chunk: [Float], rate: Double) -> Bool {
        guard !isSealed else { return false }
        if resampler == nil {
            resampler = StreamingResampler(inputRate: rate)
            samples.reserve(Self.maxSamples)
        }
        guard var resampler, resampler.inputRate == rate else { return false }
        keep(resampler.process(chunk))
        self.resampler = resampler
        return true
    }

    /// Converts the tail; nothing is kept after it.
    mutating func seal() {
        guard !isSealed else { return }
        if var resampler {
            keep(resampler.flush())
            self.resampler = resampler
        }
        isSealed = true
    }

    /// What the stream has not had yet.
    mutating func takeForStream() -> [Float] {
        guard streamed < samples.count else { return [] }
        defer { streamed = samples.count }
        return samples.floats(from: streamed)
    }

    private mutating func keep(_ converted: [Float]) {
        let room = Self.maxSamples - samples.count
        guard room > 0 else { return }
        samples.append(converted.prefix(room))
    }
}

/// One attempt's audio as the pipeline's queue takes it, chunk by chunk, in order: each accepted chunk decoded, metered
/// for the wave, counted for the record's input levels and converted into the recording, until the seal.
struct KeyboardCaptureAudio: Sendable {
    private(set) var recording = KeyboardRecording()
    /// The attempt's input levels, for the record (chunks taken before the seal only).
    private(set) var inputLevels = KeyboardInputLevels()
    private var meter: LevelMeter?

    /// The chunk's level for the wave once it is taken; nil, taking nothing, when its samples do not decode. After the
    /// seal, or at a rate other than the first, its level is still read but nothing of it is kept or counted.
    mutating func take(_ chunk: CaptureChunk) -> Float? {
        guard let samples = chunk.decode() else { return nil }
        var meter = self.meter ?? LevelMeter.keyboardCapture(sampleRate: chunk.rate)
        meter.update(with: samples)
        self.meter = meter
        if recording.append(samples, rate: chunk.rate) { inputLevels.add(samples, rate: chunk.rate) }
        return meter.level
    }

    mutating func seal() { recording.seal() }
    mutating func takeForStream() -> [Float] { recording.takeForStream() }
}

/// The audio between the page and the engine (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Capture): each
/// accepted chunk is decoded, metered and converted on a queue of its own (`KeyboardCaptureAudio`), at most
/// `maxQueuedAudio` of accepted audio waiting there, and handed to the stream once one is attached. What the main thread
/// needs back, it is told on `reportQueue`, in the order the chunks were accepted: each chunk's level (or that it did
/// not decode), then the seal. The seal converts what was accepted before it, once; then, once a stream is attached
/// too, the recording is all in the stream and `ready` is called with it.
final class KeyboardAudioPipeline: @unchecked Sendable {
    enum Report: Equatable, Sendable {
        /// A chunk was taken: its level, and the microphone the page named with it.
        case heard(level: Float, input: KeyboardDictationRecord.CaptureInput?)
        /// A chunk's text proved not to be base64: nothing of it was kept.
        case malformed
        /// The recording is sealed: its length, the capture's rate, and the input's loudest and typical levels.
        case sealed(seconds: Double, rate: Double?, loudestDBFS: Int?, typicalDBFS: Int?)
    }

    private let queue = DispatchQueue(label: "sorello.keyboard.audio", qos: .userInitiated)
    private let reportQueue: DispatchQueue
    private let report: @Sendable (Report) -> Void
    private let lock = NSLock()
    /// Accepted but not yet taken, in seconds; under `lock`.
    private var queuedSeconds = 0.0
    /// `cancel` was called: nothing more is reported. Under `lock`.
    private var reportsCancelled = false
    // Confined to `queue`.
    private var audio = KeyboardCaptureAudio()
    private var stream: (@Sendable ([Float]) -> Void)?
    private var ready: (@Sendable (PCM16) -> Void)?
    private var cancelled = false

    /// `report` runs on `reportQueue`, never once `cancel` has been called.
    init(reportQueue: DispatchQueue = .main, report: @escaping @Sendable (Report) -> Void) {
        self.reportQueue = reportQueue
        self.report = report
    }

    /// Accepts a chunk to take; false, taking nothing, when more than `maxQueuedAudio` would wait.
    func accept(_ chunk: CaptureChunk) -> Bool {
        let seconds = chunk.seconds
        lock.lock()
        let fits = queuedSeconds + seconds <= KeyboardDictationTiming.maxQueuedAudio
        if fits { queuedSeconds += seconds }
        lock.unlock()
        guard fits else { return false }
        queue.async { [self] in
            defer {
                lock.lock()
                queuedSeconds -= seconds
                lock.unlock()
            }
            guard !cancelled else { return }
            guard let level = audio.take(chunk) else { return send(.malformed) }
            feed()
            send(.heard(level: level, input: chunk.input))
        }
        return true
    }

    /// The stream, once the model is ready: `append` takes all the recording so far, then each chunk. `ready` gets the
    /// sealed recording once both the seal and the stream have come, and the pipeline then keeps nothing; both run on
    /// the queue.
    func attach(_ append: @escaping @Sendable ([Float]) -> Void, ready: @escaping @Sendable (PCM16) -> Void) {
        queue.async { [self] in
            guard !cancelled else { return }
            stream = append
            self.ready = ready
            feed()
            finishIfReady()
        }
    }

    /// Stop: what was accepted before it is converted, and nothing later is kept. Only the first counts.
    func seal() {
        queue.async { [self] in
            guard !cancelled, !audio.recording.isSealed else { return }
            audio.seal()
            let recording = audio.recording, levels = audio.inputLevels
            send(.sealed(seconds: recording.seconds, rate: recording.captureRate, loudestDBFS: levels.loudestDBFS,
                         typicalDBFS: levels.typicalDBFS))
            feed()
            finishIfReady()
        }
    }

    /// Every end: the recording is dropped, nothing more is converted or fed, and nothing more is reported.
    func cancel() {
        queue.async { [self] in
            cancelled = true
            audio = KeyboardCaptureAudio()
            stream = nil
            ready = nil
        }
        lock.lock()
        reportsCancelled = true
        lock.unlock()
    }

    private func send(_ report: Report) {
        reportQueue.async { [self] in
            lock.lock()
            let cancelled = reportsCancelled
            lock.unlock()
            if !cancelled { self.report(report) }
        }
    }

    private func feed() {
        guard let stream else { return }
        let samples = audio.takeForStream()
        if !samples.isEmpty { stream(samples) }
    }

    /// Once handed over, the recording is the receiver's alone: the pipeline keeps nothing of it.
    private func finishIfReady() {
        guard audio.recording.isSealed, stream != nil, let ready else { return }
        let samples = audio.recording.samples
        cancelled = true
        audio = KeyboardCaptureAudio()
        stream = nil
        self.ready = nil
        ready(samples)
    }
}
#endif
