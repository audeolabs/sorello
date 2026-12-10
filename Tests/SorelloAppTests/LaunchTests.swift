import DictationCore
import Foundation
import Testing
@testable import SorelloApp

@Suite struct LaunchModeTests {
    @Test func theAppIgnoresArgumentsItDoesNotKnow() {
        #expect(LaunchMode(arguments: []) == .app(showsSetup: true))
        #expect(LaunchMode(arguments: ["-NSDocumentRevisionsDebugMode", "YES"]) == .app(showsSetup: true))
        #expect(LaunchMode(arguments: ["--no-setup"]) == .app(showsSetup: false))
    }

    @Test func theSelfTestTakesFilesAndAModel() {
        #expect(LaunchMode(arguments: ["--self-test", "a.wav", "b.wav"])
                == .selfTest(files: [URL(fileURLWithPath: "a.wav"), URL(fileURLWithPath: "b.wav")], model: nil,
                             forcesCPU: false))
        #expect(LaunchMode(arguments: ["--self-test", "--model", "/m", "a.wav"])
                == .selfTest(files: [URL(fileURLWithPath: "a.wav")], model: URL(fileURLWithPath: "/m", isDirectory: true),
                             forcesCPU: false))
        #expect(LaunchMode(arguments: ["--self-test"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--model"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--fast", "a.wav"]) == .usage(LaunchMode.usage))
    }

    /// `--cpu` forces the encoder onto the CPU, wherever it stands among the options; it is not a file.
    @Test func theSelfTestCanForceTheCPU() {
        let file = URL(fileURLWithPath: "a.wav"), model = URL(fileURLWithPath: "/m", isDirectory: true)
        #expect(LaunchMode(arguments: ["--self-test", "--cpu", "a.wav"])
                == .selfTest(files: [file], model: nil, forcesCPU: true))
        #expect(LaunchMode(arguments: ["--self-test", "--model", "/m", "a.wav", "--cpu"])
                == .selfTest(files: [file], model: model, forcesCPU: true))
        #expect(LaunchMode(arguments: ["--self-test", "--cpu"]) == .usage(LaunchMode.usage), "Still needs a file")
        #expect(LaunchMode(arguments: ["--cpu"]) == .app(showsSetup: true), "The app itself cannot be forced")
    }

    /// `--download` makes the packaged app download its model into a temporary store first; it is one way to the
    /// model, so it does not go with `--model`.
    @Test func theSelfTestCanDownloadTheModel() {
        let file = URL(fileURLWithPath: "a.wav")
        #expect(LaunchMode(arguments: ["--self-test", "--download", "a.wav"])
                == .selfTest(files: [file], model: nil, forcesCPU: false, downloads: true))
        #expect(LaunchMode(arguments: ["--self-test", "a.wav", "--download", "--cpu"])
                == .selfTest(files: [file], model: nil, forcesCPU: true, downloads: true))
        #expect(LaunchMode(arguments: ["--self-test", "--download", "--model", "/m", "a.wav"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--download"]) == .app(showsSetup: true), "The app itself downloads only when asked")
    }

    /// `--screen-note` makes one note in the directory given, from the screen or from the movie `--movie` gives.
    @Test func theSelfTestCanMakeAScreenNote() {
        let directory = URL(fileURLWithPath: "/notes", isDirectory: true), movie = URL(fileURLWithPath: "/m.mov")
        #expect(LaunchMode(arguments: ["--self-test", "--screen-note", "/notes"])
                == .screenNoteTest(directory: directory, movie: nil))
        #expect(LaunchMode(arguments: ["--self-test", "--screen-note", "--movie", "/m.mov", "/notes"])
                == .screenNoteTest(directory: directory, movie: movie))
        #expect(LaunchMode(arguments: ["--self-test", "--screen-note"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--screen-note", "/a", "/b"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--screen-note", "--cpu", "/a"]) == .usage(LaunchMode.usage))
    }

    /// `--transcribe` runs one file through the Transcribe screen's model, with the model found as the other self-test finds
    /// it, or the one `--model` gives, and `--cpu` as there.
    @Test func theSelfTestCanTranscribeAFileThroughTheWindow() {
        let file = URL(fileURLWithPath: "talk.m4a"), model = URL(fileURLWithPath: "/m", isDirectory: true)
        #expect(LaunchMode(arguments: ["--self-test", "--transcribe", "talk.m4a"])
                == .transcribeTest(file: file, model: nil, forcesCPU: false))
        #expect(LaunchMode(arguments: ["--self-test", "--transcribe", "--model", "/m", "--cpu", "talk.m4a"])
                == .transcribeTest(file: file, model: model, forcesCPU: true))
        #expect(LaunchMode(arguments: ["--self-test", "--transcribe", "talk.m4a", "--cpu"])
                == .transcribeTest(file: file, model: nil, forcesCPU: true))
        #expect(LaunchMode(arguments: ["--self-test", "--transcribe"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--transcribe", "a.wav", "b.wav"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--transcribe", "--model"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--transcribe", "--download", "a.wav"])
                == .usage(LaunchMode.usage), "It never downloads")
        #expect(LaunchMode(arguments: ["--transcribe", "a.wav"]) == .app(showsSetup: true))
    }

    /// `--meeting` plays two recordings as a meeting's two sides, Me then Them, with the model as `--transcribe` finds
    /// it and `--cpu` as there.
    @Test func theSelfTestCanTranscribeAMeeting() {
        let me = URL(fileURLWithPath: "me.wav"), them = URL(fileURLWithPath: "them.wav")
        let model = URL(fileURLWithPath: "/m", isDirectory: true)
        #expect(LaunchMode(arguments: ["--self-test", "--meeting", "me.wav", "them.wav"])
                == .meetingTest(me: me, them: them, model: nil, forcesCPU: false))
        #expect(LaunchMode(arguments: ["--self-test", "--meeting", "--model", "/m", "--cpu", "me.wav", "them.wav"])
                == .meetingTest(me: me, them: them, model: model, forcesCPU: true))
        #expect(LaunchMode(arguments: ["--self-test", "--meeting", "me.wav", "--cpu", "them.wav"])
                == .meetingTest(me: me, them: them, model: nil, forcesCPU: true))
        #expect(LaunchMode(arguments: ["--self-test", "--meeting"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--meeting", "me.wav"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--meeting", "a.wav", "b.wav", "c.wav"]) == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--meeting", "me.wav", "them.wav", "--model"])
                == .usage(LaunchMode.usage))
        #expect(LaunchMode(arguments: ["--self-test", "--meeting", "--download", "me.wav", "them.wav"])
                == .usage(LaunchMode.usage), "It never downloads")
        #expect(LaunchMode(arguments: ["--meeting", "me.wav", "them.wav"]) == .app(showsSetup: true))
        #expect(LaunchMode.usage.contains(
            "Sorello --self-test --meeting [--model <bundle-dir>] [--cpu] <me.wav> <them.wav>"))
    }

    @Test func snapshotsTakeOneDirectory() {
        #expect(LaunchMode(arguments: ["--snapshots", "/tmp/out"]) == .snapshots(URL(fileURLWithPath: "/tmp/out", isDirectory: true)))
        #expect(LaunchMode(arguments: ["--snapshots"]) == .usage(LaunchMode.usage))
    }
}

@Suite struct AppInfoTests {
    /// An invented pin, as `Models/model.lock.json` is laid out.
    static let pin = Data("""
        {"model": "kea-test", "manifest": "bundle.json", "source": "https://models.example.com/resolve/0123",
         "builds": [{"directory": "macos26", "manifest_sha256": "\(String(repeating: "c3", count: 32))",
                     "bytes": 4096, "requires": {"macos": "26.0"}}]}
        """.utf8)

    /// An app bundle with the identity and resources every build has: the pin and the model's notices.
    static func makeApp(in directory: URL) throws -> URL {
        let app = directory.appendingPathComponent("Example.app", isDirectory: true)
        let resources = app.appendingPathComponent("Contents/Resources", isDirectory: true)
        try FileManager.default.createDirectory(at: resources.appendingPathComponent("ModelNotices"),
                                                withIntermediateDirectories: true)
        let plist: [String: Any] = ["CFBundleIdentifier": "com.example.dictation", "CFBundleName": "Example",
                                    "CFBundleDisplayName": "Example Dev", "CFBundleShortVersionString": "1.2.3",
                                    "CFBundleVersion": "45", "NSHumanReadableCopyright": "Copyright Example",
                                    "CFBundlePackageType": "APPL"]
        try PropertyListSerialization.data(fromPropertyList: plist, format: .xml, options: 0)
            .write(to: app.appendingPathComponent("Contents/Info.plist"))
        try pin.write(to: resources.appendingPathComponent("model.lock.json"))
        try Data("notice".utf8).write(to: resources.appendingPathComponent("ModelNotices/NOTICE"))
        return app
    }

    /// An app that downloads its model has the pin and the model's notices, and no model of its own.
    @Test func readsTheIdentityThePinAndTheNoticesFromAnAppBundle() throws {
        let directory = try TemporaryDirectory()
        let bundle = try #require(Bundle(url: try Self.makeApp(in: directory.url)))
        let info = AppInfo(bundle: bundle)
        #expect(info.name == "Example Dev")
        #expect(info.version == "1.2.3")
        #expect(info.build == "45")
        #expect(info.copyright == "Copyright Example")
        #expect(info.bundleIdentifier == "com.example.dictation")
        #expect(info.modelDirectory == nil)
        #expect(info.pin?.builds.map(\.directory) == ["macos26"])
        #expect(info.modelName == "kea-test", "The model's name comes from the pin")
        #expect(info.modelNotices.map(\.lastPathComponent) == ["NOTICE"])
    }

    /// An app built with `SORELLO_MODEL_DIR` carries the model too; its name and notices still come from the pin and
    /// the notices' own directory.
    @Test func findsACarriedModel() throws {
        let directory = try TemporaryDirectory()
        let app = try Self.makeApp(in: directory.url)
        let model = app.appendingPathComponent("Contents/Resources/Model", isDirectory: true)
        try FileManager.default.createDirectory(at: model, withIntermediateDirectories: true)
        try JSONSerialization.data(withJSONObject: ["base_model": "kea-other"])
            .write(to: model.appendingPathComponent("bundle.json"))
        let info = AppInfo(bundle: try #require(Bundle(url: app)))
        #expect(info.modelDirectory?.standardizedFileURL.path == model.standardizedFileURL.path)
        #expect(info.modelName == "kea-test")
        #expect(info.modelNotices.map(\.lastPathComponent) == ["NOTICE"])
    }

    @Test func aBuildTreeHasNoIdentityToKeepDataUnder() throws {
        let directory = try TemporaryDirectory()
        let bundle = try #require(Bundle(url: directory.url))
        let info = AppInfo(bundle: bundle)
        #expect(info.bundleIdentifier == nil)
        #expect(info.modelDirectory == nil)
        #expect(info.pin == nil)
    }
}
