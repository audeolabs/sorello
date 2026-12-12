import Accelerate
import CoreML
import DictionaryKit
import Foundation
import Testing
@testable import SpeechEngine

/// The model-independent rules: buckets, words, the TDT decoder, chunks and seams. No model, audio or Core ML.
struct CoreTests {
    @Test func onlyTheFifteenSecondFunction() throws {
        #expect(SpeechCore.encoderSeconds == 15)
        #expect(SpeechCore.chunkSamples == 240_000)
        #expect(SpeechCore.chunkOverlapSamples == 32_000)
        for samples in [1, 480, 2 * 16_000, 4 * 16_000, 64_001, 7 * 16_000, 14 * 16_000, 240_000] {
            #expect(try SpeechCore.bucket(samples: samples) == 15)
        }
        for samples in [0, 240_001, 480_000] {
            #expect(throws: TranscriptionError.invalidAudio) { try SpeechCore.bucket(samples: samples) }
        }
    }

    @Test func wordsStartWhereTheirFirstTokenWasEmitted() throws {
        let tokens = [DecodedToken(id: 0, frame: 2), DecodedToken(id: 1, frame: 3), DecodedToken(id: 2, frame: 5)]
        #expect(try SpeechCore.words(tokens, vocabulary: ["▁Blue", "bird", "▁test."], offset: 100)
                == [HeardWord(text: "Bluebird", start: 100 + 2 * 1280), HeardWord(text: "test.", start: 100 + 5 * 1280)])
        #expect(throws: TranscriptionError.invalidModelOutput) {
            try SpeechCore.words([DecodedToken(id: 3, frame: 0)], vocabulary: ["▁test"], offset: 0)
        }
    }

    @Test func decoderSemantics() throws {
        // An emission whose duration reaches the end must still be returned.
        var predictions: [Int] = []
        let terminal = try SpeechCore.decode(length: 1, predict: { predictions.append($0) }, joint: { _ in (5, 4) },
                                             check: {})
        #expect(terminal == [DecodedToken(id: 5, frame: 0)])
        #expect(predictions == [1024, 5])

        // Zero-duration blanks and ten consecutive emissions must advance.
        var frames: [Int] = []
        let blanks = try SpeechCore.decode(length: 3, predict: { _ in }, joint: { frame in frames.append(frame); return (1024, 0) },
                                           check: {})
        #expect(blanks.isEmpty && frames == [0, 1, 2])
        let capped = try SpeechCore.decode(length: 2, predict: { _ in }, joint: { _ in (2, 0) }, check: {})
        #expect(capped.map(\.frame) == Array(repeating: 0, count: 10) + Array(repeating: 1, count: 10))
        #expect(throws: TranscriptionError.invalidModelOutput) {
            try SpeechCore.decode(length: 1, predict: { _ in }, joint: { _ in (1025, 0) }, check: {})
        }
        #expect(throws: TranscriptionError.invalidModelOutput) {
            try SpeechCore.decode(length: 1, predict: { _ in }, joint: { _ in (1, 5) }, check: {})
        }
        #expect(throws: CancellationError.self) {
            try SpeechCore.decode(length: 1, predict: { _ in }, joint: { _ in (1, 0) }, check: { throw CancellationError() })
        }
    }

    /// DESIGN §3.1: the biased decode keeps the unbiased loop and limits.
    @Test func biasedDecode() throws {
        // Deterministic synthetic logits; the unbiased path returns their plain argmax.
        var generator: UInt64 = 0x9E37_79B9_7F4A_7C15
        func next() -> Float {
            generator = generator &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Float(Int(generator >> 40) % 2000 - 1000) / 100
        }
        let frames = 40
        var table: [[Float]] = []
        for frame in 0..<frames * 12 {
            var row = (0..<1030).map { _ in next() }
            row[1024] += frame % 3 == 0 ? 0 : 12  // mostly blanks, as real audio
            table.append(row)
        }
        func argmax(_ row: ArraySlice<Float>) -> Int {
            var best = row.startIndex
            for index in row.indices where row[index] > row[best] { best = index }
            return best - row.startIndex
        }
        func run(bias: BiasGraph?) throws -> [DecodedToken] {
            var calls = 0
            let buffer = FloatBuffer(count: 1030)
            if let bias {
                return try SpeechCore.decode(length: frames, bias: bias, predict: { _ in }, joint: { _ in
                    let row = table[calls % table.count]
                    calls += 1
                    for (index, value) in row.enumerated() { buffer.pointer[index] = value }
                    return (UnsafePointer(buffer.pointer), argmax(row[0..<1025]), argmax(row[1025..<1030]))
                }, check: {})
            }
            return try SpeechCore.decode(length: frames, predict: { _ in }, joint: { _ in
                let row = table[calls % table.count]
                calls += 1
                return (argmax(row[0..<1025]), argmax(row[1025..<1030]))
            }, check: {})
        }
        let plain = try run(bias: nil)
        #expect(!plain.isEmpty, "Synthetic decode emits tokens")
        #expect(try run(bias: BiasGraph(phrases: [], tokens: 1024)) == plain)
        // Unrelated phrases (tokens never near the argmax) do not change the result.
        #expect(try run(bias: BiasGraph(phrases: [([1023, 1022], 0.25)], tokens: 1024)) == plain)
        #expect(try run(bias: BiasGraph(phrases: [([7], 4)], tokens: 1024)) != plain, "A strong boost changes decoding")

        // State advances on emissions only, so a two-token phrase gets its depth-2 bonus.
        let graph = try BiasGraph(phrases: [([1, 2], 1)], tokens: 1024)
        let scripted: [[Int: Float]] = [[1: 1, 1024: 0, 1025: 5], [1024: 1, 1025: 5], [2: 0, 1024: 4, 1025: 5]]
        var step = 0
        var predicted: [Int] = []
        let buffer = FloatBuffer(count: 1030)
        let tokens = try SpeechCore.decode(length: 3, bias: graph, predict: { predicted.append($0) }, joint: { _ in
            var row = [Float](repeating: -100, count: 1030)
            for (index, value) in scripted[step] { row[index] = value }
            step += 1
            for (index, value) in row.enumerated() { buffer.pointer[index] = value }
            return (UnsafePointer(buffer.pointer), argmax(row[0..<1025]), 1)
        }, check: {})
        // Frame 2: 0 + 1.414 * (1 + 3 ln 2) = 4.35 beats the blank's 4.
        #expect(tokens == [DecodedToken(id: 1, frame: 0), DecodedToken(id: 2, frame: 2)])
        #expect(predicted == [1024, 1, 2])
        #expect(throws: TranscriptionError.invalidModelOutput) {
            try SpeechCore.decode(length: 1, bias: graph, predict: { _ in },
                                  joint: { _ in (UnsafePointer(buffer.pointer), 1024, 5) }, check: {})
        }
        #expect(throws: CancellationError.self) {
            try SpeechCore.decode(length: 1, bias: graph, predict: { _ in },
                                  joint: { _ in (UnsafePointer(buffer.pointer), 1024, 1) },
                                  check: { throw CancellationError() })
        }
    }

    /// Silence must normalize to finite zero features without a model file.
    @Test func silentFeatures() throws {
        let frontend = try VDSPFrontEnd(window: [Float](repeating: 1, count: 400), fb: [Float](repeating: 0, count: 128 * 257))
        let silence = frontend.compute([Float](repeating: 0, count: 480))
        #expect(silence.valid == 3 && silence.frames == 4)
        #expect(silence.features.allSatisfy { $0.isFinite && $0 == 0 }, "Silence features must remain zero")
    }

    /// Front end must stay bit-identical to the reference implementation across tones, noise, lengths from 480 to
    /// 240,000 samples, repeated calls (proving scratch reuse never leaks stale data), and strided output buffers.
    @Test func frontEndNumericalParityAndScratchReuse() throws {
        var window = [Float](repeating: 0, count: 400)
        for i in 0..<400 { window[i] = Float(0.5 - 0.5 * cos(2 * Double.pi * Double(i) / 400)) }
        var fb = [Float](repeating: 0, count: 128 * 257)
        for m in 0..<128 {
            let bin = (m * 255) / 127
            fb[m * 257 + bin] = 0.6
            if bin + 1 < 257 { fb[m * 257 + bin + 1] = 0.4 }
        }
        let frontend = try VDSPFrontEnd(window: window, fb: fb)

        // Independent reference matching the original pre-optimization implementation (separate DFT setup + vDSP_mmul).
        let refDFT = try #require(vDSP_DFT_zrop_CreateSetup(nil, vDSP_Length(512), .FORWARD))
        defer { vDSP_DFT_DestroySetup(refDFT) }
        var impRe = [Float](repeating: 0, count: 256), impIm = impRe, impOutR = impRe, impOutI = impRe
        impRe[0] = 1
        vDSP_DFT_Execute(refDFT, &impRe, &impIm, &impOutR, &impOutI)
        let refScale = 1 / impOutR[1]
        var w512 = [Float](repeating: 0, count: 512)
        for i in 0..<400 { w512[56 + i] = window[i] }

        func reference(_ pcm: [Float]) -> [Float] {
            let n = pcm.count, nFFT = 512, half = 256, pad = 256, hop = 160, bins = 257, features = 128
            let valid = n / hop, frames = valid + 1
            var padded = [Float](repeating: 0, count: n + 2 * pad)
            if n > 0 {
                padded[pad] = pcm[0]
                for i in 1..<n { padded[pad + i] = pcm[i] - 0.97 * pcm[i - 1] }
            }
            var power = [Float](repeating: 0, count: bins * frames)
            var fr = [Float](repeating: 0, count: nFFT)
            var even = [Float](repeating: 0, count: half), odd = even, outR = even, outI = even
            var re = [Float](repeating: 0, count: bins), im = re
            padded.withUnsafeBufferPointer { p in
                guard let base = p.baseAddress else { return }
                for f in 0..<frames {
                    vDSP_vmul(base + f * hop, 1, w512, 1, &fr, 1, vDSP_Length(nFFT))
                    for k in 0..<half { even[k] = fr[2 * k]; odd[k] = fr[2 * k + 1] }
                    vDSP_DFT_Execute(refDFT, &even, &odd, &outR, &outI)
                    re[0] = outR[0] * refScale; im[0] = 0
                    re[half] = outI[0] * refScale; im[half] = 0
                    for k in 1..<half { re[k] = outR[k] * refScale; im[k] = outI[k] * refScale }
                    for k in 0..<bins {
                        let mag = (re[k] * re[k] + im[k] * im[k]).squareRoot()
                        power[k * frames + f] = mag * mag
                    }
                }
            }
            var mel = [Float](repeating: 0, count: features * frames)
            vDSP_mmul(fb, 1, power, 1, &mel, 1, vDSP_Length(features), vDSP_Length(frames), vDSP_Length(bins))
            let logGuard = Float(pow(2.0, -24.0))
            for i in 0..<mel.count { mel[i] = log(mel[i] + logGuard) }
            for c in 0..<features {
                let row = c * frames
                var sum = 0.0
                for f in 0..<valid { sum += Double(mel[row + f]) }
                let mean = Float(sum / Double(valid))
                var sq = 0.0
                for f in 0..<valid { let d = Double(mel[row + f] - mean); sq += d * d }
                var std = Float((sq / Double(valid - 1)).squareRoot())
                if std.isNaN { std = 0 }
                std += 1e-5
                for f in 0..<frames { mel[row + f] = f < valid ? (mel[row + f] - mean) / std : 0 }
            }
            return mel
        }

        // Order tests long -> short -> full 15 s -> shortest (480) to prove scratch reuse never leaks stale tail frames.
        let signals: [(String, [Float])] = [
            ("tone 440 Hz", Signals.tone(0.15, level: -18, frequency: 440)),
            ("tone 880 Hz", Signals.tone(0.05, level: -22, frequency: 880)),
            ("tone 3700 Hz quiet", Signals.tone(0.1, level: -60, frequency: 3700)),
            ("noise -20 dB", Array(Signals.noise(1, level: -20, seed: 7).prefix(4800))),
            ("noise -75 dB", Array(Signals.noise(1, level: -75, seed: 11).prefix(4800))),
            ("full 15 s chunk", Signals.tone(15.0, level: -20, frequency: 523)),
            ("min 480 samples", Array(Signals.tone(0.05, level: -12, frequency: 1200).prefix(480))),
        ]
        for (label, pcm) in signals {
            let actual = frontend.compute(pcm)
            let expected = reference(pcm)
            #expect(actual.features.count == expected.count, "\(label)")
            let exact = zip(actual.features, expected).allSatisfy { $0.bitPattern == $1.bitPattern }
            #expect(exact, "Front end must be bit-identical to reference on \(label)")

            // Strided write into a pre-filled buffer must match bit-for-bit and zero trailing columns.
            let stride = actual.frames + 17
            var strided = [Float](repeating: 99, count: 128 * stride)
            strided.withUnsafeMutableBufferPointer { buf in
                guard let base = buf.baseAddress else { return }
                let info = frontend.compute(pcm, into: base, stride: stride)
                #expect(info.frames == actual.frames && info.valid == actual.valid)
            }
            for c in 0..<128 {
                for f in 0..<actual.frames {
                    #expect(strided[c * stride + f].bitPattern == actual.features[c * actual.frames + f].bitPattern,
                            "Strided output mismatch on \(label)")
                }
                for f in actual.valid..<stride {
                    #expect(strided[c * stride + f] == 0, "Padding column must be zeroed on \(label)")
                }
            }
        }
    }

    /// BLAS/vForce NativeWeights and NativeMath must match scalar reference math across all EncoderFrames layouts,
    /// LSTM prediction steps, and joint logits.
    @Test func nativeMathNumericalParity() throws {
        let h = NativeWeights.hidden, g = 4 * h, d = NativeWeights.dModel
        let v = NativeWeights.vocabPlusBlank, o = NativeWeights.outputs
        func fill(_ count: Int, scale: Float, salt: Int) -> [Float] {
            var a = [Float](repeating: 0, count: count)
            for i in 0..<count {
                let bits = ((i &+ salt) &* 2654435761) & 0xFF
                a[i] = Float(bits - 128) * scale
            }
            return a
        }
        var embed = fill(v * h, scale: 1e-3, salt: 1)
        for i in ((v - 1) * h)..<(v * h) { embed[i] = 0 }
        let wih0 = fill(g * h, scale: 1e-3, salt: 2)
        let whh0 = fill(g * h, scale: 1e-3, salt: 3)
        let bih0 = fill(g, scale: 1e-3, salt: 4)
        let bhh0 = fill(g, scale: 1e-3, salt: 5)
        let wih1 = fill(g * h, scale: 1e-3, salt: 6)
        let whh1 = fill(g * h, scale: 1e-3, salt: 7)
        let bih1 = fill(g, scale: 1e-3, salt: 8)
        let bhh1 = fill(g, scale: 1e-3, salt: 9)
        let encW = fill(h * d, scale: 1e-3, salt: 10)
        let encB = fill(h, scale: 1e-3, salt: 11)
        let predW = fill(h * h, scale: 1e-3, salt: 12)
        let predB = fill(h, scale: 1e-3, salt: 13)
        let outW = fill(o * h, scale: 1e-3, salt: 14)
        let outB = fill(o, scale: 1e-3, salt: 15)

        let weights = try NativeWeights(tensors: [
            "decoder.prediction.embed.weight": embed,
            "decoder.prediction.dec_rnn.lstm.weight_ih_l0": wih0,
            "decoder.prediction.dec_rnn.lstm.weight_hh_l0": whh0,
            "decoder.prediction.dec_rnn.lstm.bias_ih_l0": bih0,
            "decoder.prediction.dec_rnn.lstm.bias_hh_l0": bhh0,
            "decoder.prediction.dec_rnn.lstm.weight_ih_l1": wih1,
            "decoder.prediction.dec_rnn.lstm.weight_hh_l1": whh1,
            "decoder.prediction.dec_rnn.lstm.bias_ih_l1": bih1,
            "decoder.prediction.dec_rnn.lstm.bias_hh_l1": bhh1,
            "joint.enc.weight": encW, "joint.enc.bias": encB,
            "joint.pred.weight": predW, "joint.pred.bias": predB,
            "joint.joint_net.2.weight": outW, "joint.joint_net.2.bias": outB,
        ])
        let math = NativeMath(weights)

        // Independent reference dot product via vDSP_dotpr (avoids 10+ s debug loops while testing mapped BLAS/vForce).
        func dot(_ a: UnsafePointer<Float>, _ b: UnsafePointer<Float>, _ n: Int) -> Float {
            var result: Float = 0
            vDSP_dotpr(a, 1, b, 1, &result, vDSP_Length(n))
            return result
        }

        // Test project() across [1, T, 1024] (row-major), [1, 1024, T] (channel-first), and non-unit-stride fallback.
        let framesCount = 5
        var rawFrames = [Float](repeating: 0, count: framesCount * d)
        for i in 0..<rawFrames.count { rawFrames[i] = Float((i % 53) - 26) * 0.02 }

        let rowMajor = try MLMultiArray(shape: [1, NSNumber(value: framesCount), NSNumber(value: d)], dataType: .float32)
        let rmPtr = rowMajor.dataPointer.bindMemory(to: Float.self, capacity: rowMajor.count)
        for t in 0..<framesCount { for k in 0..<d { rmPtr[t * d + k] = rawFrames[t * d + k] } }

        let chanFirst = try MLMultiArray(shape: [1, NSNumber(value: d), NSNumber(value: framesCount)], dataType: .float32)
        let cfPtr = chanFirst.dataPointer.bindMemory(to: Float.self, capacity: chanFirst.count)
        for t in 0..<framesCount { for k in 0..<d { cfPtr[k * framesCount + t] = rawFrames[t * d + k] } }

        let stridedStorage = FloatBuffer(count: framesCount * 2 * d)
        for t in 0..<framesCount { for k in 0..<d { stridedStorage.pointer[t * 2 * d + k * 2] = rawFrames[t * d + k] } }
        let nonUnit = EncoderFrames(count: framesCount, hiddenStride: 2, timeStride: 2 * d,
                                    base: stridedStorage.pointer, owner: stridedStorage)

        let projRM = FloatBuffer(count: framesCount * h)
        let projCF = FloatBuffer(count: framesCount * h)
        let projNU = FloatBuffer(count: framesCount * h)
        math.project(try EncoderFrames(rowMajor, validLength: framesCount), length: framesCount, into: projRM.pointer)
        math.project(try EncoderFrames(chanFirst, validLength: framesCount), length: framesCount, into: projCF.pointer)
        math.project(nonUnit, length: framesCount, into: projNU.pointer)

        var maxProjDiff: Float = 0
        rawFrames.withUnsafeBufferPointer { rf in
            encW.withUnsafeBufferPointer { ew in
                let rfBase = rf.baseAddress!, ewBase = ew.baseAddress!
                for t in 0..<framesCount {
                    for j in 0..<h {
                        let ref = encB[j] + dot(rfBase + t * d, ewBase + j * d, d)
                        maxProjDiff = max(maxProjDiff, abs(projRM.pointer[t * h + j] - ref))
                        maxProjDiff = max(maxProjDiff, abs(projCF.pointer[t * h + j] - ref))
                        maxProjDiff = max(maxProjDiff, abs(projNU.pointer[t * h + j] - ref))
                    }
                }
            }
        }
        #expect(maxProjDiff < 1e-4, "project() max diff \(maxProjDiff)")

        // Test predict() and joint() over 3 tokens against independent reference.
        func sigmoid(_ x: Float) -> Float { 1 / (1 + exp(-x)) }
        var hRef = [Float](repeating: 0, count: 2 * h), cRef = hRef
        var hAct = [Float](repeating: 0, count: 2 * h), cAct = hAct
        var gAct = [Float](repeating: 0, count: h), zAct = gAct
        let logitsAct = FloatBuffer(count: o)

        for (step, token) in [1024, 7, 42].enumerated() {
            math.predict(token, h: &hAct, c: &cAct, g: &gAct)
            var gates0 = [Float](repeating: 0, count: g)
            embed.withUnsafeBufferPointer { em in
                wih0.withUnsafeBufferPointer { wi in
                    whh0.withUnsafeBufferPointer { wh in
                        hRef.withUnsafeBufferPointer { hr in
                            for r in 0..<g {
                                gates0[r] = bih0[r] + bhh0[r]
                                    + dot(wi.baseAddress! + r * h, em.baseAddress! + token * h, h)
                                    + dot(wh.baseAddress! + r * h, hr.baseAddress!, h)
                            }
                        }
                    }
                }
            }
            for k in 0..<h {
                let i = sigmoid(gates0[k]), f = sigmoid(gates0[h + k]), gv = tanh(gates0[2 * h + k]), ov = sigmoid(gates0[3 * h + k])
                cRef[k] = f * cRef[k] + i * gv
                hRef[k] = ov * tanh(cRef[k])
            }
            var gates1 = [Float](repeating: 0, count: g)
            wih1.withUnsafeBufferPointer { wi in
                whh1.withUnsafeBufferPointer { wh in
                    hRef.withUnsafeBufferPointer { hr in
                        for r in 0..<g {
                            gates1[r] = bih1[r] + bhh1[r]
                                + dot(wi.baseAddress! + r * h, hr.baseAddress!, h)
                                + dot(wh.baseAddress! + r * h, hr.baseAddress! + h, h)
                        }
                    }
                }
            }
            for k in 0..<h {
                let i = sigmoid(gates1[k]), f = sigmoid(gates1[h + k]), gv = tanh(gates1[2 * h + k]), ov = sigmoid(gates1[3 * h + k])
                cRef[h + k] = f * cRef[h + k] + i * gv
                hRef[h + k] = ov * tanh(cRef[h + k])
            }
            var gRef = [Float](repeating: 0, count: h)
            predW.withUnsafeBufferPointer { pw in
                hRef.withUnsafeBufferPointer { hr in
                    for r in 0..<h { gRef[r] = predB[r] + dot(pw.baseAddress! + r * h, hr.baseAddress! + h, h) }
                }
            }
            var maxPredDiff: Float = 0
            for k in 0..<h { maxPredDiff = max(maxPredDiff, abs(gAct[k] - gRef[k])) }
            #expect(maxPredDiff < 1e-4, "predict() step \(step) max diff \(maxPredDiff)")

            let decision = math.joint(f: projCF.pointer + step * h, g: &gAct, z: &zAct, logits: logitsAct.pointer)
            var zRef = [Float](repeating: 0, count: h)
            for k in 0..<h { zRef[k] = max(0, projCF.pointer[step * h + k] + gRef[k]) }
            var logitsRef = [Float](repeating: 0, count: o)
            outW.withUnsafeBufferPointer { ow in
                zRef.withUnsafeBufferPointer { zr in
                    for r in 0..<o { logitsRef[r] = outB[r] + dot(ow.baseAddress! + r * h, zr.baseAddress!, h) }
                }
            }
            var maxLogitDiff: Float = 0
            for r in 0..<o { maxLogitDiff = max(maxLogitDiff, abs(logitsAct.pointer[r] - logitsRef[r])) }
            #expect(maxLogitDiff < 1e-4, "joint() step \(step) max diff \(maxLogitDiff)")
            let expectedTok = (0..<1025).max(by: { logitsRef[$0] < logitsRef[$1] }) ?? 0
            let expectedDur = (0..<5).max(by: { logitsRef[1025 + $0] < logitsRef[1025 + $1] }) ?? 0
            #expect(decision.0 == expectedTok && decision.1 == expectedDur)
        }

        // Write the same tensors to disk and verify:
        // 1. Owned-bytes NativeWeights(directory:) stays immune to later file mutation/truncation on disk.
        // 2. A read-only `.alwaysMapped` file keeps its backing pointer zero-copy through NativeBlob -> NativeWeights.
        // 3. A misaligned preloaded Data slice is copied into 4-byte-aligned storage and produces bit-identical math.
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("MappedWeights-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let namedTensors: [(String, [Int], [Float])] = [
            ("decoder.prediction.embed.weight", [v, h], embed),
            ("decoder.prediction.dec_rnn.lstm.weight_ih_l0", [g, h], wih0),
            ("decoder.prediction.dec_rnn.lstm.weight_hh_l0", [g, h], whh0),
            ("decoder.prediction.dec_rnn.lstm.bias_ih_l0", [g], bih0),
            ("decoder.prediction.dec_rnn.lstm.bias_hh_l0", [g], bhh0),
            ("decoder.prediction.dec_rnn.lstm.weight_ih_l1", [g, h], wih1),
            ("decoder.prediction.dec_rnn.lstm.weight_hh_l1", [g, h], whh1),
            ("decoder.prediction.dec_rnn.lstm.bias_ih_l1", [g], bih1),
            ("decoder.prediction.dec_rnn.lstm.bias_hh_l1", [g], bhh1),
            ("joint.enc.weight", [h, d], encW),
            ("joint.enc.bias", [h], encB),
            ("joint.pred.weight", [h, h], predW),
            ("joint.pred.bias", [h], predB),
            ("joint.joint_net.2.weight", [o, h], outW),
            ("joint.joint_net.2.bias", [o], outB),
        ]
        var blobData = Data()
        var manifestTensors: [[String: Any]] = []
        for (name, shape, values) in namedTensors {
            let offset = blobData.count
            let bytes = values.count * MemoryLayout<Float>.size
            values.withUnsafeBytes { blobData.append(contentsOf: $0) }
            manifestTensors.append(["name": name, "shape": shape, "offset": offset, "bytes": bytes])
        }
        let blobSHA = SpeechCore.sha256(blobData)
        let blobURL = directory.appendingPathComponent("decoder_joint.f32bin")
        try blobData.write(to: blobURL)
        let manifestData = try JSONSerialization.data(withJSONObject: [
            "file": "decoder_joint.f32bin", "sha256": blobSHA, "tensors": manifestTensors,
        ])
        try manifestData.write(to: directory.appendingPathComponent("decoder_joint.json"))

        // Owned load from disk (separate copy in another file so we can truncate it while verifying mapped zero-copy).
        let ownedDirectory = FileManager.default.temporaryDirectory.appendingPathComponent("OwnedWeights-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: ownedDirectory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: ownedDirectory) }
        let ownedBlobURL = ownedDirectory.appendingPathComponent("decoder_joint.f32bin")
        try blobData.write(to: ownedBlobURL)
        try manifestData.write(to: ownedDirectory.appendingPathComponent("decoder_joint.json"))
        let ownedMath = NativeMath(try NativeWeights(directory: ownedDirectory))
        // Truncate and overwrite the on-disk file after loading: owned weights must remain valid and unchanged.
        try Data().write(to: ownedBlobURL)

        let mappedInput = try Data(contentsOf: blobURL, options: .alwaysMapped)
        let mappedBlob = try NativeBlob(json: manifestData, preloadedBlob: mappedInput,
                                        preloadedFile: "decoder_joint.f32bin", manifestSHA256: blobSHA,
                                        directory: directory)
        let mappedBase = mappedBlob.data.withUnsafeBytes(\.baseAddress)
        let inputBase = mappedInput.withUnsafeBytes(\.baseAddress)
        #expect(mappedBase != nil && mappedBase == inputBase, "Mapped blob must stay zero-copy")
        let mappedMath = NativeMath(try NativeWeights(blob: mappedBlob))

        let misalignedSlice = (Data([0x5A]) + blobData).dropFirst()
        let misalignedBlob = try NativeBlob(json: manifestData, preloadedBlob: misalignedSlice,
                                            preloadedFile: "decoder_joint.f32bin", manifestSHA256: blobSHA,
                                            directory: directory)
        let alignedBase = misalignedBlob.data.withUnsafeBytes(\.baseAddress)
        let sliceBase = misalignedSlice.withUnsafeBytes(\.baseAddress)
        #expect(alignedBase != nil && Int(bitPattern: alignedBase!) % MemoryLayout<Float>.alignment == 0,
                "Misaligned slice must be re-aligned for Float access")
        #expect(alignedBase != sliceBase, "Misaligned slice must be copied into aligned storage")
        let misalignedMath = NativeMath(try NativeWeights(blob: misalignedBlob))

        for (label, candidate) in [("owned-after-truncate", ownedMath), ("mapped", mappedMath), ("misaligned", misalignedMath)] {
            let proj = FloatBuffer(count: framesCount * h)
            candidate.project(try EncoderFrames(chanFirst, validLength: framesCount), length: framesCount, into: proj.pointer)
            for i in 0..<(framesCount * h) {
                #expect(proj.pointer[i].bitPattern == projCF.pointer[i].bitPattern, "\(label) project mismatch at \(i)")
            }
            var hCand = [Float](repeating: 0, count: 2 * h), cCand = hCand
            var gCand = [Float](repeating: 0, count: h), zCand = gCand
            let logitsCand = FloatBuffer(count: o)
            var hBase = [Float](repeating: 0, count: 2 * h), cBase = hBase
            var gBase = [Float](repeating: 0, count: h), zBase = gBase
            let logitsBase = FloatBuffer(count: o)
            for (step, token) in [1024, 7, 42].enumerated() {
                math.predict(token, h: &hBase, c: &cBase, g: &gBase)
                candidate.predict(token, h: &hCand, c: &cCand, g: &gCand)
                #expect(zip(gBase, gCand).allSatisfy { $0.bitPattern == $1.bitPattern }, "\(label) predict mismatch at step \(step)")
                let dBase = math.joint(f: projCF.pointer + step * h, g: &gBase, z: &zBase, logits: logitsBase.pointer)
                let dCand = candidate.joint(f: proj.pointer + step * h, g: &gCand, z: &zCand, logits: logitsCand.pointer)
                #expect(dBase == dCand, "\(label) joint decision mismatch at step \(step)")
                for r in 0..<o {
                    #expect(logitsBase.pointer[r].bitPattern == logitsCand.pointer[r].bitPattern,
                            "\(label) logits mismatch at step \(step), row \(r)")
                }
            }
        }

        // A non-zero blank embedding row in a preloaded blob must be rejected.
        var badEmbed = blobData
        var nonZero: Float = 0.25
        withUnsafeBytes(of: &nonZero) { raw in
            badEmbed.replaceSubrange(((v - 1) * h * 4)..<((v - 1) * h * 4 + 4), with: raw)
        }
        let badSHA = SpeechCore.sha256(badEmbed)
        let badManifest = try JSONSerialization.data(withJSONObject: [
            "file": "decoder_joint.f32bin", "sha256": badSHA, "tensors": manifestTensors,
        ])
        let badBlob = try NativeBlob(json: badManifest, preloadedBlob: badEmbed,
                                     preloadedFile: "decoder_joint.f32bin", manifestSHA256: badSHA,
                                     directory: directory)
        #expect(throws: TranscriptionError.invalidModelFile) { try NativeWeights(blob: badBlob) }
    }

    /// Shared deterministic synthetic decoder/joint tensors (filled via vDSP so debug-mode setup takes milliseconds
    /// rather than starving parallel tests) with distinct per-token embedding rows so incorrect cache lookups cannot
    /// accidentally alias another token's row.
    private static let sharedSyntheticTensors: [String: [Float]] = {
        let h = NativeWeights.hidden, g = 4 * h, d = NativeWeights.dModel
        let v = NativeWeights.vocabPlusBlank, o = NativeWeights.outputs
        // Base deterministic pseudo-random tile (4096 floats, fast even in -Onone).
        var state: UInt64 = 0x9E37_79B9_7F4A_7C15
        var tile = [Float](repeating: 0, count: 4096)
        for i in 0..<tile.count {
            state ^= state << 13; state ^= state >> 7; state ^= state << 17
            tile[i] = Float(Int(state & 0xFFFF) - 32768) / 32768.0
        }
        func fill(_ count: Int, scale: Float, salt: Int) -> [Float] {
            var out = [Float](repeating: 0, count: count)
            tile.withUnsafeBufferPointer { tp in
                out.withUnsafeMutableBufferPointer { op in
                    guard let tBase = tp.baseAddress, let oBase = op.baseAddress else { return }
                    var offset = 0
                    var block = 0
                    while offset < count {
                        let start = (salt &* 131 &+ block &* 257) & 2047
                        let take = min(count - offset, 2048)
                        var s = scale * (block & 1 == 0 ? 1 : -1)
                        var bias: Float = 0
                        vDSP_vsmsa(tBase + start, 1, &s, &bias, oBase + offset, 1, vDSP_Length(take))
                        offset += take
                        block += 1
                    }
                }
            }
            return out
        }
        // Distinct embedding row per token: each row gets a unique offset and affine transform via vDSP.
        var embed = [Float](repeating: 0, count: v * h)
        tile.withUnsafeBufferPointer { tp in
            embed.withUnsafeMutableBufferPointer { ep in
                guard let tBase = tp.baseAddress, let eBase = ep.baseAddress else { return }
                for token in 0..<(v - 1) {
                    let start = (token &* 97) & 2047
                    var s = Float(0.05 + Double(token % 37) * 0.004) * (token & 1 == 0 ? 1 : -1)
                    var bias = Float(token - 512) * 1e-4
                    vDSP_vsmsa(tBase + start, 1, &s, &bias, eBase + token * h, 1, vDSP_Length(h))
                }
            }
        }
        var defaultOutB = fill(o, scale: 0.5, salt: 115)
        // Prefer duration bin 1 so synthetic decodes visit many frames and emit repeating tokens.
        defaultOutB[1025] = -2; defaultOutB[1026] = 2; defaultOutB[1027] = -1; defaultOutB[1028] = -2; defaultOutB[1029] = -3
        return [
            "decoder.prediction.embed.weight": embed,
            "decoder.prediction.dec_rnn.lstm.weight_ih_l0": fill(g * h, scale: 0.05, salt: 102),
            "decoder.prediction.dec_rnn.lstm.weight_hh_l0": fill(g * h, scale: 0.05, salt: 103),
            "decoder.prediction.dec_rnn.lstm.bias_ih_l0": fill(g, scale: 0.05, salt: 104),
            "decoder.prediction.dec_rnn.lstm.bias_hh_l0": fill(g, scale: 0.05, salt: 105),
            "decoder.prediction.dec_rnn.lstm.weight_ih_l1": fill(g * h, scale: 0.05, salt: 106),
            "decoder.prediction.dec_rnn.lstm.weight_hh_l1": fill(g * h, scale: 0.05, salt: 107),
            "decoder.prediction.dec_rnn.lstm.bias_ih_l1": fill(g, scale: 0.05, salt: 108),
            "decoder.prediction.dec_rnn.lstm.bias_hh_l1": fill(g, scale: 0.05, salt: 109),
            "joint.enc.weight": fill(h * d, scale: 0.05, salt: 110),
            "joint.enc.bias": fill(h, scale: 0.05, salt: 111),
            "joint.pred.weight": fill(h * h, scale: 0.05, salt: 112),
            "joint.pred.bias": fill(h, scale: 0.05, salt: 113),
            "joint.joint_net.2.weight": fill(o * h, scale: 0.05, salt: 114),
            "joint.joint_net.2.bias": defaultOutB,
        ]
    }()

    /// All logits tie, including duration zero. Token 7 wins nine times before the two phrases
    /// disagree. Resuming with a reset symbol count would emit extra tokens on the first frame.
    @Test func splitAtTheZeroDurationSymbolCap() throws {
        var tensors = Self.sharedSyntheticTensors
        tensors["joint.joint_net.2.weight"] = Array(repeating: 0, count: NativeWeights.outputs * NativeWeights.hidden)
        tensors["joint.joint_net.2.bias"] = Array(repeating: 0, count: NativeWeights.outputs)
        let math = NativeMath(try NativeWeights(tensors: tensors))
        let prefix = Array(repeating: 7, count: 9)
        let base = BiasGraph.build(phrases: [(prefix + [7], 2)])
        let bias = try StrengthBias(base: base, surfaces: [prefix + [8]])
        let buffer = FloatBuffer(count: 2 * NativeWeights.hidden)
        let chunk = StrengthChunk(projection: Projection(buffer: buffer, frames: 2, bytes: buffer.count * 4), bias: bias)
        for strength in StrengthBias.strengths {
            let tokens = try chunk.decode(strength, math: math, check: {})
            let ids = prefix + [strength > 2 ? 8 : 7]
            #expect(tokens == [0, 1].flatMap { frame in ids.map { DecodedToken(id: $0, frame: frame) } })
        }
    }

    @Test func strengthPathsResumeAtTheSameTokenAndFrameAndRespectCancellation() throws {
        let weights = try NativeWeights(tensors: Self.sharedSyntheticTensors)
        let samples = FloatBuffer((0..<(12 * NativeWeights.hidden)).map { Float($0 % 41 - 20) * 0.05 })
        let projection = Projection(buffer: samples, frames: 12, bytes: samples.count * 4)
        let fixed: [(tokens: [Int], strength: Float)] = [([7, 13], 2.1), ([42], 2.5)]
        let surfaces = [[7, 21], [13, 42]]
        let bias = try StrengthBias(base: BiasGraph.build(phrases: fixed), surfaces: surfaces)
        for threads in [1, 2, 4] {
            let math = NativeMath(weights, maxThreads: threads)
            let chunk = StrengthChunk(projection: projection, bias: bias)
            var distinct = Set<[Int]>()
            for strength in StrengthBias.strengths {
                let graph = BiasGraph.build(phrases: fixed + surfaces.map { ($0, strength) })
                let expected = try math.decode(frames: projection.frames, projection: samples.pointer, bias: graph, check: {})
                let actual = try chunk.decode(strength, math: math, check: {})
                #expect(actual == expected)
                distinct.insert(actual.map(\.id))
            }
            #expect(distinct.count > 1)
            let stopped = StrengthChunk(projection: projection, bias: bias)
            var checks = 0
            #expect(throws: CancellationError.self) {
                try stopped.decode(1, math: math) {
                    checks += 1
                    if checks == 4 { throw CancellationError() }
                }
            }
            #expect(checks == 4 && math.decodeScratchIsZeroed)
            let fresh = StrengthChunk(projection: projection, bias: bias)
            let reference = try fresh.decode(1, math: math, check: {})
            #expect(try stopped.decode(1, math: math, check: {}) == reference)
            let shared = try StrengthBias(base: nil, surfaces: [[99]])
            let cached = StrengthChunk(projection: projection, bias: shared)
            _ = try cached.decode(1, math: math, check: {})
            #expect(throws: CancellationError.self) {
                try cached.decode(1.41, math: math) { throw CancellationError() }
            }
        }
    }

    /// Bounded token-projection memoization (including distinct rows, >64 tokens, eviction, and cache wipe), initial
    /// blank-state reuse, and row-sharded parallel decoding must match uncached single-threaded decoding across
    /// repeated calls, dictionary bias, and mid-decode cancellation.
    @Test func nativeMathDecodeParityAndCacheEviction() throws {
        let h = NativeWeights.hidden, o = NativeWeights.outputs
        let weights = try NativeWeights(tensors: Self.sharedSyntheticTensors)

        // 1. Direct predict() bit-for-bit parity across eviction + revisit of displaced tokens, >64 simultaneously
        //    cached entries, cache clear, and blank token.
        let uncached = NativeMath(weights, cacheCapacity: 0, maxThreads: 1)
        let smallCache = NativeMath(weights, cacheCapacity: 3, maxThreads: 1)
        let fullCache = NativeMath(weights, cacheCapacity: NativeMath.defaultCacheCapacity, maxThreads: 1)
        var hRef = [Float](repeating: 0, count: 2 * h), cRef = hRef, gRef = [Float](repeating: 0, count: h)
        var hSmall = hRef, cSmall = cRef, gSmall = gRef
        var hFull = hRef, cFull = cRef, gFull = gRef
        // Phase A: fill smallCache (cap 3) with [5, 12, 99], heat 5 & 12 to freq 3, evict 99 with [200, 200] (freq 2 > 1),
        // then immediately revisit displaced token 99 (catching any missing reverse-map invalidation) and cached tokens.
        var tokenSeq = [1024, 5, 12, 99, 5, 5, 12, 12, 200, 200, 99, 5, 12, 200, 99, 1024]
        // Phase B: populate >64 (72) distinct tokens simultaneously in fullCache BEFORE clearing, revisit entries above
        // slot 64, then clear both caches and revisit again.
        for tok in 0..<72 { tokenSeq.append(tok) }
        tokenSeq.append(contentsOf: [0, 35, 65, 71])
        let clearStep = tokenSeq.count
        tokenSeq.append(contentsOf: [0, 5, 65, 71, 99, 1024])
        for (step, token) in tokenSeq.enumerated() {
            if step == clearStep {
                let smallBefore = smallCache.tokenCacheSnapshot
                let fullBefore = fullCache.tokenCacheSnapshot
                #expect(smallBefore.count == 3 && smallBefore.hasStorage && smallBefore.anySlotMapped && smallBefore.anyFrequencyNonZero,
                        "smallCache must be populated before clearTokenCache()")
                #expect(fullBefore.count > 64 && fullBefore.hasStorage && fullBefore.anySlotMapped && fullBefore.anyFrequencyNonZero,
                        "fullCache must hold >64 populated entries before clearTokenCache()")
                smallCache.clearTokenCache()
                fullCache.clearTokenCache()
                let smallAfter = smallCache.tokenCacheSnapshot
                let fullAfter = fullCache.tokenCacheSnapshot
                #expect(smallAfter.count == 0 && !smallAfter.hasStorage && !smallAfter.anySlotMapped && !smallAfter.anyFrequencyNonZero,
                        "smallCache storage, slot maps, and frequencies must all be wiped by clearTokenCache()")
                #expect(fullAfter.count == 0 && !fullAfter.hasStorage && !fullAfter.anySlotMapped && !fullAfter.anyFrequencyNonZero,
                        "fullCache storage, slot maps, and frequencies must all be wiped by clearTokenCache()")
            }
            uncached.predict(token, h: &hRef, c: &cRef, g: &gRef)
            smallCache.predict(token, h: &hSmall, c: &cSmall, g: &gSmall)
            fullCache.predict(token, h: &hFull, c: &cFull, g: &gFull)
            #expect(zip(gRef, gSmall).allSatisfy { $0.bitPattern == $1.bitPattern }, "smallCache predict mismatch at \(step)")
            #expect(zip(hRef, hSmall).allSatisfy { $0.bitPattern == $1.bitPattern }, "smallCache h mismatch at \(step)")
            #expect(zip(cRef, cSmall).allSatisfy { $0.bitPattern == $1.bitPattern }, "smallCache c mismatch at \(step)")
            #expect(zip(gRef, gFull).allSatisfy { $0.bitPattern == $1.bitPattern }, "fullCache predict mismatch at \(step)")
        }

        // 2. Full decode() parity across cache capacities, thread counts (including fused 0-cap 4T), bias, and cancel.
        let frameCount = 6
        let projection = FloatBuffer(count: frameCount * h)
        for t in 0..<frameCount {
            for k in 0..<h {
                projection.pointer[t * h + k] = Float(((t &* 31 &+ k &* 7) % 41) - 20) * 0.05
            }
        }
        func referenceDecode(bias: BiasGraph?) throws -> [DecodedToken] {
            var hBuf = [Float](repeating: 0, count: 2 * h), cBuf = hBuf
            var gBuf = [Float](repeating: 0, count: h), zBuf = gBuf
            let logits = FloatBuffer(count: o)
            if let bias {
                return try SpeechCore.decode(length: frameCount, bias: bias, predict: { token in
                    uncached.predict(token, h: &hBuf, c: &cBuf, g: &gBuf)
                }, joint: { frame in
                    let decision = uncached.joint(f: projection.pointer + frame * h, g: &gBuf, z: &zBuf, logits: logits.pointer)
                    guard UnsafeBufferPointer(start: logits.pointer, count: o).allSatisfy(\.isFinite) else {
                        throw TranscriptionError.invalidModelOutput
                    }
                    return (UnsafePointer(logits.pointer), decision.0, decision.1)
                }, check: {})
            }
            return try SpeechCore.decode(length: frameCount, predict: { token in
                uncached.predict(token, h: &hBuf, c: &cBuf, g: &gBuf)
            }, joint: { frame in
                let decision = uncached.joint(f: projection.pointer + frame * h, g: &gBuf, z: &zBuf, logits: logits.pointer)
                guard UnsafeBufferPointer(start: logits.pointer, count: o).allSatisfy(\.isFinite) else {
                    throw TranscriptionError.invalidModelOutput
                }
                return decision
            }, check: {})
        }

        let expectedUnbiased = try referenceDecode(bias: nil)
        let firstToken = try #require(expectedUnbiased.first, "Synthetic projection must emit tokens")
        let bias = try BiasGraph(phrases: [([7, 13], 3.0), ([42], 2.5), ([firstToken.id, 99], 4.0)], tokens: 1024)
        let expectedBiased = try referenceDecode(bias: bias)

        for (cap, threads) in [(0, 1), (0, 4), (2, 1), (2, 2), (NativeMath.defaultCacheCapacity, 4)] {
            let candidate = NativeMath(weights, cacheCapacity: cap, maxThreads: threads)
            let gotUnbiased1 = try candidate.decode(frames: frameCount, projection: projection.pointer, bias: nil, check: {})
            #expect(gotUnbiased1 == expectedUnbiased, "Unbiased mismatch cap=\(cap) threads=\(threads) pass=0")
            #expect(candidate.decodeScratchIsZeroed, "Reusable decode scratch must be wiped on return")
            let afterNormal = candidate.tokenCacheSnapshot
            #expect(afterNormal.count == 0 && !afterNormal.hasStorage && !afterNormal.anySlotMapped && !afterNormal.anyFrequencyNonZero,
                    "Token cache must be wiped and released as decode() returns")
            let gotUnbiased2 = try candidate.decode(frames: frameCount, projection: projection.pointer, bias: nil, check: {})
            #expect(gotUnbiased2 == expectedUnbiased, "Unbiased mismatch cap=\(cap) threads=\(threads) pass=1")
            let gotBiased = try candidate.decode(frames: frameCount, projection: projection.pointer, bias: bias, check: {})
            #expect(gotBiased == expectedBiased, "Biased mismatch cap=\(cap) threads=\(threads)")
            // Mid-decode cancellation after at least one non-blank emission has populated recurrent state, logits,
            // and the token cache must wipe scratch buffers and the token cache automatically on throw, and remain
            // reusable on the next call.
            var checks = 0
            var sawPopulatedCache = false
            #expect(throws: CancellationError.self) {
                _ = try candidate.decode(frames: frameCount, projection: projection.pointer, bias: nil, check: {
                    checks += 1
                    if candidate.tokenCacheSnapshot.count > 0 { sawPopulatedCache = true }
                    // Check 1 is decode entry, check 2 precedes frame 0's joint; wait until after a non-blank token
                    // has been predicted and (when cap > 0) admitted to the cache.
                    if checks >= 4 && (cap == 0 || sawPopulatedCache) {
                        throw CancellationError()
                    }
                })
            }
            #expect(checks >= 4, "Cancellation test must run past initial blank and at least one non-blank step")
            if cap > 0 {
                #expect(sawPopulatedCache, "Non-blank emission must have populated cache before cancel")
            }
            #expect(candidate.decodeScratchIsZeroed, "Reusable decode scratch must be wiped on cancellation")
            let afterCancelSnap = candidate.tokenCacheSnapshot
            #expect(afterCancelSnap.count == 0 && !afterCancelSnap.hasStorage && !afterCancelSnap.anySlotMapped && !afterCancelSnap.anyFrequencyNonZero,
                    "Token cache must be wiped and released automatically on cancellation")
            let afterCancel = try candidate.decode(frames: frameCount, projection: projection.pointer, bias: nil, check: {})
            #expect(afterCancel == expectedUnbiased, "Decode after cancellation must match cap=\(cap) threads=\(threads)")
        }
    }

    /// SIMD joint must preserve first-maximum tie-breaking across SIMD4 lanes, blank 1024, and duration bins, and
    /// must reject NaN/Inf whether they originate in encoder projections (`f`), prediction state (`g`), or output
    /// biases (`logits`).
    @Test func nativeMathJointTieBreakingAndNonFiniteDetection() throws {
        let h = NativeWeights.hidden, g = 4 * h, d = NativeWeights.dModel
        let v = NativeWeights.vocabPlusBlank, o = NativeWeights.outputs
        var tensors = Self.sharedSyntheticTensors

        // 1. NaN and +Inf in encoder projection `f` must NOT be masked by ReLU and must throw invalidModelOutput.
        let regularMath = NativeMath(try NativeWeights(tensors: tensors), cacheCapacity: 0, maxThreads: 2)
        for badValue in [Float.nan, Float.infinity] {
            let badProjection = FloatBuffer(count: h)
            badProjection.pointer[17] = badValue
            #expect(throws: TranscriptionError.invalidModelOutput) {
                _ = try regularMath.decode(frames: 1, projection: badProjection.pointer, bias: nil, check: {})
            }
        }

        // 2. NaN in prediction output `g` (via predB) must NOT be masked by ReLU and must throw invalidModelOutput.
        var badPredTensors = tensors
        var badPredB = badPredTensors["joint.pred.bias"]!
        badPredB[5] = .nan
        badPredTensors["joint.pred.bias"] = badPredB
        let badPredMath = NativeMath(try NativeWeights(tensors: badPredTensors), cacheCapacity: 0, maxThreads: 1)
        let cleanProjection = FloatBuffer(count: h)
        #expect(throws: TranscriptionError.invalidModelOutput) {
            _ = try badPredMath.decode(frames: 1, projection: cleanProjection.pointer, bias: nil, check: {})
        }

        // 3. First-maximum tie-breaking and boundary-index non-finite logit checks via patched zero-outW blob.
        tensors["joint.joint_net.2.weight"] = [Float](repeating: 0, count: o * h)
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("DecodeContracts-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        var templateBlob = Data()
        var templateEntries: [[String: Any]] = []
        var outBOffset = 0
        let orderedNames: [(String, [Int])] = [
            ("decoder.prediction.embed.weight", [v, h]),
            ("decoder.prediction.dec_rnn.lstm.weight_ih_l0", [g, h]),
            ("decoder.prediction.dec_rnn.lstm.weight_hh_l0", [g, h]),
            ("decoder.prediction.dec_rnn.lstm.bias_ih_l0", [g]),
            ("decoder.prediction.dec_rnn.lstm.bias_hh_l0", [g]),
            ("decoder.prediction.dec_rnn.lstm.weight_ih_l1", [g, h]),
            ("decoder.prediction.dec_rnn.lstm.weight_hh_l1", [g, h]),
            ("decoder.prediction.dec_rnn.lstm.bias_ih_l1", [g]),
            ("decoder.prediction.dec_rnn.lstm.bias_hh_l1", [g]),
            ("joint.enc.weight", [h, d]), ("joint.enc.bias", [h]),
            ("joint.pred.weight", [h, h]), ("joint.pred.bias", [h]),
            ("joint.joint_net.2.weight", [o, h]), ("joint.joint_net.2.bias", [o]),
        ]
        for (name, shape) in orderedNames {
            let offset = templateBlob.count
            if name == "joint.joint_net.2.bias" { outBOffset = offset }
            let values = tensors[name]!
            values.withUnsafeBytes { templateBlob.append(contentsOf: $0) }
            templateEntries.append(["name": name, "shape": shape, "offset": offset, "bytes": values.count * 4])
        }
        let dummySHA = String(repeating: "a", count: 64)
        let templateManifest = try JSONSerialization.data(withJSONObject: [
            "file": "decoder_joint.f32bin", "sha256": dummySHA, "tensors": templateEntries,
        ])
        func makeZeroOutWeightsFast(outB: [Float]) throws -> NativeWeights {
            var patched = templateBlob
            outB.withUnsafeBytes { raw in
                patched.replaceSubrange(outBOffset..<(outBOffset + o * 4), with: raw)
            }
            let blob = try NativeBlob(json: templateManifest, preloadedBlob: patched, preloadedFile: "decoder_joint.f32bin",
                                      manifestSHA256: dummySHA, directory: directory)
            return try NativeWeights(blob: blob)
        }

        for (tieIndices, expectedTok, expectedDur) in [
            ([0, 1, 2, 3, 1025, 1026], 0, 0),
            ([3, 4, 7, 1024, 1027, 1029], 3, 2),
            ([513, 514, 1023, 1024, 1028, 1029], 513, 3),
            ([1024, 1029], 1024, 4),
        ] as [([Int], Int, Int)] {
            var tieB = [Float](repeating: -10, count: o)
            for idx in tieIndices { tieB[idx] = 5 }
            let tieMath = NativeMath(try makeZeroOutWeightsFast(outB: tieB), cacheCapacity: 0, maxThreads: 1)
            let zeroF = [Float](repeating: 0, count: h)
            var gTmp = zeroF, zTmp = zeroF
            let logitsTmp = FloatBuffer(count: o)
            let decision = tieMath.joint(f: zeroF, g: &gTmp, z: &zTmp, logits: logitsTmp.pointer)
            #expect(decision == (expectedTok, expectedDur), "First-max tie break failed for \(tieIndices)")
        }

        for (badIndex, badValue) in [
            (0, Float.nan), (3, Float.infinity), (511, -Float.infinity),
            (1023, Float.nan), (1024, Float.infinity), (1025, Float.nan), (1029, -Float.infinity),
        ] {
            var badB = [Float](repeating: 0, count: o)
            badB[badIndex] = badValue
            let badMath = NativeMath(try makeZeroOutWeightsFast(outB: badB), cacheCapacity: 0, maxThreads: 2)
            #expect(throws: TranscriptionError.invalidModelOutput) {
                _ = try badMath.decode(frames: 1, projection: cleanProjection.pointer, bias: nil, check: {})
            }
        }

        // 4. Recurrent negative-tail sigmoid preservation: `sigmoid(-20) ≈ 2.06e-9` must not flush to zero, because
        //    recurrent amplification can change emitted tokens over 30 frames (switching from token 1 to token 2).
        var tailTensors: [String: [Float]] = [
            "decoder.prediction.embed.weight": [Float](repeating: 0, count: v * h),
            "decoder.prediction.dec_rnn.lstm.weight_ih_l0": [Float](repeating: 0, count: g * h),
            "decoder.prediction.dec_rnn.lstm.weight_hh_l0": [Float](repeating: 0, count: g * h),
            "decoder.prediction.dec_rnn.lstm.bias_ih_l0": [Float](repeating: 0, count: g),
            "decoder.prediction.dec_rnn.lstm.bias_hh_l0": [Float](repeating: 0, count: g),
            "decoder.prediction.dec_rnn.lstm.weight_ih_l1": [Float](repeating: 0, count: g * h),
            "decoder.prediction.dec_rnn.lstm.weight_hh_l1": [Float](repeating: 0, count: g * h),
            "decoder.prediction.dec_rnn.lstm.bias_ih_l1": [Float](repeating: 0, count: g),
            "decoder.prediction.dec_rnn.lstm.bias_hh_l1": [Float](repeating: 0, count: g),
            "joint.enc.weight": [Float](repeating: 0, count: h * d),
            "joint.enc.bias": [Float](repeating: 0, count: h),
            "joint.pred.weight": [Float](repeating: 0, count: h * h),
            "joint.pred.bias": [Float](repeating: 0, count: h),
            "joint.joint_net.2.weight": [Float](repeating: 0, count: o * h),
            "joint.joint_net.2.bias": [Float](repeating: 0, count: o),
        ]
        tailTensors["decoder.prediction.dec_rnn.lstm.bias_ih_l1"]![0] = -20
        tailTensors["decoder.prediction.dec_rnn.lstm.bias_ih_l1"]![2 * h] = 1
        tailTensors["decoder.prediction.dec_rnn.lstm.weight_hh_l1"]![(2 * h + 1) * h + 0] = 1
        tailTensors["decoder.prediction.dec_rnn.lstm.weight_hh_l1"]![(2 * h + 1) * h + 1] = 8
        tailTensors["joint.pred.weight"]![0 * h + 1] = 1
        tailTensors["joint.joint_net.2.weight"]![2 * h + 0] = 1
        tailTensors["joint.joint_net.2.bias"]![1026] = 1
        tailTensors["joint.joint_net.2.bias"]![1] = 0.1
        let tailMath = NativeMath(try NativeWeights(tensors: tailTensors), cacheCapacity: 4, maxThreads: 2)
        let zeroFrames = FloatBuffer(count: 30 * h)
        let tailDecoded = try tailMath.decode(frames: 30, projection: zeroFrames.pointer, bias: nil, check: {})
        #expect(tailDecoded.count == 30)
        #expect(tailDecoded.first?.id == 1)
        #expect(tailDecoded.contains { $0.id == 2 }, "Negative-tail sigmoid(-20) must amplify into token 2")
        #expect(tailDecoded.last?.id == 2)
    }

    /// Dropping the last reference to a `NativeMath` with active worker threads must deinitialize immediately and
    /// join all worker threads without self-retention leaks; thread-count resolution must enforce platform ceilings
    /// across all fallback paths.
    @Test func nativeMathWorkerPoolTeardown() throws {
        // Platform thread-count ceiling contract (2 on iPhone even when perf-core sysctl is unavailable, 4 on Mac).
        #expect(NativeMath.resolveThreadCount(perfCores: 2, physicalCPUs: 6, activeProcessors: 6, platformLimit: 2) == 2)
        #expect(NativeMath.resolveThreadCount(perfCores: nil, physicalCPUs: 6, activeProcessors: 6, platformLimit: 2) == 2)
        #expect(NativeMath.resolveThreadCount(perfCores: 0, physicalCPUs: 0, activeProcessors: 6, platformLimit: 2) == 2)
        #expect(NativeMath.resolveThreadCount(perfCores: 12, physicalCPUs: 18, activeProcessors: 18, platformLimit: 4) == 4)
        #expect(NativeMath.resolveThreadCount(perfCores: nil, physicalCPUs: 2, activeProcessors: 4, platformLimit: 4) == 2)
        #expect(NativeMath.resolveThreadCount(perfCores: 0, physicalCPUs: 0, activeProcessors: 0, platformLimit: 4) == 1)

        let h = NativeWeights.hidden
        let weights = try NativeWeights(tensors: Self.sharedSyntheticTensors)
        let projection = FloatBuffer(count: 4 * h)
        weak var weakMath: NativeMath?
        var stats: DecoderWorkerStats?
        try {
            let math = NativeMath(weights, cacheCapacity: 4, maxThreads: 3)
            weakMath = math
            _ = try math.decode(frames: 4, projection: projection.pointer, bias: nil, check: {})
            stats = math.workerPoolStats
            #expect(weakMath != nil)
        }()
        let observed = try #require(stats)
        #expect(weakMath == nil, "Worker threads must not retain NativeMath or its pool past teardown")
        #expect(observed.started == 2, "Expected 2 worker threads to start for maxThreads=3")
        #expect(observed.exited == 2, "Every started worker thread must have exited before teardown returns")
    }

    /// Model verification hashes files in bounded reads; the digest must match hashing the whole file at once.
    @Test func streamingDigest() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent("synthetic.bin")
        let data = Data((0..<10_000).map { UInt8(truncatingIfNeeded: $0 &* 31 &+ 7) })
        try data.write(to: url)
        for chunkSize in [1, 4096, 5000, 10_000, 1 << 20] {
            #expect(try SpeechCore.sha256(fileURL: url, chunkSize: chunkSize) == SpeechCore.sha256(data))
        }
        #expect(try SpeechCore.sha256(fileURL: url, chunkSize: 4096) != SpeechCore.sha256(data.dropLast()),
                "A truncated file must not match")
        try Data().write(to: url)
        #expect(try SpeechCore.sha256(fileURL: url, chunkSize: 4096) == SpeechCore.sha256(Data()))
        #expect(throws: (any Error).self) { try SpeechCore.sha256(fileURL: directory.appendingPathComponent("missing.bin")) }
        #expect(throws: (any Error).self) { try SpeechCore.sha256(fileURL: directory) }
    }

    @Test func blobBounds() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        var value: Float = 1
        let data = withUnsafeBytes(of: &value) { Data($0) }
        try data.write(to: directory.appendingPathComponent("synthetic.f32bin"))
        func manifest(offset: Int = 0, shape: [Int] = [1], file: String = "synthetic.f32bin", sha: String? = nil) throws {
            let json: [String: Any] = ["file": file, "sha256": sha ?? SpeechCore.sha256(data),
                                       "tensors": [["name": "synthetic", "shape": shape, "offset": offset, "bytes": 4]]]
            try JSONSerialization.data(withJSONObject: json).write(to: directory.appendingPathComponent("synthetic.json"))
        }
        try manifest()
        #expect(try NativeBlob(directory: directory, stem: "synthetic").tensor("synthetic", [1]) == [1])
        // A preloaded blob is used without reading the disk again, and must have the bundle manifest's SHA-256.
        let jsonBytes = try Data(contentsOf: directory.appendingPathComponent("synthetic.json"))
        let preloaded = try NativeBlob(json: jsonBytes, preloadedBlob: data, preloadedFile: "synthetic.f32bin",
                                       manifestSHA256: SpeechCore.sha256(data), directory: directory)
        #expect(try preloaded.tensor("synthetic", [1]) == [1])
        #expect(throws: TranscriptionError.invalidModelFile) {
            try NativeBlob(json: jsonBytes, preloadedBlob: data, preloadedFile: "synthetic.f32bin",
                           manifestSHA256: String(repeating: "0", count: 64), directory: directory)
        }
        for bad in [{ try manifest(offset: -4) }, { try manifest(offset: 2) }, { try manifest(shape: [Int.max, Int.max]) },
                    { try manifest(file: ".") }, { try manifest(file: "../synthetic.f32bin") },
                    { try manifest(sha: String(repeating: "0", count: 64)) }] {
            try bad()
            #expect(throws: TranscriptionError.invalidModelFile) { try NativeBlob(directory: directory, stem: "synthetic") }
        }
    }

    /// Preparation loads and warms only the 15 s function, once. A failed load or warm-up leaves nothing prepared and
    /// is retried by the next preparation, which keeps a model that loaded before the warm-up failed.
    @Test func modelCache() throws {
        final class SyntheticModel {}
        struct Failure: Error {}
        var loads: [Int] = [], warmed: [Int] = []
        func load(_ seconds: Int) -> SyntheticModel { loads.append(seconds); return SyntheticModel() }

        let cache = ModelCache<SyntheticModel>()
        #expect(!cache.isPrepared, "A new cache has nothing prepared")
        cache.prepare(load: load) { seconds, _ in warmed.append(seconds) }
        #expect(cache.isPrepared && loads == [15] && warmed == [15])
        let prepared = cache.model(load: load)
        cache.prepare(load: load) { _, _ in Issue.record("A prepared function must not warm twice") }
        #expect(cache.model(load: load) === prepared, "Transcription must reuse the prepared model")
        #expect(loads == [15] && warmed == [15])

        let failedWarmup = ModelCache<SyntheticModel>()
        loads = []; warmed = []
        #expect(throws: Failure.self) { try failedWarmup.prepare(load: load) { _, _ in throw Failure() } }
        #expect(!failedWarmup.isPrepared, "A failed warm-up must not mark the function ready")
        failedWarmup.prepare(load: load) { seconds, _ in warmed.append(seconds) }
        #expect(failedWarmup.isPrepared && loads == [15] && warmed == [15])

        let failedLoad = ModelCache<SyntheticModel>()
        loads = []; warmed = []
        #expect(throws: Failure.self) {
            try failedLoad.prepare(load: { _ in throw Failure() }) { _, _ in Issue.record("Nothing to warm") }
        }
        #expect(!failedLoad.isPrepared)
        failedLoad.prepare(load: load) { seconds, _ in warmed.append(seconds) }
        #expect(failedLoad.isPrepared && loads == [15] && warmed == [15])

        // A transcription can load the function before preparation runs; preparation reuses it.
        let early = ModelCache<SyntheticModel>()
        loads = []; warmed = []
        let existing = early.model(load: load)
        #expect(!early.isPrepared, "Loading alone must not mark the function ready")
        early.prepare(load: load) { seconds, _ in warmed.append(seconds) }
        #expect(loads == [15] && warmed == [15] && early.model(load: load) === existing)
    }

    /// Whole buffers and streamed audio reach the encoder as the same chunks.
    @Test func sharedChunking() {
        func chunks(_ samples: [Float], size: Int, overlap: Int = 0, read: Int) -> [AudioWindow] {
            var chunker = Chunker(size: size, overlap: overlap), result: [AudioWindow] = []
            for start in stride(from: 0, to: samples.count, by: read) {
                chunker.append(Array(samples[start..<min(start + read, samples.count)])) { result.append($0) }
                chunker.append([]) { _ in Issue.record("Empty reads must not emit chunks") }
            }
            chunker.finish { result.append($0) }
            chunker.finish { _ in Issue.record("A finished chunker must not emit again") }
            for chunk in result { #expect(chunk.samples == Array(samples[chunk.range]), "A chunk holds the audio at its range") }
            return result
        }
        let samples = (0..<10).map(Float.init)
        for read in [1, 3, 4, 7, 10] {
            #expect(chunks(samples, size: 4, read: read).map(\.samples) == [[0, 1, 2, 3], [4, 5, 6, 7], [8, 9]])
            #expect(chunks(Array(samples.prefix(8)), size: 4, read: read).map(\.samples) == [[0, 1, 2, 3], [4, 5, 6, 7]])
            // Overlapping windows repeat the tail of the previous one. A final window is emitted only when it holds
            // audio no window covered yet.
            #expect(chunks(samples, size: 4, overlap: 1, read: read).map(\.range) == [0..<4, 3..<7, 6..<10])
            #expect(chunks(Array(samples.prefix(8)), size: 4, overlap: 1, read: read).map(\.range) == [0..<4, 3..<7, 6..<8])
            #expect(chunks(Array(samples.prefix(7)), size: 4, overlap: 1, read: read).map(\.range) == [0..<4, 3..<7])
            #expect(chunks(samples, size: 4, overlap: 2, read: read).map(\.range) == [0..<4, 2..<6, 4..<8, 6..<10])
            #expect(chunks(Array(samples.prefix(3)), size: 4, overlap: 1, read: read).map(\.range) == [0..<3])
        }
        #expect(chunks([], size: 4, read: 1).isEmpty)
        #expect(chunks([], size: 4, overlap: 2, read: 1).isEmpty)
        let recording = [Float](repeating: 0.25, count: 600_001)
        for read in [8192, recording.count] {
            #expect(chunks(recording, size: 240_000, read: read).map(\.samples.count) == [240_000, 240_000, 120_001])
            #expect(chunks(recording, size: 240_000, overlap: 32_000, read: read).map(\.range)
                    == [0..<240_000, 208_000..<448_000, 416_000..<600_001])
        }
        var failing = Chunker(size: 2, overlap: 1)
        #expect(throws: CancellationError.self) { try failing.append([1, 2, 3]) { _ in throw CancellationError() } }
    }

    /// Every recording, whatever its length, is cut into the same 15 s windows with a 2 s overlap, and each window
    /// runs on the 15 s function. A loud synthetic tone passes the silence compactor unchanged.
    @Test func recordingChunks() throws {
        func s(_ seconds: Int) -> Int { seconds * 16_000 }
        func chunks(_ seconds: Int) throws -> [Range<Int>] {
            let recording = Signals.tone(Double(seconds), level: -20)
            var transcription = ChunkedTranscription.recording(), ranges: [Range<Int>] = []
            func transcribe(_ chunk: AudioWindow) throws -> [HeardWord] {
                #expect(chunk.samples == Array(recording[chunk.range]))
                #expect(try SpeechCore.bucket(samples: chunk.samples.count) == 15)
                ranges.append(chunk.range)
                return []
            }
            for start in stride(from: 0, to: recording.count, by: 8192) {
                try transcription.append(Array(recording[start..<min(start + 8192, recording.count)]), transcribe: transcribe)
            }
            _ = try transcription.finish(transcribe: transcribe)
            return ranges
        }
        // Short dictations are one window, padded to the 15 s function.
        for seconds in [2, 4, 7, 14, 15] { #expect(try chunks(seconds) == [0..<s(seconds)]) }
        // Longer ones never use a longer window: windows start 13 s apart.
        #expect(try chunks(18) == [0..<s(15), s(13)..<s(18)])
        #expect(try chunks(28) == [0..<s(15), s(13)..<s(28)])
        #expect(try chunks(33) == [0..<s(15), s(13)..<s(28), s(26)..<s(33)])
        let long = try chunks(60)
        #expect(long == [0..<s(15), s(13)..<s(28), s(26)..<s(41), s(39)..<s(54), s(52)..<s(60)])
        for (earlier, later) in zip(long, long.dropFirst()) { #expect(earlier.upperBound - later.lowerBound == s(2)) }
    }

    /// Each chunk's model treats its edges as the start and end of speech. The shared audio must be stitched once,
    /// without the edge capitals, periods, or cut-off words that either chunk invented there.
    @Test func overlapReconciliation() {
        func s(_ seconds: Double) -> Int { Int(seconds * 16_000) }
        func w(_ text: String, _ seconds: Double) -> HeardWord { HeardWord(text: text, start: s(seconds)) }
        func stitched(_ chunks: [(Range<Int>, [HeardWord])]) -> String {
            var transcript = TranscriptAssembler()
            for (range, words) in chunks { transcript.append(words, covering: range) }
            return transcript.text
        }
        #expect(stitched([(0..<s(4), [w("Hello", 0.2), w("world.", 0.7)])]) == "Hello world.")
        #expect(stitched([]).isEmpty)
        // A false sentence break at the seam, and a cut-off word.
        #expect(stitched([
            (0..<s(15), [w("We", 11.5), w("walked", 12.0), w("to", 13.1), w("the", 13.4), w("store.", 13.8), w("And", 14.5),
                         w("th", 14.85)]),
            (s(13)..<s(17), [w("To", 13.12), w("the", 13.42), w("store", 13.84), w("and", 14.5), w("then", 15.0), w("home.", 15.4)]),
        ]) == "We walked to the store and then home.")
        // The seam word keeps the earlier chunk's casing and the later chunk's trailing punctuation.
        #expect(stitched([
            (0..<s(15), [w("We", 12.5), w("lived", 12.9), w("in", 13.5), w("Paris", 13.9), w("We", 14.6)]),
            (s(13)..<s(16), [w("In", 13.5), w("paris,", 13.95), w("we", 14.6), w("met.", 15.0)]),
        ]) == "We lived in Paris, we met.")
        // Repeated words pair in order.
        #expect(stitched([
            (0..<s(15), [w("said", 13.2), w("the", 13.95), w("the", 14.15), w("end.", 14.6)]),
            (s(13)..<s(16), [w("Said", 13.2), w("the", 13.9), w("the", 14.1), w("end", 14.6), w("today.", 15.2)]),
        ]) == "said the the end today.")
        // When one chunk misses a repetition, the remaining copy pairs with the copy heard at the same time.
        #expect(stitched([
            (0..<s(15), [w("very", 13.76), w("very", 14.0), w("good.", 14.88)]),
            (s(13)..<s(16), [w("Very", 14.04), w("good.", 14.92)]),
        ]) == "very very good.")
        // Without agreement the seam falls at the middle of the overlap.
        #expect(stitched([
            (0..<s(15), [w("alpha", 12.0), w("bravo", 13.5), w("charlie.", 14.5)]),
            (s(13)..<s(16), [w("Delta", 13.2), w("echo", 14.2), w("foxtrot.", 15.5)]),
        ]) == "alpha bravo echo foxtrot.")
        // Equal words heard at different times are different words.
        #expect(stitched([
            (0..<s(15), [w("one", 12.0), w("the", 13.1)]),
            (s(13)..<s(16), [w("The", 14.8), w("end.", 15.2)]),
        ]) == "one the The end.")
        // Silence in one chunk keeps only the other chunk's half of the overlap.
        #expect(stitched([(0..<s(15), [w("first", 10.0), w("late", 14.5)]), (s(13)..<s(16), [])]) == "first")
        // Chunks that do not overlap are concatenated, and each seam of a longer recording is reconciled on its own.
        #expect(stitched([(0..<s(4), [w("one", 1)]), (s(4)..<s(8), [w("Two", 5)])]) == "one Two")
        #expect(stitched([
            (0..<s(15), [w("Start", 1.0), w("of", 13.2), w("it.", 14.7)]),
            (s(13)..<s(28), [w("Of", 13.2), w("it", 14.7), w("goes", 15.2), w("on", 26.5), w("and.", 27.6)]),
            (s(26)..<s(29), [w("On", 26.5), w("and", 27.6), w("on.", 28.2)]),
        ]) == "Start of it goes on and on.")
    }
}
