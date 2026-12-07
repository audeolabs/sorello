import Foundation

enum TouchRateTests {
    static var tests: [TestCase] {
        [
            ("sixtyHertzIsTheReference", testSixtyHertzIsTheReference),
            ("oneTwentyHertzDoublesTheStep", testOneTwentyHertzDoublesTheStep),
            ("defaultUntilMeasured", testDefaultUntilMeasured),
            ("robustToPausesAndDroppedFrames", testRobustToPausesAndDroppedFrames),
            ("clampedToTheRange", testClampedToTheRange),
            ("noIntervalSpansGestures", testNoIntervalSpansGestures),
            ("runningMedianFollowsAChange", testRunningMedianFollowsAChange),
            ("cachedMedianMatchesSortedIntervalsAtEveryStep", testCachedMedianMatchesSortedIntervalsAtEveryStep),
        ]
    }

    private static func close(_ actual: Double?, _ expected: Double, _ what: String,
                              file: StaticString = #filePath, line: UInt = #line) {
        TestSupport.expect(actual.map { abs($0 - expected) < 1e-6 } ?? false,
                           "\(what): expected \(expected), got \(String(describing: actual))", file: file, line: line)
    }

    private static func events(_ estimator: inout TouchRateEstimator, every interval: TimeInterval, count: Int,
                               from start: TimeInterval = 10) {
        for index in 0 ..< count { estimator.record(start + Double(index) * interval) }
    }

    private static func testSixtyHertzIsTheReference() {
        // Device calibration: touches at 60 Hz (median 16.67 ms) are the steps the curve was measured with.
        var estimator = TouchRateEstimator()
        events(&estimator, every: 1.0 / 60, count: 20)
        close(estimator.touchRate, 60, "rate")
        close(estimator.eventStepScale, 1, "scale")
    }

    private static func testOneTwentyHertzDoublesTheStep() {
        var estimator = TouchRateEstimator()
        events(&estimator, every: 1.0 / 120, count: 20)
        close(estimator.touchRate, 120, "rate")
        close(estimator.eventStepScale, 2, "scale")
    }

    private static func testDefaultUntilMeasured() {
        var estimator = TouchRateEstimator()
        TestSupport.expectEqual(estimator.eventStepScale, 1)
        TestSupport.expectEqual(estimator.touchRate, nil)
        events(&estimator, every: 1.0 / 120, count: TouchRateEstimator.minimumSamples)
        // Four intervals: not yet enough.
        TestSupport.expectEqual(estimator.eventStepScale, 1)
        estimator.record(10 + Double(TouchRateEstimator.minimumSamples) / 120)
        close(estimator.eventStepScale, 2, "scale")
    }

    private static func testRobustToPausesAndDroppedFrames() {
        // A resting finger (no events for a while) and a few dropped frames do not move the median.
        var estimator = TouchRateEstimator()
        var time = 10.0
        for index in 0 ..< 30 {
            time += index == 10 ? 0.5 : (index % 7 == 0 ? 2.0 / 120 : 1.0 / 120)
            estimator.record(time)
        }
        close(estimator.eventStepScale, 2, "scale")
        TestSupport.expect(estimator.intervals.allSatisfy { TouchRateEstimator.plausibleIntervals.contains($0) },
                           "a pause counted as an interval")
    }

    private static func testClampedToTheRange() {
        var fast = TouchRateEstimator()
        events(&fast, every: 1.0 / 240, count: 20)
        close(fast.eventStepScale, 2.5, "fast")
        var slow = TouchRateEstimator()
        events(&slow, every: 1.0 / 25, count: 20)
        close(slow.eventStepScale, 0.5, "slow")
    }

    private static func testNoIntervalSpansGestures() {
        var estimator = TouchRateEstimator()
        events(&estimator, every: 1.0 / 60, count: 3, from: 10)
        estimator.beginGesture()
        events(&estimator, every: 1.0 / 60, count: 3, from: 10.03)
        TestSupport.expectEqual(estimator.intervals.count, 4)
    }

    private static func testRunningMedianFollowsAChange() {
        // A host that switches to 120 Hz: once most recent intervals are 120 Hz, so is the scale.
        var estimator = TouchRateEstimator()
        events(&estimator, every: 1.0 / 60, count: 32, from: 10)
        close(estimator.eventStepScale, 1, "before")
        estimator.beginGesture()
        events(&estimator, every: 1.0 / 120, count: 20, from: 20)
        close(estimator.eventStepScale, 2, "after")
        TestSupport.expectEqual(estimator.intervals.count, TouchRateEstimator.capacity)
    }

    private static func testCachedMedianMatchesSortedIntervalsAtEveryStep() {
        var estimator = TouchRateEstimator()
        var t = 100.0
        let deltas: [TimeInterval] = [
            0.008, 0.016, 0.008, 0.012, 0.004, 0.025, 0.008, 0.008, 0.5, 0.001, 0.016, 0.008333, 0.011, 0.019, 0.008333,
        ]
        for step in 0 ..< 100 {
            t += deltas[step % deltas.count]
            estimator.record(t)
            let expected: TimeInterval?
            if estimator.intervals.count >= TouchRateEstimator.minimumSamples {
                let sorted = estimator.intervals.sorted()
                let mid = sorted.count / 2
                expected = sorted.count.isMultiple(of: 2) ? (sorted[mid - 1] + sorted[mid]) / 2 : sorted[mid]
            } else {
                expected = nil
            }
            TestSupport.expect(estimator.medianInterval == expected, "step \(step): \(String(describing: estimator.medianInterval)) vs \(String(describing: expected))")
        }
    }
}
