import SwiftUI

/// The four steps share navigation. The trial owns Return, including after a paste.
public struct SetupView: View {
    let model: SetupModel
    @State private var confirmation: SetupSkip?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(model: SetupModel) {
        self.model = model
    }

    public var body: some View {
        VStack(spacing: 0) {
            switch model.step {
            case .welcome: WelcomeStep(model: model)
            case .access: AccessStep(model: model)
            case .shortcut: ShortcutStep(model: model)
            case .test: TrialStep(model: model)
            }
            Spacer(minLength: 0)
            footer.padding(.bottom, model.skip == nil ? 31 : 21)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .top) { header }
        .background(Theme.screen)
        .ignoresSafeArea()
        .preferredColorScheme(.dark)
        .tint(Theme.ink)
        .foregroundStyle(Theme.ink)
        .multilineTextAlignment(.center)
        .alert(confirmation?.title ?? "", isPresented: Binding(
            get: { confirmation != nil }, set: { if !$0 { confirmation = nil } }
        ), presenting: confirmation) { _ in
            Button("Go Back", role: .cancel) {}
            Button(model.step == .test ? "Finish Later" : "Skip for Now") { advance() }
        } message: { Text($0.message) }
    }

    private var header: some View {
        ZStack {
            HStack(spacing: 6) {
                ForEach(SetupStep.allCases, id: \.self) { item in
                    Capsule()
                        .fill(Color.white.opacity(item == model.step ? 1 : item.rawValue < model.step.rawValue ? 0.5 : 0.2))
                        .frame(width: item == model.step ? 22 : 6, height: 6)
                }
            }
            .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: model.step)
            .accessibilityElement()
            .accessibilityLabel(model.step.spokenPosition)
            HStack {
                if let previous = model.step.previous {
                    Button { model.step = previous } label: { Label("Back", systemImage: "chevron.left") }
                        .buttonStyle(QuietButtonStyle())
                }
                Spacer()
                switch model.model {
                case .notDownloaded(.downloading(let received, let size)):
                    ProgressView(value: ModelSize.fraction(received: received, of: size))
                        .progressViewStyle(.circular).controlSize(.small)
                    Text(ModelSize.progress(received: received, of: size)).monospacedDigit()
                case .ready: Label("Model ready", systemImage: "checkmark").foregroundStyle(Theme.aurora)
                case .preparing: Text("Preparing model…")
                case .notDownloaded(.failed):
                    Button { model.step = .welcome } label: {
                        Label("Download failed", systemImage: "exclamationmark.triangle.fill")
                    }
                    .buttonStyle(QuietButtonStyle(size: .compact))
                    .accessibilityHint("Return to Welcome to retry the download.")
                case .failed, .notDownloaded(.unavailable): Text("Model unavailable")
                default: EmptyView()
                }
            }
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(Theme.secondaryInk)
            .padding(.leading, 70).padding(.trailing, 24)
        }
        .frame(height: 58)
    }

    private func advance() {
        if let next = model.step.next { model.step = next } else { model.actions.finish() }
    }

    @ViewBuilder private var footer: some View {
        if model.step == .test {
            if model.isReady {
                Button(action: model.actions.finish) { Text("Done").frame(minWidth: 140) }
                    .buttonStyle(SetupButtonStyle())
            } else {
                Button("Finish Later") {
                    if let reason = model.skip { confirmation = reason } else { model.actions.finish() }
                }.buttonStyle(QuietButtonStyle())
            }
        } else if model.draft != nil {
            HStack(spacing: 16) {
                Button("Cancel", action: model.cancelCustom)
                    .keyboardShortcut(.cancelAction).buttonStyle(QuietButtonStyle())
                Button("Use Shortcut", action: model.saveCustom)
                    .buttonStyle(SetupButtonStyle())
                    .disabled(model.draft == SetupChord() || model.refusal != nil)
            }
        } else {
            VStack(spacing: 6) {
                if model.step == .welcome {
                    modelNote.font(.system(size: 13.5)).foregroundStyle(Theme.secondaryInk)
                        .padding(.horizontal, 36).padding(.bottom, 10)
                }
                if model.step == .welcome, let title = model.installTitle {
                    Button(action: model.install) { Text(title).frame(minWidth: 164) }
                        .keyboardShortcut(.defaultAction).buttonStyle(SetupButtonStyle())
                } else if model.skip == nil {
                    Button(action: advance) { Text("Continue").frame(minWidth: 140) }
                        .keyboardShortcut(.defaultAction).buttonStyle(SetupButtonStyle())
                }
                if let reason = model.skip {
                    Button("Not Now") { confirmation = reason }.buttonStyle(QuietButtonStyle())
                }
            }
        }
    }

    @ViewBuilder private var modelNote: some View {
        switch model.model {
        case .notDownloaded(.failed(let problem, let size)): Text(problem.explanation(size: size))
        case .notDownloaded(.unavailable): Text(ModelDownloadWords.unavailable)
        case .failed(let problem): Text(problem.explanation)
        default: if let line = model.modelLine { Text(line) }
        }
    }
}

private struct WelcomeStep: View {
    let model: SetupModel
    private enum Example { case idle, playing, finished }
    @State private var example = Example.idle

    var body: some View {
        VStack(spacing: 12) {
            ZStack {
                if example == .playing {
                    SpeakingExample().frame(width: 200, height: 48).accessibilityHidden(true)
                } else {
                    MarkEmblem(scale: 1.65)
                }
            }
            .shadow(color: .black.opacity(0.55), radius: 15, y: 8)
            .frame(height: 68).padding(.top, 141)
            Spacer().frame(height: 58)
            Group {
                switch example {
                case .idle: Text(model.appName)
                case .playing: Text("“I’ll bring the coffee.”")
                case .finished: Text("I’ll bring the coffee.")
                }
            }
            .displayType(DisplayType(size: example == .idle ? 60 : 42))
            .lineLimit(1).minimumScaleFactor(0.7).frame(height: 68)
            if example == .finished {
                Text("Your words appear when you let go.").foregroundStyle(Theme.secondaryInk)
            } else {
                HStack(spacing: 5) {
                    Text(example == .playing ? "Holding" : "Hold")
                    KeyCaps(model.combo(model.holdToTalk), wraps: true)
                    if example == .idle { Text("to speak. Let go to type.") }
                }.foregroundStyle(Theme.secondaryInk)
            }
            Button { example = .playing } label: {
                switch example {
                case .idle: Label("Play example", systemImage: "play.circle")
                case .playing: Label("Playing example…", systemImage: "waveform")
                case .finished: Label("Play again", systemImage: "arrow.counterclockwise")
                }
            }
            .buttonStyle(QuietButtonStyle()).disabled(example == .playing)
        }
        .font(.system(size: 17))
        .padding(.horizontal, 20)
        .background(alignment: .top) { SetupArtwork.wave.accessibilityHidden(true).allowsHitTesting(false) }
        .task(id: example) {
            guard example == .playing else { return }
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            example = .finished
            AccessibilityNotification.Announcement(String(localized: "I’ll bring the coffee.")).post()
        }
    }
}

private struct AccessStep: View {
    let model: SetupModel

    var body: some View {
        VStack(spacing: 0) {
            SetupArtwork.microphone.frame(height: 216)
            Text("Dictate in your apps").displayType(DisplayType(size: 40)).padding(.bottom, 22)
            row("mic", "Microphone", model.microphone == .denied
                ? String(localized: "Turn on \(model.appName) in Privacy & Security → Microphone.")
                : String(localized: "Lets \(model.appName) hear you while you dictate."), model.microphoneButton)
            Divider()
            row("text.cursor", "Accessibility",
                String(localized: "Use your shortcut in any app to paste words at the cursor."), model.accessibilityButton)
        }.frame(width: 486)
    }

    private func row(_ symbol: String, _ title: LocalizedStringKey, _ detail: String, _ button: SetupButton?) -> some View {
        HStack(spacing: 15) {
            Image(systemName: symbol).font(.system(size: 19)).frame(width: 24).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 6) {
                Text(title).font(.system(size: 15, weight: .medium))
                Text(detail).font(.system(size: 13)).lineSpacing(3)
                    .foregroundStyle(Theme.secondaryInk).fixedSize(horizontal: false, vertical: true)
            }.frame(maxWidth: .infinity, alignment: .leading).multilineTextAlignment(.leading)
            if let button {
                Button { model.perform(button) } label: { Text(button.title).frame(minWidth: 94) }
                    .buttonStyle(SetupButtonStyle(compact: true))
                    .accessibilityHint(Text(title))
            } else {
                Label("Allowed", systemImage: "checkmark").foregroundStyle(Theme.aurora).frame(width: 126)
            }
        }.padding(.vertical, 21)
    }
}

/// The larger controls sit directly on the window background. Light the upper edge to separate them.
struct SetupButtonStyle: ButtonStyle {
    var compact = false
    @Environment(\.isEnabled) private var enabled
    @Environment(\.isFocused) private var focused
    @State private var hovering = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: compact ? 13 : 14, weight: .medium))
            .foregroundStyle(Theme.ink)
            .padding(.horizontal, compact ? 15 : 26)
            .frame(minHeight: compact ? 31 : 43)
            .background(LinearGradient(colors: [Color(white: hovering && enabled ? 0.23 : 0.16), Theme.card],
                                       startPoint: .top, endPoint: .bottom), in: Pill())
            .overlay(Pill().strokeBorder(.white.opacity(0.32), lineWidth: 1))
            .contentShape(Pill())
            .focusRing(Pill(), isFocused: focused)
            .onHover { hovering = $0 }
            .opacity(enabled ? (configuration.isPressed ? 0.6 : 1) : 0.45)
    }
}
