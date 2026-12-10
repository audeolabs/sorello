import Foundation

/// Soft key edges as the keyboard decides them (ARCHITECTURE.md, "Soft key edges": Predictive keypress, Word-aware prior):
/// the decoder's opt-in predictive rule, the word prior and its mix, and the keyboard's decision (`SoftTap`). Synthetic
/// weights (`TapFixtures`), lexicons and models only.
enum PredictiveTapTests {
    static var tests: [TestCase] {
        [
            ("theAimedBoxIsCentredWhereAFingerLands", testTheAimedBoxIsCentredWhereAFingerLands),
            ("onlyPlausibleKeysReplaceTheNearest", testOnlyPlausibleKeysReplaceTheNearest),
            ("theRunnerUpMustBeBeatenToo", testTheRunnerUpMustBeBeatenToo),
            ("theWordPriorMixesInProbabilitySpace", testTheWordPriorMixesInProbabilitySpace),
            ("theWordBeingTypedIsSplitFromItsSentence", testTheWordBeingTypedIsSplitFromItsSentence),
            ("nextLettersComeFromTheFormsThatContinueTheWord", testNextLettersComeFromTheFormsThatContinueTheWord),
            ("aSoftTapMixesTheWordPriorOffCentreOnly", testASoftTapMixesTheWordPriorOffCentreOnly),
            ("aCapitalInsideAWordTypesItsNearestKey", testACapitalInsideAWordTypesItsNearestKey),
        ]
    }

    // MARK: Support

    private static func model() -> TapModel {
        try! TapModel(data: Data(base64Encoded: TapFixtures.gruBase64)!)
    }

    private static let keys = KeyboardLayout.referenceLetterKeys(metrics: KeyboardMetrics(width: TapFixtures.width,
                                                                                          height: TapFixtures.height))

    private static func frame(_ action: KeyAction) -> KeyRect { keys.first { $0.action == action }!.frame }

    // MARK: Predictive keypress

    private static let plain = TapDecoder(touch: .standard, rule: TapDecoder.Rule(centre: 0.6, margin: 3, maxSurprise: nil))
    private static let predictive = TapDecoder(touch: .standard, rule: TapDecoder.Rule(centre: 0.6, margin: 3, maxSurprise: nil),
                                               predictive: .standard)

    /// A prior that wants only `column`: everything else 1000 nats less likely.
    private static func only(_ column: Int) -> [Double] {
        var prior = [Double](repeating: -1000, count: TapDecoder.outputCount)
        prior[column] = 0
        return prior
    }

    /// The predictive rule's centre box is the reference's, centred where a finger aiming at the key lands (its centre plus
    /// `offsetY` pitches down) and kept inside the key: a tap just inside the top of the reference box is outside it, one
    /// just below the reference box inside. The decoder without the rule is the reference's.
    private static func testTheAimedBoxIsCentredWhereAFingerLands() {
        TestSupport.expectEqual(TapDecoder(touch: .standard, rule: plain.rule).predictive, nil)
        TestSupport.expectEqual(TapDecoder.Predictive.standard, TapDecoder.Predictive(reach: 1.65, runnerUp: 2, aimed: true))
        let pitch = KeyboardLayout.letterPitch(in: keys)!
        let w = frame(.character("w"))
        let half = w.height * 0.6 / 2
        TestSupport.expect(0.1 * pitch > 1, "the aim is below the centre")
        let top = w.midY - half + 0.5, below = w.midY + half + 0.5
        TestSupport.expect(plain.isInCentreBox(x: w.midX, y: top, frame: w), "inside the reference box")
        TestSupport.expect(!plain.isInAimedBox(x: w.midX, y: top, frame: w, pitch: pitch), "above the aimed box")
        TestSupport.expect(!plain.isInCentreBox(x: w.midX, y: below, frame: w), "below the reference box")
        TestSupport.expect(plain.isInAimedBox(x: w.midX, y: below, frame: w, pitch: pitch), "inside the aimed box")
        // Inside the key whatever the offset: the box moves back in.
        var far = plain
        far.touch.offsetY = 5
        TestSupport.expect(far.isInAimedBox(x: w.midX, y: w.y + w.height - 0.5, frame: w, pitch: pitch), "at the key's bottom")
        TestSupport.expect(!far.isInAimedBox(x: w.midX, y: w.y + w.height - 2 * half - 0.5, frame: w, pitch: pitch),
                           "above the box moved in")
        // Inside the aimed box the nearest key types, whatever the prior.
        TestSupport.expectEqual(predictive.decide(x: w.midX, y: below, keys: keys, logPrior: only(16), surprise: 0), .character("w"))
        TestSupport.expectEqual(plain.decide(x: w.midX, y: below, keys: keys, logPrior: only(16), surprise: 0), .character("q"))
    }

    /// Only a letter within `reach` pitches of the nearest key's centre, or the space bar right below a letter, may replace
    /// it, however much the prior wants another key.
    private static func testOnlyPlausibleKeysReplaceTheNearest() {
        let pitch = KeyboardLayout.letterPitch(in: keys)!
        func key(_ action: KeyAction) -> PlacedKey { keys.first { $0.action == action }! }
        let reach = TapDecoder.Predictive.standard.reach
        TestSupport.expect(TapDecoder.isPlausible(key(.character("e")), for: key(.character("w")), pitch: pitch, reach: reach), "e by w")
        TestSupport.expect(TapDecoder.isPlausible(key(.character("s")), for: key(.character("w")), pitch: pitch, reach: reach), "s by w")
        TestSupport.expect(!TapDecoder.isPlausible(key(.character("p")), for: key(.character("w")), pitch: pitch, reach: reach), "p")
        TestSupport.expect(TapDecoder.isPlausible(key(.space), for: key(.character("b")), pitch: pitch, reach: reach), "space by b")
        TestSupport.expect(!TapDecoder.isPlausible(key(.space), for: key(.character("q")), pitch: pitch, reach: reach), "space by q")
        TestSupport.expect(!TapDecoder.isPlausible(key(.shift), for: key(.character("a")), pitch: pitch, reach: reach), "shift")
        // A prior that wants only "p" at w's left edge: the reference types it, the predictive rule keeps w.
        let w = frame(.character("w"))
        TestSupport.expectEqual(plain.decide(x: w.x + 1, y: w.midY, keys: keys, logPrior: only(15), surprise: 0), .character("p"))
        TestSupport.expectEqual(predictive.decide(x: w.x + 1, y: w.midY, keys: keys, logPrior: only(15), surprise: 0),
                                .character("w"))
        // The space bar wanted at the bottom edge of b and of q: only b's is right above it.
        let b = frame(.character("b")), q = frame(.character("q"))
        TestSupport.expectEqual(predictive.decide(x: b.midX, y: b.y + b.height - 1, keys: keys, logPrior: only(26), surprise: 0),
                                .space)
        TestSupport.expectEqual(plain.decide(x: q.midX, y: q.y + q.height - 1, keys: keys, logPrior: only(26), surprise: 0), .space)
        TestSupport.expectEqual(predictive.decide(x: q.midX, y: q.y + q.height - 1, keys: keys, logPrior: only(26), surprise: 0),
                                .character("q"))
    }

    /// Between two rivals of the nearest key the predictive rule types the nearest key unless the best beats the runner-up
    /// by `runnerUp`:1 as well; the reference types the first of the two.
    private static func testTheRunnerUpMustBeBeatenToo() {
        let w = frame(.character("w"))
        let x = w.x + w.width - 1, y = w.y + w.height - 1
        let likelihoods = plain.logLikelihoods(x: x, y: y, keys: keys)
        let e = keys.firstIndex { $0.action == .character("e") }!, s = keys.firstIndex { $0.action == .character("s") }!
        func prior(eOdds: Double) -> [Double] {
            var prior = [Double](repeating: -1000, count: TapDecoder.outputCount)
            prior[4] = -likelihoods[e] + log(eOdds)
            prior[18] = -likelihoods[s]
            return prior
        }
        TestSupport.expectEqual(KeyboardLayout.nearestKey(toX: x, y: y, in: keys).map { keys[$0].action }, .character("w"))
        TestSupport.expectEqual(plain.decide(x: x, y: y, keys: keys, logPrior: prior(eOdds: 1), surprise: 0), .character("e"))
        TestSupport.expectEqual(predictive.decide(x: x, y: y, keys: keys, logPrior: prior(eOdds: 1), surprise: 0), .character("w"))
        TestSupport.expectEqual(predictive.decide(x: x, y: y, keys: keys, logPrior: prior(eOdds: 1.9), surprise: 0), .character("w"))
        TestSupport.expectEqual(predictive.decide(x: x, y: y, keys: keys, logPrior: prior(eOdds: 2.1), surprise: 0), .character("e"))
        // The surprise gate still applies.
        var gated = predictive
        gated.rule.maxSurprise = 3
        TestSupport.expectEqual(gated.decide(x: x, y: y, keys: keys, logPrior: prior(eOdds: 4), surprise: 3.5), .character("w"))
    }

    // MARK: The word prior

    /// The keyboard's prior is the mixture w · P_word + (1 − w) · P_character, column by column: still a distribution, the
    /// characters' alone at a weight of 0 or a word prior of another size, the words' alone at 1.
    private static func testTheWordPriorMixesInProbabilitySpace() {
        var characters = (0 ..< 27).map { -Double($0 % 5) - 1 }
        let total = log(characters.map(exp).reduce(0, +))
        characters = characters.map { $0 - total }
        var words = [Double](repeating: -.infinity, count: 27)
        words[3] = log(0.75)
        words[26] = log(0.25)
        TestSupport.expectEqual(SoftTap.fused(characters, words, weight: 0), characters)
        TestSupport.expectEqual(SoftTap.fused(characters, words, weight: 1), words)
        TestSupport.expectEqual(SoftTap.fused(characters, [0], weight: 0.5), characters)
        let mixed = SoftTap.fused(characters, words, weight: 0.25)
        for column in 0 ..< 27 {
            let expected = log(0.75 * exp(characters[column]) + 0.25 * exp(words[column]))
            TestSupport.expect(abs(mixed[column] - expected) <= 1e-12, "column \(column)")
        }
        TestSupport.expect(abs(mixed.map(exp).reduce(0, +) - 1) <= 1e-12, "a distribution")
        TestSupport.expectEqual(SoftTap.wordWeight, 0.1)
    }

    /// The word prior reads the word being typed at the end of the text (letters and apostrophes, without leading
    /// apostrophes, as the corrector sees it) and the normalized text before it; a word with other letters has none.
    private static func testTheWordBeingTypedIsSplitFromItsSentence() {
        func split(_ text: String) -> [String]? { SoftTap.wordPrefix(before: text).map { [$0.context, $0.prefix] } }
        TestSupport.expectEqual(split("Hello Wor"), ["hello ", "wor"])
        TestSupport.expectEqual(split("Hello "), ["hello ", ""])
        TestSupport.expectEqual(split(""), ["", ""])
        TestSupport.expectEqual(split("I DON\u{2019}"), ["i ", "don'"])
        TestSupport.expectEqual(split("said 'quo"), ["said ", "quo"])
        TestSupport.expectEqual(split("Fine. Th"), ["fine. ", "th"])
        TestSupport.expectEqual(split("a caf\u{E9}"), nil)
    }

    /// The next letter's distribution sums the word model's probabilities of the lexicon forms that continue the word; the
    /// space column is the word itself as a form. None where no form continues it.
    private static func testNextLettersComeFromTheFormsThatContinueTheWord() {
        let corrector = AutocorrectCoreTests.make([("the", 100), ("then", 50), ("they", 50), ("to", 80), ("ox", 5)],
                                                  ["the": 0.4, "then": 0.1, "they": 0.2, "to": 0.2, "ox": 0.1])
        func letters(_ prefix: String) -> [Double]? { corrector.nextLetterLogProbs(context: "so ", prefix: prefix) }
        func column(_ letter: Character) -> Int { TapPrior.output.firstIndex(of: letter.unicodeScalars.first!)! }
        func expect(_ prefix: String, _ expected: [Character: Double]) {
            guard let read = letters(prefix) else { return TestSupport.expect(false, "no letters for \(prefix)") }
            TestSupport.expectEqual(read.count, TapDecoder.outputCount)
            for index in read.indices {
                let letter = Character(TapPrior.output[index])
                let probability = expected[letter] ?? 0
                TestSupport.expect(abs(exp(read[index]) - probability) <= 1e-12, "\(prefix) + \(letter): \(exp(read[index]))")
            }
        }
        expect("", ["t": 0.9, "o": 0.1])
        expect("t", ["h": 0.7 / 0.9, "o": 0.2 / 0.9])
        expect("th", ["e": 1])
        expect("the", ["n": 0.1 / 0.7, "y": 0.2 / 0.7, " ": 0.4 / 0.7])
        TestSupport.expectEqual(letters("x"), nil)
        TestSupport.expectEqual(letters("thy"), nil)
        TestSupport.expectEqual(letters("Th"), nil)
        TestSupport.expectEqual(letters("t2"), nil)
        // The same again from its cache, and after forgetting the context.
        let again = letters("the")
        corrector.forgetContext()
        TestSupport.expectEqual(letters("the"), again)
    }

    /// The keyboard's decision: a tap in its key's centre box types it without reading the context or the word prior; off
    /// centre, the prior is the tap prior's mixed with the word prior, which can tip the decision; without a word prior
    /// (autocorrect off, no form continues the word) it is `TapDecoder.resolve` on the tap prior.
    private static func testASoftTapMixesTheWordPriorOffCentreOnly() {
        let model = model()
        let decoder = TapDecoder(touch: .standard, rule: TapDecoder.Rule(centre: 0.6, margin: 3, maxSurprise: nil))
        let words = FakeCorrector([:])
        var wantsQ = [Double](repeating: -.infinity, count: 27)
        wantsQ[16] = 0
        words.letters["wor"] = wantsQ
        words.letters["ho"] = [Double](repeating: -log(27.0), count: 27)
        let w = frame(.character("w"))
        var contexts = 0, asked = 0
        func tap(_ x: Double, _ y: Double, after text: String, weight: Double, words source: WordCorrecting?) -> KeyAction {
            var prior = TapPrior(model: model, surpriseWindow: 8, reading: .rolling)
            return SoftTap.resolve(.character("w"), x: x, y: y, keys: keys, pitch: nil, decoder: decoder, prior: &prior,
                                   context: { contexts += 1; return text }, words: { asked += 1; return source },
                                   wordWeight: weight)
        }
        TestSupport.expectEqual(tap(w.midX, w.midY, after: "hello wor", weight: 1, words: words), .character("w"))
        TestSupport.expectEqual(contexts, 0)
        TestSupport.expectEqual(asked, 0)
        // Off centre the word prior can make it q; at weight 0, or without a corrector, the tap prior decides alone.
        var alone = TapPrior(model: model, surpriseWindow: 8)
        let expected = decoder.resolve(.character("w"), x: w.x + 1, y: w.midY, keys: keys,
                                       logPrior: alone.logProbs(context: "hello wor"), surprise: 0)
        TestSupport.expectEqual(tap(w.x + 1, w.midY, after: "hello wor", weight: 1, words: words), .character("q"))
        TestSupport.expectEqual(words.letterCalls.last.map { [$0.context, $0.prefix] }, ["hello ", "wor"])
        TestSupport.expectEqual(tap(w.x + 1, w.midY, after: "hello wor", weight: 0, words: words), expected)
        TestSupport.expectEqual(tap(w.x + 1, w.midY, after: "hello wor", weight: 1, words: nil), expected)
        // No form continues "zq": the tap prior alone.
        TestSupport.expectEqual(tap(w.x + 1, w.midY, after: "hello zq", weight: 1, words: words),
                                decoder.resolve(.character("w"), x: w.x + 1, y: w.midY, keys: keys,
                                                logPrior: alone.logProbs(context: "hello zq"), surprise: 0))
        // A uniform word prior at full weight: the touch decides.
        TestSupport.expectEqual(tap(w.x + 1, w.midY, after: "ho", weight: 1, words: words), .character("w"))
    }

    /// A letter tapped with a one-time shift after a letter of the word ("MyS", "AP" + "I") types its nearest key, with no
    /// prior read; at a word's start, under Caps Lock or without shift, the priors decide as before.
    private static func testACapitalInsideAWordTypesItsNearestKey() {
        TestSupport.expect(SoftTap.typesCapitalInsideWord(shift: .once, before: "My"), "MyS")
        TestSupport.expect(SoftTap.typesCapitalInsideWord(shift: .once, before: "use the AP"), "API")
        TestSupport.expect(SoftTap.typesCapitalInsideWord(shift: .once, before: "don'"), "an apostrophe in the word")
        TestSupport.expect(!SoftTap.typesCapitalInsideWord(shift: .once, before: ""), "the field's start")
        TestSupport.expect(!SoftTap.typesCapitalInsideWord(shift: .once, before: "hi. "), "a sentence's start")
        TestSupport.expect(!SoftTap.typesCapitalInsideWord(shift: .once, before: "'"), "no letter yet")
        TestSupport.expect(!SoftTap.typesCapitalInsideWord(shift: .capsLock, before: "AP"), "Caps Lock")
        TestSupport.expect(!SoftTap.typesCapitalInsideWord(shift: .off, before: "ap"), "no shift")
        let model = model()
        let decoder = TapDecoder(touch: .standard, rule: TapDecoder.Rule(centre: 0.6, margin: 3, maxSurprise: nil))
        let words = FakeCorrector([:])
        var wantsQ = [Double](repeating: -.infinity, count: 27)
        wantsQ[16] = 0
        words.letters["wor"] = wantsQ
        words.letters[""] = wantsQ
        let w = frame(.character("w"))
        var asked = 0
        func tap(after text: String, shift: ShiftMode) -> KeyAction {
            var prior = TapPrior(model: model, surpriseWindow: 8, reading: .rolling)
            return SoftTap.resolve(.character("w"), x: w.x + 1, y: w.midY, keys: keys, pitch: nil, decoder: decoder,
                                   prior: &prior, context: { text }, words: { asked += 1; return words }, shift: shift,
                                   wordWeight: 1)
        }
        TestSupport.expectEqual(tap(after: "hello wor", shift: .once), .character("w"))
        TestSupport.expectEqual(asked, 0)
        TestSupport.expectEqual(tap(after: "hello wor", shift: .capsLock), .character("q"))
        TestSupport.expectEqual(tap(after: "hello wor", shift: .off), .character("q"))
        TestSupport.expectEqual(tap(after: "hello ", shift: .once), .character("q"))
    }
}
