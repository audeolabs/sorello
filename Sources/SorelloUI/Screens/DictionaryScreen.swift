import SwiftUI

/// What the Dictionary screen asks of the app layer, which edits the dictionary through its editor.
public struct DictionaryActions {
    /// Checks what is typed in the add field, as the dictionary would; nil when it can be added.
    public var validate: (String) -> DictionaryProblem?
    /// Checks what is typed under "Sounds like" for a word (its id when it is in the dictionary, nil in the add
    /// card), as the dictionary would; nil when it can be saved.
    public var validateSoundsLike: (_ word: String, _ wordID: String?, _ field: String) -> DictionaryProblem?
    /// Adds a word limited to the given apps (none: everywhere), with the spellings typed under "Sounds like"; a
    /// blank field keeps those of a word already there. Returns why it was refused, or nil.
    public var add: (_ text: String, _ strength: Double, _ apps: [String], _ soundsLike: String) -> DictionaryProblem?
    /// Sets a word's spellings to those typed; a blank field removes them. Returns why it was refused, or nil.
    public var setSoundsLike: (_ wordID: String, _ field: String) -> DictionaryProblem?
    /// Sets a word's strength to one of the presets.
    public var setStrength: (_ wordID: String, _ strength: Double) -> Void
    /// Sets the apps a word is limited to; empty makes it apply everywhere.
    public var setApps: (_ wordID: String, _ apps: [String]) -> Void
    /// Lets the user choose another app, from those running or in Applications, and limits the word to it. With a
    /// nil word, the app is added to the add field's choice.
    public var chooseApp: (_ wordID: String?) -> Void
    /// Removes a word and its app limits.
    public var delete: (_ wordID: String) -> Void
    /// Takes a word off the ignore list, so it can be suggested again.
    public var unignore: (_ ignoredID: String) -> Void

    /// Actions that accept everything and change nothing unless given.
    public init(validate: @escaping (String) -> DictionaryProblem? = { _ in nil },
                validateSoundsLike: @escaping (String, String?, String) -> DictionaryProblem? = { _, _, _ in nil },
                add: @escaping (String, Double, [String], String) -> DictionaryProblem? = { _, _, _, _ in nil },
                setSoundsLike: @escaping (String, String) -> DictionaryProblem? = { _, _ in nil },
                setStrength: @escaping (String, Double) -> Void = { _, _ in },
                setApps: @escaping (String, [String]) -> Void = { _, _ in },
                chooseApp: @escaping (String?) -> Void = { _ in },
                delete: @escaping (String) -> Void = { _ in },
                unignore: @escaping (String) -> Void = { _ in }) {
        self.validate = validate
        self.validateSoundsLike = validateSoundsLike
        self.add = add
        self.setSoundsLike = setSoundsLike
        self.setStrength = setStrength
        self.setApps = setApps
        self.chooseApp = chooseApp
        self.delete = delete
        self.unignore = unignore
    }
}

/// The word being typed into the add field.
public struct DictionaryDraft: Equatable, Sendable {
    /// What is typed.
    public var text: String
    /// The preset chosen for it.
    public var strength: Double
    /// Bundle identifiers; empty means everywhere.
    public var apps: [String]
    /// What is typed under "Sounds like": spellings separated by commas.
    public var soundsLike: String

    /// An empty draft at the default strength, everywhere.
    public init(text: String = "", strength: Double = StrengthPresets.defaultValue, apps: [String] = [],
                soundsLike: String = "") {
        self.text = text
        self.strength = strength
        self.apps = apps
        self.soundsLike = soundsLike
    }
}

/// A word's spellings open for editing, in place of its row.
public struct SoundsLikeDraft: Equatable, Sendable {
    /// The word whose spellings these are.
    public var wordID: String
    /// What is typed: spellings separated by commas.
    public var text: String
    /// Why the last save was refused, until the text changes.
    public var refusal: DictionaryProblem?

    /// A word's spellings as typed.
    public init(wordID: String, text: String, refusal: DictionaryProblem? = nil) {
        self.wordID = wordID
        self.text = text
        self.refusal = refusal
    }
}

/// The Dictionary screen's values.
@Observable
public final class DictionaryModel {
    /// The entries, in the dictionary's order.
    public var words: [DictionaryWord]
    /// Words that are never suggested.
    public var ignored: [IgnoredWord]
    /// Apps words can be limited to: every app already used for a limit, and any the user has added.
    public var knownApps: [AppLimit]
    /// The most entries the dictionary holds.
    public var capacity: Int
    /// False without the speech model's vocabulary: nothing can be checked, so nothing can be changed.
    public var canEdit: Bool
    /// The add field's contents. Changing any part of it clears `refusal`.
    public var draft: DictionaryDraft {
        didSet { if draft != oldValue { refusal = nil } }
    }
    /// Why the last add was refused, until the draft changes.
    public var refusal: DictionaryProblem?
    /// Whether the screen shows spellings and lets them be entered: their Labs experiment's switch (DESIGN §3.7,
    /// "Labs"). Turning it off closes the spellings open for editing, unsaved.
    public var showsSoundsLike: Bool {
        didSet {
            guard !showsSoundsLike else { return }
            editingSoundsLike = nil
            if refusal?.isAboutSpellings == true { refusal = nil }
        }
    }
    /// The word whose spellings are open for editing, if any. Changing the text clears its refusal.
    public var editingSoundsLike: SoundsLikeDraft? {
        didSet {
            if let new = editingSoundsLike, let old = oldValue, new.wordID == old.wordID, new.text != old.text,
               new.refusal != nil {
                editingSoundsLike?.refusal = nil
            }
        }
    }
    /// What the screen asks of the app layer.
    public var actions: DictionaryActions

    /// The Dictionary screen's values.
    public init(words: [DictionaryWord], ignored: [IgnoredWord], knownApps: [AppLimit], capacity: Int = 1000,
                canEdit: Bool = true, draft: DictionaryDraft = DictionaryDraft(),
                editingSoundsLike: SoundsLikeDraft? = nil, showsSoundsLike: Bool = false,
                actions: DictionaryActions = DictionaryActions()) {
        self.words = words
        self.ignored = ignored
        self.knownApps = knownApps
        self.capacity = capacity
        self.canEdit = canEdit
        self.draft = draft
        self.showsSoundsLike = showsSoundsLike
        self.editingSoundsLike = showsSoundsLike ? editingSoundsLike : nil
        self.actions = actions
    }

    /// The problem the add card shows: the dictionary as a whole first, then the word, then its spellings when any
    /// are typed and shown.
    var draftProblem: DictionaryProblem? {
        if !canEdit { return .needsModel }
        if words.count >= capacity { return .full(capacity: capacity) }
        if let problem = refusal ?? actions.validate(draft.text) { return problem }
        let spellings = draftSoundsLike
        guard !spellings.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
        return actions.validateSoundsLike(draft.text, nil, spellings)
    }

    /// What the add card saves under "Sounds like": nothing while the field is hidden, whatever was left in it.
    var draftSoundsLike: String { showsSoundsLike ? draft.soundsLike : "" }

    /// Opens a word's spellings for editing, as they would be typed.
    public func editSoundsLike(of word: DictionaryWord) {
        guard showsSoundsLike else { return }
        editingSoundsLike = SoundsLikeDraft(wordID: word.id, text: word.soundsLikeField)
    }

    /// The problem the spellings being edited show.
    var soundsLikeProblem: DictionaryProblem? {
        guard let draft = editingSoundsLike else { return nil }
        if !canEdit { return .needsModel }
        if let refusal = draft.refusal { return refusal }
        guard let word = words.first(where: { $0.id == draft.wordID }) else { return nil }
        return actions.validateSoundsLike(word.text, word.id, draft.text)
    }

    func appName(_ id: String) -> String {
        knownApps.first { $0.id == id }?.name ?? id
    }
}

/// Dictionary: names and terms that bias the recognizer, each with a strength and optional app limits; the count
/// against the limit; and the words that are never suggested.
public struct DictionaryScreen: View {
    @Bindable private var model: DictionaryModel

    /// The Dictionary screen drawn from `model`.
    public init(model: DictionaryModel) {
        self.model = model
    }

    public var body: some View {
        ScreenPage(String(localized: "Dictionary"),
                   trailing: {
                       Text(DictionaryCount.label(count: model.words.count, capacity: model.capacity))
                           .font(.system(size: 12).monospacedDigit())
                           .foregroundStyle(Theme.secondaryInk)
                   }) {
            CardGroup(String(localized: "Add a word")) {
                AddWordCard(model: model)
            }
            CardGroup(String(localized: "Words")) {
                if model.words.isEmpty {
                    EmptyState(symbol: "character.book.closed", title: String(localized: "No words yet"),
                               message: String(localized: "Add names and terms that get misheard. A higher strength pulls harder toward the spelling."))
                } else {
                    Card {
                        ForEach(model.words) { word in
                            if model.editingSoundsLike?.wordID == word.id {
                                SoundsLikeEditor(word: word, model: model)
                            } else {
                                WordRow(word: word, model: model)
                            }
                        }
                    }
                }
            }
            CardGroup(String(localized: "Never suggested")) {
                if model.ignored.isEmpty {
                    Text("Words you ask not to have suggested appear here.")
                        .font(.rowDetail)
                        .foregroundStyle(Theme.secondaryInk)
                        .rowPadding()
                        .cardSurface()
                } else {
                    FlowLayout {
                        ForEach(model.ignored) { word in
                            Chip(word.text, onRemove: model.canEdit ? { model.actions.unignore(word.id) } : nil)
                        }
                    }
                    .padding(Metrics.rowInset)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .cardSurface()
                }
            }
        }
    }
}

/// The add field, the strength presets, the apps the word is limited to, and the inline message.
private struct AddWordCard: View {
    @Bindable var model: DictionaryModel

    private var problem: DictionaryProblem? { model.draftProblem }
    private var message: String? { DictionaryProblem.inlineMessage(draft: model.draft.text, problem: problem) }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                SorelloTextField(String(localized: "Word or phrase"), text: $model.draft.text,
                                 hasProblem: message != nil && problem?.isAboutSpellings != true, onSubmit: add)
                    .disabled(!model.canEdit)
                    .accessibilityLabel(String(localized: "Word or phrase"))
                Button(String(localized: "Add"), action: add)
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(problem != nil || model.draft.text.isEmpty)
            }
            if model.showsSoundsLike {
                HStack(spacing: 10) {
                    Text("Sounds like")
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.secondaryInk)
                    SorelloTextField(String(localized: "Other spellings, separated by commas"),
                                     text: $model.draft.soundsLike,
                                     hasProblem: message != nil && problem?.isAboutSpellings == true, onSubmit: add)
                        .accessibilityLabel(String(localized: "Sounds like"))
                }
                .disabled(!model.canEdit)
            }
            HStack(spacing: 10) {
                Text("Strength")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.secondaryInk)
                PresetPicker(String(localized: "Strength"), options: StrengthPresets.values,
                             selection: $model.draft.strength, label: StrengthPresets.label,
                             spokenLabel: StrengthPresets.spokenLabel)
                Spacer(minLength: 0)
            }
            .disabled(!model.canEdit)
            HStack(spacing: 10) {
                Text("Use in")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.secondaryInk)
                AppLimitMenu(selected: model.draft.apps, knownApps: model.knownApps,
                             set: { model.draft.apps = $0 }, chooseOther: { model.actions.chooseApp(nil) })
                Spacer(minLength: 0)
            }
            .disabled(!model.canEdit)
            if let message {
                InlineMessage(message)
            }
        }
        .padding(Metrics.rowInset)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface()
    }

    private func add() {
        guard problem == nil, !model.draft.text.isEmpty else { return }
        if let refusal = model.actions.add(model.draft.text, model.draft.strength, model.draft.apps,
                                           model.draftSoundsLike) {
            model.refusal = refusal
        } else {
            model.draft = DictionaryDraft(strength: model.draft.strength)
        }
    }
}

/// One word: its text, spellings and app limits, its strength as a menu of presets, its limits menu, the editor for its
/// spellings, and delete.
private struct WordRow: View {
    let word: DictionaryWord
    let model: DictionaryModel

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            VStack(alignment: .leading, spacing: 5) {
                Text(word.text)
                    .font(.rowTitle)
                    .foregroundStyle(Theme.ink)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if model.showsSoundsLike, let spellings = word.soundsLikeLabel {
                    Text(spellings)
                        .font(.rowDetail)
                        .foregroundStyle(Theme.secondaryInk)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                if !word.apps.isEmpty {
                    FlowLayout(spacing: 4, lineSpacing: 4) {
                        ForEach(word.apps) { app in Chip(app.name) }
                    }
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(String(localized: "Only in \(word.apps.map(\.name).formatted(.list(type: .and)))"))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            StrengthMenu(strength: word.strength) { model.actions.setStrength(word.id, $0) }
            AppLimitMenu(selected: word.apps.map(\.id), knownApps: model.knownApps, compact: true,
                         set: { model.actions.setApps(word.id, $0) }, chooseOther: { model.actions.chooseApp(word.id) })
            if model.showsSoundsLike {
                Button { model.editSoundsLike(of: word) } label: { Image(systemName: "ear") }
                    .buttonStyle(IconButtonStyle())
                    .accessibilityLabel(String(localized: "What \(word.text) sounds like"))
            }
            Button { model.actions.delete(word.id) } label: { Image(systemName: "trash") }
                .buttonStyle(IconButtonStyle(destructive: true))
                .accessibilityLabel(String(localized: "Delete \(word.text)"))
        }
        .disabled(!model.canEdit)
        .padding(.horizontal, Metrics.rowInset)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, minHeight: Metrics.rowMinHeight, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(word.text)
    }
}

/// A word's spellings, in place of its row: the word, the "Sounds like" field, the inline message, Cancel and Save.
/// Return saves; Escape cancels.
private struct SoundsLikeEditor: View {
    let word: DictionaryWord
    @Bindable var model: DictionaryModel
    @FocusState private var focused: Bool

    private var problem: DictionaryProblem? { model.soundsLikeProblem }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(word.text)
                .font(.rowTitle)
                .foregroundStyle(Theme.ink)
                .lineLimit(1)
                .truncationMode(.middle)
            HStack(spacing: 10) {
                Text("Sounds like")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.secondaryInk)
                SorelloTextField(String(localized: "Other spellings, separated by commas"),
                                 text: Binding(get: { model.editingSoundsLike?.text ?? "" },
                                               set: { model.editingSoundsLike?.text = $0 }),
                                 hasProblem: problem != nil, onSubmit: save)
                    .focused($focused)
                    .accessibilityLabel(String(localized: "What \(word.text) sounds like"))
            }
            HStack(spacing: 8) {
                if let problem { InlineMessage(problem.message) }
                Spacer(minLength: 8)
                Button(String(localized: "Cancel")) { model.editingSoundsLike = nil }
                    .buttonStyle(QuietButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button(String(localized: "Save"), action: save)
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(problem != nil)
            }
        }
        .disabled(!model.canEdit)
        .padding(Metrics.rowInset)
        .frame(maxWidth: .infinity, alignment: .leading)
        .onAppear { focused = true }
    }

    private func save() {
        guard problem == nil, let draft = model.editingSoundsLike else { return }
        if let refusal = model.actions.setSoundsLike(draft.wordID, draft.text) {
            model.editingSoundsLike?.refusal = refusal
        } else {
            model.editingSoundsLike = nil
        }
    }
}

/// A word's strength as a pop-up of the presets.
private struct StrengthMenu: View {
    let strength: Double
    let set: (Double) -> Void

    var body: some View {
        Menu {
            Picker(selection: Binding(get: { StrengthPresets.nearest(to: strength) }, set: { set($0) })) {
                ForEach(StrengthPresets.values, id: \.self) { value in
                    Text(StrengthPresets.label(value)).tag(value)
                }
            } label: { EmptyView() }
                .pickerStyle(.inline)
                .labelsHidden()
        } label: {
            MenuLabel(title: StrengthPresets.label(strength))
                .monospacedDigit()
        }
        .menuStyle(.button)
        .buttonStyle(MenuLabelStyle())
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(String(localized: "Strength"))
        .accessibilityValue(StrengthPresets.spokenLabel(strength))
    }
}

/// The apps a word is limited to: "Everywhere", or a check beside each chosen app, and a way to choose another.
private struct AppLimitMenu: View {
    let selected: [String]
    let knownApps: [AppLimit]
    var compact = false
    let set: ([String]) -> Void
    let chooseOther: () -> Void

    var body: some View {
        Group {
            if compact {
                menu {
                    Image(systemName: selected.isEmpty ? "globe" : "app.badge.checkmark")
                        .font(.system(size: 12, weight: .semibold))
                        .frame(width: 26, height: 26)
                        .contentShape(Circle())
                }
                .buttonStyle(IconMenuStyle())
            } else {
                menu { MenuLabel(title: title) }
                    .buttonStyle(MenuLabelStyle())
            }
        }
        .accessibilityLabel(String(localized: "Apps"))
        .accessibilityValue(title)
    }

    private func menu<Label: View>(@ViewBuilder label: () -> Label) -> some View {
        Menu {
            Toggle(String(localized: "Everywhere"), isOn: Binding(get: { selected.isEmpty }, set: { if $0 { set([]) } }))
            if !knownApps.isEmpty {
                Section(String(localized: "Only in")) {
                    ForEach(knownApps) { app in
                        Toggle(app.name, isOn: Binding(
                            get: { selected.contains(app.id) },
                            set: { on in set(on ? selected + [app.id] : selected.filter { $0 != app.id }) }))
                    }
                }
            }
            Divider()
            Button(String(localized: "Other App…"), action: chooseOther)
        } label: {
            label()
        }
        .menuStyle(.button)
        .menuIndicator(.hidden)
        .fixedSize()
    }

    private var title: String {
        if selected.isEmpty { return String(localized: "Everywhere") }
        let names = selected.map { id in knownApps.first { $0.id == id }?.name ?? id }
        return names.formatted(.list(type: .and))
    }
}

/// A round glyph-only face for a menu, lit under the pointer.
private struct IconMenuStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        IconMenuBody(configuration: configuration)
    }
}

private struct IconMenuBody: View {
    let configuration: ButtonStyleConfiguration
    @Environment(\.isFocused) private var isFocused
    @State private var hovering = false

    var body: some View {
        configuration.label
            .foregroundStyle(hovering ? Theme.ink : Theme.secondaryInk)
            .background(Circle().fill(hovering ? Theme.hover : .clear))
            .focusRing(Circle(), isFocused: isFocused)
            .opacity(configuration.isPressed ? 0.6 : 1)
            .onHover { hovering = $0 }
    }
}
