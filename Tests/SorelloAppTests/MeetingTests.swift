import DictationCore
import Foundation
import MeetingTranscription
import Persistence
import SorelloUI
import Synchronization
import Testing
import VoiceIsolation
@testable import SorelloApp

// Meeting transcripts as the app makes them (ARCHITECTURE.md, section 15): the Lab's switch, what Start checks and
// asks for, the speech each side goes through, the screen's values and actions, the menu, and the meeting's life beside
// the rest of the app. The capture and both permissions are fakes: nothing here hears, records or asks the system.

/// A meeting's capture whose audio the test hands over.
final class FakeMeetingCapturing: MeetingAudioCapturing {
    final class Capture: MeetingAudioCapture {
        let audio: AsyncStream<MeetingAudio>
        private let continuation: AsyncStream<MeetingAudio>.Continuation
        private let stops = Mutex(0)
        private let stopHeld = Mutex(false)

        init() { (audio, continuation) = AsyncStream.makeStream() }

        /// Its release waits for `releaseStop()`, as a slow ScreenCaptureKit stop would.
        func holdStop() { stopHeld.withLock { $0 = true } }
        func releaseStop() { stopHeld.withLock { $0 = false } }

        /// Whether it was stopped, which releases it.
        var stopped: Bool { stops.withLock { $0 } > 0 }

        /// `seconds` of a voice-like tone from `speaker`, heard at `time`.
        func speak(_ speaker: MeetingSpeaker, seconds: Double, at time: TimeInterval) {
            let samples = (0..<Int(seconds * AudioFormat.sampleRate)).map { Float(sin(Double($0) * 0.05) * 0.2) }
            continuation.yield(MeetingAudio(speaker: speaker, samples: samples, time: time))
        }

        func stop() async {
            stops.withLock { $0 += 1 }
            while stopHeld.withLock({ $0 }) { try? await Task.sleep(for: .milliseconds(5)) }
            continuation.finish()
        }
    }

    private let state = Mutex<(captures: [Capture], requests: [MeetingCaptureRequest])>(([], []))
    private let startsHeld = Mutex(false)

    var captures: [Capture] { state.withLock { $0.captures } }
    var requests: [MeetingCaptureRequest] { state.withLock { $0.requests } }
    /// A start hangs, deaf to cancellation, until this is false again, as one stuck in ScreenCaptureKit would.
    var holdsStarts: Bool {
        get { startsHeld.withLock { $0 } }
        set { startsHeld.withLock { $0 = newValue } }
    }

    func start(_ request: MeetingCaptureRequest) async throws(MeetingCaptureFailure) -> any MeetingAudioCapture {
        state.withLock { $0.requests.append(request) }
        while holdsStarts { try? await Task.sleep(for: .milliseconds(5)) }
        let capture = Capture()
        state.withLock { $0.captures.append(capture) }
        return capture
    }
}

/// A microphone permission as the test says it is; a prompt answers `answer`.
final class ScriptedMicrophone: MicrophoneAuthorizing {
    private let state: Mutex<(access: MicrophoneAccess, answer: MicrophoneAccess, requests: Int)>

    init(_ access: MicrophoneAccess, answer: MicrophoneAccess = .granted) {
        state = Mutex((access, answer, 0))
    }

    var requests: Int { state.withLock { $0.requests } }

    func current() -> MicrophoneAccess { state.withLock { $0.access } }

    func request() async -> MicrophoneAccess {
        state.withLock {
            $0.requests += 1
            if $0.access == .unknown { $0.access = $0.answer }
            return $0.access
        }
    }
}

/// The app with meeting transcripts over fakes, the experiment on unless the test says otherwise, and what it asked the
/// shell to do recorded.
@MainActor
final class MeetingRig {
    let capturing = FakeMeetingCapturing()
    let permission = FakeScreenPermission()
    let harness: Harness
    var opened: [MainSection?] = []
    var saved: [(text: String, name: String)] = []
    var broughtBack: [AppWindow] = []

    init(_ directory: URL, _ defaults: UserDefaults, on: Bool = true,
         microphone: any MicrophoneAuthorizing = GrantedMicrophone(),
         voiceIsolation: VoiceIsolationDependencies? = nil) {
        harness = Harness(directory: directory, defaults: defaults, microphone: microphone,
                          meeting: MeetingPlatform(capture: capturing, permission: permission),
                          voiceIsolation: voiceIsolation)
        harness.app.settings.meetingTranscripts = on
        harness.app.navigation.openMain = { [unowned self] in opened.append($0) }
        harness.app.navigation.saveText = { [unowned self] in saved.append(($0, $1)); $2(true) }
        harness.app.navigation.bringBack = { [unowned self] in broughtBack.append($0) }
        harness.app.start()
    }

    var app: AppComposition { harness.app }
    var runtime: MeetingRuntime { harness.app.meeting! }
    var screen: MeetingModel { harness.windows.meeting!.model }

    /// Presses Start on the screen and returns the capture once it is heard.
    func live(sourceLocation: SourceLocation = #_sourceLocation) async throws -> FakeMeetingCapturing.Capture {
        let before = capturing.captures.count
        screen.perform(screen.stage == .stopped ? .resume : .start)
        await eventually(sourceLocation: sourceLocation) {
            capturing.captures.count > before && screen.stage == .listening
        }
        return try #require(capturing.captures.last, sourceLocation: sourceLocation)
    }

    /// A meeting with one line from each side, stopped, every line with its text.
    func heard() async throws -> FakeMeetingCapturing.Capture {
        let capture = try await live()
        capture.speak(.them, seconds: 0.6, at: 0)
        capture.speak(.me, seconds: 0.6, at: 2)
        await eventually { runtime.state.meeting?.lines.count == 2 }
        screen.perform(.stop)
        await eventually { screen.stage == .stopped && screen.canCopyAndSave }
        return capture
    }
}

/// Builds a meeting's state by the reducer's own events.
private func reduced(_ events: [MeetingEvent]) -> MeetingState {
    var state = MeetingState()
    for event in events { _ = MeetingState.reduce(&state, event) }
    return state
}

private let began = try! Date("2026-12-09T22:03:30Z", strategy: .iso8601)
private let losAngeles = TimeZone(identifier: "America/Los_Angeles")!
private let liveEvents: [MeetingEvent] = [.startPressed, .readiness(attempt: 1, .ready),
                                    .captureStarted(attempt: 1, at: 100, date: began)]
private let twoLines = liveEvents + [.turnBegan(id: 1, attempt: 1, speaker: .them, at: 5.4),
                               .turnHeard(id: 1, text: " Sure, go ahead. "),
                               .turnBegan(id: 2, attempt: 1, speaker: .me, at: 65.9)]

// MARK: - The Lab

@MainActor
@Suite struct MeetingLabTests {
    @Test func theLabIsListedLastAndSaysWhatItDoes() throws {
        let lab = try #require(Lab.all.last)
        #expect(lab.experiment == LabExperiment(
            id: "meetingTranscripts", title: "Meeting transcripts",
            detail: "Writes down a call live, as you and the other side. Nothing leaves this Mac, and no audio is kept.",
            symbol: MainSection.meeting.symbol))
        #expect(lab.setting == \SettingsStore.meetingTranscripts)
    }

    @Test func itsSwitchShowsAndHidesTheSection() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults, on: false)
        let main = rig.harness.windows.main
        #expect(!main.showsMeeting && !main.sections.contains(.meeting))
        main.labs.set("meetingTranscripts", true)
        await eventually { main.showsMeeting && main.sections.contains(.meeting) }
        main.labs.set("meetingTranscripts", false)
        await eventually { !main.showsMeeting }
    }

    /// A graph given no meeting platform, as other features' tests and the other self-tests build, has no meeting.
    @Test func withoutItsPlatformThereIsNoMeetingAtAll() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let harness = Harness(directory: directory.url, defaults: suite.defaults)
        harness.app.settings.meetingTranscripts = true
        harness.app.start()
        #expect(harness.app.meeting == nil && harness.windows.meeting == nil)
        harness.windows.refreshMenu()
        try await Task.sleep(for: .milliseconds(50))
        #expect(!harness.windows.main.showsMeeting && harness.windows.menu.meetingListening == nil)
    }
}

// MARK: - What Start needs

@MainActor
@Suite struct MeetingNeedsTests {
    /// Checks with the engine, the fits flag and the two permissions given, and says how often the window came back.
    private func check(_ engine: EngineReadiness = .ready, fits: Bool = true, microphone: ScriptedMicrophone,
                       screen: FakeScreenPermission) async -> (MeetingReadiness, broughtBack: Int) {
        var broughtBack = 0
        let readiness = await MeetingNeeds.check(engine: engine, modelFitsThisMac: fits, microphone: microphone,
                                                 screenRecording: screen, microphoneAnswered: { broughtBack += 1 })
        return (readiness, broughtBack)
    }

    private func screen(granted: Bool, grants: Bool = false) -> FakeScreenPermission {
        let screen = FakeScreenPermission()
        screen.granted = granted
        screen.grantsOnRequest = grants
        return screen
    }

    /// The model comes first, so no permission is asked for a meeting that could not be transcribed anyway.
    @Test(arguments: [(EngineReadiness.failed(.modelMissing), true, MeetingBlock.modelMissing),
                      (.failed(.modelMissing), false, .noModelForThisMac),
                      (.failed(.modelCorrupt), true, .modelUnavailable),
                      (.failed(.loadFailed), true, .modelUnavailable)])
    func aModelThatCannotTranscribeBlocksBeforeAnyAsk(engine: EngineReadiness, fits: Bool, block: MeetingBlock) async {
        let microphone = ScriptedMicrophone(.unknown), screen = screen(granted: false, grants: true)
        let (readiness, broughtBack) = await check(engine, fits: fits, microphone: microphone, screen: screen)
        #expect(readiness == .blocked(block))
        #expect(microphone.requests == 0 && screen.requests == 0 && broughtBack == 0)
    }

    @Test(arguments: [EngineReadiness.ready, .preparing])
    func aModelReadyOrPreparingAndBothGrantedIsReadyWithoutAsking(engine: EngineReadiness) async {
        let microphone = ScriptedMicrophone(.granted), screen = screen(granted: true)
        let (readiness, broughtBack) = await check(engine, microphone: microphone, screen: screen)
        #expect(readiness == .ready)
        #expect(microphone.requests == 0 && screen.requests == 0 && broughtBack == 0)
    }

    @Test func aMicrophoneNeverAskedForIsAskedForAndTheWindowComesBack() async {
        let microphone = ScriptedMicrophone(.unknown, answer: .granted), screen = screen(granted: true)
        let (readiness, broughtBack) = await check(microphone: microphone, screen: screen)
        #expect(readiness == .ready && microphone.requests == 1 && broughtBack == 1)
    }

    /// No Screen Recording ask when the microphone is denied, whether just now or before.
    @Test(arguments: [(MicrophoneAccess.unknown, 1, 1), (.denied, 0, 0)])
    func aDeniedMicrophoneBlocksBeforeScreenRecordingIsAsked(access: MicrophoneAccess, asks: Int,
                                                             broughtBack: Int) async {
        let microphone = ScriptedMicrophone(access, answer: .denied), screen = screen(granted: false, grants: true)
        let (readiness, back) = await check(microphone: microphone, screen: screen)
        #expect(readiness == .blocked(.microphone))
        #expect(microphone.requests == asks && screen.requests == 0 && back == broughtBack)
    }

    /// Its prompt, or System Settings, shows after the request has returned, so the window is not brought over it.
    @Test(arguments: [(true, MeetingReadiness.ready), (false, .blocked(.screenRecording))])
    func screenRecordingNotGrantedIsAskedForWithoutBringingTheWindowOverIt(grants: Bool,
                                                                          expected: MeetingReadiness) async {
        let microphone = ScriptedMicrophone(.granted), screen = screen(granted: false, grants: grants)
        let (readiness, broughtBack) = await check(microphone: microphone, screen: screen)
        #expect(readiness == expected && screen.requests == 1 && broughtBack == 0)
    }

    /// The Mac locked while the microphone's prompt waited: the attempt was abandoned, so once the prompt is
    /// answered the check stops there.
    @Test func aCancelledCheckStopsOnceTheMicrophoneIsAnswered() async {
        let microphone = AskingMicrophone(), screen = screen(granted: false, grants: true), answered = SystemLog()
        let check = Task { @MainActor in
            await MeetingNeeds.check(engine: .ready, modelFitsThisMac: true, microphone: microphone,
                                     screenRecording: screen, microphoneAnswered: { answered.grants += 1 })
        }
        await eventually { microphone.requests == 1 }
        check.cancel()
        microphone.answer(.granted)
        _ = await check.value
        #expect(screen.requests == 0 && answered.grants == 0)
    }

    @Test func bothAskedForBringTheWindowBackOnceTheyHaveAnswered() async {
        let microphone = ScriptedMicrophone(.unknown), screen = screen(granted: false, grants: true)
        let (readiness, broughtBack) = await check(microphone: microphone, screen: screen)
        #expect(readiness == .ready && microphone.requests == 1 && screen.requests == 1 && broughtBack == 1)
    }
}

// MARK: - The speech

@Suite struct MeetingVoicesTests {
    private let turn = [Float](repeating: 0.1, count: 16_000)

    private func onlyMyVoice(_ directory: URL) -> (VoiceIsolationDependencies, FakeVoiceRuntime) {
        let runtime = FakeVoiceRuntime(.ready(overlapAvailable: true), directory: directory)
        let store = VoiceProfileStore(fileURL: AppPaths(root: directory).voiceProfileFile)
        return (VoiceIsolationDependencies(profile: VoiceProfile(), store: store, runtime: runtime), runtime)
    }

    private static func activation(_ on: Bool) -> @Sendable () -> VoiceIsolationActivation {
        { VoiceIsolationActivation(isEnabled: on, separateOverlaps: true, micID: "built-in") }
    }

    @Test func themIsTranscribedAsARunLogRetryIsWhateverOnlyMyVoiceSays() async throws {
        let directory = try TemporaryDirectory(), speech = FakeSpeech()
        let (deps, runtime) = onlyMyVoice(directory.url)
        let voices = MeetingVoices(speech: speech, isolation: deps, activation: Self.activation(true))
        #expect(try await voices.transcribe(turn, speaker: .them) == "a retried transcript")
        #expect(speech.retries == 1 && speech.opened.isEmpty && runtime.sessions.isEmpty)
    }

    @Test func meIsTranscribedAsARetryWhileOnlyMyVoiceIsOffOrAbsent() async throws {
        let directory = try TemporaryDirectory(), speech = FakeSpeech()
        let (deps, runtime) = onlyMyVoice(directory.url)
        let off = MeetingVoices(speech: speech, isolation: deps, activation: Self.activation(false))
        let absent = MeetingVoices(speech: speech, isolation: nil, activation: Self.activation(true))
        #expect(try await off.transcribe(turn, speaker: .me) == "a retried transcript")
        #expect(try await absent.transcribe(turn, speaker: .me) == "a retried transcript")
        #expect(speech.retries == 2 && speech.opened.isEmpty && runtime.sessions.isEmpty)
    }

    /// Through "Only my voice", Me's turn is still transcribed as a retry is: no dictation's stream is opened, so no
    /// dictation's kept audio is released.
    @Test func meGoesThroughOnlyMyVoiceWhileItIsOn() async throws {
        let directory = try TemporaryDirectory(), speech = FakeSpeech()
        let (deps, runtime) = onlyMyVoice(directory.url)
        runtime.queue(VoiceIsolationReport(rawSamples: turn, micID: "built-in", decision: .passRaw,
                                           candidateEmbedding: FakeEmbedder.voice, isPureForAdaptation: true))
        let voices = MeetingVoices(speech: speech, isolation: deps, activation: Self.activation(true))
        #expect(try await voices.transcribe(turn, speaker: .me) == "a retried transcript")
        #expect(runtime.sessions == [.init(micID: "built-in", separateOverlaps: true)])
        #expect(speech.retries == 1 && speech.opened.isEmpty)
    }

    /// No report is made for a meeting's turn, so its audio is not kept and worked on after its text arrives.
    @Test func meMakesNoReport() async throws {
        let directory = try TemporaryDirectory(), speech = FakeSpeech()
        let (deps, runtime) = onlyMyVoice(directory.url)
        runtime.queue(VoiceIsolationReport(rawSamples: turn, micID: "built-in", decision: .passRaw,
                                           candidateEmbedding: FakeEmbedder.voice, isPureForAdaptation: true),
                      deferred: true)
        let voices = MeetingVoices(speech: speech, isolation: deps, activation: Self.activation(true))
        #expect(try await voices.transcribe(turn, speaker: .me) == "a retried transcript")
        try await Task.sleep(for: .milliseconds(100))
        #expect(runtime.sessions.count == 1 && runtime.held == 0)
    }

    @Test func aTurnThatIsNotTheUsersVoiceComesBackEmpty() async throws {
        let directory = try TemporaryDirectory(), speech = FakeSpeech()
        let (deps, runtime) = onlyMyVoice(directory.url)
        runtime.queue(VoiceIsolationReport(rawSamples: turn, micID: "built-in",
                                           decision: .suppressed(rawSpeechSeconds: 1), isPureForRecovery: true))
        let voices = MeetingVoices(speech: speech, isolation: deps, activation: Self.activation(true))
        #expect(try await voices.transcribe(turn, speaker: .me) == "")
        #expect(speech.retries == 0)
    }
}

// MARK: - The screen's values

@Suite struct MeetingScreenValuesTests {
    @Test func theStageFollowsTheCaptureAndTheLines() {
        #expect(MeetingBinding.screen(reduced([])).stage == .empty)
        #expect(MeetingBinding.screen(reduced([.startPressed])).stage == .starting)
        #expect(MeetingBinding.screen(reduced(liveEvents)).stage == .listening)
        #expect(MeetingBinding.screen(reduced(twoLines)).stage == .listening)
        #expect(MeetingBinding.screen(reduced(twoLines + [.stopPressed])).stage == .stopped)
        #expect(MeetingBinding.screen(reduced(liveEvents + [.stopPressed])).stage == .empty, "Stopped before a word")
        #expect(MeetingBinding.screen(reduced(twoLines + [.stopPressed, .startPressed])).stage == .starting)
    }

    @Test func eachLineIsARowWithItsTimeVoiceAndText() {
        #expect(MeetingBinding.screen(reduced(twoLines)).rows == [
            MeetingRow(id: 1, time: "0:05", voice: .them, text: "Sure, go ahead."),
            MeetingRow(id: 2, time: "1:05", voice: .me, text: nil),
        ])
    }

    @Test(arguments: [(MeetingNotice.blocked(.screenRecording), MeetingProblem.screenRecording),
                      (.blocked(.microphone), .microphone), (.blocked(.modelMissing), .modelMissing),
                      (.blocked(.noModelForThisMac), .noModelForThisMac),
                      (.blocked(.modelUnavailable), .modelUnavailable), (.couldNotStart, .couldNotStart),
                      (.interrupted, .interrupted), (.systemInterrupted, .systemInterrupted),
                      (.reachedLimit, .reachedLimit)])
    func eachNoticeIsItsProblem(notice: MeetingNotice, problem: MeetingProblem) {
        #expect(MeetingBinding.problem(notice) == problem)
    }

    @Test func theNoticeShowsAsTheProblem() {
        #expect(MeetingBinding.screen(reduced(twoLines)).problem == nil)
        #expect(MeetingBinding.screen(reduced(twoLines + [.systemInterrupted])).problem == .systemInterrupted)
        #expect(MeetingBinding.screen(reduced([.startPressed, .readiness(attempt: 1, .blocked(.microphone))])).problem
                == .microphone)
    }

    @Test func saveOffersTheMeetingsBeginningInTheUsersTimeZone() {
        #expect(MeetingBinding.fileName(began: began, timeZone: losAngeles) == "Meeting 2026-12-09 14.03.txt")
        #expect(MeetingBinding.fileName(began: began, timeZone: TimeZone(identifier: "UTC")!)
                == "Meeting 2026-12-09 22.03.txt")
    }

    @Test func theTextIsHeadedWithTheBeginningAndNamesTheSpeakers() throws {
        let meeting = try #require(reduced(twoLines + [.turnHeard(id: 2, text: "Good morning.")]).meeting)
        #expect(MeetingBinding.transcript(meeting, timeZone: losAngeles) == """
            Meeting transcript, 2026-12-09 14:03

            [0:05] Them: Sure, go ahead.
            [1:05] Me: Good morning.

            """)
    }
}

// MARK: - The app

@MainActor
@Suite struct MeetingWiringTests {
    @Test func startHearsTheMicrophoneADictationWouldAndTheMenuSaysSo() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let menu = rig.harness.windows.menu
        await eventually { menu.meetingListening == false }
        _ = try await rig.live()
        #expect(rig.capturing.requests == [MeetingCaptureRequest(microphoneID: "built-in")])
        #expect(rig.broughtBack.isEmpty, "Nothing was asked")
        await eventually { menu.meetingListening == true }
        rig.screen.perform(.stop)
        await eventually { menu.meetingListening == false }
        menu.actions.openMeeting()
        #expect(rig.opened == [.meeting])
    }

    /// Screen Recording's prompt shows after its request returns, so the window stays where it is.
    @Test func aBlockedStartShowsItsProblemWithoutCoveringTheSystemsPrompt() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        rig.permission.granted = false
        rig.screen.perform(.start)
        await eventually { rig.screen.stage == .empty && rig.screen.problem == .screenRecording }
        #expect(rig.permission.requests == 1 && rig.broughtBack.isEmpty && rig.capturing.captures.isEmpty)
    }

    /// Once the microphone's prompt is answered, the window comes back and the app knows the answer, as General's
    /// Allow does.
    @Test func theMicrophoneAskedForBringsTheWindowBackAndIsReadAgain() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults, microphone: ScriptedMicrophone(.unknown))
        _ = try await rig.live()
        #expect(rig.broughtBack == [.main])
        await eventually { rig.app.runtime.microphone == .granted }
    }

    /// The Mac locked while the microphone's prompt waited: nothing more is asked once it is answered.
    @Test func anAbandonedStartAsksNothingMoreOnceTheMicrophoneIsAnswered() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let microphone = AskingMicrophone()
        let rig = MeetingRig(directory.url, suite.defaults, microphone: microphone)
        rig.permission.granted = false
        rig.screen.perform(.start)
        await eventually { microphone.requests == 1 }
        rig.app.relay.handle(.systemInterrupted, at: rig.harness.clock.now)
        microphone.answer(.granted)
        try await Task.sleep(for: .milliseconds(100))
        #expect(rig.permission.requests == 0 && rig.broughtBack.isEmpty && rig.capturing.requests.isEmpty)
        #expect(rig.runtime.state.capture == .idle)
    }

    @Test func aMeetingIsWrittenDownCopiedSavedAndCleared() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let capture = try await rig.heard()
        #expect(capture.stopped)
        #expect(rig.screen.rows.map(\.voice) == [.them, .me])
        #expect(rig.screen.rows.allSatisfy { $0.text != nil })
        let meeting = try #require(rig.runtime.state.meeting)
        let text = MeetingBinding.transcript(meeting, timeZone: .current)
        #expect(text.hasPrefix("Meeting transcript, ") && text.contains("] Them: ") && text.contains("] Me: "))

        rig.screen.perform(.copy)
        #expect(rig.harness.system.copied == [text])
        rig.screen.perform(.save)
        #expect(rig.saved.map(\.text) == [text])
        #expect(rig.saved.map(\.name) == [MeetingBinding.fileName(began: meeting.began, timeZone: .current)])

        rig.screen.perform(.clear)
        await eventually { rig.screen.stage == .empty && rig.screen.rows.isEmpty }
        #expect(rig.runtime.state.meeting == nil)
    }

    @Test func resumeCarriesOnInTheSameTranscript() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        _ = try await rig.heard()
        _ = try await rig.live()
        #expect(rig.capturing.captures.count == 2 && rig.screen.rows.count == 2)
    }

    @Test func eachRemedyDoesWhatItsButtonSays() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let prepares = rig.harness.speech.prepares
        rig.screen.actions.perform(.openScreenRecordingSettings)
        rig.screen.actions.perform(.openMicrophoneSettings)
        rig.screen.actions.perform(.download)
        #expect(rig.permission.openedSettings == 1 && rig.harness.system.microphoneSettings == 1)
        #expect(rig.opened == [.general])
        rig.screen.actions.perform(.retry)
        await eventually { rig.harness.speech.prepares > prepares }
    }

    /// Turning the experiment off releases the capture, forgets the transcript, and takes the section away; Labs
    /// shows in its place.
    @Test func turningTheExperimentOffDuringAMeetingForgetsIt() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let main = rig.harness.windows.main
        await eventually { main.showsMeeting }
        main.section = .meeting
        let capture = try await rig.live()
        capture.speak(.them, seconds: 0.6, at: 0)
        await eventually { rig.runtime.state.meeting?.lines.isEmpty == false }

        main.labs.set("meetingTranscripts", false)
        await eventually { capture.stopped && rig.runtime.state.meeting == nil }
        #expect(rig.runtime.state.capture == .idle)
        await eventually { !main.showsMeeting && main.section == .labs }
        await eventually { rig.harness.windows.menu.meetingListening == nil }
    }

    /// Turning it off forgets at once: a release still under way cannot wipe a meeting started after it.
    @Test func turningItOffCannotWipeALaterMeeting() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let main = rig.harness.windows.main
        let first = try await rig.live()
        first.speak(.them, seconds: 0.6, at: 0)
        await eventually { rig.runtime.state.meeting?.lines.isEmpty == false }
        first.holdStop()
        main.labs.set("meetingTranscripts", false)
        await eventually { rig.runtime.state.meeting == nil && rig.runtime.state.capture == .idle }

        main.labs.set("meetingTranscripts", true)
        await eventually { main.showsMeeting && rig.screen.stage == .empty }
        let second = try await rig.live()
        second.speak(.me, seconds: 0.6, at: 0)
        await eventually { rig.runtime.state.meeting?.lines.count == 1 }
        rig.screen.perform(.stop)
        await eventually { rig.screen.stage == .stopped && rig.screen.canCopyAndSave }
        first.releaseStop()
        try await Task.sleep(for: .milliseconds(200))
        #expect(rig.runtime.state.meeting?.lines.count == 1 && rig.screen.rows.count == 1)
    }

    @Test func turningItOffWhileAStartHangsStillForgetsTheTranscript() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        _ = try await rig.heard()
        rig.capturing.holdsStarts = true
        rig.screen.perform(.resume)
        await eventually { rig.capturing.requests.count == 2 }
        rig.harness.windows.main.labs.set("meetingTranscripts", false)
        await eventually { rig.runtime.state.meeting == nil && rig.runtime.state.capture == .idle }
        rig.capturing.holdsStarts = false
        await eventually { rig.capturing.captures.count == 2 && rig.capturing.captures[1].stopped }
    }

    @Test func turningItOnStartsNothing() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults, on: false)
        rig.harness.windows.main.labs.set("meetingTranscripts", true)
        await eventually { rig.harness.windows.main.showsMeeting }
        #expect(rig.capturing.captures.isEmpty && rig.permission.requests == 0)
        #expect(rig.runtime.state.capture == .idle)
    }

    @Test func aLockOrSleepStopsTheMeeting() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let capture = try await rig.live()
        rig.app.relay.handle(.systemInterrupted, at: rig.harness.clock.now)
        await eventually { capture.stopped && rig.screen.problem == .systemInterrupted }
        #expect(rig.runtime.state.capture == .idle)
    }

    @Test func quittingReleasesTheCapture() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let capture = try await rig.live()
        await rig.app.shutdown()
        #expect(capture.stopped && rig.runtime.state.capture == .idle)
    }

    @Test func closingTheMainWindowLeavesTheMeetingAsItIs() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let capture = try await rig.live()
        capture.speak(.them, seconds: 0.6, at: 0)
        await eventually { rig.runtime.state.meeting?.lines.isEmpty == false }
        rig.harness.windows.windowClosed(.main)
        #expect(!capture.stopped && rig.runtime.state.capture != .idle)
        #expect(rig.runtime.state.meeting?.lines.isEmpty == false)
    }
}

// MARK: - Beside "Only my voice"

@MainActor
@Suite struct MeetingAndOnlyMyVoiceTests {
    private func rig(_ directory: URL, _ defaults: UserDefaults) -> (MeetingRig, FakeVoiceRuntime) {
        let runtime = FakeVoiceRuntime(.ready(overlapAvailable: true), directory: directory)
        let rig = MeetingRig(directory, defaults, voiceIsolation: VoiceIsolationDependencies(
            profile: VoiceProfile(), store: VoiceProfileStore(fileURL: AppPaths(root: directory).voiceProfileFile),
            runtime: runtime))
        rig.app.settings.onlyMyVoice = true
        return (rig, runtime)
    }

    @Test func anEnrollmentWaitsWhileAMeetingIsHeard() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let (rig, _) = rig(directory.url, suite.defaults)
        let voice = try #require(rig.app.voiceIsolation)
        _ = try await rig.live()
        voice.startEnrollment()
        #expect(voice.enrollment == .notEnrolled && rig.harness.capture.starts == 0)
    }

    @Test func aMeetingStartingTakesTheMicrophoneFromAnEnrollment() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let (rig, _) = rig(directory.url, suite.defaults)
        let voice = try #require(rig.app.voiceIsolation)
        voice.startEnrollment()
        await eventually { rig.harness.capture.starts == 1 }
        #expect(voice.enrollment != .notEnrolled)
        _ = try await rig.live()
        await eventually { voice.enrollment == .notEnrolled }
    }

    /// Me's turn that is not the user's voice leaves no line, and offers nothing back.
    @Test func meIsHeardThroughOnlyMyVoiceAndOffersNothing() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let (rig, runtime) = rig(directory.url, suite.defaults)
        let voice = try #require(rig.app.voiceIsolation)
        await eventually { voice.activation.withLock { $0.isEnabled } }
        runtime.queue(VoiceIsolationReport(rawSamples: [Float](repeating: 0.1, count: 24_000), micID: "built-in",
                                           decision: .suppressed(rawSpeechSeconds: 1.5),
                                           candidateEmbedding: FakeEmbedder.voice, isPureForRecovery: true))
        let capture = try await rig.live()
        capture.speak(.me, seconds: 0.6, at: 0)
        await eventually { rig.runtime.state.meeting?.lines.count == 1 }
        rig.screen.perform(.stop)
        await eventually { rig.screen.stage == .empty && rig.runtime.state.meeting == nil }
        #expect(runtime.sessions.count == 1)
        try await Task.sleep(for: .milliseconds(50))
        #expect(voice.notice == nil && !voice.holdsRecoveryAudio)
    }
}
