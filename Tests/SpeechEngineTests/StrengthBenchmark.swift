import Darwin
import DictationCore
import DictionaryKit
import Foundation
import Testing
@testable import SpeechEngine

extension ModelTests {
    /// Opt in with SORELLO_STRENGTH_BENCHMARK=1 and SORELLO_MODEL_DIR. Run in Release, without parallel tests.
    /// Can also be copied unchanged into the baseline checkout. Only measurements leave the benchmark.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["SORELLO_STRENGTH_BENCHMARK"] == "1"))
    func strengthBenchmark() async throws {
        let bundle = try #require(Self.bundle)
        let vocabulary = try Data(contentsOf: bundle.appendingPathComponent("vocabulary.json"))
        let encoder = BPEEncoder(pieces: try BPEEncoder.vocabularyPieces(from: vocabulary))
        let short = try speech(sentence)
        let long = try speech(String(repeating: sentence + " ", count: 4))
        let entries = (0..<900).map { DictionaryEntry(text: "Quilnar\($0)", strength: 1) }
        for compute in [SpeechCompute.cpu, .neuralEngine] {
            for size in [0, entries.count] {
                let dictionary = Array(entries.prefix(size))
                let engine = try await engine(dictionary, compute: compute)
                for (label, samples, replacements) in [
                    ("name", short, ["Vexlomar"]),
                    ("second", short, ["Vexlomore"]),
                    ("miss", short, ["Quorvix"]),
                    ("three", short, ["Quorvix", "Wintalux", "Zeldifex"]),
                    ("overlap", long, ["Quorvix"]),
                ] {
                    var times: [Double] = []
                    var attempts = 0
                    for iteration in 0...5 {
                        let stream = engine.openStream(SpeechStreamOptions(retainForCorrection: true))
                        stream.append(samples)
                        let result = try #require(await finish(stream, within: 120)).get()
                        let id = try #require(result.correctionID)
                        var parts = result.text.components(separatedBy: " ")
                        let name = try #require(parts.firstIndex(of: "to")) + 1
                        for (index, word) in zip([name, 1, 3], replacements) {
                            try #require(index < parts.count)
                            parts[index] = word
                        }
                        let edited = parts.joined(separator: " ")
                        let start = ProcessInfo.processInfo.systemUptime
                        let outcome = await engine.verifyCorrection(typed: result.text, edited: edited, correctionID: id)
                        let ms = (ProcessInfo.processInfo.systemUptime - start) * 1000
                        // Check candidate eligibility and attempt count against the expected result for
                        // this synthetic voice, independently of the timed outcome. Never count a timeout.
                        let hit: Float? = label == "name" ? 1 : label == "second" ? 1.41 : nil
                        var count = 0
                        let expected = DictionarySuggestionFinder.verify(
                            typed: result.text, edited: edited, base: result.text, dictionary: dictionary,
                            ignore: [], encoder: encoder, now: { 0 }, isCancelled: { false }
                        ) { entry in
                            count += 1
                            if entry.strength == hit {
                                return edited
                            }
                            return result.text
                        }
                        let context = Comment(rawValue: "\(compute) entries=\(size) \(label) iteration=\(iteration)")
                        try #require(outcome != .unverified, context)
                        try #require(expected == outcome, context)
                        if let hit {
                            try #require(count == (hit == 1 ? 1 : 2), context)
                        } else {
                            try #require(outcome == .notRecognized && count == 7 * replacements.count)
                        }
                        if iteration == 0 { attempts = count } else {
                            try #require(count == attempts)
                            times.append(ms)
                        }
                    }
                    report(label, compute, size, attempts, times)
                }
                for (word, expected, attempts) in [("Quorvix", StrengthProbe.Outcome.notRecognized, 7),
                                                   ("Vexlomore", .recognized(strength: 1.41), 2),
                                                   ("billing", .alreadyRecognized, 0)] {
                    var times: [Double] = []
                    for iteration in 0...5 {
                        let start = ProcessInfo.processInfo.systemUptime
                        let result = try await engine.probeStrength(samples: short, word: word)
                        let ms = (ProcessInfo.processInfo.systemUptime - start) * 1000
                        try #require(result.outcome == expected)
                        if iteration > 0 { times.append(ms) }
                    }
                    report("probe", compute, size, attempts, times)
                }
            }
        }
        var usage = rusage()
        getrusage(RUSAGE_SELF, &usage)
        print("benchmark process peak_rss_bytes=\(usage.ru_maxrss)")
    }

    private func report(_ label: String, _ compute: SpeechCompute, _ size: Int, _ attempts: Int, _ ms: [Double]) {
        let median = ms.sorted()[ms.count / 2]
        print("strength \(compute) entries=\(size) \(label) attempts=\(attempts) "
              + "median_ms=\(median)")
    }
}
