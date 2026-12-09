import Foundation

/// "Find strength"'s recorder (ARCHITECTURE.md, "Custom dictionary"): Done waits for the audio captured before it,
/// until that recording's tail is complete or its own timeout passes. Nothing left over from an earlier recording
/// (its timeout, its tail report, its engine restart) ends a later recording's wait or interrupts it.
enum VoiceSampleRecorderTests {
    static var tests: [TestCase] {
        [
            ("finishReturnsTheTailOnceItIsComplete", isolated(testFinishReturnsTheTailOnceItIsComplete)),
            ("tailTimeoutReturnsWhatArrived", isolated(testTailTimeoutReturnsWhatArrived)),
            ("staleTimeoutLeavesTheNextRecordingWaiting", isolated(testStaleTimeoutLeavesTheNextRecordingWaiting)),
            ("timeoutOfACancelledWaitLeavesTheNextRecordingWaiting",
             isolated(testTimeoutOfACancelledWaitLeavesTheNextRecordingWaiting)),
            ("staleTailReportLeavesTheNextRecordingWaiting", isolated(testStaleTailReportLeavesTheNextRecordingWaiting)),
            ("cancelDuringTheWaitReturnsNothing", isolated(testCancelDuringTheWaitReturnsNothing)),
            ("lateRestartFailureLeavesTheNextRecordingAlone", isolated(testLateRestartFailureLeavesTheNextRecordingAlone)),
            ("failedRestartInterrupts", isolated(testFailedRestartInterrupts)),
            ("earlierCapturesReportsChangeNothing", isolated(testEarlierCapturesReportsChangeNothing)),
            ("aReplacedStartFails", isolated(testAReplacedStartFails)),
        ]
    }

    private static func isolated(_ body: @escaping @MainActor () -> Void) -> () -> Void {
        { MainActor.assumeIsolated { body() } }
    }

    private static let spoken = [Float](repeating: 0.25, count: 1_600)
    private static let tail = [Float](repeating: 0.5, count: 800)

    // MARK: Tests

    @MainActor
    private static func testFinishReturnsTheTailOnceItIsComplete() {
        let h = Harness()
        let first = h.record()
        h.buffer.append(spoken)
        let finish = h.finish()
        TestSupport.expect(!h.settles(finish), "finish returned before the tail")
        h.buffer.append(tail)
        first.report(.event(.tailComplete(generation: h.buffer.generation)))
        TestSupport.expectEqual(h.result(finish), spoken + tail)
        TestSupport.expect(!first.isRunning, "the microphone still runs")
    }

    @MainActor
    private static func testTailTimeoutReturnsWhatArrived() {
        let h = Harness()
        h.record()
        h.buffer.append(spoken)
        let finish = h.finish()
        TestSupport.expectEqual(h.timeouts.last?.interval, VoiceSampleRecorder.tailTimeout)
        TestSupport.expect(!h.settles(finish), "finish returned before the timeout")
        h.timeouts.last?.fire()
        TestSupport.expectEqual(h.result(finish), spoken)
    }

    /// The first recording's tail arrived at once; its timeout, already due, fires during the second one's wait.
    @MainActor
    private static func testStaleTimeoutLeavesTheNextRecordingWaiting() {
        let h = Harness()
        let first = h.record()
        h.buffer.append(spoken)
        let firstFinish = h.finish()
        first.report(.event(.tailComplete(generation: h.buffer.generation)))
        TestSupport.expectEqual(h.result(firstFinish), spoken)
        let staleTimeout = h.timeouts.last!
        TestSupport.expect(staleTimeout.isCancelled, "a wait that ended left its timeout scheduled")

        let second = h.record()
        h.buffer.append(spoken)
        let secondFinish = h.finish()
        staleTimeout.fire()
        TestSupport.expect(!h.settles(secondFinish), "the first recording's timeout ended the second one's wait")
        h.buffer.append(tail)
        second.report(.event(.tailComplete(generation: h.buffer.generation)))
        TestSupport.expectEqual(h.result(secondFinish), spoken + tail)
    }

    /// The first recording's wait was cancelled (the sheet closed, or "Try another sentence").
    @MainActor
    private static func testTimeoutOfACancelledWaitLeavesTheNextRecordingWaiting() {
        let h = Harness()
        h.record()
        h.buffer.append(spoken)
        let firstFinish = h.finish()
        let staleTimeout = h.timeouts.last!
        h.recorder.cancel()
        TestSupport.expectEqual(h.result(firstFinish), nil)
        TestSupport.expect(staleTimeout.isCancelled, "a cancelled wait left its timeout scheduled")

        let second = h.record()
        h.buffer.append(spoken)
        let secondFinish = h.finish()
        staleTimeout.fire()
        TestSupport.expect(!h.settles(secondFinish), "the cancelled recording's timeout ended the second one's wait")
        h.buffer.append(tail)
        second.report(.event(.tailComplete(generation: h.buffer.generation)))
        TestSupport.expectEqual(h.result(secondFinish), spoken + tail)
    }

    @MainActor
    private static func testStaleTailReportLeavesTheNextRecordingWaiting() {
        let h = Harness()
        let first = h.record()
        let firstGeneration = h.buffer.generation
        h.recorder.cancel()

        let second = h.record()
        h.buffer.append(spoken)
        let finish = h.finish()
        first.report(.event(.tailComplete(generation: firstGeneration)))
        second.report(.event(.tailComplete(generation: firstGeneration)))
        TestSupport.expect(!h.settles(finish), "an earlier recording's tail report ended the wait")
        h.buffer.append(tail)
        second.report(.event(.tailComplete(generation: h.buffer.generation)))
        TestSupport.expectEqual(h.result(finish), spoken + tail)
    }

    @MainActor
    private static func testCancelDuringTheWaitReturnsNothing() {
        let h = Harness()
        let capture = h.record()
        h.buffer.append(spoken)
        let finish = h.finish()
        h.recorder.cancel()
        TestSupport.expectEqual(h.result(finish), nil)
        TestSupport.expect(!capture.isRunning, "the microphone still runs")
        // Its timeout, if it still fires, changes nothing.
        h.timeouts.last?.fire()
        TestSupport.expectEqual(h.interruptions, 0)
    }

    /// The first recording's engine failed and its restart reports after the second recording began.
    @MainActor
    private static func testLateRestartFailureLeavesTheNextRecordingAlone() {
        let h = Harness()
        let first = h.record()
        first.report(.engineFailed(generation: first.engineGeneration))
        TestSupport.expectEqual(first.heldRestarts.count, 1)
        h.recorder.cancel()

        let second = h.record()
        first.finishRestarts(running: false)
        TestSupport.expectEqual(h.interruptions, 0)
        h.buffer.append(spoken)
        let finish = h.finish()
        second.report(.event(.tailComplete(generation: h.buffer.generation)))
        TestSupport.expectEqual(h.result(finish), spoken)
    }

    @MainActor
    private static func testFailedRestartInterrupts() {
        let h = Harness()
        let capture = h.record()
        h.buffer.append(spoken)
        capture.report(.engineFailed(generation: capture.engineGeneration))
        capture.finishRestarts(running: false)
        TestSupport.expectEqual(h.interruptions, 1)
        TestSupport.expect(!capture.isRunning, "the microphone still runs")
        let finish = h.finish()
        TestSupport.expectEqual(h.result(finish), nil)
    }

    /// Every capture numbers its engines from 1, so only the sender tells an earlier capture's report apart.
    @MainActor
    private static func testEarlierCapturesReportsChangeNothing() {
        let h = Harness()
        let first = h.record()
        h.recorder.cancel()

        let second = h.record()
        TestSupport.expectEqual(first.engineGeneration, second.engineGeneration)
        first.report(.engineFailed(generation: first.engineGeneration))
        TestSupport.expectEqual(second.heldRestarts.count, 0)
        first.report(.inputLost)
        TestSupport.expectEqual(h.interruptions, 0)
        h.buffer.append(spoken)
        let finish = h.finish()
        second.report(.event(.tailComplete(generation: h.buffer.generation)))
        TestSupport.expectEqual(h.result(finish), spoken)
    }

    /// "Try another sentence" while the microphone was still starting: the first start fails even if its capture
    /// then reports running, and the new recording is left alone.
    @MainActor
    private static func testAReplacedStartFails() {
        let h = Harness()
        h.holdsStarts = true
        let firstStarted = h.start()
        TestSupport.expect(TestSupport.waitUntil(timeout: 5) { h.captures.first?.heldStart != nil }, "never started")
        let first = h.captures[0]
        h.holdsStarts = false

        let second = h.record()
        TestSupport.expectEqual(first.stopCount, 1)
        first.finishStart(running: true)
        TestSupport.expectEqual(h.result(firstStarted), false)
        TestSupport.expectEqual(h.interruptions, 0)
        h.buffer.append(spoken)
        let finish = h.finish()
        second.report(.event(.tailComplete(generation: h.buffer.generation)))
        TestSupport.expectEqual(h.result(finish), spoken)
    }

    // MARK: Harness

    /// A recorder over fake captures, whose timeouts fire only when the test fires them.
    @MainActor
    private final class Harness {
        private(set) var recorder: VoiceSampleRecorder!
        private(set) var buffer: DictationSampleBuffer!
        private(set) var captures: [Capture] = []
        private(set) var timeouts: [Timeout] = []
        private(set) var interruptions = 0
        /// The next captures hold their start's report until `finishStart`.
        var holdsStarts = false

        init() {
            recorder = VoiceSampleRecorder(
                makeCapture: { [unowned self] buffer, _, report in
                    self.buffer = buffer
                    let capture = Capture(report: report, holdsStart: holdsStarts)
                    captures.append(capture)
                    return capture
                },
                scheduleTimeout: { [unowned self] interval, body in
                    let timeout = Timeout(interval: interval, body: body)
                    timeouts.append(timeout)
                    return { timeout.isCancelled = true }
                })
            recorder.onInterrupted = { [unowned self] in interruptions += 1 }
        }

        /// Starts a recording and waits until it has begun.
        @discardableResult
        func record() -> Capture {
            TestSupport.expectEqual(result(start()), true)
            return captures.last!
        }

        /// Calls `start`; the outcome is whether it returned rather than threw.
        func start() -> Outcome<Bool> {
            let started = Outcome<Bool>()
            Task { @MainActor in
                do {
                    try await recorder.start(useBuiltInMicrophone: false)
                    started.set(true)
                } catch {
                    started.set(false)
                }
            }
            return started
        }

        /// Calls `finish()` and returns once it has returned or begun waiting for the tail (its timeout is scheduled).
        func finish(file: StaticString = #filePath, line: UInt = #line) -> Outcome<[Float]?> {
            let finished = Outcome<[Float]?>()
            let scheduled = timeouts.count
            Task { @MainActor in finished.set(await recorder.finish()) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { finished.value != nil || timeouts.count > scheduled },
                               "finish neither returned nor waited", file: file, line: line)
            return finished
        }

        /// Whether `outcome` arrives once the main queue has run what is ready.
        func settles<T>(_ outcome: Outcome<T>) -> Bool {
            TestSupport.waitUntil(timeout: 0.2) { outcome.value != nil }
        }

        func result<T>(_ outcome: Outcome<T>, file: StaticString = #filePath, line: UInt = #line) -> T {
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { outcome.value != nil }, "never returned",
                               file: file, line: line)
            return outcome.value!
        }
    }

    @MainActor
    private final class Outcome<T> {
        /// Nil until the call returns; then what it returned.
        private(set) var value: T?

        func set(_ returned: T) { value = .some(returned) }
    }

    @MainActor
    private final class Timeout {
        let interval: TimeInterval
        let body: @MainActor () -> Void
        var isCancelled = false

        init(interval: TimeInterval, body: @escaping @MainActor () -> Void) {
            self.interval = interval
            self.body = body
        }

        /// Runs the body whether or not it was cancelled, as a timer already due when it was cancelled might.
        func fire() { body() }
    }

    /// Starts at once unless told to hold the start; holds restart reports until `finishRestarts`. A stop makes held
    /// restart reports say false.
    @MainActor
    private final class Capture: HostCapture {
        let report: @MainActor @Sendable (VoiceSampleCaptureReport) -> Void
        private let holdsStart: Bool
        private(set) var isRunning = false
        private(set) var engineGeneration: UInt64 = 0
        private(set) var heldStart: CaptureCompletion?
        private(set) var heldRestarts: [CaptureCompletion] = []
        private(set) var stopCount = 0

        init(report: @escaping @MainActor @Sendable (VoiceSampleCaptureReport) -> Void, holdsStart: Bool) {
            self.report = report
            self.holdsStart = holdsStart
        }

        var permission: CapturePermission { .granted }
        func requestPermission() async -> Bool { true }
        var needsReconfiguration: Bool { false }
        var lastBufferAt: Date? { nil }
        func recordingBoundary() {}

        func start(completion: @escaping CaptureCompletion) {
            engineGeneration += 1
            guard !holdsStart else { return heldStart = completion }
            isRunning = true
            completion(true)
        }

        /// Reports the held start as given, whatever happened meanwhile.
        func finishStart(running: Bool) {
            isRunning = running
            heldStart?(running)
            heldStart = nil
        }

        func restart(completion: @escaping CaptureCompletion) {
            engineGeneration += 1
            heldRestarts.append(completion)
        }

        func reconfigure(completion: @escaping CaptureCompletion) { completion(false) }

        func stop() {
            isRunning = false
            stopCount += 1
        }

        func finishRestarts(running: Bool) {
            let held = heldRestarts
            heldRestarts = []
            for completion in held { completion(running && isRunning) }
        }
    }
}
