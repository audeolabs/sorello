import SwiftUI

/// The removal buttons have shapes distinct from the plain marks that replace an ending.
struct PunctuationControls: View {
    let offer: PunctuationOffer
    let height: CGFloat
    let width: Double
    let perform: (PunctuationOffer.Action, PunctuationOffer) -> Void

    @State private var choosingCase = false

    var body: some View {
        let controls = offer.controls(width: width, choosingCase: choosingCase)
        HStack(spacing: 0) {
            ForEach(controls, id: \.self) { control in
                Button {
                    switch control {
                    case .edit(let action): perform(action, offer)
                    case .chooseCase: choosingCase = true
                    case .back: choosingCase = false
                    }
                } label: {
                    Group {
                        switch control {
                        case .edit(let action): symbol(action)
                        case .chooseCase: Text("Aa").font(.system(size: 16, weight: .medium))
                        case .back: Image(systemName: "chevron.backward").font(.system(size: 16, weight: .medium))
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .frame(height: height)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(label(control))
                .accessibilityShowsLargeContentViewer { Text(label(control)) }
                .accessibilityIdentifier("sorello.punctuation.\(identifier(control))")
                .overlay(alignment: .leading) {
                    if control != controls.first {
                        Rectangle().fill(.secondary.opacity(0.38)).frame(width: 1, height: 18)
                            .allowsHitTesting(false)
                    }
                }
            }
        }
        .onChange(of: offer) { choosingCase = false }
        .onChange(of: width) { choosingCase = false }
    }

    private func identifier(_ control: PunctuationOffer.Control) -> String {
        switch control {
        case .chooseCase: return "case"
        case .back: return "back"
        case .edit(let action): return action.rawValue
        }
    }

    @ViewBuilder private func symbol(_ action: PunctuationOffer.Action) -> some View {
        if let mark = action.mark {
            Text(String(mark)).font(.system(size: 23, weight: .medium))
        } else if action == .uppercase || action == .lowercase {
            Text(action == .uppercase ? "AA" : "aa").font(.system(size: 16, weight: .medium))
        } else if action == .commas {
            // A comma cut into the keyboard's delete outline, with room below the baseline for its tail.
            ZStack {
                Path { p in
                    p.move(to: CGPoint(x: 1, y: 10))
                    p.addLine(to: CGPoint(x: 8, y: 2))
                    p.addLine(to: CGPoint(x: 23, y: 2))
                    p.addArc(tangent1End: CGPoint(x: 26, y: 2), tangent2End: CGPoint(x: 26, y: 5), radius: 3)
                    p.addLine(to: CGPoint(x: 26, y: 15))
                    p.addArc(tangent1End: CGPoint(x: 26, y: 18), tangent2End: CGPoint(x: 23, y: 18), radius: 3)
                    p.addLine(to: CGPoint(x: 8, y: 18))
                    p.closeSubpath()
                }.stroke(style: StrokeStyle(lineWidth: 1.7, lineJoin: .round))
                Path { p in
                    p.move(to: CGPoint(x: 15.4, y: 5))
                    p.addCurve(to: CGPoint(x: 18.3, y: 8.4), control1: CGPoint(x: 17.4, y: 5),
                               control2: CGPoint(x: 18.3, y: 6.6))
                    p.addQuadCurve(to: CGPoint(x: 13.6, y: 15.2), control: CGPoint(x: 18.3, y: 12.8))
                    p.addLine(to: CGPoint(x: 12.7, y: 13.8))
                    p.addQuadCurve(to: CGPoint(x: 15.5, y: 10.6), control: CGPoint(x: 14.9, y: 12.1))
                    p.addCurve(to: CGPoint(x: 15.4, y: 5), control1: CGPoint(x: 11.7, y: 10.6),
                               control2: CGPoint(x: 11.7, y: 5))
                }.fill()
            }.frame(width: 27, height: 20)
        } else {
            // The two halves of the sentence point at the period to remove.
            ZStack {
                Path { path in
                    path.addLines([CGPoint(x: 2, y: 12), CGPoint(x: 10, y: 12)])
                    path.addLines([CGPoint(x: 7, y: 9), CGPoint(x: 10, y: 12), CGPoint(x: 7, y: 15)])
                    path.addLines([CGPoint(x: 28, y: 12), CGPoint(x: 20, y: 12)])
                    path.addLines([CGPoint(x: 23, y: 9), CGPoint(x: 20, y: 12), CGPoint(x: 23, y: 15)])
                }.stroke(style: StrokeStyle(lineWidth: 1.8, lineCap: .round, lineJoin: .round))
                Circle().frame(width: 5, height: 5)
            }.frame(width: 30, height: 24)
        }
    }

    private func label(_ control: PunctuationOffer.Control) -> String {
        switch control {
        case .chooseCase: return "Change case"
        case .back: return "Back to punctuation"
        case .edit(let action): return label(action)
        }
    }

    private func label(_ action: PunctuationOffer.Action) -> String {
        switch action {
        case .uppercase: return "Make selection uppercase"
        case .lowercase: return "Make selection lowercase"
        case .commas: return "Remove commas"
        case .join: return "Remove internal periods"
        case .period: return "End with a period"
        case .question: return "End with a question mark"
        case .exclamation: return "End with an exclamation point"
        }
    }
}
