import Foundation

/// The word corrector (ARCHITECTURE.md, "Word autocorrect"): replaces a just-typed word with a lexicon form
/// when the touch evidence and the word model favour it by the margin. Pure and deterministic, Float64.
/// Reference: localflow-swipe `tap/autocorrect.py` (`Corrector`), whose contract this port follows; it
/// matches the reference on the generated fixtures (`AutocorrectFixtures`).
///
/// - The typed key is the word's letters (apostrophes removed), each paired with its tap. Keys shorter than
///   `minLength` letters are kept.
/// - Candidates: every lexicon key within optimal-string-alignment distance `maxEdits` of the typed key
///   (`maxEditsShort` for keys of at most `shortLength` letters), with all its forms.
/// - Score: the channel (the best alignment within the edit limit: a typed letter at a candidate letter
///   scores log(1 − pOmit − pInsert − pTranspose) plus its tap's touch log likelihood there, a letter without
///   a tap 0 at its own letter and −∞ elsewhere; an omitted candidate letter log pOmit; an inserted typed
///   letter log pInsert + log q, q mixing a repeat of the previous candidate letter, a slip onto its
///   neighbours and a uniform stray tap over the letters area; two swapped letters log pTranspose plus both
///   taps at their keys) plus `lmWeight` × the word model's log probability given the sentence's words.
/// - Spelling channel ("Word autocorrect", Spelling channel), with `wSpelling` > 0 and `spelling` tables: each step of
///   an alignment that is an edit scores logaddexp(motor, log `wSpelling` + spelling), motor its score above and
///   spelling, with m the match log above and t(x) the step's tap's touch log likelihood at key x (0 for a letter
///   without a tap typed as x): typed x at candidate letter c ≠ x, m + sub[c, x] + t(x); candidate letter c omitted
///   after p (START for the first), dele[p, c]; typed x inserted after candidate letter c (START before the first,
///   where the motor term still judges it against the first), m + ins[c, x] + t(x); candidate letters p, c typed as c,
///   p, 2m + trans[p, c] + both taps' touch log likelihoods. Matches and keep are unchanged. `wSpelling` 0 ignores the
///   tables: the scores are the motor channel's, bit for bit.
/// - Keep scores the typed key with every letter matched, plus `lmWeight` × its model log probability if it
///   is a lexicon form, else `lmWeight` × log P("<unk>") + `logOOV`.
/// - The best form (ties: higher frequency, then alphabetically first) replaces the word only if it beats
///   keep by log(margin): `marginOOV` for a word outside the lexicon; for a lexicon word `marginApostrophe`
///   when the best has the typed key, else `marginKnown`.
/// - Suggestions (the strip after a commit key) rank the same scores without a margin, for any word, lexicon words
///   included: the forms other than the word whose odds against keeping it are at least `suggestionFloor`.
/// - Archaic forms (`archaicForms`: "ne'er", "o'er", ...) are never a candidate, a completion, a spelling match or a next
///   word (the reference has no such list).
///
/// Where the reference raises (taps of the wrong count, a word with characters other than a–z and
/// apostrophes, invalid parameters, a negative, NaN or infinite `wSpelling`, keys without a letter pitch),
/// this keeps the word. One exception: `wSpelling` > 0 without tables scores the motor channel alone (the
/// reference raises; the manifest refuses such presets, so the keyboard never gets here). Main thread
/// only: the word model caches by context until `forgetContext()`, and the corrector its letters layout
/// and spelling constants. Nothing here logs, stores or sends its inputs.
final class Autocorrector: WordCorrecting {
    /// The model's word for every word outside its vocabulary (`tap.wordlm.UNK`).
    static let unknown = WordModelVocabulary.unknown
    /// Neighbours for slips: other letter keys whose centres are within this many letter pitches
    /// (`tap.typos.NEIGHBOUR_REACH`).
    static let neighbourReach = 1.5

    let lexicon: WordLexicon
    let model: WordModel
    let touch: TapDecoder.TouchModel
    /// The spelling channel's tables; nil scores the motor channel alone whatever `wSpelling` is.
    let spelling: SpellingTables?
    /// The false-positive guards on the choice (`AutocorrectGuards`); `.reference` is the reference's choice.
    let guards: AutocorrectGuards

    private var layout: Layout?
    private var spellingConstants: SpellingConstants?

    private struct CachedTapPoint: Equatable {
        var x: Double
        var y: Double
    }

    private struct WordCacheKey: Equatable {
        var context: String
        var word: String
        var points: [CachedTapPoint?]
        var keys: [PlacedKey]
        var params: AutocorrectParams

        init(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey], params: AutocorrectParams) {
            self.context = context
            self.word = word
            self.points = points.map { $0.map { CachedTapPoint(x: $0.x, y: $0.y) } }
            self.keys = keys
            self.params = params
        }
    }

    private struct CachedWordAnalysis {
        var key: WordCacheKey
        var words: [String]
        var known: Bool
        var correction: String
        var suggestions: [String]
        var suggestionLimit: Int
        var spellingCandidates: [(node: Int, distance: Int)]
        var spellingMatches: [String]?
        var spellingLimit: Int
        var split: String?
    }

    /// The last word analyzed by `predictions` (while typing), reused by `spellingMatches` in the same
    /// keystroke and by `review` when a commit key immediately follows. Dropped by `forgetContext`.
    private var lastWordAnalysis: CachedWordAnalysis?
    /// A typed word's candidate keys and its channel's columns: buffers kept from word to word, released by
    /// `forgetContext`.
    private var keyMatches = KeyMatches()
    private let channel = Channel()

    init(lexicon: WordLexicon, model: WordModel, touch: TapDecoder.TouchModel = .standard, spelling: SpellingTables? = nil,
         guards: AutocorrectGuards = .reference) {
        self.lexicon = lexicon
        self.model = model
        self.touch = touch
        self.spelling = spelling
        self.guards = guards
    }

    // MARK: Correcting

    func correct(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                 params: AutocorrectParams) -> String {
        guard let typed = Typed(word), points.count == typed.bytes.count else { return word }
        let p = params
        let n = typed.codes.count
        guard n >= p.minLength else { return word }
        guard n > 0, let constants = Constants(p) else { return word }
        let known = lexicon.contains(word)
        let lowest: Double
        if !known {
            lowest = constants.thresholdOOV
        } else if lexicon.forms(ofKey: typed.key).contains(where: { $0 != word }) {
            lowest = min(constants.thresholdKnown, constants.thresholdApostrophe)
        } else {
            lowest = constants.thresholdKnown
        }
        guard lowest != .infinity else { return word }
        guard let search = search(typed, points: points, keys: keys, params: p, constants: constants) else { return word }
        let words = Self.sentenceWords(context)
        let keep = keepScore(typed, word: word, known: known, search: search, words: words, params: p, constants: constants)

        // A model log probability is at most 0, so a channel below keep + the lowest threshold cannot win.
        guard let scored = scoredForms(search, words: words, params: p, bar: p.lmWeight >= 0 ? keep + lowest : nil)
        else { return word }
        return choice(ids: scored.ids, scores: scored.scores, keep: keep, own: known ? lexicon.formID(of: word) : nil,
                      typed: typed, known: known, constants: constants, search: search, words: words) ?? word
    }

    /// Combined commit-key review (`WordCorrecting.review`): reuses a matching `predictions` analysis from
    /// the just-typed letter when available, otherwise runs one trie walk, one channel search, and one scoring
    /// pass to produce `correction`, `suggestions`, and `spellingMatches`.
    func review(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                params p: AutocorrectParams, limit: Int) -> WordReview {
        let key = WordCacheKey(context: context, word: word, points: points, keys: keys, params: p)
        if var cached = lastWordAnalysis, cached.key == key, limit <= cached.suggestionLimit {
            let spelled: [String]
            if cached.known || limit <= 0 {
                spelled = []
            } else if let existing = cached.spellingMatches, limit <= cached.spellingLimit {
                spelled = Array(existing.prefix(limit))
            } else {
                spelled = spellingMatches(from: cached.spellingCandidates, words: cached.words, limit: limit)
                cached.spellingMatches = spelled
                cached.spellingLimit = limit
                lastWordAnalysis = cached
            }
            return WordReview(correction: cached.correction, suggestions: Array(cached.suggestions.prefix(max(limit, 0))),
                              spellingMatches: spelled, split: cached.split)
        }
        guard let typed = Typed(word), !typed.codes.isEmpty else {
            return WordReview(correction: word, suggestions: [], spellingMatches: [])
        }
        let n = typed.codes.count
        guard n >= p.minLength else {
            return WordReview(correction: word, suggestions: [], spellingMatches: [])
        }
        let own = lexicon.formID(of: word)
        let known = own != nil
        let edits = self.limit(n, p)
        guard edits >= 0 else {
            return WordReview(correction: word, suggestions: [], spellingMatches: [])
        }
        guard points.count == typed.bytes.count, let constants = Constants(p), let layout = layout(for: keys) else {
            let spelled = known || limit <= 0 ? [] : spellingMatches(context: context, word: word, params: p, limit: limit)
            return WordReview(correction: word, suggestions: [], spellingMatches: spelled)
        }
        let candidates = candidateKeys(within: edits, of: typed.codes)
        let search = buildSearch(typed, candidates: candidates, points: points, layout: layout, edits: edits, constants: constants)
        let words = Self.sentenceWords(context)
        // One numeric path whatever is cached: the context's read-out (as `predictions` reads it), so a commit right after
        // a keystroke and one without it score every form the same, bit for bit.
        readOut(words)
        let keep = keepScore(typed, word: word, own: own, search: search, words: words, params: p, constants: constants)
        let scored = completion.formCount == lexicon.formCount
            ? scoredFormsFromReadOut(search, params: p, bar: nil)
            : scoredForms(search, words: words, params: p, bar: nil)
        let lowest = !known ? constants.thresholdOOV
            : lexicon.forms(ofKey: typed.key).contains(where: { $0 != word })
            ? min(constants.thresholdKnown, constants.thresholdApostrophe) : constants.thresholdKnown
        var correction = word
        var suggested: [String] = []
        if let scored {
            if lowest != .infinity,
               let chosen = choice(ids: scored.ids, scores: scored.scores, keep: keep, own: own,
                                   typed: typed, known: known, constants: constants, search: search, words: words) {
                correction = chosen
            }
            if limit > 0 {
                suggested = rankedSuggestions(ids: scored.ids, scores: scored.scores, keep: keep, own: own, limit: limit)
            }
        }
        let split = bestSplit(typed, known: known, search: search, words: words, params: p, constants: constants,
                              keep: keep, single: scored.map { Self.best($0.scores, except: $0.ids, own: own) } ?? -.infinity)
        let spelled: [String]
        if known || limit <= 0 {
            spelled = []
        } else {
            spelled = spellingMatches(from: candidates.matches.map { ($0.node, $0.distance) }, words: words, limit: limit)
        }
        return WordReview(correction: correction, suggestions: suggested, spellingMatches: spelled, split: split)
    }

    /// The best of the scored forms (ties: higher frequency, then the first form in code-point order, which is
    /// form id order) when it beats keeping the word by its margin, and the guards (`AutocorrectGuards`) let it; nil to
    /// keep the word.
    private func choice(ids: [Int], scores: [Double], keep: Double, own: Int?, typed: Typed,
                        known: Bool, constants: Constants, search: Search, words: [String]) -> String? {
        var best = -1
        var bestFrequency = 0
        for index in ids.indices {
            let frequency = lexicon.frequency(ofFormAt: ids[index])
            if best < 0 || Self.precedes(scores[index], frequency, ids[index], scores[best], bestFrequency, ids[best]) {
                best = index
                bestFrequency = frequency
            }
        }
        guard best >= 0 else { return nil }
        guard ids[best] != own, scores[best].isFinite else { return nil }
        let bestForm = lexicon.form(at: ids[best])
        let bestKey = Self.key(of: bestForm)
        var threshold: Double
        if !known {
            threshold = constants.thresholdOOV
        } else if bestKey == typed.key {
            threshold = constants.thresholdApostrophe
        } else {
            threshold = constants.thresholdKnown
        }
        guard scores[best] - keep >= threshold else { return nil }
        // The guards: each only raises the bar, and only for a form of another key than the word's.
        guard bestKey != typed.key else { return bestForm }
        if guards.oovRunMargin > 1, !known, let previous = words.last, !lexicon.contains(previous),
           !WordAutocorrect.chatWords.contains(previous) {
            threshold += log(guards.oovRunMargin)
        }
        // With crisp taps, a form that reads one as a slip is worth log(crispMargin) less, against keeping the word and
        // against the runner-up alike.
        let crisp = guards.crispMargin > 1 && search.crisp ? layout : nil
        func penalty(_ key: String) -> Double {
            guard let crisp else { return 0 }
            let codes = key.utf8.map { Int($0) - Int(UInt8(ascii: "a")) }
            return Self.readsASlip(typed.codes, as: codes, slip: crisp.slip) ? log(guards.crispMargin) : 0
        }
        let guarded = scores[best] - penalty(bestKey)
        guard guarded - keep >= threshold else { return nil }
        if guards.rivalMargin > 1 {
            var rival = -Double.infinity
            for index in ids.indices where ids[index] != own && scores[index] > rival {
                let key = Self.key(of: lexicon.form(at: ids[index]))
                guard key != bestKey else { continue }
                rival = max(rival, scores[index] - penalty(key))
            }
            guard guarded - rival >= log(guards.rivalMargin) else { return nil }
        }
        return bestForm
    }

    /// Whether `candidate` (letter codes) reads `typed` with a slip (`AutocorrectGuards.crispMargin`): the same length,
    /// every differing letter typed on a neighbour's key, and not two neighbours swapped; or one letter more, typed in
    /// without repeating a letter beside it.
    static func readsASlip(_ typed: [Int], as candidate: [Int], slip: [[(letter: Int, weight: Double)]]) -> Bool {
        if typed.count == candidate.count {
            let differing = typed.indices.filter { typed[$0] != candidate[$0] }
            guard !differing.isEmpty else { return false }
            if differing.count == 2, differing[1] == differing[0] + 1, typed[differing[0]] == candidate[differing[1]],
               typed[differing[1]] == candidate[differing[0]] {
                return false
            }
            return differing.allSatisfy { i in slip[typed[i]].contains { $0.letter == candidate[i] } }
        }
        guard typed.count == candidate.count + 1 else { return false }
        for i in typed.indices where Array(typed[..<i] + typed[(i + 1)...]) == candidate {
            let repeats = (i > 0 && typed[i - 1] == typed[i]) || (i + 1 < typed.count && typed[i + 1] == typed[i])
            if !repeats { return true }
        }
        return false
    }

    /// Top `limit` forms other than `own` whose score beats `keep + suggestionFloor`, ranked as `alternatives`.
    private func rankedSuggestions(ids: [Int], scores: [Double], keep: Double, own: Int?, limit: Int) -> [String] {
        guard limit > 0 else { return [] }
        var passing: [(id: Int, score: Double, frequency: Int)] = []
        for index in ids.indices {
            let id = ids[index]
            let score = scores[index]
            guard id != own, score.isFinite, score - keep >= Self.suggestionFloor else { continue }
            passing.append((id, score, lexicon.frequency(ofFormAt: id)))
        }
        passing.sort { Self.precedes($0.score, $0.frequency, $0.id, $1.score, $1.frequency, $1.id) }
        return passing.prefix(limit).map { lexicon.form(at: $0.id) }
    }

    /// Whether `word` (lowercase) is a lexicon form.
    func isWord(_ word: String) -> Bool { lexicon.contains(word) }

    // MARK: Suggestions while typing

    /// The context the completions were last ranked in, and every form's model log probability there
    /// (`WordModel.readOut`): one read-out per context, not per keystroke, into storage kept for the next. Dropped by
    /// `forgetContext`.
    private var completionContext: [String]?
    private var completion = WordReadout()
    private var completionUnknownLogProb: Double?

    /// While a word is typed (ARCHITECTURE.md, "Word autocorrect", Suggestions while typing): `correct`'s result for
    /// it, and the best `limit` other forms by their odds against keeping it (score minus keep's, as in
    /// `alternatives`):
    /// - completions: the forms starting with the word (a range of ids, `WordLexicon.formRange`), scored as the word
    ///   typed so far matched exactly, so by the weighted model log probability in the sentence's context alone;
    /// - typo-tolerant matches: `alternatives` at the suggestion floor (none below `minLength` letters).
    /// Ties go to the higher frequency, then the first form. The word itself is never one of them, nor a form less
    /// likely than the strip's first word by more than `suggestionRatio`.
    func predictions(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                     params p: AutocorrectParams, limit: Int) -> WordPredictions {
        guard limit > 0, let typed = Typed(word), !typed.codes.isEmpty else { return WordPredictions(words: [], isWord: false) }
        let words = Self.sentenceWords(context)
        readOut(words)
        let own = lexicon.formID(of: word)
        let known = own != nil
        let hasReadOut = completion.formCount == lexicon.formCount
        // Keep's model part: completions share its channel, so their odds are their model part minus this.
        let keepLogProb = keepModelLogProb(word: word, own: own, words: words)
        let keepTerm = keepModelTerm(keepLogProb, known: known, words: words, params: p)
        let keepModel = keepTerm + (known ? 0 : p.logOOV)
        var odds: [Int: Double] = [:]
        var correction: String?
        var split: String?
        let n = typed.codes.count
        lastWordAnalysis = nil
        if points.count == typed.bytes.count, n >= p.minLength, let constants = Constants(p), self.limit(n, p) >= 0,
           let layout = layout(for: keys) {
            let candidates = candidateKeys(within: self.limit(n, p), of: typed.codes)
            let search = buildSearch(typed, candidates: candidates, points: points, layout: layout, edits: self.limit(n, p),
                                     constants: constants)
            let scored = candidates.isEmpty ? nil : hasReadOut ? scoredFormsFromReadOut(search, params: p, bar: nil)
                : scoredForms(search, words: words, params: p, bar: nil)
            let keepCh = keepChannel(typed, search: search, constants: constants)
            var keep = keepCh + keepTerm
            if !known { keep += p.logOOV }
            if let scored {
                // A typed word the model gives no probability: every match is infinitely better, and they rank by their
                // scores against keeping's channel alone (as the completions rank against keeping's model part of 0).
                let reference = keep.isFinite ? keep : keepCh
                let floor = keep.isFinite ? Self.suggestionFloor : -.infinity
                // As `correct`: where every margin that could apply is infinite, it keeps the word without looking.
                let lowest = !known ? constants.thresholdOOV
                    : lexicon.forms(ofKey: typed.key).contains(where: { $0 != word })
                    ? min(constants.thresholdKnown, constants.thresholdApostrophe) : constants.thresholdKnown
                if lowest != .infinity {
                    correction = choice(ids: scored.ids, scores: scored.scores, keep: keep, own: own,
                                        typed: typed, known: known, constants: constants, search: search, words: words)
                }
                for index in scored.ids.indices where scored.ids[index] != own && scored.scores[index].isFinite {
                    let logOdds = scored.scores[index] - reference
                    if logOdds >= floor { odds[scored.ids[index]] = max(odds[scored.ids[index]] ?? -.infinity, logOdds) }
                }
            }
            if keep.isFinite {
                split = bestSplit(typed, known: known, search: search, words: words, params: p, constants: constants,
                                  keep: keep, single: scored.map { Self.best($0.scores, except: $0.ids, own: own) } ?? -.infinity)
                let suggestions = scored.map { rankedSuggestions(ids: $0.ids, scores: $0.scores, keep: keep, own: own, limit: limit) }
                    ?? []
                let spellingCandidates = known ? [] : search.candidates.matches.map { ($0.node, $0.distance) }
                lastWordAnalysis = CachedWordAnalysis(
                    key: WordCacheKey(context: context, word: word, points: points, keys: keys, params: p),
                    words: words, known: known, correction: correction ?? word,
                    suggestions: suggestions, suggestionLimit: limit,
                    spellingCandidates: spellingCandidates, spellingMatches: nil, spellingLimit: 0, split: split
                )
            }
        }
        // The best few completions only: the range may hold thousands of forms after one letter.
        var best: [(id: Int, logOdds: Double)] = []
        if hasReadOut {
            let archaic = archaicIDs
            completion.forEach(in: lexicon.formRange(prefix: word)) { id, logProb in
                guard id != own, !archaic.contains(id) else { return }
                let logOdds = p.lmWeight * logProb - (keepModel.isFinite ? keepModel : 0)
                guard logOdds.isFinite else { return }
                if best.count == limit, let last = best.last, !ranks(logOdds, id, before: last) { return }
                best.insert((id, logOdds), at: best.firstIndex { ranks(logOdds, id, before: $0) } ?? best.count)
                if best.count > limit { best.removeLast() }
            }
        }
        for completion in best { odds[completion.id] = max(odds[completion.id] ?? -.infinity, completion.logOdds) }
        let ranked = odds.sorted { ranks($0.value, $0.key, before: ($1.key, $1.value)) }
        // None far less likely than the strip's first word: the typed word when it is a word the model gives a
        // probability (odds 0 against itself), else the best form.
        let first = max(known && keepModel.isFinite ? 0 : -.infinity, ranked.first?.value ?? -.infinity)
        let shown = ranked.prefix(limit).filter { $0.value >= first - log(Self.suggestionRatio) }
        return WordPredictions(correction: correction, words: shown.map { lexicon.form(at: $0.key) }, isWord: known, split: split)
    }

    /// While a word is typed, the most by which a form offered may be less likely than the strip's first word (its
    /// odds ratio). Chosen on the bundle's model with invented sentences and centre taps (ARCHITECTURE.md, "Word
    /// autocorrect", Suggestions while typing): it drops "heyday" for "hey" (1 in 3,300) and "meetinghouse" for "meeti"
    /// (1 in 1,200) but keeps "defiantly" for "defi" (1 in 220).
    static let suggestionRatio = 1000.0

    // MARK: Next words

    /// After a finished word and a space (ARCHITECTURE.md, "Word autocorrect", Next words): the forms the word model finds
    /// likeliest next in the sentence, from the completions' read-out of the context (`completion`; the word typed
    /// next is ranked from the same one). Only forms of probability at least `nextWordFloor` (`sentenceStartFloor` at a
    /// sentence's start, before its first word) and within `nextWordRatio` of the best; no single letter but "a" and "i",
    /// no archaic form, never the sentence's last word again, one form per key (the likelier; a fixed correction's target
    /// for its source, "cant" as "can't"; the last word is compared by its letters). Best first, ties as `ranks`.
    func nextWords(context: String, limit: Int) -> [String] {
        guard limit > 0 else { return [] }
        let words = Self.sentenceWords(context)
        readOut(words)
        let floor = log(words.isEmpty ? Self.sentenceStartFloor : Self.nextWordFloor)
        var likely: [(id: Int, logOdds: Double)] = []
        // At most 1 / floor forms pass the floor, so only those are looked at by name.
        let archaic = archaicIDs
        completion.forEach(atLeast: floor) { id, logProb in
            if !archaic.contains(id) { likely.append((id, logProb)) }
        }
        likely.sort { ranks($0.logOdds, $0.id, before: $1) }
        guard let best = likely.first?.logOdds else { return [] }
        var shown: [String] = []
        var keys: Set<String> = []
        for item in likely where item.logOdds >= best - log(Self.nextWordRatio) && shown.count < limit {
            let form = lexicon.form(at: item.id)
            // The previous word again is compared by spelling, so "cant" after "can't" is a repeat too.
            guard form.count > 1 || form == "a" || form == "i", words.last.map(Self.key(of:)) != Self.key(of: form),
                  keys.insert(Self.key(of: form)).inserted else { continue }
            shown.append(WordAutocorrect.fixedCorrection(form) ?? form)
        }
        return shown
    }

    /// The least probability of a next word offered: 1 in 40. Chosen on the bundle's model with invented messages
    /// (ARCHITECTURE.md, "Word autocorrect", Next words): "Hi, " keeps "there" (0.036) but not "to" (0.020).
    static let nextWordFloor = 0.025
    /// The same at a sentence's start, where the model spreads its probability over many first words: 1 in 100. With
    /// `nextWordFloor` only "I" (0.11) passed there; with this the bundle's model offers "I", "I'm" (0.022) and "My"
    /// (0.015), and leaves "So" (0.010) out.
    static let sentenceStartFloor = 0.01
    /// The most by which a next word offered may be less likely than the best: "on my " offers "way" (0.72) alone, not
    /// "phone" (0.026); "thanks so much " offers "for" (0.39) and "to" (0.027).
    static let nextWordRatio = 20.0

    /// The model's probability of every form in `words`' context, once per context (`completion`).
    private func readOut(_ words: [String]) {
        guard completionContext != words else { return }
        model.readOut(context: words, allFormsOf: lexicon, into: &completion)
        completionContext = words
        completionUnknownLogProb = nil
    }

    private func keepModelLogProb(word: String, own: Int?, words: [String]) -> Double {
        if completionContext == words {
            if let own, completion.formCount == lexicon.formCount { return completion[own] }
            if own == nil {
                if let cached = completionUnknownLogProb { return cached }
                let value = model.logProbs(context: words, words: [Self.unknown]).first ?? -.infinity
                completionUnknownLogProb = value
                return value
            }
        }
        return model.logProbs(context: words, words: [own != nil ? word : Self.unknown]).first ?? -.infinity
    }

    // MARK: Missed and accidental spaces

    /// A run typed with its space left out, or with the space tapped as a letter (ARCHITECTURE.md, "Word autocorrect",
    /// Missed spaces): `word` (lowercase) as two lexicon words, "see how" for "seehow", "of the" for "ofbthe", when that
    /// beats keeping the word by `marginOOV` and the best single-word correction (`bestSplit`). Nil otherwise, or for
    /// inputs `correct` keeps without looking.
    func split(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
               params p: AutocorrectParams) -> String? {
        review(context: context, word: word, points: points, keys: keys, params: p, limit: 0).split
    }

    /// The fewest letters a run that is split has: 3 letters split into rare pairs or names too easily ("isa", "ina") for
    /// the 2 more runs of 388 it split right on bundle b33.
    static let splitLength = 4
    /// The odds a split needs against the best single-word correction: any. Both already beat keeping the word, so the
    /// likelier is meant; a margin here let "wasa" become "was" and "lunchon" "luncheon".
    static let splitOverCorrection = 1.0
    /// Single-letter parts a split may have.
    private static let singleLetterWords: Set<String> = ["a", "i"]

    /// The best split of a word outside the lexicon, as "left right", whose score beats `keep` by `marginOOV` and `single`
    /// (the best single-word correction's score) by `splitOverCorrection`; nil for none. Both parts are lexicon forms typed exactly, each of two letters or more or "a" or
    /// "i", and not archaic. Its channel is keeping's (every letter matched at its tap), with either an omitted space
    /// (log `pOmit`) between the parts, or one letter's tap taken as the space bar (match + that tap's touch log
    /// likelihood at the space bar, in place of the letter's), plus `lmWeight` × (log P(left | the sentence's words) +
    /// log P(right | those and left)); never the same word twice. Ties go to the first split found (the earlier position,
    /// an omitted space first). The left words' probabilities come from the context's read-out when it has one, and a left
    /// word too unlikely to reach the bar on its own is never followed by a model call for the right.
    private func bestSplit(_ typed: Typed, known: Bool, search: Search, words: [String], params p: AutocorrectParams,
                           constants: Constants, keep: Double, single: Double) -> String? {
        let n = typed.codes.count
        guard n >= Self.splitLength, typed.bytes.count == n, !known, p.lmWeight > 0,
              keep.isFinite, constants.match.isFinite else { return nil }
        // The margin a single-word correction of a word outside the lexicon needs: a split is one more candidate for it.
        // Beat keeping by the margin and the single-word candidate outright.
        let over = single + log(Self.splitOverCorrection)
        let bar = max(keep + constants.thresholdOOV, over)
        guard bar.isFinite else { return nil }
        var matched = 0.0
        var rows = [Double](repeating: 0, count: n)
        for i in 0 ..< n {
            rows[i] = constants.match + search.table[i * 26 + typed.codes[i]]
            matched += rows[i]
        }
        guard matched.isFinite else { return nil }
        let key = Array(typed.key.utf8)
        func part(_ range: Range<Int>) -> [Int] {
            guard range.count >= 1, let node = lexicon.node(ofKey: String(decoding: key[range], as: UTF8.self)) else { return [] }
            return lexicon.formIDs(ofNode: node).filter { id in
                !archaicIDs.contains(id) && (range.count > 1 || Self.singleLetterWords.contains(lexicon.form(at: id)))
            }
        }
        // (left forms, right forms, channel) of each split, an omitted space or a letter tapped for the space bar.
        var splits: [(left: [Int], right: [Int], channel: Double)] = []
        for i in 1 ..< n {
            let left = part(0 ..< i)
            guard !left.isEmpty else { continue }
            if constants.omit.isFinite {
                let right = part(i ..< n)
                if !right.isEmpty { splits.append((left, right, matched + constants.omit)) }
            }
            if i + 1 < n, search.space[i].isFinite {
                let right = part(i + 1 ..< n)
                if !right.isEmpty { splits.append((left, right, matched - rows[i] + constants.match + search.space[i])) }
            }
        }
        guard !splits.isEmpty else { return nil }
        // The left words' probabilities, from the context's read-out when it has one.
        let lefts = Array(Set(splits.flatMap(\.left))).sorted()
        let leftLogProbs: [Int: Double]
        if completionContext == words, completion.formCount == lexicon.formCount {
            leftLogProbs = Dictionary(uniqueKeysWithValues: lefts.map { ($0, completion[$0]) })
        } else {
            let values = model.logProbs(context: words, words: lefts.map(lexicon.form(at:)))
            guard values.count == lefts.count else { return nil }
            leftLogProbs = Dictionary(uniqueKeysWithValues: zip(lefts, values))
        }
        var best: (form: String, score: Double)?
        for split in splits {
            for left in split.left {
                let head = split.channel + p.lmWeight * (leftLogProbs[left] ?? -.infinity)
                // A model log probability is at most 0: a split whose left word alone falls short cannot win.
                guard head.isFinite, head >= max(bar, best?.score ?? -.infinity) else { continue }
                let leftForm = lexicon.form(at: left)
                let rights = model.logProbs(context: words + [leftForm], words: split.right.map(lexicon.form(at:)))
                guard rights.count == split.right.count else { continue }
                for (right, logProb) in zip(split.right, rights) where right != left {
                    let score = head + p.lmWeight * logProb
                    if score.isFinite, score >= bar, score > over, score > best?.score ?? -.infinity {
                        best = (leftForm + " " + lexicon.form(at: right), score)
                    }
                }
            }
        }
        return best?.form
    }

    /// The highest of `scores` but the word's own form's; −∞ for none.
    private static func best(_ scores: [Double], except ids: [Int], own: Int?) -> Double {
        var top = -Double.infinity
        for index in scores.indices where ids[index] != own && scores[index] > top { top = scores[index] }
        return top
    }

    /// The fewest letters a merged word has.
    static let mergeLength = 4
    /// How much less likely than the space bar a merged letter's key may be under the space tap's touch: 1 in 30. The touch
    /// model's tails flatten out across the space bar (a tap at its bottom is only about e^8 likelier a space than the
    /// letter above it), so a word model sure enough would merge wherever the space was tapped; the floor keeps merges to a
    /// tap near the letter, within about the top quarter of the space bar (10 of its 43 points on a 402-point iPhone).
    static let mergeTouchFloor = 1.0 / 30
    /// The odds a merge needs against keeping both words: 20. On bundle b33 no pair typed as meant merged at any ratio
    /// from 1 to 1000, and words typed with the space bar for a letter merged alike from 1 to 20 (119 of 123; 117 at 1000).
    static let mergeRatio = 20.0

    /// Two words typed with a letter's tap landing on the space bar (ARCHITECTURE.md, "Word autocorrect", Accidental
    /// spaces): `previous`, the space tapped at `space` (key-area points) and `word`, lowercase letters only, as the
    /// lexicon form `previous` + a letter + `word` ("deli ate" → "delicate", "a out" → "about"), when that beats keeping
    /// both words, and `previous` with `correction` of `word`, by `mergeRatio`. The letters typed score the same either
    /// way and cancel, so the merge scores the space tap's touch log likelihood at the letter's key plus `lmWeight` ×
    /// log P(merged | the sentence's words), and keeping scores its touch log likelihood at the space bar plus `lmWeight`
    /// × (log P(previous | the words) + log P(word | those and previous)), with log P("<unk>") + `logOOV` for a word
    /// outside the lexicon. The correction is scored as `word` is, its letters as if typed exactly, which only favours it.
    /// Ties go to the higher frequency, then the first form. Nil otherwise, for a merged word shorter than `mergeLength`,
    /// or keys without a space bar.
    func merge(context: String, previous: String, space: (x: Double, y: Double), word: String, correction: String?,
               keys: [PlacedKey], params p: AutocorrectParams) -> String? {
        guard let first = Typed(previous), let tail = Typed(word), !first.codes.isEmpty, !tail.codes.isEmpty,
              first.bytes.count == first.codes.count, tail.bytes.count == tail.codes.count,
              first.codes.count + tail.codes.count + 1 >= Self.mergeLength, p.lmWeight > 0, Constants(p) != nil,
              space.x.isFinite, space.y.isFinite, let layout = layout(for: keys), let bar = layout.space else { return nil }
        let likelihoods = layout.decoder.logLikelihoods(x: space.x, y: space.y, keys: layout.keys, pitch: layout.pitch)
        guard likelihoods.count == layout.keys.count, likelihoods[bar].isFinite else { return nil }
        var ids: [Int] = []
        var touches: [Double] = []
        for c in 0 ..< 26 {
            // Only a letter the tap is near: its touch reading at least `mergeTouchFloor` of the space bar's.
            guard let column = layout.columns[c], likelihoods[column].isFinite,
                  likelihoods[column] - likelihoods[bar] >= log(Self.mergeTouchFloor) else { continue }
            let letter = Character(UnicodeScalar(UInt8(ascii: "a") + UInt8(c)))
            guard let node = lexicon.node(ofKey: previous + String(letter) + word) else { continue }
            for id in lexicon.formIDs(ofNode: node) where !archaicIDs.contains(id) {
                ids.append(id)
                touches.append(likelihoods[column])
            }
        }
        guard !ids.isEmpty else { return nil }
        let words = Self.sentenceWords(context)
        let merged = model.logProbs(context: words, words: ids.map(lexicon.form(at:)))
        let headKnown = lexicon.contains(previous), tailKnown = lexicon.contains(word)
        let heads = model.logProbs(context: words, words: [headKnown ? previous : Self.unknown])
        let tails = model.logProbs(context: words + [previous], words: [tailKnown ? word : Self.unknown])
        guard merged.count == ids.count, let headLogProb = heads.first, let tailLogProb = tails.first else { return nil }
        let head = likelihoods[bar] + p.lmWeight * headLogProb + (headKnown ? 0 : p.logOOV)
        var keep = head + p.lmWeight * tailLogProb + (tailKnown ? 0 : p.logOOV)
        // The word's correction (one word, or a split's two in turn), scored as if its letters had been typed: at least
        // its own score.
        if let correction {
            var context = words + [previous]
            var reading = head
            for part in correction.split(separator: " ").map(String.init) {
                let known = lexicon.contains(part)
                reading += p.lmWeight * (model.logProbs(context: context, words: [known ? part : Self.unknown]).first ?? -.infinity)
                    + (known ? 0 : p.logOOV)
                context.append(part)
            }
            if reading.isFinite { keep = max(keep, reading) }
        }
        guard keep.isFinite else { return nil }
        var best: (id: Int, logOdds: Double)?
        for index in ids.indices {
            let candidate = (id: ids[index], logOdds: touches[index] + p.lmWeight * merged[index])
            guard candidate.logOdds.isFinite else { continue }
            if best.map({ ranks(candidate.logOdds, candidate.id, before: $0) }) ?? true { best = candidate }
        }
        guard let best, best.logOdds - keep >= log(Self.mergeRatio) else { return nil }
        return lexicon.form(at: best.id)
    }

    // MARK: Archaic forms

    /// Archaic poetic contractions (ARCHITECTURE.md, "Word autocorrect", Archaic forms): lexicon forms never offered or
    /// put in, however likely the model finds them ("neer" offered "ne'er"). As the lexicon stores them: no leading
    /// apostrophe, so "'twas" is "twas".
    static let archaicForms: Set<String> = [
        "ne'er", "e'er", "o'er", "e'en", "howe'er", "where'er", "whate'er", "whene'er", "whoe'er", "tis", "twas", "twere",
    ]

    /// The lexicon's ids of `archaicForms`.
    private lazy var archaicIDs: Set<Int> = Set(Self.archaicForms.compactMap(lexicon.formID(of:)))

    // MARK: Vowel rivals

    /// For a word outside the lexicon that a commit would correct to `correction` (ARCHITECTURE.md, "Word autocorrect",
    /// Vowel rivals): the likeliest lexicon form that differs from the word by one vowel typed for another vowel on a key
    /// not beside it in `keys` (the touch model scores such a key as a far miss, yet people misspell vowels: "neer" for
    /// "near" lost to "never"), with another key than the correction's, when the word model finds it at least
    /// `vowelRivalRatio` as likely as the correction given the sentence's words. Ties go to the higher frequency, then the
    /// first form. Nil for a lexicon word, one shorter than `vowelRivalLength` letters, other characters, keys without a
    /// letters layout, or no such form.
    func vowelRival(context: String, word: String, correction: String, keys: [PlacedKey]) -> String? {
        guard let typed = Typed(word), typed.codes.count >= Self.vowelRivalLength, !lexicon.contains(word),
              let layout = layout(for: keys) else { return nil }
        let correctionKey = Self.key(of: correction)
        var ids: [Int] = []
        var codes = typed.codes
        for (index, typedCode) in typed.codes.enumerated() where Self.vowels.contains(typedCode) {
            for vowel in Self.vowels where vowel != typedCode && !layout.slip[typedCode].contains(where: { $0.letter == vowel }) {
                codes[index] = vowel
                let key = String(decoding: codes.map { UInt8(ascii: "a") + UInt8($0) }, as: UTF8.self)
                if key != correctionKey, let node = lexicon.node(ofKey: key) {
                    ids += lexicon.formIDs(ofNode: node).filter { !archaicIDs.contains($0) }
                }
            }
            codes[index] = typedCode
        }
        guard !ids.isEmpty else { return nil }
        let words = Self.sentenceWords(context)
        let logProbs = model.logProbs(context: words, words: [correction] + ids.map(lexicon.form(at:)))
        guard logProbs.count == ids.count + 1, logProbs[0].isFinite else { return nil }
        var best: (id: Int, logOdds: Double)?
        for (index, id) in ids.enumerated() where logProbs[index + 1].isFinite {
            let candidate = (id: id, logOdds: logProbs[index + 1])
            if best.map({ ranks(candidate.logOdds, candidate.id, before: $0) }) ?? true { best = candidate }
        }
        guard let best, best.logOdds - logProbs[0] >= log(Self.vowelRivalRatio) else { return nil }
        return lexicon.form(at: best.id)
    }

    /// The fewest letters a word with a vowel rival has: shorter words have too many forms one vowel away.
    static let vowelRivalLength = 4
    /// The least probability of a vowel rival against the correction's: 1 in 8. Chosen on bundle b34 with invented
    /// messages (ARCHITECTURE.md, "Word autocorrect", Evaluation of corrections): "best pizza neer" keeps "near" (1 in 3.5
    /// against "never"; 1 in 7 after "thx so much ill best pizza", 1 in 5 after "best coffee"), while "I'm at the stor"
    /// leaves "star" (1 in 28 against "store") out.
    static let vowelRivalRatio = 0.125

    /// The letter codes of a, e, i, o and u.
    private static let vowels = [0, 4, 8, 14, 20]

    // MARK: Apostrophe twins

    /// For a lexicon word that a commit would correct to its apostrophe twin, the same letters with an apostrophe
    /// (ARCHITECTURE.md, "Word autocorrect", Apostrophe twins): whether the word model finds the twin less than `twinRatio`
    /// times as likely as the word given the sentence's words, so the word stays as typed. False for a word outside the
    /// lexicon, another correction, or a model without both.
    func keepsWordOverTwin(context: String, word: String, correction: String) -> Bool {
        guard correction != word, lexicon.contains(word), Self.key(of: correction) == Self.key(of: word) else { return false }
        let logProbs = model.logProbs(context: Self.sentenceWords(context), words: [word, correction])
        guard logProbs.count == 2, logProbs[0].isFinite, logProbs[1].isFinite else { return false }
        return logProbs[1] - logProbs[0] < log(Self.twinRatio)
    }

    /// How many times as likely as a lexicon word its apostrophe twin must be to replace it: 6. Chosen on bundle b34: at a
    /// sentence's start, before the next word tells them apart, "we're" is 4.7 times "were" ("Were you there?" is kept),
    /// while "I'll" is 7 times "ill", "I'd" 10 times "id" and "she'll" 12 times "shell"; after "Yes", "I hope" or "I think"
    /// "we're" is 22 to 58 times "were".
    static let twinRatio = 6.0

    // MARK: Spelling matches

    /// For a word outside the lexicon (ARCHITECTURE.md, "Word autocorrect", Spelling matches): the forms of every lexicon
    /// key within the edit limit of its key (`maxEditsShort` up to `shortLength` letters, else `maxEdits`; optimal
    /// string alignment, so an insertion, deletion, substitution or swap of neighbours is one edit each), whatever the
    /// keys' distance, as the touch model would not have them. Fewest edits first, then the word model's log probability
    /// in the sentence's context (the completions' read-out when it is for this context), then frequency, then the
    /// first form. None for a lexicon word, a limit below 1, a key shorter than `minLength`, or other characters.
    func spellingMatches(context: String, word: String, params p: AutocorrectParams, limit: Int) -> [String] {
        guard limit > 0 else { return [] }
        if var cached = lastWordAnalysis, cached.key.context == context, cached.key.word == word, cached.key.params == p {
            if cached.known { return [] }
            if let existing = cached.spellingMatches, limit <= cached.spellingLimit { return Array(existing.prefix(limit)) }
            let found = spellingMatches(from: cached.spellingCandidates, words: cached.words, limit: limit)
            cached.spellingMatches = found
            cached.spellingLimit = limit
            lastWordAnalysis = cached
            return found
        }
        guard let typed = Typed(word), !typed.codes.isEmpty, typed.codes.count >= p.minLength,
              !lexicon.contains(word) else { return [] }
        let edits = self.limit(typed.codes.count, p)
        guard edits >= 0 else { return [] }
        let candidates = candidateKeys(within: edits, of: typed.codes).matches.map { ($0.node, $0.distance) }
        guard !candidates.isEmpty else { return [] }
        return spellingMatches(from: candidates, words: Self.sentenceWords(context), limit: limit)
    }

    /// Ranks spelling-match forms from pre-walked `(node, distance)` candidates without allocating 2D DP tables.
    private func spellingMatches(from candidates: [(node: Int, distance: Int)], words: [String], limit: Int) -> [String] {
        var ids: [Int] = []
        var distances: [Int] = []
        let archaic = archaicIDs
        for candidate in candidates {
            lexicon.forEachFormID(ofNode: candidate.node) { id in
                guard !archaic.contains(id) else { return }
                ids.append(id)
                distances.append(candidate.distance)
            }
        }
        guard !ids.isEmpty else { return [] }
        let logProbs = completionContext == words && completion.formCount == lexicon.formCount
            ? ids.map { completion[$0] } : model.logProbs(context: words, words: ids.map(lexicon.form(at:)))
        guard logProbs.count == ids.count else { return [] }
        let order = ids.indices.sorted { a, b in
            if distances[a] != distances[b] { return distances[a] < distances[b] }
            if logProbs[a] != logProbs[b] { return logProbs[a] > logProbs[b] }
            let frequency = lexicon.frequency(ofFormAt: ids[a]), other = lexicon.frequency(ofFormAt: ids[b])
            if frequency != other { return frequency > other }
            return ids[a] < ids[b]
        }
        return order.prefix(limit).map { lexicon.form(at: ids[$0]) }
    }

    /// The optimal-string-alignment distance between two letter-code strings (as `WordLexicon.keys(within:of:)`).
    static func alignmentDistance(_ a: [Int], _ b: [Int]) -> Int {
        guard !a.isEmpty else { return b.count }
        guard !b.isEmpty else { return a.count }
        var rows = [[Int]](repeating: [Int](repeating: 0, count: b.count + 1), count: a.count + 1)
        for i in 0 ... a.count { rows[i][0] = i }
        for j in 0 ... b.count { rows[0][j] = j }
        for i in 1 ... a.count {
            for j in 1 ... b.count {
                var best = min(rows[i - 1][j] + 1, rows[i][j - 1] + 1, rows[i - 1][j - 1] + (a[i - 1] == b[j - 1] ? 0 : 1))
                if i > 1, j > 1, a[i - 1] == b[j - 2], a[i - 2] == b[j - 1] { best = min(best, rows[i - 2][j - 2] + 1) }
                rows[i][j] = best
            }
        }
        return rows[a.count][b.count]
    }

    /// Whether form `id` with `logOdds` ranks before `other`: higher odds, then higher frequency, then the first form
    /// (ids follow code point order).
    private func ranks(_ logOdds: Double, _ id: Int, before other: (id: Int, logOdds: Double)) -> Bool {
        if logOdds != other.logOdds { return logOdds > other.logOdds }
        let frequency = lexicon.frequency(ofFormAt: id), otherFrequency = lexicon.frequency(ofFormAt: other.id)
        if frequency != otherFrequency { return frequency > otherFrequency }
        return id < other.id
    }

    func suggestions(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                     params: AutocorrectParams, limit: Int) -> [String] {
        guard limit > 0 else { return [] }
        return alternatives(context: context, word: word, points: points, keys: keys, params: params,
                            floor: Self.suggestionFloor).prefix(limit).map(\.form)
    }

    /// The least posterior odds against keeping the word (natural log) at which a form is suggested: 1 in 10, the
    /// mirror of the bundle's known-word margin (10). A word typed as meant scores far above every other form and
    /// gets none; a near miss is suggested although no margin replaces it: "too" → "to" (0.16), "its" → "it's"
    /// (1.9), "were" → "we're" (0.9) with the bundle's model (ARCHITECTURE.md, "Word autocorrect", Suggestions).
    static let suggestionFloor = log(0.1)

    /// The lexicon forms other than `word`, ranked as `correct` ranks them (score, then frequency, then the first
    /// form), with their score minus keeping the word's (the log posterior odds against keeping it), those at least
    /// `floor`; none where `correct` keeps without looking (invalid inputs, a key shorter than `minLength`).
    func alternatives(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                      params: AutocorrectParams, floor: Double) -> [(form: String, logOdds: Double)] {
        guard let typed = Typed(word), points.count == typed.bytes.count else { return [] }
        let n = typed.codes.count
        let words = Self.sentenceWords(context)
        guard n >= params.minLength, n > 0, let constants = Constants(params),
              let search = search(typed, points: points, keys: keys, params: params, constants: constants)
        else { return [] }
        let own = lexicon.formID(of: word)
        let keep = keepScore(typed, word: word, own: own, search: search, words: words, params: params, constants: constants)
        guard let scored = scoredForms(search, words: words, params: params, bar: nil) else { return [] }
        let (ids, scores) = scored
        let frequencies = ids.map(lexicon.frequency(ofFormAt:))
        let ranked = ids.indices.filter { ids[$0] != own && scores[$0].isFinite && scores[$0] - keep >= floor }.sorted {
            Self.precedes(scores[$0], frequencies[$0], ids[$0], scores[$1], frequencies[$1], ids[$1])
        }
        return ranked.map { (lexicon.form(at: ids[$0]), scores[$0] - keep) }
    }

    /// Keeping the typed word's channel: every letter matched at its tap.
    private func keepChannel(_ typed: Typed, search: Search, constants: Constants) -> Double {
        let n = typed.codes.count
        return Double(n) * constants.match + Self.pairwiseSum((0 ..< n).map { search.table[$0 * 26 + typed.codes[$0]] })
    }

    /// Keeping the typed word: every letter matched at its tap, plus the weighted model log probability of the
    /// word (of "<unk>" plus `logOOV` for a word outside the lexicon).
    private func keepScore(_ typed: Typed, word: String, known: Bool, search: Search, words: [String], params p: AutocorrectParams,
                           constants: Constants) -> Double {
        var keep = keepChannel(typed, search: search, constants: constants)
        let logProb = model.logProbs(context: words, words: [known ? word : Self.unknown]).first ?? -.infinity
        keep += keepModelTerm(logProb, known: known, words: words, params: p)
        if !known { keep += p.logOOV }
        return keep
    }

    private func keepScore(_ typed: Typed, word: String, own: Int?, search: Search, words: [String], params p: AutocorrectParams,
                           constants: Constants) -> Double {
        var keep = keepChannel(typed, search: search, constants: constants)
        keep += keepModelTerm(keepModelLogProb(word: word, own: own, words: words), known: own != nil, words: words, params: p)
        if own == nil { keep += p.logOOV }
        return keep
    }

    /// Keeping's weighted model log probability, `lmWeight` × `logProb`; for a lexicon word with `monotoneKeep`, at least
    /// keeping a word outside the lexicon's, `lmWeight` × log P("<unk>") + `logOOV` (`AutocorrectGuards.monotoneKeep`).
    private func keepModelTerm(_ logProb: Double, known: Bool, words: [String], params p: AutocorrectParams) -> Double {
        let term = p.lmWeight * logProb
        guard known, guards.monotoneKeep, p.lmWeight > 0 else { return term }
        let floor = p.lmWeight * keepModelLogProb(word: Self.unknown, own: nil, words: words) + p.logOOV
        return floor > term ? floor : term
    }

    /// Drops the word model's caches of sentence contexts, the completions' ranking of the last one, the last typed
    /// word's analysis, and the buffers kept for the next word's search. Otherwise the corrector keeps only the letters
    /// layout it last saw.
    func forgetContext() {
        model.forgetContext()
        completionContext = nil
        completion.removeAll()
        completionUnknownLogProb = nil
        lastWordAnalysis = nil
        keyMatches = KeyMatches()
        channel.release()
    }

    /// The lexicon keys a typed key's corrections are drawn from, sorted (`Corrector.candidates`); empty for
    /// a key with characters other than a–z.
    func candidates(key: String, params: AutocorrectParams) -> [String] {
        guard let typed = Typed(key), typed.key == key else { return [] }
        let limit = limit(typed.codes.count, params)
        guard limit >= 0 else { return [] }
        return lexicon.keys(within: limit, of: typed.codes).map { candidate in
            String(decoding: candidate.codes.map { UInt8(ascii: "a") + UInt8($0) }, as: UTF8.self)
        }
    }

    /// The words a word model sees (`tap.words.sentence_words`): the word tokens (maximal runs of a–z and
    /// apostrophes, without leading or trailing apostrophes, holding a letter) of the text after its last "." that
    /// ends a sentence. A "." between two digits ("3.5", "v2.0") or after an abbreviation (`abbreviations`: "dr.",
    /// "e.g.") does not (the reference's ends at every ".").
    static func sentenceWords(_ text: String) -> [String] {
        let bytes = Array(text.utf8)
        let start = sentenceStart(bytes)
        var words: [String] = []
        var index = start
        while index < bytes.count {
            guard isTokenByte(bytes[index]) else {
                index += 1
                continue
            }
            var end = index
            while end < bytes.count, isTokenByte(bytes[end]) { end += 1 }
            var lo = index, hi = end
            while lo < hi, bytes[lo] == apostrophe { lo += 1 }
            while hi > lo, bytes[hi - 1] == apostrophe { hi -= 1 }
            if lo < hi { words.append(String(decoding: bytes[lo ..< hi], as: UTF8.self)) }
            index = end
        }
        return words
    }

    /// Abbreviations whose "." does not end a sentence, as the normalized context writes them (lowercase, without
    /// their last "."): titles, "st.", "vs.", "etc.", "e.g.", "i.e.".
    static let abbreviations: Set<String> = ["dr", "mr", "mrs", "ms", "st", "vs", "etc", "e.g", "i.e", "jr", "sr", "prof"]

    /// The index after the last "." of `bytes` that ends a sentence (`sentenceWords`); 0 for none.
    private static func sentenceStart(_ bytes: [UInt8]) -> Int {
        let dot = UInt8(ascii: "."), digits = UInt8(ascii: "0") ... UInt8(ascii: "9")
        var index = bytes.count - 1
        while index >= 0 {
            guard bytes[index] == dot else {
                index -= 1
                continue
            }
            if index > 0, index + 1 < bytes.count, digits.contains(bytes[index - 1]), digits.contains(bytes[index + 1]) {
                index -= 1
                continue
            }
            // The letters and dots right before it: an abbreviation's ("e.g" before the last "." of "e.g.").
            var lo = index
            while lo > 0, (UInt8(ascii: "a") ... UInt8(ascii: "z")).contains(bytes[lo - 1]) || bytes[lo - 1] == dot { lo -= 1 }
            if lo < index, abbreviations.contains(String(decoding: bytes[lo ..< index], as: UTF8.self)) {
                index = lo - 1
                continue
            }
            return index + 1
        }
        return 0
    }

    /// A word's key: its letters, apostrophes removed (`tap.words.word_key`).
    static func key(of word: String) -> String {
        String(decoding: word.utf8.filter { $0 != apostrophe }, as: UTF8.self)
    }

    // MARK: Pieces

    /// The typed key's candidate keys within its edit limit, its taps' touch table and the channel that scores
    /// a candidate (none without a candidate: only keeping the word and a split read the touch table then).
    private struct Search {
        let candidates: KeyMatches
        let table: [Double]
        /// Each typed letter's tap log likelihood at the space bar (−∞ without a tap or a space bar).
        let space: [Double]
        let channel: Channel?
        /// Every letter's tap is within `AutocorrectGuards.crispReach` letter pitches of its key's centre (letters
        /// without a tap aside, at least one with one).
        let crisp: Bool
    }

    private func search(_ typed: Typed, points: [(x: Double, y: Double)?], keys: [PlacedKey], params p: AutocorrectParams,
                        constants: Constants) -> Search? {
        let n = typed.codes.count
        let limit = limit(n, p)
        guard limit >= 0 else { return nil }
        let candidates = candidateKeys(within: limit, of: typed.codes)
        guard !candidates.isEmpty, let layout = layout(for: keys) else { return nil }
        return buildSearch(typed, candidates: candidates, points: points, layout: layout, edits: limit, constants: constants)
    }

    /// The lexicon's keys within `limit` of `codes`, into the corrector's reused buffers (`keyMatches`).
    private func candidateKeys(within limit: Int, of codes: [Int]) -> KeyMatches {
        lexicon.keys(within: limit, of: codes, into: &keyMatches)
        return keyMatches
    }

    private func buildSearch(_ typed: Typed, candidates: KeyMatches,
                             points: [(x: Double, y: Double)?], layout: Layout, edits limit: Int,
                             constants: Constants) -> Search {
        let n = typed.codes.count
        let (table, space) = touchTable(typed: typed, points: points, layout: layout)
        let crisp = isCrisp(typed, points: points, layout: layout)
        // No candidate to score (the usual run with a space left out): no insertion or spelling terms, no channel.
        guard !candidates.isEmpty else { return Search(candidates: candidates, table: table, space: space, channel: nil, crisp: crisp) }
        let inserted = insertions(table: table, rows: n, layout: layout, constants: constants)
        var spelled: SpellingTerms?
        if let spelling, let logWeight = constants.logSpelling {
            spelled = spellingTerms(typed: typed.codes, table: table, inserted: inserted, tables: spelling, logWeight: logWeight,
                                    constants: constants)
        }
        channel.prepare(typed: typed.codes, edits: limit + 1, longest: candidates.longest, table: table, inserted: inserted,
                        spelled: spelled, constants: constants)
        return Search(candidates: candidates, table: table, space: space, channel: channel, crisp: crisp)
    }

    /// Whether every letter's tap is within `guards.crispReach` letter pitches of its key's centre (`Search.crisp`).
    private func isCrisp(_ typed: Typed, points: [(x: Double, y: Double)?], layout: Layout) -> Bool {
        guard guards.crispReach > 0 else { return false }
        let reach = guards.crispReach * layout.pitch
        var row = 0, tapped = 0
        for (byte, point) in zip(typed.bytes, points) where byte != Self.apostrophe {
            defer { row += 1 }
            guard let point else { continue }
            guard let column = layout.columns[typed.codes[row]], point.x.isFinite, point.y.isFinite else { return false }
            let frame = layout.keys[column].frame
            let dx = point.x - frame.midX, dy = point.y - frame.midY
            guard dx * dx + dy * dy <= reach * reach else { return false }
            tapped += 1
        }
        return tapped > 0
    }

    /// Every form of the candidates with a finite channel (that reaches `bar`, when given), with its id, scored
    /// channel + `lmWeight` × its model log probability given `words`; nil when there is none or the model fails.
    private func scoredForms(_ search: Search, words: [String], params p: AutocorrectParams,
                             bar: Double?) -> (ids: [Int], scores: [Double])? {
        guard let channel = search.channel else { return nil }
        var ids: [Int] = []
        var scores: [Double] = []
        let archaic = archaicIDs
        forEachChannelScore(search, channel: channel, bar: bar) { node, score in
            lexicon.forEachFormID(ofNode: node) { id in
                guard !archaic.contains(id) else { return }
                ids.append(id)
                scores.append(score)
            }
        }
        guard !ids.isEmpty else { return nil }
        let forms = ids.map(lexicon.form(at:))
        let logProbs = model.logProbs(context: words, words: forms)
        guard logProbs.count == forms.count else { return nil }
        for index in ids.indices { scores[index] += p.lmWeight * logProbs[index] }
        return (ids, scores)
    }

    /// Same as `scoredForms`, reading each candidate form's model log probability directly from
    /// `completion[id]` without allocating `String`s or binary-searching `formID(of:)`.
    private func scoredFormsFromReadOut(_ search: Search, params p: AutocorrectParams,
                                        bar: Double?) -> (ids: [Int], scores: [Double])? {
        guard completion.formCount == lexicon.formCount else { return nil }
        guard let channel = search.channel else { return nil }
        var ids: [Int] = []
        var scores: [Double] = []
        let archaic = archaicIDs
        forEachChannelScore(search, channel: channel, bar: bar) { node, score in
            lexicon.forEachFormID(ofNode: node) { id in
                guard !archaic.contains(id) else { return }
                ids.append(id)
                scores.append(score + p.lmWeight * completion[id])
            }
        }
        return ids.isEmpty ? nil : (ids, scores)
    }

    /// Each candidate key's node and channel score, in key order, for those with a finite score (that reaches `bar`,
    /// when given).
    private func forEachChannelScore(_ search: Search, channel: Channel, bar: Double?, _ body: (Int, Double) -> Void) {
        search.candidates.codes.withUnsafeBufferPointer { codes in
            for match in search.candidates.matches {
                let score = channel.score(UnsafeBufferPointer(rebasing: codes[match.start ..< match.start + match.count]))
                guard score.isFinite else { continue }
                if let bar, !(score >= bar - 1e-9 * (1 + abs(bar))) { continue }
                body(match.node, score)
            }
        }
    }

    private static let apostrophe = UInt8(ascii: "'")

    private static func isTokenByte(_ byte: UInt8) -> Bool {
        (UInt8(ascii: "a") ... UInt8(ascii: "z")).contains(byte) || byte == apostrophe
    }

    /// The edit limit for a typed key of `letters` letters, at most letters + the longest key: no alignment
    /// uses more edits (each typed letter inserted, each candidate letter omitted), so a larger limit is the
    /// same limit, and bounding it keeps the buffers and their sizes finite.
    private func limit(_ letters: Int, _ p: AutocorrectParams) -> Int {
        min(letters <= p.shortLength ? p.maxEditsShort : p.maxEdits, letters + lexicon.longestKey)
    }

    /// Whether (score, frequency, id) ranks before the other: higher score, then higher frequency, then the
    /// alphabetically first form (form ids follow code point order).
    private static func precedes(_ score: Double, _ frequency: Int, _ id: Int, _ otherScore: Double, _ otherFrequency: Int,
                                 _ otherID: Int) -> Bool {
        if score != otherScore { return score > otherScore }
        if frequency != otherFrequency { return frequency > otherFrequency }
        return id < otherID
    }

    /// The typed word: its bytes (a–z and apostrophes only), its key and the key's letter codes (0...25).
    private struct Typed {
        let bytes: [UInt8]
        let key: String
        let codes: [Int]

        init?(_ word: String) {
            bytes = Array(word.utf8)
            var codes: [Int] = []
            codes.reserveCapacity(bytes.count)
            for byte in bytes where byte != Autocorrector.apostrophe {
                guard (UInt8(ascii: "a") ... UInt8(ascii: "z")).contains(byte) else { return nil }
                codes.append(Int(byte - UInt8(ascii: "a")))
            }
            self.codes = codes
            key = String(decoding: bytes.filter { $0 != Autocorrector.apostrophe }, as: UTF8.self)
        }
    }

    /// The parameters' logs, or nil for parameters the reference rejects.
    struct Constants {
        let match: Double
        let omit: Double
        let insert: Double
        let transpose: Double
        let logRepeat: Double
        let logSlip: Double
        /// log(1 − wRepeat − wSlip), before dividing by the area.
        let logStrayWeight: Double
        let thresholdOOV: Double
        let thresholdKnown: Double
        let thresholdApostrophe: Double
        /// log wSpelling, nil for 0 (the motor channel alone).
        let logSpelling: Double?

        /// Nil for parameters the reference rejects, except insertion weights summing to more than 1 by at most
        /// `AutocorrectManifest.weightSumTolerance` (rounding, which the manifest and the settings accept):
        /// those are scaled to sum to 1, leaving no uniform share. The reference has no tolerance.
        init?(_ p: AutocorrectParams) {
            let sum = p.wRepeat + p.wSlip
            guard p.wRepeat >= 0, p.wSlip >= 0, sum <= 1 + AutocorrectManifest.weightSumTolerance else { return nil }
            let (wRepeat, wSlip, stray) = sum > 1 ? (p.wRepeat / sum, p.wSlip / sum, 0.0) : (p.wRepeat, p.wSlip, 1 - p.wRepeat - p.wSlip)
            let keep = 1 - p.pOmit - p.pInsert - p.pTranspose
            guard keep > 0, keep.isFinite, p.lmWeight.isFinite, !p.logOOV.isNaN, p.wSpelling.isFinite, p.wSpelling >= 0 else { return nil }
            match = log(keep)
            omit = Self.log0(p.pOmit)
            insert = Self.log0(p.pInsert)
            transpose = Self.log0(p.pTranspose)
            logRepeat = Self.log0(wRepeat)
            logSlip = Self.log0(wSlip)
            logStrayWeight = Self.log0(stray)
            thresholdOOV = Self.log0(p.marginOOV)
            thresholdKnown = Self.log0(p.marginKnown)
            thresholdApostrophe = Self.log0(p.marginApostrophe)
            logSpelling = p.wSpelling > 0 ? log(p.wSpelling) : nil
        }

        /// The reference's `_log`: log x for x > 0, else −∞.
        static func log0(_ x: Double) -> Double { x > 0 ? Foundation.log(x) : -.infinity }
    }

    /// What the corrector needs of a letters layout: each letter's key (the last with that letter), the
    /// letters area's log, each letter's neighbours and the touch model over the keys.
    private struct Layout {
        let keys: [PlacedKey]
        let columns: [Int?]
        let logArea: Double
        /// Per letter c, its neighbours x (alphabetically) with weight 1 / (c's neighbour count).
        let slip: [[(letter: Int, weight: Double)]]
        let decoder: TapDecoder
        /// The letter pitch, and the space bar's key (nil without one).
        let pitch: Double
        let space: Int?
    }

    private func layout(for keys: [PlacedKey]) -> Layout? {
        if let layout, layout.keys == keys { return layout }
        guard let pitch = KeyboardLayout.letterPitch(in: keys) else { return nil }
        var columns = [Int?](repeating: nil, count: 26)
        for (index, key) in keys.enumerated() {
            if let column = key.action.letterIndex { columns[column] = index }
        }
        // The area of the letter and space keys' bounding box: a uniform stray tap.
        let pad = keys.filter { TapDecoder.outputIndex(of: $0.action) != nil }
        guard let minX = pad.map(\.frame.x).min(), let maxX = pad.map({ $0.frame.x + $0.frame.width }).max(),
              let minY = pad.map(\.frame.y).min(), let maxY = pad.map({ $0.frame.y + $0.frame.height }).max() else { return nil }
        let area = (maxX - minX) * (maxY - minY)
        guard area > 0, area.isFinite else { return nil }
        // Neighbours as `tap.typos.neighbours`: every other letter key within the reach, by key.
        let letters = keys.indices.filter { keys[$0].action.letterIndex != nil }
        let reach = Self.neighbourReach * pitch
        var near = [Set<Int>](repeating: [], count: 26)
        var counted = [Int](repeating: 0, count: 26)
        for a in letters {
            let c = keys[a].action.letterIndex!
            var labels = Set<Int>()
            var count = 0
            for b in letters where b != a {
                let dx = keys[a].frame.midX - keys[b].frame.midX, dy = keys[a].frame.midY - keys[b].frame.midY
                if (dx * dx + dy * dy).squareRoot() <= reach {
                    labels.insert(keys[b].action.letterIndex!)
                    count += 1
                }
            }
            // A later key with the same letter replaces an earlier one, as the reference's dict does.
            near[c] = labels
            counted[c] = count
        }
        let slip = (0 ..< 26).map { c in
            near[c].sorted().map { (letter: $0, weight: 1 / Double(counted[c])) }
        }
        let layout = Layout(keys: keys, columns: columns, logArea: log(area), slip: slip,
                            decoder: TapDecoder(touch: touch, rule: TapDecoder.Rule(centre: 1, margin: 1, maxSurprise: nil)),
                            pitch: pitch, space: keys.firstIndex { $0.action == .space })
        self.layout = layout
        return layout
    }

    /// (letters × 26): each typed letter's tap log likelihood at each letter key; a letter without a tap
    /// scores 0 at its own letter and −∞ elsewhere. With it, each typed letter's tap log likelihood at the space bar
    /// (−∞ for a letter without a tap).
    private func touchTable(typed: Typed, points: [(x: Double, y: Double)?], layout: Layout) -> (table: [Double], space: [Double]) {
        var table = [Double](repeating: -.infinity, count: typed.codes.count * 26)
        var space = [Double](repeating: -.infinity, count: typed.codes.count)
        var row = 0
        for (byte, point) in zip(typed.bytes, points) where byte != Self.apostrophe {
            if let point, point.x.isFinite, point.y.isFinite {
                let likelihoods = layout.decoder.logLikelihoods(x: point.x, y: point.y, keys: layout.keys, pitch: layout.pitch)
                if likelihoods.count == layout.keys.count {
                    for c in 0 ..< 26 { if let column = layout.columns[c] { table[row * 26 + c] = likelihoods[column] } }
                    if let bar = layout.space { space[row] = likelihoods[bar] }
                }
            } else {
                table[row * 26 + typed.codes[row]] = 0
            }
            row += 1
        }
        return (table, space)
    }

    /// (letters × 26): log pInsert + log q of each typed letter's tap inserted after each letter, with
    /// q = wRepeat touch(tap | c) + wSlip mean over c's neighbours of touch(tap | n) + (1 − wRepeat − wSlip) / area.
    private func insertions(table: [Double], rows: Int, layout: Layout, constants: Constants) -> [Double] {
        let logStray = constants.logStrayWeight - layout.logArea
        var out = [Double](repeating: -.infinity, count: rows * 26)
        var scaled = [Double](repeating: 0, count: 26)
        for i in 0 ..< rows {
            let top = table[i * 26 ..< i * 26 + 26].max() ?? -.infinity
            for x in 0 ..< 26 { scaled[x] = top.isFinite ? exp(table[i * 26 + x] - top) : 0 }
            for c in 0 ..< 26 {
                var sum = 0.0
                for (x, weight) in layout.slip[c] { sum += scaled[x] * weight }
                let slip = top.isFinite ? log(sum) + top : -.infinity
                let mixed = TapDecoder.logAddExp(constants.logRepeat + table[i * 26 + c], constants.logSlip + slip)
                out[i * 26 + c] = constants.insert + TapDecoder.logAddExp(mixed, logStray)
            }
        }
        return out
    }

    /// The spelling channel's terms per parameters (the reference's `_spell_omit` and `_spell_trans`), the
    /// motor cost mixed in: omissions [context p (START 26) × 26 + omitted c] = logaddexp(log pOmit, log w +
    /// dele[p, c]), transpositions [intended first × 26 + second] = logaddexp(log pTranspose, (log w + 2m) +
    /// trans), both touches added later. Cached for the last parameters.
    private struct SpellingConstants {
        let logWeight: Double, match: Double, omit: Double, transpose: Double
        let omits: [Double]
        let transposes: [Double]
    }

    /// Per word, every spelling alternative mixed into its motor cost as the reference orders the sums (rows
    /// typed letters, 26 columns): `aligned` [i × 26 + c] typed letter i at candidate letter c (the motor
    /// cost alone where c is the letter typed), `inserted` [i × 26 + c] inserted after c, `before` [i × 26 + c]
    /// inserted before a first candidate letter c; then the cached omissions and transpositions.
    struct SpellingTerms {
        let aligned: [Double]
        let inserted: [Double]
        let before: [Double]
        let omits: [Double]
        let transposes: [Double]
    }

    private func spellingTerms(typed codes: [Int], table: [Double], inserted motor: [Double], tables: SpellingTables, logWeight w: Double,
                               constants: Constants) -> SpellingTerms {
        let m = constants.match
        if spellingConstants.map({ $0.logWeight != w || $0.match != m || $0.omit != constants.omit || $0.transpose != constants.transpose })
            ?? true {
            let twice = w + 2 * m
            spellingConstants = SpellingConstants(
                logWeight: w, match: m, omit: constants.omit, transpose: constants.transpose,
                omits: tables.dele.map { TapDecoder.logAddExp(constants.omit, w + $0) },
                transposes: tables.trans.map { TapDecoder.logAddExp(constants.transpose, twice + $0) })
        }
        let shared = spellingConstants!
        let n = codes.count, wm = w + m, start = SpellingTables.start * 26
        var aligned = [Double](repeating: -.infinity, count: n * 26)
        var inserted = motor
        var before = motor
        for i in 0 ..< n {
            let x = codes[i], own = table[i * 26 + x]
            for c in 0 ..< 26 {
                let index = i * 26 + c
                let motorAligned = m + table[index]
                // A match has sub = −∞ on the diagonal: logaddexp leaves the motor score, so it is taken as is.
                aligned[index] = c == x ? motorAligned : TapDecoder.logAddExp(motorAligned, (wm + tables.sub[c * 26 + x]) + own)
                inserted[index] = TapDecoder.logAddExp(motor[index], (wm + tables.ins[c * 26 + x]) + own)
                before[index] = TapDecoder.logAddExp(motor[index], (wm + tables.ins[start + x]) + own)
            }
        }
        return SpellingTerms(aligned: aligned, inserted: inserted, before: before, omits: shared.omits, transposes: shared.transposes)
    }

    /// numpy's pairwise summation of a float64 array (`np.sum`): sequential below 8 values, eight
    /// accumulators up to 128, halves (cut to a multiple of 8) above, so sums match the reference's bits.
    static func pairwiseSum(_ values: [Double]) -> Double {
        values.withUnsafeBufferPointer { 0.0 + pairwiseSum($0[...]) }
    }

    static func pairwiseSum(_ a: Slice<UnsafeBufferPointer<Double>>) -> Double {
        let n = a.count, base = a.startIndex
        if n < 8 {
            var sum = 0.0
            for value in a { sum += value }
            return sum
        }
        if n <= 128 {
            var r = (0 ..< 8).map { a[base + $0] }
            var i = 8
            while i < n - n % 8 {
                for k in 0 ..< 8 { r[k] += a[base + i + k] }
                i += 8
            }
            var sum = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]))
            while i < n {
                sum += a[base + i]
                i += 1
            }
            return sum
        }
        var half = n / 2
        half -= half % 8
        return pairwiseSum(a[base ..< base + half]) + pairwiseSum(a[(base + half)...])
    }
}

/// The channel's Viterbi over (typed letters consumed, edits used), one candidate letter (column) at a time.
/// Candidates come in key order, so the columns of the prefix a candidate shares with the previous one are
/// reused: a column depends only on the candidate's letters up to it (column 0 on its first letter). Every
/// sum is formed in the reference's order, so scores match its bits whatever is reused. Plain pointers and
/// comparisons: it runs for every candidate, and the keyboard may be built without optimization. With the
/// spelling channel the same loops read its precomputed terms (`Autocorrector.SpellingTerms`) instead of the
/// motor costs; without, they read only the motor costs. One per corrector: `prepare` sets it up for a typed word
/// in buffers that only grow, kept from word to word until `release`.
private final class Channel {
    private var n = 0
    private var edits = 0
    /// Values per column: (n + 1) × edits, index t × edits + k.
    private var stride = 0
    private var columns = Scratch<Double>()
    private var typed = Scratch<Int>()
    private var table = Scratch<Double>()
    private var inserted = Scratch<Double>()
    private var match = 0.0, omit = 0.0, transpose = 0.0
    /// The spelling channel's terms (`spelling` false: the motor channel): aligned and before (n × 26), omissions
    /// (27 × 26) and transpositions (26 × 26); `inserted` then holds its insertions.
    private var spelling = false
    private var aligned = Scratch<Double>()
    private var before = Scratch<Double>()
    private var omits = Scratch<Double>()
    private var transposes = Scratch<Double>()
    /// The last candidate scored.
    private var previous = Scratch<Int>()
    private var previousCount = 0

    deinit { release() }

    /// Frees every buffer.
    func release() {
        for scratch in [columns, table, inserted, aligned, before, omits, transposes] { scratch.deallocate() }
        typed.deallocate()
        previous.deallocate()
        columns = Scratch()
        typed = Scratch()
        table = Scratch()
        inserted = Scratch()
        aligned = Scratch()
        before = Scratch()
        omits = Scratch()
        transposes = Scratch()
        previous = Scratch()
        previousCount = 0
    }

    func prepare(typed codes: [Int], edits: Int, longest: Int, table rows: [Double], inserted insertions: [Double],
                 spelled terms: Autocorrector.SpellingTerms?, constants: Autocorrector.Constants) {
        n = codes.count
        self.edits = edits
        stride = (codes.count + 1) * edits
        columns.fill(repeating: -.infinity, count: (longest + 1) * stride)
        typed.fill(from: codes)
        table.fill(from: rows)
        inserted.fill(from: terms?.inserted ?? insertions)
        spelling = terms != nil
        if let terms {
            aligned.fill(from: terms.aligned)
            before.fill(from: terms.before)
            omits.fill(from: terms.omits)
            transposes.fill(from: terms.transposes)
        }
        match = constants.match
        omit = constants.omit
        transpose = constants.transpose
        previous.reserve(longest)
        previousCount = 0
    }

    /// log P(taps | candidate key) within the edit limit; −∞ when no alignment fits.
    func score(_ candidate: UnsafeBufferPointer<Int>) -> Double {
        let m = candidate.count, e = edits
        guard m > 0 else { return -.infinity }
        let columns = self.columns.base, previous = self.previous.reserve(m)
        var shared = 0
        while shared < m, shared < previousCount, candidate[shared] == previous[shared] { shared += 1 }
        for index in 0 ..< m { previous[index] = candidate[index] }
        previousCount = m
        if shared == 0 {
            // Column 0: insertions before the first candidate letter, judged against it.
            for index in 0 ..< stride { columns[index] = -.infinity }
            columns[0] = 0
            let before = spelling ? self.before.base : inserted.base
            var i = 1
            while i <= n, i < e {
                columns[i * e + i] = columns[(i - 1) * e + i - 1] + before[(i - 1) * 26 + candidate[0]]
                i += 1
            }
        }
        var j = max(shared, 0) + 1
        while j <= m {
            column(j, candidate)
            j += 1
        }
        let last = columns + m * stride + n * e
        var best = -Double.infinity
        for k in 0 ..< e where last[k] > best { best = last[k] }
        return best
    }

    /// Column j (candidate letter j − 1) from columns j − 1 and j − 2.
    private func column(_ j: Int, _ candidate: UnsafeBufferPointer<Int>) {
        let e = edits, c = candidate[j - 1]
        let columns = self.columns.base, typed = self.typed.base, table = self.table.base, inserted = self.inserted.base
        let current = columns + j * stride, before = columns + (j - 1) * stride
        for index in 0 ..< stride { current[index] = -.infinity }
        // A typed letter at candidate letter c: a match, or a substitution (one edit).
        let aligned = spelling ? self.aligned.base : nil
        var t = 1
        while t <= n {
            let add: Double
            if let aligned { add = aligned[(t - 1) * 26 + c] } else { add = match + table[(t - 1) * 26 + c] }
            if typed[t - 1] == c {
                for k in 0 ..< e { current[t * e + k] = before[(t - 1) * e + k] + add }
            } else {
                var k = 1
                while k < e {
                    current[t * e + k] = before[(t - 1) * e + k - 1] + add
                    k += 1
                }
            }
            t += 1
        }
        guard e > 1 else { return }
        // Candidate letter c omitted (after candidate letter j − 2, START for the first).
        let omitted = spelling ? omits.base[(j >= 2 ? candidate[j - 2] : SpellingTables.start) * 26 + c] : omit
        t = 0
        while t <= n {
            var k = 1
            while k < e {
                let value = before[t * e + k - 1] + omitted
                if value > current[t * e + k] { current[t * e + k] = value }
                k += 1
            }
            t += 1
        }
        // Two different candidate letters typed in swapped order.
        if j >= 2, n >= 2, candidate[j - 2] != c {
            let cp = candidate[j - 2], before2 = columns + (j - 2) * stride
            let transposed = spelling ? transposes.base[cp * 26 + c] : transpose
            t = 2
            while t <= n {
                if typed[t - 1] == cp, typed[t - 2] == c {
                    let add = transposed + table[(t - 2) * 26 + c] + table[(t - 1) * 26 + cp]
                    var k = 1
                    while k < e {
                        let value = before2[(t - 2) * e + k - 1] + add
                        if value > current[t * e + k] { current[t * e + k] = value }
                        k += 1
                    }
                }
                t += 1
            }
        }
        // Typed letters inserted after c.
        t = 1
        while t <= n {
            let add = inserted[(t - 1) * 26 + c]
            var k = 1
            while k < e {
                let value = current[(t - 1) * e + k - 1] + add
                if value > current[t * e + k] { current[t * e + k] = value }
                k += 1
            }
            t += 1
        }
    }
}

/// A buffer of a trivial type (`Double`, `Int`) that only grows: allocated by the first `reserve` that needs more, and
/// freed by `deallocate` (its owner's).
private struct Scratch<Element> {
    private(set) var pointer: UnsafeMutablePointer<Element>?
    private(set) var capacity = 0

    /// The buffer; valid after a `reserve` or `fill`.
    var base: UnsafeMutablePointer<Element> { pointer! }

    /// At least `count` elements (1 at least), keeping none of them when it grows.
    @discardableResult
    mutating func reserve(_ count: Int) -> UnsafeMutablePointer<Element> {
        if let pointer, capacity >= max(count, 1) { return pointer }
        pointer?.deallocate()
        capacity = max(count, 1, capacity * 2)
        let grown = UnsafeMutablePointer<Element>.allocate(capacity: capacity)
        pointer = grown
        return grown
    }

    mutating func fill(from values: [Element]) {
        let base = reserve(values.count)
        values.withUnsafeBufferPointer { values in
            if let source = values.baseAddress { base.update(from: source, count: values.count) }
        }
    }

    mutating func fill(repeating value: Element, count: Int) {
        reserve(count).update(repeating: value, count: count)
    }

    func deallocate() { pointer?.deallocate() }
}
