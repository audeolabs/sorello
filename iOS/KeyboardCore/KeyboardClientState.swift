import Foundation

/// Where the keyboard is in an appearance, from the view controller's callbacks (ARCHITECTURE.md, "Keyboard
/// extension", `KeyboardDictationClient`, Appearance). One value, so that no flag a hide sets can outlive the next
/// appearance.
enum KeyboardVisibility: Equatable, Sendable {
    /// Before the first `viewWillAppear`, and from each `viewDidDisappear`.
    case hidden
    /// From `viewWillAppear` until `viewDidAppear`.
    case appearing
    /// From `viewDidAppear`.
    case visible
    /// From `viewWillDisappear` until `viewDidDisappear` or another `viewWillAppear`.
    case hiding

    /// The client runs: polls, observes, writes presence and runs passes.
    var isVisible: Bool { self != .hidden }
    /// No in-keyboard dictation starts, and none is handed to the host.
    var isHiding: Bool { self == .hiding }
    /// `viewDidAppear` has run in this appearance: warm standby may open.
    var hasAppeared: Bool { self == .visible }

    /// `viewWillAppear`: the keyboard is appearing, whatever it was. Returns whether it was hidden, so the client
    /// starts observing; after a cancelled hide what runs keeps running, and a repeated call changes nothing.
    @discardableResult
    mutating func appear() -> Bool {
        switch self {
        case .hidden:
            self = .appearing
            return true
        case .hiding:
            self = .appearing
            return false
        case .appearing, .visible:
            return false
        }
    }

    /// `viewDidAppear`: only an appearing keyboard becomes visible. Returns whether it did.
    mutating func didAppear() -> Bool {
        guard self == .appearing else { return false }
        self = .visible
        return true
    }

    /// `viewWillDisappear`: a keyboard on screen is hiding; a hidden one stays hidden.
    mutating func willHide() {
        if isVisible { self = .hiding }
    }

    /// `viewDidDisappear`.
    mutating func hide() {
        self = .hidden
    }
}

/// The one result "Insert last dictation" offers, by id (ARCHITECTURE.md, "Keyboard extension",
/// `KeyboardDictationClient`, The chip): a host request's, or an in-keyboard attempt's, never both.
enum OfferedChip: Equatable, Sendable {
    case none
    case host(UUID)
    case local(UUID)

    /// The newer of the host result and the in-keyboard text offered; at the same moment, the in-keyboard text.
    static func newest(host: DictationResult?, local: DictationResult?) -> OfferedChip {
        if let local, host.map({ local.createdAt >= $0.createdAt }) ?? true { return .local(local.requestID) }
        return host.map { .host($0.requestID) } ?? .none
    }

    /// The result offered, of either kind: the bar's `chipResultID`.
    var resultID: UUID? {
        switch self {
        case .none: return nil
        case .host(let id), .local(let id): return id
        }
    }

    /// The host request a tap on the chip claims, when the chip offers one.
    var hostRequestID: UUID? {
        if case .host(let id) = self { return id }
        return nil
    }

    /// Hiding: the in-keyboard text goes with the dictation; a host result stays offered.
    mutating func withdrawLocal() {
        if case .local = self { self = .none }
    }
}
