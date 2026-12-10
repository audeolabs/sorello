import DictationCore
import Foundation
import Synchronization

/// The models for "Only My Voice" on this Mac. It finds their folder, loads the segmenter, the speaker encoder and
/// the cohort in the background, keeps MossFormer2 unloaded until overlapping speech arrives, and makes each
/// dictation's session. `status` and `makeSession` only read memory: they never load a model, so neither can stall
/// the main actor.
///
/// The folder is, in order: `SORELLO_VOICE_ISOLATION_DIR` when it names a folder; the pinned download, when it
/// looks complete; the app's models folder; and the app bundle's `VoiceIsolationModels`. A pinned download is hashed
/// in full by `verifyPinnedDirectory`, off the main actor, before any of its files is read.
public final class CoreMLVoiceIsolationRuntime: VoiceIsolationRuntimeProviding, Sendable {
    static let environmentKey = "SORELLO_VOICE_ISOLATION_DIR"
    static let segmenterFile = "pyannote_segmentation.mlmodelc"
    static let embedderFile = "speaker_encoder.mlmodelc"
    static let separatorFile = "MossFormer2_SS_16K.mlmodelc"

    private struct Models {
        var segmenter: CoreMLSegmenter
        var embedder: CoreMLSpeakerEmbedder
        var separator: CoreMLOverlapSeparator?
    }

    private struct State {
        var directory: URL
        var isPinned: Bool
        var status: VoiceIsolationBundleStatus
        var cohort: [[Float]] = []
        var models: Models?
        var loading: Task<Void, Never>?
    }

    private let appModelsDirectory: URL
    private let bundleResourcesDirectory: URL?
    private let environment: [String: String]
    private let quickPinnedDirectory: (@Sendable () -> URL?)?
    private let verifyPinnedDirectory: (@Sendable () -> URL?)?
    private let onCohortReloaded: (@Sendable ([[Float]]) -> Void)?
    private let onPinnedBundleCorrupt: (@Sendable () -> Void)?
    private let state: Mutex<State>

    public init(appModelsDirectory: URL, bundleResourcesDirectory: URL? = Bundle.main.resourceURL,
                environment: [String: String] = ProcessInfo.processInfo.environment,
                quickPinnedDirectory: (@Sendable () -> URL?)? = nil,
                verifyPinnedDirectory: (@Sendable () -> URL?)? = nil,
                onCohortReloaded: (@Sendable ([[Float]]) -> Void)? = nil,
                onPinnedBundleCorrupt: (@Sendable () -> Void)? = nil) {
        self.appModelsDirectory = appModelsDirectory
        self.bundleResourcesDirectory = bundleResourcesDirectory
        self.environment = environment
        self.quickPinnedDirectory = quickPinnedDirectory
        self.verifyPinnedDirectory = verifyPinnedDirectory
        self.onCohortReloaded = onCohortReloaded
        self.onPinnedBundleCorrupt = onPinnedBundleCorrupt
        state = Mutex(State(directory: appModelsDirectory, isPinned: false,
                            status: .modelsMissing(directory: appModelsDirectory)))
        state.withLock { $0 = resolve() }
    }

    public var status: VoiceIsolationBundleStatus { state.withLock { $0.status } }
    public var modelsDirectory: URL { state.withLock { $0.directory } }
    /// The AS-Norm cohort, once the models have loaded.
    public var cohort: [[Float]] { state.withLock { $0.cohort } }

    /// Looks for the models again, drops what was loaded, and starts loading in the background when they are there.
    public func reload() {
        let next = resolve()
        let separator = state.withLock { current in
            current.loading?.cancel()
            defer { current = next }
            return current.models?.separator
        }
        if let separator { Task { await separator.evictNow() } }
        _ = startLoading()
    }

    public func prepareModels() async -> (segmenter: (any VoiceSegmenting)?, embedder: (any SpeakerEmbedding)?) {
        await startLoading()?.value
        let models = state.withLock { $0.models }
        return (models?.segmenter, models?.embedder)
    }

    public func warmOverlapSeparatorInBackground() {
        Task.detached(priority: .utility) { [self] in
            _ = await prepareModels()
            let separator = state.withLock { $0.models?.separator }
            await separator?.warmUp()
        }
    }

    public func evictOverlapSeparatorNow() async {
        let separator = state.withLock { $0.models?.separator }
        await separator?.evictNow()
    }

    /// A session when the models are in memory and the user is enrolled; otherwise nil, and the dictation passes
    /// through untouched while the models load in the background.
    public func makeSession(micID: String, separateOverlaps: Bool, profile: VoiceProfile)
        -> (any VoiceIsolationChunkSession)? {
        guard profile.isEnrolled else { return nil }
        guard let models = state.withLock({ $0.models }) else {
            _ = startLoading()
            return nil
        }
        return StreamingVoiceIsolator(micID: micID, separateOverlaps: separateOverlaps, profile: profile,
                                      segmenter: models.segmenter, embedder: models.embedder,
                                      separator: models.separator)
    }

    /// Where the models are and whether they are all there, from the file system's names alone.
    private func resolve() -> State {
        let manager = FileManager.default
        func holdsModels(_ directory: URL) -> Bool {
            [Self.segmenterFile, Self.embedderFile].allSatisfy {
                manager.fileExists(atPath: directory.appendingPathComponent($0, isDirectory: true).path)
            }
        }
        var isDirectory: ObjCBool = false
        let pinned = quickPinnedDirectory?()
        let directory: URL
        if let override = environment[Self.environmentKey], !override.isEmpty,
           manager.fileExists(atPath: override, isDirectory: &isDirectory), isDirectory.boolValue {
            directory = URL(fileURLWithPath: override, isDirectory: true)
        } else {
            let bundled = bundleResourcesDirectory?.appendingPathComponent("VoiceIsolationModels", isDirectory: true)
            directory = [pinned, appModelsDirectory, bundled].compactMap { $0 }.first(where: holdsModels)
                ?? appModelsDirectory
        }
        guard holdsModels(directory) else {
            return State(directory: directory, isPinned: false, status: .modelsMissing(directory: directory))
        }
        let overlap = manager.fileExists(atPath: directory.appendingPathComponent(Self.separatorFile).path)
        return State(directory: directory, isPinned: pinned?.standardizedFileURL == directory.standardizedFileURL,
                     status: .ready(overlapAvailable: overlap))
    }

    /// The background load in progress, started if the models are on disk and not loaded; nil when there is none.
    private func startLoading() -> Task<Void, Never>? {
        state.withLock { current in
            if let loading = current.loading { return loading }
            guard current.models == nil, case .ready(let overlap) = current.status else { return nil }
            let directory = current.directory, isPinned = current.isPinned
            let task = Task.detached(priority: .userInitiated) { [self] in
                load(from: directory, isPinned: isPinned, overlap: overlap)
            }
            current.loading = task
            return task
        }
    }

    private func load(from directory: URL, isPinned: Bool, overlap: Bool) {
        // A pinned download is used only once every file in it matches its manifest.
        if isPinned, let verify = verifyPinnedDirectory,
           verify()?.standardizedFileURL != directory.standardizedFileURL {
            let current = commit { $0.status = .modelsMissing(directory: self.appModelsDirectory) }
            if current {
                Diagnostics.record("voiceIsolation.bundleCorrupt")
                onPinnedBundleCorrupt?()
            }
            return
        }
        do {
            let cohort = try loadASNormCohort(from: directory)
            guard commit(finished: false, { $0.cohort = cohort }) else { return }
            onCohortReloaded?(cohort)
            let models = Models(
                segmenter: try CoreMLSegmenter(modelURL: directory.appendingPathComponent(Self.segmenterFile)),
                embedder: try CoreMLSpeakerEmbedder(modelURL: directory.appendingPathComponent(Self.embedderFile)),
                separator: overlap
                    ? CoreMLOverlapSeparator(modelURL: directory.appendingPathComponent(Self.separatorFile)) : nil)
            _ = commit { $0.models = models }
        } catch {
            var message = "The voice isolation models could not be loaded."
            if case .inferenceFailed(let reason) = error as? VoiceIsolationError { message = reason }
            if commit({ $0.status = .failed(message) }) { Diagnostics.record("voiceIsolation.loadFailed") }
        }
    }

    /// Applies what the load found unless `reload` has replaced it since; returns whether it was applied.
    private func commit(finished: Bool = true, _ change: (inout State) -> Void) -> Bool {
        state.withLock { current in
            guard !Task.isCancelled else { return false }
            change(&current)
            if finished { current.loading = nil }
            return true
        }
    }
}
