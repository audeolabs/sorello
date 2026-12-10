import Foundation

/// A tap's touch-down point in key-area points.
struct TapPoint: Equatable, Sendable {
    var x: Double
    var y: Double
}

/// The word this keyboard is typing (ARCHITECTURE.md, "Word autocorrect", Owned words): its characters as the
/// editor typed them, each with the touch-down point of the tap that typed it, or none. Pure; in memory only.
///
/// The record is the source of truth for the word: autocorrect corrects only an `owned` record, and deletes
/// exactly its characters. It is owned when it began right after a separator the editor typed (any inserted
/// character other than a letter or apostrophe: a space, a commit key, a digit, a symbol) or at the start of
/// a field the editor saw empty (`startOwned`), and nothing the editor did not type since touched it.
/// - Every edit the editor makes is applied as its deletions, then its insertion. A deletion removes the last
///   characters; one that reaches past the word's start makes the record unowned (empty), except a Delete of the space
///   the editor typed right after an owned word (`finished`), which makes that word the record again.
/// - Only the last character of an insertion carries the tap's point (a tapped letter may follow the space
///   owed after a swiped word in the same edit).
/// - `clear` makes it unowned: the editor calls it on a caret move, a trackpad gesture, a selection, a field
///   change, hiding, a swipe, dictation, undo and any host-reported change it did not make. Only the editor's
///   next own separator (or a field it sees empty) owns a word again; a cleared record has no `finished` word.
struct WordTapRecord: Equatable, Sendable {
    struct Entry: Equatable, Sendable {
        var character: Character
        var point: TapPoint?
    }

    private(set) var entries: [Entry]
    private(set) var owned: Bool
    /// The separator the owned word began right after; nil at a field's start (or when unowned).
    private(set) var boundary: Character?
    /// The owned word (with a letter) the space this word began after finished, with the separator it began after: a
    /// Delete of that space takes it back, and a commit key may merge it with this word across an accidental space. Nil
    /// after any other separator, and once anything clears or restarts the record.
    private(set) var finished: Finished?
    /// The owned word was taken back from a finished word (its space deleted): a space typed after it again was meant,
    /// so it is never an accidental space's tap (`noteSpace`). Cleared with the word.
    private(set) var respaced = false

    struct Finished: Equatable, Sendable {
        var entries: [Entry]
        var boundary: Character?
        /// The touch-down point of the space bar tap that typed the space (`noteSpace`), for an accidental space
        /// (ARCHITECTURE.md, "Word autocorrect", Accidental spaces); nil for any other space.
        var space: TapPoint? = nil
        /// The word was finished by a space typed again after a Delete of its first: `noteSpace` keeps no point.
        var respaced = false
        /// Its rivals for a retroactive repair at the next commit key (`noteRivals`; ARCHITECTURE.md, "Word autocorrect",
        /// Retroactive repair): none unless autocorrect kept it as typed at its space.
        var rivals: [RetroactiveCandidate] = []
        /// The word as typed, when the commit key that typed the space corrected it (`noteCorrectedSpace`); nil otherwise.
        var corrected: Corrected? = nil

        /// A word a space corrected (ARCHITECTURE.md, "Word autocorrect", Accidental spaces): its characters as typed, with
        /// their points, the separator it began after, and the text the correction put in for it, which ends with the
        /// finished word (a split's words, "even I", end with its last).
        struct Corrected: Equatable, Sendable {
            var entries: [Entry]
            var boundary: Character?
            var shown: String
        }
    }

    init(entries: [Entry] = [], owned: Bool = false, boundary: Character? = nil) {
        self.entries = entries
        self.owned = owned
        self.boundary = owned ? boundary : nil
    }

    /// The apostrophes a word may hold (`tap/words.py`).
    static let apostrophes: Set<Character> = ["'", "\u{2019}"]

    static func isWordCharacter(_ character: Character) -> Bool {
        character.isLetter || apostrophes.contains(character)
    }

    /// The word's characters, as typed.
    var text: String { String(entries.map(\.character)) }

    /// Whether `before` (the proxy's text before the caret) shows the owned word as the editor typed it: it ends
    /// with exactly the word, right after the separator the word began after, or is exactly the word at a
    /// field's start. False for an unowned record, a missing reading, or any difference (a lagging proxy, a
    /// host that rejected characters).
    func isShown(before: String?) -> Bool {
        guard owned, let before else { return false }
        guard let boundary else { return before == text }
        return before.hasSuffix(String(boundary) + text)
    }

    /// Whether `before` (the proxy's text before the caret) shows the owned word or an earlier state of it: the proxy
    /// may show the editor's own letters late, never anything else. `isShown` for the word with its last characters
    /// left out (none to all). False for an unowned record or a missing reading.
    func mayBeShown(before: String?) -> Bool {
        guard owned, let before else { return false }
        let prefix = boundary.map { String($0) } ?? ""
        return (0 ... entries.count).contains { kept in
            let shown = prefix + String(entries.prefix(kept).map(\.character))
            return boundary == nil ? before == shown : before.hasSuffix(shown)
        }
    }

    /// Whether `before` (the proxy's text before the caret) shows the `finished` word, the space after it and the owned
    /// word, as the editor typed them: it ends with exactly them, right after the separator the finished word began after,
    /// or is exactly them at a field's start. False without a finished word or a reading.
    /// For a word a space corrected (`Finished.corrected`), the text the correction put in stands for the finished word,
    /// after the separator the word as typed began after.
    func finishedIsShown(before: String?) -> Bool {
        guard owned, boundary == " ", let word = finished, let before else { return false }
        let shown = (word.corrected?.shown ?? String(word.entries.map(\.character))) + " " + text
        let separator = word.corrected.map(\.boundary) ?? word.boundary
        guard let separator else { return before == shown }
        return before.hasSuffix(String(separator) + shown)
    }

    /// The space after the `finished` word was the space bar tapped at `point` (nil for none): kept with the word until
    /// anything clears, restarts or reopens the record, or the keys move. Not for a space typed again after a Delete of
    /// the word's first space (`respaced`).
    mutating func noteSpace(at point: TapPoint?) {
        guard owned, entries.isEmpty, boundary == " ", let word = finished, !word.respaced else { return }
        finished?.space = point
    }

    /// Autocorrect kept the `finished` word as typed at the space after it, with these rivals (`WordCorrecting.retroactiveRivals`): kept
    /// with the word until anything clears, restarts or reopens the record.
    mutating func noteRivals(_ rivals: [RetroactiveCandidate]) {
        guard owned, entries.isEmpty, boundary == " ", finished != nil else { return }
        finished?.rivals = rivals
    }

    /// The space after the `finished` word was typed by a commit key that corrected the word: `typed`, the record as it
    /// was before that commit (owning the word as typed, letters with their points), the text the correction put in
    /// (`shown`, ending with the finished word) and the space bar's tap `point` stay with the finished word, as `noteSpace`
    /// keeps a point, for a merge of the word as typed. Nothing without a point or for a space typed again after a Delete of
    /// the word's first (`respaced`). Never called for a correction across a space (a merge or a retroactive repair), whose
    /// record owns only the second word.
    mutating func noteCorrectedSpace(at point: TapPoint?, typed record: WordTapRecord, shown: String) {
        guard let point, owned, entries.isEmpty, boundary == " ", let word = finished, !word.respaced, record.owned,
              !record.entries.isEmpty, !record.text.contains(" "), shown.hasSuffix(String(word.entries.map(\.character)))
        else { return }
        finished?.space = point
        finished?.corrected = Finished.Corrected(entries: record.entries, boundary: record.boundary, shown: shown)
    }

    /// No word is finished (after a merge, ARCHITECTURE.md, "Word autocorrect", Accidental spaces): a Delete of the space
    /// takes nothing back, and the next commit key neither merges across it nor repairs the word before. The owned word
    /// stays.
    mutating func forgetFinished() {
        finished = nil
    }

    /// Unowned and empty.
    mutating func clear() {
        entries = []
        owned = false
        boundary = nil
        finished = nil
        respaced = false
    }

    /// Owned and empty, right after `boundary` (the separator the editor typed), or at the start of a field the
    /// editor saw empty (nil).
    mutating func startOwned(after boundary: Character? = nil) {
        entries = []
        owned = true
        self.boundary = boundary
        finished = nil
        respaced = false
    }

    /// An edit the editor made: `deleted` characters before the caret removed, then `inserted` typed, by a tap
    /// at `point` (nil for none). A deletion through the space right after the `finished` word goes on within that word,
    /// with its points (a Delete of the space, or a strip choice replacing the word and its space). True for a Delete
    /// that took it back, inserting nothing: the caller checks that the proxy shows it.
    @discardableResult
    mutating func edited(deleted: Int, inserted: String, point: TapPoint? = nil) -> Bool {
        var deleted = deleted
        var reopened = false
        if deleted >= 1, owned, entries.isEmpty, boundary == " ", let word = finished, deleted - 1 <= word.entries.count {
            entries = word.entries
            boundary = word.boundary
            finished = nil
            respaced = true
            deleted -= 1
            reopened = inserted.isEmpty
        }
        if deleted > entries.count {
            clear()
        } else {
            entries.removeLast(max(deleted, 0))
        }
        for (index, character) in zip(inserted.indices, inserted) {
            guard Self.isWordCharacter(character) else {
                // A space right after an owned word finishes it: a Delete of the space takes it back.
                let word = owned && character == " " && entries.contains(where: { $0.character.isLetter })
                    ? Finished(entries: entries, boundary: boundary, respaced: respaced) : nil
                startOwned(after: character)
                finished = word
                continue
            }
            let last = inserted.index(after: index) == inserted.endIndex
            entries.append(Entry(character: character, point: last ? point : nil))
        }
        return reopened
    }

    /// The keys moved (a resize or rotation): the points no longer say which key a tap was near. The characters
    /// stay; every point becomes none, the finished word's too.
    mutating func forgetPoints() {
        for index in entries.indices { entries[index].point = nil }
        if var word = finished {
            for index in word.entries.indices { word.entries[index].point = nil }
            if let corrected = word.corrected {
                word.corrected?.entries = corrected.entries.map { Entry(character: $0.character, point: nil) }
            }
            word.space = nil
            finished = word
        }
    }
}
