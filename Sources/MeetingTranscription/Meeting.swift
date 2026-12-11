import Foundation

// A meeting's values (ARCHITECTURE.md, section 15): who spoke, the lines, why a meeting is not being heard, and the
// state `MeetingState.reduce` changes.

/// Who said a line: the microphone is "me", what the Mac plays is "them".
public enum MeetingSpeaker: String, Sendable, CaseIterable, Codable {
    case me, them
}

/// One turn of a meeting, as the transcript shows it.
public struct MeetingLine: Equatable, Sendable, Identifiable {
    /// Its turn's id. Ids only grow.
    public let id: UInt64
    public let speaker: MeetingSpeaker
    /// Seconds since the meeting began.
    public let start: TimeInterval
    /// What was said, after the text rules; nil while the turn is being heard or transcribed. Never empty.
    public var text: String?

    public init(id: UInt64, speaker: MeetingSpeaker, start: TimeInterval, text: String?) {
        self.id = id
        self.speaker = speaker
        self.start = start
        self.text = text
    }
}

/// What keeps a meeting from being transcribed.
public enum MeetingBlock: Equatable, Sendable, CaseIterable {
    /// Screen & System Audio Recording is not granted.
    case screenRecording
    /// The microphone is not granted.
    case microphone
    /// The speech model has not been downloaded.
    case modelMissing
    /// No build of the speech model fits this Mac.
    case noModelForThisMac
    /// The speech model could not be loaded.
    case modelUnavailable
}

/// Whether a meeting can start, as the app judges it when Start is pressed.
public enum MeetingReadiness: Equatable, Sendable {
    case ready
    case blocked(MeetingBlock)
}

/// The one line the screen shows about why a meeting is not being heard. It stays until the next Start or Clear.
public enum MeetingNotice: Equatable, Sendable {
    /// It could not start, or the engine turned out to have no model while it was heard.
    case blocked(MeetingBlock)
    /// The capture failed to start.
    case couldNotStart
    /// The capture stopped by itself.
    case interrupted
    /// The session was locked or switched away, or the Mac is going to sleep.
    case systemInterrupted
    /// It listened for `MeetingLimits.longest`.
    case reachedLimit
}

/// One transcript, from the first capture that starts it until Clear. Stop and Resume carry on in the same meeting.
public struct Meeting: Equatable, Sendable {
    /// When its first capture started.
    public let began: Date
    /// Ordered by `start`, then by `id`.
    public internal(set) var lines: [MeetingLine]

    /// True only until another turn contributes text.
    public internal(set) var isSaved = false

    /// The monotonic time `start` counts from: the first capture's start.
    var zero: TimeInterval
    /// Each capture's start, by attempt, as seconds after `zero`.
    var offsets: [UInt64: TimeInterval]
    /// The captures that started and have not yet ended.
    var ending: Set<UInt64>
}

/// All of a meeting's state. It changes only in `reduce`.
public struct MeetingState: Equatable, Sendable {
    /// Whether the meeting is being heard. Each Start is a new attempt, numbered; numbers only grow.
    public enum Capture: Equatable, Sendable {
        case idle
        /// Readiness is being checked or the capture is starting, for this attempt.
        case starting(UInt64)
        /// This attempt's capture is being heard.
        case live(UInt64)
    }

    /// `.idle` at first.
    public internal(set) var capture: Capture = .idle
    /// Nil until a capture starts, and again after Clear, or once every capture has ended with no line.
    public internal(set) var meeting: Meeting?
    public internal(set) var notice: MeetingNotice?

    /// After Stop more lines can still arrive, even when all visible rows already have text.
    public var isFinishing: Bool {
        guard let meeting, capture == .idle else { return false }
        return !meeting.ending.isEmpty || meeting.lines.contains { $0.text == nil }
    }

    public var needsQuitDecision: Bool {
        guard let meeting else { return false }
        return capture != .idle || isFinishing || !meeting.isSaved
    }

    /// The last attempt number taken.
    var attempts: UInt64 = 0

    public init() {}
}
