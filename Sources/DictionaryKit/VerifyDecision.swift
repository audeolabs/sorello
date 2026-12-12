import Foundation

// DESIGN refers to docs/dictionary/DESIGN.md; pins to docs/dictionary/DESIGN-pins.md.

/// The per-strength acceptance rule for a `replace` candidate (DESIGN §1.6, pins P2 and P3). Pure, so the shared
/// vectors can test it.
enum VerifyDecision {
    static let strengths: [Float] = [1.0, 1.41, 2.0, 2.83, 4.0, 5.66, 8.0]

    static func norms(_ text: String) -> [[Unicode.Scalar]] { DictionaryWord.split(text).map(\.norm) }

    /// §1.6.2: the run `B[i..<j]` the block's typed words align to with exact norm matches, or nil when they do not
    /// map onto a contiguous run.
    static func mapBlock(typed: String, candidate: CorrectionCandidate, base: [[Unicode.Scalar]]) -> Range<Int>? {
        let words = DictionaryWord.split(typed)
        let operations = WordAlignment.align(words.map(\.norm), base)
        var mapped: [Int] = []
        var blockWords = 0
        for operation in operations {
            let typedIndex: Int
            switch operation {
            case .match(let a, _), .substitute(let a, _), .delete(let a, _): typedIndex = a
            case .insert: continue
            }
            guard candidate.beforeRange.contains(words[typedIndex].index) else { continue }
            blockWords += 1
            guard case .match(_, let b) = operation else { return nil }
            mapped.append(b)
        }
        guard blockWords == candidate.beforeWords.count, let first = mapped.first,
              mapped == Array(first..<first + mapped.count),
              Array(base[first..<first + mapped.count]) == candidate.beforeWords else { return nil }
        return first..<first + mapped.count
    }

    /// Whether a re-decode `decoded` (after casing restoration) accepts the candidate.
    static func accepts(typed: String, candidate: CorrectionCandidate, base: String, decoded: String) -> Bool {
        let b = norms(base)
        guard let run = mapBlock(typed: typed, candidate: candidate, base: b) else { return false }
        let x = norms(candidate.surface)
        let expected = Array(b[..<run.lowerBound]) + x + Array(b[run.upperBound...])
        let n = norms(decoded)
        let operations = WordAlignment.align(n, expected)

        let lo = max(0, run.lowerBound - 2)
        let hi = min(expected.count, run.lowerBound + x.count + 2)
        // (a) No edit touches E[lo..<hi]; an N-only word placed before E[p] is in the window when lo <= p <= hi.
        func inWindow(_ operation: WordAlignment.Operation) -> Bool {
            switch operation {
            case .match: return false
            case .substitute(_, let e), .insert(let e, _): return (lo..<hi).contains(e)
            case .delete(_, let p): return lo <= p && p <= hi
            }
        }
        guard !operations.contains(where: inWindow) else { return false }

        // (b) Any other edit block must replace the block's typed words by x.
        var start = 0
        while start < operations.count {
            guard !operations[start].isMatch else { start += 1; continue }
            var end = start
            var eRun: [[Unicode.Scalar]] = [], nRun: [[Unicode.Scalar]] = []
            while end < operations.count && !operations[end].isMatch {
                switch operations[end] {
                case .substitute(let a, let e): nRun.append(n[a]); eRun.append(expected[e])
                case .delete(let a, _): nRun.append(n[a])
                case .insert(let e, _): eRun.append(expected[e])
                case .match: break
                }
                end += 1
            }
            guard eRun == candidate.beforeWords, nRun == x else { return false }
            start = end
        }
        return true
    }
}

/// A verified word to offer the user after they corrected a dictation.
public struct DictionarySuggestion: Equatable, Sendable {
    /// The word as the user typed it, validated as an entry.
    public let word: String
    /// The lowest strength at which the dictation's own audio decoded to the correction.
    public let strength: Float
    public let kind: CorrectionKind

    public init(word: String, strength: Float, kind: CorrectionKind) {
        self.word = word
        self.strength = strength
        self.kind = kind
    }

    public static func == (lhs: DictionarySuggestion, rhs: DictionarySuggestion) -> Bool {
        DictionaryText.same(lhs.word, rhs.word) && lhs.strength == rhs.strength && lhs.kind == rhs.kind
    }
}

/// Replacement candidates of one dictation that were decoded at every strength without being accepted. The outcome
/// depends only on the typed text, the candidate and the retained audio, so a later check of the same dictation
/// skips them instead of spending its budget again. Not thread-safe: its owner uses it from one isolation domain.
public final class ExhaustedCandidates {
    private struct Key: Hashable {
        let surface: [Unicode.Scalar]
        let beforeRange: Range<Int>
        let beforeWords: [[Unicode.Scalar]]
    }

    private var keys: Set<Key> = []

    public init() {}

    private static func key(_ candidate: CorrectionCandidate) -> Key {
        Key(surface: Array(candidate.surface.unicodeScalars), beforeRange: candidate.beforeRange,
            beforeWords: candidate.beforeWords)
    }

    func contains(_ candidate: CorrectionCandidate) -> Bool { keys.contains(Self.key(candidate)) }

    func insert(_ candidate: CorrectionCandidate) { keys.insert(Self.key(candidate)) }
}

/// What one check of a correction decided (DESIGN §4.2).
public enum CorrectionVerification: Equatable, Sendable {
    /// A candidate was accepted (a casing one at strength 1).
    case verified(DictionarySuggestion)
    /// At least one candidate was attempted, and every attempted candidate failed at every strength.
    case notRecognized
    /// Nothing was decided: the dictionary is full, no candidate could be attempted, the budget ran out, a decode
    /// failed, or the check was cancelled.
    case unverified
}

/// Finds the word to suggest from one correction (DESIGN §1.5 and §1.6): candidates in text order, at most three
/// attempted, seven decodes each, within 3 s of elapsed time, stopping when cancelled.
public enum DictionarySuggestionFinder {
    static let maxCandidates = 3
    static let maxSeconds: TimeInterval = 3

    /// `typed` is what was inserted and `edited` what the user changed it to; `base` is the dictation's transcript
    /// after casing restoration. `decode` re-decodes the retained audio with the dictionary plus the given entry and
    /// returns the casing-restored text, or nil on failure. Candidates in `exhausted` are dropped before the cap,
    /// like unmappable ones; a candidate that fails at every strength is added to it.
    public static func find(typed: String, edited: String, base: String, dictionary: [DictionaryEntry],
                            ignore: Set<DictionaryKey>, encoder: BPEEncoder?,
                            exhausted: ExhaustedCandidates = ExhaustedCandidates(),
                            now: () -> TimeInterval, isCancelled: () -> Bool,
                            decode: (DictionaryEntry) -> String?) -> DictionarySuggestion? {
        guard case .verified(let suggestion) = verify(typed: typed, edited: edited, base: base, dictionary: dictionary,
                                                      ignore: ignore, encoder: encoder, exhausted: exhausted, now: now,
                                                      isCancelled: isCancelled, decode: decode) else { return nil }
        return suggestion
    }

    /// `find`, telling a check that tried every attempted candidate at every strength (`notRecognized`) from one that
    /// decided nothing (`unverified`) (DESIGN §4.2).
    public static func verify(typed: String, edited: String, base: String, dictionary: [DictionaryEntry],
                              ignore: Set<DictionaryKey>, encoder: BPEEncoder?,
                              exhausted: ExhaustedCandidates = ExhaustedCandidates(),
                              now: () -> TimeInterval, isCancelled: () -> Bool,
                              decode: (DictionaryEntry) -> String?) -> CorrectionVerification {
        verify(typed: typed, edited: edited, base: base, dictionary: dictionary, ignore: ignore, encoder: encoder,
               exhausted: exhausted, now: now, isCancelled: isCancelled) { entry, _ in decode(entry) }
    }

    /// Gives a long-running decoder the same absolute deadline that guards acceptance.
    package static func verify(typed: String, edited: String, base: String, dictionary: [DictionaryEntry],
                               ignore: Set<DictionaryKey>, encoder: BPEEncoder?,
                               exhausted: ExhaustedCandidates = ExhaustedCandidates(),
                               now: () -> TimeInterval, isCancelled: () -> Bool,
                               decode: (DictionaryEntry, TimeInterval) -> String?) -> CorrectionVerification {
        // Every candidate would be a new entry; a full dictionary could not take it, so nothing is offered (and
        // nothing is decoded).
        guard dictionary.count < DictionaryValidation.capacity else { return .unverified }
        let deadline = now() + maxSeconds
        func withinBudget() -> Bool { !isCancelled() && now() < deadline }
        let b = VerifyDecision.norms(base)
        // Pin P8: candidates that cannot be attempted (a replacement that does not map onto B) are dropped before
        // the cap, without decoding. Casing candidates need no audio and are not mapped.
        let attempted = CorrectionCandidates.find(before: typed, after: edited, dictionary: dictionary, ignore: ignore,
                                                  encoder: encoder)
            .filter { candidate in
                candidate.kind == .casing
                    || (!exhausted.contains(candidate)
                        && VerifyDecision.mapBlock(typed: typed, candidate: candidate, base: b) != nil)
            }
            .prefix(maxCandidates)
        for candidate in attempted {
            if candidate.kind == .casing {
                guard withinBudget() else { return .unverified }
                return .verified(DictionarySuggestion(word: candidate.surface,
                                                      strength: DictionaryValidation.defaultStrength, kind: .casing))
            }
            for strength in VerifyDecision.strengths {
                guard withinBudget() else { return .unverified }
                // A decode error ends verification without a suggestion.
                guard let decoded = decode(DictionaryEntry(text: candidate.surface, strength: strength), deadline) else {
                    return .unverified
                }
                // A result that arrives cancelled or past the deadline is discarded.
                guard withinBudget() else { return .unverified }
                if VerifyDecision.accepts(typed: typed, candidate: candidate, base: base, decoded: decoded) {
                    return .verified(DictionarySuggestion(word: candidate.surface, strength: strength, kind: .replace))
                }
            }
            exhausted.insert(candidate)
        }
        // Here every attempted candidate was a replacement decoded at every strength without being accepted.
        return attempted.isEmpty ? .unverified : .notRecognized
    }
}
