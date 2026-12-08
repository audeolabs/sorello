import Foundation

/// The keyboard's capture conversion and page (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Capture):
/// `StreamingResampler`, `CaptureMessageReader`, `PCM16`, `KeyboardRecording`, `KeyboardCaptureAudio`,
/// `KeyboardAudioPipeline` and `CapturePage`.
enum KeyboardDictationAudioTests {
    static var tests: [TestCase] {
        [
            ("resamplesToSixteenKilohertzKeepingTheTone", testResamplesToSixteenKilohertzKeepingTheTone),
            ("resamplesOddRatesKeepingTheTone", testResamplesOddRatesKeepingTheTone),
            ("chunksGiveWhatTheWholeGives", testChunksGiveWhatTheWholeGives),
            ("sixteenKilohertzPassesThrough", testSixteenKilohertzPassesThrough),
            ("whatSixteenKilohertzCannotHoldIsFilteredOut", testWhatSixteenKilohertzCannotHoldIsFilteredOut),
            ("resamplesAsTheWindowedSincItDescribes", testResamplesAsTheWindowedSincItDescribes),
            ("readsWellFormedChunksInOrder", testReadsWellFormedChunksInOrder),
            ("refusesMalformedMessages", testRefusesMalformedMessages),
            ("aChunkThatIsNotBase64IsMalformedOnceDecoded", testAChunkThatIsNotBase64IsMalformedOnceDecoded),
            ("pcm16KeepsSamplesToTheNearestStep", testPCM16KeepsSamplesToTheNearestStep),
            ("recordingSealsOnceAndFeedsTheStreamOnce", testRecordingSealsOnceAndFeedsTheStreamOnce),
            ("recordingHoldsAtMostTheMaximumDuration", testRecordingHoldsAtMostTheMaximumDuration),
            ("captureAudioMetersCountsAndKeepsEachChunk", testCaptureAudioMetersCountsAndKeepsEachChunk),
            ("pipelineReportsInTheOrderItWasGiven", testPipelineReportsInTheOrderItWasGiven),
            ("pipelineFeedsTheStreamAndHandsOverTheSealedRecording",
             testPipelineFeedsTheStreamAndHandsOverTheSealedRecording),
            ("pipelineReportsNothingAfterCancel", testPipelineReportsNothingAfterCancel),
            ("pipelineHoldsAtMostTheQueuedMaximum", testPipelineHoldsAtMostTheQueuedMaximum),
            ("pipelineHandsOverARecordingSealedBeforeTheStream", testPipelineHandsOverARecordingSealedBeforeTheStream),
            ("capturePageReachesNothingOutsideIt", testCapturePageReachesNothingOutsideIt),
        ]
    }

    private static func tone(_ frequency: Double, rate: Double, seconds: Double, amplitude: Float = 0.5) -> [Float] {
        (0 ..< Int(rate * seconds)).map { amplitude * Float(sin(2 * .pi * frequency * Double($0) / rate)) }
    }

    /// The signal's power at `frequency` (Goertzel), normalized so a full-scale sine reads about 0.25.
    private static func power(of samples: [Float], at frequency: Double, rate: Double) -> Double {
        let coefficient = 2 * cos(2 * .pi * frequency / rate)
        var previous = 0.0, beforePrevious = 0.0
        for sample in samples {
            let current = Double(sample) + coefficient * previous - beforePrevious
            beforePrevious = previous
            previous = current
        }
        let power = previous * previous + beforePrevious * beforePrevious - coefficient * previous * beforePrevious
        return power / Double(samples.count * samples.count)
    }

    private static func rms(_ samples: ArraySlice<Float>) -> Float {
        (samples.reduce(0) { $0 + $1 * $1 } / Float(max(samples.count, 1))).squareRoot()
    }

    private static func resample(_ input: [Float], rate: Double, chunk: Int) -> [Float] {
        var resampler = StreamingResampler(inputRate: rate)
        var output: [Float] = []
        var start = 0
        while start < input.count {
            output += resampler.process(Array(input[start ..< min(start + chunk, input.count)]))
            start += chunk
        }
        return output + resampler.flush()
    }

    private static func expectTone(_ output: [Float], at frequency: Double, file: StaticString = #filePath, line: UInt = #line) {
        let body = Array(output[800 ..< output.count - 800])
        let atTone = power(of: body, at: frequency, rate: 16_000)
        for other in [frequency / 2, frequency * 1.5, frequency * 2, 7_000] where other != frequency {
            TestSupport.expect(atTone > 1_000 * power(of: body, at: other, rate: 16_000),
                               "the tone does not stand out from \(other) Hz", file: file, line: line)
        }
        // The level is kept: a 0.5 sine has an RMS of about 0.354.
        TestSupport.expect(abs(rms(body[...]) - 0.3536) < 0.01, "the tone's level changed: \(rms(body[...]))",
                           file: file, line: line)
    }

    private static func testResamplesToSixteenKilohertzKeepingTheTone() {
        let output = resample(tone(1_000, rate: 48_000, seconds: 1), rate: 48_000, chunk: 4_096)
        TestSupport.expectEqual(output.count, 16_000)
        expectTone(output, at: 1_000)
    }

    private static func testResamplesOddRatesKeepingTheTone() {
        let output = resample(tone(3_000, rate: 44_100, seconds: 1.5), rate: 44_100, chunk: 4_096)
        TestSupport.expectEqual(output.count, 24_000)
        expectTone(output, at: 3_000)
        let low = resample(tone(440, rate: 8_000, seconds: 1), rate: 8_000, chunk: 1_000)
        TestSupport.expectEqual(low.count, 16_000)
        expectTone(low, at: 440)
    }

    private static func testChunksGiveWhatTheWholeGives() {
        let input = tone(700, rate: 48_000, seconds: 0.7)
        let whole = resample(input, rate: 48_000, chunk: input.count)
        for chunk in [1, 333, 4_096, 12_000] {
            let chunked = resample(input, rate: 48_000, chunk: chunk)
            TestSupport.expectEqual(chunked.count, whole.count)
            TestSupport.expect(zip(chunked, whole).allSatisfy { abs($0 - $1) < 1e-5 }, "chunks of \(chunk) differ")
        }
    }

    private static func testSixteenKilohertzPassesThrough() {
        var resampler = StreamingResampler(inputRate: 16_000)
        let input = tone(500, rate: 16_000, seconds: 0.1)
        TestSupport.expectEqual(resampler.process(input), input)
        TestSupport.expectEqual(resampler.flush(), [])
    }

    private static func testWhatSixteenKilohertzCannotHoldIsFilteredOut() {
        for frequency in [9_000.0, 12_000, 20_000] {
            let output = resample(tone(frequency, rate: 48_000, seconds: 0.5), rate: 48_000, chunk: 4_096)
            TestSupport.expect(rms(output[400 ..< output.count - 400]) < 0.005, "\(frequency) Hz folded back into the output")
        }
    }

    private static func chunk(_ sequence: Int, rate: Double = 48_000, samples: [Int16] = [0, 16_384, -32_768, 32_767])
    -> [String: Any] {
        var data = Data()
        for sample in samples {
            let bits = UInt16(bitPattern: sample)
            data.append(UInt8(bits & 0xFF))
            data.append(UInt8(bits >> 8))
        }
        return ["kind": "audio", "seq": NSNumber(value: sequence), "rate": NSNumber(value: rate),
                "pcm": data.base64EncodedString()]
    }

    /// A message as the keyboard ends up with it: a chunk decoded as the pipeline decodes it, malformed if it will not.
    private enum Read: Equatable {
        case audio(samples: [Float], rate: Double, input: KeyboardDictationRecord.CaptureInput? = nil)
        case failed, ended, malformed
    }

    private static func read(_ reader: inout CaptureMessageReader, _ body: Any) -> Read {
        switch reader.read(body) {
        case let .audio(chunk):
            guard let samples = chunk.decode() else { return .malformed }
            TestSupport.expectEqual(chunk.sampleCount, samples.count)
            return .audio(samples: samples, rate: chunk.rate, input: chunk.input)
        case .failed: return .failed
        case .ended: return .ended
        case .malformed: return .malformed
        }
    }

    private static func testReadsWellFormedChunksInOrder() {
        var reader = CaptureMessageReader()
        TestSupport.expectEqual(read(&reader, chunk(0)), .audio(samples: [0, 0.5, -1, 32_767 / 32_768], rate: 48_000))
        TestSupport.expectEqual(reader.rate, 48_000)
        TestSupport.expectEqual(read(&reader, chunk(1)), .audio(samples: [0, 0.5, -1, 32_767 / 32_768], rate: 48_000))
        // As long as 0.25 s, no longer.
        let longest = [Int16](repeating: 1, count: 12_000)
        TestSupport.expectEqual(read(&reader, chunk(2, samples: longest)), .audio(samples: longest.map { Float($0) / 32_768 }, rate: 48_000))
        TestSupport.expectEqual(read(&reader, ["kind": "failed"]), .failed)
        TestSupport.expectEqual(read(&reader, ["kind": "ended"]), .ended)
        // The microphone the page believed it recorded from: one of two fixed words, or none.
        var named = CaptureMessageReader()
        var builtIn = chunk(0)
        builtIn["mic"] = "builtIn"
        TestSupport.expectEqual(read(&named, builtIn), .audio(samples: [0, 0.5, -1, 32_767 / 32_768], rate: 48_000, input: .builtIn))
        var other = chunk(1)
        other["mic"] = "other"
        TestSupport.expectEqual(read(&named, other), .audio(samples: [0, 0.5, -1, 32_767 / 32_768], rate: 48_000, input: .other))
        for bad: Any in ["iPhone Microphone", "", NSNumber(value: true), NSNumber(value: 1)] {
            var reader = CaptureMessageReader()
            var body = chunk(0)
            body["mic"] = bad
            TestSupport.expectEqual(read(&reader, body), .malformed)
        }
    }

    private static func testRefusesMalformedMessages() {
        var reader = CaptureMessageReader()
        _ = read(&reader, chunk(0))
        let malformed: [Any] = [
            "audio", 7, ["kind": 1], ["kind": "audioo"], [:] as [String: Any],
            chunk(0),                                              // out of order: a repeat
            chunk(2),                                              // out of order: a gap
            chunk(1, rate: 44_100),                                // another rate
            chunk(1, samples: [Int16](repeating: 0, count: 12_001)), // longer than 0.25 s
            chunk(1, samples: []),                                 // empty
            ["kind": "audio", "seq": 1, "rate": 48_000, "pcm": "AAA"],          // not base64 of whole samples
            ["kind": "audio", "seq": 1, "rate": 48_000, "pcm": "not base64!"],
            ["kind": "audio", "seq": 1, "rate": 48_000, "pcm": "AA=="],         // one byte
            ["kind": "audio", "seq": 1.5, "rate": 48_000, "pcm": "AAA="],
            ["kind": "audio", "seq": true, "rate": 48_000, "pcm": "AAA="],
            ["kind": "audio", "seq": 1, "rate": 48_000.5, "pcm": "AAA="],
            ["kind": "audio", "seq": 1, "rate": 4_000, "pcm": "AAA="],
            ["kind": "audio", "seq": 1, "rate": 500_000, "pcm": "AAA="],
            ["kind": "audio", "seq": 1, "rate": "48000", "pcm": "AAA="],
            ["kind": "audio", "seq": 1, "rate": 48_000],
        ]
        // Each judged on the text, before anything is decoded.
        for body in malformed {
            TestSupport.expectEqual(reader.read(body), .malformed)
        }
        // The next well-formed chunk is still taken in order.
        TestSupport.expectEqual(read(&reader, chunk(1, samples: [0, 0])), .audio(samples: [0, 0], rate: 48_000))
        // At an odd rate, a quarter of a second is rounded down: 11,025 samples at 44,101 Hz, not 11,026.
        var odd = CaptureMessageReader()
        TestSupport.expectEqual(read(&odd, chunk(0, rate: 44_101, samples: [Int16](repeating: 0, count: 11_026))), .malformed)
        TestSupport.expectEqual(read(&odd, chunk(0, rate: 44_101, samples: [Int16](repeating: 0, count: 11_025))),
                                .audio(samples: [Float](repeating: 0, count: 11_025), rate: 44_101))
        // An oversized text is refused before it is decoded, even when it is not base64.
        var big = CaptureMessageReader()
        TestSupport.expectEqual(read(&big, ["kind": "audio", "seq": 0, "rate": 48_000,
                                          "pcm": String(repeating: "A", count: 32_004)]), .malformed)
        // The first chunk must be the first.
        var fresh = CaptureMessageReader()
        TestSupport.expectEqual(read(&fresh, chunk(1)), .malformed)
    }

    private static func testRecordingSealsOnceAndFeedsTheStreamOnce() {
        var recording = KeyboardRecording()
        TestSupport.expectEqual(recording.takeForStream(), [])
        let input = tone(1_000, rate: 48_000, seconds: 0.3)
        TestSupport.expect(recording.append(Array(input[..<4_096]), rate: 48_000), "the first chunk was refused")
        TestSupport.expectEqual(recording.captureRate, 48_000)
        let prefix = recording.takeForStream()
        TestSupport.expect(!prefix.isEmpty, "the prefix is empty")
        TestSupport.expectEqual(recording.takeForStream(), [])
        TestSupport.expect(!recording.append(Array(input[4_096...]), rate: 44_100), "a chunk at another rate was kept")
        TestSupport.expect(recording.append(Array(input[4_096...]), rate: 48_000), "a second chunk was refused")
        let rest = recording.takeForStream()
        recording.seal()
        let tail = recording.takeForStream()
        TestSupport.expectEqual(prefix + rest + tail, recording.samples.floats())
        TestSupport.expectEqual(recording.samples.count, 4_800)
        TestSupport.expectEqual(recording.seconds, 0.3)
        // Nothing is kept after the seal; a second seal changes nothing.
        TestSupport.expect(!recording.append(input, rate: 48_000), "a chunk after the seal was kept")
        recording.seal()
        TestSupport.expectEqual(recording.samples.count, 4_800)
        TestSupport.expectEqual(recording.takeForStream(), [])
    }

    private static func testRecordingHoldsAtMostTheMaximumDuration() {
        var recording = KeyboardRecording()
        let second = [Float](repeating: 0.1, count: 16_000)
        for _ in 0 ..< Int(DictationProtocol.maxDictationDuration) + 2 {
            recording.append(second, rate: 16_000)
        }
        recording.seal()
        TestSupport.expectEqual(recording.samples.count, KeyboardRecording.maxSamples)
        TestSupport.expectEqual(recording.seconds, DictationProtocol.maxDictationDuration)
        // Kept at two bytes a sample: the most a recording keeps is half what `Float` would take.
        TestSupport.expectEqual(recording.samples.byteCount, 2 * KeyboardRecording.maxSamples)
        let kept = recording.samples.floats()
        TestSupport.expectEqual(kept.count, KeyboardRecording.maxSamples)
        TestSupport.expect(kept.allSatisfy { abs($0 - 0.1) <= 0.5 / 32_768 }, "the kept samples drifted from 0.1")
    }

    /// The resampler's output is the documented filter's: each output sample the sum of the inputs around its position,
    /// weighted by a Blackman-windowed sinc with 8 zero crossings each side and its cutoff at 0.45 of the lower Nyquist
    /// rate, its position rounded to 1/256 of an input sample, the weights summing to 1, and silence before the first
    /// input and after the last.
    private static func testResamplesAsTheWindowedSincItDescribes() {
        var seed: UInt64 = 42
        func noise() -> Float {
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Float(Int64(seed >> 40) - (1 << 23)) / Float(1 << 24)
        }
        for rate in [48_000.0, 44_101, 44_100, 22_050, 8_000] {
            let input = (0 ..< Int(rate * 0.2)).map { _ in noise() }
            let output = resample(input, rate: rate, chunk: 1_021)
            let expected = directWindowedSinc(input, rate: rate)
            TestSupport.expectEqual(output.count, expected.count)
            let worst = zip(output, expected).map { abs(Double($0) - $1) }.max() ?? 0
            TestSupport.expect(worst < 1e-5, "at \(rate) Hz the output is \(worst) away from the filter's")
        }
    }

    private static func directWindowedSinc(_ input: [Float], rate: Double) -> [Double] {
        let step = rate / 16_000, cutoff = 0.45 * min(1, 16_000 / rate)
        let halfWidth = Int((8 / (2 * cutoff)).rounded(.up))
        return (0 ..< Int((Double(input.count) / step).rounded(.down))).map { index in
            let position = Double(index) * step
            var center = Int(position.rounded(.down))
            var fraction = ((position - Double(center)) * 256).rounded() / 256
            if fraction == 1 { fraction = 0; center += 1 }
            var weights: [Double] = [], values: [Double] = []
            for offset in -halfWidth + 1 ... halfWidth {
                let distance = Double(offset) - fraction, x = 2 * cutoff * distance, w = distance / Double(halfWidth)
                let sinc = x == 0 ? 1 : sin(.pi * x) / (.pi * x)
                weights.append(abs(w) >= 1 ? 0 : sinc * (0.42 + 0.5 * cos(.pi * w) + 0.08 * cos(2 * .pi * w)))
                values.append(input.indices.contains(center + offset) ? Double(input[center + offset]) : 0)
            }
            let total = weights.reduce(0, +)
            // The weights are rounded to `Float` as the resampler keeps them.
            return zip(weights, values).reduce(0) { $0 + Double(Float($1.0 / total)) * $1.1 }
        }
    }

    /// Its text has the length and padding of whole samples, so the reader takes it, but it is not base64: decoding it,
    /// off the main thread, finds it malformed.
    private static func testAChunkThatIsNotBase64IsMalformedOnceDecoded() {
        var reader = CaptureMessageReader()
        guard case let .audio(chunk) = reader.read(["kind": "audio", "seq": 0, "rate": 48_000, "pcm": "A!A="]) else {
            return TestSupport.expect(false, "a chunk of whole samples' length was refused before decoding")
        }
        TestSupport.expectEqual(chunk.sampleCount, 1)
        TestSupport.expectEqual(chunk.decode(), nil)
        var audio = KeyboardCaptureAudio()
        TestSupport.expectEqual(audio.take(chunk), nil)
        TestSupport.expectEqual(audio.recording.samples.count, 0)
        TestSupport.expectEqual(audio.inputLevels.loudestDBFS, nil)
    }

    /// Kept to the nearest 1/32,768, clipped to the 16-bit range: what the page sends comes back exactly, and anything
    /// else within half a step.
    private static func testPCM16KeepsSamplesToTheNearestStep() {
        var exact = PCM16()
        let steps: [Float] = [-1, -0.5, -1 / 32_768, 0, 1 / 32_768, 0.25, 32_767 / 32_768]
        exact.append(steps)
        TestSupport.expectEqual(exact.floats(), steps)
        TestSupport.expectEqual(exact.floats(from: 5), [0.25, 32_767 / 32_768])
        TestSupport.expectEqual(exact.floats(from: 7), [])
        var seed: UInt64 = 5
        let samples: [Float] = (0 ..< 10_000).map { _ in
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Float(seed >> 40) / Float(1 << 23) - 1
        }
        var kept = PCM16()
        kept.append(samples[..<4_000])
        kept.append(samples[4_000...])
        TestSupport.expectEqual(kept.count, samples.count)
        TestSupport.expectEqual(kept.byteCount, 2 * samples.count)
        let back = kept.floats()
        let worst = zip(samples, back).map { abs($0 - $1) }.max() ?? 0
        TestSupport.expect(worst <= 0.5 / 32_768, "a sample came back \(worst) away")
        var clipped = PCM16()
        clipped.append([1.2, 1, -1.5, .infinity, -.infinity])
        TestSupport.expectEqual(clipped.floats(), [32_767 / 32_768, 32_767 / 32_768, -1, 32_767 / 32_768, -1])
    }

    /// Each chunk is decoded, metered with the keyboard's meter, counted for the input levels and converted, until the
    /// seal; after it, only its level is read.
    private static func testCaptureAudioMetersCountsAndKeepsEachChunk() {
        var reader = CaptureMessageReader()
        var audio = KeyboardCaptureAudio()
        var meter = LevelMeter.keyboardCapture(sampleRate: 48_000)
        var levels = KeyboardInputLevels()
        var recording = KeyboardRecording()
        for (index, dBFS) in [-40.0, -20, -60, -30].enumerated() {
            let amplitude = Float(pow(10, dBFS / 20) * 2.squareRoot())
            let pcm = tone(440, rate: 48_000, seconds: 0.25, amplitude: amplitude).map { Int16(($0 * 32_768).rounded()) }
            guard case let .audio(chunk) = reader.read(Self.chunk(index, samples: pcm)) else {
                return TestSupport.expect(false, "chunk \(index) was refused")
            }
            let samples = pcm.map { Float($0) / 32_768 }
            meter.update(with: samples)
            levels.add(samples, rate: 48_000)
            recording.append(samples, rate: 48_000)
            TestSupport.expectEqual(audio.take(chunk), meter.level)
        }
        TestSupport.expectEqual(audio.inputLevels, levels)
        audio.seal()
        recording.seal()
        TestSupport.expectEqual(audio.recording.samples, recording.samples)
        TestSupport.expectEqual(audio.recording.seconds, 1)
        guard case let .audio(late) = reader.read(chunk(4)) else { return TestSupport.expect(false, "chunk 4 was refused") }
        TestSupport.expect(audio.take(late) != nil, "a late chunk was not metered")
        TestSupport.expectEqual(audio.inputLevels, levels)
        TestSupport.expectEqual(audio.recording.samples, recording.samples)
    }

    /// Collects a pipeline's reports on a queue of the test's own, which is never the caller's thread.
    private final class Reports: @unchecked Sendable {
        let queue = DispatchQueue(label: "test.keyboard.audio.reports")
        private let key = DispatchSpecificKey<Bool>()
        private var collected: [KeyboardAudioPipeline.Report] = []
        private(set) var offQueue = 0
        private let lock = NSLock()

        init() { queue.setSpecific(key: key, value: true) }

        func add(_ report: KeyboardAudioPipeline.Report) {
            lock.lock()
            if DispatchQueue.getSpecific(key: key) != true { offQueue += 1 }
            collected.append(report)
            lock.unlock()
        }

        /// What has been reported once everything given before has been.
        func drained(count: Int) -> [KeyboardAudioPipeline.Report] {
            _ = TestSupport.waitUntil(timeout: 10) {
                lock.lock()
                defer { lock.unlock() }
                return collected.count >= count
            }
            queue.sync {}
            lock.lock()
            defer { lock.unlock() }
            return collected
        }
    }

    private static func chunks(_ count: Int, rate: Double = 48_000) -> [CaptureChunk] {
        var reader = CaptureMessageReader()
        return (0 ..< count).compactMap { index in
            let pcm = tone(300 + 100 * Double(index), rate: rate, seconds: 0.1, amplitude: 0.2).map {
                Int16(($0 * 32_768).rounded())
            }
            guard case let .audio(chunk) = reader.read(Self.chunk(index, rate: rate, samples: pcm)) else { return nil }
            return chunk
        }
    }

    /// Off the caller's thread, in order: each chunk's level, a chunk that does not decode as malformed in its place,
    /// then the seal with what was kept and counted.
    private static func testPipelineReportsInTheOrderItWasGiven() {
        let reports = Reports()
        let pipeline = KeyboardAudioPipeline(reportQueue: reports.queue) { reports.add($0) }
        let given = chunks(6)
        var audio = KeyboardCaptureAudio()
        var expected: [KeyboardAudioPipeline.Report] = []
        for chunk in given[..<3] {
            TestSupport.expect(pipeline.accept(chunk), "a chunk was refused")
            expected.append(.heard(level: audio.take(chunk)!, input: nil))
        }
        var reader = CaptureMessageReader()
        guard case let .audio(broken) = reader.read(["kind": "audio", "seq": 0, "rate": 48_000, "pcm": "A!A="]) else {
            return TestSupport.expect(false, "the broken chunk was refused before decoding")
        }
        TestSupport.expect(pipeline.accept(broken), "the broken chunk was refused")
        expected.append(.malformed)
        for chunk in given[3...] {
            TestSupport.expect(pipeline.accept(chunk), "a chunk was refused")
            expected.append(.heard(level: audio.take(chunk)!, input: nil))
        }
        pipeline.seal()
        audio.seal()
        expected.append(.sealed(seconds: audio.recording.seconds, rate: 48_000, loudestDBFS: audio.inputLevels.loudestDBFS,
                                typicalDBFS: audio.inputLevels.typicalDBFS))
        TestSupport.expectEqual(reports.drained(count: expected.count), expected)
        TestSupport.expectEqual(reports.offQueue, 0)
    }

    /// A stream attached partway takes what was kept so far, then each chunk; once sealed, `ready` gets the recording
    /// whole, as 16-bit samples, the same the stream was fed.
    private static func testPipelineFeedsTheStreamAndHandsOverTheSealedRecording() {
        let reports = Reports()
        let pipeline = KeyboardAudioPipeline(reportQueue: reports.queue) { reports.add($0) }
        let given = chunks(5)
        for chunk in given[..<2] { _ = pipeline.accept(chunk) }
        let fed = Fed()
        pipeline.attach({ fed.append($0) }) { fed.ready($0) }
        for chunk in given[2...] { _ = pipeline.accept(chunk) }
        pipeline.seal()
        _ = reports.drained(count: given.count + 1)
        TestSupport.expect(TestSupport.waitUntil(timeout: 10) { fed.sealed != nil }, "ready was not called")
        var audio = KeyboardCaptureAudio()
        for chunk in given { _ = audio.take(chunk) }
        audio.seal()
        TestSupport.expectEqual(fed.sealed, audio.recording.samples)
        TestSupport.expectEqual(fed.samples, audio.recording.samples.floats())
        TestSupport.expect(fed.appends >= 2, "the stream took everything at once")
    }

    private final class Fed: @unchecked Sendable {
        private let lock = NSLock()
        private var _samples: [Float] = [], _appends = 0, _sealed: PCM16?
        var samples: [Float] { lock.withLock { _samples } }
        var appends: Int { lock.withLock { _appends } }
        var sealed: PCM16? { lock.withLock { _sealed } }
        func append(_ samples: [Float]) { lock.withLock { _samples += samples; _appends += 1 } }
        func ready(_ recording: PCM16) { lock.withLock { _sealed = recording } }
    }

    /// At most `maxQueuedAudio` of accepted audio waits to be taken; once it has been, more is accepted again.
    private static func testPipelineHoldsAtMostTheQueuedMaximum() {
        let reports = Reports()
        let pipeline = KeyboardAudioPipeline(reportQueue: reports.queue) { reports.add($0) }
        // The stream holds the queue on the first chunk it is fed, so everything accepted after it waits.
        let held = DispatchSemaphore(value: 0), feeding = DispatchSemaphore(value: 0)
        let first = Once()
        pipeline.attach({ _ in if first.take() { feeding.signal(); held.wait() } }) { _ in }
        let given = chunks(40) // 0.1 s each
        TestSupport.expect(pipeline.accept(given[0]), "the first chunk was refused")
        TestSupport.expectEqual(feeding.wait(timeout: .now() + 10), .success)
        // The first is still being taken: it and the rest fill the 2 s (to within a rounding of the last tenth).
        var accepted = 1
        while accepted < given.count, pipeline.accept(given[accepted]) { accepted += 1 }
        TestSupport.expect((19 ... 20).contains(accepted), "\(accepted) tenths of a second were let wait")
        held.signal()
        TestSupport.expectEqual(reports.drained(count: accepted).count, accepted)
        TestSupport.expect(pipeline.accept(given[accepted]), "a chunk was refused once the queue drained")
        TestSupport.expectEqual(reports.drained(count: accepted + 1).count, accepted + 1)
    }

    /// Stop before the model is ready: the stream, attached after the seal, takes the whole recording at once, and
    /// `ready` gets it.
    private static func testPipelineHandsOverARecordingSealedBeforeTheStream() {
        let reports = Reports()
        let pipeline = KeyboardAudioPipeline(reportQueue: reports.queue) { reports.add($0) }
        let given = chunks(3)
        for chunk in given { _ = pipeline.accept(chunk) }
        pipeline.seal()
        pipeline.seal()
        _ = reports.drained(count: given.count + 1)
        let fed = Fed()
        pipeline.attach({ fed.append($0) }) { fed.ready($0) }
        TestSupport.expect(TestSupport.waitUntil(timeout: 10) { fed.sealed != nil }, "ready was not called")
        var audio = KeyboardCaptureAudio()
        for chunk in given { _ = audio.take(chunk) }
        audio.seal()
        TestSupport.expectEqual(fed.sealed, audio.recording.samples)
        TestSupport.expectEqual(fed.samples, audio.recording.samples.floats())
        TestSupport.expectEqual(fed.appends, 1)
        // One seal is reported, however many are asked for.
        let sealedReports = reports.drained(count: given.count + 1).filter {
            if case .sealed = $0 { return true } else { return false }
        }
        TestSupport.expectEqual(sealedReports.count, 1)
    }

    private final class Once: @unchecked Sendable {
        private let lock = NSLock()
        private var taken = false
        func take() -> Bool { lock.withLock { defer { taken = true }; return !taken } }
    }

    /// Once cancelled, nothing more is reported, even what was waiting to be.
    private static func testPipelineReportsNothingAfterCancel() {
        let reports = Reports()
        let pipeline = KeyboardAudioPipeline(reportQueue: reports.queue) { reports.add($0) }
        // The report queue is held while the chunks are taken, so their reports wait there.
        let held = DispatchSemaphore(value: 0), sealed = DispatchSemaphore(value: 0)
        reports.queue.async { held.wait() }
        pipeline.attach({ _ in }) { _ in sealed.signal() }
        for chunk in chunks(4) { _ = pipeline.accept(chunk) }
        pipeline.seal()
        TestSupport.expectEqual(sealed.wait(timeout: .now() + 10), .success)
        pipeline.cancel()
        held.signal()
        TestSupport.expectEqual(reports.drained(count: 0), [])
    }

    /// The page is one fixed string whose script reaches nothing outside it: no network API, storage API, frame,
    /// window, or address, and a policy that lets nothing load.
    private static func testCapturePageReachesNothingOutsideIt() {
        let page = CapturePage.html.lowercased()
        let forbidden = [
            "fetch", "xmlhttprequest", "xhr", "websocket", "rtcpeerconnection", "rtcdatachannel", "eventsource", "beacon",
            "localstorage", "sessionstorage", "indexeddb", "caches", "cookie", "storage", "frame", "window", "open(",
            "worker", "import", "eval", "function(\"", "settimeout(\"", "://", "src=", "href", "url(", "<link", "<img",
            "<iframe", "<object", "<embed", "<form", "location", "history", "document.write", "navigator.sendbeacon",
            "postmessage(message, ", "parent", "opener", "srcdoc", "blob:", "data:",
        ]
        for name in forbidden {
            TestSupport.expect(!page.contains(name), "the capture page names \(name)")
        }
        // Its policy lets nothing load and runs only its inline script.
        TestSupport.expect(page.contains(#"content="default-src 'none'; script-src 'unsafe-inline'""#),
                           "the capture page's policy is not default-src 'none' with an inline script")
        // It names only what it may: getUserMedia, Web Audio and the one handler.
        TestSupport.expect(page.contains("navigator.mediadevices.getusermedia("), "the page does not capture")
        TestSupport.expect(page.contains("webkit.messagehandlers.\(CapturePage.handlerName.lowercased()).postmessage("),
                           "the page does not post through the one handler")
        TestSupport.expectEqual(page.components(separatedBy: "messagehandlers.").count, 2)
        TestSupport.expectEqual(page.components(separatedBy: "<script").count, 2)
        TestSupport.expect(page.contains("video: false"), "the page may ask for video")
        // Echo cancellation, noise suppression and automatic gain off.
        for constraint in ["echocancellation: false", "noisesuppression: false", "autogaincontrol: false", "channelcount: 1"] {
            TestSupport.expect(page.contains(constraint), "the page does not ask for \(constraint)")
        }
        TestSupport.expectEqual(CapturePage.baseURL.scheme, "https")
        TestSupport.expect(CapturePage.baseURL.host?.hasSuffix(".invalid") == true, "the origin's domain may resolve")
        TestSupport.expectEqual(CapturePage.baseURL.host, CapturePage.host)
        TestSupport.expect(page.contains(CapturePage.stopScript.lowercased().replacingOccurrences(of: "();", with: "()")),
                           "the page has no stop function")
    }
}
