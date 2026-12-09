import SwiftUI

/// An experiment in Labs, as its row shows it: a feature that works but is not ready for everyone, and may change or
/// be withdrawn (ARCHITECTURE.md, section 8, "Windows", Labs). The app layer says which experiments there are.
nonisolated public struct LabExperiment: Identifiable, Hashable, Sendable {
    /// Names the experiment to the app layer; it never changes.
    public var id: String
    /// The switch's name.
    public var title: String
    /// The line under the title: what the experiment does, which its name cannot say.
    public var detail: String
    /// The row's glyph, an SF Symbol name.
    public var symbol: String

    /// An experiment's row.
    public init(id: String, title: String, detail: String, symbol: String) {
        self.id = id
        self.title = title
        self.detail = detail
        self.symbol = symbol
    }
}

/// The Labs screen's own words.
nonisolated public enum LabsWords {
    /// The screen's title, which is the sidebar row's.
    public static var title: String { String(localized: "Labs") }
    /// Under the switches.
    public static var footnote: String {
        String(localized: "Experiments may change or be removed in a later version.")
    }
    /// The empty state's title, with no experiments.
    public static var emptyTitle: String { String(localized: "No experiments right now") }
    /// The empty state's sentence.
    public static var emptyMessage: String {
        String(localized: "Features still being tried out appear here, off until you turn them on.")
    }
}

/// What the Labs screen asks of the app layer.
public struct LabsActions {
    /// The switch of the experiment with this id was flipped; the model already shows the new value.
    public var setExperiment: (_ id: String, _ on: Bool) -> Void

    /// Actions that do nothing unless given.
    public init(setExperiment: @escaping (String, Bool) -> Void = { _, _ in }) {
        self.setExperiment = setExperiment
    }
}

/// The Labs screen's values.
@Observable
public final class LabsModel {
    /// The experiments, in order.
    public var experiments: [LabExperiment]
    /// Each switch's value, by experiment id.
    public var switches: [String: Bool]
    /// What the screen asks of the app layer.
    public var actions: LabsActions

    /// The Labs screen's values; each switch off until the app layer says otherwise.
    public init(experiments: [LabExperiment] = [], switches: [String: Bool] = [:],
                actions: LabsActions = LabsActions()) {
        self.experiments = experiments
        self.switches = switches
        self.actions = actions
    }

    /// A switch's value. One the app layer has not set reads as off.
    public func isOn(_ id: String) -> Bool { switches[id] ?? false }

    /// Flips a switch: the model shows the new value, and the app layer is told.
    public func set(_ id: String, _ on: Bool) {
        switches[id] = on
        actions.setExperiment(id, on)
    }
}

/// Labs: one switch for each experiment, with what it does under its name, or a line saying there are none.
public struct LabsScreen: View {
    @Bindable private var model: LabsModel

    /// The Labs screen drawn from `model`.
    public init(model: LabsModel) {
        self.model = model
    }

    public var body: some View {
        ScreenPage(LabsWords.title) {
            if model.experiments.isEmpty {
                EmptyState(symbol: "flask", title: LabsWords.emptyTitle, message: LabsWords.emptyMessage)
            } else {
                CardGroup {
                    Card(dividerInset: Metrics.wordsInset) {
                        ForEach(model.experiments) { experiment in
                            ToggleRow(experiment.title, symbol: experiment.symbol, detail: experiment.detail,
                                      isOn: Binding(get: { model.isOn(experiment.id) },
                                                    set: { model.set(experiment.id, $0) }))
                        }
                    }
                } footer: {
                    Text(LabsWords.footnote)
                }
            }
        }
    }
}
