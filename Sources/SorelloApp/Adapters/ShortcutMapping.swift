import DictationCore
import MacPlatform
import Persistence
import SorelloUI

// Shortcuts as the settings store them, the monitor takes them and the windows show them (ARCHITECTURE.md, section 6,
// "Shortcuts"). SorelloUI never sees a binding: each becomes a `KeyCombo`, its key named through the current keyboard
// layout by MacPlatform's formatter.

extension ShortcutKind {
    /// The window's name for an action.
    init(_ action: ShortcutAction) {
        switch action {
        case .holdToTalk: self = .holdToTalk
        case .tapToToggle: self = .tapToToggle
        case .pasteAgain: self = .pasteAgain
        case .screenNote: self = .screenNote
        case .pasteScreenNote: self = .pasteScreenNote
        }
    }

    /// The action this recorder or row is for.
    var action: ShortcutAction {
        switch self {
        case .holdToTalk: .holdToTalk
        case .tapToToggle: .tapToToggle
        case .pasteAgain: .pasteAgain
        case .screenNote: .screenNote
        case .pasteScreenNote: .pasteScreenNote
        }
    }
}

extension SettingsStore {
    /// Every action that has a shortcut, as the monitor takes them. An action the user cleared is absent, and so are
    /// screen notes' two while screen notes are off (ARCHITECTURE.md, section 14).
    var shortcutBindings: [ShortcutAction: ShortcutBinding] {
        var bindings: [ShortcutAction: ShortcutBinding] = [:]
        for action in ShortcutAction.allCases where !action.isScreenNotes || screenNotes {
            if let binding = shortcut(for: action) { bindings[action] = binding }
        }
        return bindings
    }
}

extension SettingsStore {
    /// Every action that has a shortcut, screen notes' even while screen notes are off: what a new binding is checked
    /// against, so turning screen notes on never gives two actions one shortcut.
    var storedShortcutBindings: [ShortcutAction: ShortcutBinding] {
        var bindings: [ShortcutAction: ShortcutBinding] = [:]
        for action in ShortcutAction.allCases {
            if let binding = shortcut(for: action) { bindings[action] = binding }
        }
        return bindings
    }
}

extension KeyCombo {
    /// A binding as key caps: a key binding's modifiers have no side, a modifier-only binding names each key's side.
    init(_ binding: ShortcutBinding, formatter: ShortcutFormatter) {
        switch binding {
        case .key(let code, let modifiers):
            var caps: [ModifierCap] = []
            if modifiers.contains(.function) { caps.append(.function) }
            if modifiers.contains(.control) { caps.append(.control(.either)) }
            if modifiers.contains(.option) { caps.append(.option(.either)) }
            if modifiers.contains(.shift) { caps.append(.shift(.either)) }
            if modifiers.contains(.command) { caps.append(.command(.either)) }
            self.init(modifiers: caps, key: KeyName(label: formatter.keyName(code)))
        case .modifiers(let keys):
            self.init(modifiers: keys.map(ModifierCap.init))
        }
    }

    /// Each action's shortcut, for the menu; an action without one is absent and shows "Not set".
    static func all(_ bindings: [ShortcutAction: ShortcutBinding],
                    formatter: ShortcutFormatter) -> [ShortcutKind: KeyCombo] {
        var combos: [ShortcutKind: KeyCombo] = [:]
        for (action, binding) in bindings { combos[ShortcutKind(action)] = KeyCombo(binding, formatter: formatter) }
        return combos
    }
}

extension ModifierCap {
    /// One physical modifier key, with its side.
    init(_ key: ModifierKey) {
        switch key {
        case .function: self = .function
        case .leftControl: self = .control(.left)
        case .rightControl: self = .control(.right)
        case .leftOption: self = .option(.left)
        case .rightOption: self = .option(.right)
        case .leftShift: self = .shift(.left)
        case .rightShift: self = .shift(.right)
        case .leftCommand: self = .command(.left)
        case .rightCommand: self = .command(.right)
        }
    }
}

extension ShortcutRefusal {
    /// Why the recorder's capture cannot be saved, in the window's words.
    init(_ problem: ShortcutValidation.Problem) {
        switch problem {
        case .empty: self = .empty
        case .escape: self = .escape
        case .typingKey: self = .typingKey
        case .usedBy(let other): self = .alreadyUsed(by: ShortcutKind(other))
        }
    }
}

/// A chord with a non-modifier matches either side. Show the left cap for those flags on the compact keyboard.
extension SetupChord {
    init(_ binding: ShortcutBinding) {
        switch binding {
        case .modifiers(let keys): self.init(modifiers: Set(keys.map(ModifierCap.init)))
        case .key(let code, let flags):
            var caps = Set<ModifierCap>()
            if flags.contains(.function) { caps.insert(.function) }
            if flags.contains(.control) { caps.insert(.control(.left)) }
            if flags.contains(.option) { caps.insert(.option(.left)) }
            if flags.contains(.shift) { caps.insert(.shift(.left)) }
            if flags.contains(.command) { caps.insert(.command(.left)) }
            self.init(modifiers: caps, key: code)
        }
    }

    var binding: ShortcutBinding {
        let keys = Set(ModifierKey.allCases.filter { modifiers.contains(ModifierCap($0)) })
        if let key { return .key(code: key, modifiers: ModifierFlags(keys)) }
        return .modifiers(keys)
    }
}
