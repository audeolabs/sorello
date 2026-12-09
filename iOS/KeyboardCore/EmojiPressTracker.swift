import Foundation

/// The emoji panel's press (ARCHITECTURE.md, "Emoji panel"), tracked like a held key's. Each touch-down on an emoji
/// starts a press with its own identity, so the panel's deferred end of one press (it ends a press a turn of the run
/// loop after the finger leaves, so a selection in that turn still finds it) can never end a newer one. A selection
/// with no press is VoiceOver's activation, which types in the field served now; a selection of a press that was
/// dropped or already typed by rollover types nothing.
struct EmojiPressTracker {
    /// One press, from touch-down to its end. Never reused within a tracker.
    struct PressID: Hashable {
        fileprivate let value: UInt64
    }

    /// What to type: the emoji, and the field it is bound to (nil: touched down and selected before any identity,
    /// so the field served now).
    struct Typing: Equatable {
        var emoji: String
        var field: UUID?
    }

    private enum State {
        /// No press: a selection is VoiceOver's.
        case idle
        /// A finger is on an emoji, bound to `field` (nil until a field is identified).
        case pressed(PressID, emoji: String, field: UUID?)
        /// The press was dropped (another field, the menu, the keyboard hiding): its selection types nothing.
        case cancelled(PressID)
        /// Rollover already typed the emoji: its selection types nothing more.
        case committed(PressID)
    }

    private var state: State = .idle
    private var lastID: UInt64 = 0

    /// An emoji was touched down in `field` (nil before any identity): a new press replaces whatever was there.
    mutating func began(_ emoji: String, field: UUID?) -> PressID {
        lastID += 1
        let id = PressID(value: lastID)
        state = .pressed(id, emoji: emoji, field: field)
        return id
    }

    /// Press `id` is over (its finger left, with or without a selection, or the grid scrolled). A newer press, or a
    /// press already over, is untouched.
    mutating func ended(_ id: PressID) {
        guard pressID == id else { return }
        state = .idle
    }

    /// An emoji was selected: what to type, if anything. The press, if any, is over.
    mutating func selected(_ emoji: String, currentField: UUID?) -> Typing? {
        defer { state = .idle }
        switch state {
        case .idle:
            return Typing(emoji: emoji, field: currentField)
        case .pressed(_, let pressed, let field):
            return pressed == emoji ? Typing(emoji: pressed, field: field) : nil
        case .cancelled, .committed:
            return nil
        }
    }

    /// Rollover: a key touched down while the emoji is held types the emoji first, once.
    mutating func rollover() -> Typing? {
        guard case .pressed(let id, let emoji, let field) = state else { return nil }
        state = .committed(id)
        return Typing(emoji: emoji, field: field)
    }

    /// The press is dropped: the menu opened or the keyboard hid.
    mutating func cancel() {
        guard case .pressed(let id, _, _) = state else { return }
        state = .cancelled(id)
    }

    /// Another field became current: a press with no field yet adopts an identified one; a press bound to a different
    /// identified field is dropped.
    mutating func fieldChanged(to field: UUID?) {
        guard let field, case .pressed(let id, let emoji, let bound) = state else { return }
        if bound == nil {
            state = .pressed(id, emoji: emoji, field: field)
        } else if bound != field {
            state = .cancelled(id)
        }
    }

    private var pressID: PressID? {
        switch state {
        case .idle: nil
        case .pressed(let id, _, _), .cancelled(let id), .committed(let id): id
        }
    }
}
