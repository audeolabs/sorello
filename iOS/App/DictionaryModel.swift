import DictionaryKit
import Foundation
import UIKit

/// `DictionaryLibrary` (HostCore) as SwiftUI state. Every change hands the transcriber a new snapshot.
///
/// The library loads off the main actor (contract: "Custom dictionary"), so a launch, including one in the background
/// for a control, never waits for the vocabulary or the saved entries. Until the load is published here `isLoaded` is
/// false and the screen shows nothing to edit; a transcription that starts meanwhile waits for the load and decodes
/// with the dictionary as loaded.
@MainActor
final class DictionaryModel: ObservableObject {
    @Published private(set) var entries: [DictionaryEntry] = []
    @Published private(set) var loadFailed = false
    @Published private(set) var canEdit = false
    @Published private(set) var isLoaded = false
    @Published private(set) var hasVocabulary = false
    @Published private(set) var isFull = false

    /// The library itself, for the words from corrections the session decides (`AddedWordInbox`).
    let library: DictionaryLibrary
    private let transcriber: ParakeetTranscriber
    /// After every change, once the transcriber has the new snapshot: what was kept for a correction goes.
    var onEdit: (@MainActor () -> Void)?

    init(transcriber: ParakeetTranscriber, defaults: UserDefaults = .standard) {
        // The carried model's vocabulary, so entries the model can't produce are rejected.
        library = DictionaryLibrary(defaults: defaults, loadEncoder: {
            CarriedModel.directory.flatMap { try? BPEEncoder(vocabularyFile: $0.appendingPathComponent("vocabulary.json")) }
        })
        self.transcriber = transcriber
        transcriber.useDictionary(untilHandedOver: library.loading)
        library.onChange = { [weak self] in
            self?.sync()
            self?.onEdit?()
        }
        let library = library
        Task { [weak self] in
            await library.load()
            self?.sync()
        }
    }

    func save(text: String, strength: Float, replacing original: DictionaryKey?) -> String? {
        library.save(text: text, strength: strength, replacing: original)
    }

    func setStrength(_ strength: Float, for key: DictionaryKey) -> String? {
        library.setStrength(strength, for: key)
    }

    func remove(_ key: DictionaryKey) {
        library.remove(key)
    }

    func reset() {
        library.reset()
    }

    /// Inline validation for the editor; nil while the text is blank.
    func validationMessage(text: String, strength: Float) -> String? {
        guard !text.unicodeScalars.allSatisfy(\.properties.isWhitespace) else { return nil }
        if case .failure(let error) = DictionaryValidation.validate(text: text, strength: strength, encoder: library.encoder) {
            return error.message
        }
        return nil
    }

    private func sync() {
        isLoaded = true
        hasVocabulary = library.encoder != nil
        isFull = library.isFull
        entries = library.entries
        loadFailed = library.loadFailed
        canEdit = library.canEdit
        transcriber.useDictionary(DictionarySnapshot(revision: library.revision, entries: library.snapshotEntries))
    }
}

/// One "Find strength" run: permission, a paused dictation session, the recording, then the probe.
@MainActor
final class StrengthProbeModel: ObservableObject {
    enum Phase: Equatable {
        case starting
        case recording
        case checking
        case finished(StrengthProbe.Result)
        case failed(String)
        case microphoneDenied
    }

    /// Shorter recordings are treated as nothing heard.
    static let minimumSamples = Int(0.3 * DictationSampleBuffer.sampleRate)

    @Published private(set) var phase = Phase.starting
    @Published private(set) var level: Float = 0
    /// A dictation session was ended for the recording and starts again when the sheet closes.
    @Published private(set) var pausedSession = false

    let word: String
    private let recorder = VoiceSampleRecorder()
    private weak var host: HostSessionController?
    private var task: Task<Void, Never>?
    private var levelTimer: Timer?

    init(word: String) {
        self.word = word
        recorder.onLimit = { [weak self] in self?.done() }
        recorder.onInterrupted = { [weak self] in self?.fail("Recording stopped because the microphone was interrupted.") }
    }

    func start(host: HostSessionController) {
        guard task == nil, phase == .starting else { return }
        self.host = host
        guard !host.isDictationInProgress else {
            phase = .failed("Finish the dictation in progress first.")
            return
        }
        host.prepareModel()   // in parallel with the recording
        task = Task { [weak self] in await self?.beginRecording() }
    }

    func done() {
        guard phase == .recording, let host else { return }
        stopLevelTimer()
        phase = .checking
        task?.cancel()
        task = Task { [weak self] in
            guard let self else { return }
            guard let samples = await recorder.finish(), samples.count >= Self.minimumSamples else {
                if !Task.isCancelled { fail("Nothing was heard. Try again and say the sentence aloud.") }
                return
            }
            do {
                let result = try await host.transcriber.probeStrength(samples: samples, word: word)
                guard !Task.isCancelled else { return }
                phase = .finished(result)
            } catch {
                if !Task.isCancelled { fail("Sorello couldn’t check this recording. Try again.") }
            }
        }
    }

    /// "Try another sentence": records again; a paused session stays paused.
    func retry() {
        guard let host else { return }
        cancelWork()
        phase = .starting
        start(host: host)
    }

    /// The app left the foreground: a recording in progress is discarded.
    func leftForeground() {
        guard phase == .starting || phase == .recording else { return }
        cancelWork()
        phase = .failed("Recording stopped because Sorello left the screen.")
    }

    /// The sheet closed: everything is released, and a paused session starts again if the app is in front.
    func close() {
        cancelWork()
        if pausedSession, let host, UIApplication.shared.applicationState == .active {
            host.startSession()
        }
        pausedSession = false
    }

    private func beginRecording() async {
        guard let host else { return }
        switch recorder.permission {
        case .granted:
            break
        case .denied:
            phase = .microphoneDenied
            return
        case .undetermined:
            let granted = await recorder.requestPermission()
            guard !Task.isCancelled, phase == .starting else { return }
            guard granted else {
                phase = .microphoneDenied
                return
            }
        }
        // The sheet may have closed (or the app left the screen, or "Try another sentence" replaced
        // this task) before it ran: never end the session or start the microphone after that.
        guard !Task.isCancelled, phase == .starting else { return }
        guard UIApplication.shared.applicationState == .active else {
            return fail("Recording stopped because Sorello left the screen.")
        }
        // The session owns the microphone; this recording needs its own capture.
        if host.session != .inactive {
            pausedSession = true
            host.endSession()
        }
        do {
            try await recorder.start(useBuiltInMicrophone: host.preferences.useBuiltInMicrophone)
        } catch {
            // A close, a retry or leaving the screen while it started has already said what happened.
            guard !Task.isCancelled, phase == .starting else { return }
            return fail("The microphone couldn’t start. Try again.")
        }
        guard !Task.isCancelled, phase == .starting else { return recorder.cancel() }
        phase = .recording
        startLevelTimer()
    }

    private func fail(_ message: String) {
        cancelWork()
        phase = .failed(message)
    }

    private func cancelWork() {
        task?.cancel()
        task = nil
        recorder.cancel()
        stopLevelTimer()
    }

    private func startLevelTimer() {
        stopLevelTimer()
        levelTimer = Timer.mainLoop(after: 0.05, repeats: true) { [weak self] _ in
            guard let self else { return }
            self.level = self.recorder.level
        }
    }

    private func stopLevelTimer() {
        levelTimer?.invalidate()
        levelTimer = nil
        level = 0
    }
}
