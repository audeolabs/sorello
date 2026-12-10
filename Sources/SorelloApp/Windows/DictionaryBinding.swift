import DictationCore
import DictionaryKit
import Foundation
import Persistence
import SorelloUI
import TextRules

extension WindowModels {
    /// Dictionary: every change goes through `DictionaryLibrary`, so the store validates and writes it and the
    /// correction coordinator hears of it. A word's id on screen is its identity key.
    func connectDictionary() {
        let model = main.dictionary, library = app.dictionary, settings = app.settings
        follow(for: .main) {
            model.showsSoundsLike = settings.soundsLike
            let scoped = library.dictionary
            model.words = scoped.dictionary.entries.map { entry in
                DictionaryWord(id: entry.key.text, text: entry.text, strength: Double(entry.strength),
                               apps: scoped.scopes.apps(for: entry.key).sorted().map { id in
                                   AppLimit(id: id, name: scoped.scopes.app(id: id)?.name ?? id)
                               },
                               soundsLike: entry.soundsLike)
            }
            model.ignored = scoped.dictionary.ignore.map { IgnoredWord(id: $0.text, text: $0.text) }
            model.knownApps = scoped.scopes.apps.map { AppLimit(id: $0.id, name: $0.name) }
            model.capacity = DictionaryValidation.capacity
            model.canEdit = library.canEdit
        }
        // With the experiment off, a word refused for being a spelling says where its spellings can be seen.
        let shown = { (problem: DictionaryProblem?) -> DictionaryProblem? in
            problem == .wordIsASpelling && !settings.soundsLike ? .wordIsAHiddenSpelling : problem
        }
        model.actions = DictionaryActions(
            validate: { text in
                guard library.canEdit else { return .needsModel }
                if case .failure(let error) = DictionaryValidation.validate(
                    text: text, strength: DictionaryValidation.defaultStrength, encoder: library.encoder) {
                    return DictionaryProblem(error)
                }
                // A word that is another's spelling is refused by the dictionary as a whole.
                return shown(Self.trial(text: text, soundsLike: nil, replacing: nil, in: library))
            },
            validateSoundsLike: { text, id, field in
                guard library.canEdit else { return .needsModel }
                return Self.trial(text: text, soundsLike: SoundsLike.parse(field), replacing: id.map(DictionaryKey.init),
                                  in: library)
            },
            add: { text, strength, apps, field in
                // Spellings are entered only while their Labs experiment is on (DESIGN §3.7, "Labs").
                let spellings = settings.soundsLike ? SoundsLike.parse(field) : []
                do throws(DictionaryChangeError) {
                    try library.save(text: text, strength: Float(strength), soundsLike: spellings.isEmpty ? nil : spellings,
                                     apps: Set(apps), replacing: nil)
                    return nil
                } catch {
                    return shown(DictionaryProblem(error))
                }
            },
            setSoundsLike: { id, field in
                guard let entry = Self.entry(id, in: library) else { return .notSaved }
                do throws(DictionaryChangeError) {
                    try library.save(text: entry.text, strength: entry.strength, soundsLike: SoundsLike.parse(field),
                                     apps: library.dictionary.scopes.apps(for: entry.key), replacing: entry.key)
                    return nil
                } catch {
                    return DictionaryProblem(error)
                }
            },
            setStrength: { id, strength in
                guard let entry = Self.entry(id, in: library) else { return }
                Self.attempt {
                    try library.save(text: entry.text, strength: Float(strength),
                                     apps: library.dictionary.scopes.apps(for: entry.key), replacing: entry.key)
                }
            },
            setApps: { id, apps in
                guard let entry = Self.entry(id, in: library) else { return }
                Self.attempt {
                    try library.save(text: entry.text, strength: entry.strength, apps: Set(apps), replacing: entry.key)
                }
            },
            chooseApp: { [unowned self] id in chooseApp(for: id) },
            delete: { id in Self.attempt { try library.remove(DictionaryKey(id)) } },
            unignore: { id in Self.attempt { try library.unignore(DictionaryKey(id)) } })
    }

    /// What saving `text` with `soundsLike` would be refused for, tried against the dictionary as it is without
    /// changing it; nil when it would be saved. The strength is the entry's own, or the default for a new word.
    static func trial(text: String, soundsLike: [String]?, replacing original: DictionaryKey?,
                      in library: DictionaryLibrary) -> DictionaryProblem? {
        let current = library.dictionary.dictionary
        let key = original ?? DictionaryKey(DictionaryValidation.normalize(text))
        let strength = current.entries.first { $0.key == key }?.strength ?? DictionaryValidation.defaultStrength
        let tried = DictionaryEditor(encoder: library.encoder).saving(text: text, strength: strength,
                                                                      soundsLike: soundsLike, replacing: original,
                                                                      in: current)
        guard case .failure(let error) = tried else { return nil }
        // The dictionary being full is said by the screen itself.
        return error == .full ? nil : DictionaryProblem(error)
    }

    /// The entry whose identity key is `id`.
    static func entry(_ id: String, in library: DictionaryLibrary) -> DictionaryEntry? {
        let key = DictionaryKey(id)
        return library.dictionary.dictionary.entries.first { $0.key == key }
    }

    /// A change made from a row's menu. The screen has no place for its refusal; the row keeps showing what is
    /// stored, which is the truth.
    static func attempt(_ change: () throws -> Void) {
        do {
            try change()
        } catch {
            Diagnostics.record("dictionary.changeRefused")
        }
    }

    /// Lets the user choose an app, makes it known, and limits the word to it, or adds it to the add field's apps.
    func chooseApp(for id: String?) {
        let library = app.dictionary, model = main.dictionary, chooser = app.platform.system.chooseApp
        Task {
            guard let chosen = await chooser(),
                  let limit = DictionaryApp(id: chosen.bundleID, name: chosen.name) else { return }
            do throws(DictionaryChangeError) {
                try library.register(limit)
            } catch {
                model.refusal = DictionaryProblem(error)
                return
            }
            guard let id else {
                if !model.draft.apps.contains(limit.id) { model.draft.apps.append(limit.id) }
                return
            }
            guard let entry = Self.entry(id, in: library) else { return }
            let apps = library.dictionary.scopes.apps(for: entry.key).union([limit.id])
            Self.attempt {
                try library.save(text: entry.text, strength: entry.strength, apps: apps, replacing: entry.key)
            }
        }
    }
}

extension WindowModels {
    /// Macros: kept by `MacroStore`, in the order the matcher tries them. A macro's id on screen is its UUID.
    func connectMacros() {
        let model = main.macros, store = app.macros
        follow(for: .main) {
            model.macros = store.macros.map { MacroItem(id: $0.id.uuidString, phrase: $0.command, text: $0.text) }
        }
        model.actions = MacrosActions(
            validate: { phrase, _, id in Self.macroProblem(phrase: phrase, editing: id, in: store.macros) },
            save: { id, phrase, text in
                do throws(MacroStoreError) {
                    if let id {
                        guard let uuid = UUID(uuidString: id), var macro = store.macros.first(where: { $0.id == uuid })
                        else { return .notSaved }
                        macro.command = phrase
                        macro.text = text
                        try store.update(macro)
                    } else {
                        _ = try store.add(command: phrase, text: text)
                    }
                    return nil
                } catch {
                    return MacroProblem(error)
                }
            },
            delete: { id in
                guard let uuid = UUID(uuidString: id) else { return }
                do {
                    try store.delete(id: uuid)
                } catch {
                    Diagnostics.record("macros.deleteRefused")
                }
            })
    }

    /// What the store would refuse, checked as the user types: a command that cannot be said, or another macro's.
    static func macroProblem(phrase: String, editing id: String?, in macros: [VoiceMacro]) -> MacroProblem? {
        let key = VoiceMacro.matchKey(for: phrase)
        if key.isEmpty { return .emptyPhrase }
        if macros.contains(where: { $0.matchKey == key && $0.id.uuidString != id }) { return .duplicatePhrase }
        return nil
    }
}
