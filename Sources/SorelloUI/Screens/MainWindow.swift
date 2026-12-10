import SwiftUI

/// The main window's sections, in sidebar order. Meeting is listed only while meeting transcripts are on
/// (`MainWindowModel.sections`).
public enum MainSection: CaseIterable, Hashable, Sendable {
    case general
    case shortcuts
    case dictionary
    case macros
    case transcribe
    case meeting
    case runLog
    case labs
    case about

    /// The section's name, in the sidebar.
    public var title: String {
        switch self {
        case .general: String(localized: "General")
        case .shortcuts: String(localized: "Shortcuts")
        case .dictionary: String(localized: "Dictionary")
        case .macros: String(localized: "Macros")
        case .transcribe: String(localized: "Transcribe")
        case .meeting: MeetingWords.title
        case .runLog: String(localized: "Run Log")
        case .labs: LabsWords.title
        case .about: String(localized: "About")
        }
    }

    /// The section's glyph, an SF Symbol name. Meeting's is the meeting's glyph wherever it has one: the menu's
    /// row, the empty screen and its Labs row.
    nonisolated public var symbol: String {
        switch self {
        case .general: "gearshape"
        case .shortcuts: "command"
        case .dictionary: "character.book.closed"
        case .macros: "text.bubble"
        case .transcribe: "waveform"
        case .meeting: "bubble.left.and.bubble.right"
        case .runLog: "clock.arrow.circlepath"
        case .labs: "flask"
        case .about: "info.circle"
        }
    }
}

/// The main window's values: which section shows, and each section's model.
@Observable
public final class MainWindowModel {
    /// The section showing. The app layer sets it to open the window at a section. Meeting, while the sidebar does
    /// not list it, shows Labs instead.
    public var section: MainSection {
        didSet { if section == .meeting && !showsMeeting { section = .labs } }
    }
    /// General's values.
    public let general: GeneralModel
    /// Shortcuts' values.
    public let shortcuts: ShortcutsModel
    /// Dictionary's values.
    public let dictionary: DictionaryModel
    /// Macros' values.
    public let macros: MacrosModel
    /// Transcribe's values.
    public let transcribe: TranscribeModel
    /// Meeting's values.
    public let meeting: MeetingModel
    /// Whether the sidebar lists Meeting: while meeting transcripts are on. Turning it off while Meeting is showing
    /// shows Labs.
    public var showsMeeting: Bool {
        didSet { if section == .meeting && !showsMeeting { section = .labs } }
    }
    /// The Run Log's values.
    public let runLog: RunLogModel
    /// Labs' values.
    public let labs: LabsModel
    /// About's values.
    public let about: AboutModel

    /// The main window's values, opening at `section`, with Meeting listed when `showsMeeting`. Meeting's values are
    /// empty unless given.
    public init(section: MainSection = .general, showsMeeting: Bool = false, general: GeneralModel, shortcuts: ShortcutsModel,
                dictionary: DictionaryModel, macros: MacrosModel, transcribe: TranscribeModel,
                meeting: MeetingModel? = nil, runLog: RunLogModel, labs: LabsModel = LabsModel(), about: AboutModel) {
        self.showsMeeting = showsMeeting
        self.section = section == .meeting && !showsMeeting ? .labs : section
        self.general = general
        self.shortcuts = shortcuts
        self.dictionary = dictionary
        self.macros = macros
        self.transcribe = transcribe
        self.meeting = meeting ?? MeetingModel(appName: about.appName)
        self.runLog = runLog
        self.labs = labs
        self.about = about
    }

    /// The sections the sidebar lists, in order: all of them while `showsMeeting`, all but Meeting otherwise.
    public var sections: [MainSection] {
        showsMeeting ? MainSection.allCases : MainSection.allCases.filter { $0 != .meeting }
    }

    /// The key that reaches `section` with ⌘: its place in `sections`, from 1. Nil for a section not listed.
    func keyEquivalent(for section: MainSection) -> KeyEquivalent? {
        sections.firstIndex(of: section).map { KeyEquivalent(Character(String($0 + 1))) }
    }
}

/// The main window: a sidebar over the screen colour, and the chosen section's cards beside it. The sidebar's foot
/// carries the state line, so a problem is visible from every section.
public struct MainWindowView: View {
    @Bindable private var model: MainWindowModel
    /// Holds Transcribe's drop area lit or unlit, for the snapshots; nil follows the drag.
    private let transcribeFileOver: Bool?

    /// The main window drawn from `model`.
    public init(model: MainWindowModel) {
        self.init(model: model, transcribeFileOver: nil)
    }

    /// The main window with a file held over Transcribe, or not, whatever the pointer does: for the snapshots.
    init(model: MainWindowModel, transcribeFileOver: Bool?) {
        self.model = model
        self.transcribeFileOver = transcribeFileOver
    }

    public var body: some View {
        HStack(spacing: 0) {
            Sidebar(model: model)
            Rectangle().fill(Theme.separator).frame(width: 1)
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .background(Theme.screen)
        .ignoresSafeArea()
        .preferredColorScheme(.dark)
        .tint(Theme.ink)
    }

    @ViewBuilder
    private var content: some View {
        switch model.section {
        case .general: GeneralScreen(model: model.general)
        case .shortcuts: ShortcutsScreen(model: model.shortcuts)
        case .dictionary: DictionaryScreen(model: model.dictionary)
        case .macros: MacrosScreen(model: model.macros)
        case .transcribe: TranscribeScreen(model: model.transcribe, fileOver: transcribeFileOver)
        case .meeting: MeetingScreen(model: model.meeting)
        case .runLog: RunLogScreen(model: model.runLog)
        case .labs: LabsScreen(model: model.labs)
        case .about: AboutScreen(model: model.about)
        }
    }
}

/// The sections as a list: arrow keys move through them, ⌘ and a section's place jump to it, VoiceOver hears which is
/// selected.
private struct Sidebar: View {
    @Bindable var model: MainWindowModel
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(model.sections, id: \.self) { section in
                SidebarItem(section: section, isSelected: model.section == section, listFocused: focused) {
                    model.section = section
                }
                .keyboardShortcut(model.keyEquivalent(for: section).map { KeyboardShortcut($0, modifiers: .command) })
            }
            Spacer(minLength: 12)
            StatusLabel(model.general.status.line, font: .system(size: 11.5, weight: .medium))
                .padding(.horizontal, 10)
                .padding(.bottom, 16)
        }
        .padding(.top, Metrics.titleBarClearance + 8)
        .padding(.horizontal, 10)
        .frame(width: Metrics.sidebarWidth)
        .frame(maxHeight: .infinity, alignment: .top)
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onMoveCommand { direction in
            let all = model.sections
            guard let index = all.firstIndex(of: model.section) else { return }
            switch direction {
            case .up where index > 0: model.section = all[index - 1]
            case .down where index < all.count - 1: model.section = all[index + 1]
            default: break
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(String(localized: "Sections"))
    }
}

private struct SidebarItem: View {
    let section: MainSection
    let isSelected: Bool
    let listFocused: Bool
    let select: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: select) {
            HStack(spacing: 10) {
                Image(systemName: section.symbol)
                    .font(.system(size: 13))
                    .foregroundStyle(isSelected ? Theme.ink : Theme.secondaryInk)
                    .frame(width: 18)
                    .accessibilityHidden(true)
                Text(section.title)
                    .font(.system(size: 13, weight: isSelected ? .semibold : .regular))
                    .foregroundStyle(isSelected || hovering ? Theme.ink : Theme.secondaryInk)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 10)
            .frame(height: 30)
            .background {
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(isSelected ? Theme.selection : (hovering ? Theme.hover : .clear))
            }
            .overlay {
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(Color.white.opacity(isSelected && listFocused ? 0.5 : 0), lineWidth: 1)
            }
            .contentShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
        .buttonStyle(.plain)
        .focusable(false)
        .onHover { hovering = $0 }
        .accessibilityAddTraits(isSelected ? [.isSelected] : [])
    }
}
