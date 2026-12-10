import Foundation

/// The tap prior's rolling reading (ARCHITECTURE.md, "Soft key edges", Rolling reading): short contexts as the reference
/// reads them, long lines from the run's start against a direct run of the model, the recent surprise read the same way,
/// and the cost of typing on past the model's context length. Synthetic weights (`TapFixtures`) only.
enum TapPriorRollingTests {
    static var tests: [TestCase] {
        [
            ("rollingReadsShortContextsAsTheReference", testRollingReadsShortContextsAsTheReference),
            ("rollingReadsALongLineFromItsRunStart", testRollingReadsALongLineFromItsRunStart),
            ("rollingSurpriseReadsEachPrefixTheSameWay", testRollingSurpriseReadsEachPrefixTheSameWay),
            ("rollingCostsAboutOneStepPerCharacter", testRollingCostsAboutOneStepPerCharacter),
        ]
    }

    // MARK: Support

    private static func model() -> TapModel {
        try! TapModel(data: Data(base64Encoded: TapFixtures.gruBase64)!)
    }

    /// A context's normalized symbol ids (`TapPrior.symbols`, from 1).
    private static func ids(_ text: String) -> [Int] {
        TapPrior.normalizeContext(text).unicodeScalars.map { TapPrior.symbols.firstIndex(of: $0)! + 1 }
    }

    /// The model run directly over `symbols` from a zero state.
    private static func run(_ model: TapModel, _ symbols: [Int]) -> [Double] {
        var state = model.initialState
        var scratch = [Float](repeating: 0, count: 3 * model.hidden)
        for symbol in symbols { model.step(&state, symbol: symbol, scratch: &scratch) }
        return model.logProbs(state)
    }

    /// The rolling reading of the first `length` of `ids`, run directly: from BOS below the context length, else from a
    /// zero state at the run's start.
    private static func rolling(_ model: TapModel, _ ids: [Int], _ length: Int) -> [Double] {
        guard length >= model.contextLength else { return run(model, [TapModel.bos] + ids.prefix(length)) }
        let start = TapPrior.rollingStart(length: length, contextLength: model.contextLength)
        return run(model, Array(ids[start ..< length]))
    }

    private static let line = "the quick brown fox jumps over the lazy dog, then it naps in the warm sun all afternoon. "

    // MARK: The rolling reading

    /// Below the model's context length a rolling prior reads exactly as the reference (BOS, then the context), bit for bit
    /// the windowed prior's reading; the windowed reading stays the default.
    private static func testRollingReadsShortContextsAsTheReference() {
        let model = model()
        TestSupport.expectEqual(TapPrior(model: model).reading, .windowed)
        var windowed = TapPrior(model: model, surpriseWindow: 8)
        var rolling = TapPrior(model: model, surpriseWindow: 8, reading: .rolling)
        var compared = 0
        for context in TapFixtures.contexts where context.normalized.count < model.contextLength {
            let expected = windowed.prediction(context: context.text)
            let read = rolling.prediction(context: context.text)
            TestSupport.expectEqual(read.logProbs, expected.logProbs)
            TestSupport.expectEqual(read.surprise, expected.surprise)
            for (a, e) in zip(read.logProbs, context.logProbs) where !(abs(a - e) <= 1e-4) {
                TestSupport.expect(false, "\(context.normalized): \(a) vs \(e)")
                break
            }
            compared += 1
        }
        TestSupport.expect(compared >= 3, "compared \(compared) short contexts")
    }

    /// At or past the context length n, a rolling prior reads the line from a zero state at the last multiple of n / 2 that
    /// leaves at least n / 2 symbols: its last n / 2 to n − 1 symbols. The same typed on or read cold.
    private static func testRollingReadsALongLineFromItsRunStart() {
        let model = model()
        let n = model.contextLength, half = n / 2
        let symbols = ids(line)
        TestSupport.expect(symbols.count > 3 * n, "a line of several runs")
        var typed = TapPrior(model: model, surpriseWindow: 8, reading: .rolling)
        for length in n ... symbols.count {
            let start = TapPrior.rollingStart(length: length, contextLength: n)
            TestSupport.expect(start % half == 0 && length - start >= half && length - start < n, "run \(start) for \(length)")
            let context = String(line.prefix(length))
            TestSupport.expectEqual(ids(context).count, length)
            let expected = rolling(model, symbols, length)
            TestSupport.expectEqual(typed.logProbs(context: context), expected)
            var cold = TapPrior(model: model, surpriseWindow: 8, reading: .rolling)
            TestSupport.expectEqual(cold.logProbs(for: TapPrior.prepare(context: context)), expected)
        }
        // A window reads differently past n: the readings are two contracts.
        var windowed = TapPrior(model: model, surpriseWindow: 8)
        let context = String(line.prefix(n + 3))
        TestSupport.expectEqual(windowed.logProbs(context: context), run(model, Array(symbols[3 ..< n + 3])))
    }

    /// The recent surprise reads each prefix it averages the same way: the mean over the last letters and spaces of
    /// −log2 P(that character | the rolling reading before it).
    private static func testRollingSurpriseReadsEachPrefixTheSameWay() {
        let model = model()
        let symbols = ids(line)
        var prior = TapPrior(model: model, surpriseWindow: 8, reading: .rolling)
        for length in [model.contextLength - 3, model.contextLength + 5, 2 * model.contextLength + 1, symbols.count] {
            let taps = (0 ..< length).filter { symbols[$0] <= TapPrior.output.count }.suffix(8)
            var bits = 0.0
            for index in taps { bits += -rolling(model, symbols, index)[symbols[index] - 1] / log(2.0) }
            let prediction = prior.prediction(context: String(line.prefix(length)))
            TestSupport.expect(abs(prediction.surprise - bits / Double(taps.count)) <= 1e-12, "surprise at \(length)")
            TestSupport.expectEqual(prediction.logProbs, rolling(model, symbols, length))
            var lazy = TapPrior(model: model, surpriseWindow: 8, reading: .rolling)
            let prepared = TapPrior.prepare(context: String(line.prefix(length)))
            TestSupport.expectEqual(lazy.logProbs(for: prepared), prediction.logProbs)
            TestSupport.expectEqual(lazy.surprise(for: prepared), prediction.surprise)
        }
    }

    /// Typing on past the context length costs a rolling prior about one GRU step a character, and at most n / 2 when its
    /// run moves on, where a windowed prior runs n steps for every new character, and n for every uncached prefix the
    /// surprise reads. With an off-centre tap only every ninth character the windowed prior reruns the surprise's windows;
    /// the rolling one continues its run (at most about 2n steps where the run moves on).
    private static func testRollingCostsAboutOneStepPerCharacter() {
        let model = model()
        let n = model.contextLength
        let long = String(repeating: line, count: 4)
        func costs(_ reading: TapPrior.Reading, every stride: Int) -> [Int] {
            var prior = TapPrior(model: model, surpriseWindow: 8, reading: reading)
            var costs: [Int] = []
            for length in Swift.stride(from: 1, through: long.count, by: stride) {
                let before = prior.steps
                let prepared = TapPrior.prepare(context: String(long.prefix(length)))
                _ = prior.logProbs(for: prepared)
                _ = prior.surprise(for: prepared)
                if length >= 2 * n { costs.append(prior.steps - before) }
            }
            return costs
        }
        let everyRolling = costs(.rolling, every: 1), everyWindowed = costs(.windowed, every: 1)
        TestSupport.expect(everyWindowed.allSatisfy { $0 >= n }, "a window runs n steps")
        TestSupport.expect(everyRolling.allSatisfy { $0 <= n / 2 }, "rolling at most n / 2: \(everyRolling.max() ?? 0)")
        TestSupport.expect(everyRolling.filter { $0 > 1 }.count * (n / 2) <= everyRolling.count + n,
                           "one step a character but when the run moves on")
        let sparseRolling = costs(.rolling, every: 9), sparseWindowed = costs(.windowed, every: 9)
        TestSupport.expect(sparseWindowed.allSatisfy { $0 >= 8 * n }, "the surprise's windows: \(sparseWindowed.min() ?? 0)")
        TestSupport.expect(sparseRolling.allSatisfy { $0 <= 2 * n + 9 }, "rolling: \(sparseRolling.max() ?? 0)")
        TestSupport.expect(4 * sparseRolling.reduce(0, +) < sparseWindowed.reduce(0, +), "rolling a quarter of the windows' cost")
    }
}
