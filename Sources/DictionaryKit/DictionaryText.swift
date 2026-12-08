import Foundation

// DESIGN refers to docs/dictionary/DESIGN.md; pins to docs/dictionary/DESIGN-pins.md.

/// Text units shared by every dictionary algorithm (DESIGN §1.0). Characters are Unicode scalars, and strings are
/// compared by exact scalar sequence: Swift's `String ==` treats canonically equivalent text as equal, which the
/// tokenizer and the Linux implementation do not.
enum DictionaryText {
    static func scalars(_ text: String) -> [Unicode.Scalar] { Array(text.unicodeScalars) }

    static func string<S: Sequence>(_ scalars: S) -> String where S.Element == Unicode.Scalar {
        var view = String.UnicodeScalarView()
        view.append(contentsOf: scalars)
        return String(view)
    }

    static func same(_ lhs: String, _ rhs: String) -> Bool {
        lhs.unicodeScalars.elementsEqual(rhs.unicodeScalars)
    }

    /// Each scalar through its full lowercase mapping.
    static func fold<S: Sequence>(_ scalars: S) -> [Unicode.Scalar] where S.Element == Unicode.Scalar {
        var result: [Unicode.Scalar] = []
        result.reserveCapacity(scalars.underestimatedCount)
        for scalar in scalars { appendFold(of: scalar, to: &result) }
        return result
    }

    static func fold(_ text: String) -> [Unicode.Scalar] {
        var result: [Unicode.Scalar] = []
        result.reserveCapacity(text.utf8.count)
        for scalar in text.unicodeScalars { appendFold(of: scalar, to: &result) }
        return result
    }

    /// Appends `scalar`'s full lowercase mapping, without making an array for it.
    @inline(__always)
    static func appendFold(of scalar: Unicode.Scalar, to result: inout [Unicode.Scalar]) {
        if scalar.isASCII {
            let value = scalar.value
            result.append((0x41...0x5A).contains(value) ? Unicode.Scalar(UInt8(value + 0x20)) : scalar)
        } else {
            for folded in scalar.properties.lowercaseMapping.unicodeScalars { result.append(folded) }
        }
    }

    static func isAlreadyFolded(_ scalars: [Unicode.Scalar]) -> Bool {
        for scalar in scalars {
            if scalar.isASCII {
                if (0x41...0x5A).contains(scalar.value) { return false }
            } else {
                var iterator = scalar.properties.lowercaseMapping.unicodeScalars.makeIterator()
                guard iterator.next() == scalar, iterator.next() == nil else { return false }
            }
        }
        return true
    }

    static func fold(_ scalar: Unicode.Scalar) -> [Unicode.Scalar] {
        // ASCII fast path; identical to the full mapping.
        if scalar.isASCII {
            let value = scalar.value
            return [(0x41...0x5A).contains(value) ? Unicode.Scalar(UInt8(value + 0x20)) : scalar]
        }
        return Array(scalar.properties.lowercaseMapping.unicodeScalars)
    }

    /// The first scalar through its full uppercase mapping; the rest unchanged.
    static func upper1<S: Collection>(_ scalars: S) -> [Unicode.Scalar] where S.Element == Unicode.Scalar {
        guard let first = scalars.first else { return [] }
        return Array(first.properties.uppercaseMapping.unicodeScalars) + scalars.dropFirst()
    }

    static func isWhitespace(_ scalar: Unicode.Scalar) -> Bool { scalar.properties.isWhitespace }

    static func isLetter(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.properties.generalCategory {
        case .uppercaseLetter, .lowercaseLetter, .titlecaseLetter, .modifierLetter, .otherLetter: return true
        default: return false
        }
    }

    /// Letters, marks, decimal digits and connector punctuation.
    static func isWordCharacter(_ scalar: Unicode.Scalar) -> Bool {
        // ASCII fast path; identical to the categories below: letters, digits and "_".
        if scalar.isASCII {
            let value = scalar.value
            return (0x61...0x7A).contains(value) || (0x41...0x5A).contains(value) || (0x30...0x39).contains(value)
                || value == 0x5F
        }
        if isLetter(scalar) { return true }
        switch scalar.properties.generalCategory {
        case .nonspacingMark, .spacingMark, .enclosingMark, .decimalNumber, .connectorPunctuation: return true
        default: return false
        }
    }

    /// The Unicode `Uppercase` property (pin P5).
    static func isUppercase(_ scalar: Unicode.Scalar) -> Bool { scalar.properties.isUppercase }

    static func isControl(_ scalar: Unicode.Scalar) -> Bool { scalar.properties.generalCategory == .control }

    static let edgePunctuation: Set<Unicode.Scalar> = Set(".,;:!?\"'“”‘’()[]{}…—–«»".unicodeScalars)

    static func isEdgePunctuation(_ scalar: Unicode.Scalar) -> Bool { edgePunctuation.contains(scalar) }

    /// Words split on any `White_Space` scalar; empty pieces are dropped.
    static func words<S: Sequence>(_ scalars: S) -> [[Unicode.Scalar]] where S.Element == Unicode.Scalar {
        var words: [[Unicode.Scalar]] = []
        var current: [Unicode.Scalar] = []
        for scalar in scalars {
            if isWhitespace(scalar) {
                if !current.isEmpty { words.append(current); current = [] }
            } else {
                current.append(scalar)
            }
        }
        if !current.isEmpty { words.append(current) }
        return words
    }

    static func stripEdgePunctuation<C: BidirectionalCollection>(_ scalars: C) -> [Unicode.Scalar]
    where C.Element == Unicode.Scalar {
        var start = scalars.startIndex, end = scalars.endIndex
        while start < end, isEdgePunctuation(scalars[start]) { start = scalars.index(after: start) }
        while end > start, isEdgePunctuation(scalars[scalars.index(before: end)]) { end = scalars.index(before: end) }
        return Array(scalars[start..<end])
    }

    /// `fold(w)` with leading and trailing edge punctuation removed.
    static func norm<C: BidirectionalCollection>(_ word: C) -> [Unicode.Scalar] where C.Element == Unicode.Scalar {
        stripEdgePunctuation(fold(word))
    }
}

/// The identity of a dictionary entry: its text folded to lower case, compared and hashed by Unicode scalars, so
/// "NixOS" and "nixos" are the same entry while canonically equivalent spellings are not (DESIGN §1.1). The ignore
/// list and per-app limits are keyed by it too.
public struct DictionaryKey: Hashable, Sendable {
    let scalars: [Unicode.Scalar]

    /// The key of an entry's text.
    public init(_ text: String) { scalars = DictionaryText.fold(text) }

    init(folded scalars: [Unicode.Scalar]) { self.scalars = scalars }

    /// The folded text, as the dictionary file stores it.
    public var text: String { DictionaryText.string(scalars) }

    static let maxScalars = 300
    static let maxWords = 8

    /// Pin P6, checked on load and before saving: non-empty, at most 300 scalars and 8 space-separated words, no
    /// control scalars, and already folded. Folding a valid 100-scalar surface can lengthen it, so the limit is not
    /// §1.1's.
    public var isValid: Bool {
        guard !scalars.isEmpty, scalars.count <= Self.maxScalars else { return false }
        var spaces = 0
        for scalar in scalars {
            if scalar == " " {
                spaces += 1
                if spaces >= Self.maxWords { return false }
            } else if DictionaryText.isControl(scalar) {
                return false
            }
        }
        return DictionaryText.isAlreadyFolded(scalars)
    }
}
