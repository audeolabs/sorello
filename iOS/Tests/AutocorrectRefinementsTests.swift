import Foundation

/// The corrector's refinements (ARCHITECTURE.md, "Word autocorrect", Refinements): the built-in spelling channel, the
/// lexicon's tail tier with the runner-up gate it shares with words outside the lexicon (`AutocorrectGuards`), two-slip
/// short words, grapheme rewrites and British spellings, each against a
/// small invented lexicon and word model (`AutocorrectCoreTests.FakeModel`), taps at the key centres unless said. Without
/// refinements the corrector is the reference, which `AutocorrectCoreTests` holds to the fixtures. Invented words only.
enum AutocorrectRefinementsTests {
    static var tests: [TestCase] {
        [
            ("classModelExpandsTheClassesIntoValidTables", testClassModelExpandsTheClassesIntoValidTables),
            ("noRefinementsIsTheReference", testNoRefinementsIsTheReference),
            ("builtInSpellingCorrectsAFarVowelOfAWordOutsideTheLexicon", testBuiltInSpellingCorrectsAFarVowel),
            ("builtInSpellingLeavesLexiconWordsToTheMotorChannel", testBuiltInSpellingLeavesLexiconWords),
            ("builtInSpellingNeedsItsLength", testBuiltInSpellingNeedsItsLength),
            ("stretchedWordsAreNotMisspellings", testStretchedWordsAreNotMisspellings),
            ("bundledSpellingTablesTakePrecedence", testBundledSpellingTablesTakePrecedence),
            ("closeRivalKeepsTheWordAndOffersBoth", testCloseRivalKeepsTheWordAndOffersBoth),
            ("theWordModelsLeadDecidesBetweenCloseRivals", testTheWordModelsLeadDecidesBetweenCloseRivals),
            ("aTailWordHasTheGateOfAWordOutsideTheLexicon", testATailWordHasTheGateOfAWordOutsideTheLexicon),
            ("formsBelowTheTargetFloorAreOnlyOffered", testFormsBelowTheTargetFloorAreOnlyOffered),
            ("tailWordsAreReplacedAtTheTailMargin", testTailWordsAreReplacedAtTheTailMargin),
            ("twoNeighbourSlipsOfAShortWordAreRecovered", testTwoNeighbourSlipsOfAShortWordAreRecovered),
            ("graphemeRewritesReachBeyondTheEditLimit", testGraphemeRewritesReachBeyondTheEditLimit),
            ("graphemeVariantsAreOneRewriteAway", testGraphemeVariantsAreOneRewriteAway),
            ("graphemeRewritesReachAWordTypedWithoutPoints", testGraphemeRewritesReachAWordTypedWithoutPoints),
            ("britishSpellingsAreKept", testBritishSpellingsAreKept),
            ("americanKeysFollowTheRules", testAmericanKeysFollowTheRules),
            ("missedSpaceBeatsASpellingOnlySingleWord", testMissedSpaceBeatsASpellingOnlySingleWord),
            ("aGraphemeRewriteIsNoSplitsRival", testAGraphemeRewriteIsNoSplitsRival),
            ("correctReviewAndPredictionsAgree", testCorrectReviewAndPredictionsAgree),
        ]
    }

    // MARK: Support

    static let keys = AutocorrectCoreTests.keys

    /// A preset like the keyboard's bundle: a word outside the lexicon is replaced at 2 to 1, a lexicon word at 10 to 1.
    static let preset: AutocorrectParams = {
        var p = AutocorrectParams.standard
        p.pOmit = 0.01
        p.pInsert = 0.003
        p.pTranspose = 0.005
        p.maxEdits = 2
        p.maxEditsShort = 1
        p.shortLength = 3
        p.minLength = 2
        p.logOOV = log(1e-7)
        p.marginOOV = 2
        p.marginKnown = 10
        p.marginApostrophe = 3
        p.wRepeat = 0.3
        p.wSlip = 0.3
        return p
    }()

    /// Every refinement off but those `change` turns on.
    static func only(_ change: (inout AutocorrectRefinements) -> Void) -> AutocorrectRefinements {
        var refinements = AutocorrectRefinements.none
        change(&refinements)
        return refinements
    }

    /// The built-in spelling channel alone, for words of `length` letters or more.
    static func spelling(length: Int = 1) -> AutocorrectRefinements {
        only {
            $0.spelling = .builtIn
            $0.spellingWeight = 4
            $0.spellingLength = length
        }
    }

    static func corrector(_ entries: [(String, Int)], _ probs: [String: Double], _ refinements: AutocorrectRefinements,
                          spelling: SpellingTables? = nil, guards: AutocorrectGuards = .reference) -> Autocorrector {
        Autocorrector(lexicon: AutocorrectCoreTests.lexicon(entries), model: AutocorrectCoreTests.FakeModel(probs),
                      touch: AutocorrectCoreTests.touch, spelling: spelling, guards: guards, refinements: refinements)
    }

    /// The runner-up gate alone, for a word outside the lexicon or a tail word, with the word model's lead `lead`.
    static func gate(_ margin: Double, lead: Double = .infinity) -> AutocorrectGuards {
        var guards = AutocorrectGuards.reference
        guards.unknownRivalMargin = margin
        guards.rivalModelLead = lead
        return guards
    }

    static func review(_ corrector: Autocorrector, _ word: String, context: String = "", points: [(x: Double, y: Double)?]? = nil,
                       params: AutocorrectParams = preset) -> WordReview {
        corrector.forgetContext()
        return corrector.review(context: context, word: word, points: points ?? AutocorrectCoreTests.centreTaps(word), keys: keys,
                                params: params, limit: 5)
    }

    // MARK: Tables

    private static func testClassModelExpandsTheClassesIntoValidTables() {
        let classes = SpellingClasses.standard
        let tables = SpellingTables.classModel(classes)
        func code(_ letter: Character) -> Int { Int(letter.asciiValue! - 97) }
        // Valid tables: the initializer's rules hold (it would have trapped), the diagonals are −∞.
        TestSupport.expectEqual(tables.sub[code("a") * 26 + code("a")], -.infinity)
        TestSupport.expectEqual(tables.trans[code("e") * 26 + code("e")], -.infinity)
        // Substitutions by class, both ways.
        TestSupport.expectEqual(tables.sub[code("a") * 26 + code("e")], classes.vowel)
        TestSupport.expectEqual(tables.sub[code("y") * 26 + code("i")], classes.vowel)
        TestSupport.expectEqual(tables.sub[code("c") * 26 + code("s")], classes.soundAlike)
        TestSupport.expectEqual(tables.sub[code("s") * 26 + code("c")], classes.soundAlike)
        TestSupport.expectEqual(tables.sub[code("t") * 26 + code("q")], classes.otherSubstitution)
        // Omissions: a doubled letter, a vowel, a letter often silent, any other; never a double at the start.
        TestSupport.expectEqual(tables.dele[code("l") * 26 + code("l")], classes.doubleOmitted)
        TestSupport.expectEqual(tables.dele[code("r") * 26 + code("e")], classes.vowelOmitted)
        TestSupport.expectEqual(tables.dele[code("r") * 26 + code("h")], classes.silentOmitted)
        TestSupport.expectEqual(tables.dele[code("r") * 26 + code("f")], classes.otherOmitted)
        TestSupport.expectEqual(tables.dele[SpellingTables.start * 26 + code("k")], classes.silentOmitted)
        TestSupport.expectEqual(tables.ins[code("s") * 26 + code("s")], classes.doubleInserted)
        TestSupport.expectEqual(tables.ins[code("s") * 26 + code("a")], classes.vowelInserted)
        TestSupport.expectEqual(tables.ins[SpellingTables.start * 26 + code("q")], classes.otherInserted)
        TestSupport.expectEqual(tables.trans[code("i") * 26 + code("e")], classes.vowelSwap)
        TestSupport.expectEqual(tables.trans[code("r") * 26 + code("n")], classes.otherSwap)
        TestSupport.expect(SpellingTables.builtIn == SpellingTables.classModel(.standard), "built-in tables are the standard classes")
    }

    // MARK: Spelling channel

    private static func testNoRefinementsIsTheReference() {
        // `.none` is the corrector the fixtures hold: the same corrections, suggestions and splits as a corrector made
        // without naming refinements, for every word of a random sweep.
        var random = SplitMix64(seed: 11)
        let alphabet = Array("aeiostnr")
        var entries: [(String, Int)] = []
        var probs: [String: Double] = [:]
        for _ in 0 ..< 300 {
            let word = AutocorrectCoreTests.randomWord(alphabet, 2 ... 7, &random)
            if probs[word] == nil {
                entries.append((word, Int.random(in: 0 ... 255, using: &random)))
                probs[word] = Double.random(in: 1e-5 ... 0.05, using: &random)
            }
        }
        let plain = Autocorrector(lexicon: AutocorrectCoreTests.lexicon(entries), model: AutocorrectCoreTests.FakeModel(probs),
                                  touch: AutocorrectCoreTests.touch)
        let none = corrector(entries, probs, .none)
        TestSupport.expect(plain.refinements == .none, "the default is no refinements")
        for _ in 0 ..< 200 {
            let word = AutocorrectCoreTests.randomWord(alphabet, 2 ... 8, &random)
            let taps = AutocorrectCoreTests.centreTaps(word)
            TestSupport.expectEqual(none.correct(context: "", word: word, points: taps, keys: keys, params: preset),
                                    plain.correct(context: "", word: word, points: taps, keys: keys, params: preset))
            TestSupport.expectEqual(review(none, word), review(plain, word))
        }
    }

    private static func testBuiltInSpellingCorrectsAFarVowel() {
        // "e" typed for "a", far from it: the touch model calls it almost impossible, the writer's spelling does not.
        let entries = [("separate", 150), ("desperate", 120)]
        let probs = ["separate": 0.01, "desperate": 0.005]
        TestSupport.expect(review(corrector(entries, probs, .none), "seperate").correction != "separate", "the reference never reaches it")
        TestSupport.expectEqual(review(corrector(entries, probs, spelling()), "seperate").correction, "separate")
        // A doubled consonant written once, and one written twice.
        let doubled = corrector([("occasion", 140), ("address", 160)], ["occasion": 0.01, "address": 0.01], spelling())
        TestSupport.expectEqual(review(doubled, "ocasion").correction, "occasion")
        TestSupport.expectEqual(review(doubled, "adress").correction, "address")
    }

    private static func testBuiltInSpellingLeavesLexiconWords() {
        // A lexicon word is scored by the motor channel alone: its alternatives are the same with or without the channel.
        let entries = [("separate", 150), ("seperate", 20), ("desperate", 120)]
        let probs = ["separate": 0.01, "seperate": 0.0001, "desperate": 0.005]
        let plain = corrector(entries, probs, .none), spelled = corrector(entries, probs, spelling())
        let taps = AutocorrectCoreTests.centreTaps("seperate")
        let want = plain.alternatives(context: "", word: "seperate", points: taps, keys: keys, params: preset, floor: -50)
        let got = spelled.alternatives(context: "", word: "seperate", points: taps, keys: keys, params: preset, floor: -50)
        TestSupport.expectEqual(got.map { $0.form }, want.map { $0.form })
        TestSupport.expectEqual(got.map { $0.logOdds }, want.map { $0.logOdds })
        TestSupport.expectEqual(review(spelled, "seperate").correction, "seperate")
    }

    private static func testBuiltInSpellingNeedsItsLength() {
        let entries = [("lunch", 150)]
        let probs = ["lunch": 0.001]
        TestSupport.expectEqual(review(corrector(entries, probs, spelling(length: 5)), "lanch").correction, "lunch")
        TestSupport.expectEqual(review(corrector(entries, probs, spelling(length: 6)), "lanch").correction, "lanch")
    }

    private static func testStretchedWordsAreNotMisspellings() {
        // Three letters alike in a row is spelt so on purpose: no spelling channel (the motor channel still applies).
        let probs = ["mmmelons": 0.00001, "mmelons": 0.00001]
        TestSupport.expectEqual(review(corrector([("mmmelons", 120)], probs, spelling()), "mmmalons").correction, "mmmalons")
        TestSupport.expectEqual(review(corrector([("mmelons", 120)], probs, spelling()), "mmalons").correction, "mmelons")
    }

    private static func testBundledSpellingTablesTakePrecedence() {
        // A bundle with its own tables decides with them: at `wSpelling` > 0 the scores are those of a corrector with the
        // bundled tables and no refinements, and at 0 the motor channel's, the built-in tables never used.
        var random = SplitMix64(seed: 5)
        let bundled = AutocorrectTestFiles.randomSpelling(&random, low: -30)
        let entries = [("separate", 150), ("desperate", 120)]
        let probs = ["separate": 0.01, "desperate": 0.005]
        let plain = corrector(entries, probs, .none, spelling: bundled)
        let refined = corrector(entries, probs, spelling(), spelling: bundled)
        let taps = AutocorrectCoreTests.centreTaps("seperate")
        for weight in [0.01, 0] {
            var p = preset
            p.wSpelling = weight
            TestSupport.expectEqual(
                refined.alternatives(context: "", word: "seperate", points: taps, keys: keys, params: p, floor: -80).map { $0.logOdds },
                plain.alternatives(context: "", word: "seperate", points: taps, keys: keys, params: p, floor: -80).map { $0.logOdds })
        }
        var motor = preset
        motor.wSpelling = 0
        TestSupport.expect(review(refined, "seperate", params: motor).correction != "separate", "motor-only with bundled tables")
    }

    // MARK: Runner-up gate

    private static func testCloseRivalKeepsTheWordAndOffersBoth() {
        // "contrel": "control" is one vowel away, "central" two; the word model likes "central" better. Close: the word is
        // kept, and both are offered.
        let entries = [("control", 150), ("central", 150)]
        let close = ["control": 0.01, "central": 0.04]
        TestSupport.expectEqual(review(corrector(entries, close, spelling(), guards: gate(1)), "contrel").correction, "control")
        let kept = review(corrector(entries, close, spelling(), guards: gate(10)), "contrel")
        TestSupport.expectEqual(kept.correction, "contrel")
        TestSupport.expect(kept.suggestions.contains("control") && kept.suggestions.contains("central"), "\(kept.suggestions)")
        // A lexicon word's margin applies to a word outside it too, the larger of the two.
        var lexiconMargin = AutocorrectGuards.reference
        lexiconMargin.rivalMargin = 10
        TestSupport.expectEqual(review(corrector(entries, close, spelling(), guards: lexiconMargin), "contrel").correction, "contrel")
        // Far apart: corrected.
        let apart = ["control": 0.01, "central": 0.00001]
        TestSupport.expectEqual(review(corrector(entries, apart, spelling(), guards: gate(10)), "contrel").correction, "control")
        // Forms of the same key are no rivals ("its", "it's").
        let twins = corrector([("cant", 100), ("can't", 150)], ["cant": 0.001, "can't": 0.001], .none, guards: gate(10))
        TestSupport.expectEqual(review(twins, "cabt").correction, "can't")
    }

    private static func testTheWordModelsLeadDecidesBetweenCloseRivals() {
        // "halp": "halo" is a slip onto the next key, "help" a vowel misspelt; the word model favours "help" 500 to 1. Under
        // a gate no rival passes, the sentence still decides when the model's lead reaches `rivalModelLead`.
        let entries = [("help", 150), ("halo", 150)]
        let probs = ["help": 0.05, "halo": 0.0001]
        func correction(_ guards: AutocorrectGuards) -> String {
            review(corrector(entries, probs, spelling(), guards: guards), "halp").correction
        }
        TestSupport.expectEqual(correction(gate(1)), "help")
        TestSupport.expectEqual(correction(gate(1e9)), "halp")
        TestSupport.expectEqual(correction(gate(1e9, lead: 300)), "help")
        TestSupport.expectEqual(correction(gate(1e9, lead: 1000)), "halp")
    }

    private static func testATailWordHasTheGateOfAWordOutsideTheLexicon() {
        // "ta" (a tail word): "at" swapped or "ra" slipped, both likely. Kept under the gate for words outside the lexicon,
        // which the lexicon words' own (1 here) does not ask.
        var p = preset
        p.marginKnown = .infinity
        let tail = only {
            $0.shortTailFrequency = 100
            $0.tailMargin = 3
            $0.tailLead = 60
        }
        let entries = [("ta", 89), ("at", 190), ("ra", 190)]
        let probs = ["ta": 0.00001, "at": 0.05, "ra": 0.04]
        TestSupport.expect(review(corrector(entries, probs, tail), "ta", params: p).correction != "ta", "corrected without the gate")
        TestSupport.expectEqual(review(corrector(entries, probs, tail, guards: gate(1e6)), "ta", params: p).correction, "ta")
        // Not a tail word: the lexicon words' margin.
        let common = [("ta", 150), ("at", 190), ("ra", 190)]
        var known = preset
        known.marginKnown = 3
        TestSupport.expectEqual(review(corrector(common, probs, tail, guards: gate(1e6)), "ta", params: known).correction,
                                review(corrector(common, probs, tail), "ta", params: known).correction)
    }

    // MARK: Tail tier

    private static func testFormsBelowTheTargetFloorAreOnlyOffered() {
        let entries = [("tomato", 40)]
        let probs = ["tomato": 0.01]
        let floored = review(corrector(entries, probs, only { $0.targetFloor = 50 }), "tomatp")
        TestSupport.expectEqual(floored.correction, "tomatp")
        TestSupport.expect(floored.suggestions.contains("tomato"), "\(floored.suggestions)")
        TestSupport.expectEqual(review(corrector(entries, probs, only { $0.targetFloor = 40 }), "tomatp").correction, "tomato")
        // Keys of at most two letters have their own floor.
        let short = [("ik", 90), ("in", 200)]
        let shortProbs = ["ik": 0.05, "in": 0.001]
        TestSupport.expectEqual(review(corrector(short, shortProbs, only { $0.shortTargetFloor = 100 }), "ij").correction, "in")
        TestSupport.expectEqual(review(corrector(short, shortProbs, .none), "ij").correction, "ik")
    }

    private static func testTailWordsAreReplacedAtTheTailMargin() {
        // "ta" typed for "at": a lexicon word, kept at `marginKnown` (here never), replaced at `tailMargin` when it is in the
        // tail (rarer than `shortTailFrequency`) and the correction is at least `tailLead` more frequent.
        var p = preset
        p.marginKnown = .infinity
        let tail = only {
            $0.shortTailFrequency = 100
            $0.tailFrequency = 100
            $0.tailMargin = 3
            $0.tailLead = 60
        }
        let probs = ["ta": 0.00001, "at": 0.05]
        TestSupport.expectEqual(review(corrector([("ta", 89), ("at", 190)], probs, tail), "ta", params: p).correction, "at")
        TestSupport.expectEqual(review(corrector([("ta", 89), ("at", 190)], probs, .none), "ta", params: p).correction, "ta")
        // Not rare enough, or the correction not frequent enough: kept.
        TestSupport.expectEqual(review(corrector([("ta", 120), ("at", 190)], probs, tail), "ta", params: p).correction, "ta")
        TestSupport.expectEqual(review(corrector([("ta", 89), ("at", 140)], probs, tail), "ta", params: p).correction, "ta")
        // A word the model finds likely enough stays.
        let likely = ["ta": 0.01, "at": 0.05]
        TestSupport.expectEqual(review(corrector([("ta", 89), ("at", 190)], likely, tail), "ta", params: p).correction, "ta")
    }

    // MARK: Two slips

    private static func testTwoNeighbourSlipsOfAShortWordAreRecovered() {
        // "upu" for "you": two letters slipped onto the next key, beyond `maxEditsShort` 1. Taps between the keys.
        func between(_ typed: Character, _ meant: Character) -> (x: Double, y: Double) {
            let a = AutocorrectCoreTests.centre(typed), b = AutocorrectCoreTests.centre(meant)
            return (a.x + 0.45 * (b.x - a.x), a.y + 0.45 * (b.y - a.y))
        }
        let taps: [(x: Double, y: Double)?] = [between("u", "y"), between("p", "o"), AutocorrectCoreTests.centre("u")]
        let entries = [("you", 220)]
        let probs = ["you": 0.05]
        let slips = only {
            $0.shortSlipLength = 3
            $0.shortSlipMargin = exp(8)
        }
        TestSupport.expectEqual(review(corrector(entries, probs, slips), "upu", points: taps).correction, "you")
        TestSupport.expectEqual(review(corrector(entries, probs, .none), "upu", points: taps).correction, "upu")
        // At the key centres the slips are too unlikely for the margin.
        TestSupport.expectEqual(review(corrector(entries, ["you": 0.0001], slips), "upu").correction, "upu")
        // Letters not beside each other are no slips.
        TestSupport.expectEqual(review(corrector([("you", 220)], probs, slips), "umu").correction, "umu")
    }

    // MARK: Grapheme rewrites

    private static func testGraphemeRewritesReachBeyondTheEditLimit() {
        var p = preset
        p.maxEdits = 1
        let rewrites = only {
            $0.graphemeLength = 4
            $0.graphemeCost = 0.05
        }
        let entries = [("phone", 150)]
        let probs = ["phone": 0.01]
        TestSupport.expectEqual(review(corrector(entries, probs, rewrites), "fone", params: p).correction, "phone")
        TestSupport.expectEqual(review(corrector(entries, probs, .none), "fone", params: p).correction, "fone")
        // A bundle with its own tables decides spelling with them alone.
        var random = SplitMix64(seed: 9)
        let bundled = corrector(entries, probs, rewrites, spelling: AutocorrectTestFiles.randomSpelling(&random, low: -30))
        TestSupport.expectEqual(review(bundled, "fone", params: p).correction, "fone")
    }

    private static func testGraphemeVariantsAreOneRewriteAway() {
        let variants = GraphemeRewrites.variants(of: "fone")
        TestSupport.expect(variants.contains("phone"), "\(variants)")
        TestSupport.expect(!variants.contains("fone"), "never the key itself")
        TestSupport.expectEqual(Set(variants).count, variants.count)
        TestSupport.expect(GraphemeRewrites.variants(of: "night").contains("nit"), "a silent gh")
        TestSupport.expect(GraphemeRewrites.variants(of: "station").contains("stasion"), "tion and sion")
        TestSupport.expect(!GraphemeRewrites.variants(of: "nit").contains("night"), "a silent gh is never put in")
        // Bounded: the first `limit` that `accept` takes, generated only until then, none longer than `maxLength`.
        var asked: [String] = []
        let first = GraphemeRewrites.variants(of: "fone", limit: 1) { asked.append($0); return true }
        TestSupport.expectEqual(first, Array(variants.prefix(1)))
        TestSupport.expectEqual(asked, first)
        TestSupport.expectEqual(GraphemeRewrites.variants(of: "fone", limit: 2) { $0 != variants[0] }, Array(variants.dropFirst().prefix(2)))
        TestSupport.expect(GraphemeRewrites.variants(of: "fone", maxLength: 4).allSatisfy { $0.utf8.count <= 4 }, "too long")
        TestSupport.expect(!GraphemeRewrites.variants(of: "fone", maxLength: 4).contains("phone"), "longer than the lexicon's keys")
        TestSupport.expectEqual(GraphemeRewrites.variants(of: "fone", limit: 0), [])
    }

    /// A rewrite within the edit limit that the taps cannot reach (letters typed without a point, which read only as
    /// themselves) is still a candidate, as one beyond the limit is.
    private static func testGraphemeRewritesReachAWordTypedWithoutPoints() {
        let rewrites = only {
            $0.graphemeLength = 4
            $0.graphemeCost = 0.05
        }
        let entries = [("phone", 150)]
        let probs = ["phone": 0.01]
        let none: [(x: Double, y: Double)?] = [nil, nil, nil, nil]
        TestSupport.expectEqual(review(corrector(entries, probs, rewrites), "fone", points: none).correction, "phone")
        TestSupport.expectEqual(review(corrector(entries, probs, .none), "fone", points: none).correction, "fone")
    }

    // MARK: British spellings

    private static func testBritishSpellingsAreKept() {
        var guarded = spelling()
        guarded.keepsBritishSpellings = true
        let entries = [("color", 180), ("center", 170)]
        let probs = ["color": 0.01, "center": 0.01]
        TestSupport.expectEqual(review(corrector(entries, probs, spelling()), "colour").correction, "color")
        let kept = review(corrector(entries, probs, guarded), "colour")
        TestSupport.expectEqual(kept.correction, "colour")
        TestSupport.expect(kept.suggestions.contains("color"), "\(kept.suggestions)")
        TestSupport.expectEqual(review(corrector(entries, probs, guarded), "centre").correction, "centre")
        // Another misspelling of the same word is still corrected.
        TestSupport.expectEqual(review(corrector(entries, probs, guarded), "colr").correction, "color")
        // Kept whatever else is likelier: the American spelling is a lexicon word, so the British one was meant.
        let likelier = corrector([("color", 180), ("cooler", 200)], ["color": 0.0001, "cooler": 0.05], guarded)
        TestSupport.expectEqual(review(likelier, "colour").correction, "colour")
        TestSupport.expectEqual(review(corrector([("cooler", 200)], ["cooler": 0.05], guarded), "colour").correction, "cooler")
    }

    private static func testAmericanKeysFollowTheRules() {
        let cases: [(String, String)] = [
            ("colour", "color"), ("behaviour", "behavior"), ("realise", "realize"), ("organisation", "organization"),
            ("analyse", "analyze"), ("defence", "defense"), ("centre", "center"), ("theatres", "theaters"),
            ("cancelled", "canceled"), ("travelling", "traveling"), ("catalogue", "catalog"), ("fibre", "fiber"),
            ("programme", "program"), ("judgement", "judgment"),
        ]
        for (british, american) in cases {
            TestSupport.expect(BritishSpellings.americanKeys(of: british).contains(american), "\(british) -> \(american)")
        }
        // Not British spellings: "our" needs two letters before it, a final "re" a t or b, "ll" a vowel and then e or i.
        TestSupport.expect(!BritishSpellings.americanKeys(of: "four").contains("for"), "four")
        TestSupport.expect(!BritishSpellings.americanKeys(of: "more").contains("moer"), "more")
        TestSupport.expect(!BritishSpellings.americanKeys(of: "tall").contains("tal"), "tall")
        TestSupport.expect(!BritishSpellings.americanKeys(of: "addres").contains("adders"), "a final re only after t or b")
        TestSupport.expect(BritishSpellings.americanKeys(of: "xyz").isEmpty, "nothing to rewrite")
        // "ll" only before a suffix: a doubled l before a bare e is a typo ("whille", "smille"), not British.
        TestSupport.expect(BritishSpellings.americanKeys(of: "traveller").contains("traveler"), "traveller")
        TestSupport.expect(BritishSpellings.americanKeys(of: "modelling").contains("modeling"), "modelling")
        TestSupport.expect(!BritishSpellings.americanKeys(of: "whille").contains("while"), "whille")
        TestSupport.expect(!BritishSpellings.americanKeys(of: "smille").contains("smile"), "smille")
        // "ence" → "ense" only on the British stems ("defence", "offence", "licence", "pretence"), not typos ("nonsence", "expence").
        TestSupport.expect(BritishSpellings.americanKeys(of: "offence").contains("offense"), "offence")
        TestSupport.expect(BritishSpellings.americanKeys(of: "licence").contains("license"), "licence")
        TestSupport.expect(!BritishSpellings.americanKeys(of: "nonsence").contains("nonsense"), "nonsence")
        TestSupport.expect(!BritishSpellings.americanKeys(of: "expence").contains("expense"), "expence")
        TestSupport.expect(!BritishSpellings.americanKeys(of: "intence").contains("intense"), "intence")
        var guarded = spelling()
        guarded.keepsBritishSpellings = true
        TestSupport.expectEqual(review(corrector([("while", 220)], ["while": 0.05], guarded), "whille").correction, "while")
        TestSupport.expectEqual(review(corrector([("expense", 220)], ["expense": 0.05], guarded), "expence").correction, "expense")
    }

    // MARK: Splits and consistency

    private static func testMissedSpaceBeatsASpellingOnlySingleWord() {
        // "thani": "than" with an extra vowel is a likely misspelling, but a missed space before "i" is the motor reading.
        // The split is weighed against the single word scored by the motor channel alone.
        let entries = [("than", 200), ("i", 220)]
        let probs = ["than": 0.05, "i": 0.05]
        let reviewed = review(corrector(entries, probs, spelling()), "thani")
        TestSupport.expectEqual(reviewed.split, "than i")
    }

    /// A split weighs the single word by what the taps say of it: a grapheme rewrite, beyond the edit limit or raising a
    /// candidate within it, is no evidence against a missed space, for a word too short for the spelling channel too. The
    /// split is the same with rewrites on as off, however likely the rewritten word.
    private static func testAGraphemeRewriteIsNoSplitsRival() {
        let rewrites = only {
            $0.graphemeLength = 4
            $0.graphemeCost = 0.05
        }
        var splits = 0
        for (typed, single) in [("isok", "isock"), ("isox", "isocks")] {
            let parts = typed == "isok" ? "ok" : "ox"
            for step in 0 ... 20 {
                let entries = [(single, 150), ("is", 220), (parts, 200)]
                let probs = [single: exp(-0.5 * Double(step)), "is": 0.05, parts: 0.05]
                let on = review(corrector(entries, probs, rewrites), typed).split
                let off = review(corrector(entries, probs, .none), typed).split
                TestSupport.expect(on == off, "\(typed), P(\(single)) = \(probs[single]!): \(String(describing: on)) against \(String(describing: off))")
                if off != nil { splits += 1 }
            }
        }
        TestSupport.expect(splits > 0, "the sweep splits")
    }

    private static func testCorrectReviewAndPredictionsAgree() {
        // One decision: `correct`, a cold `review`, and a `review` right after `predictions` for the same word agree.
        let entries = [("separate", 150), ("desperate", 120), ("control", 150), ("central", 150), ("you", 220), ("phone", 150),
                       ("than", 200), ("i", 220), ("color", 180)]
        let probs = ["separate": 0.01, "desperate": 0.005, "control": 0.01, "central": 0.04, "you": 0.05, "phone": 0.01,
                     "than": 0.05, "i": 0.05, "color": 0.01]
        let refined = corrector(entries, probs, .standard, guards: .standard)
        for word in ["seperate", "contrel", "upu", "fone", "thani", "colour", "phone", "yuo"] {
            let taps = AutocorrectCoreTests.centreTaps(word)
            refined.forgetContext()
            let corrected = refined.correct(context: "so", word: word, points: taps, keys: keys, params: preset)
            refined.forgetContext()
            let cold = refined.review(context: "so", word: word, points: taps, keys: keys, params: preset, limit: 3)
            refined.forgetContext()
            let predicted = refined.predictions(context: "so", word: word, points: taps, keys: keys, params: preset, limit: 3)
            let warm = refined.review(context: "so", word: word, points: taps, keys: keys, params: preset, limit: 3)
            TestSupport.expectEqual(cold.correction, corrected)
            TestSupport.expectEqual(warm, cold)
            TestSupport.expectEqual(predicted.correction ?? word, corrected)
        }
    }
}
