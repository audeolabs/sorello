import DictationCore
import DictionaryKit
import Foundation
import Synchronization

/// Loads the model on the engine's executor, or says why it cannot.
typealias ModelLoader = @Sendable () throws(EngineFailure) -> any SpeechModel
/// Looks for the model on the engine's executor, each time it is asked to prepare: how to load it, or nil when it is
/// not on this Mac.
typealias ModelLocator = @Sendable () -> ModelLoader?

/// Turns speech into text with the pinned model (ARCHITECTURE.md, sections 4 and 5).
///
/// The engine is an actor with its own serial executor, a dispatch queue, so blocking Core ML and Accelerate calls
/// never occupy the cooperative thread pool. Model loading, warm-up, every prediction and every decode run there, one
/// at a time. Streams are objects of their own with a synchronized ingress in front of that executor, so opening one,
/// appending to it and cancelling it never wait for the model.
///
/// For correction suggestions the engine keeps, in memory only, what it needs to decode one dictation again: the
/// most recent recording that asked for it. Opening a newer recording, `discardCorrection()` and the watch ending
/// release it, and a late result from an older recording never replaces a newer one's.
public actor SpeechEngine: SpeechTranscribing {
    /// Retained audio over this size is not kept; the dictation is still transcribed.
    static let retainedBytesLimit = 16 << 20

    private let queue = DispatchSerialQueue(label: "sorello.speech", qos: .userInitiated)
    /// Where the encoder runs, chosen when the engine was made. The General screen says which one this Mac uses.
    public nonisolated let compute: SpeechCompute
    private let locate: ModelLocator
    private let dictionary: @Sendable (String?) -> DictionarySnapshot
    private let retainedLifetime: TimeInterval
    private let beforeDelivery: (@Sendable (UInt64) -> Void)?
    private let readinessHub: ReadinessHub
    nonisolated let preparation = Preparation()
    private let gate = RetentionGate()
    private let checks = CheckRegistry()

    private var model: (any SpeechModel)?
    private var graphs = BiasGraphCache()
    private var work: [UInt64: StreamWork] = [:]
    private var retained: RetainedCorrection?
    private var expiry: Task<Void, Never>?

    public nonisolated var unownedExecutor: UnownedSerialExecutor { queue.asUnownedSerialExecutor() }

    /// The engine the app uses (ARCHITECTURE.md, section 5, "Getting the model"). Each time it is asked to prepare it
    /// looks for `model`'s build: in the store, then in the app when the app carries it, which is copied to the store
    /// once. Until it finds it, the engine is `failed(.modelMissing)`, so it becomes ready without a relaunch once a
    /// download has put the model in the store.
    /// - `compute`: where the encoder runs. The default reads this Mac's hardware, once, now; the verification tools
    ///   pass `.cpu` to prove the fallback on a Mac that has a Neural Engine.
    /// - `dictionary`: the words for a dictation into an app (nil: no app), read once when its stream opens.
    public init(model: PinnedModel, compute: SpeechCompute = .forThisMac(),
                dictionary: @escaping @Sendable (String?) -> DictionarySnapshot) {
        self.init(locate: Self.locator(model, compute: compute), present: model.isOnThisMac, compute: compute,
                  dictionary: dictionary)
    }

    /// An engine for `model` that only reads where it is kept, as the `sorello` command's does (ARCHITECTURE.md,
    /// section 10, "The command"): the store's complete copy, else the app's own copy loaded in place. It never makes,
    /// installs, collects or removes anything in the store, not even a copy that will not load.
    public init(readingOnly model: PinnedModel, compute: SpeechCompute = .forThisMac(),
                dictionary: @escaping @Sendable (String?) -> DictionarySnapshot) {
        self.init(locate: Self.readingLocator(model, compute: compute), present: model.isOnThisMac, compute: compute,
                  dictionary: dictionary)
    }

    /// An engine for a model bundle given directly, as `sorello-transcribe --model` gives one.
    /// - `modelDirectory`: the bundle; nil gives the engine nowhere to look, so it stays `failed(.modelMissing)`.
    /// - `storeDirectory`: where the stable copy of the bundle is kept, so the Neural Engine's compiled model survives
    ///   a rebuild; nil loads straight from `modelDirectory`. The CPU fallback loads the same copy, so both paths
    ///   check the same files and share one store.
    public init(modelDirectory: URL?, storeDirectory: URL?, compute: SpeechCompute = .forThisMac(),
                dictionary: @escaping @Sendable (String?) -> DictionarySnapshot) {
        self.init(modelDirectory: modelDirectory, storeDirectory: storeDirectory, compute: compute,
                  verification: .everyFile, dictionary: dictionary)
    }

    #if os(iOS)
    /// An engine for the model the iPhone app carries in its own bundle (ARCHITECTURE.md, section 13), loaded where it
    /// lies, with no store. The bundle is code-signed and read-only, and the build checked the model's files before
    /// signing it, so they are not hashed again each time the model loads (`ModelVerification.signedAppBundle`). From
    /// an app extension, the app is the one that holds it. A directory outside the app is checked in full, as on the
    /// Mac, and so is every bundle when the iPhone app runs on a Mac.
    public init(carriedModel directory: URL, compute: SpeechCompute,
                dictionary: @escaping @Sendable (String?) -> DictionarySnapshot) {
        let verification = ProcessInfo.processInfo.isiOSAppOnMac
            ? ModelVerification.everyFile : .forCarriedModel(directory, mainBundle: Bundle.main.bundleURL)
        self.init(modelDirectory: directory, storeDirectory: nil, compute: compute, verification: verification,
                  dictionary: dictionary)
    }
    #endif

    /// `init(modelDirectory:storeDirectory:compute:dictionary:)` with the bundle checked as `verification` says. A
    /// store is written to, so its copy is always checked in full, whatever `verification` says.
    init(modelDirectory: URL?, storeDirectory: URL?, compute: SpeechCompute, verification: ModelVerification,
         dictionary: @escaping @Sendable (String?) -> DictionarySnapshot) {
        let loader = modelDirectory.map { bundle in
            Self.loader(bundle: bundle, store: storeDirectory.map { ModelStore(root: $0) }, compute: compute,
                        verification: storeDirectory == nil ? verification : .everyFile)
        }
        self.init(loader: loader, compute: compute, dictionary: dictionary)
    }

    /// An engine whose model is always `loader`, or never there when it is nil.
    init(loader: ModelLoader?, compute: SpeechCompute = .neuralEngine,
         dictionary: @escaping @Sendable (String?) -> DictionarySnapshot,
         retainedLifetime: TimeInterval = 90, beforeDelivery: (@Sendable (UInt64) -> Void)? = nil) {
        self.init(locate: { loader }, present: loader != nil, compute: compute, dictionary: dictionary,
                  retainedLifetime: retainedLifetime, beforeDelivery: beforeDelivery)
    }

    /// `present` says whether the model looks to be there now, which decides the first readiness: `preparing`, or
    /// `failed(.modelMissing)`. `beforeDelivery` runs on the engine's executor after a stream's result is made and
    /// before it is handed over, so tests can land a cancel there.
    init(locate: @escaping ModelLocator, present: Bool, compute: SpeechCompute = .neuralEngine,
         dictionary: @escaping @Sendable (String?) -> DictionarySnapshot,
         retainedLifetime: TimeInterval = 90, beforeDelivery: (@Sendable (UInt64) -> Void)? = nil) {
        self.compute = compute
        self.beforeDelivery = beforeDelivery
        self.locate = locate
        self.dictionary = dictionary
        self.retainedLifetime = retainedLifetime
        readinessHub = ReadinessHub(present ? .preparing : .failed(.modelMissing))
    }

    /// Where `model` is, looked for afresh each time: the store's complete copy, else the app's own copy installed
    /// into the store (or loaded in place when the store cannot take it), else nothing.
    static func locator(_ model: PinnedModel, compute: SpeechCompute) -> ModelLocator {
        let store = ModelStore(root: model.storeDirectory)
        return { () -> ModelLoader? in
            guard let identity = model.build?.manifestSHA256 else { return nil }
            let carried = model.carriedDirectory
            if let stored = store.stored(identity) {
                return storedLoader(stored, store: store, carried: carried, compute: compute)
            }
            guard let carried else { return nil }
            if let installed = store.install(bundle: carried, as: identity) {
                return storedLoader(installed, store: store, carried: carried, compute: compute)
            }
            return { () throws(EngineFailure) -> any SpeechModel in try load(carried, compute: compute) }
        }
    }

    /// Where `model` is, as `locator` finds it but only reading the store: a copy that will not load is left where it
    /// is, and the app's own copy, when there is one, is loaded in place instead.
    static func readingLocator(_ model: PinnedModel, compute: SpeechCompute) -> ModelLocator {
        let store = ModelStore(root: model.storeDirectory)
        return { () -> ModelLoader? in
            guard let identity = model.build?.manifestSHA256 else { return nil }
            let carried = model.carriedDirectory
            guard let stored = store.storedWithoutChanging(identity) else {
                guard let carried else { return nil }
                return { () throws(EngineFailure) -> any SpeechModel in try load(carried, compute: compute) }
            }
            return { () throws(EngineFailure) -> any SpeechModel in
                do throws(EngineFailure) {
                    return try load(stored, compute: compute)
                } catch {
                    guard let carried else { throw error }
                    return try load(carried, compute: compute)
                }
            }
        }
    }

    /// Loads the store's copy. Files that do not match the manifest are removed with the copy; then the app's own
    /// copy is loaded in place if it has one, and otherwise the model is missing again, so it can be downloaded
    /// again. A copy whose files are right but which Core ML will not load is kept and reported, unless the app's
    /// own copy can stand in for it.
    private static func storedLoader(_ directory: URL, store: ModelStore, carried: URL?,
                                     compute: SpeechCompute) -> ModelLoader {
        { () throws(EngineFailure) -> any SpeechModel in
            let model: CoreMLSpeechModel
            do {
                model = try CoreMLSpeechModel(directory: directory, compute: compute)
            } catch {
                store.discard(directory)
                guard let carried else { throw .modelMissing }
                store.disable()
                return try load(carried, compute: compute)
            }
            do throws(EngineFailure) {
                try model.prepare()
                return model
            } catch {
                guard let carried else { throw error }
                store.disable()
                store.discard(directory)
                return try load(carried, compute: compute)
            }
        }
    }

    /// The model at `directory`, verified and warmed.
    private static func load(_ directory: URL, compute: SpeechCompute) throws(EngineFailure) -> any SpeechModel {
        let model = try CoreMLSpeechModel(directory: directory, compute: compute)
        try model.prepare()
        return model
    }

    /// A model bundle given directly, on `compute`, from the store's stable copy when there is one. `verification`
    /// applies to the bundle loaded in place; the store's copy is always checked in full.
    private static func loader(bundle: URL, store: ModelStore?, compute: SpeechCompute,
                               verification: ModelVerification) -> ModelLoader {
        { () throws(EngineFailure) -> any SpeechModel in
            guard let store else {
                let model = try CoreMLSpeechModel(directory: bundle, compute: compute, verification: verification)
                try model.prepare()
                return model
            }
            do {
                return try store.open(bundle: bundle, make: { try CoreMLSpeechModel(directory: $0, compute: compute) },
                                      prepare: { try $0.prepare() })
            } catch let failure as EngineFailure {
                throw failure
            } catch {
                throw .loadFailed
            }
        }
    }

    // MARK: - Readiness

    /// Loads and warms the model, or tries again after a failure. Returns when the engine is ready or has failed.
    /// Concurrent calls share one attempt: a call joins the attempt in progress the moment it is made, even while
    /// the engine's executor is busy loading, and only a call made after an attempt has ended starts a new one.
    public nonisolated func prepare() async {
        _ = await joinPreparation(retryAfterFailure: true)
    }

    /// Joins the attempt in progress, or starts one, and returns how that attempt ended. Without
    /// `retryAfterFailure`, a failed last attempt is returned as it is instead of starting a new one.
    private nonisolated func joinPreparation(retryAfterFailure: Bool) async -> EngineReadiness {
        await withCheckedContinuation { (continuation: CheckedContinuation<EngineReadiness, Never>) in
            switch preparation.join(continuation, retryAfterFailure: retryAfterFailure) {
            case .done(let outcome):
                continuation.resume(returning: outcome)
            case .joined:
                break
            case .started:
                // An engine without its model says it is preparing only once it has found the model.
                if readinessHub.current != .failed(.modelMissing) { readinessHub.publish(.preparing) }
                Task { await self.runPreparation() }
            }
        }
    }

    /// The current readiness, then every change, for each caller separately.
    public nonisolated func readiness() -> AsyncStream<EngineReadiness> { readinessHub.subscribe() }

    private func runPreparation() {
        let started = ContinuousClock.now
        let outcome: EngineReadiness
        if let loader = locate() {
            readinessHub.publish(.preparing)
            do {
                model = try loader()
                Self.record("speech.prepared", ["seconds": Self.seconds(since: started)])
                outcome = .ready
            } catch {
                Self.record("speech.preparationFailed", ["seconds": Self.seconds(since: started)])
                outcome = .failed(error)
            }
        } else {
            Self.record("speech.modelMissing")
            outcome = .failed(.modelMissing)
        }
        readinessHub.publish(outcome)
        for waiter in preparation.finish(outcome) { waiter.resume(returning: outcome) }
    }

    /// The model, once preparation has succeeded. Waits behind an attempt in progress and starts one if none was
    /// ever made; after a failed attempt it throws until `prepare` is called again. A caller that waited for an
    /// attempt gets that attempt's outcome, even if a retry has started since.
    private func readyModel() async throws(SpeechFailure) -> any SpeechModel {
        if let model { return model }
        // One step decides whether to wait, start the first attempt, or report the last failure, so a stream never
        // starts a new attempt after one has failed.
        if case .failed(let failure) = await joinPreparation(retryAfterFailure: false) {
            throw .engineUnavailable(failure)
        }
        // A successful attempt sets the model before it resumes anyone.
        guard let model else { throw .failed }
        return model
    }

    // MARK: - Streams

    /// Opens a stream for one dictation, taking the dictionary snapshot for its app now. Starting a recording
    /// releases the audio kept for an older dictation's correction and stops its check.
    public nonisolated func openStream(_ options: SpeechStreamOptions) -> any SpeechStreaming {
        makeStream(options, recording: true)
    }

    /// Transcribes a whole recording, as a Run Log retry does: with the dictionary's words that apply everywhere
    /// unless `appBundleID` says otherwise, and keeping nothing for corrections. Waits for preparation like a stream.
    public nonisolated func transcribe(_ samples: [Float], appBundleID: String? = nil) async throws(SpeechFailure) -> String {
        let stream = makeStream(SpeechStreamOptions(appBundleID: appBundleID), recording: false)
        stream.append(samples)
        do {
            return try await stream.finish().text
        } catch let failure as SpeechFailure {
            throw failure
        } catch {
            throw .failed
        }
    }

    private nonisolated func makeStream(_ options: SpeechStreamOptions, recording: Bool) -> SpeechStream {
        let id = gate.open(recording: recording)
        if recording {
            checks.cancelCurrent()
            Task { await self.dropStaleRetention() }
        }
        return SpeechStream(id: id, engine: self, snapshot: dictionary(options.appBundleID),
                            retainsAudio: options.retainForCorrection, reportsProgress: options.reportsProgress,
                            boundsLeadingSilence: options.boundsLeadingSilence)
    }

    /// Returns once the model work running now has ended. A stream cancelled before this is called, and one whose
    /// `finish` has returned, does no model work after it returns. The iPhone app lets the engine go when nothing uses
    /// it and never holds two models at once (ARCHITECTURE.md, section 13), so it waits for this before it counts a
    /// stream as ended. The engine's work all runs on its one serial queue, so whatever runs there now ends before
    /// this does.
    public nonisolated func waitUntilModelWorkEnds() async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            queue.async { continuation.resume() }
        }
    }

    /// Stops a running correction check, so finishing a dictation never waits behind one.
    nonisolated func cancelChecks() { checks.cancelCurrent() }

    // MARK: - Files

    /// Transcribes an audio or video file (ARCHITECTURE.md, section 5, "Transcribing a file") as a Run Log retry
    /// transcribes a recording: with the dictionary's words that apply everywhere, casing restored, and nothing kept
    /// for corrections. The same audio gives the same text either way.
    ///
    /// The file is opened first, so one that cannot be opened or read fails at once, before any wait for the model.
    /// Then it waits for preparation like a stream, reporting `preparingModel` while it does, without starting a new
    /// attempt after one has failed. The engine reads the file on its executor, a piece at a time, and reads the next
    /// piece only once the last has gone into the chunker, so however long the file only about one chunk is held.
    /// Between chunks the engine works through whatever else is waiting for it, so a dictation waits for the chunk in
    /// progress, never for the whole file. Cancelling the calling task stops it before the next piece or chunk, or
    /// inside a model call, and gives no text.
    /// - `progress`: called on the calling task or the engine's executor, and never after this returns.
    public nonisolated func transcribe(file: URL, progress: @escaping @Sendable (FileSpeechProgress) -> Void)
        async throws(FileSpeechFailure) -> String {
        do {
            _ = try AudioFileSource(contentsOf: file)
        } catch {
            throw error == .cannotOpen ? .cannotOpen : .unreadable
        }
        return try await transcribe(open: { () throws(AudioFileFailure) -> any AudioPieceSource in
            try AudioFileSource(contentsOf: file)
        }, progress: progress)
    }

    /// Transcribes the audio of the source `open` makes, as `transcribe(file:progress:)` does a file's. `open` runs on
    /// the engine's executor, which then reads the source.
    nonisolated func transcribe(open: @escaping AudioSourceOpener,
                                progress: @escaping @Sendable (FileSpeechProgress) -> Void)
        async throws(FileSpeechFailure) -> String {
        guard !Task.isCancelled else { throw .cancelled }
        // The dictionary as it is when the file starts, as the text rules are: an edit made while the model prepares
        // is not used for this file.
        let snapshot = dictionary(nil)
        try await waitForModel(progress: progress)
        return try await pull(open, snapshot: snapshot, progress: progress)
    }

    /// Returns once preparation has succeeded, as a file waits for it: without starting a new attempt after one has
    /// failed, and at once when the calling task is cancelled.
    private nonisolated func waitForModel(progress: @Sendable (FileSpeechProgress) -> Void) async throws(FileSpeechFailure) {
        switch preparation.outcome {
        case .ready?:
            break
        case .failed(let failure)?:
            throw .engineUnavailable(failure)
        case .preparing?, nil:
            progress(.preparingModel)
            guard let readiness = await preparationOutcome() else { throw .cancelled }
            if case .failed(let failure) = readiness { throw .engineUnavailable(failure) }
        }
    }

    /// A file's words, each with the time it starts in the file (ARCHITECTURE.md, section 14, "The note"): a screen
    /// note's narration. The file is opened, waits for the model and is read as `transcribe(file:progress:)` does,
    /// with the dictionary's words that apply everywhere, but its silence is not compacted, so each word's time is its
    /// time in the file. The words get the dictionary's casing.
    public nonisolated func transcribeWords(file: URL) async throws(FileSpeechFailure) -> [TimedWord] {
        do {
            _ = try AudioFileSource(contentsOf: file)
        } catch {
            throw error == .cannotOpen ? .cannotOpen : .unreadable
        }
        return try await transcribeWords(open: { () throws(AudioFileFailure) -> any AudioPieceSource in
            try AudioFileSource(contentsOf: file)
        })
    }

    /// The words of the audio `open` makes, as `transcribeWords(file:)` gives a file's.
    nonisolated func transcribeWords(open: @escaping AudioSourceOpener) async throws(FileSpeechFailure) -> [TimedWord] {
        guard !Task.isCancelled else { throw .cancelled }
        let snapshot = dictionary(nil)
        try await waitForModel(progress: { _ in })
        return try await pullWords(open, snapshot: snapshot)
    }

    /// How the preparation in progress ends, starting the first attempt if none was ever made, or nil as soon as the
    /// calling task is cancelled: the first preparation on a Mac can take minutes, and a file waiting for it must be
    /// able to give up at once.
    private nonisolated func preparationOutcome() async -> EngineReadiness? {
        let outcome = ResumeOnce<EngineReadiness>()
        return await withTaskCancellationHandler {
            await withCheckedContinuation { (continuation: CheckedContinuation<EngineReadiness?, Never>) in
                outcome.wait(continuation)
                guard !Task.isCancelled else { return }
                Task { outcome.resume(await self.joinPreparation(retryAfterFailure: false)) }
            }
        } onCancel: {
            outcome.resume(nil)
        }
    }

    /// Reads the source `open` makes into one recording's chunker, a piece at a time, and transcribes each chunk as
    /// it fills.
    ///
    /// Before any speech the chunker's silence compactor holds back what it has heard, since a recording with no
    /// speech at all is heard unchanged. A file can be any length, so here it holds at most one chunk of that silence
    /// and drops the rest, which changes nothing once speech comes. If none ever does, the file is read a second
    /// time without compaction, which is how a recording with no speech is heard, so the text is still the same.
    private func pull(_ open: AudioSourceOpener, snapshot: DictionarySnapshot,
                      progress: @escaping @Sendable (FileSpeechProgress) -> Void) async throws(FileSpeechFailure) -> String {
        // A file waits here only after preparation has succeeded, which sets the model before it resumes anyone.
        guard let model else { throw .failed }
        let prepared = graphs.cached(for: snapshot, encoder: model.encoder)
        let check: () throws -> Void = { if Task.isCancelled { throw TranscriptionError.cancelled } }
        do {
            let source = try open()
            let length = max(source.length, 0)
            var work = StreamWork(id: 0, snapshot: snapshot, prepared: prepared, retainsAudio: false)
            var dropped = false
            progress(.transcribing(read: 0, length: length))
            var raw = try await read(source, into: work, model: model, check: check) {
                progress(.transcribing(read: min(max(source.position, 0), length), length: length))
                dropped = work.transcription.dropLeadingSilence(beyond: SpeechCore.chunkSamples) || dropped
            }
            if dropped && !work.transcription.heardSpeech {
                work = StreamWork(id: 0, snapshot: snapshot, prepared: prepared, retainsAudio: false)
                work.transcription = .uncompacted()
                raw = try await read(open(), into: work, model: model, check: check) {}
            }
            progress(.transcribing(read: length, length: length))
            return prepared.restorer.apply(raw)
        } catch {
            throw Self.fileFailure(error)
        }
    }

    /// Reads the source `open` makes into chunks that are not compacted, and returns its words with their times.
    private func pullWords(_ open: AudioSourceOpener, snapshot: DictionarySnapshot) async throws(FileSpeechFailure)
        -> [TimedWord] {
        guard let model else { throw .failed }
        let prepared = graphs.cached(for: snapshot, encoder: model.encoder)
        let check: () throws -> Void = { if Task.isCancelled { throw TranscriptionError.cancelled } }
        do {
            let work = StreamWork(id: 0, snapshot: snapshot, prepared: prepared, retainsAudio: false)
            work.transcription = .uncompacted()
            _ = try await read(open(), into: work, model: model, check: check) {}
            let heard = work.transcription.words
            // The transcript is written over the whole of it, so an entry of several words is found across them; each
            // word keeps its time, so the words are taken only while each written word stands where one was heard.
            // Casing never moves them; a spelling written as another number of words can ("so rello" for "Sorello"),
            // and then the words get the dictionary's casing alone.
            let joined = heard.map(\.text).joined(separator: " ")
            func words(_ text: String?) -> [String]? {
                guard let words = text?.split(separator: " ").map(String.init) else { return nil }
                return words.count == heard.count ? words : nil
            }
            let texts = words(prepared.restorer.applyWordForWord(joined))
                ?? words(prepared.restorer.casing.apply(joined)) ?? heard.map(\.text)
            return zip(heard, texts).map { word, text in
                TimedWord(text: text, time: Double(word.start) / Double(SpeechCore.sampleRate))
            }
        } catch {
            throw Self.fileFailure(error)
        }
    }

    /// Reads `source` to its end into `work`'s chunker, transcribing each chunk as it fills, and returns the text.
    /// `afterPiece` runs each time a piece has gone in. The engine gives way after each chunk, the last two included,
    /// and after each chunk's worth of audio read, which a long silence before the first speech reads without cutting
    /// a chunk.
    private func read(_ source: any AudioPieceSource, into work: StreamWork, model: any SpeechModel,
                      check: () throws -> Void, afterPiece: () -> Void) async throws -> String {
        var unbroken = 0
        while true {
            try check()
            guard let piece = try source.next() else { break }
            var chunks = 0
            try work.transcription.append(piece) { window in
                chunks += 1
                return try Self.transcribe(window, work: work, model: model, gate: nil, check: check)
            }
            afterPiece()
            unbroken += piece.count
            if chunks > 0 || unbroken >= SpeechCore.chunkSamples {
                unbroken = 0
                await giveWay()
            }
        }
        try check()
        // What the compactor still holds can complete a chunk before the last partial one.
        var chunks = 0
        try work.transcription.endCompaction { window in
            chunks += 1
            return try Self.transcribe(window, work: work, model: model, gate: nil, check: check)
        }
        if chunks > 0 { await giveWay() }
        try check()
        let text = try work.transcription.finish {
            try Self.transcribe($0, work: work, model: model, gate: nil, check: check)
        }
        try check()
        return text
    }

    /// Lets every job already waiting for the engine run before this task goes on, whatever their priority. The task
    /// waits for a turn on the engine's queue, which comes only after the engine has worked through what was waiting.
    private func giveWay() async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            queue.async { continuation.resume() }
        }
    }

    private static func fileFailure(_ error: any Error) -> FileSpeechFailure {
        if let failure = error as? AudioFileFailure { return failure == .cannotOpen ? .cannotOpen : .unreadable }
        if error as? TranscriptionError == .cancelled { return .cancelled }
        return .failed
    }

    /// Transcribes what a stream has been handed so far, while the user is still speaking.
    func drain(_ stream: SpeechStream) async {
        let model: any SpeechModel
        do {
            model = try await readyModel()
        } catch {
            // This audio will never be transcribed, so the stream can never succeed, even if a retry readies the
            // model before it finishes: finishing reports why.
            stream.fail(error)
            return
        }
        // A finishing stream's remaining audio is completed by `complete`.
        guard !stream.isCancelled, !stream.isFinishing else { return }
        let work = self.work(for: stream, model: model)
        let samples = stream.takeInbox()
        guard !samples.isEmpty, work.failure == nil else { return }
        let check = stream.cancellationCheck, gate = self.gate
        do {
            try work.transcription.append(samples, transcribe: {
                try Self.transcribe($0, work: work, model: model, gate: gate, check: check)
            }, chunked: Self.reporter(work, stream))
            Self.boundLeadingSilence(work)
        } catch {
            work.failure = Self.failure(error)
            stream.endProgress()
        }
    }

    /// For a stream that asked, lets go of the silence held before any speech once it passes one chunk, as a file's
    /// is (ARCHITECTURE.md, section 5). Unlike a file, a stream cannot be read again, so one with no speech at all
    /// gives the model only what is still held.
    private static func boundLeadingSilence(_ work: StreamWork) {
        if work.boundsLeadingSilence { _ = work.transcription.dropLeadingSilence(beyond: SpeechCore.chunkSamples) }
    }

    /// Reports each chunk to the stream's owner, when the owner asked; nil otherwise, so a stream without a feed does
    /// no work for one.
    private static func reporter(_ work: StreamWork, _ stream: SpeechStream) -> ChunkedTranscription.Chunked? {
        guard work.feed != nil else { return nil }
        return { transcript, next in
            if let progress = work.feed?.report(transcript, next: next) { stream.report(progress) }
        }
    }

    /// Finishes a stream and hands its waiting `finish` the result, unless it was cancelled meanwhile; then what the
    /// result retained is released, because nobody will ever see it.
    func complete(_ stream: SpeechStream) async {
        let outcome: Result<SpeechResult, SpeechFailure>
        var last: SpeechProgress?
        do throws(SpeechFailure) {
            let finished = try await finishWork(stream)
            outcome = .success(finished.result)
            last = finished.last
        } catch {
            outcome = .failure(error)
        }
        work[stream.id] = nil
        beforeDelivery?(stream.id)
        if !stream.deliver(outcome, last: last), case .success(let result) = outcome, let id = result.correctionID {
            release(id)
        }
    }

    /// A cancelled stream's partial work is dropped.
    func forget(_ id: UInt64) {
        work[id] = nil
    }

    /// The stream's result, and its last report when the owner asked for progress.
    private func finishWork(_ stream: SpeechStream) async throws(SpeechFailure)
        -> (result: SpeechResult, last: SpeechProgress?) {
        if let failure = stream.failure { throw failure }
        let model = try await readyModel()
        guard !stream.isCancelled else { throw .cancelled }
        if let failure = stream.failure { throw failure }
        let work = self.work(for: stream, model: model)
        let samples = stream.takeInbox()
        if let failure = work.failure { throw failure }
        let check = stream.cancellationCheck, gate = self.gate
        let transcribe = { (window: AudioWindow) throws -> [HeardWord] in
            try Self.transcribe(window, work: work, model: model, gate: gate, check: check)
        }
        let report = Self.reporter(work, stream)
        do {
            if !samples.isEmpty {
                try work.transcription.append(samples, transcribe: transcribe, chunked: report)
                Self.boundLeadingSilence(work)
            }
            let raw = try work.transcription.finish(transcribe: transcribe, chunked: report)
            try check()
            let text = work.restorer.apply(raw)
            let last = work.feed?.last(work.transcription.words)
            return (SpeechResult(text: text, correctionID: retain(work, id: stream.id, model: model, base: text)), last)
        } catch {
            throw Self.failure(error)
        }
    }

    /// The stream's model-side state, made when the model first works on it: its bias graph is fixed then, from the
    /// snapshot taken when it opened.
    private func work(for stream: SpeechStream, model: any SpeechModel) -> StreamWork {
        if let existing = work[stream.id] { return existing }
        let snapshot = stream.snapshot
        let prepared = graphs.cached(for: snapshot, encoder: model.encoder)
        let created = StreamWork(id: stream.id, snapshot: snapshot, prepared: prepared, retainsAudio: stream.retainsAudio,
                                 reportsProgress: stream.progress != nil, boundsLeadingSilence: stream.boundsLeadingSilence)
        work[stream.id] = created
        return created
    }

    /// One chunk's words. With retention on, its projection is kept, until the dictation's projections pass the size
    /// limit or its retention is voided (a newer recording, a release); then nothing more is kept, but transcription
    /// goes on. A nil `gate` keeps everything, for find strength, which is not a recording.
    private static func transcribe(_ window: AudioWindow, work: StreamWork, model: any SpeechModel, gate: RetentionGate?,
                                   check: () throws -> Void) throws -> [HeardWord] {
        if work.retained != nil, let gate, !gate.allows(work.id) { work.retained = nil }
        let projection = try model.project(window.samples, check: check)
        work.retained?.chunks.append(RetainedChunk(range: window.range, projection: projection))
        work.retained?.bytes += projection?.bytes ?? 0
        if let bytes = work.retained?.bytes, bytes > retainedBytesLimit { work.retained = nil }
        guard let projection else { return [] }
        return try model.decode(projection, offset: window.start, bias: work.bias, check: check)
    }

    private static func failure(_ error: any Error) -> SpeechFailure {
        if let failure = error as? SpeechFailure { return failure }
        if error as? TranscriptionError == .cancelled { return .cancelled }
        return .failed
    }

    // MARK: - Corrections

    /// Keeps a finished dictation's audio for correction checks, if it asked, the audio fit, it has text, and no newer
    /// recording or release has happened since it opened. Returns the id the result carries.
    private func retain(_ work: StreamWork, id: UInt64, model: any SpeechModel, base: String) -> UInt64? {
        guard let audio = work.retained, !base.isEmpty, gate.allows(id) else { return nil }
        retained = RetainedCorrection(id: id, model: model, chunks: audio.chunks, snapshot: work.snapshot, base: base,
                                      deadline: Self.uptime() + retainedLifetime)
        expiry?.cancel()
        let lifetime = retainedLifetime
        expiry = Task {
            try? await Task.sleep(for: .seconds(lifetime))
            if !Task.isCancelled { self.release(id) }
        }
        return id
    }

    /// Registers a correction check now, cancelling any older one. Call it when the check is decided, so checks keep
    /// that order however late their work starts.
    public nonisolated func beginCorrectionCheck() -> CorrectionCheck { checks.begin() }

    /// Looks for a word to suggest from a correction the user made to a dictation (DESIGN §1.5 and §1.6), decoding
    /// that dictation's retained audio again with each candidate. Returns nil when there is none, and when the
    /// audio is no longer kept, a newer check was registered, a newer recording started, or the calling task was
    /// cancelled. With `isLast` (the watch has ended) the audio is released afterwards.
    public func suggestCorrection(typed: String, edited: String, correctionID: UInt64, ignore: Set<DictionaryKey>,
                                  isLast: Bool, check: CorrectionCheck) async -> DictionarySuggestion? {
        let token = check.token
        let gate = self.gate
        func cancelled() -> Bool {
            if Task.isCancelled { token.cancel() }
            return token.isCancelled || !gate.allows(correctionID)
        }
        guard !cancelled(), let session = liveSession(correctionID) else { return nil }
        let prepared = graphs.cached(for: session.snapshot, encoder: session.model.encoder)
        guard !cancelled() else { return nil }
        var decoder = CorrectionDecoder(session: session, base: prepared)
        let suggestion = DictionarySuggestionFinder.find(
            typed: typed, edited: edited, base: session.base, dictionary: session.snapshot.entries, ignore: ignore,
            encoder: session.model.encoder, exhausted: session.exhausted, now: { Self.uptime() }, isCancelled: cancelled,
            decode: { decoder.decode(adding: $0, isCancelled: cancelled) })
        let stopped = cancelled()
        // After the last check nothing else can use this dictation's audio.
        if isLast && !stopped { release(correctionID) }
        return stopped ? nil : suggestion
    }

    /// Checks a correction the user made to a dictation on the iPhone (DESIGN §4.2): §1.6 for the retained session
    /// `correctionID`, with the dictionary of its snapshot, no ignore list and no exhausted candidates. `unverified`
    /// when no session is kept for it, or when a newer recording, a release or the calling task's cancellation stops
    /// the check. The session is released afterwards, whatever the outcome; a newer one is never touched.
    public func verifyCorrection(typed: String, edited: String, correctionID: UInt64) async -> CorrectionVerification {
        let token = checks.begin().token
        let gate = self.gate
        func cancelled() -> Bool {
            if Task.isCancelled { token.cancel() }
            return token.isCancelled || !gate.allows(correctionID)
        }
        defer {
            gate.release(correctionID)
            release(correctionID)
        }
        guard !cancelled(), let session = liveSession(correctionID) else { return .unverified }
        let prepared = graphs.cached(for: session.snapshot, encoder: session.model.encoder)
        guard !cancelled() else { return .unverified }
        var decoder = CorrectionDecoder(session: session, base: prepared)
        let outcome = DictionarySuggestionFinder.verify(
            typed: typed, edited: edited, base: session.base, dictionary: session.snapshot.entries, ignore: [],
            encoder: session.model.encoder, now: { Self.uptime() }, isCancelled: cancelled,
            decode: { decoder.decode(adding: $0, isCancelled: cancelled) })
        return cancelled() ? .unverified : outcome
    }

    /// Re-decodes a retained session across candidates and strength steps, caching the base phrases and encoding each
    /// candidate once across all 7 strength steps while checking cancellation promptly. The transcript is written with
    /// the dictionary's own restorer unless the candidate, or the entry it replaces, carries case, or the entry it
    /// replaces has spellings; then with one made once for that candidate.
    private struct CorrectionDecoder {
        let session: RetainedCorrection
        let base: BiasGraphCache.Prepared
        /// Exact scalar sequence of the cached candidate's text: surfaces depend on casing, not just the folded key.
        private var cachedText: [Unicode.Scalar]?
        private var cachedSurfaces: [[Int]] = []
        private var cachedRestorer: TranscriptRestorer
        private var cachedBasePhrases: [(tokens: [Int], strength: Float)] = []

        init(session: RetainedCorrection, base: BiasGraphCache.Prepared) {
            self.session = session
            self.base = base
            cachedRestorer = base.restorer
        }

        mutating func decode(adding extra: DictionaryEntry, isCancelled: () -> Bool) -> String? {
            guard !isCancelled() else { return nil }
            let model = session.model
            let textScalars = Array(extra.text.unicodeScalars)
            if cachedText != textScalars {
                let surfaces = BiasGraph.encodedSurfaces(of: extra.text, encoder: model.encoder)
                guard !isCancelled() else { return nil }
                let filteredPhrases: [(tokens: [Int], strength: Float)]
                let others: [DictionaryEntry]
                let replaced = session.snapshot.entries.filter { $0.key == extra.key }
                if !replaced.isEmpty {
                    others = session.snapshot.entries.filter { $0.key != extra.key }
                    filteredPhrases = BiasGraph.phrases(entries: others, encoder: model.encoder)
                } else {
                    others = session.snapshot.entries
                    filteredPhrases = base.phrases
                }
                guard !isCancelled() else { return nil }
                // Entries without case restore nothing, so trading one for another leaves the dictionary's table; the
                // candidate has no spellings, so only an entry it replaces can take some away.
                let casingChanges = (replaced + [extra]).contains(where: CasingRestorer.carriesCase)
                let restorer = !casingChanges && replaced.allSatisfy(\.soundsLike.isEmpty) ? base.restorer
                    : TranscriptRestorer(entries: others + [extra],
                                         casing: casingChanges ? CasingRestorer.Table(entries: others + [extra])
                                             : base.restorer.casing)
                guard !isCancelled() else { return nil }
                cachedSurfaces = surfaces
                cachedBasePhrases = filteredPhrases
                cachedRestorer = restorer
                cachedText = textScalars
            }
            guard !isCancelled() else { return nil }
            var phrases = cachedBasePhrases
            phrases.reserveCapacity(cachedBasePhrases.count + cachedSurfaces.count)
            for tokens in cachedSurfaces { phrases.append((tokens: tokens, strength: extra.strength)) }
            guard let graph = BiasGraph.build(phrases: phrases), !isCancelled(),
                  let text = try? SpeechEngine.decode(session.chunks, model: model, bias: graph, check: {
                      if isCancelled() { throw TranscriptionError.cancelled }
                  }), !isCancelled() else {
                return nil
            }
            return cachedRestorer.apply(text)
        }
    }

    /// Releases the audio kept for any dictation and stops a running check: clearing the Run Log, turning suggestions
    /// off, or a dictionary change. A dictation still being transcribed keeps nothing either.
    public nonisolated func discardCorrection() {
        gate.releaseAll()
        checks.cancelCurrent()
        Task { await self.dropStaleRetention() }
    }

    /// Releases one dictation's audio, never a newer one's: the watch for it ended or found nothing to watch.
    public nonisolated func releaseCorrection(_ correctionID: UInt64) {
        gate.release(correctionID)
        Task { await self.release(correctionID) }
    }

    private func release(_ id: UInt64) {
        guard retained?.id == id else { return }
        retained = nil
        expiry?.cancel()
        expiry = nil
    }

    /// Frees what voided retention held: the finished dictation's audio, and what dictations still being
    /// transcribed had collected.
    private func dropStaleRetention() {
        if let id = retained?.id, !gate.allows(id) { release(id) }
        for (id, stream) in work where stream.retained != nil && !gate.allows(id) { stream.retained = nil }
    }

    /// The projections kept for corrections, finished or in progress, so tests can see that releasing frees them.
    func heldProjections() -> Int {
        let finished = retained?.chunks.count(where: { $0.projection != nil }) ?? 0
        return work.values.reduce(finished) { held, stream in
            held + (stream.retained?.chunks.count(where: { $0.projection != nil }) ?? 0)
        }
    }

    private func liveSession(_ id: UInt64) -> RetainedCorrection? {
        guard let session = retained, session.id == id, gate.allows(id) else { return nil }
        guard Self.uptime() < session.deadline else {
            release(id)
            return nil
        }
        return session
    }

    /// Re-decodes retained chunks exactly as they were transcribed, with a new bias.
    private static func decode(_ chunks: [RetainedChunk], model: any SpeechModel, bias: BiasGraph?,
                               check: () throws -> Void) throws -> String {
        var transcript = TranscriptAssembler()
        for chunk in chunks {
            let words = try chunk.projection.map {
                try model.decode($0, offset: chunk.range.lowerBound, bias: bias, check: check)
            } ?? []
            transcript.append(words, covering: chunk.range)
        }
        return transcript.text
    }

    // MARK: - Find strength

    /// "Find strength" (DESIGN, platform differences): transcribes `samples` with the dictionary for `appBundleID`
    /// minus `word`, then decodes the same audio again with `word` added at each verification strength until one is
    /// accepted. Audio and text stay in memory and are released when this returns. Throws `failed` when `word` is not
    /// a valid entry or the recording is too long to keep, and `cancelled` when the calling task is cancelled.
    public func probeStrength(samples: [Float], word: String,
                              appBundleID: String? = nil) async throws(SpeechFailure) -> StrengthProbe.Result {
        let model = try await readyModel()
        guard case .success(let entry) = DictionaryValidation.validate(text: word, strength: 1, encoder: model.encoder) else {
            throw .failed
        }
        let check: () throws -> Void = { if Task.isCancelled { throw TranscriptionError.cancelled } }
        let snapshot = dictionary(appBundleID)
        let hasWord = snapshot.entries.contains { $0.key == entry.key }
        let others = hasWord ? snapshot.entries.filter { $0.key != entry.key } : snapshot.entries
        let base = hasWord ? BiasGraphCache.Prepared(entries: others, encoder: model.encoder)
            : graphs.cached(for: snapshot, encoder: model.encoder)
        let work = StreamWork(id: 0, snapshot: DictionarySnapshot(revision: 0, entries: others),
                              prepared: base, retainsAudio: true)
        do {
            try work.transcription.append(samples) {
                try Self.transcribe($0, work: work, model: model, gate: nil, check: check)
            }
            let raw = try work.transcription.finish {
                try Self.transcribe($0, work: work, model: model, gate: nil, check: check)
            }
            guard let audio = work.retained else { throw SpeechFailure.failed }
            let baseText = base.restorer.apply(raw)
            let candidateSurfaces = BiasGraph.encodedSurfaces(of: entry.text, encoder: model.encoder)
            // Strength changes neither spellings nor casing, so one restorer serves every step. The word is boosted
            // alone, so only the other entries' spellings are written.
            let restorer = CasingRestorer.carriesCase(entry)
                ? TranscriptRestorer(entries: others, casing: CasingRestorer.Table(entries: others + [entry]))
                : base.restorer
            return try StrengthProbe.find(word: entry.text, base: baseText) { strength in
                try check()
                var phrases = base.phrases
                phrases.reserveCapacity(base.phrases.count + candidateSurfaces.count)
                for tokens in candidateSurfaces { phrases.append((tokens: tokens, strength: strength)) }
                guard let graph = BiasGraph.build(phrases: phrases) else {
                    throw SpeechFailure.failed
                }
                try check()
                return restorer.apply(try Self.decode(audio.chunks, model: model, bias: graph, check: check))
            }
        } catch {
            throw Self.failure(error)
        }
    }

    private static func uptime() -> TimeInterval { ProcessInfo.processInfo.systemUptime }

    /// Records one of the engine's events through `Diagnostics` (ARCHITECTURE.md, section 9), on the Mac only: the
    /// iPhone app writes no log at all (iOS/ARCHITECTURE.md, "Privacy and security invariants"), and the runtime it
    /// used before wrote none.
    private static func record(_ event: StaticString, _ values: KeyValuePairs<StaticString, Double> = [:]) {
        #if os(macOS)
        Diagnostics.record(event, values)
        #endif
    }

    private static func seconds(since start: ContinuousClock.Instant) -> Double {
        let elapsed = ContinuousClock.now - start
        return Double(elapsed.components.seconds) + Double(elapsed.components.attoseconds) / 1e18
    }
}

/// A registered correction check. Registering a newer one, starting a recording, finishing a dictation or
/// `discardCorrection()` cancels it.
public struct CorrectionCheck: Sendable {
    let token: CancellationToken

    public var isCancelled: Bool { token.isCancelled }
}

final class CancellationToken: Sendable {
    private let cancelled = Mutex(false)

    func cancel() { cancelled.withLock { $0 = true } }

    var isCancelled: Bool { cancelled.withLock { $0 } }
}

/// One correction check at a time; a newer one cancels the older.
final class CheckRegistry: Sendable {
    private let current = Mutex<CancellationToken?>(nil)

    func begin() -> CorrectionCheck {
        let token = CancellationToken()
        current.withLock { current in
            current?.cancel()
            current = token
        }
        return CorrectionCheck(token: token)
    }

    func cancelCurrent() {
        current.withLock { current in
            current?.cancel()
            current = nil
        }
    }
}

/// Which stream may keep audio for corrections, decided from any thread. Streams are numbered as they open; only the
/// newest recording may keep or use retained audio, and a release voids every stream opened before it.
final class RetentionGate: Sendable {
    private struct State {
        var next: UInt64 = 1
        var recording: UInt64 = 0
        var floor: UInt64 = 0
    }

    private let state = Mutex(State())

    func open(recording: Bool) -> UInt64 {
        state.withLock { state in
            let id = state.next
            state.next += 1
            if recording { state.recording = id }
            return id
        }
    }

    func allows(_ id: UInt64) -> Bool {
        state.withLock { $0.recording == id && id >= $0.floor }
    }

    func releaseAll() {
        state.withLock { $0.floor = $0.next }
    }

    /// Voids `id` and nothing newer.
    func release(_ id: UInt64) {
        state.withLock { $0.floor = max($0.floor, id &+ 1) }
    }
}

/// The state of preparation, decided under a lock so a caller joins the attempt in progress at once, even while
/// the engine's executor is busy loading the model.
final class Preparation: Sendable {
    enum Join: Equatable {
        /// No attempt runs, and the last one ended so; the caller resumes its waiter itself.
        case done(EngineReadiness)
        case joined
        case started
    }

    private struct State {
        /// nil before the first attempt ends, and while one is in progress.
        var outcome: EngineReadiness?
        var running = false
        var waiters: [CheckedContinuation<EngineReadiness, Never>] = []
    }

    private let state = Mutex(State())

    /// How many calls wait for the attempt in progress.
    var waiting: Int { state.withLock { $0.waiters.count } }

    /// How the last attempt ended, while none is in progress.
    var outcome: EngineReadiness? { state.withLock { $0.running ? nil : $0.outcome } }

    /// `done` when the model is ready, or when the last attempt failed and `retryAfterFailure` is false (the caller
    /// resumes `waiter` itself); otherwise `waiter` waits for the attempt in progress (`joined`), or for a new one the
    /// caller must start (`started`), and is resumed with how that attempt ended.
    func join(_ waiter: CheckedContinuation<EngineReadiness, Never>, retryAfterFailure: Bool) -> Join {
        state.withLock { state in
            if !state.running, let outcome = state.outcome {
                if outcome == .ready { return .done(.ready) }
                if !retryAfterFailure { return .done(outcome) }
            }
            state.waiters.append(waiter)
            if state.running { return .joined }
            state.running = true
            state.outcome = nil
            return .started
        }
    }

    /// Ends the attempt and hands back everyone waiting for it.
    func finish(_ outcome: EngineReadiness) -> [CheckedContinuation<EngineReadiness, Never>] {
        state.withLock { state in
            state.running = false
            state.outcome = outcome
            defer { state.waiters = [] }
            return state.waiters
        }
    }
}

/// The engine's readiness for every subscriber, each of which first hears the current value.
final class ReadinessHub: Sendable {
    private struct State {
        var current: EngineReadiness
        var subscribers: [UUID: AsyncStream<EngineReadiness>.Continuation] = [:]
    }

    private let state: Mutex<State>

    init(_ initial: EngineReadiness) {
        state = Mutex(State(current: initial))
    }

    /// The readiness last published.
    var current: EngineReadiness { state.withLock { $0.current } }

    func subscribe() -> AsyncStream<EngineReadiness> {
        let (stream, continuation) = AsyncStream<EngineReadiness>.makeStream()
        let id = UUID()
        state.withLock { state in
            continuation.yield(state.current)
            state.subscribers[id] = continuation
        }
        continuation.onTermination = { [weak self] _ in
            self?.state.withLock { _ = $0.subscribers.removeValue(forKey: id) }
        }
        return stream
    }

    /// Tells every subscriber, unless nothing changed.
    func publish(_ readiness: EngineReadiness) {
        state.withLock { state in
            guard state.current != readiness else { return }
            state.current = readiness
            for continuation in state.subscribers.values { continuation.yield(readiness) }
        }
    }
}

/// Bias graphs and pre-encoded phrases of the current dictionary revision, by app, least recently used first. A new
/// revision drops the older entries (DESIGN §3.6). Used on the engine's executor only.
struct BiasGraphCache {
    static let capacity = 4

    /// What decoding and writing the transcript need from one snapshot's entries, made once.
    struct Prepared {
        let phrases: [(tokens: [Int], strength: Float)]
        let graph: BiasGraph?
        /// Spellings, then casing (DESIGN §3.7, §1.4).
        let restorer: TranscriptRestorer

        /// No entries: no graph, so decoding takes the unbiased path, and nothing to restore.
        static let empty = Prepared(phrases: [], graph: nil, restorer: TranscriptRestorer(entries: []))

        init(entries: [DictionaryEntry], encoder: BPEEncoder) {
            let phrases = BiasGraph.phrases(entries: entries, encoder: encoder)
            self.init(phrases: phrases, graph: BiasGraph.build(phrases: phrases),
                      restorer: TranscriptRestorer(entries: entries))
        }

        private init(phrases: [(tokens: [Int], strength: Float)], graph: BiasGraph?, restorer: TranscriptRestorer) {
            self.phrases = phrases
            self.graph = graph
            self.restorer = restorer
        }
    }

    private struct Entry {
        let appID: String?
        let prepared: Prepared
    }

    private var revision: UInt64?
    private var entries: [Entry] = []

    /// Pre-encoded phrases, bias graph and restorer for `snapshot`, made once per revision and app. An empty
    /// snapshot has no graph, so decoding takes the unbiased path.
    mutating func cached(for snapshot: DictionarySnapshot, encoder: BPEEncoder) -> Prepared {
        guard !snapshot.entries.isEmpty else { return .empty }
        if revision != snapshot.revision {
            revision = snapshot.revision
            entries.removeAll()
        }
        if let index = entries.firstIndex(where: { $0.appID == snapshot.appID }) {
            let existing = entries.remove(at: index)
            entries.append(existing)
            return existing.prepared
        }
        let prepared = Prepared(entries: snapshot.entries, encoder: encoder)
        if entries.count == Self.capacity { entries.removeFirst() }
        entries.append(Entry(appID: snapshot.appID, prepared: prepared))
        return prepared
    }
}

/// One chunk's place in the recording, so re-decoding stitches overlaps exactly as the original transcription did.
/// A nil projection marks a silent chunk, which stitches as no words.
struct RetainedChunk {
    let range: Range<Int>
    let projection: Projection?
}

/// Every chunk of one dictation in order, and the memory they hold.
struct RetainedAudio {
    var chunks: [RetainedChunk] = []
    var bytes = 0
}

/// A stream's state on the engine's executor.
final class StreamWork {
    let id: UInt64
    let snapshot: DictionarySnapshot
    let bias: BiasGraph?
    /// The snapshot's entries, ready to write spellings and restore casing.
    let restorer: TranscriptRestorer
    var transcription = ChunkedTranscription.recording()
    var retained: RetainedAudio?
    var failure: SpeechFailure?
    /// What the owner has been told, when it asked for progress.
    var feed: ProgressFeed?
    /// The owner asked for the silence before the first speech to be let go as it grows (ARCHITECTURE.md, section 5).
    let boundsLeadingSilence: Bool

    /// `prepared` is made from `snapshot`'s entries.
    init(id: UInt64, snapshot: DictionarySnapshot, prepared: BiasGraphCache.Prepared, retainsAudio: Bool,
         reportsProgress: Bool = false, boundsLeadingSilence: Bool = false) {
        self.id = id
        self.boundsLeadingSilence = boundsLeadingSilence
        self.snapshot = snapshot
        bias = prepared.graph
        restorer = prepared.restorer
        retained = retainsAudio ? RetainedAudio() : nil
        feed = reportsProgress ? ProgressFeed(restorer: restorer) : nil
    }
}

/// The one dictation kept for correction checks.
final class RetainedCorrection {
    let id: UInt64
    let model: any SpeechModel
    let chunks: [RetainedChunk]
    let snapshot: DictionarySnapshot
    /// The transcript as the dictionary writes it (spellings, then casing), before any text rule (DESIGN §1.6.1, §3.7).
    let base: String
    let deadline: TimeInterval
    /// Shared by every check of this dictation.
    let exhausted = ExhaustedCandidates()

    init(id: UInt64, model: any SpeechModel, chunks: [RetainedChunk], snapshot: DictionarySnapshot, base: String,
         deadline: TimeInterval) {
        self.id = id
        self.model = model
        self.chunks = chunks
        self.snapshot = snapshot
        self.base = base
        self.deadline = deadline
    }
}
