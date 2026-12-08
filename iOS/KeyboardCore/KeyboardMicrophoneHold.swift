#if SORELLO_KEYBOARD_DICTATION
import Foundation

/// Whether the keyboard holds the microphone before a tap (ARCHITECTURE.md, "In-keyboard dictation (experiment)",
/// Capture, Held microphone): with Bluetooth headphones, iOS records from them first and the switch to the iPhone takes
/// most of a second, so the keyboard makes it while it is up and records from the tap. Pure; judged at every pass.
enum KeyboardMicrophoneHold {
    struct Conditions: Equatable, Sendable {
        /// The keyboard is visible and not hiding.
        var visible: Bool
        /// A tap would dictate in the keyboard (`KeyboardDictationRoute.decide`).
        var tapDictatesInKeyboard: Bool
        /// The shared `useBuiltInMicrophone`.
        var useBuiltInMicrophone: Bool
        /// Bluetooth headphones are in the current route (`bluetoothHeadphones(in:)`).
        var bluetoothHeadphones: Bool
        /// A dictation's capture is open (it is starting or recording); one that transcribes does not count.
        var dictationCapturing: Bool
        /// Since a dictation's capture last closed, on a monotonic clock; nil if none has.
        var secondsSinceCaptureClosed: TimeInterval?
        /// A held capture reported something or was released on a memory warning since the keyboard appeared.
        var heldCaptureReported: Bool
        /// Another app plays audio (`AVAudioSession.isOtherAudioPlaying`): keeps a hold from opening, not one open.
        var otherAudioPlaying: Bool
        /// The hold is open.
        var holding: Bool
    }

    /// An output of the audio session's current route, mirrored from `AVAudioSession.Port`.
    enum Output: Equatable, Sendable {
        case bluetoothA2DP, bluetoothLE, bluetoothHFP, other
    }

    /// Whether to keep a warm standby web view (no microphone open) ahead of a tap (ARCHITECTURE.md, "In-keyboard
    /// dictation (experiment)", Capture, Warm standby). Pure; judged at every pass.
    struct StandbyConditions: Equatable, Sendable {
        /// The keyboard has appeared (`viewDidAppear`) and is not hiding.
        var visible: Bool
        /// A tap would dictate in the keyboard (`KeyboardDictationRoute.decide`).
        var tapDictatesInKeyboard: Bool
        /// An in-keyboard dictation is running (starting, recording or transcribing).
        var dictationRunning: Bool
        /// A Bluetooth microphone hold is open.
        var holding: Bool
        /// Standby failed, terminated or was released by a memory warning since the keyboard appeared.
        var standbyUnavailable: Bool
    }

    static func shouldWarmStandby(_ conditions: StandbyConditions) -> Bool {
        conditions.visible && conditions.tapDictatesInKeyboard && !conditions.dictationRunning
            && !conditions.holding && !conditions.standbyUnavailable
    }

    static func shouldHold(_ conditions: Conditions) -> Bool {
        conditions.visible && conditions.tapDictatesInKeyboard && conditions.useBuiltInMicrophone
            && conditions.bluetoothHeadphones && !conditions.dictationCapturing && !conditions.heldCaptureReported
            && (conditions.holding || !conditions.otherAudioPlaying)
            && (conditions.secondsSinceCaptureClosed.map { $0 >= reopenDelay } ?? true)
    }

    /// How long after a dictation's capture closes the hold waits: WebKit is still tearing it down, and music it
    /// interrupted may be resuming.
    static let reopenDelay: TimeInterval = 1

    static func bluetoothHeadphones(in outputs: [Output]) -> Bool {
        outputs.contains { $0 != .other }
    }

    /// How long headphones gone from the route still count: each switch to the iPhone's microphone sends the output
    /// through the iPhone's receiver for about a tenth of a second.
    static let headphonesGrace: TimeInterval = 1

    /// Bluetooth headphones as the hold sees them: present while in the route, and for `headphonesGrace` after.
    struct HeadphonesWatch: Equatable, Sendable {
        private var lastSeen: TimeInterval?

        /// Notes whether they are in the route at `now`, a monotonic clock, and says whether they count as present.
        mutating func observe(_ inRoute: Bool, at now: TimeInterval) -> Bool {
            if inRoute { lastSeen = now }
            return lastSeen.map { now - $0 < KeyboardMicrophoneHold.headphonesGrace } ?? false
        }

        /// The keyboard hid.
        mutating func reset() {
            lastSeen = nil
        }
    }
}
#endif
