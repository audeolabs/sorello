import Foundation

/// What autocorrect keeps in memory between keystrokes (ARCHITECTURE.md, "Word autocorrect", Suggestions while typing):
/// a word model's read-out holds what the model computes, not a value per form, and reads every form as it would; the
/// corrector's buffers serve the next word without changing a result. Synthetic data only.
enum TypingMemoryTests {
    static var tests: [TestCase] {
        [
            ("readOutIsEveryFormsLogProbBitForBit", testReadOutIsEveryFormsLogProbBitForBit),
            ("readOutHoldsOnlyWhatTheModelComputes", testReadOutHoldsOnlyWhatTheModelComputes),
            ("readOutAtLeastVisitsExactlyThePassingForms", testReadOutAtLeastVisitsExactlyThePassingForms),
            ("readOutForgetsWithItsModel", testReadOutForgetsWithItsModel),
            ("keyMatchesReuseTheirBuffers", testKeyMatchesReuseTheirBuffers),
            ("reusedCorrectorBuffersChangeNoResult", testReusedCorrectorBuffersChangeNoResult),
        ]
    }

    private static let lexicon = AutocorrectCoreTests.fixtureLexicon
    private static let contexts: [[String]] = [[], ["i"], ["they", "love"], ["we", "went", "to", "the"], ["zork"], ["zork", "cat"]]

    private static func bits(_ values: [Double]) -> [UInt64] { values.map(\.bitPattern) }

    private static func every(_ readout: WordReadout) -> [Double] { (0 ..< readout.formCount).map { readout[$0] } }

    // MARK: Read-outs

    /// One read-out reused across contexts and models reads every form as a cold model's `logProbs(allFormsOf:)` does,
    /// bit for bit, by subscript and by range; each value is the named word's within the LSTM's Float32 rounding.
    private static func testReadOutIsEveryFormsLogProbBitForBit() {
        let forms = (0 ..< lexicon.formCount).map(lexicon.form(at:))
        var readout = WordReadout()
        for name in ["unigram", "ngram", "lstm"] {
            let model = AutocorrectCoreTests.fixtureModel(name)
            for context in contexts {
                model.readOut(context: context, allFormsOf: lexicon, into: &readout)
                let cold = AutocorrectCoreTests.fixtureModel(name)
                let expected = cold.logProbs(context: context, allFormsOf: lexicon)
                TestSupport.expectEqual(readout.formCount, lexicon.formCount)
                TestSupport.expectEqual(bits(every(readout)), bits(expected), "\(name) \(context)")
                var ranged: [Double] = []
                readout.forEach(in: 0 ..< readout.formCount) { form, value in
                    TestSupport.expectEqual(form, ranged.count)
                    ranged.append(value)
                }
                TestSupport.expectEqual(bits(ranged), bits(expected), "\(name) \(context) by range")
                let named = AutocorrectCoreTests.fixtureModel(name).logProbs(context: context, words: forms)
                for (a, b) in zip(expected, named) { TestSupport.expect(abs(a - b) <= 1e-4, "\(name) \(context): \(a) vs \(b)") }
            }
        }
    }

    /// The unigram keeps its 256 values by frequency, the LSTM its V + 2 classes, the n-gram a value per form.
    private static func testReadOutHoldsOnlyWhatTheModelComputes() {
        let lstm = try! LSTMWordModel(data: AutocorrectFixtures.data(AutocorrectFixtures.lstmBase64), lexicon: lexicon)
        TestSupport.expect(lstm.vocabulary < lexicon.formCount, "the fixture LSTM has rare forms")
        var readout = WordReadout()
        lstm.readOut(context: ["they"], allFormsOf: lexicon, into: &readout)
        TestSupport.expectEqual(readout.storedCount, lstm.vocabulary + 2)
        AutocorrectCoreTests.fixtureModel("unigram").readOut(context: ["they"], allFormsOf: lexicon, into: &readout)
        TestSupport.expectEqual(readout.storedCount, 256)
        AutocorrectCoreTests.fixtureModel("ngram").readOut(context: ["they"], allFormsOf: lexicon, into: &readout)
        TestSupport.expectEqual(readout.storedCount, lexicon.formCount)
        readout.removeAll()
        TestSupport.expectEqual([readout.formCount, readout.storedCount], [0, 0])
    }

    /// `forEach(atLeast:)` visits exactly the forms a scan of every form would pass, whatever the floor: above every
    /// rare form (the LSTM's model words alone), at a rare form's own value, below everything, or above everything.
    private static func testReadOutAtLeastVisitsExactlyThePassingForms() {
        for name in ["unigram", "ngram", "lstm"] {
            let model = AutocorrectCoreTests.fixtureModel(name)
            var readout = WordReadout()
            for context in contexts {
                model.readOut(context: context, allFormsOf: lexicon, into: &readout)
                let values = every(readout)
                let sorted = values.sorted()
                var floors = [-Double.infinity, .infinity, log(0.01), log(0.025), log(1e-4), sorted[sorted.count / 2], sorted.last!]
                if let lstm = model as? LSTMWordModel {
                    // The highest rare form's value exactly, and just above it.
                    let rare = (0 ..< lexicon.formCount).filter { !lstm.isModelWord(formAt: $0) }.map { values[$0] }
                    let top = rare.max()!
                    floors += [top, top.nextUp, rare.min()!]
                }
                for floor in floors {
                    var seen: [Int: UInt64] = [:]
                    readout.forEach(atLeast: floor) { form, value in
                        TestSupport.expect(seen.updateValue(value.bitPattern, forKey: form) == nil, "\(name) form \(form) twice")
                    }
                    let expected = Dictionary(uniqueKeysWithValues: values.indices.filter { values[$0] >= floor }
                        .map { ($0, values[$0].bitPattern) })
                    TestSupport.expectEqual(seen, expected, "\(name) \(context) at \(floor)")
                }
            }
        }
    }

    /// `forgetContext()` drops the LSTM's buffers with its states; the next read-out is the same.
    private static func testReadOutForgetsWithItsModel() {
        let model = AutocorrectCoreTests.fixtureModel("lstm")
        var readout = WordReadout()
        model.readOut(context: ["they", "love"], allFormsOf: lexicon, into: &readout)
        let before = bits(every(readout))
        model.forgetContext()
        readout.removeAll()
        model.readOut(context: ["they", "love"], allFormsOf: lexicon, into: &readout)
        TestSupport.expectEqual(bits(every(readout)), before)
    }

    // MARK: The corrector's buffers

    /// One `KeyMatches` reused across typed keys of every length finds what a fresh call finds.
    private static func testKeyMatchesReuseTheirBuffers() {
        var matches = KeyMatches()
        for word in ["teh", "a", "thier", "cst", "lvoe", "interstellar", "zork", "the", ""] {
            let codes = word.utf8.map { Int($0 - UInt8(ascii: "a")) }
            for limit in [0, 2, 1] {
                lexicon.keys(within: limit, of: codes, into: &matches)
                let fresh = lexicon.keys(within: limit, of: codes)
                TestSupport.expectEqual(matches.matches.map(\.node), fresh.map(\.node), "\(word) \(limit)")
                TestSupport.expectEqual(matches.matches.map { Array(matches.codes(of: $0)) }, fresh.map(\.codes), "\(word) \(limit)")
                TestSupport.expectEqual(matches.matches.map(\.distance), fresh.map(\.distance), "\(word) \(limit)")
                TestSupport.expectEqual(matches.longest, fresh.map(\.codes.count).max() ?? 0)
            }
        }
    }

    /// A corrector that has typed other words, and forgotten its context between some, predicts and reviews each word as
    /// a new corrector does, with and without the spelling channel.
    private static func testReusedCorrectorBuffersChangeNoResult() {
        let keys = AutocorrectCoreTests.fixtureKeys
        let words = ["teh", "thier", "cst", "lvoe", "a", "becuase", "the", "zork", "cant", "interstellar"]
        for spelling in [nil, AutocorrectCoreTests.fixtureSpelling] {
            for index in 0 ..< 2 {
                var params = AutocorrectCoreTests.fixtureParams(index)
                if spelling != nil { params.wSpelling = 0.2 }
                let reused = Autocorrector(lexicon: lexicon, model: AutocorrectCoreTests.fixtureModel("lstm"),
                                           touch: AutocorrectCoreTests.fixtureTouch, spelling: spelling)
                var context = ""
                for (n, word) in words.enumerated() {
                    let points = word.map { letter -> (x: Double, y: Double)? in
                        let frame = keys.first { $0.action == .character(String(letter)) }?.frame
                        return frame.map { ($0.midX + 3, $0.midY - 2) }
                    }
                    let fresh = Autocorrector(lexicon: lexicon, model: AutocorrectCoreTests.fixtureModel("lstm"),
                                              touch: AutocorrectCoreTests.fixtureTouch, spelling: spelling)
                    for end in 1 ... word.count {
                        let typed = String(word.prefix(end)), taps = Array(points.prefix(end))
                        TestSupport.expectEqual(
                            reused.predictions(context: context, word: typed, points: taps, keys: keys, params: params, limit: 3),
                            fresh.predictions(context: context, word: typed, points: taps, keys: keys, params: params, limit: 3),
                            "\(typed) after \(context)")
                    }
                    TestSupport.expectEqual(
                        reused.review(context: context, word: word, points: points, keys: keys, params: params, limit: 3),
                        fresh.review(context: context, word: word, points: points, keys: keys, params: params, limit: 3))
                    TestSupport.expectEqual(reused.nextWords(context: context + word + " ", limit: 3),
                                            fresh.nextWords(context: context + word + " ", limit: 3))
                    context += word + " "
                    if n % 4 == 3 { reused.forgetContext() }
                }
            }
        }
    }
}

private extension TestSupport {
    /// `expectEqual` with what was compared, for failures inside loops.
    static func expectEqual<T: Equatable>(_ actual: T, _ expected: T, _ message: String, file: StaticString = #filePath,
                                          line: UInt = #line) {
        expect(actual == expected, "\(message): expected \(expected), got \(actual)", file: file, line: line)
    }
}
