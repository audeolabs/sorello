#if SORELLO_KEYBOARD_DICTATION
import DictationCore
import DictionaryKit
import Foundation
import SpeechEngine

/// The keyboard's `SpeechEngine` over the model the app carries (ARCHITECTURE.md, "In-keyboard dictation (experiment)",
/// Transcription): loaded where it lies in the app, with no store and without hashing its files again (the app's
/// signed bundle, `SpeechEngine(carriedModel:)`), on the Neural Engine, with an empty dictionary (the entries never
/// leave the app). One instance is shared process-wide per model directory across `KeyboardViewController` instances,
/// coordinated by `KeyboardSpeechCoordinator` so app switches never overlap two engines and a hidden controller never
/// releases an engine another controller holds or uses.
@MainActor
final class KeyboardSpeech {
    private static var sharedByPath: [String: KeyboardSpeech] = [:]

    /// Whether any shared `KeyboardSpeech` in this extension process currently has a running dictation attempt.
    static var hasRunningAttempt: Bool {
        sharedByPath.values.contains { $0.isAttemptRunning }
    }

    /// The process-wide `KeyboardSpeech` for `modelDirectory` (canonicalized by path so equivalent URLs with or
    /// without trailing slashes share one engine).
    static func shared(for modelDirectory: URL) -> KeyboardSpeech {
        let canonical = modelDirectory.standardizedFileURL.resolvingSymlinksInPath()
        let key = canonical.path
        if let existing = sharedByPath[key] { return existing }
        let created = KeyboardSpeech(modelDirectory: canonical)
        sharedByPath[key] = created
        return created
    }

    /// `Sorello.app/Model/`, from the keyboard's bundle (`Sorello.app/PlugIns/SorelloKeyboard.appex`), when its
    /// `bundle.json` is readable; nil otherwise.
    static func carriedModel(keyboardBundle: URL = Bundle.main.bundleURL) -> URL? {
        let model = keyboardBundle.deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Model", isDirectory: true)
        return FileManager.default.isReadableFile(atPath: model.appendingPathComponent("bundle.json").path) ? model : nil
    }

    private let coordinator: KeyboardSpeechCoordinator<SpeechEngine>

    init(modelDirectory: URL) {
        coordinator = KeyboardSpeechCoordinator(
            makeEngine: { SpeechEngine(carriedModel: modelDirectory, compute: .neuralEngine, dictionary: { _ in .empty }) },
            waitForModelWork: { await $0.waitUntilModelWorkEnds() })
    }

    /// An engine is loaded and prepared, and not on its way out: an attempt now starts warm.
    var isWarm: Bool { coordinator.isWarm }

    /// Whether any controller currently has an active dictation attempt on this speech instance.
    var isAttemptRunning: Bool { coordinator.isAttemptRunning }

    /// `owner` started a dictation attempt.
    func beginAttempt(owner: UUID) {
        coordinator.beginAttempt(owner: owner)
    }

    /// `owner`'s dictation attempt ended without a transcription task to drain.
    func endAttempt(owner: UUID) {
        coordinator.endAttempt(owner: owner)
    }

    /// The engine for `owner`'s attempt, once every earlier attempt's model work and every release asked for have
    /// ended: the loaded one, or a new one. Nil, making nothing, when cancelled or `owner` is no longer running.
    func engineWhenFree(for owner: UUID) async -> SpeechEngine? {
        await coordinator.engineWhenFree(for: owner)
    }

    /// `engine` prepared successfully.
    func prepared(_ engine: SpeechEngine) {
        coordinator.prepared(engine)
    }

    /// `owner`'s attempt ended: the next waits until `ended` is done and the engine's model work has drained.
    func attemptEnding(after ended: Task<Void, Never>, owner: UUID) {
        coordinator.attemptEnding(after: ended, owner: owner)
    }

    /// `owner` hid or deallocated: releases the engine once its work has ended if no other controller holds it.
    func relinquish(owner: UUID) {
        coordinator.relinquish(owner: owner)
    }

    /// A memory warning arrived: releases the engine once its work has ended if no controller is running a dictation.
    func releaseIfIdle() {
        coordinator.releaseIfIdle()
    }
}

/// The sealed recording, held for a batch only until the batch converts it.
@MainActor
private final class KeptRecording {
    private var recording: PCM16?

    init(_ recording: PCM16) { self.recording = recording }

    /// The recording as `Float`, once; nothing is kept after.
    func takeFloats() -> [Float] {
        defer { recording = nil }
        return recording?.floats() ?? []
    }
}

/// Where a text came from.
typealias KeyboardTextSource = KeyboardDictationRecord.TextSource

/// One attempt's transcription: preparation from the tap, a stream once the model is ready that the audio pipeline
/// feeds, `finish` against the sealed recording, and one batch of the same recording if the stream fails other than by
/// cancellation. After `cancel`, nothing it reports reaches anyone.
@MainActor
final class KeyboardTranscription {
    enum Report: Sendable {
        case modelLoading
        case modelReady(preparationMilliseconds: Double)
        case modelFailed
        case firstChunkDecoded
        case transcribed(String, KeyboardTextSource)
        case failed
    }

    /// Stream options for in-keyboard dictation: progress marks `firstChunkDecoded` (text discarded unread),
    /// `boundsLeadingSilence` prevents silent starts from growing the silence compactor's buffer without bound, and
    /// nothing is retained for a correction.
    private static let streamOptions = SpeechStreamOptions(reportsProgress: true, boundsLeadingSilence: true)

    private let speech: KeyboardSpeech
    private let owner: UUID
    private let pipeline: KeyboardAudioPipeline
    private var report: ((Report) -> Void)?
    private var engine: SpeechEngine?
    private var stream: (any SpeechStreaming)?
    private var tasks: [Task<Void, Never>] = []
    private var finishing = false

    init(speech: KeyboardSpeech, owner: UUID, pipeline: KeyboardAudioPipeline, report: @escaping (Report) -> Void) {
        self.speech = speech
        self.owner = owner
        self.pipeline = pipeline
        self.report = report
    }

    /// Loads the model, or waits for the loaded one, beside capture; streams once it is ready.
    func start() {
        let owner = self.owner
        tasks.append(Task { [weak self] in
            guard let speech = self?.speech else { return }
            guard let engine = await speech.engineWhenFree(for: owner), let self, self.report != nil else { return }
            self.engine = engine
            self.report?(.modelLoading)
            let started = ProcessInfo.processInfo.systemUptime
            await engine.prepare()
            var readiness = EngineReadiness.preparing
            for await current in engine.readiness() {
                readiness = current
                break
            }
            guard self.report != nil else { return }
            guard readiness == .ready else {
                self.report?(.modelFailed)
                return
            }
            self.speech.prepared(engine)
            self.report?(.modelReady(preparationMilliseconds: (ProcessInfo.processInfo.systemUptime - started) * 1_000))
            // The report may have ended the attempt (a deadline judged first): then no stream is opened.
            guard self.report != nil, !Task.isCancelled else { return }
            let stream = engine.openStream(Self.streamOptions)
            self.stream = stream
            if let progress = stream.progress {
                self.tasks.append(Task { [weak self] in
                    var first = true
                    for await _ in progress where first {
                        first = false
                        self?.report?(.firstChunkDecoded)
                    }
                })
            }
            self.pipeline.attach({ stream.append($0) }) { [weak self] recording in
                Task { @MainActor in self?.finish(stream: stream, recording: recording) }
            }
        })
    }

    /// The sealed recording is all in the stream: its text, or one batch of the same recording.
    /// The recording stays 16-bit until a batch needs it as `Float`, and is let go as it is converted.
    private func finish(stream: any SpeechStreaming, recording: PCM16) {
        guard report != nil, !finishing, let engine else { return }
        finishing = true
        let kept = KeptRecording(recording)
        tasks.append(Task { [weak self] in
            do {
                let result = try await stream.finish()
                self?.report?(.transcribed(result.text, .stream))
            } catch {
                guard self?.report != nil, (error as? SpeechFailure) != .cancelled else { return }
                await engine.waitUntilModelWorkEnds()
                guard self?.report != nil else { return }
                do {
                    let text = try await engine.transcribe(kept.takeFloats())
                    self?.report?(.transcribed(text, .batch))
                } catch {
                    self?.report?(.failed)
                }
            }
        })
    }

    /// Ends it: the stream is cancelled, and nothing it reports afterwards reaches anyone. Returns a task that ends
    /// once its own work has.
    @discardableResult
    func cancel() -> Task<Void, Never> {
        report = nil
        stream?.cancel()
        stream = nil
        let running = tasks
        tasks = []
        running.forEach { $0.cancel() }
        return Task { for task in running { await task.value } }
    }

    /// The text came, or it failed: its tasks are done with; the next attempt waits for the engine's work to end.
    func ended() -> Task<Void, Never> {
        report = nil
        stream = nil
        let running = tasks
        tasks = []
        return Task { for task in running { await task.value } }
    }
}
#endif
