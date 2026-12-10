import DictionaryKit
import Foundation

/// The model this Mac uses and where it is kept (ARCHITECTURE.md, section 5, "Getting the model"): the pin, the build
/// it lists for this Mac, the store, and the app's own copy when it carries one. The engine and the download are both
/// made from this, so they always agree on which build they mean.
public struct PinnedModel: Sendable {
    /// The pin, as the app ships it.
    public let pin: ModelPin
    /// The build this Mac uses: the one the app carries, when the pin lists it and this Mac meets it, and otherwise
    /// the first build this Mac meets. Nil when no build fits this Mac.
    public let build: ModelPin.Build?
    /// `Application Support/<bundle id>/Models`.
    public let storeDirectory: URL
    /// The app's own copy of `build`, when it was built with `SORELLO_MODEL_DIR`. A copy of any other build is
    /// ignored.
    public let carriedDirectory: URL?

    /// The model `pin` gives `mac`, kept in `storeDirectory`. `carriedDirectory` is where an app built with the model
    /// keeps it, if it has one.
    public init(pin: ModelPin, storeDirectory: URL, carriedDirectory: URL? = nil, mac: MacDescription = .current()) {
        self.pin = pin
        self.storeDirectory = storeDirectory
        let carried = carriedDirectory.flatMap { directory -> (URL, ModelPin.Build)? in
            guard let data = try? Data(contentsOf: directory.appendingPathComponent(ModelPin.manifestName)) else {
                return nil
            }
            let identity = SpeechCore.sha256(data)
            return pin.builds.first { $0.manifestSHA256 == identity && $0.fits(mac) }.map { (directory, $0) }
        }
        self.carriedDirectory = carried?.0
        build = carried?.1 ?? pin.build(for: mac)
    }

    /// Whether the model looks to be on this Mac: complete in the store, or carried by the app. A quick look, for what
    /// setup and the windows show at launch; the engine makes sure when it loads.
    public var isOnThisMac: Bool {
        guard build != nil else { return false }
        return carriedDirectory != nil || storedDirectory != nil
    }

    /// `<storeDirectory>/<manifest_sha256>` when it looks complete, read without the lock: a quick look for launch,
    /// matching `isOnThisMac`. Call `verifiedStoredDirectory()` off the main thread before loading files from it.
    public var storedDirectory: URL? {
        guard let build else { return nil }
        return ModelStore(root: storeDirectory).appearsComplete(build.manifestSHA256)
            ? storeDirectory.appendingPathComponent(build.manifestSHA256, isDirectory: true) : nil
    }

    /// `<storeDirectory>/<manifest_sha256>` once the store's lock confirms it is complete, contains no symlinks or
    /// unlisted files, and every file listed in `bundle.json` matches its SHA-256. A damaged copy in the store is
    /// discarded under the same lock so a fresh download can replace it.
    public func verifiedStoredDirectory() -> URL? {
        guard let build else { return nil }
        let store = ModelStore(root: storeDirectory)
        return store.storedVerified(build.manifestSHA256) { directory in
            Self.verifyBundle(at: directory, storeDirectory: storeDirectory,
                              expectedManifestSHA256: build.manifestSHA256)
        }
    }

    private static func verifyBundle(at directory: URL, storeDirectory: URL, expectedManifestSHA256: String) -> Bool {
        guard isRealDirectory(directory),
              let storeReal = realPath(storeDirectory),
              let rootReal = realPath(directory) else { return false }
        let expectedRoot = (storeReal.hasSuffix("/") ? storeReal : storeReal + "/") + expectedManifestSHA256
        guard rootReal == expectedRoot else { return false }
        let rootPrefix = rootReal + "/"
        let manifestURL = directory.appendingPathComponent(ModelPin.manifestName)
        guard let manifestReal = realPath(manifestURL), manifestReal.hasPrefix(rootPrefix),
              let manifestData = try? SpeechCore.readRegularNoFollow(fileURL: manifestURL),
              SpeechCore.sha256(manifestData) == expectedManifestSHA256,
              let object = try? JSONSerialization.jsonObject(with: manifestData) as? [String: Any],
              let files = object["files"] as? [String: String], !files.isEmpty else {
            return false
        }
        for (path, digest) in files {
            guard ModelPin.isRelativePath(path), ModelPin.isDigest(digest), path != ModelPin.manifestName,
                  !path.hasSuffix(ModelFetch.partSuffix),
                  !path.split(separator: "/").contains(where: { $0.hasPrefix(".sorello") }) else {
                return false
            }
            let fileURL = directory.appending(path: path, directoryHint: .notDirectory)
            guard let fileReal = realPath(fileURL), fileReal.hasPrefix(rootPrefix),
                  (try? SpeechCore.sha256(fileURL: fileURL, requireRegularNoFollow: true)) == digest else {
                return false
            }
        }
        return containsOnlyListedEntries(inRootReal: rootReal, allowedFiles: Set(files.keys))
    }

    private static func containsOnlyListedEntries(inRootReal rootReal: String, allowedFiles: Set<String>) -> Bool {
        let rootURL = URL(fileURLWithPath: rootReal, isDirectory: true)
        guard let enumerator = FileManager.default.enumerator(
            at: rootURL, includingPropertiesForKeys: nil, options: []
        ) else { return false }
        let basePath = rootReal.hasSuffix("/") ? rootReal : rootReal + "/"
        for case let entry as URL in enumerator {
            var info = stat()
            guard lstat(entry.path, &info) == 0 else { return false }
            let kind = info.st_mode & S_IFMT
            if kind == S_IFDIR { continue }
            guard kind == S_IFREG, entry.path.hasPrefix(basePath) else { return false }
            let relative = String(entry.path.dropFirst(basePath.count))
            if relative == ModelPin.manifestName || relative == ModelStore.marker { continue }
            guard allowedFiles.contains(relative) else { return false }
        }
        return true
    }

    private static func isRealDirectory(_ url: URL) -> Bool {
        var info = stat()
        return lstat(url.path, &info) == 0 && (info.st_mode & S_IFMT) == S_IFDIR
    }

    private static func realPath(_ url: URL) -> String? {
        guard let resolved = realpath(url.path, nil) else { return nil }
        defer { free(resolved) }
        return String(cString: resolved)
    }

    /// The model's vocabulary, for the dictionary, from the store's copy or else the app's, once its manifest is the
    /// pinned one and the file matches the manifest. Nil while the model is not on this Mac.
    public func vocabulary() -> BPEEncoder? {
        guard let build else { return nil }
        for directory in [storedDirectory, carriedDirectory].compactMap({ $0 }) {
            guard let manifest = try? Data(contentsOf: directory.appendingPathComponent(ModelPin.manifestName)),
                  SpeechCore.sha256(manifest) == build.manifestSHA256,
                  let files = (try? JSONSerialization.jsonObject(with: manifest) as? [String: Any])?["files"]
                      as? [String: String],
                  let digest = files["vocabulary.json"],
                  let data = try? Data(contentsOf: directory.appendingPathComponent("vocabulary.json")),
                  SpeechCore.sha256(data) == digest,
                  let pieces = try? BPEEncoder.vocabularyPieces(from: data) else { continue }
            return BPEEncoder(pieces: pieces)
        }
        return nil
    }
}
