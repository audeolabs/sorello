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
    public var meetingRecovery = false
    public var changeMeetingRecovery: (Bool) -> Void = { _ in }

    public func setMeetingRecovery(_ enabled: Bool) {
        meetingRecovery = enabled
        changeMeetingRecovery(enabled)
    }

    /// "Only my voice", when the app has it: its models, its overlap switch and the user's enrollment.
    public var voiceIsolation: LabsVoiceIsolationState?
    /// What "Only my voice"'s card asks of the app layer.
    public var voiceIsolationActions: (LabsVoiceIsolationAction) -> Void

    /// The Labs screen's values; each switch off until the app layer says otherwise.
    public init(experiments: [LabExperiment] = [], switches: [String: Bool] = [:],
                actions: LabsActions = LabsActions(), voiceIsolation: LabsVoiceIsolationState? = nil,
                voiceIsolationActions: @escaping (LabsVoiceIsolationAction) -> Void = { _ in }) {
        self.experiments = experiments
        self.switches = switches
        self.actions = actions
        self.voiceIsolation = voiceIsolation
        self.voiceIsolationActions = voiceIsolationActions
    }

    /// "Only my voice"'s card, drawn only while its switch is on.
    public var voiceIsolationPanel: LabsVoiceIsolationState? {
        isOn(LabsVoiceIsolationState.experimentID) ? voiceIsolation : nil
    }

    /// One of the card's controls was used. The overlap switch shows its new value at once.
    public func perform(_ action: LabsVoiceIsolationAction) {
        if case .separateOverlaps(let on) = action { voiceIsolation?.separateOverlaps = on }
        voiceIsolationActions(action)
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
                            if experiment.id == "meetingTranscripts", model.isOn(experiment.id) {
                                ToggleRow(String(localized: "Recover interrupted meetings"),
                                          symbol: "arrow.counterclockwise.circle",
                                          detail: String(localized: "Keep a temporary copy of unsaved text on this Mac. No audio is saved."),
                                          isOn: Binding(get: { model.meetingRecovery }, set: model.setMeetingRecovery))
                            }
                        }
                    }
                } footer: {
                    Text(LabsWords.footnote)
                }
                if let panel = model.voiceIsolationPanel {
                    VoiceIsolationCard(state: panel, perform: model.perform)
                }
            }
        }
    }
}

// MARK: - Only my voice

/// What "Only my voice"'s card asks of the app layer.
public enum LabsVoiceIsolationAction: Hashable, Sendable {
    case download, cancelDownload, revealModelsFolder, reloadModels, separateOverlaps(Bool)
    case enroll, reEnroll, finishEarly, cancelEnrollment, clearTemporaryShift, forgetVoice

    /// A button's words.
    public var title: String {
        switch self {
        case .enroll: String(localized: "Enroll My Voice (10 s)")
        case .reEnroll: String(localized: "Re-enroll")
        case .finishEarly: String(localized: "Finish Early")
        case .cancelEnrollment, .cancelDownload: String(localized: "Cancel")
        case .clearTemporaryShift: String(localized: "Clear Temporary Voice")
        case .forgetVoice: String(localized: "Forget My Voice")
        case .download: String(localized: "Download")
        case .revealModelsFolder: String(localized: "Reveal Folder")
        case .reloadModels: String(localized: "Reload")
        case .separateOverlaps: String(localized: "Separate overlapping voices")
        }
    }
}

/// What Labs shows of "Only my voice": the models, the overlap switch and the enrollment, projected by the app layer.
nonisolated public struct LabsVoiceIsolationState: Equatable, Sendable {
    /// The experiment's id in Labs; its switch shows the card.
    public static let experimentID = "onlyMyVoice"
    /// A recording shorter than this cannot be finished early.
    public static let minimumEnrollmentSeconds = 4.0

    public enum Models: Equatable, Sendable {
        /// Loaded; the overlap separator may be missing from the bundle.
        case ready(overlapAvailable: Bool)
        /// Not here yet, and offered for download (never `.unavailable`).
        case download(ModelDownloadStatus)
        /// Just arrived, and being verified and loaded.
        case preparing
        /// Not here and no download for this Mac: they can be put in their folder by hand.
        case missing
        case failed(String)
    }

    public enum Enrollment: Equatable, Sendable {
        case notEnrolled
        /// Seconds so far, seconds wanted, and the voice's level from 0 to 1.
        case recording(elapsedSeconds: Double, targetSeconds: Double, level: Double)
        case processing
        case enrolled(micCount: Int, hasTemporaryShift: Bool)
        /// Why the enrollment failed, and whether the profile from before it is kept.
        case failed(String, keptProfile: Bool = false)
    }

    public var models: Models
    public var separateOverlaps: Bool
    public var enrollment: Enrollment

    public init(models: Models, separateOverlaps: Bool, enrollment: Enrollment) {
        self.models = models
        self.separateOverlaps = separateOverlaps
        self.enrollment = enrollment
    }

    public var modelsReady: Bool { if case .ready = models { true } else { false } }
    public var canSeparateOverlaps: Bool { models == .ready(overlapAvailable: true) }

    public var modelsDetail: String {
        switch models {
        case .ready(true): String(localized: "On this Mac.")
        case .ready(false): String(localized: "On this Mac, without the overlap separation model.")
        case .download(let status): ModelDownloadWords.detail(status)
        case .preparing: String(localized: "Preparing voice models\u{2026}")
        case .missing: String(localized: "Not installed. Put the models in their folder, then Reload.")
        case .failed(let reason): String(localized: "Could not load: \(reason)")
        }
    }

    public var separateOverlapsDetail: String {
        switch models {
        case .ready(true): String(localized: "Helps isolate your voice over TV or background conversation.")
        case .download, .preparing: String(localized: "Available once the voice models are downloaded.")
        default: String(localized: "Needs the overlap separation model in the models folder.")
        }
    }

    /// The enrollment's buttons now. Enrolling needs the models.
    public var controls: [LabsVoiceIsolationAction] {
        switch enrollment {
        case .notEnrolled: [.enroll]
        case .failed(_, let kept): kept ? [.reEnroll, .forgetVoice] : [.enroll]
        case .recording(let elapsed, _, _):
            elapsed >= Self.minimumEnrollmentSeconds ? [.finishEarly, .cancelEnrollment] : [.cancelEnrollment]
        case .processing: []
        case .enrolled(_, let shifted):
            shifted ? [.reEnroll, .clearTemporaryShift, .forgetVoice] : [.reEnroll, .forgetVoice]
        }
    }

    public var enrollmentStatus: String {
        switch enrollment {
        case .notEnrolled: String(localized: "Not enrolled")
        case .failed(_, let kept): kept ? String(localized: "Enrolled \u{00B7} previous profile kept")
            : String(localized: "Not enrolled")
        case .recording: String(localized: "Read this aloud in your usual voice:")
        case .processing: String(localized: "Calibrating voice profile\u{2026}")
        case .enrolled(1, _): String(localized: "Enrolled \u{00B7} 1 microphone")
        case .enrolled(let count, _): String(localized: "Enrolled \u{00B7} \(count) microphones")
        }
    }

    /// How much of the sample is recorded and how loud, each 0 to 1, while recording.
    public var recording: (progress: Double, level: Double)? {
        guard case .recording(let elapsed, let target, let level) = enrollment else { return nil }
        return (target > 0 ? min(max(elapsed / target, 0), 1) : 0, min(max(level, 0), 1))
    }
}

/// "Only my voice"'s card: the models row as General's, the overlap switch, and the enrollment.
private struct VoiceIsolationCard: View {
    let state: LabsVoiceIsolationState
    let perform: (LabsVoiceIsolationAction) -> Void

    var body: some View {
        CardGroup(String(localized: "Only my voice")) {
            Card(dividerInset: Metrics.wordsInset) {
                SettingRow(String(localized: "Voice models"), detail: state.modelsDetail,
                           symbol: state.modelsReady ? "checkmark.seal" : "shippingbox") { modelsTrailing }
                ToggleRow(LabsVoiceIsolationAction.separateOverlaps(true).title, symbol: "person.2.wave.2",
                          detail: state.separateOverlapsDetail,
                          isOn: Binding(get: { state.separateOverlaps }, set: { perform(.separateOverlaps($0)) }))
                    .disabled(!state.canSeparateOverlaps)
                enrollmentRow
            }
        }
    }

    @ViewBuilder
    private var modelsTrailing: some View {
        switch state.models {
        case .ready: ModelReadyBadge()
        case .preparing: GlacierBar().frame(width: 72)
        // Never offered (`Models` says so), but a caller that passes it gets no Download for a Mac with no build.
        case .download(.unavailable): EmptyView()
        case .download(let status):
            ModelDownloadTrailing(status: status, cancelSize: .compact, download: { perform(.download) },
                                  cancel: { perform(.cancelDownload) })
        case .missing, .failed: HStack(spacing: 6) { button(.revealModelsFolder); button(.reloadModels) }
        }
    }

    private var enrollmentRow: some View {
        VStack(alignment: .leading, spacing: Metrics.tight) {
            HStack(spacing: Metrics.glyphGap) {
                RowGlyph("person.wave.2")
                VStack(alignment: .leading, spacing: 2) {
                    Text(String(localized: "Your voice")).font(.rowTitle).foregroundStyle(Theme.ink)
                    HStack(spacing: 6) {
                        if state.enrollment == .processing { ProgressView().controlSize(.mini) }
                        Text(state.enrollmentStatus).font(.rowDetail).foregroundStyle(Theme.secondaryInk)
                        if case .enrolled(_, true) = state.enrollment {
                            Text(String(localized: "Temporary 72 h adjustment"))
                                .font(.system(size: 10.5, weight: .semibold)).foregroundStyle(Theme.glacier)
                                .padding(.horizontal, 6).padding(.vertical, 2)
                                .background(Capsule().fill(Theme.glacier.opacity(0.16)))
                        }
                    }
                }
                .accessibilityElement(children: .combine)
                Spacer(minLength: 0)
            }
            Group {
                if case .failed(let reason, _) = state.enrollment { InlineMessage(reason) }
                if let recording = state.recording {
                    Text(String(localized: """
                        The morning light came through the kitchen window as I made coffee, checked the weather, and \
                        planned a quiet walk along the river before work.
                        """))
                        .font(.system(size: 15, weight: .medium)).foregroundStyle(Theme.ink)
                        .fixedSize(horizontal: false, vertical: true)
                    GlacierBar(fraction: recording.progress)
                    // The microphone's level: a short aurora bar.
                    Capsule().fill(Theme.controlFill).frame(width: 120, height: 3)
                        .overlay(alignment: .leading) {
                            Capsule().fill(Theme.aurora).frame(width: max(3, 120 * recording.level), height: 3)
                        }
                        .accessibilityHidden(true)
                }
                HStack(spacing: 8) {
                    ForEach(state.controls, id: \.self) { control in
                        button(control, primary: control == .enroll)
                            .disabled((control == .enroll || control == .reEnroll) && !state.modelsReady)
                    }
                }
            }
            .padding(.leading, Metrics.glyphWidth + Metrics.glyphGap)
        }
        .rowPadding()
    }

    @ViewBuilder
    private func button(_ action: LabsVoiceIsolationAction, primary: Bool = false) -> some View {
        if primary {
            Button(action.title) { perform(action) }.buttonStyle(PrimaryButtonStyle(size: .compact))
        } else {
            Button(action.title) { perform(action) }
                .buttonStyle(QuietButtonStyle(size: .compact, destructive: action == .forgetVoice))
        }
    }
}
