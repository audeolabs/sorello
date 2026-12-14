import Foundation

/// The trial and its success view share the last step.
nonisolated public enum SetupStep: Int, CaseIterable, Sendable {
    case welcome, access, shortcut, test

    public var previous: Self? { Self(rawValue: rawValue - 1) }
    public var next: Self? { Self(rawValue: rawValue + 1) }
    public var spokenPosition: String { String(localized: "Step \(rawValue + 1) of \(Self.allCases.count)") }
}

public enum SetupShortcutStatus: Sendable {
    case running, secureInput, unavailable
}

enum SetupSkip: Equatable {
    case model, microphone, accessibility, both, incomplete

    var title: String {
        switch self {
        case .model: String(localized: "Skip the speech model?")
        case .microphone: String(localized: "Skip microphone access?")
        case .accessibility: String(localized: "Skip Accessibility?")
        case .both: String(localized: "Skip both permissions?")
        case .incomplete: String(localized: "Finish setup later?")
        }
    }

    var message: String {
        switch self {
        case .model: String(localized: "You can’t dictate or transcribe files until you install the speech model.")
        case .microphone: String(localized: "You won’t be able to dictate without microphone access.")
        case .accessibility: String(localized: "Your shortcut won’t work, and you’ll need to paste your words yourself.")
        case .both: String(localized: "You won’t be able to dictate, use shortcuts or paste automatically.")
        case .incomplete: String(localized: "You’ll need to install the speech model and allow access before you can dictate.")
        }
    }
}

struct SetupButton: Equatable {
    enum Action { case requestMicrophone, openMicrophoneSettings, openAccessibilitySettings }
    let title: String
    let action: Action
}

/// One position on the setup keyboard. A non-modifier's virtual position is independent of its printed label.
nonisolated public enum SetupKey: Hashable, Sendable {
    case modifier(ModifierCap)
    case key(UInt16)
}

/// The keys shown while choosing a shortcut. The app validates and saves them through the same path as Settings.
nonisolated public struct SetupChord: Equatable, Sendable {
    public var modifiers: Set<ModifierCap>
    public var key: UInt16?

    public init(modifiers: Set<ModifierCap> = [], key: UInt16? = nil) {
        self.modifiers = modifiers
        self.key = key
    }

    public static let function = Self(modifiers: [.function])
    public static let rightOption = Self(modifiers: [.option(.right)])

    func contains(_ position: SetupKey) -> Bool {
        switch position {
        case .modifier(let cap): modifiers.contains(cap)
        case .key(let code): key == code
        }
    }
}

/// Setup's copy depends on the current download and the chosen key.
nonisolated public enum SetupCopy {
    /// What the live test waits for while the model is not on this Mac; nil once it is.
    public static func testWaiting(for model: ModelStatus) -> String? {
        switch model {
        case .notDownloaded(.downloading(let received, let size)):
            String(localized: "The speech model is still downloading, \(ModelSize.progress(received: received, of: size)). Try it once it has arrived.",
                   comment: "Setup's test: how much of the model has arrived, such as 62 MB of 138 MB")
        case .notDownloaded(.notStarted), .notDownloaded(.failed):
            String(localized: "The speech model isn’t downloaded yet. Download it to try dictating here.")
        case .notDownloaded(.unavailable): ModelDownloadWords.unavailable
        case .preparing, .ready, .failed: nil
        }
    }

    public static func testInstruction(hold: KeyCombo) -> String {
        String(localized: "Hold \(testKeys(hold)), say a few words, then let go.")
    }

    static func testKeys(_ hold: KeyCombo) -> String {
        guard hold.key == nil, hold.modifiers.count > 1 else { return hold.inlineLabel }
        return hold.modifiers.map { KeyCombo(modifiers: [$0]).inlineLabel }.joined(separator: " + ")
    }
}
