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
/// in full by `verifyPinnedDirectory` before any of its files is read, and one that claims to be complete but lacks a
/// model is verified too, so that it is discarded and reported. Hashing and model loading run on a queue of their
/// own, never on the main actor or Swift's cooperative threads. A load that `reload` has replaced changes nothing and
/// reports nothing.
public final class CoreMLVoiceIsolationRuntime: VoiceIsolationRuntimeProviding, Sendable {
    static let environmentKey = "SORELLO_VOICE_ISOLATION_DIR"
    static let segmenterFile = "pyannote_segmentation.mlmodelc"
    static let embedderFile = "speaker_encoder.mlmodelc"
    static let separatorFile = "MossFormer2_SS_16K.mlmodelc"
    /// Where hashing and Core ML loading block, one load at a time.
    private static let loadQueue = DispatchQueue(label: "Sorello.VoiceIsolation.load", qos: .userInitiated)

    private struct Models {
        var segmenter: CoreMLSegmenter
        var embedder: CoreMLSpeakerEmbedder
        var separator: CoreMLOverlapSeparator?
    }

    private struct State {
        var directory: URL
        var isPinned: Bool
        var status: VoiceIsolationBundleStatus
        /// The pinned download claims to be complete but lacks a model: it is verified, to be discarded, on load.
        var checkPinned = false
        var cohort: [[Float]] = []
        var models: Models?
        var loading: Task<Void, Never>?
        /// Bumped by every `reload`; a load whose generation has passed changes nothing.
        var generation = 0
        var warming: (id: Int, task: Task<Void, Never>)?
        var warmings = 0
    }

    private let appModelsDirectory: URL
    private let bundleResourcesDirectory: URL?
    private let environment: [String: String]
    private let quickPinnedDirectory: (@Sendable () -> URL?)?
    private let verifyPinnedDirectory: (@Sendable () -> URL?)?
    private let onCohortReloaded: (@Sendable ([[Float]]) -> Void)?
    private let onPinnedBundleCorrupt: (@Sendable () -> Void)?
    private let state: Mutex<State>
    /// The generation whose cohort was last reported, so an older one never follows a newer one.
    private let reportedCohort = Mutex(-1)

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
    /// Whether `warmOverlapSeparatorInBackground` is still at work.
    var isWarmingOverlapSeparator: Bool { state.withLock { $0.warming != nil } }

    /// Looks for the models again, drops what was loaded, and starts loading in the background when they are there.
    /// A cohort that is dropped without a new load to replace it is reported empty.
    public func reload() {
        var next = resolve()
        let (separator, cleared) = state.withLock { current -> (CoreMLOverlapSeparator?, Int?) in
            current.loading?.cancel()
            current.warming?.task.cancel()
            next.generation = current.generation + 1
            next.warmings = current.warmings
            let isReady = if case .ready = next.status { true } else { false }
            let cleared = !current.cohort.isEmpty && !isReady ? next.generation : nil
            defer { current = next }
            return (current.models?.separator, cleared)
        }
        if let separator { Task { await separator.evictNow() } }
        if let cleared { reportCohort([], generation: cleared) }
        _ = startLoading()
    }

    /// Waits for the models, through any `reload` that replaces the load under way, unless the caller is cancelled.
    public func prepareModels() async -> (segmenter: (any VoiceSegmenting)?, embedder: (any SpeakerEmbedding)?) {
        while !Task.isCancelled, let task = startLoading() { await task.value }
        let models = state.withLock { $0.models }
        return (models?.segmenter, models?.embedder)
    }

    public func warmOverlapSeparatorInBackground() {
        state.withLock { current in
            current.warming?.task.cancel()
            current.warmings += 1
            let id = current.warmings
            let task = Task.detached(priority: .utility) { [self] in
                _ = await prepareModels()
                let separator = state.withLock { $0.models?.separator }
                if !Task.isCancelled { await separator?.warmUp() }
                state.withLock { if $0.warming?.id == id { $0.warming = nil } }
            }
            current.warming = (id, task)
        }
    }

    /// Stops a warm-up that has not reached the separator and unloads it; one already loading is unloaded after.
    public func evictOverlapSeparatorNow() async {
        let separator = state.withLock { current in
            current.warming?.task.cancel()
            current.warming = nil
            return current.models?.separator
        }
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
        var checkPinned = false
        if let override = environment[Self.environmentKey], !override.isEmpty,
           manager.fileExists(atPath: override, isDirectory: &isDirectory), isDirectory.boolValue {
            directory = URL(fileURLWithPath: override, isDirectory: true)
        } else {
            let bundled = bundleResourcesDirectory?.appendingPathComponent("VoiceIsolationModels", isDirectory: true)
            directory = [pinned, appModelsDirectory, bundled].compactMap { $0 }.first(where: holdsModels)
                ?? appModelsDirectory
            checkPinned = verifyPinnedDirectory != nil && pinned.map { !holdsModels($0) } ?? false
        }
        guard holdsModels(directory) else {
            return State(directory: directory, isPinned: false, status: .modelsMissing(directory: directory),
                         checkPinned: checkPinned)
        }
        let overlap = manager.fileExists(atPath: directory.appendingPathComponent(Self.separatorFile).path)
        return State(directory: directory, isPinned: pinned?.standardizedFileURL == directory.standardizedFileURL,
                     status: .ready(overlapAvailable: overlap), checkPinned: checkPinned)
    }

    /// The background load in progress, started if there is something to load or a pinned download to check;
    /// nil when there is none.
    private func startLoading() -> Task<Void, Never>? {
        state.withLock { current in
            if let loading = current.loading { return loading }
            let isReady = if case .ready = current.status { true } else { false }
            guard current.models == nil, isReady || current.checkPinned else { return nil }
            let generation = current.generation
            let task = Task.detached(priority: .userInitiated) { [self] in
                await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
                    Self.loadQueue.async {
                        self.load(generation: generation)
                        done.resume()
                    }
                }
            }
            current.loading = task
            return task
        }
    }

    /// Blocks on hashing and Core ML: runs on `loadQueue` only.
    private func load(generation: Int) {
        let job = state.withLock { current in
            current.generation == generation
                ? (directory: current.directory, isPinned: current.isPinned, status: current.status,
                   checkPinned: current.checkPinned) : nil
        }
        guard let job else { return }
        if job.checkPinned {
            let verified = verifyPinnedDirectory?()
            guard commit(generation, finished: false, { $0.checkPinned = false }) else { return }
            if verified == nil { reportCorrupt() }
        }
        guard case .ready(let overlap) = job.status else {
            _ = commit(generation) { _ in }
            return
        }
        // A pinned download is used only once every file in it matches its manifest.
        if job.isPinned, let verify = verifyPinnedDirectory,
           verify()?.standardizedFileURL != job.directory.standardizedFileURL {
            // Nothing of this folder was read, so no cohort from it was reported.
            let applied = commit(generation) {
                $0.directory = self.appModelsDirectory
                $0.isPinned = false
                $0.cohort = []
                $0.status = .modelsMissing(directory: self.appModelsDirectory)
            }
            if applied { reportCorrupt() }
            return
        }
        do {
            let cohort = try loadASNormCohort(from: job.directory)
            guard commit(generation, finished: false, { $0.cohort = cohort }) else { return }
            reportCohort(cohort, generation: generation)
            let directory = job.directory
            let models = Models(
                segmenter: try CoreMLSegmenter(modelURL: directory.appendingPathComponent(Self.segmenterFile)),
                embedder: try CoreMLSpeakerEmbedder(modelURL: directory.appendingPathComponent(Self.embedderFile)),
                separator: overlap
                    ? CoreMLOverlapSeparator(modelURL: directory.appendingPathComponent(Self.separatorFile)) : nil)
            _ = commit(generation) { $0.models = models }
        } catch {
            var message = "The voice isolation models could not be loaded."
            if case .inferenceFailed(let reason) = error as? VoiceIsolationError { message = reason }
            if commit(generation, { $0.status = .failed(message) }) { Diagnostics.record("voiceIsolation.loadFailed") }
        }
    }

    private func reportCorrupt() {
        Diagnostics.record("voiceIsolation.bundleCorrupt")
        onPinnedBundleCorrupt?()
    }

    /// Reports `cohort` unless `reload` has moved past `generation` or a later generation's cohort was reported. The
    /// callback runs under `reportedCohort`, so reports arrive in order; it must not call `reload`.
    private func reportCohort(_ cohort: [[Float]], generation: Int) {
        reportedCohort.withLock { last in
            guard generation > last, state.withLock({ $0.generation == generation }) else { return }
            last = generation
            onCohortReloaded?(cohort)
        }
    }

    /// Applies what the load found unless `reload` has replaced it since; returns whether it was applied.
    private func commit(_ generation: Int, finished: Bool = true, _ change: (inout State) -> Void) -> Bool {
        state.withLock { current in
            guard current.generation == generation else { return false }
            change(&current)
            if finished { current.loading = nil }
            return true
        }
    }
}
