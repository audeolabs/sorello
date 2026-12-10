import Foundation

/// Missed and accidental spaces (ARCHITECTURE.md, "Word autocorrect", Missed spaces and Accidental spaces): the corrector's
/// scoring on invented lexicons and models, the commit's rules (`WordAutocorrect.review` and `typingStrip`), the record that
/// keeps the space tap's point, and the editor's replacement, proxy checks, revert and strip. Every word and point is
/// invented.
enum SpaceCorrectionTests {
    static var tests: [TestCase] {
        [
            ("aRunOutsideTheLexiconSplitsIntoTwoWords", testARunOutsideTheLexiconSplitsIntoTwoWords),
            ("aSplitNeedsItsMargin", testASplitNeedsItsMargin),
            ("aLetterTappedLowIsTheSpaceItWasMeantAs", testALetterTappedLowIsTheSpaceItWasMeantAs),
            ("lexiconWordsShortRunsAndOddPartsNeverSplit", testLexiconWordsShortRunsAndOddPartsNeverSplit),
            ("aLikelierSingleWordCorrectionWins", testALikelierSingleWordCorrectionWins),
            ("splitsAreTheSameWarmAndCold", testSplitsAreTheSameWarmAndCold),
            ("aSpaceTappedForALetterMerges", testASpaceTappedForALetterMerges),
            ("aMergeNeedsItsMarginAgainstBothReadings", testAMergeNeedsItsMarginAgainstBothReadings),
            ("theRecordKeepsTheSpaceTapWhileItOwnsTheWords", testTheRecordKeepsTheSpaceTapWhileItOwnsTheWords),
            ("aSplitIsACorrectionInTheWordsCase", testASplitIsACorrectionInTheWordsCase),
            ("theTypingStripOffersTheSplit", testTheTypingStripOffersTheSplit),
            ("aMergeFollowsTheCommitsRules", testAMergeFollowsTheCommitsRules),
            ("aSplitCommitsRevertsAndOffersNeverCorrect", testASplitCommitsRevertsAndOffersNeverCorrect),
            ("aMergeReplacesBothWordsAndRevertsToThem", testAMergeReplacesBothWordsAndRevertsToThem),
            ("theStripAfterAMergeChoosesEitherReading", testTheStripAfterAMergeChoosesEitherReading),
            ("aMergeNeedsTheSpaceTapAndTheWordsOwned", testAMergeNeedsTheSpaceTapAndTheWordsOwned),
            ("aMergeNeedsTheProxyToShowBothWords", testAMergeNeedsTheProxyToShowBothWords),
        ]
    }

    // MARK: Support

    private static let keys = AutocorrectCoreTests.keys
    private static var spaceBar: KeyRect { keys.first { $0.action == .space }!.frame }

    private static func frame(_ letter: Character) -> KeyRect {
        keys.first { $0.action == .character(String(letter)) }!.frame
    }

    /// The tap at `letter`'s key's bottom edge: a space tapped low.
    private static func low(_ letter: Character) -> (x: Double, y: Double) {
        (frame(letter).midX, frame(letter).y + frame(letter).height - 1)
    }

    /// The tap at the space bar's top edge below `letter`: the letter tapped high.
    private static func high(_ letter: Character) -> (x: Double, y: Double) {
        (frame(letter).midX, spaceBar.y + 1)
    }

    private static func taps(_ word: String) -> [(x: Double, y: Double)?] { AutocorrectCoreTests.centreTaps(word) }

    private static func split(_ corrector: Autocorrector, _ context: String, _ word: String,
                              _ points: [(x: Double, y: Double)?]? = nil) -> String? {
        corrector.split(context: context, word: word, points: points ?? taps(word), keys: keys, params: .standard)
    }

    private static func merge(_ corrector: Autocorrector, _ context: String, _ previous: String, _ space: (x: Double, y: Double),
                              _ word: String, correction: String? = nil) -> String? {
        corrector.merge(context: context, previous: previous, space: space, word: word, correction: correction, keys: keys,
                        params: .standard)
    }

    /// "see" and "how", with "how" likely after "see".
    private static func seeHow(how: Double = 0.5, unknown: Double = 1e-3) -> Autocorrector {
        AutocorrectCoreTests.make([("see", 200), ("how", 200), ("show", 100), ("she", 100), ("hoe", 10)],
                                  ["see": 0.1, "how": 0.05, "show": 0.01, "she": 0.01, "hoe": 0.001], unknown: unknown,
                                  byPrevious: ["see": ["how": how, "show": 0.01, "she": 0.001, "hoe": 0.001, "see": 0.001]])
    }

    // MARK: The corrector

    /// A run outside the lexicon that is two lexicon words typed exactly, with the space left out, becomes them when the
    /// word model in the sentence's context makes them likelier than the run by the split margin.
    private static func testARunOutsideTheLexiconSplitsIntoTwoWords() {
        let corrector = seeHow()
        TestSupport.expectEqual(split(corrector, "", "seehow"), "see how")
        TestSupport.expectEqual(split(corrector, "let's ", "seehow"), "see how")
        // Every tap is a letter's: a tap without a point is its letter, as typed.
        TestSupport.expectEqual(split(corrector, "", "seehow", AutocorrectCoreTests.centreTaps("seehow", none: [0, 4])), "see how")
        // The review reports it beside the single-word correction (none here).
        let review = corrector.review(context: "", word: "seehow", points: taps("seehow"), keys: keys, params: .standard, limit: 3)
        TestSupport.expectEqual(review.split, "see how")
        TestSupport.expectEqual(review.correction, "seehow")
        // A run that splits into no two lexicon words stays.
        TestSupport.expectEqual(split(corrector, "", "seexyz"), nil)
    }

    /// The split's odds against keeping the run: (pOmit × P(see) × P(how | see)) / (P(<unk>) × e^logOOV), with the letters'
    /// touch the same either way, against the preset's margin for a word outside the lexicon (`marginOOV`, 3 in the standard
    /// parameters): at 1e4 × P(see) × P(how | see), 2 to 1 keeps and 4 to 1 splits.
    private static func testASplitNeedsItsMargin() {
        TestSupport.expectEqual(AutocorrectParams.standard.marginOOV, 3)
        TestSupport.expectEqual(split(seeHow(how: 2e-3), "", "seehow"), nil)
        TestSupport.expectEqual(split(seeHow(how: 4e-3), "", "seehow"), "see how")
        // The run's own probability counts: a likelier unknown word keeps it.
        TestSupport.expectEqual(split(seeHow(how: 4e-3, unknown: 1e-2), "", "seehow"), nil)
        // A preset that never replaces a word outside the lexicon never splits one either.
        let never = AutocorrectCoreTests.params { $0.marginOOV = .infinity }
        TestSupport.expectEqual(seeHow().split(context: "", word: "seehow", points: taps("seehow"), keys: keys, params: never), nil)
    }

    /// A bottom-row letter between the two words, its tap low on its key, is the space bar aimed at and missed: the tap
    /// scores at the space bar instead of the letter. Tapped at its key's top, far from the space bar, it stays a letter.
    private static func testALetterTappedLowIsTheSpaceItWasMeantAs() {
        let corrector = seeHow()
        var points = taps("seebhow")
        points[3] = low("b")
        TestSupport.expectEqual(split(corrector, "", "seebhow", points), "see how")
        points[3] = (frame("b").midX, frame("b").y + 1)
        TestSupport.expectEqual(split(corrector, "", "seebhow", points), nil)
        // Without a point the letter is as typed, never the space bar.
        points[3] = nil
        TestSupport.expectEqual(split(corrector, "", "seebhow", points), nil)
        // The omitted space and the letter tapped for it are the two ways; the letter's tap is not dropped otherwise.
        TestSupport.expectEqual(split(corrector, "", "seebhowx"), nil)
    }

    /// Never a lexicon word (even "seehow" made one), a run shorter than `splitLength`, a part of one letter other than "a" and
    /// "i", the same word twice or an archaic form.
    private static func testLexiconWordsShortRunsAndOddPartsNeverSplit() {
        TestSupport.expectEqual(Autocorrector.splitLength, 4)
        let known = AutocorrectCoreTests.make([("see", 200), ("how", 200), ("seehow", 1)], ["see": 0.1, "how": 0.1, "seehow": 1e-6],
                                              byPrevious: ["see": ["how": 0.9]])
        TestSupport.expectEqual(split(known, "", "seehow"), nil)
        let short = AutocorrectCoreTests.make([("is", 200), ("a", 200), ("an", 200)], ["is": 0.2, "a": 0.2, "an": 0.1],
                                              byPrevious: ["is": ["a": 0.9, "an": 0.9]])
        TestSupport.expectEqual(split(short, "", "isa"), nil)
        TestSupport.expectEqual(split(short, "", "isan"), "is an")
        let letters = AutocorrectCoreTests.make([("b", 200), ("bird", 200), ("a", 200), ("i", 200), ("am", 200)],
                                                ["b": 0.2, "bird": 0.2, "a": 0.2, "i": 0.2, "am": 0.1],
                                                byPrevious: ["b": ["bird": 0.9], "i": ["am": 0.9], "a": ["bird": 0.9]])
        TestSupport.expectEqual(split(letters, "", "bbird"), nil)
        TestSupport.expectEqual(split(letters, "", "abird"), "a bird")
        TestSupport.expectEqual(split(letters, "", "iamm"), nil)
        let twice = AutocorrectCoreTests.make([("he", 200)], ["he": 0.5], byPrevious: ["he": ["he": 0.9]])
        TestSupport.expectEqual(split(twice, "", "hehe"), nil)
        let archaic = AutocorrectCoreTests.make([("tis", 200), ("true", 200)], ["tis": 0.5, "true": 0.5], byPrevious: ["tis": ["true": 0.9]])
        TestSupport.expectEqual(split(archaic, "", "tistrue"), nil)
    }

    /// A single-word correction likelier than the split wins: "tocat" is "tomcat" (one letter left out) when the model makes
    /// it likelier than "to cat".
    private static func testALikelierSingleWordCorrectionWins() {
        let entries = [("to", 200), ("cat", 200), ("tomcat", 100)]
        let single = AutocorrectCoreTests.make(entries, ["to": 0.1, "cat": 0.01, "tomcat": 0.05], byPrevious: ["to": ["cat": 0.01]])
        TestSupport.expectEqual(split(single, "", "tocat"), nil)
        TestSupport.expectEqual(AutocorrectCoreTests.correct(single, "", "tocat"), "tomcat")
        let pair = AutocorrectCoreTests.make(entries, ["to": 0.1, "cat": 0.01, "tomcat": 1e-4], byPrevious: ["to": ["cat": 0.5]])
        TestSupport.expectEqual(split(pair, "", "tocat"), "to cat")
    }

    /// While typing, `predictions` reports the split a commit would make, and a commit right after reuses it: the same
    /// either way.
    private static func testSplitsAreTheSameWarmAndCold() {
        let warm = seeHow(), cold = seeHow()
        let predicted = warm.predictions(context: "", word: "seehow", points: taps("seehow"), keys: keys, params: .standard, limit: 3)
        TestSupport.expectEqual(predicted.split, "see how")
        let reused = warm.review(context: "", word: "seehow", points: taps("seehow"), keys: keys, params: .standard, limit: 3)
        let fresh = cold.review(context: "", word: "seehow", points: taps("seehow"), keys: keys, params: .standard, limit: 3)
        TestSupport.expectEqual(reused, fresh)
        TestSupport.expectEqual(warm.predictions(context: "", word: "see", points: taps("see"), keys: keys, params: .standard,
                                                 limit: 3).split, nil)
    }

    /// "deli ate" with the space tapped high below "c" is "delicate": the space tap scores at "c" instead of the space bar,
    /// and the merged word against the two.
    private static func testASpaceTappedForALetterMerges() {
        let corrector = AutocorrectCoreTests.make([("deli", 100), ("ate", 200), ("delicate", 100), ("a", 200), ("about", 200),
                                                   ("out", 200)],
                                                  ["deli": 1e-4, "ate": 0.01, "delicate": 0.01, "a": 0.05, "out": 0.01, "about": 0.05],
                                                  byPrevious: ["deli": ["ate": 1e-3], "a": ["out": 1e-3]])
        TestSupport.expectEqual(merge(corrector, "", "deli", high("c"), "ate"), "delicate")
        TestSupport.expectEqual(merge(corrector, "i ", "a", high("b"), "out"), "about")
        // Below the space bar's top quarter the tap is a space, however likely the word (`mergeTouchFloor`).
        TestSupport.expectEqual(merge(corrector, "", "deli", (high("c").x, spaceBar.midY), "ate"), nil)
        // Under a letter beside "c" still "c"; under one far from it, no word.
        TestSupport.expectEqual(merge(corrector, "", "deli", high("v"), "ate"), "delicate")
        TestSupport.expectEqual(merge(corrector, "", "deli", high("n"), "ate"), nil)
        // Only a lexicon word, of at least `mergeLength` letters, letters only, with a space bar in the keys.
        TestSupport.expectEqual(Autocorrector.mergeLength, 4)
        let short = AutocorrectCoreTests.make([("a", 200), ("an", 200), ("d", 1), ("and", 200)], ["and": 0.5],
                                              byPrevious: ["a": ["d": 1e-6]])
        TestSupport.expectEqual(merge(short, "", "a", high("n"), "d"), nil)
        TestSupport.expectEqual(merge(corrector, "", "de'li", high("c"), "ate"), nil)
        TestSupport.expectEqual(corrector.merge(context: "", previous: "deli", space: high("c"), word: "ate", correction: nil,
                                                keys: keys.filter { $0.action != .space }, params: .standard), nil)
    }

    /// The two words as typed, or the first with the second's correction, likely enough keep them: the merge needs
    /// `mergeRatio` against the likelier.
    private static func testAMergeNeedsItsMarginAgainstBothReadings() {
        TestSupport.expectEqual(Autocorrector.mergeRatio, 20)
        func corrector(ate: Double, eat: Double = 1e-4) -> Autocorrector {
            AutocorrectCoreTests.make([("deli", 100), ("ate", 200), ("eat", 200), ("delicate", 100)],
                                      ["deli": 1e-2, "ate": 0.01, "eat": 0.01, "delicate": 0.01],
                                      byPrevious: ["deli": ["ate": ate, "eat": eat]])
        }
        TestSupport.expectEqual(merge(corrector(ate: 1e-4), "", "deli", high("c"), "ate"), "delicate")
        TestSupport.expectEqual(merge(corrector(ate: 0.5), "", "deli", high("c"), "ate"), nil)
        // The second word's correction, likely after the first, keeps them too.
        TestSupport.expectEqual(merge(corrector(ate: 1e-4, eat: 0.5), "", "deli", high("c"), "ate", correction: "eat"), nil)
        TestSupport.expectEqual(merge(corrector(ate: 1e-4, eat: 1e-4), "", "deli", high("c"), "ate", correction: "eat"), "delicate")
        // A split's two words, each in turn after the words before it.
        let split = AutocorrectCoreTests.make([("be", 200), ("a", 200), ("use", 200), ("because", 200)],
                                              ["be": 1e-3, "a": 1e-3, "use": 1e-3, "because": 0.01],
                                              byPrevious: ["be": ["a": 1e-3], "a": ["use": 1e-3]])
        TestSupport.expectEqual(merge(split, "", "be", high("c"), "ause", correction: "a use"), "because")
        let likelySplit = AutocorrectCoreTests.make([("be", 200), ("a", 200), ("use", 200), ("because", 200)],
                                                    ["be": 0.5, "a": 1e-3, "use": 1e-3, "because": 0.01],
                                                    byPrevious: ["be": ["a": 0.5], "a": ["use": 0.5]])
        TestSupport.expectEqual(merge(likelySplit, "", "be", high("c"), "ause", correction: "a use"), nil)
    }

    // MARK: The record

    /// The space bar tap's point stays with the word its space finished while the record owns them, and goes with anything
    /// that clears, restarts or reopens it, and when the keys move. The proxy must show the word, the space and the next word.
    private static func testTheRecordKeepsTheSpaceTapWhileItOwnsTheWords() {
        let point = TapPoint(x: 150, y: 170)
        func typed(_ words: String...) -> WordTapRecord {
            var record = WordTapRecord()
            record.startOwned(after: " ")
            for (index, word) in words.enumerated() {
                if index > 0 {
                    record.edited(deleted: 0, inserted: " ")
                    record.noteSpace(at: point)
                }
                for letter in word { record.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
            }
            return record
        }
        var record = typed("deli", "ate")
        TestSupport.expectEqual(record.finished?.space, point)
        TestSupport.expect(record.finishedIsShown(before: "x deli ate"), "shown")
        TestSupport.expect(!record.finishedIsShown(before: "x dell ate"), "another word shown")
        TestSupport.expect(!record.finishedIsShown(before: "x deli at"), "a lagging proxy")
        TestSupport.expect(!record.finishedIsShown(before: "xdeli ate"), "no separator before it")
        TestSupport.expect(!record.finishedIsShown(before: nil), "no reading")
        // At a field's start the proxy shows exactly the two.
        var start = WordTapRecord()
        start.startOwned()
        for letter in "deli" { start.edited(deleted: 0, inserted: String(letter)) }
        start.edited(deleted: 0, inserted: " ")
        TestSupport.expect(start.finishedIsShown(before: "deli "), "shown at the start")
        TestSupport.expect(!start.finishedIsShown(before: "x deli "), "more before the start")
        // The keys moved.
        record.forgetPoints()
        TestSupport.expectEqual(record.finished?.space, nil)
        // Cleared, or reopened by a Delete of the space.
        record = typed("deli", "ate")
        record.clear()
        TestSupport.expectEqual(record.finished, nil)
        record = typed("deli", "")
        record.edited(deleted: 1, inserted: "")
        TestSupport.expectEqual(record.finished, nil)
        TestSupport.expectEqual(record.text, "deli")
        // Only right after the space: not once a letter follows it, and not without a finished word.
        record = typed("deli", "a")
        record.noteSpace(at: TapPoint(x: 9, y: 9))
        TestSupport.expectEqual(record.finished?.space, point)
        // A space typed again after a Delete of the first keeps no point, until the word is cleared.
        record = typed("deli", "")
        record.edited(deleted: 1, inserted: "")
        record.edited(deleted: 0, inserted: " ")
        record.noteSpace(at: point)
        TestSupport.expectEqual(record.finished?.space, nil)
        TestSupport.expect(record.finished?.respaced == true, "the retyped space is not marked")
        var plain = WordTapRecord()
        plain.startOwned(after: ".")
        plain.noteSpace(at: point)
        TestSupport.expectEqual(plain.finished, nil)
    }

    // MARK: The commit

    private static func setup(_ corrector: WordCorrecting) -> AutocorrectSetup {
        AutocorrectSetup(corrector: corrector, keys: AutocorrectRig.keys, params: .standard, secureTextEntry: false)
    }

    private static func record(_ word: String, after previous: String? = nil, space: TapPoint? = TapPoint(x: 150, y: 170))
        -> WordTapRecord {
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

    /// A split is the commit's correction, over the corrector's single-word one, under a fixed correction; the first word
    /// takes the typed word's case, the later one its own capital. No vowel rival or apostrophe twin is asked for it.
    private static func testASplitIsACorrectionInTheWordsCase() {
        let corrector = FakeCorrector(["seehow": "seahow"], alternatives: ["seehow": ["seahorse"]])
        corrector.splits = ["seehow": "see how", "iam": "i am", "alot": "al ot", "imfine": "i'm fine"]
        func review(_ word: String, autocapitalization: AutocapitalizationMode = .sentences) -> WordAutocorrect.Review? {
            WordAutocorrect.review(before: "x " + word, record: record(word), reverted: [], autocapitalization: autocapitalization,
                                   setup: setup(corrector))
        }
        TestSupport.expectEqual(review("seehow")?.correction?.replacement, "see how")
        TestSupport.expectEqual(review("seehow")?.choices, ["seehow", "see how", "seahorse"])
        // Capitals the field puts in (Intent guards: a name or an acronym typed by hand is held).
        TestSupport.expectEqual(review("Seehow", autocapitalization: .words)?.correction?.replacement, "See how")
        TestSupport.expectEqual(review("SEEHOW", autocapitalization: .allCharacters)?.correction?.replacement, "SEE HOW")
        TestSupport.expectEqual(review("iam")?.correction?.replacement, "I am")
        TestSupport.expectEqual(review("imfine")?.correction?.replacement, "I'm fine")
        TestSupport.expectEqual(review("alot")?.correction?.replacement, "a lot")
        TestSupport.expect(corrector.rivalCalls.isEmpty && corrector.twinCalls.isEmpty, "a rival or twin asked for a split")
        // Reverted and never-correct words, and chat words, are not asked about.
        TestSupport.expectEqual(WordAutocorrect.review(before: "x seehow", record: record("seehow"), reverted: ["seehow"],
                                                       setup: setup(corrector))?.correction, nil)
        let calls = corrector.splitCalls.count
        TestSupport.expectEqual(review("shoulda")?.correction, nil)
        TestSupport.expectEqual(corrector.splitCalls.count, calls)
    }

    /// While the run is typed, the strip marks the split a commit would make, beside the run quoted.
    private static func testTheTypingStripOffersTheSplit() {
        let corrector = FakeCorrector([:])
        corrector.predicted = ["seehow": WordPredictions(words: ["seahorse"], isWord: false, split: "see how")]
        let typing = WordAutocorrect.typingStrip(before: "x seehow", record: record("seehow"), reverted: [], setup: setup(corrector))
        TestSupport.expectEqual(typing?.strip, SwipeStrip(candidates: ["seehow", "see how", "seahorse"], inserted: 1,
                                                         live: SwipeStrip.Live(quoted: 0, marked: 1)))
        TestSupport.expect(corrector.rivalCalls.isEmpty && corrector.twinCalls.isEmpty, "a rival or twin asked for a split")
    }

    /// A merge only with the editor's leave (`merges`: the proxy shows both words), the space's point, both words of letters
    /// only, none of them kept as typed and the pair not reverted; never over a fixed correction. It is cased as the two
    /// words typed together, offers them and the merged word, and passes the second word's own correction to the corrector.
    private static func testAMergeFollowsTheCommitsRules() {
        let corrector = FakeCorrector(["atw": "ate"])
        corrector.merges = ["deli ate": "delicate", "deli atw": "delicate", "a out": "about", "lol ok": "lolook",
                            "deli cant": "delicant"]
        func review(_ word: String, after previous: String, space: TapPoint? = TapPoint(x: 150, y: 170), merges: Bool = true,
                    reverted: Set<String> = [], never: Set<String> = [],
                    autocapitalization: AutocapitalizationMode = .sentences) -> WordAutocorrect.Review? {
            WordAutocorrect.review(before: "x " + previous + " " + word, record: record(word, after: previous, space: space),
                                   reverted: reverted, neverCorrect: never, merges: merges,
                                   autocapitalization: autocapitalization, setup: setup(corrector))
        }
        let merged = review("ate", after: "deli")
        TestSupport.expectEqual(merged?.correction?.replacement, "delicate")
        TestSupport.expectEqual(merged?.correction?.typed, "deli ate")
        TestSupport.expectEqual(merged?.correction?.word, "deli ate")
        TestSupport.expectEqual(merged?.choices, ["deli ate", "delicate"])
        TestSupport.expectEqual(merged?.typed, "deli ate")
        TestSupport.expectEqual(corrector.mergeCalls.last?.context, "x ")
        TestSupport.expectEqual(corrector.mergeCalls.last?.space, TapPoint(x: 150, y: 170))
        TestSupport.expectEqual(corrector.mergeCalls.last?.correction, nil)
        TestSupport.expectEqual(review("atw", after: "deli")?.correction?.replacement, "delicate")
        TestSupport.expectEqual(corrector.mergeCalls.last?.correction, "ate")
        TestSupport.expectEqual(review("out", after: "A", autocapitalization: .words)?.correction?.replacement, "About")
        TestSupport.expectEqual(review("ATE", after: "DELI", autocapitalization: .allCharacters)?.correction?.replacement, "DELICATE")
        // Not without the editor's leave, a point, letters only, or for words kept as typed or a reverted pair.
        let calls = corrector.mergeCalls.count
        TestSupport.expectEqual(review("ate", after: "deli", merges: false)?.correction, nil)
        TestSupport.expectEqual(review("ate", after: "deli", space: nil)?.correction, nil)
        TestSupport.expectEqual(review("ate", after: "de'li")?.correction, nil)
        TestSupport.expectEqual(review("ate", after: "deli", reverted: ["deli"])?.correction, nil)
        TestSupport.expectEqual(review("ate", after: "deli", never: ["deli"])?.correction, nil)
        TestSupport.expectEqual(review("ate", after: "deli", reverted: ["deli ate"])?.correction, nil)
        TestSupport.expectEqual(review("ok", after: "lol")?.correction, nil)
        // A fixed correction is certain: "cant" is "can't". A split of the second word is passed as its correction.
        TestSupport.expectEqual(review("cant", after: "deli")?.correction?.replacement, "can't")
        TestSupport.expectEqual(corrector.mergeCalls.count, calls)
        corrector.splits = ["ause": "a use"]
        corrector.merges["be ause"] = "because"
        TestSupport.expectEqual(review("ause", after: "be")?.correction?.replacement, "because")
        TestSupport.expectEqual(corrector.mergeCalls.last?.correction, "a use")
    }

    // MARK: The editor

    /// "seehow" and a space: "see how ", one correction like any other. Delete right after puts "seehow" back, remembers it
    /// as reverted and offers never to correct it.
    private static func testASplitCommitsRevertsAndOffersNeverCorrect() {
        let rig = AutocorrectRig.typingASpace(after: "x", corrections: [:])
        rig.corrector.splits = ["seehow": "see how"]
        let root = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        rig.editor.useNeverCorrectStore(NeverCorrectStore(directory: NeverCorrectStore.directory(inContainer: root)))
        rig.tap("seehow")
        rig.press(.space)
        TestSupport.expectEqual(rig.text, "x see how ")
        TestSupport.expectEqual(rig.strip, SwipeStrip(candidates: ["seehow", "see how"], inserted: 1))
        rig.heldDelete()
        TestSupport.expectEqual(rig.text, "x seehow")
        TestSupport.expectEqual(rig.editor.revertedWords, ["seehow"])
        TestSupport.expectEqual(rig.editor.neverCorrectOffer, NeverCorrectOffer(word: "seehow", typed: "seehow"))
        rig.press(.space)
        TestSupport.expectEqual(rig.text, "x seehow ")
        // Before punctuation too, which goes after the second word.
        let marked = AutocorrectRig.typingASpace(after: "x", corrections: [:])
        marked.corrector.splits = ["seehow": "see how"]
        marked.autocapitalization = .words
        marked.tap("Seehow")
        marked.press(.character("?"))
        TestSupport.expectEqual(marked.text, "x See how?")
    }

    /// The space tapped high below "c" between "deli" and "ate", and a space: "delicate ", deleting both words and the space
    /// the keyboard typed. Delete right after puts "deli ate" back, the caret after it; the pair is not merged again, and
    /// nothing is offered to never correct.
    private static func testAMergeReplacesBothWordsAndRevertsToThem() {
        let rig = AutocorrectRig.typingASpace(after: "my", corrections: [:])
        rig.corrector.merges = ["deli ate": "delicate"]
        let root = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        rig.editor.useNeverCorrectStore(NeverCorrectStore(directory: NeverCorrectStore.directory(inContainer: root)))
        let point = TapPoint(x: 160, y: 171)
        rig.tap("deli")
        rig.tapSpace(at: point)
        rig.tap("ate")
        rig.press(.space)
        TestSupport.expectEqual(rig.text, "my delicate ")
        TestSupport.expectEqual(rig.corrector.mergeCalls.count, 1)
        TestSupport.expectEqual(rig.corrector.mergeCalls.first?.context, "my ")
        TestSupport.expectEqual(rig.corrector.mergeCalls.first?.previous, "deli")
        TestSupport.expectEqual(rig.corrector.mergeCalls.first?.space, point)
        TestSupport.expectEqual(rig.corrector.mergeCalls.first?.word, "ate")
        TestSupport.expectEqual(rig.strip, SwipeStrip(candidates: ["deli ate", "delicate"], inserted: 1))
        rig.heldDelete()
        TestSupport.expectEqual(rig.text, "my deli ate")
        TestSupport.expectEqual(rig.document.host.caret, "my deli ate".utf16.count)
        TestSupport.expectEqual(rig.editor.revertedWords, ["deli ate"])
        TestSupport.expectEqual(rig.editor.neverCorrectOffer, nil)
        rig.press(.space)
        TestSupport.expectEqual(rig.text, "my deli ate ")
        // A Return merges too, and arms no revert.
        let returned = AutocorrectRig.typingASpace(after: "my", corrections: [:])
        returned.corrector.merges = ["deli ate": "delicate"]
        returned.tap("deli")
        returned.tapSpace(at: point)
        returned.tap("ate")
        returned.press(.returnKey)
        TestSupport.expectEqual(returned.text, "my delicate\n")
        returned.heldDelete()
        TestSupport.expectEqual(returned.text, "my delicate")
    }

    /// The strip after a merge offers the two words typed and the merged word: choosing the two puts them back (a revert),
    /// choosing the merged word again undoes that.
    private static func testTheStripAfterAMergeChoosesEitherReading() {
        let rig = AutocorrectRig.typingASpace(after: "a", corrections: [:])
        rig.corrector.merges = ["deli ate": "delicate"]
        rig.tap("deli")
        rig.tapSpace(at: TapPoint(x: 160, y: 171))
        rig.tap("ate")
        rig.press(.space)
        rig.choose(0)
        TestSupport.expectEqual(rig.text, "a deli ate ")
        TestSupport.expectEqual(rig.editor.revertedWords, ["deli ate"])
        TestSupport.expectEqual(rig.editor.neverCorrectOffer, nil)
        rig.choose(1)
        TestSupport.expectEqual(rig.text, "a delicate ")
        TestSupport.expectEqual(rig.editor.revertedWords, [])
    }

    /// No merge unless the space was the space bar's tap on the letters layer right after the word, kept as typed, both
    /// words this keyboard's own throughout, in the same layout.
    private static func testAMergeNeedsTheSpaceTapAndTheWordsOwned() {
        func typed(_ between: (AutocorrectRig) -> Void, corrections: [String: String] = [:]) -> AutocorrectRig {
            let rig = AutocorrectRig.typingASpace(after: "x", corrections: corrections)
            rig.corrector.merges = ["deli ate": "delicate"]
            rig.tap("deli")
            between(rig)
            rig.tap("ate")
            rig.press(.space)
            return rig
        }
        // A space without a point (another layer, VoiceOver, soft taps off).
        let plain = typed { $0.press(.space) }
        TestSupport.expectEqual(plain.text, "x deli ate ")
        TestSupport.expect(plain.corrector.mergeCalls.isEmpty, "merged without a point")
        // The keys moved after the space.
        let moved = typed {
            $0.tapSpace(at: TapPoint(x: 160, y: 171))
            $0.editor.layoutChanged()
        }
        TestSupport.expectEqual(moved.text, "x deli ate ")
        // The word before was corrected at its space.
        let corrected = typed({ $0.tapSpace(at: TapPoint(x: 160, y: 171)) }, corrections: ["deli": "dell"])
        TestSupport.expectEqual(corrected.text, "x dell ate ")
        TestSupport.expect(corrected.corrector.mergeCalls.isEmpty, "merged a corrected word")
        // Another separator, a swipe, a caret move or a Delete and retyping of the space in between.
        let period = typed { $0.press(.character(".")); $0.press(.space) }
        TestSupport.expect(period.corrector.mergeCalls.isEmpty, "merged across a period")
        let swiped = AutocorrectRig.typingASpace(after: "x", corrections: [:])
        swiped.corrector.merges = ["deli ate": "delicate"]
        swiped.swipe(["deli"])
        swiped.tapSpace(at: TapPoint(x: 160, y: 171))
        swiped.tap("ate")
        swiped.press(.space)
        TestSupport.expect(swiped.corrector.mergeCalls.isEmpty, "merged a swiped word")
        let caret = typed {
            $0.tapSpace(at: TapPoint(x: 160, y: 171))
            $0.document.moveCaret(to: 0)
            $0.pump()
            $0.document.moveCaret(to: $0.text.utf16.count)
            $0.pump()
        }
        TestSupport.expect(caret.corrector.mergeCalls.isEmpty, "merged after a caret move")
        // A space refused because it was pressed in another identified field leaves no point.
        let refused = AutocorrectRig.typingASpace(after: "x", corrections: [:])
        refused.tap("deli")
        refused.press(.space)
        refused.editor.press(.space, field: UUID(), at: refused.tick(), now: refused.tick(), point: TapPoint(x: 160, y: 171))
        TestSupport.expectEqual(refused.text, "x deli ")
        TestSupport.expectEqual(refused.editor.wordTaps.finished?.space, nil)
        // A space deleted and typed again was meant, even tapped high: no merge.
        let retyped = typed {
            $0.tapSpace(at: TapPoint(x: 160, y: 171))
            $0.heldDelete()
            $0.tapSpace(at: TapPoint(x: 160, y: 171))
        }
        TestSupport.expectEqual(retyped.text, "x deli ate ")
        TestSupport.expect(retyped.corrector.mergeCalls.isEmpty, "merged after the space was deleted and typed again")
    }

    /// Owned is not enough: the proxy must show the word before, the space and the word, and the text after the caret it
    /// showed when the space was typed. A lagging or changed reading, or a caret the host moved without a report, merges
    /// nothing and deletes nothing it did not type.
    private static func testAMergeNeedsTheProxyToShowBothWords() {
        func typing() -> AutocorrectRig {
            let rig = AutocorrectRig.typingASpace(after: "x", corrections: [:])
            rig.corrector.merges = ["deli ate": "delicate"]
            rig.tap("deli")
            rig.tapSpace(at: TapPoint(x: 160, y: 171))
            return rig
        }
        // The host changed the word before, not reported yet.
        let changed = typing()
        changed.tap("ate")
        changed.document.host.hostDelete(5 ..< 6)
        changed.document.host.hostInsert("l", at: 5)
        changed.press(.space)
        TestSupport.expectEqual(changed.text, "x dell ate ")
        TestSupport.expect(changed.corrector.mergeCalls.isEmpty, "merged a word the proxy does not show")
        // The proxy shows the next word but not yet the space before it (late).
        let late = typing()
        late.tap("ate")
        late.document.lateBefore = .some("x deliate")
        late.press(.space)
        late.document.lateBefore = nil
        TestSupport.expect(late.corrector.mergeCalls.isEmpty, "merged without the space shown")
        // The host moved the caret right after an earlier copy of both words, not reported yet: the same text before the
        // caret, other text after it.
        let copy = AutocorrectRig("q deli ate z", corrections: [:])
        copy.corrector.merges = ["deli ate": "delicate"]
        copy.press(.space)
        copy.tap("deli")
        copy.tapSpace(at: TapPoint(x: 160, y: 171))
        copy.tap("ate")
        TestSupport.expectEqual(copy.text, "q deli ate z deli ate")
        copy.document.host.moveCaret(to: 10)
        copy.press(.space)
        TestSupport.expectEqual(copy.text, "q deli ate  z deli ate")
        TestSupport.expect(copy.corrector.mergeCalls.isEmpty, "merged an earlier copy")
    }
}
