import DictionaryKit
import Foundation
import Synchronization

/// The host app's custom dictionary (contract: "Custom dictionary"). Entries live in the app's own
/// `UserDefaults` in the earlier build's format (`DictionaryStorage`), never in the App Group, and are never logged. Every edit is
/// validated, persisted, then published, and raises `revision`. Saved data that fails validation is kept
/// untouched: the dictionary is empty for decoding and refuses edits until an explicit `reset()`.
///
/// The vocabulary and the saved dictionary load once, on a background thread, from `init`, so a launch never waits for
/// them. Every member reads the loaded dictionary: one used before the load has finished waits for it, so nothing is
/// decided against a dictionary that is not there yet and no edit is lost. `load()` waits without blocking.
@MainActor
final class DictionaryLibrary {
    /// What the load makes: the vocabulary and the saved dictionary, validated with it.
    fileprivate struct Contents: Sendable {
        var encoder: BPEEncoder?
        var editor: DictionaryEditor
        var dictionary: CustomDictionary
        var loadFailed: Bool
    }

    /// The load, made once by whichever thread asks first; a thread that asks meanwhile waits for it.
    final class Loading: Sendable {
        private let make: @Sendable () -> Contents
        private let made = Mutex<Contents?>(nil)

        fileprivate init(_ make: @escaping @Sendable () -> Contents) {
            self.make = make
        }

        /// The dictionary as loaded, at the library's first revision, for a transcription that starts before the main
        /// actor has handed over a snapshot of its own. Any thread; waits for the load. No edit can precede it: every
        /// edit waits for the load too.
        func snapshot() -> DictionarySnapshot {
            let contents = contents()
            return DictionarySnapshot(revision: DictionaryLibrary.firstRevision,
                                      entries: contents.loadFailed ? [] : contents.dictionary.entries)
        }

        fileprivate func contents() -> Contents {
            made.withLock { made in
                if let made { return made }
                let contents = make()
                made = contents
                return contents
            }
        }
    }

    private let defaults: UserDefaults
    /// The load, for other threads.
    nonisolated let loading: Loading
    private let loadTask: Task<Void, Never>
    /// Nil until the main actor first reads the load; every change after it is made here.
    private var loaded: Contents?
    /// Rises with every change, so a decoding snapshot can be told apart from a newer one.
    private(set) var revision: UInt64 = DictionaryLibrary.firstRevision
    /// Called after every change.
    var onChange: (@MainActor () -> Void)?

    nonisolated fileprivate static let firstRevision: UInt64 = 1

    /// Starts loading at once, off the main actor: `loadEncoder` reads the speech model's vocabulary, then the saved
    /// dictionary is read from `defaults` and validated with it.
    init(defaults: UserDefaults, loadEncoder: @escaping @Sendable () -> BPEEncoder?) {
        self.defaults = defaults
        // `UserDefaults` is thread-safe, though not marked `Sendable`; the load only reads it, and nothing writes it
        // until the load is done, since every edit waits for the load.
        nonisolated(unsafe) let stored = defaults
        let loading = Loading {
            let encoder = loadEncoder()
            // The keys and payloads the earlier build wrote.
            switch DictionaryStorage.load(from: stored, encoder: encoder) {
            case .success(let dictionary):
                return Contents(encoder: encoder, editor: DictionaryEditor(encoder: encoder), dictionary: dictionary,
                                loadFailed: false)
            case .failure:
                return Contents(encoder: encoder, editor: DictionaryEditor(encoder: encoder),
                                dictionary: CustomDictionary(), loadFailed: true)
            }
        }
        self.loading = loading
        loadTask = Task.detached(priority: .userInitiated) { _ = loading.contents() }
    }

    /// With a vocabulary already read.
    convenience init(defaults: UserDefaults, encoder: BPEEncoder?) {
        self.init(defaults: defaults, loadEncoder: { encoder })
    }

    /// Waits for the load without blocking the main actor.
    func load() async {
        await loadTask.value
        _ = contents
    }

    private var contents: Contents {
        get {
            if let loaded { return loaded }
            let contents = loading.contents()
            loaded = contents
            return contents
        }
        set { loaded = newValue }
    }

    /// The speech model's vocabulary, nil without one.
    var encoder: BPEEncoder? { contents.encoder }
    var dictionary: CustomDictionary { contents.dictionary }
    var loadFailed: Bool { contents.loadFailed }

    var entries: [DictionaryEntry] { dictionary.entries }

    /// What a transcription decodes with: nothing while the saved data is unreadable.
    var snapshotEntries: [DictionaryEntry] { loadFailed ? [] : dictionary.entries }

    /// False without a speech-model vocabulary or while the saved data is unreadable.
    var canEdit: Bool { contents.editor.canEdit && !loadFailed }

    var isFull: Bool { dictionary.entries.count >= DictionaryValidation.capacity }

    /// Whether an entry with `key` is in the dictionary.
    func contains(_ key: DictionaryKey) -> Bool { dictionary.entries.contains { $0.key == key } }

    /// `text` as the entry a save would make, validated with the vocabulary; nil without one or when it is not valid.
    func validatedEntry(text: String, strength: Float) -> DictionaryEntry? {
        guard let encoder = contents.encoder,
              case .success(let entry) = DictionaryValidation.validate(text: text, strength: strength, encoder: encoder)
        else { return nil }
        return entry
    }

    /// Adds, or edits the entry `original`. Returns a content-free message, or nil on success.
    func save(text: String, strength: Float, replacing original: DictionaryKey?) -> String? {
        apply(contents.editor.saving(text: text, strength: strength, replacing: original, in: dictionary))
    }

    /// The ▲/▼ arrows and "Use ×n": the same text at a new strength.
    func setStrength(_ strength: Float, for key: DictionaryKey) -> String? {
        guard !loadFailed else { return Self.resetFirstMessage }
        guard let entry = dictionary.entries.first(where: { $0.key == key }) else {
            return "This word is no longer in the dictionary."
        }
        return save(text: entry.text, strength: strength, replacing: key)
    }

    func remove(_ key: DictionaryKey) {
        if let result = contents.editor.removing(key, in: dictionary) { _ = apply(result) }
    }

    /// The only recovery from unreadable saved data: removes it and starts empty.
    func reset() {
        var reset = contents
        DictionaryStorage.remove(from: defaults)
        reset.loadFailed = false
        reset.dictionary = CustomDictionary()
        contents = reset
        changed()
    }

    /// ▲: the next preset above `strength`, nil at the top.
    static func strength(above strength: Float) -> Float? {
        DictionaryValidation.presets.first { $0 > strength }
    }

    /// ▼: the next preset below `strength`, nil at the bottom.
    static func strength(below strength: Float) -> Float? {
        DictionaryValidation.presets.last { $0 < strength }
    }

    private static let resetFirstMessage = "Reset the saved dictionary first."

    private func apply(_ result: Result<CustomDictionary, DictionaryChangeError>) -> String? {
        guard !loadFailed else { return Self.resetFirstMessage }
        switch result {
        case .success(let updated):
            DictionaryStorage.save(updated, to: defaults)
            contents.dictionary = updated
            changed()
            return nil
        case .failure(let error):
            return error.message
        }
    }

    private func changed() {
        revision += 1
        onChange?()
    }
}
