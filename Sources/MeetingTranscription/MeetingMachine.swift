import DictationCore
import Foundation

// What goes into `MeetingState.reduce` and what comes out (ARCHITECTURE.md, section 15, "The meeting's states").

/// Something that happened to a meeting. An event that names an attempt or a line the state no longer holds is
/// dropped by `reduce`; no caller checks.
public enum MeetingEvent: Equatable, Sendable {
    case startPressed
    case stopPressed
    case clearPressed
    case exported(Meeting)
    case restore(MeetingDraft, at: TimeInterval, date: Date)
    /// The session was locked or switched away, or the Mac is going to sleep.
    case systemInterrupted
    /// What the app answered for this attempt.
    case readiness(attempt: UInt64, MeetingReadiness)
    /// The attempt's capture is being heard. `at` is `SessionClock` time; `date` is the wall clock's.
    case captureStarted(attempt: UInt64, at: TimeInterval, date: Date)
    /// The attempt's capture could not start.
    case captureFailed(attempt: UInt64, MeetingCaptureFailure)
    /// The attempt's audio has finished, everything it heard has been reported, and the capture is released. Sent for
    /// every capture that started, stopped or not.
    case captureEnded(attempt: UInt64)
    /// The attempt has been heard for `MeetingLimits.longest`.
    case limitReached(attempt: UInt64)
    /// A turn began, `at` seconds after its capture started.
    case turnBegan(id: UInt64, attempt: UInt64, speaker: MeetingSpeaker, at: TimeInterval)
    /// A turn's text, after the text rules.
    case turnHeard(id: UInt64, text: String)
    /// A turn could not be transcribed.
    case turnFailed(id: UInt64, SpeechFailure)
}

/// Work `reduce` asks the runtime to do.
public enum MeetingEffect: Equatable, Sendable {
    /// Ask the app whether a meeting can start, and send `readiness` for this attempt.
    case checkReadiness(attempt: UInt64)
    /// Start this attempt's capture.
    case startCapture(attempt: UInt64)
    /// Stop this attempt's capture. Turns in progress end, and are still transcribed. For an attempt still starting,
    /// cancel the start and stop whatever capture comes back, reporting it to no one.
    case stopCapture(attempt: UInt64)
    /// Send `limitReached` for this attempt after `MeetingLimits.longest`, unless it has stopped by then.
    case armLimit(attempt: UInt64)
    /// Cancel every transcription under way.
    case forget
    /// Replace the optional draft with the completed lines, or retire it after a confirmed export.
    case checkpoint
}

public enum MeetingLimits {
    /// The longest one capture is heard: four hours. Resume starts a new capture.
    public static let longest: TimeInterval = 4 * 60 * 60
}

extension MeetingState {
    /// Applies `event` to `state` and returns what the runtime must do (ARCHITECTURE.md, section 15). Pure: the only
    /// place a meeting's state changes.
    public static func reduce(_ state: inout MeetingState, _ event: MeetingEvent) -> [MeetingEffect] {
        let effects = state.apply(event)
        // Rule 8: no empty meeting once nothing more can arrive for it.
        if state.capture == .idle, let meeting = state.meeting, meeting.lines.isEmpty, meeting.ending.isEmpty {
            state.meeting = nil
        }
        return effects
    }

    private mutating func apply(_ event: MeetingEvent) -> [MeetingEffect] {
        switch event {
        case .startPressed:
            guard capture == .idle else { return [] }
            attempts += 1
            capture = .starting(attempts)
            notice = nil
            return [.checkReadiness(attempt: attempts)]
        case .stopPressed:
            return stop()
        case .clearPressed:
            guard capture == .idle else { return [] }
            meeting = nil
            notice = nil
            return [.forget]
        case .exported(let saved):
            guard capture == .idle, !isFinishing, meeting == saved else { return [] }
            meeting?.isSaved = true
            return [.checkpoint]
        case .restore(let draft, let time, let date):
            guard attempts == 0, meeting == nil, draft.isValid else { return [] }
            let elapsed = max(date.timeIntervalSince(draft.began), draft.lines.last?.start ?? 0)
            let lines = draft.lines.enumerated().map { index, row in
                MeetingLine(id: UInt64(index + 1), speaker: row.speaker, start: row.start, text: row.text)
            }
            meeting = Meeting(began: draft.began, lines: lines, zero: time - elapsed, offsets: [:], ending: [])
            return []
        case .systemInterrupted:
            guard case .live = capture else { return stop() }
            notice = .systemInterrupted
            return stop()
        case .readiness(let attempt, let readiness):
            guard capture == .starting(attempt) else { return [] }
            guard case .blocked(let block) = readiness else { return [.startCapture(attempt: attempt)] }
            capture = .idle
            notice = .blocked(block)
            return []
        case .captureStarted(let attempt, let time, let date):
            guard capture == .starting(attempt) else { return [] }
            capture = .live(attempt)
            var current = meeting ?? Meeting(began: date, lines: [], zero: time, offsets: [:], ending: [])
            current.offsets[attempt] = time - current.zero
            current.ending.insert(attempt)
            meeting = current
            return [.armLimit(attempt: attempt)]
        case .captureFailed(let attempt, let failure):
            guard capture == .starting(attempt) else { return [] }
            capture = .idle
            notice = failure == .notPermitted ? .blocked(.screenRecording) : .couldNotStart
            return []
        case .captureEnded(let attempt):
            guard meeting?.ending.remove(attempt) != nil else { return [] }
            if capture == .live(attempt) {
                capture = .idle
                notice = .interrupted
            }
            return []
        case .limitReached(let attempt):
            guard capture == .live(attempt) else { return [] }
            notice = .reachedLimit
            return stop()
        case .turnBegan(let id, let attempt, let speaker, let time):
            guard let offset = meeting?.offsets[attempt] else { return [] }
            let line = MeetingLine(id: id, speaker: speaker, start: offset + time, text: nil)
            let lines = meeting?.lines ?? []
            let index = lines.firstIndex { ($0.start, $0.id) > (line.start, line.id) } ?? lines.endIndex
            meeting?.lines.insert(line, at: index)
            return []
        case .turnHeard(let id, let text):
            guard let index = meeting?.lines.firstIndex(where: { $0.id == id && $0.text == nil }) else { return [] }
            let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.isEmpty {
                meeting?.lines.remove(at: index)
            } else {
                meeting?.lines[index].text = trimmed
                meeting?.isSaved = false
                return [.checkpoint]
            }
            return []
        case .turnFailed(let id, let failure):
            guard let index = meeting?.lines.firstIndex(where: { $0.id == id }) else { return [] }
            meeting?.lines.remove(at: index)
            guard case .engineUnavailable(let engine) = failure else { return [] }
            notice = .blocked(engine == .modelMissing ? .modelMissing : .modelUnavailable)
            return stop()
        }
    }

    /// Rule 4: a live capture stops, a starting one is abandoned; both are stopped.
    private mutating func stop() -> [MeetingEffect] {
        switch capture {
        case .idle:
            return []
        case .starting(let attempt), .live(let attempt):
            capture = .idle
            return [.stopCapture(attempt: attempt)]
        }
    }
}
