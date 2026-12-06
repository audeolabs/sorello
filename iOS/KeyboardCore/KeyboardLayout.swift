import Foundation

enum KeyboardLayer: Equatable, Sendable {
    /// `emoji` is the emoji panel: its grid and jump bar are drawn by the keyboard, and its only keys are the
    /// bottom row's (`KeyboardLayout.keys`).
    case letters, numbers, symbols, emoji
}

/// The kind of field, from its keyboard type. Only the bottom row differs (ARCHITECTURE.md, "Layout and keys"):
/// email fields get "@" and "." beside a narrower space bar, URL fields ".", "/" and ".com" in place of the space
/// bar, as on Apple's keyboard, and web search fields a "." beside the space bar. Everything else is `standard`.
enum KeyboardField: Equatable, Sendable {
    case standard, email, url, webSearch

    /// The bottom row has the emoji key everywhere but in email and URL fields, where an emoji is never wanted and
    /// the field's own keys need the room.
    var showsEmojiKey: Bool { self == .standard || self == .webSearch }
}

enum KeyAction: Hashable, Sendable {
    /// Inserts the string; letters are stored lowercase and the shift state decides the case.
    case character(String)
    case shift
    case delete
    case space
    case returnKey
    case layer(KeyboardLayer)
    case nextKeyboard
}

extension KeyAction {
    /// The letter a–z this key types, as 0–25; nil for every other key.
    var letterIndex: Int? {
        guard case .character(let character) = self, let scalar = character.unicodeScalars.first,
              character.unicodeScalars.count == 1, ("a" ... "z").contains(scalar) else { return nil }
        return Int(scalar.value - Unicode.Scalar("a").value)
    }
}

struct KeyRect: Equatable, Sendable {
    var x: Double
    var y: Double
    var width: Double
    var height: Double

    var maxX: Double { x + width }
    var maxY: Double { y + height }
    var midX: Double { x + width / 2 }
    var midY: Double { y + height / 2 }

    /// Zero inside the rectangle.
    func distanceSquared(toX px: Double, y py: Double) -> Double {
        let dx = max(x - px, 0, px - maxX)
        let dy = max(y - py, 0, py - maxY)
        return dx * dx + dy * dy
    }
}

struct PlacedKey: Equatable, Sendable {
    var action: KeyAction
    var frame: KeyRect
    /// The caption drawn on the key, or "" when the keyboard draws a symbol (shift, delete, globe,
    /// return).
    var label: String
}

/// Display geometry and OS context supplied by `KeyboardViewController` (or tests) so `KeyboardMetrics`
/// matches Apple's keyboard on every iPhone form factor across iOS 26 and iOS 27 without importing UIKit.
struct KeyboardEnvironment: Equatable, Sendable {
    /// Full screen dimensions in points in the current orientation; 0 when unspecified (inferred from view size).
    var screenWidth: Double = 0
    var screenHeight: Double = 0
    /// Whether the vertical size class is compact (standard iPhone landscape, including iPhone Duo folded landscape).
    var isCompact: Bool = false
    /// Whether the system shows an in-keyboard globe key (`needsInputModeSwitchKey`): true on Home-button iPhones
    /// and iPhone Duo, false on Face ID iPhones with a system bottom bar.
    var showsGlobe: Bool = false
    /// Ratio of native physical pixels per point to UIKit's logical scale (`UIScreen.nativeScale / UIScreen.scale`):
    /// 0.96 (2.88 / 3.0) on iPhone 12/13 mini, 1.0 elsewhere.
    var displayScaleRatio: Double = 1.0
    /// Major iOS version (`ProcessInfo.processInfo.operatingSystemVersion.majorVersion`).
    var osMajorVersion: Int = 27
    /// Whether the host device uses the phone idiom (`traitCollection.userInterfaceIdiom == .phone`); false on iPad,
    /// where phone-only Duo, downsampled mini and host-inset heuristics do not apply.
    var isPhone: Bool = true
}

/// Key sizes for a key area, matching Apple's iPhone keyboard across portrait and landscape, iOS 26 and iOS 27,
/// Home-button, mini, standard, large-format and iPhone Duo displays (ARCHITECTURE.md, "Layout and keys").
struct KeyboardMetrics: Equatable, Sendable {
    /// The form factor class driving horizontal margins, key gaps, row heights and bottom-row proportions.
    enum Form: Equatable, Sendable {
        case portrait
        case landscape
        case duoFoldedPortrait
        case duoFoldedLandscape
        case duoUnfoldedPortrait
        case duoUnfoldedLandscape
    }

    var width: Double
    var height: Double
    var topPadding: Double
    var bottomPadding: Double
    var rowGap: Double
    var keyGap: Double
    var sideMargin: Double
    var form: Form

    /// The keys' corner radius, in points (measured against Apple's iOS 26/27 key caps).
    static let keyCornerRadius: Double = 8.0

    /// Default portrait and compact key-area heights (matching `keyAreaHeight` for regular Face ID on iOS 27).
    static let regularHeight: Double = 213
    static let compactHeight: Double = 159

    /// The dictation bar above the keys, and its controls, centred in it (ARCHITECTURE.md, "Top row").
    static let barHeight: Double = 56
    static let compactBarHeight: Double = 40
    static let barControlHeight: Double = 38
    static let compactBarControlHeight: Double = 32

    /// How far above its top the key area takes touches: the strip of the bar below its controls
    /// (ARCHITECTURE.md, "Reach and touch regions", Reach above the keys).
    static func reachAboveKeys(compact: Bool) -> Double {
        compact ? (compactBarHeight - compactBarControlHeight) / 2 : (barHeight - barControlHeight) / 2
    }

    /// Whether a touch at (x, y) in the bar's own coordinates goes to the keys: anywhere in the bar outside every
    /// control's frame (an edge is the control's; each control's tap area is exactly its frame); with no control
    /// frames known, only the strip below the controls (`reachAboveKeys`). ARCHITECTURE.md, "Reach and touch regions",
    /// The bar outside its controls.
    static func barPointGoesToKeys(x: Double, y: Double, barHeight: Double, compact: Bool, controls: [KeyRect]) -> Bool {
        guard y >= 0, y <= barHeight else { return false }
        guard !controls.isEmpty else { return y >= barHeight - reachAboveKeys(compact: compact) }
        return controls.allSatisfy { $0.distanceSquared(toX: x, y: y) > 0 }
    }

    /// The Start/Stop capsule's tap area is its frame inset this much at the sides and bottom, where the keys take
    /// the rest (the capsule is never missed, and fast top-row taps land around it).
    static let startHitInset: Double = 6

    /// How far below the key area's top Stop's tap area reaches while dictation is starting or recording: through
    /// the top row and half the gap below it.
    static func stopReachIntoKeys(metrics: KeyboardMetrics) -> Double {
        metrics.rowY(0) + metrics.rowHeight + metrics.rowGap / 2
    }

    static func stopReachIntoKeys(compact: Bool) -> Double {
        let width: Double = compact ? 874 : 402
        let env = KeyboardEnvironment(isCompact: compact)
        let metrics = KeyboardMetrics(width: width, height: keyAreaHeight(width: width, environment: env), environment: env)
        return stopReachIntoKeys(metrics: metrics)
    }

    /// The Start/Stop capsule's tap area, in the bar's coordinates, from its frame there: inset by `startHitInset` at
    /// the sides and bottom and reaching up to the bar's top; while `capturing` (starting or recording), down
    /// through the top row of keys instead (`stopReachIntoKeys`). ARCHITECTURE.md, "Reach and touch regions".
    static func startTapArea(capsule: KeyRect, barHeight: Double, compact: Bool, capturing: Bool,
                             metrics: KeyboardMetrics? = nil) -> KeyRect {
        let reach = metrics.map { stopReachIntoKeys(metrics: $0) } ?? stopReachIntoKeys(compact: compact)
        let bottom = capturing ? barHeight + reach : capsule.maxY - startHitInset
        return KeyRect(x: capsule.x + startHitInset, y: 0, width: max(capsule.width - 2 * startHitInset, 0), height: max(bottom, 0))
    }

    /// Cancel's tap area is this wide, and as tall where the bar has room (a tap 2 points beside its 32-point circle
    /// must not type a letter).
    static let cancelHitSize: Double = 44

    /// Cancel's tap area, in the bar's coordinates, from its circle there: `cancelHitSize` wide about the circle, and as
    /// tall up to the bottom of the bar's controls, above the strip that goes to the keys (`reachAboveKeys`), so it never
    /// reaches into the keys. ARCHITECTURE.md, "Reach and touch regions".
    static func cancelTapArea(circle: KeyRect, barHeight: Double, compact: Bool) -> KeyRect {
        let bottom = barHeight - reachAboveKeys(compact: compact)
        let top = max(0, bottom - cancelHitSize)
        return KeyRect(x: circle.midX - cancelHitSize / 2, y: top, width: cancelHitSize, height: bottom - top)
    }

    /// How far below the key area's top the candidate strip's tap area reaches: through the gap above the top row of
    /// keys (the key area's top padding), never into a key.
    static func candidateReachIntoKeys(metrics: KeyboardMetrics) -> Double {
        metrics.rowY(0)
    }

    static func candidateReachIntoKeys(compact: Bool) -> Double {
        let width: Double = compact ? 874 : 402
        let env = KeyboardEnvironment(isCompact: compact)
        let metrics = KeyboardMetrics(width: width, height: keyAreaHeight(width: width, environment: env), environment: env)
        return candidateReachIntoKeys(metrics: metrics)
    }

    /// The candidate strip's tap area, in the bar's coordinates, from its frame there: its width, from the bar's top
    /// through the gap above the top row (`candidateReachIntoKeys`), so a tap just above or below a suggestion never
    /// types a top-row letter (AJ, 2026-11-04, narrowing the keys' reach into the bar of 2026-10-18; AJ, 2026-11-16,
    /// taking the gap from the top row). ARCHITECTURE.md, "Reach and touch regions".
    static func candidateTapArea(strip: KeyRect, barHeight: Double, compact: Bool,
                                 metrics: KeyboardMetrics? = nil) -> KeyRect {
        let reach = metrics.map { candidateReachIntoKeys(metrics: $0) } ?? candidateReachIntoKeys(compact: compact)
        return KeyRect(x: strip.x, y: 0, width: strip.width, height: barHeight + reach)
    }

    /// Whether a touch at (x, y) in the key area's coordinates is the candidate strip's: inside `strip`, its tap area in
    /// the bar's coordinates (an edge is the strip's), which reaches through the gap above the top row.
    static func keyPointGoesToCandidates(x: Double, y: Double, barHeight: Double, strip: KeyRect?) -> Bool {
        keyPoint(x: x, y: y, barHeight: barHeight, isIn: strip)
    }

    /// Whether a touch at (x, y) in the key area's coordinates is the Start capsule's: inside `start`, its tap area
    /// in the bar's coordinates, which reaches into the keys only while capturing (an edge is the capsule's).
    static func keyPointGoesToStart(x: Double, y: Double, barHeight: Double, start: KeyRect?) -> Bool {
        keyPoint(x: x, y: y, barHeight: barHeight, isIn: start)
    }

    /// Whether a point in the key area (at or below its top) is inside `area`, given in the bar's coordinates.
    private static func keyPoint(x: Double, y: Double, barHeight: Double, isIn area: KeyRect?) -> Bool {
        guard y >= 0, let area else { return false }
        return area.distanceSquared(toX: x, y: y + barHeight) == 0
    }

    /// Resolves Apple's exact vertical and horizontal parameters for `width` and `environment`.
    private struct Spec {
        var form: Form
        var topPadding: Double
        var bottomPadding: Double
        var rowHeight: Double
        var rowGap: Double
        var keyGap: Double
        var sideMargin: Double
        var keyAreaHeight: Double { topPadding + 4 * rowHeight + 3 * rowGap + bottomPadding }
    }

    private static func resolveSpec(viewWidth: Double, explicitHeight: Double?, environment env: KeyboardEnvironment) -> Spec {
        let sw = env.screenWidth
        let sh = env.screenHeight
        let hasScreen = sw > 0 && sh > 0
        let shortSide = min(sw, sh)
        let longSide = max(sw, sh)

        // iPhone Duo: distinct outer (466×678) and inner (669×951) display dimensions.
        if hasScreen, env.isPhone {
            let duoInset = max(0, (sw - viewWidth) / 2)
            let appliedInset = duoInset <= 90 ? duoInset : 0
            if sw >= 458 && sw <= 474 && sh >= 670 && sh <= 686 {
                return Spec(form: .duoFoldedPortrait, topPadding: 8, bottomPadding: 7, rowHeight: 45, rowGap: 11,
                            keyGap: 6, sideMargin: max(0, 6.5 - appliedInset))
            }
            if sh >= 458 && sh <= 474 && sw >= 670 && sw <= 686 {
                return Spec(form: .duoFoldedLandscape, topPadding: 5, bottomPadding: 4, rowHeight: 100.0 / 3, rowGap: 9,
                            keyGap: 7, sideMargin: max(0, 80 - appliedInset))
            }
            if sw >= 661 && sw <= 677 && sh >= 943 && sh <= 959 {
                return Spec(form: .duoUnfoldedPortrait, topPadding: 8, bottomPadding: 3, rowHeight: 137.0 / 3, rowGap: 14,
                            keyGap: 9, sideMargin: max(0, 18 - appliedInset))
            }
            if sh >= 661 && sh <= 677 && sw >= 943 && sw <= 959 {
                return Spec(form: .duoUnfoldedLandscape, topPadding: 8, bottomPadding: 4, rowHeight: 116.0 / 3, rowGap: 13,
                            keyGap: 10, sideMargin: max(0, 85 - appliedInset))
            }
        }

        let compact = env.isCompact || (explicitHeight.map { $0 < 190 } ?? false)
        if !env.isPhone {
            // iPad (full-width or floating): keep clean symmetric margins without phone-only host-inset or Duo rules.
            if compact {
                return Spec(form: .landscape, topPadding: 5, bottomPadding: 4, rowHeight: 32, rowGap: 8,
                            keyGap: 6, sideMargin: 6.5)
            }
            return Spec(form: .portrait, topPadding: 8, bottomPadding: 4, rowHeight: 42, rowGap: 12,
                        keyGap: 6, sideMargin: 6.5)
        }

        let isIOS27 = env.osMajorVersion >= 27
        let isHomeButton = hasScreen ? (shortSide <= 375 && longSide <= 667) : env.showsGlobe
        let isMini = !isHomeButton && env.displayScaleRatio < 0.99

        if compact {
            if isHomeButton {
                // Home-button landscape (iPhone SE 2/3, 667×375): iOS does not inset the view; identical on iOS 26/27.
                let margin = hasScreen ? 72.0 : max(4, (viewWidth - 523) / 2)
                return Spec(form: .landscape, topPadding: 5, bottomPadding: 4, rowHeight: 32, rowGap: 8,
                            keyGap: 6, sideMargin: margin)
            }
            let margin: Double
            if hasScreen {
                // Use shortSide/longSide so transient mid-rotation screen swaps never misclassify margin or host inset.
                let targetMargin: Double = shortSide >= 414 ? 121 : 79
                let inset = max(0, (longSide - viewWidth) / 2)
                margin = inset <= 130 ? max(4, targetMargin - inset) : 6.5
            } else if viewWidth <= 740 {
                // Fallback for synthetic/test widths when no UIScreen dimensions are supplied.
                margin = 4
            } else if viewWidth > 980 {
                margin = max(121, (viewWidth - 716) / 2)
            } else {
                margin = viewWidth >= 890 ? 121 : 79
            }
            if isMini {
                return Spec(form: .landscape, topPadding: 5, bottomPadding: isIOS27 ? 2.1 : 4.2,
                            rowHeight: isIOS27 ? 33.8 : 28.8, rowGap: isIOS27 ? 7.8 : 8.0,
                            keyGap: 6, sideMargin: margin)
            }
            return Spec(form: .landscape, topPadding: 5, bottomPadding: isIOS27 ? 2 : 4,
                        rowHeight: isIOS27 ? 32 : 82.0 / 3, rowGap: 8, keyGap: 6, sideMargin: margin)
        }

        // Standard phone portrait (iOS does not horizontally inset standard portrait keyboard views).
        let portraitWidth = hasScreen ? shortSide : viewWidth
        if isHomeButton {
            // Home-button portrait (iPhone SE 2/3, 375×667): identical on iOS 26 and iOS 27.
            return Spec(form: .portrait, topPadding: 8, bottomPadding: 4, rowHeight: 42, rowGap: 12,
                        keyGap: 6, sideMargin: 6.5)
        }
        if isMini {
            return Spec(form: .portrait, topPadding: 8, bottomPadding: isIOS27 ? 0 : 3, rowHeight: 45.5, rowGap: 10.75,
                        keyGap: 6, sideMargin: 6.5)
        }
        if portraitWidth >= 414 {
            return Spec(form: .portrait, topPadding: 8, bottomPadding: isIOS27 ? 7 : 5, rowHeight: 45, rowGap: 11,
                        keyGap: 6, sideMargin: 6.5)
        }
        return Spec(form: .portrait, topPadding: 8, bottomPadding: isIOS27 ? 0 : 3, rowHeight: 43, rowGap: 11,
                    keyGap: 6, sideMargin: 6.5)
    }

    /// Apple-matched key-area height for `width` and `environment`.
    static func keyAreaHeight(width: Double, environment: KeyboardEnvironment = KeyboardEnvironment()) -> Double {
        resolveSpec(viewWidth: width, explicitHeight: nil, environment: environment).keyAreaHeight
    }

    init(width: Double, height: Double, environment: KeyboardEnvironment = KeyboardEnvironment()) {
        let spec = Self.resolveSpec(viewWidth: width, explicitHeight: height, environment: environment)
        self.width = width
        self.height = height
        self.form = spec.form
        self.topPadding = spec.topPadding
        self.bottomPadding = spec.bottomPadding
        self.rowGap = spec.rowGap
        self.keyGap = spec.keyGap
        self.sideMargin = spec.sideMargin
    }

    var rowHeight: Double { max((height - topPadding - bottomPadding - 3 * rowGap) / 4, 1) }
    var letterWidth: Double { max((width - 2 * sideMargin - 9 * keyGap) / 10, 1) }
    /// Top-row horizontal pitch: one letter width plus one key gap (`10 * pitch == bandWidth + keyGap`).
    var pitch: Double { letterWidth + keyGap }

    /// Shift, `#+=` and Delete width (row 2).
    var wideWidth: Double {
        switch form {
        case .portrait: return max(1.25 * pitch - 4, 1)
        case .landscape, .duoFoldedPortrait, .duoFoldedLandscape, .duoUnfoldedPortrait, .duoUnfoldedLandscape:
            return max(1.30 * pitch - keyGap, 1)
        }
    }

    /// Standard Return key width (row 3).
    var returnWidth: Double {
        switch form {
        case .portrait: return max(2.5 * pitch - keyGap, 1)
        case .landscape: return max(2.0 * pitch - keyGap, 1)
        case .duoFoldedPortrait, .duoFoldedLandscape: return max(1.5 * pitch - keyGap, 1)
        case .duoUnfoldedPortrait, .duoUnfoldedLandscape: return max(1.4 * pitch - keyGap, 1)
        }
    }

    /// Width of the left-most layer key (`123` / `ABC`) on row 3.
    func bottomLayerKeyWidth(showsGlobe: Bool, showsEmojiKey: Bool) -> Double {
        switch form {
        case .portrait:
            let units = (showsGlobe || showsEmojiKey) ? 1.25 : 2.5
            return max(units * pitch - keyGap, 1)
        case .landscape:
            let units = (showsGlobe || showsEmojiKey) ? 1.0 : 2.0
            return max(units * pitch - keyGap, 1)
        case .duoFoldedPortrait, .duoFoldedLandscape:
            return max(1.5 * pitch - keyGap, 1)
        case .duoUnfoldedPortrait, .duoUnfoldedLandscape:
            return max(1.4 * pitch - keyGap, 1)
        }
    }

    /// Width of the globe key on row 3 when `showsGlobe` is true.
    var bottomGlobeKeyWidth: Double {
        switch form {
        case .portrait: return max(1.25 * pitch - keyGap, 1)
        case .landscape: return max(1.0 * pitch - keyGap, 1)
        case .duoFoldedPortrait, .duoFoldedLandscape: return max(1.0 * pitch - keyGap, 1)
        case .duoUnfoldedPortrait, .duoUnfoldedLandscape: return max((14.0 / 15.0) * pitch - keyGap, 1)
        }
    }

    func rowY(_ row: Int) -> Double { topPadding + Double(row) * (rowHeight + rowGap) }
}

enum KeyboardLayout {
    static let letterRows = ["qwertyuiop", "asdfghjkl", "zxcvbnm"]
    static let numberRows = ["1234567890", "-/:;()$&@\"", ".,?!'"]
    static let symbolRows = ["[]{}#%^*+=", "_\\|~<>€£¥•", ".,?!'"]

    /// The URL field's key that types a whole domain ending; holding it offers others (`KeyAlternates`).
    static let dotCom = ".com"

    /// Every key of `layer` for a field of kind `field`. The letter, number and symbol rows are the same in every
    /// field; only the bottom row differs (`KeyboardField`). The emoji layer has the bottom row's layer key, the
    /// globe and delete; its grid and jump bar fill the rest (`emojiGridFrame`, `emojiJumpBarFrame`).
    static func keys(for layer: KeyboardLayer, metrics: KeyboardMetrics, showsGlobe: Bool,
                     field: KeyboardField = .standard) -> [PlacedKey] {
        let rows: [String]
        switch layer {
        case .letters: rows = letterRows
        case .numbers: rows = numberRows
        case .symbols: rows = symbolRows
        case .emoji: return emojiKeys(metrics: metrics, showsGlobe: showsGlobe)
        }
        let m = metrics
        var keys: [PlacedKey] = []
        func add(_ action: KeyAction, _ label: String, x: Double, row: Int, width: Double) {
            keys.append(PlacedKey(action: action, frame: KeyRect(x: x, y: m.rowY(row), width: width, height: m.rowHeight),
                                  label: label))
        }
        func addRow(_ characters: String, row: Int, startX: Double, width: Double) {
            for (index, character) in characters.enumerated() {
                add(.character(String(character)), String(character), x: startX + Double(index) * (width + m.keyGap),
                    row: row, width: width)
            }
        }
        func centeredStart(count: Int, width: Double) -> Double {
            (m.width - Double(count) * width - Double(count - 1) * m.keyGap) / 2
        }
        func slotWidth(_ units: Double) -> Double { max(units * m.pitch - m.keyGap, 1) }

        addRow(rows[0], row: 0, startX: m.sideMargin, width: m.letterWidth)
        addRow(rows[1], row: 1, startX: centeredStart(count: rows[1].count, width: m.letterWidth), width: m.letterWidth)

        let deleteX = m.width - m.sideMargin - m.wideWidth
        let zStart = centeredStart(count: letterRows[2].count, width: m.letterWidth)
        let zEnd = m.width - zStart
        if layer == .letters {
            add(.shift, "", x: m.sideMargin, row: 2, width: m.wideWidth)
            addRow(rows[2], row: 2, startX: zStart, width: m.letterWidth)
        } else {
            let toggle: (KeyAction, String) = layer == .numbers ? (.layer(.symbols), "#+=") : (.layer(.numbers), "123")
            add(toggle.0, toggle.1, x: m.sideMargin, row: 2, width: m.wideWidth)
            // Apple's five punctuation keys span the exact z..m interval.
            let count = Double(rows[2].count)
            let width = max((zEnd - zStart - (count - 1) * m.keyGap) / count, 1)
            addRow(rows[2], row: 2, startX: zStart, width: width)
        }
        add(.delete, "", x: deleteX, row: 2, width: m.wideWidth)

        // Row 3: Apple's 10-pitch bottom-row grid.
        var x = m.sideMargin
        let layerKey: (KeyAction, String) = layer == .letters ? (.layer(.numbers), "123") : (.layer(.letters), "ABC")
        let showEmoji = field.showsEmojiKey
        let layerW = m.bottomLayerKeyWidth(showsGlobe: showsGlobe, showsEmojiKey: showEmoji)
        add(layerKey.0, layerKey.1, x: x, row: 3, width: layerW)
        x += layerW + m.keyGap
        if showsGlobe {
            let globeW = m.bottomGlobeKeyWidth
            add(.nextKeyboard, "", x: x, row: 3, width: globeW)
            x += globeW + m.keyGap
        }
        if showEmoji {
            let emojiW: Double
            switch m.form {
            case .portrait:
                emojiW = showsGlobe ? slotWidth(1.0) : layerW
            case .landscape:
                emojiW = showsGlobe ? slotWidth(0.8) : layerW
            case .duoFoldedPortrait, .duoFoldedLandscape:
                emojiW = slotWidth(1.0)
            case .duoUnfoldedPortrait, .duoUnfoldedLandscape:
                emojiW = slotWidth(14.0 / 15.0)
            }
            add(.layer(.emoji), "", x: x, row: 3, width: emojiW)
            x += emojiW + m.keyGap
        }

        // Return width and field keys (on the letters layer only).
        let returnW: Double
        if layer == .letters, field == .webSearch {
            switch m.form {
            case .portrait: returnW = slotWidth(1.75)
            case .landscape: returnW = slotWidth(1.4)
            case .duoFoldedPortrait, .duoFoldedLandscape, .duoUnfoldedPortrait, .duoUnfoldedLandscape:
                returnW = m.returnWidth
            }
        } else {
            returnW = m.returnWidth
        }
        let returnX = m.width - m.sideMargin - returnW
        let end = returnX - m.keyGap

        let fieldKeys: [(text: String, width: Double)]
        switch (layer, field) {
        case (.letters, .email):
            let w: Double
            switch m.form {
            case .portrait: w = slotWidth(1.25)
            case .landscape, .duoFoldedPortrait, .duoFoldedLandscape: w = slotWidth(1.0)
            case .duoUnfoldedPortrait, .duoUnfoldedLandscape: w = slotWidth(14.0 / 15.0)
            }
            fieldKeys = [("@", w), (".", w)]
        case (.letters, .webSearch):
            let w: Double
            switch m.form {
            case .portrait, .duoFoldedPortrait, .duoFoldedLandscape: w = slotWidth(1.0)
            case .landscape: w = slotWidth(0.8)
            case .duoUnfoldedPortrait, .duoUnfoldedLandscape: w = slotWidth(14.0 / 15.0)
            }
            fieldKeys = [(".", w)]
        case (.letters, .url):
            fieldKeys = [(".", 0), ("/", 0), (dotCom, 0)]
        default:
            fieldKeys = []
        }

        if layer == .letters, field == .url {
            // No space bar, as on Apple's URL keyboard: the three domain keys share its room equally.
            let count = Double(fieldKeys.count)
            let width = max((end - x - (count - 1) * m.keyGap) / count, 1)
            for (index, item) in fieldKeys.enumerated() {
                add(.character(item.text), item.text, x: x + Double(index) * (width + m.keyGap), row: 3, width: width)
            }
        } else {
            let fieldTotal = fieldKeys.reduce(0.0) { $0 + $1.width + m.keyGap }
            add(.space, "space", x: x, row: 3, width: max(end - fieldTotal - x, 1))
            var fx = end - fieldTotal + m.keyGap
            for item in fieldKeys {
                add(.character(item.text), item.text, x: fx, row: 3, width: item.width)
                fx += item.width + m.keyGap
            }
        }
        add(.returnKey, "", x: returnX, row: 3, width: returnW)
        return keys
    }

    /// The emoji panel's keys: the layer key back to letters ("ABC") and the globe at the left of the bottom row and
    /// delete at its right, where they are on the letters layer.
    private static func emojiKeys(metrics m: KeyboardMetrics, showsGlobe: Bool) -> [PlacedKey] {
        func key(_ action: KeyAction, _ label: String, x: Double, width: Double) -> PlacedKey {
            PlacedKey(action: action, frame: KeyRect(x: x, y: m.rowY(3), width: width, height: m.rowHeight), label: label)
        }
        let layerW = m.bottomLayerKeyWidth(showsGlobe: showsGlobe, showsEmojiKey: true)
        var keys = [key(.layer(.letters), "ABC", x: m.sideMargin, width: layerW)]
        if showsGlobe {
            keys.append(key(.nextKeyboard, "", x: m.sideMargin + layerW + m.keyGap, width: m.bottomGlobeKeyWidth))
        }
        keys.append(key(.delete, "", x: m.width - m.sideMargin - m.wideWidth, width: m.wideWidth))
        return keys
    }

    /// The emoji panel's scrolling grid: the whole key area above the bottom row, to half the row gap above it.
    static func emojiGridFrame(metrics m: KeyboardMetrics) -> KeyRect {
        KeyRect(x: 0, y: 0, width: m.width, height: m.rowY(3) - m.rowGap / 2)
    }

    /// The emoji panel's category jump bar: between its left keys and delete, from the grid down to the bottom, so
    /// no point of the panel goes to a key far from it.
    static func emojiJumpBarFrame(metrics m: KeyboardMetrics, showsGlobe: Bool) -> KeyRect {
        let layerW = m.bottomLayerKeyWidth(showsGlobe: showsGlobe, showsEmojiKey: true)
        let left = m.sideMargin + layerW + m.keyGap + (showsGlobe ? m.bottomGlobeKeyWidth + m.keyGap : 0)
        let right = m.width - m.sideMargin - m.wideWidth - m.keyGap
        let top = emojiGridFrame(metrics: m).maxY
        return KeyRect(x: left, y: top, width: max(right - left, 0), height: m.height - top)
    }

    /// The distance between neighbouring top-row letter (a–z) centres, or nil without two of them: on the letters
    /// layer, a letter width plus a key gap; the other layers have no letters.
    static func letterPitch(in keys: [PlacedKey]) -> Double? {
        let letters = keys.filter { $0.action.letterIndex != nil }
        guard let top = letters.map(\.frame.y).min() else { return nil }
        let centres = letters.filter { $0.frame.y == top }.map(\.frame.midX).sorted()
        guard centres.count >= 2, let first = centres.first, let last = centres.last, last > first else { return nil }
        return (last - first) / Double(centres.count - 1)
    }

    /// A point outside the space bar counts as this much farther from it (points): the biggest key gets the
    /// least of the gaps around it (ARCHITECTURE.md, "Reach and touch regions", A stricter space bar).
    static let spaceMissPenalty: Double = 8
    /// The delete key's frame reaches this much further left, towards M, for the nearest key (points)
    /// (ARCHITECTURE.md, "Reach and touch regions", A wider delete key).
    static let deleteReachLeft: Double = 8

    /// The key under a touch, or the nearest one, so gaps between keys are never dead. Distances are to the
    /// frame (the delete key's reaching `deleteReachLeft` further left), the space bar's plus
    /// `spaceMissPenalty` outside it; ties go to the nearer center, then the earlier key.
    static func nearestKey(toX x: Double, y: Double, in keys: [PlacedKey]) -> Int? {
        var best: (index: Int, distance: Double, center: Double)?
        for (index, key) in keys.enumerated() {
            var frame = key.frame
            if key.action == .delete {
                frame.x -= deleteReachLeft
                frame.width += deleteReachLeft
            }
            var distance = frame.distanceSquared(toX: x, y: y)
            if key.action == .space, distance > 0 {
                let penalized = distance.squareRoot() + spaceMissPenalty
                distance = penalized * penalized
            }
            let dx = key.frame.midX - x, dy = key.frame.midY - y
            let center = dx * dx + dy * dy
            if let current = best, distance > current.distance || (distance == current.distance && center >= current.center) {
                continue
            }
            best = (index, distance, center)
        }
        return best?.index
    }
}
