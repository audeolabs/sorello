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
/// Keeps one validated backing `Data` (owned bytes when hashed from disk, or memory-mapped when the caller passed a
/// read-only mapping for a signed app bundle) so large weight tables can be read in place without copying per tensor.
struct NativeBlob {
    struct Entry {
        let shape: [Int]
        let offset: Int
        let count: Int
    }

    let data: Data
    let entries: [String: Entry]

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

    /// Parses `json` using a blob already read or mapped when `manifest["file"]` matches `preloadedFile`, avoiding a
    /// second read and hash during model load. `manifestSHA256` is the SHA-256 the model bundle's manifest gives for
    /// that blob, which the blob's own manifest must give too; the caller has hashed the blob against it, or trusts it
    /// unhashed (`ModelVerification.signedAppBundle`). Any other blob is read into owned bytes and hashed here.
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

    /// Directly from already-validated, 4-byte-aligned backing storage (used to share one storage path with
    /// in-memory test tensors).
    fileprivate init(alignedData: Data, entries: [String: Entry]) {
        self.data = alignedData
        self.entries = entries
    }

    private init(json: Data,
                 loadBlob: (_ file: String, _ expectedSHA: String) throws(TranscriptionError) -> Data)
        throws(TranscriptionError) {
        guard let manifest = try? JSONSerialization.jsonObject(with: json) as? [String: Any],
              let file = manifest["file"] as? String, !file.isEmpty, !file.contains("/"), file != ".", file != "..",
              let sha = manifest["sha256"] as? String,
              let list = manifest["tensors"] as? [[String: Any]] else {
            throw .invalidModelFile
        }
        let rawBlob = try loadBlob(file, sha)
        var out: [String: Entry] = [:]
        out.reserveCapacity(list.count)
        for tensor in list {
            guard let name = tensor["name"] as? String, let shape = tensor["shape"] as? [Int],
                  !shape.isEmpty, shape.allSatisfy({ $0 > 0 }),
                  let offset = tensor["offset"] as? Int, offset >= 0, offset % 4 == 0,
                  let bytes = tensor["bytes"] as? Int, bytes > 0, bytes % 4 == 0,
                  offset <= rawBlob.count, bytes <= rawBlob.count - offset else {
                throw .invalidModelFile
            }
            var count = 1
            for dimension in shape {
                let product = count.multipliedReportingOverflow(by: dimension)
                guard !product.overflow else { throw .invalidModelFile }
                count = product.partialValue
            }
            guard count == bytes / 4, out[name] == nil else { throw .invalidModelFile }
            out[name] = Entry(shape: shape, offset: offset, count: count)
        }
        data = out.isEmpty ? rawBlob : Self.alignFloat32(rawBlob)
        entries = out
    }

    /// Returns `data` unchanged when empty or already single-region, out-of-line (> 14-byte inline `Data` threshold)
    /// and 4-byte aligned (always true for memory-mapped files and large heap buffers); otherwise copies into a
    /// 16-byte-aligned heap buffer so `Float` rebinds inside `withUnsafeBytes` are always aligned.
    private static func alignFloat32(_ data: Data) -> Data {
        guard !data.isEmpty else { return data }
        let aligned = data.withUnsafeBytes { raw in
            raw.baseAddress.map { Int(bitPattern: $0) % MemoryLayout<Float>.alignment == 0 } ?? false
        }
        if aligned && data.count > 16 && data.regions.count == 1 { return data }
        let pointer = UnsafeMutableRawPointer.allocate(byteCount: data.count, alignment: 16)
        data.copyBytes(to: UnsafeMutableRawBufferPointer(start: pointer, count: data.count))
        return Data(bytesNoCopy: pointer, count: data.count, deallocator: .custom { raw, _ in raw.deallocate() })
    }

    func slice(_ name: String, _ shape: [Int]) throws(TranscriptionError) -> Entry {
        guard let entry = entries[name], entry.shape == shape else { throw .invalidModelFile }
        return entry
    }

    func tensor(_ name: String, _ shape: [Int]) throws(TranscriptionError) -> [Float] {
        let entry = try slice(name, shape)
        return data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { preconditionFailure("Non-empty tensor blob has no base") }
            return Array<Float>(unsafeUninitializedCapacity: entry.count) { buffer, initializedCount in
                guard let destination = buffer.baseAddress else { preconditionFailure("Non-empty buffer has no base") }
                memcpy(destination, base.advanced(by: entry.offset), entry.count * MemoryLayout<Float>.size)
                initializedCount = entry.count
            }
        }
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

/// The decoder and joint weights (`decoder_joint.json` and its backing blob), checked against their expected shapes.
/// All large matrices stay in one contiguous `Data` (memory-mapped read-only for a signed app bundle, or owned bytes
/// when verified from a writable store) rather than being copied per tensor or pre-expanded into `table0`/`w1cat`;
/// only the two 10 KB summed LSTM biases (`bias0`, `bias1`) live beside it.
final class NativeWeights {
    static let hidden = 640, dModel = 1024, outputs = 1030, vocabPlusBlank = 1025
    private static let gateCount = 4 * hidden
    private static let decoderPrefix = "decoder.prediction."

    private static let tensorLayout: [(name: String, shape: [Int])] = [
        (decoderPrefix + "embed.weight", [vocabPlusBlank, hidden]),
        (decoderPrefix + "dec_rnn.lstm.weight_ih_l0", [gateCount, hidden]),
        (decoderPrefix + "dec_rnn.lstm.weight_hh_l0", [gateCount, hidden]),
        (decoderPrefix + "dec_rnn.lstm.bias_ih_l0", [gateCount]),
        (decoderPrefix + "dec_rnn.lstm.bias_hh_l0", [gateCount]),
        (decoderPrefix + "dec_rnn.lstm.weight_ih_l1", [gateCount, hidden]),
        (decoderPrefix + "dec_rnn.lstm.weight_hh_l1", [gateCount, hidden]),
        (decoderPrefix + "dec_rnn.lstm.bias_ih_l1", [gateCount]),
        (decoderPrefix + "dec_rnn.lstm.bias_hh_l1", [gateCount]),
        ("joint.enc.weight", [hidden, dModel]),
        ("joint.enc.bias", [hidden]),
        ("joint.pred.weight", [hidden, hidden]),
        ("joint.pred.bias", [hidden]),
        ("joint.joint_net.2.weight", [outputs, hidden]),
        ("joint.joint_net.2.bias", [outputs]),
    ]

    fileprivate struct Pointers {
        let embed: UnsafePointer<Float>
        let wih0: UnsafePointer<Float>
        let whh0: UnsafePointer<Float>
        let wih1: UnsafePointer<Float>
        let whh1: UnsafePointer<Float>
        let encW: UnsafePointer<Float>
        let encB: UnsafePointer<Float>
        let predW: UnsafePointer<Float>
        let predB: UnsafePointer<Float>
        let outW: UnsafePointer<Float>
        let outB: UnsafePointer<Float>
    }

    private let data: Data
    private let embed: NativeBlob.Entry
    private let wih0: NativeBlob.Entry
    private let whh0: NativeBlob.Entry
    private let wih1: NativeBlob.Entry
    private let whh1: NativeBlob.Entry
    private let encW: NativeBlob.Entry
    private let encB: NativeBlob.Entry
    private let predW: NativeBlob.Entry
    private let predB: NativeBlob.Entry
    private let outW: NativeBlob.Entry
    private let outB: NativeBlob.Entry
    let bias0: [Float]
    let bias1: [Float]

    convenience init(directory: URL) throws(TranscriptionError) {
        try self.init(blob: try NativeBlob(directory: directory, stem: "decoder_joint"))
    }

    /// From NeMo-named tensors in memory, sizes checked; packed into one aligned blob so tests exercise the exact
    /// same pointer path as a file-backed blob.
    convenience init(tensors: [String: [Float]]) throws(TranscriptionError) {
        var totalBytes = 0
        var slices: [([Float], Int, [Int], String)] = []
        slices.reserveCapacity(Self.tensorLayout.count)
        for (name, shape) in Self.tensorLayout {
            let expectedCount = shape.reduce(1, *)
            guard let values = tensors[name], values.count == expectedCount else { throw .invalidModelFile }
            slices.append((values, totalBytes, shape, name))
            totalBytes += expectedCount * MemoryLayout<Float>.size
        }
        let pointer = UnsafeMutableRawPointer.allocate(byteCount: totalBytes, alignment: 16)
        var entries: [String: NativeBlob.Entry] = [:]
        entries.reserveCapacity(Self.tensorLayout.count)
        for (values, offset, shape, name) in slices {
            values.withUnsafeBytes { raw in
                if let base = raw.baseAddress {
                    memcpy(pointer.advanced(by: offset), base, raw.count)
                }
            }
            entries[name] = NativeBlob.Entry(shape: shape, offset: offset, count: values.count)
        }
        let data = Data(bytesNoCopy: pointer, count: totalBytes, deallocator: .custom { raw, _ in raw.deallocate() })
        try self.init(blob: NativeBlob(alignedData: data, entries: entries))
    }

    init(blob: NativeBlob) throws(TranscriptionError) {
        var validated: [NativeBlob.Entry] = []
        validated.reserveCapacity(Self.tensorLayout.count)
        for (name, shape) in Self.tensorLayout {
            validated.append(try blob.slice(name, shape))
        }
        let embed = validated[0], wih0 = validated[1], whh0 = validated[2]
        let bih0 = validated[3], bhh0 = validated[4]
        let wih1 = validated[5], whh1 = validated[6]
        let bih1 = validated[7], bhh1 = validated[8]
        let encW = validated[9], encB = validated[10]
        let predW = validated[11], predB = validated[12]
        let outW = validated[13], outB = validated[14]

        let h = Self.hidden, v = Self.vocabPlusBlank
        let (blankRowZero, b0, b1): (Bool, [Float], [Float]) = Self.withFloatBase(of: blob.data) { floatBase in
            guard let floatBase else { return (false, [], []) }
            let embedPtr = floatBase.advanced(by: embed.offset / MemoryLayout<Float>.stride)
            let blankRow = UnsafeBufferPointer(start: embedPtr + (v - 1) * h, count: h)
            guard blankRow.allSatisfy({ $0 == 0 }) else { return (false, [], []) }
            let bias0 = Self.addVectors(floatBase, bih0, bhh0)
            let bias1 = Self.addVectors(floatBase, bih1, bhh1)
            return (true, bias0, bias1)
        }
        // The blank embedding row is the start symbol, and must be zero.
        guard blankRowZero else { throw .invalidModelFile }

        self.data = blob.data
        self.embed = embed
        self.wih0 = wih0
        self.whh0 = whh0
        self.wih1 = wih1
        self.whh1 = whh1
        self.encW = encW
        self.encB = encB
        self.predW = predW
        self.predB = predB
        self.outW = outW
        self.outB = outB
        self.bias0 = b0
        self.bias1 = b1
    }

    fileprivate func withPointers<R>(_ body: (Pointers) -> R) -> R {
        Self.withFloatBase(of: data) { floatBase in
            guard let floatBase else { preconditionFailure("Non-empty weight blob has no base") }
            @inline(__always) func pointer(_ entry: NativeBlob.Entry) -> UnsafePointer<Float> {
                floatBase.advanced(by: entry.offset / MemoryLayout<Float>.stride)
            }
            return body(Pointers(
                embed: pointer(embed), wih0: pointer(wih0), whh0: pointer(whh0),
                wih1: pointer(wih1), whh1: pointer(whh1),
                encW: pointer(encW), encB: pointer(encB),
                predW: pointer(predW), predB: pointer(predB),
                outW: pointer(outW), outB: pointer(outB)
            ))
        }
    }

    /// Scoped temporary `Float` rebind over the 4-byte-aligned prefix of `data` so backing `Data` storage is never
    /// permanently rebound across callers.
    private static func withFloatBase<R>(of data: Data, _ body: (UnsafePointer<Float>?) -> R) -> R {
        data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return body(nil) }
            let stride = MemoryLayout<Float>.stride
            let alignedCount = (raw.count / stride) * stride
            return UnsafeRawBufferPointer(start: base, count: alignedCount).withMemoryRebound(to: Float.self) { floats in
                body(floats.baseAddress)
            }
        }
    }

    private static func addVectors(_ floatBase: UnsafePointer<Float>, _ a: NativeBlob.Entry,
                                   _ b: NativeBlob.Entry) -> [Float] {
        precondition(a.count == b.count)
        let stride = MemoryLayout<Float>.stride
        let pa = floatBase.advanced(by: a.offset / stride)
        let pb = floatBase.advanced(by: b.offset / stride)
        return Array<Float>(unsafeUninitializedCapacity: a.count) { buffer, initializedCount in
            guard let dst = buffer.baseAddress else { preconditionFailure("Non-empty bias buffer has no base") }
            vDSP_vadd(pa, 1, pb, 1, dst, 1, vDSP_Length(a.count))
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
        precondition(token >= 0 && token < NativeWeights.vocabPlusBlank, "Token index out of range")
        let g = 4 * h
        let gateBytes = g * MemoryLayout<Float>.size
        w.withPointers { p in
            gates.withUnsafeMutableBufferPointer { gp in
                guard let gates = gp.baseAddress else { return }
                // Layer 0: gates = bias0 + W_ih0 embed[token] + W_hh0 h0.
                w.bias0.withUnsafeBufferPointer { b0 in
                    if let base = b0.baseAddress { memcpy(gates, base, gateBytes) }
                }
                cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                            1.0, p.wih0, Int32(h), p.embed + token * h, 1, 1.0, gates, 1)
                cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                            1.0, p.whh0, Int32(h), hidden, 1, 1.0, gates, 1)
                cell(gates, h: hidden, c: c)
                // Layer 1: gates = bias1 + W_ih1 h0' + W_hh1 h1.
                w.bias1.withUnsafeBufferPointer { b1 in
                    if let base = b1.baseAddress { memcpy(gates, base, gateBytes) }
                }
                cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                            1.0, p.wih1, Int32(h), hidden, 1, 1.0, gates, 1)
                cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                            1.0, p.whh1, Int32(h), hidden + h, 1, 1.0, gates, 1)
                cell(gates, h: hidden + h, c: c + h)
                // g = W_pred h_top + b_pred.
                memcpy(output, p.predB, h * MemoryLayout<Float>.size)
                cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(h), Int32(h),
                            1.0, p.predW, Int32(h), hidden + h, 1, 1.0, output, 1)
            }
        }
    }

    /// The encoder-side joint projection of frames 0..<length: f [length, 640] = E W_encᵀ + b_enc (one sgemm).
    func project(_ frames: EncoderFrames, length: Int, into f: UnsafeMutablePointer<Float>) {
        guard length > 0 else { return }
        let d = NativeWeights.dModel
        w.withPointers { p in
            if frames.hiddenStride == 1 && frames.timeStride >= d {
                // Row-major [T, 1024] (possibly padded between frames).
                cblas_sgemm(CblasRowMajor, CblasNoTrans, CblasTrans,
                            Int32(length), Int32(h), Int32(d),
                            1.0, frames.base, Int32(frames.timeStride),
                            p.encW, Int32(d),
                            0.0, f, Int32(h))
            } else if frames.timeStride == 1 && frames.hiddenStride >= length {
                // Channel-first [1024, T] (Core ML's default layout): pass directly with CblasTrans.
                cblas_sgemm(CblasRowMajor, CblasTrans, CblasTrans,
                            Int32(length), Int32(h), Int32(d),
                            1.0, frames.base, Int32(frames.hiddenStride),
                            p.encW, Int32(d),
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
                                p.encW, Int32(d),
                                0.0, f, Int32(h))
                }
            }
            for t in 0..<length { vDSP_vadd(f + t * h, 1, p.encB, 1, f + t * h, 1, vDSP_Length(h)) }
        }
    }

    /// Joint logits [1030] = W_out relu(f_t + g) + b_out; returns (argmax token over 1025, argmax duration bin).
    func joint(f: UnsafePointer<Float>, g: UnsafePointer<Float>, z: UnsafeMutablePointer<Float>,
               logits: UnsafeMutablePointer<Float>) -> (Int, Int) {
        vDSP_vadd(f, 1, g, 1, z, 1, vDSP_Length(h))
        var zero: Float = 0
        vDSP_vthr(z, 1, &zero, z, 1, vDSP_Length(h))
        w.withPointers { p in
            memcpy(logits, p.outB, NativeWeights.outputs * MemoryLayout<Float>.size)
            cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(NativeWeights.outputs), Int32(h),
                        1.0, p.outW, Int32(h), z, 1, 1.0, logits, 1)
        }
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
