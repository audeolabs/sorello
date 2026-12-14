import SwiftUI

/// Wave. Ready replaces the practice field. Only the system prompt can grant microphone access.
struct OnboardingView: View {
    @EnvironmentObject private var host: HostSessionController
    @ObservedObject var transcriber: ParakeetTranscriber
    @State var step: OnboardingStep
    var onFinish: () -> Void

    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var permission = CapturePermission.undetermined
    @State private var visitingSettings = false
    @State private var requesting = false
    @State private var returningToPractice = false
    @State private var words: String?
    @AccessibilityFocusState private var resultFocused: Bool

    private var preAlert: Bool { step == .microphone && permission == .undetermined }
    private var practicing: Bool { step == .practice && words == nil }

    var body: some View {
        VStack(spacing: 0) {
            header
            if practicing {
                OnboardingPractice(transcriber: transcriber, permission: permission,
                                   microphone: { go(.microphone, fromPractice: true) },
                                   keyboard: { go(.keyboard, fromPractice: true) },
                                   finish: onFinish, delivered: { words = $0 })
            } else {
                GeometryReader { size in
                    ScrollView {
                        pages(height: size.size.height, compact: size.size.height < 560 || typeSize.isAccessibilitySize)
                            .frame(maxWidth: .infinity, minHeight: size.size.height)
                            .multilineTextAlignment(.center)
                            .id(step)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                }
                buttons
                    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                    .padding(.horizontal, 32).padding(.top, 8).padding(.bottom, 10)
                    .actionBarBackground()
            }
        }
        .background(Theme.screenBackground.ignoresSafeArea())
        .onAppear { permission = host.microphonePermission }
        .onDisappear { words = nil }
        .onChange(of: scenePhase) {
            guard scenePhase == .active else { return }
            permission = host.microphonePermission
            if visitingSettings {
                visitingSettings = false
                let next = step.returnFromSettings(permission: permission)
                if next == .keyboard { advanceFromMicrophone() } else { go(next) }
            }
        }
    }

    private var header: some View {
        ZStack {
            HStack(spacing: 6) {
                ForEach(OnboardingStep.allCases, id: \.self) { item in
                    Capsule()
                        .fill(Color.white.opacity(item == step ? 1 : item.rawValue < step.rawValue ? 0.5 : 0.2))
                        .frame(width: item == step ? 22 : 6, height: 6)
                }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Setup")
            .accessibilityValue(OnboardingProgress.spoken(index: step.rawValue, count: OnboardingStep.allCases.count))
            .accessibilityIdentifier("onboarding.progress")

            HStack {
                if step != .welcome && !preAlert {
                    Button {
                        if words != nil { words = nil }
                        else { go(step.back(fromPractice: returningToPractice)) }
                    } label: {
                        Image(systemName: "chevron.left").font(.body.weight(.semibold))
                            .frame(width: 44, height: 44)
                    }
                    .accessibilityLabel("Back")
                }
                Spacer()
                if step != .welcome && words == nil {
                    if transcriber.modelState == .preparing, let start = transcriber.preparationStartedAt {
                        PreparationProgress(startedAt: start, estimate: transcriber.estimatedPreparationSeconds)
                            .frame(width: 96)
                    } else if transcriber.modelState == .failed && !practicing {
                        if preAlert {
                            Text("Setup paused").font(.caption).foregroundStyle(Theme.ember)
                        } else {
                            Button("Retry Model") { host.prepareModel() }
                                .font(.caption.weight(.semibold)).frame(minHeight: 44)
                        }
                    } else if transcriber.modelState == .ready && !practicing {
                        Label("Model ready", systemImage: "checkmark")
                            .font(.caption.weight(.medium)).foregroundStyle(Theme.aurora)
                            .lineLimit(1).minimumScaleFactor(0.8).frame(maxWidth: 98, alignment: .trailing)
                    }
                }
            }
        }
        .dynamicTypeSize(...DynamicTypeSize.xLarge)
        .foregroundStyle(.white)
        .frame(minHeight: 44)
        .padding(.leading, 10).padding(.trailing, 16)
    }

    @ViewBuilder
    private func pages(height: CGFloat, compact: Bool) -> some View {
        switch step {
        case .welcome:
            WaveWelcome(compact: compact, height: height)
        case .microphone:
            VStack(spacing: 22) {
                if !compact {
                    SetupArtwork.microphone.frame(height: 225)
                        .scaleEffect(1.22).padding(.bottom, 10)
                }
                heading(permission == .denied ? "Microphone off" :
                        (permission == .granted ? "Microphone ready" : LocalizedStringKey(OnboardingMicrophoneStep.title)))
                if permission == .denied {
                    StepLine("You can still type. To dictate, turn on Microphone for \(AppIdentity.displayName) in Settings.")
                } else {
                    #if SORELLO_KEYBOARD_DICTATION
                    StepLine(LocalizedStringKey(OnboardingMicrophoneStep.explanation(keyboardDictationAvailable: true)))
                    #else
                    StepLine(LocalizedStringKey(OnboardingMicrophoneStep.explanation(keyboardDictationAvailable: false)))
                    #endif
                    if preAlert {
                        Text("Next, iOS will ask for microphone access.")
                            .font(.subheadline).foregroundStyle(Theme.secondaryInk)
                    }
                }
                Spacer(minLength: 12)
            }
            .padding(.horizontal, 26).padding(.top, compact ? 18 : height * 0.07)
        case .keyboard:
            VStack(spacing: 20) {
                if !compact {
                    SetupKeyboardArt(leftHanded: host.settings.leftHanded)
                } else if !typeSize.isAccessibilitySize && height > 420 {
                    SetupStartBar(leftHanded: host.settings.leftHanded)
                }
                heading("Add the keyboard").padding(.horizontal, 18)
                KeyboardSetupSteps().padding(.horizontal, 28)
            }
            .padding(.vertical, 16)
        case .practice:
            if let words {
                VStack(spacing: 28) {
                    Label("Inserted", systemImage: "checkmark")
                        .font(.subheadline).foregroundStyle(Theme.aurora)
                    Text(verbatim: words).displayType(.largeTitle)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("onboarding.result")
                        .accessibilityLabel(Text("Inserted. \(Text(verbatim: words))"))
                        .accessibilityFocused($resultFocused)
                        .onAppear { resultFocused = true }
                    heading("You’re ready to dictate!").padding(.top, compact ? 6 : 32)
                    StepLine(host.session == .active
                             ? "Your session is active. Open another app and tap Start on the Sorello keyboard."
                             : "Start a session in Sorello. Then open another app and tap Start on the Sorello keyboard.")
                    if !compact { SetupStartBar(leftHanded: host.settings.leftHanded) }
                    Button { self.words = nil } label: { Label("Try Again", systemImage: "arrow.counterclockwise") }
                        .buttonStyle(SecondaryButtonStyle())
                }
                .padding(24)
            }
        }
    }

    private func heading(_ text: LocalizedStringKey) -> some View {
        Text(text).displayType(.largeTitle).accessibilityAddTraits(.isHeader)
            .fixedSize(horizontal: false, vertical: true)
    }

    private var buttons: some View {
        let actions = step.actions(permission: permission)
        return VStack(spacing: 5) {
            if step == .practice {
                Button("Done", action: onFinish).buttonStyle(PrimaryButtonStyle.setup)
                    .accessibilityIdentifier("onboarding.finish")
            } else {
                if let primary = actions.first { actionButton(primary) }
                let row = typeSize.isAccessibilitySize
                    ? AnyLayout(VStackLayout(spacing: 4)) : AnyLayout(HStackLayout(spacing: 12))
                row {
                    ForEach(actions.dropFirst(), id: \.self) { action in
                        actionButton(action)
                    }
                }
            }
            if actions.count == 1 && !typeSize.isAccessibilitySize { Color.clear.frame(height: 44) }
        }
        .frame(maxWidth: 330)
    }

    @ViewBuilder
    private func actionButton(_ action: OnboardingStep.Action) -> some View {
        switch action {
        case .prepare:
            Button("Set Up Dictation") {
                if transcriber.modelState == .notPrepared || transcriber.modelState == .failed { host.prepareModel() }
                go(.afterWelcome(permission: host.microphonePermission))
            }
            .buttonStyle(PrimaryButtonStyle.setup)
            .accessibilityIdentifier("onboarding.start")
        case .tryNow:
            Button("Try It Now") { go(.practice) }
                .buttonStyle(SecondaryButtonStyle(tint: .white))
                .accessibilityIdentifier("onboarding.tryNow")
        case .later:
            Button(step == .welcome ? "Set Up Later" : "Finish Later", action: onFinish)
                .buttonStyle(SecondaryButtonStyle())
        case .settings:
            Button("Open Settings") {
                visitingSettings = true
                AppIdentity.openSettings()
            }
            .buttonStyle(PrimaryButtonStyle.setup)
            .accessibilityIdentifier("onboarding.openSettings")
        case .skipMicrophone:
            Button("Continue Without Dictation") { advanceFromMicrophone() }.buttonStyle(SecondaryButtonStyle())
        case .request, .next:
            Button(OnboardingMicrophoneStep.primaryButton(permission)) {
                guard action == .request else { return advanceFromMicrophone() }
                requesting = true
                Task {
                    _ = await host.requestMicrophonePermission()
                    requesting = false
                    permission = host.microphonePermission
                    if permission == .granted { advanceFromMicrophone() }
                }
            }
            .buttonStyle(PrimaryButtonStyle.setup).disabled(requesting)
            .accessibilityIdentifier(action == .request ? "onboarding.allowMicrophone" : "onboarding.continue")
        }
    }

    private func advanceFromMicrophone() {
        go(returningToPractice ? .practice : .keyboard)
    }

    private func go(_ next: OnboardingStep, fromPractice: Bool = false) {
        visitingSettings = false
        returningToPractice = fromPractice
        permission = host.microphonePermission
        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) { step = next }
    }
}

struct StepLine: View {
    var text: LocalizedStringKey
    init(_ text: LocalizedStringKey) { self.text = text }

    var body: some View {
        Text(text)
            .font(.body).foregroundStyle(Theme.secondaryInk)
            .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
    }
}

/// The Settings path to enable the keyboard and Full Access, shared by onboarding and Home.
struct KeyboardSetupSteps: View {
    /// Re-evaluated every second: it depends on how recently the keyboard was visible.
    var isConnected: (@MainActor () -> Bool)? = nil

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            SetupStep(number: 1, text: "In Settings, tap **Keyboards**. If needed, open **Apps → \(AppIdentity.displayName)** first.")
            SetupStep(number: 2, text: "Turn on **\(AppIdentity.displayName)**.")
            SetupStep(number: 3, text: "Turn on **Allow Full Access**.")
            SetupStep(number: 4, text: "Return to Sorello.")
            Divider().overlay(Color.white.opacity(0.08))
            Label("Full Access connects the keyboard to Sorello for dictation on this iPhone. You can type without it.", systemImage: "lock.fill")
                .labelStyle(LeadingGlyphLabelStyle())
                .font(.footnote)
                .foregroundStyle(Theme.secondaryInk)
            if let isConnected {
                TimelineView(.periodic(from: .now, by: 1)) { _ in
                    if isConnected() {
                        Label("Keyboard connected", systemImage: "checkmark")
                            .labelStyle(LeadingGlyphLabelStyle(tint: Theme.aurora))
                            .font(.subheadline.weight(.semibold))
                            .accessibilityIdentifier("setup.connected")
                    }
                }
            }
        }
        .multilineTextAlignment(.leading)
        .padding(isConnected == nil ? 0 : 18)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(isConnected == nil ? Color.clear : Theme.cardBackground, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
    }
}

/// A glyph before wrapping words, aligned to their first line; the glyph may take an accent.
private struct LeadingGlyphLabelStyle: LabelStyle {
    var tint: Color?

    func makeBody(configuration: Configuration) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            configuration.icon.foregroundStyle(tint ?? Theme.secondaryInk).accessibilityHidden(true)
            configuration.title
        }
    }
}

private struct SetupStep: View {
    var number: Int
    var text: LocalizedStringKey

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            NumberBadge(number: number)
            Text(text).font(.body)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text("Step \(number): \(Text(text))"))
    }
}
