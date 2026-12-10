import Foundation
import Testing
@testable import DictionaryKit

/// Sounds-like spellings (DESIGN §3.7): what they may be, that a key means one thing, that edits keep them, that they
/// are boosted with their entry, and that a written spelling becomes its entry. All words are invented.
struct SoundsLikeTests {
    private func spellings(_ list: [String], word: String = "Sorello",
                           encoder: BPEEncoder? = testEncoder) -> Result<[String], SoundsLikeError> {
        SoundsLike.validate(list, word: word, encoder: encoder)
    }

    @Test func validation() {
        #expect(SoundsLike.maxSpellings == 4)
        // Normalized as entries are, in the user's order.
        #expect(spellings(["  so   rello ", "Sarello"]) == .success(["so rello", "Sarello"]))
        #expect(spellings([]) == .success([]))
        // A repeat by key is one spelling: the first is kept, and repeats do not count toward the limit.
        #expect(spellings(["Sarello", "sarello", "SARELLO", "Cerello", "Zarello", "Serrello"])
                == .success(["Sarello", "Cerello", "Zarello", "Serrello"]))
        #expect(spellings(["Sarello", "Cerello", "Zarello", "Serrello", "Sorrelo"]) == .failure(.tooMany))
        // The word itself, by key, is not a spelling of it.
        #expect(spellings(["sorello"]) == .failure(.sameAsWord))
        #expect(spellings(["SORELLO"], word: "Sorello") == .failure(.sameAsWord))
        // §1.1's text rules, steps 1 to 3.
        #expect(spellings(["  "]) == .failure(.invalid(.empty)))
        #expect(spellings(["a b c d e f g h i"]) == .failure(.invalid(.tooManyWords)))
        #expect(spellings([String(repeating: "a", count: 101)]) == .failure(.invalid(.tooLong)))
        #expect(spellings(["1234"]) == .failure(.invalid(.noLetter)))
        #expect(spellings(["s\u{7}rello"], encoder: nil) == .failure(.invalid(.unencodable)))
        #expect(spellings(["sörello"]) == .failure(.invalid(.unencodable)), "Not in the test vocabulary")
        #expect(spellings(["sörello"], encoder: nil) == .success(["sörello"]), "Without a vocabulary, not checked")
        // Settings separates spellings with commas, so none can hold one.
        #expect(spellings(["so, rello"]) == .failure(.comma))
    }

    @Test func settingsSeparatesSpellingsWithCommas() {
        #expect(SoundsLike.parse("Sarello, so rello") == ["Sarello", "so rello"])
        #expect(SoundsLike.parse(" , Sarello,,  ,so   rello ,") == ["Sarello", "so   rello"])
        #expect(SoundsLike.parse("") == [])
        #expect(SoundsLike.parse("   ") == [])
    }

    @Test func errorsNeverQuoteASpelling() {
        let errors: [SoundsLikeError] = [.invalid(.empty), .invalid(.tooManyWords), .invalid(.tooLong),
                                         .invalid(.noLetter), .invalid(.unencodable), .comma, .sameAsWord, .tooMany,
                                         .taken]
        #expect(Set(errors.map(\.message)).count == errors.count, "Each says something different")
        #expect(SoundsLikeError.tooMany.message.contains("4"))
        let changes: [DictionaryChangeError] = [.soundsLike(.taken), .spellingOfAnotherWord]
        #expect(Set(changes.map(\.message)).count == 2)
        #expect(!DictionaryChangeError.spellingOfAnotherWord.message.isEmpty)
    }

    @Test func oneKeyOneMeaning() throws {
        let editor = DictionaryEditor(encoder: testEncoder)
        var dictionary = try editor.saving(text: "Sorello", strength: 1, soundsLike: ["Sarello", "so rello"],
                                           replacing: nil, in: CustomDictionary()).get()
        dictionary = try editor.saving(text: "Kestrova", strength: 2, soundsLike: ["Castrova"], replacing: nil,
                                       in: dictionary).get()
        #expect(dictionary.entries.map(\.soundsLike) == [["Sarello", "so rello"], ["Castrova"]])

        // A spelling may not be another entry's key, nor another entry's spelling, whatever its case.
        #expect(editor.saving(text: "Kestrova", strength: 2, soundsLike: ["sorello"], replacing: nil,
                              in: dictionary).failure == .soundsLike(.taken))
        #expect(editor.saving(text: "Kestrova", strength: 2, soundsLike: ["SARELLO"], replacing: nil,
                              in: dictionary).failure == .soundsLike(.taken))
        #expect(editor.saving(text: "Plexa", strength: 1, soundsLike: ["so rello"], replacing: nil,
                              in: dictionary).failure == .soundsLike(.taken))
        // An entry may not be another entry's spelling.
        #expect(editor.saving(text: "sarello", strength: 1, replacing: nil, in: dictionary).failure
                == .spellingOfAnotherWord)
        #expect(editor.saving(text: "Castrova", strength: 1, soundsLike: [], replacing: nil, in: dictionary).failure
                == .spellingOfAnotherWord)
        // Saving an entry again with its own spellings is no conflict with itself.
        let again = try editor.saving(text: "Sorello", strength: 4, soundsLike: ["Sarello", "so rello"],
                                      replacing: nil, in: dictionary).get()
        #expect(again.entries.map(\.strength) == [4, 2])
        // A spelling given up by one entry is free for another.
        let freed = try editor.saving(text: "Sorello", strength: 1, soundsLike: ["so rello"], replacing: nil,
                                      in: dictionary).get()
        let taken = try editor.saving(text: "Plexa", strength: 1, soundsLike: ["Sarello"], replacing: nil,
                                      in: freed).get()
        #expect(taken.entries.map(\.soundsLike) == [["so rello"], ["Castrova"], ["Sarello"]])
        // A removed entry's spellings are free too.
        let removed = try #require(editor.removing(DictionaryKey("Sorello"), in: dictionary)).get()
        #expect(editor.saving(text: "Sarello", strength: 1, replacing: nil, in: removed).isSuccess)

        // A dictionary that breaks the rule could not have been saved.
        #expect(CustomDictionary(entries: [DictionaryEntry(text: "Sorello", strength: 1, soundsLike: ["Sarello"]),
                                           DictionaryEntry(text: "Sarello", strength: 1)], ignore: []) == nil)
        #expect(CustomDictionary(entries: [DictionaryEntry(text: "Sorello", strength: 1, soundsLike: ["Sarello"]),
                                           DictionaryEntry(text: "Plexa", strength: 1, soundsLike: ["sarello"])],
                                 ignore: []) == nil)
        #expect(CustomDictionary(entries: [DictionaryEntry(text: "Sorello", strength: 1, soundsLike: ["Sarello"]),
                                           DictionaryEntry(text: "Plexa", strength: 1, soundsLike: ["Plaxa"])],
                                 ignore: []) != nil)
    }

    @Test func spellingsAreCheckedWhenSaved() {
        let editor = DictionaryEditor(encoder: testEncoder)
        // The entry's own text comes first, then its spellings.
        #expect(editor.saving(text: "1234", strength: 1, soundsLike: ["so, rello"], replacing: nil,
                              in: CustomDictionary()).failure == .invalid(.noLetter))
        #expect(editor.saving(text: "Sorello", strength: 1, soundsLike: ["so, rello"], replacing: nil,
                              in: CustomDictionary()).failure == .soundsLike(.comma))
        #expect(editor.saving(text: "Sorello", strength: 1, soundsLike: ["SORELLO"], replacing: nil,
                              in: CustomDictionary()).failure == .soundsLike(.sameAsWord))
        #expect(DictionaryEditor(encoder: nil).saving(text: "Sorello", strength: 1, soundsLike: ["Sarello"],
                                                      replacing: nil, in: CustomDictionary()).failure
                == .noVocabulary)
    }

    @Test func editsKeepSpellings() throws {
        let editor = DictionaryEditor(encoder: testEncoder)
        let base = try editor.saving(text: "Sorello", strength: 1, soundsLike: ["Sarello"], replacing: nil,
                                     in: CustomDictionary()).get()
        // Without spellings given, a save keeps the entry's; the iPhone app's edits call it so.
        let stronger = try editor.saving(text: "Sorello", strength: 2, replacing: DictionaryKey("Sorello"),
                                         in: base).get()
        #expect(stronger.entries == [DictionaryEntry(text: "Sorello", strength: 2, soundsLike: ["Sarello"])])
        let sameKey = try editor.saving(text: "sorello", strength: 1, replacing: nil, in: base).get()
        #expect(sameKey.entries.map(\.soundsLike) == [["Sarello"]], "The entry the save replaces keeps them")
        // A new text keeps them under its new key, checked against it.
        let renamed = try editor.saving(text: "Sorelo", strength: 1, replacing: DictionaryKey("Sorello"),
                                        in: base).get()
        #expect(renamed.entries == [DictionaryEntry(text: "Sorelo", strength: 1, soundsLike: ["Sarello"])])
        #expect(editor.saving(text: "Sarello", strength: 1, replacing: DictionaryKey("Sorello"), in: base).failure
                == .soundsLike(.sameAsWord))
        // Given, they replace what it had; empty removes them.
        let cleared = try editor.saving(text: "Sorello", strength: 1, soundsLike: [], replacing: nil, in: base).get()
        #expect(cleared.entries.map(\.soundsLike) == [[]])

        // A suggestion's Add for a word already there keeps its spellings, with or without an app.
        var scoped = ScopedDictionary()
        scoped.dictionary = base
        let chat = try #require(DictionaryApp(id: "com.example.chat", name: "Chat"))
        let scopedEditor = ScopedDictionaryEditor(encoder: testEncoder)
        for app in [chat, nil] as [DictionaryApp?] {
            let added = try scopedEditor.adding("sorello", strength: 2.83, to: app, in: scoped).get()
            #expect(added.dictionary.entries == [DictionaryEntry(text: "Sorello", strength: 2.83,
                                                                 soundsLike: ["Sarello"])])
        }
        // A suggestion of a word that is a spelling would be refused.
        #expect(scopedEditor.adding("Sarello", strength: 1, to: nil, in: scoped).failure == .spellingOfAnotherWord)
        // Changing apps keeps them.
        let limited = try scopedEditor.saving(text: "Sorello", strength: 1, apps: [], replacing: DictionaryKey("Sorello"),
                                              in: scoped).get()
        #expect(limited.dictionary.entries.map(\.soundsLike) == [["Sarello"]])
    }

    @Test func storeEditsKeepSpellings() throws {
        let scratch = StoreTests.Scratch()
        let store = DictionaryStore(fileURL: scratch.file, encoder: testEncoder)
        try store.save(text: "Sorello", strength: 1, soundsLike: ["Sarello", "so rello"])
        try store.save(text: "Sorello", strength: 2, replacing: DictionaryKey("Sorello"))
        #expect(store.dictionary.dictionary.entries
                == [DictionaryEntry(text: "Sorello", strength: 2, soundsLike: ["Sarello", "so rello"])])
        let revision = store.revision
        try store.save(text: "Sorello", strength: 2, soundsLike: ["Sarello", "so rello"],
                       replacing: DictionaryKey("Sorello"))
        #expect(store.revision == revision, "The same spellings change nothing")
        try store.save(text: "Sorello", strength: 2, soundsLike: ["so rello"], replacing: DictionaryKey("Sorello"))
        #expect(store.revision == revision + 1, "Other spellings are a change")
        store.setUsesSpellings(true)
        #expect(store.snapshot(for: nil).entries.map(\.soundsLike) == [["so rello"]], "Decoding sees them")
        let reopened = DictionaryStore(fileURL: scratch.file, encoder: testEncoder)
        #expect(reopened.opening == .loaded)
        #expect(reopened.dictionary == store.dictionary, "They are saved")
        #expect(throws: DictionaryChangeError.soundsLike(.tooMany)) {
            try store.save(text: "Sorello", strength: 2, soundsLike: ["a", "b", "c", "d", "e"])
        }
    }

    /// Spellings are a Labs experiment, off until the app turns it on (DESIGN §3.7, "Labs"). Off, decoding sees none
    /// of them, but the dictionary keeps them through every edit and writes them back unchanged.
    @Test func offTheStoreKeepsSpellingsButDecodesWithout() throws {
        let scratch = StoreTests.Scratch()
        let store = DictionaryStore(fileURL: scratch.file, encoder: testEncoder)
        #expect(!store.usesSpellings, "Off until turned on")
        try store.save(text: "Sorello", strength: 1, soundsLike: ["Sarello", "so rello"])
        try store.save(text: "Plexa", strength: 2)
        #expect(store.snapshot(for: nil).entries
                == [DictionaryEntry(text: "Sorello", strength: 1), DictionaryEntry(text: "Plexa", strength: 2)])

        // Every edit but deleting the word keeps them.
        try store.save(text: "Sorello", strength: 4, replacing: DictionaryKey("Sorello"))
        try store.add("sorello", strength: 1, to: nil)
        try store.save(text: "Sorello", strength: 4)
        #expect(store.dictionary.dictionary.entries.first
                == DictionaryEntry(text: "Sorello", strength: 4, soundsLike: ["Sarello", "so rello"]))
        // They still mean their word, so another word cannot be one.
        #expect(throws: DictionaryChangeError.spellingOfAnotherWord) { try store.save(text: "sarello", strength: 1) }
        let saved = try Data(contentsOf: scratch.file)

        // A file with spellings, opened with the experiment off, is written back as it was.
        let reopened = DictionaryStore(fileURL: scratch.file, encoder: testEncoder)
        try reopened.save(text: "Plexa", strength: 1, replacing: DictionaryKey("Plexa"))
        try reopened.save(text: "Plexa", strength: 2, replacing: DictionaryKey("Plexa"))
        let rewritten = try Data(contentsOf: scratch.file)
        #expect(rewritten == saved, "Byte for byte")

        // Turning it on or off is a change of its own; setting it again is not.
        let revision = reopened.revision
        reopened.setUsesSpellings(true)
        #expect(reopened.usesSpellings && reopened.revision == revision + 1)
        #expect(reopened.snapshot(for: nil).revision == reopened.revision)
        #expect(reopened.snapshot(for: nil).entries.first?.soundsLike == ["Sarello", "so rello"])
        reopened.setUsesSpellings(true)
        #expect(reopened.revision == revision + 1)
        reopened.setUsesSpellings(false)
        #expect(reopened.revision == revision + 2)
        #expect(reopened.snapshot(for: nil).entries.allSatisfy { $0.soundsLike.isEmpty })
        let afterSwitching = try Data(contentsOf: scratch.file)
        #expect(afterSwitching == saved, "The switch is not in the file")
    }

    @Test func spellingsAreBoosted() {
        let plain = BiasGraph.phrases(entries: [entry("Zorbik", 2)], encoder: testEncoder)
        let withSpellings = BiasGraph.phrases(
            entries: [DictionaryEntry(text: "Zorbik", strength: 2, soundsLike: ["zor bick", "Sorbik"])],
            encoder: testEncoder)
        // The entry's own surfaces first, unchanged; then each spelling's surfaces, at the entry's strength.
        let expected = (BiasGraph.surfaces(of: "Zorbik") + BiasGraph.surfaces(of: "zor bick")
                        + BiasGraph.surfaces(of: "Sorbik")).map { testEncoder.encode(DictionaryText.string($0)) }
        var unique: [[Int]] = []
        for tokens in expected where !unique.contains(tokens) { unique.append(tokens) }
        #expect(withSpellings.map(\.tokens) == unique)
        #expect(withSpellings.allSatisfy { $0.strength == 2 })
        #expect(Array(withSpellings.prefix(plain.count)).map(\.tokens) == plain.map(\.tokens))
        // Built, a spelling's path earns a bonus.
        let graph = BiasGraph.build(entries: [DictionaryEntry(text: "Zorbik", strength: 2, soundsLike: ["Sorbik"])],
                                    encoder: testEncoder)
        let path = testEncoder.encode("Sorbik")
        var state = BiasGraph.root
        var bonus: Float = 0
        for token in path { (state, bonus) = graph?.step(state, token) ?? (state, 0) }
        #expect(bonus > 0, "The spelling's last token is boosted")
    }

    @Test func replacement() {
        let sorello = DictionaryEntry(text: "Sorello", strength: 1, soundsLike: ["Sarello", "so rello"])
        func apply(_ text: String, _ entries: [DictionaryEntry] = [sorello]) -> String {
            TranscriptRestorer.apply(text, entries: entries)
        }
        expectScalars(apply("ask sarello about it"), "ask Sorello about it")
        expectScalars(apply("Sarello, then SO RELLO."), "Sorello, then Sorello.")
        expectScalars(apply("so rello"), "Sorello")
        // Whole words only.
        expectScalars(apply("sarellos and isarello"), "sarellos and isarello")
        expectScalars(apply("so rellotta"), "so rellotta")
        expectScalars(apply("(sarello)"), "(Sorello)")
        // A run of spaces is not the one the spelling has.
        expectScalars(apply("so  rello"), "so  rello")
        // Longest first: a longer spelling of another entry wins where both start.
        let rello = DictionaryEntry(text: "Rellux", strength: 1, soundsLike: ["rello"])
        expectScalars(apply("so rello and rello", [rello, sorello]), "Sorello and Rellux")
        // The replacement is not scanned again: "Vel ora" would be Quix's spelling.
        let vel = DictionaryEntry(text: "Vel", strength: 1, soundsLike: ["bell"])
        let quix = DictionaryEntry(text: "Quix", strength: 1, soundsLike: ["vel ora"])
        expectScalars(apply("bell ora", [vel, quix]), "Vel ora")
        expectScalars(apply("vel ora", [vel, quix]), "Quix")
        // Then casing is restored (§1.4), so an entry written in lower case and a spelling both come out right.
        let nix = DictionaryEntry(text: "NixOS", strength: 1, soundsLike: ["nix o s"])
        expectScalars(apply("nix o s and nixos", [nix]), "NixOS and NixOS")
        // Without spellings, this is casing restoration alone.
        for text in ["i installed nixos", "Iphone is new", "sarello"] {
            let entries = [entry("NixOS"), entry("iPhone"), entry("Sorello")]
            expectScalars(apply(text, entries), CasingRestorer.apply(text, entries: entries))
        }
        expectScalars(apply("anything at all", []), "anything at all")

        // Word for word: only while every spelling written is as many words as its entry.
        let restorer = TranscriptRestorer(entries: [sorello, nix, DictionaryEntry(text: "Plexa", strength: 1,
                                                                                  soundsLike: ["plecksa"])])
        #expect(restorer.applyWordForWord("ask plecksa about nixos") == "ask Plexa about NixOS")
        #expect(restorer.applyWordForWord("ask so rello") == nil)
        #expect(restorer.applyWordForWord("nix o s") == nil)
        #expect(TranscriptRestorer(entries: [entry("NixOS")]).applyWordForWord("on nixos") == "on NixOS")
    }

    /// A transcript that is still growing settles as the whole would be written (ARCHITECTURE.md, section 5,
    /// "Progress"): its settled text, a space, then the rest written alone is the whole written at once. Words wait
    /// while a spelling or an entry could still join them to words not known yet.
    @Test func spellingsSettleWhatLaterWordsCannotChange() {
        let sorello = DictionaryEntry(text: "Sorello", strength: 1, soundsLike: ["Sarello", "so rello"])
        let york = DictionaryEntry(text: "New York City", strength: 1, soundsLike: ["newyork city"])
        let nix = DictionaryEntry(text: "NixOS", strength: 1, soundsLike: ["nix o s"])
        let quix = DictionaryEntry(text: "Quix Labs", strength: 1, soundsLike: ["quick"])
        let cases: [([DictionaryEntry], [String], Int, String)] = [
            // One word for one word settles at once.
            ([sorello], ["ask", "sarello"], 1, "ask"),
            ([sorello], ["ask", "sarello", "now"], 2, "ask Sorello"),
            // A spelling of two words holds back its first word until the next is known.
            ([sorello], ["so"], 0, ""),
            ([sorello], ["so", "rello", "is", "here"], 3, "Sorello is"),
            // A spelling that writes an entry of three words: casing waits as for any entry of three words.
            ([york], ["in", "newyork", "city", "today", "and", "then"], 3, "in New York City"),
            // Spelling then casing, each with words of its own to wait for.
            ([nix, sorello], ["nix", "o", "s", "and", "nixos", "with", "so", "rello", "ok", "ok"], 8,
             "NixOS and NixOS with Sorello"),
            // A spelling that writes an entry of two words, which another entry's casing can join to the next word.
            ([quix, entry("Quix Labs Two")], ["use", "quick", "two", "now"], 1, "use"),
            ([quix, entry("Quix Labs Two")], ["use", "quick", "now", "then", "a"], 3, "use Quix Labs now"),
            ([quix], [], 0, ""),
        ]
        for (entries, words, count, text) in cases {
            let restorer = TranscriptRestorer(entries: entries)
            let settled = restorer.settle(words)
            #expect(settled.count == count, "\(words)")
            expectScalars(settled.text, text)
        }

        // Whatever follows, the settled text is the front of the whole as written.
        let entries = [sorello, york, nix, quix, entry("Quix Labs Two"), entry("Sorello Bay")]
        let restorer = TranscriptRestorer(entries: entries)
        let vocabulary = ["so", "rello", "sarello", "bay", "newyork", "city", "nix", "o", "s", "quick", "labs", "two",
                          "a"]
        var transcripts: [[String]] = [[]]
        for _ in 0..<4 { transcripts = transcripts.flatMap { words in vocabulary.map { words + [$0] } } }
        for words in transcripts {
            let whole = restorer.apply(words.joined(separator: " "))
            for known in 0...words.count {
                let settled = restorer.settle(Array(words[..<known]))
                #expect(settled.count <= known)
                let rest = restorer.apply(words[settled.count...].joined(separator: " "))
                let joined = [settled.text, rest].filter { !$0.isEmpty }.joined(separator: " ")
                guard DictionaryText.same(joined, whole) else {
                    Issue.record("\(words) knowing \(known): \(joined) is not \(whole)")
                    return
                }
            }
        }
        // Without spellings, this is casing's own settling.
        let plain = [entry("New York City"), entry("NixOS")]
        let words = ["visit", "new", "york", "city", "on", "nixos"]
        for known in 0...words.count {
            let settled = TranscriptRestorer(entries: plain).settle(Array(words[..<known]))
            let expected = CasingRestorer.settle(Array(words[..<known]), entries: plain)
            #expect(settled.count == expected.count)
            expectScalars(settled.text, expected.text)
        }
    }
}
