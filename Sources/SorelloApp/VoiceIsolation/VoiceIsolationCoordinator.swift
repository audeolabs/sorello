import DictationCore
import Foundation
import Observation
import Persistence
import SorelloUI
import SpeechEngine
import Synchronization
import VoiceIsolation

/// What the voice-isolation runtime reports from its own threads.
enum VoiceRuntimeEvent: Sendable {
    case cohortReloaded([[Float]])
    case bundleCorrupt
}

/// Labs' "Only my voice" on the app's side (ARCHITECTURE.md, section 9, invariants 1 and 3).
///
/// - The models download only when the user presses Download; once they arrive the runtime reloads and warms them.
/// - Enrollment records up to 10 s from the chosen microphone, makes the profile off the main actor, saves it and
///   lets the audio go. A dictation starting cancels it, so only one capture holds the microphone.
/// - A suppressed dictation with at least 0.8 s of speech is held in memory, never on disk, for 90 s at most and
///   offered on the pill.
/// - The latest isolated dictation's embedding waits in one slot: a paste teaches the profile, anything else drops it.
@MainActor
@Observable
final class VoiceIsolationCoordinator {
    static let enrollmentSeconds = 10.0
    static let minimumSuppressedSpeech = 0.8
    static let recoveryLifetime: TimeInterval = 90

    /// What the offer's buttons are called back with.
    enum ActionID {
        static let transcribeAnyway = "voice-transcribe-anyway"
        static let thatWasMe = "voice-that-was-me"
        static let dismiss = "voice-dismiss"
    }

    /// The pill notice: a suppressed dictation's offer, or a recovery that failed.
    private(set) var notice: PillDisplay.Notice?
    private(set) var enrollment: LabsVoiceIsolationState.Enrollment = .notEnrolled
    private(set) var bundleStatus: VoiceIsolationBundleStatus
    /// The models' download as it last reported; nil in a copy with no pin for them.
    private(set) var modelDownload: ModelDownloadState?
    private var recovery: (id: UInt64, report: VoiceIsolationReport)?
    /// Whether a suppressed dictation's audio is in memory.
    var holdsRecoveryAudio: Bool { recovery != nil }

    /// What the session's speech reads, off the main actor, when a stream opens.
    nonisolated let activation: Mutex<VoiceIsolationActivation>
    /// True while a dictation holds the microphone, so an enrollment waits; the composition sets it.
    @ObservationIgnored var isDictating: @MainActor () -> Bool = { false }

    @ObservationIgnored private let settings: SettingsStore
    @ObservationIgnored let deps: VoiceIsolationDependencies
    @ObservationIgnored private let platform: AppPlatform
    @ObservationIgnored private let speech: any AppSpeech
    @ObservationIgnored private let micID: @MainActor () -> String
    @ObservationIgnored private let textRules: @MainActor () -> any TranscriptProcessing
    @ObservationIgnored private var capture: (any AudioCapture)?
    @ObservationIgnored private var enrolling: Task<Void, Never>?
    @ObservationIgnored private var learning: VoiceIsolationReport?
    @ObservationIgnored private var watching: [Task<Void, Never>] = []
    @ObservationIgnored private var following: Following?
    @ObservationIgnored private var expiry: Task<Void, Never>?
    @ObservationIgnored private var saving: Task<Void, Never>?
    @ObservationIgnored private var ids = VoiceNoticeID()

    private var profile: VoiceProfile { deps.profile }
    private var runtime: any VoiceIsolationRuntimeProviding { deps.runtime }

    /// `speech` is the engine itself, never the isolating one, so a recovery is transcribed as it was heard. `micID`
    /// names the microphone a dictation would use now; `textRules` are the rules for a recovered dictation.
    init(settings: SettingsStore, deps: VoiceIsolationDependencies, platform: AppPlatform, speech: any AppSpeech,
         micID: @escaping @MainActor () -> String, textRules: @escaping @MainActor () -> any TranscriptProcessing) {
        self.settings = settings
        self.deps = deps
        self.platform = platform
        self.speech = speech
        self.micID = micID
        self.textRules = textRules
        bundleStatus = deps.runtime.status
        modelDownload = deps.download?.current
        activation = Mutex(VoiceIsolationActivation(isEnabled: settings.onlyMyVoice,
                                                    separateOverlaps: settings.separateOverlappingVoices, micID: micID()))
        deps.profile.replace(with: deps.store.load())
        refreshEnrollment()
    }

    /// Follows the settings, the download and the runtime, and warms the models when the experiment is on.
    func start() {
        guard following == nil else { return }
        if let states = deps.download?.states() {
            watching.append(Task { [weak self] in
                for await state in states {
                    guard let self else { return }
                    let arrived = state == .installed && modelDownload != .installed
                    modelDownload = state
                    if arrived { reloadModels() }
                }
            })
        }
        if let events = deps.events {
            watching.append(Task { [weak self] in
                for await event in events {
                    switch event {
                    case .cohortReloaded(let cohort): self?.profile.updateCohort(cohort)
                    case .bundleCorrupt: self?.handleCorruptBundle()
                    }
                }
            })
        }
        let settings = self.settings, micID = self.micID
        var applied = activation.withLock { $0 }
        following = Following { [weak self] in
            let next = VoiceIsolationActivation(isEnabled: settings.onlyMyVoice,
                                                separateOverlaps: settings.separateOverlappingVoices, micID: micID())
            guard let self else { return }
            activation.withLock { $0 = next }
            defer { applied = next }
            if next.isEnabled != applied.isEnabled { setEnabled(next.isEnabled) }
            if next.separateOverlaps != applied.separateOverlaps { setSeparateOverlaps(next.separateOverlaps) }
        }
        warm()
    }

    /// Lets go of the loops, an enrollment's audio, a suppressed dictation's and the learning slot.
    func stop() {
        following?.stop()
        following = nil
        for task in watching { task.cancel() }
        watching = []
        dropHeld()
    }

    /// What the Labs card asked for.
    func perform(_ action: LabsVoiceIsolationAction) {
        switch action {
        case .download: deps.download?.start()
        case .cancelDownload: deps.download?.cancel()
        case .reloadModels: reloadModels()
        case .revealModelsFolder:
            try? FileManager.default.createDirectory(at: runtime.modelsDirectory, withIntermediateDirectories: true)
            platform.system.open(runtime.modelsDirectory)
        case .separateOverlaps(let on): settings.separateOverlappingVoices = on
        case .enroll, .reEnroll: startEnrollment()
        case .finishEarly: finishEnrollmentEarly()
        case .cancelEnrollment: cancelEnrollment()
        case .clearTemporaryShift:
            profile.clearEphemeral()
            saveProfile()
        case .forgetVoice: forgetVoice()
        }
    }

    // MARK: - Settings and models

    /// The experiment was turned on or off. Off cancels an enrollment, drops held audio and frees the separator.
    func setEnabled(_ on: Bool) {
        guard !on else { return warm() }
        dropHeld()
        let runtime = self.runtime
        Task { await runtime.evictOverlapSeparatorNow() }
    }

    /// "Separate overlapping voices" was flipped while the experiment is on.
    func setSeparateOverlaps(_ on: Bool) {
        guard settings.onlyMyVoice else { return }
        let runtime = self.runtime
        if !on {
            Task { await runtime.evictOverlapSeparatorNow() }
        } else if runtime.status == .ready(overlapAvailable: true) {
            runtime.warmOverlapSeparatorInBackground()
        }
    }

    /// The runtime discarded a damaged pinned bundle: the download looks again, so it is offered again.
    func handleCorruptBundle() {
        deps.download?.refresh()
        bundleStatus = runtime.status
    }

    /// Looks for the models again off the main actor, then warms them.
    func reloadModels() {
        let runtime = self.runtime
        Task { [weak self] in
            let status = await Task.detached(priority: .userInitiated) {
                runtime.reload()
                return runtime.status
            }.value
            self?.bundleStatus = status
            self?.warm()
        }
    }

    /// Loads the models off the main actor while the experiment is on, and the separator when it is wanted.
    private func warm() {
        guard settings.onlyMyVoice, case .ready = runtime.status else { return }
        let runtime = self.runtime
        Task { [weak self] in
            _ = await runtime.prepareModels()
            guard let self else { return }
            bundleStatus = runtime.status
            if settings.separateOverlappingVoices { setSeparateOverlaps(true) }
        }
    }

    // MARK: - Enrollment

    /// Starts recording the sample, unless one is under way or a dictation holds the microphone.
    func startEnrollment() {
        guard enrolling == nil, !isDictating() else { return }
        enrollment = .recording(elapsedSeconds: 0, targetSeconds: Self.enrollmentSeconds, level: 0)
        enrolling = Task { [weak self] in await self?.enroll() }
    }

    /// Ends the recording now, with what it has, once it is long enough.
    func finishEnrollmentEarly() {
        guard let capture, case .recording(let elapsed, _, _) = enrollment,
              elapsed >= LabsVoiceIsolationState.minimumEnrollmentSeconds else { return }
        Task { await capture.stop() }
    }

    /// Throws the recording away. Does nothing once the profile is being made.
    func cancelEnrollment() {
        guard case .recording = enrollment else { return }
        capture?.abort()
        capture = nil
        enrolling?.cancel()
        enrolling = nil
        refreshEnrollment()
    }

    /// A dictation is starting: it has the microphone to itself.
    func preemptEnrollmentForDictation() { cancelEnrollment() }

    /// Runs in `enrolling`; a cancelled enrollment leaves everything to `cancelEnrollment`.
    private func enroll() async {
        var access = platform.microphone.current()
        if access == .unknown { access = await platform.microphone.request() }
        guard !Task.isCancelled else { return }
        guard access == .granted else { return fail(String(localized: "Sorello needs microphone access to enroll your voice.")) }
        let (segmenter, embedder) = await runtime.prepareModels()
        bundleStatus = runtime.status
        guard !Task.isCancelled else { return }
        guard let segmenter, let embedder else { return fail(Self.message(for: VoiceIsolationError.modelsUnavailable)) }
        let request = CaptureRequest(deviceID: settings.microphoneID, avoidBluetooth: settings.avoidBluetoothMicrophone)
        let started = try? await platform.capture.start(request)
        guard !Task.isCancelled else { return started?.abort() ?? () }
        guard let running = started else { return fail(String(localized: "The microphone could not start. Try again.")) }
        capture = running
        var samples: [Float] = [], level = 0.0
        let target = Int(Self.enrollmentSeconds * AudioFormat.sampleRate)
        for await event in running.events {
            guard case .chunk(let chunk) = event else {
                if event != .stalled { running.abort() }
                continue
            }
            samples += chunk.samples.prefix(max(0, target - samples.count))
            level = 0.6 * level + 0.4 * Self.level(of: chunk.samples)
            guard !Task.isCancelled else { return }
            enrollment = .recording(elapsedSeconds: Double(samples.count) / AudioFormat.sampleRate,
                                    targetSeconds: Self.enrollmentSeconds, level: level)
            if samples.count >= target { await running.stop() }
        }
        guard !Task.isCancelled else { return }
        capture = nil
        guard !samples.isEmpty else { return fail(String(localized: "Nothing was heard. Check the microphone and try again.")) }
        enrollment = .processing
        let profile = self.profile, mic = micID()
        // The recording goes to the profile and is never kept: the detached work's copy ends with it.
        let made = await Task.detached(priority: .userInitiated) { [samples] in
            Result { try profile.enroll(samples: samples, micID: mic, segmenter: segmenter, embedder: embedder, at: Date()) }
        }.value
        enrolling = nil
        switch made {
        case .success:
            saveProfile()
            if settings.separateOverlappingVoices { setSeparateOverlaps(true) }
        case .failure(let error):
            enrollment = .failed(Self.message(for: error))
        }
    }

    private func fail(_ reason: String) {
        capture?.abort()
        capture = nil
        enrolling = nil
        enrollment = .failed(reason)
    }

    /// The level of `samples`, 0 to 1, from their loudness between -50 and 0 dBFS.
    nonisolated static func level(of samples: [Float]) -> Double {
        let power = samples.reduce(Float(0)) { $0 + $1 * $1 } / Float(max(samples.count, 1))
        return min(max((10 * log10(Double(max(power, 1e-10))) + 50) / 50, 0), 1)
    }

    nonisolated static func message(for error: any Error) -> String {
        switch error as? VoiceIsolationError {
        case .enrollmentTooShort: String(localized: "Not enough speech was heard. Read the whole sentence and try again.")
        case .enrollmentNotSingleSpeaker: String(localized: "Another voice was heard. Try again somewhere quieter.")
        case .modelsUnavailable: String(localized: "The voice models are not on this Mac yet.")
        default: String(localized: "Your voice profile could not be made. Try again.")
        }
    }

    // MARK: - A dictation's life

    /// A dictation started: an enrollment recording is cancelled, an offer withdrawn with its audio, and the
    /// learning slot emptied for this dictation's report.
    func onDictationStarted() {
        preemptEnrollmentForDictation()
        withdrawRecovery()
        learning = nil
    }

    /// The isolating engine finished a dictation. A suppressed one with enough speech is offered back; any other
    /// with an embedding waits, without its audio, for the dictation to be pasted or not.
    func handleReport(_ report: VoiceIsolationReport) {
        guard settings.onlyMyVoice else { return }
        guard case .suppressed(let seconds) = report.decision else {
            learning = report.candidateEmbedding == nil ? nil : report
            learning?.rawSamples = []
            return
        }
        learning = nil
        guard seconds >= Self.minimumSuppressedSpeech, !report.rawSamples.isEmpty else { return }
        let id = ids.make()
        recovery = (id, report)
        notice = PillDisplay.Notice(
            id: id, symbol: "person.wave.2", tone: .information,
            text: String(localized: "Filtered by Only My Voice", comment: "Pill notice: a dictation was filtered out"),
            actions: [.init(id: ActionID.transcribeAnyway, title: String(localized: "Transcribe Anyway"), isPrimary: true),
                      .init(id: ActionID.thatWasMe, title: String(localized: "That Was Me (72h)")),
                      .init(id: ActionID.dismiss, title: String(localized: "Dismiss"))])
        expire(id, after: Self.recoveryLifetime)
    }

    /// The last dictation was pasted: the profile may learn from it.
    func onDictationPasted() {
        defer { learning = nil }
        guard settings.onlyMyVoice, let report = learning, let embedding = report.candidateEmbedding,
              profile.observe(embedding: embedding, isPureForAdaptation: report.isPureForAdaptation,
                              micID: report.micID, at: Date()) else { return }
        saveProfile()
    }

    /// The last dictation was thrown away or not pasted: nothing is learned from it.
    func onDictationDiscarded() { learning = nil }

    /// One of the offer's buttons. A click on an offer that has gone does nothing.
    func noticeAction(_ id: UInt64, action: String) {
        guard let report = recovery?.report, recovery?.id == id else { return }
        withdrawRecovery()
        guard action != ActionID.dismiss else { return }
        paste(report.rawSamples)
        if action == ActionID.thatWasMe, let embedding = report.candidateEmbedding,
           profile.confirmThatWasMe(embedding: embedding, isPureForRecovery: report.isPureForRecovery, at: Date()) {
            saveProfile()
        }
    }

    /// Transcribes the recording with the engine itself and pastes it with the text rules now.
    private func paste(_ samples: [Float]) {
        let speech = self.speech, inserter = platform.inserter, rules = textRules()
        let restoreClipboard = settings.restoreClipboard
        Task { [weak self] in
            guard let heard = try? await speech.transcribe(samples, appBundleID: nil) else {
                Diagnostics.record("voiceIsolation.recoveryFailed")
                guard let self else { return }
                let id = ids.make()
                notice = PillDisplay.Notice(id: id, symbol: "exclamationmark.triangle.fill", tone: .error,
                                            text: String(localized: "Couldn\u{2019}t transcribe that recording"))
                return expire(id, after: NoticeKind.error.lifetime)
            }
            guard !heard.isEmpty else { return }
            _ = await inserter.insert(restoreClipboard: restoreClipboard) { destination in
                var context: InsertionContext?
                if case .cursor(let read, _) = destination { context = read }
                let processed = rules.process(heard, style: .plain, context: context)
                return ComposedInsertion(text: processed.text, pressEnter: processed.pressEnter)
            }
        }
    }

    /// The offer is gone, and its audio with it.
    private func withdrawRecovery() {
        expiry?.cancel()
        expiry = nil
        recovery = nil
        notice = nil
    }

    /// Takes notice `id`, and an offer with it, down after `seconds`.
    private func expire(_ id: UInt64, after seconds: TimeInterval) {
        expiry?.cancel()
        let clock = platform.clock
        expiry = Task { [weak self] in
            guard (try? await clock.sleep(for: seconds)) != nil, self?.notice?.id == id else { return }
            self?.withdrawRecovery()
        }
    }

    /// An enrollment's recording, a suppressed dictation's and the learning slot go.
    private func dropHeld() {
        cancelEnrollment()
        withdrawRecovery()
        learning = nil
    }

    // MARK: - The profile

    /// Forgets the profile, in memory and on disk, and anything held for an offer or for learning.
    func forgetVoice() {
        dropHeld()
        profile.forgetAll()
        saveProfile()
    }

    /// Saves the profile as it is now, or deletes its file when there is none, after any save before it.
    private func saveProfile() {
        refreshEnrollment()
        let store = deps.store, data = profile.snapshot, previous = saving
        saving = Task.detached(priority: .utility) {
            await previous?.value
            do {
                if let data { try store.save(data) } else { try store.delete() }
            } catch {
                Diagnostics.record("voiceIsolation.profileNotSaved")
            }
        }
    }

    /// Waits for every save asked for so far.
    func saved() async { await saving?.value }

    private func refreshEnrollment() {
        guard enrolling == nil else { return }
        enrollment = profile.isEnrolled
            ? .enrolled(micCount: profile.microphoneCount, hasTemporaryShift: profile.hasActiveEphemeral(at: Date()))
            : .notEnrolled
    }

    /// What Labs shows of the experiment.
    var labsUIState: LabsVoiceIsolationState {
        let models: LabsVoiceIsolationState.Models = switch bundleStatus {
        case .ready(let overlap): .ready(overlapAvailable: overlap)
        case .failed(let reason): .failed(reason)
        // The download's state, as General shows the speech model's; installed means arrived and loading.
        case .modelsMissing:
            switch ModelStatus(.failed(.modelMissing), download: modelDownload, size: deps.download?.size ?? 0) {
            case .notDownloaded(.unavailable): .missing
            case .notDownloaded(let status): .download(status)
            default: .preparing
            }
        }
        return LabsVoiceIsolationState(models: models, separateOverlaps: settings.separateOverlappingVoices,
                                       enrollment: enrollment, hasProfile: profile.isEnrolled)
    }
}

/// Ids for "Only my voice"'s notices: in the app's range, with a bit neither suggestions' nor screen notes' have.
nonisolated struct VoiceNoticeID {
    static let base: UInt64 = AppNoticeID.base | (1 << 61)
    private var next: UInt64 = 0

    mutating func make() -> UInt64 {
        next += 1
        return Self.base | next
    }

    static func owns(_ id: UInt64) -> Bool { id & (AppNoticeID.base | (1 << 62) | (1 << 61)) == base }
}
