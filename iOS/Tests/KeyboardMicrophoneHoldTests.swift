import Foundation

/// `KeyboardMicrophoneHold` (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Capture, Held microphone).
enum KeyboardMicrophoneHoldTests {
    static var tests: [TestCase] {
        [
            ("holdsWhenEverythingHolds", testHoldsWhenEverythingHolds),
            ("everyConditionIsNeeded", testEveryConditionIsNeeded),
            ("onlyBluetoothOutputsAreHeadphones", testOnlyBluetoothOutputsAreHeadphones),
            ("headphonesStayForTheGrace", testHeadphonesStayForTheGrace),
            ("otherAudioKeepsAHoldFromOpeningOnly", testOtherAudioKeepsAHoldFromOpeningOnly),
            ("aClosedCaptureKeepsTheHoldOffForTheDelay", testAClosedCaptureKeepsTheHoldOffForTheDelay),
            ("warmsStandbyWhenNotHolding", testWarmsStandbyWhenNotHolding),
            ("memoryWarningSuppressesOpenHoldAndStandby", testMemoryWarningSuppressesOpenHoldAndStandby),
        ]
    }

    private static let good = KeyboardMicrophoneHold.Conditions(
        visible: true, tapDictatesInKeyboard: true, useBuiltInMicrophone: true, bluetoothHeadphones: true,
        dictationCapturing: false, secondsSinceCaptureClosed: nil, heldCaptureReported: false, otherAudioPlaying: false,
        holding: false)

    private static func testHoldsWhenEverythingHolds() {
        TestSupport.expect(KeyboardMicrophoneHold.shouldHold(good), "the keyboard does not hold the microphone")
    }

    private static func testEveryConditionIsNeeded() {
        let changes: [(String, (inout KeyboardMicrophoneHold.Conditions) -> Void)] = [
            ("hidden or hiding", { $0.visible = false }),
            ("a tap that goes to the host", { $0.tapDictatesInKeyboard = false }),
            ("\"Use iPhone microphone\" off", { $0.useBuiltInMicrophone = false }),
            ("no Bluetooth headphones", { $0.bluetoothHeadphones = false }),
            ("a dictation's capture open", { $0.dictationCapturing = true }),
            ("a held capture that reported since the keyboard appeared", { $0.heldCaptureReported = true }),
        ]
        for (name, change) in changes {
            var conditions = good
            change(&conditions)
            TestSupport.expect(!KeyboardMicrophoneHold.shouldHold(conditions), "the keyboard holds the microphone with \(name)")
        }
    }

    private static func testOnlyBluetoothOutputsAreHeadphones() {
        for output in [KeyboardMicrophoneHold.Output.bluetoothA2DP, .bluetoothLE, .bluetoothHFP] {
            TestSupport.expect(KeyboardMicrophoneHold.bluetoothHeadphones(in: [output]), "\(output) is not headphones")
            TestSupport.expect(KeyboardMicrophoneHold.bluetoothHeadphones(in: [.other, output]),
                               "\(output) beside another output is not headphones")
        }
        TestSupport.expect(!KeyboardMicrophoneHold.bluetoothHeadphones(in: []), "no output is headphones")
        TestSupport.expect(!KeyboardMicrophoneHold.bluetoothHeadphones(in: [.other]), "the speaker or a wire is headphones")
    }

    /// Music or a podcast playing as the keyboard appears: holding would pause it or drop it to call quality just for
    /// typing, so no hold opens. A hold already open stays, since its own WebKit audio may count as another app's.
    private static func testOtherAudioKeepsAHoldFromOpeningOnly() {
        var playing = good
        playing.otherAudioPlaying = true
        TestSupport.expect(!KeyboardMicrophoneHold.shouldHold(playing), "a hold opens while another app plays audio")
        playing.holding = true
        TestSupport.expect(KeyboardMicrophoneHold.shouldHold(playing), "an open hold lets go when other audio plays")
        var held = good
        held.holding = true
        TestSupport.expect(KeyboardMicrophoneHold.shouldHold(held), "an open hold lets go")
        // Every other condition still ends an open hold.
        held.bluetoothHeadphones = false
        TestSupport.expect(!KeyboardMicrophoneHold.shouldHold(held), "an open hold stays without headphones")
    }

    /// Right after a dictation's capture closes, WebKit is still tearing it down and music it interrupted may be
    /// resuming: the hold waits `reopenDelay`.
    private static func testAClosedCaptureKeepsTheHoldOffForTheDelay() {
        TestSupport.expectEqual(KeyboardMicrophoneHold.reopenDelay, 1)
        var conditions = good
        for (seconds, holds) in [(0.0, false), (0.5, false), (0.99, false), (1.0, true), (30.0, true)] {
            conditions.secondsSinceCaptureClosed = seconds
            TestSupport.expectEqual(KeyboardMicrophoneHold.shouldHold(conditions), holds)
        }
    }

    /// Each switch to the iPhone's microphone sends the output through the receiver for about a tenth of a second; the
    /// hold must not let go for that.
    private static func testHeadphonesStayForTheGrace() {
        TestSupport.expectEqual(KeyboardMicrophoneHold.headphonesGrace, 1)
        var watch = KeyboardMicrophoneHold.HeadphonesWatch()
        TestSupport.expect(!watch.observe(false, at: 10), "headphones never seen are present")
        TestSupport.expect(watch.observe(true, at: 10), "headphones in the route are not present")
        TestSupport.expect(watch.observe(false, at: 10.1), "headphones gone for a tenth of a second are not present")
        TestSupport.expect(watch.observe(false, at: 10.99), "headphones gone for under the grace are not present")
        TestSupport.expect(!watch.observe(false, at: 11), "headphones gone for the grace are present")
        // Back in the route, the grace counts from their last sighting.
        TestSupport.expect(watch.observe(true, at: 20), "headphones back in the route are not present")
        TestSupport.expect(watch.observe(true, at: 25), "headphones in the route are not present")
        TestSupport.expect(watch.observe(false, at: 25.5), "headphones gone for half a second are not present")
        TestSupport.expect(!watch.observe(false, at: 26.2), "headphones gone past the grace are present")
        // The keyboard hiding forgets them.
        _ = watch.observe(true, at: 30)
        watch.reset()
        TestSupport.expect(!watch.observe(false, at: 30.1), "headphones seen before the keyboard hid are present")
    }

    private static func testWarmsStandbyWhenNotHolding() {
        let warm = KeyboardMicrophoneHold.StandbyConditions(
            visible: true, tapDictatesInKeyboard: true, dictationRunning: false, holding: false, standbyUnavailable: false)
        TestSupport.expect(KeyboardMicrophoneHold.shouldWarmStandby(warm), "the keyboard does not warm standby")
        let changes: [(String, (inout KeyboardMicrophoneHold.StandbyConditions) -> Void)] = [
            ("hidden or hiding", { $0.visible = false }),
            ("a tap that goes to the host", { $0.tapDictatesInKeyboard = false }),
            ("a dictation running (capturing or transcribing)", { $0.dictationRunning = true }),
            ("a Bluetooth hold open", { $0.holding = true }),
            ("standby unavailable", { $0.standbyUnavailable = true }),
        ]
        for (name, change) in changes {
            var conditions = warm
            change(&conditions)
            TestSupport.expect(!KeyboardMicrophoneHold.shouldWarmStandby(conditions),
                               "the keyboard warms standby with \(name)")
        }
    }

    private static func testMemoryWarningSuppressesOpenHoldAndStandby() {
        var openHold = good
        openHold.holding = true
        TestSupport.expect(KeyboardMicrophoneHold.shouldHold(openHold), "open hold should stay before warning")
        // On a memory warning, both heldCaptureReported and standbyUnavailable are set until next appearance.
        openHold.heldCaptureReported = true
        TestSupport.expect(!KeyboardMicrophoneHold.shouldHold(openHold),
                           "memory warning must release even an already-open Bluetooth hold")
        let standbyAfterWarning = KeyboardMicrophoneHold.StandbyConditions(
            visible: true, tapDictatesInKeyboard: true, dictationRunning: false, holding: false, standbyUnavailable: true)
        TestSupport.expect(!KeyboardMicrophoneHold.shouldWarmStandby(standbyAfterWarning),
                           "memory warning must keep standby off even after hold is released")
    }
}
