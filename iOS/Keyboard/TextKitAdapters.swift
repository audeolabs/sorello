import UIKit

/// `LineLayout` with TextKit 1: the snapshot laid out in the body font at the width of the field
/// profile in use (`FieldLayoutParameters`), with no line-fragment padding. The host's real font and
/// width are unknown to a keyboard, so soft wraps are an estimate; hard line breaks are exact. Holds
/// the snapshot only while a gesture runs, and drops it as soon as the session forgets its context.
final class TextKitLineLayout: LineLayout {
    private struct LineMetrics {
        /// Caret x position for every UTF-16 offset in `line.lowerBound ... line.upperBound` (index `offset - line.lowerBound`).
        let xs: [Double]
        /// True when `xs` is non-decreasing (standard LTR lines, including lines ending in `\n` or containing
        /// surrogate pairs), enabling O(log N) binary search.
        let isNonDecreasing: Bool
    }

    @MainActor private static var linePitchCache: [UIFont: Double] = [:]

    private let font: UIFont
    private let storage = NSTextStorage()
    private let manager = NSLayoutManager()
    private let container: NSTextContainer
    private var laidOutText: String?
    private var laidOutLength = 0
    private var lineCache: [Range<Int>: LineMetrics] = [:]

    init(width: CGFloat, font: UIFont, lineFragmentPadding: CGFloat = 0) {
        self.font = font
        container = NSTextContainer(size: CGSize(width: max(width, 40), height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = lineFragmentPadding
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
    }

    /// The line advance this layout uses: measured between two laid-out lines (TextKit adds the
    /// font's leading to its line height), else line height plus leading. Cached by font across gestures.
    @MainActor var linePitch: Double {
        if let cached = Self.linePitchCache[font] { return cached }
        let probe = NSTextStorage(string: "X\nX", attributes: [.font: font])
        let manager = NSLayoutManager()
        let container = NSTextContainer(size: CGSize(width: 1_000, height: CGFloat.greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        manager.addTextContainer(container)
        probe.addLayoutManager(manager)
        manager.ensureLayout(for: container)
        var tops: [CGFloat] = []
        let glyphs = NSRange(location: 0, length: manager.numberOfGlyphs)
        manager.enumerateLineFragments(forGlyphRange: glyphs) { rect, _, _, _, _ in tops.append(rect.minY) }
        let pitch = tops.count >= 2 && tops[1] > tops[0]
            ? Double(tops[1] - tops[0])
            : FieldLayoutParameters.linePitch(lineHeight: Double(font.lineHeight), leading: Double(font.leading))
        if Self.linePitchCache.count >= 16 { Self.linePitchCache.removeAll(keepingCapacity: true) }
        Self.linePitchCache[font] = pitch
        return pitch
    }

    func lines(in text: String) -> [Range<Int>] {
        layOut(text)
        var lines: [Range<Int>] = []
        let glyphs = NSRange(location: 0, length: manager.numberOfGlyphs)
        manager.enumerateLineFragments(forGlyphRange: glyphs) { [manager] _, _, _, glyphRange, _ in
            let characters = manager.characterRange(forGlyphRange: glyphRange, actualGlyphRange: nil)
            lines.append(characters.location ..< characters.location + characters.length)
        }
        let length = laidOutLength
        if lines.isEmpty { return [0 ..< length] }
        // The caret after a final line break sits on a line TextKit draws as the extra fragment.
        if text.last?.isNewline == true { lines.append(length ..< length) }
        return lines
    }

    func x(atUTF16 offset: Int, line: Range<Int>, in text: String) -> Double {
        layOut(text)
        let metrics = lineMetrics(for: line)
        let local = offset - line.lowerBound
        if local <= 0 || line.lowerBound >= laidOutLength { return 0 }
        if local >= metrics.xs.count { return metrics.xs.last ?? 0 }
        return metrics.xs[local]
    }

    func nearestOffsetIndex(toX x: Double, offsets: ArraySlice<Int>, skipping: Int?, line: Range<Int>, in text: String) -> Int? {
        layOut(text)
        let metrics = lineMetrics(for: line)
        let base = line.lowerBound
        let xs = metrics.xs
        @inline(__always)
        func xAt(_ offset: Int) -> Double {
            let local = offset - base
            if local <= 0 || base >= laidOutLength { return 0 }
            if local >= xs.count { return xs.last ?? 0 }
            return xs[local]
        }
        if metrics.isNonDecreasing, !x.isNaN {
            var lo = offsets.startIndex, hi = offsets.endIndex
            while lo < hi {
                let mid = (lo + hi) / 2
                if xAt(offsets[mid]) < x { lo = mid + 1 } else { hi = mid }
            }
            var left = lo - 1
            while left >= offsets.startIndex, left == skipping { left -= 1 }
            if left >= offsets.startIndex {
                // Match linear scan's first-index tie-breaking when adjacent offsets share an x position.
                let leftX = xAt(offsets[left])
                var probe = left - 1
                while probe >= offsets.startIndex {
                    if xAt(offsets[probe]) < leftX { break }
                    if probe != skipping { left = probe }
                    probe -= 1
                }
            }
            var right = lo
            while right < offsets.endIndex, right == skipping { right += 1 }
            if left >= offsets.startIndex, right < offsets.endIndex {
                let dLeft = abs(xAt(offsets[left]) - x)
                let dRight = abs(xAt(offsets[right]) - x)
                return dLeft <= dRight ? left : right
            }
            if left >= offsets.startIndex { return left }
            if right < offsets.endIndex { return right }
            return nil
        }
        var best: (index: Int, distance: Double)?
        for index in offsets.indices {
            if index == skipping { continue }
            let distance = abs(xAt(offsets[index]) - x)
            if best.map({ distance < $0.distance }) ?? true { best = (index, distance) }
        }
        return best?.index
    }

    /// Drops the laid-out copy of the snapshot (the storage and every per-line cache) at once.
    func forget() {
        laidOutText = nil
        laidOutLength = 0
        lineCache.removeAll()
        storage.setAttributedString(NSAttributedString())
    }

    private func lineMetrics(for line: Range<Int>) -> LineMetrics {
        if let cached = lineCache[line] { return cached }
        let length = laidOutLength
        guard line.lowerBound < length else {
            let empty = LineMetrics(xs: [0], isNonDecreasing: true)
            lineCache[line] = empty
            return empty
        }
        let upper = min(line.upperBound, length)
        let count = upper - line.lowerBound + 1
        var xs = [Double](repeating: 0, count: count)
        var isNonDecreasing = true
        for local in 1 ..< count {
            let offset = line.lowerBound + local
            let value: Double
            if offset >= length || offset >= line.upperBound {
                let glyph = manager.glyphIndexForCharacter(at: max(min(offset, length) - 1, 0))
                let used = manager.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil)
                let fragment = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
                value = Double(used.maxX - fragment.minX)
            } else {
                let glyph = manager.glyphIndexForCharacter(at: offset)
                value = Double(manager.location(forGlyphAt: glyph).x)
            }
            xs[local] = value
            if !(value >= xs[local - 1]) { isNonDecreasing = false }
        }
        let metrics = LineMetrics(xs: xs, isNonDecreasing: isNonDecreasing)
        lineCache[line] = metrics
        return metrics
    }

    private func layOut(_ text: String) {
        guard text != laidOutText else { return }
        laidOutText = text
        laidOutLength = text.utf16.count
        lineCache.removeAll(keepingCapacity: true)
        storage.setAttributedString(NSAttributedString(string: text, attributes: [.font: font]))
        manager.ensureLayout(for: container)
    }
}

extension FieldTraits {
    /// The traits the field reports through the proxy. Content-free by construction: enum raw values,
    /// flags, and one of Apple's content type constants (any other value reads as "custom").
    @MainActor
    init(proxy: UITextDocumentProxy) {
        self.init()
        keyboardType = proxy.keyboardType?.rawValue ?? -1
        returnKeyType = proxy.returnKeyType?.rawValue ?? -1
        autocapitalization = proxy.autocapitalizationType?.rawValue ?? -1
        autocorrection = proxy.autocorrectionType?.rawValue ?? -1
        spellChecking = proxy.spellCheckingType?.rawValue ?? -1
        smartQuotes = proxy.smartQuotesType?.rawValue ?? -1
        smartDashes = proxy.smartDashesType?.rawValue ?? -1
        smartInsertDelete = proxy.smartInsertDeleteType?.rawValue ?? -1
        keyboardAppearance = proxy.keyboardAppearance?.rawValue ?? -1
        inlinePrediction = proxy.inlinePredictionType?.rawValue ?? -1
        mathExpressionCompletion = proxy.mathExpressionCompletionType?.rawValue ?? -1
        writingToolsBehavior = proxy.writingToolsBehavior?.rawValue ?? -1
        enablesReturnKeyAutomatically = proxy.enablesReturnKeyAutomatically ?? false
        isSecureTextEntry = proxy.isSecureTextEntry ?? false
        textContentType = Self.contentTypeLabel(proxy.textContentType?.rawValue, known: Self.appleContentTypes)
    }

    /// Apple's `UITextContentType` constants, by raw value. An app may set any string as a content type,
    /// so nothing else is ever encoded, hashed or shown.
    static let appleContentTypes: Set<String> = {
        let types: [UITextContentType] = [
            .name, .namePrefix, .givenName, .middleName, .familyName, .nameSuffix, .nickname, .jobTitle,
            .organizationName, .location, .fullStreetAddress, .streetAddressLine1, .streetAddressLine2,
            .addressCity, .addressState, .addressCityAndState, .sublocality, .countryName, .postalCode,
            .telephoneNumber, .emailAddress, .URL, .creditCardNumber, .username, .password, .newPassword,
            .oneTimeCode, .shipmentTrackingNumber, .flightNumber, .dateTime, .birthdate, .birthdateDay,
            .birthdateMonth, .birthdateYear, .creditCardSecurityCode, .creditCardName, .creditCardGivenName,
            .creditCardMiddleName, .creditCardFamilyName, .creditCardExpiration, .creditCardExpirationMonth,
            .creditCardExpirationYear, .creditCardType, .cellularEID, .cellularIMEI,
        ]
        return Set(types.map(\.rawValue))
    }()
}
