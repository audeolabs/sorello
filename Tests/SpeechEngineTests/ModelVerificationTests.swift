import DictationCore
import Foundation
import Testing
@testable import SpeechEngine

/// How a model bundle's files are checked as it loads (ARCHITECTURE.md, sections 5 and 13): hashed on the Mac and
/// everywhere else, and not hashed only for the model inside the iPhone app's own signed bundle, which is still
/// checked for everything but its hashes.
struct ModelVerificationTests {
    // MARK: - Which directories are trusted

    @Test func onlyADirectoryInsideTheAppBundleIsTrusted() throws {
        let root = try temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let app = root.appendingPathComponent("Sorello.app", isDirectory: true)
        let model = app.appendingPathComponent("Model", isDirectory: true)
        let outside = root.appendingPathComponent("Documents/Model", isDirectory: true)
        for directory in [model, outside] {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        }
        // A link inside the app to a directory outside it.
        let link = app.appendingPathComponent("Linked")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: outside)

        #expect(ModelVerification.forDirectory(model, appBundle: app) == .signedAppBundle)
        #expect(ModelVerification.forDirectory(app.appendingPathComponent("Model/"), appBundle: app)
                == .signedAppBundle)
        #expect(ModelVerification.forDirectory(outside, appBundle: app) == .everyFile, "A directory outside the app")
        #expect(ModelVerification.forDirectory(app, appBundle: app) == .everyFile, "The app bundle is not its model")
        #expect(ModelVerification.forDirectory(link, appBundle: app) == .everyFile, "A link out of the app")
        #expect(ModelVerification.forDirectory(app.appendingPathComponent("../Documents/Model"), appBundle: app)
                == .everyFile, "A path that leaves the app")
        let sibling = root.appendingPathComponent("Sorello.app2/Model", isDirectory: true)
        try FileManager.default.createDirectory(at: sibling, withIntermediateDirectories: true)
        #expect(ModelVerification.forDirectory(sibling, appBundle: app) == .everyFile, "A name that only starts alike")
        #expect(ModelVerification.forDirectory(model, appBundle: nil) == .everyFile, "No app bundle")
        #expect(ModelVerification.forDirectory(link.appendingPathComponent("Model"), appBundle: app) == .everyFile,
                "A path that does not exist yet, through a link out of the app")
    }

    /// The app and its keyboard extension both trust the app's own `Model/`, and nothing outside the app.
    @Test func theAppAndItsExtensionTrustOnlyTheAppsModel() throws {
        let root = try temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        let app = root.appendingPathComponent("Sorello.app", isDirectory: true)
        let keyboard = app.appendingPathComponent("PlugIns/SorelloKeyboard.appex", isDirectory: true)
        let model = app.appendingPathComponent("Model", isDirectory: true)
        let outside = root.appendingPathComponent("Documents/Model", isDirectory: true)
        let loose = root.appendingPathComponent("SorelloKeyboard.appex", isDirectory: true)
        // PlugIns of a directory that is not an app.
        let stray = root.appendingPathComponent("PlugIns/SorelloKeyboard.appex", isDirectory: true)
        for directory in [keyboard, model, outside, loose, stray] {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        }
        #expect(ModelVerification.forCarriedModel(model, mainBundle: app) == .signedAppBundle, "The app")
        #expect(ModelVerification.forCarriedModel(model, mainBundle: keyboard) == .signedAppBundle, "Its keyboard")
        #expect(ModelVerification.forCarriedModel(outside, mainBundle: app) == .everyFile)
        #expect(ModelVerification.forCarriedModel(outside, mainBundle: keyboard) == .everyFile)
        #expect(ModelVerification.forCarriedModel(model, mainBundle: loose) == .everyFile,
                "An extension outside the app trusts only itself")
        #expect(ModelVerification.forCarriedModel(outside, mainBundle: stray) == .everyFile,
                "An extension in a directory that is not an app trusts only itself")
    }

    // MARK: - What each check reads

    /// Files whose bytes do not match their manifest's SHA-256 load from the app's signed bundle, which is not hashed,
    /// and are corrupt everywhere else.
    @Test func onlyTheSignedAppBundleSkipsHashing() throws {
        let bundle = try InventedBundle(hashes: .wrong)
        defer { bundle.remove() }
        _ = try CoreMLSpeechModel(directory: bundle.directory, compute: .cpu, verification: .signedAppBundle)
        #expect(throws: EngineFailure.modelCorrupt) {
            try CoreMLSpeechModel(directory: bundle.directory, compute: .cpu, verification: .everyFile)
        }
        #expect(throws: EngineFailure.modelCorrupt) {
            try CoreMLSpeechModel(directory: bundle.directory, compute: .cpu)
        }

        let right = try InventedBundle(hashes: .right)
        defer { right.remove() }
        for verification in [ModelVerification.everyFile, .signedAppBundle] {
            _ = try CoreMLSpeechModel(directory: right.directory, compute: .cpu, verification: verification)
        }
    }

    /// Without hashing, the manifest, every listed file and the native files' tensors are still checked.
    @Test func theSignedAppBundleIsStillCheckedForEverythingButHashes() throws {
        let bundle = try InventedBundle(hashes: .wrong)
        defer { bundle.remove() }
        func load() throws(EngineFailure) {
            _ = try CoreMLSpeechModel(directory: bundle.directory, compute: .cpu, verification: .signedAppBundle)
        }
        func expect(_ failure: EngineFailure, _ comment: Comment, _ damage: () throws -> Void) throws {
            try damage()
            #expect(throws: failure, comment) { try load() }
            try bundle.restore()
            try load()
        }

        try expect(.modelMissing, "No manifest") { try bundle.removeFile("bundle.json") }
        try expect(.modelCorrupt, "A manifest that is not JSON") { try bundle.write("bundle.json", Data("{".utf8)) }
        try expect(.modelCorrupt, "A manifest without the decoder") {
            try bundle.editManifest { $0.removeValue(forKey: "decoder_joint.f32bin") }
        }
        try expect(.modelCorrupt, "A manifest without the encoder") {
            try bundle.editManifest { $0.removeValue(forKey: InventedBundle.encoderFile) }
        }
        try expect(.modelCorrupt, "A path that leaves the bundle") {
            try bundle.editManifest { $0["../outside.bin"] = InventedBundle.wrongDigest }
        }
        try expect(.modelMissing, "A listed file that is not there") {
            try bundle.removeFile(InventedBundle.encoderFile)
        }
        for name in ["frontend.f32bin", "decoder_joint.f32bin", InventedBundle.encoderFile] {
            try expect(.modelCorrupt, "A listed file that is a link: \(name)") {
                let target = bundle.directory.appendingPathComponent("elsewhere")
                try FileManager.default.moveItem(at: bundle.url(name), to: target)
                try FileManager.default.createSymbolicLink(at: bundle.url(name), withDestinationURL: target)
            }
        }
        try expect(.modelCorrupt, "An absolute path") {
            try bundle.editManifest { $0["/etc/hosts"] = InventedBundle.wrongDigest }
        }
        try expect(.modelCorrupt, "A blob whose own manifest gives another SHA-256") {
            try bundle.editBlobManifest("decoder_joint") { $0["sha256"] = String(repeating: "1", count: 64) }
        }
        try expect(.modelCorrupt, "A tensor past the end of its blob") {
            try bundle.editBlobManifest("frontend") { manifest in
                var tensors = manifest["tensors"] as? [[String: Any]] ?? []
                tensors[1]["offset"] = InventedBundle.frontendBytes
                manifest["tensors"] = tensors
            }
        }
        try expect(.modelCorrupt, "A tensor of the wrong shape") {
            try bundle.editBlobManifest("frontend") { manifest in
                var tensors = manifest["tensors"] as? [[String: Any]] ?? []
                tensors[0]["shape"] = [399]
                tensors[0]["bytes"] = 399 * 4
                manifest["tensors"] = tensors
            }
        }
        try expect(.modelCorrupt, "A truncated blob") {
            try bundle.write("decoder_joint.f32bin", Data(count: 1024))
        }
        try expect(.modelCorrupt, "An empty blob") {
            try bundle.write("decoder_joint.f32bin", Data())
        }
        try expect(.modelCorrupt, "A vocabulary of the wrong size") {
            try bundle.write("vocabulary.json", Data("{\"0\":\"<unk>\"}".utf8))
        }
        // A non-zero blank embedding row keeps the blob's size, so patch only those four bytes in place.
        let blankOffset = UInt64((NativeWeights.vocabPlusBlank - 1) * NativeWeights.hidden * MemoryLayout<Float>.size)
        var nonZero: Float = 1
        let patch = withUnsafeBytes(of: &nonZero) { Data($0) }
        let handle = try FileHandle(forUpdating: bundle.url("decoder_joint.f32bin"))
        defer { try? handle.close() }
        try handle.seek(toOffset: blankOffset)
        try handle.write(contentsOf: patch)
        try handle.synchronize()
        #expect(throws: EngineFailure.modelCorrupt, "A non-zero blank embedding row") { try load() }
        try handle.seek(toOffset: blankOffset)
        try handle.write(contentsOf: Data(count: 4))
        try handle.synchronize()
        try load()
    }

    /// Under `.everyFile`, native blobs are read into owned bytes and hashed, so a retained model survives later
    /// in-place truncation of the file while a subsequent load rejects tampered bytes. Under `.signedAppBundle`,
    /// a symlinked blob is rejected.
    @Test func everyFileOwnsAndHashesItsBlob() throws {
        let bundle = try InventedBundle(hashes: .right)
        defer { bundle.remove() }
        let outside = try temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: outside) }
        let target = outside.appendingPathComponent("decoder_joint.f32bin")
        try FileManager.default.moveItem(at: bundle.url("decoder_joint.f32bin"), to: target)
        try FileManager.default.createSymbolicLink(at: bundle.url("decoder_joint.f32bin"), withDestinationURL: target)

        let loaded = try CoreMLSpeechModel(directory: bundle.directory, compute: .cpu, verification: .everyFile)
        #expect(throws: EngineFailure.modelCorrupt) {
            try CoreMLSpeechModel(directory: bundle.directory, compute: .cpu, verification: .signedAppBundle)
        }
        // Truncate the on-disk target while `loaded` is still alive: decoding through owned bytes must still work.
        try Data().write(to: target)
        let projection = Projection(buffer: FloatBuffer(count: NativeWeights.hidden), frames: 1,
                                    bytes: NativeWeights.hidden * MemoryLayout<Float>.size)
        _ = try loaded.decode(projection, offset: 0, bias: nil, check: {})
        // A new load rejects the truncated/modified target.
        #expect(throws: EngineFailure.modelCorrupt) {
            try CoreMLSpeechModel(directory: bundle.directory, compute: .cpu, verification: .everyFile)
        }
    }

    /// The engine hashes a bundle it copies to a store, whatever it was asked: the store can be written to.
    @Test func aStoredCopyIsAlwaysHashed() async throws {
        let bundle = try InventedBundle(hashes: .wrong)
        defer { bundle.remove() }
        let store = try temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: store) }
        func readiness(store: URL?, _ verification: ModelVerification) async -> [EngineReadiness] {
            let engine = SpeechEngine(modelDirectory: bundle.directory, storeDirectory: store, compute: .cpu,
                                      verification: verification, dictionary: { _ in .empty })
            await prepare(engine)
            return await ReadinessLog(engine).first(1)
        }
        // The invented encoder is not a model, so a bundle that passes its checks fails to load.
        #expect(await readiness(store: nil, .signedAppBundle) == [.failed(.loadFailed)])
        #expect(await readiness(store: nil, .everyFile) == [.failed(.modelCorrupt)])
        #expect(await readiness(store: store, .signedAppBundle) == [.failed(.modelCorrupt)])
        let mac = SpeechEngine(modelDirectory: bundle.directory, storeDirectory: nil, compute: .cpu,
                               dictionary: { _ in .empty })
        await prepare(mac)
        #expect(await ReadinessLog(mac).first(1) == [.failed(.modelCorrupt)], "The Mac's bundle given directly")
    }

    private func temporaryDirectory() throws -> URL {
        let directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("ModelVerificationTests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return directory
    }
}

/// An invented model bundle with the real one's files, shapes and layout and zero weights, so every check of its
/// manifest and tensors passes; its encoder is invented bytes, so it never prepares. Written to a temporary directory.
private struct InventedBundle {
    enum Hashes {
        /// The manifest gives each file's own SHA-256.
        case right
        /// The manifest gives the same invented SHA-256 for every file, and each blob's manifest agrees with it.
        case wrong
    }

    static let encoderFile = "Encoder.mlmodelc/model.mil"
    static let wrongDigest = String(repeating: "0", count: 64)
    static let frontendBytes = (400 + 128 * 257) * 4

    let directory: URL
    private let hashes: Hashes
    private let original: [String: Data]

    init(hashes: Hashes) throws {
        self.hashes = hashes
        directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("InventedBundle-\(UUID().uuidString)", isDirectory: true)
        let h = 640, g = 4 * h
        let decoder: [(String, [Int])] = [
            ("decoder.prediction.embed.weight", [1025, h]),
            ("decoder.prediction.dec_rnn.lstm.weight_ih_l0", [g, h]),
            ("decoder.prediction.dec_rnn.lstm.weight_hh_l0", [g, h]),
            ("decoder.prediction.dec_rnn.lstm.bias_ih_l0", [g]), ("decoder.prediction.dec_rnn.lstm.bias_hh_l0", [g]),
            ("decoder.prediction.dec_rnn.lstm.weight_ih_l1", [g, h]),
            ("decoder.prediction.dec_rnn.lstm.weight_hh_l1", [g, h]),
            ("decoder.prediction.dec_rnn.lstm.bias_ih_l1", [g]), ("decoder.prediction.dec_rnn.lstm.bias_hh_l1", [g]),
            ("joint.enc.weight", [h, 1024]), ("joint.enc.bias", [h]), ("joint.pred.weight", [h, h]),
            ("joint.pred.bias", [h]), ("joint.joint_net.2.weight", [1030, h]), ("joint.joint_net.2.bias", [1030]),
        ]
        var files: [String: Data] = [:]
        func blob(_ stem: String, _ tensors: [(String, [Int])]) throws {
            var listed: [[String: Any]] = [], offset = 0
            for (name, shape) in tensors {
                let bytes = shape.reduce(1, *) * 4
                listed.append(["name": name, "shape": shape, "offset": offset, "bytes": bytes])
                offset += bytes
            }
            let data = Data(count: offset)
            files["\(stem).f32bin"] = data
            let sha = hashes == .right ? SpeechCore.sha256(data) : Self.wrongDigest
            files["\(stem).json"] = try JSONSerialization.data(withJSONObject: [
                "file": "\(stem).f32bin", "sha256": sha, "tensors": listed,
            ])
        }
        try blob("frontend", [("window", [400]), ("fb", [128, 257])])
        try blob("decoder_joint", decoder)
        var vocabulary = ["0": "<unk>"]
        for id in 1..<1024 { vocabulary[String(id)] = "\u{2581}p\(id)" }
        files["vocabulary.json"] = try JSONSerialization.data(withJSONObject: vocabulary)
        files[Self.encoderFile] = Data("invented, not a model".utf8)
        var listing: [String: String] = [:]
        for (name, data) in files { listing[name] = hashes == .right ? SpeechCore.sha256(data) : Self.wrongDigest }
        files["bundle.json"] = try JSONSerialization.data(withJSONObject: [
            "files": listing, "sample_rate": 16000, "buckets_seconds": [15],
        ])
        original = files
        try restore()
    }

    func url(_ name: String) -> URL { directory.appendingPathComponent(name) }

    func write(_ name: String, _ data: Data) throws {
        try FileManager.default.createDirectory(at: url(name).deletingLastPathComponent(),
                                                withIntermediateDirectories: true)
        try data.write(to: url(name))
    }

    func removeFile(_ name: String) throws { try FileManager.default.removeItem(at: url(name)) }

    /// Changes the bundle's manifest listing.
    func editManifest(_ edit: (inout [String: String]) -> Void) throws {
        var manifest = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url("bundle.json")))
            as? [String: Any])
        var files = try #require(manifest["files"] as? [String: String])
        edit(&files)
        manifest["files"] = files
        try write("bundle.json", JSONSerialization.data(withJSONObject: manifest))
    }

    /// Changes `stem.json`, keeping the bundle's manifest in step with its new bytes when the hashes are right.
    func editBlobManifest(_ stem: String, _ edit: (inout [String: Any]) -> Void) throws {
        var manifest = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url("\(stem).json")))
            as? [String: Any])
        edit(&manifest)
        let data = try JSONSerialization.data(withJSONObject: manifest)
        try write("\(stem).json", data)
        if hashes == .right { try editManifest { $0["\(stem).json"] = SpeechCore.sha256(data) } }
    }

    /// Puts back every file as it was made, removing anything else. A file that is still a regular file of its first
    /// size is left alone when it is large: no damage here keeps a blob's size.
    func restore() throws {
        let manager = FileManager.default
        for path in (try? manager.subpathsOfDirectory(atPath: directory.path)) ?? [] where original[path] == nil {
            var isDirectory: ObjCBool = false
            if !manager.fileExists(atPath: url(path).path, isDirectory: &isDirectory) || !isDirectory.boolValue {
                try manager.removeItem(at: url(path))
            }
        }
        for (name, data) in original {
            let attributes = try? manager.attributesOfItem(atPath: url(name).path)
            if attributes?[.type] as? FileAttributeType == .typeRegular,
               (attributes?[.size] as? NSNumber)?.intValue == data.count,
               data.count > 1 << 20 || (try? Data(contentsOf: url(name))) == data {
                continue
            }
            try? manager.removeItem(at: url(name))
            try write(name, data)
        }
    }

    func remove() { try? FileManager.default.removeItem(at: directory) }
}
