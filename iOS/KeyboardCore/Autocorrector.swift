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
    /// What is scored and may be put in (`AutocorrectRefinements`); `.none` is the reference's.
    let refinements: AutocorrectRefinements
    /// Whether any refinement is on: otherwise every path scores as the reference's.
    private let refined: Bool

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
    /// The same for a part of a run split with a typo (`typoChoices`) and a reading a merge must beat (`readingChannel`),
    /// beside the typed word's search.
    private var spareMatches = KeyMatches()
    private let spareChannel = Channel()
    /// The rivals of the last word analyzed (`predictions` or a cold `review`), for `retroactiveRivals` at its commit key.
    private var lastRivals: (key: WordCacheKey, rivals: [RetroactiveCandidate])?
    /// The forms scored for the word being decided (`scoreForms`), refilled in place word to word, released by
    /// `forgetContext`.
    private var scored = Scored()

    init(lexicon: WordLexicon, model: WordModel, touch: TapDecoder.TouchModel = .standard, spelling: SpellingTables? = nil,
         guards: AutocorrectGuards = .reference, refinements: AutocorrectRefinements = .none) {
        self.lexicon = lexicon
        self.model = model
        self.touch = touch
        self.spelling = spelling
        self.guards = guards
        self.refinements = refinements
        refined = refinements != .none
    }

    // MARK: Correcting

    func correct(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                 params: AutocorrectParams) -> String {
        // The refinements decide in one place, the review's.
        if refined { return review(context: context, word: word, points: points, keys: keys, params: params, limit: 0).correction }
        guard let typed = Typed(word), points.count == typed.bytes.count else { return word }
        let p = params
        let n = typed.codes.count
        guard n >= p.minLength else { return word }
        guard n > 0, let constants = Constants(p) else { return word }
        let own = lexicon.formID(of: word)
        let known = own != nil
        let lowest = lowestThreshold(typed, word: word, own: own, constants: constants)
        guard lowest != .infinity else { return word }
        guard let search = search(typed, points: points, keys: keys, params: p, known: known, constants: constants) else { return word }
        let words = contextWords(context)
        let keep = keepScore(typed, word: word, known: known, search: search, words: words, params: p, constants: constants)

        // A model log probability is at most 0, so a channel below keep + the lowest threshold cannot win; but with the
        // runner-up gate on, it may still be the rival that keeps the word, so every form is scored, as `review` does.
        let gated = guards.rivalMargin > 1 || guards.unknownRivalMargin > 1
        guard scoreForms(search, words: words, params: p, bar: p.lmWeight >= 0 && !gated ? keep + lowest : nil) else { return word }
        return choice(keep: keep, own: own, typed: typed, known: known, constants: constants, search: search, words: words) ?? word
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
        let search = buildSearch(typed, candidates: candidates, points: points, layout: layout, edits: edits, known: known,
                                 constants: constants)
        let words = contextWords(context)
        // One numeric path whatever is cached: the context's read-out (as `predictions` reads it), so a commit right after
        // a keystroke and one without it score every form the same, bit for bit.
        readOut(words)
        let keep = keepScore(typed, word: word, own: own, search: search, words: words, params: p, constants: constants)
        var hasScored = completion.formCount == lexicon.formCount
            ? scoreFormsFromReadOut(search, params: p, bar: nil)
            : scoreForms(search, words: words, params: p, bar: nil)
        if refined { hasScored = addRefinedCandidates(typed, known: known, search: search, words: words, params: p, constants: constants) }
        let lowest = lowestThreshold(typed, word: word, own: own, constants: constants)
        var correction = word
        var suggested: [String] = []
        lastRivals = (key, hasScored ? retroactiveRivals(keep: keep, own: own, typedKey: typed.key) : [])
        if hasScored {
            if lowest != .infinity,
               let chosen = choice(keep: keep, own: own, typed: typed, known: known, constants: constants, search: search,
                                   words: words) {
                correction = chosen
            }
            if limit > 0 {
                suggested = rankedSuggestions(keep: keep, own: own, limit: limit)
            }
        }
        let split = bestSplit(typed, known: known, search: search, words: words, params: p, constants: constants, keep: keep,
                              single: { hasScored ? self.splitRival(search: search, typed: typed, own: own, constants: constants)
                                  : -.infinity },
                              fullSingle: { hasScored ? self.fullSingleRival(own: own) : -.infinity })
        let spelled: [String]
        if known || limit <= 0 {
            spelled = []
        } else {
            spelled = spellingMatches(from: candidates.matches.map { ($0.node, $0.distance) }, words: words, limit: limit)
        }
        return WordReview(correction: correction, suggestions: suggested, spellingMatches: spelled, split: split)
    }

    /// What a commit key puts in for the scored forms (`scored`), or nil to keep the word (ARCHITECTURE.md, "Word
    /// autocorrect": Correction, False-positive guards, Refinements). The best form that may be put in (the word's own, or
    /// a target: `isTarget`; ties: higher frequency, then the first form in code-point order, which is form id order)
    /// replaces the word when it beats keeping it by its margin (`marginOOV` for a word outside the lexicon; for a lexicon
    /// word `marginApostrophe` for a form of its own key, `tailMargin` for a tail word and a target `tailLead` more
    /// frequent, else `marginKnown`) and by its own floor (the refinements' extra candidates), and the guards let it: never
    /// for a British spelling; for a form of another key, the run margin, the crisp margin and the runner-up gate.
    private func choice(keep: Double, own: Int?, typed: Typed, known: Bool, constants: Constants, search: Search,
                        words: [String]) -> String? {
        let ids = scored.ids, scores = scored.scores
        var best = -1
        var bestFrequency = 0
        for index in ids.indices {
            let frequency = lexicon.frequency(ofFormAt: ids[index])
            guard best < 0 || Self.precedes(scores[index], frequency, ids[index], scores[best], bestFrequency, ids[best]),
                  ids[index] == own || isTarget(ids[index]) else { continue }
            best = index
            bestFrequency = frequency
        }
        guard best >= 0 else { return nil }
        guard ids[best] != own, scores[best].isFinite else { return nil }
        if !known, refinements.keepsBritishSpellings, isBritishSpelling(typed.key) { return nil }
        let bestForm = lexicon.form(at: ids[best])
        let bestKey = Self.key(of: bestForm)
        let twin = bestKey == typed.key
        let tail = own.map { !twin && isTail($0, letters: typed.codes.count)
            && bestFrequency >= lexicon.frequency(ofFormAt: $0) + refinements.tailLead } ?? false
        var threshold: Double
        if !known {
            threshold = constants.thresholdOOV
        } else if twin {
            threshold = constants.thresholdApostrophe
        } else if tail {
            threshold = min(constants.thresholdKnown, Constants.log0(refinements.tailMargin))
        } else {
            threshold = constants.thresholdKnown
        }
        threshold = max(threshold, scored.floors[best])
        guard scores[best] - keep >= threshold else { return nil }
        // The guards: each only raises the bar, and only for a form of another key than the word's.
        guard !twin else { return bestForm }
        if guards.oovRunMargin > 1, !known, let previous = words.last, !lexicon.contains(previous),
           !WordAutocorrect.chatWords.contains(previous) {
            threshold += log(guards.oovRunMargin)
        }
        // With crisp taps, a form that reads one as a slip is worth log(crispMargin) less, against keeping the word and
        // against the runner-up alike.
        let crisp = guards.crispMargin > 1 && search.crisp ? search.layout : nil
        func penalty(_ id: Int) -> Double {
            guard let crisp else { return 0 }
            let codes = Self.key(of: lexicon.form(at: id)).utf8.map { Int($0) - Int(UInt8(ascii: "a")) }
            return Self.readsASlip(typed.codes, as: codes, slip: crisp.slip) ? log(guards.crispMargin) : 0
        }
        let guarded = scores[best] - penalty(ids[best])
        guard guarded - keep >= threshold else { return nil }
        // The runner-up gate: the best other form that may be put in, of neither the best's key nor the word's own.
        let margin = !known || tail ? max(guards.rivalMargin, guards.unknownRivalMargin) : guards.rivalMargin
        if margin > 1 {
            let bestNode = scored.nodes[best], typedNode = lexicon.node(ofKey: typed.key)
            var rival = -Double.infinity
            var rivalModel = 0.0
            // A key's forms come together: its crisp penalty is read once.
            var penaltyNode = -1, nodePenalty = 0.0
            for index in ids.indices where scores[index] > rival {
                let node = scored.nodes[index]
                guard node != bestNode, node != typedNode, isTarget(ids[index]) else { continue }
                if node != penaltyNode {
                    penaltyNode = node
                    nodePenalty = penalty(ids[index])
                }
                if scores[index] - nodePenalty > rival {
                    rival = scores[index] - nodePenalty
                    rivalModel = scores[index] - scored.channels[index]
                }
            }
            // A close rival keeps the word, unless the word model alone favours the best by `rivalModelLead`.
            if guarded - rival < log(margin) {
                let lead = (scores[best] - scored.channels[best]) - rivalModel
                guard lead >= log(guards.rivalModelLead) else { return nil }
            }
        }
        return bestForm
    }

    // MARK: Refinements

    /// The least log odds against keeping the word at which any form could replace it: `marginOOV` for a word outside the
    /// lexicon, else `marginKnown` (or `marginApostrophe` when another form has its key), and for a tail word (`isTail`)
    /// `tailMargin` when lower.
    private func lowestThreshold(_ typed: Typed, word: String, own: Int?, constants: Constants) -> Double {
        guard let own else { return constants.thresholdOOV }
        let reference = lexicon.forms(ofKey: typed.key).contains(where: { $0 != word })
            ? min(constants.thresholdKnown, constants.thresholdApostrophe) : constants.thresholdKnown
        guard refined, isTail(own, letters: typed.codes.count) else { return reference }
        return min(reference, Constants.log0(refinements.tailMargin))
    }

    /// A lexicon word in the tail tier when typed: its frequency below `tailFrequency` (`shortTailFrequency` up to three
    /// letters).
    private func isTail(_ id: Int, letters: Int) -> Bool {
        lexicon.frequency(ofFormAt: id) < (letters <= 3 ? refinements.shortTailFrequency : refinements.tailFrequency)
    }

    /// Whether a commit key may put in form `id`: its frequency at least `targetFloor` (`shortTargetFloor` for a key of at
    /// most two letters). Every form without refinements.
    private func isTarget(_ id: Int) -> Bool {
        let frequency = lexicon.frequency(ofFormAt: id)
        if frequency >= max(refinements.targetFloor, refinements.shortTargetFloor) { return true }
        guard frequency >= refinements.targetFloor else { return false }
        return Self.key(of: lexicon.form(at: id)).utf8.count > 2
    }

    /// Adds the refinements' extra candidates of a word outside the lexicon to `scored`, and whether it then has any: two
    /// neighbour slips of a short word (`shortSlipLength`), scored by the motor channel with two edits and needing
    /// `shortSlipMargin` against keeping the word; grapheme rewrites (`graphemeLength`), scored keeping's channel plus log
    /// `graphemeCost`, an extra candidate beyond the edit limit and a candidate's channel raised to it within. Keys already
    /// candidates are not added again. Each plus `lmWeight` × the form's model log probability.
    private func addRefinedCandidates(_ typed: Typed, known: Bool, search: Search, words: [String], params p: AutocorrectParams,
                                      constants: Constants) -> Bool {
        let n = typed.codes.count
        guard !known, typed.bytes.count == n, constants.match.isFinite else { return !scored.isEmpty }
        func isCandidate(_ node: Int) -> Bool { search.candidates.matches.contains { $0.node == node } }
        // The keys found beyond the candidates, and those of them added with their channel and floor.
        var taken: [Int] = []
        var extras: [(node: Int, channel: Double, floor: Double, motor: Double)] = []
        if refinements.shortSlipLength > 0, n == refinements.shortSlipLength, limit(n, p) < 2 {
            var found: [(node: Int, codes: [Int])] = []
            var codes = typed.codes
            for i in 0 ..< n {
                for j in i + 1 ..< n {
                    for a in search.layout.slip[typed.codes[i]] {
                        for b in search.layout.slip[typed.codes[j]] {
                            codes[i] = a.letter
                            codes[j] = b.letter
                            let key = String(decoding: codes.map { UInt8(ascii: "a") + UInt8($0) }, as: UTF8.self)
                            if let node = formNode(key), !isCandidate(node), !taken.contains(node) {
                                taken.append(node)
                                found.append((node, codes))
                            }
                        }
                    }
                    codes[j] = typed.codes[j]
                }
                codes[i] = typed.codes[i]
            }
            if !found.isEmpty {
                let inserted = search.inserted.isEmpty
                    ? insertions(table: search.table, rows: n, layout: search.layout, constants: constants) : search.inserted
                spareChannel.prepare(typed: typed.codes, edits: 3, longest: n, table: search.table, inserted: inserted, spelled: nil,
                                     constants: constants)
                let floor = Constants.log0(refinements.shortSlipMargin)
                for item in found {
                    let score = item.codes.withUnsafeBufferPointer { spareChannel.score($0) }
                    if score.isFinite { extras.append((item.node, score, floor, score)) }
                }
            }
        }
        // Grapheme rewrites, part of the built-in spelling model (none for a bundle with its own tables).
        var raised: [(node: Int, channel: Double)] = []
        if spelling == nil, refinements.graphemeLength > 0, n >= refinements.graphemeLength, refinements.graphemeCost > 0,
           refinements.graphemeCost.isFinite {
            let rewritten = keepChannel(typed, search: search, constants: constants) + log(refinements.graphemeCost)
            if rewritten.isFinite {
                // The first `graphemeVariants` rewrites that are lexicon keys, generated only until they are found.
                var nodes: [Int] = []
                _ = GraphemeRewrites.variants(of: typed.key, maxLength: lexicon.longestKey, limit: refinements.graphemeVariants) {
                    guard let node = formNode($0) else { return false }
                    nodes.append(node)
                    return true
                }
                for node in nodes {
                    if isCandidate(node) {
                        raised.append((node, rewritten))
                    } else if !taken.contains(node) {
                        taken.append(node)
                        extras.append((node, rewritten, -.infinity, -.infinity))
                    }
                }
            }
        }
        for item in raised {
            var present = false
            for index in scored.ids.indices where scored.nodes[index] == item.node {
                present = true
                guard item.channel > scored.channels[index] else { continue }
                scored.scores[index] += item.channel - scored.channels[index]
                scored.channels[index] = item.channel
            }
            // A candidate the taps did not reach (its channel −∞: a letter typed without a point) is not scored: the rewrite
            // adds it as it adds a key beyond the edit limit.
            if !present, !taken.contains(item.node) {
                taken.append(item.node)
                extras.append((item.node, item.channel, -.infinity, -.infinity))
            }
        }
        guard !extras.isEmpty else { return !scored.isEmpty }
        var ids: [Int] = []
        var items: [Int] = []
        let archaic = archaicIDs
        for (index, extra) in extras.enumerated() {
            lexicon.forEachFormID(ofNode: extra.node) { id in
                guard !archaic.contains(id) else { return }
                ids.append(id)
                items.append(index)
            }
        }
        if !ids.isEmpty {
            let logProbs = completionContext == words && completion.formCount == lexicon.formCount
                ? ids.map { completion[$0] } : model.logProbs(context: words, words: ids.map(lexicon.form(at:)))
            if logProbs.count == ids.count {
                for index in ids.indices {
                    let extra = extras[items[index]]
                    scored.append(ids[index], extra.channel + p.lmWeight * logProbs[index], node: extra.node, channel: extra.channel,
                                  floor: extra.floor, motor: extra.motor)
                }
            }
        }
        return !scored.isEmpty
    }

    /// Whether a word outside the lexicon is spelt the British way (`BritishSpellings`): one rule turns its key into the key
    /// of a common lexicon word.
    private func isBritishSpelling(_ key: String) -> Bool {
        BritishSpellings.americanKeys(of: key).contains { american in
            guard let node = formNode(american) else { return false }
            var common = false
            lexicon.forEachFormID(ofNode: node) { if lexicon.frequency(ofFormAt: $0) >= BritishSpellings.commonFrequency { common = true } }
            return common
        }
    }

    /// The lexicon node of `key` when it is a lexicon key (has forms), not only the start of longer keys.
    private func formNode(_ key: String) -> Int? {
        guard let node = lexicon.node(ofKey: key) else { return nil }
        var hasForm = false
        lexicon.forEachFormID(ofNode: node) { _ in hasForm = true }
        return hasForm ? node : nil
    }

    /// Whether the built-in spelling channel scores a word: the bundle has no tables of its own (with them, `wSpelling`
    /// decides alone, 0 for the motor channel), the word is outside the lexicon, at least `spellingLength` letters and not
    /// stretched (three letters alike in a row, "sooo", "yesss": spelt so on purpose), with built-in tables and a positive
    /// finite weight.
    private func usesBuiltInSpelling(_ typed: Typed, known: Bool) -> Bool {
        guard spelling == nil, !known, refinements.spelling != nil, refinements.spellingWeight > 0, refinements.spellingWeight.isFinite,
              typed.codes.count >= refinements.spellingLength else { return false }
        let codes = typed.codes
        for i in codes.indices.dropFirst(2) where codes[i] == codes[i - 1] && codes[i] == codes[i - 2] { return false }
        return true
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

    /// Top `limit` scored forms (`scored`) other than `own` whose score beats `keep + suggestionFloor`, ranked as
    /// `alternatives`.
    private func rankedSuggestions(keep: Double, own: Int?, limit: Int) -> [String] {
        guard limit > 0 else { return [] }
        let ids = scored.ids, scores = scored.scores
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
        let words = contextWords(context)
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
                                     known: known, constants: constants)
            var hasScored = !candidates.isEmpty && (hasReadOut ? scoreFormsFromReadOut(search, params: p, bar: nil)
                : scoreForms(search, words: words, params: p, bar: nil))
            if !hasScored { scored.clear() }
            if refined {
                hasScored = addRefinedCandidates(typed, known: known, search: search, words: words, params: p, constants: constants)
            }
            let keepCh = keepChannel(typed, search: search, constants: constants)
            var keep = keepCh + keepTerm
            if !known { keep += p.logOOV }
            if hasScored {
                // A typed word the model gives no probability: every match is infinitely better, and they rank by their
                // scores against keeping's channel alone (as the completions rank against keeping's model part of 0).
                let reference = keep.isFinite ? keep : keepCh
                let floor = keep.isFinite ? Self.suggestionFloor : -.infinity
                // As `correct`: where every margin that could apply is infinite, it keeps the word without looking.
                let lowest = lowestThreshold(typed, word: word, own: own, constants: constants)
                if lowest != .infinity {
                    correction = choice(keep: keep, own: own, typed: typed, known: known, constants: constants, search: search,
                                        words: words)
                }
                for index in scored.ids.indices where scored.ids[index] != own && scored.scores[index].isFinite {
                    let logOdds = scored.scores[index] - reference
                    if logOdds >= floor { odds[scored.ids[index]] = max(odds[scored.ids[index]] ?? -.infinity, logOdds) }
                }
            }
            if keep.isFinite {
                split = bestSplit(typed, known: known, search: search, words: words, params: p, constants: constants, keep: keep,
                                  single: { hasScored ? self.splitRival(search: search, typed: typed, own: own, constants: constants)
                                      : -.infinity },
                                  fullSingle: { hasScored ? self.fullSingleRival(own: own) : -.infinity })
                let suggestions = hasScored ? rankedSuggestions(keep: keep, own: own, limit: limit) : []
                let spellingCandidates = known ? [] : search.candidates.matches.map { ($0.node, $0.distance) }
                let key = WordCacheKey(context: context, word: word, points: points, keys: keys, params: p)
                lastRivals = (key, hasScored ? retroactiveRivals(keep: keep, own: own, typedKey: typed.key) : [])
                lastWordAnalysis = CachedWordAnalysis(
                    key: key,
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
        let words = contextWords(context)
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

    /// A run typed with its spaces left out, or with a space tapped as a letter (ARCHITECTURE.md, "Word autocorrect",
    /// Missed spaces): `word` (lowercase) as two or three lexicon words, "see how" for "seehow", "of the" for "ofbthe", "on the
    /// way" for "ontheway", "see how" for "seehwo", when that beats keeping the word by its margin and the best single-word
    /// correction (`bestSplit`). Nil otherwise, or for inputs `correct` keeps without looking.
    func split(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
               params p: AutocorrectParams) -> String? {
        review(context: context, word: word, points: points, keys: keys, params: p, limit: 0).split
    }

    /// The fewest letters a run that is split has: 3 letters split into rare pairs or names too easily ("isa", "ina") for
    /// the 2 more runs of 388 it split right on bundle b33. Three-letter runs split only as `shortSplitWords` allow.
    static let splitLength = 4
    /// The odds a split needs against the best single-word correction: any. Both already beat keeping the word, so the
    /// likelier is meant; a margin here let "wasa" become "was" and "lunchon" "luncheon".
    static let splitOverCorrection = 1.0
    /// Single-letter parts a split may have.
    private static let singleLetterWords: Set<String> = ["a", "i"]
    /// A run of three letters splits only into "a" or "i" and one of these short function words, with its space left out
    /// ("iam" → "i am", "ina" → "in a", "ofa" → "of a"), and never when typed with a capital (`WordAutocorrect`: "Isa", "Ina").
    static let shortSplitWords: Set<String> = [
        "am", "an", "as", "at", "be", "by", "do", "go", "he", "if", "in", "is", "it", "me", "my", "no", "of", "on", "or", "so",
        "to", "up", "us", "we",
    ]
    /// The odds a three-letter run's split needs against keeping the run: 25.
    static let shortSplitRatio = 25.0
    /// The fewest letters of a run split into three words ("ontheway" → "on the way"), each a common word
    /// (`commonFrequency`) with both spaces left out.
    static let threeWordLength = 6
    /// The odds a three-word split needs against keeping the run and against the best single-word correction: 20. It must
    /// also beat the best two-word split.
    static let threeWordRatio = 20.0
    /// The probability of a run's second space left out, given its first was: spaces left out come in runs ("ontheway"), so
    /// the second costs less than the first (`pOmit`). On bundle b34 with `pOmit` twice, "ontheway" after "i am" beat keeping
    /// it by 5 to 1 and "letmeknow" by 3 to 1.
    static let secondOmit = 0.1
    /// The fewest letters of a run split into two common words (`commonFrequency`) with its space left out and a one-edit
    /// typo in one of them, of at least `typoPartLength` letters ("seehwo" → "see how", "tehgame" → "the game"), tried only
    /// when no split typed exactly wins.
    static let typoSplitLength = 6
    static let typoPartLength = 3
    /// The odds a split with a typo needs against keeping the run and against the best single-word correction: 10.
    static let typoSplitRatio = 10.0
    /// Above this letter count (12 letters or more, leaving 8–11 letter brand and tech compounds untouched), an exact
    /// omitted-space split lowers its keep bar by `longSplitCredit` per extra letter, capped at `longSplitMaxCredit`.
    static let longSplitLength = 11
    static let longSplitCredit = 1.5
    static let longSplitMaxCredit = 8.0
    /// Above `typoSplitLength` (6 letters, excluding any slipped space letter), a run with no exact omitted-space split into
    /// two common words lowers its keep bar by `typoSplitCredit` per extra letter (capped at `typoSplitMaxCredit`), for both
    /// exact slipped-space splits of two common words and typo splits.
    static let typoSplitCredit = 2.0
    static let typoSplitMaxCredit = 14.0
    /// The least lexicon frequency (0–255) of each word in a three-word split or a split with a typo: about the 30,000
    /// commonest forms of bundle b34's 157,373.
    static let commonFrequency = 80

    /// One word of a reading: its lexicon form and what its letters add to the channel.
    private typealias Choice = (id: Int, cost: Double)

    /// The best split of a word outside the lexicon (ARCHITECTURE.md, "Word autocorrect", Missed spaces), as its words
    /// joined by spaces; nil for none.
    /// - Two words: both lexicon forms typed exactly, each of two letters or more or "a" or "i", not archaic, never the same
    ///   word twice; a part typed with an apostrophe is that form exactly ("i'mgoing" → "i'm going"). The channel is
    ///   keeping's (every letter matched at its tap), with either an omitted space (log `pOmit`) between the parts, or one
    ///   letter's tap taken as the space bar (match + that tap's log likelihood as the space bar, `touchTable`, in place of
    ///   the letter's). It beats `keep` by `marginOOV` and `single` (the best single-word correction's score) by
    ///   `splitOverCorrection`; a split with a letter's tap for the space bar also beats the best split keeping every letter
    ///   by `slipOverLetters`, if that one comes within `slipOverLetters` of the bar. A run of three letters splits only into "a" or "i" and a `shortSplitWords` word, its space
    ///   left out, by `shortSplitRatio` against keeping it.
    /// - Three words (at least `threeWordLength` letters), both spaces left out (log `pOmit` + log `secondOmit`), each word
    ///   common (`commonFrequency`): by `threeWordRatio` against keeping and against the single-word correction, and above
    ///   the best two-word split.
    /// - When neither wins, two common words with the space left out and a one-edit typo in one of at least `typoPartLength`
    ///   letters (at least `typoSplitLength` letters in all): that word's channel as a correction's, by `typoSplitRatio`
    ///   against keeping and against the single-word correction.
    /// The score is the channel plus `lmWeight` × each word's log probability after the sentence's words and the words before
    /// it. Ties go to the first split found (the earlier position, an omitted space first). The first words' probabilities
    /// come from the context's read-out when it has one, and a reading too unlikely to reach its bar is never followed by a
    /// model call for the words after it. `single` is read only when there is a split to weigh.
    private func bestSplit(_ typed: Typed, known: Bool, search: Search, words: [String], params p: AutocorrectParams,
                           constants: Constants, keep: Double, single: () -> Double, fullSingle: () -> Double) -> String? {
        let n = typed.codes.count
        let short = n == 3 && typed.bytes.count == 3
        guard n >= Self.splitLength || short, !known, p.lmWeight > 0, keep.isFinite, constants.match.isFinite else { return nil }
        // The margin a single-word correction of a word outside the lexicon needs: a split is one more candidate for it.
        // Beat keeping by the margin (`bar`) and the single-word candidate outright (`over`). Read once, when first needed.
        var weighed: (bar: Double, over: Double, single: Double)?
        func limits() -> (bar: Double, over: Double, single: Double) {
            if let weighed { return weighed }
            let best = single()
            let over = best + log(Self.splitOverCorrection)
            let value = (max(keep + max(constants.thresholdOOV, short ? log(Self.shortSplitRatio) : -.infinity), over), over, best)
            weighed = value
            return value
        }
        var fullWeighed: Double?
        func fullRival() -> Double {
            if let fullWeighed { return fullWeighed }
            let value = fullSingle()
            fullWeighed = value
            return value
        }
        var matched = 0.0
        var rows = [Double](repeating: 0, count: n)
        for i in 0 ..< n {
            rows[i] = constants.match + search.table[i * 26 + typed.codes[i]]
            matched += rows[i]
        }
        guard matched.isFinite else { return nil }
        let key = Array(typed.key.utf8)
        // Each letter's byte in the typed word: an apostrophe goes with the part of the letter before it.
        let at = typed.bytes.indices.filter { typed.bytes[$0] != Self.apostrophe }
        func typedPart(_ lo: Int, _ hi: Int) -> ArraySlice<UInt8> {
            typed.bytes[(lo == 0 ? 0 : at[lo]) ..< (hi == n ? typed.bytes.count : at[hi])]
        }
        var parts: [Int: [Int]] = [:]
        // The forms letters lo..<hi may be: lexicon forms of their key, not archaic, of two letters or more or "a" or "i";
        // the form typed when it was typed with an apostrophe.
        func part(_ lo: Int, _ hi: Int) -> [Int] {
            if let known = parts[lo * (n + 1) + hi] { return known }
            var ids: [Int] = []
            if hi > lo, let node = lexicon.node(ofKey: String(decoding: key[lo ..< hi], as: UTF8.self)) {
                let spelled = typedPart(lo, hi)
                let exact = spelled.contains(Self.apostrophe) ? String(decoding: spelled, as: UTF8.self) : nil
                ids = lexicon.formIDs(ofNode: node).filter { id in
                    let form = lexicon.form(at: id)
                    return !archaicIDs.contains(id) && (hi - lo > 1 || Self.singleLetterWords.contains(form)) && (exact.map { $0 == form } ?? true)
                }
            }
            parts[lo * (n + 1) + hi] = ids
            return ids
        }
        func common(_ ids: [Int]) -> [Choice] {
            ids.filter { lexicon.frequency(ofFormAt: $0) >= Self.commonFrequency }.map { ($0, 0) }
        }
        // Two words: each split's parts and channel, an omitted space or a letter tapped for the space bar (`slipped`).
        var splits: [(parts: [[Choice]], channel: Double, slipped: Bool)] = []
        for i in 1 ..< n {
            let left = part(0, i)
            guard !left.isEmpty else { continue }
            if constants.omit.isFinite {
                let right = part(i, n)
                if !right.isEmpty { splits.append(([left.map { ($0, 0) }, right.map { ($0, 0) }], matched + constants.omit, false)) }
            }
            if !short, i + 1 < n, search.space[i].isFinite, at[i + 1] == at[i] + 1 {
                let right = part(i + 1, n)
                if !right.isEmpty {
                    splits.append(([left.map { ($0, 0) }, right.map { ($0, 0) }],
                                   matched - rows[i] + constants.match + search.space[i], true))
                }
            }
        }
        if short {
            // "a" or "i" and a short function word.
            func allowed(_ choice: Choice) -> Bool {
                let form = lexicon.form(at: choice.id)
                return Self.singleLetterWords.contains(form) || Self.shortSplitWords.contains(form)
            }
            var kept: [(parts: [[Choice]], channel: Double, slipped: Bool)] = []
            for split in splits {
                let forms: [[Choice]] = split.parts.map { $0.filter(allowed) }
                if forms.allSatisfy({ !$0.isEmpty }) { kept.append((forms, split.channel, split.slipped)) }
            }
            splits = kept
        }
        // The best split keeping every letter typed, and the best with a letter taken for the space bar: that one only when
        // it beats the first by `slipOverLetters` ("socall" stays "so call", not "so all"), as long as the first comes within
        // that of the bar.
        var best: (ids: [Int], score: Double)?
        var exactLetters: (ids: [Int], score: Double)?
        if !splits.isEmpty {
            let (bar, over, _) = limits()
            guard bar.isFinite else { return nil }
            let lettersFloor = bar - log(Self.slipOverLetters)
            var slipped: (ids: [Int], score: Double)?
            for split in splits {
                if split.slipped {
                    if let found = bestReading(split.parts, channel: split.channel, words: words, floor: bar,
                                               above: max(over, slipped?.score ?? -.infinity), params: p) {
                        slipped = found
                    }
                } else if let found = bestReading(split.parts, channel: split.channel, words: words, floor: lettersFloor,
                                                  above: exactLetters?.score ?? -.infinity, params: p) {
                    exactLetters = found
                }
            }
            best = exactLetters.flatMap { $0.score >= bar && $0.score > over ? $0 : nil }
            if let slipped, slipped.score >= (exactLetters?.score ?? -.infinity) + log(Self.slipOverLetters) { best = slipped }
        }
        // Three words, both spaces left out.
        if n >= Self.threeWordLength, constants.omit.isFinite {
            let channel = matched + constants.omit + log(Self.secondOmit)
            var three: (ids: [Int], score: Double)?
            for i in 1 ..< n - 1 {
                let left = common(part(0, i))
                guard !left.isEmpty else { continue }
                for j in i + 1 ..< n {
                    let middle = common(part(i, j))
                    guard !middle.isEmpty else { continue }
                    let right = common(part(j, n))
                    guard !right.isEmpty else { continue }
                    let (bar, over, single) = limits()
                    guard bar.isFinite else { return nil }
                    let floor = max(bar, max(keep, single) + log(Self.threeWordRatio))
                    if let found = bestReading([left, middle, right], channel: channel, words: words, floor: floor,
                                               above: max(over, best?.score ?? -.infinity, three?.score ?? -.infinity), params: p) {
                        three = found
                    }
                }
            }
            if let three { best = three }
        }
        // An exact omitted-space split into two common words (a compound like "cloudflare" or "smartwatch") is never
        // reopened by the looser slipped-space or typo-split budget.
        let hasExactCommonSplit = splits.contains { split in
            !split.slipped && split.parts.allSatisfy { choices in
                choices.contains { lexicon.frequency(ofFormAt: $0.id) >= Self.commonFrequency }
            }
        }
        // Long exact two-word runs (12+ letters) and exact slipped-space runs of two common words (without an exact compound).
        if best == nil, !splits.isEmpty, n > Self.longSplitLength || (!hasExactCommonSplit && n - 1 > Self.typoSplitLength) {
            let (bar, over, single) = limits()
            guard bar.isFinite else { return nil }
            let rival = max(single, fullRival())
            if n > Self.longSplitLength {
                let credit = min(Self.longSplitMaxCredit, Self.longSplitCredit * Double(n - Self.longSplitLength))
                let floor = max(keep - credit + constants.thresholdOOV, rival + log(Self.splitOverCorrection), over)
                let lettersFloor = floor - log(Self.slipOverLetters)
                for split in splits where !split.slipped {
                    if let found = bestReading(split.parts, channel: split.channel, words: words, floor: lettersFloor,
                                               above: exactLetters?.score ?? -.infinity, params: p) {
                        exactLetters = found
                    }
                }
                best = exactLetters.flatMap { $0.score >= floor && $0.score > over ? $0 : nil }
            }
            if !hasExactCommonSplit, n - 1 > Self.typoSplitLength {
                let credit = min(Self.typoSplitMaxCredit, Self.typoSplitCredit * Double((n - 1) - Self.typoSplitLength))
                let floor = max(keep - credit + constants.thresholdOOV, rival + log(Self.typoSplitRatio), over)
                var slipped: (ids: [Int], score: Double)?
                for split in splits where split.slipped {
                    let commonParts = split.parts.map { choices in
                        choices.filter { lexicon.frequency(ofFormAt: $0.id) >= Self.commonFrequency }
                    }
                    guard commonParts.allSatisfy({ !$0.isEmpty }) else { continue }
                    if let found = bestReading(commonParts, channel: split.channel, words: words, floor: floor,
                                               above: max(over, slipped?.score ?? -.infinity), params: p) {
                        slipped = found
                    }
                }
                if let slipped, slipped.score >= (exactLetters?.score ?? -.infinity) + log(Self.slipOverLetters) {
                    best = slipped
                }
            }
        }
        // Two common words with a one-edit typo in one of them (omitted space or slipped bottom-row letter over the space bar),
        // keeping any apostrophe typed in the exact half.
        if best == nil, !hasExactCommonSplit, n >= Self.typoSplitLength, constants.omit.isFinite {
            let (bar, over, single) = limits()
            guard bar.isFinite else { return nil }
            let rival = max(single, fullRival())
            let credit = min(Self.typoSplitMaxCredit, Self.typoSplitCredit * Double(max(0, n - Self.typoSplitLength)))
            let rivalFloor = rival + log(Self.typoSplitRatio)
            let floor = max(keep - credit + max(constants.thresholdOOV, log(Self.typoSplitRatio)), rivalFloor, over)
            let lettersFloor = floor - log(Self.slipOverLetters)
            var lettersBest: (ids: [Int], score: Double)?
            for i in 1 ..< n {
                let left = common(part(0, i)), right = common(part(i, n))
                if !left.isEmpty, n - i >= Self.typoPartLength, !typedPart(i, n).contains(Self.apostrophe) {
                    let fuzzy = typoChoices(typed.codes, i ..< n, search: search, constants: constants)
                    if !fuzzy.isEmpty, let found = bestReading([left, fuzzy], channel: rows[..<i].reduce(0, +) + constants.omit,
                                                               words: words, floor: lettersFloor,
                                                               above: max(over, lettersBest?.score ?? -.infinity), params: p) {
                        lettersBest = found
                    }
                }
                if !right.isEmpty, i >= Self.typoPartLength, !typedPart(0, i).contains(Self.apostrophe) {
                    let fuzzy = typoChoices(typed.codes, 0 ..< i, search: search, constants: constants)
                    if !fuzzy.isEmpty, let found = bestReading([fuzzy, right], channel: rows[i...].reduce(0, +) + constants.omit,
                                                               words: words, floor: lettersFloor,
                                                               above: max(over, lettersBest?.score ?? -.infinity), params: p) {
                        lettersBest = found
                    }
                }
            }
            best = lettersBest.flatMap { $0.score >= floor && $0.score > over ? $0 : nil }
            if n >= Self.typoSplitLength + 1 {
                let slipCredit = min(Self.typoSplitMaxCredit, Self.typoSplitCredit * Double(max(0, (n - 1) - Self.typoSplitLength)))
                let slipFloor = max(keep - slipCredit + max(constants.thresholdOOV, log(Self.typoSplitRatio)), rivalFloor, over)
                var slippedBest: (ids: [Int], score: Double)?
                for i in 1 ..< n - 1 {
                    guard search.space[i].isFinite, at[i + 1] == at[i] + 1,
                          search.layout.aboveSpace[typed.codes[i]] != nil else { continue }
                    let left = common(part(0, i)), right = common(part(i + 1, n))
                    let spaceChannel = constants.match + search.space[i]
                    if !left.isEmpty, n - (i + 1) >= Self.typoPartLength, !typedPart(i + 1, n).contains(Self.apostrophe) {
                        let fuzzy = typoChoices(typed.codes, (i + 1) ..< n, search: search, constants: constants)
                        if !fuzzy.isEmpty, let found = bestReading([left, fuzzy], channel: rows[..<i].reduce(0, +) + spaceChannel,
                                                                   words: words, floor: slipFloor,
                                                                   above: max(over, slippedBest?.score ?? -.infinity), params: p) {
                            slippedBest = found
                        }
                    }
                    if !right.isEmpty, i >= Self.typoPartLength, !typedPart(0, i).contains(Self.apostrophe) {
                        let fuzzy = typoChoices(typed.codes, 0 ..< i, search: search, constants: constants)
                        if !fuzzy.isEmpty, let found = bestReading([fuzzy, right], channel: rows[(i + 1)...].reduce(0, +) + spaceChannel,
                                                                   words: words, floor: slipFloor,
                                                                   above: max(over, slippedBest?.score ?? -.infinity), params: p) {
                            slippedBest = found
                        }
                    }
                }
                if let slippedBest, slippedBest.score >= (lettersBest?.score ?? -.infinity) + log(Self.slipOverLetters) {
                    best = slippedBest
                }
            }
        }
        return best.map { $0.ids.map(lexicon.form(at:)).joined(separator: " ") }
    }

    /// The common lexicon forms (`commonFrequency`, not archaic, of two letters or more) one edit from letters `range` of a
    /// typed key, each with its channel: the correction channel's score of those letters' taps for it.
    private func typoChoices(_ codes: [Int], _ range: Range<Int>, search: Search, constants: Constants) -> [Choice] {
        let typed = Array(codes[range])
        lexicon.keys(within: 1, of: typed, into: &spareMatches)
        guard spareMatches.matches.contains(where: { $0.distance == 1 && $0.count > 1 }) else { return [] }
        let table = Array(search.table[range.lowerBound * 26 ..< range.upperBound * 26])
        let inserted = insertions(table: table, rows: typed.count, layout: search.layout, constants: constants)
        spareChannel.prepare(typed: typed, edits: 2, longest: spareMatches.longest, table: table, inserted: inserted, spelled: nil,
                             constants: constants)
        var choices: [Choice] = []
        let archaic = archaicIDs
        spareMatches.codes.withUnsafeBufferPointer { letters in
            for match in spareMatches.matches where match.distance == 1 && match.count > 1 {
                let score = spareChannel.score(UnsafeBufferPointer(rebasing: letters[match.start ..< match.start + match.count]))
                guard score.isFinite else { continue }
                lexicon.forEachFormID(ofNode: match.node) { id in
                    guard !archaic.contains(id), lexicon.frequency(ofFormAt: id) >= Self.commonFrequency else { return }
                    choices.append((id, score))
                }
            }
        }
        return choices
    }

    /// The best reading of `parts` in turn after the sentence's `words`: `channel` plus each word's cost plus `lmWeight` ×
    /// its log probability after the words before it, at least `floor` and above `above`; nil for none. Never the same word
    /// twice in a row. The first word's probability comes from the context's read-out when it has one; a reading that cannot
    /// reach the floor or the best so far gets no model call for the words after it.
    private func bestReading(_ parts: [[Choice]], channel: Double, words: [String], floor: Double, above: Double,
                             params p: AutocorrectParams) -> (ids: [Int], score: Double)? {
        // The most the words after each part can still add: their costs above 0 (a model log probability is at most 0).
        var slack = [Double](repeating: 0, count: parts.count + 1)
        for index in parts.indices.reversed() {
            slack[index] = slack[index + 1] + (index + 1 < parts.count ? max(0, parts[index + 1].map(\.cost).max() ?? 0) : 0)
        }
        var best: (ids: [Int], score: Double)?
        func walk(_ index: Int, _ context: [String], _ chosen: [Int], _ score: Double) {
            let choices = parts[index]
            let logProbs: [Double]
            if index == 0, completionContext == words, completion.formCount == lexicon.formCount {
                logProbs = choices.map { completion[$0.id] }
            } else {
                logProbs = model.logProbs(context: context, words: choices.map { lexicon.form(at: $0.id) })
                guard logProbs.count == choices.count else { return }
            }
            for (choice, logProb) in zip(choices, logProbs) where chosen.last != choice.id {
                let reached = score + choice.cost + p.lmWeight * logProb
                guard reached.isFinite, reached + slack[index] >= max(floor, above, best?.score ?? -.infinity) else { continue }
                if index + 1 < parts.count {
                    walk(index + 1, context + [lexicon.form(at: choice.id)], chosen + [choice.id], reached)
                } else if reached >= floor, reached > above, reached > best?.score ?? -.infinity {
                    best = (chosen + [choice.id], reached)
                }
            }
        }
        walk(0, words, [], channel)
        return best
    }

    /// The best full single-word score in `scored` other than `own` (including built-in spelling and grapheme rewrites),
    /// −∞ for none. Used by the long-run and typo-split paths so a misspelled single word is never split instead of corrected.
    private func fullSingleRival(own: Int?) -> Double {
        let ids = scored.ids, scores = scored.scores
        var top = -Double.infinity
        for index in scores.indices where ids[index] != own && scores[index].isFinite && scores[index] > top {
            top = scores[index]
        }
        return top
    }

    /// The best single-word score a split must beat (`bestSplit`): the scored forms' (`scored`) best but the word's own, by
    /// what the taps say of it (a run-together "thani" is not a misspelt "than"): with the refinements, the built-in spelling
    /// channel's candidates by the motor channel, a candidate a grapheme rewrite raised by its channel before, and a grapheme
    /// rewrite's extra candidate not at all, whatever the word's length; two-slip candidates as scored. −∞ for none.
    private func splitRival(search: Search, typed: Typed, own: Int?, constants: Constants) -> Double {
        let ids = scored.ids, scores = scored.scores
        guard refined else {
            var top = -Double.infinity
            for index in scores.indices where ids[index] != own && scores[index] > top { top = scores[index] }
            return top
        }
        // The candidates' motor channel, in the spare channel (`typoChoices` prepares its own after this).
        var motor: [Int: Double] = [:]
        if search.builtIn, !search.candidates.isEmpty {
            spareChannel.prepare(typed: typed.codes, edits: search.edits, longest: search.candidates.longest, table: search.table,
                                 inserted: search.inserted, spelled: nil, constants: constants)
            motor.reserveCapacity(search.candidates.matches.count)
            search.candidates.codes.withUnsafeBufferPointer { codes in
                for match in search.candidates.matches {
                    motor[match.node] = spareChannel.score(UnsafeBufferPointer(rebasing: codes[match.start ..< match.start + match.count]))
                }
            }
        }
        var top = -Double.infinity
        for index in ids.indices where ids[index] != own {
            let channel = motor[scored.nodes[index]] ?? scored.motors[index]
            guard channel.isFinite else { continue }
            let value = channel == scored.channels[index] ? scores[index] : channel + (scores[index] - scored.channels[index])
            if value > top { top = value }
        }
        return top
    }

    /// The fewest letters a merged word has: three only where `merge` allows a short word.
    static let mergeLength = 4
    /// How much less likely than the space bar a merged letter's key may be under the space tap's touch: 1 in 30. The touch
    /// model's tails flatten out across the space bar (a tap at its bottom is only about e^8 likelier a space than the
    /// letter above it), so a word model sure enough would merge wherever the space was tapped; the floor keeps merges to a
    /// tap near the letter, within about the top quarter of the space bar (10 of its 43 points on a 402-point iPhone).
    static let mergeTouchFloor = 1.0 / 30
    /// The odds a merge needs against keeping both words: 20. On bundle b33 no pair typed as meant merged at any ratio
    /// from 1 to 1000, and words typed with the space bar for a letter merged alike from 1 to 20 (119 of 123; 117 at 1000).
    static let mergeRatio = 20.0
    /// The odds a merge across a space that stands for no letter ("to morrow" → "tomorrow"), or a space moved by one letter
    /// ("th ecar" → "the car"), needs against keeping both words when both are lexicon words; `mergeRatio` when either is
    /// not.
    static let knownPairRatio = 100.0
    /// The odds a merge across a space that stands for no letter needs when both words are lexicon words of at least
    /// `commonPairLength` letters and AOSP frequency `commonPairFrequency` each ("earth quakes", "break fast"): two such
    /// words were most likely typed as two, however much likelier the word model finds the compound. 10,000: on the
    /// benchmarks' development halves, real taps of "earth quakes" merged at 100 and 1,000.
    static let commonPairRatio = 10_000.0
    static let commonPairLength = 4
    static let commonPairFrequency = 60
    /// Two lexicon words often written apart, never merged across a space that stands for no letter ("every day", "may be").
    static let keptPairs: Set<String> = [
        "a lot", "a while", "a part", "a way", "a head", "a round", "a long", "a cross", "a side", "a gain", "a live", "a bout",
        "all ready", "all right", "all together", "all ways", "any body", "any more", "any one", "any place", "any thing",
        "any time", "any way", "as well", "at least", "back up", "break down", "can not", "check in", "check out", "cut off",
        "each other", "every body", "every day", "every one", "every thing", "every time", "find out", "follow up", "for ever",
        "for give", "get away", "give away", "hand out", "in deed", "in side", "in to", "it self", "lay out",
        "log in", "log on", "log out", "look out", "make up", "may be", "my self", "no body", "no one", "no where", "on to",
        "out side", "over all", "pick up", "pay back", "run away", "screen shot", "set up", "shut down", "sign in", "sign up",
        "some body", "some day", "some how", "some one", "some place", "some thing", "some time", "some times", "some what",
        "some where", "stand by", "stand up", "take off", "take out", "turn out", "up on", "walk through", "wake up",
        "what ever", "when ever", "where ever", "who ever", "with in", "work out", "your self",
    ]

    /// Two words typed with a space between them tapped at `space` (ARCHITECTURE.md, "Word autocorrect", Accidental spaces):
    /// `previous` (lowercase letters, as typed, with its taps' `points`, none or as many as letters) and `word` (lowercase
    /// letters) as one lexicon word, or as two with the space moved by one letter, when that beats the likelier reading by
    /// its margin. `shown` is what a commit put in for `previous` at its space, when it corrected it (lowercase; a word, or a
    /// split's words), and `correction` what a commit would otherwise make of `word`, if anything. The candidates:
    /// - `previous` + a letter + `word` ("deli ate" → "delicate"), for each letter whose key the space tap is near (its touch
    ///   at least `mergeTouchFloor` of the space bar's), scored the tap's log likelihood at the letter's key;
    /// - `previous` + `word` ("to morrow" → "tomorrow"), the space typed for nothing: the space bar's plus log `pInsert`; not a
    ///   pair in `keptPairs`, or after "a" or "i", when both are lexicon words; a second word of one letter only after one
    ///   outside the lexicon ("agai n", but not "than k"), and a first word of one letter before a lexicon word as when both
    ///   are lexicon words ("d inner");
    /// - the space moved by one letter, both words typed of two letters or more, both sides lexicon forms of two letters or
    ///   more or "a" or "i" ("th ecar", "thec ar" → "the car"): the space bar's plus log `pTranspose`;
    /// each plus `lmWeight` × the words' log probabilities after the sentence's words in turn, of `mergeLength` letters or more
    /// (three when either word is outside the lexicon or a single letter other than "a" and "i"), not archaic. The letters
    /// typed score the same either way and cancel. A merged word with an apostrophe only when its letters have no form
    /// without. The readings to beat: `previous` (or `shown`) then `word` (or `correction`, with `wordPoints`, its taps), the
    /// space at the space bar, a word outside the lexicon log P("<unk>") + `logOOV`; a correction with its channel from the
    /// taps against keeping the word typed, as a correction is scored (a split's words with their spaces left out; other
    /// words as if typed exactly, which only favours them). The best candidate
    /// (ties: one word before two, higher frequency, then the first form) replaces them when it beats the best reading by
    /// `mergeRatio`, or by `knownPairRatio` for a space typed for nothing or moved when both words are lexicon words (or the
    /// first is a single letter before a lexicon word, for a space typed for nothing), and by `commonPairRatio` for a space
    /// typed for nothing between two common words (`commonPairLength`, `commonPairFrequency`). Nil otherwise, or for keys
    /// without a space bar.
    func merge(context: String, previous: String, points: [(x: Double, y: Double)?], shown: String?,
               space: (x: Double, y: Double), word: String, wordPoints: [(x: Double, y: Double)?], correction: String?,
               keys: [PlacedKey], params p: AutocorrectParams) -> String? {
        guard let first = Typed(previous), let tail = Typed(word), !first.codes.isEmpty, !tail.codes.isEmpty,
              first.bytes.count == first.codes.count, tail.bytes.count == tail.codes.count, p.lmWeight > 0,
              let constants = Constants(p), space.x.isFinite, space.y.isFinite, let layout = layout(for: keys),
              let bar = layout.space else { return nil }
        let likelihoods = layout.decoder.logLikelihoods(x: space.x, y: space.y, keys: layout.keys, pitch: layout.pitch)
        guard likelihoods.count == layout.keys.count, likelihoods[bar].isFinite else { return nil }
        let headKnown = lexicon.contains(previous), tailKnown = lexicon.contains(word), bothKnown = headKnown && tailKnown
        let lone = { (part: String) in part.count == 1 && !Self.singleLetterWords.contains(part) }
        let shortest = !bothKnown || lone(previous) || lone(word) ? 3 : Self.mergeLength
        // Each candidate: its words (form ids), the space tap's part and the margin it needs.
        var candidates: [(ids: [Int], touch: Double, threshold: Double)] = []
        for c in 0 ..< 26 where first.codes.count + tail.codes.count + 1 >= shortest {
            // Only a letter the tap is near: its touch reading at least `mergeTouchFloor` of the space bar's.
            guard let column = layout.columns[c], likelihoods[column].isFinite,
                  likelihoods[column] - likelihoods[bar] >= log(Self.mergeTouchFloor) else { continue }
            let letter = Character(UnicodeScalar(UInt8(ascii: "a") + UInt8(c)))
            guard let node = lexicon.node(ofKey: previous + String(letter) + word) else { continue }
            for id in mergedForms(node) {
                candidates.append(([id], likelihoods[column], log(Self.mergeRatio)))
            }
        }
        let known = log(Self.knownPairRatio)
        // A second word of one letter only after one outside the lexicon ("agai n", not "than k": "k" was more likely "i"
        // mistyped); a first word of one letter before a lexicon word as if both were lexicon words ("d inner").
        let loneFirst = first.codes.count == 1 && tailKnown
        // Two common words of `commonPairLength` letters or more need `commonPairRatio`.
        let commonPair = bothKnown && min(first.codes.count, tail.codes.count) >= Self.commonPairLength
            && [previous, word].allSatisfy { (lexicon.frequency(of: $0) ?? 0) >= Self.commonPairFrequency }
        if first.codes.count + tail.codes.count >= shortest, !(tail.codes.count == 1 && headKnown), constants.insert.isFinite,
           !(bothKnown || loneFirst) || (!Self.keptPairs.contains(previous + " " + word) && !Self.singleLetterWords.contains(previous)),
           let node = lexicon.node(ofKey: previous + word) {
            let threshold = commonPair ? log(Self.commonPairRatio) : bothKnown || loneFirst ? known : log(Self.mergeRatio)
            for id in mergedForms(node) {
                candidates.append(([id], likelihoods[bar] + constants.insert, threshold))
            }
        }
        if constants.transpose.isFinite, first.codes.count > 1, tail.codes.count > 1 {
            func forms(_ key: String) -> [Int] {
                guard let node = lexicon.node(ofKey: key) else { return [] }
                return lexicon.formIDs(ofNode: node).filter { id in
                    !archaicIDs.contains(id) && (key.count > 1 || Self.singleLetterWords.contains(lexicon.form(at: id)))
                }
            }
            var moved: [(String, String)] = []
            if previous.count > 1 { moved.append((String(previous.dropLast()), String(previous.last!) + word)) }
            if word.count > 1 { moved.append((previous + String(word.first!), String(word.dropFirst()))) }
            for (left, right) in moved {
                for a in forms(left) {
                    for b in forms(right) where a != b {
                        candidates.append(([a, b], likelihoods[bar] + constants.transpose, bothKnown ? known : log(Self.mergeRatio)))
                    }
                }
            }
        }
        guard !candidates.isEmpty else { return nil }
        let words = contextWords(context)
        // Each candidate's first word, in one model call.
        let firstIDs = Array(Set(candidates.map { $0.ids[0] })).sorted()
        let firstLogProbs = model.logProbs(context: words, words: firstIDs.map(lexicon.form(at:)))
        guard firstLogProbs.count == firstIDs.count else { return nil }
        let firstLogProb = Dictionary(uniqueKeysWithValues: zip(firstIDs, firstLogProbs))
        // The readings to beat: each way the first word may be read, then each way the second may.
        func modelScore(_ parts: [String], after context: [String]) -> Double {
            var context = context
            var score = 0.0
            for part in parts {
                let isWord = lexicon.contains(part)
                score += p.lmWeight * (model.logProbs(context: context, words: [isWord ? part : Self.unknown]).first ?? -.infinity)
                    + (isWord ? 0 : p.logOOV)
                context.append(part)
            }
            return score
        }
        var heads: [(parts: [String], score: Double)] = [([previous], likelihoods[bar] + modelScore([previous], after: words))]
        if let shown, shown != previous {
            let parts = shown.split(separator: " ").map(String.init)
            heads.append((parts, likelihoods[bar] + readingChannel(first, points: points, reading: shown, layout: layout, params: p,
                                                                   constants: constants)
                + modelScore(parts, after: words)))
        }
        var tails: [(parts: [String], channel: Double)] = [([word], 0)]
        if let correction, correction != word {
            tails.append((correction.split(separator: " ").map(String.init),
                          readingChannel(tail, points: wordPoints, reading: correction, layout: layout, params: p, constants: constants)))
        }
        var keep = -Double.infinity
        for head in heads where head.score.isFinite {
            for reading in tails { keep = max(keep, head.score + reading.channel + modelScore(reading.parts, after: words + head.parts)) }
        }
        guard keep.isFinite else { return nil }
        var best: (ids: [Int], logOdds: Double)?
        for candidate in candidates {
            var logOdds = candidate.touch + p.lmWeight * (firstLogProb[candidate.ids[0]] ?? -.infinity)
            guard logOdds.isFinite, logOdds - keep >= candidate.threshold else { continue }
            if candidate.ids.count > 1 {
                let second = model.logProbs(context: words + [lexicon.form(at: candidate.ids[0])], words: [lexicon.form(at: candidate.ids[1])])
                logOdds += p.lmWeight * (second.first ?? -.infinity)
                guard logOdds.isFinite, logOdds - keep >= candidate.threshold else { continue }
            }
            guard let current = best else {
                best = (candidate.ids, logOdds)
                continue
            }
            if logOdds != current.logOdds ? logOdds > current.logOdds
                : candidate.ids.count != current.ids.count ? candidate.ids.count < current.ids.count
                : candidate.ids.count == 1 && ranks(logOdds, candidate.ids[0], before: (current.ids[0], current.logOdds)) {
                best = (candidate.ids, logOdds)
            }
        }
        return best.map { $0.ids.map(lexicon.form(at:)).joined(separator: " ") }
    }

    /// A merged word's forms: those of its letters, not archaic, and with no apostrophe when one has none (the words were
    /// typed without one: "la ds" is "lands", not "land's").
    private func mergedForms(_ node: Int) -> [Int] {
        let ids = lexicon.formIDs(ofNode: node).filter { !archaicIDs.contains($0) }
        let plain = ids.filter { !lexicon.form(at: $0).contains("'") }
        return plain.isEmpty ? ids : plain
    }

    /// The channel of `reading`, what a commit puts in for the typed word `first`, from `first`'s taps, against keeping
    /// `first` (both with every letter's match): as a correction's channel scores it. Several words with exactly `first`'s
    /// letters are a split with its spaces left out (log `pOmit`, and log `secondOmit` for a third word); 0 (as if typed) for
    /// other words, taps of the wrong count, or one beyond the edit limit.
    private func readingChannel(_ first: Typed, points: [(x: Double, y: Double)?], reading: String, layout: Layout,
                                params p: AutocorrectParams, constants: Constants) -> Double {
        if reading.contains(" ") {
            let spaces = reading.filter { $0 == " " }.count
            guard Self.key(of: reading.replacingOccurrences(of: " ", with: "")) == first.key, constants.omit.isFinite else { return 0 }
            return constants.omit + Double(spaces - 1) * log(Self.secondOmit)
        }
        guard let target = Typed(reading), !target.codes.isEmpty, points.count == first.bytes.count else { return 0 }
        guard target.codes != first.codes else { return 0 }
        let n = first.codes.count
        let edits = limit(n, p)
        guard edits >= 0 else { return 0 }
        let (table, _) = touchTable(typed: first, points: points, layout: layout)
        let kept = Double(n) * constants.match + Self.pairwiseSum((0 ..< n).map { table[$0 * 26 + first.codes[$0]] })
        spareChannel.prepare(typed: first.codes, edits: edits + 1, longest: target.codes.count, table: table,
                             inserted: insertions(table: table, rows: n, layout: layout, constants: constants), spelled: nil,
                             constants: constants)
        let score = target.codes.withUnsafeBufferPointer { spareChannel.score($0) }
        return score.isFinite && kept.isFinite ? score - kept : 0
    }

    // MARK: Retroactive repair

    /// The least posterior odds against keeping a word at which another form is kept as its rival for a retroactive
    /// repair (ARCHITECTURE.md, "Word autocorrect", Retroactive repair): 1 in 1000. The next word must then make it
    /// `retroactiveRatio` times likelier than the word.
    static let retroactiveFloor = log(0.001)
    /// The most rivals kept with a word.
    static let retroactiveLimit = 3
    /// The odds over keeping the word, the next word's evidence included, that a retroactive repair needs: 15 for another
    /// word, and for the word's apostrophe twin (its letters and taps are the word's own) 6, what a commit asks of a twin
    /// (`twinRatio`). Chosen on the benchmark's dev split, where every word meant as typed scored at most 1 to 2.6 and the
    /// repairs 1.8 to 20 (ARCHITECTURE.md, "Word autocorrect", Retroactive repair).
    static let retroactiveRatio = 15.0
    static let retroactiveTwinRatio = 6.0

    /// A lexicon word's rivals among the scored forms (`scored`: channel plus weighted model, against `keep`) that a commit
    /// may put in (`isTarget`): its apostrophe twin, the likelier if several, then the best others at least
    /// `retroactiveFloor`, at most `retroactiveLimit`. None for a word outside the lexicon or a keep without a score.
    private func retroactiveRivals(keep: Double, own: Int?, typedKey: String) -> [RetroactiveCandidate] {
        guard own != nil, keep.isFinite else { return [] }
        let ids = scored.ids, scores = scored.scores
        let twins = Set(lexicon.node(ofKey: typedKey).map(lexicon.formIDs(ofNode:)) ?? [])
        var twin: (id: Int, score: Double, frequency: Int)?
        var others: [(id: Int, score: Double, frequency: Int)] = []
        for index in ids.indices where ids[index] != own && scores[index].isFinite && isTarget(ids[index]) {
            let item = (id: ids[index], score: scores[index], frequency: lexicon.frequency(ofFormAt: ids[index]))
            if twins.contains(item.id) {
                if twin.map({ Self.precedes(item.score, item.frequency, item.id, $0.score, $0.frequency, $0.id) }) ?? true { twin = item }
            } else if item.score - keep >= Self.retroactiveFloor {
                others.append(item)
            }
        }
        others.sort { Self.precedes($0.score, $0.frequency, $0.id, $1.score, $1.frequency, $1.id) }
        var rivals = twin.map { [RetroactiveCandidate(form: lexicon.form(at: $0.id), logOdds: $0.score - keep, isTwin: true)] } ?? []
        for item in others where rivals.count < Self.retroactiveLimit {
            rivals.append(RetroactiveCandidate(form: lexicon.form(at: item.id), logOdds: item.score - keep, isTwin: false))
        }
        return rivals
    }

    /// From the analysis `predictions` or `review` made of the same inputs (the commit key's), else from a review now.
    func retroactiveRivals(context: String, word: String, points: [(x: Double, y: Double)?], keys: [PlacedKey],
                           params: AutocorrectParams) -> [RetroactiveCandidate] {
        let key = WordCacheKey(context: context, word: word, points: points, keys: keys, params: params)
        if let last = lastRivals, last.key == key { return last.rivals }
        lastWordAnalysis = nil
        _ = review(context: context, word: word, points: points, keys: keys, params: params, limit: 0)
        if let last = lastRivals, last.key == key { return last.rivals }
        return []
    }

    func retroactive(context: String, word: String, rivals: [RetroactiveCandidate], next: String,
                     params p: AutocorrectParams) -> RetroactiveCandidate? {
        guard !rivals.isEmpty, p.lmWeight > 0, p.lmWeight.isFinite, lexicon.contains(word), Typed(next) != nil,
              !next.isEmpty, lexicon.contains(next) else { return nil }
        let words = contextWords(context)
        guard let kept = model.logProbs(context: words + [word], words: [next]).first, kept.isFinite else { return nil }
        // Each rival is held to its own margin first; of those over it, the likeliest wins (ties: the first).
        var best: (rival: RetroactiveCandidate, odds: Double)?
        for rival in rivals where rival.logOdds.isFinite && lexicon.contains(rival.form) {
            let needed = log(rival.isTwin ? Self.retroactiveTwinRatio : Self.retroactiveRatio)
            // log P(next | the words, rival) is at most 0: a rival that could not reach the margin even then costs no model call.
            guard rival.logOdds - p.lmWeight * kept >= needed else { continue }
            guard let read = model.logProbs(context: words + [rival.form], words: [next]).first, read.isFinite else { continue }
            let odds = rival.logOdds + p.lmWeight * (read - kept)
            if odds >= needed, best.map({ odds > $0.odds }) ?? true { best = (rival, odds) }
        }
        return best?.rival
    }

    // MARK: Next letters

    /// The last `nextLetterLogProbs` result, by sentence words and prefix: one read per word so far.
    private var nextLetters: (words: [String], prefix: String, logProbs: [Double]?)?

    /// The next character's distribution from the lexicon forms that continue `prefix` (`WordCorrecting.nextLetterLogProbs`):
    /// each letter's column is the log of the summed model probabilities (the completions' read-out) of the forms
    /// starting with `prefix` and that letter (a range of form ids), the space's the probability of `prefix` itself as a
    /// form; normalized over the 27 columns.
    func nextLetterLogProbs(context: String, prefix: String) -> [Double]? {
        guard prefix.utf8.allSatisfy({ (UInt8(ascii: "a") ... UInt8(ascii: "z")).contains($0) || $0 == Self.apostrophe }) else {
            return nil
        }
        let words = contextWords(context)
        if let cached = nextLetters, cached.words == words, cached.prefix == prefix { return cached.logProbs }
        readOut(words)
        var result: [Double]?
        if completion.formCount == lexicon.formCount {
            var columns = [Double](repeating: -.infinity, count: TapDecoder.outputCount)
            for c in 0 ..< 26 {
                columns[c] = logSumExp(lexicon.formRange(prefix: prefix + String(UnicodeScalar(UInt8(ascii: "a") + UInt8(c)))))
            }
            if !prefix.isEmpty, let own = lexicon.formID(of: prefix) { columns[26] = completion[own] }
            let total = Self.logSumExp(columns)
            if total.isFinite { result = columns.map { $0 - total } }
        }
        nextLetters = (words, prefix, result)
        return result
    }

    /// log Σ exp of the read-out's log probabilities of `forms` (a word's start reads every form), read in place in one
    /// pass: the sum is kept against the largest value so far and rescaled when a larger one comes.
    private func logSumExp(_ forms: Range<Int>) -> Double {
        var top = -Double.infinity
        var sum = 0.0
        completion.forEach(in: forms) { _, logProb in
            if logProb > top {
                sum = top.isFinite ? sum * exp(top - logProb) + 1 : 1
                top = logProb
            } else if top.isFinite {
                sum += exp(logProb - top)
            }
        }
        return top.isFinite ? top + log(sum) : top
    }

    private static func logSumExp(_ values: [Double]) -> Double {
        guard let top = values.max(), top.isFinite else { return values.max() ?? -.infinity }
        return top + log(values.reduce(0) { $0 + exp($1 - top) })
    }

    func spaceTapMayBeLetter(x: Double, y: Double, keys: [PlacedKey]) -> Bool {
        guard x.isFinite, y.isFinite, let layout = layout(for: keys), let bar = layout.space else { return false }
        let likelihoods = layout.decoder.logLikelihoods(x: x, y: y, keys: layout.keys, pitch: layout.pitch)
        guard likelihoods.count == layout.keys.count, likelihoods[bar].isFinite else { return false }
        return layout.columns.contains { column in
            column.map { likelihoods[$0] - likelihoods[bar] >= log(Self.mergeTouchFloor) } ?? false
        }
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
        let words = contextWords(context)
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
        let logProbs = model.logProbs(context: contextWords(context), words: [word, correction])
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
        return spellingMatches(from: candidates, words: contextWords(context), limit: limit)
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
        let words = contextWords(context)
        let own = lexicon.formID(of: word)
        guard n >= params.minLength, n > 0, let constants = Constants(params),
              let search = search(typed, points: points, keys: keys, params: params, known: own != nil, constants: constants)
        else { return [] }
        let keep = keepScore(typed, word: word, own: own, search: search, words: words, params: params, constants: constants)
        guard scoreForms(search, words: words, params: params, bar: nil) else { return [] }
        let ids = scored.ids, scores = scored.scores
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
        nextLetters = nil
        completionContext = nil
        completion.removeAll()
        completionUnknownLogProb = nil
        lastWordAnalysis = nil
        keyMatches = KeyMatches()
        channel.release()
        spareMatches = KeyMatches()
        spareChannel.release()
        lastRivals = nil
        scored = Scored()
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
    /// ends a sentence. With `abbreviations`, a "." between two digits ("3.5", "v2.0") or after an abbreviation
    /// (`abbreviations`: "dr.", "e.g.") does not; without, every "." does, as in the reference.
    static func sentenceWords(_ text: String, abbreviations: Bool = true) -> [String] {
        let bytes = Array(text.utf8)
        let start = abbreviations ? sentenceStart(bytes) : bytes.lastIndex(of: UInt8(ascii: ".")).map { $0 + 1 } ?? 0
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

    /// The words this corrector's word model sees of `context` (`sentenceWords`): with the guards' `abbreviationPeriods`,
    /// a decimal's or an abbreviation's "." ends no sentence; with the reference's guards, every "." does, bit for bit.
    func contextWords(_ context: String) -> [String] {
        Self.sentenceWords(context, abbreviations: guards.abbreviationPeriods)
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
        /// Each typed letter's tap log likelihood as the space bar (−∞ without a tap or a space bar).
        let space: [Double]
        let channel: Channel?
        /// Every letter's tap is within `AutocorrectGuards.crispReach` letter pitches of its key's centre (letters
        /// without a tap aside, at least one with one).
        let crisp: Bool
        let layout: Layout
        /// The motor insertion terms (empty without a candidate), the channel's edit limit, and whether the channel is the
        /// refinements' built-in spelling channel.
        var inserted: [Double] = []
        var edits = 0
        var builtIn = false
    }

    private func search(_ typed: Typed, points: [(x: Double, y: Double)?], keys: [PlacedKey], params p: AutocorrectParams,
                        known: Bool, constants: Constants) -> Search? {
        let n = typed.codes.count
        let limit = limit(n, p)
        guard limit >= 0 else { return nil }
        let candidates = candidateKeys(within: limit, of: typed.codes)
        guard !candidates.isEmpty, let layout = layout(for: keys) else { return nil }
        return buildSearch(typed, candidates: candidates, points: points, layout: layout, edits: limit, known: known,
                           constants: constants)
    }

    /// The lexicon's keys within `limit` of `codes`, into the corrector's reused buffers (`keyMatches`).
    private func candidateKeys(within limit: Int, of codes: [Int]) -> KeyMatches {
        lexicon.keys(within: limit, of: codes, into: &keyMatches)
        return keyMatches
    }

    private func buildSearch(_ typed: Typed, candidates: KeyMatches,
                             points: [(x: Double, y: Double)?], layout: Layout, edits limit: Int, known: Bool,
                             constants: Constants) -> Search {
        let n = typed.codes.count
        let (table, space) = touchTable(typed: typed, points: points, layout: layout)
        let crisp = isCrisp(typed, points: points, layout: layout)
        // No candidate to score (the usual run with a space left out): no insertion or spelling terms, no channel.
        guard !candidates.isEmpty else {
            return Search(candidates: candidates, table: table, space: space, channel: nil, crisp: crisp, layout: layout)
        }
        let inserted = insertions(table: table, rows: n, layout: layout, constants: constants)
        var spelled: SpellingTerms?
        if let spelling, let logWeight = constants.logSpelling {
            spelled = spellingTerms(typed: typed.codes, table: table, inserted: inserted, tables: spelling, logWeight: logWeight,
                                    constants: constants)
        } else if let builtIn = refinements.spelling, usesBuiltInSpelling(typed, known: known) {
            // The built-in channel, for a word outside the lexicon only, when the bundle has no tables of its own.
            spelled = spellingTerms(typed: typed.codes, table: table, inserted: inserted, tables: builtIn,
                                    logWeight: log(refinements.spellingWeight), constants: constants)
        }
        channel.prepare(typed: typed.codes, edits: limit + 1, longest: candidates.longest, table: table, inserted: inserted,
                        spelled: spelled, constants: constants)
        return Search(candidates: candidates, table: table, space: space, channel: channel, crisp: crisp, layout: layout,
                      inserted: inserted, edits: limit + 1, builtIn: spelled != nil && spelling == nil)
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

    /// Scored forms: each form's id, score and key's node, the channel part of its score, and the least log odds
    /// against keeping the word it needs to replace it besides the margin (−∞ but for the refinements' extra candidates).
    /// The corrector keeps one (`scored`), refilled word to word in storage that only grows.
    private struct Scored {
        private(set) var ids: [Int] = []
        var scores: [Double] = []
        private(set) var nodes: [Int] = []
        var channels: [Double] = []
        private(set) var floors: [Double] = []
        /// The form's channel from the taps alone: its channel as scored, before a grapheme rewrite raised it; −∞ for a
        /// grapheme rewrite's extra candidate, which the taps never reached (`splitRival`).
        private(set) var motors: [Double] = []

        var isEmpty: Bool { ids.isEmpty }

        mutating func clear() {
            ids.removeAll(keepingCapacity: true)
            scores.removeAll(keepingCapacity: true)
            nodes.removeAll(keepingCapacity: true)
            channels.removeAll(keepingCapacity: true)
            floors.removeAll(keepingCapacity: true)
            motors.removeAll(keepingCapacity: true)
        }

        mutating func append(_ id: Int, _ score: Double, node: Int, channel: Double, floor: Double = -.infinity,
                             motor: Double? = nil) {
            ids.append(id)
            scores.append(score)
            nodes.append(node)
            channels.append(channel)
            floors.append(floor)
            motors.append(motor ?? channel)
        }
    }

    /// Scores into `scored` every form of the candidates with a finite channel (that reaches `bar`, when given):
    /// channel + `lmWeight` × its model log probability given `words`. False, `scored` empty, when there is none or the
    /// model fails.
    private func scoreForms(_ search: Search, words: [String], params p: AutocorrectParams, bar: Double?) -> Bool {
        scored.clear()
        guard let channel = search.channel else { return false }
        let archaic = archaicIDs
        forEachChannelScore(search, channel: channel, bar: bar) { node, score in
            lexicon.forEachFormID(ofNode: node) { id in
                guard !archaic.contains(id) else { return }
                scored.append(id, score, node: node, channel: score)
            }
        }
        guard !scored.isEmpty else { return false }
        let logProbs = model.logProbs(context: words, words: scored.ids.map(lexicon.form(at:)))
        guard logProbs.count == scored.ids.count else {
            scored.clear()
            return false
        }
        for index in scored.ids.indices { scored.scores[index] += p.lmWeight * logProbs[index] }
        return true
    }

    /// Same as `scoreForms`, reading each candidate form's model log probability directly from
    /// `completion[id]` without allocating `String`s or binary-searching `formID(of:)`.
    private func scoreFormsFromReadOut(_ search: Search, params p: AutocorrectParams, bar: Double?) -> Bool {
        scored.clear()
        guard completion.formCount == lexicon.formCount, let channel = search.channel else { return false }
        let archaic = archaicIDs
        forEachChannelScore(search, channel: channel, bar: bar) { node, score in
            lexicon.forEachFormID(ofNode: node) { id in
                guard !archaic.contains(id) else { return }
                scored.append(id, score + p.lmWeight * completion[id], node: node, channel: score)
            }
        }
        return !scored.isEmpty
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
        /// Per letter, the centre x of its key when that key is in the bottom letter row above the space bar (its centre
        /// within the space bar's width): a space bar tap that slipped up lands on it (`slipSpace`). Nil otherwise.
        let aboveSpace: [Double?]
        /// The space bar's top edge (nil without a space bar).
        let spaceTop: Double?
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
        // The bottom letter row's keys over the space bar.
        let space = keys.firstIndex { $0.action == .space }
        var aboveSpace = [Double?](repeating: nil, count: 26)
        if let space, let bottom = letters.map({ keys[$0].frame.y + keys[$0].frame.height }).max() {
            let bar = keys[space].frame
            for index in letters where abs(keys[index].frame.y + keys[index].frame.height - bottom) < 1
                && keys[index].frame.midX > bar.x && keys[index].frame.midX < bar.x + bar.width && bottom <= bar.y {
                aboveSpace[keys[index].action.letterIndex!] = keys[index].frame.midX
            }
        }
        let layout = Layout(keys: keys, columns: columns, logArea: log(area), slip: slip,
                            decoder: TapDecoder(touch: touch, rule: TapDecoder.Rule(centre: 1, margin: 1, maxSurprise: nil)),
                            pitch: pitch, space: space, aboveSpace: aboveSpace, spaceTop: space.map { keys[$0].frame.y })
        self.layout = layout
        return layout
    }

    /// (letters × 26): each typed letter's tap log likelihood at each letter key; a letter without a tap
    /// scores 0 at its own letter and −∞ elsewhere. With it, each typed letter's tap log likelihood as the space bar
    /// (−∞ for a letter without a tap): the touch model's at the space bar, mixed for a letter on a key above the space bar
    /// with the slip of a tap aimed at the space bar onto that key (`slipSpace`).
    private func touchTable(typed: Typed, points: [(x: Double, y: Double)?], layout: Layout) -> (table: [Double], space: [Double]) {
        var table = [Double](repeating: -.infinity, count: typed.codes.count * 26)
        var space = [Double](repeating: -.infinity, count: typed.codes.count)
        var row = 0
        for (byte, point) in zip(typed.bytes, points) where byte != Self.apostrophe {
            if let point, point.x.isFinite, point.y.isFinite {
                let likelihoods = layout.decoder.logLikelihoods(x: point.x, y: point.y, keys: layout.keys, pitch: layout.pitch)
                if likelihoods.count == layout.keys.count {
                    for c in 0 ..< 26 { if let column = layout.columns[c] { table[row * 26 + c] = likelihoods[column] } }
                    if let bar = layout.space {
                        space[row] = likelihoods[bar]
                        if let midX = layout.aboveSpace[typed.codes[row]], let top = layout.spaceTop {
                            space[row] = TapDecoder.logAddExp(space[row], log(Self.slipSpace)
                                + slipLogDensity(dx: point.x - midX, dy: point.y - top, pitch: layout.pitch))
                        }
                    }
                }
            } else {
                table[row * 26 + typed.codes[row]] = 0
            }
            row += 1
        }
        return (table, space)
    }

    /// The log density (per square point) of a tap aimed at the space bar that slipped up onto the key above it, at (dx, dy)
    /// from the point where that key's centre line meets the space bar's top edge: the touch model's main Gaussian there
    /// (sd `sigma` and `sigma` × `ratio` letter pitches), without its tail, so it falls away up the key.
    private func slipLogDensity(dx: Double, dy: Double, pitch: Double) -> Double {
        let sx = touch.sigma * pitch, sy = touch.sigma * touch.ratio * pitch
        guard sx > 0, sy > 0 else { return -.infinity }
        return -0.5 * (dx / sx) * (dx / sx) - 0.5 * (dy / sy) * (dy / sy) - log(2 * Double.pi * sx * sy)
    }

    /// How often a tap aimed at the space bar slips up onto the bottom-row letter above it (ARCHITECTURE.md, "Word
    /// autocorrect", Missed spaces): the touch model alone puts a tap in the middle of "b" about e^-9 as likely the space bar
    /// as the letter, so "thanksbagain" stayed. Chosen on the benchmark's development cases and the evaluation of spaces.
    static let slipSpace = 0.3
    /// The odds a split taking a letter's tap for the space bar needs against the best split keeping every letter typed: 20.
    /// The touch model cannot tell a letter tapped in its middle meant from one slipped onto, so the letter typed is kept
    /// unless the word model is sure: on bundle b34 "dead socall" became "so all" (the model 35 times likelier) and "oven
    /// oncan" "on an".
    static let slipOverLetters = 20.0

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
        let tables: ObjectIdentifier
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
        if spellingConstants.map({ $0.tables != ObjectIdentifier(tables) || $0.logWeight != w || $0.match != m
            || $0.omit != constants.omit || $0.transpose != constants.transpose }) ?? true {
            let twice = w + 2 * m
            spellingConstants = SpellingConstants(
                tables: ObjectIdentifier(tables), logWeight: w, match: m, omit: constants.omit, transpose: constants.transpose,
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
/// freed by `deallocate` (its owner's). A trivial type's memory may be written by assignment uninitialized; the fills
/// initialize it.
private struct Scratch<Element: BitwiseCopyable> {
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
            if let source = values.baseAddress { base.initialize(from: source, count: values.count) }
        }
    }

    mutating func fill(repeating value: Element, count: Int) {
        reserve(count).initialize(repeating: value, count: count)
    }

    func deallocate() { pointer?.deallocate() }
}
