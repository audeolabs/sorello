import SwiftUI
import UIKit

/// The user's real keyboard inserts into a real, unsaved text view. No capture starts on focus.
struct OnboardingPractice: View {
    @EnvironmentObject private var host: HostSessionController
    @Environment(\.scenePhase) private var phase
    @ObservedObject var transcriber: ParakeetTranscriber
    var permission: CapturePermission
    var microphone: () -> Void
    var keyboard: () -> Void
    var finish: () -> Void
    var delivered: (String) -> Void

    @State private var trial: OnboardingTrial?
    @State private var connected = false
    @State private var empty = true
    @State private var requests: Set<UUID> = []

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(spacing: 16) {
                    Text(host.dictation?.phase == .recording ? "Listening" : "Try a sentence").displayType(.largeTitle).accessibilityAddTraits(.isHeader)
                    if permission != .granted {
                        StepLine("You can type here. To try dictation, set up the microphone first.")
                        Button("Microphone Setup", action: microphone).buttonStyle(CompactPillStyle())
                    } else if [.notPrepared, .unavailable, .failed].contains(transcriber.modelState) {
                        ModelStatusRow(transcriber: transcriber)
                    } else if transcriber.modelState == .preparing && host.dictation?.phase != .recording {
                        StepLine("Preparing offline dictation. The first time can take a few minutes.")
                    } else if host.isDictationInProgress {
                        StepLine(host.dictation?.phase == .recording ? "Speak now. Tap the square to finish." :
                                    (host.dictation?.phase == .starting ? "Getting ready…" : "Transcribing…"))
                    } else if connected {
                        StepLine("Tap **Start** below, say a few words, then tap the square to finish.")
                    } else {
                        StepLine("Hold the globe on your keyboard and choose **\(AppIdentity.displayName)**.")
                    }
                    PracticeField(active: phase == .active, focused: { focused in
                        trial = focused ? OnboardingTrial(focusedAt: Date()) : nil
                        connected = false
                    }, edited: { replacement, isEmpty in
                        empty = isEmpty
                        trial?.edited(replacement, at: Date())
                        checkInsertion()
                    })
                    .frame(height: 112)
                    .overlay(alignment: .topLeading) {
                        if empty && !host.isDictationInProgress {
                            Text("I’ll bring the coffee.").displayType(.title2)
                                .foregroundStyle(Theme.secondaryInk)
                                .padding(16).allowsHitTesting(false).accessibilityHidden(true)
                        }
                    }
                    .background(Theme.cardBackground, in: RoundedRectangle(cornerRadius: 20))
                    .overlay(RoundedRectangle(cornerRadius: 20).stroke(connected ? Theme.aurora : Theme.edge))
                    if connected {
                        Label("Keyboard connected", systemImage: "checkmark").font(.subheadline)
                            .foregroundStyle(Theme.aurora).accessibilityIdentifier("setup.connected")
                    }
                }
                .padding(.horizontal, 24).padding(.vertical, 12)
            }
            .scrollBounceBehavior(.basedOnSize)
            HStack {
                Button("Keyboard Help", action: keyboard)
                Spacer()
                Button("Finish Later", action: finish)
            }
            .buttonStyle(SecondaryButtonStyle())
            .dynamicTypeSize(...DynamicTypeSize.xxLarge)
            .padding(.horizontal, 22)
        }
        .onReceive(host.$dictation) { current in
            guard phase == .active, let trial, let current, current.startedAt >= trial.focusedAt,
                  !current.phase.isTerminal, !host.bounceVisible else { return }
            requests.insert(current.requestID)
        }
        .onDisappear { host.endPractice(requests: requests) }
        .task(id: trial?.focusedAt) {
            while trial != nil && !Task.isCancelled {
                checkInsertion()
                do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
            }
        }
    }

    private func checkInsertion() {
        guard trial != nil, phase == .active else { return }
        let presence = host.keyboardPresence
        let now = Date()
        connected = trial?.connected(presence, now: now) == true
        if let words = trial?.delivered(presence, host.dictation, now: now) { delivered(words) }
    }
}

/// Keep the draft in UIKit. Report the replacement only once the document actually changed.
private struct PracticeField: UIViewRepresentable {
    var active: Bool
    var focused: (Bool) -> Void
    var edited: (String, Bool) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.backgroundColor = .clear
        view.textContainerInset = .init(top: 16, left: 16, bottom: 16, right: 16)
        view.textContainer.lineFragmentPadding = 0
        view.font = UIFontMetrics(forTextStyle: .title2).scaledFont(for:
            UIFont(name: DisplayFace.name, size: 22) ?? .systemFont(ofSize: 22))
        view.adjustsFontForContentSizeCategory = true
        view.autocorrectionType = .no
        view.delegate = context.coordinator
        view.accessibilityLabel = String(localized: "Practice sentence")
        view.accessibilityIdentifier = "onboarding.practice"
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        let coordinator = context.coordinator
        coordinator.field = self
        guard active != coordinator.active else { return }
        coordinator.active = active
        // Wait for the window to become key on return from Settings. First responder alone
        // can otherwise leave an insertion point with no software keyboard.
        coordinator.focusTask?.cancel()
        coordinator.focusTask = Task { @MainActor [weak view] in
            guard active else { view?.resignFirstResponder(); return }
            for _ in 0..<20 {
                if let view, view.window?.isKeyWindow == true, view.becomeFirstResponder() { return }
                do { try await Task.sleep(for: .milliseconds(50)) } catch { return }
            }
        }
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var field: PracticeField
        var active = false
        var focusTask: Task<Void, Never>?
        private var replacement = ""

        init(_ field: PracticeField) { self.field = field }
        func textViewDidBeginEditing(_ textView: UITextView) { field.focused(true) }
        func textViewDidEndEditing(_ textView: UITextView) { field.focused(false) }
        func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            replacement = text
            return true
        }
        func textViewDidChange(_ textView: UITextView) {
            field.edited(replacement, !textView.hasText)
            replacement = ""
        }
    }
}
