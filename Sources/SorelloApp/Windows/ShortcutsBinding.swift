import AppKit
import DictationCore
import MacPlatform
import Persistence
import SorelloUI

extension WindowModels {
    /// Shortcuts: a recorder per action, what the double tap does, and the fn key's note. Recording reads the next keys from the
    /// monitor's own tap; what it captures is checked by `ShortcutValidation` before it is saved, and a refusal is
    /// shown under the recorder until the next attempt.
    func connectShortcuts() {
        let shortcuts = main.shortcuts, app = self.app
        follow(for: .main) { [unowned self] in
            shortcuts.recorders = recorders()
            shortcuts.doubleTap = DoubleTapChoice(app.settings.doubleTap)
            shortcuts.promptTag = app.settings.promptTag
        }
        shortcuts.recorderActions = recorderActions
        shortcuts.setDoubleTap = { app.settings.doubleTap = DoubleTapAction($0) }
        shortcuts.openKeyboardSettings = { if let pane = SettingsPane.keyboard { app.platform.system.open(pane) } }
    }

    /// Every action's recorder as it stands; screen notes' only while screen notes are on.
    func recorders() -> [ShortcutKind: ShortcutRecorderState] {
        let formatter = self.formatter
        var recorders: [ShortcutKind: ShortcutRecorderState] = [:]
        for kind in ShortcutKind.allCases where !kind.isScreenNotes || app.settings.screenNotes {
            recorders[kind] = ShortcutRecorderState(
                keys: app.settings.shortcut(for: kind.action).map { KeyCombo($0, formatter: formatter) },
                isRecording: app.live.recording == .settings(kind), refusal: app.live.refusals[kind])
        }
        return recorders
    }

    /// Record, cancel and clear, for the Shortcuts screen and setup's shortcut step.
    var recorderActions: ShortcutRecorderActions {
        ShortcutRecorderActions(record: { [unowned self] in record($0) },
                                cancel: { [unowned self] in cancelRecording($0) },
                                clear: { [unowned self] in clear($0) })
    }

    func record(_ kind: ShortcutKind, preview: Bool = false) {
        let live = app.live, settings = app.settings, monitor = app.platform.shortcuts
        // Starting a recording ends the one before it without a binding.
        if live.recording != nil { monitor.cancelRecording() }
        recordingNumber += 1
        let number = recordingNumber
        live.refusals[kind] = nil
        live.recording = preview ? .setup : .settings(kind)
        recording?.cancel()
        recording = Task { [weak self] in
            // Cancelled before it began: never take the keyboard.
            guard let self, self.recordingNumber == number, !Task.isCancelled else { return }
            let binding = await monitor.recordBinding()
            guard self.recordingNumber == number else { return }
            live.recording = nil
            if preview {
                if let binding { self.setup.preview(SetupChord(binding)) } else { self.setup.cancelCustom() }
                return
            }
            guard let binding else { return }
            if let problem = ShortcutValidation.problem(with: binding, for: kind.action, among: settings.storedShortcutBindings) {
                live.refusals[kind] = ShortcutRefusal(problem)
            } else {
                settings.setShortcut(binding, for: kind.action)
            }
        }
    }

    /// Ends `kind`'s recording, if it is the one recording. Safe to call any number of times: a recorder cancels
    /// itself when its screen disappears.
    func cancelRecording(_ kind: ShortcutKind) {
        cancelRecorder(.settings(kind))
    }

    private func cancelRecorder(_ recorder: LiveState.Recorder) {
        guard app.live.recording == recorder else { return }
        recordingNumber += 1
        app.live.recording = nil
        recording?.cancel()
        recording = nil
        app.platform.shortcuts.cancelRecording()
    }

    /// Leaves Tap to Toggle or Paste Again without a shortcut, or puts Hold to Talk back to fn.
    func clear(_ kind: ShortcutKind) {
        let settings = app.settings
        app.live.refusals[kind] = nil
        guard kind == .holdToTalk else {
            settings.setShortcut(nil, for: kind.action)
            return
        }
        if let problem = ShortcutValidation.problem(with: .function, for: .holdToTalk, among: settings.storedShortcutBindings) {
            app.live.refusals[kind] = ShortcutRefusal(problem)
        } else {
            settings.setShortcut(.function, for: .holdToTalk)
        }
    }
}

extension WindowModels {
    static func isDictationPaste(_ event: NSEvent?) -> Bool {
        event?.type == .keyDown
            && event?.cgEvent?.getIntegerValueField(.eventSourceUserData) == SyntheticEvents.dictationPaste
    }

    /// Setup: the permissions and the model as every window shows them, Hold to Talk's recorder, and the live test,
    /// whose field the view owns. Done marks setup finished and closes it.
    func connectSetup() {
        let setup = self.setup, app = self.app
        follow(for: .setup) { [unowned self] in
            let status = self.status
            setup.microphone = status.microphone
            setup.accessibility = status.accessibility
            setup.model = status.model
            setup.keepRunLog = app.settings.keepRunLog
            setup.doubleTap = DoubleTapChoice(app.settings.doubleTap)
            setup.shortcutStatus = switch app.platform.shortcuts.status {
            case .running: .running
            case .pausedBySecureInput: .secureInput
            case .stopped, .needsAccessibility: .unavailable
            }
            setup.holdToTalk = SetupChord(app.settings.holdToTalkShortcut ?? .function)
            setup.keyName = formatter.keyName
            setup.isRecording = app.live.recording == .setup
        }
        setup.isDictationPaste = { Self.isDictationPaste(NSApp?.currentEvent) }
        setup.actions.requestMicrophone = { [unowned self] in requestMicrophone(from: .setup) }
        setup.actions.openMicrophoneSettings = { app.platform.system.openMicrophoneSettings() }
        setup.actions.openAccessibilitySettings = { [unowned self] in grantAccessibility() }
        setup.actions.openKeyboardSettings = { if let pane = SettingsPane.keyboard { app.platform.system.open(pane) } }
        setup.actions.retryModel = { app.runtime.retryPreparation() }
        setup.actions.downloadModel = { app.startDownload() }
        setup.actions.setKeepRunLog = { app.settings.keepRunLog = $0 }
        setup.actions.record = { [unowned self] in
            if app.platform.shortcuts.status == .running { record(.holdToTalk, preview: true) }
        }
        setup.actions.cancelRecording = { [unowned self] in cancelRecorder(.setup) }
        setup.actions.retryShortcuts = {
            app.refreshAccessibility()
            if app.live.accessibilityTrusted { app.platform.shortcuts.start() }
        }
        setup.actions.validate = { chord in
            ShortcutValidation.problem(with: chord.binding, for: .holdToTalk,
                                       among: app.settings.storedShortcutBindings).map(ShortcutRefusal.init)
        }
        setup.actions.save = { app.settings.holdToTalkShortcut = $0.binding }
        setup.actions.finish = {
            app.settings.setupCompleted = true
            app.navigation.closeSetup()
        }
    }

    /// Whether setup should open at launch: the first time, whenever a permission is missing, and while the model
    /// is not on the Mac and can be downloaded. The microphone is missing only once it was refused; never asked is not
    /// a problem, because the first dictation asks.
    var setupIsNeeded: Bool {
        let status = self.status
        return !app.settings.setupCompleted || modelCanBeDownloaded || status.accessibility == .missing
            || status.microphone == .denied
    }

    /// First launch and a missing model start at Welcome. Both permission repairs live on Access.
    var setupStartStep: SetupStep {
        guard app.settings.setupCompleted, !modelCanBeDownloaded else { return .welcome }
        return status.microphone == .denied || status.accessibility == .missing ? .access : .welcome
    }

    func prepareSetup() {
        setup.step = setupStartStep
    }

    /// The model is not on the Mac, and a download could get it: none has started, or the last one stopped.
    private var modelCanBeDownloaded: Bool {
        switch app.live.modelDownload ?? app.download?.current {
        case .absent?, .failed?: true
        default: false
        }
    }
}

extension DoubleTapChoice {
    /// The Shortcuts screen's name for the session's double-tap setting.
    init(_ action: DoubleTapAction) {
        switch action {
        case .handsFree: self = .handsFree
        case .prompt: self = .prompt
        case .off: self = .off
        }
    }
}

extension DoubleTapAction {
    /// The session's setting for what the Shortcuts screen offers.
    init(_ choice: DoubleTapChoice) {
        switch choice {
        case .handsFree: self = .handsFree
        case .prompt: self = .prompt
        case .off: self = .off
        }
    }
}
