import Foundation
import MeetingTranscription
import SorelloUI

/// What the Meeting screen asks of the rest of the app: the clipboard, the save panel, System Settings, General and
/// the engine. The app gives the real ones.
struct MeetingScreenPorts {
    var copy: @MainActor (String) -> Void = { _ in }
    /// Shows the save panel as a sheet on the main window, offering `name`, and writes `text` where the user chooses.
    var save: @MainActor (String, String, @escaping @MainActor (Bool) -> Void) -> Void = { _, _, done in done(false) }
    var openScreenRecordingSettings: @MainActor () -> Void = {}
    var openMicrophoneSettings: @MainActor () -> Void = {}
    /// Opens the main window's General screen, where the model is downloaded.
    var openGeneral: @MainActor () -> Void = {}
    /// Asks the engine to prepare the model again.
    var retryModel: @MainActor () -> Void = {}
}

/// The Meeting screen's model (ARCHITECTURE.md, section 8, "Windows", Meeting, and section 15): it shows
/// `MeetingRuntime.state` as the screen's values, and gives the screen's actions their meaning. The meeting is the
/// runtime's, so going to another section or closing the main window changes nothing about it.
@MainActor
final class MeetingBinding {
    /// What the screen draws.
    let model: MeetingModel
    private let runtime: MeetingRuntime
    private let ports: MeetingScreenPorts
    /// The user's, for the name Save… offers and the transcript's heading.
    private let timeZone: TimeZone
    /// Hears the model each time it is shown. The self-test prints it.
    var shown: (@MainActor (MeetingModel) -> Void)?

    init(appName: String, runtime: MeetingRuntime, ports: MeetingScreenPorts, timeZone: TimeZone = .current) {
        self.runtime = runtime
        self.ports = ports
        self.timeZone = timeZone
        model = MeetingModel(appName: appName)
        model.actions = MeetingActions(
            start: { runtime.start() }, stop: { runtime.stop() }, resume: { runtime.start() },
            clear: { runtime.clear() },
            copy: { [weak self] in if let self, let text = transcript { ports.copy(text.text) } },
            save: { [weak self] in self?.save() },
            perform: { remedy in
                switch remedy {
                case .openScreenRecordingSettings: ports.openScreenRecordingSettings()
                case .openMicrophoneSettings: ports.openMicrophoneSettings()
                case .download: ports.openGeneral()
                case .retry: ports.retryModel()
                }
            })
    }

    private func save() {
        guard let meeting = runtime.state.meeting, !runtime.state.isFinishing, runtime.state.capture == .idle else { return }
        ports.save(Self.transcript(meeting, timeZone: timeZone), Self.fileName(began: meeting.began, timeZone: timeZone)) {
            [weak runtime] written in
            if written { runtime?.exported(meeting) }
        }
    }

    enum QuitChoice { case save, discard, cancel }

    /// Decide before shutting down any part of the app. Consult the runtime even when the window is closed.
    func prepareToQuit(choose: () async -> QuitChoice, save: (String, String) -> Bool,
                       limit: Duration = .seconds(10), finishing: () -> Void = {},
                       timedOut: () -> Void = {}) async -> Bool {
        guard runtime.state.needsQuitDecision else { return true }
        switch await choose() {
        case .cancel: return false
        case .discard:
            runtime.stop()
            runtime.clear()
            return true
        case .save:
            runtime.stop()
            if runtime.state.isFinishing { finishing() }
            let deadline = ContinuousClock.now + limit
            while runtime.state.isFinishing {
                guard ContinuousClock.now < deadline else {
                    timedOut()
                    return false
                }
                try? await Task.sleep(for: .milliseconds(50))
            }
            return saveUnsavedText(using: save)
        }
    }

    /// At launch or quit, finish the save before proceeding with any pending file open or termination.
    func saveUnsavedText(using save: (String, String) -> Bool) -> Bool {
        guard runtime.state.capture == .idle, !runtime.state.isFinishing else { return false }
        guard let meeting = runtime.state.meeting, !meeting.isSaved else { return true }
        guard save(Self.transcript(meeting, timeZone: timeZone),
                   Self.fileName(began: meeting.began, timeZone: timeZone)) else { return false }
        runtime.exported(meeting)
        return !runtime.state.needsQuitDecision
    }

    /// Shows the meeting as it is now. The app calls it whenever the meeting changes.
    func refresh() {
        if model.isFinishing != runtime.state.isFinishing { model.isFinishing = runtime.state.isFinishing }
        let screen = Self.screen(runtime.state)
        if model.stage != screen.stage { model.stage = screen.stage }
        if model.rows != screen.rows { model.rows = screen.rows }
        if model.problem != screen.problem { model.problem = screen.problem }
        shown?(model)
    }

    /// What Copy and Save… write, and the name Save… offers; nil while they cannot be used.
    var transcript: (text: String, name: String)? {
        guard model.canCopyAndSave, let meeting = runtime.state.meeting else { return nil }
        return (Self.transcript(meeting, timeZone: timeZone), Self.fileName(began: meeting.began, timeZone: timeZone))
    }

    // MARK: - The values

    /// The screen's values for `state`: starting and listening as the capture is; once it is idle, stopped while there
    /// are lines and empty while there are none.
    nonisolated static func screen(_ state: MeetingState)
        -> (stage: MeetingStage, rows: [MeetingRow], problem: MeetingProblem?) {
        let lines = state.meeting?.lines ?? []
        let stage: MeetingStage = switch state.capture {
        case .starting: .starting
        case .live: .listening
        case .idle: lines.isEmpty ? .empty : .stopped
        }
        let rows = lines.map {
            MeetingRow(id: $0.id, time: MeetingText.clock($0.start), voice: voice($0.speaker), text: $0.text)
        }
        return (stage, rows, state.notice.map(problem))
    }

    /// How the screen says `notice` (section 15, "Notices").
    nonisolated static func problem(_ notice: MeetingNotice) -> MeetingProblem {
        switch notice {
        case .blocked(.screenRecording): .screenRecording
        case .blocked(.microphone): .microphone
        case .blocked(.modelMissing): .modelMissing
        case .blocked(.noModelForThisMac): .noModelForThisMac
        case .blocked(.modelUnavailable): .modelUnavailable
        case .couldNotStart: .couldNotStart
        case .interrupted: .interrupted
        case .systemInterrupted: .systemInterrupted
        case .reachedLimit: .reachedLimit
        }
    }

    /// The name Save… offers: the meeting's beginning, such as "Meeting 2026-12-09 14.03.txt".
    nonisolated static func fileName(began: Date, timeZone: TimeZone) -> String {
        let began = stamp(began, "yyyy-MM-dd HH.mm", timeZone)
        return String(localized: "Meeting \(began).txt", comment: "Meeting: the name Save… offers; when it began")
    }

    /// What Copy and Save… write: "Meeting transcript, " and when the meeting began, then each line with text.
    nonisolated static func transcript(_ meeting: Meeting, timeZone: TimeZone) -> String {
        let began = stamp(meeting.began, "yyyy-MM-dd HH:mm", timeZone)
        return MeetingText.transcript(
            meeting.lines,
            heading: String(localized: "Meeting transcript, \(began)", comment: "Meeting: the transcript's heading"),
            name: { MeetingWords.name(voice($0)) })
    }

    nonisolated private static func voice(_ speaker: MeetingSpeaker) -> MeetingVoice {
        speaker == .me ? .me : .them
    }

    nonisolated private static func stamp(_ date: Date, _ format: String, _ timeZone: TimeZone) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = timeZone
        formatter.dateFormat = format
        return formatter.string(from: date)
    }
}
