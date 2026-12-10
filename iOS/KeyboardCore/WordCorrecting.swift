import Foundation

/// A word corrector (ARCHITECTURE.md, "Word autocorrect"): given the normalized context before a just-typed
/// word (`TapPrior.normalizeContext`), the word lowercased, and the touch-down point of each of its
/// characters in key-area points (nil for a character typed without a letters-layer tap), the word to
/// commit: `word` itself or a lexicon form, lowercase. Deterministic: caches (of sentence contexts) never
/// change a result. `Autocorrector` implements it; the keyboard depends only on this.
protocol WordCorrecting: AnyObject {
    func correct(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                 params: AutocorrectParams) -> String
    /// The suggestion strip's words for the same inputs: up to `limit` lexicon forms other than `word`, lowercase,
    /// best first, ranked as `correct` ranks its candidates (channel plus weighted model log probability; ties to
    /// the higher frequency, then the first form) but with no margin: every form whose posterior odds against
    /// keeping the word are at least the suggestion floor, for a lexicon word too. None for a word typed as meant
    /// (no form near enough), or one `correct` keeps without looking (invalid inputs, a key shorter than
    /// `minLength`).
    func suggestions(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                     params: AutocorrectParams, limit: Int) -> [String]
    /// While a word is typed (ARCHITECTURE.md, "Word autocorrect", Suggestions): what a commit key would make of
    /// it, and up to `limit` other lexicon forms, best first, none far less likely than the first word the strip
    /// shows. `word` is the word so far, as for `correct`.
    func predictions(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                     params: AutocorrectParams, limit: Int) -> WordPredictions
    /// Spelling matches (ARCHITECTURE.md, "Word autocorrect", Spelling matches): for a word outside the lexicon, up to
    /// `limit` lexicon forms within the corrector's edit limit of it whatever the keys' distance, lowercase, fewest
    /// edits first, then by the word model in the context. Suggestions only: nothing corrects from them.
    func spellingMatches(context: String, word: String, params: AutocorrectParams, limit: Int) -> [String]
    /// A vowel rival (ARCHITECTURE.md, "Word autocorrect", Vowel rivals): for a word outside the lexicon that a commit would
    /// correct to `correction`, a lexicon form one vowel away from it that the touch model counts as a far miss, about as
    /// likely as the correction by the word model in `context`; lowercase. Nil for none. The keyboard then keeps the word
    /// and offers both.
    func vowelRival(context: String, word: String, correction: String, keys: [PlacedKey]) -> String?
    /// An apostrophe twin (ARCHITECTURE.md, "Word autocorrect", Apostrophe twins): for a lexicon word a commit would correct
    /// to its twin, the same letters with an apostrophe ("were" to "we're"), whether the twin is too little likelier by the
    /// word model in `context` to replace it. The keyboard then keeps the word and offers the twin.
    func keepsWordOverTwin(context: String, word: String, correction: String) -> Bool
    /// Next words (ARCHITECTURE.md, "Word autocorrect", Next words): after a finished word and a space, up to `limit` likely
    /// next words given the sentence so far (`context`, normalized), lowercase, best first by the word model; only words
    /// likely enough, and none far less likely than the best. None for a limit below 1.
    func nextWords(context: String, limit: Int) -> [String]
    /// A missed space (ARCHITECTURE.md, "Word autocorrect", Missed spaces): for the same inputs as `correct`, the word as two
    /// lexicon words separated by a space ("see how"), lowercase, when they beat keeping it and its best single-word
    /// correction by the split margin; nil otherwise.
    func split(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
               params: AutocorrectParams) -> String?
    /// An accidental space (ARCHITECTURE.md, "Word autocorrect", Accidental spaces): for `previous` (lowercase letters as
    /// typed, with its taps' `points`) and `word` (lowercase letters) typed with a space between them tapped at `space`, one
    /// lexicon word (`previous` + a letter + `word`, "delicate" for "deli ate", or `previous` + `word`, "tomorrow" for "to
    /// morrow") or two with the space moved by one letter ("the car" for "th ecar"), lowercase, when that beats keeping both
    /// words, `previous` read as `shown` (what a commit put in for it at its space, when it corrected it), and `word` read as
    /// `correction` (what a commit would otherwise make of it, if anything: a word, or a split's words; `wordPoints` are its
    /// taps), by the merge margin;
    /// nil otherwise. `context` is the normalized text before `previous`.
    func merge(context: String, previous: String, points: [(x: Double, y: Double)?], shown: String?,
               space: (x: Double, y: Double), word: String, wordPoints: [(x: Double, y: Double)?], correction: String?,
               keys: [PlacedKey], params: AutocorrectParams) -> String?
    /// The word-aware tap prior (ARCHITECTURE.md, "Soft key edges", Word-aware prior): given the normalized sentence before
    /// the word being typed and the word so far (`prefix`, lowercase letters and apostrophes, empty at a word's start), the
    /// log probabilities over `TapPrior.output` (a–z, then space: the word ends here) of the next character, from the word
    /// model's probabilities of the lexicon forms that continue `prefix`. Nil when no form continues it.
    func nextLetterLogProbs(context: String, prefix: String) -> [Double]?
    /// Whether a space bar tap at `point` may have been meant for the bottom-row letter above it: a letter's touch
    /// likelihood there at least the accidental space's floor of the space bar's (`Autocorrector.mergeTouchFloor`). A
    /// second space there makes no double space's period (ARCHITECTURE.md, "Word autocorrect", Accidental spaces).
    func spaceTapMayBeLetter(x: Double, y: Double, keys: [PlacedKey]) -> Bool
    /// A lexicon word's rivals for a retroactive repair at the next word (ARCHITECTURE.md, "Word autocorrect", Retroactive
    /// repair), for the same inputs as `correct`: other forms with their posterior log odds against keeping the word, as
    /// `correct` scores them; its apostrophe twin first, if any, then the likeliest others. None for a word outside the
    /// lexicon, or one `correct` keeps without looking.
    func retroactiveRivals(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                           params: AutocorrectParams) -> [RetroactiveCandidate]
    /// The rival of `word` that the word after it (`next`, as it is committed) makes likelier than keeping `word` by the
    /// retroactive margins, or nil: each rival's odds plus `lmWeight` × (log P(next | the words, rival) − log P(next | the
    /// words, word)). `context` is the normalized text before `word`.
    func retroactive(context: String, word: String, rivals: [RetroactiveCandidate], next: String,
                     params: AutocorrectParams) -> RetroactiveCandidate?
    /// Drops every cache that holds context or words (the keyboard calls it when it hides). Results after it
    /// are the same as before.
    func forgetContext()
    /// Whether `word` (lowercase) is one of the corrector's words: what tells a stretched word ("sooo") from a run of
    /// letters (ARCHITECTURE.md, "Word autocorrect", Intent guards).
    func isWord(_ word: String) -> Bool
    /// Combined commit-key review: `correct`, `suggestions`, and `spellingMatches` in one call so implementations
    /// can share one trie walk, scoring pass, or matching `predictions` result from the just-typed letter.
    func review(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                params: AutocorrectParams, limit: Int) -> WordReview
}

extension WordCorrecting {
    /// None: a corrector without a lexicon knows no word.
    func isWord(_ word: String) -> Bool { false }
    func nextLetterLogProbs(context: String, prefix: String) -> [Double]? { nil }

    func spaceTapMayBeLetter(x: Double, y: Double, keys: [PlacedKey]) -> Bool { false }

    func retroactiveRivals(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                           params: AutocorrectParams) -> [RetroactiveCandidate] { [] }

    func retroactive(context: String, word: String, rivals: [RetroactiveCandidate], next: String,
                     params: AutocorrectParams) -> RetroactiveCandidate? { nil }

    func review(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                params: AutocorrectParams, limit: Int) -> WordReview {
        WordReview(
            correction: correct(context: context, word: word, points: points, keys: keys, params: params),
            suggestions: suggestions(context: context, word: word, points: points, keys: keys, params: params, limit: limit),
            spellingMatches: spellingMatches(context: context, word: word, params: params, limit: limit),
            split: split(context: context, word: word, points: points, keys: keys, params: params)
        )
    }
}

/// Another reading of a word kept as typed, kept with the word after its space until the next word is committed
/// (ARCHITECTURE.md, "Word autocorrect", Retroactive repair). In memory only.
struct RetroactiveCandidate: Equatable, Sendable {
    /// The lexicon form, lowercase.
    var form: String
    /// Its posterior log odds against keeping the word, given the words before it (channel plus weighted model).
    var logOdds: Double
    /// The same letters as the word with an apostrophe ("we're" for "were").
    var isTwin: Bool
}

/// Combined commit-key result from `WordCorrecting.review`, lowercase lexicon forms.
struct WordReview: Equatable, Sendable {
    /// What `correct` commits (`word` itself when kept, or the replacement form).
    var correction: String
    /// Up to `limit` other lexicon forms at the suggestion floor, best first.
    var suggestions: [String]
    /// Up to `limit` spelling matches for a word outside the lexicon, fewest edits first.
    var spellingMatches: [String]
    /// The word as two lexicon words (`WordCorrecting.split`), or nil.
    var split: String? = nil
}

/// The corrector's predictions for a word being typed (`WordCorrecting.predictions`), lowercase lexicon forms.
struct WordPredictions: Equatable, Sendable {
    /// What `correct` would commit instead of the word; nil when it keeps it.
    var correction: String?
    /// Forms other than the word, best first: its completions and its typo-tolerant matches.
    var words: [String]
    /// The word is a lexicon form.
    var isWord: Bool
    /// What a commit key would split the word into (`WordCorrecting.split`); nil for none.
    var split: String?

    init(correction: String? = nil, words: [String], isWord: Bool, split: String? = nil) {
        self.correction = correction
        self.words = words
        self.isWord = isWord
        self.split = split
    }
}
