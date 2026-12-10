import Accelerate
import Foundation

/// The speaker encoder's front end: Kaldi's 80-bin log-mel filterbank at 16 kHz, as
/// `torchaudio.compliance.kaldi.fbank(num_mel_bins=80, window_type="hamming", dither=0)` computes it over samples
/// scaled to 16-bit PCM. Frames of 25 ms every 10 ms with the edges snipped, DC removed per frame, pre-emphasis 0.97,
/// a 512-point power spectrum, triangular mel banks from 20 Hz to the Nyquist frequency,
/// `log(max(energy, FLT_EPSILON))`, then per-utterance mean normalization.
struct KaldiFBank: Sendable {
    static let melBins = 80
    static let frameLength = 400
    static let frameShift = 160
    static let fftSize = 512
    static let inputScale: Float = 32_768

    private let window: [Float]
    /// Row-major `[melBins, fftSize / 2]` weights, and per bin the FFT bins they cover.
    private let melWeights: [Float]
    private let melRanges: [Range<Int>]

    init() {
        let length = Self.frameLength
        window = (0..<length).map { Float(0.54 - 0.46 * cos(2 * Double.pi * Double($0) / Double(length - 1))) }
        let half = Self.fftSize / 2
        func mel(_ hertz: Float) -> Float { 1_127 * log(1 + hertz / 700) }
        let low = mel(20), delta = (mel(8_000) - low) / Float(Self.melBins + 1)
        var weights = [Float](repeating: 0, count: Self.melBins * half)
        var ranges: [Range<Int>] = []
        for bin in 0..<Self.melBins {
            let left = low + Float(bin) * delta, center = left + delta, right = center + delta
            var first = half, last = 0
            for fftBin in 0..<half {
                let value = mel(16_000 / Float(Self.fftSize) * Float(fftBin))
                guard value > left, value < right else { continue }
                weights[bin * half + fftBin] = value <= center ? (value - left) / delta : (right - value) / delta
                first = min(first, fftBin)
                last = fftBin + 1
            }
            ranges.append(first < last ? first..<last : 0..<0)
        }
        melWeights = weights
        melRanges = ranges
    }

    static func frameCount(sampleCount: Int) -> Int {
        sampleCount < frameLength ? 0 : 1 + (sampleCount - frameLength) / frameShift
    }

    /// Row-major `[frames, 80]` features; none when `samples` is shorter than one frame.
    func extract(_ samples: [Float], applyCMN: Bool = true) -> (frames: Int, features: [Float]) {
        let frames = Self.frameCount(sampleCount: samples.count)
        let length = Self.frameLength, half = Self.fftSize / 2, bins = Self.melBins
        guard frames > 0, let setup = vDSP_create_fftsetup(9, FFTRadix(kFFTRadix2)) else { return (0, []) }
        defer { vDSP_destroy_fftsetup(setup) }
        var features = [Float](repeating: 0, count: frames * bins)
        var frame = [Float](repeating: 0, count: Self.fftSize)
        var real = [Float](repeating: 0, count: half), imaginary = real, power = real
        for index in 0..<frames {
            let start = index * Self.frameShift
            for offset in 0..<length { frame[offset] = samples[start + offset] * Self.inputScale }
            let mean = vDSP.mean(frame[0..<length])
            for offset in 0..<length { frame[offset] -= mean }
            // Pre-emphasis, last sample first; the first sample is its own predecessor.
            for offset in stride(from: length - 1, to: 0, by: -1) { frame[offset] -= 0.97 * frame[offset - 1] }
            frame[0] -= 0.97 * frame[0]
            for offset in 0..<length { frame[offset] *= window[offset] }
            real.withUnsafeMutableBufferPointer { realBuffer in
                imaginary.withUnsafeMutableBufferPointer { imaginaryBuffer in
                    var split = DSPSplitComplex(realp: realBuffer.baseAddress!, imagp: imaginaryBuffer.baseAddress!)
                    frame.withUnsafeBytes { raw in
                        vDSP_ctoz(raw.bindMemory(to: DSPComplex.self).baseAddress!, 2, &split, 1, vDSP_Length(half))
                    }
                    vDSP_fft_zrip(setup, &split, 1, 9, FFTDirection(FFT_FORWARD))
                    // zrip packs the Nyquist term into imag[0] and doubles the DFT, so magnitudes are four times
                    // the power.
                    split.imagp[0] = 0
                    power.withUnsafeMutableBufferPointer {
                        vDSP_zvmags(&split, 1, $0.baseAddress!, 1, vDSP_Length(half))
                    }
                }
            }
            for bin in 0..<bins {
                let range = melRanges[bin]
                let energy = range.isEmpty ? 0
                    : 0.25 * vDSP.dot(melWeights[(bin * half + range.lowerBound)..<(bin * half + range.upperBound)],
                                      power[range])
                features[index * bins + bin] = log(max(energy, Float.ulpOfOne))
            }
        }
        if applyCMN {
            for bin in 0..<bins {
                var mean: Float = 0
                for index in 0..<frames { mean += features[index * bins + bin] }
                mean /= Float(frames)
                for index in 0..<frames { features[index * bins + bin] -= mean }
            }
        }
        return (frames, features)
    }
}
