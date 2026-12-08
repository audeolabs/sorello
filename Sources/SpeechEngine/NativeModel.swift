import Accelerate
import CoreML
import Foundation

// The model's native parts: the vDSP feature front end, the FP32 Accelerate TDT decoder and the files they are read
// from. Adapted from the native inference code of the upstream speech model work, MIT licensed (see the model's
// Software-LICENSE); no diagnostic capture or persistence.

/// Float storage that outlives the views onto it (encoder outputs, decoder buffers).
final class FloatBuffer {
    let pointer: UnsafeMutablePointer<Float>
    let count: Int

    init(count: Int) {
        self.count = count
        pointer = .allocate(capacity: max(count, 1))
        pointer.initialize(repeating: 0, count: max(count, 1))
    }

    convenience init(_ values: [Float]) {
        self.init(count: values.count)
        values.withUnsafeBufferPointer { source in
            if let base = source.baseAddress { pointer.update(from: base, count: values.count) }
        }
    }

    deinit { pointer.deallocate() }
}

/// A float32 blob and its JSON manifest (tensors with shapes and byte offsets, and the blob's SHA-256).
struct NativeBlob {
    let tensors: [String: (shape: [Int], values: [Float])]

    init(directory: URL, stem: String) throws(TranscriptionError) {
        guard let json = try? Data(contentsOf: directory.appendingPathComponent("\(stem).json")) else {
            throw .invalidModelFile
        }
        try self.init(json: json) { file, sha throws(TranscriptionError) in
            guard let data = try? Data(contentsOf: directory.appendingPathComponent(file)),
                  SpeechCore.sha256(data) == sha else {
                throw .invalidModelFile
            }
            return data
        }
    }

    /// Parses `json` using a blob already read when `manifest["file"]` matches `preloadedFile`, avoiding a second read
    /// and hash during model load. `manifestSHA256` is the SHA-256 the model bundle's manifest gives for that blob,
    /// which the blob's own manifest must give too; the caller has hashed the blob against it, or trusts it unhashed
    /// (`ModelVerification.signedAppBundle`). Any other blob is read and hashed here.
    init(json: Data, preloadedBlob: Data, preloadedFile: String, manifestSHA256: String,
         directory: URL) throws(TranscriptionError) {
        try self.init(json: json) { file, sha throws(TranscriptionError) in
            if file == preloadedFile {
                guard sha == manifestSHA256 else { throw .invalidModelFile }
                return preloadedBlob
            }
            guard let data = try? Data(contentsOf: directory.appendingPathComponent(file)),
                  SpeechCore.sha256(data) == sha else {
                throw .invalidModelFile
            }
            return data
        }
    }

    private init(json: Data,
                 loadBlob: (_ file: String, _ expectedSHA: String) throws(TranscriptionError) -> Data)
        throws(TranscriptionError) {
        guard let manifest = try? JSONSerialization.jsonObject(with: json) as? [String: Any],
              let file = manifest["file"] as? String, !file.isEmpty, !file.contains("/"), file != "..",
              let sha = manifest["sha256"] as? String,
              let list = manifest["tensors"] as? [[String: Any]] else {
            throw .invalidModelFile
        }
        let data = try loadBlob(file, sha)
        var out: [String: (shape: [Int], values: [Float])] = [:]
        out.reserveCapacity(list.count)
        let parsed: Bool = data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return list.isEmpty }
            for tensor in list {
                guard let name = tensor["name"] as? String, let shape = tensor["shape"] as? [Int],
                      !shape.isEmpty, shape.allSatisfy({ $0 > 0 }),
                      let offset = tensor["offset"] as? Int, offset >= 0, offset % 4 == 0,
                      let bytes = tensor["bytes"] as? Int, bytes > 0, bytes % 4 == 0,
                      offset <= data.count, bytes <= data.count - offset else {
                    return false
                }
                var count = 1
                for dimension in shape {
                    let product = count.multipliedReportingOverflow(by: dimension)
                    guard !product.overflow else { return false }
                    count = product.partialValue
                }
                guard count == bytes / 4, out[name] == nil else { return false }
                let values = Array<Float>(unsafeUninitializedCapacity: count) { buffer, initializedCount in
                    guard let destination = buffer.baseAddress else { preconditionFailure("Non-empty buffer has no base") }
                    memcpy(destination, base.advanced(by: offset), bytes)
                    initializedCount = count
                }
                out[name] = (shape, values)
            }
            return true
        }
        guard parsed else { throw .invalidModelFile }
        tensors = out
    }

    func tensor(_ name: String, _ shape: [Int]) throws(TranscriptionError) -> [Float] {
        guard let tensor = tensors[name], tensor.shape == shape else { throw .invalidModelFile }
        return tensor.values
    }
}

/// NeMo's FilterbankFeatures at inference on the CPU with Accelerate: dither off; pre-emphasis 0.97 within the valid
/// samples; centred STFT (n_fft 512, hop 160, zero padding of 256 each side, the stored symmetric Hann window of 400
/// centred in 512); |X|²; the stored Slaney mel filterbank [128, 257]; log(x + 2⁻²⁴); per-feature normalization over
/// the valid frames M = N // 160 (mean, unbiased std + 1e-5); frames ≥ M set to 0. Output [128, N // 160 + 1]
/// feature-major. Holds scratch buffers, so it is used from one isolation domain only.
final class VDSPFrontEnd {
    static let nFFT = 512, hop = 160, winLength = 400, features = 128, bins = 257
    /// The stored window centred in n_fft (zeros outside).
    let window512: [Float]
    /// [128, 257]
    let fb: [Float]
    let preemph: Float = 0.97
    let logGuard = Float(pow(2.0, -24.0))
    let normConstant: Float = 1e-5
    let dft: vDSP_DFT_Setup
    let dftScale: Float

    // Reusable scratch buffers (one isolation domain only).
    private var even = [Float](repeating: 0, count: nFFT / 2)
    private var odd = [Float](repeating: 0, count: nFFT / 2)
    private var outR = [Float](repeating: 0, count: nFFT / 2)
    private var outI = [Float](repeating: 0, count: nFFT / 2)
    private var frame = [Float](repeating: 0, count: nFFT)
    private var padded: [Float] = []
    private var powerT: [Float] = []

    convenience init(constantsDirectory: URL) throws(TranscriptionError) {
        try self.init(blob: try NativeBlob(directory: constantsDirectory, stem: "frontend"))
    }

    convenience init(blob: NativeBlob) throws(TranscriptionError) {
        try self.init(window: try blob.tensor("window", [Self.winLength]), fb: try blob.tensor("fb", [Self.features, Self.bins]))
    }

    init(window: [Float], fb: [Float]) throws(TranscriptionError) {
        guard window.count == Self.winLength, fb.count == Self.features * Self.bins else { throw .invalidModelFile }
        self.fb = fb
        var w = [Float](repeating: 0, count: Self.nFFT)
        let offset = (Self.nFFT - Self.winLength) / 2
        for i in 0..<Self.winLength { w[offset + i] = window[i] }
        window512 = w
        guard let setup = vDSP_DFT_zrop_CreateSetup(nil, vDSP_Length(Self.nFFT), .FORWARD) else {
            throw .invalidModelFile
        }
        dft = setup
        // Calibrate vDSP's packed real-DFT scaling on a unit impulse (true DFT = 1 in every bin).
        var re = [Float](repeating: 0, count: Self.nFFT / 2), im = re, outR = re, outI = re
        re[0] = 1
        vDSP_DFT_Execute(setup, &re, &im, &outR, &outI)
        dftScale = 1 / outR[1]
    }

    deinit { vDSP_DFT_DestroySetup(dft) }

    /// Features [128, T] (T = N // 160 + 1) and the valid frame count M = N // 160.
    func compute(_ pcm: [Float]) -> (features: [Float], frames: Int, valid: Int) {
        let frames = pcm.count / Self.hop + 1
        var valid = 0
        let mel = Array<Float>(unsafeUninitializedCapacity: Self.features * frames) { buffer, initializedCount in
            guard let base = buffer.baseAddress else { preconditionFailure("Non-empty mel buffer has no base") }
            valid = compute(pcm, into: base, stride: frames).valid
            initializedCount = Self.features * frames
        }
        return (mel, frames, valid)
    }

    /// Computes normalized log-mel features [128, frames] directly into `destination` with row stride `stride`
    /// (`stride >= frames`), zeroing frames `valid..<stride` in every channel. Keeps exact pre-emphasis, `|X|²`,
    /// `log` and normalization arithmetic so 1-bit encoder decisions stay bit-identical to the reference front end.
    @discardableResult
    func compute(_ pcm: [Float], into destination: UnsafeMutablePointer<Float>,
                 stride: Int) -> (frames: Int, valid: Int) {
        let n = pcm.count, nFFT = Self.nFFT, half = nFFT / 2, pad = half
        let valid = n / Self.hop, frames = valid + 1
        precondition(stride >= frames, "Destination row stride must hold all frames")

        // Pre-emphasis within the valid samples, with zero padding of n_fft / 2 on both sides.
        let paddedCount = n + 2 * pad
        if padded.count < paddedCount { padded = [Float](repeating: 0, count: paddedCount) }
        padded.withUnsafeMutableBufferPointer { pp in
            guard let paddedBase = pp.baseAddress else { return }
            vDSP_vclr(paddedBase, 1, vDSP_Length(pad))
            vDSP_vclr(paddedBase + pad + n, 1, vDSP_Length(pad))
            if n > 0 {
                pcm.withUnsafeBufferPointer { source in
                    guard let src = source.baseAddress else { return }
                    paddedBase[pad] = src[0]
                    for i in 1..<n { paddedBase[pad + i] = src[i] - preemph * src[i - 1] }
                }
            }
        }

        // STFT power spectrum written contiguously as powerT [frames, 257].
        let powerCount = frames * Self.bins
        if powerT.count < powerCount { powerT = [Float](repeating: 0, count: powerCount) }
        let scale = dftScale
        padded.withUnsafeBufferPointer { pp in
            window512.withUnsafeBufferPointer { wp in
                frame.withUnsafeMutableBufferPointer { fp in
                    even.withUnsafeMutableBufferPointer { ep in
                        odd.withUnsafeMutableBufferPointer { op in
                            outR.withUnsafeMutableBufferPointer { rp in
                                outI.withUnsafeMutableBufferPointer { ip in
                                    powerT.withUnsafeMutableBufferPointer { powPtr in
                                        guard let paddedBase = pp.baseAddress, let winBase = wp.baseAddress,
                                              let frameBase = fp.baseAddress, let evenBase = ep.baseAddress,
                                              let oddBase = op.baseAddress, let outRBase = rp.baseAddress,
                                              let outIBase = ip.baseAddress, let powerBase = powPtr.baseAddress else { return }
                                        var splitIn = DSPSplitComplex(realp: evenBase, imagp: oddBase)
                                        for f in 0..<frames {
                                            vDSP_vmul(paddedBase + f * Self.hop, 1, winBase, 1, frameBase, 1,
                                                      vDSP_Length(nFFT))
                                            frameBase.withMemoryRebound(to: DSPComplex.self, capacity: half) { complex in
                                                vDSP_ctoz(complex, 2, &splitIn, 1, vDSP_Length(half))
                                            }
                                            vDSP_DFT_Execute(dft, evenBase, oddBase, outRBase, outIBase)
                                            let row = powerBase + f * Self.bins
                                            let r0 = outRBase[0] * scale
                                            let m0 = (r0 * r0).squareRoot()
                                            row[0] = m0 * m0
                                            let rh = outIBase[0] * scale
                                            let mh = (rh * rh).squareRoot()
                                            row[half] = mh * mh
                                            for k in 1..<half {
                                                let rk = outRBase[k] * scale
                                                let ik = outIBase[k] * scale
                                                let mag = (rk * rk + ik * ik).squareRoot()
                                                row[k] = mag * mag
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // mel [128, frames] = fb [128, 257] × (powerT [frames, 257])ᵀ, written with row stride `stride`.
        fb.withUnsafeBufferPointer { fbp in
            powerT.withUnsafeBufferPointer { pp in
                guard let fbBase = fbp.baseAddress, let powerBase = pp.baseAddress else { return }
                cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasTrans,
                            Int32(Self.features), Int32(frames), Int32(Self.bins),
                            1.0, fbBase, Int32(Self.bins),
                            powerBase, Int32(Self.bins),
                            0.0, destination, Int32(stride))
            }
        }

        // log(mel + logGuard) and per-feature normalization over 0..<valid; frames valid..<stride set to 0.
        for c in 0..<Self.features {
            let row = destination + c * stride
            if valid > 0 {
                for f in 0..<valid { row[f] = log(row[f] + logGuard) }
                var sum = 0.0
                for f in 0..<valid { sum += Double(row[f]) }
                let mean = Float(sum / Double(valid))
                var sq = 0.0
                for f in 0..<valid { let d = Double(row[f] - mean); sq += d * d }
                var std = valid > 1 ? Float((sq / Double(valid - 1)).squareRoot()) : 0
                if std.isNaN { std = 0 }
                std += normConstant
                for f in 0..<valid { row[f] = (row[f] - mean) / std }
            }
            if valid < stride {
                vDSP_vclr(row + valid, 1, vDSP_Length(stride - valid))
            }
        }
        return (frames, valid)
    }
}

/// The decoder and joint weights (`decoder_joint.json` and its blob), checked against their expected shapes.
/// Init-only tensors (`embed`, `wih0`, `bias0`) are folded into `table0` at load and not retained afterwards, and
/// `encW` is multiplied directly with `CblasTrans` so no transposed copy is kept (~11.8 MB steady-state RAM saved).
final class NativeWeights {
    static let hidden = 640, dModel = 1024, outputs = 1030, vocabPlusBlank = 1025
    /// Layer-0 input contribution per token: embed[token] W_ih0ᵀ + b_ih0 + b_hh0, [1025, 2560].
    let table0: [Float]
    let whh0, w1cat, bias1, encW, encB, predW, predB, outW, outB: [Float]

    convenience init(directory: URL) throws(TranscriptionError) {
        try self.init(blob: try NativeBlob(directory: directory, stem: "decoder_joint"))
    }

    convenience init(blob: NativeBlob) throws(TranscriptionError) {
        try self.init(tensors: blob.tensors.mapValues { $0.values })
    }

    /// From NeMo-named tensors, sizes checked.
    init(tensors: [String: [Float]]) throws(TranscriptionError) {
        func tensor(_ name: String, _ shape: [Int]) throws(TranscriptionError) -> [Float] {
            guard let values = tensors[name], values.count == shape.reduce(1, *) else { throw .invalidModelFile }
            return values
        }
        let h = Self.hidden, g = 4 * h, v = Self.vocabPlusBlank
        let p = "decoder.prediction."
        let embed = try tensor(p + "embed.weight", [v, h])
        let wih0 = try tensor(p + "dec_rnn.lstm.weight_ih_l0", [g, h])
        whh0 = try tensor(p + "dec_rnn.lstm.weight_hh_l0", [g, h])
        let bih0 = try tensor(p + "dec_rnn.lstm.bias_ih_l0", [g]), bhh0 = try tensor(p + "dec_rnn.lstm.bias_hh_l0", [g])
        let wih1 = try tensor(p + "dec_rnn.lstm.weight_ih_l1", [g, h])
        let whh1 = try tensor(p + "dec_rnn.lstm.weight_hh_l1", [g, h])
        let bih1 = try tensor(p + "dec_rnn.lstm.bias_ih_l1", [g]), bhh1 = try tensor(p + "dec_rnn.lstm.bias_hh_l1", [g])
        // The blank embedding row is the start symbol, and must be zero.
        guard embed[(v - 1) * h..<v * h].allSatisfy({ $0 == 0 }) else {
            throw .invalidModelFile
        }

        let bias0 = Self.addVectors(bih0, bhh0)
        bias1 = Self.addVectors(bih1, bhh1)

        // Precompute table0 [1025, 2560] = embed [1025, 640] × wih0ᵀ [640, 2560] + bias0, then release embed/wih0/bias0.
        table0 = Array<Float>(unsafeUninitializedCapacity: v * g) { buffer, initializedCount in
            embed.withUnsafeBufferPointer { ep in
                wih0.withUnsafeBufferPointer { wp in
                    bias0.withUnsafeBufferPointer { bp in
                        guard let dst = buffer.baseAddress, let eb = ep.baseAddress,
                              let wb = wp.baseAddress, let bb = bp.baseAddress else {
                            preconditionFailure("Non-empty weight buffer has no base")
                        }
                        cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasTrans,
                                    Int32(v), Int32(g), Int32(h),
                                    1.0, eb, Int32(h),
                                    wb, Int32(h),
                                    0.0, dst, Int32(g))
                        for row in 0..<v {
                            vDSP_vadd(dst + row * g, 1, bb, 1, dst + row * g, 1, vDSP_Length(g))
                        }
                    }
                }
            }
            initializedCount = v * g
        }

        let rowBytes = h * MemoryLayout<Float>.size
        w1cat = Array<Float>(unsafeUninitializedCapacity: g * 2 * h) { buffer, initializedCount in
            wih1.withUnsafeBufferPointer { ih in
                whh1.withUnsafeBufferPointer { hh in
                    guard let dst = buffer.baseAddress, let ihBase = ih.baseAddress,
                          let hhBase = hh.baseAddress else {
                        preconditionFailure("Non-empty LSTM weight buffer has no base")
                    }
                    for r in 0..<g {
                        memcpy(dst + r * 2 * h, ihBase + r * h, rowBytes)
                        memcpy(dst + r * 2 * h + h, hhBase + r * h, rowBytes)
                    }
                }
            }
            initializedCount = g * 2 * h
        }

        encW = try tensor("joint.enc.weight", [h, Self.dModel]); encB = try tensor("joint.enc.bias", [h])
        predW = try tensor("joint.pred.weight", [h, h]); predB = try tensor("joint.pred.bias", [h])
        outW = try tensor("joint.joint_net.2.weight", [Self.outputs, h])
        outB = try tensor("joint.joint_net.2.bias", [Self.outputs])
    }

    private static func addVectors(_ a: [Float], _ b: [Float]) -> [Float] {
        precondition(a.count == b.count)
        guard !a.isEmpty else { return [] }
        return Array<Float>(unsafeUninitializedCapacity: a.count) { buffer, initializedCount in
            guard let dst = buffer.baseAddress else { preconditionFailure("Non-empty bias buffer has no base") }
            vDSP_vadd(a, 1, b, 1, dst, 1, vDSP_Length(a.count))
            initializedCount = a.count
        }
    }
}

/// The decoder's math: the 2-layer LSTM step (PyTorch gate order i, f, g, o), the prediction projection and the
/// joint. Holds scratch buffers, so it is used from one isolation domain only.
final class NativeMath {
    let w: NativeWeights
    let h = NativeWeights.hidden
    var gates = [Float](repeating: 0, count: 2560)
    /// Encoder frames copied time-major and contiguous only when Core ML lays them out with non-unit strides in both axes.
    private var frameScratch: [Float] = []

    init(_ w: NativeWeights) {
        self.w = w
    }

    /// One LSTM cell update in place: h, c [640] with gates [2560] (already holding the input and bias part).
    func cell(_ gates: UnsafeMutablePointer<Float>, h hidden: UnsafeMutablePointer<Float>, c: UnsafeMutablePointer<Float>) {
        var nh = Int32(h)
        var n2h = Int32(2 * h)
        var one: Float = 1
        // i and f gates: sigmoid(x) = 1 / (1 + exp(-x)) over gates[0..<2*h].
        vDSP_vneg(gates, 1, gates, 1, vDSP_Length(2 * h))
        vvexpf(gates, gates, &n2h)
        vDSP_vsadd(gates, 1, &one, gates, 1, vDSP_Length(2 * h))
        vDSP_svdiv(&one, gates, 1, gates, 1, vDSP_Length(2 * h))
        // g gate: tanh over gates[2*h..<3*h].
        vvtanhf(gates + 2 * h, gates + 2 * h, &nh)
        // o gate: sigmoid over gates[3*h..<4*h].
        vDSP_vneg(gates + 3 * h, 1, gates + 3 * h, 1, vDSP_Length(h))
        vvexpf(gates + 3 * h, gates + 3 * h, &nh)
        vDSP_vsadd(gates + 3 * h, 1, &one, gates + 3 * h, 1, vDSP_Length(h))
        vDSP_svdiv(&one, gates + 3 * h, 1, gates + 3 * h, 1, vDSP_Length(h))
        // c = f * c + i * g.
        vDSP_vmul(gates + h, 1, c, 1, c, 1, vDSP_Length(h))
        vDSP_vma(gates, 1, gates + 2 * h, 1, c, 1, c, 1, vDSP_Length(h))
        // h = o * tanh(c).
        vvtanhf(hidden, c, &nh)
        vDSP_vmul(gates + 3 * h, 1, hidden, 1, hidden, 1, vDSP_Length(h))
    }

    /// The prediction network on `token` from state (h, c) [2, 640] each, updated in place; writes the projected
    /// output g = W_pred h_top + b_pred [640].
    func predict(_ token: Int, h hidden: UnsafeMutablePointer<Float>, c: UnsafeMutablePointer<Float>,
                 g output: UnsafeMutablePointer<Float>) {
        let g = 4 * h
        let gateBytes = g * MemoryLayout<Float>.size
        gates.withUnsafeMutableBufferPointer { gp in
            guard let gates = gp.baseAddress else { return }
            // Layer 0: gates = table0[token] + W_hh0 h0.
            w.table0.withUnsafeBufferPointer { table in
                if let base = table.baseAddress { memcpy(gates, base + token * g, gateBytes) }
            }
            cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                        1.0, w.whh0, Int32(h), hidden, 1, 1.0, gates, 1)
            cell(gates, h: hidden, c: c)
            // Layer 1: hidden[0..<2*h] is already [h0'; h1], so gates = [W_ih1 | W_hh1] hidden + bias1.
            w.bias1.withUnsafeBufferPointer { b1 in
                if let base = b1.baseAddress { memcpy(gates, base, gateBytes) }
            }
            cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(2 * h),
                        1.0, w.w1cat, Int32(2 * h), hidden, 1, 1.0, gates, 1)
            cell(gates, h: hidden + h, c: c + h)
            // g = W_pred h_top + b_pred.
            w.predB.withUnsafeBufferPointer { pb in
                if let base = pb.baseAddress { memcpy(output, base, h * MemoryLayout<Float>.size) }
            }
            cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(h), Int32(h),
                        1.0, w.predW, Int32(h), hidden + h, 1, 1.0, output, 1)
        }
    }

    /// The encoder-side joint projection of frames 0..<length: f [length, 640] = E W_encᵀ + b_enc (one sgemm).
    func project(_ frames: EncoderFrames, length: Int, into f: UnsafeMutablePointer<Float>) {
        guard length > 0 else { return }
        let d = NativeWeights.dModel
        if frames.hiddenStride == 1 && frames.timeStride >= d {
            // Row-major [T, 1024] (possibly padded between frames).
            cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasTrans,
                        Int32(length), Int32(h), Int32(d),
                        1.0, frames.base, Int32(frames.timeStride),
                        w.encW, Int32(d),
                        0.0, f, Int32(h))
        } else if frames.timeStride == 1 && frames.hiddenStride >= length {
            // Channel-first [1024, T] (Core ML's default layout): pass directly with CblasTrans.
            cblas_sgemm(CblasRowMajor, CblasTrans, CblasTrans,
                        Int32(length), Int32(h), Int32(d),
                        1.0, frames.base, Int32(frames.hiddenStride),
                        w.encW, Int32(d),
                        0.0, f, Int32(h))
        } else {
            let needed = length * d
            if frameScratch.count < needed { frameScratch = [Float](repeating: 0, count: needed) }
            frameScratch.withUnsafeMutableBufferPointer { scratch in
                guard let base = scratch.baseAddress else { return }
                for t in 0..<length {
                    let src = frames.base + t * frames.timeStride
                    let dst = base + t * d
                    for k in 0..<d { dst[k] = src[k * frames.hiddenStride] }
                }
                cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasTrans,
                            Int32(length), Int32(h), Int32(d),
                            1.0, base, Int32(d),
                            w.encW, Int32(d),
                            0.0, f, Int32(h))
            }
        }
        w.encB.withUnsafeBufferPointer { eb in
            guard let bias = eb.baseAddress else { return }
            for t in 0..<length { vDSP_vadd(f + t * h, 1, bias, 1, f + t * h, 1, vDSP_Length(h)) }
        }
    }

    /// Joint logits [1030] = W_out relu(f_t + g) + b_out; returns (argmax token over 1025, argmax duration bin).
    func joint(f: UnsafePointer<Float>, g: UnsafePointer<Float>, z: UnsafeMutablePointer<Float>,
               logits: UnsafeMutablePointer<Float>) -> (Int, Int) {
        vDSP_vadd(f, 1, g, 1, z, 1, vDSP_Length(h))
        var zero: Float = 0
        vDSP_vthr(z, 1, &zero, z, 1, vDSP_Length(h))
        w.outB.withUnsafeBufferPointer { ob in
            if let base = ob.baseAddress { memcpy(logits, base, NativeWeights.outputs * MemoryLayout<Float>.size) }
        }
        cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(NativeWeights.outputs), Int32(h),
                    1.0, w.outW, Int32(h), z, 1, 1.0, logits, 1)
        return (argmax(logits, 1025), argmax(logits + 1025, 5))
    }

    /// The first maximum, as torch.max picks it.
    @inline(__always) func argmax(_ p: UnsafePointer<Float>, _ n: Int) -> Int {
        var best = 0
        for i in 1..<n where p[i] > p[best] { best = i }
        return best
    }
}

/// A stride-aware view of encoder frames: the Core ML output [1, 1024, T] or [1, T, 1024].
struct EncoderFrames {
    let count: Int
    let hiddenStride: Int
    let timeStride: Int
    let base: UnsafeMutablePointer<Float>
    /// Keeps the memory `base` points into alive.
    let owner: AnyObject

    init(count: Int, hiddenStride: Int, timeStride: Int, base: UnsafeMutablePointer<Float>, owner: AnyObject) {
        self.count = count
        self.hiddenStride = hiddenStride
        self.timeStride = timeStride
        self.base = base
        self.owner = owner
    }

    init(_ output: MLMultiArray, validLength: Int) throws(TranscriptionError) {
        let shape = output.shape.map(\.intValue), strides = output.strides.map(\.intValue)
        guard shape.count == 3, shape[0] == 1, shape[1] == 1024 || shape[2] == 1024, output.dataType == .float32 else {
            throw .invalidModelOutput
        }
        let hiddenAxis = shape[1] == 1024 ? 1 : 2
        let timeAxis = 3 - hiddenAxis
        hiddenStride = strides[hiddenAxis]
        timeStride = strides[timeAxis]
        count = min(validLength, shape[timeAxis])
        guard count > 0, hiddenStride > 0, timeStride > 0 else { throw .invalidModelOutput }
        owner = output
        base = output.dataPointer.bindMemory(to: Float.self, capacity: output.count)
    }
}
