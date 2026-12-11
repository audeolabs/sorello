import DictationCore
import Foundation
import MeetingTranscription
import Testing

/// `MeetingState.reduce`, event by event (ARCHITECTURE.md, section 15, "The meeting's states").
@Suite("Meeting state")
struct MeetingStateTests {
    static let began = Date(timeIntervalSince1970: 1_800_000_000)

    @Test func savingAnEarlierSnapshotCannotAcknowledgeNewWords() throws {
        var machine = Machine()
        let first = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: first, speaker: .me, at: 0))
        machine.send(.turnHeard(id: 1, text: "The garden is ready."))
        machine.send(.stopPressed)
        machine.send(.captureEnded(attempt: first))
        let original = try #require(machine.state.meeting)
        let second = machine.goLive(at: 530)
        machine.send(.turnBegan(id: 2, attempt: second, speaker: .them, at: 0))
        machine.send(.stopPressed)
        machine.send(.turnHeard(id: 2, text: "Plant the beans."))
        #expect(machine.state.isFinishing)
        machine.send(.captureEnded(attempt: second))
        machine.send(.exported(original))
        #expect(machine.state.needsQuitDecision)
        let current = try #require(machine.state.meeting)
        machine.send(.exported(current))
        #expect(!machine.state.needsQuitDecision)
    }

    // MARK: Start and readiness

    @Test func startWhileIdleChecksReadinessForANewAttempt() {
        var machine = Machine()
        let effects = machine.send(.startPressed)
        let attempt = machine.starting
        #expect(attempt != nil)
        #expect(attempt.map { [MeetingEffect.checkReadiness(attempt: $0)] } == effects)
        #expect(machine.state.meeting == nil && machine.state.notice == nil)
    }

    @Test func eachStartTakesAHigherAttemptNumber() {
        var machine = Machine()
        machine.send(.startPressed)
        let first = machine.starting
        machine.send(.readiness(attempt: first ?? 0, .blocked(.microphone)))
        machine.send(.startPressed)
        let second = machine.starting
        #expect(first != nil && second != nil)
        if let first, let second { #expect(second > first) }
    }

    @Test func aSecondPressWhileStartingOrLiveDoesNothing() {
        var machine = Machine()
        machine.send(.startPressed)
        let starting = machine.state
        #expect(machine.send(.startPressed).isEmpty)
        #expect(machine.state == starting)
        machine.goLive()
        let live = machine.state
        #expect(machine.send(.startPressed).isEmpty)
        #expect(machine.state == live)
        #expect(machine.isLive)
    }

    @Test func startClearsTheNotice() {
        var machine = Machine()
        machine.send(.startPressed)
        machine.send(.readiness(attempt: machine.starting ?? 0, .blocked(.screenRecording)))
        #expect(machine.state.notice == .blocked(.screenRecording))
        machine.send(.startPressed)
        #expect(machine.state.notice == nil)
    }

    @Test func readyStartsTheCapture() {
        var machine = Machine()
        machine.send(.startPressed)
        let attempt = machine.starting ?? 0
        #expect(machine.send(.readiness(attempt: attempt, .ready)) == [.startCapture(attempt: attempt)])
        #expect(machine.starting == attempt, "still starting until the capture has started")
    }

    @Test(arguments: MeetingBlock.allCases)
    func blockedGoesBackToIdleWithItsNotice(block: MeetingBlock) {
        var machine = Machine()
        machine.send(.startPressed)
        let attempt = machine.starting ?? 0
        #expect(machine.send(.readiness(attempt: attempt, .blocked(block))).isEmpty)
        #expect(machine.state.capture == .idle && machine.state.notice == .blocked(block))
        #expect(machine.state.meeting == nil)
        #expect(machine.starting == nil)
    }

    @Test func readinessForAnotherAttemptIsDropped() {
        var machine = Machine()
        machine.send(.startPressed)
        let attempt = machine.starting ?? 0
        let before = machine.state
        #expect(machine.send(.readiness(attempt: attempt + 1, .ready)).isEmpty)
        #expect(machine.send(.readiness(attempt: attempt + 1, .blocked(.microphone))).isEmpty)
        #expect(machine.state == before)
        #expect(machine.starting == attempt)
    }

    // MARK: Live

    @Test func theFirstCaptureBeginsTheMeeting() {
        var machine = Machine()
        machine.send(.startPressed)
        let attempt = machine.starting ?? 0
        machine.send(.readiness(attempt: attempt, .ready))
        let effects = machine.send(.captureStarted(attempt: attempt, at: 500, date: Self.began))
        #expect(effects == [.armLimit(attempt: attempt)])
        #expect(machine.state.capture == .live(attempt))
        #expect(machine.state.meeting?.began == Self.began)
        #expect(machine.state.meeting?.lines == [])
    }

    @Test func aCaptureStartedForAnotherAttemptIsDropped() {
        var machine = Machine()
        machine.send(.startPressed)
        let attempt = machine.starting ?? 0
        machine.send(.readiness(attempt: attempt, .ready))
        let before = machine.state
        #expect(machine.send(.captureStarted(attempt: attempt + 1, at: 500, date: Self.began)).isEmpty)
        #expect(machine.state == before)
        #expect(machine.starting != nil, "its own attempt is still starting")
    }

    @Test func aCaptureStartedWhileIdleIsDropped() {
        var machine = Machine()
        #expect(machine.send(.captureStarted(attempt: 1, at: 500, date: Self.began)).isEmpty)
        #expect(machine.state == MeetingState())
    }

    // MARK: Stop

    @Test func stopWhileLiveStopsTheCapture() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        #expect(machine.send(.stopPressed) == [.stopCapture(attempt: attempt)])
        #expect(machine.state.capture == .idle && machine.state.notice == nil)
        #expect(machine.lines.count == 1, "the meeting is kept")
    }

    @Test func stopWhileStartingAbandonsTheAttempt() {
        var machine = Machine()
        machine.send(.startPressed)
        let attempt = machine.starting ?? 0
        machine.send(.readiness(attempt: attempt, .ready))
        #expect(machine.starting != nil)
        #expect(machine.send(.stopPressed) == [.stopCapture(attempt: attempt)], "the start is cancelled")
        #expect(machine.state.capture == .idle && machine.state.notice == nil)
        #expect(machine.send(.captureStarted(attempt: attempt, at: 500, date: Self.began)).isEmpty,
                "what the abandoned attempt reports is stale")
        #expect(machine.send(.captureFailed(attempt: attempt, .failed)).isEmpty)
        #expect(machine.state.capture == .idle && machine.state.meeting == nil && machine.state.notice == nil)
    }

    @Test func stopWhileReadinessIsCheckedAbandonsTheAttempt() {
        var machine = Machine()
        machine.send(.startPressed)
        let attempt = machine.starting ?? 0
        #expect(machine.starting != nil)
        #expect(machine.send(.stopPressed) == [.stopCapture(attempt: attempt)])
        #expect(machine.send(.readiness(attempt: attempt, .ready)).isEmpty)
        #expect(machine.send(.readiness(attempt: attempt, .blocked(.microphone))).isEmpty)
        #expect(machine.state.capture == .idle && machine.state.notice == nil)
    }

    @Test func stopWhileIdleDoesNothing() {
        var machine = Machine()
        #expect(machine.send(.stopPressed).isEmpty)
        #expect(machine.state == MeetingState())
    }

    // MARK: Lines

    @Test func aTurnAddsALineWithoutTextAtItsCapturesTime() {
        var machine = Machine()
        let attempt = machine.goLive(at: 500)
        #expect(machine.send(.turnBegan(id: 7, attempt: attempt, speaker: .them, at: 2.5)).isEmpty)
        #expect(machine.lines == [MeetingLine(id: 7, speaker: .them, start: 2.5, text: nil)])
    }

    @Test func linesAreOrderedByStartThenID() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 3))
        machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .them, at: 1))
        machine.send(.turnBegan(id: 4, attempt: attempt, speaker: .them, at: 3))
        machine.send(.turnBegan(id: 3, attempt: attempt, speaker: .me, at: 3))
        #expect(machine.lines.map(\.id) == [2, 1, 3, 4])
    }

    @Test func heardTextIsTrimmed() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        #expect(machine.send(.turnHeard(id: 1, text: "  The invented plan works.\n ")) == [.checkpoint])
        #expect(machine.lines == [MeetingLine(id: 1, speaker: .me, start: 1, text: "The invented plan works.")])
    }

    @Test(arguments: ["", "   ", " \n\t "])
    func heardTextThatIsOnlyWhiteSpaceRemovesTheLine(text: String) {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .them, at: 2))
        machine.send(.turnHeard(id: 1, text: text))
        #expect(machine.lines.map(\.id) == [2])
    }

    @Test(arguments: [SpeechFailure.failed, .cancelled])
    func aFailedTurnRemovesItsLineAndNothingElse(failure: SpeechFailure) {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .them, at: 2))
        #expect(machine.send(.turnFailed(id: 1, failure)).isEmpty)
        #expect(machine.lines.map(\.id) == [2])
        #expect(machine.isLive && machine.state.notice == nil)
    }

    @Test(arguments: [(EngineFailure.modelMissing, MeetingBlock.modelMissing),
                      (.modelCorrupt, .modelUnavailable), (.loadFailed, .modelUnavailable)])
    func anEngineWithoutAModelStopsTheMeeting(failure: EngineFailure, block: MeetingBlock) {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .them, at: 2))
        #expect(machine.send(.turnFailed(id: 1, .engineUnavailable(failure))) == [.stopCapture(attempt: attempt)])
        #expect(machine.state.capture == .idle)
        #expect(machine.state.notice == .blocked(block))
        #expect(machine.lines.map(\.id) == [2])
    }

    @Test func anEngineFailureAfterStoppingOnlySetsTheNotice() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .them, at: 2))
        machine.send(.stopPressed)
        #expect(machine.send(.turnFailed(id: 1, .engineUnavailable(.modelMissing))).isEmpty)
        #expect(machine.state.notice == .blocked(.modelMissing))
        #expect(machine.lines.map(\.id) == [2])
    }

    @Test func anEngineWithoutAModelAbandonsAStart() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .them, at: 2))
        machine.send(.stopPressed)
        machine.send(.startPressed)
        let resuming = machine.starting ?? 0
        #expect(machine.starting != nil)
        #expect(machine.send(.turnFailed(id: 1, .engineUnavailable(.loadFailed))) == [.stopCapture(attempt: resuming)])
        #expect(machine.state.capture == .idle && machine.state.notice == .blocked(.modelUnavailable))
        #expect(machine.lines.map(\.id) == [2])
    }

    @Test func eventsForALineTheStateDoesNotHoldAreDropped() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        let before = machine.state
        #expect(machine.send(.turnHeard(id: 9, text: "Invented words.")).isEmpty)
        #expect(machine.send(.turnFailed(id: 9, .engineUnavailable(.modelMissing))).isEmpty)
        #expect(machine.state == before, "no notice, no stop")
        machine.send(.turnHeard(id: 1, text: "First."))
        machine.send(.turnHeard(id: 1, text: "Second."))
        #expect(machine.lines.first?.text == "First.", "a line is heard once")
    }

    @Test func aTurnOfAnAttemptTheMeetingNeverHadIsDropped() {
        var machine = Machine()
        let attempt = machine.goLive()
        #expect(machine.send(.turnBegan(id: 1, attempt: attempt + 1, speaker: .me, at: 1)).isEmpty)
        #expect(machine.lines.isEmpty)
        machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .me, at: 1))
        machine.send(.stopPressed)
        machine.send(.startPressed)
        let abandoned = machine.starting ?? 0
        machine.send(.stopPressed)
        #expect(machine.send(.turnBegan(id: 3, attempt: abandoned, speaker: .me, at: 1)).isEmpty)
        #expect(machine.lines.map(\.id) == [2])
    }

    @Test func aStoppedCapturesLateTurnsStillBecomeLines() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.stopPressed)
        machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .them, at: 4))
        machine.send(.turnHeard(id: 2, text: "Said just before the stop."))
        #expect(machine.lines.map(\.id) == [1, 2])
        #expect(machine.lines.last?.text == "Said just before the stop.")
    }

    @Test func aResumedCapturesLinesCountFromTheMeetingsBeginning() {
        var machine = Machine()
        let first = machine.goLive(at: 500)
        machine.send(.turnBegan(id: 1, attempt: first, speaker: .me, at: 1))
        machine.send(.turnHeard(id: 1, text: "Before the break."))
        machine.send(.stopPressed)
        let later = Self.began.addingTimeInterval(600)
        let second = machine.goLive(at: 600, date: later)
        #expect(second != first)
        machine.send(.turnBegan(id: 2, attempt: second, speaker: .them, at: 3))
        machine.send(.turnBegan(id: 3, attempt: first, speaker: .me, at: 4))
        #expect(machine.lines.map(\.start) == [1, 4, 103], "each capture keeps its own offset")
        #expect(machine.lines.map(\.id) == [1, 3, 2])
        #expect(machine.state.meeting?.began == Self.began, "the meeting began with its first capture")
    }

    // MARK: Stopping by itself

    @Test func aCaptureThatEndsByItselfIsInterrupted() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        #expect(machine.send(.captureEnded(attempt: attempt)).isEmpty, "the capture is already gone")
        #expect(machine.state.capture == .idle && machine.state.notice == .interrupted)
        #expect(machine.lines.count == 1)
    }

    @Test func anEndAfterAStopIsNoInterruption() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.stopPressed)
        #expect(machine.send(.captureEnded(attempt: attempt)).isEmpty)
        #expect(machine.state.capture == .idle && machine.state.notice == nil)
        #expect(machine.lines.count == 1)
    }

    @Test func anEndForAnotherAttemptIsDropped() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        let live = machine.state
        #expect(machine.send(.captureEnded(attempt: attempt + 1)).isEmpty)
        #expect(machine.state == live)
    }

    @Test func theLimitStopsTheCapture() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        #expect(machine.send(.limitReached(attempt: attempt)) == [.stopCapture(attempt: attempt)])
        #expect(machine.state.capture == .idle && machine.state.notice == .reachedLimit)
    }

    @Test func anEarlierCapturesLimitIsDropped() {
        var machine = Machine()
        let first = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: first, speaker: .me, at: 1))
        machine.send(.stopPressed)
        let second = machine.goLive(at: 600)
        #expect(machine.send(.limitReached(attempt: first)).isEmpty)
        #expect(machine.state.capture == .live(second) && machine.state.notice == nil)
    }

    @Test func aSystemInterruptionStopsALiveCapture() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        #expect(machine.send(.systemInterrupted) == [.stopCapture(attempt: attempt)])
        #expect(machine.state.capture == .idle && machine.state.notice == .systemInterrupted)
    }

    @Test func aSystemInterruptionAbandonsAStartWithoutANotice() {
        var machine = Machine()
        machine.send(.startPressed)
        let attempt = machine.starting ?? 0
        machine.send(.readiness(attempt: attempt, .ready))
        #expect(machine.starting != nil)
        #expect(machine.send(.systemInterrupted) == [.stopCapture(attempt: attempt)])
        #expect(machine.state.capture == .idle && machine.state.notice == nil)
        #expect(machine.send(.captureStarted(attempt: attempt, at: 500, date: Self.began)).isEmpty)
        #expect(machine.state.capture == .idle)
    }

    @Test func aSystemInterruptionWhileIdleDoesNothing() {
        var machine = Machine()
        #expect(machine.send(.systemInterrupted).isEmpty)
        #expect(machine.state == MeetingState())
    }

    @Test(arguments: [(MeetingCaptureFailure.notPermitted, MeetingNotice.blocked(.screenRecording)),
                      (.failed, .couldNotStart)])
    func aCaptureThatCannotStartSaysWhy(failure: MeetingCaptureFailure, notice: MeetingNotice) {
        var machine = Machine()
        machine.send(.startPressed)
        let attempt = machine.starting ?? 0
        machine.send(.readiness(attempt: attempt, .ready))
        #expect(machine.send(.captureFailed(attempt: attempt, failure)).isEmpty)
        #expect(machine.state.capture == .idle && machine.state.notice == notice)
        #expect(machine.state.meeting == nil)
    }

    @Test func aFailureForAnotherAttemptIsDropped() {
        var machine = Machine()
        let attempt = machine.goLive()
        #expect(machine.send(.captureFailed(attempt: attempt, .failed)).isEmpty, "the attempt is live, not starting")
        #expect(machine.isLive && machine.state.notice == nil)
    }

    // MARK: Clear

    @Test func clearWhileIdleForgetsTheMeetingAndTheNotice() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .them, at: 2))
        machine.send(.captureEnded(attempt: attempt))
        #expect(machine.send(.clearPressed) == [.forget])
        #expect(machine.state.meeting == nil && machine.state.notice == nil && machine.state.capture == .idle)
        #expect(machine.send(.turnHeard(id: 2, text: "Arrived anyway.")).isEmpty)
        #expect(machine.state.meeting == nil, "a result that arrives anyway names a line the state no longer holds")
        #expect(machine.send(.turnBegan(id: 3, attempt: attempt, speaker: .me, at: 5)).isEmpty)
        #expect(machine.state.meeting == nil, "a forgotten meeting's capture adds nothing")
    }

    @Test func clearWhileACaptureIsStillEndingDropsWhatItReportsLater() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.stopPressed)
        #expect(machine.send(.clearPressed) == [.forget])
        #expect(machine.state.meeting == nil)
        #expect(machine.send(.turnBegan(id: 2, attempt: attempt, speaker: .them, at: 2)).isEmpty)
        #expect(machine.send(.captureEnded(attempt: attempt)).isEmpty)
        #expect(machine.state.meeting == nil && machine.state.capture == .idle && machine.state.notice == nil)
    }

    @Test func clearIsIgnoredWhileStartingOrLive() {
        var machine = Machine()
        machine.send(.startPressed)
        let starting = machine.state
        #expect(machine.send(.clearPressed).isEmpty)
        #expect(machine.state == starting)
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        let live = machine.state
        #expect(machine.send(.clearPressed).isEmpty)
        #expect(machine.state == live)
    }

    @Test func aMeetingAfterClearIsANewOne() {
        var machine = Machine()
        let first = machine.goLive(at: 500)
        machine.send(.turnBegan(id: 1, attempt: first, speaker: .me, at: 1))
        machine.send(.stopPressed)
        machine.send(.clearPressed)
        let later = Self.began.addingTimeInterval(3600)
        let second = machine.goLive(at: 4100, date: later)
        #expect(second > first)
        machine.send(.turnBegan(id: 2, attempt: second, speaker: .me, at: 2))
        #expect(machine.state.meeting?.began == later)
        #expect(machine.lines.map(\.start) == [2])
    }

    // MARK: No empty meeting

    @Test func aMeetingIsKeptWhileLiveEvenWithNoLines() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.turnHeard(id: 1, text: " "))
        #expect(machine.state.meeting?.lines == [])
    }

    @Test func stoppingBeforeAnythingWasSaidLeavesNoMeetingOnceTheCaptureHasEnded() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.stopPressed)
        #expect(machine.state.meeting != nil, "the capture is still ending")
        machine.send(.captureEnded(attempt: attempt))
        #expect(machine.state.meeting == nil && machine.state.notice == nil)
    }

    @Test func wordsSaidJustBeforeStopStillMakeALine() {
        var machine = Machine()
        let attempt = machine.goLive(at: 500)
        machine.send(.stopPressed)
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 3))
        machine.send(.captureEnded(attempt: attempt))
        machine.send(.turnHeard(id: 1, text: "Last words."))
        #expect(machine.lines == [MeetingLine(id: 1, speaker: .me, start: 3, text: "Last words.")])
    }

    @Test func aNoticeOutlivesAnEmptyMeeting() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.limitReached(attempt: attempt))
        machine.send(.captureEnded(attempt: attempt))
        #expect(machine.state.meeting == nil && machine.state.notice == .reachedLimit)
    }

    @Test func theLastLineGoingAfterTheCaptureHasEndedLeavesNoMeeting() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.stopPressed)
        machine.send(.captureEnded(attempt: attempt))
        #expect(machine.state.meeting != nil)
        machine.send(.turnHeard(id: 1, text: ""))
        #expect(machine.state.meeting == nil)
    }

    @Test func anEmptyMeetingWaitsForEveryCaptureToEnd() {
        var machine = Machine()
        let first = machine.goLive(at: 500)
        machine.send(.turnBegan(id: 1, attempt: first, speaker: .me, at: 1))
        machine.send(.stopPressed)
        let second = machine.goLive(at: 600)
        machine.send(.stopPressed)
        machine.send(.turnHeard(id: 1, text: " "))
        machine.send(.captureEnded(attempt: second))
        #expect(machine.state.meeting != nil, "the first capture is still ending")
        machine.send(.captureEnded(attempt: first))
        #expect(machine.state.meeting == nil)
    }

    @Test func aResumeThatIsBlockedKeepsTheMeeting() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.turnHeard(id: 1, text: "Kept."))
        machine.send(.stopPressed)
        machine.send(.startPressed)
        #expect(machine.lines.count == 1, "the meeting is kept while starting")
        machine.send(.readiness(attempt: machine.starting ?? 0, .blocked(.microphone)))
        #expect(machine.lines.map(\.text) == ["Kept."])
        #expect(machine.state.notice == .blocked(.microphone))
    }

    // MARK: Nothing resumes by itself

    @Test func nothingButStartStartsACapture() {
        var machine = Machine()
        let attempt = machine.goLive()
        machine.send(.turnBegan(id: 1, attempt: attempt, speaker: .me, at: 1))
        machine.send(.systemInterrupted)
        var effects: [MeetingEffect] = []
        for event: MeetingEvent in [.readiness(attempt: attempt, .ready),
                                    .captureStarted(attempt: attempt, at: 900, date: Self.began),
                                    .captureEnded(attempt: attempt), .limitReached(attempt: attempt),
                                    .turnBegan(id: 2, attempt: attempt, speaker: .them, at: 9),
                                    .turnHeard(id: 2, text: "Later."), .stopPressed, .systemInterrupted] {
            effects += machine.send(event)
        }
        #expect(effects == [.checkpoint], "late text updates the draft without starting capture")
        #expect(machine.state.capture == .idle && machine.state.notice == .systemInterrupted)
        #expect(machine.lines.count == 2)
    }
}

/// A meeting's state and what each event asked for.
struct Machine {
    var state = MeetingState()

    @discardableResult
    mutating func send(_ event: MeetingEvent) -> [MeetingEffect] { MeetingState.reduce(&state, event) }

    var lines: [MeetingLine] { state.meeting?.lines ?? [] }

    /// The attempt that is starting, if one is.
    var starting: UInt64? {
        if case .starting(let attempt) = state.capture { attempt } else { nil }
    }

    var isLive: Bool {
        if case .live = state.capture { true } else { false }
    }

    /// Start pressed, ready, and the capture started at `at` on the session's clock. Returns the live attempt.
    @discardableResult
    mutating func goLive(at time: TimeInterval = 500, date: Date = MeetingStateTests.began,
                         sourceLocation: SourceLocation = #_sourceLocation) -> UInt64 {
        send(.startPressed)
        guard let attempt = starting else {
            Issue.record("start did not begin an attempt", sourceLocation: sourceLocation)
            return 0
        }
        send(.readiness(attempt: attempt, .ready))
        send(.captureStarted(attempt: attempt, at: time, date: date))
        return attempt
    }
}
