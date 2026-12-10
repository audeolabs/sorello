import Accelerate
import CoreML
import DictationCore
import Foundation
import Synchronization

// The Core ML adapters for the three pinned, precompiled models, whose tensors are all float32. Each model runs one
// prediction at a time: the segmenter and the encoder hold theirs in a `Mutex`, the separator in an actor.

/// One loaded model and the names of its input and output.
struct VoiceModel {
    let model: MLModel
    let input: String
    let output: String

    init(at url: URL, computeUnits: MLComputeUnits, input: String, output: String) throws {
        guard FileManager.default.fileExists(atPath: url.path) else { throw VoiceIsolationError.modelsUnavailable }
        let configuration = MLModelConfiguration()
        configuration.computeUnits = computeUnits
        do {
            model = try MLModel(contentsOf: url, configuration: configuration)
        } catch {
            throw VoiceIsolationError.inferenceFailed("Could not load \(url.deletingPathExtension().lastPathComponent).")
        }
        self.input = input
        self.output = output
    }

    /// Runs the model on `values` shaped `shape` and returns the output's shape and values, both row-major.
    func predict(_ values: [Float], shape: [Int]) throws -> (shape: [Int], values: [Float]) {
        do {
            let array = MLMultiArray(MLShapedArray<Float>(scalars: values, shape: shape))
            let features = try MLDictionaryFeatureProvider(dictionary: [input: MLFeatureValue(multiArray: array)])
            guard let result = try model.prediction(from: features).featureValue(for: output)?.multiArrayValue else {
                throw VoiceIsolationError.inferenceFailed("The model gave no \(output).")
            }
            let shaped = MLShapedArray<Float>(converting: result)
            return (shaped.shape, shaped.scalars)
        } catch let error as VoiceIsolationError {
            throw error
        } catch {
            throw VoiceIsolationError.inferenceFailed("Prediction failed.")
        }
    }
}

/// `pyannote_segmentation.mlmodelc` on the CPU: audio `x` `[1, 1, 160000]` in, powerset log-probabilities `y`
/// `[1, 589, 7]` out. Up to 10 s is one zero-padded window; longer audio is covered by 10 s windows starting every
/// 5 s until one reaches the end (that last one zero-padded too), and stitched by `PowersetDecoder`.
final class CoreMLSegmenter: VoiceSegmenting {
    private let model: Mutex<VoiceModel>

    init(modelURL: URL) throws {
        model = Mutex(try VoiceModel(at: modelURL, computeUnits: .cpuOnly, input: "x", output: "y"))
    }

    func segment(_ samples: [Float]) throws -> SegmentationResult {
        guard !samples.isEmpty else { return .empty }
        var windows: [(startSample: Int, validFrames: Int, logProbs: [Float])] = []
        var start = 0
        while true {
            let end = min(start + PowersetDecoder.windowSamples, samples.count)
            windows.append((start, PowersetDecoder.validFrames(windowStart: start, sampleCount: samples.count),
                            try run(samples[start..<end])))
            if end == samples.count { break }
            start += PowersetDecoder.hopSamples
        }
        if windows.count == 1 {
            return PowersetDecoder.decodeWindow(logProbs: windows[0].logProbs, frameCount: windows[0].validFrames,
                                                sampleCount: samples.count)
        }
        return PowersetDecoder.decodeMultiWindow(windows: windows, totalSamples: samples.count)
    }

    private func run(_ window: ArraySlice<Float>) throws -> [Float] {
        let padded = Array(window) + [Float](repeating: 0, count: PowersetDecoder.windowSamples - window.count)
        let output = try model.withLock { try $0.predict(padded, shape: [1, 1, PowersetDecoder.windowSamples]) }
        guard output.shape == [1, PowersetDecoder.windowFrames, PowersetDecoder.classCount] else {
            throw VoiceIsolationError.inferenceFailed("Unexpected segmentation output shape.")
        }
        return output.values
    }
}

/// `speaker_encoder.mlmodelc` (CAM++) on the Neural Engine, which keeps it off the GPU while the separator runs:
/// Kaldi filterbanks `feats` `[1, T, 80]` in, for T from 20 to 1500, and a 256-wide embedding `embs` out,
/// L2-normalized. Fewer frames than the model takes are repeated; audio past the 1 500th frame (15 s) is left out
/// before the filterbank, so it neither costs time nor shifts the mean normalization.
final class CoreMLSpeakerEmbedder: SpeakerEmbedding {
    static let frames = 20...1_500
    /// The samples the most frames the model takes cover.
    static let maximumSamples = KaldiFBank.frameLength + (frames.upperBound - 1) * KaldiFBank.frameShift
    let embeddingDimension = 256
    private let fbank = KaldiFBank()
    private let model: Mutex<VoiceModel>

    init(modelURL: URL) throws {
        model = Mutex(try VoiceModel(at: modelURL, computeUnits: .all, input: "feats", output: "embs"))
    }

    func embed(_ samples: [Float]) throws -> [Float] {
        var input = samples.count > Self.maximumSamples ? Array(samples.prefix(Self.maximumSamples)) : samples
        if input.count < KaldiFBank.frameLength {
            input += repeatElement(0, count: KaldiFBank.frameLength - input.count)
        }
        let (count, features) = fbank.extract(input)
        guard count > 0 else { throw VoiceIsolationError.inferenceFailed("No audio to embed.") }
        let bins = KaldiFBank.melBins
        let target = min(max(count, Self.frames.lowerBound), Self.frames.upperBound)
        var fitted: [Float] = []
        fitted.reserveCapacity(target * bins)
        for row in 0..<target { fitted += features[(row % count) * bins..<(row % count + 1) * bins] }
        let output = try model.withLock { try $0.predict(fitted, shape: [1, target, bins]) }
        let embedding = VoiceMath.l2Normalize(Array(output.values.prefix(embeddingDimension)))
        guard output.values.count == embeddingDimension, embedding.contains(where: { $0 != 0 }) else {
            throw VoiceIsolationError.inferenceFailed("The speaker embedding is empty.")
        }
        return embedding
    }
}

/// `MossFormer2_SS_16K.mlmodelc` on the CPU and GPU: `audio` `[1, 32776]` in, `voices` `[1, 2, 32776]` out. Loaded
/// when first needed, and unloaded after going unused for 30 minutes on a Mac with 24 GiB or more (a reload costs a
/// second of shader compilation), 5 minutes on smaller ones.
actor CoreMLOverlapSeparator: OverlapSeparating {
    static let chunkSamples = 32_776
    static var defaultIdleEviction: Duration {
        ProcessInfo.processInfo.physicalMemory >= 24 << 30 ? .seconds(30 * 60) : .seconds(5 * 60)
    }

    private let modelURL: URL
    private let idleEviction: Duration
    private var model: VoiceModel?
    /// Set when loading failed, so later chunks fail fast until `evictNow`.
    private var loadFailure: (any Error)?
    private var lastUsed: ContinuousClock.Instant?
    private var evictionTask: Task<Void, Never>?

    init(modelURL: URL, idleEviction: Duration = defaultIdleEviction) {
        self.modelURL = modelURL
        self.idleEviction = idleEviction
    }

    deinit { evictionTask?.cancel() }

    /// Loads the model and separates one silent chunk, so shader compilation happens before the first overlap.
    func warmUp() {
        guard model == nil, loadFailure == nil else { return }
        _ = try? predict([Float](repeating: 0, count: Self.chunkSamples))
    }

    /// The two voices of `chunk32776`, each as long as the chunk and scaled so that together they have the input's
    /// level: MossFormer2's own output gain is arbitrary. Throws when the task is cancelled before the model would
    /// load or run, and when a voice comes back with a sample that is not finite.
    func separateChunk(_ chunk32776: [Float]) async throws -> (stem0: [Float], stem1: [Float]) {
        try Task.checkCancellation()
        let count = min(chunk32776.count, Self.chunkSamples)
        let input = Array(chunk32776.prefix(count)) + [Float](repeating: 0, count: Self.chunkSamples - count)
        let output = try predict(input)
        guard output.shape.count >= 2, output.shape[output.shape.count - 2] >= 2, let length = output.shape.last,
              length >= count else {
            throw VoiceIsolationError.inferenceFailed("Unexpected separator output shape.")
        }
        let first = Array(output.values[0..<count]), second = Array(output.values[length..<(length + count)])
        guard first.allSatisfy(\.isFinite), second.allSatisfy(\.isFinite) else {
            throw VoiceIsolationError.inferenceFailed("The separator gave a non-finite sample.")
        }
        let sumRMS = VoiceMath.activeRMS(vDSP.add(first, second))
        let scale = sumRMS > 1e-6 ? VoiceMath.activeRMS(input) / sumRMS : 1
        return (vDSP.multiply(scale, first), vDSP.multiply(scale, second))
    }

    func evictIfIdle() async {
        guard let lastUsed, ContinuousClock.now - lastUsed >= idleEviction else { return }
        evictNow()
    }

    func evictNow() {
        model = nil
        loadFailure = nil
        lastUsed = nil
        evictionTask?.cancel()
        evictionTask = nil
    }

    private func predict(_ input: [Float]) throws -> (shape: [Int], values: [Float]) {
        if let loadFailure { throw loadFailure }
        let loaded: VoiceModel
        if let model {
            loaded = model
        } else {
            do {
                loaded = try VoiceModel(at: modelURL, computeUnits: .cpuAndGPU, input: "audio", output: "voices")
            } catch {
                loadFailure = error
                throw error
            }
            model = loaded
        }
        defer { scheduleEviction() }
        return try loaded.predict(input, shape: [1, Self.chunkSamples])
    }

    private func scheduleEviction() {
        lastUsed = .now
        evictionTask?.cancel()
        let delay = idleEviction
        evictionTask = Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled else { return }
            await self?.evictIfIdle()
        }
    }
}

/// The AS-Norm impostor cohort beside the models: `asnorm_cohort.json` (`count`, `dimension`) and
/// `asnorm_cohort.f32bin` (little-endian float32), L2-normalized. Empty when neither file is there; throws when the
/// pair is incomplete or their sizes disagree.
func loadASNormCohort(from directory: URL) throws -> [[Float]] {
    struct Header: Decodable {
        let count: Int
        let dimension: Int
    }
    let headerURL = directory.appendingPathComponent("asnorm_cohort.json")
    let binaryURL = directory.appendingPathComponent("asnorm_cohort.f32bin")
    let manager = FileManager.default
    guard manager.fileExists(atPath: headerURL.path) || manager.fileExists(atPath: binaryURL.path) else { return [] }
    let incomplete = VoiceIsolationError.inferenceFailed("The AS-Norm cohort beside the voice models is incomplete.")
    guard let header = try? JSONDecoder().decode(Header.self, from: Data(contentsOf: headerURL)),
          header.count > 0, header.dimension > 0 else { throw incomplete }
    let (floats, floatsOverflow) = header.count.multipliedReportingOverflow(by: header.dimension)
    let (bytes, bytesOverflow) = floats.multipliedReportingOverflow(by: MemoryLayout<Float>.size)
    guard !floatsOverflow, !bytesOverflow, let data = try? Data(contentsOf: binaryURL), data.count == bytes else {
        throw incomplete
    }
    var flat = [Float](repeating: 0, count: floats)
    _ = flat.withUnsafeMutableBytes { data.copyBytes(to: $0) }
    return (0..<header.count).map {
        VoiceMath.l2Normalize(Array(flat[($0 * header.dimension)..<(($0 + 1) * header.dimension)]))
    }
}
