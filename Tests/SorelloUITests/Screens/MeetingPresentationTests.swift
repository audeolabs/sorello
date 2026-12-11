import Testing
@testable import SorelloUI

/// ARCHITECTURE.md, section 8, "Windows", Meeting, and section 15, "Notices" and "Copy, Save… and Clear…": what the
/// screen says for each problem, the buttons each stage offers and when they can be used, and which speakers have a
/// line still being written.
@MainActor
struct MeetingPresentationTests {
    private static func row(_ id: UInt64, _ voice: MeetingVoice, _ text: String?) -> MeetingRow {
        MeetingRow(id: id, time: "0:0\(id)", voice: voice, text: text)
    }

    private static func model(_ stage: MeetingStage, rows: [MeetingRow] = [], problem: MeetingProblem? = nil,
                              actions: MeetingActions = MeetingActions()) -> MeetingModel {
        MeetingModel(appName: "Sorello", stage: stage, rows: rows, problem: problem, actions: actions)
    }

    private static let written = [row(1, .me, "Shall we begin?"), row(2, .them, "Yes, go ahead.")]

    // MARK: Problems

    @Test func eachProblemHasItsOwnLine() {
        let lines = MeetingProblem.allCases.map(MeetingWords.problem)
        #expect(lines.allSatisfy { !$0.isEmpty })
        #expect(Set(lines).count == MeetingProblem.allCases.count)
        // The model's three lines are said as everywhere else.
        #expect(MeetingWords.problem(.modelMissing) == "Speech model not downloaded")
        #expect(MeetingWords.problem(.noModelForThisMac) == "No speech model for this Mac yet")
        #expect(MeetingWords.problem(.modelUnavailable) == "Speech model unavailable")
        #expect(MeetingWords.problem(.screenRecording).contains("Screen & System Audio Recording"))
        #expect(MeetingWords.problem(.reachedLimit).contains("four hours"))
    }

    /// Section 15's table: a permission opens its pane, a model not downloaded leads to Download…, one that failed
    /// to load to Retry, and nothing else has a button.
    @Test func aProblemOffersTheRemedyThatMendsIt() {
        #expect(MeetingProblem.screenRecording.remedy == .openScreenRecordingSettings)
        #expect(MeetingProblem.microphone.remedy == .openMicrophoneSettings)
        #expect(MeetingProblem.modelMissing.remedy == .download)
        #expect(MeetingProblem.modelUnavailable.remedy == .retry)
        for problem in [MeetingProblem.noModelForThisMac, .couldNotStart, .interrupted, .systemInterrupted,
                        .reachedLimit] {
            #expect(problem.remedy == nil, "\(problem)")
        }
        let remedies: [MeetingRemedy] = [.openScreenRecordingSettings, .openMicrophoneSettings, .download, .retry]
        #expect(remedies.map(\.title) == ["Open Settings", "Open Settings", "Download…", "Retry"])
        #expect(Set(remedies.map(\.hint)).count == remedies.count)
    }

    @Test func aRemedyIsReportedAsItself() {
        var asked: [MeetingRemedy] = []
        let model = Self.model(.empty, problem: .microphone,
                                 actions: MeetingActions(perform: { asked.append($0) }))
        model.actions.perform(.openMicrophoneSettings)
        #expect(asked == [.openMicrophoneSettings])
    }

    // MARK: Stages

    @Test func eachStageOffersItsButtons() {
        #expect(Self.model(.empty).controls == [.start])
        #expect(Self.model(.starting).controls == [.cancel])
        #expect(Self.model(.listening, rows: Self.written).controls == [.stop])
        #expect(Self.model(.stopped, rows: Self.written).controls == [.resume, .copy, .save, .clear])
        #expect(MeetingControl.allCases.map(\.title) == ["Start", "Stop", "Resume", "Copy", "Save…", "Clear…",
                                                            "Cancel"])
        #expect(MeetingControl.allCases.allSatisfy { !$0.hint.isEmpty })
    }

    /// While the meeting starts, Start becomes Cancel, which can always be pressed, so a start that hangs can be
    /// given up.
    @Test func startBecomesCancelWhileStarting() {
        #expect(Self.model(.empty).isEnabled(.start))
        let starting = Self.model(.starting)
        #expect(starting.controls == [.cancel] && starting.isEnabled(.cancel))
        #expect(Self.model(.listening, rows: Self.written).isEnabled(.stop))
    }

    /// Resume keeps the transcript: while it starts, Resume becomes Cancel in its place, Copy, Save… and Clear… stay
    /// unavailable, and the status line says so. With no lines, starting is the centred message, with no status line.
    @Test func resumingKeepsTheTranscriptAndItsButtons() {
        let resuming = Self.model(.starting, rows: Self.written)
        #expect(resuming.controls == [.cancel, .copy, .save, .clear])
        #expect(resuming.isEnabled(.cancel))
        #expect([MeetingControl.copy, .save, .clear].allSatisfy { !resuming.isEnabled($0) })
        #expect(resuming.status == "Starting")

        #expect(Self.model(.empty).status == nil)
        #expect(Self.model(.starting).status == nil)
        #expect(Self.model(.listening, rows: Self.written).status == "Listening")
        #expect(Self.model(.stopped, rows: Self.written).status == "Stopped")
    }

    /// Copy and Save… need a stopped transcript with at least one line, every line with its text.
    @Test func copyAndSaveWaitForEveryLinesText() {
        let stopped = Self.model(.stopped, rows: Self.written)
        #expect(stopped.canCopyAndSave && stopped.isEnabled(.copy) && stopped.isEnabled(.save))
        #expect(stopped.isEnabled(.resume) && stopped.isEnabled(.clear))

        stopped.isFinishing = true
        #expect(stopped.status == "Finishing…" && !stopped.canCopyAndSave)

        let waiting = Self.model(.stopped, rows: Self.written + [Self.row(3, .me, nil)])
        #expect(!waiting.canCopyAndSave && !waiting.isEnabled(.copy) && !waiting.isEnabled(.save))
        #expect(waiting.isEnabled(.resume) && waiting.isEnabled(.clear))

        #expect(!Self.model(.stopped).canCopyAndSave)
        #expect(!Self.model(.listening, rows: Self.written).canCopyAndSave)
    }

    @Test func eachButtonRunsItsAction() {
        var ran: [String] = []
        let model = Self.model(.empty, actions: MeetingActions(
            start: { ran.append("start") }, stop: { ran.append("stop") }, resume: { ran.append("resume") },
            clear: { ran.append("clear") }, copy: { ran.append("copy") }, save: { ran.append("save") }))
        for control in MeetingControl.allCases { model.perform(control) }
        // Cancel gives up the start as Stop does.
        #expect(ran == ["start", "stop", "resume", "copy", "save", "clear", "stop"])
    }

    // MARK: Speakers

    /// A speaker's dot is lit while that speaker has a line without its text.
    @Test func aSpeakerIsSpeakingWhileTheirLineWaits() {
        #expect(Self.model(.listening, rows: Self.written).speaking.isEmpty)
        #expect(Self.model(.listening, rows: Self.written + [Self.row(3, .them, nil)]).speaking == [.them])
        #expect(Self.model(.listening, rows: [Self.row(1, .me, nil), Self.row(2, .them, nil)]).speaking
                == [.me, .them])
    }

    @Test func theSpeakersAreMeAndThem() {
        #expect(MeetingWords.name(.me) == "Me")
        #expect(MeetingWords.name(.them) == "Them")
    }

    /// VoiceOver reads a line as its speaker, its time and its text, or that the text is still being written.
    @Test func aLineIsReadAsSpeakerTimeAndText() {
        #expect(MeetingWords.spoken(MeetingRow(id: 1, time: "0:07", voice: .me, text: "Shall we begin?"))
                == "Me, 0:07, Shall we begin?")
        let waiting = MeetingWords.spoken(MeetingRow(id: 2, time: "1:02:05", voice: .them, text: nil))
        #expect(waiting.hasPrefix("Them, 1:02:05, ") && waiting != "Them, 1:02:05, ")
    }

    // MARK: Words

    @Test func theEmptyScreenSaysWhatItDoes() {
        #expect(MeetingWords.headline == "Transcribe a meeting")
        #expect(MeetingWords.sentence(appName: "Sorello") == "Sorello writes down what you say and what your Mac "
            + "plays, as two speakers. Nothing leaves this Mac, and no audio is kept.")
        #expect(MeetingWords.sentence(appName: "Sorello Nightly").hasPrefix("Sorello Nightly writes down"))
        #expect(MeetingWords.headphones == "Wear headphones, so the other side is not heard twice.")
        #expect(MeetingWords.listening == "Listening")
        #expect(MeetingWords.stopped == "Stopped")
    }
}
