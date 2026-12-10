import Foundation

/// The false-positive guards (ARCHITECTURE.md, "Word autocorrect", False-positive guards and Intent guards): what the
/// corrector keeps that the reference would change, and what a commit keeps as typed, offering the change.
enum CorrectionGuardsTests {
    static var tests: [TestCase] {
        [
            ("referenceGuardsAreTheReferencesChoice", testReferenceGuardsAreTheReferencesChoice),
            ("aLexiconWordIsNoEasierToReplaceThanTheSameLettersOutsideIt",
             testALexiconWordIsNoEasierToReplaceThanTheSameLettersOutsideIt),
            ("crispTapsAreNotReadAsSlips", testCrispTapsAreNotReadAsSlips),
            ("crispTapsStillAllowSpellingEdits", testCrispTapsStillAllowSpellingEdits),
            ("aKnifeEdgeBetweenTwoWordsKeepsTheWordAndOffersBoth", testAKnifeEdgeBetweenTwoWordsKeepsTheWordAndOffersBoth),
            ("aWordAfterAWordOutsideTheLexiconNeedsMoreEvidence", testAWordAfterAWordOutsideTheLexiconNeedsMoreEvidence),
            ("guardsHoldWhileTypingAsAtTheCommit", testGuardsHoldWhileTypingAsAtTheCommit),
            ("reviewDoesNotDependOnWhatIsCached", testReviewDoesNotDependOnWhatIsCached),
            ("decimalsAndAbbreviationsDoNotEndASentence", testDecimalsAndAbbreviationsDoNotEndASentence),
            ("anAcronymIsKeptWithTheCorrectionOffered", testAnAcronymIsKeptWithTheCorrectionOffered),
            ("innerCapitalsAreKept", testInnerCapitalsAreKept),
            ("aCapitalTypedWithinASentenceIsKept", testACapitalTypedWithinASentenceIsKept),
            ("aStretchedWordIsKept", testAStretchedWordIsKept),
            ("profanityIsNeverPutInForAnotherWord", testProfanityIsNeverPutInForAnotherWord),
            ("aWordAlreadyInTheFieldIsKept", testAWordAlreadyInTheFieldIsKept),
            ("anApostropheIsPutBackWhateverTheHold", testAnApostropheIsPutBackWhateverTheHold),
            ("theTypingStripHoldsAsTheCommitDoes", testTheTypingStripHoldsAsTheCommitDoes),
            ("aMergeNeedsBothWordsTypedAsLetters", testAMergeNeedsBothWordsTypedAsLetters),
        ]
    }

    // MARK: Support

    typealias Core = AutocorrectCoreTests
    static let keys = Core.keys

    /// Every guard off but `change`'s.
    static func guards(_ change: (inout AutocorrectGuards) -> Void) -> AutocorrectGuards {
        var guards = AutocorrectGuards.reference
        change(&guards)
        return guards
    }

    static func corrector(_ entries: [(String, Int)], _ probs: [String: Double], unknown: Double = 1e-3,
                          guards: AutocorrectGuards) -> Autocorrector {
        Autocorrector(lexicon: Core.lexicon(entries), model: Core.FakeModel(probs, unknown: unknown), touch: Core.touch,
                      guards: guards)
    }

    /// A known word may be replaced (by odds of 10, as the bundle's preset).
    static let knownTen = Core.params { $0.marginKnown = 10 }

    /// Taps `fraction` of a letter pitch from each key's centre, to the right.
    static func taps(_ word: String, offset fraction: Double) -> [(x: Double, y: Double)?] {
        let pitch = KeyboardLayout.letterPitch(in: keys) ?? 0
        return Core.centreTaps(word).map { $0.map { (x: $0.x + fraction * pitch, y: $0.y) } }
    }

    static func review(_ corrector: Autocorrector, _ context: String, _ word: String,
                       _ points: [(x: Double, y: Double)?]? = nil, params: AutocorrectParams = .standard) -> WordReview {
        corrector.forgetContext()
        return corrector.review(context: context, word: word, points: points ?? Core.centreTaps(word), keys: keys, params: params,
                                limit: 3)
    }

    /// An owned word typed after a space, each letter with a point; after `previous` and a space tapped at `space` when
    /// given.
    static func record(_ word: String, after previous: String? = nil, space: TapPoint? = TapPoint(x: 150, y: 170)) -> WordTapRecord {
        var record = WordTapRecord()
        record.startOwned(after: " ")
        if let previous {
            for letter in previous { record.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
            record.edited(deleted: 0, inserted: " ")
            record.noteSpace(at: space)
        }
        for letter in word { record.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
        return record
    }

    static func setup(_ corrector: WordCorrecting) -> AutocorrectSetup {
        AutocorrectSetup(corrector: corrector, keys: AutocorrectRig.keys, params: .standard, secureTextEntry: false)
    }

    /// The commit of `word` typed after `before`.
    static func commit(_ corrector: WordCorrecting, _ before: String, _ word: String, allCapitals: Bool = false,
                       autocapitalization: AutocapitalizationMode = .sentences) -> WordAutocorrect.Review? {
        WordAutocorrect.review(before: before + word, record: record(word), reverted: [], allCapitals: allCapitals,
                               autocapitalization: autocapitalization, setup: setup(corrector))
    }

    // MARK: The corrector

    /// With every guard off the corrector is the reference's port, and the keyboard's loader turns them on.
    private static func testReferenceGuardsAreTheReferencesChoice() {
        TestSupport.expectEqual(Autocorrector(lexicon: Core.lexicon([("the", 1)]), model: Core.FakeModel([:])).guards, .reference)
        let reference = AutocorrectGuards.reference
        TestSupport.expect(!reference.monotoneKeep && reference.crispReach == 0 && reference.crispMargin == 1
                           && reference.rivalMargin == 1 && reference.unknownRivalMargin == 1
                           && reference.rivalModelLead == .infinity && reference.oovRunMargin == 1, "\(reference)")
        // The same choices as a corrector built without guards, on the brute-force contract's random cases.
        var random = SplitMix64(seed: 41)
        let alphabet = Array("aeinst")
        let entries = Core.referenceEntries(alphabet, &random)
        let probs = Dictionary(uniqueKeysWithValues: entries.keys.map { ($0, Double(entries[$0]!) / 1000) })
        let plain = Autocorrector(lexicon: Core.lexicon(entries.map { ($0.key, $0.value) }), model: Core.FakeModel(probs),
                                  touch: Core.touch)
        let guarded = corrector(entries.map { ($0.key, $0.value) }, probs, guards: .reference)
        for _ in 0 ..< 200 {
            let word = Core.randomWord(alphabet, 2 ... 6, &random)
            let points = word.map { Core.sample($0, sigma: 0.4, &random) }.map { Optional($0) }
            TestSupport.expectEqual(guarded.correct(context: "", word: word, points: points, keys: keys, params: knownTen),
                                    plain.correct(context: "", word: word, points: points, keys: keys, params: knownTen))
        }
    }

    /// Monotone keep: keeping a lexicon word the model finds rarer than "<unk>" plus `logOOV` scores as keeping the same
    /// letters outside the lexicon would, so a valid rare word is never easier to replace than gibberish.
    private static func testALexiconWordIsNoEasierToReplaceThanTheSameLettersOutsideIt() {
        let probs: [String: Double] = ["sonder": 1e-12, "wonder": 1e-3]
        let floor = Core.params { $0.marginKnown = 3; $0.logOOV = log(1e-3) }
        func odds(_ known: Bool, _ guards: AutocorrectGuards) -> Double {
            let entries: [(String, Int)] = known ? [("sonder", 10), ("wonder", 200)] : [("wonder", 200)]
            let corrector = corrector(entries, probs, guards: guards)
            return corrector.alternatives(context: "the ", word: "sonder", points: Core.centreTaps("sonder"), keys: keys,
                                          params: floor, floor: -.infinity).first { $0.form == "wonder" }?.logOdds ?? .nan
        }
        let monotone = guards { $0.monotoneKeep = true }
        // The reference: the rare lexicon word is the easier one to replace.
        TestSupport.expect(odds(true, .reference) > odds(false, .reference), "reference \(odds(true, .reference))")
        TestSupport.expect(odds(true, monotone) <= odds(false, monotone), "monotone \(odds(true, monotone)) \(odds(false, monotone))")
        TestSupport.expectEqual(odds(false, monotone), odds(false, .reference))
        // So the rare word is kept where the reference changed it.
        let rare = corrector([("sonder", 10), ("wonder", 200)], probs, guards: .reference)
        TestSupport.expectEqual(Core.correct(rare, "the ", "sonder", nil, floor), "wonder")
        let kept = corrector([("sonder", 10), ("wonder", 200)], probs, guards: monotone)
        TestSupport.expectEqual(Core.correct(kept, "the ", "sonder", nil, floor), "sonder")
        TestSupport.expectEqual(review(kept, "the ", "sonder", params: floor).correction, "sonder")
        // A common lexicon word scores as before: its own probability is above the floor.
        let common = corrector([("sonder", 10), ("wonder", 200)], ["sonder": 0.2, "wonder": 1e-3], guards: monotone)
        let plain = corrector([("sonder", 10), ("wonder", 200)], ["sonder": 0.2, "wonder": 1e-3], guards: .reference)
        TestSupport.expectEqual(review(common, "the ", "sonder", params: floor), review(plain, "the ", "sonder", params: floor))
    }

    /// Crisp taps: every tap within `crispReach` of its key's centre is no slip onto a neighbour, so a correction that reads
    /// one so (a neighbour's letter, a letter typed in that repeats none beside it) needs `crispMargin` more.
    private static func testCrispTapsAreNotReadAsSlips() {
        let entries: [(String, Int)] = [("tine", 50), ("time", 250), ("code", 200)]
        let probs: [String: Double] = ["tine": 1e-9, "time": 0.05, "code": 0.05]
        let crisp = guards { $0.crispReach = 0.25; $0.crispMargin = 1e9 }
        let reference = corrector(entries, probs, guards: .reference)
        let guarded = corrector(entries, probs, guards: crisp)
        // A known word with a neighbour's letter ("n" for "m").
        TestSupport.expectEqual(Core.correct(reference, "a ", "tine", nil, knownTen), "time")
        TestSupport.expectEqual(Core.correct(guarded, "a ", "tine", nil, knownTen), "tine")
        // Offered all the same.
        TestSupport.expectEqual(review(guarded, "a ", "tine", params: knownTen).suggestions, ["time"])
        // Taps off the centre (0.3 of a pitch) may be slips.
        TestSupport.expectEqual(Core.correct(guarded, "a ", "tine", taps("tine", offset: 0.3), knownTen), "time")
        // A word outside the lexicon with a letter typed in beside the next one ("x" by "c").
        TestSupport.expectEqual(Core.correct(reference, "try ", "xcode"), "code")
        TestSupport.expectEqual(Core.correct(guarded, "try ", "xcode"), "xcode")
        TestSupport.expectEqual(review(guarded, "try ", "xcode").correction, "xcode")
        TestSupport.expectEqual(guarded.predictions(context: "try ", word: "xcode", points: Core.centreTaps("xcode"), keys: keys,
                                                    params: .standard, limit: 3).correction, nil)
    }

    /// Crisp taps leave spelling's edits alone: two letters swapped, a letter left out, a letter doubled.
    private static func testCrispTapsStillAllowSpellingEdits() {
        let entries: [(String, Int)] = [("time", 250), ("little", 200)]
        let probs: [String: Double] = ["time": 0.05, "little": 0.05]
        let guarded = corrector(entries, probs, guards: guards { $0.crispReach = 0.25; $0.crispMargin = 1e9 })
        TestSupport.expectEqual(Core.correct(guarded, "a ", "tiem"), "time")
        TestSupport.expectEqual(Core.correct(guarded, "a ", "tme"), "time")
        TestSupport.expectEqual(Core.correct(guarded, "a ", "timme"), "time")
        TestSupport.expectEqual(Core.correct(guarded, "a ", "litle"), "little")
    }

    /// Runner-up separation: a correction needs `rivalMargin` over the best form of another key, or the word stays as typed
    /// with both offered.
    private static func testAKnifeEdgeBetweenTwoWordsKeepsTheWordAndOffersBoth() {
        // "f" lies halfway between "d" and "g": the channel cannot tell "bad" from "bag", the model barely can.
        let entries: [(String, Int)] = [("bad", 100), ("bag", 100)]
        let near: [String: Double] = ["bad": 0.010, "bag": 0.012]
        let rival = guards { $0.rivalMargin = 2 }
        TestSupport.expectEqual(Core.correct(corrector(entries, near, guards: .reference), "a ", "baf"), "bag")
        let guarded = corrector(entries, near, guards: rival)
        TestSupport.expectEqual(Core.correct(guarded, "a ", "baf"), "baf")
        let kept = review(guarded, "a ", "baf")
        TestSupport.expectEqual(kept.correction, "baf")
        TestSupport.expectEqual(kept.suggestions, ["bag", "bad"])
        // A clear winner is still made.
        let clear = corrector(entries, ["bad": 0.002, "bag": 0.02], guards: rival)
        TestSupport.expectEqual(Core.correct(clear, "a ", "baf"), "bag")
    }

    /// Consecutive words outside the lexicon: after one, a correction of another needs `oovRunMargin` more.
    private static func testAWordAfterAWordOutsideTheLexiconNeedsMoreEvidence() {
        let entries: [(String, Int)] = [("bag", 100), ("my", 200)]
        let probs: [String: Double] = ["bag": 0.01, "my": 0.1]
        let guarded = corrector(entries, probs, guards: guards { $0.oovRunMargin = 1e6 })
        TestSupport.expectEqual(Core.correct(guarded, "my ", "bsg"), "bag")
        TestSupport.expectEqual(Core.correct(guarded, "zorp ", "bsg"), "bsg")
        // A chat word is no foreign word.
        TestSupport.expectEqual(Core.correct(guarded, "lol ", "bsg"), "bag")
        TestSupport.expectEqual(Core.correct(corrector(entries, probs, guards: .reference), "zorp ", "bsg"), "bag")
    }

    /// `predictions`' pending correction is the commit's, guards included.
    private static func testGuardsHoldWhileTypingAsAtTheCommit() {
        let entries: [(String, Int)] = [("bad", 100), ("bag", 100), ("tine", 50), ("time", 250)]
        let probs: [String: Double] = ["bad": 0.010, "bag": 0.012, "tine": 1e-9, "time": 0.05]
        let all = AutocorrectGuards(monotoneKeep: true, crispReach: 0.25, crispMargin: 1e9, rivalMargin: 2, unknownRivalMargin: 1,
                                    rivalModelLead: .infinity, oovRunMargin: 1e6)
        let guarded = corrector(entries, probs, guards: all)
        for (context, word, params) in [("a ", "baf", AutocorrectParams.standard), ("a ", "tine", knownTen), ("zorp ", "bsg", .standard)] {
            let points = Core.centreTaps(word)
            let typing = guarded.predictions(context: context, word: word, points: points, keys: keys, params: params, limit: 3)
            guarded.forgetContext()
            let committed = guarded.review(context: context, word: word, points: points, keys: keys, params: params, limit: 3)
            TestSupport.expectEqual(typing.correction ?? word, committed.correction)
            TestSupport.expectEqual(committed.correction, word)
        }
    }

    /// The commit's review scores every form the same way whether or not the context's read-out or the word's analysis is
    /// cached: right after the word was typed, after another word in the same context, or cold.
    private static func testReviewDoesNotDependOnWhatIsCached() {
        let lexicon = Core.fixtureLexicon
        for name in ["lstm", "ngram", "unigram"] {
            let corrector = Autocorrector(lexicon: lexicon, model: Core.fixtureModel(name), touch: Core.fixtureTouch,
                                          guards: .standard)
            for fixture in AutocorrectFixtures.corrections.prefix(60) where fixture.model == name {
                let p = Core.fixtureParams(fixture.params)
                let points: [(x: Double, y: Double)?] = zip(fixture.xs, fixture.ys).map { x, y in x.flatMap { x in y.map { (x, $0) } } }
                func review() -> WordReview {
                    corrector.review(context: fixture.context, word: fixture.typed, points: points, keys: Core.fixtureKeys,
                                     params: p, limit: 3)
                }
                corrector.forgetContext()
                let cold = review()
                corrector.forgetContext()
                _ = corrector.predictions(context: fixture.context, word: "the", points: Core.centreTaps("the"),
                                          keys: Core.fixtureKeys, params: p, limit: 3)
                let other = review()
                corrector.forgetContext()
                _ = corrector.predictions(context: fixture.context, word: fixture.typed, points: points, keys: Core.fixtureKeys,
                                          params: p, limit: 3)
                let warm = review()
                TestSupport.expect(cold == other && cold == warm, "\(name) \(fixture.typed): \(cold) \(other) \(warm)")
            }
        }
    }

    /// The word model's sentence goes on past a decimal point and an abbreviation's period.
    private static func testDecimalsAndAbbreviationsDoNotEndASentence() {
        TestSupport.expectEqual(Autocorrector.sentenceWords("it costs 0.0 more"), ["it", "costs", "more"])
        TestSupport.expectEqual(Autocorrector.sentenceWords("it costs 3.5 more"), ["it", "costs", "more"])
        TestSupport.expectEqual(Autocorrector.sentenceWords("update to v0.0 now"), ["update", "to", "v", "now"])
        TestSupport.expectEqual(Autocorrector.sentenceWords("i saw dr. smith"), ["i", "saw", "dr", "smith"])
        TestSupport.expectEqual(Autocorrector.sentenceWords("fruit e.g. apples"), ["fruit", "e", "g", "apples"])
        TestSupport.expectEqual(Autocorrector.sentenceWords("cats vs. dogs i.e. pets"), ["cats", "vs", "dogs", "i", "e", "pets"])
        TestSupport.expectEqual(Autocorrector.sentenceWords("all done. mr. and mrs. jones"), ["mr", "and", "mrs", "jones"])
        // A sentence's end still ends it: after a word, a number, or at the end.
        TestSupport.expectEqual(Autocorrector.sentenceWords("it is 0. then"), ["then"])
        TestSupport.expectEqual(Autocorrector.sentenceWords("we left. "), [])
        TestSupport.expectEqual(Autocorrector.sentenceWords("x.0 y"), ["y"])
        // So a word after an abbreviation is no sentence's start.
        TestSupport.expectEqual(WordAutocorrect.fixedCorrection("lets", context: "ask dr. "), nil)
        TestSupport.expectEqual(WordAutocorrect.fixedCorrection("lets", context: "done. "), "let's")
    }

    // MARK: The commit

    /// All capitals of two letters or more without Caps Lock: the acronym stays, the correction is offered. Under Caps Lock,
    /// or in a field of capitals, capitals say nothing.
    private static func testAnAcronymIsKeptWithTheCorrectionOffered() {
        let corrector = FakeCorrector(["api": "apt", "sql": "sol"])
        let kept = commit(corrector, "check the ", "API")
        TestSupport.expectEqual(kept?.correction, nil)
        TestSupport.expectEqual(kept?.choices, ["API", "APT"])
        TestSupport.expectEqual(commit(corrector, "", "SQL")?.correction, nil)
        TestSupport.expectEqual(commit(corrector, "check the ", "API", allCapitals: true)?.correction?.replacement, "APT")
        TestSupport.expectEqual(commit(corrector, "check the ", "API", autocapitalization: .allCharacters)?.correction?.replacement,
                                "APT")
    }

    /// A capital after the first letter ("iPhone", "SwiftUI") stays.
    private static func testInnerCapitalsAreKept() {
        let corrector = FakeCorrector(["iphone": "phone", "swiftui": "swift", "github": "git hub"])
        for word in ["iPhone", "SwiftUI", "GitHub"] {
            let review = commit(corrector, "i use ", word)
            TestSupport.expectEqual(review?.correction, nil)
            TestSupport.expectEqual(review?.choices.first, word)
        }
        TestSupport.expectEqual(commit(corrector, "", "iphone")?.correction?.replacement, "phone")
    }

    /// A capital first letter within a sentence, where the field would not put one: Shift was pressed for a name. Kept, the
    /// correction offered, except a day or month name's (which takes the capital anyway). At a sentence's start, or in a
    /// field that capitalizes every word, the capital is the field's.
    private static func testACapitalTypedWithinASentenceIsKept() {
        let corrector = FakeCorrector(["kieran": "keran", "firday": "friday"])
        let kept = commit(corrector, "i met ", "Kieran")
        TestSupport.expectEqual(kept?.correction, nil)
        TestSupport.expectEqual(kept?.choices, ["Kieran", "Keran"])
        TestSupport.expectEqual(commit(corrector, "i met ", "Kieran", autocapitalization: .none)?.correction, nil)
        TestSupport.expectEqual(commit(corrector, "", "Kieran")?.correction?.replacement, "Keran")
        TestSupport.expectEqual(commit(corrector, "We left. ", "Kieran")?.correction?.replacement, "Keran")
        TestSupport.expectEqual(commit(corrector, "Done!\n", "Kieran")?.correction?.replacement, "Keran")
        TestSupport.expectEqual(commit(corrector, "i met ", "Kieran", autocapitalization: .words)?.correction?.replacement, "Keran")
        TestSupport.expectEqual(commit(corrector, "see you ", "Firday")?.correction?.replacement, "Friday")
        TestSupport.expectEqual(commit(corrector, "i met ", "kieran")?.correction?.replacement, "keran")
    }

    /// A letter stretched for emphasis on a word or chat word stays; a double tap of a doubled letter, or a run of letters
    /// that is no word, is the corrector's.
    private static func testAStretchedWordIsKept() {
        let corrector = FakeCorrector(["sooo": "soon", "yesss": "yes", "lmaooo": "lmao", "loooove": "love", "threee": "three",
                                       "qqqqq": "queue", "sunnny": "sunny"])
        corrector.words = ["so", "yes", "love", "three", "sunny"]
        for word in ["sooo", "yesss", "lmaooo", "loooove"] {
            let review = commit(corrector, "ok ", word)
            TestSupport.expectEqual(review?.correction, nil)
            TestSupport.expectEqual(review?.choices.first, word)
        }
        TestSupport.expectEqual(commit(corrector, "ok ", "threee")?.correction?.replacement, "three")
        TestSupport.expectEqual(commit(corrector, "ok ", "sunnny")?.correction?.replacement, "sunny")
        TestSupport.expectEqual(commit(corrector, "ok ", "qqqqq")?.correction?.replacement, "queue")
        TestSupport.expectEqual(CorrectionHold.collapsedStretches(Array("heyyy")), ["hey", "heyy"])
        TestSupport.expectEqual(CorrectionHold.collapsedStretches(Array("sunnny")), [])
    }

    /// Profanity is never put in for another word, nor offered for it; a profane word typed is corrected as any other.
    private static func testProfanityIsNeverPutInForAnotherWord() {
        let corrector = FakeCorrector(["ducking": "fucking", "fuckin": "fucking", "as": "ass", "shiy": "shit"],
                                      alternatives: ["ducking": ["fucking", "docking"]])
        let kept = commit(corrector, "i was ", "ducking")
        TestSupport.expectEqual(kept?.correction, nil)
        TestSupport.expectEqual(kept?.choices, ["ducking", "docking"])
        TestSupport.expectEqual(commit(corrector, "i was ", "fuckin")?.correction?.replacement, "fucking")
        TestSupport.expectEqual(commit(corrector, "such ", "as")?.correction, nil)
        TestSupport.expectEqual(commit(corrector, "oh ", "shiy")?.correction, nil)
        TestSupport.expect(WordAutocorrect.introducesProfanity("of fucking", typed: "offucking"), "a split's word")
        TestSupport.expect(!WordAutocorrect.introducesProfanity("shit", typed: "shit"), "the word itself")
    }

    /// A word of four letters or more already in the field, as a word of its own and whatever its case, stays: a name or
    /// term used in this message. A short typo is typed the same way again, and corrected again.
    private static func testAWordAlreadyInTheFieldIsKept() {
        let corrector = FakeCorrector(["sonder": "wonder", "teh": "the"])
        TestSupport.expectEqual(commit(corrector, "Sonder is a word. what a ", "sonder")?.correction, nil)
        TestSupport.expectEqual(commit(corrector, "\u{2018}sonder\u{2019} again, ", "sonder")?.correction, nil)
        TestSupport.expectEqual(commit(corrector, "what a ", "sonder")?.correction?.replacement, "wonder")
        TestSupport.expectEqual(commit(corrector, "sondering, a ", "sonder")?.correction?.replacement, "wonder")
        TestSupport.expectEqual(commit(corrector, "teh cat and ", "teh")?.correction?.replacement, "the")
        TestSupport.expect(CorrectionHold.appears("it's", in: "so It's fine"), "case and apostrophes")
        TestSupport.expect(!CorrectionHold.appears("its", in: "so it's fine"), "another word")
    }

    /// A hold keeps a word, never an apostrophe's: "DONT" is "DON'T".
    private static func testAnApostropheIsPutBackWhateverTheHold() {
        let corrector = FakeCorrector(["dont": "don't", "wasnt": "wasn't"])
        TestSupport.expectEqual(commit(corrector, "i ", "DONT")?.correction?.replacement, "DON'T")
        TestSupport.expectEqual(commit(corrector, "it ", "Wasnt")?.correction?.replacement, "Wasn't")
    }

    /// While the word is typed, a held word has no pending correction: the word as typed first, the correction beside it.
    private static func testTheTypingStripHoldsAsTheCommitDoes() {
        let corrector = FakeCorrector([:])
        corrector.predicted = ["Kieran": WordPredictions(correction: "keran", words: [], isWord: false),
                               "kieran": WordPredictions(correction: "keran", words: [], isWord: false),
                               "ducking": WordPredictions(correction: "fucking", words: ["fucking", "docking"], isWord: true)]
        func strip(_ before: String, _ word: String) -> SwipeStrip? {
            WordAutocorrect.typingStrip(before: before + word, record: record(word), reverted: [], setup: setup(corrector))?.strip
        }
        // `predictions` is asked with the word lowercased.
        corrector.predicted["kieran"] = WordPredictions(correction: "keran", words: [], isWord: false)
        TestSupport.expectEqual(strip("i met ", "Kieran"), SwipeStrip(candidates: ["Kieran", "Keran"], inserted: 0,
                                                                      live: SwipeStrip.Live(quoted: nil, marked: nil)))
        TestSupport.expectEqual(strip("", "Kieran")?.live, SwipeStrip.Live(quoted: 0, marked: 1))
        TestSupport.expectEqual(strip("i was ", "ducking")?.candidates, ["ducking", "docking"])
        TestSupport.expectEqual(strip("i was ", "ducking")?.live, SwipeStrip.Live(quoted: nil, marked: nil))
    }

    /// A merge across a space needs both words typed as letters, not a name's capital or a stretch, and never brings in
    /// profanity.
    private static func testAMergeNeedsBothWordsTypedAsLetters() {
        let corrector = FakeCorrector([:])
        corrector.merges = ["deli ate": "delicate", "fu king": "fucking"]
        func merged(_ before: String, _ previous: String, _ word: String) -> String? {
            WordAutocorrect.review(before: before + previous + " " + word, record: record(word, after: previous), reverted: [],
                                   merges: true, setup: setup(corrector))?.correction?.replacement
        }
        TestSupport.expectEqual(merged("x ", "deli", "ate"), "delicate")
        TestSupport.expectEqual(merged("x ", "Deli", "ate"), nil)
        TestSupport.expectEqual(merged("", "Deli", "ate"), "Delicate")
        TestSupport.expectEqual(merged("x ", "fu", "king"), nil)
    }
}
