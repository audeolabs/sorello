import DictionaryKit
import Foundation

/// Drives `HostSessionCore` through the contract's host scenarios with a fake capture, transcriber,
/// clock and background-task source. Files go to a temporary directory; no Darwin signals are posted.
enum HostSessionCoreTests {
    static var tests: [TestCase] {
        [
            ("launchRecoversInterruptedRequestAndPurges", isolated(testLaunchRecoversInterruptedRequestAndPurges)),
            ("foregroundRecordStartsSessionAndRecords", isolated(testForegroundRecordStartsSessionAndRecords)),
            ("practiceEndsAfterFailedRetry", isolated(testPracticeEndsAfterFailedRetry)),
            ("practiceEndsOnlyItsOwnSession", isolated(testPracticeEndsOnlyItsOwnSession)),
            ("finishWritesResultBeforeCompleted", isolated(testFinishWritesResultBeforeCompleted)),
            ("backgroundRecordWithoutSessionIsRejected", isolated(testBackgroundRecordWithoutSessionIsRejected)),
            ("rejectionDuringDictationIsOnlyRemembered", isolated(testRejectionDuringDictationIsOnlyRemembered)),
            ("newerRecordSupersedesTranscription", isolated(testNewerRecordSupersedesTranscription)),
            ("staleFirstBufferIsIgnored", isolated(testStaleFirstBufferIsIgnored)),
            ("cancelAndEarlyFinish", isolated(testCancelAndEarlyFinish)),
            ("startupTimeout", isolated(testStartupTimeout)),
            ("dismissedKeyboardCancelsInBackground", isolated(testDismissedKeyboardCancelsInBackground)),
            ("maxDurationAutoFinishes", isolated(testMaxDurationAutoFinishes)),
            ("idleExpiryCountsOnlyWhileIdle", isolated(testIdleExpiryCountsOnlyWhileIdle)),
            ("deviceLockCancelsEverything", isolated(testDeviceLockCancelsEverything)),
            ("backgroundTimeExpiry", isolated(testBackgroundTimeExpiry)),
            ("transcriptionFailureIsReported", isolated(testTranscriptionFailureIsReported)),
            ("permissionPrompt", isolated(testPermissionPrompt)),
            ("audioStartFailure", isolated(testAudioStartFailure)),
            ("interruptionEndsSession", isolated(testInterruptionEndsSession)),
            ("engineFailureWaitsForGraceAndRestartsInBackground", isolated(testEngineFailureWaitsForGraceAndRestartsInBackground)),
            ("staleEngineFailureIsIgnored", isolated(testStaleEngineFailureIsIgnored)),
            ("sessionIsActiveOnlyOnceCaptureReportsRunning", isolated(testSessionIsActiveOnlyOnceCaptureReportsRunning)),
            ("aLateStartFailureEndsTheSession", isolated(testALateStartFailureEndsTheSession)),
            ("aStartReportArrivingAfterTheSessionEndedIsIgnored", isolated(testAStartReportArrivingAfterTheSessionEndedIsIgnored)),
            ("oneRecoveryAtATime", isolated(testOneRecoveryAtATime)),
            ("aRecoveryReportAfterAnInterruptionIsIgnored", isolated(testARecoveryReportAfterAnInterruptionIsIgnored)),
            ("aLateReconfigurationFailureEndsTheSession", isolated(testALateReconfigurationFailureEndsTheSession)),
            ("controlAnswersOnceTheBackgroundStartReports", isolated(testControlAnswersOnceTheBackgroundStartReports)),
            ("controlPressAnswersForItsOwnBackgroundStart", isolated(testControlPressAnswersForItsOwnBackgroundStart)),
            ("aChoiceMadeWhileStartingAppliesOnceActive", isolated(testAChoiceMadeWhileStartingAppliesOnceActive)),
            ("starvedEngineIsRestartedThenGivenUp", isolated(testStarvedEngineIsRestartedThenGivenUp)),
            ("stalledRecordingFails", isolated(testStalledRecordingFails)),
            ("conversionFailureFailsRecording", isolated(testConversionFailureFailsRecording)),
            ("elapsedTimeCapsRecording", isolated(testElapsedTimeCapsRecording)),
            ("prewarmedLaunchDoesNotReject", isolated(testPrewarmedLaunchDoesNotReject)),
            ("urlHintWaitsForForeground", isolated(testURLHintWaitsForForeground)),
            ("staleIntentAtForegroundArrivalIsNotAdmitted", isolated(testStaleIntentAtForegroundArrivalIsNotAdmitted)),
            ("missingModelFailsAtAdmission", isolated(testMissingModelFailsAtAdmission)),
            ("statusCadence", isolated(testStatusCadence)),
            ("slowTickJitterDoesNotStretchHeartbeat", isolated(testSlowTickJitterDoesNotStretchHeartbeat)),
            ("fastToSlowActivityHoldTransitionDoesNotStretchHeartbeat",
             isolated(testFastToSlowActivityHoldTransitionDoesNotStretchHeartbeat)),
            ("presenceReadGatedToBackgroundAtOneHz", isolated(testPresenceReadGatedToBackgroundAtOneHz)),
            ("heartbeatPurgesExpiredResults", isolated(testHeartbeatPurgesExpiredResults)),
            ("multipleResultsPurgeAtTheirOwnTTLAfterSessionEnds", isolated(testMultipleResultsPurgeAtTheirOwnTTLAfterSessionEnds)),
            ("keptDictationAndResultExpiryKeepSlowTickUntilCleaned", isolated(testKeptDictationAndResultExpiryKeepSlowTickUntilCleaned)),
            ("memoryWarningReleasesOnlyWhenIdle", isolated(testMemoryWarningReleasesOnlyWhenIdle)),
            ("memoryWarningDuringPreparationIsRemembered", isolated(testMemoryWarningDuringPreparationIsRemembered)),
            ("memoryWarningPendingReleaseKeepsSlowTick", isolated(testMemoryWarningPendingReleaseKeepsSlowTick)),
            ("admissionPreparesAReleasedModel", isolated(testAdmissionPreparesAReleasedModel)),
            ("backingOffModelFailsAdmissionAtOnce", isolated(testBackingOffModelFailsAdmissionAtOnce)),
            ("endedRequestsReleaseTheirSamples", isolated(testEndedRequestsReleaseTheirSamples)),
            ("unusableSyntheticInputFailsClosed", isolated(testUnusableSyntheticInputFailsClosed)),
            ("inAppStopAndCancel", isolated(testInAppStopAndCancel)),
            ("finishWaitsForTheTail", isolated(testFinishWaitsForTheTail)),
            ("tailTimeoutTranscribesWhatArrived", isolated(testTailTimeoutTranscribesWhatArrived)),
            ("cancelDuringTheTailDiscardsTheRecording", isolated(testCancelDuringTheTailDiscardsTheRecording)),
            ("sessionEndDuringTheTailTranscribes", isolated(testSessionEndDuringTheTailTranscribes)),
            ("mediaServicesResetEndsTheSession", isolated(testMediaServicesResetEndsTheSession)),
            ("microphoneChoiceAppliesInTheForegroundOnly", isolated(testMicrophoneChoiceAppliesInTheForegroundOnly)),
            ("staleConversionFailureAfterReconfigurationIsIgnored", isolated(testStaleConversionFailureAfterReconfigurationIsIgnored)),
            ("backgroundChoiceIsDeferredOnTheRoutePath", isolated(testBackgroundChoiceIsDeferredOnTheRoutePath)),
            ("unresolvedMicrophoneChoiceKeepsDictating", isolated(testUnresolvedMicrophoneChoiceKeepsDictating)),
            ("recordingStreamsWhileRecorded", isolated(testRecordingStreamsWhileRecorded)),
            ("staleRequestNeverFeedsANewerStream", isolated(testStaleRequestNeverFeedsANewerStream)),
            ("cancelLockAndExpiryCancelTheStream", isolated(testCancelLockAndExpiryCancelTheStream)),
            ("controlStartsInTheBackground", isolated(testControlStartsInTheBackground)),
            ("controlInTheForegroundStartsAsTheUser", isolated(testControlInTheForegroundStartsAsTheUser)),
            ("controlWaitsForTheForegroundForPermission", isolated(testControlWaitsForTheForegroundForPermission)),
            ("controlForegroundStartIsForgotten", isolated(testControlForegroundStartIsForgotten)),
            ("controlNeverStartsWhileLocked", isolated(testControlNeverStartsWhileLocked)),
            ("controlBackgroundStartFailureWaitsForTheForeground",
             isolated(testControlBackgroundStartFailureWaitsForTheForeground)),
            ("controlWithoutItsActivityEnds", isolated(testControlWithoutItsActivityEnds)),
        ]
    }

    private static func isolated(_ body: @escaping @MainActor () -> Void) -> () -> Void {
        { MainActor.assumeIsolated { body() } }
    }

    private static let R = Fixture.requestID
    private static let S = Fixture.otherRequestID
    private static let R2 = UUID(uuidString: "00000000-0000-4000-8000-000000000003")!
    /// Just past the capture grace, so accumulated floating-point clock steps never land a hair short.
    private static let grace = HostSessionPolicy.captureStallGrace + 0.001

    // MARK: Scenarios

    @MainActor
    private static func testLaunchRecoversInterruptedRequestAndPurges() {
        let h = CoreHarness(launch: false)
        defer { h.cleanup() }
        var previous = Fixture.status(dictation: Fixture.dictation(.recording, hostRunID: Fixture.otherHostRunID))
        previous.hostRunID = Fixture.otherHostRunID
        try! h.store.writeStatus(previous)
        try! h.store.writeResult(Fixture.result(S, hostRunID: Fixture.otherHostRunID))
        h.writeIntent(.record, R)   // still fresh: the bounce relaunched the app
        h.core.launch()
        let interrupted = h.published.first?.dictation
        TestSupport.expectEqual(interrupted?.phase, .failed)
        TestSupport.expectEqual(interrupted?.error, .interrupted)
        TestSupport.expectEqual(interrupted?.requestID, R)
        TestSupport.expectEqual(h.status?.hostRunID, Fixture.hostRunID)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.store.resultRequestIDs(), [])
        TestSupport.expectEqual(h.capture.startCount, 0)
        TestSupport.expect(h.core.knownRequestIDs.contains(R), "recovered request unknown")
        for trigger in [ReconcileTrigger.activation, .urlOpen, .poll] { h.core.reconcile(trigger) }
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.dictation?.error, .interrupted)
    }

    @MainActor
    private static func testForegroundRecordStartsSessionAndRecords() {
        let h = CoreHarness()
        defer { h.cleanup() }
        TestSupport.expectEqual(h.status?.session, .inactive)
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.transcriber.prepareCount, 1)
        TestSupport.expectEqual(h.status?.dictation?.phase, .starting)
        TestSupport.expectEqual(h.status?.sessionExpiresAt, nil)
        TestSupport.expect(h.status?.sessionID != nil, "active session has no ID")
        h.deliver(loud: true)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .recording }, "first buffer ignored")
        TestSupport.expectEqual(h.status?.dictation?.phase, .recording)
        TestSupport.expectEqual(h.status?.dictation?.startedAt, Fixture.now)
        TestSupport.expect((h.status?.level ?? 0) > 0, "no level while recording")
        TestSupport.expect(h.status?.captureReady == true, "fresh capture not ready")
        // Re-evaluating the same intent changes nothing.
        h.core.reconcile(.poll)
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.core.current?.phase, .recording)
    }

    @MainActor
    private static func testPracticeEndsAfterFailedRetry() {
        let h = CoreHarness()
        defer { h.cleanup() }
        let trial = OnboardingTrial(focusedAt: Fixture.now - 1)
        h.record(R)
        h.core.userCancelDictation()
        h.transcriber.modelState = .unavailable
        h.writeIntent(.record, S)
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.core.current?.phase, .failed)
        var requests: Set<UUID> = [R]
        if let current = h.core.current, trial.includes(current, bounceShown: false) {
            requests.insert(current.requestID)
        }
        h.core.endPractice(requests: requests)
        TestSupport.expectEqual(h.core.session, .inactive)
    }

    @MainActor
    private static func testPracticeEndsOnlyItsOwnSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.core.endPractice(requests: [S])
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        h.core.userCancelDictation()
        h.record(S)
        h.core.endPractice(requests: [R])
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        h.core.endPractice(requests: [R, S])
        TestSupport.expectEqual(h.core.current?.phase, .cancelled)
        TestSupport.expectEqual(h.core.session, .inactive)
        h.core.userStartSession()
        h.core.endPractice(requests: [R, S])
        TestSupport.expectEqual(h.core.session, .active)
        let later = UUID()
        h.record(later)
        h.core.endPractice(requests: [later])
        TestSupport.expectEqual(h.core.current?.phase, .cancelled)
        TestSupport.expectEqual(h.core.session, .active)
    }

    @MainActor
    private static func testFinishWritesResultBeforeCompleted() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.onPublish = { status in
            if status.dictation?.phase == .completed {
                TestSupport.expect(h.store.readResult(requestID: status.dictation!.requestID).value != nil,
                                   "completed was published before its result")
            }
        }
        h.record(R)
        h.clock.now += 3
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        TestSupport.expectEqual(h.status?.dictation?.phase, .transcribing)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "transcription not started")
        TestSupport.expectEqual(h.transcriber.received.first, 1_600)
        TestSupport.expectEqual(h.background.begun, 1)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
        h.clock.now += 1
        h.transcriber.complete(.success("synthetic words"))
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }, "not completed")
        let result = h.store.readResult(requestID: R).value
        TestSupport.expectEqual(result?.text, "<synthetic words>")
        TestSupport.expectEqual(result?.pressEnter, true)
        TestSupport.expectEqual(result?.hostRunID, Fixture.hostRunID)
        TestSupport.expectEqual(result?.createdAt, h.clock.now)
        TestSupport.expectEqual(h.status?.dictation?.phase, .completed)
        TestSupport.expectEqual(h.background.ended, 1)
        // Idle expiry restarts from the completion.
        TestSupport.expectEqual(h.status?.sessionExpiresAt, h.clock.now + 300)
        h.core.reconcile(.poll)
        TestSupport.expectEqual(h.core.current?.phase, .completed)

        // The settings are read when formatting.
        h.settings.pressEnterEnabled = false
        h.writeIntent(.record, S)
        h.core.reconcile(.intentSignal)
        h.deliver()
        _ = TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .recording }
        h.writeIntent(.finish, S)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        _ = TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }
        h.transcriber.complete(.success("more"))
        _ = TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }
        TestSupport.expectEqual(h.store.readResult(requestID: S).value?.pressEnter, false)
    }

    @MainActor
    private static func testBackgroundRecordWithoutSessionIsRejected() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.writeIntent(.record, R)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.status?.dictation?.requestID, R)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .sessionInactive)
        // Once rejected, bringing the app forward does not resurrect it.
        h.clock.isForeground = true
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.capture.startCount, 0)
        TestSupport.expectEqual(h.core.session, .inactive)
    }

    @MainActor
    private static func testRejectionDuringDictationIsOnlyRemembered() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.writeIntent(.finish, S)   // a stale writer names a request this host never saw
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.status?.dictation?.requestID, R)
        TestSupport.expectEqual(h.status?.dictation?.phase, .recording)
        TestSupport.expect(h.core.knownRequestIDs.contains(S), "rejected request not remembered")
    }

    @MainActor
    private static func testNewerRecordSupersedesTranscription() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.honorsCancellation = false   // a runtime that finishes anyway: the fence must drop it
        h.record(R)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        _ = TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }
        h.writeIntent(.record, S)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.status?.dictation?.requestID, S)
        TestSupport.expectEqual(h.status?.dictation?.phase, .starting)
        TestSupport.expectEqual(h.background.ended, 1)
        // R's transcription finishes anyway; its outcome is discarded.
        h.transcriber.complete(.success("late words"))
        _ = TestSupport.waitUntil(timeout: 0.2) { false }
        TestSupport.expectEqual(h.store.readResult(requestID: R), .absent)
        TestSupport.expectEqual(h.core.current?.requestID, S)
        TestSupport.expectEqual(h.core.current?.phase, .starting)
        TestSupport.expectEqual(h.background.ended, 1)
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    @MainActor
    private static func testStaleFirstBufferIsIgnored() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        let first = h.buffer.generation
        h.writeIntent(.record, S)
        h.core.reconcile(.intentSignal)
        h.core.captureDelivered(.started(generation: first))
        _ = TestSupport.waitUntil(timeout: 0.2) { false }
        TestSupport.expectEqual(h.core.current?.requestID, S)
        TestSupport.expectEqual(h.core.current?.phase, .starting)
        h.deliver()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .recording }, "current buffer ignored")
    }

    @MainActor
    private static func testCancelAndEarlyFinish() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.writeIntent(.cancel, R)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expectEqual(h.status?.dictation?.error, nil)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expect(h.status?.sessionExpiresAt != nil, "idle expiry did not restart")

        h.writeIntent(.record, S)
        h.core.reconcile(.intentSignal)
        h.writeIntent(.finish, S)   // before any audio arrived
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .notRecording)
        TestSupport.expectEqual(h.transcriber.pendingCount, 0)
    }

    @MainActor
    private static func testStartupTimeout() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        h.clock.now += DictationProtocol.startupTimeout
        h.core.tick()
        TestSupport.expectEqual(h.core.current?.phase, .starting)
        h.clock.now += 0.1
        h.core.tick()
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .startupTimeout)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
    }

    @MainActor
    private static func testDismissedKeyboardCancelsInBackground() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.core.tick()
        h.clock.isForeground = false   // the user swiped back
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now + 1))
        h.clock.now += 15
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        h.clock.now += 1.2
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expectEqual(h.status?.dictation?.error, .keyboardDismissed)
        TestSupport.expectEqual(h.core.session, .active)
    }

    @MainActor
    private static func testMaxDurationAutoFinishes() {
        let h = CoreHarness(maxDuration: 0.2)
        defer { h.cleanup() }
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        h.deliver(count: 4_000)   // more than the cap in the first buffer
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .transcribing }, "not auto-finished")
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "not transcribing")
        TestSupport.expectEqual(h.transcriber.received.first, 3_200)
    }

    @MainActor
    private static func testIdleExpiryCountsOnlyWhileIdle() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.userStartSession()
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.status?.sessionExpiresAt, Fixture.now + 300)
        h.clock.now += 200
        h.keepCaptureFresh()
        h.core.tick()
        TestSupport.expectEqual(h.core.session, .active)

        // A long dictation in progress never expires the session.
        h.record(R)
        h.clock.now += 250
        h.keepCaptureFresh()
        h.core.tick()
        TestSupport.expectEqual(h.core.session, .active)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        _ = TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }
        h.clock.now += 400
        h.keepCaptureFresh()
        h.core.tick()
        TestSupport.expectEqual(h.core.session, .active)
        h.transcriber.complete(.success("words"))
        _ = TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }
        let idleSince = h.clock.now
        TestSupport.expectEqual(h.core.sessionExpiresAt, idleSince + 300)

        h.settings.sessionMinutes = 15   // takes effect at once
        TestSupport.expectEqual(h.core.sessionExpiresAt, idleSince + 900)
        h.settings.sessionMinutes = 5
        h.clock.now = idleSince + 300
        h.keepCaptureFresh()
        h.core.tick()
        TestSupport.expectEqual(h.core.session, .active)
        h.clock.now += 0.1
        h.core.tick()
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, nil)
        TestSupport.expectEqual(h.capture.isRunning, false)
        TestSupport.expectEqual(h.store.readResult(requestID: R), .absent)   // expired meanwhile, purged at session end
    }

    @MainActor
    private static func testDeviceLockCancelsEverything() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.honorsCancellation = false   // a runtime that finishes anyway: the fence must drop it
        h.record(R)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        _ = TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }
        h.core.deviceWillLock()
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expectEqual(h.status?.dictation?.error, .deviceLocked)
        // The session outlives the lock; only idle expiry, a call or End session ends it.
        TestSupport.expectEqual(h.status?.session, .active)
        TestSupport.expectEqual(h.status?.error, nil)
        TestSupport.expectEqual(h.capture.isRunning, true)
        TestSupport.expectEqual(h.background.ended, 1)
        h.transcriber.complete(.success("late words"))
        _ = TestSupport.waitUntil(timeout: 0.2) { false }
        TestSupport.expectEqual(h.store.readResult(requestID: R), .absent)
        TestSupport.expectEqual(h.core.current?.phase, .cancelled)

        // After the unlock, a recording in the same session is cancelled the same way.
        h.core.deviceDidUnlock()
        h.record(S)
        h.core.deviceWillLock()
        TestSupport.expectEqual(h.status?.dictation?.error, .deviceLocked)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
    }

    @MainActor
    private static func testBackgroundTimeExpiry() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.honorsCancellation = false   // a runtime that finishes anyway: the fence must drop it
        h.record(R)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        _ = TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }
        h.background.expire(0)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .backgroundTimeExpired)
        TestSupport.expectEqual(h.background.ended, 1)
        h.transcriber.complete(.success("late words"))
        _ = TestSupport.waitUntil(timeout: 0.2) { false }
        TestSupport.expectEqual(h.store.readResult(requestID: R), .absent)
        TestSupport.expectEqual(h.background.ended, 1)
    }

    @MainActor
    private static func testTranscriptionFailureIsReported() {
        let h = CoreHarness()
        defer { h.cleanup() }
        for (request, failure) in [(R, TranscriptionFailure.modelFailed), (S, .transcriptionFailed)] {
            h.record(request)
            h.writeIntent(.finish, request)
            h.core.reconcile(.intentSignal)
            h.completeTail()
            _ = TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }
            h.transcriber.complete(.failure(failure))
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .failed }, "failure not reported")
            TestSupport.expectEqual(h.status?.dictation?.error, failure.errorCode)
            TestSupport.expectEqual(h.store.readResult(requestID: request), .absent)
        }
        TestSupport.expectEqual(h.background.ended, 2)
    }

    @MainActor
    private static func testPermissionPrompt() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.permission = .undetermined
        h.writeIntent(.record, R)
        h.core.reconcile(.urlOpen)
        TestSupport.expectEqual(h.status?.session, .starting)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.capture.hasPendingRequest }, "no prompt")
        h.capture.answer(false)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.session == .inactive }, "denial ignored")
        TestSupport.expectEqual(h.status?.error, .microphonePermissionDenied)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .microphonePermissionDenied)
        TestSupport.expectEqual(h.capture.startCount, 0)

        h.capture.permission = .undetermined
        h.core.userStartSession()
        _ = TestSupport.waitUntil(timeout: 2) { h.capture.hasPendingRequest }
        h.capture.answer(true)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.session == .active }, "grant ignored")
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.status?.error, nil)

        // A session ended while the prompt is up ignores the late answer.
        h.core.userEndSession()
        h.capture.permission = .undetermined
        h.core.userStartSession()
        _ = TestSupport.waitUntil(timeout: 2) { h.capture.hasPendingRequest }
        h.core.userEndSession()
        h.capture.answer(true)
        _ = TestSupport.waitUntil(timeout: 0.2) { false }
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.capture.startCount, 1)

        h.capture.permission = .denied
        h.core.userStartSession()
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .microphonePermissionDenied)
    }

    @MainActor
    private static func testAudioStartFailure() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.failStart = true
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
    }

    @MainActor
    private static func testInterruptionEndsSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.core.captureInterrupted()
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .interrupted)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .interrupted)
        TestSupport.expectEqual(h.capture.isRunning, false)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
        // A new session clears the session-level error.
        h.core.userStartSession()
        TestSupport.expectEqual(h.status?.error, nil)

        // A call stops the engine just before its notification arrives: still reported as interrupted.
        h.record(S)
        h.capture.isRunning = false
        h.core.tick()
        h.clock.now += 0.2
        h.core.tick()
        h.core.captureInterrupted()
        TestSupport.expectEqual(h.status?.error, .interrupted)
        TestSupport.expectEqual(h.status?.dictation?.error, .interrupted)
        TestSupport.expectEqual(h.capture.startCount, 2)
    }

    @MainActor
    private static func testPrewarmedLaunchDoesNotReject() {
        let h = CoreHarness(launch: false)
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.writeIntent(.record, R)
        h.core.launch()
        h.core.reconcile(.intentSignal)
        h.core.tick()
        TestSupport.expectEqual(h.status?.dictation, nil)
        h.clock.isForeground = true
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.status?.dictation?.phase, .starting)
        TestSupport.expectEqual(h.core.session, .active)
    }

    @MainActor
    private static func testMissingModelFailsAtAdmission() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.modelState = .unavailable
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .modelUnavailable)
        TestSupport.expectEqual(h.status?.model, .unavailable)
        TestSupport.expectEqual(h.capture.startCount, 0)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
    }

    @MainActor
    private static func testStatusCadence() {
        let h = CoreHarness()
        defer { h.cleanup() }
        let levelReader = h.store.makeLevelReader()
        h.core.userStartSession()
        func publishes(over seconds: Double) -> Int {
            let before = h.published.count
            for _ in 0..<Int(seconds * 10) {
                h.clock.now += 0.1
                h.keepCaptureFresh()
                h.core.tick()
            }
            return h.published.count - before
        }
        let idle = publishes(over: 3)
        TestSupport.expect(idle >= 3 && idle <= 4, "idle heartbeat \(idle) in 3 s")
        h.record(R)
        // Recording keeps `status.json` at the 1 Hz heartbeat cadence while updating the `mmap` level slot at 10 Hz.
        let beforeSeq = levelReader.read(expectedHostRunID: Fixture.hostRunID)?.sequence ?? 0
        var seenSequences = Set<UInt64>()
        let beforePublishes = h.published.count
        for _ in 0..<10 {
            h.clock.now += 0.1
            h.deliver(loud: true)
            h.core.tick()
            if let sample = levelReader.read(expectedHostRunID: Fixture.hostRunID) {
                seenSequences.insert(sample.sequence)
                TestSupport.expectEqual(sample.requestID, R)
                TestSupport.expect(sample.level > 0, "expected non-zero level in mmap slot")
            }
        }
        let recordingPublishes = h.published.count - beforePublishes
        TestSupport.expect(recordingPublishes >= 1 && recordingPublishes <= 2,
                           "recording status.json writes \(recordingPublishes) in 1 s (expected 1 Hz)")
        TestSupport.expect(seenSequences.count >= 9, "mmap level slot updates \(seenSequences.count) in 1 s")
        TestSupport.expect((seenSequences.max() ?? 0) > beforeSeq, "mmap sequence did not advance")
        TestSupport.expect(h.status.map { $0.heartbeatAt == h.clock.now } == true, "heartbeat stale")
        // Ending the session clears the level slot, and inactive foreground/background ticks publish nothing.
        h.core.userEndSession()
        TestSupport.expectEqual(levelReader.read(expectedHostRunID: Fixture.hostRunID), nil)
        TestSupport.expectEqual(publishes(over: 2), 0)   // inactive in foreground: no 1 Hz churn
        h.clock.isForeground = false
        TestSupport.expectEqual(publishes(over: 2), 0)   // inactive in background: no churn
    }

    @MainActor
    private static func testPresenceReadGatedToBackgroundAtOneHz() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        // Foreground recording never needs presence.json.
        for _ in 0..<20 {
            h.clock.now += 0.1
            h.feed()
            h.core.tick()
        }
        TestSupport.expectEqual(h.core.current?.phase, .recording)

        // In the background, presence.json is cached for up to `keyboardPresenceInterval` (1 s).
        h.clock.isForeground = false
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.clock.now += DictationProtocol.keyboardPresenceTimeout - 2
        h.feed()
        h.core.tick()   // reads fresh presence (fresh for 2 more seconds)
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        // Remove presence.json: within the 1 s cache window, cached fresh presence keeps recording alive.
        try! FileManager.default.removeItem(at: h.store.presenceURL)
        h.clock.now += 0.5
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        // Once past the presence timeout (even if still inside cache or past 1 s), fresh re-read confirms dismissal.
        h.clock.now += 2.0
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expectEqual(h.status?.dictation?.error, .keyboardDismissed)
    }

    @MainActor
    private static func testHeartbeatPurgesExpiredResults() {
        let h = CoreHarness()
        defer { h.cleanup() }
        try! h.store.writeResult(Fixture.result(R, createdAt: Fixture.now - DictationProtocol.resultTTL + 0.5))
        try! h.store.writeResult(Fixture.result(S, createdAt: Fixture.now))
        // While inactive in foreground, ticks do not churn disk with periodic purges.
        h.clock.now += 1
        h.core.tick()
        TestSupport.expectEqual(Set(h.store.resultRequestIDs()), [R, S])
        // During a live session, the 1 Hz heartbeat purges expired results.
        h.core.userStartSession()
        h.clock.now += 1
        h.keepCaptureFresh()
        h.core.tick()
        TestSupport.expectEqual(h.store.resultRequestIDs(), [S])
    }

    @MainActor
    private static func testInAppStopAndCancel() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.honorsCancellation = false   // a runtime that finishes anyway: the fence must drop it
        h.record(R)
        h.core.userStopDictation()
        h.completeTail()
        TestSupport.expectEqual(h.status?.dictation?.phase, .transcribing)
        _ = TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }
        h.core.userCancelDictation()
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        // The keyboard's record intent for R still stands; it is not restarted.
        h.core.reconcile(.poll)
        TestSupport.expectEqual(h.core.current?.phase, .cancelled)
        h.transcriber.complete(.success("late"))
        _ = TestSupport.waitUntil(timeout: 0.2) { false }
        TestSupport.expectEqual(h.store.readResult(requestID: R), .absent)
    }

    // MARK: Capture supervision

    @MainActor
    private static func testEngineFailureWaitsForGraceAndRestartsInBackground() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        // A configuration change waits out the same grace as a stopped engine.
        h.core.captureFailed(generation: h.capture.engineGeneration)
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 1)
        h.clock.now += HostSessionPolicy.captureStallGrace - 0.1
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 1)
        h.clock.now += 0.101
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 2)   // foreground: a full start
        TestSupport.expectEqual(h.core.current?.phase, .recording)

        // In the background the engine is rebuilt inside the active audio session, never started anew.
        h.clock.isForeground = false
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.feed()
        h.core.captureFailed(generation: h.capture.engineGeneration)
        h.clock.now += grace
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.capture.restartCount, 1)
        TestSupport.expectEqual(h.capture.startCount, 2)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.core.current?.phase, .recording)

        // A restart that fails ends the session.
        h.capture.failRestart = true
        h.core.captureFailed(generation: h.capture.engineGeneration)
        h.clock.now += grace
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.capture.startCount, 2)
    }

    @MainActor
    private static func testStaleEngineFailureIsIgnored() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.userStartSession()
        let first = h.capture.engineGeneration
        h.core.captureFailed(generation: first)
        h.clock.now += grace
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 2)
        // A notification queued for the replaced engine arrives afterwards.
        h.core.captureFailed(generation: first)
        h.clock.now += grace + 0.1
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 2)
        TestSupport.expectEqual(h.core.session, .active)
    }

    // MARK: Capture requests (asynchronous, as the microphone's audio queue reports them)

    /// The audio session is configured off the main thread: the session stays `starting`, with a request admitted
    /// meanwhile waiting in it, until capture reports that it runs, and that report is published at once.
    @MainActor
    private static func testSessionIsActiveOnlyOnceCaptureReportsRunning() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.defersCompletions = true
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.status?.session, .starting)
        TestSupport.expectEqual(h.core.current?.phase, .starting)
        TestSupport.expectEqual(h.capture.pendingRequests, 1)
        h.clock.now += 0.3
        h.core.tick()   // nothing to supervise yet
        TestSupport.expectEqual(h.capture.startCount, 1)
        h.capture.finishRequests()
        TestSupport.expectEqual(h.status?.session, .active)
        h.deliver()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .recording }, "never recorded")
    }

    @MainActor
    private static func testALateStartFailureEndsTheSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.defersCompletions = true
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        h.capture.finishRequests(running: false)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
    }

    /// The user ends a session whose audio session is still being configured: the start's report, success or not,
    /// changes nothing afterwards, and the next session starts on its own.
    @MainActor
    private static func testAStartReportArrivingAfterTheSessionEndedIsIgnored() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.defersCompletions = true
        h.core.userStartSession()
        h.core.userEndSession()
        TestSupport.expectEqual(h.status?.session, .inactive)
        h.capture.finishRequests()
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, nil)
        TestSupport.expectEqual(h.capture.isRunning, false)
        h.core.userStartSession()
        h.capture.finishRequests()
        TestSupport.expectEqual(h.status?.session, .active)
        TestSupport.expectEqual(h.capture.startCount, 2)
    }

    /// While a recovery is being carried out, the stopped engine waits for its report instead of starting another.
    @MainActor
    private static func testOneRecoveryAtATime() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.capture.defersCompletions = true
        h.core.captureFailed(generation: h.capture.engineGeneration)
        h.clock.now += grace
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 2)
        TestSupport.expectEqual(h.capture.pendingRequests, 1)
        TestSupport.expectEqual(h.capture.isRunning, false)   // stopped for the full start, and not yet started
        for _ in 0..<10 {   // twice the grace; short of failing the recording for want of samples
            h.clock.now += 0.1
            h.core.tick()
        }
        TestSupport.expectEqual(h.capture.startCount, 2)
        TestSupport.expectEqual(h.core.session, .active)
        h.capture.finishRequests()
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        TestSupport.expectEqual(h.capture.startCount, 2)
    }

    @MainActor
    private static func testARecoveryReportAfterAnInterruptionIsIgnored() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.clock.isForeground = false
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.capture.defersCompletions = true
        h.core.captureFailed(generation: h.capture.engineGeneration)
        h.clock.now += grace
        h.core.tick()
        TestSupport.expectEqual(h.capture.restartCount, 1)
        h.core.captureInterrupted()
        h.capture.finishRequests()
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .interrupted)
        TestSupport.expectEqual(h.status?.dictation?.error, .interrupted)
    }

    @MainActor
    private static func testALateReconfigurationFailureEndsTheSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.capture.defersCompletions = true
        h.core.captureSettingsChanged()
        TestSupport.expectEqual(h.core.session, .active)
        h.capture.finishRequests(running: false)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
    }

    /// The session control's intent must leave a running session (or none) behind when it returns: it waits for the
    /// capture start, then reports a background start, or a refused one as needing the app.
    @MainActor
    private static func testControlAnswersOnceTheBackgroundStartReports() {
        let h = CoreHarness(launch: false)
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.core.launch()
        h.capture.defersCompletions = true
        h.clock.controlRunning = true
        var outcome: SessionControlOutcome?
        Task { @MainActor in outcome = await h.core.controlToggleSession() }
        _ = TestSupport.waitUntil(timeout: 0.2) { outcome != nil }
        TestSupport.expectEqual(outcome, nil)
        TestSupport.expectEqual(h.core.session, .starting)
        h.capture.finishRequests()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { outcome != nil }, "the control never returned")
        TestSupport.expectEqual(outcome, .startedInBackground)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.control(), .ended)

        // iOS refuses the start: the session ends and the press asks for the app.
        h.clock.controlRunning = true   // `control()` cleared it
        outcome = nil
        Task { @MainActor in outcome = await h.core.controlToggleSession() }
        _ = TestSupport.waitUntil(timeout: 0.2) { outcome != nil }
        TestSupport.expectEqual(outcome, nil)
        h.capture.finishRequests(running: false)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { outcome != nil }, "the control never returned")
        TestSupport.expectEqual(outcome, .needsForeground)
        TestSupport.expectEqual(h.core.session, .inactive)
        h.clock.controlRunning = false
    }

    /// A press answers for its own background start only. A second press, or the user's End, that ends the session
    /// before its capture reports leaves the first press done: nothing waits for the app's arrival. A start that ended
    /// for any other reason meanwhile failed, and needs the foreground.
    @MainActor
    private static func testControlPressAnswersForItsOwnBackgroundStart() {
        let h = CoreHarness(launch: false)
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.core.launch()
        h.capture.defersCompletions = true
        var first: SessionControlOutcome?

        /// Presses the control and leaves the press waiting for its capture start.
        func pressAndWait() {
            first = nil
            h.clock.controlRunning = true
            Task { @MainActor in first = await h.core.controlToggleSession() }
            _ = TestSupport.waitUntil(timeout: 2) { h.capture.pendingRequests > 0 }
            h.clock.controlRunning = false
            TestSupport.expectEqual(h.core.session, .starting)
            TestSupport.expectEqual(first, nil)
        }

        func expectFirstPress(_ expected: SessionControlOutcome) {
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { first != nil }, "the first press never returned")
            TestSupport.expectEqual(first, expected)
        }

        /// The app's arrival in front within the window starts nothing, then it goes back to the background.
        func expectNothingRemembered() {
            let starts = h.capture.startCount
            h.clock.now += 1
            h.clock.isForeground = true
            h.core.appDidBecomeActive()
            TestSupport.expectEqual(h.core.session, .inactive)
            TestSupport.expectEqual(h.capture.startCount, starts)
            h.clock.isForeground = false
            h.core.foregroundChanged()
        }

        // A second press ends the session while the first waits.
        pressAndWait()
        TestSupport.expectEqual(h.control(), .ended)
        expectFirstPress(.ended)
        h.capture.finishRequests()
        TestSupport.expectEqual(h.core.session, .inactive)
        expectNothingRemembered()

        // The user's End does too.
        pressAndWait()
        h.core.userEndSession()
        expectFirstPress(.ended)
        h.capture.finishRequests()
        expectNothingRemembered()

        // A start that ended for another reason, then was replaced by a newer session before the press saw it: the
        // newer session is not the press's to answer for.
        pressAndWait()
        h.core.captureInterrupted()
        h.clock.now += 1
        h.clock.isForeground = true
        h.core.userStartSession()
        expectFirstPress(.ended)
        TestSupport.expectEqual(h.core.session, .starting)
        h.capture.finishRequests()
        TestSupport.expectEqual(h.core.session, .active)
        h.core.userEndSession()
        h.clock.isForeground = false
        h.core.foregroundChanged()
        expectNothingRemembered()

        // An interruption is not the user's: the start failed, and the app's arrival starts the session.
        pressAndWait()
        h.core.captureInterrupted()
        expectFirstPress(.needsForeground)
        h.capture.finishRequests()
        h.clock.now += 1
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expectEqual(h.core.session, .starting)
        h.capture.finishRequests()
        TestSupport.expectEqual(h.core.session, .active)
    }

    /// The microphone choice changes in front while the session starts: it applies as soon as the session is active.
    @MainActor
    private static func testAChoiceMadeWhileStartingAppliesOnceActive() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.defersCompletions = true
        h.core.userStartSession()
        h.capture.router.setDesired(false)
        h.core.captureSettingsChanged()   // not yet active: nothing to reconfigure
        TestSupport.expectEqual(h.capture.reconfigureCount, 0)
        h.capture.finishRequests()
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.capture.reconfigureCount, 1)
        h.capture.finishRequests()
        TestSupport.expectEqual(h.capture.needsReconfiguration, false)
        TestSupport.expectEqual(h.core.session, .active)
    }

    @MainActor
    private static func testStarvedEngineIsRestartedThenGivenUp() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.userStartSession()
        h.capture.stall()   // running, but no buffers arrive
        func advance(_ seconds: Double) {
            for _ in 0..<Int((seconds * 10).rounded()) {
                h.clock.now += 0.1
                h.core.tick()
            }
        }
        let cycle = HostSessionPolicy.captureStarvationTimeout + HostSessionPolicy.captureStallGrace
        advance(HostSessionPolicy.captureStarvationTimeout - 0.3)
        TestSupport.expectEqual(h.capture.startCount, 1)
        advance(0.3 + HostSessionPolicy.captureStallGrace + 0.2)
        TestSupport.expectEqual(h.capture.startCount, 2)
        // Input after a recovery resets the budget.
        h.capture.resumeDelivery()
        advance(1)
        h.capture.stall()
        advance(cycle + 0.2)
        TestSupport.expectEqual(h.capture.startCount, 3)
        TestSupport.expectEqual(h.core.session, .active)
        // Recoveries that keep producing no input end the session.
        advance(2 * cycle + 0.2)
        TestSupport.expectEqual(h.capture.startCount, 2 + HostSessionPolicy.maxRecoveriesWithoutInput)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .audioSessionFailed)
    }

    @MainActor
    private static func testStalledRecordingFails() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.core.tick()   // the growth baseline
        // Buffers keep arriving (the engine runs), but no samples reach the recording.
        h.clock.now += HostSessionPolicy.captureStarvationTimeout - 0.1
        h.core.tick()
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        h.clock.now += 0.101
        h.core.tick()
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
        // The capture is rebuilt after the grace, and the session goes on.
        h.clock.now += grace
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 2)
        TestSupport.expectEqual(h.core.session, .active)
    }

    @MainActor
    private static func testConversionFailureFailsRecording() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        let generation = h.buffer.generation
        let engine = h.capture.engineGeneration
        h.core.captureDelivered(.conversionFailed(generation: generation &- 1, engine: engine))   // an older recording's
        _ = TestSupport.waitUntil(timeout: 0.1) { false }
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        h.core.captureDelivered(.conversionFailed(generation: generation, engine: engine))
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .failed }, "conversion failure ignored")
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
        h.clock.now += grace
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 2)
    }

    @MainActor
    private static func testElapsedTimeCapsRecording() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)   // admitted at Fixture.now; a trickle of samples never reaches the sample cap
        while h.clock.now < Fixture.now + DictationProtocol.maxDictationDuration {
            h.clock.now += 1
            h.feed(count: 160)
            h.core.tick()
            TestSupport.expectEqual(h.core.current?.phase, .recording)
        }
        h.clock.now += 0.1
        h.core.tick()
        TestSupport.expectEqual(h.status?.dictation?.phase, .transcribing)
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "not transcribing")
        TestSupport.expect((h.transcriber.received.first ?? 0) < h.buffer.maxSampleCount, "sample cap used instead")
    }

    // MARK: URL hint

    @MainActor
    private static func testURLHintWaitsForForeground() {
        let h = CoreHarness()   // launched in the foreground earlier in this run
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.writeIntent(.record, R)
        h.core.reconcile(.urlOpen)
        h.core.reconcile(.urlOpen)
        // Neither admitted nor rejected, nothing prepared, and the request ID is not consumed.
        TestSupport.expectEqual(h.status?.dictation, nil)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.transcriber.prepareCount, 0)
        TestSupport.expect(!h.core.knownRequestIDs.contains(R), "the hint consumed the request")
        h.core.foregroundChanged()   // still in the background: willEnterForeground
        TestSupport.expectEqual(h.status?.dictation, nil)
        h.clock.now += 3
        h.clock.isForeground = true
        h.core.foregroundChanged()   // arrived
        TestSupport.expectEqual(h.status?.dictation?.requestID, R)
        TestSupport.expectEqual(h.status?.dictation?.phase, .starting)
        TestSupport.expectEqual(h.status?.dictation?.startedAt, h.clock.now)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.transcriber.prepareCount, 1)

        // A prewarmed process ignores the hint too.
        let prewarmed = CoreHarness(launch: false)
        defer { prewarmed.cleanup() }
        prewarmed.clock.isForeground = false
        prewarmed.core.launch()
        prewarmed.writeIntent(.record, S)
        prewarmed.core.reconcile(.urlOpen)
        TestSupport.expectEqual(prewarmed.status?.dictation, nil)
        TestSupport.expectEqual(prewarmed.transcriber.prepareCount, 0)
    }

    @MainActor
    private static func testStaleIntentAtForegroundArrivalIsNotAdmitted() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.writeIntent(.record, R)
        h.core.reconcile(.urlOpen)
        h.clock.now += DictationProtocol.pendingRecordTTL + 0.1
        h.clock.isForeground = true
        h.core.foregroundChanged()
        h.core.tick()
        TestSupport.expectEqual(h.status?.dictation, nil)
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.capture.startCount, 0)
    }

    // MARK: Memory and samples

    @MainActor
    private static func testMemoryWarningReleasesOnlyWhenIdle() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.core.memoryWarning()
        TestSupport.expectEqual(h.transcriber.releaseCount, 0)
        h.writeIntent(.cancel, R)
        h.core.reconcile(.intentSignal)   // the dictation ends: the remembered warning applies now
        TestSupport.expectEqual(h.transcriber.releaseCount, 1)
        TestSupport.expectEqual(h.status?.model, .notPrepared)
        h.core.tick()
        TestSupport.expectEqual(h.transcriber.releaseCount, 1)
    }

    @MainActor
    private static func testMemoryWarningDuringPreparationIsRemembered() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.modelState = .preparing
        h.transcriber.busy = true
        h.core.memoryWarning()
        h.clock.now += 1
        h.core.tick()
        TestSupport.expectEqual(h.transcriber.releaseCount, 0)
        TestSupport.expect(h.transcriber.releaseAttempts >= 2, "the pending release was not retried")
        h.transcriber.busy = false
        h.transcriber.modelState = .ready
        h.core.modelStateChanged()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.releaseCount == 1 }, "warning forgotten")
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.status?.model == .notPrepared }, "release unpublished")
        h.clock.now += 1
        h.core.tick()
        TestSupport.expectEqual(h.transcriber.releaseCount, 1)
    }

    @MainActor
    private static func testMemoryWarningPendingReleaseKeepsSlowTick() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.modelState = .ready
        h.transcriber.busy = true
        var scheduleChanges = 0
        h.core.onScheduleChange = { scheduleChanges += 1 }
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .stopped)
        h.core.memoryWarning()
        TestSupport.expectEqual(h.transcriber.releaseCount, 0)
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .slowDefault)
        TestSupport.expect(scheduleChanges >= 1, "memoryWarning did not signal schedule change")
        // Once the non-session caller finishes using the model, the slow tick releases it and stops the timer.
        h.transcriber.busy = false
        h.clock.now += 1
        h.core.tick()
        TestSupport.expectEqual(h.transcriber.releaseCount, 1)
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .stopped)
    }

    @MainActor
    private static func testSlowTickJitterDoesNotStretchHeartbeat() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.userStartSession()
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .slowDefault)
        let base = h.clock.now
        h.published = []
        // Simulate 1 Hz timer jitter (+0.1 s late, then on time): every tick must still publish a heartbeat.
        let offsets: [TimeInterval] = [1.10, 2.00, 3.00, 4.10, 5.00, 6.00]
        for offset in offsets {
            h.clock.now = base + offset
            h.core.tick()
        }
        TestSupport.expectEqual(h.published.count, offsets.count)
        let times = [base] + h.published.map(\.heartbeatAt)
        for index in 1 ..< times.count {
            let gap = times[index].timeIntervalSince(times[index - 1])
            TestSupport.expect(gap <= 1.15, "heartbeat gap stretched to \(gap) s")
        }
        // A between-ticks status write (0.26 s after a tick) must still publish on the next 1 s tick instead of
        // leaving a 1.74 s gap until the tick after that.
        h.published = []
        h.clock.now = base + 6.26
        h.core.foregroundChanged()
        TestSupport.expectEqual(h.published.count, 1)
        h.clock.now = base + 7.00
        h.core.tick()
        TestSupport.expectEqual(h.published.count, 2)
        h.clock.now = base + 8.00
        h.core.tick()
        TestSupport.expectEqual(h.published.count, 3)
        for index in 1 ..< h.published.count {
            let gap = h.published[index].heartbeatAt.timeIntervalSince(h.published[index - 1].heartbeatAt)
            TestSupport.expect(gap <= 1.05, "between-ticks write stretched heartbeat gap to \(gap) s")
        }
    }

    /// Stepping down from the 10 Hz fast tick to the 1 Hz slow tick after a Live Activity `minimumWaitDisplay` hold
    /// must not stretch the heartbeat gap past 1.15 s (even with 0.1 s slow-timer lateness).
    @MainActor
    private static func testFastToSlowActivityHoldTransitionDoesNotStretchHeartbeat() {
        for (transcriptDelay, slowLateness) in [(0.15, 0.0), (0.30, 0.0), (0.30, 0.10), (0.50, 0.0)] {
            let h = CoreHarness()
            defer { h.cleanup() }
            let backend = FakeActivityBackend()
            let activity = SessionActivityDriver(backend: backend)
            var schedule: HostSessionPolicy.TickSchedule = .stopped
            func updateTimer() {
                let previous = schedule
                let next = h.core.preferredTickSchedule(activityNeedsFastTick: activity.needsFastTick,
                                                        activityNeedsSlowTick: activity.needsSlowTick)
                guard next != previous else { return }
                schedule = next
                h.core.tickScheduleChanged(from: previous, to: next)
            }
            func syncAll() {
                activity.sync(h.core.activityInput(noteVault: false), mayStart: true, now: h.clock.now)
                updateTimer()
            }
            h.core.onChange = { [weak h] in
                guard let h else { return }
                if let status = h.store.readStatus().value { h.published.append(status) }
                syncAll()
            }
            h.core.onScheduleChange = { updateTimer() }

            h.transcriber.modelState = .ready
            h.record(R)
            syncAll()
            h.writeIntent(.finish, R)
            h.core.reconcile(.intentSignal)
            h.completeTail()
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "not transcribing")
            syncAll()

            // Transcript lands inside the 0.5 s Live Activity hold window; hold keeps timer at 10 Hz.
            h.published = []
            let finishAt = h.clock.now
            h.clock.now = finishAt + transcriptDelay
            h.keepCaptureFresh()
            h.transcriber.complete(.success("invented fast transcript"))
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }, "not completed")
            syncAll()

            // Step through fast ticks until the hold expires and timer drops from fast to slow.
            while case .fast = schedule {
                h.clock.now += HostSessionPolicy.tickInterval
                h.keepCaptureFresh()
                h.core.tick()
                syncAll()
            }
            TestSupport.expectEqual(schedule, .slowDefault)

            // Two slow ticks (first one delayed by `slowLateness`).
            h.clock.now += DictationProtocol.heartbeatInterval + slowLateness
            h.keepCaptureFresh()
            h.core.tick()
            syncAll()
            h.clock.now += DictationProtocol.heartbeatInterval
            h.keepCaptureFresh()
            h.core.tick()
            syncAll()

            TestSupport.expect(h.published.count >= 2, "too few heartbeats for delay \(transcriptDelay)")
            for index in 1 ..< h.published.count {
                let gap = h.published[index].heartbeatAt.timeIntervalSince(h.published[index - 1].heartbeatAt)
                TestSupport.expect(gap <= 1.15,
                                   "fast->slow gap stretched to \(gap) s (delay=\(transcriptDelay), lateness=\(slowLateness))")
            }
        }
    }

    @MainActor
    private static func testMultipleResultsPurgeAtTheirOwnTTLAfterSessionEnds() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.modelState = .ready
        // Result 1 written at t = 0 s.
        h.record(R)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "R did not start")
        h.transcriber.complete(.success("first invented phrase"))
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }, "R did not complete")
        // Result 2 written at t = 30 s.
        h.clock.now += 30
        h.keepCaptureFresh()
        h.record(S)
        h.writeIntent(.finish, S)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "S did not start")
        h.transcriber.complete(.success("second invented phrase"))
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }, "S did not complete")
        TestSupport.expectEqual(Set(h.store.resultRequestIDs()), [R, S])

        // Session ends at t = 40 s: slow tick stays active so each result purges at its own TTL.
        h.clock.now += 10
        h.core.userEndSession()
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .slowDefault)

        // Tick at 1 Hz through t = 61 s: result 1 (t = 0) must already be gone while result 2 (t = 30) stays fresh.
        for _ in 0 ..< 21 {
            h.clock.now += 1
            h.core.tick()
        }
        TestSupport.expectEqual(h.store.resultRequestIDs(), [S])
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .slowDefault)

        // Tick at 1 Hz through t = 91 s: result 2 expires, is purged, and the timer stops.
        for _ in 0 ..< 30 {
            h.clock.now += 1
            h.core.tick()
        }
        TestSupport.expectEqual(h.store.resultRequestIDs(), [])
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .stopped)
    }

    @MainActor
    private static func testKeptDictationAndResultExpiryKeepSlowTickUntilCleaned() {
        let suite = "sorello-test-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        let dictionary = DictionaryLibrary(defaults: defaults, encoder: AddedWordInboxTests.encoder)
        let h = CoreHarness(dictionary: dictionary)
        defer {
            h.cleanup()
            defaults.removePersistentDomain(forName: suite)
        }
        h.transcriber.modelState = .ready
        h.transcriber.streams = true
        h.record(R)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "transcription did not start")
        // End the session while transcription is still running, then finish transcription while inactive.
        h.core.userEndSession()
        TestSupport.expectEqual(h.core.session, .inactive)
        h.transcriber.complete(.success("invented phrase"), correctionID: 7)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }, "did not complete")
        TestSupport.expectEqual(h.store.resultRequestIDs(), [R])
        TestSupport.expect(h.addedWords?.hasKept == true, "dictation text was not kept")
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .slowDefault)

        // Past resultTTL (60 s): the host purges the expired result file even while inactive, keeping slow tick for kept text.
        h.clock.now += DictationProtocol.resultTTL + 1
        h.uptime += DictationProtocol.resultTTL + 1
        h.core.tick()
        TestSupport.expectEqual(h.store.resultRequestIDs(), [])
        TestSupport.expect(h.addedWords?.hasKept == true, "kept text expired early")
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .slowDefault)

        // Past keptLifetime (90 s): kept text expires and timer returns to stopped.
        var scheduleChanges = 0
        h.core.onScheduleChange = { scheduleChanges += 1 }
        h.clock.now += AddedWordInbox.keptLifetime
        h.uptime += AddedWordInbox.keptLifetime
        h.core.tick()
        TestSupport.expect(h.addedWords?.hasKept == false, "kept text outlived 90 s limit")
        TestSupport.expectEqual(h.core.preferredTickSchedule(), .stopped)
        TestSupport.expect(scheduleChanges >= 1, "schedule change not signalled when timer stopped")
    }

    /// A memory warning while idle releases the model, and nothing prepares it again while idle; the next
    /// admission (here in the background, during the session) starts preparing it, so the status the
    /// keyboard reads shows it preparing from the start of the recording, not from transcription.
    @MainActor
    private static func testAdmissionPreparesAReleasedModel() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.userStartSession()
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.transcriber.prepareCount, 1)   // the user's session start prepares
        h.transcriber.modelState = .ready
        h.core.memoryWarning()
        TestSupport.expectEqual(h.transcriber.releaseCount, 1)
        TestSupport.expectEqual(h.status?.model, .notPrepared)
        h.clock.isForeground = false
        for _ in 0..<50 {
            h.clock.now += 0.1
            h.core.tick()
        }
        h.core.reconcile(.poll)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.transcriber.prepareCount, 1)
        TestSupport.expectEqual(h.status?.model, .notPrepared)
        TestSupport.expectEqual(h.core.session, .active)

        h.writeIntent(.record, R)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.transcriber.prepareCount, 2)
        TestSupport.expectEqual(h.status?.dictation?.requestID, R)
        TestSupport.expectEqual(h.status?.dictation?.phase, .starting)
        TestSupport.expectEqual(h.status?.model, .preparing)
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    /// While a failed preparation backs off, a request fails at admission with `.modelFailed` instead of
    /// recording audio that cannot be transcribed; no session starts for it, and an active session goes on.
    /// Once the backoff has passed, admission prepares again and the request records.
    @MainActor
    private static func testBackingOffModelFailsAdmissionAtOnce() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.modelState = .failed
        h.transcriber.backingOff = true
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.status?.dictation?.requestID, R)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .modelFailed)
        TestSupport.expectEqual(h.status?.model, .failed)
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.capture.startCount, 0)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
        TestSupport.expectEqual(h.transcriber.prepareCount, 1)

        h.transcriber.backingOff = false
        h.clock.now += 1
        h.writeIntent(.record, S)
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.status?.dictation?.requestID, S)
        TestSupport.expectEqual(h.status?.dictation?.phase, .starting)
        TestSupport.expectEqual(h.status?.model, .preparing)
        TestSupport.expectEqual(h.core.session, .active)

        // Failing again: the next request fails at admission, and the session stays.
        h.transcriber.modelState = .failed
        h.transcriber.backingOff = true
        h.clock.now += 1
        h.writeIntent(.record, R2)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.status?.dictation?.requestID, R2)
        TestSupport.expectEqual(h.status?.dictation?.error, .modelFailed)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
    }

    /// Cancel, supersede, device lock and background expiry all end the transcription at once, so the
    /// recorded samples are freed instead of waiting for the model.
    @MainActor
    private static func testEndedRequestsReleaseTheirSamples() {
        let endings: [(String, @MainActor (CoreHarness) -> Void)] = [
            ("cancel", { h in
                h.writeIntent(.cancel, R)
                h.core.reconcile(.intentSignal)
            }),
            ("supersede", { h in
                h.writeIntent(.record, S)
                h.core.reconcile(.intentSignal)
            }),
            ("lock", { h in h.core.deviceWillLock() }),
            ("expiry", { h in h.background.expire(0) }),
        ]
        for (name, end) in endings {
            let h = CoreHarness()
            defer { h.cleanup() }
            h.record(R)
            h.writeIntent(.finish, R)
            h.core.reconcile(.intentSignal)
            h.completeTail()
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "\(name): not transcribing")
            TestSupport.expect(h.transcriber.lastAudio != nil, "\(name): no audio handed over")
            end(h)
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.lastAudio == nil },
                               "\(name): samples still held")
            TestSupport.expectEqual(h.transcriber.pendingCount, 0)
            TestSupport.expectEqual(h.store.readResult(requestID: R), .absent)
        }
    }

    @MainActor
    private static func testUnusableSyntheticInputFailsClosed() {
        var madeMicrophone = false
        let capture = SyntheticInputRequest.unusable.capture { madeMicrophone = true; return UnavailableCapture() }
        TestSupport.expect(!madeMicrophone, "an unusable synthetic input fell back to the microphone")
        TestSupport.expect(capture is UnavailableCapture, "wrong capture")
        let h = CoreHarness(capture: capture)
        defer { h.cleanup() }
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
        _ = SyntheticInputRequest.notRequested.capture { madeMicrophone = true; return UnavailableCapture() }
        TestSupport.expect(madeMicrophone, "no synthetic input did not use the microphone")
    }

    // MARK: Tail and media services

    /// Finish stops the recording at the current capture time but keeps the frames still in flight:
    /// transcription starts once the capture reports the tail complete.
    @MainActor
    private static func testFinishWaitsForTheTail() {
        let h = CoreHarness()
        defer { h.cleanup() }
        let boundaries = h.capture.boundaryCount
        h.record(R)
        TestSupport.expectEqual(h.capture.boundaryCount, boundaries + 1)   // begin
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.status?.dictation?.phase, .transcribing)
        TestSupport.expectEqual(h.buffer.recordingWindow?.token, h.buffer.generation)
        TestSupport.expect(h.buffer.recordingWindow?.end != nil, "not closing")
        h.feed()   // captured before the finish, delivered after it
        _ = TestSupport.waitUntil(timeout: 0.1) { false }
        TestSupport.expectEqual(h.transcriber.pendingCount, 0)
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "tail never drained")
        TestSupport.expectEqual(h.transcriber.received, [3_200])
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
        TestSupport.expectEqual(h.capture.boundaryCount, boundaries + 2)   // drain
        h.completeTail()   // a late duplicate changes nothing
        _ = TestSupport.waitUntil(timeout: 0.1) { false }
        TestSupport.expectEqual(h.transcriber.pendingCount, 1)
    }

    @MainActor
    private static func testTailTimeoutTranscribesWhatArrived() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.clock.now += HostSessionPolicy.tailTimeout - 0.2
        h.core.tick()
        _ = TestSupport.waitUntil(timeout: 0.1) { false }
        TestSupport.expectEqual(h.transcriber.pendingCount, 0)
        h.clock.now += 0.2
        h.core.tick()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "tail timeout ignored")
        TestSupport.expectEqual(h.transcriber.received, [1_600])

        // With the engine stopped, nothing more can arrive: the recording drains at once.
        h.transcriber.complete(.success("words"))
        h.record(S)
        h.capture.isRunning = false
        h.writeIntent(.finish, S)
        h.core.reconcile(.intentSignal)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "stopped engine waited")
    }

    @MainActor
    private static func testCancelDuringTheTailDiscardsTheRecording() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.writeIntent(.cancel, R)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
        h.completeTail()
        h.clock.now += HostSessionPolicy.tailTimeout + 0.1
        h.core.tick()
        _ = TestSupport.waitUntil(timeout: 0.1) { false }
        TestSupport.expectEqual(h.transcriber.pendingCount, 0)
        TestSupport.expectEqual(h.core.current?.phase, .cancelled)
    }

    /// A call during the tail ends the session, but the finished recording is still transcribed.
    @MainActor
    private static func testSessionEndDuringTheTailTranscribes() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.core.captureInterrupted()
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "recording lost at session end")
        TestSupport.expectEqual(h.transcriber.received, [1_600])
        TestSupport.expectEqual(h.core.current?.phase, .transcribing)
    }

    /// Media services reset: the session ends at once (no background restart), a recording fails with
    /// `.audioSessionFailed`, and only a new foreground start captures again.
    @MainActor
    private static func testMediaServicesResetEndsTheSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        h.clock.isForeground = false
        h.core.captureMediaServicesReset()
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.status?.dictation?.phase, .failed)
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.capture.isRunning, false)
        h.clock.now += 1
        h.core.tick()
        TestSupport.expectEqual(h.capture.restartCount, 0)
        TestSupport.expectEqual(h.capture.startCount, 1)
        // From the background the next request is rejected; in the foreground it starts a new session.
        h.writeIntent(.record, S)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.status?.dictation?.error, .sessionInactive)
        h.clock.isForeground = true
        h.core.userStartSession()
        TestSupport.expectEqual(h.capture.startCount, 2)
        TestSupport.expectEqual(h.core.session, .active)

        // A finished recording waiting for its tail is still transcribed.
        h.record(R2)
        h.writeIntent(.finish, R2)
        h.core.reconcile(.intentSignal)
        h.core.captureMediaServicesReset()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "finished recording lost")
    }

    /// A changed microphone choice reconfigures an active session in the foreground at once, keeps the
    /// recording going, and otherwise waits for the next session start; never in the background.
    @MainActor
    private static func testMicrophoneChoiceAppliesInTheForegroundOnly() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.captureSettingsChanged()   // no session: applies at the next start
        TestSupport.expectEqual(h.capture.reconfigureCount, 0)
        h.record(R)
        let generation = h.capture.engineGeneration
        h.core.captureSettingsChanged()
        TestSupport.expectEqual(h.capture.reconfigureCount, 1)
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expect(h.capture.engineGeneration > generation, "same engine after reconfiguring")
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        h.core.captureFailed(generation: generation)   // the old engine's queued report is ignored
        h.clock.now += grace
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 1)
        // In the background nothing is reconfigured.
        h.clock.isForeground = false
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.core.captureSettingsChanged()
        TestSupport.expectEqual(h.capture.reconfigureCount, 1)
        // A reconfiguration that fails ends the session.
        h.clock.isForeground = true
        h.capture.failReconfigure = true
        h.core.captureSettingsChanged()
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .audioSessionFailed)
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
    }

    /// A conversion failure the old pipeline queued just before a live reconfiguration replaced its
    /// engine arrives afterwards. It must neither fail the recording nor rebuild the new engine.
    @MainActor
    private static func testStaleConversionFailureAfterReconfigurationIsIgnored() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        let oldEngine = h.capture.engineGeneration
        h.core.captureDelivered(.conversionFailed(generation: h.buffer.generation, engine: oldEngine))   // queued
        h.setUseBuiltInMicrophone(false)   // the foreground swap runs before the queued event
        TestSupport.expectEqual(h.capture.reconfigureCount, 1)
        _ = TestSupport.waitUntil(timeout: 0.2) { false }   // the queued event is delivered now
        TestSupport.expectEqual(h.core.current?.phase, .recording)
        h.clock.now += grace
        h.feed()
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.capture.reconfigureCount, 1)
        // The replacement engine's own failure still counts.
        h.core.captureDelivered(.conversionFailed(generation: h.buffer.generation, engine: h.capture.engineGeneration))
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .failed }, "current failure ignored")
        TestSupport.expectEqual(h.status?.dictation?.error, .audioSessionFailed)
    }

    /// Through the controller and route path: a choice changed while the app is in the background is
    /// only recorded. Route changes keep re-asserting the applied choice under its own category, and the
    /// desired one is applied when the app is next in front.
    @MainActor
    private static func testBackgroundChoiceIsDeferredOnTheRoutePath() {
        let h = CoreHarness()
        defer { h.cleanup() }
        let session = h.capture.routeSession
        h.core.userStartSession()
        let builtIn = MicrophoneRoute.categoryOptions(useBuiltInMicrophone: true)
        TestSupport.expectEqual(session.categories, [builtIn])
        TestSupport.expectEqual(session.preferences, [.builtInMic])

        h.clock.isForeground = false
        h.setUseBuiltInMicrophone(false)   // deferred
        TestSupport.expectEqual(h.capture.reconfigureCount, 0)
        TestSupport.expect(h.capture.needsReconfiguration, "deferred change not pending")
        // Headphones plugged in while in the background: the applied (built-in) choice is re-asserted,
        // and the category is still the built-in one.
        h.capture.routeChanged(to: .headset)
        TestSupport.expectEqual(session.preferences, [.builtInMic, .builtInMic])
        TestSupport.expectEqual(session.categories, [builtIn])

        // Back in front: the desired choice is applied (hands-free category, preference cleared), and
        // from then on the system's choice stands.
        h.clock.isForeground = true
        h.core.foregroundChanged()
        TestSupport.expectEqual(h.capture.reconfigureCount, 1)
        TestSupport.expectEqual(session.categories.last, MicrophoneRoute.categoryOptions(useBuiltInMicrophone: false))
        TestSupport.expectEqual(session.preferences.last, .some(nil))
        TestSupport.expect(!h.capture.needsReconfiguration, "still pending")
        let count = session.preferences.count
        h.capture.routeChanged(to: .headset)
        TestSupport.expectEqual(session.preferences.count, count)
        h.core.foregroundChanged()
        TestSupport.expectEqual(h.capture.reconfigureCount, 1)
    }

    /// The built-in microphone cannot be selected (iOS refuses the request, a headset stays in use): the
    /// routing is unresolved, which Home reports, and dictation goes on with the headset.
    @MainActor
    private static func testUnresolvedMicrophoneChoiceKeepsDictating() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.routeSession.current = .headset
        h.capture.routeSession.answer = .fail
        h.record(R)
        TestSupport.expectEqual(h.capture.router.routing, .unresolved(.headset))
        TestSupport.expectEqual(h.status?.session, .active)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "dictation stopped")
        h.transcriber.complete(.success("words"))
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }, "not completed")
        // The headset is unplugged: the next route change retries and resolves.
        h.capture.routeSession.answer = .immediately
        h.capture.routeChanged(to: .headset)
        TestSupport.expectEqual(h.capture.router.routing, .builtInMicrophone)
    }

    // MARK: Transcription while recording

    /// With the model ready, the recording streams to the transcriber while it is recorded: the stream
    /// is handed over with exactly the samples the drain returns, and is not cancelled.
    @MainActor
    private static func testRecordingStreamsWhileRecorded() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.streams = true
        h.record(R)
        h.feed(count: 800)
        TestSupport.expectEqual(h.transcriber.begunStreams.count, 1)
        let stream = h.transcriber.begunStreams[0]
        TestSupport.expectEqual(stream.samples.count, 2_400)
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.feed(count: 400)   // the tail, captured before the finish, still lands
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "transcription not started")
        TestSupport.expectEqual(h.transcriber.received, [2_800])
        TestSupport.expect(h.transcriber.receivedStreams.first! === stream, "the recording's stream was not handed over")
        TestSupport.expectEqual(stream.samples.count, 2_800)
        TestSupport.expectEqual(stream.samples, h.transcriber.lastAudio?.samples)
        TestSupport.expect(!stream.isCancelled, "a finished recording cancelled its stream")
        h.transcriber.complete(.success("synthetic words"))
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }, "not completed")
        TestSupport.expectEqual(h.store.readResult(requestID: R).value?.text, "<synthetic words>")

        // A model that is not ready offers no stream: the recording is transcribed after it ends.
        h.transcriber.modelState = .preparing
        h.record(S)
        h.writeIntent(.finish, S)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "transcription not started")
        TestSupport.expectEqual(h.transcriber.begunStreams.count, 1)
        TestSupport.expect(h.transcriber.receivedStreams.last! == nil, "a stream without a ready model")
    }

    /// A newer request cancels the older recording's stream, and audio converted for the older one never
    /// reaches the newer stream.
    @MainActor
    private static func testStaleRequestNeverFeedsANewerStream() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.streams = true
        h.record(R)
        let stale = h.buffer.recordingToken!
        h.record(S)
        TestSupport.expectEqual(h.transcriber.begunStreams.count, 2)
        let (first, second) = (h.transcriber.begunStreams[0], h.transcriber.begunStreams[1])
        TestSupport.expect(first.isCancelled, "the superseded recording's stream is open")
        let buffer = h.buffer
        DispatchQueue.global().sync { _ = buffer.append([Float](repeating: 0.2, count: 160), token: stale) }
        TestSupport.expectEqual(first.samples.count, 1_600)
        TestSupport.expectEqual(second.samples.count, 1_600)
        h.writeIntent(.finish, S)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "transcription not started")
        TestSupport.expect(h.transcriber.receivedStreams.first! === second, "wrong stream handed over")
        TestSupport.expectEqual(second.samples, h.transcriber.lastAudio?.samples)
    }

    /// Cancel, the device lock (recording or transcribing), the session end and background-time expiry
    /// all cancel the dictation's stream.
    @MainActor
    private static func testCancelLockAndExpiryCancelTheStream() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.streams = true
        func recordAndFinish(_ requestID: UUID) {
            h.record(requestID)
            h.writeIntent(.finish, requestID)
            h.core.reconcile(.intentSignal)
            h.completeTail()
            _ = TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }
        }

        h.record(R)
        h.writeIntent(.cancel, R)
        h.core.reconcile(.intentSignal)
        TestSupport.expect(h.transcriber.begunStreams.last!.isCancelled, "cancel kept the stream")

        h.record(S)
        h.core.deviceWillLock()
        TestSupport.expect(h.transcriber.begunStreams.last!.isCancelled, "a lock while recording kept the stream")
        h.core.deviceDidUnlock()

        recordAndFinish(R2)
        h.core.deviceWillLock()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.begunStreams.last!.isCancelled },
                           "a lock while transcribing kept the stream")
        h.core.deviceDidUnlock()

        let expiring = UUID(uuidString: "00000000-0000-4000-8000-000000000004")!
        recordAndFinish(expiring)
        h.background.expire(h.background.expirations.count - 1)
        TestSupport.expectEqual(h.status?.dictation?.error, .backgroundTimeExpired)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.begunStreams.last!.isCancelled },
                           "background-time expiry kept the stream")

        let ending = UUID(uuidString: "00000000-0000-4000-8000-000000000005")!
        h.record(ending)
        h.core.userEndSession()
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expect(h.transcriber.begunStreams.last!.isCancelled, "the session end kept the stream")
        TestSupport.expectEqual(h.transcriber.begunStreams.count, 5)
    }

    // MARK: Session control (ARCHITECTURE.md, "Session control")

    /// A press with the app in the background, in a process never in the foreground: capture and the model start
    /// there, the keyboard's next record is admitted without a bounce, and the next press ends the session.
    @MainActor
    private static func testControlStartsInTheBackground() {
        let h = CoreHarness(launch: false)
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.core.launch()
        TestSupport.expectEqual(h.control(), .startedInBackground)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.status?.session, .active)
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.transcriber.prepareCount, 1)
        h.writeIntent(.record, R)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.core.current?.requestID, R)
        TestSupport.expectEqual(h.core.current?.phase, .starting)
        TestSupport.expectEqual(h.control(), .ended)
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.error, nil)
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expectEqual(h.capture.isRunning, false)
        // Nothing is left waiting: the app arriving in front starts nothing.
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expectEqual(h.core.session, .inactive)
    }

    /// With the app in front (Control Center pulled over it), a press starts the session as Start does, and the next
    /// press ends it as End does, cancelling a recording in progress.
    @MainActor
    private static func testControlInTheForegroundStartsAsTheUser() {
        let h = CoreHarness()
        defer { h.cleanup() }
        TestSupport.expectEqual(h.control(), .started)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.capture.startCount, 1)
        h.record(R)
        TestSupport.expectEqual(h.control(), .ended)
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expectEqual(h.status?.dictation?.error, .sessionInactive)
        TestSupport.expectEqual(h.status?.error, nil)
    }

    /// Without microphone permission the start needs the app: nothing starts or prompts in the background, and the
    /// app's arrival in front within the window starts the session there, prompt and "Microphone off" included.
    @MainActor
    private static func testControlWaitsForTheForegroundForPermission() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.core.foregroundChanged()
        h.capture.permission = .undetermined
        TestSupport.expectEqual(h.control(), .needsForeground)
        TestSupport.expectEqual(h.core.session, .inactive)
        _ = TestSupport.waitUntil(timeout: 0.1) { false }
        TestSupport.expectEqual(h.capture.hasPendingRequest, false)
        h.clock.now += HostSessionPolicy.controlForegroundWindow - 1
        h.core.tick()
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expectEqual(h.core.session, .starting)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.capture.hasPendingRequest }, "no prompt in front")
        h.capture.answer(true)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.session == .active }, "grant ignored")
        h.core.userEndSession()

        // Denied: the session fails in front, where Home shows "Microphone off".
        h.clock.isForeground = false
        h.core.foregroundChanged()
        h.capture.permission = .denied
        TestSupport.expectEqual(h.control(), .needsForeground)
        TestSupport.expectEqual(h.status?.error, nil)
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .microphonePermissionDenied)
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    /// A start waiting for the foreground is forgotten once the window passes, so opening the app later never turns
    /// the microphone on by itself.
    @MainActor
    private static func testControlForegroundStartIsForgotten() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.permission = .undetermined
        h.clock.isForeground = false
        h.core.foregroundChanged()
        TestSupport.expectEqual(h.control(), .needsForeground)
        h.clock.now += HostSessionPolicy.controlForegroundWindow + 0.1
        h.core.tick()
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expectEqual(h.core.session, .inactive)
        _ = TestSupport.waitUntil(timeout: 0.1) { false }
        TestSupport.expectEqual(h.capture.hasPendingRequest, false)
    }

    /// iOS authenticates the user before running the control's intent. Inside `lockWriteWindow` after the latch, when
    /// a locking iPhone still reads protected data as available, or with it unavailable, the latch stays and nothing
    /// starts in the background; past the window with it available, the call lifts a latch the suspended app never
    /// saw lifted.
    @MainActor
    private static func testControlNeverStartsWhileLocked() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.core.foregroundChanged()
        h.core.deviceWillLock()
        h.clock.now += HostSessionPolicy.lockWriteWindow - 1
        TestSupport.expectEqual(h.control(), .needsForeground)
        TestSupport.expectEqual(h.core.isLocked, true)
        h.clock.now += 5
        h.clock.protectedDataAvailable = false
        TestSupport.expectEqual(h.control(), .needsForeground)
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.capture.startCount, 0)
        h.clock.now += 30
        h.clock.protectedDataAvailable = true
        TestSupport.expectEqual(h.control(), .startedInBackground)
        TestSupport.expectEqual(h.core.isLocked, false)
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    /// A capture start iOS refuses in the background ends as a failed start; the app's arrival in front starts it.
    @MainActor
    private static func testControlBackgroundStartFailureWaitsForTheForeground() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.core.foregroundChanged()
        h.capture.failStart = true
        TestSupport.expectEqual(h.control(), .needsForeground)
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.error, .audioSessionFailed)
        h.capture.failStart = false
        h.clock.now += 2
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.status?.error, nil)
    }

    /// A background start whose Live Activity does not show ends at once, as the user's End, and waits for the
    /// foreground instead.
    @MainActor
    private static func testControlWithoutItsActivityEnds() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.core.foregroundChanged()
        TestSupport.expectEqual(h.control(), .startedInBackground)
        TestSupport.expectEqual(h.core.controlNeedsForeground(), .needsForeground)
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.capture.isRunning, false)
        TestSupport.expectEqual(h.status?.error, nil)
        h.clock.now += 3
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.capture.startCount, 2)

        // The app arrived in front while the controller waited for ActivityKit: its activation events found the
        // session active, so the start happens at once instead of waiting for an arrival that already came.
        h.core.userEndSession()
        h.clock.isForeground = false
        h.core.foregroundChanged()
        TestSupport.expectEqual(h.control(), .startedInBackground)
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expectEqual(h.core.controlNeedsForeground(), .started)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.capture.startCount, 4)
    }
}

// MARK: Harness

@MainActor
final class CoreHarness {
    @MainActor
    final class Clock {
        var now = Fixture.now
        var isForeground = true
        /// `UIApplication.isProtectedDataAvailable`: false once files are unreadable after a lock.
        var protectedDataAvailable = true
        /// iOS is running the session control's `AudioRecordingIntent`, the one place capture may start in the
        /// background.
        var controlRunning = false
        /// Where the power comes from, read on the tick.
        var power = PowerSource.unknown
    }

    @MainActor
    final class BackgroundTasks {
        var begun = 0
        var ended = 0
        var expirations: [@MainActor () -> Void] = []

        func expire(_ index: Int) { expirations[index]() }
    }

    let clock: Clock
    let background = BackgroundTasks()
    let directory = TestSupport.makeTemporaryDirectory()
    let suite = "SorelloIOSTests.\(UUID().uuidString)"
    let store: SharedDictationStore
    let settings: SorelloSettings
    let buffer: DictationSampleBuffer
    let fakeCapture: FakeCapture?
    let transcriber = FakeTranscriber()
    /// The notes directory the core's voice notes go into, kept as long as the harness.
    let notes: NoteFixture?
    let core: HostSessionCore
    var published: [HostStatus] = []

    /// The fake capture; tests that inject another capture do not use it.
    var capture: FakeCapture { fakeCapture! }

    /// The words from corrections, when the harness was given a dictionary.
    let addedWords: AddedWordInbox?
    /// The uptime clock the words from corrections time what is kept by.
    final class UptimeBox { var value: TimeInterval = 1_000 }
    let uptimeBox = UptimeBox()
    var uptime: TimeInterval {
        get { uptimeBox.value }
        set { uptimeBox.value = newValue }
    }

    init(launch: Bool = true, maxDuration: TimeInterval = DictationProtocol.maxDictationDuration,
         capture injected: HostCapture? = nil, notes: NoteFixture? = nil, dictionary: DictionaryLibrary? = nil) {
        let clock = Clock()
        self.clock = clock
        self.notes = notes
        store = SharedDictationStore(directory: directory)
        settings = SorelloSettings(defaults: UserDefaults(suiteName: suite)!)
        buffer = DictationSampleBuffer(maxDuration: maxDuration)
        fakeCapture = injected == nil ? FakeCapture(clock: clock) : nil
        let background = self.background
        let environment = HostEnvironment(
            now: { clock.now },
            isForeground: { clock.isForeground },
            isProtectedDataAvailable: { clock.protectedDataAvailable },
            beginBackgroundTask: { expiration in
                background.begun += 1
                background.expirations.append(expiration)
                return { background.ended += 1 }
            },
            formatTranscript: { text, pressEnter, _, _ in ("<\(text)>", pressEnter) },
            powerState: { clock.power })
        let transcriber = self.transcriber
        let store = self.store
        let uptime = self.uptimeBox
        addedWords = dictionary.map {
            AddedWordInbox(store: store, library: $0, verifier: transcriber, now: { clock.now }, uptime: { uptime.value })
        }
        core = HostSessionCore(hostRunID: Fixture.hostRunID, store: store, settings: settings, buffer: buffer,
                               capture: injected ?? fakeCapture!, transcriber: transcriber, notifier: nil,
                               environment: environment, noteRecorder: notes?.recorder, addedWords: addedWords)
        core.onChange = { [unowned self] in
            if let status = self.store.readStatus().value { self.published.append(status) }
        }
        if launch { core.launch() }
    }

    func cleanup() {
        transcriber.cancelAll()
        for stream in transcriber.noteStreams { stream.cancel() }
        _ = TestSupport.waitUntil(timeout: 0.05) { false }
        UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
        try? FileManager.default.removeItem(at: directory)
    }

    var status: HostStatus? { store.readStatus().value }

    func writeIntent(_ action: KeyboardIntent.Action, _ requestID: UUID) {
        try! store.writeIntent(Fixture.intent(action, requestID, at: clock.now))
    }

    /// Delivers one buffer from another thread, as the capture pipeline does.
    func deliver(count: Int = 1_600, loud: Bool = false) {
        let samples = (0..<count).map { (loud ? 0.3 : 0.01) * sinf(Float($0) * 0.2) }
        let buffer = self.buffer
        let core = self.core
        DispatchQueue.global().sync {
            guard let token = buffer.recordingToken,
                  let event = CaptureEvent(buffer.append(samples, token: token)) else { return }
            core.captureDelivered(event)
        }
        keepCaptureFresh()
    }

    /// Samples arriving while recording, between ticks.
    func feed(count: Int = 1_600) { deliver(count: count) }

    /// What `HostSessionController.setUseBuiltInMicrophone` does: record the desired choice on the
    /// capture's router, then let the core apply it if it may.
    func setUseBuiltInMicrophone(_ value: Bool) {
        capture.router.setDesired(value)
        core.captureSettingsChanged()
    }

    /// The capture reports that every frame captured before the finish has arrived.
    func completeTail() {
        core.captureDelivered(.tailComplete(generation: buffer.generation))
    }

    func keepCaptureFresh() { fakeCapture?.resumeDelivery() }

    /// A press of the session control: what iOS runs as its intent.
    func control() -> SessionControlOutcome {
        clock.controlRunning = true
        defer { clock.controlRunning = false }
        var outcome: SessionControlOutcome?
        Task { @MainActor in outcome = await core.controlToggleSession() }
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { outcome != nil }, "the control never returned")
        return outcome!
    }

    /// A press of the "Voice Note" control, an `AudioRecordingIntent` as the session control's.
    func controlNote(_ target: NoteRunTarget = .newNote) -> NoteStartOutcome {
        clock.controlRunning = true
        defer { clock.controlRunning = false }
        var outcome: NoteStartOutcome?
        Task { @MainActor in outcome = await core.controlToggleNote(target) }
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { outcome != nil }, "the control never returned")
        return outcome!
    }

    /// The stream of the latest voice note.
    var noteStream: FakeSpeechStream { transcriber.noteStreams.last! }

    /// Admits `requestID` from the foreground and waits until it is recording.
    func record(_ requestID: UUID) {
        writeIntent(.record, requestID)
        core.reconcile(.activation)
        deliver()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { self.core.current?.phase == .recording },
                           "\(requestID) did not start recording")
    }
}

/// A capture whose buffers arrive whenever it runs, until `stall()`.
@MainActor
final class FakeCapture: HostCapture {
    let clock: CoreHarness.Clock
    var permission = CapturePermission.granted
    var failStart = false
    var failRestart = false
    var startCount = 0
    var restartCount = 0
    var reconfigureCount = 0
    var failReconfigure = false
    var boundaryCount = 0
    var isRunning = false
    /// The route path of `MicrophoneCapture`: the real router over a fake audio session.
    let router = MicrophoneRouter()
    let routeSession = FakeRouteSession(available: [.builtInMic, .headset])
    private(set) var engineGeneration: UInt64 = 0
    private var delivering = true
    private var stalledAt: Date?
    private var pendingRequest: CheckedContinuation<Bool, Never>?

    init(clock: CoreHarness.Clock) { self.clock = clock }

    var lastBufferAt: Date? { delivering ? (isRunning ? clock.now : nil) : stalledAt }

    func stall() {
        stalledAt = clock.now
        delivering = false
    }

    func resumeDelivery() { delivering = true }

    var hasPendingRequest: Bool { pendingRequest != nil }

    func requestPermission() async -> Bool {
        await withCheckedContinuation { pendingRequest = $0 }
    }

    func answer(_ granted: Bool) {
        permission = granted ? .granted : .denied
        pendingRequest?.resume(returning: granted)
        pendingRequest = nil
    }

    func start(completion: @escaping CaptureCompletion) {
        TestSupport.expect(clock.isForeground || clock.controlRunning,
                           "a session was started in the background outside the session control")
        guard !failStart else { return report(completion, running: false) }
        startCount += 1
        engineGeneration += 1
        // The choice in effect is the one asked for, as `MicrophoneCapture` takes it when the start is requested.
        try? router.configureCategory(routeSession)
        router.applyInput(routeSession)
        report(completion) { capture in capture.isRunning = true }
    }

    func restart(completion: @escaping CaptureCompletion) {
        TestSupport.expect(isRunning, "restart without a running session")
        guard !failRestart else { return report(completion, running: false) }
        restartCount += 1
        engineGeneration += 1
        report(completion)
    }

    func reconfigure(completion: @escaping CaptureCompletion) {
        TestSupport.expect(clock.isForeground, "capture reconfigured in the background")
        TestSupport.expect(isRunning, "reconfigured without a session")
        guard !failReconfigure else { return report(completion, running: false) }
        reconfigureCount += 1
        engineGeneration += 1
        try? router.configureCategory(routeSession)
        router.applyInput(routeSession)
        report(completion)
    }

    func stop() {
        request += 1   // what is still queued reports false, as `MicrophoneCapture`'s does
        isRunning = false
        router.sessionEnded()
    }

    /// Holds every report until `finishRequests()`, as the microphone's audio queue does; otherwise each reports
    /// before its call returns.
    var defersCompletions = false
    var pendingRequests: Int { pending.count }
    private var request = 0
    private var pending: [(request: Int, running: Bool, apply: (FakeCapture) -> Void, completion: CaptureCompletion)] = []

    /// Reports every held request in order. One that a later request or a stop replaced reports false and changes
    /// nothing.
    func finishRequests(running: Bool = true) {
        let held = pending
        pending = []
        for entry in held {
            let current = entry.request == request
            if current, entry.running, running { entry.apply(self) }
            entry.completion(current && entry.running && running)
        }
    }

    private func report(_ completion: @escaping CaptureCompletion, running: Bool = true,
                        apply: @escaping (FakeCapture) -> Void = { _ in }) {
        request += 1
        guard defersCompletions else {
            if running { apply(self) }
            return completion(running)
        }
        pending.append((request, running, apply, completion))
    }

    func recordingBoundary() { boundaryCount += 1 }

    var needsReconfiguration: Bool { isRunning && router.needsReconfiguration }

    /// A route notification, as `MicrophoneCapture` handles it.
    func routeChanged(to input: InputPortKind) {
        routeSession.current = input
        if isRunning { router.routeChanged(routeSession, change: RouteChange(reason: .newDeviceAvailable)) }
    }
}

/// A model that answers when told to. It honors cancellation like `TranscriptionEngine`, unless a test
/// simulates a runtime that finishes anyway. It never keeps the audio beyond the call.
@MainActor
final class FakeTranscriber: HostTranscriber {
    var modelState = HostStatus.Model.ready
    var honorsCancellation = true
    var busy = false
    var prepareCount = 0
    var releaseAttempts = 0
    var releaseCount = 0
    /// Sample counts of every recording handed over.
    var received: [Int] = []
    weak var lastAudio: RecordedAudio?
    /// Offers a stream to each recording admitted while the model is ready.
    var streams = false
    private(set) var begunStreams: [FakeSpeechStream] = []
    /// Every voice note's stream, with its progress feed, in order.
    private(set) var noteStreams: [FakeSpeechStream] = []
    /// What `failureHint` gives for a failure in the background.
    var hint: ComputeFailureHint?
    /// The stream handed over with each recording, in order.
    private(set) var receivedStreams: [SpeechStream?] = []
    private var pending: [(id: UUID, continuation: CheckedContinuation<DictationTranscript, Error>)] = []
    /// Every call for corrections, in order: "discard", "release <id>", "verify <id>", and "stream" for each dictation
    /// stream begun, so a test can see a release come before the next stream.
    private(set) var correctionLog: [String] = []
    /// What `verifyCorrection` answers, and the checks still waiting for `answerVerification`.
    var verification = CorrectionVerification.unverified
    var holdsVerification = false
    private(set) var verifications: [(typed: String, edited: String, correctionID: UInt64)] = []
    private var pendingVerifications: [CheckedContinuation<CorrectionVerification, Never>] = []

    var pendingCount: Int { pending.count }

    /// A failed preparation still backing off: `prepare()` leaves the model `failed`, as `TranscriptionEngine` does.
    var backingOff = false

    /// Like `TranscriptionEngine`: starts preparing a model that is not prepared, or failed and no longer backing off.
    func prepare() {
        prepareCount += 1
        if modelState == .notPrepared || (modelState == .failed && !backingOff) { modelState = .preparing }
    }

    func beginStream(_ kind: SpeechStreamKind) -> SpeechStream? {
        guard modelState == .ready else { return nil }
        switch kind {
        case .dictation:
            guard streams else { return nil }
            let stream = FakeSpeechStream()
            begunStreams.append(stream)
            correctionLog.append("stream")
            return stream
        case .note:
            let stream = FakeSpeechStream(reportsProgress: true)
            noteStreams.append(stream)
            return stream
        }
    }

    func failureHint(after failure: TranscriptionFailure, inBackground: Bool) -> ComputeFailureHint? {
        inBackground ? hint : nil
    }

    /// Like `TranscriptionEngine`, cancellation also cancels the recording's stream.
    func transcribe(_ audio: RecordedAudio) async throws -> DictationTranscript {
        received.append(audio.samples.count)
        receivedStreams.append(audio.stream)
        lastAudio = audio
        let id = UUID()
        let honors = honorsCancellation
        let stream = audio.stream
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { pending.append((id, $0)) }
        } onCancel: {
            guard honors else { return }
            stream?.cancel()
            Task { @MainActor in self.resume(id, with: .failure(CancellationError())) }
        }
    }

    func releaseIfIdle() -> Bool {
        releaseAttempts += 1
        guard !busy else { return false }
        releaseCount += 1
        modelState = .notPrepared
        return true
    }

    /// Completes the oldest pending transcription, with the engine's correction id when it kept the audio.
    func complete(_ result: Result<String, Error>, correctionID: UInt64? = nil) {
        guard let id = pending.first?.id else { return }
        resume(id, with: result.map { DictationTranscript(text: $0, correctionID: correctionID) })
    }

    func cancelAll() {
        while let id = pending.first?.id { resume(id, with: .failure(CancellationError())) }
        answerVerifications(.unverified)
    }

    func verifyCorrection(typed: String, edited: String, correctionID: UInt64) async -> CorrectionVerification {
        verifications.append((typed, edited, correctionID))
        correctionLog.append("verify \(correctionID)")
        guard holdsVerification else { return verification }
        return await withCheckedContinuation { pendingVerifications.append($0) }
    }

    /// Answers every check waiting.
    func answerVerifications(_ answer: CorrectionVerification) {
        let waiting = pendingVerifications
        pendingVerifications = []
        for continuation in waiting { continuation.resume(returning: answer) }
    }

    var waitingVerifications: Int { pendingVerifications.count }

    func discardCorrection() { correctionLog.append("discard") }

    func releaseCorrection(_ correctionID: UInt64) { correctionLog.append("release \(correctionID)") }

    private func resume(_ id: UUID, with result: Result<DictationTranscript, Error>) {
        guard let index = pending.firstIndex(where: { $0.id == id }) else { return }
        pending.remove(at: index).continuation.resume(with: result)
    }
}

/// A device lock keeps the session (ARCHITECTURE.md, "Device lock"): it cancels a dictation in progress,
/// whose class A files are unwritable while locked, but the session, the audio session and the engine go
/// on until idle expiry, an interruption, an engine failure or End session. Driven through the real core
/// with the same fakes and event sequences as above.
enum HostSessionLockTests {
    static var tests: [TestCase] {
        [
            ("lockKeepsAnIdleSession", isolated(testLockKeepsAnIdleSession)),
            ("lockCancelsDictationButKeepsTheSession", isolated(testLockCancelsDictationButKeepsTheSession)),
            ("lockCancelsTranscriptionButKeepsTheSession", isolated(testLockCancelsTranscriptionButKeepsTheSession)),
            ("idleExpiryEndsALockedSession", isolated(testIdleExpiryEndsALockedSession)),
            ("countdownRestartsFromTheLastDictation", isolated(testCountdownRestartsFromTheLastDictation)),
            ("expiredSessionAdmitsNothingAfterUnlock", isolated(testExpiredSessionAdmitsNothingAfterUnlock)),
            ("bounceAfterTheDeadlineStartsANewSession", isolated(testBounceAfterTheDeadlineStartsANewSession)),
            ("otherEndReasonsStillEndALockedSession", isolated(testOtherEndReasonsStillEndALockedSession)),
            ("neverStartsASessionInTheBackground", isolated(testNeverStartsASessionInTheBackground)),
            ("unlockAdmitsTheNextIntentWithoutARestart", isolated(testUnlockAdmitsTheNextIntentWithoutARestart)),
        ]
    }

    private static func isolated(_ body: @escaping @MainActor () -> Void) -> () -> Void {
        { MainActor.assumeIsolated { body() } }
    }

    private static let R = Fixture.requestID
    private static let S = Fixture.otherRequestID

    /// A session running with Sorello in the background, as after the user swipes away.
    @MainActor
    private static func backgroundSession(_ h: CoreHarness) {
        h.core.userStartSession()
        TestSupport.expectEqual(h.core.session, .active)
        h.clock.isForeground = false
        h.core.foregroundChanged()
    }

    /// Ticks every minute (the last step shorter) until `deadline`, with the engine delivering throughout.
    @MainActor
    private static func tick(_ h: CoreHarness, until deadline: Date) {
        while h.clock.now < deadline {
            h.clock.now = min(h.clock.now + 60, deadline)
            h.keepCaptureFresh()
            h.core.tick()
        }
    }

    @MainActor
    private static func testLockKeepsAnIdleSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        backgroundSession(h)
        let sessionID = h.core.sessionID
        h.clock.now += 10
        h.core.deviceWillLock()
        TestSupport.expect(h.core.isLocked, "latched")
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.status?.session, .active)
        TestSupport.expectEqual(h.core.sessionID, sessionID)
        TestSupport.expectEqual(h.status?.sessionID, sessionID)
        TestSupport.expectEqual(h.status?.error, nil)
        TestSupport.expectEqual(h.core.sessionError, nil)
        TestSupport.expectEqual(h.capture.isRunning, true)
        TestSupport.expectEqual(h.capture.startCount, 1)
        // Idle since the session started, not since the lock.
        TestSupport.expectEqual(h.core.sessionExpiresAt, Fixture.now + 300)
        TestSupport.expectEqual(h.status?.sessionExpiresAt, Fixture.now + 300)
    }

    @MainActor
    private static func testLockCancelsDictationButKeepsTheSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        let sessionID = h.core.sessionID
        h.clock.now += 20
        h.feed()
        h.core.deviceWillLock()
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expectEqual(h.status?.dictation?.error, .deviceLocked)
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)   // buffers are dropped again
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.status?.session, .active)
        TestSupport.expectEqual(h.status?.error, nil)
        TestSupport.expectEqual(h.core.sessionID, sessionID)
        TestSupport.expectEqual(h.capture.isRunning, true)
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.capture.restartCount, 0)
        // The cancelled dictation ended at the lock: idle from there.
        TestSupport.expectEqual(h.status?.sessionExpiresAt, h.clock.now + 300)
    }

    @MainActor
    private static func testLockCancelsTranscriptionButKeepsTheSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.transcriber.honorsCancellation = false   // a runtime that finishes anyway: the fence must drop it
        h.record(R)
        let sessionID = h.core.sessionID
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        _ = TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }
        h.core.deviceWillLock()
        TestSupport.expectEqual(h.status?.dictation?.phase, .cancelled)
        TestSupport.expectEqual(h.status?.dictation?.error, .deviceLocked)
        TestSupport.expectEqual(h.background.ended, 1)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.core.sessionID, sessionID)
        TestSupport.expectEqual(h.status?.error, nil)
        TestSupport.expectEqual(h.capture.isRunning, true)
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.capture.restartCount, 0)
        h.transcriber.complete(.success("late words"))
        _ = TestSupport.waitUntil(timeout: 0.2) { false }
        TestSupport.expectEqual(h.store.readResult(requestID: R), .absent)
        TestSupport.expectEqual(h.core.current?.phase, .cancelled)

        // After the unlock, the next dictation runs in the same session and capture.
        h.core.deviceDidUnlock()
        h.clock.now += 1
        h.record(S)
        TestSupport.expectEqual(h.core.sessionID, sessionID)
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.capture.restartCount, 0)
    }

    /// Locked in the background, ticking every minute: the session ends at `idleSince + duration`.
    @MainActor
    private static func testIdleExpiryEndsALockedSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        backgroundSession(h)
        h.clock.now += 30
        h.core.deviceWillLock()
        let expiresAt = Fixture.now + 300
        tick(h, until: expiresAt)
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.capture.isRunning, true)
        h.clock.now += 0.1
        h.core.tick()
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, nil)   // `.idleExpired` is not an error
        TestSupport.expectEqual(h.status?.sessionExpiresAt, nil)
        TestSupport.expectEqual(h.capture.isRunning, false)
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    /// A dictation finishing just before the lock restarts the countdown from its end, not from the
    /// session start or the lock.
    @MainActor
    private static func testCountdownRestartsFromTheLastDictation() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.userStartSession()
        h.clock.now += 200
        h.keepCaptureFresh()
        h.core.tick()
        h.record(R)
        h.clock.now += 20
        h.feed()
        h.writeIntent(.finish, R)
        h.core.reconcile(.intentSignal)
        h.completeTail()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.transcriber.pendingCount == 1 }, "not transcribing")
        h.clock.now += 1
        h.transcriber.complete(.success("words"))
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .completed }, "not completed")
        let finishedAt = h.clock.now
        h.clock.isForeground = false
        h.core.foregroundChanged()
        h.clock.now += 5
        h.core.deviceWillLock()
        TestSupport.expectEqual(h.core.sessionExpiresAt, finishedAt + 300)
        TestSupport.expectEqual(h.status?.sessionExpiresAt, finishedAt + 300)
        tick(h, until: finishedAt + 300)
        TestSupport.expectEqual(h.core.session, .active)
        h.clock.now += 0.1
        h.core.tick()
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.error, nil)
        TestSupport.expectEqual(h.capture.isRunning, false)
    }

    /// Past the deadline with no tick in between (a resume): the intent signal after the unlock finds the
    /// session expired, so the background request is not admitted into it.
    @MainActor
    private static func testExpiredSessionAdmitsNothingAfterUnlock() {
        let h = CoreHarness()
        defer { h.cleanup() }
        backgroundSession(h)
        h.core.deviceWillLock()
        h.clock.now = Fixture.now + 300 + 1
        h.core.deviceDidUnlock()
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.writeIntent(.record, S)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.status?.session, .inactive)
        TestSupport.expectEqual(h.status?.error, nil)
        TestSupport.expectEqual(h.capture.isRunning, false)
        TestSupport.expect(h.core.current?.phase != .starting && h.core.current?.phase != .recording, "admitted")
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
    }

    /// The bounce after the deadline with no tick in between: the expired session ends first, and the
    /// request starts a new one in the foreground.
    @MainActor
    private static func testBounceAfterTheDeadlineStartsANewSession() {
        let h = CoreHarness()
        defer { h.cleanup() }
        backgroundSession(h)
        let sessionID = h.core.sessionID
        h.core.deviceWillLock()
        h.clock.protectedDataAvailable = false
        h.clock.now = Fixture.now + 300 + 1
        h.clock.protectedDataAvailable = true
        h.writeIntent(.record, R)
        h.core.appWillEnterForeground()
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        h.deliver()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .recording }, "not recording")
        TestSupport.expectEqual(h.core.current?.requestID, R)
        TestSupport.expect(h.core.sessionID != nil && h.core.sessionID != sessionID, "admitted into the expired session")
        TestSupport.expectEqual(h.capture.startCount, 2)
    }

    /// An interruption, an engine that cannot be restarted and End session still end a locked session.
    @MainActor
    private static func testOtherEndReasonsStillEndALockedSession() {
        let endings: [(String, HostErrorCode?, @MainActor (CoreHarness) -> Void)] = [
            ("interruption", .interrupted, { h in h.core.captureInterrupted() }),
            ("engine failure", .audioSessionFailed, { h in
                h.capture.failRestart = true
                h.core.captureFailed(generation: h.capture.engineGeneration)
                h.clock.now += HostSessionPolicy.captureStallGrace + 0.001
                h.core.tick()
            }),
            ("End session", nil, { h in h.core.userEndSession() }),
        ]
        for (name, error, end) in endings {
            let h = CoreHarness()
            defer { h.cleanup() }
            backgroundSession(h)
            h.core.deviceWillLock()
            TestSupport.expectEqual(h.core.session, .active)
            end(h)
            TestSupport.expectEqual(h.status?.session, .inactive)
            TestSupport.expectEqual(h.status?.error, error)
            TestSupport.expect(!h.capture.isRunning, "\(name): capture still running")
        }
    }

    @MainActor
    private static func testNeverStartsASessionInTheBackground() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.clock.isForeground = false
        h.core.foregroundChanged()
        h.core.deviceWillLock()
        h.clock.now += 600
        h.core.tick()
        h.writeIntent(.record, R)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.capture.startCount, 0)
    }

    /// Locked in the background, then unlocked within the session length: the keyboard's next record
    /// intent is admitted into the same session, with no capture start or session restart.
    @MainActor
    private static func testUnlockAdmitsTheNextIntentWithoutARestart() {
        let h = CoreHarness()
        defer { h.cleanup() }
        backgroundSession(h)
        let sessionID = h.core.sessionID
        h.core.deviceWillLock()
        tick(h, until: h.clock.now + 240)   // shorter than the 5-minute session
        TestSupport.expectEqual(h.core.session, .active)
        h.core.deviceDidUnlock()   // protectedDataDidBecomeAvailable
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.writeIntent(.record, S)
        h.core.reconcile(.intentSignal)
        TestSupport.expectEqual(h.core.current?.requestID, S)
        h.deliver()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .recording }, "not recording")
        TestSupport.expectEqual(h.core.sessionID, sessionID)
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.capture.restartCount, 0)
    }
}

/// No dictation while locked (ARCHITECTURE.md, "Device lock"): `deviceWillLock` latches until
/// `deviceDidUnlock`, or until the `appWillEnterForeground` / `appDidBecomeActive` events with protected
/// data available. iOS posts the lock notification before files become inaccessible, so most tests keep
/// the intent file readable after it: the latch alone must refuse.
enum HostSessionLockLatchTests {
    static var tests: [TestCase] {
        [
            ("delayedIntentAfterLockIsRefused", isolated(testDelayedIntentAfterLockIsRefused)),
            ("latchHoldsAcrossPollingAndTicks", isolated(testLatchHoldsAcrossPollingAndTicks)),
            ("lockWindowTicksAndPollsKeepTheLatch", isolated(testLockWindowTicksAndPollsKeepTheLatch)),
            ("captureRecoveryWhileLockedActivatesNothing", isolated(testCaptureRecoveryWhileLockedActivatesNothing)),
            ("intentsAfterUnlockAreAdmitted", isolated(testIntentsAfterUnlockAreAdmitted)),
            ("unreadIntentGetsOnlyTheFreshnessCheck", isolated(testUnreadIntentGetsOnlyTheFreshnessCheck)),
            ("unreadablePollingWhileLockedThenUnlock", isolated(testUnreadablePollingWhileLockedThenUnlock)),
            ("bounceWhileInactive", isolated(testBounceWhileInactive)),
            ("bounceAfterAMissedUnlock", isolated(testBounceAfterAMissedUnlock)),
            ("lateUnlockNotificationStillAdmits", isolated(testLateUnlockNotificationStillAdmits)),
            ("bounceAfterTheSessionEndedWhileLocked", isolated(testBounceAfterTheSessionEndedWhileLocked)),
            ("activationWithDataUnavailableKeepsTheLatch",isolated(testActivationWithDataUnavailableKeepsTheLatch)),
            ("permissionCompletionWhileLockedStartsNothing", isolated(testPermissionCompletionWhileLockedStartsNothing)),
            ("pendingStartWhileLockedStartsNothing", isolated(testPendingStartWhileLockedStartsNothing)),
            ("lockBeforeLaunchPublishesNothing", isolated(testLockBeforeLaunchPublishesNothing)),
        ]
    }

    private static func isolated(_ body: @escaping @MainActor () -> Void) -> () -> Void {
        { MainActor.assumeIsolated { body() } }
    }

    private static let R = Fixture.requestID
    private static let S = Fixture.otherRequestID
    private static let T = UUID(uuidString: "00000000-0000-4000-8000-000000000004")!

    /// A session with Sorello in the background, then the lock notification.
    @MainActor
    private static func lockedBackgroundSession(_ h: CoreHarness) {
        h.core.userStartSession()
        h.clock.isForeground = false
        h.core.foregroundChanged()
        h.core.deviceWillLock()
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expect(h.core.isLocked, "latched")
    }

    @MainActor
    private static func expectNotRecording(_ h: CoreHarness, _ request: UUID, _ what: String) {
        TestSupport.expect(h.core.current?.phase != .recording && h.core.current?.phase != .starting,
                           "\(what): a dictation started while locked")
        TestSupport.expectEqual(h.buffer.recordingRequestID, nil)
        if h.core.current?.requestID == request {
            TestSupport.expectEqual(h.core.current?.phase, .failed)
            TestSupport.expectEqual(h.core.current?.error, .deviceLocked)
        }
    }

    @MainActor
    private static func expectRecording(_ h: CoreHarness, _ request: UUID, _ what: String) {
        h.deliver()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.core.current?.phase == .recording }, "\(what): not recording")
        TestSupport.expectEqual(h.core.current?.requestID, request)
    }

    /// A fresh record intent read after the lock callback, while the file is still readable, is refused
    /// with `.deviceLocked` and remembered, so it is never admitted later.
    @MainActor
    private static func testDelayedIntentAfterLockIsRefused() {
        let h = CoreHarness()
        defer { h.cleanup() }
        lockedBackgroundSession(h)
        h.clock.now += 1
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.writeIntent(.record, R)
        h.core.reconcile(.intentSignal)
        expectNotRecording(h, R, "intent signal")
        TestSupport.expectEqual(h.status?.dictation?.requestID, R)
        TestSupport.expectEqual(h.status?.dictation?.error, .deviceLocked)
        TestSupport.expect(h.core.knownRequestIDs.contains(R), "refused requests are known")
        h.core.deviceDidUnlock()
        h.core.reconcile(.intentSignal)   // still fresh, but refused for good
        expectNotRecording(h, R, "after unlock")
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    /// Polls and ticks never lift the latch: every intent issued within `lockWriteWindow` of the lock (all a
    /// keyboard can still write around it) is refused.
    @MainActor
    private static func testLatchHoldsAcrossPollingAndTicks() {
        let h = CoreHarness()
        defer { h.cleanup() }
        lockedBackgroundSession(h)
        for step in 0 ..< 30 {
            h.clock.now += HostSessionPolicy.lockWriteWindow / 40   // within the window
            h.keepCaptureFresh()
            try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
            let request = UUID(uuidString: String(format: "00000000-0000-4000-8000-0000000001%02d", step))!
            h.writeIntent(.record, request)
            h.core.tick()   // polls the intent every reconcileInterval
            expectNotRecording(h, request, "tick \(step)")
            h.core.reconcile(.poll)
            expectNotRecording(h, request, "poll \(step)")
        }
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    /// During the will-become-unavailable window UIKit still reports protected data as available: ticks,
    /// polls, intent signals and a background-state change never clear the latch, even with the app in front.
    @MainActor
    private static func testLockWindowTicksAndPollsKeepTheLatch() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.userStartSession()
        h.core.deviceWillLock()
        TestSupport.expect(h.clock.protectedDataAvailable && h.clock.isForeground, "the window")
        for step in 0 ..< 10 {
            h.clock.now += 1
            h.keepCaptureFresh()
            let request = UUID(uuidString: String(format: "00000000-0000-4000-8000-0000000002%02d", step))!
            h.writeIntent(.record, request)
            h.core.tick()
            h.core.reconcile(.poll)
            h.core.reconcile(.intentSignal)
            h.core.foregroundChanged()   // a derived state change is not an activation event
            TestSupport.expect(h.core.isLocked, "step \(step): the latch was cleared")
            expectNotRecording(h, request, "step \(step)")
        }
    }

    /// An engine failure recovered during the lock window, with the app still in front: the engine is rebuilt
    /// within the running audio session, which is never reactivated while locked.
    @MainActor
    private static func testCaptureRecoveryWhileLockedActivatesNothing() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.core.userStartSession()
        h.core.deviceWillLock()
        TestSupport.expect(h.clock.isForeground, "the window")
        h.core.captureFailed(generation: h.capture.engineGeneration)
        h.clock.now += HostSessionPolicy.captureStallGrace + 0.001
        h.core.tick()
        TestSupport.expectEqual(h.capture.restartCount, 1)
        TestSupport.expectEqual(h.capture.startCount, 1)
        TestSupport.expectEqual(h.core.session, .active)
    }

    /// After unlock, a new intent is admitted into the same session at once.
    @MainActor
    private static func testIntentsAfterUnlockAreAdmitted() {
        let h = CoreHarness()
        defer { h.cleanup() }
        lockedBackgroundSession(h)
        let sessionID = h.core.sessionID
        h.clock.now += 120
        h.keepCaptureFresh()
        h.core.tick()
        h.core.deviceDidUnlock()
        TestSupport.expect(!h.core.isLocked, "unlatched")
        h.clock.now += 1
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.writeIntent(.record, S)
        h.core.reconcile(.intentSignal)
        expectRecording(h, S, "after unlock")
        TestSupport.expectEqual(h.core.sessionID, sessionID)
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    /// An intent the host never read while locked (written just before the lock) gets only the normal
    /// freshness check after the unlock: there is no "issued before unlock" rule.
    @MainActor
    private static func testUnreadIntentGetsOnlyTheFreshnessCheck() {
        for (delay, admitted) in [(5.0, true), (DictationProtocol.pendingRecordTTL + 5, false)] {
            let h = CoreHarness()
            defer { h.cleanup() }
            h.core.userStartSession()
            h.clock.isForeground = false
            h.core.foregroundChanged()
            try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
            h.writeIntent(.record, R)   // never reconciled before the lock
            h.core.deviceWillLock()
            h.clock.protectedDataAvailable = false
            h.clock.now += delay
            h.clock.protectedDataAvailable = true
            h.core.deviceDidUnlock()
            h.clock.now += 1
            try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
            h.core.reconcile(.intentSignal)
            h.deliver()
            let recording = TestSupport.waitUntil(timeout: admitted ? 2 : 0.2) { h.core.current?.phase == .recording }
            TestSupport.expectEqual(recording, admitted)
            TestSupport.expectEqual(h.core.current?.requestID == R, admitted)
        }
    }

    /// While locked the intent file cannot be read (class A): polling sees nothing, so nothing is refused
    /// or remembered. After the unlock the same intent is admitted if it is still fresh.
    @MainActor
    private static func testUnreadablePollingWhileLockedThenUnlock() {
        let h = CoreHarness()
        defer { h.cleanup() }
        lockedBackgroundSession(h)
        h.clock.protectedDataAvailable = false
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.writeIntent(.record, R)
        let intentURL = h.store.intentURL
        try! FileManager.default.setAttributes([.posixPermissions: 0o000], ofItemAtPath: intentURL.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: intentURL.path) }
        TestSupport.expect(h.store.readIntent().value == nil, "the intent file is unreadable")
        for _ in 0 ..< 5 {
            h.clock.now += 2
            h.keepCaptureFresh()
            h.core.tick()
            h.core.reconcile(.poll)
        }
        expectNotRecording(h, R, "unreadable while locked")
        TestSupport.expect(!h.core.knownRequestIDs.contains(R), "never read, so not refused")
        try! FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: intentURL.path)
        h.clock.protectedDataAvailable = true
        h.core.deviceDidUnlock()
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.core.reconcile(.intentSignal)   // 10 s old: still fresh
        expectRecording(h, R, "after unlock")
    }

    /// The bounce after a lock whose unlock notification was missed while suspended, in this order:
    /// willEnterForeground while the app state still reads background, an intent reconciled while the app
    /// is inactive (before didBecomeActive), then didBecomeActive. The session survived the lock.
    @MainActor
    private static func testBounceWhileInactive() {
        let h = CoreHarness()
        defer { h.cleanup() }
        lockedBackgroundSession(h)
        let sessionID = h.core.sessionID
        h.clock.protectedDataAvailable = false
        h.clock.now += 120   // the unlock notification is never delivered
        h.clock.protectedDataAvailable = true
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.writeIntent(.record, R)
        h.clock.now += 1
        h.core.appWillEnterForeground()   // still reads background
        TestSupport.expect(!h.core.isLocked, "the event itself unlatched")
        h.clock.isForeground = true   // .inactive counts as foreground
        h.core.reconcile(.urlOpen)   // the bounce's URL, before didBecomeActive
        h.core.appDidBecomeActive()
        expectRecording(h, R, "bounce while inactive")
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.core.sessionID, sessionID)
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    /// A lock during a dictation, then an unlock whose notification never arrives: the plain bounce (the
    /// app comes forward and the activation reconciles) lifts the latch and admits the next request into
    /// the session that survived the lock.
    @MainActor
    private static func testBounceAfterAMissedUnlock() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.record(R)
        let sessionID = h.core.sessionID
        h.core.deviceWillLock()
        TestSupport.expectEqual(h.core.current?.error, .deviceLocked)
        TestSupport.expectEqual(h.core.session, .active)
        h.clock.isForeground = false
        h.core.foregroundChanged()
        h.clock.protectedDataAvailable = false
        h.clock.now += 120
        h.clock.protectedDataAvailable = true
        h.writeIntent(.record, S)
        h.core.appWillEnterForeground()
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        expectRecording(h, S, "bounce")
        TestSupport.expectEqual(h.core.sessionID, sessionID)
        TestSupport.expectEqual(h.capture.startCount, 1)
    }

    /// The unlock notification arrives on resume, after the keyboard wrote its intent.
    @MainActor
    private static func testLateUnlockNotificationStillAdmits() {
        let h = CoreHarness()
        defer { h.cleanup() }
        lockedBackgroundSession(h)
        h.clock.protectedDataAvailable = false
        h.clock.now += 120
        h.clock.protectedDataAvailable = true
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.writeIntent(.record, R)
        h.clock.now += 1
        h.core.deviceDidUnlock()   // delivered late, on resume
        h.core.reconcile(.intentSignal)
        expectRecording(h, R, "late notification")
    }

    /// The session idles out while locked, so iOS suspends the app, which misses the unlock. On resume
    /// UIKit still reports protected data as unavailable at both activation events and delivers the unlock
    /// notification after them. The bounce's record intent, issued long after the lock, proves the unlock:
    /// the first bounce starts a new session instead of being refused with `.deviceLocked`.
    @MainActor
    private static func testBounceAfterTheSessionEndedWhileLocked() {
        let h = CoreHarness()
        defer { h.cleanup() }
        lockedBackgroundSession(h)
        h.clock.protectedDataAvailable = false
        for _ in 0 ..< 10 where h.core.session == .active {
            h.clock.now += 60
            h.keepCaptureFresh()
            h.core.tick()
        }
        TestSupport.expectEqual(h.core.session, .inactive)
        TestSupport.expectEqual(h.capture.isRunning, false)
        h.clock.now += 600   // unlocked while suspended
        try! h.store.writePresence(Fixture.presence(seenAt: h.clock.now))
        h.writeIntent(.record, R)
        h.clock.now += 1
        h.core.appWillEnterForeground()
        h.clock.isForeground = true
        h.core.reconcile(.urlOpen)
        h.core.appDidBecomeActive()
        TestSupport.expect(!h.core.isLocked, "the intent lifted the stale latch")
        expectRecording(h, R, "first bounce")
        TestSupport.expectEqual(h.core.session, .active)
        TestSupport.expectEqual(h.capture.startCount, 2)
        h.clock.protectedDataAvailable = true
        h.core.deviceDidUnlock()   // the late notification changes nothing
        TestSupport.expectEqual(h.core.current?.requestID, R)
        TestSupport.expectEqual(h.core.current?.phase, .recording)
    }

    /// Arriving in front while protected data is unavailable keeps the latch.
    @MainActor
    private static func testActivationWithDataUnavailableKeepsTheLatch() {
        let h = CoreHarness()
        defer { h.cleanup() }
        lockedBackgroundSession(h)
        h.clock.protectedDataAvailable = false
        h.core.appWillEnterForeground()
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expect(h.core.isLocked, "still latched")
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        expectNotRecording(h, R, "activation while unavailable")
    }

    /// The microphone permission is answered after the lock: no capture starts.
    @MainActor
    private static func testPermissionCompletionWhileLockedStartsNothing() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.permission = .undetermined
        h.core.userStartSession()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.capture.hasPendingRequest }, "no permission prompt")
        h.core.deviceWillLock()
        h.capture.answer(true)
        _ = TestSupport.waitUntil(timeout: 0.3) { false }
        TestSupport.expectEqual(h.capture.startCount, 0)
        TestSupport.expect(h.core.session != .active, "no session while locked")
        h.core.tick()
        TestSupport.expectEqual(h.capture.startCount, 0)
    }

    /// A session start waiting for the foreground does not continue while locked, even when the app
    /// arrives in front with protected data still unavailable.
    @MainActor
    private static func testPendingStartWhileLockedStartsNothing() {
        let h = CoreHarness()
        defer { h.cleanup() }
        h.capture.permission = .undetermined
        h.core.userStartSession()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { h.capture.hasPendingRequest }, "no permission prompt")
        h.clock.isForeground = false
        h.core.foregroundChanged()
        h.capture.answer(true)   // answered elsewhere: the start waits for the foreground
        _ = TestSupport.waitUntil(timeout: 0.3) { false }
        TestSupport.expectEqual(h.capture.startCount, 0)
        h.core.deviceWillLock()
        h.clock.protectedDataAvailable = false
        h.core.appWillEnterForeground()
        h.clock.isForeground = true
        h.core.appDidBecomeActive()
        TestSupport.expectEqual(h.capture.startCount, 0)
        TestSupport.expect(h.core.session != .active, "no session while locked")
    }

    /// Locked at launch: latched, but nothing is published before run recovery.
    @MainActor
    private static func testLockBeforeLaunchPublishesNothing() {
        let h = CoreHarness(launch: false)
        defer { h.cleanup() }
        h.clock.protectedDataAvailable = false
        h.core.deviceWillLock()
        TestSupport.expectEqual(h.store.readStatus(), .absent)
        TestSupport.expect(h.core.isLocked, "latched")
        h.core.launch()
        h.writeIntent(.record, R)
        h.core.reconcile(.activation)
        expectNotRecording(h, R, "after launch while locked")
        TestSupport.expectEqual(h.capture.startCount, 0)
    }
}
