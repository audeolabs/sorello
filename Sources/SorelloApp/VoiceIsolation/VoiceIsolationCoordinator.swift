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
/// - Enrollment records up to 10 s from the microphone chosen when it starts, makes the profile off the main actor,
///   saves it and lets the audio go. A dictation, a screen note, Escape, a system interruption or closing the main
///   window cancels it while it holds the microphone, so only one capture holds it.
/// - A suppressed dictation with at least 0.8 s of speech is held in memory, never on disk, for 90 s at most and
///   offered on the pill, unless a newer dictation has started since.
/// - An isolated dictation's embedding waits, without its audio, beside its dictation's id: a paste teaches the
///   profile, anything else drops it, whichever of the report and the dictation's end arrives first.
@MainActor
@Observable
final class VoiceIsolationCoordinator {
    static let enrollmentSeconds = 10.0
    static let minimumSuppressedSpeech = 0.8
    static let recoveryLifetime: TimeInterval = 90
    /// How many dictations' learning may wait at once; the oldest goes first.
    static let pendingCapacity = 8

    /// What the offer's buttons are called back with.
    enum ActionID {
        static let transcribeAnyway = "voice-transcribe-anyway"
        static let thatWasMe = "voice-that-was-me"
        static let dismiss = "voice-dismiss"
    }

    /// How a dictation left the session, as far as learning is concerned.
    enum Outcome: Equatable {
        case pasted, discarded
    }

    /// One dictation's side of learning: its outcome and its report, whichever has arrived.
    struct PendingDictation {
        var outcome: Outcome?
        var report: VoiceIsolationReport?
    }

    /// The pill notice: a suppressed dictation's offer, or a recovery that failed.
    private(set) var notice: PillDisplay.Notice?
    private(set) var enrollment: LabsVoiceIsolationState.Enrollment = .notEnrolled
    private(set) var bundleStatus: VoiceIsolationBundleStatus
    /// The models' download as it last reported; nil in a copy with no pin for them.
    private(set) var modelDownload: ModelDownloadState?
    /// The runtime discarded the pinned download while the download still says it is installed.
    private(set) var pinnedBundleFailed = false
    private var recovery: (id: UInt64, report: VoiceIsolationReport)?
    /// A recovered dictation being transcribed and pasted.
    private var recovering: (id: UInt64, task: Task<Void, Never>)?
    /// Whether a suppressed dictation's audio is in memory, offered or being transcribed.
    var holdsRecoveryAudio: Bool { recovery != nil || recovering != nil }

    /// What the session's speech reads, off the main actor, when a stream opens.
    nonisolated let activation: Mutex<VoiceIsolationActivation>
    /// True while a dictation or a screen note holds the microphone, so an enrollment waits; the composition sets it.
    @ObservationIgnored var isDictating: @MainActor () -> Bool = { false }

    @ObservationIgnored private let settings: SettingsStore
    @ObservationIgnored let deps: VoiceIsolationDependencies
    @ObservationIgnored private let platform: AppPlatform
    @ObservationIgnored private let speech: any AppSpeech
    @ObservationIgnored private let micID: @MainActor () -> String
    @ObservationIgnored private let textRules: @MainActor () -> any TranscriptProcessing
    @ObservationIgnored private var capture: (any AudioCapture)?
    @ObservationIgnored private var enrolling: Task<Void, Never>?
    /// Counts enrollments started and ended, so one that ends late cannot touch the profile.
    @ObservationIgnored private var enrollmentGeneration: UInt64 = 0
    /// The recording is over and the profile is being made: the microphone is free, so only a forget stops it.
    @ObservationIgnored private var makingProfile = false
    /// The dictation that started last.
    @ObservationIgnored private var activeDictationID: DictationID?
    @ObservationIgnored private var pendingDictations: [DictationID: PendingDictation] = [:]
    /// Counts forgets, turnings off and clears, so nothing from before one can teach the profile after it.
    @ObservationIgnored private var learningGeneration: UInt64 = 0
    /// A report with no dictation id, as a direct caller sends: it waits for the next dictation's end.
    @ObservationIgnored private var learning: VoiceIsolationReport?
    @ObservationIgnored private var watching: [Task<Void, Never>] = []
    @ObservationIgnored private var following: Following?
    @ObservationIgnored private var offerExpiry: Task<Void, Never>?
    @ObservationIgnored private var errorExpiry: Task<Void, Never>?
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

    /// Follows the settings, the download and the runtime, and warms the models when the experiment is on. A
    /// download that says it is installed while the runtime finds nothing is checked again.
    func start() {
        guard following == nil else { return }
        if let states = deps.download?.states() {
            watching.append(Task { [weak self] in
                for await state in states {
                    guard let self else { return }
                    let arrived = state == .installed && modelDownload != .installed
                    if state != .installed { pinnedBundleFailed = false }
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
            let on = settings.onlyMyVoice, separate = settings.separateOverlappingVoices, mic = micID()
            guard let self else { return }
            // The dictation's id is the session's, which this loop never changes.
            let next = activation.withLock { current in
                current = VoiceIsolationActivation(isEnabled: on, separateOverlaps: separate, micID: mic,
                                                   dictationID: current.dictationID)
                return current
            }
            defer { applied = next }
            if next.isEnabled != applied.isEnabled { setEnabled(next.isEnabled) }
            if next.separateOverlaps != applied.separateOverlaps { setSeparateOverlaps(next.separateOverlaps) }
        }
        checkInstalledBundle()
        warm()
    }

    /// Lets go of the loops, an enrollment, a suppressed dictation's audio and whatever waits to teach the profile.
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
            try? FileManager.default.createDirectory(at: runtime.modelsDirectory, withIntermediateDirectories: true,
                                                     attributes: [.posixPermissions: 0o700])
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

    /// The runtime discarded a damaged pinned bundle: the download looks again, so it is offered again. Until it
    /// says otherwise, Labs shows the failure, with Reload, rather than preparing for ever.
    func handleCorruptBundle() {
        deps.download?.refresh()
        bundleStatus = runtime.status
        pinnedBundleFailed = true
    }

    /// Looks for the models again off the main actor, then warms them.
    func reloadModels() {
        let runtime = self.runtime
        Task { [weak self] in
            let status = await Task.detached(priority: .userInitiated) {
                runtime.reload()
                return runtime.status
            }.value
            guard let self else { return }
            bundleStatus = status
            if case .modelsMissing = status {
                checkInstalledBundle()
            } else {
                pinnedBundleFailed = false
            }
            warm()
        }
    }

    /// The download says the models are here but the runtime finds none: the runtime verifies what it can, and the
    /// download looks again, so a broken bundle is discarded and offered again rather than left preparing.
    private func checkInstalledBundle() {
        guard case .modelsMissing = bundleStatus, modelDownload == .installed else { return }
        let runtime = self.runtime
        Task { [weak self] in
            _ = await Task.detached(priority: .utility) { _ = await runtime.prepareModels() }.value
            guard let self else { return }
            deps.download?.refresh()
            bundleStatus = runtime.status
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

    /// Starts an enrollment, unless one is under way or a dictation or screen note holds the microphone. It shows
    /// as processing until the microphone is recording, so the passage is never shown before it can be heard.
    func startEnrollment() {
        guard enrolling == nil, !isDictating() else { return }
        enrollmentGeneration &+= 1
        let generation = enrollmentGeneration
        makingProfile = false
        enrollment = .processing
        enrolling = Task { [weak self] in await self?.enroll(generation) }
    }

    /// Ends the recording now, with what it has, once it is long enough.
    func finishEnrollmentEarly() {
        guard let capture, case .recording(let elapsed, _, _) = enrollment,
              elapsed >= LabsVoiceIsolationState.minimumEnrollmentSeconds else { return }
        Task { await capture.stop() }
    }

    /// Throws away an enrollment that is preparing or recording. Once the recording is over and the profile is being
    /// made, the microphone is free, and only forgetting the voice stops it.
    func cancelEnrollment() {
        guard enrolling != nil, !makingProfile else { return }
        endEnrollment()
    }

    /// A dictation is starting: it has the microphone to itself.
    func preemptEnrollmentForDictation() { cancelEnrollment() }

    /// Ends any enrollment, whatever it is doing: its recording is aborted and nothing it makes is kept.
    private func endEnrollment() {
        guard enrolling != nil else { return }
        enrollmentGeneration &+= 1
        capture?.abort()
        capture = nil
        enrolling?.cancel()
        enrolling = nil
        makingProfile = false
        refreshEnrollment()
    }

    /// Runs in `enrolling`. Whatever ended it (`endEnrollment`) has already put the state right; this only stops.
    private func enroll(_ generation: UInt64) async {
        func current() -> Bool { !Task.isCancelled && generation == enrollmentGeneration }
        var access = platform.microphone.current()
        if access == .unknown { access = await platform.microphone.request() }
        guard current() else { return }
        guard access == .granted else { return fail(String(localized: "Sorello needs microphone access to enroll your voice.")) }
        let (segmenter, embedder) = await runtime.prepareModels()
        guard current() else { return }
        bundleStatus = runtime.status
        guard let segmenter, let embedder else { return fail(Self.message(for: VoiceIsolationError.modelsUnavailable)) }
        // The microphone the recording is labelled with is the one chosen as it starts.
        let capturedMicID = micID()
        let request = CaptureRequest(deviceID: settings.microphoneID, avoidBluetooth: settings.avoidBluetoothMicrophone)
        let started = try? await platform.capture.start(request)
        guard current() else { return started?.abort() ?? () }
        guard let running = started else { return fail(String(localized: "The microphone could not start. Try again.")) }
        capture = running
        enrollment = .recording(elapsedSeconds: 0, targetSeconds: Self.enrollmentSeconds, level: 0)
        var samples: [Float] = [], level = 0.0, interrupted = false
        let target = Int(Self.enrollmentSeconds * AudioFormat.sampleRate)
        listening: for await event in running.events {
            guard current() else { return }
            switch event {
            case .chunk(let chunk):
                samples += chunk.samples.prefix(max(0, target - samples.count))
                level = 0.6 * level + 0.4 * Self.level(of: chunk.samples)
                enrollment = .recording(elapsedSeconds: Double(samples.count) / AudioFormat.sampleRate,
                                        targetSeconds: Self.enrollmentSeconds, level: level)
                if samples.count >= target {
                    await running.stop()
                    break listening
                }
            case .stalled:
                continue
            case .interrupted, .failed:
                running.abort()
                interrupted = true
                break listening
            }
        }
        guard current() else { return }
        capture = nil
        guard !interrupted else {
            return fail(String(localized: "The microphone stopped while recording. Try again."))
        }
        guard !samples.isEmpty else { return fail(String(localized: "Nothing was heard. Check the microphone and try again.")) }
        enrollment = .processing
        makingProfile = true
        // The recording goes to a scratch profile and is never kept: the detached work's copy ends with it. Only an
        // enrollment still current when it is made replaces the user's profile.
        let made = await Task.detached(priority: .userInitiated) { [samples] in
            Result { try VoiceProfile().enroll(samples: samples, micID: capturedMicID, segmenter: segmenter,
                                               embedder: embedder, at: Date()) }
        }.value
        guard current() else { return }
        enrolling = nil
        makingProfile = false
        switch made {
        case .success(let data):
            profile.replace(with: data)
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
        makingProfile = false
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

    /// Dictation `id` is starting, before its stream opens: an enrollment recording is cancelled, an offer and a
    /// recovery under way are withdrawn with their audio, and the stream will carry `id` into its report.
    func onDictationStarted(_ id: DictationID) {
        preemptEnrollmentForDictation()
        withdrawRecovery()
        cancelRecovering()
        activeDictationID = id
        activation.withLock { $0.dictationID = id }
        learning = nil
        pendingDictations[id] = PendingDictation()
        while pendingDictations.count > Self.pendingCapacity, let oldest = pendingDictations.keys.min() {
            pendingDictations[oldest] = nil
        }
    }

    /// The isolating engine finished a dictation, before or after the session did. A suppressed one with enough
    /// speech is offered back unless a newer dictation has started; any other with an embedding waits, without its
    /// audio, for its dictation to be pasted or not, or learns at once when that is already known.
    func handleReport(_ report: VoiceIsolationReport) {
        guard settings.onlyMyVoice else { return }
        if case .suppressed(let seconds) = report.decision {
            if let id = report.dictationID { pendingDictations[id] = nil } else { learning = nil }
            if let id = report.dictationID, let active = activeDictationID, id != active { return }
            guard seconds >= Self.minimumSuppressedSpeech, !report.rawSamples.isEmpty else { return }
            return offer(report)
        }
        var report = report
        report.rawSamples = []
        guard let id = report.dictationID else {
            learning = report.candidateEmbedding == nil ? nil : report
            return
        }
        // A dictation not known, or forgotten since, teaches nothing.
        guard var pending = pendingDictations[id] else { return }
        guard report.candidateEmbedding != nil else {
            pendingDictations[id] = nil
            return
        }
        switch pending.outcome {
        case .pasted:
            pendingDictations[id] = nil
            learn(from: report)
        case .discarded:
            pendingDictations[id] = nil
        case nil:
            pending.report = report
            pendingDictations[id] = pending
        }
    }

    /// Dictation `id` left the session, pasted or not. Its report, if it is here, teaches the profile only when it
    /// was pasted; if it is still coming, the outcome waits for it.
    func onDictationCompleted(_ id: DictationID, pasted: Bool) {
        if var pending = pendingDictations[id] {
            if let report = pending.report {
                pendingDictations[id] = nil
                if pasted { learn(from: report) }
                return
            }
            pending.outcome = pasted ? .pasted : .discarded
            pendingDictations[id] = pending
        }
        guard let report = learning else { return }
        learning = nil
        if pasted { learn(from: report) }
    }

    private func learn(from report: VoiceIsolationReport) {
        guard settings.onlyMyVoice, let embedding = report.candidateEmbedding,
              profile.observe(embedding: embedding, isPureForAdaptation: report.isPureForAdaptation,
                              micID: report.micID, at: Date()) else { return }
        saveProfile()
    }

    /// Nothing that has not yet taught the profile ever will.
    private func forgetLearning() {
        learningGeneration &+= 1
        pendingDictations = [:]
        learning = nil
    }

    private func offer(_ report: VoiceIsolationReport) {
        let id = ids.make()
        recovery = (id, report)
        errorExpiry?.cancel()
        errorExpiry = nil
        notice = PillDisplay.Notice(
            id: id, symbol: "person.wave.2", tone: .information,
            text: String(localized: "Filtered by Only my voice", comment: "Pill notice: a dictation was filtered out"),
            actions: [.init(id: ActionID.transcribeAnyway, title: String(localized: "Transcribe Anyway"), isPrimary: true),
                      .init(id: ActionID.thatWasMe, title: String(localized: "That Was Me (72 h)")),
                      .init(id: ActionID.dismiss, title: String(localized: "Dismiss"))])
        offerExpiry?.cancel()
        let clock = platform.clock
        offerExpiry = Task { [weak self] in
            guard (try? await clock.sleep(for: Self.recoveryLifetime)) != nil, let self, recovery?.id == id else { return }
            withdrawRecovery()
        }
    }

    /// One of the offer's buttons. A click on an offer that has gone does nothing.
    func noticeAction(_ id: UInt64, action: String) {
        guard let report = recovery?.report, recovery?.id == id else { return }
        withdrawRecovery()
        guard action != ActionID.dismiss else { return }
        recover(report, thatWasMe: action == ActionID.thatWasMe)
    }

    /// Transcribes the recording with the engine itself and pastes it with the text rules now. "That Was Me" also
    /// shifts the profile for 72 h. A new dictation, turning the experiment off, forgetting the voice, clearing the
    /// Run Log or quitting cancels it, and then nothing is pasted, learned or shown.
    private func recover(_ report: VoiceIsolationReport, thatWasMe: Bool) {
        cancelRecovering()
        let speech = self.speech, inserter = platform.inserter, rules = textRules()
        let restoreClipboard = settings.restoreClipboard, generation = learningGeneration
        let id = ids.make()
        let task = Task { [weak self] in
            defer { self?.recoveryEnded(id) }
            let heard = try? await speech.transcribe(report.rawSamples, appBundleID: nil)
            guard !Task.isCancelled, let self else { return }
            if thatWasMe, generation == learningGeneration, let embedding = report.candidateEmbedding,
               profile.confirmThatWasMe(embedding: embedding, isPureForRecovery: report.isPureForRecovery, at: Date()) {
                saveProfile()
            }
            guard let heard else {
                Diagnostics.record("voiceIsolation.recoveryFailed")
                return showError(String(localized: "Couldn\u{2019}t transcribe that recording"))
            }
            guard !heard.isEmpty else { return }
            let outcome = await inserter.insert(restoreClipboard: restoreClipboard) { destination in
                var context: InsertionContext?
                if case .cursor(let read, _) = destination { context = read }
                let processed = rules.process(heard, style: .plain, context: context)
                return ComposedInsertion(text: processed.text, pressEnter: processed.pressEnter)
            }
            guard !Task.isCancelled, case .failed = outcome else { return }
            Diagnostics.record("voiceIsolation.recoveryNotPasted")
            showError(String(localized: "Couldn\u{2019}t paste that recording"))
        }
        recovering = (id, task)
    }

    private func recoveryEnded(_ id: UInt64) {
        if recovering?.id == id { recovering = nil }
    }

    private func cancelRecovering() {
        recovering?.task.cancel()
        recovering = nil
    }

    /// Shows an error on the pill for its usual time. Its expiry is its own, so an offer shown later keeps its 90 s.
    private func showError(_ text: String) {
        let id = ids.make()
        notice = PillDisplay.Notice(id: id, symbol: "exclamationmark.triangle.fill", tone: .error, text: text)
        errorExpiry?.cancel()
        let clock = platform.clock
        errorExpiry = Task { [weak self] in
            guard (try? await clock.sleep(for: NoticeKind.error.lifetime)) != nil, let self, notice?.id == id else { return }
            notice = nil
        }
    }

    /// The offer is gone, and its audio with it; so is any notice on the pill.
    private func withdrawRecovery() {
        offerExpiry?.cancel()
        offerExpiry = nil
        errorExpiry?.cancel()
        errorExpiry = nil
        recovery = nil
        notice = nil
    }

    /// An enrollment, a suppressed dictation's audio, a recovery under way and whatever waits to teach the profile go.
    private func dropHeld() {
        endEnrollment()
        withdrawRecovery()
        cancelRecovering()
        forgetLearning()
    }

    /// The Run Log was cleared: no dictation's audio is kept anywhere, including an offer's, and nothing said before
    /// the clear teaches the profile.
    func runLogCleared() {
        withdrawRecovery()
        cancelRecovering()
        forgetLearning()
    }

    // MARK: - The profile

    /// Forgets the profile, in memory and on disk, and anything held for an offer or for learning. An enrollment
    /// being made is dropped too, so it cannot bring the profile back.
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

    /// What Labs shows of the experiment. The temporary shift is read as of now, so its badge goes when it expires.
    var labsUIState: LabsVoiceIsolationState {
        let models: LabsVoiceIsolationState.Models = switch bundleStatus {
        case .ready(let overlap): .ready(overlapAvailable: overlap)
        case .failed(let reason): .failed(reason)
        case .modelsMissing where pinnedBundleFailed && modelDownload == .installed:
            .failed(String(localized: "The downloaded voice models are damaged."))
        // The download's state, as General shows the speech model's; installed means arrived and loading.
        case .modelsMissing:
            switch ModelStatus(.failed(.modelMissing), download: modelDownload, size: deps.download?.size ?? 0) {
            case .notDownloaded(.unavailable): .missing
            case .notDownloaded(let status): .download(status)
            default: .preparing
            }
        }
        var enrollment = self.enrollment
        if case .enrolled(let count, _) = enrollment {
            enrollment = .enrolled(micCount: count, hasTemporaryShift: profile.hasActiveEphemeral(at: Date()))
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
