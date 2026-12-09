import Foundation

/// The session's Live Activity (ARCHITECTURE.md, "Live Activity"): what it shows for each host state, what its
/// content may carry, and when the driver starts, updates and ends it, against a fake ActivityKit backend.
enum SessionActivityTests {
    static var tests: [TestCase] {
        [
            ("onlyAnActiveSessionShows", testOnlyAnActiveSessionShows),
            ("phaseForEachDictationPhase", testPhaseForEachDictationPhase),
            ("contentCarriesOnlyThePhaseDatesAndFlags", testContentCarriesOnlyThePhaseDatesAndFlags),
            ("staleDates", testStaleDates),
            ("launchEndsLeftovers", isolated(testLaunchEndsLeftovers)),
            ("startsOnceInTheForeground", isolated(testStartsOnceInTheForeground)),
            ("disabledOrRefusedNeverNags", isolated(testDisabledOrRefusedNeverNags)),
            ("updatesOnlyWhenThePhaseOrDatesChange", isolated(testUpdatesOnlyWhenThePhaseOrDatesChange)),
            ("dictationRoundTrip", isolated(testDictationRoundTrip)),
            ("briefTranscriptionStaysReadable", isolated(testBriefTranscriptionStaysReadable)),
            ("recordingIsNeverHeld", isolated(testRecordingIsNeverHeld)),
            ("sessionEndEndsAtOnce", isolated(testSessionEndEndsAtOnce)),
            ("newSessionReplacesTheOldActivity", isolated(testNewSessionReplacesTheOldActivity)),
            ("settleReportsWhetherTheActivityShows", isolated(testSettleReportsWhetherTheActivityShows)),
            ("aQueuedStartRefusedLaterIsForgottenWithoutSettle", isolated(testAQueuedStartRefusedLaterIsForgottenWithoutSettle)),
            ("aQueuedStartEndedBeforeItsTurnIsNeverRequested", isolated(testAQueuedStartEndedBeforeItsTurnIsNeverRequested)),
            ("startedAtIsWhenTheActivityStarted", isolated(testStartedAtIsWhenTheActivityStarted)),
            ("aRemovedActivityIsReportedAndShownAgainOnlyWhenItMayStart",
             isolated(testARemovedActivityIsReportedAndShownAgainOnlyWhenItMayStart)),
            ("reduceMotionChangesOnlyOpacity", testReduceMotionChangesOnlyOpacity),
            ("countdownSpeaksTheBarsWords", testCountdownSpeaksTheBarsWords),
            ("tickHintsReflectWaitHoldAndEnablementCallback", isolated(testTickHintsReflectWaitHoldAndEnablementCallback)),
        ]
    }

    private static func isolated(_ body: @escaping @MainActor () -> Void) -> () -> Void {
        { MainActor.assumeIsolated { body() } }
    }

    private static let now = Fixture.now
    private static let sessionA = UUID(uuidString: "00000000-0000-4000-8000-0000000000B1")!
    private static let sessionB = UUID(uuidString: "00000000-0000-4000-8000-0000000000B2")!

    private static func input(_ session: HostStatus.Session = .active, id: UUID? = sessionA,
                              expiresAt: Date? = now + 300, dictation: DictationStatus? = nil,
                              model: HostStatus.Model = .ready) -> SessionActivityInput {
        SessionActivityInput(sessionID: session == .inactive ? nil : id, session: session, sessionExpiresAt: expiresAt,
                             dictation: dictation, model: model)
    }

    /// What the policy shows for `input` at `now`, with no note's end behind it.
    private static func policyState(_ input: SessionActivityInput) -> SessionActivityState? {
        SessionActivityPolicy.state(for: input, now: now)
    }

    private static func ready(endsAt: Date? = now + 300) -> SessionActivityState {
        SessionActivityState(phase: .ready, endsAt: endsAt, since: nil)
    }

    private static func recording(since: Date) -> SessionActivityState {
        SessionActivityState(phase: .recording, endsAt: nil, since: since)
    }

    private static let transcribing = SessionActivityState(phase: .transcribing, endsAt: nil, since: nil)
    private static let preparing = SessionActivityState(phase: .preparing, endsAt: nil, since: nil)

    // MARK: Motion and words

    /// With Reduce Motion every phase change of the activity is opacity only: no view grows, shrinks or slides as it
    /// arrives or leaves, and neither the mark's dot nor the strip's dots change size, so the strip's shape shows in
    /// brightness alone. Without it, the small scale changes stay. Nothing animates in Always On.
    private static func testReduceMotionChangesOnlyOpacity() {
        let handovers: [(Bool) -> SessionActivityMotion.Handover] = [
            SessionActivityMotion.words, SessionActivityMotion.compactTrailing, SessionActivityMotion.minimalDot,
        ]
        for handover in handovers {
            TestSupport.expectEqual(handover(true), .fade)
            TestSupport.expect(handover(false) != .fade, "no motion without Reduce Motion")
        }
        for phase in SessionActivityState.Phase.allCases {
            for stale in [false, true] {
                TestSupport.expectEqual(SessionActivityMotion.markDotScale(phase: phase, isStale: stale, reduceMotion: true), 1)
            }
        }
        TestSupport.expect(SessionActivityMotion.markDotScale(phase: .recording, isStale: false, reduceMotion: false) > 1,
                           "the mark's dot no longer swells while recording")
        TestSupport.expectEqual(SessionActivityMotion.markDotScale(phase: .ready, isStale: false, reduceMotion: false), 1)
        for lit in [0.0, 0.3, 1] {
            TestSupport.expectEqual(SessionActivityMotion.dotScale(lit: lit, reduceMotion: true), 1)
        }
        TestSupport.expect(SessionActivityMotion.dotScale(lit: 1, reduceMotion: false)
            > SessionActivityMotion.dotScale(lit: 0, reduceMotion: false), "lit dots do not grow")
        TestSupport.expect(SessionActivityMotion.dotScale(lit: 1, reduceMotion: false) <= 1, "a lit dot outgrows its place")
        TestSupport.expectEqual(SessionActivityMotion.duration(luminanceReduced: true), nil)
        TestSupport.expect((SessionActivityMotion.duration(luminanceReduced: false) ?? 1) <= 0.3, "phase changes are slow")
    }

    /// The bar and the island describe the idle countdown in the same words. The island and the Lock Screen show it
    /// beside a small timer glyph, "4:58" in the expanded island and "4:53 left" on the Lock Screen, instead of
    /// "ends in 4:58" and "Session ends in 4:53 if idle". VoiceOver still hears the whole meaning, in the menu's words
    /// ("Session ends in 2 min if idle", whole minutes to the nearest, never under one).
    private static func testCountdownSpeaksTheBarsWords() {
        let lead = "ends in", tail = "if idle"
        TestSupport.expectEqual(SessionActivityState.countdownSymbol, "timer")
        TestSupport.expectEqual(SessionActivityState.lockScreenCountdownTail, "left")
        let spoken = SessionActivityState.countdownSpokenLead
        TestSupport.expect(spoken.hasPrefix("Session ends") && spoken.contains(tail), "VoiceOver misses the meaning: \(spoken)")
        TestSupport.expect(("4:53 " + SessionActivityState.lockScreenCountdownTail).count < "Session ends in 4:53 if idle".count / 2,
                           "the Lock Screen's countdown is still wordy")
        TestSupport.expectEqual(KeyboardMessages.idleTimeout(minutes: 2), "\(lead) 2 min \(tail)")
        var status = Fixture.status(.active, heartbeatAt: now)
        status.model = .ready
        for (left, minutes) in [(135.0, 2), (150, 3), (179, 3), (20, 1), (300, 5)] {
            status.sessionExpiresAt = now + left
            TestSupport.expectEqual(KeyboardMessages.sessionSummary(for: status, now: now), "Session \(lead) \(minutes) min \(tail)")
            TestSupport.expectEqual(KeyboardMessages.spokenStatus(mode: .ready, status: status, launcherFailed: false, now: now),
                                    "Session \(lead) \(minutes) min \(tail)")
        }
    }

    // MARK: What it shows

    private static func testOnlyAnActiveSessionShows() {
        TestSupport.expectEqual(policyState(input(.inactive, expiresAt: nil)), nil)
        // Starting: capture is not running yet, and a failed start never flashes an activity.
        TestSupport.expectEqual(policyState(input(.starting, expiresAt: nil)), nil)
        TestSupport.expectEqual(policyState(input(.starting, expiresAt: nil,
                                                                        dictation: Fixture.dictation(.starting))), nil)
        // A transcription the session's end left running is not a session.
        TestSupport.expectEqual(policyState(input(.inactive, expiresAt: nil,
                                                                        dictation: Fixture.dictation(.transcribing))), nil)
        TestSupport.expectEqual(policyState(input()), ready())
    }

    private static func testPhaseForEachDictationPhase() {
        let startedAt = now - 2
        func state(_ phase: DictationStatus.Phase, model: HostStatus.Model = .ready,
                   expiresAt: Date? = nil) -> SessionActivityState? {
            policyState(input(expiresAt: expiresAt, dictation: Fixture.dictation(phase, startedAt: startedAt),
                                                   model: model))
        }
        // The timer counts from the admission, so the island turns the moment Start is tapped.
        TestSupport.expectEqual(state(.starting), recording(since: startedAt))
        TestSupport.expectEqual(state(.recording), recording(since: startedAt))
        TestSupport.expectEqual(state(.recording, model: .preparing), recording(since: startedAt))
        TestSupport.expectEqual(state(.transcribing), transcribing)
        // Waiting for the model after Stop says why it takes a while.
        TestSupport.expectEqual(state(.transcribing, model: .preparing), preparing)
        for phase in [DictationStatus.Phase.completed, .failed, .cancelled] {
            TestSupport.expectEqual(state(phase, expiresAt: now + 120), ready(endsAt: now + 120))
            TestSupport.expectEqual(state(phase, model: .preparing, expiresAt: now + 120), ready(endsAt: now + 120))
        }
    }

    /// Every stored property is the phase, a date or a flag: no text, no audio, no level, no note (ARCHITECTURE.md,
    /// privacy invariant 10). A flag that is false is absent, so a state of an earlier build decodes unchanged.
    private static func testContentCarriesOnlyThePhaseDatesAndFlags() {
        let full = SessionActivityState(phase: .noteRecording, endsAt: now, since: now, onPower: true, lastMinutes: true,
                                        atLimit: true, offersNote: true)
        for child in Mirror(reflecting: full).children {
            TestSupport.expect(child.value is SessionActivityState.Phase || child.value is Date? || child.value is Bool?,
                               "\(child.label ?? "?") is neither the phase, a date nor a flag")
        }
        TestSupport.expectEqual(Mirror(reflecting: full).children.compactMap(\.label),
                                ["phase", "endsAt", "since", "onPower", "lastMinutes", "atLimit", "offersNote"])
        TestSupport.expectEqual(SessionActivityState.Phase.allCases.map(\.rawValue),
                                ["ready", "recording", "transcribing", "preparing",
                                 "notePreparing", "noteRecording", "noteSaving", "noteSaved"])
        let earlier = try! JSONDecoder().decode(SessionActivityState.self, from: Data(#"{"phase":"ready","endsAt":10}"#.utf8))
        TestSupport.expectEqual(earlier, ready(endsAt: Date(timeIntervalSinceReferenceDate: 10)))
        TestSupport.expectEqual(try! JSONDecoder().decode(SessionActivityState.self, from: try! JSONEncoder().encode(full)), full)
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        let json = String(decoding: try! encoder.encode(ready(endsAt: Date(timeIntervalSinceReferenceDate: 10))), as: UTF8.self)
        TestSupport.expectEqual(json, #"{"endsAt":10,"phase":"ready"}"#)
        let decoded = try! JSONDecoder().decode(SessionActivityState.self, from: try! JSONEncoder().encode(recording(since: now)))
        TestSupport.expectEqual(decoded, recording(since: now))
    }

    private static func testStaleDates() {
        let grace = SessionActivityPolicy.staleGrace
        TestSupport.expect(grace > 0 && grace <= 60, "the grace is a few seconds, not a session")
        // A killed app's activity turns stale just after the session would have ended or the recording been cut off.
        TestSupport.expectEqual(SessionActivityPolicy.staleDate(for: ready(endsAt: now + 300), now: now), now + 300 + grace)
        TestSupport.expectEqual(SessionActivityPolicy.staleDate(for: recording(since: now - 10), now: now),
                                now - 10 + DictationProtocol.maxDictationDuration + grace)
        for state in [transcribing, preparing] {
            TestSupport.expectEqual(SessionActivityPolicy.staleDate(for: state, now: now),
                                    now + SessionActivityPolicy.waitStaleInterval)
        }
        TestSupport.expectEqual(SessionActivityPolicy.staleDate(for: ready(endsAt: nil), now: now),
                                now + SessionActivityPolicy.waitStaleInterval)
    }

    // MARK: Start, update, end

    @MainActor
    private static func testLaunchEndsLeftovers() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        driver.launch()
        driver.launch()
        TestSupport.expectEqual(backend.calls, [.endLeftovers])
        driver.sync(input(.inactive, expiresAt: nil), mayStart: true, now: now)
        TestSupport.expectEqual(backend.calls, [.endLeftovers])
    }

    @MainActor
    private static func testStartsOnceInTheForeground() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        driver.sync(input(.starting, expiresAt: nil), mayStart: true, now: now)
        TestSupport.expectEqual(backend.calls, [])
        // ActivityKit starts an activity only in the foreground.
        driver.sync(input(), mayStart: false, now: now)
        TestSupport.expectEqual(backend.calls, [])
        driver.sync(input(), mayStart: true, now: now)
        let content = SessionActivityContent(state: ready(), staleDate: now + 300 + SessionActivityPolicy.staleGrace)
        TestSupport.expectEqual(backend.calls, [.start(content)])
        driver.sync(input(), mayStart: true, now: now + 1)
        driver.sync(input(), mayStart: false, now: now + 2)
        TestSupport.expectEqual(backend.calls, [.start(content)])
    }

    /// A voice note's cap counts ActivityKit's lifetime from when the activity started: updates keep that moment, and
    /// with no activity there is none.
    @MainActor
    private static func testStartedAtIsWhenTheActivityStarted() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        TestSupport.expectEqual(driver.startedAt, nil)
        driver.sync(input(), mayStart: false, now: now)
        TestSupport.expectEqual(driver.startedAt, nil)
        driver.sync(input(), mayStart: true, now: now + 1)
        TestSupport.expectEqual(driver.startedAt, now + 1)
        driver.sync(input(dictation: Fixture.dictation(.recording)), mayStart: true, now: now + 5)
        TestSupport.expectEqual(driver.startedAt, now + 1)
        driver.sync(input(.inactive, expiresAt: nil), mayStart: true, now: now + 6)
        TestSupport.expectEqual(driver.startedAt, nil)
        backend.refuses = true
        driver.sync(input(id: sessionB), mayStart: true, now: now + 7)
        TestSupport.expectEqual(driver.startedAt, nil)
    }

    @MainActor
    private static func testDisabledOrRefusedNeverNags() {
        let backend = FakeActivityBackend()
        backend.enabled = false
        let driver = SessionActivityDriver(backend: backend)
        driver.sync(input(), mayStart: true, now: now)
        driver.sync(input(dictation: Fixture.dictation(.recording)), mayStart: true, now: now + 1)
        driver.sync(input(.inactive, expiresAt: nil), mayStart: true, now: now + 2)
        TestSupport.expectEqual(backend.calls, [])
        // Turned back on: the next session in the foreground shows.
        backend.enabled = true
        driver.sync(input(id: sessionB), mayStart: true, now: now + 3)
        TestSupport.expectEqual(backend.calls.count, 1)
        // A start the system refuses is not retried for that session.
        let refusing = FakeActivityBackend()
        refusing.refuses = true
        let other = SessionActivityDriver(backend: refusing)
        other.sync(input(), mayStart: true, now: now)
        other.sync(input(dictation: Fixture.dictation(.recording)), mayStart: true, now: now + 1)
        other.sync(input(expiresAt: now + 400), mayStart: true, now: now + 2)
        TestSupport.expectEqual(refusing.calls.count, 1)
        other.sync(input(.inactive, expiresAt: nil), mayStart: true, now: now + 3)
        TestSupport.expectEqual(refusing.calls.count, 1)
        refusing.refuses = false
        other.sync(input(id: sessionB), mayStart: true, now: now + 4)
        TestSupport.expectEqual(refusing.calls.count, 2)
    }

    @MainActor
    private static func testUpdatesOnlyWhenThePhaseOrDatesChange() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        let startedAt = now - 1
        driver.sync(input(dictation: Fixture.dictation(.recording, startedAt: startedAt, updatedAt: now)), mayStart: true, now: now)
        // Heartbeats (a new `updatedAt`, levels) and the model state while recording change nothing shown.
        for step in 1 ... 20 {
            let at = now + Double(step) * 0.1
            driver.sync(input(dictation: Fixture.dictation(.recording, startedAt: startedAt, updatedAt: at),
                              model: step.isMultiple(of: 2) ? .preparing : .ready), mayStart: false, now: at)
        }
        TestSupport.expectEqual(backend.calls.count, 1)
        // A new idle expiry (the session length changed) is a date change.
        let backend2 = FakeActivityBackend()
        let idle = SessionActivityDriver(backend: backend2)
        idle.sync(input(expiresAt: now + 300), mayStart: true, now: now)
        idle.sync(input(expiresAt: now + 300), mayStart: false, now: now + 5)
        idle.sync(input(expiresAt: now + 900), mayStart: false, now: now + 6)
        TestSupport.expectEqual(backend2.calls.last,
                                .update(SessionActivityContent(state: ready(endsAt: now + 900),
                                                               staleDate: now + 900 + SessionActivityPolicy.staleGrace)))
        TestSupport.expectEqual(backend2.calls.count, 2)
    }

    @MainActor
    private static func testDictationRoundTrip() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        driver.sync(input(), mayStart: true, now: now)
        // In the background from here, as when dictating from another app.
        let startedAt = now + 10
        driver.sync(input(expiresAt: nil, dictation: Fixture.dictation(.starting, startedAt: startedAt)), mayStart: false,
                    now: startedAt)
        driver.sync(input(expiresAt: nil, dictation: Fixture.dictation(.recording, startedAt: startedAt)), mayStart: false,
                    now: startedAt + 0.2)
        driver.sync(input(expiresAt: nil, dictation: Fixture.dictation(.transcribing, startedAt: startedAt), model: .preparing),
                    mayStart: false, now: startedAt + 5)
        driver.sync(input(expiresAt: nil, dictation: Fixture.dictation(.transcribing, startedAt: startedAt)), mayStart: false,
                    now: startedAt + 9)
        driver.sync(input(expiresAt: startedAt + 310, dictation: Fixture.dictation(.completed, startedAt: startedAt)),
                    mayStart: false, now: startedAt + 10)
        TestSupport.expectEqual(backend.calls.map(\.state), [
            ready(), recording(since: startedAt), preparing, transcribing, ready(endsAt: startedAt + 310),
        ])
        TestSupport.expectEqual(backend.calls.map(\.kind), [.start, .update, .update, .update, .update])
    }

    @MainActor
    private static func testBriefTranscriptionStaysReadable() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        let hold = SessionActivityPolicy.minimumWaitDisplay
        TestSupport.expect(hold >= 0.3 && hold <= 0.6, "the hold is long enough to read, short enough to stay snappy")
        driver.sync(input(dictation: Fixture.dictation(.recording)), mayStart: true, now: now)
        driver.sync(input(dictation: Fixture.dictation(.transcribing)), mayStart: false, now: now + 1)
        // A fast transcription: the result is in 50 ms later. Transcribing stays until it has been shown `hold`.
        let done = input(expiresAt: now + 301, dictation: Fixture.dictation(.completed))
        driver.sync(done, mayStart: false, now: now + 1.05)
        driver.sync(done, mayStart: false, now: now + 1 + hold - 0.01)
        TestSupport.expectEqual(backend.calls.last?.state, transcribing)
        driver.sync(done, mayStart: false, now: now + 1 + hold)
        TestSupport.expectEqual(backend.calls.last?.state, ready(endsAt: now + 301))
        TestSupport.expectEqual(backend.calls.count, 3)
    }

    @MainActor
    private static func testRecordingIsNeverHeld() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        driver.sync(input(dictation: Fixture.dictation(.transcribing)), mayStart: true, now: now)
        // The next dictation starts while the last transcript is still showing as "transcribing".
        driver.sync(input(dictation: Fixture.dictation(.starting, Fixture.otherRequestID, startedAt: now + 0.1)),
                    mayStart: false, now: now + 0.1)
        TestSupport.expectEqual(backend.calls.last?.state, recording(since: now + 0.1))
    }

    @MainActor
    private static func testSessionEndEndsAtOnce() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        driver.sync(input(dictation: Fixture.dictation(.transcribing)), mayStart: true, now: now)
        // Ended in the background (idle expiry, an interruption), even while a wait is being held.
        driver.sync(input(.inactive, expiresAt: nil, dictation: Fixture.dictation(.transcribing)), mayStart: false,
                    now: now + 0.05)
        TestSupport.expectEqual(backend.calls.last, .end)
        driver.sync(input(.inactive, expiresAt: nil), mayStart: false, now: now + 1)
        driver.sync(input(.starting, id: sessionB, expiresAt: nil), mayStart: true, now: now + 2)
        TestSupport.expectEqual(backend.calls.map(\.kind), [.start, .end])
    }

    @MainActor
    private static func testNewSessionReplacesTheOldActivity() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        driver.sync(input(), mayStart: true, now: now)
        // The end of session A was never seen (the two writes fell between syncs): B gets its own activity.
        driver.sync(input(id: sessionB, expiresAt: now + 400), mayStart: true, now: now + 1)
        TestSupport.expectEqual(backend.calls.map(\.kind), [.start, .end, .start])
        TestSupport.expectEqual(backend.calls.last?.state, ready(endsAt: now + 400))
        // In the background it cannot start one, so A's is still ended.
        let background = FakeActivityBackend()
        let other = SessionActivityDriver(backend: background)
        other.sync(input(), mayStart: true, now: now)
        other.sync(input(id: sessionB), mayStart: false, now: now + 1)
        TestSupport.expectEqual(background.calls.map(\.kind), [.start, .end])
    }

    /// The session control's background start waits for ActivityKit's answer (ARCHITECTURE.md, "Live Activity",
    /// Settle): a request accepted only into the queue and refused later counts as refused, is forgotten, and is not
    /// asked again for that session.
    @MainActor
    private static func testSettleReportsWhetherTheActivityShows() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        TestSupport.expectEqual(settled(driver), false)   // nothing shown
        driver.sync(input(), mayStart: true, now: now)
        TestSupport.expectEqual(settled(driver), true)
        driver.sync(input(.inactive, expiresAt: nil), mayStart: true, now: now + 1)
        TestSupport.expectEqual(settled(driver), false)   // ended

        let late = FakeActivityBackend()
        late.refusesOnceQueued = true
        let other = SessionActivityDriver(backend: late)
        other.sync(input(), mayStart: true, now: now)
        TestSupport.expectEqual(settled(other), false)
        other.sync(input(), mayStart: true, now: now + 1)
        other.sync(input(dictation: Fixture.dictation(.recording)), mayStart: true, now: now + 2)
        TestSupport.expectEqual(late.calls.map(\.kind), [.start])
        // Another session may ask again.
        late.refusesOnceQueued = false
        other.sync(input(id: sessionB), mayStart: true, now: now + 3)
        TestSupport.expectEqual(late.calls.map(\.kind), [.start, .start])
        TestSupport.expectEqual(settled(other), true)
    }

    /// A start queued behind an end still in flight (here a leftover's, at launch) that ActivityKit refuses when its
    /// turn comes counts as refused (ARCHITECTURE.md, "Live Activity", Start), in the foreground too, where nothing
    /// calls `settle()`: the driver shows none and does not ask again for that session.
    @MainActor
    private static func testAQueuedStartRefusedLaterIsForgottenWithoutSettle() {
        let system = FakeActivitySystem()
        system.holdLeftover()
        let driver = SessionActivityDriver(backend: QueuedActivityBackend(system: system))
        driver.launch()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { system.holdsLeftover }, "the leftover's end never began")
        system.refuses = true
        driver.sync(input(), mayStart: true, now: now)
        TestSupport.expectEqual(system.requests.count, 0)   // waits behind the leftover's end
        system.releaseLeftover()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { system.requests.count == 1 }, "the queued start never ran")
        TestSupport.expectEqual(driver.startedAt, nil)
        // Not asked again for that session, in the foreground or from a control.
        driver.sync(input(dictation: Fixture.dictation(.recording)), mayStart: true, now: now + 1)
        driver.sync(input(), mayStart: true, now: now + 2)
        TestSupport.expectEqual(system.requests.count, 1)
        TestSupport.expectEqual(driver.startedAt, nil)
        // Another session may ask again.
        system.refuses = false
        driver.sync(input(id: sessionB), mayStart: true, now: now + 3)
        TestSupport.expectEqual(system.requests.count, 2)
        TestSupport.expectEqual(driver.startedAt, now + 3)
        TestSupport.expectEqual(settled(driver), true)
    }

    /// A start queued behind an end in flight, then ended or replaced before its turn, is never requested: ActivityKit
    /// sees only the start that is current when the queue reaches it.
    @MainActor
    private static func testAQueuedStartEndedBeforeItsTurnIsNeverRequested() {
        let system = FakeActivitySystem()
        system.holdLeftover()
        let backend = QueuedActivityBackend(system: system)
        let driver = SessionActivityDriver(backend: backend)
        driver.launch()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { system.holdsLeftover }, "the leftover's end never began")
        driver.sync(input(), mayStart: true, now: now)
        driver.sync(input(.inactive, expiresAt: nil), mayStart: true, now: now + 1)
        driver.sync(input(id: sessionB, expiresAt: now + 400), mayStart: true, now: now + 2)
        TestSupport.expectEqual(system.requests.count, 0)   // all wait behind the leftover's end
        system.releaseLeftover()
        TestSupport.expectEqual(settled(driver), true)
        TestSupport.expectEqual(system.requests.map(\.state), [ready(endsAt: now + 400)])
        TestSupport.expectEqual(system.ended, 1)   // the leftover's, and no activity of session A's
    }

    /// The user removes the activity from the Lock Screen, or the system ends it (ARCHITECTURE.md, "Live Activity",
    /// Removed): the driver says so once and shows none, and nothing brings it back but a sync that may start one.
    @MainActor
    private static func testARemovedActivityIsReportedAndShownAgainOnlyWhenItMayStart() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        var removals = 0
        driver.onRemoved = { removals += 1 }
        backend.remove()   // nothing shown: nothing to report
        TestSupport.expectEqual(removals, 0)
        driver.sync(input(), mayStart: true, now: now)
        TestSupport.expectEqual(driver.startedAt, now)
        backend.remove()
        TestSupport.expectEqual(removals, 1)
        TestSupport.expectEqual(driver.startedAt, nil)
        TestSupport.expectEqual(settled(driver), false)
        // In the background nothing can start one, and nothing is left to update or end.
        driver.sync(input(dictation: Fixture.dictation(.recording)), mayStart: false, now: now + 1)
        TestSupport.expectEqual(backend.calls.map(\.kind), [.start])
        // The app active again, or a control's intent: the session shows again, counted from then.
        driver.sync(input(), mayStart: true, now: now + 2)
        TestSupport.expectEqual(backend.calls.map(\.kind), [.start, .start])
        TestSupport.expectEqual(driver.startedAt, now + 2)
        TestSupport.expectEqual(removals, 1)
    }

    /// Runs `settle()` on the main actor and waits for its answer.
    @MainActor
    private static func settled(_ driver: SessionActivityDriver) -> Bool? {
        var answer: Bool?
        Task { @MainActor in answer = await driver.settle() }
        _ = TestSupport.waitUntil(timeout: 2) { answer != nil }
        return answer
    }

    @MainActor
    private static func testTickHintsReflectWaitHoldAndEnablementCallback() {
        let backend = FakeActivityBackend()
        let driver = SessionActivityDriver(backend: backend)
        var enablementChanges = 0
        driver.onEnablementChanged = { enablementChanges += 1 }
        backend.onEnablementChanged?()
        TestSupport.expectEqual(enablementChanges, 1)

        TestSupport.expect(!driver.needsFastTick, "idle driver asked for fast tick")
        TestSupport.expect(!driver.needsSlowTick, "idle driver asked for slow tick")
        driver.sync(input(dictation: Fixture.dictation(.recording)), mayStart: true, now: now)
        driver.sync(input(dictation: Fixture.dictation(.transcribing)), mayStart: false, now: now + 1)
        // Result arrives within the hold window: driver requests fast ticks until the hold expires.
        let done = input(expiresAt: now + 301, dictation: Fixture.dictation(.completed))
        driver.sync(done, mayStart: false, now: now + 1.05)
        TestSupport.expect(driver.needsFastTick, "driver did not request fast tick during wait hold")
        let hold = SessionActivityPolicy.minimumWaitDisplay
        driver.sync(done, mayStart: false, now: now + 1 + hold)
        TestSupport.expect(!driver.needsFastTick, "driver still requested fast tick after hold ended")
    }
}

/// ActivityKit, faked: every call in order, and the alerts its updates carried.
@MainActor
final class FakeActivityBackend: SessionActivityBackend {
    enum Call: Equatable {
        case endLeftovers, start(SessionActivityContent), update(SessionActivityContent), end

        enum Kind: Equatable { case endLeftovers, start, update, end }

        var kind: Kind {
            switch self {
            case .endLeftovers: .endLeftovers
            case .start: .start
            case .update: .update
            case .end: .end
            }
        }

        var state: SessionActivityState? {
            switch self {
            case .start(let content), .update(let content): content.state
            case .endLeftovers, .end: nil
            }
        }
    }

    var calls: [Call] = []
    /// Each alert an update carried, with the state it showed.
    var alerts: [(alert: SessionActivityAlert, state: SessionActivityState)] = []
    var enabled = true
    var refuses = false
    /// `start` accepts the request into the queue, and ActivityKit refuses it there.
    var refusesOnceQueued = false
    /// Whether the activity this run started exists, once every call is answered.
    private var exists = false

    var onRemoved: (@MainActor () -> Void)?
    var onStartRefused: (@MainActor () -> Void)?
    var onEnablementChanged: (@MainActor () -> Void)?

    var areActivitiesEnabled: Bool { enabled }

    /// The user removes the activity from the Lock Screen, or the system ends it.
    func remove() {
        exists = false
        onRemoved?()
    }

    func endLeftovers() { calls.append(.endLeftovers) }

    func start(_ content: SessionActivityContent) -> Bool {
        calls.append(.start(content))
        exists = !refuses && !refusesOnceQueued
        return !refuses
    }

    func update(_ content: SessionActivityContent, alert: SessionActivityAlert?) {
        calls.append(.update(content))
        if let alert { alerts.append((alert, content.state)) }
    }

    func end() {
        calls.append(.end)
        exists = false
    }

    func settle() async -> Bool {
        await Task.yield()
        return exists
    }
}

/// ActivityKit's calls, faked under the real `QueuedActivityBackend`: what was requested and ended, a leftover whose
/// end waits until released, and refusals.
@MainActor
final class FakeActivitySystem: SessionActivitySystem {
    final class Handle {}

    var areActivitiesEnabled = true
    var onEnablementChanged: (@MainActor () -> Void)?
    /// `request` throws, as ActivityKit does when it refuses.
    var refuses = false
    private(set) var requests: [SessionActivityContent] = []
    private(set) var ended = 0
    private var leftovers: [Handle] = []
    private var leftoverHeld = false
    private var held: CheckedContinuation<Void, Never>?

    struct Refused: Error {}

    /// An earlier run left an activity, whose end, once asked for, waits for `releaseLeftover()`.
    func holdLeftover() {
        leftovers = [Handle()]
        leftoverHeld = true
    }

    /// The leftover's end has begun and waits.
    var holdsLeftover: Bool { held != nil }

    func releaseLeftover() {
        leftoverHeld = false
        held?.resume()
        held = nil
    }

    func refreshEnablement() {}

    func activities() -> [Handle] { leftovers }

    func request(_ content: SessionActivityContent) throws -> Handle {
        requests.append(content)
        if refuses { throw Refused() }
        return Handle()
    }

    func update(_ activity: Handle, _ content: SessionActivityContent, alert: SessionActivityAlert?) async {}

    func end(_ activity: Handle) async {
        if leftovers.contains(where: { $0 === activity }), leftoverHeld {
            await withCheckedContinuation { held = $0 }
        }
        ended += 1
    }

    func removal(of activity: Handle) async -> Bool { false }
}
