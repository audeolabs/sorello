import UIKit
#if SORELLO_KEYBOARD_DICTATION
import AVFAudio
import TextRules
#endif

/// What the dictation client needs from the input view controller. Document identifiers and text
/// context pass through and live no longer than this keyboard instance's memory.
@MainActor
protocol KeyboardTextTarget: AnyObject {
    var hasFullAccess: Bool { get }
    var documentID: UUID? { get }
    var contextBeforeInput: String? { get }
    var contextAfterInput: String? { get }
    /// The view haptics attach to; nil before it loads.
    var feedbackView: UIView? { get }
    /// Inserts a dictation's text; with `watching`, its request, the editing side watches it for a correction
    /// (ARCHITECTURE.md, "Dictation corrections").
    func insert(_ text: String, watching requestID: UUID?)
    /// A dictation is starting: the watch of the last one ends.
    func dictationStarting()
    /// An in-keyboard dictation started, and ended (`keyboardShown` false when it ended because the keyboard is hiding):
    /// the typing models' memory follows it (`TypingModelMemoryPolicy`).
    func localDictationStarted()
    func localDictationEnded(keyboardShown: Bool)
    /// The editing side is busy (a trackpad gesture is running or settling): results stay in the
    /// shared files until it is done, rather than waiting in memory.
    var isEditingBusy: Bool { get }
    /// "Undo last dictation" is owned by the editing side (`KeyboardInput`), which sees every edit.
    var canUndoLastDictation: Bool { get }
    func undoLastDictation()
    /// Tries to open the containing app (see `HostAppLauncher`); false if no attempt was made.
    func openContainingApp(_ url: URL, completion: @escaping @MainActor @Sendable (Bool) -> Void) -> Bool
}

/// What the pad renders. It never holds transcript text.
struct KeyboardViewState: Equatable {
    var mode: KeyboardMode = .hostUnavailable
    var title = ""
    var hint: String?
    /// A short-lived notice (a failed write, no speech, open Sorello). Shown before any idle hint.
    var notice: String?
    var canInsertLast = false
    /// The last inserted dictation can still be removed (see `UndoTracker`).
    var canUndo = false
    /// For the menu panel: whether a session runs and how long it stays idle.
    var sessionSummary = ""
    /// A live session can take a dictation now (`KeyboardMessages.isSessionReady`): Start's dot is aurora.
    var sessionReady = false
    /// The status the bar shows as a mark rather than words, for VoiceOver (`KeyboardMessages.spokenStatus`).
    var spokenStatus: String?
    /// Recent input levels while recording, oldest first.
    var levels: [Float] = []
    /// How many levels this recording has heard, the newest's number (the wave keeps each level on its side by it).
    var levelSerial = 0
    /// The dictation shown (the intent's request), and the last one this keyboard put into a field: Cancel's bud
    /// becomes Undo only when they are the same (`IslandBud.target`). Random identifiers, in memory only.
    var dictationRequestID: UUID?
    var lastInsertedRequestID: UUID?
    /// The host is alive (`KeyboardPresenter.isHostAlive`): the "Add to dictionary" offer may show.
    var hostAlive = false
    /// Start would dictate in the keyboard (ARCHITECTURE.md, "In-keyboard dictation (experiment)"): nothing is said
    /// about opening Sorello.
    var startDictatesInKeyboard = false
    /// The in-keyboard attempt the bar shows running: Stop and Cancel act on it alone.
    var localAttemptID: UUID?
    /// The result "Insert last dictation" offers, by id: a host result's request, or an in-keyboard attempt's.
    var chipResultID: UUID?
}

/// The keyboard's I/O queues and the polled reader it alone uses (ARCHITECTURE.md, "Keyboard extension"). The records'
/// reads run on `queue`, which a tap waits for; presence writes and audio route reads run on `sideQueue`, which nothing
/// on the main thread waits for.
private final class KeyboardStoreIO: @unchecked Sendable {
    let queue = DispatchQueue(label: "Sorello.keyboard.store", qos: .userInitiated)
    let sideQueue = DispatchQueue(label: "Sorello.keyboard.side", qos: .utility)
    let store: SharedDictationStore
    /// Touched only on `queue`.
    private var reader: KeyboardStoreReader

    init(store: SharedDictationStore) {
        self.store = store
        reader = KeyboardStoreReader(store: store)
    }

    /// Call on `queue`.
    func read() -> KeyboardStoreSnapshot {
        dispatchPrecondition(condition: .onQueue(queue))
        return reader.read()
    }
}

/// The keyboard side of the protocol in ARCHITECTURE.md. While visible it polls and observes the
/// shared files, writes presence and intents, and claims and inserts results. The decisions come
/// from `KeyboardPresenter` and `KeyboardResultLedger`; this class only sequences them.
@MainActor
final class KeyboardDictationClient: ObservableObject {
    /// The fallback poll while a dictation is in progress (the host's or the keyboard's), and otherwise. `.status` and
    /// `.result` bring changes at once; the poll covers a missed notification and the passage of time.
    static let activePollInterval: TimeInterval = 0.2
    static let idlePollInterval: TimeInterval = 1
    /// Enough for the recording wave to span a landscape bar.
    static let levelHistoryCount = 72
    private static let noticeDuration: TimeInterval = 4

    @Published private(set) var state = KeyboardViewState()

    /// Names this `UIInputViewController` instance in the intents and presence it writes.
    let instanceID = UUID()
    weak var target: KeyboardTextTarget?

    private let configuration = SorelloConfiguration.main
    private var store: SharedDictationStore?
    private var levelReader: SharedLevelReader?
    private var ledger = KeyboardResultLedger()
    /// The result files as last read; most passes decide from it without touching the files.
    private var resultInbox = KeyboardResultInbox()
    private var visibility = KeyboardVisibility.hidden
    /// From `viewWillAppear` until `viewDidDisappear`, hiding included.
    private var isVisible: Bool { visibility.isVisible }
    private var hapticsEnabled = false
    private var keyHapticsEnabled = false
    private var generators: (impact: UIImpactFeedbackGenerator, notification: UINotificationFeedbackGenerator)?
    private var timers: [Timer] = []
    private var io: KeyboardStoreIO?
    /// The status, intent and record the passes decide from, as last read.
    private var snapshot = KeyboardStoreSnapshot()
    private var reads = CoalescedReads()
    private var pollTimer: Timer?
    private var pollsActive = false
    /// The last pass found a result bound to this field: one goes in per pass, and none while the editing side is busy.
    private var autoInsertWaiting = false
    /// 10 Hz `mmap` level-slot sampler, active only while showing a host recording.
    private var levelTimer: Timer?
    private var observations: [DarwinNotifier.Observation] = []
    /// The records behind `state`, so a tap acts on the request the user saw.
    private var shownIntent = StoreRead<KeyboardIntent>.absent
    private var shownStatus = StoreRead<HostStatus>.absent
    /// What "Insert last dictation" offers, decided on every pass that delivers results.
    private var offeredChip = OfferedChip.none
    private var launcherFailed = false
    /// The record request this instance last bounced to Sorello: until the host picks it up, Start stays Start
    /// (`KeyboardPresenter.shownMode`).
    private var bouncedRequestID: UUID?
    /// A short-lived notice. `namesWord`: it names a word sent to the dictionary, so hiding forgets it with the word.
    private struct Notice {
        var text: String
        var until: Date
        var namesWord: Bool
    }
    private var notice: Notice?
    private var levels: [Float] = []
    private var levelSerial = 0
    private var lastInsertedRequestID: UUID?
    private var automaticInsertion: KeyboardInsertion?
    private var levelSampledAt: Date?
    private var lastLevelSequence: UInt64?
    /// The word handed to the app and the record's id, until its outcome arrives or the keyboard hides
    /// (ARCHITECTURE.md, "Dictation corrections", Accepting). In memory only.
    private var pendingWord: (id: UUID, word: String)?
    /// When the keyboard next judges `added-word.json` while visible ("Files", One added word).
    private var addedWordPurge: Timer?
    /// How long "Adding “word”…" may show while the app decides; its outcome replaces it sooner.
    private static let addingNoticeDuration: TimeInterval = 10
    #if SORELLO_KEYBOARD_DICTATION
    /// In-keyboard dictation (ARCHITECTURE.md, "In-keyboard dictation (experiment)"), made when first needed.
    private var local: KeyboardLocalDictation?
    /// Whether the in-keyboard dictation ran at its last change, so its start and its end reach the target once each.
    private var localWasRunning = false
    /// `keyboardDictationEnabled` and the app's microphone permission, read when the keyboard appears and at a tap.
    private var keyboardDictationEnabled = false
    private var microphoneGranted = false
    /// The shared `useBuiltInMicrophone`, read when the keyboard appears, for the held microphone; a tap reads it afresh.
    private var useBuiltInMicrophone = true
    /// Bluetooth headphones as the held microphone sees them, through the receiver's blips at each switch.
    private var headphones = KeyboardMicrophoneHold.HeadphonesWatch()
    /// The app's `Model/bundle.json` is readable from the keyboard, as of when the keyboard appeared.
    private var modelCarried = false
    /// From `viewWillDisappear` until the keyboard appears again: no in-keyboard dictation starts meanwhile.
    private var hiding: Bool { visibility.isHiding }
    /// Once `viewDidAppear` has run: standby web-view warming waits until then so `viewWillAppear` stays fast.
    private var hasAppeared: Bool { visibility.hasAppeared }
    /// The last in-keyboard attempt, and when it began, for Cancel's bud and Undo (`dictationRequestID`).
    private var lastLocalAttempt: (id: UUID, at: Date)?
    /// Unfinished records of another keyboard process this process has handled, by attempt id: each sends one tap to
    /// the host, even if its rewrite as abandoned failed.
    private static var handledAbandonedAttempts: Set<UUID> = []
    private var refreshQueued = false
    /// The audio route's outputs, read when the keyboard appears and at each route change, never polled.
    private var routeOutputs: [KeyboardMicrophoneHold.Output] = []
    /// `AVAudioSession.isOtherAudioPlaying`, read with the route, and only while Bluetooth headphones are in it.
    private var otherAudioPlaying = false
    private var routeObserver: NSObjectProtocol?
    /// Names this appearance's route observation: a read from an earlier one is ignored.
    private var routeObservation: UUID?
    /// The last pass would have asked for the route (the held microphone's other conditions hold): the poll reads it too.
    private var routeMatters = false
    private var headphonesGraceEnd: Timer?
    /// A memory warning arrived during this appearance (even before `local` was lazily created): keep standby and
    /// Bluetooth hold suppressed until the keyboard next appears.
    private var memoryWarned = false
    #endif

    private var notifier: DarwinNotifier? { configuration.map(DarwinNotifier.init(configuration:)) }

    /// Haptics need Full Access and the user's setting; the keys use the same rule with their own setting.
    var hapticsAllowed: Bool { hapticsEnabled }
    var keyHapticsAllowed: Bool { keyHapticsEnabled }

    private var access: KeyboardAccess {
        guard target?.hasFullAccess == true else { return .noFullAccess }
        return store == nil ? .containerUnavailable : .fullAccess
    }

    // MARK: Lifecycle

    /// Call from `viewWillAppear`. Polling, presence and observations run only while visible.
    func start() {
        // Appearing whatever the access, so nothing a hide set outlives this; a cancelled hide keeps what runs.
        guard visibility.appear() else { return }
        #if SORELLO_KEYBOARD_DICTATION
        memoryWarned = false
        #endif
        if store == nil, let configuration { store = SharedDictationStore(configuration: configuration) }
        if levelReader == nil, let store { levelReader = store.makeLevelReader() }
        if io == nil, let store { io = KeyboardStoreIO(store: store) }
        hapticsEnabled = false
        keyHapticsEnabled = false
        // Without Full Access the mode cannot change while visible, so nothing needs polling.
        if access == .fullAccess, let configuration, let notifier {
            let settings = SorelloSettings(configuration: configuration)
            hapticsEnabled = settings?.hapticsEnabled ?? false
            keyHapticsEnabled = settings?.keyHapticsEnabled ?? false
            #if SORELLO_KEYBOARD_DICTATION
            keyboardDictationEnabled = settings?.keyboardDictationEnabled ?? false
            microphoneGranted = AVAudioApplication.shared.recordPermission == .granted
            useBuiltInMicrophone = settings?.useBuiltInMicrophone ?? true
            modelCarried = KeyboardSpeech.carriedModel() != nil
            if keyboardDictationEnabled, useBuiltInMicrophone { observeRoute() }
            #endif
            observations = [notifier.observe(.status) { [weak self] in self?.requestRead() },
                            notifier.observe(.result) { [weak self] in self?.resultPosted() }]
            let presence = Timer.mainLoop(after: DictationProtocol.keyboardPresenceInterval, repeats: true,
                                          tolerance: 0.05) { [weak self] timer in
                guard let self else { return timer.invalidate() }
                self.writePresence()
            }
            timers = [presence]
            syncPollTimer(active: false)
            writePresence()
            // The keyboard deletes an expired added word when it appears ("Files", One added word).
            purgeAddedWord()
        }
        refresh()
    }

    #if SORELLO_KEYBOARD_DICTATION
    /// Call from `viewDidAppear`: allows warm standby to open after keyboard presentation has finished.
    func didAppear() {
        guard visibility.didAppear() else { return }
        pass()
    }

    /// Call from `viewWillDisappear`: hiding ends an in-keyboard dictation at once, and its waiting text goes.
    func willHide() {
        visibility.willHide()
        memoryWarned = false
        headphones.reset()
        local?.hide()
        offeredChip.withdrawLocal()
    }

    /// Whether this controller currently has an active in-keyboard dictation attempt.
    var isLocalDictationRunning: Bool { local?.isRunning == true }

    /// A memory warning: releases any standby web view and held Bluetooth capture (suppressing both until the next
    /// appearance, even before `local` is lazily created), counts the warning if a dictation runs, and releases the
    /// shared speech engine when no controller is running a dictation.
    func memoryWarning() {
        memoryWarned = true
        local?.memoryWarning()
    }
    #endif

    /// Call from `viewDidDisappear`.
    func stop() {
        #if SORELLO_KEYBOARD_DICTATION
        willHide()
        #endif
        visibility.hide()
        timers.forEach { $0.invalidate() }
        timers = []
        pollTimer?.invalidate()
        pollTimer = nil
        snapshot = KeyboardStoreSnapshot()
        #if SORELLO_KEYBOARD_DICTATION
        if let routeObserver { NotificationCenter.default.removeObserver(routeObserver) }
        routeObserver = nil
        routeObservation = nil
        routeMatters = false
        routeOutputs = []
        otherAudioPlaying = false
        headphonesGraceEnd?.invalidate()
        headphonesGraceEnd = nil
        #endif
        levelTimer?.invalidate()
        levelTimer = nil
        levelReader?.close()
        observations.forEach { $0.cancel() }
        observations = []
        levels = []
        levelSerial = 0
        levelSampledAt = nil
        lastLevelSequence = nil
        // Hiding forgets the word on its way, and every notice that names it; an outcome that arrives later shows
        // nothing. A notice already cleared can still be on the bar (Undo publishes only itself): it goes too.
        pendingWord = nil
        if notice?.namesWord ?? true {
            notice = nil
            state.notice = nil
        }
        addedWordPurge?.invalidate()
        addedWordPurge = nil
        // No field identity outlives the keyboard being visible: a request bound to a field is never
        // auto-inserted after hiding (it stays available as "Insert last dictation").
        automaticInsertion = nil
        ledger.forgetFieldBindings()
        offeredChip = .none
        // No transcript stays in memory while hidden; the next appearance reads the files again.
        resultInbox.reset()
    }

    /// Call from `viewWillAppear` and `textDidChange`: a new field invalidates bindings to others.
    func documentChanged(to documentID: UUID?) {
        ledger.documentChanged(to: documentID)
        #if SORELLO_KEYBOARD_DICTATION
        local?.focus(documentID)
        #endif
    }

    // MARK: Actions

    /// `shown`: the state the bar drew the tapped control from. Returns whether an in-keyboard dictation the bar showed
    /// was stopped (false for every other tap).
    @discardableResult
    func micTapped(shown: KeyboardViewState? = nil) -> Bool {
        notice = nil
        #if SORELLO_KEYBOARD_DICTATION
        // The in-keyboard dictation the bar showed takes the tap, whatever the host publishes; once it has ended, the
        // tap does nothing. A Start drawn before one began does nothing either.
        if let attempt = (shown ?? state).localAttemptID {
            let stopped = local?.stop(attempt) ?? false
            refresh()
            return stopped
        }
        if local?.isRunning == true || hiding {
            refresh()
            return false
        }
        switch state.mode {
        case .ready, .preparingModel, .hostUnavailable, .error:
            switch routeTap() {
            case .keyboard:
                refresh()
                return false
            case .host(let status, let intent):
                // As a host tap, from the same fresh status and intent the route read.
                let now = Date()
                actAsHostTap(in: KeyboardPresenter.shownMode(
                    KeyboardPresenter.mode(access: access, status: status, intent: intent, now: now),
                    bouncedRequestID: bouncedRequestID, intent: intent, status: status), status: status, intent: intent)
                refresh()
                return false
            case .notConsidered: break
            }
        default:
            break
        }
        #endif
        actAsHostTap(in: state.mode)
        refresh()
        return false
    }

    /// The mic tap's host path ("Mic tap"), for the mode `mode`; an error starts from `status`, and a finish names
    /// `intent`'s request (the shown ones if nil).
    private func actAsHostTap(in mode: KeyboardMode, status: StoreRead<HostStatus>? = nil,
                              intent: StoreRead<KeyboardIntent>? = nil) {
        switch mode {
        case .ready, .preparingModel: startDictation(openingHost: false)
        case .hostUnavailable: startDictation(openingHost: true)
        case .error:
            // The error is informational; start the way the host's current state allows.
            startAsHostTap(status: status)
        case .starting, .recording: send(.finish, requestID: intent?.value?.requestID)
        case .voiceNote: stopNote()
        case .transcribing, .waitingForModel, .needsFullAccess, .configurationError, .incompatible: break
        }
    }

    /// Stop note: a request of its own, which needs no authentication and binds nothing (ARCHITECTURE.md, "Keyboard
    /// extension", Stop note).
    private func stopNote() {
        guard let store, write(KeyboardIntent(requestID: UUID(), action: .stopNote, keyboardInstanceID: instanceID,
                                              issuedAt: Date()), to: store) else { return }
        notifier?.post(.intent)
        playHaptic(.press)
    }

    func cancelTapped(shown: KeyboardViewState? = nil) {
        notice = nil
        #if SORELLO_KEYBOARD_DICTATION
        if let attempt = (shown ?? state).localAttemptID {
            local?.cancel(attempt)
            return refresh()
        }
        if local?.isRunning == true { return refresh() }
        #endif
        switch state.mode {
        case .starting, .recording, .transcribing, .waitingForModel: send(.cancel)
        default: break
        }
        refresh()
    }

    /// The "Insert last dictation" chip: claims the offered result and inserts it into this field.
    func insertLastDictation(shown: KeyboardViewState? = nil) {
        notice = nil
        #if SORELLO_KEYBOARD_DICTATION
        // The chip acts on the result it showed, by id, and does nothing if that one has expired or been taken.
        let shownChip = (shown ?? state).chipResultID
        guard local?.isRunning != true, let shownChip else { return refresh() }
        if offeredChip != .host(shownChip) {
            if let local, let store, let target, !target.isEditingBusy {
                // Checked again right before the text is delivered: the host owning the microphone drops it.
                if KeyboardDictationRoute.hostOwnsMicrophone(access: access, status: store.readStatus(),
                                                             intent: store.readIntent(), instanceID: instanceID, now: Date()) {
                    local.dropText(shownChip)
                } else if let result = local.takeOfferedText(shownChip) {
                    var context = target.contextBeforeInput
                    insertLocal(result, context: &context, automatic: false)
                }
            }
            return refresh()
        }
        #endif
        if let store, let target, !target.isEditingBusy, let requestID = offeredChip.hostRequestID {
            let read = store.readResult(requestID: requestID)
            if let result = read.value,
               ledger.disposition(of: result, documentID: target.documentID, now: Date()) != .ignore {
                var context = target.contextBeforeInput
                insert(result, context: &context, automatic: false)
            } else if read == .absent {
                // Removed elsewhere: stop offering it, so the pass below offers the next result.
                resultInbox.discard([requestID])
            }
        }
        refresh()
    }

    /// "Undo": removes the last inserted dictation, progressively, while it is still owned.
    func undoLastDictation() {
        notice = nil
        guard target?.canUndoLastDictation == true else { return publishUndoState() }
        target?.undoLastDictation()
        playHaptic(.press)
        publishUndoState()
    }

    /// Whether Undo can be offered changed. Updates only that, without reading the shared files or
    /// delivering a result, so an invalidation inside an edit can never insert text before the edit
    /// runs.
    func publishUndoState() {
        let canUndo = target?.canUndoLastDictation == true
        guard canUndo != state.canUndo else { return }
        state.canUndo = canUndo
    }

    /// The user tapped "Add “word” to dictionary" (ARCHITECTURE.md, "Dictation corrections", Accepting): the word, its
    /// dictation and range go to the app in `added-word.json`, `.addedWord` wakes it, and the word waits in memory
    /// for the app's outcome. A failed write says so.
    func addToDictionary(_ offer: DictationCorrectionOffer) {
        guard access == .fullAccess, let store else { return }
        let word = AddedWord(id: UUID(), requestID: offer.requestID, word: offer.word,
                             replacedStart: offer.replacedWords.lowerBound, replacedEnd: offer.replacedWords.upperBound,
                             issuedAt: Date())
        do {
            try store.writeAddedWord(word)
        } catch {
            pendingWord = nil
            show(KeyboardMessages.couldNotAdd(offer.word), namesWord: true)
            playHaptic(.failure)
            refresh()
            return
        }
        notifier?.post(.addedWord)
        pendingWord = (word.id, offer.word)
        show(KeyboardMessages.addingWord(offer.word), for: Self.addingNoticeDuration, namesWord: true)
        playHaptic(.press)
        scheduleAddedWordPurge(at: word.issuedAt + DictationProtocol.addedWordTTL)
        refresh()
    }

    /// Judges `added-word.json` where it lies and removes it only once it has expired; while visible, again at its
    /// deadline, or `cleanupRetryInterval` after a failed removal, until it is gone.
    private func purgeAddedWord() {
        addedWordPurge?.invalidate()
        addedWordPurge = nil
        guard isVisible, access == .fullAccess, let store else { return }
        switch store.purgeExpiredAddedWord(now: Date()) {
        case .absent, .removed: break
        case .kept(let deadline): scheduleAddedWordPurge(at: deadline)
        case .failed: scheduleAddedWordPurge(at: Date() + KeyboardResultInbox.cleanupRetryInterval)
        }
    }

    private func scheduleAddedWordPurge(at date: Date) {
        addedWordPurge?.invalidate()
        // Just past the deadline, so the file is no longer fresh when it is judged.
        addedWordPurge = Timer.mainLoop(after: max(date.timeIntervalSinceNow, 0) + 0.05) { [weak self] _ in
            self?.purgeAddedWord()
        }
    }

    /// The app's outcome for the word on its way, once the status names it.
    private func showAddedWordOutcome(_ status: StoreRead<HostStatus>) {
        guard let pending = pendingWord, let outcome = status.value?.addedWord, outcome.id == pending.id else { return }
        pendingWord = nil
        show(KeyboardMessages.addedWord(pending.word, outcome: outcome.outcome, strength: outcome.strength), namesWord: true)
        playHaptic(outcome.outcome == .added ? .success : .failure)
    }

    /// "Open Sorello" in the menu: the same launcher as the bounce, without a dictation request.
    func openSorello() {
        notice = nil
        var attempted = false
        if let url = configuration?.dictateURL, let target {
            attempted = target.openContainingApp(url) { [weak self] opened in
                guard let self, !opened else { return }
                self.launcherFailed = true
                self.show(KeyboardMessages.openSorello)
                self.refresh()
            }
        }
        if !attempted {
            launcherFailed = true
            show(KeyboardMessages.openSorello)
        }
        refresh()
    }

    /// Starts the way the host's state allows ("Mic tap"), as a tap on Start would.
    private func startAsHostTap(status: StoreRead<HostStatus>? = nil) {
        switch KeyboardPresenter.mode(access: access, status: status ?? shownStatus, intent: .absent, now: Date()) {
        case .ready, .preparingModel: startDictation(openingHost: false)
        case .hostUnavailable: startDictation(openingHost: true)
        default: break
        }
    }

    #if SORELLO_KEYBOARD_DICTATION
    private enum TapRoute {
        /// An in-keyboard dictation started.
        case keyboard
        /// The host's path, from this freshly read status and intent.
        case host(StoreRead<HostStatus>, StoreRead<KeyboardIntent>)
        /// The experiment is off here: the tap goes on as it always has.
        case notConsidered
    }

    /// The route at a tap that would start (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Route), from the
    /// freshly read status and intent. A record another keyboard process left unfinished is first rewritten as
    /// abandoned, and that one tap goes to the host.
    private func routeTap() -> TapRoute {
        guard keyboardDictationEnabled, access == .fullAccess, let store, let target else { return .notConsidered }
        microphoneGranted = AVAudioApplication.shared.recordPermission == .granted
        var unfinished = false
        if let attempt = unhandledUnfinishedRecord(store.readKeyboardDictation()) {
            // Handled once per process, even if the rewrite fails.
            Self.handledAbandonedAttempts.insert(attempt)
            _ = store.abandonUnfinishedKeyboardDictation(notWrittenBy: KeyboardLocalDictation.processID)
            unfinished = true
        }
        let status = store.readStatus()
        let intent = store.readIntent()
        let decision = KeyboardDictationRoute.decide(
            access: access, status: status, intent: intent, instanceID: instanceID, now: Date(),
            conditions: routeConditions(unfinishedRecord: unfinished))
        guard decision == .keyboard, let local = localDictation() else { return .host(status, intent) }
        // Another dictation's start ends the watch of the last one.
        target.dictationStarting()
        let settings = configuration.flatMap(SorelloSettings.init(configuration:))
        local.start(documentID: target.documentID, useBuiltInMicrophone: settings?.useBuiltInMicrophone ?? true)
        playHaptic(.press)
        return .keyboard
    }

    /// The attempt id of a record another keyboard process left unfinished that this process has not handled yet.
    private func unhandledUnfinishedRecord(_ read: StoreRead<KeyboardDictationRecord>) -> UUID? {
        guard let record = read.value, let attempt = record.attemptID,
              record.isUnfinished(byAnotherProcessThan: KeyboardLocalDictation.processID),
              !Self.handledAbandonedAttempts.contains(attempt) else { return nil }
        return attempt
    }

    private func routeConditions(unfinishedRecord: Bool) -> KeyboardDictationRoute.Conditions {
        KeyboardDictationRoute.Conditions(
            hasFullAccess: target?.hasFullAccess == true, enabled: keyboardDictationEnabled,
            microphoneGranted: microphoneGranted, modelCarried: modelCarried,
            lastEndedCaptureUnavailable: local?.lastEndedCaptureUnavailable ?? false,
            unfinishedRecordOfAnotherProcess: unfinishedRecord)
    }

    /// The in-keyboard dictation, made the first time it is needed.
    private func localDictation() -> KeyboardLocalDictation? {
        if let local { return local }
        guard let store, let model = KeyboardSpeech.carriedModel() else { return nil }
        let instanceID = self.instanceID
        let made = KeyboardLocalDictation(store: store, modelDirectory: model, hooks: .init(
            container: { [weak self] in self?.target?.feedbackView },
            hostOwnsMicrophone: { [weak self] in
                guard let self, let store = self.store else { return false }
                return KeyboardDictationRoute.hostOwnsMicrophone(access: self.access, status: store.readStatus(),
                                                                 intent: store.readIntent(), instanceID: instanceID,
                                                                 now: Date())
            },
            ruleOptions: { [weak self] in
                let settings = self?.configuration.flatMap(SorelloSettings.init(configuration:))
                return TextRuleOptions(pressEnterCommand: settings?.pressEnterEnabled ?? true,
                                       spokenNumbers: settings?.spokenNumbersEnabled ?? true,
                                       spokenDelimiters: settings?.spokenDelimitersEnabled ?? true, promptTag: "")
            },
            handToHost: { [weak self] field in
                // Nothing was heard: on as a host tap, if the keyboard still shows the tap's field.
                guard let self, self.isVisible, !self.hiding, self.target?.documentID == field, let store = self.store
                else { return }
                self.startAsHostTap(status: store.readStatus())
                // Its pass shows the record just written, after the one the dictation's change asks for.
                DispatchQueue.main.async { [weak self] in self?.refresh() }
            },
            noSpeech: { [weak self] in self?.show(KeyboardMessages.noSpeech) },
            level: { [weak self] level in self?.heardLocally(level) },
            changed: { [weak self] in self?.localDictationChanged() }))
        local = made
        return made
    }

    /// The in-keyboard dictation's mode or waiting text may have changed; its start and end go to the target.
    private func localDictationChanged() {
        let running = local?.isRunning == true
        if running != localWasRunning {
            localWasRunning = running
            if running {
                target?.localDictationStarted()
            } else {
                target?.localDictationEnded(keyboardShown: isVisible && !hiding)
            }
        }
        refreshSoon()
    }

    /// The held microphone (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Capture, Held microphone), judged at
    /// every pass. The route, as last read, counts only when everything else holds; only then does the poll read it.
    private func updateHeldMicrophone(tapDictatesInKeyboard: Bool) {
        var conditions = KeyboardMicrophoneHold.Conditions(
            visible: isVisible && !hiding, tapDictatesInKeyboard: tapDictatesInKeyboard,
            useBuiltInMicrophone: useBuiltInMicrophone, bluetoothHeadphones: false,
            dictationCapturing: local?.isCapturing == true,
            secondsSinceCaptureClosed: local?.captureClosedAt.map { ProcessInfo.processInfo.systemUptime - $0 },
            heldCaptureReported: memoryWarned || local?.heldCaptureReported == true,
            otherAudioPlaying: false, holding: local?.isHolding == true)
        routeMatters = conditions.visible && tapDictatesInKeyboard && useBuiltInMicrophone && !conditions.dictationCapturing
            && !conditions.heldCaptureReported
        if routeMatters {
            conditions.bluetoothHeadphones = headphones.observe(
                KeyboardMicrophoneHold.bluetoothHeadphones(in: routeOutputs), at: ProcessInfo.processInfo.systemUptime)
            // Asked only for a hold about to open.
            if conditions.bluetoothHeadphones, !conditions.holding {
                conditions.otherAudioPlaying = otherAudioPlaying
            }
        }
        let holding: Bool
        if KeyboardMicrophoneHold.shouldHold(conditions) {
            localDictation()?.hold(true)
            holding = local?.isHolding == true
        } else {
            local?.hold(false)
            holding = false
        }
        let standby = KeyboardMicrophoneHold.StandbyConditions(
            visible: conditions.visible && hasAppeared, tapDictatesInKeyboard: tapDictatesInKeyboard,
            dictationRunning: local?.isRunning == true, holding: holding,
            standbyUnavailable: memoryWarned || local?.standbyUnavailable == true)
        if KeyboardMicrophoneHold.shouldWarmStandby(standby) {
            localDictation()?.warmStandby(true)
        } else {
            local?.warmStandby(false)
        }
    }

    /// Reads the route now, off the main thread, and again at every `routeChangeNotification`, which AVFAudio posts on
    /// a thread of its own. The notification is a hint, as the Darwin ones are: the poll reads the route too while it
    /// matters (`readRouteIfItMatters`). Every read runs on the side queue, which hands the outputs to the main thread
    /// in the order read.
    private func observeRoute() {
        guard routeObserver == nil else { return }
        let observation = UUID()
        routeObservation = observation
        routeObserver = NotificationCenter.default.addObserver(
            forName: AVAudioSession.routeChangeNotification, object: nil, queue: nil) { [weak self] _ in
                DispatchQueue.main.async { self?.readRoute() }
            }
        readRoute()
    }

    private func readRoute() {
        guard let observation = routeObservation, let queue = io?.sideQueue else { return }
        queue.async { [weak self] in
            let outputs = Self.currentRouteOutputs()
            // Asked only when it can count: a hold needs headphones.
            let otherAudio = KeyboardMicrophoneHold.bluetoothHeadphones(in: outputs)
                && AVAudioSession.sharedInstance().isOtherAudioPlaying
            DispatchQueue.main.async { self?.routeRead(outputs, otherAudioPlaying: otherAudio, observation: observation) }
        }
    }

    /// The fallback poll's route read, only when a pass would ask for it.
    private func readRouteIfItMatters() {
        if routeMatters { readRoute() }
    }

    private func routeRead(_ outputs: [KeyboardMicrophoneHold.Output], otherAudioPlaying otherAudio: Bool,
                           observation: UUID) {
        guard isVisible, !hiding, routeObservation == observation,
              outputs != routeOutputs || otherAudio != otherAudioPlaying else { return }
        otherAudioPlaying = otherAudio
        // Headphones that leave the route count from the change, not from the last pass that saw them: a switch of the
        // microphone sends the output through the receiver for a moment (`headphonesGrace`).
        let wereIn = KeyboardMicrophoneHold.bluetoothHeadphones(in: routeOutputs)
        let areIn = KeyboardMicrophoneHold.bluetoothHeadphones(in: outputs)
        if wereIn, !areIn {
            _ = headphones.observe(true, at: ProcessInfo.processInfo.systemUptime)
            // A pass once the grace is over, which no route change may bring.
            headphonesGraceEnd?.invalidate()
            headphonesGraceEnd = Timer.mainLoop(after: KeyboardMicrophoneHold.headphonesGrace + 0.05) { [weak self] _ in
                self?.pass()
            }
        } else if areIn {
            headphonesGraceEnd?.invalidate()
            headphonesGraceEnd = nil
        }
        routeOutputs = outputs
        pass()
    }

    /// The audio session's current route's outputs: read only, never configured. Off the main thread: it asks
    /// `mediaserverd`.
    private nonisolated static func currentRouteOutputs() -> [KeyboardMicrophoneHold.Output] {
        AVAudioSession.sharedInstance().currentRoute.outputs.map { port in
            switch port.portType {
            case .bluetoothA2DP: return .bluetoothA2DP
            case .bluetoothLE: return .bluetoothLE
            case .bluetoothHFP: return .bluetoothHFP
            default: return .other
            }
        }
    }

    /// A chunk of the in-keyboard recording: one bar of the wave.
    private func heardLocally(_ level: Float) {
        levels.append(level)
        levelSerial += 1
        levels.removeFirst(max(0, levels.count - Self.levelHistoryCount))
        refreshSoon()
    }

    /// A pass after the current one, from the records as last read: in-keyboard dictation's changes never run a pass
    /// inside another, and never read the files.
    private func refreshSoon() {
        guard !refreshQueued else { return }
        refreshQueued = true
        DispatchQueue.main.async { [weak self] in
            self?.refreshQueued = false
            self?.pass()
        }
    }

    /// An in-keyboard text, inserted as a host result is, without a correction watch.
    private func insertLocal(_ result: DictationResult, context: inout String?, automatic: Bool) {
        guard let target else { return }
        let text = TextInsertionFormatter.text(for: result, contextBefore: context, contextAfter: target.contextAfterInput)
        guard !text.isEmpty else { return show(KeyboardMessages.noSpeech) }
        let sentAt = Date()
        target.insert(text, watching: nil)
        if automatic {
            automaticInsertion = KeyboardInsertion(hostRequestID: nil, createdAt: result.createdAt, sentAt: sentAt)
            writePresence()
        }
        lastInsertedRequestID = result.requestID
        context = (context ?? "") + text
        local?.inserted(result.requestID)
        playHaptic(.success)
    }
    #endif

    private func startDictation(openingHost: Bool) {
        guard let store else { return }
        // Another dictation's start ends the watch of the last one.
        target?.dictationStarting()
        let requestID = UUID()
        guard write(KeyboardIntent(requestID: requestID, action: .record, keyboardInstanceID: instanceID,
                                   issuedAt: Date()), to: store) else { return }
        // Started in this field, so bound to it: a host auto-finish lands here if the keyboard stays
        // visible in this field.
        ledger.bindRecord(requestID: requestID, documentID: target?.documentID)
        bouncedRequestID = openingHost ? requestID : nil
        playHaptic(.press)
        guard openingHost else {
            // After the frame that starts the island's grow: the host's start (capture, the Live Activity) then runs
            // beside the spring rather than ahead of its first frames.
            DispatchQueue.main.async { [notifier] in notifier?.post(.intent) }
            return
        }
        // No `.intent` post: a background host without a session would reject the request before
        // the app reaches the foreground and admits it.
        var attempted = false
        if let url = configuration?.dictateURL, let target {
            attempted = target.openContainingApp(url) { [weak self] opened in
                if !opened { self?.launchFailed() }
            }
        }
        if !attempted { launchFailed() }
    }

    private func launchFailed() {
        launcherFailed = true
        playHaptic(.failure)
        refresh()
    }

    /// `finish` or `cancel` for the request on screen, under the stale-writer guard.
    /// `requestID`: the request a fresh read showed; the one on screen if nil.
    private func send(_ action: KeyboardIntent.Action, requestID: UUID? = nil) {
        guard let store, let requestID = requestID ?? shownIntent.value?.requestID,
              KeyboardPresenter.mayWrite(action, requestID: requestID, currentIntent: store.readIntent()),
              write(KeyboardIntent(requestID: requestID, action: action, keyboardInstanceID: instanceID,
                                   issuedAt: Date()), to: store)
        else { return }
        if action == .finish { ledger.bindFinish(requestID: requestID, documentID: target?.documentID) }
        notifier?.post(.intent)
        playHaptic(.press)
    }

    private func write(_ intent: KeyboardIntent, to store: SharedDictationStore) -> Bool {
        do {
            try store.writeIntent(intent)
            return true
        } catch {
            show(KeyboardMessages.storeWriteFailed)
            playHaptic(.failure)
            return false
        }
    }

    /// On the side queue: the main thread never waits for the write.
    private func writePresence() {
        guard isVisible, access == .fullAccess, let io else { return }
        let now = Date()
        if automaticInsertion?.isRecent(at: now) == false { automaticInsertion = nil }
        let presence = KeyboardPresence(keyboardInstanceID: instanceID, seenAt: now, insertion: automaticInsertion)
        io.sideQueue.async { try? io.store.writePresence(presence) }
    }

    // MARK: Passes

    /// `.result` arrived: the next pass reads the result files.
    private func resultPosted() {
        resultInbox.resultPosted()
        requestRead()
    }

    /// Reads the records now, on the main thread, then runs a pass: for the keyboard appearing and for a tap, whose
    /// pass must show what it just wrote. A background read in flight is dropped (`CoalescedReads`).
    func refresh() {
        guard isVisible, target != nil else { return }
        if access == .fullAccess, let io {
            snapshot = io.queue.sync { io.read() }
            reads.supersede()
        }
        pass()
    }

    /// Reads the records on the I/O queue, then runs a pass on the main thread: for the poll and the notifications.
    /// Requests made while a read runs become one more read after it.
    private func requestRead() {
        guard isVisible, access == .fullAccess, io != nil else { return pass() }
        if reads.request() { startRead() }
    }

    private func startRead() {
        guard let io else { return }
        io.queue.async { [weak self] in
            let read = io.read()
            DispatchQueue.main.async { self?.readFinished(read) }
        }
    }

    private func readFinished(_ read: KeyboardStoreSnapshot) {
        let finish = reads.finish()
        // Started even while hidden, so the reads always settle; no request starts one then.
        if finish.startAnother { startRead() }
        guard finish.useResult, isVisible, access == .fullAccess else { return }
        snapshot = read
        pass()
    }

    /// One pass, from the records as last read: compute the mode, deliver results and publish. The result files are
    /// read only when `KeyboardResultInbox` says one may have arrived or expired.
    private func pass() {
        guard isVisible, let target else { return }
        let now = Date()
        let access = self.access
        let documentID = target.documentID
        // Also catches a focus change whose `textDidChange` has not arrived yet.
        ledger.documentChanged(to: documentID)
        var status = StoreRead<HostStatus>.absent
        var intent = StoreRead<KeyboardIntent>.absent
        var liveLevel: SharedLevelSample?
        if access == .fullAccess {
            status = snapshot.status
            intent = snapshot.intent
            if status.value?.dictation?.phase == .recording {
                liveLevel = levelReader?.read(expectedHostRunID: status.value?.hostRunID)
            }
        }
        // Displaying a request never binds it, so a new instance in another app cannot auto-insert it.
        #if SORELLO_KEYBOARD_DICTATION
        var mode = KeyboardPresenter.shownMode(
            KeyboardPresenter.mode(access: access, status: status, intent: intent, liveLevel: liveLevel, now: now),
            bouncedRequestID: bouncedRequestID, intent: intent, status: status)
        var startDictatesInKeyboard = false
        if let local {
            local.focus(documentID)
            // Revoked on the first status read in which the host owns the microphone.
            if local.isRunning, KeyboardDictationRoute.hostOwnsMicrophone(access: access, status: status, intent: intent,
                                                                          instanceID: instanceID, now: now) {
                local.hostOwnsMicrophone()
            }
            // While one runs, or shows its failure, the host's status does not change the mode.
            if let localMode = local.mode { mode = localMode }
            if let attempt = local.runningAttemptID, lastLocalAttempt?.id != attempt { lastLocalAttempt = (attempt, now) }
        }
        if mode == .hostUnavailable, keyboardDictationEnabled, access == .fullAccess {
            // Read only: the tap itself rewrites an unfinished record.
            startDictatesInKeyboard = KeyboardDictationRoute.decide(
                access: access, status: status, intent: intent, instanceID: instanceID, now: now,
                conditions: routeConditions(unfinishedRecord: unhandledUnfinishedRecord(snapshot.keyboardDictation) != nil)) == .keyboard
        }
        // A dictation that transcribes or shows its failure does not keep the hold off: the route as the host's state
        // decides it, whenever no dictation's capture is open (with the host's mode shown, as just decided above).
        var holdTapDictatesInKeyboard = startDictatesInKeyboard
        if local?.isCapturing != true, mode != .hostUnavailable, keyboardDictationEnabled, access == .fullAccess {
            holdTapDictatesInKeyboard = KeyboardDictationRoute.decide(
                access: access, status: status, intent: intent, instanceID: instanceID, now: now,
                conditions: routeConditions(unfinishedRecord: unhandledUnfinishedRecord(snapshot.keyboardDictation) != nil)) == .keyboard
        }
        updateHeldMicrophone(tapDictatesInKeyboard: holdTapDictatesInKeyboard)
        #else
        let mode = KeyboardPresenter.shownMode(
            KeyboardPresenter.mode(access: access, status: status, intent: intent, liveLevel: liveLevel, now: now),
            bouncedRequestID: bouncedRequestID, intent: intent, status: status)
        let startDictatesInKeyboard = false
        #endif
        ledger.prune(now: now, keeping: Set([intent.value?.requestID, shownIntent.value?.requestID].compactMap { $0 }))
        if access == .fullAccess { deliverResults(status: status, documentID: documentID, now: now) }
        shownIntent = intent
        shownStatus = status
        showAddedWordOutcome(status)
        #if SORELLO_KEYBOARD_DICTATION
        // The in-keyboard recording's wave comes from its own chunks (`heardLocally`).
        let isHostRecording: Bool
        if local?.isRunning != true {
            sampleLevel(of: mode, status: status, liveLevel: liveLevel, now: now)
            if case .recording = mode { isHostRecording = true } else { isHostRecording = false }
        } else {
            isHostRecording = false
        }
        #else
        sampleLevel(of: mode, status: status, liveLevel: liveLevel, now: now)
        let isHostRecording: Bool
        if case .recording = mode { isHostRecording = true } else { isHostRecording = false }
        #endif
        syncLevelTimer(active: isHostRecording)
        #if SORELLO_KEYBOARD_DICTATION
        syncPollTimer(active: Self.tracksDictation(mode) || autoInsertWaiting || local?.isRunning == true)
        #else
        syncPollTimer(active: Self.tracksDictation(mode) || autoInsertWaiting)
        #endif
        publish(mode, intent: intent, status: status, now: now, startDictatesInKeyboard: startDictatesInKeyboard)
    }

    /// A dictation is in progress, or a result waits to be inserted here: the poll runs at `activePollInterval`.
    private static func tracksDictation(_ mode: KeyboardMode) -> Bool {
        switch mode {
        case .starting, .recording, .transcribing, .waitingForModel: return true
        default: return false
        }
    }

    /// The fallback poll, at the interval for whether a dictation is in progress; rescheduled only when that changes.
    private func syncPollTimer(active: Bool) {
        guard isVisible, access == .fullAccess else {
            pollTimer?.invalidate()
            pollTimer = nil
            return
        }
        guard pollTimer == nil || active != pollsActive else { return }
        pollTimer?.invalidate()
        pollsActive = active
        let interval = active ? Self.activePollInterval : Self.idlePollInterval
        pollTimer = Timer.mainLoop(after: interval, repeats: true, tolerance: interval / 4) { [weak self] timer in
            guard let self else { return timer.invalidate() }
            self.requestRead()
            #if SORELLO_KEYBOARD_DICTATION
            self.readRouteIfItMatters()
            #endif
        }
    }

    private func deliverResults(status: StoreRead<HostStatus>, documentID: UUID?, now: Date) {
        guard let store else { return }
        // Purges, lists and decodes the result files only when a read is due; otherwise the results
        // read earlier stand in for them, so a deferred one is still delivered on a later pass.
        resultInbox.update(from: store, status: status, now: now)
        let plan = ledger.plan(for: resultInbox.results, documentID: documentID, now: now)
        autoInsertWaiting = !plan.autoInsert.isEmpty
        #if SORELLO_KEYBOARD_DICTATION
        if local?.nextBoundText != nil { autoInsertWaiting = true }
        // While one runs, host results are read but none is claimed or inserted, nor offered.
        if local?.isRunning == true {
            offeredChip = .none
            return
        }
        // The chip offers the newest of either kind, decided on every pass whatever the pass then inserts. The ledger
        // never offers a result that would insert nothing.
        offeredChip = .newest(host: plan.manualInsert, local: local?.offeredText)
        // Then oldest first, one per pass, once the editing side is not busy: the local text chosen is the one taken.
        if let local, let target, !target.isEditingBusy, let next = local.nextBoundText,
           plan.autoInsert.first.map({ next.createdAt <= $0.createdAt }) ?? true {
            // The host may own the microphone by now: checked again right before the text is delivered. Then it is
            // dropped, and nothing else is inserted on this pass.
            // Read afresh here, not at the pass's start: the host may have published since.
            if KeyboardDictationRoute.hostOwnsMicrophone(access: access, status: store.readStatus(),
                                                         intent: store.readIntent(), instanceID: instanceID, now: Date()) {
                local.dropText(next.requestID)
            } else if let result = local.takeBoundText(next.requestID) {
                var context = target.contextBeforeInput
                insertLocal(result, context: &context, automatic: true)
            }
            // Expired between the choice and the take: the next pass chooses again.
            return
        }
        #else
        // The ledger never offers a result that would insert nothing.
        offeredChip = .newest(host: plan.manualInsert, local: nil)
        #endif
        // At most one result per pass, oldest first: what it inserts (a Return) can move the host to
        // another field, so each one is bound again right before it is claimed, on a later pass. A result
        // is claimed only to be inserted at once: while a trackpad gesture runs, it stays in the shared
        // files.
        if let next = plan.autoInsert.first, let target, !target.isEditingBusy,
           ledger.disposition(of: next, documentID: target.documentID, now: Date()) == .autoInsert {
            var context = target.contextBeforeInput
            insert(next, context: &context, automatic: true)
        }
        // A consumed request's file is gone, whoever removed it.
        resultInbox.discard(ledger.consumed)
    }

    /// Claim before insert: the result is inserted only if this call deleted its file, so it lands
    /// at most once across keyboard instances and processes.
    private func insert(_ result: DictationResult, context: inout String?, automatic: Bool) {
        guard let store, let target, ledger.claim(requestID: result.requestID, in: store) else { return }
        // Already ends in "\n" when the result presses Enter, even for an empty transcript.
        let text = TextInsertionFormatter.text(for: result, contextBefore: context, contextAfter: target.contextAfterInput)
        guard !text.isEmpty else {
            show(KeyboardMessages.noSpeech)
            return
        }
        // A result that presses Return is not watched for a correction.
        let sentAt = Date()
        target.insert(text, watching: result.pressEnter ? nil : result.requestID)
        if automatic {
            automaticInsertion = KeyboardInsertion(hostRequestID: result.requestID, createdAt: result.createdAt, sentAt: sentAt)
            writePresence()
        }
        lastInsertedRequestID = result.requestID
        // The proxy may not reflect the insertion yet, and a following result's spacing needs it.
        context = (context ?? "") + text
        playHaptic(.success)
    }

    private func sampleLevel(of mode: KeyboardMode, status: StoreRead<HostStatus>, liveLevel: SharedLevelSample?,
                             now: Date) {
        guard case .recording(let level, _) = mode else {
            levels = []
            levelSerial = 0
            levelSampledAt = nil
            lastLevelSequence = nil
            return
        }
        if let hostStatus = status.value, let dictation = hostStatus.dictation,
           let sample = KeyboardPresenter.matchingLiveLevel(liveLevel, status: hostStatus, dictation: dictation, now: now) {
            guard sample.sequence != lastLevelSequence else { return }
            lastLevelSequence = sample.sequence
            levels.append(sample.level)
            levelSerial += 1
            levels.removeFirst(max(0, levels.count - Self.levelHistoryCount))
            return
        }
        // Fallback when `level.shm` has no matching sample: one bar per status heartbeat.
        let sampledAt = status.value?.heartbeatAt
        guard sampledAt != levelSampledAt else { return }
        levelSampledAt = sampledAt
        levels.append(level)
        levelSerial += 1
        levels.removeFirst(max(0, levels.count - Self.levelHistoryCount))
    }

    private func syncLevelTimer(active: Bool) {
        if active && isVisible && access == .fullAccess {
            guard levelTimer == nil else { return }
            levelTimer = Timer.mainLoop(after: 0.1, repeats: true, tolerance: 0.01) { [weak self] timer in
                guard let self else { return timer.invalidate() }
                self.pollLiveLevel()
            }
        } else if let levelTimer {
            levelTimer.invalidate()
            self.levelTimer = nil
        }
    }

    /// Reads the `mmap` shared-memory level slot at 10 Hz during host recording without touching `status.json`.
    private func pollLiveLevel() {
        guard isVisible, access == .fullAccess,
              let hostStatus = shownStatus.value, let dictation = hostStatus.dictation, dictation.phase == .recording,
              case .recording(_, let startedAt) = state.mode
        else { return }
        #if SORELLO_KEYBOARD_DICTATION
        guard local?.isRunning != true else { return }
        #endif
        let now = Date()
        guard let sample = KeyboardPresenter.matchingLiveLevel(
            levelReader?.read(expectedHostRunID: hostStatus.hostRunID),
            status: hostStatus, dictation: dictation, now: now),
              sample.sequence != lastLevelSequence
        else { return }
        lastLevelSequence = sample.sequence
        levels.append(sample.level)
        levelSerial += 1
        levels.removeFirst(max(0, levels.count - Self.levelHistoryCount))
        var next = state
        next.mode = .recording(level: sample.level, startedAt: startedAt)
        next.levels = levels
        next.levelSerial = levelSerial
        state = next
    }

    private func publish(_ mode: KeyboardMode, intent: StoreRead<KeyboardIntent>, status: StoreRead<HostStatus>,
                         now: Date, startDictatesInKeyboard: Bool) {
        var title = KeyboardMessages.title(for: mode, launcherFailed: launcherFailed, dictatesInKeyboard: startDictatesInKeyboard)
        #if SORELLO_KEYBOARD_DICTATION
        // The in-keyboard attempt is the dictation shown when it is newer than the host's request.
        let dictationRequestID = lastLocalAttempt.flatMap { last in
            intent.value.map { $0.issuedAt <= last.at } ?? true ? last.id : nil
        } ?? intent.value?.requestID
        let localAttemptID = local?.runningAttemptID
        #else
        let dictationRequestID = intent.value?.requestID
        let localAttemptID: UUID? = nil
        #endif
        let chipResultID = offeredChip.resultID
        if case .recording = mode, KeyboardPresenter.isModelPreparing(status: status, now: now) {
            title = KeyboardMessages.listeningWhilePreparing
        }
        // A notice is rendered on its own, so no mode (ready included) can hide it.
        if let current = notice, current.until <= now { notice = nil }
        let next = KeyboardViewState(mode: mode, title: title, hint: KeyboardMessages.hint(for: status.value, now: now),
                                     notice: notice?.text,
                                     canInsertLast: chipResultID != nil,
                                     canUndo: target?.canUndoLastDictation == true,
                                     sessionSummary: KeyboardMessages.sessionSummary(for: status.value, now: now),
                                     sessionReady: KeyboardMessages.isSessionReady(status.value, now: now),
                                     spokenStatus: KeyboardMessages.spokenStatus(mode: mode, status: status.value,
                                                                                 launcherFailed: launcherFailed, now: now,
                                                                                 dictatesInKeyboard: startDictatesInKeyboard),
                                     levels: levels, levelSerial: levelSerial, dictationRequestID: dictationRequestID,
                                     lastInsertedRequestID: lastInsertedRequestID,
                                     hostAlive: KeyboardPresenter.isHostAlive(status: status, now: now),
                                     startDictatesInKeyboard: startDictatesInKeyboard, localAttemptID: localAttemptID,
                                     chipResultID: chipResultID)
        guard next != state else { return }
        if mode.phase != state.mode.phase {
            if case .recording = mode { playHaptic(.listening) }
            if case .error = mode { playHaptic(.failure) }
        }
        if UIAccessibility.isVoiceOverRunning {
            if let notice = next.notice, notice != state.notice {
                UIAccessibility.post(notification: .announcement, argument: notice)
            } else if title != state.title {
                UIAccessibility.post(notification: .announcement, argument: title)
            }
        }
        state = next
    }

    private func show(_ text: String, for duration: TimeInterval? = nil, namesWord: Bool = false) {
        notice = Notice(text: text, until: Date().addingTimeInterval(duration ?? Self.noticeDuration),
                        namesWord: namesWord)
    }

    // MARK: Haptics

    private enum Haptic { case press, listening, success, failure }

    private func playHaptic(_ haptic: Haptic) {
        // iOS plays keyboard haptics only with Full Access, and the user can turn them off in Sorello.
        guard hapticsEnabled, let view = target?.feedbackView else { return }
        let generators = self.generators ?? (impact: UIImpactFeedbackGenerator(style: .medium, view: view),
                                             notification: UINotificationFeedbackGenerator(view: view))
        self.generators = generators
        switch haptic {
        case .press: generators.impact.impactOccurred(intensity: 0.6)
        case .listening: generators.impact.impactOccurred()
        case .success: generators.notification.notificationOccurred(.success)
        case .failure: generators.notification.notificationOccurred(.error)
        }
    }
}

private extension KeyboardMode {
    /// The mode with recording details dropped, to compare phases.
    var phase: KeyboardMode {
        if case .recording = self { return .recording(level: 0, startedAt: .distantPast) }
        return self
    }
}
