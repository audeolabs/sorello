import Foundation

/// The commit's second look (ARCHITECTURE.md, "Word autocorrect": Retroactive repair, Re-decided taps, Accidental spaces):
/// a word kept as typed and its rivals, the next word's evidence for one of them, the commit's rules and the editor's
/// replacement, proxy checks, revert and strip; the margin of a word soft key edges re-decided; and the double space that may
/// have been a letter. The corrector is invented or a fake; on the shipped model, the minimal pairs. Every word, text and
/// point is invented.
enum RetroactiveRepairTests {
    static var tests: [TestCase] {
        [
            ("aKeptWordsRivalsAreItsTwinThenTheLikeliest", testAKeptWordsRivalsAreItsTwinThenTheLikeliest),
            ("theNextWordDecidesARivalByTheMargins", testTheNextWordDecidesARivalByTheMargins),
            ("aRivalThatCannotWinCostsNoModelCall", testARivalThatCannotWinCostsNoModelCall),
            ("theLikeliestRivalOverItsOwnMarginWins", testTheLikeliestRivalOverItsOwnMarginWins),
            ("rivalsAreOnlyFormsACommitMayPutIn", testRivalsAreOnlyFormsACommitMayPutIn),
            ("aKeptWordCarriesItsRivalsToTheNextCommit", testAKeptWordCarriesItsRivalsToTheNextCommit),
            ("aRepairFollowsTheCommitsRules", testARepairFollowsTheCommitsRules),
            ("theEditorRepairsTheWordBeforeAndRevertsIt", testTheEditorRepairsTheWordBeforeAndRevertsIt),
            ("theStripAfterARepairChoosesEitherReading", testTheStripAfterARepairChoosesEitherReading),
            ("aRepairReachesOneWordBackOnly", testARepairReachesOneWordBackOnly),
            ("aRepairNeedsTheProxyToShowBothWords", testARepairNeedsTheProxyToShowBothWords),
            ("aRepairNeedsAKeptOwnedWordBefore", testARepairNeedsAKeptOwnedWordBefore),
            ("minimalPairsOnTheShippedModel", testMinimalPairsOnTheShippedModel),
            ("aReDecidedTapLowersTheKnownMargin", testAReDecidedTapLowersTheKnownMargin),
            ("profanitySoftKeyEdgesMadeIsTakenBack", testProfanitySoftKeyEdgesMadeIsTakenBack),
            ("aSecondSpaceOnALettersEdgeIsNoPeriod", testASecondSpaceOnALettersEdgeIsNoPeriod),
        ]
    }

    // MARK: Support

    private static let keys = AutocorrectCoreTests.keys

    private static func taps(_ word: String) -> [(x: Double, y: Double)?] { AutocorrectCoreTests.centreTaps(word) }

    private static func twin(_ form: String, _ odds: Double) -> RetroactiveCandidate {
        RetroactiveCandidate(form: form, logOdds: log(odds), isTwin: true)
    }

    private static func other(_ form: String, _ odds: Double) -> RetroactiveCandidate {
        RetroactiveCandidate(form: form, logOdds: log(odds), isTwin: false)
    }

    /// "were" and "we're", "where" and "wire", with "going" likely after "we're" and "you" after "were".
    private static func wereGoing(going: Double = 0.3) -> Autocorrector {
        AutocorrectCoreTests.make([("were", 200), ("we're", 200), ("where", 100), ("wire", 20), ("going", 100), ("you", 100)],
                                  ["were": 0.1, "we're": 0.2, "where": 0.05, "wire": 0.001, "going": 0.01, "you": 0.01],
                                  byPrevious: ["we're": ["going": going, "you": 0.001], "were": ["going": 0.01, "you": 0.3],
                                               "where": ["going": 0.01, "you": 0.01]])
    }

    private static func setup(_ corrector: WordCorrecting, keys: [PlacedKey] = AutocorrectRig.keys) -> AutocorrectSetup {
        AutocorrectSetup(corrector: corrector, keys: keys, params: .standard, secureTextEntry: false)
    }

    /// `previous` typed, its space, then `word`, all owned after a space, `previous` kept with `rivals`.
    private static func record(_ word: String, after previous: String, rivals: [RetroactiveCandidate]) -> WordTapRecord {
        var record = WordTapRecord()
        record.startOwned(after: " ")
        for letter in previous { record.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
        record.edited(deleted: 0, inserted: " ")
        record.noteRivals(rivals)
        for letter in word { record.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
        return record
    }

    // MARK: The corrector

    /// A lexicon word's rivals are its apostrophe twin first, whatever its odds, then the likeliest other forms at least
    /// `retroactiveFloor` against keeping it, at most `retroactiveLimit`, each with its odds as `correct` scores it: the
    /// same from a cold review as after the keystroke's predictions. A word outside the lexicon has none.
    private static func testAKeptWordsRivalsAreItsTwinThenTheLikeliest() {
        TestSupport.expectEqual(Autocorrector.retroactiveLimit, 3)
        TestSupport.expectEqual(Autocorrector.retroactiveFloor, log(0.001))
        let corrector = wereGoing()
        let cold = corrector.retroactiveRivals(context: "", word: "were", points: taps("were"), keys: keys, params: .standard)
        TestSupport.expectEqual(cold.first?.form, "we're")
        TestSupport.expectEqual(cold.first?.isTwin, true)
        TestSupport.expect(abs((cold.first?.logOdds ?? 0) - log(2)) <= 1e-9, "the twin's odds are its model's: \(cold)")
        TestSupport.expect(cold.count <= 3 && cold.dropFirst().allSatisfy { !$0.isTwin && $0.logOdds >= log(0.001) }, "\(cold)")
        TestSupport.expect(cold.dropFirst().map(\.form).contains("where"), "where is a rival: \(cold)")
        let scored = corrector.alternatives(context: "", word: "were", points: taps("were"), keys: keys, params: .standard,
                                            floor: -.infinity)
        for rival in cold {
            let expected = scored.first { $0.form == rival.form }?.logOdds
            TestSupport.expect(expected.map { abs($0 - rival.logOdds) <= 1e-9 } ?? false, "\(rival.form) scored as correct does")
        }
        let warm = wereGoing()
        _ = warm.predictions(context: "", word: "were", points: taps("were"), keys: keys, params: .standard, limit: 3)
        TestSupport.expectEqual(warm.retroactiveRivals(context: "", word: "were", points: taps("were"), keys: keys, params: .standard),
                                cold)
        TestSupport.expectEqual(corrector.retroactiveRivals(context: "", word: "wwre", points: taps("wwre"), keys: keys,
                                                            params: .standard), [])
    }

    /// With the next word, a rival's odds are its odds plus `lmWeight` × (log P(next | the words, rival) − log P(next | the
    /// words, word)): a twin needs 6 to 1, another form 15 to 1. "were going" is "we're going"; "were you" stays.
    private static func testTheNextWordDecidesARivalByTheMargins() {
        TestSupport.expectEqual(Autocorrector.retroactiveTwinRatio, 6)
        TestSupport.expectEqual(Autocorrector.retroactiveRatio, 15)
        let corrector = wereGoing()
        func repair(_ rivals: [RetroactiveCandidate], _ next: String, word: String = "were", params: AutocorrectParams = .standard)
            -> String? {
            corrector.retroactive(context: "", word: word, rivals: rivals, next: next, params: params)?.form
        }
        // "going": 30 times likelier after "we're".
        TestSupport.expectEqual(repair([twin("we're", 0.25)], "going"), "we're")
        TestSupport.expectEqual(repair([twin("we're", 0.15)], "going"), nil)
        TestSupport.expectEqual(repair([twin("we're", 2)], "you"), nil)
        // Another form needs 15: "where" against "were" before "going" only by its own odds.
        TestSupport.expectEqual(repair([other("where", 14)], "going"), nil)
        TestSupport.expectEqual(repair([other("where", 16)], "going"), "where")
        // The likeliest of several over its margin.
        TestSupport.expectEqual(repair([twin("we're", 1), other("where", 100)], "going"), "where")
        // Not for a word outside the lexicon, a rival outside it, no word after, or no word model weight.
        TestSupport.expectEqual(repair([twin("we're", 1)], "going", word: "wwre"), nil)
        TestSupport.expectEqual(repair([twin("wer're", 100)], "going"), nil)
        TestSupport.expectEqual(repair([twin("we're", 1)], ""), nil)
        TestSupport.expectEqual(repair([twin("we're", 1)], "going", params: AutocorrectCoreTests.params { $0.lmWeight = 0 }), nil)
        TestSupport.expectEqual(repair([], "going"), nil)
        // A next word outside the lexicon carries no evidence for a rival: never repairs on "<unk>".
        TestSupport.expectEqual(repair([twin("we're", 7)], "zzq"), nil)
    }

    /// log P(next | the words, rival) is at most 0: a rival whose odds could not reach its margin even at 1 is not read.
    private static func testARivalThatCannotWinCostsNoModelCall() {
        let model = AutocorrectCoreTests.FakeModel(["were": 0.1, "we're": 0.2, "where": 0.05, "going": 0.5],
                                                   byPrevious: ["were": ["going": 0.5]])
        let corrector = Autocorrector(lexicon: AutocorrectCoreTests.lexicon([("were", 1), ("we're", 1), ("where", 1), ("going", 1)]),
                                      model: model)
        _ = corrector.retroactive(context: "so ", word: "were", rivals: [twin("we're", 0.001), other("where", 0.01)], next: "going",
                                  params: .standard)
        TestSupport.expectEqual(model.contexts, [["so", "were"]])
        _ = corrector.retroactive(context: "so ", word: "were", rivals: [twin("we're", 10)], next: "going", params: .standard)
        TestSupport.expectEqual(model.contexts.suffix(2), [["so", "were"], ["so", "we're"]])
    }

    /// Each rival is held to its own margin (6 for the twin, 15 for another form), and of those over it the likeliest wins,
    /// not the one furthest over its margin: "where" at 20 to 1 beats "we're" at 10 to 1.
    private static func testTheLikeliestRivalOverItsOwnMarginWins() {
        let corrector = wereGoing()
        let w = AutocorrectParams.standard.lmWeight
        // "going" is 30 times likelier after "we're" than after "were", and as likely after "where".
        func repair(_ rivals: [RetroactiveCandidate]) -> String? {
            corrector.retroactive(context: "", word: "were", rivals: rivals, next: "going", params: .standard)?.form
        }
        TestSupport.expectEqual(repair([twin("we're", 10 / pow(30, w)), other("where", 20)]), "where")
        TestSupport.expectEqual(repair([other("where", 20), twin("we're", 10 / pow(30, w))]), "where")
        TestSupport.expectEqual(repair([twin("we're", 30 / pow(30, w)), other("where", 20)]), "we're")
        // A likelier rival under its own margin does not win over one over its own.
        TestSupport.expectEqual(repair([twin("we're", 7 / pow(30, w)), other("where", 14)]), "we're")
    }

    /// A rival is a form a commit may put in (`AutocorrectRefinements.targetFloor`): a rarer form is neither repaired to
    /// nor takes the place of one that may be.
    private static func testRivalsAreOnlyFormsACommitMayPutIn() {
        let entries = [("were", 200), ("wete", 150), ("wefe", 20), ("wede", 20), ("weee", 20)]
        let probs = ["were": 0.1, "wete": 0.02, "wefe": 0.3, "wede": 0.3, "weee": 0.3]
        // The r tapped between its neighbours: each one's form is about as likely as the word.
        let r = AutocorrectCoreTests.centre("r"), t = AutocorrectCoreTests.centre("t")
        var points = taps("were")
        points[2] = (x: (r.x + t.x) / 2, y: r.y + 4)
        func rivals(_ refinements: AutocorrectRefinements) -> [String] {
            let corrector = Autocorrector(lexicon: AutocorrectCoreTests.lexicon(entries),
                                          model: AutocorrectCoreTests.FakeModel(probs), touch: AutocorrectCoreTests.touch,
                                          refinements: refinements)
            return corrector.retroactiveRivals(context: "", word: "were", points: points, keys: keys, params: .standard)
                .map(\.form)
        }
        let rare: Set<String> = ["wefe", "wede", "weee"]
        let all = rivals(.none)
        TestSupport.expect(all.contains { rare.contains($0) }, "rare forms are rivals without a floor: \(all)")
        let floored = rivals(AutocorrectRefinementsTests.only { $0.targetFloor = 100 })
        TestSupport.expect(!floored.contains { rare.contains($0) }, "only forms a commit may put in: \(floored)")
        TestSupport.expect(floored.contains("wete"), "a form over the floor stays a rival: \(floored)")
    }

    // MARK: The commit's rules

    /// A word kept as typed at its commit key keeps its rivals with it after its space (`WordTapRecord.noteRivals`); a word
    /// corrected, fixed or split has none.
    private static func testAKeptWordCarriesItsRivalsToTheNextCommit() {
        let corrector = FakeCorrector(["teh": "the"])
        corrector.reviewRivals = ["were": [twin("we're", 2)], "teh": [twin("te'h", 1)], "cant": [twin("can't", 1)]]
        corrector.splits = ["seewere": "see were"]
        func review(_ word: String) -> WordAutocorrect.Review? {
            var record = WordTapRecord()
            record.startOwned(after: " ")
            for letter in word { record.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
            return WordAutocorrect.review(before: "x " + word, record: record, reverted: [], setup: setup(corrector))
        }
        TestSupport.expectEqual(review("were")?.rivals, [twin("we're", 2)])
        TestSupport.expectEqual(review("Were")?.rivals, [twin("we're", 2)])
        TestSupport.expectEqual(review("teh")?.rivals, [])
        TestSupport.expectEqual(review("cant")?.rivals, [])
        corrector.reviewRivals["seewere"] = [twin("see'were", 1)]
        TestSupport.expectEqual(review("seewere")?.rivals, [])
        // The record keeps them with the finished word, only after its space; anything that restarts the record drops them.
        var record = WordTapRecord()
        record.startOwned(after: " ")
        record.edited(deleted: 0, inserted: "w")
        record.noteRivals([twin("we're", 2)])
        TestSupport.expectEqual(record.finished, nil)
        record.edited(deleted: 0, inserted: "ere ")
        record.noteRivals([twin("we're", 2)])
        TestSupport.expectEqual(record.finished?.rivals, [twin("we're", 2)])
        record.edited(deleted: 0, inserted: "g")
        record.noteRivals([])
        TestSupport.expectEqual(record.finished?.rivals, [twin("we're", 2)])
        record.edited(deleted: 0, inserted: ", ")
        TestSupport.expectEqual(record.finished, nil)
    }

    /// A repair only with the editor's leave (`retroactive`: the proxy shows both words, as for a merge), a finished word of
    /// letters with rivals, neither reverted, never corrected, a chat word nor held as typed (`CorrectionHold`), and the word
    /// now kept as typed; never to profanity. It replaces both words and the space, cased as the word before, offers the two
    /// readings, asks for no "Never correct", and loses to a merge.
    private static func testARepairFollowsTheCommitsRules() {
        let corrector = FakeCorrector(["gonig": "going"])
        corrector.repairs = ["were going": "we're", "ill be": "i'll", "were cant": "we're", "were gonig": "we're",
                             "were ate": "we're"]
        let rivals = [twin("we're", 2)]
        func review(_ word: String, after previous: String = "were", rivals: [RetroactiveCandidate] = [twin("we're", 2)],
                    lead: String = "so ", retroactive: Bool = true, reverted: Set<String> = [], never: Set<String> = [],
                    allCapitals: Bool = false) -> WordAutocorrect.Review? {
            WordAutocorrect.review(before: lead + previous + " " + word, record: record(word, after: previous, rivals: rivals),
                                   reverted: reverted, neverCorrect: never, merges: retroactive, retroactive: retroactive,
                                   allCapitals: allCapitals, setup: setup(corrector))
        }
        let repaired = review("going")
        TestSupport.expectEqual(repaired?.correction?.replacement, "we're going")
        TestSupport.expectEqual(repaired?.correction?.typed, "were going")
        TestSupport.expectEqual(repaired?.correction?.word, "were")
        TestSupport.expectEqual(repaired?.correction?.offersNeverCorrect, false)
        TestSupport.expectEqual(repaired?.choices, ["were going", "we're going"])
        TestSupport.expectEqual(repaired?.rivals, [])
        TestSupport.expectEqual(corrector.repairCalls.last?.context, "so ")
        TestSupport.expectEqual(corrector.repairCalls.last?.word, "were")
        TestSupport.expectEqual(corrector.repairCalls.last?.next, "going")
        TestSupport.expectEqual(corrector.repairCalls.last?.rivals, rivals)
        // Cased as the word before: a sentence's capital, or Caps Lock's capitals.
        TestSupport.expectEqual(review("going", after: "Were", lead: "")?.correction?.replacement, "We're going")
        TestSupport.expectEqual(review("GOING", after: "WERE", allCapitals: true)?.correction?.replacement, "WE'RE GOING")
        TestSupport.expectEqual(review("be", after: "ill", rivals: [twin("i'll", 2)])?.correction?.replacement, "I'll be")
        TestSupport.expectEqual(review("going'", after: "were")?.correction?.replacement, "we're going'")
        // The rival the next word does not favour: the word stays, and the commit goes on as usual.
        TestSupport.expectEqual(review("you")?.correction, nil)
        // Not without the editor's leave, rivals, letters only, for words kept as typed, or a word now corrected or fixed.
        let calls = corrector.repairCalls.count
        TestSupport.expectEqual(review("going", retroactive: false)?.correction, nil)
        TestSupport.expectEqual(review("going", rivals: [])?.correction, nil)
        TestSupport.expectEqual(review("going", reverted: ["were"])?.correction, nil)
        TestSupport.expectEqual(review("going", never: ["were"])?.correction, nil)
        TestSupport.expectEqual(review("going", after: "lol")?.correction, nil)
        TestSupport.expectEqual(review("going", after: "we're")?.correction, nil)
        // Nor for a word before typed as meant (`CorrectionHold`): a name's capital within a sentence, an acronym without
        // Caps Lock, a capital inside it, a stretch, a word already in the field.
        TestSupport.expectEqual(review("going", after: "Were")?.correction, nil)
        TestSupport.expectEqual(review("GOING", after: "WERE")?.correction, nil)
        TestSupport.expectEqual(review("going", after: "weRe")?.correction, nil)
        TestSupport.expectEqual(review("going", after: "were", lead: "you were so ")?.correction, nil)
        // Nor to profanity for a word that is not: a profane rival is dropped before the corrector sees the rivals, and
        // another still may win.
        corrector.repairs["duck going"] = "dick"
        TestSupport.expectEqual(review("going", after: "duck", rivals: [other("dick", 100)])?.correction, nil)
        corrector.repairs["duck going"] = "dock"
        TestSupport.expectEqual(review("going", after: "duck", rivals: [other("dick", 100), other("dock", 50)])?
            .correction?.replacement, "dock going")
        TestSupport.expectEqual(review("gonig")?.correction?.replacement, "going")
        TestSupport.expectEqual(review("cant")?.correction?.replacement, "can't")
        TestSupport.expectEqual(corrector.repairCalls.count, calls + 1)
        TestSupport.expectEqual(corrector.repairCalls.last?.rivals, [other("dock", 50)])
        // A merge across the space wins.
        corrector.merges = ["were ate": "wereate"]
        let merged: WordTapRecord = {
            var r = WordTapRecord()
            r.startOwned(after: " ")
            for letter in "were" { r.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
            r.edited(deleted: 0, inserted: " ")
            r.noteSpace(at: TapPoint(x: 150, y: 170))
            r.noteRivals(rivals)
            for letter in "ate" { r.edited(deleted: 0, inserted: String(letter), point: TapPoint(x: 1, y: 1)) }
            return r
        }()
        let mergedReview = WordAutocorrect.review(before: "so were ate", record: merged, reverted: [], merges: true,
                                                  retroactive: true, setup: setup(corrector))
        TestSupport.expectEqual(mergedReview?.correction?.replacement, "wereate")
    }

    // MARK: The editor

    /// "Were", a space, "going" and a space: "We're going ", one edit replacing both words and the space the keyboard typed.
    /// Delete right after puts "Were going" back, the caret after it, remembers "were" as reverted and offers nothing; the
    /// next space repairs nothing.
    private static func testTheEditorRepairsTheWordBeforeAndRevertsIt() {
        let rig = AutocorrectRig("", corrections: [:])
        rig.corrector.reviewRivals = ["were": [twin("we're", 2)]]
        rig.corrector.repairs = ["were going": "we're"]
        let root = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        rig.editor.useNeverCorrectStore(NeverCorrectStore(directory: NeverCorrectStore.directory(inContainer: root)))
        rig.tap("Were")
        rig.press(.space)
        TestSupport.expectEqual(rig.editor.wordTaps.finished?.rivals, [twin("we're", 2)])
        rig.tap("going")
        rig.press(.space)
        TestSupport.expectEqual(rig.text, "We're going ")
        TestSupport.expectEqual(rig.corrector.repairCalls.count, 1)
        TestSupport.expectEqual(rig.corrector.repairCalls.first?.context, "")
        TestSupport.expectEqual(rig.strip, SwipeStrip(candidates: ["Were going", "We're going"], inserted: 1))
        // The second word is the keyboard's own after it, as after a split, with no rivals: a repair never chains back.
        TestSupport.expectEqual(rig.editor.wordTaps.finished?.entries.map(\.character), Array("going"))
        TestSupport.expectEqual(rig.editor.wordTaps.finished?.rivals, [])
        rig.heldDelete()
        TestSupport.expectEqual(rig.text, "Were going")
        TestSupport.expectEqual(rig.document.host.caret, "Were going".utf16.count)
        TestSupport.expectEqual(rig.editor.revertedWords, ["were"])
        TestSupport.expectEqual(rig.editor.neverCorrectOffer, nil)
        rig.press(.space)
        TestSupport.expectEqual(rig.text, "Were going ")
        TestSupport.expectEqual(rig.corrector.repairCalls.count, 1)
        // "Were you" stays.
        let you = AutocorrectRig("", corrections: [:])
        you.corrector.reviewRivals = ["were": [twin("we're", 2)]]
        you.corrector.repairs = ["were going": "we're"]
        you.tap("Were")
        you.press(.space)
        you.tap("you")
        you.press(.character("?"))
        TestSupport.expectEqual(you.text, "Were you?")
        // Punctuation commits a repair too, after the second word; a Return repairs and arms no revert.
        let marked = AutocorrectRig("", corrections: [:])
        marked.corrector.reviewRivals = ["were": [twin("we're", 2)]]
        marked.corrector.repairs = ["were going": "we're"]
        marked.tap("were")
        marked.press(.space)
        marked.tap("going")
        marked.press(.character("!"))
        TestSupport.expectEqual(marked.text, "we're going!")
        let returned = AutocorrectRig("", corrections: [:])
        returned.corrector.reviewRivals = ["were": [twin("we're", 2)]]
        returned.corrector.repairs = ["were going": "we're"]
        returned.tap("were")
        returned.press(.space)
        returned.tap("going")
        returned.press(.returnKey)
        TestSupport.expectEqual(returned.text, "we're going\n")
        returned.heldDelete()
        TestSupport.expectEqual(returned.text, "we're going")
    }

    /// The strip after a repair offers both readings: choosing the two words typed puts them back (a revert, with no offer to
    /// never correct), choosing the repair again undoes that.
    private static func testTheStripAfterARepairChoosesEitherReading() {
        let rig = AutocorrectRig("", corrections: [:])
        rig.corrector.reviewRivals = ["its": [twin("it's", 1.5)]]
        rig.corrector.repairs = ["its raining": "it's"]
        let root = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        rig.editor.useNeverCorrectStore(NeverCorrectStore(directory: NeverCorrectStore.directory(inContainer: root)))
        rig.tap("its")
        rig.press(.space)
        rig.tap("raining")
        rig.press(.space)
        TestSupport.expectEqual(rig.text, "it's raining ")
        rig.choose(0)
        TestSupport.expectEqual(rig.text, "its raining ")
        TestSupport.expectEqual(rig.editor.revertedWords, ["its"])
        TestSupport.expectEqual(rig.editor.neverCorrectOffer, nil)
        rig.choose(1)
        TestSupport.expectEqual(rig.text, "it's raining ")
        TestSupport.expectEqual(rig.editor.revertedWords, [])
    }

    /// Only the word right before: "were really going" never reaches "were" from "going".
    private static func testARepairReachesOneWordBackOnly() {
        let rig = AutocorrectRig("", corrections: [:])
        rig.corrector.reviewRivals = ["were": [twin("we're", 2)]]
        rig.corrector.repairs = ["were going": "we're", "were really": "we're"]
        rig.tap("were")
        rig.press(.space)
        rig.tap("realy")
        rig.press(.space)
        rig.tap("going")
        rig.press(.space)
        TestSupport.expectEqual(rig.text, "were realy going ")
        TestSupport.expectEqual(rig.corrector.repairCalls.map(\.word), ["were"])
        TestSupport.expectEqual(rig.corrector.repairCalls.map(\.next), ["realy"])
    }

    /// Owned is not enough: the proxy must show the word before, the space and the word, and the text after the caret it
    /// showed when the space was typed; otherwise nothing is repaired and nothing deleted.
    private static func testARepairNeedsTheProxyToShowBothWords() {
        func typing(_ text: String = "x") -> AutocorrectRig {
            let rig = AutocorrectRig(text, corrections: [:])
            rig.corrector.reviewRivals = ["were": [twin("we're", 2)]]
            rig.corrector.repairs = ["were going": "we're"]
            rig.press(.space)
            rig.tap("were")
            rig.press(.space)
            return rig
        }
        let changed = typing()
        changed.tap("going")
        changed.document.host.hostDelete(2 ..< 3)
        changed.document.host.hostInsert("m", at: 2)
        changed.press(.space)
        TestSupport.expectEqual(changed.text, "x mere going ")
        TestSupport.expect(changed.corrector.repairCalls.isEmpty, "repaired a word the proxy does not show")
        let late = typing()
        late.tap("going")
        late.document.lateBefore = .some("x weregoing")
        late.press(.space)
        late.document.lateBefore = nil
        TestSupport.expect(late.corrector.repairCalls.isEmpty, "repaired without the space shown")
        let copy = AutocorrectRig("q were going z", corrections: [:])
        copy.corrector.reviewRivals = ["were": [twin("we're", 2)]]
        copy.corrector.repairs = ["were going": "we're"]
        copy.press(.space)
        copy.tap("were")
        copy.press(.space)
        copy.tap("going")
        copy.document.host.moveCaret(to: 12)
        copy.press(.space)
        TestSupport.expectEqual(copy.text, "q were going  z were going")
        TestSupport.expect(copy.corrector.repairCalls.isEmpty, "repaired an earlier copy")
    }

    /// No repair of a word corrected at its space, chosen on the strip, swiped, or typed before a caret move or a layout
    /// change of the field, nor where autocorrect is off.
    private static func testARepairNeedsAKeptOwnedWordBefore() {
        func typed(_ before: (AutocorrectRig) -> Void, corrections: [String: String] = [:]) -> AutocorrectRig {
            let rig = AutocorrectRig.typingASpace(after: "x", corrections: corrections)
            rig.corrector.reviewRivals = ["were": [twin("we're", 2)], "wre": [twin("w're", 2)]]
            rig.corrector.repairs = ["were going": "we're"]
            before(rig)
            rig.tap("going")
            rig.press(.space)
            return rig
        }
        let corrected = typed({ $0.tap("wre"); $0.press(.space) }, corrections: ["wre": "were"])
        TestSupport.expectEqual(corrected.text, "x were going ")
        TestSupport.expect(corrected.corrector.repairCalls.isEmpty, "repaired a corrected word")
        let swiped = typed { $0.swipe(["were"]); $0.press(.space) }
        TestSupport.expectEqual(swiped.text, "x were going ")
        TestSupport.expect(swiped.corrector.repairCalls.isEmpty, "repaired a swiped word")
        let moved = typed {
            $0.tap("were")
            $0.press(.space)
            $0.document.moveCaret(to: 0)
            $0.pump()
            $0.document.moveCaret(to: $0.text.utf16.count)
            $0.pump()
        }
        TestSupport.expect(moved.corrector.repairCalls.isEmpty, "repaired after a caret move")
        let off = typed {
            $0.tap("were")
            $0.press(.space)
            $0.enabled = false
        }
        TestSupport.expectEqual(off.text, "x were going ")
        TestSupport.expect(off.corrector.repairCalls.isEmpty, "repaired with autocorrect off")
    }

    /// On the shipped model (`SORELLO_AUTOCORRECT_BUNDLE`), taps at the key centres through the whole commit: at a sentence's
    /// start "Were you there?" keeps "Were" while "Were going home" becomes "We're going home", and "Its raining" stays
    /// "its"-free only where the next word says so; "the dog wants its own" and "sign the form please" stay.
    private static func testMinimalPairsOnTheShippedModel() {
        guard let path = ProcessInfo.processInfo.environment["SORELLO_AUTOCORRECT_BUNDLE"] else { return }
        let directory = URL(fileURLWithPath: path)
        guard let data = try? Data(contentsOf: directory.appendingPathComponent("bundle.json")),
              let manifest = try? AutocorrectManifest.decode(from: data),
              let corrector = AutocorrectLoader.load(manifest: manifest, bundleURL: directory, model: manifest.defaultModel) else {
            TestSupport.expect(false, "no autocorrect model in \(path)")
            return
        }
        let keys = AutocorrectRig.keys
        func typed(_ text: String) -> String {
            let document = FakeDocument(FakeTextHost(text: ""))
            let trackpad = TrackpadController(host: document)
            trackpad.parameters = .flat
            let editor = KeyboardEditor(document: document, trackpad: trackpad)
            editor.autocapitalization = { .none }
            editor.autocorrect = { AutocorrectSetup(corrector: corrector, keys: keys, params: manifest.defaultParams, secureTextEntry: false) }
            editor.reset(numeric: false)
            var time: TimeInterval = 100
            for character in text {
                time += 0.2
                let key = keys.first { $0.action == .character(String(character).lowercased()) }
                let action: KeyAction = character == " " ? .space : .character(String(character))
                editor.press(action, field: document.documentID, at: time, now: time, point: key.map { TapPoint(x: $0.frame.midX, y: $0.frame.midY) })
            }
            return document.text
        }
        TestSupport.expectEqual(typed("Were you there?"), "Were you there?")
        TestSupport.expectEqual(typed("Were going home "), "We're going home ")
        TestSupport.expectEqual(typed("the dog wants its own "), "the dog wants its own ")
        TestSupport.expectEqual(typed("sign the form please "), "sign the form please ")
        TestSupport.expectEqual(typed("well done "), "well done ")
        TestSupport.expectEqual(typed("they were here "), "they were here ")
        TestSupport.expectEqual(typed("Well be there "), "We'll be there ")
    }

    // MARK: Re-decided taps

    /// A tap that typed another letter than its point's nearest letter key was re-decided by soft key edges: a lexicon word
    /// holding one is corrected with `softKeyMargin` (the margin for a word outside the lexicon), not the known-word
    /// margin; any other keeps the setup's parameters, as does a margin already below it.
    private static func testAReDecidedTapLowersTheKnownMargin() {
        TestSupport.expectEqual(WordAutocorrect.softKeyMargin, 2)
        let keys = AutocorrectRig.keys
        func centre(_ letter: String) -> TapPoint {
            let frame = keys.first { $0.action == .character(letter) }!.frame
            return TapPoint(x: frame.midX, y: frame.midY)
        }
        func entry(_ character: Character, _ point: TapPoint?) -> WordTapRecord.Entry {
            WordTapRecord.Entry(character: character, point: point)
        }
        TestSupport.expect(WordAutocorrect.isRedecided(entry("w", centre("q")), keys: keys), "w at q")
        TestSupport.expect(WordAutocorrect.isRedecided(entry("W", centre("q")), keys: keys), "W at q")
        TestSupport.expect(!WordAutocorrect.isRedecided(entry("Q", centre("q")), keys: keys), "Q at q")
        TestSupport.expect(!WordAutocorrect.isRedecided(entry("w", nil), keys: keys), "no point")
        TestSupport.expect(!WordAutocorrect.isRedecided(entry("'", centre("q")), keys: keys), "an apostrophe")
        let standard = setup(FakeCorrector([:]), keys: keys)
        TestSupport.expectEqual(WordAutocorrect.params(for: [entry("t", centre("t")), entry("o", centre("o"))][...], setup: standard),
                                standard.params)
        var lowered = standard.params
        lowered.marginKnown = 2
        TestSupport.expectEqual(WordAutocorrect.params(for: [entry("t", centre("t")), entry("o", centre("i"))][...], setup: standard),
                                lowered)
        var below = standard
        below.params.marginKnown = 1.5
        TestSupport.expectEqual(WordAutocorrect.params(for: [entry("o", centre("i"))][...], setup: below), below.params)
        // In the editor: the corrector is asked with it at the commit key and while the word is typed.
        let rig = AutocorrectRig.typingASpace(after: "x", corrections: [:])
        for letter in ["t", "o"] {
            let point = letter == "o" ? centre("i") : centre(letter)
            rig.editor.press(.character(letter), field: rig.document.documentID, at: rig.tick(), now: rig.tick(), point: point)
        }
        rig.press(.space)
        TestSupport.expectEqual(rig.corrector.calls.last?.params.marginKnown, 2)
        TestSupport.expectEqual(rig.corrector.predictionCalls.last?.params.marginKnown, 2)
        let plain = AutocorrectRig.typingASpace(after: "x", corrections: [:])
        for letter in ["t", "o"] {
            plain.editor.press(.character(letter), field: plain.document.documentID, at: plain.tick(), now: plain.tick(),
                               point: centre(letter))
        }
        plain.press(.space)
        TestSupport.expectEqual(plain.corrector.calls.last?.params, plain.params)
    }

    /// A profane word one of whose taps soft key edges re-decided, where the nearest keys spell a lexicon word that is not
    /// profane, commits that word, cased as typed, as a correction that can be reverted ("duck" aimed, the u's edge typed
    /// "i"). Not without a re-decided tap, when the nearest keys spell no lexicon word or profanity too, nor for a word
    /// reverted or never corrected.
    private static func testProfanitySoftKeyEdgesMadeIsTakenBack() {
        let keys = AutocorrectRig.keys
        func centre(_ letter: Character) -> TapPoint {
            let frame = keys.first { $0.action == .character(String(letter)) }!.frame
            return TapPoint(x: frame.midX, y: frame.midY)
        }
        let corrector = FakeCorrector([:])
        corrector.words = ["duck", "dock"]
        /// `word` typed after `before`, each letter's tap at the centre of the letter `aimed` has in its place.
        func review(_ word: String, aimed: String, before: String = "the ", reverted: Set<String> = [],
                    never: Set<String> = []) -> WordAutocorrect.Review? {
            var record = WordTapRecord()
            record.startOwned(after: " ")
            for (letter, target) in zip(word, aimed) {
                record.edited(deleted: 0, inserted: String(letter), point: centre(Character(target.lowercased())))
            }
            return WordAutocorrect.review(before: before + word, record: record, reverted: reverted, neverCorrect: never,
                                          setup: setup(corrector, keys: keys))
        }
        let restored = review("dick", aimed: "duck")
        TestSupport.expectEqual(restored?.correction?.replacement, "duck")
        TestSupport.expectEqual(restored?.correction?.typed, "dick")
        TestSupport.expectEqual(restored?.correction?.word, "dick")
        TestSupport.expectEqual(restored?.choices.prefix(2), ["dick", "duck"])
        TestSupport.expectEqual(review("Dick", aimed: "Duck", before: "")?.correction?.replacement, "Duck")
        TestSupport.expectEqual(review("DICK", aimed: "DUCK", before: "")?.correction?.replacement, "DUCK")
        TestSupport.expectEqual(review("dicks", aimed: "ducks")?.correction, nil)
        TestSupport.expectEqual(review("dick", aimed: "dick")?.correction, nil)
        TestSupport.expectEqual(review("dick", aimed: "dixk")?.correction, nil)
        TestSupport.expectEqual(review("dick", aimed: "duck", reverted: ["dick"]), nil)
        TestSupport.expectEqual(review("dick", aimed: "duck", never: ["dick"]), nil)
        // The strip while typing shows it pending, as the space will make it.
        var typing = WordTapRecord()
        typing.startOwned(after: " ")
        for (letter, target) in zip("dick", "duck") {
            typing.edited(deleted: 0, inserted: String(letter), point: centre(target))
        }
        let strip = WordAutocorrect.typingStrip(before: "the dick", record: typing, reverted: [], setup: setup(corrector, keys: keys))
        TestSupport.expectEqual(strip?.strip.candidates.prefix(2), ["dick", "duck"])
        TestSupport.expectEqual(strip?.strip.live, SwipeStrip.Live(quoted: 0, marked: 1))
        TestSupport.expectEqual(WordAutocorrect.softKeyRestoration(
            [WordTapRecord.Entry(character: "d", point: centre("d")), WordTapRecord.Entry(character: "o", point: centre("o")),
             WordTapRecord.Entry(character: "c", point: centre("c")), WordTapRecord.Entry(character: "k", point: centre("k"))][...],
            typed: "dock", setup: setup(corrector, keys: keys)), nil)
    }

    // MARK: Double space

    /// A second space tapped where a bottom-row letter's tap lands (the corrector says so: `spaceTapMayBeLetter`) is a space,
    /// not the double space's period, where autocorrect runs; anywhere else, without a point, or with autocorrect off, the
    /// period as before. A second tap within half a letter pitch of the first is a deliberate double tap: the period. On the
    /// corrector, only the space bar's top below a letter.
    private static func testASecondSpaceOnALettersEdgeIsNoPeriod() {
        let high = TapPoint(x: 220, y: 171), low = TapPoint(x: 220, y: 200)
        func typed(_ second: TapPoint?, first: TapPoint? = TapPoint(x: 200, y: 195), enabled: Bool = true) -> String {
            let rig = AutocorrectRig.typingASpace(after: "x", corrections: [:])
            rig.corrector.letterSpaces = [high, TapPoint(x: 224, y: 172)]
            rig.enabled = enabled
            rig.tap("to")
            if let first { rig.tapSpace(at: first) } else { rig.press(.space) }
            if let second { rig.tapSpace(at: second) } else { rig.press(.space) }
            return rig.text
        }
        TestSupport.expectEqual(typed(high), "x to  ")
        TestSupport.expectEqual(typed(low), "x to. ")
        TestSupport.expectEqual(typed(nil), "x to. ")
        TestSupport.expectEqual(typed(high, enabled: false), "x to. ")
        // The space bar's top edge double tapped in one place: meant, the period.
        TestSupport.expectEqual(typed(high, first: high), "x to. ")
        TestSupport.expectEqual(typed(TapPoint(x: 224, y: 172), first: high), "x to. ")
        // A first tap a letter away, or without a point: the second is still a letter's slip.
        TestSupport.expectEqual(typed(high, first: TapPoint(x: 120, y: 171)), "x to  ")
        TestSupport.expectEqual(typed(high, first: nil), "x to  ")
        let pitch = KeyboardLayout.letterPitch(in: AutocorrectRig.keys) ?? 0
        TestSupport.expect(KeyboardEditor.isSameSpaceTap(TapPoint(x: 100 + 0.49 * pitch, y: 10), TapPoint(x: 100, y: 10),
                                                         keys: AutocorrectRig.keys), "within half a pitch")
        TestSupport.expect(!KeyboardEditor.isSameSpaceTap(TapPoint(x: 100 + 0.51 * pitch, y: 10), TapPoint(x: 100, y: 10),
                                                          keys: AutocorrectRig.keys), "beyond half a pitch")
        let corrector = AutocorrectCoreTests.make([("to", 1)], ["to": 0.1])
        let spaceBar = keys.first { $0.action == .space }!.frame
        let b = keys.first { $0.action == .character("b") }!.frame
        TestSupport.expect(corrector.spaceTapMayBeLetter(x: b.midX, y: spaceBar.y + 1, keys: keys), "the space bar's top below b")
        TestSupport.expect(!corrector.spaceTapMayBeLetter(x: b.midX, y: spaceBar.midY, keys: keys), "the space bar's middle")
        TestSupport.expect(!corrector.spaceTapMayBeLetter(x: .nan, y: spaceBar.y + 1, keys: keys), "no point")
        TestSupport.expect(!corrector.spaceTapMayBeLetter(x: b.midX, y: spaceBar.y + 1, keys: []), "no keys")
    }
}
