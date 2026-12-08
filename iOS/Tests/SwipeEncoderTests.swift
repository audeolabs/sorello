import CoreML
import Foundation

/// `CoreMLSwipeEncoder` on synthetic Core ML models (`SwipeEncoderFixtures`), and how a swipe bundle's files are
/// checked as they load (ARCHITECTURE.md, "Swipe typing", Decoding pipeline step 3 and Bundle). Synthetic data only.
enum SwipeEncoderTests {
    static var tests: [TestCase] {
        [
            ("encoderMatchesAFreshPrediction", testEncoderMatchesAFreshPrediction),
            ("encoderReusedAcrossSwipesMatchesFreshOnes", testEncoderReusedAcrossSwipesMatchesFreshOnes),
            ("encoderChecksTheOutputShape", testEncoderChecksTheOutputShape),
            ("engineLoadsABundleWithAnEncoder", testEngineLoadsABundleWithAnEncoder),
        ]
    }

    /// The model compiled into `directory/SwipeEncoder.mlmodelc`.
    @discardableResult
    private static func compile(_ model: Data, into directory: URL) -> URL {
        let source = directory.appendingPathComponent("SwipeEncoder.mlmodel")
        try! model.write(to: source)
        let compiled = try! MLModel.compileModel(at: source)
        let destination = directory.appendingPathComponent("SwipeEncoder.mlmodelc")
        try? FileManager.default.removeItem(at: destination)
        try! FileManager.default.moveItem(at: compiled, to: destination)
        try! FileManager.default.removeItem(at: source)
        return destination
    }

    private static func withEncoder<R>(_ model: Data, _ body: (URL) throws -> R) rethrows -> R {
        let directory = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        return try body(compile(model, into: directory))
    }

    /// Invented inputs: a trajectory of 64 points and 26 key centers, from a seed.
    private static func inputs(_ seed: UInt64) -> (trajectory: [Float], keys: [Float]) {
        var random = SplitMix64(seed: seed)
        return ((0 ..< 128).map { _ in Float.random(in: -1 ... 1, using: &random) },
                (0 ..< 52).map { _ in Float.random(in: -1 ... 1, using: &random) })
    }

    /// One prediction with new input arrays, read through `MLShapedArray`: what the encoder must match.
    private static func reference(_ url: URL, trajectory: [Float], keys: [Float]) -> [Double] {
        let configuration = MLModelConfiguration()
        configuration.computeUnits = .cpuOnly
        let model = try! MLModel(contentsOf: url, configuration: configuration)
        let input = try! MLDictionaryFeatureProvider(dictionary: [
            "traj": MLFeatureValue(shapedArray: MLShapedArray<Float>(scalars: trajectory, shape: [1, 64, 2])),
            "keys": MLFeatureValue(shapedArray: MLShapedArray<Float>(scalars: keys, shape: [1, 26, 2])),
        ])
        let output = try! model.prediction(from: input).featureValue(for: "log_probs")!.multiArrayValue!
        return MLShapedArray<Float>(converting: output).scalars.map(Double.init)
    }

    private static func testEncoderMatchesAFreshPrediction() {
        withEncoder(SwipeEncoderFixtures.declared) { url in
            let encoder = try! CoreMLSwipeEncoder(url: url)
            let (trajectory, keys) = inputs(1)
            let out = try! encoder.logProbs(trajectory: trajectory, keys: keys)
            TestSupport.expectEqual(out.count, CoreMLSwipeEncoder.frames * SwipeDecoder.columns)
            TestSupport.expectEqual(out, reference(url, trajectory: trajectory, keys: keys))
            // Log-probabilities: each frame's sum to 1.
            for frame in 0 ..< CoreMLSwipeEncoder.frames {
                let total = out[frame * SwipeDecoder.columns ..< (frame + 1) * SwipeDecoder.columns].map { exp($0) }.reduce(0, +)
                TestSupport.expect(abs(total - 1) < 1e-4, "frame \(frame) sums to \(total)")
            }
        }
    }

    /// One encoder across many swipes, the keys changing between some and not others, and after a refused call, answers
    /// each as a fresh encoder and a fresh prediction do.
    private static func testEncoderReusedAcrossSwipesMatchesFreshOnes() {
        withEncoder(SwipeEncoderFixtures.declared) { url in
            let encoder = try! CoreMLSwipeEncoder(url: url)
            let a = inputs(1), b = inputs(2), c = inputs(3)
            let calls = [(a.trajectory, a.keys), (b.trajectory, a.keys), (c.trajectory, b.keys), (a.trajectory, b.keys),
                         (a.trajectory, a.keys), (a.trajectory, a.keys), (b.trajectory, c.keys)]
            var outputs: [[Double]] = []
            for (index, (trajectory, keys)) in calls.enumerated() {
                if index == 3 {
                    // Wrong sizes are refused and leave the encoder as it was.
                    TestSupport.expect((try? encoder.logProbs(trajectory: trajectory, keys: Array(keys.dropLast()))) == nil,
                                       "short keys accepted")
                    TestSupport.expect((try? encoder.logProbs(trajectory: trajectory + [0], keys: keys)) == nil,
                                       "long trajectory accepted")
                }
                let out = try! encoder.logProbs(trajectory: trajectory, keys: keys)
                TestSupport.expectEqual(out, try! CoreMLSwipeEncoder(url: url).logProbs(trajectory: trajectory, keys: keys))
                TestSupport.expectEqual(out, reference(url, trajectory: trajectory, keys: keys))
                outputs.append(out)
            }
            // Every input counts: another trajectory or other keys change the output.
            TestSupport.expect(outputs[0] != outputs[1], "the trajectory did not change the output")
            TestSupport.expect(outputs[3] != outputs[4], "the keys did not change the output")
            TestSupport.expectEqual(outputs[4], outputs[0])
            TestSupport.expectEqual(outputs[5], outputs[0])
        }
    }

    /// The output's shape comes from the model's description; a model that declares none is run once to check it.
    /// Either way a model with the wrong shape does not load.
    private static func testEncoderChecksTheOutputShape() {
        let (trajectory, keys) = inputs(4)
        let declared = withEncoder(SwipeEncoderFixtures.declared) { try! CoreMLSwipeEncoder(url: $0).logProbs(trajectory: trajectory, keys: keys) }
        withEncoder(SwipeEncoderFixtures.undeclared) { url in
            let encoder = try! CoreMLSwipeEncoder(url: url)
            TestSupport.expectEqual(try! encoder.logProbs(trajectory: trajectory, keys: keys), declared)
        }
        func loadError(_ model: Data) -> SwipeEngineError? {
            withEncoder(model) { url in
                do {
                    _ = try CoreMLSwipeEncoder(url: url)
                    return nil
                } catch {
                    return error as? SwipeEngineError
                }
            }
        }
        TestSupport.expectEqual(loadError(SwipeEncoderFixtures.wrongShape), .invalidModel)
        TestSupport.expectEqual(loadError(SwipeEncoderFixtures.undeclaredWrongShape), .invalidOutput)
    }

    private static func bundle(in directory: URL) {
        let manifest = #"{"format": 1, "decode": {"beam": 16, "top_k": 4, "length_power": 0.5, "freq_weight": 0.01, "length_bonus": 0}, "files": {}}"#
        try! Data(manifest.utf8).write(to: directory.appendingPathComponent("bundle.json"))
        try! Data(base64Encoded: SwipeFixtures.lexiconBase64)!.write(to: directory.appendingPathComponent("lexicon.bin"))
        compile(SwipeEncoderFixtures.declared, into: directory)
    }

    private static func testEngineLoadsABundleWithAnEncoder() {
        let directory = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        bundle(in: directory)
        func load() -> Result<SwipeEngine, Error>? {
            SwipeBundle.decoded(at: directory).map { bundle in Result { try SwipeEngine.load(from: bundle) } }
        }
        TestSupport.expectEqual((try? load()?.get())?.config.beam, 16)
        func failure() -> Error? {
            guard case .failure(let error)? = load() else { return nil }
            return error
        }
        // A lexicon with invalid UTF-8, which only full validation reads, leaves swipe typing off outside the keyboard.
        var lexicon = Data(base64Encoded: SwipeFixtures.lexiconBase64)!
        lexicon[lexicon.count - 1] = 0xFF
        try! lexicon.write(to: directory.appendingPathComponent("lexicon.bin"))
        TestSupport.expectEqual(failure() as? SwipeLexicon.FormatError, .invalidUTF8)
        // So does a model that declares the wrong output shape.
        bundle(in: directory)
        compile(SwipeEncoderFixtures.wrongShape, into: directory)
        TestSupport.expectEqual(failure() as? SwipeEngineError, .invalidModel)
    }
}
