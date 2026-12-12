import Foundation
import Testing
@testable import DictionaryKit

/// The bias graph, its decision rule and casing restoration (DESIGN §1.2, §1.4).
struct GraphTests {
    private func expectedBonus(_ score: Double) -> Float { Float(1.414 * score) }

    private func own(_ sigma: Double, _ depth: Double) -> Double { sigma * (1 + 3 * log(depth)) }

    private func bonus(_ graph: BiasGraph, path: [Int], token: Int) -> Float {
        var state = BiasGraph.root
        for step in path where step >= 0 { state = graph.step(state, step).state }
        return graph.step(state, token).bonus
    }

    @Test func candidateScoresMatchACombinedGraph() throws {
        let fixed: [(tokens: [Int], strength: Float)] = [([1, 2, 3], 2), ([2, 3], 5), ([4], 1)]
        let surfaces = [[2, 3], [1, 2, 4], [3, 2]]
        let bias = try StrengthBias(base: BiasGraph.build(phrases: fixed), surfaces: surfaces)
        for (slot, strength) in StrengthBias.strengths.enumerated() {
            let full = try #require(BiasGraph.build(phrases: fixed + surfaces.map { ($0, strength) }))
            var state = StrengthBias.State(), reference = BiasGraph.root
            for token in [1, 2, 1024, 3, 2, 4, 1, 2, 4, 0] {
                for leader in [0, 2, 4, 1024] {
                    var logits = [Float](repeating: 0, count: 1025)
                    logits[leader] = 7
                    let best = bias.decisions(state, logits: logits, unbiased: leader) { $0 == slot }[slot]
                    #expect(Int(best) == full.biasedArgmax(state: reference, logits: logits))
                }
                bias.advance(&state, token: token)
                reference = full.step(reference, token).state
            }
        }
    }

    @Test func graphHandCases() throws {
        let g1 = try BiasGraph(phrases: [([1, 2, 3], 1)], tokens: 1024)
        expectULP(bonus(g1, path: [], token: 1), expectedBonus(own(1, 1)))
        expectULP(bonus(g1, path: [1], token: 2), expectedBonus(own(1, 2)))
        expectULP(bonus(g1, path: [1, 2], token: 3), expectedBonus(own(1, 3)))
        expectULP(bonus(g1, path: [], token: 9), 0)

        let g2 = try BiasGraph(phrases: [([1, 2, 3], 0.25), ([2, 3], 4)], tokens: 1024)
        expectULP(bonus(g2, path: [], token: 1), expectedBonus(own(0.25, 1)))
        expectULP(bonus(g2, path: [1], token: 2), expectedBonus(max(own(0.25, 2), own(4, 1))))
        expectULP(bonus(g2, path: [1, 2], token: 3), expectedBonus(max(own(0.25, 3), own(4, 2))))
        // Order-invariant.
        let g2r = try BiasGraph(phrases: [([2, 3], 4), ([1, 2, 3], 0.25)], tokens: 1024)
        expectULP(bonus(g2r, path: [1, 2], token: 3), bonus(g2, path: [1, 2], token: 3))

        let g3 = try BiasGraph(phrases: [([5, 6], 1), ([5, 6], 2)], tokens: 1024)
        expectULP(bonus(g3, path: [], token: 5), expectedBonus(own(2, 1)))
        expectULP(bonus(g3, path: [5], token: 6), expectedBonus(own(2, 2)))

        let g4 = try BiasGraph(phrases: [([1, 2], 1)], tokens: 1024)
        expectULP(bonus(g4, path: [1, -1], token: 2), expectedBonus(own(1, 2)))
        #expect(g4.step(g4.step(BiasGraph.root, 1).state, 1024).bonus == 0)
        let afterOne = g4.step(BiasGraph.root, 1).state
        #expect(g4.step(afterOne, 1024).state == afterOne, "The blank keeps the state")
        expectULP(bonus(g4, path: [1, 7], token: 2), 0)

        // Failure transitions land on the longest suffix state.
        let suffix = try BiasGraph(phrases: [([1, 2, 3], 1), ([2, 3, 4], 1)], tokens: 1024)
        expectULP(bonus(suffix, path: [1, 2, 3], token: 4), expectedBonus(own(1, 3)))

        for invalid: [([Int], Float)] in [[([1024], 1)], [([-2], 1)], [([1], .nan)], [([], 1)], [([1], 0)]] {
            #expect(throws: BiasGraphError.self) {
                try BiasGraph(phrases: invalid.map { (tokens: $0.0, strength: $0.1) }, tokens: 1024)
            }
        }
        // Token-count Int32 bounds and out-of-range step lookups.
        #expect(throws: BiasGraphError.self) { try BiasGraph(phrases: [], tokens: -1) }
        #expect(throws: BiasGraphError.self) { try BiasGraph(phrases: [], tokens: Int(Int32.max) + 1) }
        #expect(g4.step(afterOne, -1).state == BiasGraph.root)
        #expect(g4.step(afterOne, Int.max).state == BiasGraph.root)
        #expect(try BiasGraph(phrases: [], tokens: 1024).isEmpty, "No phrases is empty")
    }

    @Test func blankWinsWhenThereAreNoNonBlankTokens() throws {
        let graph = try BiasGraph(phrases: [], tokens: 0)
        withUnsafePointer(to: Float(-1)) { logits in
            #expect(graph.biasedArgmax(state: BiasGraph.root, logits: logits) == 0)
            #expect(graph.biasedArgmax(state: BiasGraph.root, logits: logits, unbiasedBest: 0) == 0)
        }
    }

    @Test func decisionHandCases() throws {
        let logits = decisionLogits([1024: 5, 1: 3])
        let d1 = try BiasGraph(phrases: [([1], 1)], tokens: 1024)
        let d2 = try BiasGraph(phrases: [([1], 2)], tokens: 1024)
        let empty = try BiasGraph(phrases: [], tokens: 1024)
        logits.withUnsafeBufferPointer { buffer in
            guard let base = buffer.baseAddress else { return }
            #expect(d1.biasedArgmax(state: BiasGraph.root, logits: base) == 1024)
            #expect(d2.biasedArgmax(state: BiasGraph.root, logits: base) == 1)
            #expect(empty.biasedArgmax(state: BiasGraph.root, logits: base) == 1024)
        }
        // First maximum wins, after the bonus is added in f64.
        decisionLogits([1: 1, 2: 1]).withUnsafeBufferPointer { buffer in
            guard let base = buffer.baseAddress else { return }
            #expect(empty.biasedArgmax(state: BiasGraph.root, logits: base) == 1)
            #expect(empty.biasedArgmax(state: BiasGraph.root, logits: base, unbiasedBest: 1) == 1)
        }

        // Sparse biasedArgmax with precomputed unbiasedBest must match brute-force f64(logit) + f64(bonus) across
        // failure chains, overlapping bonuses, and exact tie-breaking (first maximum wins).
        let complex = try BiasGraph(phrases: [
            ([1, 2, 3], 1.0), ([2, 3, 4], 2.0), ([3, 4], 0.5), ([2], 1.41), ([10, 20, 30], 4.0), ([20, 30], 2.83),
        ], tokens: 1024)
        func referenceArgmax(_ graph: BiasGraph, state: Int, logits: [Float]) -> Int {
            var best = 0
            var bestValue = Double(logits[0]) + Double(graph.step(state, 0).bonus)
            for token in 1...graph.tokens {
                let value = Double(logits[token]) + Double(graph.step(state, token).bonus)
                if value > bestValue { best = token; bestValue = value }
            }
            return best
        }
        func unbiased(_ logits: [Float]) -> Int {
            var best = 0
            for token in 1..<logits.count where logits[token] > logits[best] { best = token }
            return best
        }
        let states = [
            BiasGraph.root,
            complex.step(BiasGraph.root, 1).state,
            complex.step(complex.step(BiasGraph.root, 1).state, 2).state,
            complex.step(complex.step(complex.step(BiasGraph.root, 1).state, 2).state, 3).state,
            complex.step(complex.step(BiasGraph.root, 10).state, 20).state,
        ]
        // Exact tie cases: boosted token before and after unbiasedBest, and unbiasedBest itself boosted.
        let bonusFor2 = complex.step(BiasGraph.root, 2).bonus
        let tieCases: [[Int: Float]] = [
            [5: 10, 2: 10 - bonusFor2],       // boosted index 2 ties unbiased 5 -> 2 wins
            [0: 10, 2: 10 - bonusFor2],       // boosted index 2 ties unbiased 0 -> 0 wins
            [2: 10, 1: 10],                   // unbiased 1 ties boosted 2 -> 2 wins via bonus
            [1024: 10, 2: 10 - bonusFor2],    // boosted index 2 ties blank 1024 -> 2 wins
        ]
        for map in tieCases {
            let values = decisionLogits(map)
            let u = unbiased(values)
            values.withUnsafeBufferPointer { buffer in
                guard let base = buffer.baseAddress else { return }
                for state in states {
                    let expected = referenceArgmax(complex, state: state, logits: values)
                    #expect(complex.biasedArgmax(state: state, logits: base) == expected)
                    #expect(complex.biasedArgmax(state: state, logits: base, unbiasedBest: u) == expected)
                }
            }
        }
        // Deterministic pseudo-random sweep over all states.
        var rng: UInt64 = 0xCAFE_BABE_1234_5678
        for _ in 0..<25 {
            var values = [Float](repeating: 0, count: 1025)
            for i in 0..<1025 {
                rng = rng &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
                values[i] = Float(Int(rng >> 42) % 400 - 200) / 10
            }
            let u = unbiased(values)
            values.withUnsafeBufferPointer { buffer in
                guard let base = buffer.baseAddress else { return }
                for state in states {
                    let expected = referenceArgmax(complex, state: state, logits: values)
                    #expect(complex.biasedArgmax(state: state, logits: base, unbiasedBest: u) == expected)
                }
            }
        }
    }

    @Test func surfacesAndBuild() {
        let surfaces = BiasGraph.surfaces(of: "new York city")
        #expect(surfaces == [s("new York city"), s("new york city"), s("New York city"), s("New York City")],
                "Surfaces: text, fold, upper1, each word upper1")
        #expect(BiasGraph.surfaces(of: "kubernetes") == [s("kubernetes"), s("Kubernetes")],
                "Duplicate surfaces are removed")
        #expect(BiasGraph.build(entries: [], encoder: testEncoder) == nil, "An empty dictionary builds no graph")
        // Unencodable optional variants are skipped, never the whole entry.
        let lowerOnly = BPEEncoder(pieces: ["<unk>", "▁", "k", "u", "b", "e"])
        let graph = BiasGraph.build(entries: [entry("Kube")], encoder: lowerOnly)
        #expect(graph != nil, "The folded variant still encodes")
        #expect(graph.map { bonus($0, path: [1, 2, 3, 4], token: 5) > 0 } == true, "Folded variant is boosted")

        // Pre-encoded base phrases + encodedSurfaces produce the exact same bonuses as BiasGraph.build(entries:),
        // even when candidate phrases share tokens with base entries at different strengths.
        let baseEntries = [entry("Kubernetes", 1.41), entry("New York", 2.0)]
        let candidate = entry("New York City", 4.0)
        let direct = BiasGraph.build(entries: baseEntries + [candidate], encoder: testEncoder)
        let basePhrases = BiasGraph.phrases(entries: baseEntries, encoder: testEncoder)
        let candidatePhrases = BiasGraph.encodedSurfaces(of: candidate.text, encoder: testEncoder)
            .map { (tokens: $0, strength: candidate.strength) }
        let combined = BiasGraph.build(phrases: basePhrases + candidatePhrases)
        #expect(direct != nil && combined != nil)
        if let direct, let combined {
            for probe in ["Kubernetes", "New York", "New York City", "new york city"] {
                let tokens = testEncoder.encode(probe)
                var s1 = BiasGraph.root, s2 = BiasGraph.root
                for token in tokens {
                    let r1 = direct.step(s1, token)
                    let r2 = combined.step(s2, token)
                    #expect(r1.bonus.bitPattern == r2.bonus.bitPattern, "Bit-exact bonus for \(probe)")
                    s1 = r1.state; s2 = r2.state
                }
            }
        }
    }

    @Test func casingHandCases() {
        let cases: [([String], String, String)] = [
            (["NixOS"], "i installed nixos on my laptop.", "i installed NixOS on my laptop."),
            (["iPhone"], "Iphone is new. my iphone works", "iPhone is new. my iPhone works"),
            (["kubectl"], "Kubectl get pods", "Kubectl get pods"),
            (["New York", "New York City"], "i live in new york city now", "i live in New York City now"),
            (["Rust"], "trusty rust_lang rust.", "trusty rust_lang Rust."),
            // Multi-word entries match single ASCII spaces only.
            (["New York"], "new  york and new\tyork", "new  york and new\tyork"),
            // A combining mark after the match is a word character.
            (["Rust"], "rust\u{301} rust", "rust\u{301} Rust"),
            // Replaced text is never rescanned; ties at equal length go by scalar order.
            (["AB", "Ab"], "ab", "AB"),
            // "İ" folds to two scalars, "i" and U+0307. A transcript scalar's fold is taken whole or not at all.
            (["İzmir"], "i\u{307}zmir and İZMIR", "İzmir and İzmir"),
            (["İ"], "i\u{307}x i\u{307}", "i\u{307}x İ"),
            (["Xi"], "xİ xi", "xİ Xi"),
            // Longest first by the scalars of the entry text, not of its fold: three beat two, though both fold to
            // three and "X" comes before "x".
            (["Xİ", "xI\u{307}"], "xi\u{307}", "xI\u{307}"),
            // Entries that start with a character that is not a word character match after a space or punctuation.
            ([".NET"], ".net and asp.net, (.Net)", ".NET and asp.net, (.NET)"),
            (["@MainActor", "C#"], "@mainactor func; c# and c#x", "@MainActor func; C# and c#x"),
            ([".NET", "NET"], ".net net", ".NET NET"),
            // Entries that share their first words: the longest that matches wins, and a match ends at a word's end.
            (["New York", "New York City", "New Yorker", "Newark"],
             "new yorker, new york city, new york. newark new yorkers",
             "New Yorker, New York City, New York. Newark new yorkers"),
        ]
        for (entries, input, expected) in cases {
            expectScalars(CasingRestorer.apply(input, entries: entries.map { entry($0) }), expected)
        }
    }

    /// One table restores any number of transcripts, each as `apply` and `settle` with its entries would.
    @Test func casingTableIsReusable() {
        let entries = ["New York City", "NixOS", "İzmir", ".NET", "kubectl"].map { entry($0) }
        let table = CasingRestorer.Table(entries: entries)
        #expect(!table.isEmpty)
        let transcripts = ["i run nixos in new york city", "İZMIR and .net", "kubectl get pods", "", "new york"]
        for _ in 0..<2 {
            for transcript in transcripts {
                expectScalars(table.apply(transcript), CasingRestorer.apply(transcript, entries: entries))
            }
        }
        let words = ["visit", "new", "york", "city", "on", "nixos"]
        for known in 0...words.count {
            let settled = table.settle(Array(words[..<known]))
            let expected = CasingRestorer.settle(Array(words[..<known]), entries: entries)
            #expect(settled.count == expected.count, "knowing \(known) words")
            expectScalars(settled.text, expected.text)
        }
        // Only lowercase entries: nothing to restore.
        #expect(CasingRestorer.carriesCase(entry("NixOS")) && CasingRestorer.carriesCase(entry("İzmir")))
        #expect(!CasingRestorer.carriesCase(entry("kubectl")) && !CasingRestorer.carriesCase(entry("i\u{307}zmir")))
        let inert = CasingRestorer.Table(entries: [entry("kubectl")])
        #expect(inert.isEmpty)
        expectScalars(inert.apply("Kubectl get pods"), "Kubectl get pods")
        #expect(inert.settle(["a", "b"]) == (2, "a b"))
    }

    /// Casing looks entries up by the fold of the word a match starts in (`CasingRestorer.Table`), which holds because
    /// no scalar folds to nothing, and none that is not a word character folds to one that starts with a word character.
    @Test func foldingNeverStartsAWordWhereThereWasNone() {
        var exceptions: [UInt32] = []
        for value in UInt32(0)...0x10FFFF {
            guard let scalar = Unicode.Scalar(value) else { continue }
            let folded = DictionaryText.fold(scalar)
            if folded.isEmpty || (!DictionaryText.isWordCharacter(scalar) && DictionaryText.isWordCharacter(folded[0])) {
                exceptions.append(value)
            }
        }
        #expect(exceptions.isEmpty)
    }

    /// Words settle as soon as no entry could still join them to words that are not known yet.
    @Test func casingSettlesWhatLaterWordsCannotChange() {
        let cases: [([String], [String], Int, String)] = [
            // Without entries that carry case, every known word settles as it is.
            ([], ["i", "live", "here."], 3, "i live here."),
            (["kubectl"], ["Kubectl", "get"], 2, "Kubectl get"),
            // An entry of one word changes only the word it matches.
            (["NixOS"], ["i", "run", "nixos"], 3, "i run NixOS"),
            // An entry of three words could still join the last two known words to words that follow.
            (["New York City"], ["i", "live", "in", "new", "york"], 3, "i live in"),
            (["New York City"], ["new", "york", "city", "is", "big"], 3, "New York City"),
            // A match across the last place the known words could be cut holds them back to its start.
            (["New York"], ["in", "new", "york"], 1, "in"),
            (["New York"], ["in", "new", "york", "today"], 3, "in New York"),
            ([], [], 0, ""),
            (["New York"], ["new"], 0, ""),
            // An entry that starts with punctuation, and one whose fold is longer than its text.
            ([".NET"], ["use", ".net", "now"], 3, "use .NET now"),
            (["İzmir Bay"], ["in", "i\u{307}zmir"], 1, "in"),
            (["İzmir Bay"], ["in", "i\u{307}zmir", "bay", "today"], 3, "in İzmir Bay"),
        ]
        for (entries, words, count, text) in cases {
            let settled = CasingRestorer.settle(words, entries: entries.map { entry($0) })
            #expect(settled.count == count, "\(words) with \(entries)")
            expectScalars(settled.text, text)
        }
    }
}
