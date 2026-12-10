import AppKit
import Foundation

/// The app's entry point. `Sources/Sorello/main.swift` calls `run()` and nothing else.
public enum SorelloMain {
    /// Starts the menu-bar app, or one of the verification modes the command line asks for, and never returns.
    @MainActor
    public static func run() -> Never {
        switch LaunchMode(arguments: Array(CommandLine.arguments.dropFirst())) {
        case .app(let showsSetup):
            AppShell.run(showsSetup: showsSetup)
        case .selfTest(let files, let model, let forcesCPU, let downloads):
            SelfTest.run(files: files, model: model, forcesCPU: forcesCPU, downloads: downloads)
        case .updateTest(let feed):
            UpdateSelfTest.run(feed: feed)
        case .transcribeTest(let file, let model, let forcesCPU):
            TranscribeSelfTest.run(file: file, model: model, forcesCPU: forcesCPU)
        case .meetingTest(let me, let them, let model, let forcesCPU):
            MeetingSelfTest.run(me: me, them: them, model: model, forcesCPU: forcesCPU)
        case .screenNoteTest(let directory, let movie):
            ScreenNoteSelfTest.run(directory: directory, movie: movie)
        case .snapshots(let directory):
            WindowSnapshots.run(into: directory)
        case .usage(let message):
            Console.error(message)
            exit(64)
        }
    }
}

/// What the command line asks for (ARCHITECTURE.md, section 11).
///
///     Sorello                                      the menu-bar app
///     Sorello --no-setup                           the app, without opening setup (for verification)
///     Sorello --self-test [--model <dir> | --download] [--cpu] <wav>…
///                                                  dictate each file through the real session; exit 0 or 1. `--cpu`
///                                                  runs the encoder on the CPU, as on a Mac without a Neural Engine.
///                                                  `--download` first downloads the model into a temporary store
///     Sorello --self-test --update <feed>          run the packaged app's updater against `feed`, an http or https
///                                                  address, for this run only; install a newer build as it ends
///     Sorello --self-test --transcribe [--model <dir>] [--cpu] <file>
///                                                  transcribe an audio or video file through the Transcribe screen's
///                                                  own model, off screen; print each state and the text; exit 0 or 1
///     Sorello --self-test --meeting [--model <dir>] [--cpu] <me.wav> <them.wav>
///                                                  play the two files as a meeting's two sides through the Meeting
///                                                  screen's own model, off screen; print each stage and line and the
///                                                  transcript; exit 0 when each side has a line, 1 otherwise
///     Sorello --self-test --screen-note [--movie <file>] <dir>
///                                                  make a screen note in `dir` with marks of the test's own, from
///                                                  three seconds of the screen or from `file`; print its summary
///     Sorello --snapshots <dir>                    render the menu-bar item, windows and setup; list the menu
///
/// The app ignores arguments it does not know, because the system can pass its own when it launches an app.
nonisolated enum LaunchMode: Equatable {
    case app(showsSetup: Bool)
    case selfTest(files: [URL], model: URL?, forcesCPU: Bool, downloads: Bool = false)
    case updateTest(feed: URL)
    case transcribeTest(file: URL, model: URL?, forcesCPU: Bool)
    case meetingTest(me: URL, them: URL, model: URL?, forcesCPU: Bool)
    case screenNoteTest(directory: URL, movie: URL?)
    case snapshots(URL)
    case usage(String)

    static let usage = """
        usage: Sorello [--no-setup]
               Sorello --self-test [--model <bundle-dir> | --download] [--cpu] <file.wav>...
               Sorello --self-test --update <feed-url>
               Sorello --self-test --transcribe [--model <bundle-dir>] [--cpu] <file>
               Sorello --self-test --meeting [--model <bundle-dir>] [--cpu] <me.wav> <them.wav>
               Sorello --self-test --screen-note [--movie <file>] <output-directory>
               Sorello --snapshots <output-directory>
        """

    init(arguments: [String]) {
        guard let first = arguments.first else {
            self = .app(showsSetup: true)
            return
        }
        switch first {
        case "--self-test" where arguments.count > 1 && arguments[1] == "--update":
            // The feed alone: an updater test proves the updater, not a dictation.
            guard arguments.count == 3, let feed = URL(string: arguments[2]),
                  ["http", "https"].contains(feed.scheme?.lowercased() ?? ""), feed.host != nil else {
                self = .usage(Self.usage)
                return
            }
            self = .updateTest(feed: feed)
        case "--self-test" where arguments.count > 1 && arguments[1] == "--screen-note":
            var rest = arguments.dropFirst(2)
            var movie: URL?
            var directories: [URL] = []
            while let argument = rest.popFirst() {
                if argument == "--movie", let path = rest.popFirst() {
                    movie = URL(fileURLWithPath: path)
                } else if argument.hasPrefix("-") {
                    self = .usage(Self.usage)
                    return
                } else {
                    directories.append(URL(fileURLWithPath: argument, isDirectory: true))
                }
            }
            guard directories.count == 1, let directory = directories.first else {
                self = .usage(Self.usage)
                return
            }
            self = .screenNoteTest(directory: directory, movie: movie)
        case "--self-test" where arguments.count > 1 && arguments[1] == "--transcribe":
            // One file, through the window's way in; the model as the other self-test finds it.
            guard let given = Self.filesAndModel(arguments.dropFirst(2)), given.files.count == 1 else {
                self = .usage(Self.usage)
                return
            }
            self = .transcribeTest(file: given.files[0], model: given.model, forcesCPU: given.forcesCPU)
        case "--self-test" where arguments.count > 1 && arguments[1] == "--meeting":
            // Me's recording, then Them's, through the Meeting screen; the model as `--transcribe` finds it.
            guard let given = Self.filesAndModel(arguments.dropFirst(2)), given.files.count == 2 else {
                self = .usage(Self.usage)
                return
            }
            self = .meetingTest(me: given.files[0], them: given.files[1], model: given.model,
                                forcesCPU: given.forcesCPU)
        case "--self-test":
            var rest = arguments.dropFirst()
            var model: URL?
            var forcesCPU = false
            var downloads = false
            var files: [URL] = []
            while let argument = rest.popFirst() {
                if argument == "--cpu" {
                    forcesCPU = true
                } else if argument == "--download" {
                    downloads = true
                } else if argument == "--model" {
                    guard let path = rest.popFirst() else {
                        self = .usage(Self.usage)
                        return
                    }
                    model = URL(fileURLWithPath: path, isDirectory: true)
                } else if argument.hasPrefix("-") {
                    self = .usage(Self.usage)
                    return
                } else {
                    files.append(URL(fileURLWithPath: argument))
                }
            }
            // A model given on the command line and a download are two ways to the model; a test proves one.
            self = files.isEmpty || (downloads && model != nil) ? .usage(Self.usage)
                : .selfTest(files: files, model: model, forcesCPU: forcesCPU, downloads: downloads)
        case "--snapshots":
            guard arguments.count == 2 else {
                self = .usage(Self.usage)
                return
            }
            self = .snapshots(URL(fileURLWithPath: arguments[1], isDirectory: true))
        case "-h", "--help":
            self = .usage(Self.usage)
        default:
            self = .app(showsSetup: !arguments.contains("--no-setup"))
        }
    }

    /// The files, `--model <dir>` and `--cpu`, in any order; nil for anything else.
    private static func filesAndModel(_ arguments: ArraySlice<String>)
        -> (files: [URL], model: URL?, forcesCPU: Bool)? {
        var rest = arguments
        var model: URL?
        var forcesCPU = false
        var files: [URL] = []
        while let argument = rest.popFirst() {
            if argument == "--cpu" {
                forcesCPU = true
            } else if argument == "--model", let path = rest.popFirst() {
                model = URL(fileURLWithPath: path, isDirectory: true)
            } else if argument.hasPrefix("-") {
                return nil
            } else {
                files.append(URL(fileURLWithPath: argument))
            }
        }
        return (files, model, forcesCPU)
    }
}

/// The two command-line modes' output. Only the self-test and the snapshots write here, for the person who ran them:
/// the text a synthetic recording would have inserted, timings and file names. The app itself never does.
nonisolated enum Console {
    static func line(_ text: String) {
        FileHandle.standardOutput.write(Data((text + "\n").utf8))
    }

    static func error(_ text: String) {
        FileHandle.standardError.write(Data((text + "\n").utf8))
    }
}
