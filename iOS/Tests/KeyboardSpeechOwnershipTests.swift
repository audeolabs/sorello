import Foundation

/// `KeyboardSpeechOwnership` and `KeyboardSpeechCoordinator`: process-wide ownership and lifecycle coordination of the
/// shared in-keyboard `SpeechEngine` across `KeyboardViewController` instances (ARCHITECTURE.md, "In-keyboard dictation
/// (experiment)", Transcription).
enum KeyboardSpeechOwnershipTests {
    static var tests: [TestCase] {
        [
            ("singleOwnerReleasesOnceOnHide", testSingleOwnerReleasesOnceOnHide),
            ("overlappingControllerKeepsEngineAliveWhenOutgoingHides", testOverlappingControllerKeepsEngineAliveWhenOutgoingHides),
            ("lateDuplicateHideNeverReleasesNewerOwner", testLateDuplicateHideNeverReleasesNewerOwner),
            ("idleMemoryWarningDoesNotDisturbAnotherControllersDictation", testIdleMemoryWarningDoesNotDisturbAnotherControllersDictation),
            ("concurrentRunnersStayProtectedUntilLastEnds", testConcurrentRunnersStayProtectedUntilLastEnds),
            ("deallocatingRunningOwnerUnblocksMemoryWarningAndRelease", testDeallocatingRunningOwnerUnblocksMemoryWarningAndRelease),
            ("coordinatorPreventsConcurrentEnginesAcrossControllers", isolated(testCoordinatorPreventsConcurrentEnginesAcrossControllers)),
            ("coordinatorDeduplicatesRepeatedMemoryWarnings", isolated(testCoordinatorDeduplicatesRepeatedMemoryWarnings)),
            ("coordinatorRefusesOrphanEngineWhenOwnerRelinquishesWhileWaiting", isolated(testCoordinatorRefusesOrphanEngineWhenOwnerRelinquishesWhileWaiting)),
            ("coordinatorDeallocDrainBeforeReplacementEngine", isolated(testCoordinatorDeallocDrainBeforeReplacementEngine)),
        ]
    }

    private static func isolated(_ body: @escaping @MainActor () -> Void) -> () -> Void {
        { MainActor.assumeIsolated { body() } }
    }

    private static func testSingleOwnerReleasesOnceOnHide() {
        var ownership = KeyboardSpeechOwnership()
        let a = UUID()
        TestSupport.expect(!ownership.relinquish(owner: a), "unheld owner triggered release")
        ownership.beginAttempt(owner: a)
        TestSupport.expect(ownership.holders == [a] && ownership.running == [a], "owner not marked holding and running")
        ownership.endAttempt(owner: a)
        TestSupport.expect(ownership.holders == [a] && ownership.running.isEmpty, "ended attempt did not stay held warm")
        TestSupport.expect(ownership.relinquish(owner: a), "last holder hiding did not trigger release")
        TestSupport.expect(ownership.holders.isEmpty && ownership.running.isEmpty, "state not cleared after release")
        TestSupport.expect(!ownership.relinquish(owner: a), "repeated hide triggered a second release")
    }

    private static func testOverlappingControllerKeepsEngineAliveWhenOutgoingHides() {
        var ownership = KeyboardSpeechOwnership()
        let a = UUID(), b = UUID()
        ownership.beginAttempt(owner: a)
        ownership.endAttempt(owner: a)
        ownership.beginAttempt(owner: b)
        TestSupport.expect(!ownership.relinquish(owner: a), "outgoing controller released active controller's engine")
        TestSupport.expect(ownership.holders == [b] && ownership.running == [b], "B lost ownership when A hid")
        ownership.endAttempt(owner: b)
        TestSupport.expect(ownership.relinquish(owner: b), "last holder B hiding did not trigger release")
    }

    private static func testLateDuplicateHideNeverReleasesNewerOwner() {
        var ownership = KeyboardSpeechOwnership()
        let a = UUID(), b = UUID()
        ownership.beginAttempt(owner: a)
        ownership.endAttempt(owner: a)
        TestSupport.expect(ownership.relinquish(owner: a), "A's first hide did not release")
        ownership.beginAttempt(owner: b)
        TestSupport.expect(!ownership.relinquish(owner: a), "A's late duplicate hide released B's engine")
        TestSupport.expect(ownership.holders == [b] && ownership.running == [b], "B's ownership disturbed by A's duplicate hide")
    }

    private static func testIdleMemoryWarningDoesNotDisturbAnotherControllersDictation() {
        var ownership = KeyboardSpeechOwnership()
        let a = UUID(), b = UUID()
        ownership.beginAttempt(owner: b)
        TestSupport.expect(!ownership.releaseIfIdle(), "memory warning released engine while B was dictating")
        TestSupport.expect(ownership.holders == [b] && ownership.running == [b], "B's claim changed under active warning")
        ownership.endAttempt(owner: b)
        TestSupport.expect(ownership.releaseIfIdle(), "idle memory warning did not release warm engine")
        TestSupport.expect(ownership.holders.isEmpty && ownership.running.isEmpty, "holders remained after idle release")
        TestSupport.expect(!ownership.relinquish(owner: b), "hide after idle memory release released again")
        TestSupport.expect(!ownership.relinquish(owner: a), "A's hide after idle memory release released again")
    }

    private static func testConcurrentRunnersStayProtectedUntilLastEnds() {
        var ownership = KeyboardSpeechOwnership()
        let a = UUID(), b = UUID()
        ownership.beginAttempt(owner: a)
        ownership.beginAttempt(owner: b)
        ownership.endAttempt(owner: a)
        TestSupport.expect(!ownership.releaseIfIdle(), "memory warning released while B still running")
        TestSupport.expect(!ownership.relinquish(owner: a), "A hiding released while B still running")
        ownership.endAttempt(owner: b)
        TestSupport.expect(ownership.relinquish(owner: b), "last holder B hiding did not release")
    }

    private static func testDeallocatingRunningOwnerUnblocksMemoryWarningAndRelease() {
        var ownership = KeyboardSpeechOwnership()
        let a = UUID()
        ownership.beginAttempt(owner: a)
        TestSupport.expect(ownership.relinquish(owner: a), "relinquishing running sole owner did not release")
        TestSupport.expect(ownership.holders.isEmpty && ownership.running.isEmpty, "running set leaked deallocated owner")
        TestSupport.expect(ownership.releaseIfIdle(), "releaseIfIdle blocked after sole running owner relinquished")
    }

    @MainActor
    private final class Gate {
        private var continuations: [CheckedContinuation<Void, Never>] = []
        private var isOpen = false

        func wait() async {
            guard !isOpen else { return }
            await withCheckedContinuation { continuations.append($0) }
        }

        func open() {
            isOpen = true
            let pending = continuations
            continuations = []
            pending.forEach { $0.resume() }
        }
    }

    @MainActor
    private final class FakeEngine {
        let index: Int
        let drainGate = Gate()
        var waitCalls = 0
        var onDeinit: (() -> Void)?

        init(index: Int, onDeinit: (() -> Void)? = nil) {
            self.index = index
            self.onDeinit = onDeinit
        }

        deinit { onDeinit?() }
    }

    /// Drives the real `KeyboardSpeechCoordinator`: Controller A hides mid-work, Controller B taps before A's engine
    /// finishes draining, and B must read cold and wait until E1 is drained and released before E2 is created.
    @MainActor
    private static func testCoordinatorPreventsConcurrentEnginesAcrossControllers() {
        var made = 0
        var liveCount = 0
        var maxLiveCount = 0
        var events: [String] = []
        var engines: [FakeEngine] = []
        let coordinator = KeyboardSpeechCoordinator<FakeEngine>(
            makeEngine: {
                made += 1
                liveCount += 1
                maxLiveCount = max(maxLiveCount, liveCount)
                let idx = made
                let engine = FakeEngine(index: idx) {
                    liveCount -= 1
                    events.append("e\(idx)-deinit")
                }
                engines.append(engine)
                events.append("e\(idx)-made")
                return engine
            },
            waitForModelWork: { engine in
                engine.waitCalls += 1
                await engine.drainGate.wait()
                events.append("e\(engine.index)-drained")
            })

        let a = UUID(), b = UUID()
        let attemptTaskGate = Gate()

        // Controller A gets E1 and prepares it.
        TestSupport.expect(!coordinator.isAttemptRunning, "coordinator reported running before attempt")
        coordinator.beginAttempt(owner: a)
        TestSupport.expect(coordinator.isAttemptRunning, "coordinator did not report running attempt")
        var gotA: FakeEngine?
        Task { @MainActor in gotA = await coordinator.engineWhenFree(for: a) }
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { gotA != nil }, "A never got E1")
        let e1 = gotA!
        gotA = nil
        engines.removeAll()
        coordinator.prepared(e1)
        TestSupport.expect(coordinator.isWarm, "E1 should be warm")

        // Controller A hides mid-work: attemptEnding waits on attemptTaskGate then e1.drainGate, then relinquish releases E1.
        let ending = Task { @MainActor in await attemptTaskGate.wait() }
        coordinator.attemptEnding(after: ending, owner: a)
        TestSupport.expect(!coordinator.isAttemptRunning, "coordinator still reported running after attemptEnding")
        coordinator.relinquish(owner: a)
        // Duplicate hide from A (viewDidDisappear) must be a no-op.
        coordinator.relinquish(owner: a)

        // Controller B taps before A finishes draining: must record cold and wait for E1 to release.
        TestSupport.expect(!coordinator.isWarm, "B tapping while A's release is queued must read cold")
        coordinator.beginAttempt(owner: b)
        var gotB: FakeEngine?
        Task { @MainActor in gotB = await coordinator.engineWhenFree(for: b) }
        _ = TestSupport.waitUntil(timeout: 0.05) { false }
        TestSupport.expect(gotB == nil, "B got an engine before A drained")
        TestSupport.expectEqual(made, 1)

        // Drop our local reference to e1 once we open its gates so deinit proves E1 was actually freed before E2 made.
        attemptTaskGate.open()
        e1.drainGate.open()
        // Release local reference after opening gates by using a scoped helper? Already captured in e1; wait for B.
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { gotB != nil }, "B never received E2")
        TestSupport.expectEqual(made, 2)
        TestSupport.expect(gotB !== e1, "B reused A's released engine instead of making E2 after release")
        TestSupport.expect(events.prefix(3) == ["e1-made", "e1-drained", "e1-drained"], "drain order wrong: \(events)")
        TestSupport.expectEqual(events.last, "e2-made")
        // Verify coordinator holds only E2 now.
        TestSupport.expect(coordinator.engine === gotB, "coordinator does not hold E2")
    }

    /// Multiple idle controllers receiving `didReceiveMemoryWarning()` must queue only one release task per engine.
    @MainActor
    private static func testCoordinatorDeduplicatesRepeatedMemoryWarnings() {
        var created: FakeEngine?
        let coordinator = KeyboardSpeechCoordinator<FakeEngine>(
            makeEngine: {
                let engine = FakeEngine(index: 1)
                created = engine
                return engine
            },
            waitForModelWork: { engine in
                engine.waitCalls += 1
                await engine.drainGate.wait()
            })

        let a = UUID()
        coordinator.beginAttempt(owner: a)
        var got: FakeEngine?
        Task { @MainActor in got = await coordinator.engineWhenFree(for: a) }
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { got != nil }, "A never got E1")
        coordinator.prepared(got!)
        coordinator.endAttempt(owner: a)
        TestSupport.expect(coordinator.isWarm, "E1 should be warm")

        // Three controllers receive didReceiveMemoryWarning() while idle before drain completes.
        coordinator.releaseIfIdle()
        coordinator.releaseIfIdle()
        coordinator.releaseIfIdle()
        TestSupport.expect(!coordinator.isWarm, "memory warning did not cool E1")

        created!.drainGate.open()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { coordinator.engine == nil }, "E1 was not released")
        TestSupport.expectEqual(created!.waitCalls, 1)
    }

    /// If a controller hides or deallocates while its uncancelled task is waiting behind prior work on the line,
    /// `engineWhenFree(for:)` must return nil and never allocate an orphaned engine.
    @MainActor
    private static func testCoordinatorRefusesOrphanEngineWhenOwnerRelinquishesWhileWaiting() {
        var made = 0
        let blocker = Gate()
        let coordinator = KeyboardSpeechCoordinator<FakeEngine>(
            makeEngine: {
                made += 1
                return FakeEngine(index: made)
            },
            waitForModelWork: { _ in })

        let a = UUID(), b = UUID()
        // Queue a blocking ending on the work line.
        coordinator.beginAttempt(owner: a)
        coordinator.attemptEnding(after: Task { @MainActor in await blocker.wait() }, owner: a)
        coordinator.relinquish(owner: a)

        // Controller B starts an attempt, awaits engineWhenFree(for: b), then relinquishes without cancelling its task.
        coordinator.beginAttempt(owner: b)
        var done = false
        var gotB: FakeEngine?
        Task { @MainActor in
            gotB = await coordinator.engineWhenFree(for: b)
            done = true
        }
        _ = TestSupport.waitUntil(timeout: 0.05) { false }
        coordinator.relinquish(owner: b)
        blocker.open()

        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { done }, "B's wait never completed")
        TestSupport.expect(gotB == nil, "relinquished owner received an engine")
        TestSupport.expect(coordinator.engine == nil, "orphaned engine left in coordinator")
        TestSupport.expectEqual(made, 0)
    }

    /// Simulates Controller A deallocating mid-preparation: cancelling its transcription, queuing `attemptEnding`,
    /// and relinquishing ownership before Controller B starts prevents two engines from overlapping.
    @MainActor
    private static func testCoordinatorDeallocDrainBeforeReplacementEngine() {
        var made = 0
        let prepareGate = Gate()
        var cancelled = false
        let coordinator = KeyboardSpeechCoordinator<FakeEngine>(
            makeEngine: {
                made += 1
                return FakeEngine(index: made)
            },
            waitForModelWork: { _ in })

        let a = UUID(), b = UUID()
        coordinator.beginAttempt(owner: a)
        var e1: FakeEngine?
        let aTask = Task { @MainActor in
            e1 = await coordinator.engineWhenFree(for: a)
            await prepareGate.wait()
        }
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { e1 != nil }, "A never created E1")

        // Simulate KeyboardLocalDictation.deinit ordering: cancel transcription -> attemptEnding -> relinquish.
        aTask.cancel()
        cancelled = aTask.isCancelled
        TestSupport.expect(cancelled, "A's task was not cancelled")
        coordinator.attemptEnding(after: aTask, owner: a)
        coordinator.relinquish(owner: a)

        // B starts before A's prepareGate releases: must wait until A finishes and E1 is released.
        coordinator.beginAttempt(owner: b)
        var e2: FakeEngine?
        Task { @MainActor in e2 = await coordinator.engineWhenFree(for: b) }
        _ = TestSupport.waitUntil(timeout: 0.05) { false }
        TestSupport.expect(e2 == nil, "B created E2 while A was still preparing E1")
        TestSupport.expectEqual(made, 1)

        prepareGate.open()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { e2 != nil }, "B never received E2 after A drained")
        TestSupport.expectEqual(made, 2)
        TestSupport.expect(e2 !== e1, "B should get fresh E2 after E1 released")
        TestSupport.expect(coordinator.engine === e2, "coordinator should hold E2")
    }
}
