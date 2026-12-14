import Foundation
import Observation

/// The app owns every side effect. The example is entirely local to the Welcome view.
public struct SetupActions {
    public var requestMicrophone: () -> Void = {}
    public var openMicrophoneSettings: () -> Void = {}
    public var openAccessibilitySettings: () -> Void = {}
    public var openKeyboardSettings: () -> Void = {}
    public var retryShortcuts: () -> Void = {}
    public var retryModel: () -> Void = {}
    public var downloadModel: () -> Void = {}
    public var setKeepRunLog: (Bool) -> Void = { _ in }
    public var record: () -> Void = {}
    public var cancelRecording: () -> Void = {}
    public var validate: (SetupChord) -> ShortcutRefusal? = { _ in nil }
    public var save: (SetupChord) -> Void = { _ in }
    public var finish: () -> Void = {}

    public init() {}
}

@Observable
public final class SetupModel {
    public var appName: String
    public var step: SetupStep {
        didSet {
            guard oldValue != step else { return }
            if oldValue == .shortcut { cancelCustom() }
            if oldValue == .test { resetTest() }
        }
    }
    public var microphone: MicrophoneStatus
    public var accessibility: AccessibilityStatus
    public var model: ModelStatus
    public var holdToTalk: SetupChord = .function
    public var keyName: (UInt16) -> String = { _ in "" }
    public var doubleTap: DoubleTapChoice = .handsFree
    public var isRecording = false
    public var shortcutStatus: SetupShortcutStatus = .running
    public var keepRunLog = true
    public var isDictationPaste: () -> Bool = { false }
    public var actions = SetupActions()

    public init(appName: String, step: SetupStep = .welcome, microphone: MicrophoneStatus,
                accessibility: AccessibilityStatus, model: ModelStatus) {
        self.appName = appName
        self.step = step
        self.microphone = microphone
        self.accessibility = accessibility
        self.model = model
    }

    var microphoneButton: SetupButton? {
        switch microphone {
        case .granted: nil
        case .notDetermined: SetupButton(title: String(localized: "Allow"), action: .requestMicrophone)
        case .denied: SetupButton(title: String(localized: "Open Settings…"), action: .openMicrophoneSettings)
        }
    }

    var accessibilityButton: SetupButton? {
        accessibility == .missing
            ? SetupButton(title: String(localized: "Open Settings…"), action: .openAccessibilitySettings) : nil
    }

    func perform(_ button: SetupButton) {
        switch button.action {
        case .requestMicrophone: actions.requestMicrophone()
        case .openMicrophoneSettings: actions.openMicrophoneSettings()
        case .openAccessibilitySettings: actions.openAccessibilitySettings()
        }
    }

    public var installTitle: String? {
        switch model {
        case .notDownloaded(.notStarted): String(localized: "Install Speech Model")
        case .notDownloaded(.failed): String(localized: "Try Again")
        default: nil
        }
    }

    var modelLine: String? {
        switch model {
        case .notDownloaded(.notStarted(let size)), .notDownloaded(.failed(_, let size)):
            String(localized: "One time speech model download (\(ModelSize.words(size)))")
        default: nil
        }
    }

    public func install() {
        guard installTitle != nil else { return }
        actions.downloadModel()
        if step == .welcome { step = .access }
    }

    var skip: SetupSkip? {
        switch step {
        case .welcome: return installTitle == nil ? nil : .model
        case .shortcut: return nil
        case .access, .test:
            if step == .test, installTitle != nil {
                return microphone == .granted && accessibility == .granted ? .model : .incomplete
            }
            switch (microphone == .granted, accessibility == .granted) {
            case (true, true): return nil
            case (false, true): return .microphone
            case (true, false): return .accessibility
            case (false, false): return .both
            }
        }
    }

    // MARK: Shortcut

    public private(set) var draft: SetupChord?
    public private(set) var refusal: ShortcutRefusal?

    func combo(_ chord: SetupChord) -> KeyCombo {
        let caps = chord.modifiers.map { chord.key == nil ? $0 : $0.eitherSide }
        return KeyCombo(modifiers: caps, key: chord.key.map { KeyName(label: keyName($0)) })
    }

    /// A saved binding with a non-modifier accepts either side. While editing, light just the keys chosen.
    func lights(_ position: SetupKey) -> Bool {
        if let draft { return draft.contains(position) }
        if holdToTalk.key != nil, case .modifier(let cap) = position {
            return holdToTalk.modifiers.contains { $0.eitherSide == cap.eitherSide }
        }
        return holdToTalk.contains(position)
    }

    public func choose(_ chord: SetupChord) {
        refusal = actions.validate(chord)
        guard refusal == nil else { return }
        actions.save(chord)
        cancelCustom()
    }

    var canRecord: Bool { accessibility == .granted && shortcutStatus == .running }

    public func beginCustom() {
        draft = SetupChord()
        refusal = nil
    }

    public func recordKeys() {
        if draft != nil && canRecord { actions.record() }
    }

    public func preview(_ chord: SetupChord) {
        guard draft != nil else { return }
        draft = chord
        refusal = actions.validate(chord)
    }

    public func toggle(_ position: SetupKey) {
        guard var chord = draft else { return }
        // The recorder may already be armed even before its observable status reaches the view.
        actions.cancelRecording()
        switch position {
        case .modifier(let cap):
            if chord.modifiers.contains(cap) { chord.modifiers.remove(cap) } else { chord.modifiers.insert(cap) }
        case .key(let code): chord.key = chord.key == code ? nil : code
        }
        preview(chord)
    }

    public func saveCustom() {
        if let draft { choose(draft) }
    }

    public func cancelCustom() {
        if draft != nil { actions.cancelRecording() }
        draft = nil
        refusal = nil
    }

    // MARK: Live test

    public private(set) var testText = ""
    public private(set) var isReady = false

    var canTry: Bool {
        microphone == .granted && canRecord && (model == .ready || model == .preparing)
    }

    /// Called synchronously by the field as it accepts an edit. Posting a key alone does not count.
    public func editTest(_ text: String, inserted: String? = nil) {
        guard step == .test, canTry, !isReady else { return }
        let pasted = inserted ?? text
        isReady = !pasted.isEmpty && isDictationPaste()
        testText = isReady ? pasted : text
    }

    public func resetTest() {
        testText = ""
        isReady = false
    }
}
