import Foundation

/// Only finished text crosses a launch. IDs, capture attempts and the monotonic clock belong to one process.
public struct MeetingDraft: Codable, Equatable, Sendable {
    public struct Line: Codable, Equatable, Sendable {
        public let speaker: MeetingSpeaker
        public let start: TimeInterval
        public let text: String
    }

    public let version: Int
    public let began: Date
    public let lines: [Line]

    public init?(_ meeting: Meeting) {
        guard !meeting.isSaved else { return nil }
        version = 1
        began = meeting.began
        lines = meeting.lines.compactMap { line in
            line.text.map { Line(speaker: line.speaker, start: line.start, text: $0) }
        }
        if lines.isEmpty { return nil }
    }

    /// Reject damaged timestamps before rendering them as whole seconds or rebuilding the clock on Resume.
    public var isValid: Bool {
        version == 1 && !lines.isEmpty && abs(began.timeIntervalSince1970) < 1e12 &&
            lines.allSatisfy { abs($0.start) < 1e12 && !$0.text.isEmpty } &&
            zip(lines, lines.dropFirst()).allSatisfy { $0.start <= $1.start }
    }
}
