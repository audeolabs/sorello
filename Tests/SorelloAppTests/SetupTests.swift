import AppKit
import DictationCore
import MacPlatform
import SorelloUI
import Testing
@testable import SorelloApp

@MainActor
struct SetupTests {
    @Test(arguments: [true, false])
    func permissionRepairsShareOnePageAfterFirstLaunch(missingMicrophone: Bool) async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let microphone = AskingMicrophone()
        microphone.answer(missingMicrophone ? .denied : .granted)
        let harness = Harness(directory: directory.url, defaults: suite.defaults,
                              trusted: missingMicrophone, microphone: microphone)
        harness.app.start()
        let setup = harness.windows.setup
        await eventually {
            setup.microphone == (missingMicrophone ? .denied : .granted)
                && setup.accessibility == (missingMicrophone ? .granted : .missing)
        }
        #expect(harness.windows.setupStartStep == .welcome)
        harness.app.settings.setupCompleted = true
        #expect(harness.windows.setupIsNeeded)
        harness.windows.prepareSetup()
        #expect(setup.step == .access)
        setup.step = .shortcut
        setup.beginCustom()
        if !missingMicrophone {
            #expect(!harness.shortcuts.isRecording)
            setup.toggle(.modifier(.option(.right)))
            setup.saveCustom()
            #expect(harness.app.settings.holdToTalkShortcut == .modifiers([.rightOption]))
        }
        setup.cancelCustom()
    }

    @Test func setupEditsTheRealPreferencesAndValidatesPresets() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let harness = Harness(directory: directory.url, defaults: suite.defaults)
        harness.app.start()
        let setup = harness.windows.setup, settings = harness.app.settings
        setup.step = .shortcut
        settings.tapToToggleShortcut = .modifiers([.rightOption])
        setup.choose(.rightOption)
        #expect(settings.holdToTalkShortcut == .function)
        #expect(setup.refusal == .alreadyUsed(by: .tapToToggle))
        settings.tapToToggleShortcut = nil
        setup.choose(.rightOption)
        await eventually { setup.holdToTalk == .rightOption }
        #expect(settings.holdToTalkShortcut == .modifiers([.rightOption]))
        #expect(setup.refusal == nil)
        setup.choose(.function)
        await eventually { setup.holdToTalk == .function }
        setup.actions.setKeepRunLog(false)
        #expect(!settings.keepRunLog)
        await eventually { !setup.keepRunLog }
        #expect(!WindowModels.isDictationPaste(nil))
    }

    /// Use a private pasteboard and constructed key events. No events go on a queue.
    @Test func trialAcceptsOnlyFreshDictationInItsFocusedField() throws {
        _ = NSApplication.shared
        let setup = SetupModel.sample(step: .test, microphone: .granted, accessibility: .granted)
        let window = WindowPresenter.setupWindow(setup, title: "Sorello Test")
        defer { window.close() }
        window.contentView?.layoutSubtreeIfNeeded()
        let field = try #require(window.firstResponder as? NSTextView)
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let words = "I’ll bring the coffee."
        try #require(board.setString(words, forType: .string))
        let menu = MainMenu.make(appName: "Sorello Test", target: nil).bar
        let item = try #require(menu.items.flatMap { $0.submenu?.items ?? [] }.first {
            $0.action == #selector(NSText.paste(_:))
        })
        // Redirect only the pasteboard read. AppKit still dispatches Edit > Paste and edits the real field.
        let target = TrialPaste(window: window, board: board)
        item.target = target
        defer { withExtendedLifetime(target) {} }
        let edit = try #require(item.menu)
        for fresh in [false, true] {
            field.setSelectedRange(NSRange(location: 0, length: 0))
            let keys = try #require(SystemKeyPoster.events(key: KeyCode.ansiV, modifiers: .command, dictation: fresh))
            let event = try #require(NSEvent(cgEvent: keys.down))
            #expect(WindowModels.isDictationPaste(event) == fresh)
            setup.isDictationPaste = { WindowModels.isDictationPaste(event) }
            edit.performActionForItem(at: edit.index(of: item))
            #expect(setup.testText == words)
            #expect(setup.isReady == fresh)
        }
        window.contentView?.layoutSubtreeIfNeeded()
        setup.resetTest()
        window.contentView?.layoutSubtreeIfNeeded()
        #expect(setup.testText.isEmpty && !setup.isReady)
        #expect(window.firstResponder is NSTextView)
    }

    @Test func leavingSetupReleasesOnlyItsOwnKeyboardCapture() async throws {
        _ = NSApplication.shared
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let harness = Harness(directory: directory.url, defaults: suite.defaults)
        harness.app.start()
        let setup = harness.windows.setup
        setup.step = .shortcut
        let presenter = WindowPresenter(dock: RecordingDock())
        presenter.showSetup(setup, title: "Sorello Test")
        defer { presenter.closeSetup() }
        let window = try #require(presenter.window(.setup))
        await eventually { setup.accessibility == .granted && setup.shortcutStatus == .running }
        setup.beginCustom()
        setup.recordKeys()
        await eventually { harness.shortcuts.isRecording }
        NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
        #expect(!harness.shortcuts.isRecording)
        #expect(harness.app.settings.holdToTalkShortcut == .function)
        harness.windows.record(.holdToTalk)
        await eventually { harness.shortcuts.isRecording }
        setup.cancelCustom()
        #expect(harness.shortcuts.isRecording)
        harness.windows.cancelRecording(.holdToTalk)
    }

    @Test func setupCanRestartAStoppedMonitorEvenWhenAlreadyTrusted() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let harness = Harness(directory: directory.url, defaults: suite.defaults)
        // Both launch and the initial trust notification try to install the tap.
        harness.shortcuts.startStatus = .needsAccessibility
        harness.app.start()
        let setup = harness.windows.setup
        await eventually { setup.accessibility == .granted && setup.shortcutStatus == .unavailable }
        harness.shortcuts.startStatus = .running
        setup.actions.retryShortcuts()
        await eventually { setup.shortcutStatus == .running }
        #expect(harness.shortcuts.status == .running)
    }

    @Test func customRequiresConfirmationAndCancelLeavesTheBindingAlone() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let harness = Harness(directory: directory.url, defaults: suite.defaults)
        harness.app.start()
        let setup = harness.windows.setup, settings = harness.app.settings
        setup.step = .shortcut
        await eventually { setup.accessibility == .granted && harness.shortcuts.status == .running }
        setup.beginCustom()
        setup.recordKeys()
        await eventually { harness.shortcuts.isRecording }
        harness.shortcuts.press(.key(code: KeyCode.space, modifiers: .control))
        await eventually { setup.draft?.key == KeyCode.space }
        #expect(settings.holdToTalkShortcut == .function)
        setup.cancelCustom()
        #expect(setup.draft == nil)
        #expect(settings.holdToTalkShortcut == .function)
        setup.beginCustom()
        setup.recordKeys()
        await eventually { harness.shortcuts.isRecording }
        setup.toggle(.key(KeyCode.space))
        #expect(!harness.shortcuts.isRecording)
        #expect(setup.refusal == .typingKey)
        setup.toggle(.modifier(.control(.left)))
        #expect(setup.refusal == nil)
        let chosen = setup.draft
        setup.recordKeys()
        await eventually { harness.shortcuts.isRecording }
        harness.shortcuts.press(nil)
        await eventually { !setup.isRecording }
        #expect(setup.draft == chosen)
        setup.saveCustom()
        #expect(settings.holdToTalkShortcut == .key(code: KeyCode.space, modifiers: .control))
        setup.beginCustom()
        setup.recordKeys()
        await eventually { harness.shortcuts.isRecording }
        setup.step = .test
        await eventually { !harness.shortcuts.isRecording }
        #expect(setup.draft == nil)
    }
}

@MainActor
private final class TrialPaste: NSObject {
    let window: NSWindow
    let board: NSPasteboard

    init(window: NSWindow, board: NSPasteboard) {
        self.window = window
        self.board = board
    }

    @objc func paste(_ sender: Any?) {
        guard let field = window.firstResponder as? NSTextView else {
            Issue.record("Trial lost focus")
            return
        }
        #expect(field.readSelection(from: board))
    }
}
