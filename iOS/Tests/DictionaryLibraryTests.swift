import DictionaryKit
import Foundation

/// `DictionaryLibrary` over an isolated `UserDefaults` suite and a synthetic vocabulary. All words are invented.
enum DictionaryLibraryTests {
    static var tests: [TestCase] {
        [
            ("emptyStorage", isolated(testEmptyStorage)),
            ("savePersistsAndRaisesRevision", isolated(testSavePersistsAndRaisesRevision)),
            ("editRenamesAndRemoveDeletes", isolated(testEditRenamesAndRemoveDeletes)),
            ("invalidTextChangesNothing", isolated(testInvalidTextChangesNothing)),
            ("noVocabularyRefusesEdits", isolated(testNoVocabularyRefusesEdits)),
            ("unreadableDataIsKeptUntilReset", isolated(testUnreadableDataIsKeptUntilReset)),
            ("macFormatLoadsAndKeepsIgnoreList", isolated(testMacFormatLoadsAndKeepsIgnoreList)),
            ("earlierBuildsPayloadLoadsAndIsWrittenAsBefore", isolated(testEarlierBuildsPayloadLoadsAndIsWrittenAsBefore)),
            ("setStrengthKeepsText", isolated(testSetStrengthKeepsText)),
            ("strengthSteps", isolated(testStrengthSteps)),
            ("loadsOffTheMainActorOnce", isolated(testLoadsOffTheMainActorOnce)),
            ("aMemberUsedBeforeTheLoadWaitsForIt", isolated(testAMemberUsedBeforeTheLoadWaitsForIt)),
            ("loadWaitsWithoutBlocking", isolated(testLoadWaitsWithoutBlocking)),
            ("loadedSnapshotIsTheDictionaryAsLoaded", isolated(testLoadedSnapshotIsTheDictionaryAsLoaded)),
        ]
    }

    private static func isolated(_ body: @escaping @MainActor () -> Void) -> () -> Void {
        { MainActor.assumeIsolated { body() } }
    }

    /// Every lowercase and uppercase letter as its own piece, so any invented word is encodable; "#" is not.
    private static let encoder: BPEEncoder = {
        var pieces = ["<unk>", "▁"]
        pieces += "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ".unicodeScalars.map { String($0) }
        return BPEEncoder(pieces: pieces)
    }()

    /// A fresh suite, removed when `body` returns.
    @MainActor
    private static func withDefaults(_ body: (UserDefaults) -> Void) {
        let name = "SorelloIOSTests-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defer { defaults.removePersistentDomain(forName: name) }
        body(defaults)
    }

    @MainActor
    private static func testEmptyStorage() {
        withDefaults { defaults in
            let library = DictionaryLibrary(defaults: defaults, encoder: encoder)
            TestSupport.expectEqual(library.entries, [])
            TestSupport.expectEqual(library.snapshotEntries, [])
            TestSupport.expect(!library.loadFailed, "empty storage is not a failure")
            TestSupport.expect(library.canEdit, "empty storage refuses edits")
            TestSupport.expect(!library.isFull, "empty dictionary is full")
        }
    }

    @MainActor
    private static func testSavePersistsAndRaisesRevision() {
        withDefaults { defaults in
            let library = DictionaryLibrary(defaults: defaults, encoder: encoder)
            var changes = 0
            library.onChange = { changes += 1 }
            let before = library.revision
            TestSupport.expectEqual(library.save(text: "  Zorblax  ", strength: 2, replacing: nil), nil)
            TestSupport.expectEqual(library.entries, [DictionaryEntry(text: "Zorblax", strength: 2)])
            TestSupport.expectEqual(library.snapshotEntries, library.entries)
            TestSupport.expect(library.revision > before, "revision did not rise")
            TestSupport.expectEqual(changes, 1)

            let reloaded = DictionaryLibrary(defaults: defaults, encoder: encoder)
            TestSupport.expectEqual(reloaded.entries, [DictionaryEntry(text: "Zorblax", strength: 2)])
        }
    }

    @MainActor
    private static func testEditRenamesAndRemoveDeletes() {
        withDefaults { defaults in
            let library = DictionaryLibrary(defaults: defaults, encoder: encoder)
            _ = library.save(text: "Zorblax", strength: 1, replacing: nil)
            _ = library.save(text: "Quint Morrow", strength: 1.41, replacing: nil)
            let revision = library.revision
            TestSupport.expectEqual(library.save(text: "Zorblaxx", strength: 4, replacing: DictionaryKey("Zorblax")), nil)
            TestSupport.expect(!library.entries.contains { $0.text == "Zorblax" }, "the old entry stayed")
            TestSupport.expect(library.entries.contains(DictionaryEntry(text: "Zorblaxx", strength: 4)), "edit lost")
            TestSupport.expectEqual(library.entries.count, 2)
            TestSupport.expect(library.revision > revision, "edit did not raise revision")

            let afterEdit = library.revision
            library.remove(DictionaryKey("Quint Morrow"))
            TestSupport.expectEqual(library.entries, [DictionaryEntry(text: "Zorblaxx", strength: 4)])
            TestSupport.expect(library.revision > afterEdit, "remove did not raise revision")
            TestSupport.expectEqual(DictionaryLibrary(defaults: defaults, encoder: encoder).entries,
                                    [DictionaryEntry(text: "Zorblaxx", strength: 4)])
        }
    }

    @MainActor
    private static func testInvalidTextChangesNothing() {
        withDefaults { defaults in
            let library = DictionaryLibrary(defaults: defaults, encoder: encoder)
            _ = library.save(text: "Zorblax", strength: 1, replacing: nil)
            let stored = defaults.object(forKey: DictionaryStorage.entriesKey) as? Data
            let revision = library.revision
            TestSupport.expectEqual(library.save(text: "   ", strength: 1, replacing: nil), DictionaryEntryError.empty.message)
            TestSupport.expectEqual(library.save(text: "Zor#blax", strength: 1, replacing: nil),
                                    DictionaryEntryError.unencodable.message)
            TestSupport.expectEqual(library.save(text: "Quint", strength: 9, replacing: nil),
                                    DictionaryEntryError.invalidStrength.message)
            TestSupport.expectEqual(library.revision, revision)
            TestSupport.expectEqual(library.entries, [DictionaryEntry(text: "Zorblax", strength: 1)])
            TestSupport.expectEqual(defaults.object(forKey: DictionaryStorage.entriesKey) as? Data, stored)
        }
    }

    @MainActor
    private static func testNoVocabularyRefusesEdits() {
        withDefaults { defaults in
            let library = DictionaryLibrary(defaults: defaults, encoder: nil)
            TestSupport.expect(!library.canEdit, "edits allowed without a vocabulary")
            TestSupport.expectEqual(library.save(text: "Zorblax", strength: 1, replacing: nil), DictionaryChangeError.noVocabulary.message)
            TestSupport.expectEqual(library.entries, [])
            TestSupport.expectEqual(defaults.object(forKey: DictionaryStorage.entriesKey) == nil, true)
        }
    }

    @MainActor
    private static func testUnreadableDataIsKeptUntilReset() {
        let unreadable = [Data("not json".utf8) as Any, "a string, not data" as Any]
        for (key, bad) in [DictionaryStorage.entriesKey, DictionaryStorage.ignoreKey].flatMap({ key in unreadable.map { (key, $0) } }) {
            withDefaults { defaults in
                defaults.set(bad, forKey: key)
                let library = DictionaryLibrary(defaults: defaults, encoder: encoder)
                TestSupport.expect(library.loadFailed, "unreadable data loaded")
                TestSupport.expectEqual(library.entries, [])
                TestSupport.expectEqual(library.snapshotEntries, [])
                TestSupport.expect(!library.canEdit, "edits allowed over unreadable data")
                TestSupport.expect(library.save(text: "Zorblax", strength: 1, replacing: nil) != nil, "save over unreadable data")
                TestSupport.expect(library.setStrength(2, for: DictionaryKey("Zorblax")) != nil, "strength over unreadable data")
                TestSupport.expect((defaults.object(forKey: key) as AnyObject).isEqual(bad),
                                   "unreadable data was overwritten")

                var changes = 0
                library.onChange = { changes += 1 }
                let revision = library.revision
                library.reset()
                TestSupport.expect(!library.loadFailed, "still failed after reset")
                TestSupport.expect(library.canEdit, "no edits after reset")
                TestSupport.expect(defaults.object(forKey: key) == nil, "reset kept the data")
                TestSupport.expect(library.revision > revision, "reset did not raise revision")
                TestSupport.expectEqual(changes, 1)
                TestSupport.expectEqual(library.save(text: "Zorblax", strength: 1, replacing: nil), nil)
            }
        }
    }

    @MainActor
    private static func testMacFormatLoadsAndKeepsIgnoreList() {
        withDefaults { defaults in
            TestSupport.expectEqual(DictionaryStorage.entriesKey, "custom_dictionary")
            TestSupport.expectEqual(DictionaryStorage.ignoreKey, "custom_dictionary_ignore")
            // Written exactly as the macOS app writes it.
            defaults.set(Data(#"{"entries":[{"strength":1.41,"text":"Zorblax"}],"version":1}"#.utf8),
                         forKey: DictionaryStorage.entriesKey)
            defaults.set(Data(#"{"ignore":["quint"],"version":1}"#.utf8), forKey: DictionaryStorage.ignoreKey)
            let library = DictionaryLibrary(defaults: defaults, encoder: encoder)
            TestSupport.expect(!library.loadFailed, "macOS data did not load")
            TestSupport.expectEqual(library.entries, [DictionaryEntry(text: "Zorblax", strength: 1.41)])
            _ = library.save(text: "Morrow", strength: 1, replacing: nil)
            let reloaded = DictionaryLibrary(defaults: defaults, encoder: encoder)
            TestSupport.expectEqual(reloaded.dictionary.ignore, [DictionaryKey("quint")])
            TestSupport.expectEqual(reloaded.entries.count, 2)
        }
    }

    /// The dictionary an iPhone holds from the earlier build loads after the update: its keys, and its payloads byte
    /// for byte as that build's JSONEncoder wrote them (sorted keys, no spaces). A save writes the same bytes back.
    @MainActor
    private static func testEarlierBuildsPayloadLoadsAndIsWrittenAsBefore() {
        withDefaults { defaults in
            let entries = Data(#"{"entries":[{"strength":1,"text":"Zorblax"},{"strength":2.83,"text":"Quint Morrow"},{"strength":0.5,"text":"Vellum"}],"version":1}"#.utf8)
            let ignore = Data(#"{"ignore":["blorf","snee wobble"],"version":1}"#.utf8)
            defaults.set(entries, forKey: "custom_dictionary")
            defaults.set(ignore, forKey: "custom_dictionary_ignore")
            let library = DictionaryLibrary(defaults: defaults, encoder: encoder)
            TestSupport.expect(!library.loadFailed, "the earlier build's dictionary did not load")
            TestSupport.expectEqual(library.entries, [DictionaryEntry(text: "Zorblax", strength: 1),
                                                      DictionaryEntry(text: "Quint Morrow", strength: 2.83),
                                                      DictionaryEntry(text: "Vellum", strength: 0.5)])
            TestSupport.expectEqual(library.snapshotEntries, library.entries)
            TestSupport.expectEqual(library.dictionary.ignore, [DictionaryKey("blorf"), DictionaryKey("snee wobble")])
            TestSupport.expectEqual(library.setStrength(1, for: DictionaryKey("zorblax")), nil)
            TestSupport.expectEqual(defaults.object(forKey: "custom_dictionary") as? Data, entries)
            TestSupport.expectEqual(defaults.object(forKey: "custom_dictionary_ignore") as? Data, ignore)
        }
    }

    @MainActor
    private static func testSetStrengthKeepsText() {
        withDefaults { defaults in
            let library = DictionaryLibrary(defaults: defaults, encoder: encoder)
            _ = library.save(text: "Zorblax", strength: 1, replacing: nil)
            _ = library.save(text: "Morrow", strength: 1, replacing: nil)
            TestSupport.expectEqual(library.setStrength(2.83, for: DictionaryKey("zorblax")), nil)
            TestSupport.expectEqual(library.entries, [DictionaryEntry(text: "Zorblax", strength: 2.83),
                                                      DictionaryEntry(text: "Morrow", strength: 1)])
            TestSupport.expectEqual(library.setStrength(9, for: DictionaryKey("Zorblax")),
                                    DictionaryEntryError.invalidStrength.message)
            TestSupport.expect(library.setStrength(2, for: DictionaryKey("Quint")) != nil, "a missing entry was set")
            TestSupport.expectEqual(library.entries.count, 2)
            TestSupport.expectEqual(DictionaryLibrary(defaults: defaults, encoder: encoder).entries.first,
                                    DictionaryEntry(text: "Zorblax", strength: 2.83))
        }
    }

    @MainActor
    private static func testStrengthSteps() {
        TestSupport.expectEqual(DictionaryLibrary.strength(above: 1), 1.41)
        TestSupport.expectEqual(DictionaryLibrary.strength(below: 1), 0.5)
        TestSupport.expectEqual(DictionaryLibrary.strength(above: 5.66), 8)
        TestSupport.expectEqual(DictionaryLibrary.strength(above: 8), nil)
        TestSupport.expectEqual(DictionaryLibrary.strength(below: 0.5), nil)
        // Between presets (or below the lowest), the next preset in that direction.
        TestSupport.expectEqual(DictionaryLibrary.strength(above: 3), 4)
        TestSupport.expectEqual(DictionaryLibrary.strength(below: 3), 2.83)
        TestSupport.expectEqual(DictionaryLibrary.strength(above: 0.25), 0.5)
        TestSupport.expectEqual(DictionaryLibrary.strength(below: 0.25), nil)
    }

    // MARK: Loading

    /// A library whose load waits for `gate`, counting the vocabulary reads and whether one ran on the main thread.
    private final class GatedLoad: Sendable {
        let gate = DispatchSemaphore(value: 0)
        let reads = Locked(0)
        let readOnMain = Locked(false)

        func loadEncoder() -> BPEEncoder? {
            reads.update { $0 += 1 }
            if Thread.isMainThread { readOnMain.update { $0 = true } }
            gate.wait()
            return DictionaryLibraryTests.encoder
        }
    }

    /// `init` returns while the vocabulary and the saved dictionary are still loading, on a thread that is not the main
    /// one, and the load runs once however many ask for it.
    @MainActor
    private static func testLoadsOffTheMainActorOnce() {
        withDefaults { defaults in
            DictionaryStorage.save(CustomDictionary(entries: [DictionaryEntry(text: "Zorblax", strength: 2)], ignore: [])!,
                                   to: defaults)
            let load = GatedLoad()
            let library = DictionaryLibrary(defaults: defaults, loadEncoder: { load.loadEncoder() })
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { load.reads.current == 1 }, "the load never started")
            load.gate.signal()
            TestSupport.expectEqual(library.entries, [DictionaryEntry(text: "Zorblax", strength: 2)])
            _ = library.loading.snapshot()
            TestSupport.expectEqual(load.reads.current, 1)
            TestSupport.expect(!load.readOnMain.current, "the vocabulary was read on the main thread")
        }
    }

    /// An edit made before the load has finished waits for it, then applies to the dictionary as saved: no entry and no
    /// edit is lost.
    @MainActor
    private static func testAMemberUsedBeforeTheLoadWaitsForIt() {
        withDefaults { defaults in
            let saved = DictionaryEntry(text: "Zorblax", strength: 2)
            DictionaryStorage.save(CustomDictionary(entries: [saved], ignore: [])!, to: defaults)
            let load = GatedLoad()
            let library = DictionaryLibrary(defaults: defaults, loadEncoder: { load.loadEncoder() })
            // The load has begun on its own thread and holds; the edit below waits for it.
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { load.reads.current == 1 }, "the load never started")
            DispatchQueue.global().asyncAfter(deadline: .now() + 0.05) { load.gate.signal() }
            TestSupport.expect(library.canEdit, "edits refused before the load")
            TestSupport.expectEqual(library.save(text: "Quint Morrow", strength: 1, replacing: nil), nil)
            let both = [saved, DictionaryEntry(text: "Quint Morrow", strength: 1)]
            TestSupport.expectEqual(library.entries, both)
            TestSupport.expectEqual(DictionaryLibrary(defaults: defaults, encoder: encoder).entries, both)
        }
    }

    /// `load()` waits for the load while the main actor goes on.
    @MainActor
    private static func testLoadWaitsWithoutBlocking() {
        withDefaults { defaults in
            let load = GatedLoad()
            let library = DictionaryLibrary(defaults: defaults, loadEncoder: { load.loadEncoder() })
            var loaded = false
            Task {
                await library.load()
                loaded = true
            }
            _ = TestSupport.waitUntil(timeout: 0.1) { false }
            TestSupport.expect(!loaded, "load() returned before the load")
            load.gate.signal()
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { loaded }, "load() never returned")
            TestSupport.expect(library.canEdit, "the vocabulary did not load")
        }
    }

    /// From any thread, `loading.snapshot()` waits for the load and is the dictionary as loaded, at the library's first
    /// revision; empty while the saved data is unreadable.
    @MainActor
    private static func testLoadedSnapshotIsTheDictionaryAsLoaded() {
        withDefaults { defaults in
            let saved = DictionaryEntry(text: "Zorblax", strength: 2)
            DictionaryStorage.save(CustomDictionary(entries: [saved], ignore: [])!, to: defaults)
            let load = GatedLoad()
            let library = DictionaryLibrary(defaults: defaults, loadEncoder: { load.loadEncoder() })
            let loading = library.loading
            let snapshots = Locked<[DictionarySnapshot]>([])
            DispatchQueue.global().asyncAfter(deadline: .now() + 0.05) { load.gate.signal() }
            Concurrently.run(3) { _ in
                let snapshot = loading.snapshot()
                snapshots.update { $0.append(snapshot) }
            }
            let expected = DictionarySnapshot(revision: library.revision, entries: [saved])
            TestSupport.expectEqual(snapshots.current, [expected, expected, expected])
            TestSupport.expectEqual(load.reads.current, 1)
        }
        withDefaults { defaults in
            defaults.set(Data("not json".utf8), forKey: DictionaryStorage.entriesKey)
            let library = DictionaryLibrary(defaults: defaults, encoder: encoder)
            TestSupport.expectEqual(library.loading.snapshot().entries, [])
            TestSupport.expectEqual(library.loading.snapshot().revision, library.revision)
        }
    }
}
