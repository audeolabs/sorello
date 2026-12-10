import Foundation

// DESIGN refers to docs/dictionary/DESIGN.md; pins to docs/dictionary/DESIGN-pins.md.

/// Why an entry's spellings cannot be saved (DESIGN §3.7). Messages never quote a spelling.
public enum SoundsLikeError: Error, Equatable, Sendable {
    /// A spelling breaks one of §1.1's rules for text.
    case invalid(DictionaryEntryError)
    /// Settings separates spellings with commas, so a spelling cannot hold one.
    case comma
    /// A spelling is the entry's own word.
    case sameAsWord
    /// More than `SoundsLike.maxSpellings`.
    case tooMany
    /// A spelling is another entry's word or one of its spellings.
    case taken

    public var message: String {
        switch self {
        case .invalid(.empty): return String(localized: "A spelling can’t be empty.")
        case .invalid(.tooManyWords):
            return String(localized: "Use at most \(DictionaryValidation.maxWords) words in each spelling.")
        case .invalid(.tooLong):
            return String(localized: "Use at most \(DictionaryValidation.maxScalars) characters in each spelling.")
        case .invalid(.noLetter): return String(localized: "Include a letter in each spelling.")
        case .invalid(.unencodable):
            return String(localized: "A spelling contains characters the speech model can’t produce.")
        // Spellings have no strength of their own.
        case .invalid(.invalidStrength): return DictionaryEntryError.invalidStrength.message
        case .comma: return String(localized: "A spelling can’t contain a comma.")
        case .sameAsWord: return String(localized: "A spelling can’t be the word itself.")
        case .tooMany: return String(localized: "Use at most \(SoundsLike.maxSpellings) spellings.")
        case .taken: return String(localized: "A spelling is already another word or one of its spellings.")
        }
    }
}

/// An entry's sounds-like spellings: the wrong forms the recognizer writes for it (DESIGN §3.7). They are boosted with
/// the entry, and a spelling written in a transcript is replaced by the entry.
public enum SoundsLike {
    /// The most spellings an entry has.
    public static let maxSpellings = 4

    /// The spellings typed into Settings' "Sounds like" field: split at commas, trimmed, empty pieces dropped. Each is
    /// normalized when it is validated.
    public static func parse(_ field: String) -> [String] {
        field.split(separator: ",", omittingEmptySubsequences: true)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !DictionaryText.words($0.unicodeScalars).isEmpty }
    }

    /// The spellings `spellings` makes for the entry `word`, normalized and in order, a repeat by key kept once; or the
    /// first rule one breaks. Without a vocabulary the encodability check is skipped, as for entries. Whether another
    /// entry has a spelling's key is the dictionary's to check.
    public static func validate(_ spellings: [String], word: String,
                                encoder: BPEEncoder?) -> Result<[String], SoundsLikeError> {
        let wordKey = DictionaryKey(DictionaryValidation.normalize(word))
        var result: [String] = []
        var keys: Set<DictionaryKey> = []
        for spelling in spellings {
            if spelling.unicodeScalars.contains(",") { return .failure(.comma) }
            switch DictionaryValidation.validate(text: spelling, strength: DictionaryValidation.defaultStrength,
                                                 encoder: encoder) {
            case .failure(let error):
                return .failure(.invalid(error))
            case .success(let validated):
                let key = validated.key
                if key == wordKey { return .failure(.sameAsWord) }
                if keys.insert(key).inserted { result.append(validated.text) }
            }
        }
        guard result.count <= maxSpellings else { return .failure(.tooMany) }
        return .success(result)
    }

    /// `transcript` with every whole-word run whose fold is a spelling's replaced by that spelling's entry, longest
    /// spelling first, never rescanning a replacement.
    public static func replace(_ transcript: String, entries: [DictionaryEntry]) -> String {
        DictionaryText.string(replacer(entries).apply(Array(transcript.unicodeScalars)))
    }

    /// The scan `replace` makes: each spelling matches its fold and is replaced by its entry's text, longest spelling
    /// first by scalar count, then by spelling in scalar order.
    static func replacer(_ entries: [DictionaryEntry]) -> WholeWordReplacer {
        var all: [WholeWordReplacer.Pattern] = []
        for entry in entries where !entry.soundsLike.isEmpty {
            let text = Array(entry.text.unicodeScalars)
            for spelling in entry.soundsLike {
                let scalars = Array(spelling.unicodeScalars)
                all.append(WholeWordReplacer.Pattern(order: scalars, folded: DictionaryText.fold(scalars),
                                                     replacement: text))
            }
        }
        return WholeWordReplacer(all)
    }
}

/// What the dictionary does to a raw transcript before any text rule: spellings become their entries (DESIGN §3.7),
/// then casing is restored (§1.4). Every decode is written this way, so a verification re-decode reads as the
/// dictation did. Made once for a snapshot's entries, to write any number of transcripts; with no spellings it is
/// exactly casing restoration.
public struct TranscriptRestorer: Sendable {
    private let spellings: WholeWordReplacer
    /// The casing half, on its own.
    public let casing: CasingRestorer.Table

    public init(entries: [DictionaryEntry]) {
        self.init(spellings: SoundsLike.replacer(entries), casing: CasingRestorer.Table(entries: entries))
    }

    /// The entries' spellings with casing already made for the same entries.
    public init(entries: [DictionaryEntry], casing: CasingRestorer.Table) {
        self.init(spellings: SoundsLike.replacer(entries), casing: casing)
    }

    private init(spellings: WholeWordReplacer, casing: CasingRestorer.Table) {
        self.spellings = spellings
        self.casing = casing
    }

    /// `transcript` as the dictionary writes it.
    public static func apply(_ transcript: String, entries: [DictionaryEntry]) -> String {
        TranscriptRestorer(entries: entries).apply(transcript)
    }

    /// Whether no entry has a spelling, so this is casing restoration alone.
    public var hasNoSpellings: Bool { spellings.isEmpty }

    /// `transcript` with spellings written as their entries, then casing restored.
    public func apply(_ transcript: String) -> String {
        guard !spellings.isEmpty else { return casing.apply(transcript) }
        return casing.apply(DictionaryText.string(spellings.apply(Array(transcript.unicodeScalars))))
    }

    /// `apply`, or nil when a spelling written stands for another number of words than its entry has ("so rello" for
    /// "Sorello"), so the result's words are no longer the transcript's, one for one. Casing never changes them.
    public func applyWordForWord(_ transcript: String) -> String? {
        guard !spellings.isEmpty else { return casing.apply(transcript) }
        return spellings.applyWordForWord(Array(transcript.unicodeScalars))
            .map { casing.apply(DictionaryText.string($0)) }
    }

    /// `CasingRestorer.settle` for both halves: how many of `words` (the first words of a transcript still growing,
    /// each free of white space, more following one space apart) no later word can change, and their text. `apply`
    /// over the whole transcript gives that text, then a space and `apply` over the remaining words.
    public func settle(_ words: [String]) -> (count: Int, text: String) {
        guard !spellings.isEmpty else { return casing.settle(words) }
        // Spellings first: a cut is a word boundary every spelling decision before it can see past.
        let last = words.count - spellings.reach
        guard last > 0 else { return (0, "") }
        var input: [Unicode.Scalar] = [], cuts: [Int] = []
        for (index, word) in words.enumerated() {
            if index > 0 {
                input.append(" ")
                if index <= last { cuts.append(input.count) }
            }
            input += word.unicodeScalars
        }
        if last == words.count { cuts.append(input.count) }
        let (spelled, reached, _) = spellings.restore(input, cuts: cuts)
        guard let final = reached.last else { return (0, "") }
        // Spelled text up to the last cut the spellings stopped at will not change. It ends in the space before the
        // next word, unless it is all of the words.
        let known = Array(spelled[..<final.length])
        let isEnd = final.cut + 1 == words.count
        let finalWords = known.count(where: { $0 == " " }) + (isEnd ? 1 : 0)
        // Casing over the known spelled text, cut only where the spellings stopped and where every casing decision
        // before the cut sees only known words.
        var casingCuts: [Int] = [], wordsBefore: [Int] = []
        var spaces = 0, counted = 0
        for stop in reached {
            let isEndCut = stop.cut + 1 == words.count
            spaces += known[counted..<stop.length].count(where: { $0 == " " })
            counted = stop.length
            let spelledWords = isEndCut ? finalWords : spaces
            guard spelledWords <= finalWords - casing.replacer.reach else { continue }
            casingCuts.append(stop.length)
            wordsBefore.append(stop.cut + 1)
        }
        let (cased, casedReached, _) = casing.replacer.restore(known, cuts: casingCuts)
        guard let stop = casedReached.last else { return (0, "") }
        let count = wordsBefore[stop.cut]
        let text = count == words.count ? cased[...] : cased[..<(stop.length - 1)]
        return (count, DictionaryText.string(text))
    }
}
