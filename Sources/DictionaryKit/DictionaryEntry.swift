import Foundation

// DESIGN refers to docs/dictionary/DESIGN.md; pins to docs/dictionary/DESIGN-pins.md.

/// A word or phrase the recognizer is biased towards, and how strongly (DESIGN §1.1). Entries are made by
/// validation, so `text` is always stored normalized.
public struct DictionaryEntry: Equatable, Sendable {
    public var text: String {
        didSet { key = DictionaryKey(text) }
    }
    /// A multiplier between 0.25 and 8; 1 is the default.
    public var strength: Float
    /// The entry's identity: two entries with the same key are the same entry.
    public private(set) var key: DictionaryKey
    /// The wrong forms the recognizer writes for it, normalized, in the user's order (DESIGN §3.7). Empty for most
    /// entries, and always on iOS and Linux.
    public var soundsLike: [String]

    public init(text: String, strength: Float, soundsLike: [String] = []) {
        self.text = text
        self.strength = strength
        self.key = DictionaryKey(text)
        self.soundsLike = soundsLike
    }

    // Scalar equality: canonically equivalent spellings are different entries.
    public static func == (lhs: DictionaryEntry, rhs: DictionaryEntry) -> Bool {
        DictionaryText.same(lhs.text, rhs.text) && lhs.strength.bitPattern == rhs.strength.bitPattern
            && lhs.soundsLike.count == rhs.soundsLike.count
            && zip(lhs.soundsLike, rhs.soundsLike).allSatisfy { DictionaryText.same($0, $1) }
    }
}

/// Why a word cannot be an entry. The first rule that fails wins, in the order DESIGN §1.1 lists them.
public enum DictionaryEntryError: String, Error, Equatable, Sendable {
    // Raw values are the shared vector names (DESIGN §1.7).
    case empty
    case tooManyWords = "too-many-words"
    case tooLong = "too-long"
    case noLetter = "no-letter"
    case unencodable
    case invalidStrength = "bad-strength"

    /// A message for the person editing the dictionary. It never quotes what they typed.
    public var message: String {
        switch self {
        case .empty: return String(localized: "Enter a word or phrase.")
        case .tooManyWords: return String(localized: "Use at most \(DictionaryValidation.maxWords) words.")
        case .tooLong: return String(localized: "Use at most \(DictionaryValidation.maxScalars) characters.")
        case .noLetter: return String(localized: "Include at least one letter.")
        case .unencodable: return String(localized: "This text contains characters the speech model can’t produce.")
        case .invalidStrength: return String(localized: "Choose a strength between ×0.25 and ×8.")
        }
    }
}

/// The limits on entries and the one validation every entry passes (DESIGN §1.1).
public enum DictionaryValidation {
    public static let maxWords = 8
    public static let maxScalars = 100
    public static let minStrength: Float = 0.25
    public static let maxStrength: Float = 8
    public static let defaultStrength: Float = 1
    /// Entries in the whole dictionary, whatever their apps.
    public static let capacity = 1000
    public static let ignoreCapacity = 1000
    /// The strengths offered in Settings.
    public static let presets: [Float] = [0.5, 1, 1.41, 2, 2.83, 4, 5.66, 8]

    /// Trims whitespace and collapses internal runs to one ASCII space.
    public static func normalize(_ text: String) -> String {
        DictionaryText.words(text.unicodeScalars).map { DictionaryText.string($0) }.joined(separator: " ")
    }

    public static func isValidStrength(_ strength: Float) -> Bool {
        strength.isFinite && strength >= minStrength && strength <= maxStrength
    }

    /// The entry `text` makes at `strength`, or the first rule it breaks. Without a vocabulary (no model) the
    /// encodability check is skipped; building the bias graph skips any unencodable surface anyway.
    public static func validate(text: String, strength: Float,
                                encoder: BPEEncoder?) -> Result<DictionaryEntry, DictionaryEntryError> {
        let words = DictionaryText.words(text.unicodeScalars)
        guard !words.isEmpty else { return .failure(.empty) }
        guard words.count <= maxWords else { return .failure(.tooManyWords) }
        let normalized = words.map { DictionaryText.string($0) }.joined(separator: " ")
        guard normalized.unicodeScalars.count <= maxScalars else { return .failure(.tooLong) }
        guard normalized.unicodeScalars.contains(where: DictionaryText.isLetter) else { return .failure(.noLetter) }
        // A control scalar is never a vocabulary piece, so it is unencodable even when no vocabulary is loaded (and
        // could never form a valid key, pin P6).
        if normalized.unicodeScalars.contains(where: DictionaryText.isControl) { return .failure(.unencodable) }
        if let encoder, !encoder.encodesWithoutUnknown(normalized) { return .failure(.unencodable) }
        guard isValidStrength(strength) else { return .failure(.invalidStrength) }
        return .success(DictionaryEntry(text: normalized, strength: strength))
    }

    /// A short label for a strength, such as "×1.41".
    public static func label(_ strength: Float) -> String {
        var text = String(format: "%.2f", Double(strength))
        while text.hasSuffix("0") { text.removeLast() }
        if text.hasSuffix(".") { text.removeLast() }
        return "×" + text
    }
}

enum DictionaryMutationError: Error, Equatable {
    case full
    /// The identity or ignore key fails pin P6; nothing is changed.
    case invalidKey
    /// A spelling is another entry's key or spelling (DESIGN §3.7).
    case spellingTaken
    /// The entry's key is another entry's spelling.
    case spellingOfAnotherWord
}

/// Entries and the ignore list, with the rules of DESIGN §1.1. Changes are made by the dictionary's editor, which
/// validates them first.
public struct CustomDictionary: Equatable, Sendable {
    /// In the order they were added.
    public private(set) var entries: [DictionaryEntry] = []
    /// Keys never offered as suggestions, in the order they were ignored.
    public private(set) var ignore: [DictionaryKey] = []

    private var entryIndices: [DictionaryKey: Int] = [:]
    private var ignoredKeys: Set<DictionaryKey> = []
    /// The entry each spelling's key belongs to (DESIGN §3.7).
    private var spellingOwners: [DictionaryKey: DictionaryKey] = [:]

    public init() {}

    /// The dictionary that holds exactly `entries` and `ignore`, in that order, as a store rebuilds it from what it
    /// saved. Nil when it could not have been saved that way: an entry or a key that repeats, one whose key is not
    /// valid (pin P6), or more than the dictionary holds. Entries are taken as they are given, so a store validates
    /// each one first (`DictionaryValidation.validate`), as it validates a new one.
    public init?(entries: [DictionaryEntry], ignore: [DictionaryKey]) {
        guard entries.count <= DictionaryValidation.capacity,
              ignore.count <= DictionaryValidation.ignoreCapacity else {
            return nil
        }
        self.entries.reserveCapacity(entries.count)
        entryIndices.reserveCapacity(entries.count)
        self.ignore.reserveCapacity(ignore.count)
        ignoredKeys.reserveCapacity(ignore.count)
        for entry in entries {
            guard !contains(entry.key), upsert(entry) == nil else { return nil }
        }
        for key in ignore {
            guard !isIgnored(key), addIgnore(key) == nil else { return nil }
        }
    }

    public static func == (lhs: CustomDictionary, rhs: CustomDictionary) -> Bool {
        lhs.entries == rhs.entries && lhs.ignore == rhs.ignore
    }

    public func contains(_ key: DictionaryKey) -> Bool { entryIndices[key] != nil }

    func entry(for key: DictionaryKey) -> DictionaryEntry? { entryIndices[key].map { entries[$0] } }

    public func isIgnored(_ key: DictionaryKey) -> Bool { ignoredKeys.contains(key) }

    /// Every entry's spellings' keys (DESIGN §3.7).
    public var spellingKeys: Set<DictionaryKey> { Set(spellingOwners.keys) }

    /// Adds, or replaces the entry with the same identity key. A key is one entry's or one spelling's, never both and
    /// never two (DESIGN §3.7); the entry's spellings are otherwise taken as validated.
    mutating func upsert(_ entry: DictionaryEntry) -> DictionaryMutationError? {
        let key = entry.key
        guard key.isValid else { return .invalidKey }
        if let owner = spellingOwners[key], owner != key { return .spellingOfAnotherWord }
        let spellings = entry.soundsLike.map { DictionaryKey($0) }
        guard Set(spellings).count == spellings.count else { return .spellingTaken }
        for spelling in spellings {
            if spelling == key || entryIndices[spelling] != nil { return .spellingTaken }
            if let owner = spellingOwners[spelling], owner != key { return .spellingTaken }
        }
        if let index = entryIndices[key] {
            forgetSpellings(of: entries[index])
            entries[index] = entry
        } else {
            guard entries.count < DictionaryValidation.capacity else { return .full }
            entryIndices[key] = entries.count
            entries.append(entry)
        }
        for spelling in spellings { spellingOwners[spelling] = key }
        return nil
    }

    @discardableResult
    mutating func remove(_ key: DictionaryKey) -> Bool {
        guard let index = entryIndices.removeValue(forKey: key) else { return false }
        forgetSpellings(of: entries[index])
        entries.remove(at: index)
        for i in index..<entries.count {
            entryIndices[entries[i].key] = i
        }
        return true
    }

    private mutating func forgetSpellings(of entry: DictionaryEntry) {
        for spelling in entry.soundsLike { spellingOwners[DictionaryKey(spelling)] = nil }
    }

    mutating func addIgnore(_ key: DictionaryKey) -> DictionaryMutationError? {
        guard key.isValid else { return .invalidKey }
        guard !ignoredKeys.contains(key) else { return nil }
        guard ignore.count < DictionaryValidation.ignoreCapacity else { return .full }
        ignoredKeys.insert(key)
        ignore.append(key)
        return nil
    }

    @discardableResult
    mutating func removeIgnore(_ key: DictionaryKey) -> Bool {
        guard ignoredKeys.remove(key) != nil else { return false }
        if let index = ignore.firstIndex(of: key) {
            ignore.remove(at: index)
        }
        return true
    }
}
