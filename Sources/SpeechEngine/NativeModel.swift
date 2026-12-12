import Accelerate
import CoreML
import Darwin
import DictionaryKit
import Foundation
import os
import Synchronization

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

    fileprivate func withPointers<R>(_ body: (Pointers) throws -> R) rethrows -> R {
        try Self.withFloatBase(of: data) { floatBase in
            guard let floatBase else { preconditionFailure("Non-empty weight blob has no base") }
            @inline(__always) func pointer(_ entry: NativeBlob.Entry) -> UnsafePointer<Float> {
                floatBase.advanced(by: entry.offset / MemoryLayout<Float>.stride)
            }
            return try body(Pointers(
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
    private static func withFloatBase<R>(of data: Data, _ body: (UnsafePointer<Float>?) throws -> R) rethrows -> R {
        try data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return try body(nil) }
            let stride = MemoryLayout<Float>.stride
            let alignedCount = (raw.count / stride) * stride
            return try UnsafeRawBufferPointer(start: base, count: alignedCount).withMemoryRebound(to: Float.self) { floats in
                try body(floats.baseAddress)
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

/// Bounded, lazily allocated frequency-aware cache for `bias0 + W_ih0 * embed[token]` (10 KB per entry).
/// Used within a single `NativeMath.decode` call (one isolation domain only): allocates at most `capacity` slots on
/// first admission (no transient reallocation spike) and wipes/releases its buffer on exit so no spoken tokens ever
/// persist between decode calls.
private final class TokenProjectionCache {
    static let gateCount = 4 * NativeWeights.hidden
    static let vocabSize = NativeWeights.vocabPlusBlank - 1 // Blank (1024) has a zero embedding row.
    private static let gateBytes = gateCount * MemoryLayout<Float>.size

    let capacity: Int
    private var storage: UnsafeMutablePointer<Float>?
    private var count = 0
    private var tokenToSlot: [Int16]
    private var tokenFreq: [UInt16]
    private var slotToToken: [Int16]

    init(capacity: Int) {
        let clamped = max(0, min(capacity, Self.vocabSize))
        self.capacity = clamped
        if clamped > 0 {
            tokenToSlot = [Int16](repeating: -1, count: Self.vocabSize)
            tokenFreq = [UInt16](repeating: 0, count: Self.vocabSize)
            slotToToken = [Int16](repeating: -1, count: clamped)
        } else {
            tokenToSlot = []
            tokenFreq = []
            slotToToken = []
        }
    }

    deinit {
        clear()
    }

    /// Inspection snapshot for tests verifying both population and complete wipe/release.
    func snapshot() -> (count: Int, hasStorage: Bool, anySlotMapped: Bool, anyFrequencyNonZero: Bool) {
        let anyMapped = tokenToSlot.contains { $0 >= 0 } || slotToToken.contains { $0 >= 0 }
        let anyFreq = tokenFreq.contains { $0 != 0 }
        return (count, storage != nil, anyMapped, anyFreq)
    }

    /// Wipes all written projections and token frequency metadata, releasing the backing buffer so no spoken tokens
    /// linger in memory after a decode call exits.
    func clear() {
        if let storage {
            if count > 0 {
                memset(storage, 0, count * Self.gateBytes)
            }
            storage.deallocate()
            self.storage = nil
        }
        count = 0
        if capacity > 0 {
            tokenToSlot.withUnsafeMutableBufferPointer { buf in
                for i in 0..<buf.count { buf[i] = -1 }
            }
            tokenFreq.withUnsafeMutableBufferPointer { buf in
                for i in 0..<buf.count { buf[i] = 0 }
            }
            slotToToken.withUnsafeMutableBufferPointer { buf in
                for i in 0..<buf.count { buf[i] = -1 }
            }
        }
    }

    private func ensureStorage() -> UnsafeMutablePointer<Float> {
        if let storage { return storage }
        let buffer = UnsafeMutablePointer<Float>.allocate(capacity: capacity * Self.gateCount)
        storage = buffer
        return buffer
    }

    private func recordAccess(_ token: Int) -> UInt16 {
        let current = tokenFreq[token]
        if current < UInt16.max - 1 {
            let next = current &+ 1
            tokenFreq[token] = next
            return next
        }
        // Halve all counters on saturation so topic shifts adapt over long runs.
        for i in 0..<Self.vocabSize { tokenFreq[i] >>= 1 }
        let next = tokenFreq[token] &+ 1
        tokenFreq[token] = next
        return next
    }

    /// Returns the cached `bias0 + W_ih0 * embed[token]` vector if present, recording the access.
    @inline(__always)
    func lookup(_ token: Int) -> UnsafePointer<Float>? {
        guard capacity > 0 else { return nil }
        _ = recordAccess(token)
        let slot = tokenToSlot[token]
        guard slot >= 0, let base = storage else { return nil }
        return UnsafePointer(base + Int(slot) * Self.gateCount)
    }

    /// Admits `token` into a free slot or replaces the least-frequent cached slot when `token`'s frequency strictly
    /// exceeds the victim's (avoiding equal-frequency eviction churn). Returns nil if the cache is disabled or `token`
    /// should not displace hotter entries.
    func tryAdmit(_ token: Int, compute: (UnsafeMutablePointer<Float>) -> Void) -> UnsafePointer<Float>? {
        guard capacity > 0 else { return nil }
        let slot: Int
        if count < capacity {
            slot = count
            count += 1
        } else {
            let incomingFreq = tokenFreq[token]
            var victim = 0
            var minFreq = tokenFreq[Int(slotToToken[0])]
            if minFreq > 0 {
                for s in 1..<capacity {
                    let freq = tokenFreq[Int(slotToToken[s])]
                    if freq < minFreq {
                        minFreq = freq
                        victim = s
                        if minFreq == 0 { break }
                    }
                }
            }
            guard incomingFreq > minFreq else { return nil }
            let evictedToken = Int(slotToToken[victim])
            tokenToSlot[evictedToken] = -1
            slot = victim
        }
        let base = ensureStorage()
        let destination = base + slot * Self.gateCount
        compute(destination)
        slotToToken[slot] = Int16(token)
        tokenToSlot[token] = Int16(slot)
        return UnsafePointer(destination)
    }
}

/// Read-only lifecycle counters for a worker pool instance so teardown tests can prove workers started and exited.
final class DecoderWorkerStats: Sendable {
    private let startedCount = Atomic<Int>(0)
    private let exitedCount = Atomic<Int>(0)

    var started: Int { startedCount.load(ordering: .acquiring) }
    var exited: Int { exitedCount.load(ordering: .acquiring) }

    func recordStart() { startedCount.add(1, ordering: .releasing) }
    func recordExit() { exitedCount.add(1, ordering: .releasing) }
}

/// Shared worker synchronization state, held separately from `DecoderWorkerPool` so worker threads never retain their
/// owning pool and `DecoderWorkerPool.deinit` always runs and joins every thread before `PoolState` deinitializes.
/// Safe: `jobState` is guarded by `OSAllocatedUnfairLock`; condition-variable waits and lifecycle transitions are
/// guarded by `waitLock`; `epoch`/`waitingWorkers` and `doneChunks`/`callerWaiting` use sequentially consistent Dekker
/// pairs so fast-path dispatches avoid taking `waitLock` while stalled callers/workers block without lost wakeups.
private final class PoolState: @unchecked Sendable {
    struct Job {
        var rows: Int32 = 0
        var cols: Int32 = 0
        var matA: UnsafePointer<Float>? = nil
        var vecA: UnsafePointer<Float>? = nil
        var matB: UnsafePointer<Float>? = nil
        var vecB: UnsafePointer<Float>? = nil
        var out: UnsafeMutablePointer<Float>? = nil
    }

    struct JobState {
        var job = Job()
        var nextChunk = 0
        var totalChunks = 0
    }

    let jobState = OSAllocatedUnfairLock(uncheckedState: JobState())
    let waitLock: UnsafeMutablePointer<pthread_mutex_t>
    let workCond: UnsafeMutablePointer<pthread_cond_t>
    let doneCond: UnsafeMutablePointer<pthread_cond_t>
    // 0 = parked, 1 = active, 2 = stopping
    let lifecycle = Atomic<UInt32>(0)
    let epoch = Atomic<UInt64>(0)
    let waitingWorkers = Atomic<Int>(0)
    let doneChunks = Atomic<Int>(0)
    let callerWaiting = Atomic<Bool>(false)
    let stats = DecoderWorkerStats()

    init() {
        waitLock = .allocate(capacity: 1)
        workCond = .allocate(capacity: 1)
        doneCond = .allocate(capacity: 1)
        waitLock.initialize(to: pthread_mutex_t())
        workCond.initialize(to: pthread_cond_t())
        doneCond.initialize(to: pthread_cond_t())
        pthread_mutex_init(waitLock, nil)
        pthread_cond_init(workCond, nil)
        pthread_cond_init(doneCond, nil)
    }

    deinit {
        pthread_cond_destroy(doneCond)
        pthread_cond_destroy(workCond)
        pthread_mutex_destroy(waitLock)
        doneCond.deallocate()
        workCond.deallocate()
        waitLock.deallocate()
    }

    func wake() {
        pthread_mutex_lock(waitLock)
        lifecycle.store(1, ordering: .releasing)
        pthread_cond_broadcast(workCond)
        pthread_mutex_unlock(waitLock)
    }

    func park() {
        jobState.withLockUnchecked { state in
            state.job = Job()
            state.nextChunk = 0
            state.totalChunks = 0
        }
        pthread_mutex_lock(waitLock)
        lifecycle.store(0, ordering: .releasing)
        pthread_cond_broadcast(workCond)
        pthread_mutex_unlock(waitLock)
    }

    func stop() {
        jobState.withLockUnchecked { state in
            state.job = Job()
            state.nextChunk = 0
            state.totalChunks = 0
        }
        pthread_mutex_lock(waitLock)
        lifecycle.store(2, ordering: .releasing)
        pthread_cond_broadcast(workCond)
        pthread_mutex_unlock(waitLock)
    }

    @inline(__always)
    func runChunks() {
        while true {
            let claimed: (idx: Int, total: Int, job: Job)? = jobState.withLockUnchecked { state in
                guard state.nextChunk < state.totalChunks else { return nil }
                let idx = state.nextChunk
                state.nextChunk = idx + 1
                return (idx, state.totalChunks, state.job)
            }
            guard let (idx, total, j) = claimed else { return }
            let rows = Int(j.rows), cols = Int(j.cols)
            let chunk = rows / total, rem = rows % total
            let r0 = idx * chunk + min(idx, rem)
            let cnt = chunk + (idx < rem ? 1 : 0)
            if cnt > 0, let out = j.out {
                if let matA = j.matA, let vecA = j.vecA {
                    cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(cnt), Int32(cols),
                                1.0, matA + r0 * cols, Int32(cols), vecA, 1, 1.0, out + r0, 1)
                }
                if let matB = j.matB, let vecB = j.vecB {
                    cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(cnt), Int32(cols),
                                1.0, matB + r0 * cols, Int32(cols), vecB, 1, 1.0, out + r0, 1)
                }
            }
            let finished = doneChunks.add(1, ordering: .sequentiallyConsistent).newValue
            if finished == total && callerWaiting.load(ordering: .sequentiallyConsistent) {
                pthread_mutex_lock(waitLock)
                pthread_cond_signal(doneCond)
                pthread_mutex_unlock(waitLock)
            }
        }
    }

    func workerLoop() {
        stats.recordStart()
        defer { stats.recordExit() }
        var seenEpoch: UInt64 = 0
        while true {
            let lc = lifecycle.load(ordering: .acquiring)
            if lc == 2 { return }
            if lc == 0 {
                pthread_mutex_lock(waitLock)
                while lifecycle.load(ordering: .acquiring) == 0 {
                    pthread_cond_wait(workCond, waitLock)
                }
                let stopping = lifecycle.load(ordering: .acquiring) == 2
                pthread_mutex_unlock(waitLock)
                if stopping { return }
            }
            // Brief bounded spin (100 µs) covers the ~10–20 µs serial cell/joint gap between dispatches;
            // if the caller stalls or is preempted, fall back to blocking on `workCond`.
            var gotWork = false
            let spinStart = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
            spinLoop: while true {
                for _ in 0..<512 {
                    let current = epoch.load(ordering: .acquiring)
                    if current != seenEpoch {
                        seenEpoch = current
                        gotWork = true
                        break spinLoop
                    }
                    if lifecycle.load(ordering: .acquiring) != 1 { break spinLoop }
                }
                if clock_gettime_nsec_np(CLOCK_UPTIME_RAW) &- spinStart >= 100_000 { break }
            }
            if gotWork {
                runChunks()
                continue
            }
            if lifecycle.load(ordering: .acquiring) != 1 { continue }

            pthread_mutex_lock(waitLock)
            waitingWorkers.add(1, ordering: .sequentiallyConsistent)
            while epoch.load(ordering: .sequentiallyConsistent) == seenEpoch
                    && lifecycle.load(ordering: .acquiring) == 1 {
                pthread_cond_wait(workCond, waitLock)
            }
            waitingWorkers.subtract(1, ordering: .relaxed)
            let current = epoch.load(ordering: .acquiring)
            let stopping = lifecycle.load(ordering: .acquiring) == 2
            pthread_mutex_unlock(waitLock)
            if stopping { return }
            if current != seenEpoch {
                seenEpoch = current
                runChunks()
            }
        }
    }

    func dispatch(_ newJob: Job, maxThreads: Int) {
        let rows = Int(newJob.rows)
        guard rows > 0, newJob.out != nil else { return }
        let total = min(maxThreads, rows)
        // Reset doneChunks inside the lock before exposing nextChunk = 0 so a worker claiming a chunk
        // immediately after unlock can never race with doneChunks initialization.
        jobState.withLockUnchecked { state in
            doneChunks.store(0, ordering: .relaxed)
            state.job = newJob
            state.nextChunk = 0
            state.totalChunks = total
        }
        epoch.add(1, ordering: .sequentiallyConsistent)
        if waitingWorkers.load(ordering: .sequentiallyConsistent) > 0 {
            pthread_mutex_lock(waitLock)
            pthread_cond_broadcast(workCond)
            pthread_mutex_unlock(waitLock)
        }
        runChunks()
        var done = false
        let doneStart = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
        doneSpin: while true {
            for _ in 0..<256 {
                if doneChunks.load(ordering: .acquiring) >= total {
                    done = true
                    break doneSpin
                }
            }
            if clock_gettime_nsec_np(CLOCK_UPTIME_RAW) &- doneStart >= 100_000 { break }
        }
        if !done {
            pthread_mutex_lock(waitLock)
            callerWaiting.store(true, ordering: .sequentiallyConsistent)
            while doneChunks.load(ordering: .sequentiallyConsistent) < total {
                pthread_cond_wait(doneCond, waitLock)
            }
            callerWaiting.store(false, ordering: .relaxed)
            pthread_mutex_unlock(waitLock)
        }
    }
}

/// Work-stealing row-sharded BLAS worker pool, active only during a decode call and parked on a condition variable
/// between calls (0% idle CPU). Inherits the QoS of the decoding executor that creates it.
private final class DecoderWorkerPool {
    typealias Job = PoolState.Job

    var maxThreads: Int { threads.count + 1 }
    var stats: DecoderWorkerStats { state.stats }
    private let state = PoolState()
    private var threads: [pthread_t] = []

    init(workers: Int) {
        let callerQoS = qos_class_self()
        threads.reserveCapacity(max(workers, 0))
        for _ in 0..<max(workers, 0) {
            let retained = Unmanaged.passRetained(state)
            var attr = pthread_attr_t()
            pthread_attr_init(&attr)
            pthread_attr_set_qos_class_np(&attr, callerQoS, 0)
            var thread: pthread_t?
            let rc = pthread_create(&thread, &attr, { raw in
                let state = Unmanaged<PoolState>.fromOpaque(raw).takeRetainedValue()
                state.workerLoop()
                return nil
            }, retained.toOpaque())
            pthread_attr_destroy(&attr)
            if rc == 0, let thread {
                threads.append(thread)
            } else {
                retained.release()
            }
        }
    }

    deinit {
        state.stop()
        for thread in threads { pthread_join(thread, nil) }
    }

    func wake() {
        guard !threads.isEmpty else { return }
        state.wake()
    }

    func park() {
        guard !threads.isEmpty else { return }
        state.park()
    }

    func dispatch(_ newJob: Job) {
        guard !threads.isEmpty else {
            guard newJob.rows > 0, let out = newJob.out else { return }
            if let matA = newJob.matA, let vecA = newJob.vecA {
                cblas_sgemv(CblasRowMajor, CblasNoTrans, newJob.rows, newJob.cols,
                            1.0, matA, newJob.cols, vecA, 1, 1.0, out, 1)
            }
            if let matB = newJob.matB, let vecB = newJob.vecB {
                cblas_sgemv(CblasRowMajor, CblasNoTrans, newJob.rows, newJob.cols,
                            1.0, matB, newJob.cols, vecB, 1, 1.0, out, 1)
            }
            return
        }
        state.dispatch(newJob, maxThreads: maxThreads)
    }
}

/// The decoder's math: the 2-layer LSTM step (PyTorch gate order i, f, g, o), the prediction projection and the
/// joint. Holds scratch buffers and a small bounded token-projection cache, so it is used from one isolation domain
/// only.
final class NativeMath {
    /// Bounded cache capacity for `bias0 + W_ih0 * embed[token]` (96 × 10 KB = 960 KB worst case, lazily allocated).
    static let defaultCacheCapacity = 96

    /// Platform ceiling on decoder threads: 2 on iPhone (caller + 1 worker), 4 on Mac (caller + up to 3 workers).
    static let defaultThreadLimit: Int = {
        #if os(iOS)
        return 2
        #else
        return 4
        #endif
    }()

    /// Resolves the decoder thread count from performance-core count with safe fallbacks, always enforcing the
    /// platform ceiling (`2` on iPhone, `4` on Mac) so unavailable sysctl queries never over-provision workers.
    static func resolveThreadCount(perfCores: Int?, physicalCPUs: Int?, activeProcessors: Int,
                                   platformLimit: Int = defaultThreadLimit) -> Int {
        let detected: Int
        if let perfCores, perfCores > 0 {
            detected = perfCores
        } else if let physicalCPUs, physicalCPUs > 0 {
            detected = physicalCPUs
        } else {
            detected = activeProcessors
        }
        return max(1, min(detected, max(1, platformLimit)))
    }

    /// Performance-core count bounded by `defaultThreadLimit` (2 on iPhone, up to 4 on Mac) so row-sharded
    /// `cblas_sgemv` saturates SLC bandwidth without E-core stragglers.
    static let defaultThreadCount: Int = {
        func sysctlInt(_ name: String) -> Int? {
            var count: Int32 = 0
            var size = MemoryLayout<Int32>.size
            guard sysctlbyname(name, &count, &size, nil, 0) == 0, count > 0 else { return nil }
            return Int(count)
        }
        return resolveThreadCount(
            perfCores: sysctlInt("hw.perflevel0.physicalcpu"),
            physicalCPUs: sysctlInt("hw.physicalcpu"),
            activeProcessors: ProcessInfo.processInfo.activeProcessorCount
        )
    }()

    let w: NativeWeights
    let h = NativeWeights.hidden
    private let maxThreads: Int
    private let tokenCache: TokenProjectionCache
    private var workerPool: DecoderWorkerPool?
    var gates = [Float](repeating: 0, count: 2560)
    /// Encoder frames copied time-major and contiguous only when Core ML lays them out with non-unit strides in both axes.
    private var frameScratch: [Float] = []
    /// Reusable decode scratch buffers (one isolation domain only).
    private let decodeH = FloatBuffer(count: 2 * NativeWeights.hidden)
    private let decodeC = FloatBuffer(count: 2 * NativeWeights.hidden)
    private let decodeG = FloatBuffer(count: NativeWeights.hidden)
    private let decodeZ = FloatBuffer(count: NativeWeights.hidden)
    private let decodeLogits = FloatBuffer(count: NativeWeights.outputs)
    /// Lazily cached `(h, c, g)` after `predict(blank)` from zero `(h, c)` (12.8 KB).
    private var initialBlankState: FloatBuffer?

    init(_ w: NativeWeights, cacheCapacity: Int = NativeMath.defaultCacheCapacity,
         maxThreads: Int = NativeMath.defaultThreadCount) {
        self.w = w
        self.maxThreads = max(1, maxThreads)
        self.tokenCache = TokenProjectionCache(capacity: cacheCapacity)
    }

    /// Wipes and releases the token-projection cache (keeping the weight-only `initialBlankState`).
    func clearTokenCache() {
        tokenCache.clear()
    }

    /// Inspection snapshot of the token-projection cache for privacy/cleanup tests.
    var tokenCacheSnapshot: (count: Int, hasStorage: Bool, anySlotMapped: Bool, anyFrequencyNonZero: Bool) {
        tokenCache.snapshot()
    }

    /// Lifecycle counters for the lazily created worker pool, exposed internally for teardown verification.
    var workerPoolStats: DecoderWorkerStats? { workerPool?.stats }

    /// Whether all content-dependent reusable decode scratch buffers are zeroed (for privacy cleanup tests).
    var decodeScratchIsZeroed: Bool {
        func allZero(_ ptr: UnsafePointer<Float>, _ count: Int) -> Bool {
            UnsafeBufferPointer(start: ptr, count: count).allSatisfy { $0.bitPattern == 0 }
        }
        return allZero(decodeH.pointer, 2 * h)
            && allZero(decodeC.pointer, 2 * h)
            && allZero(decodeG.pointer, h)
            && allZero(decodeZ.pointer, h)
            && allZero(decodeLogits.pointer, NativeWeights.outputs)
            && gates.allSatisfy { $0.bitPattern == 0 }
    }

    @inline(__always)
    private static func loadSIMD4(_ pointer: UnsafePointer<Float>, _ offset: Int) -> SIMD4<Float> {
        SIMD4<Float>(pointer[offset], pointer[offset + 1], pointer[offset + 2], pointer[offset + 3])
    }

    @inline(__always)
    private static func storeSIMD4(_ value: SIMD4<Float>, to pointer: UnsafeMutablePointer<Float>, _ offset: Int) {
        pointer[offset] = value[0]
        pointer[offset + 1] = value[1]
        pointer[offset + 2] = value[2]
        pointer[offset + 3] = value[3]
    }

    /// One LSTM cell update in place: h, c [640] with gates [2560] (already holding the input and bias part).
    /// Computes exact `sigmoid(x) = 1 / (1 + exp(-x))` on `i`, `f`, and `o` (preserving small negative-tail outputs
    /// like `sigmoid(-20) ≈ 2.06e-9`) via `vvexpf`, `tanh` on `g` via `vvtanhf`, and fused SIMD4 state updates.
    func cell(_ gates: UnsafeMutablePointer<Float>, h hidden: UnsafeMutablePointer<Float>, c: UnsafeMutablePointer<Float>) {
        let one = SIMD4<Float>(repeating: 1.0)
        let twoH = 2 * h
        let threeH = 3 * h
        let fourH = 4 * h
        var k = 0
        while k < twoH {
            Self.storeSIMD4(-Self.loadSIMD4(gates, k), to: gates, k)
            k += 4
        }
        k = threeH
        while k < fourH {
            Self.storeSIMD4(-Self.loadSIMD4(gates, k), to: gates, k)
            k += 4
        }
        var n2h = Int32(twoH)
        var nh = Int32(h)
        vvexpf(gates, gates, &n2h)
        vvtanhf(gates + twoH, gates + twoH, &nh)
        vvexpf(gates + threeH, gates + threeH, &nh)

        k = 0
        while k < h {
            let i = one / (one + Self.loadSIMD4(gates, k))
            let f = one / (one + Self.loadSIMD4(gates, h + k))
            let g = Self.loadSIMD4(gates, twoH + k)
            let cPrev = Self.loadSIMD4(c, k)
            Self.storeSIMD4(f * cPrev + i * g, to: c, k)
            k += 4
        }
        vvtanhf(hidden, c, &nh)
        k = 0
        while k < h {
            let o = one / (one + Self.loadSIMD4(gates, threeH + k))
            let tanhC = Self.loadSIMD4(hidden, k)
            Self.storeSIMD4(o * tanhC, to: hidden, k)
            k += 4
        }
    }

    /// The prediction network on `token` from state (h, c) [2, 640] each, updated in place; writes the projected
    /// output g = W_pred h_top + b_pred [640].
    func predict(_ token: Int, h hidden: UnsafeMutablePointer<Float>, c: UnsafeMutablePointer<Float>,
                 g output: UnsafeMutablePointer<Float>) {
        precondition(token >= 0 && token < NativeWeights.vocabPlusBlank, "Token index out of range")
        w.withPointers { p in
            w.bias0.withUnsafeBufferPointer { b0 in
                w.bias1.withUnsafeBufferPointer { b1 in
                    gates.withUnsafeMutableBufferPointer { gp in
                        guard let gatesPtr = gp.baseAddress, let bias0Ptr = b0.baseAddress,
                              let bias1Ptr = b1.baseAddress else { return }
                        predictCore(token, h: hidden, c: c, g: output, gates: gatesPtr,
                                    pointers: p, bias0: bias0Ptr, bias1: bias1Ptr, pool: nil)
                    }
                }
            }
        }
    }

    @inline(__always)
    private func predictCore(_ token: Int, h hidden: UnsafeMutablePointer<Float>, c: UnsafeMutablePointer<Float>,
                             g output: UnsafeMutablePointer<Float>, gates: UnsafeMutablePointer<Float>,
                             pointers p: NativeWeights.Pointers, bias0: UnsafePointer<Float>,
                             bias1: UnsafePointer<Float>, pool: DecoderWorkerPool?) {
        let g = 4 * h
        let gateBytes = g * MemoryLayout<Float>.size
        let hBytes = h * MemoryLayout<Float>.size

        // Layer 0: gates = bias0 + W_ih0 embed[token] + W_hh0 h0.
        // Blank's embedding row is verified all-zero at load time, and hot tokens reuse their memoized projection.
        var computeWih0 = false
        if token == SpeechCore.blank {
            memcpy(gates, bias0, gateBytes)
        } else if let cached = tokenCache.lookup(token) {
            memcpy(gates, cached, gateBytes)
        } else if let admitted = tokenCache.tryAdmit(token, compute: { slotPtr in
            memcpy(slotPtr, bias0, gateBytes)
            if let pool {
                pool.dispatch(.init(rows: Int32(g), cols: Int32(h),
                                    matA: p.wih0, vecA: p.embed + token * h, out: slotPtr))
            } else {
                cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                            1.0, p.wih0, Int32(h), p.embed + token * h, 1, 1.0, slotPtr, 1)
            }
        }) {
            memcpy(gates, admitted, gateBytes)
        } else {
            memcpy(gates, bias0, gateBytes)
            computeWih0 = true
        }

        if let pool {
            if computeWih0 {
                pool.dispatch(.init(rows: Int32(g), cols: Int32(h),
                                    matA: p.wih0, vecA: p.embed + token * h,
                                    matB: p.whh0, vecB: hidden, out: gates))
            } else {
                pool.dispatch(.init(rows: Int32(g), cols: Int32(h),
                                    matA: p.whh0, vecA: hidden, out: gates))
            }
        } else {
            if computeWih0 {
                cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                            1.0, p.wih0, Int32(h), p.embed + token * h, 1, 1.0, gates, 1)
            }
            cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                        1.0, p.whh0, Int32(h), hidden, 1, 1.0, gates, 1)
        }
        cell(gates, h: hidden, c: c)

        // Layer 1: gates = bias1 + W_ih1 h0' + W_hh1 h1.
        memcpy(gates, bias1, gateBytes)
        if let pool {
            pool.dispatch(.init(rows: Int32(g), cols: Int32(h),
                                matA: p.wih1, vecA: hidden,
                                matB: p.whh1, vecB: hidden + h, out: gates))
        } else {
            cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                        1.0, p.wih1, Int32(h), hidden, 1, 1.0, gates, 1)
            cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(g), Int32(h),
                        1.0, p.whh1, Int32(h), hidden + h, 1, 1.0, gates, 1)
        }
        cell(gates, h: hidden + h, c: c + h)

        // g = W_pred h_top + b_pred.
        memcpy(output, p.predB, hBytes)
        if let pool {
            pool.dispatch(.init(rows: Int32(h), cols: Int32(h),
                                matA: p.predW, vecA: hidden + h, out: output))
        } else {
            cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(h), Int32(h),
                        1.0, p.predW, Int32(h), hidden + h, 1, 1.0, output, 1)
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
        w.withPointers { p in
            let result = jointCore(f: f, g: g, z: z, logits: logits, outW: p.outW, outB: p.outB, pool: nil)
            return (result.token, result.duration)
        }
    }

    /// Fused ReLU (`z = max(0, f + g)`, preserving NaN so invalid encoder/prediction values fail finiteness),
    /// output projection, first-maximum argmax over tokens `0...1024` and duration bins `0..<5`, and IEEE-754
    /// finiteness check over all 1,030 logits in a single SIMD4 pass.
    @inline(__always)
    private func jointCore(f: UnsafePointer<Float>, g: UnsafePointer<Float>, z: UnsafeMutablePointer<Float>,
                           logits: UnsafeMutablePointer<Float>, outW: UnsafePointer<Float>,
                           outB: UnsafePointer<Float>, pool: DecoderWorkerPool?)
        -> (token: Int, duration: Int, allFinite: Bool) {
        let zero = SIMD4<Float>.zero
        var k = 0
        while k < h {
            var sum = Self.loadSIMD4(f, k) + Self.loadSIMD4(g, k)
            // `NaN .<= 0` is false, so NaN propagates to `logits` and fails `allFinite` just as `vDSP_vthr` did.
            sum.replace(with: zero, where: sum .<= zero)
            Self.storeSIMD4(sum, to: z, k)
            k += 4
        }
        memcpy(logits, outB, NativeWeights.outputs * MemoryLayout<Float>.size)
        if let pool {
            pool.dispatch(.init(rows: Int32(NativeWeights.outputs), cols: Int32(h),
                                matA: outW, vecA: z, out: logits))
        } else {
            cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(NativeWeights.outputs), Int32(h),
                        1.0, outW, Int32(h), z, 1, 1.0, logits, 1)
        }

        let expMask = SIMD4<UInt32>(repeating: 0x7F80_0000)
        @inline(__always) func nonFiniteMask(_ v: SIMD4<Float>) -> SIMDMask<SIMD4<UInt32.SIMDMaskScalar>> {
            let bits = unsafeBitCast(v, to: SIMD4<UInt32>.self)
            return (bits & expMask) .== expMask
        }

        let v0 = Self.loadSIMD4(logits, 0)
        var nonFinite = nonFiniteMask(v0)
        var bestVal = v0
        var bestIdx = SIMD4<Int32>(0, 1, 2, 3)
        var curIdx = SIMD4<Int32>(4, 5, 6, 7)
        let step = SIMD4<Int32>(repeating: 4)
        var offset = 4
        while offset < 1024 {
            let v = Self.loadSIMD4(logits, offset)
            nonFinite .|= nonFiniteMask(v)
            let greater = v .> bestVal
            bestVal.replace(with: v, where: greater)
            bestIdx.replace(with: curIdx, where: greater)
            curIdx &+= step
            offset += 4
        }

        // First-maximum tie-breaking across the 4 SIMD lanes.
        var token = Int(bestIdx[0])
        var tokenVal = bestVal[0]
        for lane in 1..<4 {
            let val = bestVal[lane]
            let idx = Int(bestIdx[lane])
            if val > tokenVal || (val == tokenVal && idx < token) {
                tokenVal = val
                token = idx
            }
        }
        let blankVal = logits[1024]
        var allFinite = !any(nonFinite) && blankVal.isFinite
        if blankVal > tokenVal { token = 1024 }

        var duration = 0
        var durationVal = logits[1025]
        allFinite = allFinite && durationVal.isFinite
        for bin in 1..<5 {
            let val = logits[1025 + bin]
            allFinite = allFinite && val.isFinite
            if val > durationVal {
                durationVal = val
                duration = bin
            }
        }
        return (token, duration, allFinite)
    }

    /// Runs greedy TDT decoding over `frames` projected encoder frames `[frames, 640]`, reusing scratch buffers, a
    /// single weight-pointer scope, the cached initial blank state, bounded token-projection memoization, and
    /// row-sharded parallel workers when available.
    func decode(frames: Int, projection: UnsafePointer<Float>, bias: BiasGraph?,
                check: () throws -> Void) throws -> [DecodedToken] {
        let pool: DecoderWorkerPool?
        if maxThreads > 1, frames > 0 {
            if let existing = workerPool {
                pool = existing
            } else {
                let created = DecoderWorkerPool(workers: maxThreads - 1)
                workerPool = created
                pool = created
            }
        } else {
            pool = nil
        }

        let hPtr = decodeH.pointer
        let cPtr = decodeC.pointer
        let gPtr = decodeG.pointer
        let zPtr = decodeZ.pointer
        let logitsPtr = decodeLogits.pointer
        let hBytes = h * MemoryLayout<Float>.size
        let twoHBytes = 2 * hBytes

        return try w.withPointers { p in
            try w.bias0.withUnsafeBufferPointer { b0 in
                try w.bias1.withUnsafeBufferPointer { b1 in
                    try gates.withUnsafeMutableBufferPointer { gp in
                        guard let gatesPtr = gp.baseAddress, let bias0Ptr = b0.baseAddress,
                              let bias1Ptr = b1.baseAddress else { return [] }

                        try check()
                        pool?.wake()
                        defer {
                            pool?.park()
                            // Wipe content-dependent recurrent state, gates, logits, and token-projection cache
                            // before returning or throwing so no spoken token information ever persists between calls.
                            memset(hPtr, 0, twoHBytes)
                            memset(cPtr, 0, twoHBytes)
                            memset(gPtr, 0, hBytes)
                            memset(zPtr, 0, hBytes)
                            memset(logitsPtr, 0, NativeWeights.outputs * MemoryLayout<Float>.size)
                            memset(gatesPtr, 0, 4 * h * MemoryLayout<Float>.size)
                            tokenCache.clear()
                        }

                        var awaitingInitialBlank = true
                        let predictStep: (Int) -> Void = { [self] token in
                            if awaitingInitialBlank {
                                awaitingInitialBlank = false
                                if token == SpeechCore.blank {
                                    if let cached = initialBlankState {
                                        memcpy(hPtr, cached.pointer, twoHBytes)
                                        memcpy(cPtr, cached.pointer + 2 * h, twoHBytes)
                                        memcpy(gPtr, cached.pointer + 4 * h, hBytes)
                                    } else {
                                        memset(hPtr, 0, twoHBytes)
                                        memset(cPtr, 0, twoHBytes)
                                        predictCore(SpeechCore.blank, h: hPtr, c: cPtr, g: gPtr, gates: gatesPtr,
                                                    pointers: p, bias0: bias0Ptr, bias1: bias1Ptr, pool: pool)
                                        let saved = FloatBuffer(count: 5 * h)
                                        memcpy(saved.pointer, hPtr, twoHBytes)
                                        memcpy(saved.pointer + 2 * h, cPtr, twoHBytes)
                                        memcpy(saved.pointer + 4 * h, gPtr, hBytes)
                                        initialBlankState = saved
                                    }
                                    return
                                }
                                memset(hPtr, 0, twoHBytes)
                                memset(cPtr, 0, twoHBytes)
                            }
                            predictCore(token, h: hPtr, c: cPtr, g: gPtr, gates: gatesPtr,
                                        pointers: p, bias0: bias0Ptr, bias1: bias1Ptr, pool: pool)
                        }

                        if let bias {
                            return try SpeechCore.decode(length: frames, bias: bias, predict: predictStep, joint: { frame in
                                let decision = jointCore(f: projection + frame * h, g: gPtr, z: zPtr, logits: logitsPtr,
                                                         outW: p.outW, outB: p.outB, pool: pool)
                                guard decision.allFinite else { throw TranscriptionError.invalidModelOutput }
                                return (UnsafePointer(logitsPtr), decision.token, decision.duration)
                            }, check: check)
                        } else {
                            return try SpeechCore.decode(length: frames, predict: predictStep, joint: { frame in
                                let decision = jointCore(f: projection + frame * h, g: gPtr, z: zPtr, logits: logitsPtr,
                                                         outW: p.outW, outB: p.outB, pool: pool)
                                guard decision.allFinite else { throw TranscriptionError.invalidModelOutput }
                                return (decision.token, decision.duration)
                            }, check: check)
                        }
                    }
                }
            }
        }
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
