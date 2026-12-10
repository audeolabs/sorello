import DictationCore
import DictionaryKit
import Foundation
import Testing
@testable import SpeechEngine

/// A screen note's narration (ARCHITECTURE.md, section 14, "The note", step 1): a file's words with their times in
/// the file, with the fake model, which hears a word at every whole second of what it is given.
struct TimedWordsTests {
    typealias Segment = FileTests.Segment

    func words(_ segments: [Segment], log: ModelLog = ModelLog(), entries: [DictionaryEntry] = [])
        async throws -> [TimedWord] {
        let snapshot = DictionarySnapshot(revision: 1, entries: entries)
        let engine = SpeechEngine(loader: fakeLoader(log), dictionary: { _ in snapshot })
        let result = await within(30) { () async -> Result<[TimedWord], FileSpeechFailure> in
            do throws(FileSpeechFailure) {
                return .success(try await engine.transcribeWords(open: {
                    FileTests.SignalSource(segments, log: FileTests.SourceLog(), model: log)
                }))
            } catch {
                return .failure(error)
            }
        }
        return try #require(result).get()
    }

    @Test func eachWordHasItsTimeInTheFileSilenceIncluded() async throws {
        // Compacted, the leading silence would shrink to 0.3 s and every later word would move earlier.
        let heard = try await words([.silence(4), .tone(3)])
        #expect(heard.map(\.time) == [0, 1, 2, 3, 4, 5, 6])
        #expect(heard.first?.text == "W0")
        #expect(heard.last?.text == "w6.")
    }

    @Test func wordsAcrossChunksAreJoinedOnceInOrder() async throws {
        let heard = try await words([.tone(20), .silence(14), .tone(2)])
        #expect(heard.map(\.time) == (0..<36).map(Double.init))
        #expect(Set(heard.map(\.time)).count == heard.count)
    }

    /// The words are written as a dictation's are, spellings then casing (DESIGN §3.7), while each written word stands
    /// where one was heard; where a spelling is written as another number of words, they get the dictionary's casing
    /// alone, and keep their times.
    @Test func wordsAreWrittenAsTheDictionaryWritesThemWhileEachKeepsItsTime() async throws {
        let plexa = DictionaryEntry(text: "Plexa", strength: 1, soundsLike: ["w1"])
        let cased = DictionaryEntry(text: "W3", strength: 1)
        let written = try await words([.tone(5)], entries: [plexa, cased])
        #expect(written.map(\.text) == ["W0", "Plexa", "w2", "W3", "w4."])
        #expect(written.map(\.time) == [0, 1, 2, 3, 4])

        let joining = DictionaryEntry(text: "Quorb", strength: 1, soundsLike: ["w1 w2"])
        let casedOnly = try await words([.tone(5)], entries: [joining, cased])
        #expect(casedOnly.map(\.text) == ["W0", "w1", "w2", "W3", "w4."])
        #expect(casedOnly.map(\.time) == [0, 1, 2, 3, 4])

        // One spelling joins two words and another splits one: as many words in all, but not where they were heard.
        let splitting = DictionaryEntry(text: "Plexa Bay", strength: 1, soundsLike: ["w3"])
        let cased4 = DictionaryEntry(text: "W4", strength: 1)
        let shifted = try await words([.tone(6)], entries: [joining, splitting, cased4])
        #expect(shifted.map(\.text) == ["W0", "w1", "w2", "w3", "W4", "w5."])
        #expect(shifted.map(\.time) == [0, 1, 2, 3, 4, 5])
    }

    @Test func aFileThatCannotBeOpenedFailsAtOnce() async throws {
        let engine = SpeechEngine(loader: fakeLoader(ModelLog()), dictionary: { _ in .empty })
        let missing = FileManager.default.temporaryDirectory.appendingPathComponent("no-such-note-\(UUID()).mov")
        await #expect(throws: FileSpeechFailure.cannotOpen) { try await engine.transcribeWords(file: missing) }
    }
}
