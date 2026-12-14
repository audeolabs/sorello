import DesignCore
import SwiftUI

/// The windows' scenes for the snapshot tool: every section of the main window with invented data and its empty and
/// error states, the Transcribe screen in every state, and each setup step. The menu is the system's to draw;
/// `StatusMenuSnapshots` lists its states as text. Main window sections are drawn tall enough to
/// show all their content, and again at the window's minimum size, where nothing may be clipped. Clock-driven
/// animations are held at `frozenPhase`, so every render of a scene is the same picture.
public enum ScreenSnapshots {
    /// Where the scenes hold the preparing dot and the glacier line: the line's segment in the middle of its travel.
    public static let frozenPhase = 0.4

    /// Every window scene, in the order the tool writes them.
    public static var scenes: [SnapshotScene] {
        mainWindow + transcribe + meeting + setup
    }

    // MARK: Main window

    private static var mainWindow: [SnapshotScene] {
        let problems = AppStatus(model: .failed(.couldNotLoad), microphone: .denied, accessibility: .missing)
        let preparing = AppStatus(model: .preparing, microphone: .notDetermined, accessibility: .granted)
        var scenes: [SnapshotScene] = [
            main("general", height: 1060, .sample(section: .general)),
            // A build that can update itself: General has the switch for the daily check.
            main("general-updates", height: 1120, window(.general) { window in
                window.general.offersUpdates = true
                window.general.toggles[.checkForUpdates] = true
                return window
            }),
            // A Bluetooth default, with the built-in microphone standing in for it.
            main("general-bluetooth", height: 1120, window(.general) { window in
                window.general.defaultMicrophoneName = "Sample Headphones"
                window.general.standInMicrophoneName = "Built-in Microphone"
                return window
            }),
            main("general-problems", height: 1100, .sample(section: .general, status: problems)),
            main("general-preparing", height: 640, .sample(section: .general, status: preparing)),
            main("general-cpu", height: 640, window(.general) { $0.generalReplaced(.sample(hardware: .processor)) }),
            main("general-cpu-preparing", height: 640,
                 window(.general) { $0.generalReplaced(.sample(status: preparing, hardware: .processor)) }),
            main("general-not-downloaded", height: 640, .sample(section: .general, status: model(.sampleNotDownloaded))),
            main("general-downloading", height: 640, .sample(section: .general, status: model(.sampleDownloading))),
            main("general-download-failed", height: 640,
                 .sample(section: .general, status: model(.sampleDownloadFailed))),
            main("general-download-full-disk", height: 640, .sample(section: .general, status: model(
                .notDownloaded(.failed(.disk, size: sampleModelSize))))),
            main("general-no-build", height: 640, .sample(section: .general, status: model(.sampleNoBuild))),
            main("shortcuts", height: 720, .sample(section: .shortcuts)),
            main("shortcuts-recording", height: 760, window(.shortcuts) { $0.shortcutsReplaced(.sample(recording: true)) }),
            main("shortcuts-prompt", height: 720, window(.shortcuts) { $0.shortcutsReplaced(.sample(doubleTap: .prompt)) }),
            main("shortcuts-off", height: 720, window(.shortcuts) { $0.shortcutsReplaced(.sample(doubleTap: .off)) }),
            main("dictionary", height: 940, .sample(section: .dictionary)),
            main("dictionary-refusing", height: 960, window(.dictionary) { $0.dictionaryReplaced(.sampleRefusing()) }),
            main("dictionary-sounds-like", height: 1000,
                 window(.dictionary) { $0.dictionaryReplaced(.sampleEditingSoundsLike()) }),
            main("dictionary-needs-model", height: 960, window(.dictionary) { $0.dictionaryReplaced(.sampleNeedsModel()) }),
            main("dictionary-empty", height: 700, window(.dictionary) { $0.dictionaryReplaced(.sampleEmpty()) }),
            main("macros", height: 640, .sample(section: .macros)),
            main("macros-editing", height: 700, window(.macros) { $0.macrosReplaced(.sample(editing: true)) }),
            main("macros-empty", height: 640, window(.macros) { $0.macrosReplaced(MacrosModel(macros: [])) }),
            main("runlog", height: 760, .sample(section: .runLog)),
            main("runlog-empty", height: 640, window(.runLog) { $0.runLogReplaced(RunLogModel(items: [])) }),
            main("runlog-off", height: 640, window(.runLog) { $0.runLogReplaced(RunLogModel(items: [], isEnabled: false)) }),
            main("labs", height: 640, .sample(section: .labs)),
            main("labs-empty", height: 640, window(.labs) { $0.labsReplaced(LabsModel()) }),
            // Meeting transcripts on: the switch in Labs, and the section in the sidebar.
            main("labs-meeting", height: 640, window(.labs) { window in
                let labs = window.labsReplaced(.sampleMeeting())
                labs.showsMeeting = true
                return labs
            }),
            main("labs-voice-download", height: 760,
                 window(.labs) { $0.labsReplaced(.sampleVoiceIsolation(.download(.notStarted(size: 137_384_470)))) }),
            main("labs-voice-downloading", height: 760, window(.labs) {
                $0.labsReplaced(.sampleVoiceIsolation(.download(.downloading(received: 64_000_000, size: 137_384_470))))
            }),
            main("labs-voice-download-failed", height: 760, window(.labs) {
                $0.labsReplaced(.sampleVoiceIsolation(.download(.failed(.connection, size: 137_384_470))))
            }),
            main("labs-voice-missing", height: 760, window(.labs) { $0.labsReplaced(.sampleVoiceIsolation(.missing)) }),
            main("labs-voice-recording", height: 760, window(.labs) {
                $0.labsReplaced(.sampleVoiceIsolation(.ready(overlapAvailable: true),
                    enrollment: .recording(elapsedSeconds: 5.5, targetSeconds: 10, level: 0.6)))
            }),
            main("labs-voice-enrolled", height: 760, window(.labs) {
                $0.labsReplaced(.sampleVoiceIsolation(.ready(overlapAvailable: true),
                                                      enrollment: .enrolled(micCount: 2, hasTemporaryShift: true)))
            }),
            main("about", height: 860, .sample(section: .about)),
            main("about-updates", height: 860, window(.about) { window in
                window.about.checksForUpdates = true
                return window
            }),
        ]
        let minimum = WindowChrome.Kind.main.minimumSize
        for section in MainSection.allCases {
            scenes.append(SnapshotScene(name: "main-minimum-\(section.slug)", size: minimum) {
                MainWindowView(model: .sample(section: section, status: problems))
                    .environment(\.frozenAnimationPhase, frozenPhase)
            })
        }
        return scenes
    }

    private static func main(_ name: String, height: CGFloat, _ model: @autoclosure @escaping () -> MainWindowModel)
        -> SnapshotScene {
        SnapshotScene(name: "main-\(name)",
                      size: CGSize(width: WindowChrome.Kind.main.defaultSize.width, height: height)) {
            MainWindowView(model: model())
                .environment(\.frozenAnimationPhase, frozenPhase)
        }
    }

    private static func window(_ section: MainSection, _ change: (MainWindowModel) -> MainWindowModel) -> MainWindowModel {
        change(.sample(section: section))
    }

    /// Everything granted, with the model as given.
    private static func model(_ model: ModelStatus) -> AppStatus {
        AppStatus(model: model, microphone: .granted, accessibility: .granted)
    }

    // MARK: Setup

    private static var setup: [SnapshotScene] {
        let rightOption = SetupModel.sample(step: .shortcut, microphone: .granted, accessibility: .granted)
        rightOption.holdToTalk = .rightOption
        let custom = SetupModel.sample(step: .shortcut, microphone: .granted, accessibility: .granted)
        custom.beginCustom()
        custom.toggle(.modifier(.command(.right)))
        let unavailable = SetupModel.sample(step: .test, microphone: .granted, accessibility: .granted)
        unavailable.shortcutStatus = .unavailable
        let sided = SetupModel.sample(step: .test, microphone: .granted, accessibility: .granted)
        sided.holdToTalk = SetupChord(modifiers: [.option(.right), .command(.left)])
        let success = SetupModel.sample(step: .test, microphone: .granted, accessibility: .granted)
        success.isDictationPaste = { true }
        success.editTest("I’ll bring the coffee.")
        let preparing = ModelStatus.preparing
        let scenes: [(String, SetupModel)] = [
            ("welcome", .sample(step: .welcome, model: .sampleNotDownloaded)),
            ("shortcut-right", rightOption),
            ("shortcut-custom", custom),
            ("test-missing", .sample(step: .test)),
            ("microphone", .sample(step: .access)),
            ("microphone-denied", .sample(step: .access, microphone: .denied)),
            ("microphone-granted", .sample(step: .access, microphone: .granted)),
            ("accessibility", .sample(step: .access, microphone: .granted)),
            ("accessibility-granted", .sample(step: .access, microphone: .granted, accessibility: .granted)),
            ("shortcut", .sample(step: .shortcut, microphone: .granted, accessibility: .granted)),
            ("shortcut-longest", longestShortcut()),
            ("test", .sample(step: .test, microphone: .granted, accessibility: .granted)),
            ("test-preparing", .sample(step: .test, microphone: .granted, accessibility: .granted, model: preparing)),
            ("test-done", success),
            ("test-shortcuts-unavailable", unavailable),
            ("test-sided", sided),
            ("test-failed", .sample(step: .test, microphone: .granted, accessibility: .granted,
                                    model: .failed(.couldNotLoad))),
            ("test-full", .sample(step: .test, microphone: .granted, accessibility: .granted,
                                  testText: fullTestField)),
            ("model", .sample(step: .welcome, model: .sampleNotDownloaded)),
            ("model-downloading", .sample(step: .welcome, model: .sampleDownloading)),
            ("model-failed", .sample(step: .welcome, model: .sampleDownloadFailed)),
            ("model-done", .sample(step: .welcome, model: .preparing)),
            ("model-no-build", .sample(step: .welcome, model: .sampleNoBuild)),
            ("test-downloading", .sample(step: .test, microphone: .granted, accessibility: .granted,
                                         model: .sampleDownloading)),
            ("test-not-downloaded", .sample(step: .test, microphone: .granted, accessibility: .granted,
                                            model: .sampleNotDownloaded)),
        ]
        return scenes.map { name, model in
            SnapshotScene(name: "setup-\(name)", size: WindowChrome.Kind.setup.defaultSize) {
                SetupView(model: model)
                    .environment(\.frozenAnimationPhase, frozenPhase)
            }
        }
    }
}

extension ScreenSnapshots {
    // MARK: Transcribe

    /// Every state of the Transcribe screen in the main window at its default size, with a file held over the empty
    /// screen, long and short files, short and very long text, a long file name and each failure; then the states with
    /// the most in them again at the window's minimum size, where nothing may be clipped.
    static var transcribe: [SnapshotScene] {
        let file = "harbour-meeting.m4a"
        let longName = "Quillon Bay harbour committee, second reading of the north gate proposal, full session.mov"
        var scenes: [(String, TranscribeState, Bool)] = [
            ("empty", .empty, false),
            ("empty-file-over", .empty, true),
            ("preparing", .preparing(file: file), false),
            ("transcribing", .transcribing(file: file, read: 250, length: 3482), false),
            ("transcribing-hours-early", .transcribing(file: file, read: 250, length: 4682), false),
            ("transcribing-hours-late", .transcribing(file: file, read: 4410, length: 4682), false),
            ("transcribing-starting", .transcribing(file: file, read: 0, length: 0), false),
            ("done", .done(file: file, text: TranscribeModel.sampleShortText), false),
            ("done-file-over", .done(file: file, text: TranscribeModel.sampleShortText), true),
            ("done-long", .done(file: file, text: TranscribeModel.sampleLongText), false),
            ("long-name", .transcribing(file: longName, read: 250, length: 3482), false),
            ("done-long-name", .done(file: longName, text: TranscribeModel.sampleShortText), false),
            ("nothing-heard", .nothingHeard(file: file), false),
        ]
        for reason in TranscribeFailure.allCases {
            scenes.append(("failed-\(slug(reason))", .failed(file: file, reason: reason), false))
        }
        var all = scenes.map { name, state, fileOver in
            SnapshotScene(name: "main-transcribe-\(name)", size: WindowChrome.Kind.main.defaultSize) {
                MainWindowView(model: .sample(section: .transcribe, transcribe: state), transcribeFileOver: fileOver)
                    .environment(\.frozenAnimationPhase, frozenPhase)
            }
        }
        let crowded: [(String, TranscribeState)] = [
            ("transcribing", .transcribing(file: longName, read: 4410, length: 4682)),
            ("done", .done(file: longName, text: TranscribeModel.sampleLongText)),
            ("failed-unreadable", .failed(file: longName, reason: .unreadable)),
            ("failed-model-missing", .failed(file: longName, reason: .modelMissing)),
        ]
        all += crowded.map { name, state in
            SnapshotScene(name: "main-minimum-transcribe-\(name)", size: WindowChrome.Kind.main.minimumSize) {
                MainWindowView(model: .sample(section: .transcribe, transcribe: state), transcribeFileOver: false)
                    .environment(\.frozenAnimationPhase, frozenPhase)
            }
        }
        return all
    }

    private static func slug(_ reason: TranscribeFailure) -> String {
        switch reason {
        case .unreadable: "unreadable"
        case .cannotOpen: "cannot-open"
        case .modelMissing: "model-missing"
        case .noModelForThisMac: "no-model"
        case .modelUnavailable: "model-unavailable"
        case .failed: "failed"
        }
    }
}

/// More dictation than setup's test field shows at once, so it scrolls.
private let fullTestField = Array(repeating: "Pack my box with five dozen liquor jugs, then carry it up the hill.",
                                  count: 8).joined(separator: " ")

/// Setup's shortcut step holding the longest shortcut there can be: fn and both sides of every modifier.
private func longestShortcut() -> SetupModel {
    let model = SetupModel.sample(step: .shortcut, microphone: .granted, accessibility: .granted)
    model.holdToTalk = SetupChord(modifiers: [
        .function, .control(.left), .control(.right), .option(.left), .option(.right), .shift(.left), .shift(.right),
        .command(.left), .command(.right),
    ])
    return model
}

private extension MainSection {
    var slug: String {
        switch self {
        case .general: "general"
        case .shortcuts: "shortcuts"
        case .dictionary: "dictionary"
        case .macros: "macros"
        case .transcribe: "transcribe"
        case .meeting: "meeting"
        case .runLog: "runlog"
        case .labs: "labs"
        case .about: "about"
        }
    }
}

extension ScreenSnapshots {
    // MARK: Meeting

    /// Every stage of the Meeting screen in the main window at its default size: empty, with a problem that has a
    /// remedy and one that has none, starting, listening with a line waiting for its text, stopped, stopped by
    /// itself with its notice, resuming, and a long transcript; then the empty screen with a problem at the window's minimum
    /// size. The loop over the sections draws the stopped screen at the minimum size too.
    static var meeting: [SnapshotScene] {
        let finishing = MeetingModel.sample(.stopped, rows: MeetingRow.sampleWaiting)
        finishing.isFinishing = true
        let scenes: [(String, MeetingModel)] = [
            ("finishing", finishing),
            ("empty", .sample()),
            ("empty-screen-recording", .sample(problem: .screenRecording)),
            ("empty-no-model", .sample(problem: .noModelForThisMac)),
            ("starting", .sample(.starting)),
            ("listening", .sample(.listening, rows: MeetingRow.sampleWaiting)),
            ("stopped", .sample(.stopped)),
            ("stopped-interrupted", .sample(.stopped, problem: .interrupted)),
            ("resuming", .sample(.starting, rows: MeetingRow.sampleConversation)),
            ("long", .sample(.listening, rows: MeetingRow.sampleLong)),
        ]
        var all = scenes.map { name, meeting in
            SnapshotScene(name: "main-meeting-\(name)", size: WindowChrome.Kind.main.defaultSize) {
                MainWindowView(model: .sample(section: .meeting, meeting: meeting))
                    .environment(\.frozenAnimationPhase, frozenPhase)
            }
        }
        all.append(SnapshotScene(name: "main-minimum-meeting-empty", size: WindowChrome.Kind.main.minimumSize) {
            MainWindowView(model: .sample(section: .meeting, meeting: .sample(problem: .screenRecording)))
                .environment(\.frozenAnimationPhase, frozenPhase)
        })
        return all
    }
}

private extension MainWindowModel {
    func generalReplaced(_ general: GeneralModel) -> MainWindowModel {
        MainWindowModel(section: section, general: general, shortcuts: shortcuts, dictionary: dictionary,
                        macros: macros, transcribe: transcribe, runLog: runLog, labs: labs, about: about)
    }

    func labsReplaced(_ labs: LabsModel) -> MainWindowModel {
        MainWindowModel(section: section, general: general, shortcuts: shortcuts, dictionary: dictionary,
                        macros: macros, transcribe: transcribe, runLog: runLog, labs: labs, about: about)
    }

    func shortcutsReplaced(_ shortcuts: ShortcutsModel) -> MainWindowModel {
        MainWindowModel(section: section, general: general, shortcuts: shortcuts, dictionary: dictionary,
                        macros: macros, transcribe: transcribe, runLog: runLog, labs: labs, about: about)
    }

    func dictionaryReplaced(_ dictionary: DictionaryModel) -> MainWindowModel {
        MainWindowModel(section: section, general: general, shortcuts: shortcuts, dictionary: dictionary,
                        macros: macros, transcribe: transcribe, runLog: runLog, labs: labs, about: about)
    }

    func macrosReplaced(_ macros: MacrosModel) -> MainWindowModel {
        MainWindowModel(section: section, general: general, shortcuts: shortcuts, dictionary: dictionary,
                        macros: macros, transcribe: transcribe, runLog: runLog, labs: labs, about: about)
    }

    func runLogReplaced(_ runLog: RunLogModel) -> MainWindowModel {
        MainWindowModel(section: section, general: general, shortcuts: shortcuts, dictionary: dictionary,
                        macros: macros, transcribe: transcribe, runLog: runLog, labs: labs, about: about)
    }
}
