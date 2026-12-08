import CoreML
import Foundation

/// The swipe encoder: a trajectory and the letter keys in, per-frame log-probabilities out
/// (ARCHITECTURE.md, "Swipe typing", Decoding pipeline step 3). Core ML in the keyboard, a fake in
/// tests.
protocol SwipeEncoding: AnyObject {
    /// `trajectory`: `SwipeResampler.points` × 2 values (x, y per point); `keys`: 26 × 2 (a–z centers),
    /// both in the frame. Returns frames × `SwipeDecoder.columns` log-probabilities, row-major.
    func logProbs(trajectory: [Float], keys: [Float]) throws -> [Double]
}

enum SwipeEngineError: Error, Equatable {
    case unsupportedFormat
    case invalidSettings
    case invalidModel
    case invalidOutput
}

/// `bundle.json` of a swipe bundle: `{"format": 1, "decode": {beam, top_k, length_power, freq_weight,
/// length_bonus}, "files": {path: sha256}}`. The build checks the hashes; the keyboard reads the
/// decoder settings.
struct SwipeBundleManifest: Decodable {
    static let format = 1
    /// Accepted decode settings; anything else rejects the bundle.
    static let beamRange = 1 ... 1024
    static let topKRange = 1 ... 64

    struct Decode: Decodable {
        var beam: Int
        var topK: Int
        var lengthPower: Double
        var freqWeight: Double
        var lengthBonus: Double

        enum CodingKeys: String, CodingKey {
            case beam
            case topK = "top_k"
            case lengthPower = "length_power"
            case freqWeight = "freq_weight"
            case lengthBonus = "length_bonus"
        }
    }

    var format: Int
    var decode: Decode

    /// The decoder settings of a `bundle.json`, or an error if it is not a valid format-1 manifest.
    static func decodeConfig(from data: Data) throws -> SwipeDecodeConfig {
        let manifest = try JSONDecoder().decode(SwipeBundleManifest.self, from: data)
        guard manifest.format == format else { throw SwipeEngineError.unsupportedFormat }
        let d = manifest.decode
        guard beamRange.contains(d.beam), topKRange.contains(d.topK), d.lengthPower.isFinite, d.freqWeight.isFinite,
              d.lengthBonus.isFinite else {
            throw SwipeEngineError.invalidSettings
        }
        return SwipeDecodeConfig(beam: d.beam, topK: d.topK, lengthPower: d.lengthPower, freqWeight: d.freqWeight,
                                 lengthBonus: d.lengthBonus)
    }
}

/// The swipe bundle's `bundle.json`, read once and each section decoded on its own, so an invalid section
/// turns off only its own feature (ARCHITECTURE.md, "Swipe typing", Bundle, "Soft key edges" and
/// "Word autocorrect"). Holds the manifests only, never model data.
struct SwipeBundle: Sendable {
    let directory: URL
    /// How its model files are checked as they load: `.trustedBundle` only for the keyboard extension's own
    /// code-signed bundle (`decoded(at:)` of `SwipeEngine.bundledDirectory`), whose hashes the build checked;
    /// `.full` for every other directory.
    let validation: LFBinaryFile.Validation
    /// The swipe decoder's settings; nil when they are invalid (swipe typing stays off).
    let swipe: SwipeDecodeConfig?
    /// The `tap` section; nil without a valid one (no soft key edges).
    let tap: SoftKeyEdgesManifest?
    /// The `autocorrect` section; nil without a valid one (no corrector).
    let autocorrect: AutocorrectManifest?

    /// The bundle in `directory`, its files fully validated, or nil when its `bundle.json` cannot be read. Reads a
    /// file: off the main thread.
    init?(directory: URL) {
        self.init(directory: directory, validation: .full)
    }

    private init?(directory: URL, validation: LFBinaryFile.Validation) {
        guard let data = try? Data(contentsOf: directory.appendingPathComponent("bundle.json")) else { return nil }
        self.directory = directory
        self.validation = validation
        swipe = try? SwipeBundleManifest.decodeConfig(from: data)
        tap = (try? SoftKeyEdgesManifest.decode(from: data)) ?? nil
        autocorrect = (try? AutocorrectManifest.decode(from: data)) ?? nil
    }

    /// The keyboard extension's own bundle (`SwipeEngine.bundledDirectory`), decoded once per process on first
    /// use; its files never change while the process runs, and the build checked each one's hash before signing.
    private static let bundled = SwipeEngine.bundledDirectory.flatMap { SwipeBundle(directory: $0, validation: .trustedBundle) }

    /// The bundle in `directory`: the extension's own, decoded once and trusted, or any other read afresh and fully
    /// validated. Off the main thread.
    static func decoded(at directory: URL) -> SwipeBundle? {
        if let bundled, bundled.directory == directory { return bundled }
        return SwipeBundle(directory: directory)
    }
}

/// Decodes a swipe into candidate words: the frame from the letter keys, the samples normalized and
/// resampled, the encoder, then the lexicon-constrained beam search. Loaded once off the main thread, handed to
/// the main thread once and used there only (its encoder refills the same input arrays on each swipe), so it is
/// shared unchecked. Samples,
/// candidates and decoder state stay in memory: nothing here logs, stores or sends them.
final class SwipeEngine: @unchecked Sendable {
    /// The bundle's directory inside the keyboard extension.
    static let directoryName = "Swipe"

    let config: SwipeDecodeConfig
    private let encoder: SwipeEncoding
    private let lexicon: SwipeLexicon

    init(encoder: SwipeEncoding, lexicon: SwipeLexicon, config: SwipeDecodeConfig) {
        self.encoder = encoder
        self.lexicon = lexicon
        self.config = config
    }

    /// Loads `lexicon.bin` (memory-mapped, checked as the bundle's `validation` says) and `SwipeEncoder.mlmodelc`
    /// (CPU only, its inputs and output checked as `CoreMLSwipeEncoder` says) from the bundle, with the decoder
    /// settings of its `bundle.json`. Slow: call off the main thread.
    static func load(from bundle: SwipeBundle) throws -> SwipeEngine {
        guard let config = bundle.swipe else { throw SwipeEngineError.invalidSettings }
        let directory = bundle.directory
        let lexicon = try SwipeLexicon(data: Data(contentsOf: directory.appendingPathComponent("lexicon.bin"),
                                                  options: .alwaysMapped), validation: bundle.validation)
        let encoder = try CoreMLSwipeEncoder(url: directory.appendingPathComponent("SwipeEncoder.mlmodelc"))
        return SwipeEngine(encoder: encoder, lexicon: lexicon, config: config)
    }

    /// The bundle in this process's main bundle (the keyboard extension), or nil if it has none.
    static var bundledDirectory: URL? {
        Bundle.main.url(forResource: directoryName, withExtension: nil)
    }

    /// The candidates for a swipe over `keys` (the letters layer, in the samples' coordinates), best
    /// first; empty when the keys are not a letters layout, the swipe has no samples, or the encoder
    /// fails.
    func candidates(for samples: [SwipeSample], keys: [PlacedKey]) -> [SwipeCandidate] {
        guard !samples.isEmpty, let frame = SwipeFrame(keys: keys) else { return [] }
        let points = samples.map { frame.normalize(x: $0.x, y: $0.y) }
        let trajectory = SwipeResampler.resample(t: samples.map { $0.t * 1000 }, x: points.map(\.x), y: points.map(\.y))
        guard trajectory.count == SwipeResampler.points * 2, trajectory.allSatisfy(\.isFinite),
              let logProbs = try? encoder.logProbs(trajectory: trajectory.map { Float($0) },
                                                   keys: frame.letterCenters.map { Float($0) }),
              !logProbs.isEmpty, logProbs.count % SwipeDecoder.columns == 0 else { return [] }
        return SwipeDecoder.decode(logProbs: logProbs, frames: logProbs.count / SwipeDecoder.columns, lexicon: lexicon,
                                   config: config)
    }
}

/// `SwipeEncoder.mlmodelc`: inputs `traj` Float32 [1, 64, 2] and `keys` Float32 [1, 26, 2], output
/// `log_probs` Float32 [1, 32, 27]; CPU only. The initializer checks the inputs' shapes and the output's shape
/// from the model's description; only a model that does not fix the output's shape there (none, a range, or
/// several) is run once, on zeros, to check it. The input arrays and their feature provider are made once and refilled on each call (the keys
/// only when they change), so one encoder serves one caller at a time (the main thread).
final class CoreMLSwipeEncoder: SwipeEncoding {
    static let frames = 32
    private static let outputShape = [1, frames, SwipeDecoder.columns]
    private let model: MLModel
    private let trajectory: MLMultiArray
    private let keys: MLMultiArray
    private let input: MLDictionaryFeatureProvider
    /// The values `keys` holds; nil until the first call writes them.
    private var currentKeys: [Float]?

    init(url: URL) throws {
        let configuration = MLModelConfiguration()
        configuration.computeUnits = .cpuOnly
        model = try MLModel(contentsOf: url, configuration: configuration)
        let inputs = model.modelDescription.inputDescriptionsByName
        let outputs = model.modelDescription.outputDescriptionsByName
        guard Self.isArray(inputs["traj"], shape: [1, SwipeResampler.points, 2]),
              Self.isArray(inputs["keys"], shape: [1, 26, 2]),
              let output = outputs["log_probs"], output.type == .multiArray else { throw SwipeEngineError.invalidModel }
        let declared = Self.fixedShape(output.multiArrayConstraint)
        guard declared == nil || declared == Self.outputShape else { throw SwipeEngineError.invalidModel }
        trajectory = try Self.array(shape: [1, SwipeResampler.points, 2])
        keys = try Self.array(shape: [1, 26, 2])
        input = try MLDictionaryFeatureProvider(dictionary: [
            "traj": MLFeatureValue(multiArray: trajectory),
            "keys": MLFeatureValue(multiArray: keys),
        ])
        if declared == nil {
            let probe = try logProbs(trajectory: [Float](repeating: 0, count: SwipeResampler.points * 2),
                                     keys: [Float](repeating: 0, count: 52))
            guard probe.count == Self.frames * SwipeDecoder.columns else { throw SwipeEngineError.invalidOutput }
        }
    }

    /// The shape a model's description fixes for an output, or nil when it fixes none. Core ML describes a fixed
    /// shape as one enumerated shape.
    private static func fixedShape(_ constraint: MLMultiArrayConstraint?) -> [Int]? {
        guard let constraint, !constraint.shape.isEmpty else { return nil }
        let shape = constraint.shape.map(\.intValue)
        switch constraint.shapeConstraint.type {
        case .unspecified:
            return shape
        case .enumerated:
            let shapes = constraint.shapeConstraint.enumeratedShapes
            return shapes.count == 1 && shapes[0].map(\.intValue) == shape ? shape : nil
        default:
            return nil
        }
    }

    private static func isArray(_ description: MLFeatureDescription?, shape: [Int]) -> Bool {
        guard let constraint = description?.multiArrayConstraint else { return false }
        return constraint.shape.map(\.intValue) == shape
    }

    func logProbs(trajectory: [Float], keys: [Float]) throws -> [Double] {
        guard trajectory.count == SwipeResampler.points * 2, keys.count == 52 else { throw SwipeEngineError.invalidOutput }
        try Self.fill(self.trajectory, with: trajectory)
        if keys != currentKeys {
            // Forgotten first, so a failed write is never taken for the keys' values.
            currentKeys = nil
            try Self.fill(self.keys, with: keys)
            currentKeys = keys
        }
        let output = try model.prediction(from: input)
        guard let logProbs = output.featureValue(for: "log_probs")?.multiArrayValue,
              logProbs.shape.map(\.intValue) == Self.outputShape else {
            throw SwipeEngineError.invalidOutput
        }
        let count = Self.frames * SwipeDecoder.columns
        // The first dimension has one entry, so its stride does not matter.
        if logProbs.dataType == .float32, logProbs.strides.dropFirst().map(\.intValue) == [SwipeDecoder.columns, 1],
           let values = logProbs.withUnsafeBufferPointer(ofType: Float.self, { buffer in
               buffer.count >= count ? (0 ..< count).map { Double(buffer[$0]) } : nil
           }) {
            return values
        }
        // Contiguous Float32 whatever the output's strides or type.
        return MLShapedArray<Float>(converting: logProbs).scalars.map(Double.init)
    }

    /// A Float32 array of `shape`, zeros.
    private static func array(shape: [Int]) throws -> MLMultiArray {
        let array = try MLMultiArray(shape: shape.map { NSNumber(value: $0) }, dataType: .float32)
        try fill(array, with: [Float](repeating: 0, count: shape.reduce(1, *)))
        return array
    }

    private static func fill(_ array: MLMultiArray, with values: [Float]) throws {
        try array.withUnsafeMutableBufferPointer(ofType: Float.self) { buffer, strides in
            // An array made by `array(shape:)` is contiguous in row-major order.
            guard strides.last == 1, buffer.count == values.count else { throw SwipeEngineError.invalidModel }
            _ = buffer.update(from: values)
        }
    }
}
