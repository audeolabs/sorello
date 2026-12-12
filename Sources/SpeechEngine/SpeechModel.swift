import CoreML
import DictationCore
import DictionaryKit
import Foundation

/// One chunk's encoder output after the joint's encoder-side projection: what decoding needs, and what a correction
/// check decodes again. Owned memory, not a view on Core ML's.
final class Projection {
    let buffer: FloatBuffer
    let frames: Int
    /// The memory it holds, counted against the retention limit.
    let bytes: Int

    init(buffer: FloatBuffer, frames: Int, bytes: Int) {
        self.buffer = buffer
        self.frames = frames
        self.bytes = bytes
    }
}

/// What the engine needs from a loaded model. The Core ML runtime implements it; tests use a fake, so the engine's
/// streams, preparation and retention are tested without the model. Used only on the engine's executor.
protocol SpeechModel: AnyObject {
    /// The model's vocabulary, for dictionary phrases.
    var encoder: BPEEncoder { get }
    /// The encoder and joint projection of one chunk of at most 15 s; nil for digital silence.
    func project(_ samples: [Float], check: () throws -> Void) throws -> Projection?
    /// The words of one projected chunk, timed from `offset`, the chunk's first sample, biased by `bias` if there is
    /// one.
    func decode(_ projection: Projection, offset: Int, bias: BiasGraph?, check: () throws -> Void) throws -> [HeardWord]
    /// One candidate and the fixed dictionary without it. The returned decoder lives only for this check.
    func strengths(for chunks: [RetainedChunk], base: BiasGraphCache.Prepared, surfaces: [[Int]]) throws -> StrengthDecode
}

typealias StrengthDecode = (_ strength: Float, _ check: () throws -> Void) throws -> String

extension SpeechModel {
    /// Models exposing only single-graph decode can evaluate the same strengths independently.
    func strengths(for chunks: [RetainedChunk], base: BiasGraphCache.Prepared, surfaces: [[Int]]) throws -> StrengthDecode {
        { strength, check in
            try check()
            guard let graph = BiasGraph.build(phrases: base.phrases + surfaces.map { ($0, strength) }) else {
                throw TranscriptionError.invalidModelOutput
            }
            var transcript = TranscriptAssembler()
            for chunk in chunks {
                try check()
                let words = try chunk.projection.map {
                    try self.decode($0, offset: chunk.range.lowerBound, bias: graph, check: check)
                } ?? []
                transcript.append(words, covering: chunk.range)
            }
            return transcript.text
        }
    }
}

/// How a model bundle's files are checked each time it loads (ARCHITECTURE.md, sections 5 and 13). Either way the
/// manifest is read and checked, every file it lists must be there at a path inside the bundle, and the native files'
/// tensors are checked against their shapes and the blob's bounds.
enum ModelVerification: Equatable, Sendable {
    /// Every file is hashed and must have the SHA-256 the manifest gives. Every bundle on the Mac, which can be
    /// written to; on an iPhone, any directory outside the app's own bundle.
    case everyFile
    /// The model the iPhone app carries in its own bundle. On an iPhone that bundle is code-signed and read-only, and
    /// the build checked each of the model's files against the pin and the manifest before signing it, so the files
    /// are not hashed again. Each listed path must name a regular file, not a link, and each native file must be no
    /// larger than 64 MB.
    case signedAppBundle

    /// `.signedAppBundle` for an existing directory inside `appBundle`, symbolic links resolved; `.everyFile` for any
    /// other, for a path that cannot be resolved, and whenever there is no app bundle.
    static func forDirectory(_ directory: URL, appBundle: URL?) -> ModelVerification {
        guard let appBundle, let inside = resolved(directory), let app = resolved(appBundle) else { return .everyFile }
        return inside.count > app.count && inside.starts(with: app) ? .signedAppBundle : .everyFile
    }

    /// The policy for the model the app carries in `directory`, from a process whose main bundle is `mainBundle`:
    /// the app, or an extension inside it.
    static func forCarriedModel(_ directory: URL, mainBundle: URL) -> ModelVerification {
        forDirectory(directory, appBundle: containingApp(of: mainBundle))
    }

    /// The path's components with every symbolic link resolved, or nil when it does not exist.
    private static func resolved(_ url: URL) -> [String]? {
        guard let path = realpath(url.path, nil) else { return nil }
        defer { free(path) }
        return URL(fileURLWithPath: String(cString: path)).pathComponents
    }

    /// The app that holds `bundle`: `bundle` itself, or for an app extension (`X.app/PlugIns/Y.appex`) the app
    /// around it.
    static func containingApp(of bundle: URL) -> URL {
        let extensionBundle = bundle.standardizedFileURL
        let parent = extensionBundle.deletingLastPathComponent(), app = parent.deletingLastPathComponent()
        guard extensionBundle.pathExtension == "appex", parent.lastPathComponent == "PlugIns",
              app.pathExtension == "app" else { return bundle }
        return app
    }
}

/// The speech model: a Core ML encoder holding the 15 s function, run where `compute` says, with the native front end
/// and decoder. The bundle's files are checked as `verification` says before anything is loaded. The manifest's
/// `compute_units` says how the bundle was exported; it is not read.
final class CoreMLSpeechModel: SpeechModel {
    /// The files every bundle must list, beside the encoder.
    static let requiredFiles = ["frontend.json", "frontend.f32bin", "decoder_joint.json", "decoder_joint.f32bin",
                                "vocabulary.json"]
    /// The decoder/joint blob is memory-mapped read-only only under `.signedAppBundle` (read-only, code-signed iOS app
    /// bundle) so its pages stay clean and evictable; under `.everyFile`, owned bytes are read so the load-time hash
    /// pins the weights and a later in-place write or truncation cannot alter or fault inference.
    private static let mappedBundleFile = "decoder_joint.f32bin"
    /// Cap for holding native files in memory, so neither hashing them in one pass nor a trusted load ever buffers an
    /// oversized corrupt file.
    private static let maxPreloadedFileBytes: off_t = 64 << 20
    private static let encoderFrameSize = SpeechCore.encoderSeconds * 100 + 1

    let directory: URL
    let compute: SpeechCompute
    let encoder: BPEEncoder
    private let frontend: VDSPFrontEnd
    private let math: NativeMath
    private let vocabulary: [String]
    private let models = ModelCache<MLModel>()
    /// Reused `[1, 128, 1501]` encoder inputs (one isolation domain only).
    private let melInput: MLMultiArray
    private let melRowStride: Int
    private let lengthInput: MLMultiArray
    private let encoderInput: MLDictionaryFeatureProvider

    /// Checks the bundle at `directory` as `verification` says and reads its native parts. The encoder is loaded by
    /// `prepare`, on `compute`.
    init(directory: URL, compute: SpeechCompute, verification: ModelVerification = .everyFile) throws(EngineFailure) {
        self.directory = directory
        self.compute = compute
        guard let data = try? Data(contentsOf: directory.appendingPathComponent("bundle.json")) else {
            throw .modelMissing
        }
        guard let manifest = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let files = manifest["files"] as? [String: String],
              Self.requiredFiles.allSatisfy({ files[$0] != nil }),
              files.keys.contains(where: { $0.hasPrefix("Encoder.mlmodelc/") }),
              (manifest["sample_rate"] as? Int).map({ $0 == SpeechCore.sampleRate }) ?? true,
              (manifest["buckets_seconds"] as? [Int]).map({ $0.contains(SpeechCore.encoderSeconds) }) ?? true else {
            throw .modelCorrupt
        }
        let preloadNames = Set(Self.requiredFiles)
        var preloaded: [String: (data: Data, sha256: String)] = [:]
        // Check every file before loading anything (ARCHITECTURE.md, section 5). Native files are read once, and
        // hashed in the same pass when they are hashed at all, so their blobs are never read or hashed twice.
        for (name, digest) in files {
            guard !name.hasPrefix("/"), !name.split(separator: "/").contains("..") else { throw .modelCorrupt }
            let url = directory.appendingPathComponent(name)
            guard FileManager.default.fileExists(atPath: url.path) else { throw .modelMissing }
            switch verification {
            case .everyFile:
                if preloadNames.contains(name),
                   let fileData = Self.preload(url, following: true, mapped: false) {
                    guard SpeechCore.sha256(fileData) == digest else { throw .modelCorrupt }
                    preloaded[name] = (fileData, digest)
                    continue
                }
                guard (try? SpeechCore.sha256(fileURL: url)) == digest else { throw .modelCorrupt }
            case .signedAppBundle:
                var info = stat()
                guard lstat(url.path, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG else { throw .modelCorrupt }
                guard preloadNames.contains(name) else { continue }
                guard let fileData = Self.preload(url, following: false, mapped: name == Self.mappedBundleFile) else {
                    throw .modelCorrupt
                }
                preloaded[name] = (fileData, digest)
            }
        }
        do {
            if let feJSON = preloaded.removeValue(forKey: "frontend.json")?.data,
               let feBlob = preloaded.removeValue(forKey: "frontend.f32bin") {
                let blob = try NativeBlob(json: feJSON, preloadedBlob: feBlob.data, preloadedFile: "frontend.f32bin",
                                          manifestSHA256: feBlob.sha256, directory: directory)
                frontend = try VDSPFrontEnd(blob: blob)
            } else {
                frontend = try VDSPFrontEnd(constantsDirectory: directory)
            }
            if let djJSON = preloaded.removeValue(forKey: "decoder_joint.json")?.data,
               let djBlob = preloaded.removeValue(forKey: "decoder_joint.f32bin") {
                let blob = try NativeBlob(json: djJSON, preloadedBlob: djBlob.data,
                                          preloadedFile: "decoder_joint.f32bin", manifestSHA256: djBlob.sha256,
                                          directory: directory)
                math = NativeMath(try NativeWeights(blob: blob))
            } else {
                math = NativeMath(try NativeWeights(directory: directory))
            }
            let vocabularyData: Data
            if let preloadedVocab = preloaded.removeValue(forKey: "vocabulary.json")?.data {
                vocabularyData = preloadedVocab
            } else if let diskVocab = try? Data(contentsOf: directory.appendingPathComponent("vocabulary.json")) {
                vocabularyData = diskVocab
            } else {
                throw TranscriptionError.invalidModelFile
            }
            vocabulary = try BPEEncoder.vocabularyPieces(from: vocabularyData)
            let mel = try MLMultiArray(shape: [1, 128, NSNumber(value: Self.encoderFrameSize)], dataType: .float32)
            let rowStride = mel.strides[1].intValue
            guard rowStride >= Self.encoderFrameSize, mel.strides[2].intValue == 1 else {
                throw TranscriptionError.invalidModelFile
            }
            let length = try MLMultiArray(shape: [1], dataType: .int32)
            melInput = mel
            melRowStride = rowStride
            lengthInput = length
            encoderInput = try MLDictionaryFeatureProvider(dictionary: ["mel": mel, "mel_length": length])
        } catch {
            throw .modelCorrupt
        }
        encoder = BPEEncoder(pieces: vocabulary)
    }

    /// The contents of the regular file at `url`, when it is no larger than `maxPreloadedFileBytes`; nil otherwise.
    /// When `mapped` is true, maps the file read-only so its pages stay clean and evictable. Without `following`, a
    /// symbolic link is not followed and gives nil.
    private static func preload(_ url: URL, following: Bool, mapped: Bool) -> Data? {
        var info = stat()
        guard (following ? stat(url.path, &info) : lstat(url.path, &info)) == 0, (info.st_mode & S_IFMT) == S_IFREG,
              info.st_size <= maxPreloadedFileBytes else { return nil }
        return try? Data(contentsOf: url, options: mapped ? .alwaysMapped : [])
    }

    /// Loads the 15 s encoder function where `compute` says and warms it with invented zero features. No audio or
    /// user content is read.
    func prepare() throws(EngineFailure) {
        do {
            try models.prepare(load: loadEncoder, warm: warm)
        } catch {
            throw .loadFailed
        }
    }

    private func loadEncoder(seconds: Int) throws -> MLModel {
        try autoreleasepool {
            let configuration = MLModelConfiguration()
            configuration.computeUnits = compute.computeUnits
            configuration.functionName = "b\(seconds)"
            return try MLModel(contentsOf: directory.appendingPathComponent("Encoder.mlmodelc"),
                               configuration: configuration)
        }
    }

    /// Warms the encoder reusing `melInput`/`lengthInput`/`encoderInput` inside an `autoreleasepool`, avoiding a
    /// duplicate `[1, 128, 1501]` `MLMultiArray` allocation and draining Core ML temporaries immediately. Relies on
    /// `init` having verified `melRowStride >= Self.encoderFrameSize` and `mel.strides[2] == 1`.
    private func warm(seconds: Int, model: MLModel) throws {
        let size = seconds * 100 + 1
        precondition(size == Self.encoderFrameSize, "Encoder frame size must match the 15 s function")
        try autoreleasepool {
            let rowBytes = Self.encoderFrameSize * MemoryLayout<Float>.size
            let rowStrideBytes = melRowStride * MemoryLayout<Float>.size
            for row in 0..<128 {
                memset(melInput.dataPointer.advanced(by: row * rowStrideBytes), 0, rowBytes)
            }
            lengthInput.dataPointer.storeBytes(of: Int32(size), as: Int32.self)
            _ = try model.prediction(from: encoderInput)
        }
    }

    func project(_ input: [Float], check: () throws -> Void) throws -> Projection? {
        try check()
        guard input.allSatisfy(\.isFinite) else { throw TranscriptionError.invalidAudio }
        if input.allSatisfy({ $0 == 0 }) { return nil }
        // NeMo's unbiased per-feature normalization needs at least two frames.
        let pcm = input.count < 480 ? input + [Float](repeating: 0, count: 480 - input.count) : input
        let seconds = try SpeechCore.bucket(samples: pcm.count)
        let model = try models.model(load: loadEncoder)
        try check()
        let size = seconds * 100 + 1
        precondition(size == Self.encoderFrameSize, "Encoder frame size must match the 15 s function")
        let destination = melInput.dataPointer.bindMemory(to: Float.self, capacity: 128 * melRowStride)
        let features = frontend.compute(pcm, into: destination, stride: melRowStride)
        lengthInput.dataPointer.storeBytes(of: Int32(features.valid), as: Int32.self)
        return try autoreleasepool {
            let result = try model.prediction(from: encoderInput)
            guard let output = result.featureValue(for: "encoder")?.multiArrayValue,
                  let valid = result.featureValue(for: "encoder_length")?.multiArrayValue else {
                throw TranscriptionError.invalidModelOutput
            }
            let frames = try EncoderFrames(output, validLength: valid[0].intValue)
            let projection = FloatBuffer(count: frames.count * NativeWeights.hidden)
            math.project(frames, length: frames.count, into: projection.pointer)
            return Projection(buffer: projection, frames: frames.count,
                              bytes: frames.count * NativeWeights.hidden * MemoryLayout<Float>.size)
        }
    }

    func decode(_ projection: Projection, offset: Int, bias: BiasGraph?, check: () throws -> Void) throws -> [HeardWord] {
        let tokens = try math.decode(frames: projection.frames, projection: projection.buffer.pointer,
                                     bias: bias, check: check)
        return try SpeechCore.words(tokens, vocabulary: vocabulary, offset: offset)
    }

    func strengths(for chunks: [RetainedChunk], base: BiasGraphCache.Prepared, surfaces: [[Int]]) throws -> StrengthDecode {
        let bias = try StrengthBias(base: base.graph, surfaces: surfaces)
        let cache = TokenProjectionCache(capacity: NativeMath.defaultCacheCapacity)
        let paths = chunks.map { chunk in
            chunk.projection.map { StrengthChunk(projection: $0, bias: bias, cache: cache) }
        }
        return { [math, vocabulary] strength, check in
            var transcript = TranscriptAssembler()
            for (chunk, path) in zip(chunks, paths) {
                try check()
                let words = try path.map {
                    try SpeechCore.words($0.decode(strength, math: math, check: check), vocabulary: vocabulary,
                                         offset: chunk.range.lowerBound)
                } ?? []
                transcript.append(words, covering: chunk.range)
            }
            return transcript.text
        }
    }
}
