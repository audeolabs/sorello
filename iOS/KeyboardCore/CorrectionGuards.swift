import Foundation

/// The corrector's false-positive guards (ARCHITECTURE.md, "Word autocorrect", False-positive guards): Sorello's own
/// checks on top of the reference's choice, each of which only ever keeps a word the reference would change.
/// `reference` turns every one off, which is the reference's choice bit for bit.
struct AutocorrectGuards: Equatable, Sendable {
    /// Keeping a lexicon word scores at least what keeping a word outside the lexicon would: its weighted model log
    /// probability is floored at `lmWeight` × log P("<unk>") + `logOOV`. Without it the LSTM's rare forms (the "<unk>"
    /// class's share by frequency) score below a string outside the lexicon, so a rare word was easier to replace than
    /// gibberish.
    var monotoneKeep: Bool
    /// A tap within this many letter pitches of its key's centre is crisp.
    var crispReach: Double
    /// The extra odds a correction needs when every tap of the word is crisp and the correction reads one of them as a
    /// slip: a letter typed for a neighbour's ("sonder" → "wonder", "tine" → "time") or a letter typed in that is not
    /// a repeat ("xcode" → "code"). A tap at the centre of its key is rarely a slip. 1 turns it off.
    var crispMargin: Double
    /// The runner-up gate, the one check between corrections: the odds the best correction of a lexicon word needs over
    /// the best other form that may be put in (`AutocorrectRefinements` decides which may), each worth `crispMargin` less
    /// where it reads a crisp tap as a slip; less, and the word stays as typed with both offered. Forms of the best's key
    /// or of the typed word's own key ("its", "it's") are no rivals. 1 turns it off.
    var rivalMargin: Double
    /// The least runner-up margin for a word outside the lexicon or a tail word (`AutocorrectRefinements.tailFrequency`),
    /// the larger of the two applying: no word typed as meant stands against the corrections, so they need to be further
    /// apart. 1 adds nothing.
    var unknownRivalMargin: Double
    /// No runner-up keeps the word when the word model alone favours the best over it by these odds: the sentence has
    /// decided between them ("Thanks for the halp" is "help", though the touch model favours "halo"). Infinite for none.
    var rivalModelLead: Double
    /// The extra odds a correction of a word outside the lexicon needs when the sentence's previous word is outside it
    /// too (not a chat word): a run of foreign words, names or terms. 1 turns it off.
    var oovRunMargin: Double
    /// A "." between two digits ("3.5") or after an abbreviation ("dr.", "e.g.") ends no sentence for the word model
    /// (`Autocorrector.sentenceWords`), so the word after it is read in its sentence. Off, every "." ends one, as in the
    /// reference.
    var abbreviationPeriods = false

    /// Off: the reference's choice.
    static let reference = AutocorrectGuards(monotoneKeep: false, crispReach: 0, crispMargin: 1, rivalMargin: 1,
                                             unknownRivalMargin: 1, rivalModelLead: .infinity, oovRunMargin: 1)

    /// The keyboard's, chosen on the development half of the autocorrect benchmarks (ARCHITECTURE.md, "Word autocorrect",
    /// False-positive guards).
    static let standard = AutocorrectGuards(monotoneKeep: true, crispReach: 0.25, crispMargin: 3, rivalMargin: 4,
                                            unknownRivalMargin: 6, rivalModelLead: 300, oovRunMargin: 3,
                                            abbreviationPeriods: true)
}

/// Why a commit leaves a word as typed that the corrector would change, offering the change instead
/// (ARCHITECTURE.md, "Word autocorrect", Intent guards). Read from the word as typed and the field's text before it,
/// in memory only.
enum CorrectionHold: Equatable {
    /// All capitals, two letters or more, without Caps Lock: "API", "SQL", "JSON".
    case acronym
    /// A capital after the first letter: "iPhone", "macOS", "SwiftUI", "GitHub".
    case innerCapital
    /// A capital first letter within a sentence, where the field would not have capitalized it: Shift pressed for a
    /// name ("Kieran", "Oaxaca", "Xcode").
    case properNoun
    /// A letter stretched for emphasis on a word: three or more of it at the end or four or more anywhere, and the word
    /// with the stretch cut to one or two letters is a word or a chat word ("sooo", "yesss", "heyyy", "lmaooo",
    /// "loooove").
    case stretched
    /// The same word (ignoring case), of `primedLength` letters or more, is already in the field before it as a word of
    /// its own: a name or term used in this message.
    case primed

    /// The fewest letters a primed word has: a short typo is typed the same way again ("teh", "adn").
    static let primedLength = 4

    /// The hold for `word` (as typed, letters and apostrophes) after `before` (the field's text before it), or nil.
    /// `allCapitals`: Caps Lock is on or the field capitalizes every character, so capitals say nothing. `isWord` tells
    /// a lowercase word the corrector knows.
    static func of(_ word: String, before: String, allCapitals: Bool, autocapitalization: AutocapitalizationMode,
                   isWord: (String) -> Bool) -> CorrectionHold? {
        let letters = Array(word.filter(\.isLetter))
        guard let first = letters.first else { return nil }
        let capitals = !allCapitals && autocapitalization != .allCharacters
        if capitals, letters.count >= 2, letters.allSatisfy(\.isUppercase) { return .acronym }
        if capitals, letters.dropFirst().contains(where: \.isUppercase) { return .innerCapital }
        if capitals, first.isUppercase, autocapitalization != .words,
           !AutoCapitalization.shouldCapitalize(before: before, mode: .sentences) {
            return .properNoun
        }
        let lowered = WordAutocorrect.correctorWord(word)
        if collapsedStretches(Array(lowered)).contains(where: { isWord($0) || WordAutocorrect.chatWords.contains($0) }) {
            return .stretched
        }
        if letters.count >= primedLength, appears(lowered, in: before) { return .primed }
        return nil
    }

    /// For a word with a stretch (three or more of one letter at the end, or four or more anywhere), the word with every
    /// run of three or more cut to one letter, and to two; none without one. A double tap of a doubled letter within the
    /// word ("sunnny") is no stretch.
    static func collapsedStretches(_ letters: [Character]) -> [String] {
        var runs: [(letter: Character, count: Int)] = []
        for letter in letters {
            if let last = runs.last, last.letter == letter { runs[runs.count - 1].count += 1 } else { runs.append((letter, 1)) }
        }
        guard let last = runs.last, last.count >= 3 || runs.contains(where: { $0.count >= 4 }) else { return [] }
        return [1, 2].map { keep in String(runs.flatMap { Array(repeating: $0.letter, count: $0.count >= 3 ? keep : $0.count) }) }
    }

    /// Whether `correction` is `typed` with one letter of a run of three or more taken out.
    static func isDoubleTap(_ typed: [Character], of correction: [Character]) -> Bool {
        guard typed.count == correction.count + 1 else { return false }
        for i in typed.indices where i + 2 < typed.count && typed[i] == typed[i + 1] && typed[i] == typed[i + 2] {
            if Array(typed[..<i] + typed[(i + 1)...]) == correction { return true }
        }
        return false
    }

    /// Whether `lowered` (as the corrector sees words) is one of `text`'s words: its runs of letters and apostrophes,
    /// without outer apostrophes, lowercased.
    static func appears(_ lowered: String, in text: String) -> Bool {
        guard !lowered.isEmpty, text.count >= lowered.count else { return false }
        var current = ""
        func matches() -> Bool {
            let trimmed = current.trimmingCharacters(in: CharacterSet(charactersIn: "'\u{2019}"))
            return !trimmed.isEmpty && WordAutocorrect.correctorWord(trimmed) == lowered
        }
        for character in text {
            if WordTapRecord.isWordCharacter(character) {
                current.append(character)
            } else {
                if matches() { return true }
                current = ""
            }
        }
        return matches()
    }
}

extension WordAutocorrect {
    /// Profanity that a commit never puts in for a word that is not one ("ducking" stays "ducking"), as a correction, a
    /// split, a merge or a retroactive repair, and that the strip never offers for it (a suggestion, a spelling match or a
    /// vowel rival); kept, and corrected as any word, when typed (ARCHITECTURE.md, "Word autocorrect", Intent guards).
    static let profanity: Set<String> = [
        "fuck", "fucks", "fucked", "fucker", "fuckers", "fucking", "fuckin", "motherfucker", "shit", "shits", "shitty",
        "shitting", "bullshit", "bitch", "bitches", "bitchy", "cunt", "cunts", "dick", "dicks", "dickhead", "cock", "cocks",
        "pussy", "asshole", "assholes", "ass", "arse", "arsehole", "bastard", "bastards", "slut", "sluts", "whore", "whores",
        "twat", "wank", "wanker", "wankers", "piss", "pissed", "tits", "titty", "boob", "boobs", "damn", "goddamn", "crap",
    ]

    /// Whether `replacement` (lowercase, one word or two) brings in profanity for `typed` (as the corrector sees it), a word
    /// that is not profane itself.
    static func introducesProfanity(_ replacement: String, typed: String) -> Bool {
        guard !profanity.contains(typed), !profanity.contains(Autocorrector.key(of: typed)) else { return false }
        return replacement.split(separator: " ").contains { part in
            profanity.contains(String(part)) || profanity.contains(Autocorrector.key(of: String(part)))
        }
    }
}
