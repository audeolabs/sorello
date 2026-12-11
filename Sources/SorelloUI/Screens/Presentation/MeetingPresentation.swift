import Foundation
import Observation

/// Who said a line (ARCHITECTURE.md, section 15): the user, heard through the microphone, or the other side, heard in
/// what the Mac plays.
nonisolated public enum MeetingVoice: Hashable, Sendable {
    /// "Me".
    case me
    /// "Them".
    case them
}

/// One line of a meeting's transcript, as the screen shows it.
nonisolated public struct MeetingRow: Identifiable, Equatable, Sendable {
    /// Names the line to the app layer; it never changes while the line is shown.
    public var id: UInt64
    /// When the turn began, in whole seconds since the meeting began, written as the transcript's text writes it:
    /// "0:07", "12:40", "1:02:05".
    public var time: String
    /// Who spoke.
    public var voice: MeetingVoice
    /// What was said, or nil while it is still being written.
    public var text: String?

    /// A line.
    public init(id: UInt64, time: String, voice: MeetingVoice, text: String?) {
        self.id = id
        self.time = time
        self.voice = voice
        self.text = text
    }
}

/// What the Meeting screen shows (ARCHITECTURE.md, section 8, "Windows", Meeting).
nonisolated public enum MeetingStage: Equatable, Sendable {
    /// No meeting: the message, and Start.
    case empty
    /// Start was pressed and the meeting is not heard yet.
    case starting
    /// The meeting is being heard.
    case listening
    /// The meeting was heard and has stopped; its transcript is kept until Clear….
    case stopped
}

/// Why a meeting is not being heard, as the screen says it (ARCHITECTURE.md, section 15, "Notices").
nonisolated public enum MeetingProblem: Equatable, Sendable, CaseIterable {
    /// Screen & System Audio Recording is not granted, or the capture was refused it.
    case screenRecording
    /// The microphone is denied.
    case microphone
    /// The speech model has not been downloaded.
    case modelMissing
    /// No build of the speech model fits this Mac.
    case noModelForThisMac
    /// The speech model could not be loaded.
    case modelUnavailable
    /// The capture failed to start for another reason.
    case couldNotStart
    /// The capture stopped by itself.
    case interrupted
    /// The session was locked or switched away, or the Mac went to sleep.
    case systemInterrupted
    /// The capture was heard for four hours.
    case reachedLimit

    /// The button that mends the problem, if there is one.
    public var remedy: MeetingRemedy? {
        switch self {
        case .screenRecording: .openScreenRecordingSettings
        case .microphone: .openMicrophoneSettings
        case .modelMissing: .download
        case .modelUnavailable: .retry
        case .noModelForThisMac, .couldNotStart, .interrupted, .systemInterrupted, .reachedLimit: nil
        }
    }
}

/// What a problem's button asks of the app layer.
nonisolated public enum MeetingRemedy: Equatable, Sendable {
    /// Open Settings: System Settings at Screen & System Audio Recording.
    case openScreenRecordingSettings
    /// Open Settings: System Settings at Microphone.
    case openMicrophoneSettings
    /// Download…: the General screen, where the model is downloaded.
    case download
    /// Retry: load the speech model again.
    case retry

    /// The button's title.
    public var title: String {
        switch self {
        case .openScreenRecordingSettings, .openMicrophoneSettings:
            String(localized: "Open Settings", comment: "Meeting: opens a permission's pane of System Settings")
        case .download: String(localized: "Download…", comment: "Meeting: opens General to download the model")
        case .retry: String(localized: "Retry", comment: "Meeting: loads the speech model again")
        }
    }

    /// What the button does, for VoiceOver.
    public var hint: String {
        switch self {
        case .openScreenRecordingSettings:
            String(localized: "Opens Screen & System Audio Recording in System Settings")
        case .openMicrophoneSettings: String(localized: "Opens Microphone in System Settings")
        case .download: String(localized: "Opens General, where the speech model is downloaded")
        case .retry: String(localized: "Loads the speech model again")
        }
    }
}

/// A button at the foot of the Meeting screen.
nonisolated public enum MeetingControl: Hashable, Sendable, CaseIterable {
    /// Start, in `empty`.
    case start
    /// Stop, while listening.
    case stop
    /// Resume, once stopped.
    case resume
    /// Copy, once stopped.
    case copy
    /// Save…, once stopped.
    case save
    /// Clear…, once stopped. It asks first.
    case clear
    /// Cancel, while starting, in the place of the Start or Resume that was pressed. It gives up the start as Stop
    /// does.
    case cancel

    /// The button's title.
    public var title: String {
        switch self {
        case .start: String(localized: "Start", comment: "Meeting: starts hearing the meeting")
        case .stop: String(localized: "Stop", comment: "Meeting: stops hearing the meeting")
        case .resume: String(localized: "Resume", comment: "Meeting: hears the meeting again, in the same transcript")
        case .copy: String(localized: "Copy", comment: "Meeting: puts the transcript on the clipboard")
        case .save: String(localized: "Save…", comment: "Meeting: saves the transcript as a text file")
        case .clear: String(localized: "Clear…", comment: "Meeting: forgets the transcript, after asking")
        case .cancel: String(localized: "Cancel", comment: "Meeting: gives up starting to hear the meeting")
        }
    }

    /// What the button does, for VoiceOver.
    public var hint: String {
        switch self {
        case .start: String(localized: "Starts hearing your microphone and what this Mac plays")
        case .stop: String(localized: "Stops hearing the meeting. Lines being written are finished.")
        case .resume: String(localized: "Hears the meeting again, in the same transcript")
        case .copy: String(localized: "Puts the transcript on the clipboard")
        case .save: String(localized: "Saves the transcript as a plain text file")
        case .clear: String(localized: "Forgets the transcript, after asking")
        case .cancel: String(localized: "Stops the meeting from starting")
        }
    }
}

/// The words the Meeting screen shows, kept apart from the view so they can be checked.
nonisolated public enum MeetingWords {
    /// The screen's title, as its row in the sidebar has it.
    public static var title: String { String(localized: "Meeting") }
    /// The empty screen's heading.
    public static var headline: String { String(localized: "Transcribe a meeting") }
    /// The empty screen's sentence. The app's name is the installed app's, from its bundle.
    public static func sentence(appName: String) -> String {
        String(localized: "\(appName) writes down what you say and what your Mac plays, as two speakers. Nothing leaves this Mac, and no audio is kept.",
               comment: "Meeting: what the screen does; the app's name")
    }
    /// The quiet line under Start.
    public static var headphones: String { String(localized: "Wear headphones, so the other side is not heard twice.") }
    /// Said for Start while the meeting is starting.
    public static var starting: String { String(localized: "Starting") }
    /// The status line while the meeting is heard.
    public static var listening: String { String(localized: "Listening") }
    /// The status line once it has stopped.
    public static var stopped: String { String(localized: "Stopped") }
    /// The transcript's name, for VoiceOver.
    public static var transcript: String { String(localized: "Transcript") }

    /// A speaker's name.
    public static func name(_ voice: MeetingVoice) -> String {
        switch voice {
        case .me: String(localized: "Me", comment: "Meeting: the user, as a speaker")
        case .them: String(localized: "Them", comment: "Meeting: the other side, as a speaker")
        }
    }

    /// A speaker in the status line, for VoiceOver: the name, and whether a line of theirs is being written.
    public static func speaker(_ voice: MeetingVoice, speaking: Bool) -> String {
        speaking ? String(localized: "\(name(voice)), speaking", comment: "Meeting: a speaker with a line being written")
            : name(voice)
    }

    /// A line as VoiceOver reads it: its speaker, its time and its text, or that the text is being written.
    public static func spoken(_ row: MeetingRow) -> String {
        let text = row.text ?? String(localized: "being written", comment: "Meeting: a line whose text has not arrived")
        return String(localized: "\(name(row.voice)), \(row.time), \(text)",
                      comment: "VoiceOver: a meeting's line; the speaker, the time, the text")
    }

    /// The problem's one line.
    public static func problem(_ problem: MeetingProblem) -> String {
        switch problem {
        case .screenRecording: String(localized: "Screen & System Audio Recording is needed")
        case .microphone: String(localized: "Microphone access is needed")
        case .modelMissing: String(localized: "Speech model not downloaded")
        case .noModelForThisMac: String(localized: "No speech model for this Mac yet")
        case .modelUnavailable: String(localized: "Speech model unavailable")
        case .couldNotStart: String(localized: "Couldn’t start listening")
        case .interrupted: String(localized: "Listening was interrupted")
        case .systemInterrupted: String(localized: "The Mac was locked or went to sleep")
        case .reachedLimit: String(localized: "Listening stops after four hours. Resume to go on.")
        }
    }

    /// Clear…'s question.
    public static var clearTitle: String { String(localized: "Clear the transcript?") }
    /// Under the question.
    public static var clearMessage: String {
        String(localized: "The meeting’s transcript is forgotten. This can’t be undone.")
    }
    /// The button that clears.
    public static var clearConfirm: String { String(localized: "Clear", comment: "Meeting: confirms Clear…") }
}

/// What the Meeting screen's controls ask of the app layer. The screen never hears, copies or saves anything itself.
public struct MeetingActions {
    /// Start hearing the meeting.
    public var start: () -> Void
    /// Stop hearing it.
    public var stop: () -> Void
    /// Hear it again, in the same transcript.
    public var resume: () -> Void
    /// Forget the transcript. The screen has asked first.
    public var clear: () -> Void
    /// Put the transcript on the clipboard.
    public var copy: () -> Void
    /// Write the transcript to a plain text file, where the user chooses.
    public var save: () -> Void
    /// Mend the problem the screen shows.
    public var perform: (MeetingRemedy) -> Void

    /// Actions that each do nothing unless given.
    public init(start: @escaping () -> Void = {}, stop: @escaping () -> Void = {}, resume: @escaping () -> Void = {},
                clear: @escaping () -> Void = {}, copy: @escaping () -> Void = {}, save: @escaping () -> Void = {},
                perform: @escaping (MeetingRemedy) -> Void = { _ in }) {
        self.start = start
        self.stop = stop
        self.resume = resume
        self.clear = clear
        self.copy = copy
        self.save = save
        self.perform = perform
    }
}

/// The Meeting screen's values. The app layer keeps them current as the meeting is heard.
@Observable
public final class MeetingModel {
    /// The app's name as installed, from the bundle, for the empty screen's sentence.
    public var appName: String
    /// What the screen shows.
    public var stage: MeetingStage
    public var isFinishing = false
    /// The transcript, in order.
    public var rows: [MeetingRow]
    /// Why the meeting is not being heard, shown in `empty` and `stopped`.
    public var problem: MeetingProblem?
    /// What the screen's controls ask of the app layer.
    public var actions: MeetingActions

    /// The screen's values.
    public init(appName: String, stage: MeetingStage = .empty, rows: [MeetingRow] = [], problem: MeetingProblem? = nil,
                actions: MeetingActions = MeetingActions()) {
        self.appName = appName
        self.stage = stage
        self.rows = rows
        self.problem = problem
        self.actions = actions
    }

    /// The status line over the transcript, or nil while the screen is the centred message: with no lines, empty or
    /// starting. On Resume the transcript stays, and the line says "Starting".
    public var status: String? {
        switch stage {
        case .empty: nil
        case .starting: rows.isEmpty ? nil : MeetingWords.starting
        case .listening: MeetingWords.listening
        case .stopped: isFinishing ? String(localized: "Finishing…") : MeetingWords.stopped
        }
    }

    /// The buttons at the screen's foot, in order. While starting, Cancel takes the place of the Start or Resume that
    /// was pressed, and on Resume the stopped stage's others stay in place.
    public var controls: [MeetingControl] {
        switch stage {
        case .empty: [.start]
        case .starting: rows.isEmpty ? [.cancel] : [.cancel, .copy, .save, .clear]
        case .listening: [.stop]
        case .stopped: [.resume, .copy, .save, .clear]
        }
    }

    /// Whether Copy and Save… can be used: the meeting has stopped, and it has lines, every one with its text.
    public var canCopyAndSave: Bool {
        stage == .stopped && !isFinishing && !rows.isEmpty && rows.allSatisfy { $0.text != nil }
    }

    /// Whether `control` can be pressed now. While the meeting is starting, only Cancel can.
    public func isEnabled(_ control: MeetingControl) -> Bool {
        switch control {
        case .copy, .save: canCopyAndSave
        case .cancel: stage == .starting
        case .start, .stop, .resume, .clear: stage != .starting
        }
    }

    /// The speakers with a line still being written.
    public var speaking: Set<MeetingVoice> {
        Set(rows.filter { $0.text == nil }.map(\.voice))
    }

    /// Runs `control`'s action. Clear… is asked about by the screen before it gets here.
    public func perform(_ control: MeetingControl) {
        switch control {
        case .start: actions.start()
        case .stop, .cancel: actions.stop()
        case .resume: actions.resume()
        case .copy: actions.copy()
        case .save: actions.save()
        case .clear: actions.clear()
        }
    }
}
