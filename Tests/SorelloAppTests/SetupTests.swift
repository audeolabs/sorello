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
        #expect(setup.isDictationPaste(SyntheticEvents.dictationPaste))
        #expect(!setup.isDictationPaste(SyntheticEvents.tag))
    }

    @Test func customRequiresConfirmationAndCancelLeavesTheBindingAlone() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let harness = Harness(directory: directory.url, defaults: suite.defaults)
        harness.app.start()
        let setup = harness.windows.setup, settings = harness.app.settings
        setup.step = .shortcut
        await eventually { setup.accessibility == .granted && harness.shortcuts.status == .running }
        setup.beginCustom()
        await eventually { harness.shortcuts.isRecording }
        harness.shortcuts.press(.key(code: KeyCode.space, modifiers: .control))
        await eventually { setup.draft?.key == KeyCode.space }
        #expect(settings.holdToTalkShortcut == .function)
        setup.cancelCustom()
        #expect(setup.draft == nil)
        #expect(settings.holdToTalkShortcut == .function)
        setup.beginCustom()
        setup.toggle(.key(KeyCode.space))
        #expect(setup.refusal == .typingKey)
        setup.toggle(.modifier(.control(.left)))
        #expect(setup.refusal == nil)
        setup.saveCustom()
        #expect(settings.holdToTalkShortcut == .key(code: KeyCode.space, modifiers: .control))
        setup.beginCustom()
        await eventually { harness.shortcuts.isRecording }
        setup.step = .test
        await eventually { !harness.shortcuts.isRecording }
        #expect(setup.draft == nil)
    }
}
