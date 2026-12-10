import Foundation
import Testing
@testable import VoiceIsolation

/// The speaker encoder's filterbank: frame layout, agreement with `torchaudio.compliance.kaldi.fbank(num_mel_bins=80,
/// window_type="hamming", dither=0.0)` over int16-scaled samples, mean normalization and frequency placement.
@Suite struct KaldiFBankTests {
    /// The invented signal the reference values were computed from: three steady sines, 0.5 s at 16 kHz.
    static func referenceSignal(count: Int = 8_000) -> [Float] {
        (0..<count).map { index in
            let t = Double(index) / 16_000
            return Float(0.3 * sin(2 * .pi * 440 * t) + 0.2 * sin(2 * .pi * 1_234 * t)
                + 0.05 * sin(2 * .pi * 5_000 * t))
        }
    }

    static func sine(_ frequency: Double, seconds: Double, amplitude: Double = 0.5) -> [Float] {
        (0..<Int(seconds * 16_000)).map { Float(amplitude * sin(2 * .pi * frequency * Double($0) / 16_000)) }
    }

    static func value(_ features: [Float], frame: Int, bin: Int) -> Float { features[frame * KaldiFBank.melBins + bin] }

    @Test(arguments: [(0, 0), (399, 0), (400, 1), (559, 1), (560, 2), (8_000, 48), (16_000, 98), (32_800, 203)])
    func framesAreTwentyFiveMillisecondsEveryTenWithEdgesSnipped(sampleCount: Int, expected: Int) {
        let result = KaldiFBank().extract([Float](repeating: 0.01, count: sampleCount))
        #expect(result.frames == expected)
        #expect(result.features.count == expected * 80)
    }

    @Test func matchesTorchaudio() {
        let result = KaldiFBank().extract(Self.referenceSignal(), applyCMN: false)
        #expect(result.frames == 48)
        let reference: [(Int, Int, Float)] = [
            (0, 0, 13.0048), (0, 5, 12.8756), (3, 12, 20.14), (10, 40, 14.4165), (20, 79, 13.7446), (47, 30, 23.6838),
        ]
        for (frame, bin, expected) in reference {
            let got = Self.value(result.features, frame: frame, bin: bin)
            #expect(abs(got - expected) < 0.05, "frame \(frame) bin \(bin): \(got) vs \(expected)")
        }
    }

    @Test func meanNormalizationSubtractsEachBinsMean() {
        let samples = Self.referenceSignal(count: 12_000)
        let raw = KaldiFBank().extract(samples, applyCMN: false)
        let normalized = KaldiFBank().extract(samples)
        #expect(raw.frames == normalized.frames)
        for bin in [0, 17, 79] {
            let mean = (0..<raw.frames).reduce(Float(0)) { $0 + Self.value(raw.features, frame: $1, bin: bin) }
                / Float(raw.frames)
            for frame in 0..<raw.frames {
                let expected = Self.value(raw.features, frame: frame, bin: bin) - mean
                #expect(abs(Self.value(normalized.features, frame: frame, bin: bin) - expected) < 1e-3)
            }
        }
    }

    @Test func lowAndHighTonesPeakInOrderedBinsNearTheirFrequencies() {
        func peakBin(_ samples: [Float]) -> Int {
            let result = KaldiFBank().extract(samples, applyCMN: false)
            let sums = (0..<80).map { bin in
                (0..<result.frames).reduce(Float(0)) { $0 + Self.value(result.features, frame: $1, bin: bin) }
            }
            return sums.indices.max { sums[$0] < sums[$1] }!
        }
        // Bin centres on Kaldi's mel scale between 20 Hz and the 8 kHz Nyquist frequency.
        func centre(_ bin: Int) -> Double {
            func mel(_ hertz: Double) -> Double { 1_127 * log(1 + hertz / 700) }
            let low = mel(20), high = mel(8_000)
            return 700 * (exp((low + Double(bin + 1) * (high - low) / 81) / 1_127) - 1)
        }
        let low = peakBin(Self.sine(440, seconds: 1)), high = peakBin(Self.sine(3_000, seconds: 1))
        #expect(low < high)
        #expect(abs(centre(low) - 440) < 60)
        #expect(abs(centre(high) - 3_000) < 200)
    }

    @Test func silenceFloorsAtFloatEpsilonAndLoudInputStaysFinite() {
        let silence = KaldiFBank().extract([Float](repeating: 0, count: 800), applyCMN: false)
        #expect(silence.features.allSatisfy { abs($0 - log(Float.ulpOfOne)) < 1e-3 })
        let loud = KaldiFBank().extract([Float](repeating: 1, count: 4_000)
                                        + Self.sine(100, seconds: 0.5, amplitude: 1))
        #expect(loud.frames > 0)
        #expect(loud.features.allSatisfy { $0.isFinite })
    }
}
