import SwiftUI

/// The main window's Meeting screen (ARCHITECTURE.md, section 8, "Windows", Meeting): a call written down live, as
/// two speakers. It draws `MeetingModel` and reports what the user does through its actions. The transcript scrolls
/// inside its field, follows the newest line while the meeting is heard, and never changes the window's size.
public struct MeetingScreen: View {
    private let model: MeetingModel
    @State private var confirmingClear = false

    /// The screen drawn from `model`.
    public init(model: MeetingModel) {
        self.model = model
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(MeetingWords.title)
                .displayType(.screenTitle)
                .foregroundStyle(Theme.ink)
                .accessibilityAddTraits(.isHeader)
            if let status = model.status {
                statusLine(status)
                if model.stage == .stopped, let problem = model.problem {
                    ProblemLine(problem: problem, perform: model.actions.perform)
                }
                TranscriptField(rows: model.rows, follows: model.stage == .listening)
                footer
            } else {
                intro
            }
        }
        .padding(.horizontal, Metrics.pagePadding)
        .padding(.top, Metrics.titleBarClearance)
        .padding(.bottom, 24)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Theme.screen)
        .confirmationDialog(MeetingWords.clearTitle, isPresented: $confirmingClear, titleVisibility: .visible) {
            Button(MeetingWords.clearConfirm, role: .destructive, action: model.actions.clear)
        } message: {
            Text(MeetingWords.clearMessage)
        }
    }

    // MARK: Empty and starting

    /// The centred message, as Transcribe's drop area is, without a drop target.
    private var intro: some View {
        VStack(spacing: 12) {
            Image(systemName: MainSection.meeting.symbol)
                .font(.system(size: 30, weight: .light))
                .foregroundStyle(Theme.secondaryInk)
                .padding(.bottom, 2)
                .accessibilityHidden(true)
            Text(MeetingWords.headline)
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(Theme.ink)
                .accessibilityAddTraits(.isHeader)
            Text(MeetingWords.sentence(appName: model.appName))
                .font(.system(size: 12))
                .foregroundStyle(Theme.secondaryInk)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: 360)
            if let problem = model.problem {
                ProblemLine(problem: problem, perform: model.actions.perform)
                    .padding(.top, 4)
            }
            ForEach(model.controls, id: \.self, content: button)
                .overlay(alignment: .trailing) {
                    // The small progress indicator, beside Cancel, so nothing moves.
                    if model.stage == .starting {
                        StatusIndicator(.preparing, size: 7).fixedSize().offset(x: 22)
                    }
                }
                .accessibilityValue(model.stage == .starting ? MeetingWords.starting : "")
                .padding(.top, 6)
            Text(MeetingWords.headphones)
                .font(.rowDetail)
                .foregroundStyle(Theme.secondaryInk)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .cardSurface(radius: 16)
    }

    // MARK: Listening, stopped, and resuming

    /// "● Listening" with each speaker's dot, "● Stopped", or "● Starting" with the glacier dot on Resume.
    private func statusLine(_ status: String) -> some View {
        HStack(spacing: 6) {
            let listening = model.stage == .listening
            StatusIndicator(listening ? .ready : model.stage == .starting ? .preparing : .neutral)
            Text(status)
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(Theme.ink)
            Spacer(minLength: 12)
            if listening {
                let speaking = model.speaking
                ForEach([MeetingVoice.me, .them], id: \.self) { voice in
                    HStack(spacing: 5) {
                        Circle()
                            .fill(speaking.contains(voice) ? Theme.aurora : Theme.neutralDot)
                            .frame(width: 6, height: 6)
                        Text(MeetingWords.name(voice))
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(Theme.secondaryInk)
                    }
                    .padding(.leading, 8)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(MeetingWords.speaker(voice, speaking: speaking.contains(voice)))
                }
            }
        }
        .frame(minHeight: 20)
    }

    /// Stop while listening. Once stopped, and while resuming, Clear… on its own at the leading edge, and Resume, Copy
    /// and Save….
    private var footer: some View {
        HStack(spacing: 10) {
            if model.controls.contains(.clear) {
                button(.clear)
            }
            Spacer(minLength: 0)
            ForEach(model.controls.filter { $0 != .clear }, id: \.self, content: button)
        }
    }

    @ViewBuilder
    private func button(_ control: MeetingControl) -> some View {
        let button = Button {
            if control == .clear { confirmingClear = true } else { model.perform(control) }
        } label: {
            switch control {
            case .copy: Label(control.title, systemImage: "doc.on.doc")
            case .save: Label(control.title, systemImage: "square.and.arrow.down")
            case .start, .resume, .cancel:
                // As wide as the widest of the three, so Cancel takes Start's or Resume's place exactly.
                ZStack {
                    ForEach([MeetingControl.start, .resume, .cancel], id: \.self) { Text($0.title).hidden() }
                    Text(control.title)
                }
            default: Text(control.title)
            }
        }
        .disabled(!model.isEnabled(control))
        .accessibilityHint(control.hint)
        if control == .clear {
            button.buttonStyle(QuietButtonStyle(destructive: true))
        } else {
            button.buttonStyle(PrimaryButtonStyle())
        }
    }
}

/// Why the meeting is not being heard: the ember symbol, one line, and the button that mends it when there is one.
private struct ProblemLine: View {
    let problem: MeetingProblem
    let perform: (MeetingRemedy) -> Void

    var body: some View {
        HStack(spacing: 10) {
            InlineMessage(MeetingWords.problem(problem))
            if let remedy = problem.remedy {
                Button(remedy.title) { perform(remedy) }
                    .buttonStyle(PrimaryButtonStyle(size: .compact))
                    .accessibilityHint(remedy.hint)
            }
        }
    }
}

/// The transcript, in a field like Transcribe's: each line's time, its speaker and its text, in columns. A line still
/// being written shows a quiet ellipsis.
private struct TranscriptField: View {
    let rows: [MeetingRow]
    /// While the meeting is heard, the field keeps the newest line in view as lines arrive and grow.
    let follows: Bool

    var body: some View {
        // Times only grow, and their digits are all one width, so the longest sets the time column for every line.
        let widest = rows.map(\.time).max { $0.count < $1.count } ?? ""
        let template = String(widest.map { $0.isNumber ? "0" : $0 })
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 9) {
                ForEach(rows) { row in
                    Line(row: row, timeTemplate: template)
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        // Opens at the newest line; a transcript shorter than the field starts at its top.
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(.top, for: .alignment)
        .defaultScrollAnchor(follows ? .bottom : nil, for: .sizeChanges)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.pill, in: RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous)
            .strokeBorder(Theme.edge, lineWidth: 0.5))
        .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(MeetingWords.transcript)
    }
}

/// One line: its time in monospaced digits, its speaker in semibold, and its text, selectable and wrapping.
private struct Line: View {
    let row: MeetingRow
    let timeTemplate: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            // Each column is as wide as its widest entry, drawn unseen beneath the one shown.
            Text(verbatim: timeTemplate).hidden()
                .overlay(alignment: .trailing) { Text(verbatim: row.time).foregroundStyle(Theme.secondaryInk) }
                .font(.system(size: 12).monospacedDigit())
            ZStack(alignment: .leading) {
                Text(MeetingWords.name(.me)).hidden()
                Text(MeetingWords.name(.them)).hidden()
                Text(MeetingWords.name(row.voice)).foregroundStyle(Theme.ink)
            }
            .font(.system(size: 13, weight: .semibold))
            Group {
                if let text = row.text {
                    Text(verbatim: text)
                        .foregroundStyle(Theme.ink)
                        .textSelection(.enabled)
                } else {
                    Text(verbatim: "…").foregroundStyle(Theme.secondaryInk)
                }
            }
            .font(.system(size: 13))
            .lineSpacing(2)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(MeetingWords.spoken(row))
    }
}
