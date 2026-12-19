import SwiftUI
import UIKit

/// Top-row state that belongs to the UI, not the dictation protocol.
@MainActor
final class KeyboardChrome: ObservableObject {
    @Published var isMenuOpen = false
    @Published var punctuation: PunctuationOffer?
    /// The layout profile the trackpad uses in this field, for the menu's text-width choice.
    @Published var layout = FieldLayoutParameters.standard.defaultLayout
    /// Left-handed (`SorelloSettings.leftHanded`): the dictation controls mirrored to the bar's left. Read when the
    /// keyboard appears.
    @Published var leftHanded = false
    /// Active display geometry and OS context from `KeyboardViewController`, so `MenuCover` and `StartTapShape`
    /// match `KeyAreaView` across every iPhone form factor and OS version.
    @Published var keyboardEnvironment = KeyboardEnvironment()
}

/// The candidate strip after a swipe (ARCHITECTURE.md, "Swipe typing", Candidate strip), published
/// only when it opens, changes or closes, so ordinary typing never re-renders the bar. Its words stay
/// in memory and go when the strip closes.
@MainActor
final class SwipeStripModel: ObservableObject {
    @Published private(set) var strip: SwipeStrip?

    func show(_ strip: SwipeStrip?) {
        if self.strip != strip { self.strip = strip }
    }
}

/// The offer to never correct a reverted word (ARCHITECTURE.md, "Word autocorrect", Never correct), published only
/// when it appears, changes or goes. Its word stays in memory and goes with the offer.
@MainActor
final class NeverCorrectPromptModel: ObservableObject {
    @Published private(set) var offer: NeverCorrectOffer?

    func show(_ offer: NeverCorrectOffer?) {
        if self.offer != offer { self.offer = offer }
    }
}

/// The offer to add a word fixed in a dictation to the dictionary (ARCHITECTURE.md, "Dictation corrections"), published
/// only when it appears, changes or goes. Its word stays in memory and goes with the offer.
@MainActor
final class DictionaryOfferModel: ObservableObject {
    @Published private(set) var offer: DictationCorrectionOffer?

    func show(_ offer: DictationCorrectionOffer?) {
        if self.offer != offer { self.offer = offer }
    }
}

/// Where the bar's controls are, in the bar's coordinates (`DictationBarView` reports them as they lay out and
/// forgets them as they go), so the key area can take every other touch in the bar (ARCHITECTURE.md, "Reach
/// and touch regions", The bar outside its controls). Read on touches; never published, so it re-renders nothing.
@MainActor
final class BarControlFrames {
    // An immutable name, read from SwiftUI's Sendable geometry closure.
    nonisolated static let space = "sorello.bar"
    private var regions = BarControlRegions()

    /// The controls' frames now, with those a control left while it may still be animating there.
    var rects: [KeyRect] { regions.rects(now: CACurrentMediaTime()) }

    /// The control `id`'s frame now, without any it left.
    func frame(of id: String) -> KeyRect? { regions.frame(of: id) }

    func set(_ id: String, _ rect: KeyRect?, owner: BarControlRegions.Owner = .default) {
        regions.set(id, rect, owner: owner, now: CACurrentMediaTime())
    }

    /// The recording ended (Stop was tapped, or the host ended it): the island's former area takes no tap for a
    /// moment, and Cancel, sliding into it, ignores taps (`BarControlRegions.stopGuard`).
    func captureEnded() { regions.captureEnded(now: CACurrentMediaTime()) }

    /// The island's former area while the guard after a recording's end holds.
    var stopGuard: KeyRect? { regions.stopGuard(now: CACurrentMediaTime()) }

    /// Whether Cancel acts on a tap now.
    var acceptsCancel: Bool { regions.acceptsCancel(now: CACurrentMediaTime()) }
}

/// Reports a bar control's tap area while it is on screen: tracks geometry changes, restores the last measured frame
/// when the same view instance reappears at the same geometry (after the keyboard hides and returns), and owns its
/// registration so an outgoing view finishing a transition never clears an incoming view's frame.
private struct BarControlModifier: ViewModifier {
    let id: String
    let controls: BarControlFrames
    let area: @Sendable (KeyRect) -> KeyRect
    @State private var owner = BarControlRegions.Owner()
    @State private var lastRect: KeyRect?
    @State private var disappeared = false

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: KeyRect.self) { proxy in
                let frame = proxy.frame(in: .named(BarControlFrames.space))
                guard frame.width > 0, frame.height > 0 else {
                    return KeyRect(x: 0, y: 0, width: 0, height: 0)
                }
                return area(KeyRect(x: Double(frame.minX), y: Double(frame.minY),
                                    width: Double(frame.width), height: Double(frame.height)))
            } action: { rect in
                let valid = rect.width > 0 && rect.height > 0 ? rect : nil
                lastRect = valid
                if !disappeared {
                    controls.set(id, valid, owner: owner)
                }
            }
            .onAppear {
                disappeared = false
                if let rect = lastRect {
                    controls.set(id, rect, owner: owner)
                }
            }
            .onDisappear {
                disappeared = true
                controls.set(id, nil, owner: owner)
            }
    }
}

private extension View {
    /// Reports this control's tap area in the bar to `controls` while it is shown: its frame, or `area` of it for
    /// a control whose tap area differs from its look.
    func barControl(_ id: String, in controls: BarControlFrames,
                    area: @escaping @Sendable (KeyRect) -> KeyRect = { $0 }) -> some View {
        modifier(BarControlModifier(id: id, controls: controls, area: area))
    }
}

/// The top row (ARCHITECTURE.md, "Top row"): a menu button on the left, Undo / "Insert last dictation" chips or a
/// one-line status in the middle (the candidate strip instead while it shows, and over both a revert's "Never correct"
/// offer, unless dictation's own UI is up: `BarMiddleContent`), and the dictation island on the right. Tapping Start
/// grows the island leftwards into the recording, under half the bar, which holds the wave and the time and is Stop
/// (Start's ring opens into the wave's row as it grows); Stop contracts it into the short wait for the transcript,
/// which opens back into Start. Its parts go where `IslandLayout` puts them, so Cancel, beside the recording island,
/// never moves while a dictation runs. It renders `KeyboardDictationClient.state` and the strip only, so typing never
/// re-renders it.
struct DictationBarView: View {
    @ObservedObject var client: KeyboardDictationClient
    @ObservedObject var chrome: KeyboardChrome
    let swipe: SwipeStripModel
    let neverCorrect: NeverCorrectPromptModel
    let dictionaryOffer: DictionaryOfferModel
    /// Where its controls are, for the key area.
    let controls: BarControlFrames
    var onMenu: () -> Void
    /// Any other bar action also closes the menu.
    var onAction: () -> Void
    var onPunctuation: (PunctuationOffer.Action, PunctuationOffer) -> Void
    /// A candidate of the strip was tapped.
    var onCandidate: (Int) -> Void
    /// The "Never correct" offer was tapped.
    var onNeverCorrect: () -> Void
    /// The "Add to dictionary" offer was tapped.
    var onAddToDictionary: () -> Void
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.legibilityWeight) private var legibilityWeight
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.displayScale) private var displayScale
    /// Cancel's × and Undo's label as the island's body draws them (`IslandBody`).
    @State private var budImages = BudImages()
    /// Cancel's × is on its way to become Undo: the chip waits for it.
    @State private var undoInFlight = false
    /// The dictation the island shows (its request): when this keyboard puts it in, Cancel's bud becomes its Undo.
    @State private var shown = IslandBud.Shown()
    @State private var cancelPressed = false

    /// The island's grow and shrink: quick and firm, a touch of give and no wobble.
    /// The island's body (`IslandBody`) moves with the same spring, so the two keep step.
    static let islandSpring = Animation.spring(response: IslandBud.Motion.island.response,
                                               dampingFraction: IslandBud.Motion.island.dampingFraction)
    /// What leaves at a change of form goes first, this quickly; what arrives waits as long, so it never lands over
    /// what is still leaving. One change is not a handover: when a dictation starts, Start's ring opens into the
    /// recording's row (`DictationIsland.field`), while "Start" leaves this quickly.
    static let handover = 0.06
    /// Leaving: a quick fade. Arriving: a fade after `handover`, from a little smaller where `scaleFrom` is under 1.
    static func handing(over reduceMotion: Bool, scaleFrom: CGFloat = 1, anchor: UnitPoint = .center,
                        after delay: Double = handover) -> AnyTransition {
        let leave = AnyTransition.opacity.animation(.easeOut(duration: reduceMotion ? 0.15 : handover))
        guard !reduceMotion else { return .asymmetric(insertion: .opacity.animation(.easeOut(duration: 0.15)), removal: leave) }
        let arrive = scaleFrom < 1 ? AnyTransition.opacity.combined(with: .scale(scale: scaleFrom, anchor: anchor)) : .opacity
        return .asymmetric(insertion: arrive.animation(.spring(response: 0.24, dampingFraction: 0.82).delay(delay)), removal: leave)
    }

    var body: some View {
        let compact = verticalSizeClass == .compact
        let state = client.state
        // The key area takes the bar away from the controls (`KeyboardMetrics.barPointGoesToKeys`).
        let height = CGFloat(compact ? KeyboardMetrics.compactBarControlHeight : KeyboardMetrics.barControlHeight)
        let barHeight = compact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight
        let style = CapsuleStyle(mode: state.mode)
        let form = IslandForm(style)
        let capturing = form == .expanded
        // Under the open menu the bar's controls fade as the keys do, and its middle goes: the card says the same.
        let menuOpen = chrome.isMenuOpen
        let palette = BrandPalette(colorScheme: colorScheme, contrast: contrast)
        let images = budImages.images(for: BudImages.Key(size: min(dynamicTypeSize, .xxLarge), weight: legibilityWeight,
                                                         scale: displayScale, ink: palette.island.ink,
                                                         chipHeight: height - 8))
        let undoShown = state.canUndo && !state.mode.isInProgress
        GeometryReader { geometry in
            let layout = IslandLayout(barWidth: Double(geometry.size.width), controlHeight: Double(height),
                                      startWidth: startWidth(height: Double(height), mode: state.mode), form: form,
                                      leftHanded: chrome.leftHanded)
            // Start's and the recording's widths, whatever the form: the ring opens from one into the other.
            let widths = [IslandForm.compact, .expanded].map {
                CGFloat(IslandLayout(barWidth: Double(geometry.size.width), controlHeight: Double(height),
                                     startWidth: startWidth(height: Double(height)), form: $0).island.width)
            }
            let centreY = CGFloat(barHeight) / 2
            ZStack(alignment: .topLeading) {
                // Behind the controls: the island's pill, and Cancel's × as a bud of it, which becomes Undo.
                IslandBody(island: layout.island,
                           target: IslandBud.target(
                               cancel: layout.cancel.map(IslandBud.Body.circle),
                               undo: undoShown && !menuOpen ? undoChip(layout, label: images.label, height: Double(height - 8)) : nil,
                               dictationInserted: shown.isInserted(lastInserted: state.lastInsertedRequestID)),
                           form: form, side: layout.growsTowards, controlHeight: Double(height), reduceMotion: reduceMotion,
                           look: IslandBody.Look(fill: UIColor(palette.island.color), edge: palette.island.edge.map { UIColor($0) },
                                                 edgeWidth: palette.islandEdgeWidth, glyph: images.glyph, label: images.label),
                           pressed: cancelPressed, onFlight: { undoInFlight = $0 })
                    .frame(width: geometry.size.width, height: CGFloat(barHeight))
                    .opacity((menuOpen ? MenuCover.dimmedAlpha : 1) * (style == .unavailable ? 0.45 : 1))
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)

                Button(action: onMenu) {
                    Image(systemName: chrome.isMenuOpen ? "xmark" : "line.3.horizontal")
                        .font(.system(size: 18, weight: .medium))
                        .foregroundStyle(.primary)
                        .frame(width: height, height: height)
                        .background(Circle().fill(chrome.isMenuOpen ? Color(uiColor: KeyPalette.fill) : .clear))
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressableStyle())
                .accessibilityLabel(chrome.isMenuOpen ? "Close menu" : "Sorello menu")
                .accessibilityIdentifier("sorello.menu")
                .barControl("menu", in: controls)
                .position(x: CGFloat(layout.menu.x) + height / 2, y: centreY)

                let keyAreaWidth = Double(geometry.size.width)
                let keyMetrics = KeyboardMetrics(
                    width: keyAreaWidth,
                    height: KeyboardMetrics.keyAreaHeight(width: keyAreaWidth, environment: chrome.keyboardEnvironment),
                    environment: chrome.keyboardEnvironment)
                BarMiddleSlot(client: client, state: state, swipe: swipe, neverCorrect: neverCorrect,
                              dictionaryOffer: dictionaryOffer, controls: controls, layout: layout, height: height,
                              barHeight: barHeight, compact: compact, keyMetrics: keyMetrics, undoArriving: undoInFlight,
                              punctuation: chrome.punctuation, onPunctuation: { action, shown in
                                  guard !client.state.mode.isInProgress, client.state.notice == nil,
                                        chrome.punctuation == shown else { return }
                                  onAction()
                                  onPunctuation(action, shown)
                              },
                              onAction: onAction, onCandidate: onCandidate, onNeverCorrect: onNeverCorrect,
                              onAddToDictionary: onAddToDictionary)
                    .opacity(menuOpen || layout.middle.width < 1 ? 0 : 1)
                    .allowsHitTesting(!menuOpen && layout.middle.width >= 1)
                    .position(x: CGFloat(layout.middle.x + layout.middle.width / 2), y: centreY)
                    // The middle moves with the island's form (beside Start, then beside Cancel): what it held leaves where it
                    // was, first, and what it holds next arrives in its new place.
                    .id(form)
                    .transition(Self.handing(over: reduceMotion))

                if let cancel = layout.cancel {
                    Button {
                        // Just after Stop, Cancel slides into what was Stop: a quick second tap there must not cancel.
                        guard controls.acceptsCancel else { return }
                        onAction()
                        client.cancelTapped(shown: state)
                    } label: {
                        // The island's body draws it, budding out of the island (`IslandBody`); this takes the taps.
                        Color.clear
                            .frame(width: CGFloat(cancel.width), height: CGFloat(cancel.width))
                            .contentShape(CancelTapShape(compact: compact))
                    }
                    .buttonStyle(PressReportingStyle(pressed: $cancelPressed))
                    .accessibilityLabel("Cancel dictation")
                    .accessibilityIdentifier("sorello.cancel")
                    .barControl("cancel", in: controls) {
                        KeyboardMetrics.cancelTapArea(circle: $0, barHeight: barHeight, compact: compact)
                    }
                    .position(x: CGFloat(cancel.x + cancel.width / 2), y: centreY)
                }

                DictationIsland(client: client, state: state, height: height, compact: compact, leftHanded: chrome.leftHanded,
                                startWidth: widths[0], recordingWidth: widths[1], menuOpen: menuOpen,
                                keyMetrics: keyMetrics, onAction: onAction,
                                onStop: controls.captureEnded, onUnavailable: onMenu)
                    .frame(width: CGFloat(layout.island.width), height: height)
                    // With Reduce Motion the island never resizes in view: each form is its own island, cross-faded.
                    .id(reduceMotion ? AnyHashable(form) : AnyHashable(0))
                    .transition(.opacity.animation(.easeOut(duration: 0.15)))
                    .barControl("start", in: controls) {
                        KeyboardMetrics.startTapArea(capsule: $0, barHeight: barHeight, compact: compact,
                                                     capturing: capturing, metrics: keyMetrics)
                    }
                    .opacity(menuOpen ? MenuCover.dimmedAlpha : 1)
                    .position(x: CGFloat(layout.island.x + layout.island.width / 2), y: centreY)
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: CGFloat(barHeight))
        // The hosting view also reaches down behind the top row for Stop's tap area; only the bar is drawn.
        .background(Color(uiColor: KeyAreaView.touchableBackground))
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .coordinateSpace(.named(BarControlFrames.space))
        // A recording the host ended (the five-minute cap) contracts the island as Stop does: guard its former area too.
        .onChange(of: form) { old, new in
            if old == .expanded, new == .processing { controls.captureEnded() }
        }
        // From the bar's first appearance, which may come mid-dictation (back from Sorello).
        .onChange(of: form, initial: true) { _, form in shown.observe(form: form, request: state.dictationRequestID) }
        .onChange(of: state.dictationRequestID, initial: true) { _, request in shown.observe(form: form, request: request) }
        // The island grows and shrinks with a short spring, and its contents hand over with it; with Reduce Motion
        // nothing moves or resizes: the parts take their places at once and the island cross-fades.
        .animation(reduceMotion ? nil : Self.islandSpring, value: form)
        // Undo and "Insert last" arrive with a soft, quick spring (`Middle`), and leave as quickly.
        .animation(reduceMotion ? nil : .spring(response: 0.26, dampingFraction: 0.8), value: state.canUndo)
        .animation(reduceMotion ? nil : .spring(response: 0.26, dampingFraction: 0.8), value: state.canInsertLast)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: menuOpen)
        // The bar's height is fixed: its text grows to what one line holds there.
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
    }

    /// Undo's chip, where the middle starts beside the menu button, as wide as its symbol and words (`label`).
    private func undoChip(_ layout: IslandLayout, label: UIImage?, height: Double) -> IslandBud.Body? {
        guard let label else { return nil }
        let width = Double(label.size.width)
        let x = layout.middleStart == .left ? layout.middle.x : layout.middle.maxX - width
        return IslandBud.Body(minX: x, maxX: x + width, height: height)
    }

    /// Start's width at the bar's text size: its label's width, the mark and the padding (`IslandLayout.startWidth`).
    /// While a voice note holds the microphone the compact island is Stop note, as wide as that label needs.
    private func startWidth(height: Double, mode: KeyboardMode? = nil) -> Double {
        let size = min(dynamicTypeSize, .xxLarge)
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
        let points = UIFont.preferredFont(forTextStyle: .subheadline, compatibleWith: traits).pointSize
        let font = UIFont.systemFont(ofSize: points, weight: legibilityWeight == .bold ? .bold : .semibold)
        let text = mode.map(CapsuleContent.init(mode:)) == .stopNote ? KeyboardMessages.stopNote : "Start"
        let label = ceil((text as NSString).size(withAttributes: [.font: font]).width)
        return IslandLayout.startWidth(labelWidth: Double(label) + 2, controlHeight: height)
    }
}

/// Observes only the candidate strip and the two offer models so per-keystroke typing suggestions re-evaluate
/// only the middle slot and never `DictationBarView`, `IslandBody`, `DotFieldView`, `HeartbeatRing`, or
/// `startWidth`'s text measurements.
private struct BarMiddleSlot: View {
    let client: KeyboardDictationClient
    let state: KeyboardViewState
    @ObservedObject var swipe: SwipeStripModel
    @ObservedObject var neverCorrect: NeverCorrectPromptModel
    @ObservedObject var dictionaryOffer: DictionaryOfferModel
    let controls: BarControlFrames
    let layout: IslandLayout
    let height: CGFloat
    let barHeight: Double
    let compact: Bool
    let keyMetrics: KeyboardMetrics
    let undoArriving: Bool
    let punctuation: PunctuationOffer?
    let onPunctuation: (PunctuationOffer.Action, PunctuationOffer) -> Void
    let onAction: () -> Void
    let onCandidate: (Int) -> Void
    let onNeverCorrect: () -> Void
    let onAddToDictionary: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        // The dictionary offer shows only while the host is alive (ARCHITECTURE.md, "Dictation corrections").
        let middle = BarMiddleContent.resolve(neverCorrectOffer: neverCorrect.offer != nil,
                                              dictionaryOffer: dictionaryOffer.offer != nil && state.hostAlive,
                                              candidates: swipe.strip != nil,
                                              dictationInProgress: state.mode.isInProgress, notice: state.notice != nil,
                                              dictationUndoShown: state.canUndo && !state.mode.isInProgress,
                                              selectionActions: punctuation?.besideUndo == false)
        Group {
            if middle == .punctuation, let punctuation {
                PunctuationControls(offer: punctuation, height: height, width: layout.middle.width, perform: onPunctuation)
                    .barControl("punctuation", in: controls)
            } else if middle == .neverCorrect, let offer = neverCorrect.offer {
                NeverCorrectChip(word: offer.typed, height: height - 8) {
                    onAction()
                    onNeverCorrect()
                }
                .barControl("neverCorrect", in: controls)
            } else if middle == .addToDictionary, let offer = dictionaryOffer.offer {
                AddToDictionaryChip(word: offer.word, height: height - 8) {
                    onAction()
                    onAddToDictionary()
                }
                .barControl("addToDictionary", in: controls)
            } else if middle == .candidates, let strip = swipe.strip {
                CandidateStrip(strip: strip, height: height - 8, barHeight: barHeight, compact: compact,
                               keyMetrics: keyMetrics) { index in
                    onAction()
                    onCandidate(index)
                }
                .barControl("strip", in: controls) {
                    KeyboardMetrics.candidateTapArea(strip: $0, barHeight: barHeight, compact: compact,
                                                     metrics: keyMetrics)
                }
            } else {
                // While a dictation runs this is plain text: a notice, or "Open Sorello to start a session".
                Middle(client: client, state: state, height: height - 8, controls: controls, layout: layout,
                       undoArriving: undoArriving, punctuation: punctuation, onPunctuation: onPunctuation,
                       onAction: onAction)
            }
        }
        // What it holds starts beside the menu button, in either hand.
        .frame(width: CGFloat(layout.middle.width), height: height,
               alignment: layout.middleStart == .left ? .leading : .trailing)
        // The middle cross-fades when what it holds changes (the strip coming or going), never as its words change.
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: middle)
    }
}

/// Chips when there is something to act on, and a notice whenever one is up; otherwise one line of status
/// (`BarStatus`). While a dictation runs its room is narrow (beside Cancel), so its words may take two lines; while
/// recording it shows only a notice, plain, never a control.
private struct Middle: View {
    let client: KeyboardDictationClient
    let state: KeyboardViewState
    let height: CGFloat
    let controls: BarControlFrames
    /// Where the bar's parts are: the middle's items run outwards from the menu button (`IslandLayout.leftToRight`).
    let layout: IslandLayout
    /// Cancel's × is on its way here to become Undo (`IslandBody`): the chip shows when it lands.
    let undoArriving: Bool
    let punctuation: PunctuationOffer?
    let onPunctuation: (PunctuationOffer.Action, PunctuationOffer) -> Void
    let onAction: () -> Void
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// The middle's items, listed outwards from the menu button.
    private enum Item: Hashable {
        case undo, insertLast, punctuation, status
    }

    private var undoShown: Bool { state.canUndo && !state.mode.isInProgress }
    /// Not while a dictation is in progress: the middle is dictation's then (a notice, "Open Sorello to start a
    /// session").
    private var insertLastShown: Bool { state.canInsertLast && !state.mode.isInProgress }

    var body: some View {
        let status = BarStatus(mode: state.mode, title: state.title, hint: state.hint, notice: state.notice,
                               chipsShown: undoShown || insertLastShown)
        // A chip settles in from a little smaller once what it replaces has gone: a short spring, with Reduce Motion a fade.
        let arrival = DictationBarView.handing(over: reduceMotion, scaleFrom: 0.88,
                                               anchor: layout.middleStart == .left ? .leading : .trailing)
        // Beside Cancel the room is narrow: two short lines rather than a truncated one.
        let lines = state.mode.isInProgress ? 2 : 1
        let showEndings = undoShown && punctuation?.besideUndo == true && !insertLastShown && state.notice == nil
        let items = (undoShown ? [Item.undo] : []) + (insertLastShown ? [Item.insertLast] : [])
            + [showEndings ? Item.punctuation : Item.status]
        HStack(spacing: 6) {
            // Outwards from the menu button: left to right, mirrored left-handed.
            ForEach(layout.leftToRight(fromMenu: items), id: \.self) { item in
                switch item {
                case .undo:
                    Chip(title: "Undo", symbol: "arrow.uturn.backward", height: height) {
                        onAction()
                        client.undoLastDictation()
                    }
                    .accessibilityLabel("Undo last dictation")
                    .accessibilityIdentifier("sorello.undo")
                    .barControl("undo", in: controls)
                    .opacity(undoArriving ? 0 : 1)
                    .transition(arrival)
                case .insertLast:
                    Chip(title: "Insert last", symbol: "text.insert", height: height) {
                        onAction()
                        client.insertLastDictation(shown: state)
                    }
                    .accessibilityLabel("Insert last dictation")
                    .accessibilityIdentifier("sorello.insertLast")
                    .barControl("insertLast", in: controls)
                    .transition(arrival)
                case .punctuation:
                    if let punctuation {
                        PunctuationControls(offer: punctuation, height: height + 8, width: 112, perform: onPunctuation)
                            .frame(maxWidth: 112)
                            .opacity(undoArriving ? 0 : 1)
                            .allowsHitTesting(!undoArriving)
                            .transition(arrival)
                            .barControl("endings", in: controls)
                    }
                case .status:
                    statusView(status, lines: lines)
                }
            }
        }
    }

    @ViewBuilder private func statusView(_ status: BarStatus, lines: Int) -> some View {
        switch status {
        case .notice(let notice):
            // Notices render on their own, ahead of any idle hint or status, in every mode.
            Text(notice)
                .font(.footnote.weight(.medium))
                .foregroundStyle(.primary)
                .lineLimit(lines)
                .minimumScaleFactor(0.8)
                .accessibilityIdentifier("sorello.notice")
        case .text(let line, let attention):
            HStack(spacing: 5) {
                if attention {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Color(palette.ember))
                        .accessibilityHidden(true)
                }
                if lines > 1 {
                    // Beside Cancel: the line whole where it fits, else two lines.
                    ViewThatFits(in: .horizontal) {
                        statusText(line, ink: attention ? AnyShapeStyle(.primary) : statusInk)
                        Text(line)
                            .font(.footnote.weight(.medium))
                            .foregroundStyle(attention ? AnyShapeStyle(.primary) : statusInk)
                            .lineLimit(2)
                            .minimumScaleFactor(0.8)
                            .accessibilityIdentifier("sorello.status")
                    }
                } else {
                    Text(line)
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(attention ? AnyShapeStyle(.primary) : statusInk)
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                        .accessibilityIdentifier("sorello.status")
                }
            }
            // A line that goes (an error's as Undo arrives) gets out of the way at once, first.
            .transition(.asymmetric(insertion: .opacity.animation(.easeOut(duration: 0.12).delay(DictationBarView.handover)),
                                    removal: .opacity.animation(.easeOut(duration: DictationBarView.handover))))
        case .none:
            EmptyView()
        }
    }

    private var palette: BrandPalette { BrandPalette(colorScheme: colorScheme, contrast: contrast) }

    private func statusText(_ text: String, ink: AnyShapeStyle) -> some View {
        Text(text)
            .font(.footnote.weight(.medium))
            .foregroundStyle(ink)
            .lineLimit(1)
            .fixedSize()
            .accessibilityIdentifier("sorello.status")
    }

    /// The status line's ink: the palette's where the system's secondary text is too faint (the light keyboard).
    private var statusInk: AnyShapeStyle {
        palette.statusInk.map { AnyShapeStyle(Color($0)) } ?? AnyShapeStyle(.secondary)
    }
}

/// Up to three candidates side by side, as on Apple's predictive bar: a swipe's or autocorrect's after a commit key
/// (the one in the field now emphasized), or the suggestions while a word is typed (the word as typed in quotes and
/// the correction a space would make emphasized, while one is pending). A tap replaces the word (the editor decides
/// whether it still can). The words share one text size (`CandidateStripLayout`); words that would shrink below
/// `CandidateStripLayout.minimumScale` make room by dropping the least useful candidate; no divider shows beside the
/// emphasized one's pill, which glides to a new pick in the same strip instead of jumping. An emoji search's matches
/// are drawn larger than words (`emojiScale` of the strip's height) and nothing is emphasized.
private struct CandidateStrip: View {
    /// An emoji's size, as a share of the strip's height: 22 pt in portrait and 17 pt in landscape, whatever the text size.
    static let emojiScale: CGFloat = 0.72

    let strip: SwipeStrip
    let height: CGFloat
    /// The bar's height: each candidate takes taps from the bar's top, through the bar and the gap above the top row
    /// of keys (`KeyboardMetrics.candidateTapArea`).
    let barHeight: Double
    let compact: Bool
    let keyMetrics: KeyboardMetrics
    let onCandidate: (Int) -> Void
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @State private var width: CGFloat = 0

    var body: some View {
        let fit = CandidateStripLayout.fit(strip, widths: strip.candidates.indices.map(textWidth), available: Double(width))
        let size = fullSize * CGFloat(fit.scale)
        HStack(spacing: 0) {
            ForEach(Array(fit.shown.enumerated()), id: \.element) { position, index in
                let word = strip.candidates[index]
                let emphasized = index == strip.emphasized
                let quoted = index == strip.live?.quoted
                if position > 0 {
                    Rectangle()
                        .fill(Color.secondary.opacity(0.35))
                        .frame(width: CGFloat(CandidateStripLayout.divider), height: height * 0.6)
                        .opacity(CandidateStripLayout.showsDivider(between: fit.shown[position - 1], and: index,
                                                                   emphasized: strip.emphasized) ? 1 : 0)
                        .accessibilityHidden(true)
                }
                Button {
                    onCandidate(index)
                } label: {
                    Text(label(index))
                        .font(.system(size: size, weight: emphasized ? .semibold : .regular))
                        .lineLimit(1)
                        // The shared size is worked out from the full-size widths; a smaller size sets its letters a
                        // touch looser, which tightening absorbs before the tightest word would truncate.
                        .allowsTightening(true)
                        .minimumScaleFactor(0.95)
                        .foregroundStyle(.primary)
                        .padding(.horizontal, CGFloat(CandidateStripLayout.padding))
                        .frame(maxWidth: .infinity, minHeight: height, maxHeight: height)
                        .contentShape(CandidateTapShape(barHeight: barHeight, compact: compact, metrics: keyMetrics))
                }
                .buttonStyle(PressableStyle())
                .accessibilityLabel(quoted ? "Keep \(word)" : word)
                .accessibilityHint(strip.emoji ? "Replaces the colon and the letters"
                    : strip.live != nil && emphasized ? "Space puts this in" : "")
                .accessibilityAddTraits(emphasized ? .isSelected : [])
                .accessibilityIdentifier("sorello.swipe.candidate.\(index)")
            }
        }
        .frame(maxWidth: .infinity)
        .background(alignment: .leading) {
            // One pill under the emphasized slot (the slots are equal), so a new pick slides it over in a short, firm
            // move; only the pill animates, never the words.
            if let position = strip.emphasized.flatMap(fit.shown.firstIndex(of:)), width > 0 {
                let divider = CGFloat(CandidateStripLayout.divider), count = CGFloat(fit.shown.count)
                let slot = (width - divider * (count - 1)) / count
                pill
                    .frame(width: slot, height: height)
                    .offset(x: CGFloat(position) * (slot + divider))
                    .animation(reduceMotion ? nil : .snappy(duration: 0.18), value: position)
                    .accessibilityHidden(true)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }

    /// The candidate Space would put in sits on a pill (`BrandPalette.pill`), neutral: a soft white veil on the dark
    /// keyboard, the keys' white on the light one, with a thin grey edge.
    private var pill: some View {
        let palette = BrandPalette(colorScheme: colorScheme, contrast: contrast)
        return Capsule()
            .fill(Color(palette.pill).opacity(palette.pillAlpha))
            .overlay(Capsule().strokeBorder(Color(palette.pillEdge).opacity(palette.pillEdgeAlpha), lineWidth: 0.75))
    }

    private func label(_ index: Int) -> String {
        index == strip.live?.quoted ? "\u{201C}\(strip.candidates[index])\u{201D}" : strip.candidates[index]
    }

    /// The bar's text size for candidates at full size.
    private var baseFont: UIFont {
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(dynamicTypeSize))
        return UIFont.preferredFont(forTextStyle: .subheadline, compatibleWith: traits)
    }

    /// The candidates' size before any shrinking: the bar's text size, or the emoji's.
    private var fullSize: CGFloat {
        strip.emoji ? (height * Self.emojiScale).rounded() : baseFont.pointSize
    }

    /// The candidate's width at full size.
    private func textWidth(_ index: Int) -> Double {
        let font = UIFont.systemFont(ofSize: fullSize, weight: index == strip.emphasized ? .semibold : .regular)
        return Double(ceil((label(index) as NSString).size(withAttributes: [.font: font]).width))
    }
}

/// "Never correct “word”": the word in the field after a revert, shown in full where it fits and shortened in the
/// middle where it does not.
private struct NeverCorrectChip: View {
    let word: String
    let height: CGFloat
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ChipLabel(title: "Never correct \u{201C}\(word)\u{201D}", symbol: "text.badge.checkmark", height: height,
                      look: .key)
                .truncationMode(.middle)
                .minimumScaleFactor(0.8)
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel("Never correct \(word)")
        .accessibilityHint("Autocorrect leaves this word alone from now on")
        .accessibilityIdentifier("sorello.neverCorrect")
    }
}

/// "Add “word” to dictionary": a word fixed in a dictation, drawn as the "Never correct" chip is, shortened in the middle
/// where it does not fit.
private struct AddToDictionaryChip: View {
    let word: String
    let height: CGFloat
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ChipLabel(title: KeyboardMessages.addToDictionary(word), symbol: "character.book.closed", height: height,
                      look: .key)
                .truncationMode(.middle)
                .minimumScaleFactor(0.8)
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel("Add \(word) to dictionary")
        .accessibilityHint("Sorello checks the word against your dictation and adds it to your custom dictionary")
        .accessibilityIdentifier("sorello.addToDictionary")
    }
}

private struct Chip: View {
    let title: String
    let symbol: String
    let height: CGFloat
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ChipLabel(title: title, symbol: symbol, height: height)
        }
        .buttonStyle(PressableStyle())
        .fixedSize()
    }
}

/// A bar chip, its symbol a little heavier than its words. Dictation's, Undo and "Insert last dictation", are capsules
/// in the island's fill, edge and ink (Undo, which Cancel's × becomes, looks like the island; "Insert last" matches
/// it); "Never correct" is key-coloured, with the key's shadow.
private struct ChipLabel: View {
    enum Look { case island, key }

    let title: String
    let symbol: String
    let height: CGFloat
    var look = Look.island
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        let palette = BrandPalette(colorScheme: colorScheme, contrast: contrast)
        switch look {
        case .island:
            ChipContent(title: title, symbol: symbol, height: height, ink: Color(palette.island.ink))
                .background {
                    Capsule()
                        .fill(Color(palette.island.color))
                        .background {
                            if let edge = palette.island.edge {
                                // Match IslandBodyView through the Undo handoff. The fill covers the inner half.
                                Capsule().stroke(Color(edge), lineWidth: CGFloat(2 * palette.islandEdgeWidth))
                            }
                        }
                }
                .contentShape(Rectangle())
        case .key:
            ChipContent(title: title, symbol: symbol, height: height, ink: .primary)
                .background(Capsule().fill(Color(uiColor: KeyPalette.fill)))
                .shadow(color: .black.opacity(0.2), radius: 0, y: 1)
                .contentShape(Rectangle())
        }
    }
}

/// A chip's symbol and words in its padding, without its capsule: as the chip draws them, and as Cancel's bud draws
/// Undo's while it travels there (`BudImages`).
private struct ChipContent: View {
    let title: String
    let symbol: String
    let height: CGFloat
    let ink: Color

    var body: some View {
        Label {
            Text(title)
        } icon: {
            Image(systemName: symbol)
                .fontWeight(.semibold)
        }
        .font(.footnote.weight(.medium))
        .lineLimit(1)
        .foregroundStyle(ink)
        .padding(.horizontal, 11)
        .frame(height: height)
    }
}

/// Cancel's × and Undo's symbol and words as images, for the island's body to draw on its bud (`IslandBody`): rendered
/// by SwiftUI as the controls draw them, once per text size, weight, scale and ink.
@MainActor
private final class BudImages {
    struct Key: Equatable {
        var size: DynamicTypeSize
        var weight: LegibilityWeight?
        var scale: CGFloat
        var ink: BrandPalette.RGB
        var chipHeight: CGFloat
    }

    private var key: Key?
    private var rendered: (glyph: UIImage?, label: UIImage?) = (nil, nil)

    func images(for key: Key) -> (glyph: UIImage?, label: UIImage?) {
        guard key != self.key else { return rendered }
        self.key = key
        let glyph = ImageRenderer(content: Image(systemName: "xmark")
            .font(.system(size: 13, weight: .bold))
            .foregroundStyle(Color(key.ink)))
        glyph.scale = key.scale
        let label = ImageRenderer(content: ChipContent(title: "Undo", symbol: "arrow.uturn.backward", height: key.chipHeight,
                                                       ink: Color(key.ink))
            .environment(\.dynamicTypeSize, key.size)
            .environment(\.legibilityWeight, key.weight))
        label.scale = key.scale
        rendered = (glyph.uiImage, label.uiImage)
        return rendered
    }
}

/// The dictation island (ARCHITECTURE.md, "Top row", "Keyboard look"): a near-black pill in both modes, in the spirit of
/// the Dynamic Island. Idle it is Start, the ring mark beside "Start", its state dot the session's state (`SessionDot`).
/// Starting and recording it is grown towards the bar's middle, under half the bar, and is Stop as a whole: the wave
/// (`DotFieldRepresentable`), the time and a stop glyph, mirrored left-handed so the stop glyph stays at the bar's edge.
/// Waiting for the transcript it is the short shimmer, which takes no taps; VoiceOver hears the wait from the label.
private struct DictationIsland: View {
    let client: KeyboardDictationClient
    let state: KeyboardViewState
    let height: CGFloat
    let compact: Bool
    let leftHanded: Bool
    /// The island's width as Start and as the recording (`IslandLayout`), its fixed end at the bar's edge.
    let startWidth: CGFloat
    let recordingWidth: CGFloat
    /// The menu covers the bar: Start's dot holds still behind it (`SessionDot.look`).
    let menuOpen: Bool
    /// Active key-area metrics so Stop's reach into the top row matches the rendered keys.
    let keyMetrics: KeyboardMetrics
    let onAction: () -> Void
    /// Stop was tapped, ending the recording: its former area takes no tap for a moment (`BarControlFrames.captureEnded`).
    let onStop: () -> Void
    /// Dictation cannot run here (no Full Access, configuration, versions): show why instead.
    let onUnavailable: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    /// Counts taps on Start without a session: each pops its dot once, the light acknowledgement while iOS asks to open
    /// Sorello.
    @State private var bounces = 0
    /// Where the dots' field (`field`) is, and where Start puts its mark and the recording its wave, as laid out unseen
    /// there, in the window. (A named coordinate space on the field kept its first place when the hand changed.)
    @State private var fieldFrame: CGRect?
    @State private var ringFrame: CGRect?
    @State private var waveFrame: CGRect?
    /// Whether the island held Start, as of the last change: while the body for a change is drawn, what it held before.
    /// Nil while it is not on screen (the keyboard hidden), so a dictation found running when it appears again never
    /// opens the ring.
    @State private var heldStart: Bool?
    /// An opening holds the time back until the state dot is over the top of the ring (`RingOpening.timeArrives`): set
    /// as the ring starts to open, cleared when the dots' field says the time may arrive.
    @State private var timeHeld = false
    /// The island is pressed (`IslandPressStyle`).
    @State private var pressed = false
    /// When Start's dot began to breathe, so the ring opens from the strength it shows.
    @State private var breath = BreathClock()

    /// `frame` in the field's coordinates.
    private func inField(_ frame: CGRect?) -> CGRect? {
        guard let frame, let fieldFrame else { return nil }
        return frame.offsetBy(dx: -fieldFrame.minX, dy: -fieldFrame.minY)
    }

    private var ringBox: CGRect? { inField(ringFrame) }
    private var waveBox: CGRect? { inField(waveFrame) }

    var body: some View {
        let palette = BrandPalette(colorScheme: colorScheme, contrast: contrast)
        let island = palette.island
        Button {
            if state.mode.allowsDictation {
                onAction()
                // Only a tap that opens Sorello pops; one that dictates in the keyboard starts as with a session.
                if state.mode == .hostUnavailable, !state.startDictatesInKeyboard { bounces += 1 }
                // A host recording's Stop arms the tap guard at once, as before; an in-keyboard one only once the
                // client has stopped the dictation the bar showed, so a stale Stop arms nothing.
                if state.mode.isActiveCapture, state.localAttemptID == nil { onStop() }
                if client.micTapped(shown: state) { onStop() }
            } else {
                onUnavailable()
            }
        } label: {
            content(palette)
                .foregroundStyle(Color(island.ink))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(StartTapShape(compact: compact, capturing: state.mode.isActiveCapture, metrics: keyMetrics))
        }
        .buttonStyle(IslandPressStyle(pressed: $pressed))
        // The recording's dots, from the ring's opening to the live wave, in one view the width of the recording island
        // at its fixed end: the island clips what it has not grown over yet. Outside the button's label, which SwiftUI
        // rebuilds at a change of form, so the view lasts from Start to the live wave; a press dims it as it dims the label.
        .overlay(alignment: leftHanded ? .leading : .trailing) {
            field(palette)
                .opacity(pressed ? IslandPressStyle.pressedAlpha : 1)
                .animation(reduceMotion ? nil : IslandPressStyle.fade, value: pressed)
        }
        .onChange(of: CapsuleContent(mode: state.mode) == .start) { _, start in
            // Leaving Start with the ring opening: the time waits for it.
            timeHeld = !start && opensFromStart
            heldStart = start
        }
        // The client's state now, not this body's: it may have changed on the way back.
        .onAppear { heldStart = CapsuleContent(mode: client.state.mode) == .start }
        .onDisappear {
            heldStart = nil
            timeHeld = false
        }
        // The pill itself is the bar's `IslandBody`, behind it, which moves in the same spring.
        // While the island grows, what it will hold stays inside it.
        .clipShape(Capsule())
        // Not `.disabled`, which would dim the shimmer; the client ignores taps it cannot act on.
        .allowsHitTesting(!state.mode.isWaitingForTranscript)
        // Its pill (`IslandBody`) dims with it.
        .opacity(CapsuleStyle(mode: state.mode) == .unavailable ? 0.45 : 1)
        .accessibilityLabel(KeyboardMessages.capsuleAccessibilityLabel(for: state.mode))
        .accessibilityValue(accessibilityValue)
        .accessibilityHint(accessibilityHint)
        .accessibilityIdentifier("sorello.mic")
    }

    /// What it holds hands over as it changes form: what leaves goes first, quickly, and what arrives in the grown
    /// island follows once there is room, so it never shows squeezed (taps work throughout). From Start to the recording
    /// the ring opens instead (`startTransition`, `field`).
    private var arrival: AnyTransition { DictationBarView.handing(over: reduceMotion) }

    /// Whether Start's ring opens into the recording's row when a dictation starts (ARCHITECTURE.md, "Keyboard look", "The
    /// opening"): not with Reduce Motion, and not in an island too narrow for a row of seven dots. Otherwise Start hands
    /// over as every other form does.
    private var opens: Bool {
        guard !reduceMotion, ringBox != nil, let waveBox else { return false }
        let row = SpeakingRibbon.rest(in: waveBox)
        return RingOpening.applies(rowCount: row.count)
    }

    /// The ring opens from here: it `opens`, and the island holds Start, on screen (as the change is drawn, what it held
    /// before). Start's leaving and the field's arriving both follow it, so the ring is never hidden without opening.
    private var opensFromStart: Bool { opens && heldStart == true }

    /// Start: what leaves when a dictation starts. With the opening its ring is handed over at once (the dots' field
    /// draws it from then on), while "Start" and the heartbeat leave by the quick fade; returning, it arrives as before.
    private var startTransition: AnyTransition {
        guard opensFromStart else { return arrival }
        let leave = AnyTransition.modifier(active: RingHandedOver(handedOver: true), identity: RingHandedOver(handedOver: false))
            .combined(with: .opacity)
            .animation(.easeOut(duration: DictationBarView.handover))
        return .asymmetric(insertion: arrival, removal: leave)
    }

    /// Start's ring mark and "Start", the mark towards the bar's middle (mirrored left-handed).
    private func startRow(mark: some View) -> some View {
        HStack(spacing: 6) {
            if leftHanded {
                startLabel
                mark
            } else {
                mark
                startLabel
            }
        }
    }

    private var startLabel: some View {
        Text("Start").font(.subheadline.weight(.semibold)).lineLimit(1).fixedSize()
    }

    @ViewBuilder private func content(_ palette: BrandPalette) -> some View {
        let ink = Color(palette.island.ink)
        switch CapsuleContent(mode: state.mode) {
        case .start:
            let dot = SessionDot(mode: state.mode, sessionReady: state.sessionReady)
            startRow(mark: SessionMark(line: ink, dot: dot.color(palette, reduceMotion: reduceMotion),
                                       look: dot.look(reduceMotion: reduceMotion, behindMenu: menuOpen), side: 19,
                                       pops: reduceMotion ? 0 : bounces, mirrored: leftHanded, breathClock: breath))
            // A process's first live timer text takes about 55 ms to resolve (Foundation's attribute-scope reflection,
            // profiled on the simulator); resolved here while idle, it does not stall Start's first frames. A timer
            // that has ended: it never ticks.
            .background {
                Text(timerInterval: Date.distantPast...Date.distantPast, countsDown: false)
                    .font(.caption.weight(.semibold).monospacedDigit())
                    .hidden()
                    .accessibilityHidden(true)
            }
            .transition(startTransition)
        case .starting, .stop:
            // One view from starting to recording: the dimmed row brightens and the time arrives, nothing blinks.
            recording(palette, startedAt: recordingStartedAt).transition(arrival)
        case .processing:
            DotFieldRepresentable(kind: .shimmer(ink: palette.shimmer), level: 0, mark: nil, reduceMotion: reduceMotion)
                .padding(.horizontal, CGFloat(DotWave.shimmerInset))
                .frame(height: waveHeight)
                .accessibilityHidden(true)
                .transition(arrival)
        case .stopNote:
            stopNoteRow(ink: ink).transition(arrival)
        }
    }

    /// A voice note's Stop: the stop glyph towards the bar's middle and "Stop note", in Start's place and as Start is
    /// laid out (mirrored left-handed).
    private func stopNoteRow(ink: Color) -> some View {
        let glyph = RoundedRectangle(cornerRadius: 2.5, style: .continuous)
            .fill(ink)
            .frame(width: 10, height: 10)
            .frame(width: 19, height: 19)
            .accessibilityHidden(true)
        let label = Text(KeyboardMessages.stopNote).font(.subheadline.weight(.semibold)).lineLimit(1).fixedSize()
        return HStack(spacing: 6) {
            if leftHanded {
                label
                glyph
            } else {
                glyph
                label
            }
        }
    }

    /// When the recording began; nil while it is still starting.
    private var recordingStartedAt: Date? {
        if case .stop(let startedAt) = CapsuleContent(mode: state.mode) { return startedAt }
        return nil
    }

    /// The recording's height for the wave's dots, inside the island's rounded ends.
    private var waveHeight: CGFloat { min(28, height - 10) }

    /// Starting and recording: the wave's room (the dots' field draws the wave there: its calm row, dimmed, until the
    /// recording begins), the time while recording (once the ring, if it opens, has left its place), and the stop glyph.
    private func recording(_ palette: BrandPalette, startedAt: Date?) -> some View {
        let ink = Color(palette.island.ink)
        // The time's room is kept from the start, so nothing in the island moves when the time arrives. As the change is
        // drawn the island still holds Start (`opensFromStart`); from then on `timeHeld` says.
        let held = opensFromStart || timeHeld
        let time = Group {
            if let startedAt, !held {
                Text(timerInterval: startedAt...Date.distantFuture, countsDown: false)
                    .transition(.opacity.animation(.easeOut(duration: 0.15)))
            } else {
                Text(verbatim: "0:00").hidden()
            }
        }
        .foregroundStyle(ink.opacity(0.75))
        return recordingRow(wave: Color.clear.frame(maxWidth: .infinity).frame(height: waveHeight), time: time, ink: ink)
    }

    /// The recording's parts: the wave, the time and the stop glyph. Left-handed the order is mirrored, so the stop glyph
    /// is at the bar's edge, under the thumb and far from Cancel, and the wave settles into the mark's dot beside the time.
    private func recordingRow(wave: some View, time: some View, ink: Color) -> some View {
        let time = time
            .font(.caption.weight(.semibold).monospacedDigit())
            .lineLimit(1)
            .fixedSize()
        let stop = RoundedRectangle(cornerRadius: 2.5, style: .continuous)
            .fill(ink)
            .frame(width: 10, height: 10)
            .accessibilityHidden(true)
        return HStack(spacing: 7) {
            if leftHanded {
                stop
                time
                wave
            } else {
                wave
                time
                stop
            }
        }
        .padding(.leading, leftHanded ? 14 : 6)
        .padding(.trailing, leftHanded ? 6 : 14)
    }

    /// The recording's dots (`DotFieldView`), the recording island's width at its fixed end: from the first frame of the
    /// ring's opening to the live wave one view, so no dot blinks (ARCHITECTURE.md, "Keyboard look", "The opening"). Unseen
    /// beneath it, Start and the recording are laid out as they are drawn, to say where the ring is and where the wave goes.
    /// While starting and recording it shows at once when the ring opens, and otherwise arrives as the recording's other
    /// parts do; it leaves with them.
    private func field(_ palette: BrandPalette) -> some View {
        let recording = CapsuleContent(mode: state.mode) == .starting || recordingStartedAt != nil
        // Only from Start, as the change is drawn: not when the keyboard appears mid-dictation.
        let opening = opensFromStart
        let end: Alignment = leftHanded ? .leading : .trailing
        let ink = Color(palette.island.ink)
        let arrive: Animation = reduceMotion ? .easeOut(duration: 0.15)
            : .spring(response: 0.24, dampingFraction: 0.82).delay(DictationBarView.handover)
        let leave: Animation = .easeOut(duration: reduceMotion ? 0.15 : DictationBarView.handover)
        return ZStack(alignment: end) {
            startRow(mark: Color.clear.frame(width: 19, height: 19).onGeometryChange(for: CGRect.self) {
                $0.frame(in: .global)
            } action: { ringFrame = $0 })
                .frame(width: startWidth, height: height)
                .hidden()
            recordingRow(wave: Color.clear.frame(maxWidth: .infinity).frame(height: waveHeight).onGeometryChange(for: CGRect.self) {
                $0.frame(in: .global)
            } action: { waveFrame = $0 }, time: Text(verbatim: "0:00"), ink: ink)
                .frame(width: recordingWidth, height: height)
                .hidden()
            DotFieldRepresentable(kind: recording && waveBox != nil ? .wave(live: recordingStartedAt != nil) : .idle,
                                  level: Double(state.levels.last ?? 0), mark: palette.live,
                                  reduceMotion: reduceMotion, mirrored: leftHanded, dimmed: recordingStartedAt == nil,
                                  box: waveBox, opening: opening ? ringBox.map {
                                      DotFieldView.Opening(ring: $0, stateStrength: breath.strength(at: CACurrentMediaTime()))
                                  } : nil,
                                  onTimeMayArrive: { timeHeld = false })
                .opacity(recording ? 1 : 0)
                .animation(recording ? (opening ? nil : arrive) : leave, value: recording)
        }
        .frame(width: recordingWidth, height: height, alignment: end)
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { fieldFrame = $0 }
        .allowsHitTesting(false)
        // VoiceOver hears the mode from Stop's value; the wave is decoration.
        .accessibilityHidden(true)
    }

    /// The mode and the time while recording; on Start, the status its dot shows, in words.
    private var accessibilityValue: String {
        KeyboardMessages.islandAccessibilityValue(for: state.mode, detail: state.spokenStatus, now: Date())
    }

    private var accessibilityHint: String {
        switch state.mode {
        case .hostUnavailable: return state.startDictatesInKeyboard ? "" : "Opens Sorello to start a session"
        case .starting, .recording: return "Stops listening and inserts what you said"
        case .voiceNote: return "Stops the voice note and saves it"
        default: return ""
        }
    }
}

/// The ring mark with the session's dot (`SessionDot`), on Start and in the menu, so the two always agree: its seven
/// white dots in `line` at 80% (`RingMark.whiteStrength`), `side` points across, its state dot in `dot` drawn as `look`
/// says: with the heartbeat's ring rippling out of it beneath the white dots, breathing (its opacity down to 35% and back
/// every 1.2 s), lit and still, or unlit. Each change of `pops` (a tap on Start without a session) swells the state dot
/// once, quickly. `mirrored` (Start on the left-handed keyboard) draws all of it mirrored across its middle. Once its
/// ring is handed over to the opening (`RingHandedOver`) its dots are gone at once.
private struct SessionMark: View {
    let line: Color
    let dot: BrandPalette.RGB
    let look: SessionDot.Look
    let side: CGFloat
    var pops = 0
    var mirrored = false
    /// Notes when the state dot began to breathe (Start's mark).
    var breathClock: BreathClock?
    @Environment(\.ringHandedOver) private var handedOver
    @State private var dim = false

    private var breathes: Bool { look == .breathing }

    var body: some View {
        ZStack {
            if look == .heartbeat {
                HeartbeatRing(color: UIColor(dot))
                    .allowsHitTesting(false)
            }
            ZStack {
                RingMarkShape().fill(line.opacity(RingMark.whiteStrength))
                RingMarkShape(state: true).fill(Color(dot))
                    .opacity(breathes && dim ? Self.breathLow : 1)
                    .keyframeAnimator(initialValue: 1.0, trigger: pops) { content, scale in
                        content.scaleEffect(scale, anchor: RingMarkShape.stateAnchor)
                    } keyframes: { _ in
                        SpringKeyframe(SessionDot.popScale, duration: 0.12, spring: .snappy)
                        SpringKeyframe(1, duration: 0.3, spring: .smooth)
                    }
            }
            .opacity(handedOver ? 0 : 1)
            .animation(nil, value: handedOver)
        }
        .frame(width: side, height: side)
        .scaleEffect(x: mirrored ? -1 : 1, y: 1)
        // The dot changes with a small, quick cross-fade (lit and unlit with Reduce Motion).
        .animation(.easeOut(duration: 0.2), value: look)
        .accessibilityHidden(true)
        .onAppear { if breathes { breathe() } }
        .onChange(of: breathes) { _, now in
            if now {
                breathe()
            } else {
                breathClock?.stop(at: CACurrentMediaTime())
                withAnimation(.easeOut(duration: Self.breathEnd)) { dim = false }
            }
        }
        .onDisappear { breathClock?.reset() }
    }

    /// The breath: out to `breathLow` and back, each way in `breathHalf` seconds, eased in and out; when it stops, the
    /// dot brightens to full in `breathEnd` seconds, eased out.
    static let breathLow = 0.35
    static let breathHalf = 0.6
    static let breathEnd = 0.2

    /// A slow pulse, out and back every 1.2 s, for as long as it breathes.
    private func breathe() {
        dim = false
        withAnimation(.easeInOut(duration: Self.breathHalf).repeatForever(autoreverses: true)) { dim = true }
        breathClock?.start(at: CACurrentMediaTime())
    }

    /// The state dot's strength at `now` for a breath that began at `since`, as `breathe` animates it.
    static func breathStrength(since: CFTimeInterval, at now: CFTimeInterval) -> Double {
        let cycle = max(now - since, 0).truncatingRemainder(dividingBy: 2 * breathHalf)
        let u = cycle < breathHalf ? cycle / breathHalf : (2 * breathHalf - cycle) / breathHalf
        return 1 - (1 - breathLow) * curve(u, 0.42)
    }

    /// The state dot's strength `elapsed` seconds into its brightening from `from` to full, as the breath's end animates it.
    static func breathEndStrength(from: Double, elapsed: Double) -> Double {
        from + (1 - from) * curve(min(max(elapsed / breathEnd, 0), 1), 0)
    }

    /// SwiftUI's timing curves, `x` of the way through: the cubic Bézier through (`x1`, 0) and (0.58, 1), so `easeInOut`
    /// with `x1` 0.42 and `easeOut` with 0.
    private static func curve(_ x: Double, _ x1: Double) -> Double {
        var low = 0.0, high = 1.0
        for _ in 0 ..< 32 {
            let s = (low + high) / 2
            let xs = 3 * (1 - s) * (1 - s) * s * x1 + 3 * (1 - s) * s * s * 0.58 + s * s * s
            if xs < x { low = s } else { high = s }
        }
        let s = (low + high) / 2
        return 3 * (1 - s) * s * s + s * s * s
    }
}

/// Start's state dot's breath (`SessionMark`), so the ring opens from the strength the dot shows: when the breath
/// began, or when it ended and from what strength the dot brightens back to full. A reference the island keeps, set
/// without drawing anything again.
private final class BreathClock {
    private var since: CFTimeInterval?
    private var ended: (time: CFTimeInterval, strength: Double)?

    func start(at now: CFTimeInterval) {
        since = now
        ended = nil
    }

    func stop(at now: CFTimeInterval) {
        ended = since.map { (now, SessionMark.breathStrength(since: $0, at: now)) }
        since = nil
    }

    func reset() {
        since = nil
        ended = nil
    }

    /// The dot's strength at `now`: 1 unless it breathes or is brightening back from a breath.
    func strength(at now: CFTimeInterval) -> Double {
        if let since { return SessionMark.breathStrength(since: since, at: now) }
        if let ended { return SessionMark.breathEndStrength(from: ended.strength, elapsed: now - ended.time) }
        return 1
    }
}

/// Start's ring is handed over to the opening (`DictationIsland.startTransition`): `SessionMark` hides its dots at once,
/// as the dots' field draws the same ring from then on.
private struct RingHandedOver: ViewModifier {
    let handedOver: Bool

    func body(content: Content) -> some View {
        content.environment(\.ringHandedOver, handedOver)
    }
}

private extension EnvironmentValues {
    @Entry var ringHandedOver = false
}

/// A press on the island dims what it holds a little, quickly both ways; the pill itself stays still, as the Dynamic
/// Island does under a finger.
private struct IslandPressStyle: ButtonStyle {
    static let pressedAlpha = 0.6
    static let fade = Animation.easeOut(duration: 0.1)
    /// Reports the press, for what the island holds outside its label (the dots' field).
    @Binding var pressed: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? Self.pressedAlpha : 1)
            .animation(reduceMotion ? nil : Self.fade, value: configuration.isPressed)
            .onChange(of: configuration.isPressed) { _, now in pressed = now }
    }
}

/// The capsule's tap area (`KeyboardMetrics.startTapArea`) in its own coordinates; it looks the same. The capsule is
/// centred in the bar, so its top is `reachAboveKeys` below the bar's.
private struct StartTapShape: Shape {
    let compact: Bool
    let capturing: Bool
    let metrics: KeyboardMetrics

    func path(in rect: CGRect) -> Path {
        let top = KeyboardMetrics.reachAboveKeys(compact: compact)
        let area = KeyboardMetrics.startTapArea(
            capsule: KeyRect(x: Double(rect.minX), y: Double(rect.minY) + top, width: Double(rect.width), height: Double(rect.height)),
            barHeight: compact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight, compact: compact,
            capturing: capturing, metrics: metrics)
        return Path(CGRect(x: area.x, y: area.y - top, width: area.width, height: area.height))
    }
}

/// A candidate's tap area (`KeyboardMetrics.candidateTapArea`) in its own coordinates: its width, from the bar's top
/// through the gap above the top row of keys. The strip is centred in the bar; it looks the same.
private struct CandidateTapShape: Shape {
    let barHeight: Double
    let compact: Bool
    let metrics: KeyboardMetrics

    func path(in rect: CGRect) -> Path {
        let top = (barHeight - Double(rect.height)) / 2
        let area = KeyboardMetrics.candidateTapArea(
            strip: KeyRect(x: Double(rect.minX), y: Double(rect.minY) + top, width: Double(rect.width), height: Double(rect.height)),
            barHeight: barHeight, compact: compact, metrics: metrics)
        return Path(CGRect(x: area.x, y: area.y - top, width: area.width, height: area.height))
    }
}

/// Cancel's tap area (`KeyboardMetrics.cancelTapArea`) in its circle's coordinates; it looks the same. The circle is
/// centred in the bar.
private struct CancelTapShape: Shape {
    let compact: Bool

    func path(in rect: CGRect) -> Path {
        let barHeight = compact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight
        let top = (barHeight - Double(rect.height)) / 2
        let area = KeyboardMetrics.cancelTapArea(
            circle: KeyRect(x: Double(rect.minX), y: Double(rect.minY) + top, width: Double(rect.width), height: Double(rect.height)),
            barHeight: barHeight, compact: compact)
        return Path(CGRect(x: area.x, y: area.y - top, width: area.width, height: area.height))
    }
}

/// The menu: session status, "Open Sorello", the trackpad tip with the field's text width, and details of anything
/// that keeps dictation from working (the actions first at the accessibility sizes). A tap outside the card closes it. The
/// card lies over the keys with none peeking out (`MenuCover`): over the three rows above the bottom row, or all four
/// when its content needs more, and scrolls inside its rounded corners when even that is too little (landscape, the
/// largest text sizes); its text, the text-width choice included, follows Dynamic Type and reads at 4.5:1 or better
/// (`MenuPalette`).
struct MenuPanelView: View {
    @ObservedObject var client: KeyboardDictationClient
    @ObservedObject var chrome: KeyboardChrome
    var onClose: () -> Void
    /// Switches this kind of field to the other text width, remembered for it.
    var onToggleLayout: () -> Void
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private let keyboardName = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? "Sorello"

    private static let cardShape = RoundedRectangle(cornerRadius: CGFloat(MenuCover.cornerRadius), style: .continuous)
    /// The content's parts above and below the divider, whose heights (without the space that spreads them) pick the card's
    /// (`MenuCover.card`).
    @State private var headHeight: CGFloat = 0
    @State private var tailHeight: CGFloat = 0
    private static let padding: CGFloat = 12
    private static let spacing: CGFloat = 8

    /// The content's own height: both parts, the divider with its spacing, and the padding.
    private var contentHeight: Double {
        let parts: CGFloat = headHeight + tailHeight
        let around: CGFloat = 1 + 2 * Self.spacing + 2 * Self.padding
        return Double(parts + around)
    }

    var body: some View {
        GeometryReader { geometry in
            let frame = MenuCover.card(
                metrics: KeyboardMetrics(width: Double(geometry.size.width), height: Double(geometry.size.height),
                                         environment: chrome.keyboardEnvironment),
                contentHeight: contentHeight)
            ZStack(alignment: .topLeading) {
                Color.black.opacity(0.001)
                    .contentShape(Rectangle())
                    .onTapGesture(perform: onClose)
                    .accessibilityHidden(true)
                ScrollView {
                    content(spread: CGFloat(MenuCover.dividerSpace(card: frame, contentHeight: contentHeight)))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(width: CGFloat(frame.width), height: CGFloat(frame.height), alignment: .top)
                .background(Self.cardShape.fill(color(palette.card)))
                .clipShape(Self.cardShape)
                .shadow(color: .black.opacity(0.25), radius: 8, y: 2)
                .offset(x: CGFloat(frame.x), y: CGFloat(frame.y))
            }
        }
        .accessibilityAddTraits(.isModal)
    }

    private var palette: MenuPalette {
        MenuPalette(dark: colorScheme == .dark, highContrast: contrast == .increased)
    }

    /// The session's dot, from the same state as Start's.
    private var sessionDot: SessionDot {
        SessionDot(mode: client.state.mode, sessionReady: client.state.sessionReady)
    }

    private func color(_ rgb: MenuPalette.RGB) -> Color {
        Color(red: rgb.red, green: rgb.green, blue: rgb.blue)
    }

    /// The menu's items in two parts, above and below the divider, `spread` added on each side of it so short content
    /// fills the card (`MenuCover.dividerSpace`).
    private func content(spread: CGFloat) -> some View {
        // At the accessibility sizes the menu is a long read: the actions come first (`KeyboardMessages.menuItems`).
        let items = KeyboardMessages.menuItems(accessibilitySize: dynamicTypeSize.isAccessibilitySize)
        let divider = items.firstIndex(of: .divider) ?? items.count
        return VStack(alignment: .leading, spacing: 0) {
            part(Array(items[..<divider]))
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { headHeight = $0 }
            Divider()
                .padding(.vertical, Self.spacing + spread)
            part(Array(items[min(divider + 1, items.count)...]))
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { tailHeight = $0 }
        }
        .padding(Self.padding)
    }

    private func part(_ items: [KeyboardMessages.MenuItem]) -> some View {
        let largeText = dynamicTypeSize.isAccessibilitySize
        return VStack(alignment: .leading, spacing: Self.spacing) {
            ForEach(items, id: \.self) { item in
                switch item {
                case .session:
                    Label {
                        Text(client.state.sessionSummary)
                    } icon: {
                        // The session's dot, as on Start.
                        SessionMark(line: color(palette.markLine), dot: sessionDot.menuColor(palette, reduceMotion: reduceMotion),
                                    look: sessionDot.look(reduceMotion: reduceMotion), side: 18)
                    }
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(color(palette.primary))
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("sorello.menu.session")
                case .details:
                    if let details {
                        Text(details)
                            .font(.footnote)
                            .foregroundStyle(color(palette.secondary))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                case .open:
                    Button {
                        onClose()
                        client.openSorello()
                    } label: {
                        Label("Open Sorello", systemImage: "arrow.up.forward.app")
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(color(palette.link))
                    }
                    .accessibilityIdentifier("sorello.menu.open")
                case .divider:
                    Divider()
                case .tip:
                    // The trackpad's text width for this kind of field (ARCHITECTURE.md, "Field profiles"), in words.
                    Label(KeyboardMessages.trackpadTip + (largeText ? KeyboardMessages.layoutTipAbove : KeyboardMessages.layoutTipBelow),
                          systemImage: "hand.point.up.left")
                        .font(.footnote)
                        .foregroundStyle(color(palette.primary))
                        .fixedSize(horizontal: false, vertical: true)
                case .picker:
                    layoutPicker
                }
            }
        }
    }

    /// The field's text width, as two segments whose text follows Dynamic Type like the rest of the card (a segmented
    /// `Picker` keeps its default size), side by side or, when they do not fit so, stacked.
    private var layoutPicker: some View {
        let options: [(layout: FieldLayout, title: String)] = [(.fullWidth, "Full width"), (.messages, "Chat bubble")]
        let segments = ForEach(options, id: \.layout) { option in
            segment(option.title, selected: option.layout == chrome.layout) {
                if option.layout != chrome.layout { onToggleLayout() }
            }
        }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 2) { segments }
            VStack(spacing: 2) { segments }
        }
        .padding(2)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(color(palette.track)))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Text width for moving the cursor")
        .accessibilityIdentifier("sorello.layoutToggle")
    }

    private func segment(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.subheadline.weight(selected ? .semibold : .medium))
                .foregroundStyle(color(palette.primary))
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .frame(maxWidth: .infinity, minHeight: 28)
                .background {
                    if selected {
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(color(palette.selectedSegment))
                            .shadow(color: .black.opacity(0.12), radius: 2, y: 1)
                    }
                }
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    /// The full explanation for the states the top row condenses to one line.
    private var details: String? {
        switch client.state.mode {
        case .needsFullAccess:
            return KeyboardMessages.fullAccessExplanation + " "
                + KeyboardMessages.fullAccessSteps(keyboardName: keyboardName)
        case .configurationError: return KeyboardMessages.configurationErrorDetail
        case .incompatible: return KeyboardMessages.incompatibleDetail
        // The top row already says what Start does without a session; an error's line is repeated in full here.
        case .error: return client.state.title
        default: return nil
        }
    }
}

/// A press dims the control; it also shrinks it a little, unless Reduce Motion is on.
/// No look of its own (`IslandBody` draws Cancel); it tells the body while Cancel is held down.
private struct PressReportingStyle: ButtonStyle {
    @Binding var pressed: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .onChange(of: configuration.isPressed) { _, now in pressed = now }
    }
}

private struct PressableStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.94 : 1)
            .opacity(configuration.isPressed ? 0.7 : 1)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

private extension KeyboardMode {
    var isInProgress: Bool {
        switch self {
        case .starting, .recording, .transcribing, .waitingForModel: return true
        default: return false
        }
    }

    /// The recording ended: the island is the shimmer, which takes no taps.
    var isWaitingForTranscript: Bool { self == .transcribing || self == .waitingForModel }

    /// Starting or recording: the island is Stop.
    var isActiveCapture: Bool {
        switch self {
        case .starting, .recording: return true
        default: return false
        }
    }

    /// Dictation can be started or explained by Start.
    var allowsDictation: Bool {
        switch self {
        case .needsFullAccess, .configurationError, .incompatible: return false
        default: return true
        }
    }
}
