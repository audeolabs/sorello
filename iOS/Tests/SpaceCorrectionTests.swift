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
            ("aLetterTappedForTheSpaceAboveTheSpaceBarSplits", testALetterTappedForTheSpaceAboveTheSpaceBarSplits),
            ("partsTypedWithAnApostropheKeepIt", testPartsTypedWithAnApostropheKeepIt),
            ("aRunOfThreeCommonWordsSplitsIntoThem", testARunOfThreeCommonWordsSplitsIntoThem),
            ("aRunWithATypoInOneWordSplits", testARunWithATypoInOneWordSplits),
            ("aLongRunWithATypoSplitsWhileAnExactCompoundStays", testALongRunWithATypoSplitsWhileAnExactCompoundStays),
            ("aSlippedSpaceWithATypoSplitsAndPrefersExactSlipped", testASlippedSpaceWithATypoSplitsAndPrefersExactSlipped),
            ("anApostropheInTheExactHalfOfATypoSplitIsKept", testAnApostropheInTheExactHalfOfATypoSplitIsKept),
            ("aLongExactRunSplitsAndTypoSplitRespectsFullSingleWord", testALongExactRunSplitsAndTypoSplitRespectsFullSingleWord),
            ("threeLetterRunsSplitOnlyIntoShortFunctionWords", testThreeLetterRunsSplitOnlyIntoShortFunctionWords),
            ("aSpaceForNoLetterMerges", testASpaceForNoLetterMerges),
            ("twoCommonWordsMergeOnlyAtTheCommonPairRatio", testTwoCommonWordsMergeOnlyAtTheCommonPairRatio),
            ("aSpaceOneLetterOffMoves", testASpaceOneLetterOffMoves),
            ("aWordCorrectedAtItsSpaceMergesAsTyped", testAWordCorrectedAtItsSpaceMergesAsTyped),
            ("theRecordKeepsAWordCorrectedAtItsSpace", testTheRecordKeepsAWordCorrectedAtItsSpace),
            ("aMergeAfterACorrectionReplacesWhatWasShown", testAMergeAfterACorrectionReplacesWhatWasShown),
            ("aSplitOfThreeLettersTypedWithACapitalIsNotMade", testASplitOfThreeLettersTypedWithACapitalIsNotMade),
            ("aCorrectionAcrossASpaceKeepsNoWordAsTyped", testACorrectionAcrossASpaceKeepsNoWordAsTyped),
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
                              _ word: String, correction: String? = nil, shown: String? = nil) -> String? {
        corrector.merge(context: context, previous: previous, points: taps(previous), shown: shown, space: space, word: word,
                        wordPoints: taps(word), correction: correction, keys: keys, params: .standard)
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

    /// Never a lexicon word (even "seehow" made one), a run shorter than `splitLength` (but a three-letter run into "a" or
    /// "i" and a short function word), a part of one letter other than "a" and "i", the same word twice or an archaic form.
    private static func testLexiconWordsShortRunsAndOddPartsNeverSplit() {
        TestSupport.expectEqual(Autocorrector.splitLength, 4)
        let known = AutocorrectCoreTests.make([("see", 200), ("how", 200), ("seehow", 1)], ["see": 0.1, "how": 0.1, "seehow": 1e-6],
                                              byPrevious: ["see": ["how": 0.9]])
        TestSupport.expectEqual(split(known, "", "seehow"), nil)
        let short = AutocorrectCoreTests.make([("is", 200), ("a", 200), ("an", 200), ("ox", 200)],
                                              ["is": 0.2, "a": 0.2, "an": 0.1, "ox": 0.2],
                                              byPrevious: ["is": ["a": 0.9, "an": 0.9], "ox": ["a": 0.9]])
        // Contract change: a three-letter run splits into "a" or "i" and a short function word ("isa" → "is a"), never into
        // another word ("oxa").
        TestSupport.expectEqual(split(short, "", "isa"), "is a")
        TestSupport.expectEqual(split(short, "", "oxa"), nil)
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
        // Only a lexicon word, of at least `mergeLength` letters, letters only, with a space bar in the keys. Contract change:
        // three letters when a word is a single letter other than "a" and "i" ("a n d" → "and"), never from two words that
        // are ("a n i").
        TestSupport.expectEqual(Autocorrector.mergeLength, 4)
        let short = AutocorrectCoreTests.make([("a", 200), ("an", 200), ("d", 1), ("and", 200), ("i", 200), ("ani", 200)],
                                              ["and": 0.5, "ani": 0.5], byPrevious: ["a": ["d": 1e-6, "i": 1e-6]])
        TestSupport.expectEqual(merge(short, "", "a", high("n"), "d"), "and")
        TestSupport.expectEqual(merge(short, "", "a", high("n"), "i"), nil)
        TestSupport.expectEqual(merge(corrector, "", "de'li", high("c"), "ate"), nil)
        TestSupport.expectEqual(corrector.merge(context: "", previous: "deli", points: taps("deli"), shown: nil, space: high("c"),
                                                word: "ate", wordPoints: taps("ate"), correction: nil,
                                                keys: keys.filter { $0.action != .space },
                                                params: .standard), nil)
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

    // MARK: More missed spaces

    /// The centre of `letter`'s key: a letter tapped as meant.
    private static func centre(_ letter: Character) -> (x: Double, y: Double) { (frame(letter).midX, frame(letter).midY) }

    /// A bottom-row letter above the space bar, tapped in its middle between two words, may be the space bar aimed at and
    /// slipped up onto it (`slipSpace`): the split pays the slip, not the touch model's far tail. A letter past the space
    /// bar's end ("m" on this layout) never is.
    private static func testALetterTappedForTheSpaceAboveTheSpaceBarSplits() {
        TestSupport.expectEqual(Autocorrector.slipSpace, 0.3)
        let corrector = seeHow(how: 0.05)
        var points = taps("seebhow")
        points[3] = centre("b")
        TestSupport.expectEqual(split(corrector, "", "seebhow", points), "see how")
        TestSupport.expectEqual(split(corrector, "", "seemhow"), nil)
        // Its top edge, far from the space bar, is the letter.
        points = taps("seebhow")
        points[3] = (frame("b").midX, frame("b").y + 1)
        TestSupport.expectEqual(split(corrector, "", "seebhow", points), nil)
        // The letter typed is kept unless the split without it beats the split with it by `slipOverLetters`.
        TestSupport.expectEqual(Autocorrector.slipOverLetters, 20)
        func soCall(_ call: Double) -> Autocorrector {
            AutocorrectCoreTests.make([("so", 200), ("call", 200), ("all", 200)], ["so": 0.1, "call": 0.01, "all": 0.01],
                                      byPrevious: ["so": ["all": 0.5, "call": call]])
        }
        TestSupport.expectEqual(split(soCall(0.05), "", "socall"), "so call")
        TestSupport.expectEqual(split(soCall(0.001), "", "socall"), "so all")
    }

    /// A part typed with an apostrophe is that form exactly ("i'mgoing" → "i'm going"); a part typed without one may be any form
    /// of its letters ("dontknow" → "don't know").
    private static func testPartsTypedWithAnApostropheKeepIt() {
        let corrector = AutocorrectCoreTests.make([("i'm", 200), ("going", 200), ("don't", 200), ("know", 200), ("well", 200),
                                                   ("we'll", 200), ("go", 200)],
                                                  ["i'm": 0.05, "going": 0.05, "don't": 0.05, "know": 0.05, "well": 0.05, "we'll": 0.05,
                                                   "go": 0.05],
                                                  byPrevious: ["i'm": ["going": 0.5], "don't": ["know": 0.5], "well": ["go": 0.5],
                                                               "we'll": ["go": 0.01]])
        TestSupport.expectEqual(split(corrector, "", "i'mgoing"), "i'm going")
        TestSupport.expectEqual(split(corrector, "", "don'tknow"), "don't know")
        TestSupport.expectEqual(split(corrector, "", "dontknow"), "don't know")
        // "well go" is likelier, but the apostrophe was typed.
        TestSupport.expectEqual(split(corrector, "", "we'llgo"), "we'll go")
        TestSupport.expectEqual(split(corrector, "", "wellgo"), "well go")
    }

    /// A run of at least `threeWordLength` letters of three common words, both spaces left out (log `pOmit` + log
    /// `secondOmit`), is them when they beat keeping it by `threeWordRatio` and beat every split into two; never with a rare
    /// word (`commonFrequency`).
    private static func testARunOfThreeCommonWordsSplitsIntoThem() {
        TestSupport.expectEqual(Autocorrector.threeWordLength, 6)
        TestSupport.expectEqual(Autocorrector.commonFrequency, 80)
        TestSupport.expectEqual(Autocorrector.secondOmit, 0.1)
        let entries = [("on", 200), ("the", 200), ("way", 200), ("let", 200), ("me", 200), ("know", 200), ("onthe", 1)]
        let probs = ["on": 0.1, "the": 0.05, "way": 0.05, "let": 0.1, "me": 0.05, "know": 0.05, "onthe": 1e-6]
        let corrector = AutocorrectCoreTests.make(entries, probs, byPrevious: ["on": ["the": 0.9], "the": ["way": 0.9],
                                                                              "let": ["me": 0.9], "me": ["know": 0.9]])
        TestSupport.expectEqual(split(corrector, "", "ontheway"), "on the way")
        TestSupport.expectEqual(split(corrector, "", "letmeknow"), "let me know")
        // A likelier split into two wins.
        let two = AutocorrectCoreTests.make(entries, probs.merging(["onthe": 0.05]) { $1 },
                                            byPrevious: ["on": ["the": 0.01], "the": ["way": 0.9], "onthe": ["way": 0.9]])
        TestSupport.expectEqual(split(two, "", "ontheway"), "onthe way")
        // A rare word never is one of three.
        let rare = AutocorrectCoreTests.make([("on", 200), ("the", 200), ("way", 10)], probs,
                                             byPrevious: ["on": ["the": 0.9], "the": ["way": 0.9]])
        TestSupport.expectEqual(split(rare, "", "ontheway"), nil)
    }

    /// When no split typed exactly wins, a run of at least `typoSplitLength` letters may be two common words with its space
    /// left out and a one-edit typo in one of them ("seehwo" → "see how"), scored with that word's channel, by
    /// `typoSplitRatio` against keeping it. Never with a rare word, or a typo in a part shorter than `typoPartLength`.
    private static func testARunWithATypoInOneWordSplits() {
        TestSupport.expectEqual(Autocorrector.typoSplitLength, 6)
        let entries = [("see", 200), ("how", 200), ("thank", 200), ("you", 200)]
        let probs = ["see": 0.2, "how": 0.1, "thank": 0.2, "you": 0.1]
        let corrector = AutocorrectCoreTests.make(entries, probs, unknown: 1e-4, byPrevious: ["see": ["how": 0.9], "thank": ["you": 0.9]])
        TestSupport.expectEqual(split(corrector, "", "seehwo"), "see how")
        TestSupport.expectEqual(split(corrector, "", "thankyuo"), "thank you")
        TestSupport.expectEqual(split(corrector, "", "sewhow"), "see how")
        // Two typos, or a rare word, stay.
        TestSupport.expectEqual(split(corrector, "", "sewhwo"), nil)
        let rare = AutocorrectCoreTests.make([("see", 200), ("how", 10)], probs, unknown: 1e-4, byPrevious: ["see": ["how": 0.9]])
        TestSupport.expectEqual(split(rare, "", "seehwo"), nil)
        // A typo in a two-letter part is too easy to make a word of.
        let short = AutocorrectCoreTests.make([("thank", 200), ("to", 200)], ["thank": 0.2, "to": 0.1], unknown: 1e-4,
                                              byPrevious: ["thank": ["to": 0.9]])
        TestSupport.expectEqual(split(short, "", "thanktp"), nil)
    }

    /// Above `typoSplitLength` (6), a run that has no exact omitted-space split into two common words gets a length credit of
    /// `typoSplitCredit` per letter (capped at `typoSplitMaxCredit`), so longer content-word runs with a typo ("keyboardtodat",
    /// "keybpardtoday") split while a short 6-letter run at the same word probabilities stays kept, and an exact two-word
    /// compound ("facetime") is never rewritten into a typo split when kept.
    private static func testALongRunWithATypoSplitsWhileAnExactCompoundStays() {
        TestSupport.expectEqual(Autocorrector.typoSplitCredit, 2.0)
        TestSupport.expectEqual(Autocorrector.typoSplitMaxCredit, 14.0)
        let entries = [("keyboard", 120), ("today", 150), ("see", 150), ("how", 150),
                       ("face", 150), ("time", 150), ("fast", 150)]
        // With AutocorrectParams.standard (logOOV = log 1e-3, unknown = 1e-3), P(w1) * P(w2 | w1) = 5e-4 is too low for a
        // 6-letter typo split (credit 0), and clears the 13-letter length credit (14 nats).
        let probs = ["keyboard": 0.01, "today": 0.05, "see": 0.01, "how": 0.05,
                     "face": 1e-4, "time": 1e-4, "fast": 0.5]
        let corrector = AutocorrectCoreTests.make(entries, probs, unknown: 1e-3,
                                                  byPrevious: ["keyboard": ["today": 0.05], "see": ["how": 0.05],
                                                               "face": ["time": 1e-4], "fast": ["time": 0.5]])
        TestSupport.expectEqual(split(corrector, "", "keyboardtodat"), "keyboard today")
        TestSupport.expectEqual(split(corrector, "", "keybpardtoday"), "keyboard today")
        // Same word probabilities at 6 letters: no length credit, stays kept.
        TestSupport.expectEqual(split(corrector, "", "seehwo"), nil)
        // Exact common compound ("face" + "time") kept by Tier 1 is never turned into a typo split ("fast time").
        TestSupport.expectEqual(split(corrector, "", "facetime"), nil)
    }

    /// A bottom-row letter over the space bar tapped for the space with a typo in one common half ("keyboardntodat" → "keyboard
    /// today") splits, respecting `slipOverLetters` over a letter-preserving typo split and never dropping a letter off the
    /// bottom row ("keyboardqtodat"). An exact slipped-space split of two common words ("withdrawalnslip" → "withdrawal slip")
    /// shares the same length budget so it always beats inventing a typo ("withdrawals slip").
    private static func testASlippedSpaceWithATypoSplitsAndPrefersExactSlipped() {
        let entries = [("keyboard", 120), ("today", 150), ("withdrawal", 100), ("withdrawals", 100), ("slip", 120),
                       ("then", 200), ("the", 200), ("game", 160)]
        let probs = ["keyboard": 0.01, "today": 0.05, "withdrawal": 0.01, "withdrawals": 0.01, "slip": 0.05,
                     "then": 0.05, "the": 0.05, "game": 0.05]
        let corrector = AutocorrectCoreTests.make(entries, probs, unknown: 1e-3,
                                                  byPrevious: ["keyboard": ["today": 0.05],
                                                               "withdrawal": ["slip": 0.01],
                                                               "withdrawals": ["slip": 0.05],
                                                               "then": ["game": 0.1], "the": ["game": 0.2]])
        TestSupport.expectEqual(split(corrector, "", "keyboardntodat"), "keyboard today")
        // Non-bottom-row letter ('q') is never dropped as a slipped space in a typo split.
        TestSupport.expectEqual(split(corrector, "", "keyboardqtodat"), nil)
        // Exact slipped-space split beats a 1-typo slipped-space reading.
        TestSupport.expectEqual(split(corrector, "", "withdrawalnslip"), "withdrawal slip")
        // Letter-preserving typo split ("then game") beats a slipped-space one ("the game") when the slip lacks `slipOverLetters`.
        TestSupport.expectEqual(split(corrector, "", "tehngame"), "then game")
    }

    /// A typo split keeps an apostrophe typed in its exact half ("i'mgoign" → "i'm going", "i'mbgoign" → "i'm going"), and
    /// never fuzzy-matches a half that carries an apostrophe.
    private static func testAnApostropheInTheExactHalfOfATypoSplitIsKept() {
        let entries = [("i'm", 200), ("going", 200), ("don't", 200), ("know", 200)]
        let probs = ["i'm": 0.05, "going": 0.05, "don't": 0.05, "know": 0.05]
        let corrector = AutocorrectCoreTests.make(entries, probs, unknown: 1e-4,
                                                  byPrevious: ["i'm": ["going": 0.5], "don't": ["know": 0.5]])
        TestSupport.expectEqual(split(corrector, "", "i'mgoign"), "i'm going")
        TestSupport.expectEqual(split(corrector, "", "don'tknwo"), "don't know")
        var slipped = taps("i'mbgoign")
        slipped[3] = low("b")
        TestSupport.expectEqual(split(corrector, "", "i'mbgoign", slipped), "i'm going")
        // Apostrophe inside the mistyped half: not typo-split.
        TestSupport.expectEqual(split(corrector, "", "i'mgoi'ng"), nil)
    }

    /// Above `longSplitLength` (11), an exact omitted-space run ("batterycharge") gets `longSplitCredit` per letter (capped at
    /// `longSplitMaxCredit`) while a shorter 10-letter compound ("smartwatch") keeps the flat bar. A typo split competes against
    /// the full single-word score (including the built-in spelling channel), so a misspelled single word ("independant" →
    /// "independent") is never split into two words ("in dependent").
    private static func testALongExactRunSplitsAndTypoSplitRespectsFullSingleWord() {
        TestSupport.expectEqual(Autocorrector.longSplitLength, 11)
        TestSupport.expectEqual(Autocorrector.longSplitCredit, 1.5)
        TestSupport.expectEqual(Autocorrector.longSplitMaxCredit, 8.0)
        let entries = [("battery", 130), ("charge", 130), ("smart", 130), ("watch", 130)]
        // With AutocorrectParams.standard (logOOV = log 1e-3, unknown = 1e-3, pOmit = 0.01), P(w1) * P(w2) = 1e-4 gives
        // odds 1.0 (< marginOOV 3), so 10-letter "smartwatch" stays kept while 13-letter "batterycharge" gets 3.0 nats of
        // length credit and splits.
        let probs = ["battery": 0.01, "charge": 0.01, "smart": 0.01, "watch": 0.01]
        let exact = AutocorrectCoreTests.make(entries, probs, unknown: 1e-3,
                                              byPrevious: ["battery": ["charge": 0.01], "smart": ["watch": 0.01]])
        TestSupport.expectEqual(split(exact, "", "batterycharge"), "battery charge")
        TestSupport.expectEqual(split(exact, "", "smartwatch"), nil)
        // With refinements on, "independant" has a strong single-word spelling correction ("independent"); a typo split
        // ("in dependent") must not steal it even though "independent" is a non-neighbor vowel substitution ('a' for 'e').
        let lex = AutocorrectCoreTests.lexicon([("independent", 150), ("dependent", 130), ("in", 220)])
        let lm = AutocorrectCoreTests.FakeModel(["independent": 0.02, "dependent": 0.01, "in": 0.1], unknown: 1e-3,
                                                byPrevious: ["in": ["dependent": 0.01]])
        let refined = Autocorrector(lexicon: lex, model: lm, touch: AutocorrectCoreTests.touch, guards: .standard, refinements: .standard)
        let review = refined.review(context: "", word: "independant", points: taps("independant"), keys: keys,
                                    params: .standard, limit: 3)
        TestSupport.expectEqual(review.correction, "independent")
        TestSupport.expectEqual(review.split, nil)
    }

    /// A run of three letters splits only into "a" or "i" and a short function word (`shortSplitWords`), its space left out,
    /// by `shortSplitRatio` against keeping it.
    private static func testThreeLetterRunsSplitOnlyIntoShortFunctionWords() {
        TestSupport.expectEqual(Autocorrector.shortSplitRatio, 25)
        let corrector = AutocorrectCoreTests.make([("i", 200), ("am", 200), ("of", 200), ("a", 200), ("ab", 200)],
                                                  ["i": 0.1, "am": 0.1, "of": 0.1, "a": 0.1, "ab": 0.1],
                                                  byPrevious: ["i": ["am": 0.5], "of": ["a": 0.5], "ab": ["i": 0.5]])
        TestSupport.expectEqual(split(corrector, "", "iam"), "i am")
        TestSupport.expectEqual(split(corrector, "", "ofa"), "of a")
        TestSupport.expectEqual(split(corrector, "", "abi"), nil)
        // Short of the margin: 1e4 × 0.1 × P(am | i) × pOmit is 10 at P(am | i) = 0.01.
        let unlikely = AutocorrectCoreTests.make([("i", 200), ("am", 200)], ["i": 0.1, "am": 0.1], byPrevious: ["i": ["am": 0.01]])
        TestSupport.expectEqual(split(unlikely, "", "iam"), nil)
    }

    // MARK: More accidental spaces

    /// A space tapped where none was meant ("to morrow"): the two words as one lexicon word, paying log `pInsert` for the
    /// space, by `mergeRatio` when either word is outside the lexicon and by `knownPairRatio` when both are lexicon words. Never
    /// a pair in `keptPairs`, or after "a" or "i" when both are words.
    private static func testASpaceForNoLetterMerges() {
        TestSupport.expectEqual(Autocorrector.knownPairRatio, 100)
        let centreSpace = (spaceBar.midX, spaceBar.midY)
        func corrector(morrow: Double) -> Autocorrector {
            AutocorrectCoreTests.make([("to", 200), ("morrow", 10), ("tomorrow", 200), ("address", 200), ("every", 200), ("day", 200),
                                       ("everyday", 100), ("a", 200), ("bout", 10), ("about", 200)],
                                      ["to": 0.05, "morrow": 1e-5, "tomorrow": 0.01, "address": 0.01, "every": 0.01, "day": 0.01,
                                       "everyday": 0.01, "a": 0.05, "bout": 1e-5, "about": 0.1],
                                      byPrevious: ["to": ["morrow": morrow], "every": ["day": 1e-6], "a": ["bout": 1e-7]])
        }
        // Both outside the lexicon.
        TestSupport.expectEqual(merge(corrector(morrow: 1e-7), "", "addre", centreSpace, "ss"), "address")
        // Both words: 100 to 1, and not 67 to 1 (enough for `mergeRatio`).
        TestSupport.expectEqual(merge(corrector(morrow: 1e-7), "", "to", centreSpace, "morrow"), "tomorrow")
        TestSupport.expectEqual(merge(corrector(morrow: 3e-5), "", "to", centreSpace, "morrow"), nil)
        // A second word of one letter merges without a letter for the space only after a word outside the lexicon: "agai n"
        // is "again", "than k" is not "thank". A first word of one letter, before a lexicon word, as if both were words.
        let lone = AutocorrectCoreTests.make([("than", 200), ("thank", 200), ("again", 200), ("inner", 200), ("dinner", 200)],
                                             ["than": 1e-4, "thank": 0.1, "again": 0.1, "inner": 1e-3, "dinner": 0.1])
        TestSupport.expectEqual(merge(lone, "", "than", centreSpace, "k"), nil)
        TestSupport.expectEqual(merge(lone, "", "agai", centreSpace, "n"), "again")
        TestSupport.expectEqual(merge(lone, "", "d", centreSpace, "inner"), "dinner")
        // A split of the second word, its space left out, pays for it: "to gether" read as "to get her" costs log pOmit.
        let together = AutocorrectCoreTests.make([("to", 200), ("get", 200), ("her", 200), ("together", 200)],
                                                 ["to": 0.05, "get": 0.01, "her": 0.01, "together": 0.5],
                                                 byPrevious: ["to": ["get": 0.5], "get": ["her": 0.5]])
        TestSupport.expectEqual(merge(together, "", "to", centreSpace, "gether", correction: "get her"), "together")
        // Typed without an apostrophe, merged without one when the letters have such a form, however likely the other.
        let lands = AutocorrectCoreTests.make([("la", 200), ("lands", 100), ("land's", 100)], ["la": 1e-3, "lands": 1e-3, "land's": 0.1])
        TestSupport.expectEqual(merge(lands, "", "la", centreSpace, "nds"), "lands")
        // Kept apart.
        TestSupport.expect(Autocorrector.keptPairs.contains("every day"), "every day is kept")
        TestSupport.expectEqual(merge(corrector(morrow: 1e-7), "", "every", centreSpace, "day"), nil)
        TestSupport.expectEqual(merge(corrector(morrow: 1e-7), "", "a", centreSpace, "bout"), nil)
    }

    /// Two common words of four letters or more ("earth quakes") were typed as two: merged across a space that stands for
    /// no letter only at `commonPairRatio`, however much likelier the word model finds the compound. A rarer word, or a
    /// shorter one, merges at `knownPairRatio` as before.
    private static func testTwoCommonWordsMergeOnlyAtTheCommonPairRatio() {
        TestSupport.expectEqual(Autocorrector.commonPairRatio, 10_000)
        TestSupport.expectEqual(Autocorrector.commonPairLength, 4)
        TestSupport.expectEqual(Autocorrector.commonPairFrequency, 60)
        let centreSpace = (spaceBar.midX, spaceBar.midY)
        // Odds of the compound: pInsert (0.01) × P(earthquakes) / (P(earth) × P(quakes | earth)) = 1e-4 / quakes.
        func corrector(quakes: Double, frequency: Int = 67) -> Autocorrector {
            AutocorrectCoreTests.make([("earth", 129), ("quakes", frequency), ("earthquakes", 104)],
                                      ["earth": 0.01, "quakes": 1e-4, "earthquakes": 0.01], byPrevious: ["earth": ["quakes": quakes]])
        }
        TestSupport.expectEqual(merge(corrector(quakes: 2e-6), "", "earth", centreSpace, "quakes"), nil)
        TestSupport.expectEqual(merge(corrector(quakes: 5e-9), "", "earth", centreSpace, "quakes"), "earthquakes")
        // Not common: 100 to 1.
        TestSupport.expectEqual(merge(corrector(quakes: 2e-6, frequency: 59), "", "earth", centreSpace, "quakes"), "earthquakes")
    }

    /// The space typed one letter early or late ("th ecar", "thec ar"): the two words with the space moved, paying log
    /// `pTranspose`, by `mergeRatio` when either word typed is outside the lexicon and by `knownPairRatio` when both are words.
    private static func testASpaceOneLetterOffMoves() {
        let centreSpace = (spaceBar.midX, spaceBar.midY)
        func corrector(he: Double) -> Autocorrector {
            AutocorrectCoreTests.make([("the", 200), ("car", 200), ("fort", 100), ("he", 200), ("for", 200)],
                                      ["the": 0.1, "car": 0.01, "fort": 1e-4, "he": 0.01, "for": 0.05],
                                      byPrevious: ["the": ["car": 0.1], "fort": ["he": he], "for": ["the": 0.2]])
        }
        TestSupport.expectEqual(merge(corrector(he: 1e-3), "", "th", centreSpace, "ecar"), "the car")
        TestSupport.expectEqual(merge(corrector(he: 1e-3), "", "thec", centreSpace, "ar"), "the car")
        // Never from a word typed of one letter: "hote l" is not "hot el".
        let single = AutocorrectCoreTests.make([("hot", 200), ("el", 200)], ["hot": 0.1, "el": 0.1], byPrevious: ["hot": ["el": 0.5]])
        TestSupport.expectEqual(merge(single, "", "hote", centreSpace, "l"), nil)
        // Two words as typed: 100 to 1.
        TestSupport.expectEqual(merge(corrector(he: 1e-2), "", "fort", centreSpace, "he"), nil)
        TestSupport.expectEqual(merge(corrector(he: 1e-5), "", "fort", centreSpace, "he"), "for the")
    }

    /// The word before the space was corrected at it ("di" → "do"): the merge is of the word as typed ("di ner" → "dinner"), and
    /// what the correction put in is a reading to beat, with its channel from the taps.
    private static func testAWordCorrectedAtItsSpaceMergesAsTyped() {
        func corrector(ner: Double) -> Autocorrector {
            AutocorrectCoreTests.make([("do", 200), ("dinner", 200), ("net", 200), ("ner", 200)],
                                      ["do": 0.5, "dinner": 1e-4, "net": 0.01, "ner": 1e-4], byPrevious: ["do": ["net": 1e-3, "ner": ner]])
        }
        let space = high("n")
        TestSupport.expectEqual(merge(corrector(ner: 1e-4), "", "di", space, "ner", correction: "net", shown: "do"), "dinner")
        // The reading shown, likely enough, keeps them.
        TestSupport.expectEqual(merge(corrector(ner: 0.9), "", "di", space, "ner", shown: "do"), nil)
    }

    /// A space a commit key typed after correcting the word keeps, with the space bar's point, the word as typed (its points
    /// and separator) and the text the correction put in; the proxy must show that text, the space and the next word. Gone
    /// without a point, when the keys move, and when the space's Delete takes the shown word back.
    private static func testTheRecordKeepsAWordCorrectedAtItsSpace() {
        let point = TapPoint(x: 150, y: 170)
        func typed(_ before: WordTapRecord, shown: String, point: TapPoint? = point) -> WordTapRecord {
            var record = before
            record.edited(deleted: before.entries.count, inserted: shown + " ")
            record.noteCorrectedSpace(at: point, typed: before, shown: shown)
            return record
        }
        var typedWord = WordTapRecord()
        typedWord.startOwned(after: " ")
        for letter in "di" { typedWord.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
        var record = typed(typedWord, shown: "do")
        TestSupport.expectEqual(record.finished?.space, point)
        TestSupport.expectEqual(record.finished?.corrected?.entries, typedWord.entries)
        TestSupport.expectEqual(record.finished?.corrected?.shown, "do")
        for letter in "ner" { record.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
        TestSupport.expect(record.finishedIsShown(before: "x do ner"), "shown")
        TestSupport.expect(!record.finishedIsShown(before: "x di ner"), "the word as typed is not what is shown")
        // A split's words stand for the last of them.
        var eveni = WordTapRecord()
        eveni.startOwned(after: " ")
        for letter in "eveni" { eveni.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
        var split = typed(eveni, shown: "even I")
        TestSupport.expectEqual(split.finished?.corrected?.shown, "even I")
        split.edited(deleted: 0, inserted: "g")
        TestSupport.expect(split.finishedIsShown(before: "x even I g"), "a split shown")
        // No point: nothing kept.
        TestSupport.expectEqual(typed(typedWord, shown: "do", point: nil).finished?.corrected, nil)
        // The keys moved.
        record = typed(typedWord, shown: "do")
        record.forgetPoints()
        TestSupport.expectEqual(record.finished?.space, nil)
        TestSupport.expect(record.finished?.corrected?.entries.allSatisfy { $0.point == nil } == true, "points kept")
        // Delete of the space: the shown word is the record again, as typed by the correction.
        record = typed(typedWord, shown: "do")
        record.edited(deleted: 1, inserted: "")
        TestSupport.expectEqual(record.text, "do")
        TestSupport.expectEqual(record.finished, nil)
    }

    /// In the editor: "di" corrected to "do" at a space tapped high below "n", then "ner": the merge asks about "di" with "do"
    /// shown, deletes "do ner" and puts "dinner". Delete right after puts back "do ner", as it was shown.
    private static func testAMergeAfterACorrectionReplacesWhatWasShown() {
        let rig = AutocorrectRig.typingASpace(after: "x", corrections: ["di": "do"])
        rig.corrector.merges = ["di ner": "dinner"]
        let point = TapPoint(x: 160, y: 171)
        rig.tap("di")
        rig.tapSpace(at: point)
        TestSupport.expectEqual(rig.text, "x do ")
        rig.tap("ner")
        rig.press(.space)
        TestSupport.expectEqual(rig.text, "x dinner ")
        TestSupport.expectEqual(rig.corrector.mergeCalls.last?.previous, "di")
        TestSupport.expectEqual(rig.corrector.mergeCalls.last?.shown, "do")
        TestSupport.expectEqual(rig.corrector.mergeCalls.last?.space, point)
        TestSupport.expectEqual(rig.corrector.mergePoints.last?.count, 2)
        TestSupport.expectEqual(rig.strip, SwipeStrip(candidates: ["do ner", "dinner"], inserted: 1))
        rig.heldDelete()
        TestSupport.expectEqual(rig.text, "x do ner")
        TestSupport.expectEqual(rig.editor.revertedWords, ["di ner"])
        // A correction at a space without a point (another layer) keeps nothing to merge.
        let plain = AutocorrectRig.typingASpace(after: "x", corrections: ["di": "do"])
        plain.corrector.merges = ["di ner": "dinner"]
        plain.tap("di")
        plain.press(.space)
        plain.tap("ner")
        plain.press(.space)
        TestSupport.expectEqual(plain.text, "x do ner ")
        TestSupport.expect(plain.corrector.mergeCalls.isEmpty, "merged without a point")
        // A Delete of the corrected word's space reverts the correction: no merge across the space typed again.
        let reverted = AutocorrectRig.typingASpace(after: "x", corrections: ["di": "do"])
        reverted.corrector.merges = ["di ner": "dinner"]
        reverted.tap("di")
        reverted.tapSpace(at: point)
        reverted.heldDelete()
        TestSupport.expectEqual(reverted.text, "x di")
        reverted.tapSpace(at: point)
        reverted.tap("ner")
        reverted.press(.space)
        TestSupport.expectEqual(reverted.text, "x di ner ")
    }

    /// A commit that corrected across a space (a retroactive repair, a moved space) keeps no word as typed with its space:
    /// its record owns only the second word, so a later merge would delete the first word too ("one of them" then "selves"
    /// must never lose "of"). After a merge no word is finished: a Delete of its space takes nothing back, and the next word
    /// merges with nothing.
    private static func testACorrectionAcrossASpaceKeepsNoWordAsTyped() {
        let point = TapPoint(x: 160, y: 171)
        // "one if them" repaired to "one of them" at the space after "them", then "selves".
        let repaired = AutocorrectRig.typingASpace(after: "x", corrections: [:])
        repaired.corrector.reviewRivals = ["if": [RetroactiveCandidate(form: "of", logOdds: log(2), isTwin: false)]]
        repaired.corrector.repairs = ["if them": "of"]
        repaired.corrector.merges = ["them selves": "themselves", "if selves": "ifselves", "of them selves": "themselves"]
        for word in ["one", "if", "them"] {
            repaired.tap(word)
            repaired.tapSpace(at: point)
        }
        TestSupport.expectEqual(repaired.text, "x one of them ")
        TestSupport.expectEqual(repaired.editor.wordTaps.finished?.corrected, nil)
        TestSupport.expectEqual(repaired.editor.wordTaps.finished?.space, nil)
        let asked = repaired.corrector.mergeCalls.count
        repaired.tap("selves")
        repaired.tapSpace(at: point)
        TestSupport.expectEqual(repaired.text, "x one of them selves ")
        TestSupport.expect(repaired.corrector.mergeCalls.count == asked,
                           "merged across a repair: \(repaired.corrector.mergeCalls.dropFirst(asked))")
        // "th ecar" with the space moved to "the car", then "s": nothing is finished, nothing merges with "s".
        let moved = AutocorrectRig.typingASpace(after: "x", corrections: [:])
        moved.corrector.merges = ["th ecar": "the car", "ecar s": "ecars", "car s": "cars"]
        moved.tap("th")
        moved.tapSpace(at: point)
        moved.tap("ecar")
        moved.tapSpace(at: point)
        TestSupport.expectEqual(moved.text, "x the car ")
        TestSupport.expectEqual(moved.editor.wordTaps.finished, nil)
        moved.tap("s")
        moved.tapSpace(at: point)
        TestSupport.expectEqual(moved.text, "x the car s ")
        TestSupport.expectEqual(moved.corrector.mergeCalls.map(\.previous), ["th"])
        // A Delete of the space after the moved space's words, once the revert is gone, takes no word back.
        let deleted = AutocorrectRig.typingASpace(after: "x", corrections: [:])
        deleted.corrector.merges = ["th ecar": "the car"]
        deleted.tap("th")
        deleted.tapSpace(at: point)
        deleted.tap("ecar")
        deleted.tapSpace(at: point)
        deleted.tap("s")
        deleted.heldDelete()
        deleted.heldDelete()
        TestSupport.expectEqual(deleted.text, "x the car")
        TestSupport.expect(!deleted.editor.wordTaps.owned, "the moved space's word was taken back")
        TestSupport.expect(deleted.strip == nil || deleted.strip?.candidates.contains("th ecar") == false,
                           "the merge came back: \(String(describing: deleted.strip))")
    }

    /// A split of three letters typed with a capital is not made ("Ina" stays), in the commit and the strip; lowercase it is.
    private static func testASplitOfThreeLettersTypedWithACapitalIsNotMade() {
        let corrector = FakeCorrector([:])
        corrector.splits = ["ina": "in a"]
        TestSupport.expectEqual(WordAutocorrect.review(before: "x ina", record: record("ina"), reverted: [], setup: setup(corrector))?
            .correction?.replacement, "in a")
        TestSupport.expectEqual(WordAutocorrect.review(before: "x Ina", record: record("Ina"), reverted: [], setup: setup(corrector))?
            .correction, nil)
        corrector.predicted = ["ina": WordPredictions(words: [], isWord: false, split: "in a")]
        let typing = WordAutocorrect.typingStrip(before: "x Ina", record: record("Ina"), reverted: [], setup: setup(corrector))
        TestSupport.expectEqual(typing?.strip.live?.marked, nil)
    }
}
