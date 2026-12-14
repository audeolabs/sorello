import SwiftUI

struct TrialStep: View {
    let model: SetupModel
    @AccessibilityFocusState private var readyFocused: Bool
    @State private var fieldFocused = false

    var body: some View {
        if model.isReady {
            success
        } else if model.canTry {
            trial
        } else {
            recovery
        }
    }

    private var trial: some View {
        VStack(spacing: 0) {
            Text("Try a sentence").displayType(DisplayType(size: 37))
            Text(SetupCopy.testInstruction(hold: model.combo(model.holdToTalk)))
                .font(.system(size: 15)).foregroundStyle(Theme.secondaryInk).padding(.top, 14)
            ZStack {
                if model.testText.isEmpty {
                    HStack(spacing: 4) {
                        if fieldFocused {
                            Capsule().fill(Theme.aurora).frame(width: 2, height: 33)
                        }
                        Text("I’ll bring the coffee.").displayType(DisplayType(size: 33))
                            .foregroundStyle(.white.opacity(0.52))
                    }.accessibilityHidden(true)
                }
                // Leave room above the divider even when the editor scrolls.
                TrialField(model: model, focused: $fieldFocused)
                    .frame(height: 78)
            }
            .frame(height: 114).padding(.top, 12)
            Divider()
            Text(SetupCopy.testKeys(model.combo(model.holdToTalk)))
                .font(.system(size: 22, weight: .medium))
                .lineLimit(1).minimumScaleFactor(0.6)
                .padding(.horizontal, 20).frame(minWidth: 83, minHeight: 64)
                .background(LinearGradient(colors: [Color(white: 0.20), Theme.card],
                                           startPoint: .top, endPoint: .bottom), in: RoundedRectangle(cornerRadius: 15))
                .overlay(RoundedRectangle(cornerRadius: 15).stroke(Theme.aurora.opacity(0.6)))
                .background(RoundedRectangle(cornerRadius: 15).fill(Theme.card).offset(y: 5))
                .shadow(color: Theme.aurora.opacity(0.22), radius: 17)
                .padding(.vertical, 35).accessibilityHidden(true)
            if model.model == .preparing {
                Text("Your words will appear once the model is ready.").foregroundStyle(Theme.secondaryInk)
            }
            Toggle(isOn: Binding(get: { model.keepRunLog }, set: { value in
                model.keepRunLog = value
                model.actions.setKeepRunLog(value)
            })) {
                HStack(spacing: 14) {
                    Image(systemName: "clock.arrow.circlepath").font(.title2).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Keep Run Log").font(.system(size: 14, weight: .medium))
                        Text(model.keepRunLog ? "Save the last 20 dictations and their audio on this Mac."
                             : "New dictations won’t be saved in Run Log.")
                            .font(.system(size: 12.5)).foregroundStyle(Theme.secondaryInk)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .toggleStyle(.sorello)
            .frame(width: 430).multilineTextAlignment(.leading).padding(.top, 22)
        }
        .frame(width: 490).padding(.top, 90)
    }

    private var success: some View {
        VStack(spacing: 0) {
            Label("Pasted", systemImage: "checkmark").foregroundStyle(Theme.aurora)
            ScrollView {
                Text(verbatim: model.testText).displayType(DisplayType(size: 42))
                    .textSelection(.enabled).frame(maxWidth: .infinity, minHeight: 140)
            }.frame(height: 140).padding(.bottom, 24)
            Text("You’re ready to dictate!").displayType(DisplayType(size: 30))
                .accessibilityAddTraits(.isHeader)
                .accessibilityFocused($readyFocused)
                .onAppear { readyFocused = true }
            Text("Open \(model.appName) in the menu bar to change your shortcut.")
                .font(.system(size: 15)).foregroundStyle(Theme.secondaryInk)
                .lineSpacing(4).frame(width: 325, height: 54)
            HStack(spacing: 17) {
                Image(nsImage: SorelloMarkImages.menuBarIcon())
                    .padding(.horizontal, 10).padding(.vertical, 7)
                    .background(.white.opacity(0.18), in: RoundedRectangle(cornerRadius: 7))
                Image(systemName: "battery.75percent")
                Image(systemName: "wifi")
                Image(systemName: "switch.2")
            }
            .font(.system(size: 15)).frame(width: 290, height: 46)
            .background(LinearGradient(colors: [.clear, Theme.card, Theme.card, .clear],
                                       startPoint: .leading, endPoint: .trailing))
            .accessibilityHidden(true).padding(.vertical, 18)
            Button("Try Again", action: model.resetTest).buttonStyle(QuietButtonStyle())
        }
        .frame(width: 500).padding(.top, 90)
    }

    @ViewBuilder private var recovery: some View {
        VStack(spacing: 24) {
            SorelloMarkView(weight: 1.08).frame(width: 82, height: 24)
            if let title = model.installTitle {
                heading("Install speech recognition")
                if case .notDownloaded(.failed(let problem, let size)) = model.model {
                    Text(problem.explanation(size: size))
                } else {
                    Text(model.modelLine ?? "")
                }
                Button(title, action: model.install)
            } else if let action = model.microphoneButton {
                heading("Allow microphone access")
                if model.microphone == .denied {
                    Text("Turn on \(model.appName) in Privacy & Security → Microphone.")
                } else {
                    Text("Let \(model.appName) hear you while you dictate.")
                }
                Button(action.title) { model.perform(action) }
            } else if let action = model.accessibilityButton {
                heading("Allow Accessibility")
                Text("Use your shortcut in any app to paste words at the cursor.")
                Button(action.title) { model.perform(action) }
            } else if model.shortcutStatus == .unavailable {
                heading("Shortcuts aren’t available")
                Text("Try again. If your shortcut still doesn’t work, quit and reopen \(model.appName).")
                Button("Retry Keyboard Access", action: model.actions.retryShortcuts)
            } else if model.shortcutStatus == .secureInput {
                heading("Shortcuts are paused")
                Text("A password field is using the keyboard. Leave that field to try dictating.")
            } else if case .failed(let problem) = model.model {
                heading("Speech model unavailable")
                Text(problem.explanation)
                Button("Retry", action: model.actions.retryModel)
            } else {
                if case .notDownloaded(.unavailable) = model.model {
                    heading("Speech model unavailable")
                } else {
                    heading("Installing speech recognition")
                }
                Text(SetupCopy.testWaiting(for: model.model) ?? "")
            }
        }
        .frame(width: 460).padding(.top, 158)
        .foregroundStyle(Theme.secondaryInk).font(.system(size: 15))
        .buttonStyle(SetupButtonStyle())
    }

    private func heading(_ title: LocalizedStringKey) -> some View {
        Text(title).displayType(DisplayType(size: 35)).foregroundStyle(Theme.ink)
    }
}

/// AppKit delivers the paste synchronously. Read the marker while the key event is current, before
/// SwiftUI can defer a binding update. Neither a key without an edit nor a manual paste completes setup.
private struct TrialField: NSViewRepresentable {
    let model: SetupModel
    @Binding var focused: Bool

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        let field = Field()
        field.drawsBackground = false
        field.isRichText = false
        field.isAutomaticTextReplacementEnabled = false
        field.isHorizontallyResizable = false
        field.isVerticallyResizable = true
        field.autoresizingMask = [.width]
        field.textContainer?.widthTracksTextView = true
        field.font = DisplayType(size: 33).face
        field.textColor = .white
        field.string = model.testText
        field.alignment = .center
        field.setAccessibilityLabel(String(localized: "Try a sentence"))
        field.edit = model.editTest
        field.showFocus = { focused = $0 }
        field.keepingLog = model.keepRunLog
        field.updateAppearance()
        scroll.documentView = field
        return scroll
    }

    func updateNSView(_ view: NSScrollView, context: Context) {
        guard let field = view.documentView as? Field else { return }
        if field.string != model.testText {
            field.string = model.testText
            field.updateAppearance()
        }
        if field.keepingLog != model.keepRunLog {
            field.keepingLog = model.keepRunLog
            field.focus()
        }
    }

    private final class Field: NSTextView {
        var edit: ((String, String?) -> Void)?
        var showFocus: ((Bool) -> Void)?
        var keepingLog = false
        private var replacement: String?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            let center = NotificationCenter.default
            center.removeObserver(self, name: NSWindow.didBecomeKeyNotification, object: nil)
            center.removeObserver(self, name: NSWindow.didResignKeyNotification, object: nil)
            guard let window else { return }
            center.addObserver(self, selector: #selector(focus), name: NSWindow.didBecomeKeyNotification, object: window)
            center.addObserver(self, selector: #selector(updateFocus), name: NSWindow.didResignKeyNotification, object: window)
            focus()
        }

        @objc func focus() {
            window?.makeFirstResponder(self)
            updateFocus()
        }

        override func becomeFirstResponder() -> Bool {
            let accepted = super.becomeFirstResponder()
            updateFocus()
            return accepted
        }

        override func resignFirstResponder() -> Bool {
            let accepted = super.resignFirstResponder()
            updateFocus()
            return accepted
        }

        @objc private func updateFocus() {
            Task { @MainActor [weak self] in
                guard let self, let window else { return }
                showFocus?(window.isKeyWindow && window.firstResponder === self)
            }
        }

        func updateAppearance() {
            insertionPointColor = string.isEmpty ? .clear : NSColor(Theme.aurora)
            textContainerInset = NSSize(width: 0, height: string.isEmpty ? 19 : 0)
        }

        override func shouldChangeText(in range: NSRange, replacementString text: String?) -> Bool {
            let accepted = super.shouldChangeText(in: range, replacementString: text)
            replacement = accepted ? text : nil
            return accepted
        }

        override func didChangeText() {
            super.didChangeText()
            updateAppearance()
            edit?(string, replacement)
            replacement = nil
        }
    }
}
