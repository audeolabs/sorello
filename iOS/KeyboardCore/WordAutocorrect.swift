import Foundation

/// What the editor needs to autocorrect at a commit key (ARCHITECTURE.md, "Word autocorrect"): the corrector,
/// the letters layout its points are in, the parameters (the bundle's default preset), and whether the field is
/// secure text entry. The keyboard gives none while autocorrect is off, without Full Access or before a model has loaded.
struct AutocorrectSetup {
    var corrector: WordCorrecting
    var keys: [PlacedKey]
    var params: AutocorrectParams
    var secureTextEntry: Bool
    /// The field turned autocorrection off (`autocorrectionType == .no`): its input stays literal.
    var autocorrectionDisabled = false
    /// The kind of field: URL and email fields get no suggestions while typing.
    var field = KeyboardField.standard
    /// A field that asks for a number pad: no next words.
    var numeric = false

    /// Whether words are corrected here at all: not in a secure field or one that turns autocorrection off.
    var corrects: Bool { !secureTextEntry && !autocorrectionDisabled }
    /// Whether the strip suggests words while one is typed: where words are corrected, but not in URL and email
    /// fields.
    var suggestsWhileTyping: Bool { corrects && field != .url && field != .email }
    /// Whether the strip predicts the next word after a space: where it suggests words while typing, but not in number
    /// fields.
    var predictsNextWords: Bool { suggestsWhileTyping && !numeric }
}

/// The word decisions of autocorrect, pure (ARCHITECTURE.md, "Word autocorrect"): which keys commit a word,
/// which word is before the caret, whether it may be corrected, the corrector's inputs and the correction's
/// case. `KeyboardEditor` applies them.
enum WordAutocorrect {
    /// The characters that commit a word, from any layer, besides space and Return.
    static let commitCharacters: Set<String> = [".", ",", "!", "?", ";", ":"]

    static func isCommitKey(_ action: KeyAction) -> Bool {
        switch action {
        case .space, .returnKey: return true
        case .character(let character): return commitCharacters.contains(character)
        default: return false
        }
    }

    /// The word before the caret: the run of letters and apostrophes that ends at the end of `text`, and the
    /// word within it without leading or trailing apostrophes (`tap/words.py` `tokens`), as character offsets
    /// into the run. Nil when the run holds no letter.
    static func word(before text: String) -> (run: String, word: Range<Int>)? {
        let run = String(text.reversed().prefix { WordTapRecord.isWordCharacter($0) }.reversed())
        let characters = Array(run)
        guard let first = characters.firstIndex(where: { !WordTapRecord.apostrophes.contains($0) }),
              let last = characters.lastIndex(where: { !WordTapRecord.apostrophes.contains($0) }) else { return nil }
        return (run, first ..< last + 1)
    }

    /// Only a–z, A–Z and apostrophes: anything else (an accent, another script) is never corrected.
    static func isCorrectable(_ word: String) -> Bool {
        !word.isEmpty && word.unicodeScalars.allSatisfy { scalar in
            ("a" ... "z").contains(scalar) || ("A" ... "Z").contains(scalar) || scalar == "'" || scalar == "\u{2019}"
        }
    }

    /// The corrector's word: lowercased, with curly apostrophes as "'".
    static func correctorWord(_ word: String) -> String {
        word.lowercased().replacingOccurrences(of: "\u{2019}", with: "'")
    }

    /// The pronoun I and its contractions, as the corrector sees them: always written with a capital I.
    static let pronounForms: Set<String> = ["i", "i'm", "i'll", "i've", "i'd"]

    /// Day and month names, always written with a capital first letter, also with "'s". Not "may" and "march",
    /// which are as often ordinary words.
    static let capitalizedNames: Set<String> = [
        "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday",
        "january", "february", "april", "june", "july", "august", "september", "october", "november", "december",
    ]

    /// Whether a word (as the corrector sees it) is always written with a capital first letter: the pronoun I
    /// (`pronounForms`) and the day and month names (`capitalizedNames`).
    static func takesCapital(_ word: String) -> Bool {
        pronounForms.contains(word) || capitalizedNames.contains(word)
            || (word.hasSuffix("'s") && capitalizedNames.contains(String(word.dropLast(2))))
    }

    /// Common chat abbreviations and slang, kept as typed without asking the corrector, as the user's never-correct
    /// words are: the corrector's lexicon would turn some of them into words ("lol" into "lil", "ur" into "our").
    static let chatWords: Set<String> = [
        "lol", "lmao", "lmk", "omg", "btw", "idk", "tbh", "imo", "brb", "ty", "thx", "np", "smh", "ikr", "nvm",
        "ok", "okay", "haha", "hahaha", "ugh", "yay", "gonna", "wanna", "gotta", "kinda", "sorta", "yeah", "nah",
        "yep", "nope", "ur", "shoulda", "coulda", "woulda", "musta", "outta", "lotta", "oughta", "hafta", "gimme", "lemme",
        "dunno", "hehe",
    ]

    /// Two words typed run together, corrected to the two words as Apple's keyboard does, whatever the corrector says
    /// (it would make "abit" "habit" and "alot" "almost"). No source is a lexicon word; the targets are two of them.
    static let runTogetherWords: [String: String] = ["abit": "a bit", "alot": "a lot", "aswell": "as well", "atleast": "at least"]

    /// Corrections made whatever the corrector says: lexicon words ("cant", "wont", "whats", "hows") almost always typed for
    /// the contraction, as the corrector already corrects "dont".
    static let fixedCorrections: [String: String] = ["cant": "can't", "wont": "won't", "whats": "what's", "hows": "how's"]

    /// Corrections made at a sentence's start only, whatever the corrector says ("Lets go" must not stay "Lets"): with
    /// no subject before it "lets" can't be the verb, so it is "let's". Within a sentence it is left to the
    /// corrector and the apostrophe twins ("she lets me"). Only words as unambiguous there: not "its" ("Its battery is low").
    static let sentenceStartCorrections: [String: String] = ["lets": "let's"]

    /// Very common misspellings known for certain, corrected as `fixedCorrections` are: the touch model scores a letter
    /// typed for one far from it ("definately") as almost impossible, so the corrector never offers these. Every
    /// target is a word of the bundle's lexicon and no source is one (checked against bundle b34).
    static let commonMisspellings: [String: String] = [
        "accomodate": "accommodate", "acheive": "achieve", "adress": "address", "arguement": "argument",
        "basicly": "basically", "becuase": "because", "begining": "beginning", "beleive": "believe", "belive": "believe",
        "buisness": "business", "calender": "calendar", "comming": "coming", "completly": "completely",
        "concious": "conscious", "definately": "definitely", "diffrent": "different", "dissapoint": "disappoint",
        "embarass": "embarrass", "enviroment": "environment", "existance": "existence", "experiance": "experience",
        "familar": "familiar", "finaly": "finally", "foriegn": "foreign", "freind": "friend", "goverment": "government",
        "happend": "happened", "immediatly": "immediately", "independant": "independent", "knowlege": "knowledge",
        "libary": "library", "maintainance": "maintenance", "millenium": "millennium", "neccessary": "necessary",
        "noticable": "noticeable", "occassion": "occasion", "occured": "occurred", "posession": "possession",
        "prefered": "preferred", "probaly": "probably", "publically": "publicly", "recieve": "receive",
        "recomend": "recommend", "relevent": "relevant", "religous": "religious", "remeber": "remember", "rythm": "rhythm",
        "seperate": "separate", "sucess": "success", "suprise": "surprise", "thier": "their", "tommorow": "tomorrow",
        "tounge": "tongue", "truely": "truly", "untill": "until", "wich": "which", "wierd": "weird", "writting": "writing",
    ]

    /// The correction made whatever the corrector says (`fixedCorrections`, `commonMisspellings`, `runTogetherWords`), if
    /// any.
    static func fixedCorrection(_ word: String) -> String? {
        fixedCorrections[word] ?? commonMisspellings[word] ?? runTogetherWords[word]
    }

    /// `fixedCorrection`, and at a sentence's start (`context`, normalized, holds no word of the sentence yet) the
    /// `sentenceStartCorrections`.
    static func fixedCorrection(_ word: String, context: String) -> String? {
        fixedCorrection(word) ?? (Autocorrector.sentenceWords(context).isEmpty ? sentenceStartCorrections[word] : nil)
    }

    /// English words that keep their accents, by the plain lexicon form: offered beside the plain word, never put in by a
    /// commit key (ARCHITECTURE.md, "Word autocorrect", Accented forms).
    static let accentedForms: [String: String] = [
        "cafe": "café", "cafes": "cafés", "resume": "résumé", "resumes": "résumés", "naive": "naïve", "fiance": "fiancé",
        "fiancee": "fiancée", "cliche": "cliché", "cliches": "clichés", "jalapeno": "jalapeño", "jalapenos": "jalapeños",
        "entree": "entrée", "entrees": "entrées", "decor": "décor", "creme": "crème", "brulee": "brûlée", "pinata": "piñata",
        "senor": "señor", "senora": "señora", "touche": "touché", "souffle": "soufflé", "saute": "sauté", "puree": "purée",
        "protege": "protégé", "passe": "passé", "facade": "façade", "voila": "voilà",
        "naivete": "naïveté", "flambe": "flambé", "consomme": "consommé", "creche": "crèche",
        "deja": "déjà", "risque": "risqué", "matinee": "matinée", "eclair": "éclair", "melee": "mêlée",
    ]

    /// Real words commonly typed for a contraction, by the word: the contraction is offered beside the word, never put in by
    /// a commit key (ARCHITECTURE.md, "Word autocorrect", Apostrophe forms). Each is the word with an apostrophe.
    static let apostropheForms: [String: String] = [
        "ill": "i'll", "id": "i'd", "well": "we'll", "were": "we're", "wed": "we'd", "hell": "he'll", "shell": "she'll",
        "shed": "she'd", "its": "it's", "lets": "let's",
    ]

    /// The forms offered beside a word as the corrector sees it, never put in (its accented form, `accentedForms`, and its
    /// apostrophe form, `apostropheForms`), in the typed word's case and with its trailing apostrophes.
    static func offered(_ lowered: String, typed word: String, tail: String) -> [String] {
        [accented(lowered, typed: word, tail: tail), apostropheForms[lowered].map { cased($0, like: word) + tail }].compactMap { $0 }
    }

    /// The accented form offered for a word as the corrector sees it, in the typed word's case and with its trailing
    /// apostrophes; nil for a word without one.
    static func accented(_ lowered: String, typed word: String, tail: String) -> String? {
        accentedForms[lowered].map { cased($0, like: word) + tail }
    }

    /// `candidates` with spelling matches (ARCHITECTURE.md, "Word autocorrect", Spelling matches): the best always (in
    /// the last slot when the strip is full, never over the first `protected`), the others in the slots left.
    static func adding(spelling matches: [String], to candidates: [String], protected: Int) -> [String] {
        var out = candidates
        for (rank, match) in matches.enumerated() where !out.contains(match) {
            if out.count < SwipeStrip.limit {
                out.append(match)
            } else if rank == 0, out.count > protected {
                out[out.count - 1] = match
            }
        }
        return out
    }

    /// The correction (lowercase) in the typed word's case: all capitals (two letters or more) stays all
    /// capitals, a capital first letter (or a word that always takes one, `takesCapital`) takes a capital first
    /// letter, and anything else is the lexicon form.
    static func cased(_ correction: String, like typed: String) -> String {
        let lower = correction.lowercased()
        let letters = typed.filter(\.isLetter)
        if letters.count >= 2, letters.allSatisfy(\.isUppercase) { return lower.uppercased() }
        let capital = typed.first(where: \.isLetter)?.isUppercase == true
        // Two words (a run split, or typed together): the first takes the case, each later one its own capital.
        return lower.split(separator: " ", omittingEmptySubsequences: false).enumerated().map { index, part in
            let word = String(part)
            guard let head = word.first, (index == 0 && capital) || takesCapital(word) else { return word }
            return head.uppercased() + word.dropFirst()
        }.joined(separator: " ")
    }

    /// A correction to make: what it replaces (the owned word's characters from the word's start, apostrophes
    /// after it included), what replaces it (the correction cased as the word, then those apostrophes), and the
    /// record to restore on a revert.
    struct Correction: Equatable {
        /// The word as the corrector saw it (lowercased): what a revert remembers.
        var word: String
        var typed: String
        var replacement: String
        var record: WordTapRecord
        /// A revert (or the typed words chosen on the strip) offers to never correct `word`; not after a retroactive
        /// repair, which changed the word before.
        var offersNeverCorrect = true
        /// An accidental space's merge (`merge`): no word is finished after it.
        var isMerge = false

        /// It replaces two words and the space between them (a merge or a retroactive repair), while `record` owns only the
        /// second: the space after it keeps no word as typed for a merge (`WordTapRecord.noteCorrectedSpace`).
        var spansSpace: Bool { typed.contains(" ") }
    }

    /// What a commit key does with the owned word: its correction, if any, and the strip's words to choose from
    /// after it. The words replace `typed`, each cased as the typed word and followed by its trailing apostrophes:
    /// the typed word first, then the correction (or, for a word kept for a vowel rival, the corrector's choice and the
    /// rival), then the corrector's suggestions, with the best spelling match of a word outside the lexicon
    /// (`adding(spelling:to:protected:)`) and the word's accented and apostrophe forms (`offered`), at most
    /// `SwipeStrip.limit` and only when there is a choice (none for a lexicon word the corrector keeps).
    struct Review: Equatable {
        var correction: Correction?
        var typed: String
        var choices: [String]
        /// The word kept as typed: its rivals for a retroactive repair at the next word (`WordCorrecting.retroactiveRivals`), for the
        /// record to keep with it after its space (`WordTapRecord.noteRivals`). None for a word corrected, split or fixed.
        var rivals: [RetroactiveCandidate] = []

        /// The index of the word the commit leaves in the field.
        var inserted: Int { correction == nil ? 0 : 1 }
    }

    /// The odds a known word re-decided by soft key edges needs against keeping it (`params(for:setup:)`): the bundle's
    /// margin for a word outside the lexicon. Chosen on the benchmark's dev split.
    static let softKeyMargin = 2.0

    /// The parameters a word is reviewed with: the setup's, but where soft key edges re-decided one of the word's taps (its
    /// point's nearest letter key is not the letter typed), a lexicon word needs only `softKeyMargin`, as the word typed
    /// is the prior's guess, not the finger's (ARCHITECTURE.md, "Word autocorrect", Re-decided taps).
    static func params(for entries: ArraySlice<WordTapRecord.Entry>, setup: AutocorrectSetup) -> AutocorrectParams {
        var params = setup.params
        guard params.marginKnown > softKeyMargin, entries.contains(where: { isRedecided($0, keys: setup.keys) }) else { return params }
        params.marginKnown = softKeyMargin
        return params
    }

    /// Whether a tap typed a letter other than its point's nearest letter key (soft key edges re-decided it).
    static func isRedecided(_ entry: WordTapRecord.Entry, keys: [PlacedKey]) -> Bool {
        nearestLetter(entry, keys: keys).map { $0 != String(entry.character).lowercased() } ?? false
    }

    /// The lowercase letter of the nearest letter key to a letter tap's point; nil without a point or a letter key there.
    private static func nearestLetter(_ entry: WordTapRecord.Entry, keys: [PlacedKey]) -> String? {
        guard let point = entry.point, entry.character.isLetter,
              let near = KeyboardLayout.nearestKey(toX: point.x, y: point.y, in: keys),
              case .character(let letter) = keys[near].action, keys[near].action.letterIndex != nil else { return nil }
        return letter.lowercased()
    }

    /// A profane word that soft key edges made of a word that is not (ARCHITECTURE.md, "Word autocorrect", Profanity): the
    /// letters of the nearest keys to `entries`' points, lowercase, when `typed` (lowercase) is profane, they differ from it
    /// (a re-decided tap), and they are a lexicon word that is not profane ("duck" whose u's edge typed "i"). Nil otherwise.
    static func softKeyRestoration(_ entries: ArraySlice<WordTapRecord.Entry>, typed: String,
                                   setup: AutocorrectSetup) -> String? {
        guard profanity.contains(typed) || profanity.contains(Autocorrector.key(of: typed)) else { return nil }
        let raw = entries.map { nearestLetter($0, keys: setup.keys) ?? String($0.character).lowercased() }.joined()
        guard raw != typed, !profanity.contains(raw), !profanity.contains(Autocorrector.key(of: raw)),
              setup.corrector.isWord(raw) else { return nil }
        return raw
    }

    /// The review of the owned word in `record` at a commit key, or nil to commit it as typed without asking the
    /// corrector. The record is the word: nothing is read from the field but the context before it (`before`, the
    /// text before the caret as the editor knows it, for the word model and the intent guards only). Nil without a
    /// setup, in a secure field or one that turns autocorrection off, for an unowned record or one without a letter, or
    /// for a word holding other characters, reverted in this keyboard session, one the user asked never to correct
    /// (`neverCorrect`) or a chat word (`chatWords`). A word with a hold (`CorrectionHold`: `allCapitals` for Caps Lock,
    /// `autocapitalization` the field's) stays as typed with the correction offered (a day or month name's capital
    /// excepted for a name), and nothing brings in profanity for another word (`introducesProfanity`); fixed
    /// corrections are made regardless, and so is a profane word soft key edges made of one that is not
    /// (`softKeyRestoration`). With `retroactive` (the proxy shows the word before this one, its space and this word, as
    /// for a merge), a retroactive repair of the word before (`repair`) when this word is kept as typed; a merge wins over
    /// it.
    static func review(before: String, record: WordTapRecord, reverted: Set<String>, neverCorrect: Set<String> = [],
                       merges: Bool = false, retroactive: Bool = false, allCapitals: Bool = false,
                       autocapitalization: AutocapitalizationMode = .sentences, setup: AutocorrectSetup?) -> Review? {
        guard let setup, !setup.secureTextEntry, !setup.autocorrectionDisabled, record.owned,
              let found = word(before: record.text) else { return nil }
        // An emoji search's letters stay as typed (ARCHITECTURE.md, "Emoji search").
        guard !EmojiSearch.startsSearch(record: record, before: before) else { return nil }
        let entries = record.entries
        let word = String(entries[found.word].map(\.character))
        guard isCorrectable(word) else { return nil }
        let lowered = correctorWord(word)
        guard !reverted.contains(lowered), !neverCorrect.contains(lowered), !chatWords.contains(lowered) else { return nil }
        let points: [(x: Double, y: Double)?] = entries[found.word].map { $0.point.map { (x: $0.x, y: $0.y) } }
        // The text before the word, when the editor's text ends with it (it always should); none otherwise.
        let leading = entries.count - found.word.lowerBound
        let prior = before.hasSuffix(found.run) ? String(before.dropLast(leading)) : ""
        let context = TapPrior.normalizeContext(prior)
        let params = Self.params(for: entries[found.word], setup: setup)
        let reviewed = setup.corrector.review(context: context, word: lowered, points: points, keys: setup.keys,
                                              params: params, limit: SwipeStrip.limit)
        // A missed space beats the single-word correction it was scored against.
        let split = allowedSplit(reviewed.split, typed: word)
        let modelled = split ?? reviewed.correction
        let fixed = fixedCorrection(lowered, context: context)
            ?? softKeyRestoration(entries[found.word], typed: lowered, setup: setup)
        let changes = fixed == nil && !modelled.isEmpty && modelled != lowered
        // Profanity for another word: neither put in nor offered.
        let profane = changes && introducesProfanity(modelled, typed: lowered)
        // A word typed as meant (an acronym, a name, a stretched or repeated word): kept, the correction offered.
        let held = changes && !profane && holds(CorrectionHold.of(word, before: prior, allCapitals: allCapitals,
                                                                  autocapitalization: autocapitalization,
                                                                  isWord: setup.corrector.isWord),
                                                typed: lowered, modelled)
        // A vowel rival about as likely as the corrector's choice: the word stays as typed, and both are offered. A profane
        // rival for another word is none: neither offered nor keeping the word.
        let rival = changes && !profane && !held && split == nil
            ? setup.corrector.vowelRival(context: context, word: lowered, correction: modelled, keys: setup.keys)
                .flatMap { introducesProfanity($0, typed: lowered) ? nil : $0 } : nil
        // An apostrophe twin too little likelier than the word: the word stays as typed, and the twin is offered.
        let twin = changes && !profane && !held && rival == nil && split == nil
            && setup.corrector.keepsWordOverTwin(context: context, word: lowered, correction: modelled)
        let corrected = fixed ?? (rival == nil && !twin && !held && !profane ? modelled : lowered)
        let suggested = reviewed.suggestions.filter { !introducesProfanity($0, typed: lowered) }
        let tail = String(entries[found.word.upperBound...].map(\.character))
        let typed = word + tail
        var correction: Correction?
        if !corrected.isEmpty, corrected.lowercased() != lowered, cased(corrected, like: word) != word {
            correction = Correction(word: lowered, typed: typed, replacement: cased(corrected, like: word) + tail, record: record)
        } else if takesCapital(lowered), let first = word.first, first.isLowercase {
            // A kept word that always takes a capital (the pronoun I, one letter below the corrector's minimum
            // length, or a day or month name) gets it, the rest as typed.
            correction = Correction(word: lowered, typed: typed, replacement: first.uppercased() + word.dropFirst() + tail,
                                    record: record)
        }
        // An accidental space before the word: the word before it, the space as a letter and this word may be one word, against
        // keeping both and against this word's own correction or split (never a fixed correction, which is certain).
        if merges, fixed == nil, let merged = merge(before: before, record: record, word: word, lowered: lowered,
                                                    corrected: corrected != lowered && !corrected.isEmpty ? corrected : nil,
                                                    reverted: reverted, neverCorrect: neverCorrect, allCapitals: allCapitals,
                                                    autocapitalization: autocapitalization, setup: setup) {
            return merged
        }
        if retroactive, fixed == nil, correction == nil, found.word.lowerBound == 0,
           let repaired = repair(before: before, record: record, word: lowered, typed: typed, reverted: reverted,
                                 neverCorrect: neverCorrect, allCapitals: allCapitals, autocapitalization: autocapitalization,
                                 setup: setup) {
            return repaired
        }
        var choices = [typed]
        let offeredFirst = (rival.map { [modelled, $0] } ?? (twin || held ? [modelled] : [])).map { cased($0, like: word) + tail }
        for choice in (correction.map { [$0.replacement] } ?? []) + offeredFirst + suggested.map({ cased($0, like: word) + tail })
        where choices.count < SwipeStrip.limit && !choices.contains(choice) {
            choices.append(choice)
        }
        let protected = correction != nil ? 2 : 1 + offeredFirst.count
        let spelled = reviewed.spellingMatches.filter { !introducesProfanity($0, typed: lowered) }
        choices = adding(spelling: spelled.map { cased($0, like: word) + tail }, to: choices, protected: protected)
        // The accented and apostrophe forms, beside the word as typed: choices, never a correction.
        for form in offered(lowered, typed: word, tail: tail) {
            choices = adding(spelling: [form], to: choices, protected: protected)
        }
        // Rivals only for a word the corrector kept, not one held as typed (which is never repaired either).
        let kept = correction == nil && fixed == nil && split == nil && !held
        let rivals = kept ? setup.corrector.retroactiveRivals(context: context, word: lowered, points: points, keys: setup.keys,
                                                              params: params) : []
        return Review(correction: correction, typed: typed, choices: choices.count > 1 ? choices : [], rivals: rivals)
    }

    /// A retroactive repair of the word before the owned one (ARCHITECTURE.md, "Word autocorrect", Retroactive repair):
    /// the finished word's rival that `word` (as the corrector sees it, kept as `typed`) makes likelier, as one correction
    /// of both words and the space. Nil when the word before has no rivals or holds anything but letters, is reverted, never
    /// corrected or a chat word, has a hold (`CorrectionHold`, any: a word typed as meant is not the prior's to change), or
    /// no rival that brings in no profanity (`introducesProfanity`) is likely enough.
    private static func repair(before: String, record: WordTapRecord, word: String, typed: String, reverted: Set<String>,
                               neverCorrect: Set<String>, allCapitals: Bool, autocapitalization: AutocapitalizationMode,
                               setup: AutocorrectSetup) -> Review? {
        guard record.boundary == " ", let finished = record.finished,
              finished.entries.allSatisfy(\.character.isLetter) else { return nil }
        let previous = String(finished.entries.map(\.character))
        let head = correctorWord(previous)
        guard isCorrectable(previous), !reverted.contains(head), !neverCorrect.contains(head), !chatWords.contains(head) else {
            return nil
        }
        let rivals = finished.rivals.filter { !introducesProfanity($0.form, typed: head) }
        guard !rivals.isEmpty else { return nil }
        let pair = previous + " " + record.text
        guard before.hasSuffix(pair) else { return nil }
        let prior = String(before.dropLast(pair.count))
        guard CorrectionHold.of(previous, before: prior, allCapitals: allCapitals, autocapitalization: autocapitalization,
                                isWord: setup.corrector.isWord) == nil else { return nil }
        let context = TapPrior.normalizeContext(prior)
        guard let rival = setup.corrector.retroactive(context: context, word: head, rivals: rivals, next: word,
                                                      params: setup.params) else { return nil }
        let replacement = cased(rival.form, like: previous) + " " + typed
        let original = previous + " " + typed
        guard replacement != original else { return nil }
        let correction = Correction(word: head, typed: original, replacement: replacement, record: record, offersNeverCorrect: false)
        return Review(correction: correction, typed: original, choices: [original, replacement])
    }

    /// Whether `hold` keeps `typed` (as the corrector sees it), which the corrector would change to `correction`: any
    /// hold, except for an apostrophe put back ("DONT" → "DON'T"), a name's that the correction capitalizes anyway (a day
    /// or month name, "Firday" → "Friday"), and a stretched word's that the correction only takes one letter out of the
    /// stretch (a double tap, "threee" → "three").
    static func holds(_ hold: CorrectionHold?, typed: String, _ correction: String) -> Bool {
        guard let hold, Autocorrector.key(of: correction) != Autocorrector.key(of: typed) else { return false }
        if hold == .properNoun, let first = correction.split(separator: " ").first, takesCapital(String(first)) { return false }
        if hold == .stretched, CorrectionHold.isDoubleTap(Array(typed), of: Array(correction)) { return false }
        return true
    }

    /// The corrector's split of the word `typed` (ARCHITECTURE.md, "Word autocorrect", Missed spaces), except of three letters
    /// typed with a capital, a name more often than two words ("Ina", "Isa").
    static func allowedSplit(_ split: String?, typed word: String) -> String? {
        guard let split else { return nil }
        return word.count == 3 && word.contains(where: \.isUppercase) ? nil : split
    }

    /// An accidental space (ARCHITECTURE.md, "Word autocorrect", Accidental spaces): the owned word (with `corrected`, the
    /// correction a commit would otherwise make of it, if any), the word the space before it finished (`record.finished`) and
    /// that space's tap as one lexicon word, or as two with the space moved (`WordCorrecting.merge`), cased as the two words
    /// typed together. When the commit key that typed that space corrected the word before it, the word as typed is merged
    /// (`Finished.corrected`), and what the correction put in is what the merge replaces. Its correction replaces both words
    /// and the space as shown (`typed`, "deli ate"), and the strip offers them and the merge. Nil when the space had no point
    /// (another key or layer, or a point the keys moved from), either word holds anything but letters, is reverted, never
    /// corrected or a chat word, the pair was reverted, or the corrector keeps them.
    private static func merge(before: String, record: WordTapRecord, word: String, lowered: String, corrected: String?,
                              reverted: Set<String>, neverCorrect: Set<String>, allCapitals: Bool,
                              autocapitalization: AutocapitalizationMode, setup: AutocorrectSetup) -> Review? {
        guard record.boundary == " ", let finished = record.finished, let space = finished.space,
              record.entries.allSatisfy(\.character.isLetter) else { return nil }
        let entries = finished.corrected?.entries ?? finished.entries
        guard entries.allSatisfy(\.character.isLetter) else { return nil }
        let previous = String(entries.map(\.character))
        let head = correctorWord(previous)
        guard isCorrectable(previous), isCorrectable(word), !reverted.contains(head + " " + lowered) else { return nil }
        for kept in [head, lowered] where reverted.contains(kept) || neverCorrect.contains(kept) || chatWords.contains(kept) {
            return nil
        }
        let typed = (finished.corrected?.shown ?? previous) + " " + word
        guard before.hasSuffix(typed) else { return nil }
        let shownPrevious = finished.corrected?.shown ?? previous
        let prior = String(before.dropLast(typed.count))
        // Either word typed as meant (a capital, a stretched letter) is not half of another word.
        for (part, text) in [(previous, prior), (word, prior + shownPrevious + " ")] {
            let hold = CorrectionHold.of(part, before: text, allCapitals: allCapitals, autocapitalization: autocapitalization,
                                         isWord: setup.corrector.isWord)
            if let hold, hold != .primed { return nil }
        }
        let context = TapPrior.normalizeContext(prior)
        let points: [(x: Double, y: Double)?] = entries.map { $0.point.map { (x: $0.x, y: $0.y) } }
        guard let merged = setup.corrector.merge(context: context, previous: head, points: points,
                                                 shown: finished.corrected.map { correctorWord($0.shown) },
                                                 space: (space.x, space.y), word: lowered,
                                                 wordPoints: record.entries.map { $0.point.map { (x: $0.x, y: $0.y) } },
                                                 correction: corrected,
                                                 keys: setup.keys, params: setup.params),
              !introducesProfanity(merged, typed: head + " " + lowered) else { return nil }
        let replacement = cased(merged, like: previous + word)
        guard replacement != typed else { return nil }
        let correction = Correction(word: head + " " + lowered, typed: typed, replacement: replacement, record: record,
                                    isMerge: true)
        return Review(correction: correction, typed: typed, choices: [typed, replacement])
    }

    /// The strip while a word is typed (ARCHITECTURE.md, "Word autocorrect", Suggestions while typing), and what a
    /// choice replaces.
    struct Typing: Equatable {
        var strip: SwipeStrip
        /// The word so far as typed, trailing apostrophes included: what keeping it leaves.
        var typed: String
        /// The word as the corrector sees it (lowercased): what keeping it over a pending correction reverts.
        var word: String
        /// The characters a choice deletes: the word's from its start, trailing apostrophes included.
        var deletes: Int
    }

    /// The strip for the owned word being typed in `record` (`before`: the text before the caret as the editor
    /// knows it, for the context), or nil for none. Nil where `review` would not ask the corrector (except for a word
    /// it keeps: a reverted, never-correct or chat word still gets suggestions, without a pending correction), in URL
    /// and email fields, and when there is nothing to offer but the word as typed.
    /// - A pending correction (what a commit key would do, `review`'s rules included: "cant" → "can't", day names'
    ///   capitals): the word as typed, quoted (a tap keeps it), the correction, marked, then the best other. A correction
    ///   with a vowel rival (`WordCorrecting.vowelRival`) is none: the word as typed, the correction and the rival. Nor is
    ///   one of a word with a hold (`CorrectionHold`): the word as typed and the correction; nor one to profanity for
    ///   another word, which is not offered either.
    /// - Otherwise the word as typed when it is a lexicon word (or kept, or nothing else is offered), then the best
    ///   others. Every word takes the typed word's case and trailing apostrophes.
    /// - A word that is no lexicon word (and not kept) that none of the others completes also gets its spelling matches
    ///   (`adding(spelling:to:protected:)`), after the word as typed when nothing else is offered; a word with an accented
    ///   or apostrophe form (`offered`) gets that the same way.
    static func typingStrip(before: String, record: WordTapRecord, reverted: Set<String>, neverCorrect: Set<String> = [],
                            allCapitals: Bool = false, autocapitalization: AutocapitalizationMode = .sentences,
                            setup: AutocorrectSetup?) -> Typing? {
        guard let setup, setup.suggestsWhileTyping, record.owned, let found = word(before: record.text),
              !EmojiSearch.startsSearch(record: record, before: before) else { return nil }
        let entries = record.entries
        let word = String(entries[found.word].map(\.character))
        guard isCorrectable(word) else { return nil }
        let lowered = correctorWord(word)
        let deletes = entries.count - found.word.lowerBound
        let prior = before.hasSuffix(found.run) ? String(before.dropLast(deletes)) : ""
        let context = TapPrior.normalizeContext(prior)
        let tail = String(entries[found.word.upperBound...].map(\.character))
        let typed = word + tail
        // Apostrophes after the word so far are the middle of a contraction ("don'"), not a closing quote: the
        // completions start with them, and nothing is put back after the words offered.
        let contraction = !tail.isEmpty
        let prefix = contraction ? correctorWord(typed) : lowered
        let points: [(x: Double, y: Double)?] = entries[found.word.lowerBound...].prefix(contraction ? deletes : found.word.count)
            .map { $0.point.map { (x: $0.x, y: $0.y) } }
        let predicted = setup.corrector.predictions(context: context, word: prefix, points: points, keys: setup.keys,
                                                    params: Self.params(for: entries[found.word], setup: setup),
                                                    limit: SwipeStrip.limit)
        // Caps lock (`allCapitals`): a word typed in capitals so far, one letter included, is all capitals.
        let capitals = allCapitals && !word.isEmpty && word.filter(\.isLetter).allSatisfy(\.isUppercase)
        let kept = reverted.contains(lowered) || neverCorrect.contains(lowered) || chatWords.contains(lowered)
        func shown(_ form: String) -> String { (capitals ? form.uppercased() : cased(form, like: word)) + tail }
        var correction: String?
        // A vowel rival as likely as the correction: no correction pending; the word as typed, the correction and the rival.
        var held: [String] = []
        if !kept, !contraction {
            // As `review`: a fixed correction, or a profane word soft key edges made of one that is not.
            let certain = fixedCorrection(lowered, context: context)
                ?? softKeyRestoration(entries[found.word], typed: lowered, setup: setup)
            let fixed = certain ?? allowedSplit(predicted.split, typed: word)
            if let corrected = fixed ?? predicted.correction, corrected.lowercased() != lowered, cased(corrected, like: word) != word {
                // As `review`: no profanity for another word, and a word with a hold kept with the correction offered.
                if certain == nil, introducesProfanity(corrected, typed: lowered) {
                    // Profanity for another word: neither pending nor offered.
                } else if certain == nil, holds(CorrectionHold.of(word, before: prior, allCapitals: allCapitals,
                                                                  autocapitalization: autocapitalization,
                                                                  isWord: setup.corrector.isWord),
                                                typed: lowered, corrected) {
                    held = [shown(corrected)]
                } else if fixed == nil, let rival = setup.corrector.vowelRival(context: context, word: lowered, correction: corrected,
                                                                                keys: setup.keys),
                          !introducesProfanity(rival, typed: lowered) {
                    held = [shown(corrected), shown(rival)]
                } else if fixed == nil, setup.corrector.keepsWordOverTwin(context: context, word: lowered, correction: corrected) {
                    held = [shown(corrected)]
                } else {
                    correction = shown(corrected)
                }
            } else if takesCapital(lowered), let first = word.first, first.isLowercase {
                correction = first.uppercased() + word.dropFirst() + tail
            }
        }
        let others = predicted.words.filter { !introducesProfanity($0, typed: lowered) }
            .map { (capitals ? $0.uppercased() : cased($0, like: word)) + (contraction ? "" : tail) }
        // A word that is no word and that nothing offered completes also gets its spelling matches.
        var spelled: [String] = []
        if !predicted.isWord, !kept, !contraction, !predicted.words.contains(where: { $0.hasPrefix(prefix) }) {
            spelled = setup.corrector.spellingMatches(context: context, word: lowered, params: setup.params, limit: SwipeStrip.limit)
                .filter { !introducesProfanity($0, typed: lowered) }
                .map { (capitals ? $0.uppercased() : cased($0, like: word)) + tail }
        }
        var candidates: [String] = []
        // Spelling matches are a guess: they never hide the word as typed, which is what a space keeps.
        let showsTyped = predicted.isWord || kept || others.isEmpty || !held.isEmpty
        for choice in (correction.map { [typed, $0] } ?? (showsTyped ? [typed] : [])) + held + others
        where candidates.count < SwipeStrip.limit && !candidates.contains(choice) {
            candidates.append(choice)
        }
        let protected = correction != nil ? 2 : !held.isEmpty ? 1 + held.count : showsTyped ? 1 : 0
        candidates = adding(spelling: spelled, to: candidates, protected: protected)
        if !contraction {
            for form in offered(lowered, typed: word, tail: tail) {
                candidates = adding(spelling: [capitals ? form.uppercased() : form], to: candidates, protected: protected)
            }
        }
        guard candidates != [typed], !candidates.isEmpty else { return nil }
        let live = correction == nil ? SwipeStrip.Live(quoted: nil, marked: nil) : SwipeStrip.Live(quoted: 0, marked: 1)
        return Typing(strip: SwipeStrip(candidates: candidates, inserted: live.marked ?? 0, live: live), typed: typed, word: lowered,
                      deletes: deletes)
    }
}
