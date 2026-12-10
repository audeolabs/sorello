import DictationCore
import Foundation
import MeetingTranscription
import Testing
import TextRules

/// `MeetingRuntime` with fake ports and a manual clock (ARCHITECTURE.md, section 15, "The runtime"): whole meetings
/// through the real reducer and turn detector, the capture let go on every path.
@MainActor
@Suite("Meeting runtime")
struct MeetingRuntimeTests {
    @Test func readinessThenTheCaptureThenALineForEachSpeaker() async throws {
        let rig = Rig()
        rig.holdReadiness = true
        rig.runtime.start()
        await eventually("the readiness check") { rig.readinessChecks == 1 }
        #expect(rig.capturing.requests.isEmpty, "the capture waits for readiness")
        rig.answerReadiness(.ready)
        let capture = try await rig.live()
        #expect(rig.runtime.state.meeting?.began == Rig.date)

        capture.play(me: speech(after: 1), them: speech(after: 0.5))
        await eventually("both lines") { rig.texts == ["Hello from them.", "Hello from me."] }
        #expect(rig.runtime.state.meeting?.lines.map(\.speaker) == [.them, .me])
        let starts = rig.runtime.state.meeting?.lines.map(\.start) ?? []
        #expect(starts.count == 2 && abs(starts[0] - 0.5) < 1e-6 && abs(starts[1] - 1) < 1e-6,
                "a line starts when its speech did, counted from the capture's start: \(starts)")
        #expect(rig.speech.calls.map(\.speaker).sorted { $0.rawValue < $1.rawValue } == [.me, .them])
        rig.runtime.stop()
        await eventually("the stop") { capture.isReleased }
    }

    @Test func stopWhileReadinessIsCheckedCancelsTheCheck() async {
        let rig = Rig()
        rig.holdReadiness = true
        rig.runtime.start()
        await eventually("the readiness check") { rig.readinessChecks == 1 }
        rig.runtime.stop()
        rig.answerReadiness(.ready)
        await eventually("the check, cancelled") { rig.cancelledChecks == 1 }
        await settle()
        #expect(rig.capturing.requests.isEmpty && rig.runtime.state.capture == .idle)
    }

    @Test func aBlockedMeetingStartsNoCapture() async {
        let rig = Rig()
        rig.readiness = .blocked(.microphone)
        rig.runtime.start()
        await eventually("the notice") { rig.runtime.state.notice == .blocked(.microphone) }
        await settle()
        #expect(rig.capturing.requests.isEmpty && rig.runtime.state.capture == .idle)
    }

    @Test(arguments: [(MeetingCaptureFailure.notPermitted, MeetingNotice.blocked(.screenRecording)),
                      (.failed, .couldNotStart)])
    func aCaptureThatCannotStartSaysWhy(failure: MeetingCaptureFailure, notice: MeetingNotice) async {
        let rig = Rig()
        rig.capturing.failNextStart(failure)
        rig.runtime.start()
        await eventually("the notice") { rig.runtime.state.notice == notice }
        #expect(rig.runtime.state.capture == .idle)
    }

    @Test func theRequestAndTheRulesAreReadOncePerCapture() async throws {
        let rig = Rig()
        rig.speech.answer { _ in .success("Twenty three invented apples.") }
        rig.runtime.start()
        let first = try await rig.live()
        #expect(rig.requestReads == 1 && rig.rulesReads == 1)
        rig.rules.spokenNumbers = false
        rig.request = MeetingCaptureRequest(microphoneID: "mic-2")
        first.play(me: speech(after: 1))
        await eventually("the first line") { rig.texts == ["23 invented apples."] }
        #expect(rig.requestReads == 1 && rig.rulesReads == 1, "a capture keeps what it read when it started")
        rig.runtime.stop()
        await eventually("the stop") { first.isReleased }

        rig.clock.advance(by: 100)
        rig.runtime.start()
        let second = try await rig.live(1)
        second.play(me: speech(after: 2))
        await eventually("the second line's text") {
            rig.texts == ["23 invented apples.", "Twenty three invented apples."]
        }
        #expect(rig.capturing.requests == [MeetingCaptureRequest(microphoneID: "mic-1"),
                                           MeetingCaptureRequest(microphoneID: "mic-2")])
        #expect(rig.requestReads == 2 && rig.rulesReads == 2)
        let last = rig.runtime.state.meeting?.lines.last?.start ?? 0
        #expect(abs(last - 102) < 1e-6, "a resumed capture's lines follow on: \(last)")
        rig.runtime.stop()
        await eventually("the stop") { second.isReleased }
    }

    @Test func aCaptureThatReturnsAfterItsAttemptWasAbandonedIsStoppedAndReportedToNoOne() async throws {
        let rig = Rig()
        rig.capturing.holdStarts = true
        rig.runtime.start()
        await eventually("the start") { rig.capturing.waitingStarts == 1 }
        rig.runtime.stop()
        #expect(rig.runtime.state.capture == .idle)
        let late = try #require(rig.capturing.finishStart())
        await eventually("the late capture's stop") { late.isReleased }
        late.play(me: speech(after: 0.5))
        await settle()
        #expect(rig.runtime.state.capture == .idle && rig.runtime.state.meeting == nil)
        #expect(rig.runtime.state.notice == nil && rig.speech.calls.isEmpty)
        #expect(rig.clock.sleepers == 0, "no limit armed for it")
    }

    @Test func stopTranscribesTheTurnsInProgress() async throws {
        let rig = Rig()
        rig.runtime.start()
        let capture = try await rig.live()
        var talking = Signal()
        talking.silence(1)
        talking.tone(1.5)
        capture.play(me: talking, them: Signal(talking.span(0, 2)))
        capture.queueTail([MeetingAudio(speaker: .them, samples: talking.span(2, 2.5), time: 2)])
        await eventually("the lines in progress") { rig.runtime.state.meeting?.lines.count == 2 }
        await settle()
        #expect(rig.texts == [nil, nil])
        rig.runtime.stop()
        await eventually("both lines heard") { rig.texts == ["Hello from me.", "Hello from them."] }
        #expect(capture.stops == 1 && rig.runtime.state.notice == nil)
        #expect(rig.clock.sleepers == 0, "stopping cancels the limit")
    }

    @Test func wordsHeardBeforeStopAreKeptHoweverLateTheirTurnIsReported() async throws {
        let rig = Rig()
        rig.runtime.start()
        let capture = try await rig.live()
        capture.play(me: speech(after: 0.5))
        rig.runtime.stop()
        await eventually("the line") { rig.texts == ["Hello from me."] }
        #expect(capture.stops == 1 && rig.runtime.state.notice == nil)
    }

    @Test func anAudioStreamThatEndsByItselfInterruptsTheMeetingAndKeepsItsLastTurn() async throws {
        let rig = Rig()
        rig.runtime.start()
        let capture = try await rig.live()
        var talking = Signal()
        talking.silence(1)
        talking.tone(1.5)
        capture.play(me: talking)
        await eventually("the line in progress") { rig.runtime.state.meeting?.lines.count == 1 }
        capture.end()
        await eventually("the notice") { rig.runtime.state.notice == .interrupted }
        #expect(rig.runtime.state.capture == .idle)
        #expect(capture.stops == 1, "the runtime releases a capture that ended by itself")
        await eventually("the last line") { rig.texts == ["Hello from me."] }
    }

    @Test func theLimitStopsTheMeeting() async throws {
        let rig = Rig()
        rig.runtime.start()
        let capture = try await rig.live()
        capture.play(me: speech(after: 1))
        await eventually("the line") { rig.texts == ["Hello from me."] }
        await eventually("the limit armed") { rig.clock.sleepers == 1 }
        rig.clock.advance(by: MeetingLimits.longest - 1)
        await settle()
        #expect(capture.stops == 0)
        rig.clock.advance(by: 1)
        await eventually("the stop") { capture.isReleased }
        #expect(rig.runtime.state.notice == .reachedLimit && rig.runtime.state.capture == .idle)
    }

    @Test func aSpeakerWhoseAudioStopsArrivingStillEndsTheirTurn() async throws {
        let rig = Rig()
        rig.runtime.start()
        let capture = try await rig.live()
        var talking = Signal()
        talking.silence(1)
        talking.tone(1)
        var quiet = Signal()
        quiet.silence(2.5)
        capture.play(me: talking, them: quiet)
        await eventually("the line in progress") { rig.runtime.state.meeting?.lines.count == 1 }
        await settle()
        #expect(rig.speech.calls.isEmpty, "me's audio ends at 2 s; them's at 2.5 s says nothing of me after 1.5 s")
        quiet = Signal()
        quiet.silence(1.5)
        capture.play(them: quiet, from: 2.5)
        await eventually("me's turn transcribed") { rig.texts == ["Hello from me."] }
        #expect(rig.speech.calls == [FakeSpeech.Call(speaker: .me, samples: index(1.6))], "0.3 s either side")
        #expect(rig.attempt != nil, "the meeting is still being heard")
        rig.runtime.stop()
        await eventually("the stop") { capture.isReleased }
    }

    @Test func clearCancelsTheTranscriptionsUnderWay() async throws {
        let rig = Rig()
        rig.speech.answer { _ in nil }
        rig.runtime.start()
        let capture = try await rig.live()
        capture.play(me: speech(after: 1))
        await eventually("the transcription") { rig.speech.waiting == 1 }
        rig.runtime.stop()
        await eventually("the stop") { capture.isReleased }
        #expect(rig.texts == [nil])
        rig.runtime.clear()
        #expect(rig.runtime.state.meeting == nil)
        await eventually("the cancellation") { rig.speech.cancelled == 1 }
        rig.speech.complete(.success("Arrived anyway."))
        await settle()
        #expect(rig.runtime.state.meeting == nil)
    }

    @Test func anEngineWithoutAModelStopsTheMeeting() async throws {
        let rig = Rig()
        rig.speech.answer { _ in .failure(.engineUnavailable(.modelMissing)) }
        rig.runtime.start()
        let capture = try await rig.live()
        capture.play(me: speech(after: 1))
        await eventually("the notice") { rig.runtime.state.notice == .blocked(.modelMissing) }
        await eventually("the stop") { capture.isReleased }
        // An empty meeting goes once its capture has ended, which is reported after the release.
        await eventually("no meeting") { rig.runtime.state.meeting == nil }
        #expect(rig.runtime.state.capture == .idle)
    }

    @Test func systemInterruptionStopsTheMeeting() async throws {
        let rig = Rig()
        rig.runtime.start()
        let capture = try await rig.live()
        rig.runtime.systemInterrupted()
        await eventually("the stop") { capture.isReleased }
        #expect(rig.runtime.state.notice == .systemInterrupted)
    }

    @Test func shutdownReleasesALiveCapture() async throws {
        let rig = Rig()
        rig.runtime.start()
        let capture = try await rig.live()
        await rig.runtime.shutdown()
        #expect(capture.isReleased && rig.runtime.state.capture == .idle)
    }

    @Test func shutdownWaitsForACaptureStillStartingAndReleasesIt() async throws {
        let rig = Rig()
        rig.capturing.holdStarts = true
        rig.runtime.start()
        await eventually("the start") { rig.capturing.waitingStarts == 1 }
        let shutdown = Task { await rig.runtime.shutdown() }
        await settle()
        #expect(rig.capturing.captures.isEmpty, "the capture has not come back yet")
        let late = try #require(rig.capturing.finishStart())
        await shutdown.value
        #expect(late.isReleased, "shutdown returned only once the late capture was let go")
    }

    @Test func shutdownDoesNotWaitForACaptureStartedAfterIt() async throws {
        let rig = Rig()
        rig.capturing.holdStarts = true
        rig.runtime.start()
        await eventually("the first start") { rig.capturing.waitingStarts == 1 }
        let returned = Flag()
        let shutdown = Task {
            await rig.runtime.shutdown()
            returned.value = true
        }
        await settle()
        rig.runtime.start()
        await eventually("the second start") { rig.capturing.waitingStarts == 2 }
        let first = try #require(rig.capturing.finishStart())
        await eventually("shutdown returned") { returned.value }
        #expect(first.isReleased)
        let second = try #require(rig.capturing.finishStart())
        await eventually("the second capture live") { rig.attempt != nil }
        #expect(!second.isReleased, "shutdown left the new meeting alone")
        rig.runtime.stop()
        await eventually("the second capture's stop") { second.isReleased }
        await shutdown.value
    }

    @Test func everyTurnBeganReachesTheStateBeforeItsText() async throws {
        let rig = Rig()
        rig.runtime.start()
        let capture = try await rig.live()
        var talking = Signal()
        for _ in 0..<5 {
            talking.silence(1)
            talking.tone(0.5)
        }
        talking.silence(1)
        capture.play(me: talking, them: talking)
        await eventually("ten lines heard") { rig.texts.count == 10 && rig.texts.allSatisfy { $0 != nil } }
        rig.runtime.stop()
        await eventually("the stop") { capture.isReleased }
    }
}

/// A flag the test and a task it starts both see.
@MainActor
final class Flag {
    var value = false
}

/// `seconds` of silence, a second of speech, then enough silence for the turn to end.
func speech(after seconds: Double) -> Signal {
    var signal = Signal()
    signal.silence(seconds)
    signal.tone(1)
    signal.silence(1)
    return signal
}

/// A runtime over fakes, a manual clock, a readiness the test answers, and a request and rules it can change.
@MainActor
final class Rig {
    nonisolated static let date = Date(timeIntervalSince1970: 1_800_000_000)

    let clock = ManualClock()
    let capturing = FakeCapturing()
    let speech = FakeSpeech()
    var readiness = MeetingReadiness.ready
    var holdReadiness = false
    var request = MeetingCaptureRequest(microphoneID: "mic-1")
    var rules = TextRuleOptions(pressEnterCommand: true, spokenNumbers: true, spokenDelimiters: true, promptTag: "")
    private(set) var readinessChecks = 0
    /// Checks that found their task cancelled once they were answered.
    private(set) var cancelledChecks = 0
    private(set) var requestReads = 0
    private(set) var rulesReads = 0
    private var waitingReadiness: CheckedContinuation<MeetingReadiness, Never>?

    lazy var runtime: MeetingRuntime = {
        let ports = MeetingPorts(capture: capturing, speech: speech, readiness: { [unowned self] in await check() },
                                 clock: clock, date: { Rig.date })
        return MeetingRuntime(ports: ports, request: { [unowned self] in
            requestReads += 1
            return request
        }, rules: { [unowned self] in
            rulesReads += 1
            return rules
        })
    }()

    /// The lines' texts, in order.
    var texts: [String?] { runtime.state.meeting?.lines.map(\.text) ?? [] }

    /// The live attempt, if one is.
    var attempt: UInt64? {
        if case .live(let attempt) = runtime.state.capture { attempt } else { nil }
    }

    func answerReadiness(_ answer: MeetingReadiness) {
        waitingReadiness?.resume(returning: answer)
        waitingReadiness = nil
    }

    private func check() async -> MeetingReadiness {
        readinessChecks += 1
        guard holdReadiness else { return readiness }
        let answer = await withCheckedContinuation { waitingReadiness = $0 }
        if Task.isCancelled { cancelledChecks += 1 }
        return answer
    }

    /// Waits for capture `index` to be live, and returns it.
    func live(_ index: Int = 0, sourceLocation: SourceLocation = #_sourceLocation) async throws -> FakeCapture {
        await eventually("capture \(index) live", sourceLocation: sourceLocation) {
            capturing.captures.count > index && attempt != nil
        }
        return try #require(capturing.captures.dropFirst(index).first, sourceLocation: sourceLocation)
    }
}
