import Foundation

// Invented values for previews and snapshots. Nothing here is anyone's dictation, dictionary or device: the
// sentences are pangrams, the words are made up, and the date is fixed so pictures do not depend on the clock.

/// The moment every sample is measured from: Wednesday 11 November 2026, 15:30 UTC.
nonisolated let sampleNow = Date(timeIntervalSince1970: 1_794_411_000)

/// A fixed calendar and locale, so sample times read the same on every Mac.
nonisolated let sampleCalendar: Calendar = {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(secondsFromGMT: 0) ?? calendar.timeZone
    return calendar
}()
nonisolated let sampleLocale = Locale(identifier: "en_US")

/// The pinned build's size, so the samples say what the app says.
nonisolated let sampleModelSize: Int64 = 138_084_519

/// Sample statuses.
public extension AppStatus {
    /// Everything ready.
    static let sampleReady = AppStatus(model: .ready, microphone: .granted, accessibility: .granted)
}

/// Sample states of the model's download.
public extension ModelStatus {
    /// Not downloaded yet.
    static let sampleNotDownloaded = ModelStatus.notDownloaded(.notStarted(size: sampleModelSize))
    /// 62 MB of 138 MB.
    static let sampleDownloading = ModelStatus.notDownloaded(.downloading(received: 62_400_000, size: sampleModelSize))
    /// Stopped: the connection dropped.
    static let sampleDownloadFailed = ModelStatus.notDownloaded(.failed(.connection, size: sampleModelSize))
    /// No build of the model for this Mac.
    static let sampleNoBuild = ModelStatus.notDownloaded(.unavailable)
}

/// Sample menus for the menu-bar item.
public extension StatusMenuModel {
    static func sample(status: AppStatus = .sampleReady, hasLastDictation: Bool = true) -> StatusMenuModel {
        StatusMenuModel(appName: "Sorello", status: status,
                        shortcuts: [.holdToTalk: .function,
                                    .tapToToggle: KeyCombo(modifiers: [.control(.either), .option(.either)],
                                                           key: KeyName(label: "Space"))],
                        hasLastDictation: hasLastDictation)
    }
}

/// A sample General screen.
public extension GeneralModel {
    static func sample(status: AppStatus = .sampleReady, hardware: ModelHardware = .neuralEngine) -> GeneralModel {
        GeneralModel(modelName: "kea-b-0.1", status: status, hardware: hardware,
                     microphones: [MicrophoneOption(id: "sample-builtin", name: "Built-in Microphone"),
                                   MicrophoneOption(id: "sample-headset", name: "Sample Headset")],
                     selectedMicrophoneID: nil, defaultMicrophoneName: "Built-in Microphone",
                     toggles: [.launchAtLogin: true, .restoreClipboard: true, .spokenNumbers: true,
                               .spokenDelimiters: true, .pressEnter: true, .correctionSuggestions: true,
                               .keepRunLog: true, .avoidBluetoothMicrophone: true])
    }
}

/// A sample Shortcuts screen; `recording` shows a recorder listening and a refusal.
public extension ShortcutsModel {
    static func sample(recording: Bool = false, doubleTap: DoubleTapChoice = .handsFree) -> ShortcutsModel {
        ShortcutsModel(
            recorders: [
                .holdToTalk: ShortcutRecorderState(keys: .function),
                .tapToToggle: ShortcutRecorderState(keys: KeyCombo(modifiers: [.control(.either), .option(.either)],
                                                                   key: KeyName(label: "Space")),
                                                    isRecording: recording),
                .pasteAgain: ShortcutRecorderState(
                    keys: recording ? KeyCombo(modifiers: [.command(.left), .command(.right), .option(.left),
                                                           .option(.right), .shift(.left)]) : nil,
                    refusal: recording ? .alreadyUsed(by: .holdToTalk) : nil),
            ],
            doubleTap: doubleTap, promptTag: "[dictated]")
    }
}

/// Sample dictionaries.
public extension DictionaryModel {
    static let sampleApps = [AppLimit(id: "com.example.notes", name: "Notes"),
                             AppLimit(id: "com.example.terminal", name: "Terminal")]

    static func sample() -> DictionaryModel {
        DictionaryModel(
            words: [
                DictionaryWord(id: "quorvex", text: "Quorvex", strength: 2, soundsLike: ["Corvex", "quor vex"]),
                DictionaryWord(id: "brindlemoor", text: "Brindlemoor", strength: 1),
                DictionaryWord(id: "zentarion api", text: "Zentarion API", strength: 2.83, apps: [sampleApps[1]]),
                DictionaryWord(id: "kestrelline", text: "Kestrelline", strength: 1.41,
                               apps: [sampleApps[0], sampleApps[1]], soundsLike: ["Kestrel line"]),
                DictionaryWord(id: "orrin fieldwork", text: "Orrin Fieldwork", strength: 4),
            ],
            ignored: [IgnoredWord(id: "vexel", text: "vexel"), IgnoredWord(id: "tamberlo", text: "Tamberlo")],
            knownApps: sampleApps)
    }

    /// The add field holding something the dictionary refuses.
    static func sampleRefusing() -> DictionaryModel {
        let model = sample()
        model.draft = DictionaryDraft(text: "1234", strength: 2)
        model.actions = DictionaryActions(validate: { $0.isEmpty ? .empty : .noLetter })
        return model
    }

    /// A word's spellings open for editing, with one the dictionary refuses, and spellings typed in the add card.
    static func sampleEditingSoundsLike() -> DictionaryModel {
        let model = sample()
        model.showsSoundsLike = true
        model.draft = DictionaryDraft(text: "Velmoraine", strength: 1, soundsLike: "Vel Moraine, Belmorain")
        model.editingSoundsLike = SoundsLikeDraft(wordID: "brindlemoor", text: "Brindle more, brindlemoor")
        model.actions = DictionaryActions(validateSoundsLike: { word, _, field in
            field.lowercased().contains(word.lowercased()) ? .spellingIsTheWord : nil
        })
        return model
    }

    /// Without the speech model nothing can be changed.
    static func sampleNeedsModel() -> DictionaryModel {
        let model = sample()
        model.canEdit = false
        return model
    }

    static func sampleEmpty() -> DictionaryModel {
        DictionaryModel(words: [], ignored: [], knownApps: [])
    }
}

/// A sample Macros screen; `editing` opens one macro in the editor.
public extension MacrosModel {
    static func sample(editing: Bool = false) -> MacrosModel {
        let macros = [
            MacroItem(id: "1", phrase: "sample sign-off", text: "With thanks,\nA. Sample"),
            MacroItem(id: "2", phrase: "example address", text: "1 Example Street, Sampletown"),
            MacroItem(id: "3", phrase: "pangram please", text: "Pack my box with five dozen liquor jugs."),
        ]
        return MacrosModel(macros: macros,
                           editing: editing ? MacroDraft(id: "2", phrase: "example address", text: "") : nil,
                           actions: MacrosActions(validate: { phrase, _, id in
                               macros.contains { $0.phrase == phrase && $0.id != id } ? .duplicatePhrase : nil
                           }))
    }
}

/// A sample Run Log with an entry of every kind.
public extension RunLogModel {
    static func sample() -> RunLogModel {
        RunLogModel(
            items: [
                RunLogItem(id: "6", date: sampleNow.addingTimeInterval(-20), heard: "",
                           text: "Sphinx of black quartz, judge my vow.", outcome: .inserted, duration: 3),
                RunLogItem(id: "5", date: sampleNow.addingTimeInterval(-7 * 60), heard: "press enter", text: "",
                           outcome: .inserted, duration: 1),
                RunLogItem(id: "4", date: sampleNow.addingTimeInterval(-48 * 60), heard: "",
                           text: "The five boxing wizards jump quickly, and then they jump again, more slowly, because boxing wizards tire as the afternoon wears on.",
                           outcome: .leftOnClipboard, duration: 9),
                RunLogItem(id: "3", date: sampleNow.addingTimeInterval(-3 * 3600), heard: "", text: "",
                           outcome: .transcriptionFailed, duration: 6),
                RunLogItem(id: "2", date: sampleNow.addingTimeInterval(-26 * 3600), heard: "",
                           text: "How vexingly quick daft zebras jump.", outcome: .insertionFailed, duration: 4),
                RunLogItem(id: "1", date: sampleNow.addingTimeInterval(-9 * 86400), heard: "",
                           text: "Pack my box with five dozen liquor jugs.", outcome: .inserted, duration: 5),
            ],
            playingID: "6", retryingIDs: ["2"], referenceDate: sampleNow, calendar: sampleCalendar,
            locale: sampleLocale)
    }
}

/// A sample Labs screen: two invented experiments, the first on.
public extension LabsModel {
    static func sample() -> LabsModel {
        LabsModel(experiments: [
            LabExperiment(id: "sample-tidy", title: "Tidy lists",
                          detail: "“first … second …” becomes a numbered list.", symbol: "list.number"),
            LabExperiment(id: "sample-dates", title: "Written dates",
                          detail: "“the fourth of march” becomes “4 March”.", symbol: "calendar"),
        ], switches: ["sample-tidy": true])
    }

    /// The sample Labs screen with meeting transcripts listed after the others, on, as the app words its row.
    static func sampleMeeting() -> LabsModel {
        let labs = sample()
        labs.experiments.append(LabExperiment(
            id: "meetingTranscripts", title: "Meeting transcripts",
            detail: "Writes down a call live, as you and the other side. Nothing leaves this Mac, and no audio is kept.",
            symbol: "person.2.wave.2"))
        labs.switches["meetingTranscripts"] = true
        return labs
    }

    /// A sample Labs screen with "Only my voice" on, its models and enrollment as given.
    static func sampleVoiceIsolation(_ models: LabsVoiceIsolationState.Models,
                                     enrollment: LabsVoiceIsolationState.Enrollment = .notEnrolled) -> LabsModel {
        LabsModel(
            experiments: [LabExperiment(id: LabsVoiceIsolationState.experimentID, title: "Only my voice",
                                        detail: "Leaves out the TV and other voices, using a voice profile kept on this Mac.",
                                        symbol: "person.wave.2")],
            switches: [LabsVoiceIsolationState.experimentID: true],
            voiceIsolation: LabsVoiceIsolationState(models: models, separateOverlaps: true, enrollment: enrollment))
    }
}

/// A sample About screen.
public extension AboutModel {
    static func sample() -> AboutModel {
        AboutModel(
            appName: "Sorello", version: "0.0.1", build: "1", copyright: "Copyright 2026 Audeo Labs",
            modelNotice: NoticeItem(id: "model", title: "kea-b-0.1",
                                    detail: "Derived from NVIDIA Parakeet v2, CC-BY-4.0. Licence and attribution."),
            thirdPartyNotices: [
                NoticeItem(id: "urbanist", title: "Urbanist",
                           detail: "The Urbanist Project Authors, SIL Open Font License 1.1."),
                NoticeItem(id: "permission-card", title: "Permission card",
                           detail: "Adapted from Scrawl and AskForPermission, MIT License."),
                NoticeItem(id: "voice-isolation", title: "Voice isolation models",
                           detail: "pyannote (MIT), WeSpeaker and LibriSpeech (CC-BY-4.0), MossFormer2 (Apache-2.0)."),
            ])
    }
}

/// A sample main window at `section`, with Transcribe in `transcribe` and Meeting showing `meeting`. The sidebar
/// lists Meeting only when the window opens at it.
public extension MainWindowModel {
    static func sample(section: MainSection = .general, status: AppStatus = .sampleReady,
                       transcribe: TranscribeState = .empty,
                       meeting: MeetingModel = .sample(.stopped, problem: .screenRecording)) -> MainWindowModel {
        let window = MainWindowModel(section: section, general: .sample(status: status), shortcuts: .sample(),
                                     dictionary: .sample(), macros: .sample(), transcribe: .sample(transcribe),
                                     meeting: meeting, runLog: .sample(), labs: .sample(), about: .sample())
        window.showsMeeting = section == .meeting
        return window
    }
}

/// A sample setup at `step`.
public extension SetupModel {
    static func sample(step: SetupStep, microphone: MicrophoneStatus = .notDetermined,
                       accessibility: AccessibilityStatus = .missing, model: ModelStatus = .ready,
                       includesModel: Bool = false, testText: String = "") -> SetupModel {
        // No build for this Mac has no size, as in the app.
        SetupModel(appName: "Sorello", step: step, steps: SetupStep.steps(includingModel: includesModel),
                   microphone: microphone, accessibility: accessibility, model: model,
                   modelSize: model == .sampleNoBuild ? 0 : sampleModelSize,
                   holdToTalk: ShortcutRecorderState(keys: .function), testText: testText)
    }
}

/// Sample Transcribe screens, with invented file names and text.
public extension TranscribeModel {
    static func sample(_ state: TranscribeState = .empty) -> TranscribeModel {
        TranscribeModel(appName: "Sorello", state: state)
    }

    /// A short invented transcript.
    static let sampleShortText = "Meet Okonkwo by the north gate at nine. Bring the 23 crates of pears, and the map."

    /// An invented transcript far longer than the screen, so the field scrolls.
    static let sampleLongText = (1...60).map { paragraph in
        ["The quick brown fox jumps over the lazy dog near the Quillon Bay ferry.",
         "Pack my box with five dozen liquor jugs, then carry it up the hill to the north gate.",
         "Sphinx of black quartz, judge my vow, said the keeper of the lighthouse at \(paragraph) o’clock.",
         "How vexingly quick daft zebras jump when the wind turns over the long field."]
            .joined(separator: " ")
    }.joined(separator: "\n\n")
}

/// Sample Meeting screens: an invented call about a harbour's ferry timetable, between no one in particular.
public extension MeetingModel {
    /// The screen at `stage`, with the conversation's lines once there is a meeting, and `problem` if given.
    static func sample(_ stage: MeetingStage = .empty, rows: [MeetingRow]? = nil,
                       problem: MeetingProblem? = nil) -> MeetingModel {
        let lines = rows ?? (stage == .empty || stage == .starting ? [] : MeetingRow.sampleConversation)
        return MeetingModel(appName: "Sorello", stage: stage, rows: lines, problem: problem)
    }
}

public extension MeetingRow {
    /// Six lines of an invented call, every one with its text.
    static let sampleConversation: [MeetingRow] = [
        MeetingRow(id: 1, time: "0:04", voice: .me, text: "Morning. Can you hear me all right?"),
        MeetingRow(id: 2, time: "0:07", voice: .them, text: "Loud and clear. Shall we start with the ferry timetable?"),
        MeetingRow(id: 3, time: "0:15", voice: .me, text: "Yes. The early boat moves to 6:40 from next month."),
        MeetingRow(id: 4, time: "0:24", voice: .them,
                   text: "That suits the north gate crew, but the bakery deliveries will need a later slot."),
        MeetingRow(id: 5, time: "0:38", voice: .me, text: "Let’s give them the 7:15 and look again in two weeks."),
        MeetingRow(id: 6, time: "0:46", voice: .them, text: "Agreed. I’ll send the new sheet round by Friday."),
    ]

    /// The conversation with Them still speaking: a last line waiting for its text.
    static let sampleWaiting = sampleConversation + [MeetingRow(id: 7, time: "0:58", voice: .them, text: nil)]

    /// A call past the hour, far longer than the field, with one very long line near its end, and Me still speaking.
    static let sampleLong: [MeetingRow] = {
        var rows: [MeetingRow] = []
        for (index, row) in (0..<12).flatMap({ _ in sampleConversation }).enumerated() {
            let seconds = 3_600 + index * 9
            rows.append(MeetingRow(id: UInt64(index + 1), time: clock(seconds), voice: row.voice, text: row.text))
        }
        rows.append(MeetingRow(id: 100, time: clock(4_300), voice: .them, text: """
            Before we finish, one more thing about the harbour: the crane on the east quay is out until the spring, \
            so anything heavier than a pallet has to come in on the afternoon tide, which means the bakery, the \
            chandlery and the school’s book order all land between three and five, and someone needs to be on the \
            gate for all of it, so if you can spare two people on Thursdays that would settle it.
            """))
        rows.append(MeetingRow(id: 101, time: clock(4_352), voice: .me, text: nil))
        return rows
    }()

    private static func clock(_ seconds: Int) -> String {
        seconds >= 3_600 ? String(format: "%d:%02d:%02d", seconds / 3_600, seconds / 60 % 60, seconds % 60)
            : String(format: "%d:%02d", seconds / 60, seconds % 60)
    }
}
