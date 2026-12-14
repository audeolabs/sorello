import SwiftUI

struct ShortcutStep: View {
    let model: SetupModel
    @State private var help = false

    var body: some View {
        VStack(spacing: 0) {
            SetupKeyboard(model: model).padding(.top, 56).frame(height: 277)
            if let draft = model.draft {
                Text(model.isRecording ? "Press your shortcut" : "Custom shortcut").displayType(DisplayType(size: 35))
                Text(model.isRecording ? "Press Escape to stop recording." : "Select keys on the keyboard above.")
                    .padding(.top, 12)
                Group {
                    if draft == SetupChord() {
                        Text(model.isRecording ? "Listening for keys…" : "No keys selected")
                            .foregroundStyle(Theme.secondaryInk)
                    } else {
                        KeyCaps(model.combo(draft), wraps: true)
                    }
                }.frame(height: 68)
                if model.accessibility == .granted && model.shortcutStatus == .unavailable {
                    Button("Retry Keyboard Access", action: model.actions.retryShortcuts).buttonStyle(QuietButtonStyle())
                } else if model.canRecord && !model.isRecording {
                    Button("Record Keys", action: model.recordKeys).buttonStyle(SetupButtonStyle(compact: true))
                }
            } else {
                Text("Choose your shortcut").displayType(DisplayType(size: 35))
                HStack(spacing: 3) {
                    choice("fn", .function)
                    choice("Right ⌥", .rightOption)
                    choice("Custom…", nil)
                }
                .padding(3)
                .background(Theme.card, in: RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).stroke(.white.opacity(0.15)))
                .padding(.vertical, 19)
                HStack(spacing: 5) {
                    Text("Hold")
                    KeyCaps(model.combo(model.holdToTalk), wraps: true)
                    Text("to talk. Let go to paste your words.")
                }.fixedSize(horizontal: false, vertical: true)
            }
            notes.padding(.top, 11).font(.system(size: 13)).foregroundStyle(Theme.secondaryInk)
        }
        .font(.system(size: 15))
        .frame(width: 550)
        .onChange(of: model.draft) { _, chord in
            if let chord, chord != SetupChord() {
                let message = model.refusal?.message ?? model.combo(chord).spokenLabel
                AccessibilityNotification.Announcement(message).post()
            }
        }
    }

    @ViewBuilder private var notes: some View {
        if let refusal = model.refusal {
            InlineMessage(refusal.message)
        } else if model.draft != nil {
            Text("Choose a modifier on its own or combine it with another key.")
        } else {
            VStack(spacing: 6) {
                switch model.doubleTap {
                case .handsFree: Text("Double-tap for hands-free dictation. Tap once to finish.")
                case .prompt: Text("Double-tap to start a prompt.")
                case .off: EmptyView()
                }
                if model.holdToTalk.modifiers.contains(.function) {
                    Button {
                        help.toggle()
                    } label: {
                        Label("Does fn open the emoji picker?", systemImage: help ? "chevron.down" : "chevron.right")
                    }.buttonStyle(QuietButtonStyle())
                    .popover(isPresented: $help) {
                        VStack(spacing: 12) {
                            Text("Set the fn or Globe key to “Do Nothing” in Keyboard settings.")
                                .frame(width: 270).fixedSize(horizontal: false, vertical: true)
                            Button("Open Keyboard Settings…") {
                                help = false
                                model.actions.openKeyboardSettings()
                            }.buttonStyle(SetupButtonStyle(compact: true))
                        }.padding(18)
                    }
                }
            }
        }
    }

    private func choice(_ title: LocalizedStringKey, _ chord: SetupChord?) -> some View {
        let current = model.holdToTalk
        let active = chord.map { $0 == current } ?? (current != .function && current != .rightOption)
        return Button {
            if let chord { model.choose(chord) } else { model.beginCustom() }
        } label: {
            Text(title).font(.system(size: 13, weight: .medium))
                .frame(minWidth: 94, minHeight: 33)
                .background(.white.opacity(active ? 0.16 : 0), in: RoundedRectangle(cornerRadius: 9))
                .foregroundStyle(active ? Theme.ink : Theme.secondaryInk)
                .contentShape(Rectangle())
        }
        .buttonStyle(SetupKeyStyle(radius: 9))
        .accessibilityLabel(chord.map { model.combo($0).spokenLabel } ?? String(localized: "Custom shortcut"))
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

/// Physical ANSI positions in macOS virtual key codes. Printable legends follow the current input source.
/// Each row spans 15 units, including the inverted T beside the right Option key.
private struct SetupKeyboard: View {
    let model: SetupModel
    private let unit: CGFloat = 36
    private let gap: CGFloat = 4
    private var editing: Bool { model.draft != nil }

    var body: some View {
        VStack(spacing: gap) {
            HStack(spacing: gap) {
                letters([50, 18, 19, 20, 21, 23, 22, 26, 28, 25, 29, 27, 24], fallback: "`1234567890-=")
                key(.key(51), "⌫", 2)
            }
            HStack(spacing: gap) {
                key(.key(48), "⇥", 1.5)
                letters([12, 13, 14, 15, 17, 16, 32, 34, 31, 35, 33, 30], fallback: "QWERTYUIOP[]")
                key(.key(42), "\\", 1.5)
            }
            HStack(spacing: gap) {
                key(nil, "⇪", 1.75)
                letters([0, 1, 2, 3, 5, 4, 38, 40, 37, 41, 39], fallback: "ASDFGHJKL;'")
                key(.key(36), "↩", 2.25)
            }
            HStack(spacing: gap) {
                key(.modifier(.shift(.left)), "⇧", 2.25)
                letters([6, 7, 8, 9, 11, 45, 46, 43, 47, 44], fallback: "ZXCVBNM,./")
                key(.modifier(.shift(.right)), "⇧", 2.75)
            }
            HStack(alignment: .bottom, spacing: gap) {
                key(.modifier(.function), "fn")
                key(.modifier(.control(.left)), "⌃")
                key(.modifier(.option(.left)), "⌥")
                key(.modifier(.command(.left)), "⌘", 1.25)
                key(.key(49), "", 5.5)
                key(.modifier(.command(.right)), "⌘", 1.25)
                key(.modifier(.option(.right)), "⌥")
                key(.key(123), "←", half: true)
                VStack(spacing: gap) {
                    key(.key(126), "↑", half: true)
                    key(.key(125), "↓", half: true)
                }
                key(.key(124), "→", half: true)
            }
        }
        .padding(9)
        .background(LinearGradient(colors: [.white.opacity(0.22), .white.opacity(0.09)],
                                   startPoint: .top, endPoint: .bottom), in: RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14).stroke(.white.opacity(0.22)))
        .background(RoundedRectangle(cornerRadius: 14).fill(Theme.card).offset(y: 6))
        .rotation3DEffect(.degrees(editing ? 0 : 21), axis: (1, 0, 0), perspective: 0.35)
        .mask(LinearGradient(colors: [editing ? .white : .clear, .white, .white],
                             startPoint: .top, endPoint: .bottom))
        .accessibilityHidden(!editing)
    }

    private func letters(_ codes: [UInt16], fallback: String) -> some View {
        ForEach(Array(codes.enumerated()), id: \.element) { index, code in
            let name = model.keyName(code)
            key(.key(code), name.isEmpty ? String(Array(fallback)[index]) : name)
        }
    }

    @ViewBuilder private func key(_ position: SetupKey?, _ legend: String, _ width: CGFloat = 1, half: Bool = false) -> some View {
        let selected = position.map(model.lights) == true
        let face = RoundedRectangle(cornerRadius: half ? 4 : 6)
        let cap = VStack(spacing: 0) {
            if position == .modifier(.function) { Image(systemName: "globe") }
            Text(legend).lineLimit(1).minimumScaleFactor(0.5)
        }
        .font(.system(size: half || legend == "fn" ? 10 : 12, weight: .medium))
        .foregroundStyle(selected ? Theme.ink : Theme.secondaryInk)
        .frame(width: width * unit - gap, height: half ? 14 : 32)
        .background(face.fill(LinearGradient(colors: [Color(white: 0.15), Color(white: 0.06)],
                                             startPoint: .top, endPoint: .bottom)))
        .background(face.fill(.black).offset(y: 2))
        .overlay(face.fill(Theme.aurora.opacity(selected ? 0.22 : 0)))
        .overlay(face.stroke(selected ? Theme.aurora : .black, lineWidth: 1.3))
        .shadow(color: Theme.aurora.opacity(selected ? 0.7 : 0), radius: 7)
        if editing, let position {
            Button { model.toggle(position) } label: { cap }
                .buttonStyle(SetupKeyStyle(radius: half ? 4 : 6))
                .accessibilityLabel(name(position, legend: legend))
                .accessibilityAddTraits(selected ? .isSelected : [])
        } else {
            cap.accessibilityHidden(true)
        }
    }

    private func name(_ position: SetupKey?, legend: String) -> String {
        switch position {
        case .modifier(let cap): KeyCombo(modifiers: [cap]).spokenLabel
        case .key(let code): model.keyName(code).isEmpty ? legend : model.keyName(code)
        case nil: legend
        }
    }
}

private struct SetupKeyStyle: ButtonStyle {
    let radius: CGFloat
    @Environment(\.isFocused) private var focused

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.65 : 1)
            .focusRing(RoundedRectangle(cornerRadius: radius), isFocused: focused)
    }
}
