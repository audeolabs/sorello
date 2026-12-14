import DictationCore
import DictionaryKit
import FileTranscription
import Foundation
import MacPlatform
import MeetingTranscription
import Observation
import Persistence
import SorelloUI
import SpeechEngine
import Synchronization
import TextRules
import VoiceIsolation

/// Where the app keeps its data: the directory and the settings' defaults. The app's are under its bundle
/// identifier; tests and the self-test pass temporary ones.
struct AppStorage {
    let paths: AppPaths
    let defaults: UserDefaults
}

/// What the app knows that no store keeps: what the system says now, and what the windows are in the middle of.
@MainActor
@Observable
final class LiveState {
    /// Whether Sorello is trusted for Accessibility, as last read.
    var accessibilityTrusted = false
    /// The microphones connected now.
    var microphones: [AudioInputDevice] = []
    /// Both windows can record Hold to Talk. Only the one that started a recording owns it.
    enum Recorder: Equatable {
        case settings(ShortcutKind)
        case setup
    }
    var recording: Recorder?
    /// The last refused recording for each action, until the next attempt.
    var refusals: [ShortcutKind: ShortcutRefusal] = [:]
    /// The Run Log entry whose audio is playing.
    var playingID: String?
    /// Run Log entries being transcribed again.
    var retryingIDs: Set<String> = []
    /// The speech model's download, as it last reported; nil in a copy that has no pin to download from.
    var modelDownload: ModelDownloadState?
    /// Whether Sorello may record the screen, as last read, for screen notes.
    var screenRecordingGranted = false
}

/// What the windows ask the app shell to do: show a window or one of its sheets, or quit.
struct Navigation {
    var openMain: @MainActor (MainSection?) -> Void = { _ in }
    var openSetup: @MainActor () -> Void = {}
    var closeSetup: @MainActor () -> Void = {}
    /// Shows the file picker as a sheet on the main window, and hands over the file chosen, if any.
    var chooseAudioFile: @MainActor (_ chosen: @escaping @MainActor (URL) -> Void) -> Void = { _ in }
    /// Shows the save panel as a sheet on the main window, offering `name`, and writes `text` where the user chooses.
    var saveText: @MainActor (String, String, @escaping @MainActor (Bool) -> Void) -> Void = { _, _, done in
        done(false)
    }
    /// Brings a window that is open in front again, as after the system's microphone prompt; a closed one stays shut.
    var bringBack: @MainActor (AppWindow) -> Void = { _ in }
    var showNotice: @MainActor (_ title: String, _ files: [URL]) -> Void = { _, _ in }
    var alert: @MainActor (_ title: String, _ message: String) -> Void = { _, _ in }
    var quit: @MainActor () -> Void = {}
}

/// What Labs' "Only my voice" is made from. The composition puts the isolating engine, over `runtime`'s sessions
/// and `profile`, in front of the session's speech only; files, screen notes, Run Log retries and a recovered
/// dictation are transcribed by the engine itself.
struct VoiceIsolationDependencies {
    var profile: VoiceProfile
    var store: VoiceProfileStore
    var runtime: any VoiceIsolationRuntimeProviding
    /// The models' download, which only the user's Download in Labs starts; nil in a copy with no pin for them.
    var download: (any ModelDownloading)?
    /// Yields each time the runtime discards a damaged pinned bundle.
    var bundleCorrupt: AsyncStream<Void>?
}

/// The composition root (ARCHITECTURE.md, section 2): the only place that knows every module. It builds each object
/// once, from the stores to the session, and passes it where it is needed; there are no singletons. The app shell
/// owns one of these for the app's whole life, and with it the session runtime, which nothing else holds strongly.
@MainActor
final class AppComposition {
    let info: AppInfo
    let platform: AppPlatform
    let paths: AppPaths
    let settings: SettingsStore
    let macros: MacroStore
    let history: HistoryStore
    let meetingDrafts: MeetingDraftStore
    /// A previous launch's unreadable file belongs to no current meeting. Only an explicit opt-out may remove it.
    private var unreadableDraft = false
    let dictionary: DictionaryLibrary
    let speech: any AppSpeech
    /// Transcribes the Transcribe screen's files with `speech`.
    let files: any FileTranscribing
    /// The model's download, made beside the engine; nil in a copy that has no pin to download from.
    let download: (any ModelDownloading)?
    /// The app's updater; nil in a build with no update feed, and in the self-tests and the snapshots.
    let updater: (any Updating)?
    private let defaults: UserDefaults
    let runtime: SessionRuntime
    let corrections: CorrectionCoordinator
    let pill: any PillPresenting
    let live = LiveState()
    let relay: TriggerRelay
    /// Screen notes; nil in a build of the graph given no platform for them, as the tests' and self-tests' are.
    let notes: ScreenNoteCoordinator?
    /// Their adapters.
    let screenNotes: ScreenNotePlatform?
    /// Labs' "Only my voice"; nil in a graph given no dependencies for it, and then dictation is not wrapped.
    let voiceIsolation: VoiceIsolationCoordinator?
    /// Meeting transcripts' adapters; nil in a graph given none, which then has no meeting at all.
    let meetingPlatform: MeetingPlatform?
    /// The meeting; nil exactly when `meetingPlatform` is.
    private(set) var meeting: MeetingRuntime?
    /// What the windows ask of the shell; the shell fills it in.
    var navigation = Navigation()

    private var following: [Following] = []
    private var watching: [Task<Void, Never>] = []
    private var started = false

    /// Builds the whole graph. Nothing starts until `start()`: no tap, no model, no microphone.
    ///
    /// - `speech`: makes the engine over the dictionary store, whose snapshots it reads.
    /// - `download`: the model's download, which nothing starts but the user.
    /// - `updater`: checks for, downloads and installs a newer version, in a build that has an update feed.
    /// - `modelFitsThisMac`: whether the app's pin has a build for this Mac, so a file's transcription can tell a model
    ///   not yet downloaded from none at all. A copy without a pin, given its model directly, has one.
    /// - `pill`: where the pill is drawn; `levels` is the feed it draws the voice from.
    /// - `voiceIsolation`: Labs' "Only my voice", which wraps only the session's speech, and a meeting's Me.
    /// - `meeting`: meeting transcripts' adapters; without them there is no meeting at all.
    init(info: AppInfo, storage: AppStorage, platform: AppPlatform,
         speech makeSpeech: (DictionaryStore) -> any AppSpeech, download: (any ModelDownloading)? = nil,
         updater: (any Updating)? = nil, modelFitsThisMac: Bool = true, pill: any PillPresenting,
         levels: LevelFeed, screenNotes: ScreenNotePlatform? = nil, meeting meetingPlatform: MeetingPlatform? = nil,
         voiceIsolation voiceDeps: VoiceIsolationDependencies? = nil) {
        self.info = info
        self.updater = updater
        defaults = storage.defaults
        self.platform = platform
        paths = storage.paths
        do {
            try paths.prepare()
        } catch {
            // Each store creates the directory it writes into, so the app still works; it is only less private.
            Diagnostics.record("app.dataDirectoryNotPrepared")
        }
        let settings = SettingsStore(defaults: storage.defaults)
        self.settings = settings
        meetingDrafts = MeetingDraftStore(paths: paths)
        let macros = MacroStore(fileURL: paths.macrosFile)
        self.macros = macros
        history = HistoryStore(directory: paths.historyDirectory, isEnabled: { settings.keepRunLog })
        // The vocabulary comes with the model: from the store or the app's own copy when the app has a pin, and only
        // once its manifest is the pinned one; otherwise from a model given on the command line.
        self.download = download
        let encoder = download.map { $0.vocabulary() }
            ?? info.modelDirectory.flatMap { try? BPEEncoder(vocabularyFile: $0.appendingPathComponent("vocabulary.json")) }
        let store = DictionaryStore(fileURL: paths.dictionaryFile, encoder: encoder)
        // Spellings as their Labs switch says from the first snapshot on (DESIGN §3.7, "Labs").
        store.setUsesSpellings(settings.soundsLike)
        let dictionary = DictionaryLibrary(store: store, encoder: encoder)
        self.dictionary = dictionary
        let speech = makeSpeech(store)
        self.speech = speech
        files = speech.fileTranscriber(modelFitsThisMac: modelFitsThisMac)
        self.pill = pill

        let live = self.live
        let textRules: @MainActor @Sendable () -> any TranscriptProcessing = {
            TextRulesSnapshot(settings: settings, macros: macros.macros)
        }
        let voice = voiceDeps.map { deps in
            VoiceIsolationCoordinator(settings: settings, deps: deps, platform: platform, speech: speech, micID: {
                MicrophoneChoice.resolve(live.microphones, chosenID: settings.microphoneID,
                                         avoidBluetooth: settings.avoidBluetoothMicrophone)?.device.id ?? "default"
            }, textRules: textRules)
        }
        voiceIsolation = voice
        // Only the session's speech is isolated, reading the experiment as each stream opens.
        let sessionSpeech: any SpeechTranscribing = if let voice, let voiceDeps {
            VoiceIsolatingSpeechEngine(
                inner: speech, activation: { voice.activation.withLock { $0 } },
                sessionFactory: { [runtime = voiceDeps.runtime, profile = voiceDeps.profile] micID, separate in
                    runtime.makeSession(micID: micID, separateOverlaps: separate, profile: profile)
                },
                onReport: { report in Task { @MainActor in voice.handleReport(report) } })
        } else {
            speech
        }
        let ports = SessionPorts(capture: platform.capture, speech: sessionSpeech, inserter: platform.inserter,
                                 microphone: platform.microphone, frontmostApp: platform.frontmostApp, history: history,
                                 levels: LevelFeedSink(feed: levels), clock: platform.clock)
        let runtime = SessionRuntime(
            ports: ports,
            settings: {
                SessionSettings(settings: settings, dictionaryEditable: dictionary.canEdit,
                                accessibilityTrusted: live.accessibilityTrusted)
            },
            textRules: textRules)
        self.runtime = runtime
        let relay = TriggerRelay(runtime: runtime)
        self.relay = relay
        let corrections = CorrectionCoordinator(
            settings: settings, dictionary: dictionary, engine: speech, clock: platform.clock,
            inputs: .init(session: { [weak runtime] in runtime?.state ?? SessionState() },
                          holdIsDown: { [weak relay] in relay?.holdIsDown ?? false },
                          accessibilityTrusted: { live.accessibilityTrusted }),
            makeWatcher: { onEdit, onAbandon in
                FieldCorrectionWatcher(watcher: CorrectionWatcher(reader: platform.fieldReader, onEdit: onEdit,
                                                                  onAbandon: onAbandon))
            })
        self.corrections = corrections
        relay.observer = { [weak corrections, weak voice] trigger in
            corrections?.triggerArrived(trigger)
            // Escape and a lock or sleep end an enrollment's recording as they would a dictation's.
            if trigger == .cancelPressed || trigger == .systemInterrupted { voice?.cancelEnrollment() }
        }
        self.screenNotes = screenNotes
        self.meetingPlatform = meetingPlatform
        let noteStore = ScreenNoteStore(directory: storage.paths.screenNotesDirectory), noteClock = platform.clock
        let notes = screenNotes.map { notePlatform in
            ScreenNoteCoordinator(
                settings: settings, store: noteStore, platform: notePlatform, clock: noteClock,
                words: { file async throws(FileSpeechFailure) in try await speech.transcribeWords(file: file) },
                microphone: { [weak runtime] in
                    let device = MicrophoneChoice.resolve(live.microphones, chosenID: settings.microphoneID,
                                                          avoidBluetooth: settings.avoidBluetoothMicrophone)
                    return (runtime?.state.microphone == .granted, device?.device.id)
                },
                clipboard: platform.inserter)
        }
        self.notes = notes
        relay.notes = notes

        runtime.onStart = { [weak corrections, weak voice] id, app in
            // Before the session opens the dictation's stream, so the stream carries its id.
            voice?.onDictationStarted(id)
            corrections?.dictationStarted(id, app: app)
        }
        runtime.willInsert = { [weak corrections] id, _, destination in
            await corrections?.willInsert(id, destination: destination)
        }
        runtime.onCompletion = { [weak corrections, weak voice] completion in
            corrections?.dictationCompleted(completion)
            voice?.onDictationCompleted(completion.id, pasted: completion.ending == .insertion(.inserted))
        }
        dictionary.didChange = { [weak corrections] in corrections?.dictionaryChanged() }
        platform.shortcuts.handler = relay

        let clock = platform.clock
        pill.onStop = { [weak runtime] in runtime?.handle(.pillStopClicked, at: clock.now) }
        pill.onCancel = { [weak runtime] in runtime?.handle(.pillCancelClicked, at: clock.now) }
        pill.onNoticeAction = { [weak corrections, weak notes, weak voice] notice, action in
            switch AppNoticeID.owner(of: notice) {
            case .correction: corrections?.noticeAction(notice, action: action)
            case .note: notes?.noticeAction(action)
            case .voice: voice?.noticeAction(notice, action: action)
            case nil: break
            }
        }

        // Last, since a meeting's readiness asks the shell, through `navigation`, to bring the main window back. As
        // General's Allow does, the window comes back once the microphone's prompt is answered, and the session reads
        // the answer.
        let meeting = meetingPlatform.map { meetingPlatform in
            let microphone = platform.microphone, screen = meetingPlatform.permission
            return MeetingRuntime(
                ports: MeetingPorts(
                    capture: meetingPlatform.capture,
                    speech: MeetingVoices(speech: speech, isolation: voiceDeps, activation: {
                        voice?.activation.withLock { $0 }
                            ?? VoiceIsolationActivation(isEnabled: false, separateOverlaps: false, micID: "")
                    }),
                    readiness: { [weak self, weak runtime] in
                        await MeetingNeeds.check(engine: runtime?.engine ?? .preparing,
                                                 modelFitsThisMac: modelFitsThisMac, microphone: microphone,
                                                 screenRecording: screen,
                                                 microphoneAnswered: {
                                                     runtime?.refreshMicrophoneAccess()
                                                     self?.navigation.bringBack(.main)
                                                 })
                    },
                    clock: platform.clock, date: { Date() }),
                // The microphone a dictation started now would record from, and the user's rules.
                request: {
                    MeetingCaptureRequest(microphoneID: MicrophoneChoice.resolve(
                        live.microphones, chosenID: settings.microphoneID,
                        avoidBluetooth: settings.avoidBluetoothMicrophone)?.device.id)
                },
                rules: { TextRuleOptions(settings: settings, macros: macros.macros) })
        }
        self.meeting = meeting
        meeting?.checkpoint = { [weak self] in self?.checkpoint($0) }
        relay.meeting = meeting
        // An enrollment waits while a dictation, a screen note or a meeting has the microphone.
        voice?.isDictating = { [weak runtime, weak notes, weak meeting] in
            (runtime.map { $0.state.capture != CaptureState.idle } ?? false)
                || (notes.map { $0.phase != .idle } ?? false)
                || (meeting.map { $0.state.capture != MeetingState.Capture.idle } ?? false)
        }
    }

    /// Starts the app's work: reads the Run Log, starts the session (which prepares the model), the shortcuts and
    /// the loops that keep the pill and the monitor current. Later calls do nothing.
    func start() {
        guard !started else { return }
        started = true
        live.accessibilityTrusted = platform.accessibility.isTrusted
        live.microphones = platform.microphones.current()
        live.screenRecordingGranted = screenNotes?.permission.isGranted ?? false
        if let meeting {
            if settings.meetingTranscripts && settings.meetingRecovery {
                do {
                    if let draft = try meetingDrafts.read() { meeting.restore(draft) }
                } catch {
                    unreadableDraft = true
                    navigation.alert(String(localized: "Couldn’t read the previous meeting draft"),
                                     String(localized: "Recovery is paused. To delete the draft and start over, turn recovery off and on in Labs."))
                }
            } else {
                if settings.meetingRecovery { settings.meetingRecovery = false }
                checkpoint(nil)
            }
        }
        notes?.start()
        voiceIsolation?.start()
        let history = self.history
        watching.append(Task { await history.load() })
        runtime.start()
        platform.shortcuts.setBindings(settings.shortcutBindings)
        platform.shortcuts.start()
        follow()
        watchSystem()
        watchDownload()
        // The app follows only the feed in its Info.plist: one left in the preferences is removed before the updater
        // could read it.
        defaults.removeObject(forKey: Updates.storedFeedKey)
        updater?.start()
    }

    func setMeetingRecovery(_ enabled: Bool) {
        settings.meetingRecovery = enabled
        checkpoint(enabled ? meeting?.state.meeting : nil)
    }

    private func checkpoint(_ meeting: Meeting?) {
        let enabled = settings.meetingTranscripts && settings.meetingRecovery
        guard !unreadableDraft || !enabled else { return }
        guard let meeting else {
            do {
                try meetingDrafts.remove()
                unreadableDraft = false
            } catch {
                navigation.alert(String(localized: "Couldn’t remove the meeting draft"),
                                 String(localized: "A copy of the transcript may still be on this Mac."))
            }
            return
        }
        guard enabled else { return }
        meetingDrafts.write(meeting) { [weak self] in self?.recoveryFailed() }
    }

    private func recoveryFailed() {
        navigation.alert(String(localized: "Meeting recovery is unavailable"),
                         String(localized: "Sorello will retry after the next line. Use Save… before quitting."))
    }

    /// Starts the model's download. Only the user's Download, in setup or on the General screen, calls this.
    func startDownload() {
        download?.start()
    }

    /// Stops the model's download; what arrived is kept.
    func cancelDownload() {
        download?.cancel()
    }

    /// Re-reads Accessibility trust on demand (when the menu or a window opens) so a change made while the app was
    /// inactive is never hidden behind a cached value, and wakes the trust stream so it resumes polling if revoked.
    func refreshAccessibility() {
        platform.accessibility.recheck()
        let trusted = platform.accessibility.isTrusted
        guard live.accessibilityTrusted != trusted else { return }
        live.accessibilityTrusted = trusted
        if trusted { platform.shortcuts.start() }
    }

    /// The app came to the front: the user may have changed a permission or a login item in System Settings.
    func becameActive() {
        runtime.refreshMicrophoneAccess()
        refreshAccessibility()
        live.screenRecordingGranted = screenNotes?.permission.isGranted ?? false
        platform.shortcuts.start()
        platform.loginItem.refresh()
    }

    /// Lets go of everything before the app quits: no more shortcuts, any recording and any dictation not yet being
    /// pasted thrown away (which releases the microphone and the streams), the correction watch and its audio
    /// dropped, a meeting's capture released, and a clipboard waiting to be put back put back. Returns within `limit`
    /// seconds whatever happens.
    func shutdown(limit: TimeInterval = 3) async {
        for loop in following { loop.stop() }
        following = []
        for task in watching { task.cancel() }
        watching = []
        corrections.quitting()
        voiceIsolation?.stop()
        platform.shortcuts.stop()
        // A recording is discarded by the first cancel, the pipeline by the second (rule 6). A paste already under
        // way is never retracted; it finishes, and its clipboard is restored, before the wait below returns.
        runtime.handle(.cancelPressed, at: platform.clock.now)
        runtime.handle(.cancelPressed, at: platform.clock.now)
        // Whichever comes first: the inserter idle, a meeting's capture released, a screen note still recording stopped
        // and deleted (one being made finishes if it can before the app is gone) and the voice profile's saves written,
        // or the limit. None of the waits can be cancelled, so they are left behind rather than waited for.
        let inserter = platform.inserter, notes = self.notes, voice = voiceIsolation, meeting = self.meeting
        // At once, whatever the inserter is doing: the screen stops being recorded now.
        notes?.cancel()
        let clock = platform.clock
        let first = FirstOnly()
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            let finish: @Sendable () -> Void = {
                if first.claim() { continuation.resume() }
            }
            Task {
                async let idle: Void = inserter.waitUntilIdle()
                async let released: Void? = meeting?.shutdown()
                async let quit: Void? = notes?.quitting()
                async let saved: Void? = voice?.saved()
                _ = await (idle, released, quit, saved)
                await meetingDrafts.flush()
                finish()
            }
            Task {
                try? await clock.sleep(for: limit)
                finish()
            }
        }
    }

    // MARK: - Keeping things current

    private func follow() {
        let runtime = self.runtime, corrections = self.corrections, pill = self.pill, settings = self.settings
        let notes = self.notes, voice = voiceIsolation, meeting = self.meeting
        // The pill: the session's content first; the app's own notices only when the session shows nothing, a
        // suggestion before "Only my voice"'s offer, and that before a screen note's. The offer replaces the
        // session's "Nothing heard", which is what a suppressed dictation would otherwise say.
        following.append(Following {
            let session = runtime.pill
            var nothingHeard = false
            if case .notice(let notice) = session, notice.message == .nothingHeard { nothingHeard = true }
            let choice = Self.pill(session: session == .hidden ? nil : PillDisplay(session), suggestion: corrections.notice,
                                   note: notes?.notice, noteInProgress: notes.map { $0.phase != .idle } ?? false,
                                   voiceNotice: voice?.notice, sessionIsNothingHeard: nothingHeard)
            if choice.preemptsSuggestion { corrections.preempt() }
            pill.show(choice.display)
        })
        // A screen note or a meeting starting takes the microphone from an enrollment.
        if let notes, let voice {
            following.append(Following {
                if notes.phase != .idle { voice.cancelEnrollment() }
            })
        }
        if let meeting, let voice {
            following.append(Following {
                if meeting.state.capture != .idle { voice.cancelEnrollment() }
            })
        }
        // Turning meeting transcripts off stops hearing and forgets the transcript at once (ARCHITECTURE.md, section 15).
        // Nothing waits for the release, which the runtime finishes by itself, so a late step can never reach a meeting
        // started after it. Turning them on starts nothing.
        if let meeting {
            var meetingsOn = settings.meetingTranscripts
            following.append(Following {
                let on = settings.meetingTranscripts
                defer { meetingsOn = on }
                guard meetingsOn && !on else { return }
                settings.meetingRecovery = false
                meeting.stop()
                meeting.clear()
            })
        }
        // The shortcuts the monitor matches follow the settings.
        let shortcuts = platform.shortcuts
        var applied = settings.shortcutBindings
        following.append(Following {
            let bindings = settings.shortcutBindings
            guard bindings != applied else { return }
            applied = bindings
            shortcuts.setBindings(bindings)
        })
        // Sounds-like spellings follow their Labs switch (DESIGN §3.7, "Labs").
        let dictionary = self.dictionary
        var spellingsOn = dictionary.usesSpellings
        following.append(Following {
            let on = settings.soundsLike
            guard on != spellingsOn else { return }
            spellingsOn = on
            dictionary.useSpellings(on)
        })
        // Turning suggestions off stops every part of them at once.
        var suggestionsOn = settings.correctionSuggestions
        following.append(Following {
            let on = settings.correctionSuggestions
            defer { suggestionsOn = on }
            if suggestionsOn && !on { corrections.suggestionsTurnedOff() }
        })
    }

    /// What the pill shows, first of: "Only my voice"'s offer in place of the session's "Nothing heard"; the
    /// session's content; a screen note's notice while one records or is made; a dictionary suggestion; "Only my
    /// voice"'s offer; a screen note's other notices; nothing. The session's content (or the offer in its place) and
    /// a note in progress withdraw a suggestion.
    nonisolated static func pill(session: PillDisplay?, suggestion: PillDisplay.Notice?, note: PillDisplay.Notice?,
                                 noteInProgress: Bool, voiceNotice: PillDisplay.Notice? = nil,
                                 sessionIsNothingHeard: Bool = false) -> (display: PillDisplay, preemptsSuggestion: Bool) {
        if sessionIsNothingHeard, let voiceNotice { return (.notice(voiceNotice), true) }
        if let session { return (session, true) }
        if noteInProgress, let note { return (.notice(note), true) }
        if let suggestion { return (.notice(suggestion), false) }
        if let voiceNotice { return (.notice(voiceNotice), false) }
        if let note { return (.notice(note), false) }
        return (.hidden, false)
    }

    /// Follows the download: once it has put the model in the store, the engine is asked to prepare and the
    /// dictionary takes the vocabulary, without a relaunch. When the engine finds the model missing although the
    /// download said it was here, the download looks again, so it offers itself once more.
    private func watchDownload() {
        guard let download else { return }
        let live = self.live, runtime = self.runtime, dictionary = self.dictionary, speech = self.speech
        live.modelDownload = download.current
        let states = download.states()
        watching.append(Task { @MainActor in
            for await state in states {
                let arrived = state == .installed && live.modelDownload != .installed
                live.modelDownload = state
                guard arrived else { continue }
                if let encoder = download.vocabulary() { dictionary.adoptVocabulary(encoder) }
                Task { await Self.prepareAfterArrival(speech) }
            }
        })
        following.append(Following {
            if runtime.engine == .failed(.modelMissing) && live.modelDownload == .installed { download.refresh() }
        })
    }

    /// Asks the engine to prepare now that the model is in the store. A preparation already under way may have
    /// looked before the model arrived; asking joins it, and if it ends without the model, asking once more starts an
    /// attempt that looks again. Any other ending is left as it is, so a model that failed to load is not loaded twice.
    nonisolated private static func prepareAfterArrival(_ speech: any AppSpeech) async {
        await speech.prepare()
        var now: EngineReadiness?
        for await readiness in speech.readiness() {
            now = readiness
            break
        }
        if now == .failed(.modelMissing) { await speech.prepare() }
    }

    private func watchSystem() {
        let live = self.live, shortcuts = platform.shortcuts
        let trust = platform.accessibility.changes()
        watching.append(Task { @MainActor in
            for await trusted in trust {
                live.accessibilityTrusted = trusted
                // A grant in System Settings takes effect without a relaunch.
                if trusted { shortcuts.start() }
            }
        })
        let devices = platform.microphones.changes()
        watching.append(Task { @MainActor in
            for await list in devices { live.microphones = list }
        })
    }
}

/// True for the first caller only, from any thread.
nonisolated private final class FirstOnly: Sendable {
    private let claimed = Mutex(false)

    func claim() -> Bool {
        claimed.withLock { claimed in
            defer { claimed = true }
            return !claimed
        }
    }
}
