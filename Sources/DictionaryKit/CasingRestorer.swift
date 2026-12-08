import Foundation

// DESIGN refers to docs/dictionary/DESIGN.md; pins to docs/dictionary/DESIGN-pins.md.

/// Restores the exact spelling of dictionary entries that carry case (DESIGN §1.4): the recognizer may hear "nixos"
/// and the entry says "NixOS". Runs on the raw transcript, before any text rule.
public enum CasingRestorer {
    /// `transcript` with every whole-word match of an entry that has a cased scalar replaced by the entry's text.
    public static func apply(_ transcript: String, entries: [DictionaryEntry]) -> String {
        Table(entries: entries).apply(transcript)
    }

    /// Casing for the front of a transcript that is still growing (ARCHITECTURE.md, section 5, "Progress").
    /// `words` are its first words, which will not change, each free of white space; more may follow, one space
    /// apart. Returns how many leading words have casing that no word after them can change, and their text:
    /// `apply` over the whole transcript gives that text, then a space and `apply` over the remaining words.
    public static func settle(_ words: [String], entries: [DictionaryEntry]) -> (count: Int, text: String) {
        Table(entries: entries).settle(words)
    }

    /// Whether `entry` takes part in restoring casing: it has a scalar that folding changes. Entries that do not are
    /// inert, and adding or removing one leaves what restoring does unchanged.
    public static func carriesCase(_ entry: DictionaryEntry) -> Bool {
        !DictionaryText.isAlreadyFolded(Array(entry.text.unicodeScalars))
    }

    /// The entries that can restore anything, made ready once to restore any number of transcripts: what `apply` and
    /// `settle` with the same entries do, without sorting the entries again for each one.
    public struct Table: Sendable {
        /// Entries that can restore anything (`carriesCase`), grouped by the hash of their key (`key(of:)`). Within a
        /// group they are in DESIGN §1.4's order: longest first by scalar count of the entry text, then by entry text
        /// in scalar order. A match can only start where the transcript's fold starts with the same key, so the first
        /// entry of that one group that matches is the first of all of them that does. Keys that share a hash share a
        /// group, which only adds entries that cannot match.
        private let groups: [UInt64: [Pattern]]
        /// A match takes one space of the transcript for each space in its entry, since nothing else folds to a
        /// space, so it ends at most `reach` words after the word it starts in.
        private let reach: Int

        public init(entries: [DictionaryEntry]) {
            var all: [Pattern] = []
            for entry in entries {
                let text = Array(entry.text.unicodeScalars)
                guard !DictionaryText.isAlreadyFolded(text) else { continue }
                all.append(Pattern(text: text, folded: DictionaryText.fold(text)))
            }
            all.sort { lhs, rhs in
                if lhs.text.count != rhs.text.count { return lhs.text.count > rhs.text.count }
                return lhs.text.lexicographicallyPrecedes(rhs.text) { $0.value < $1.value }
            }
            groups = Dictionary(grouping: all) { Self.hash(Self.key(of: $0.folded[...])) }
            reach = all.map { $0.folded.count(where: { $0 == " " }) }.max() ?? 0
        }

        /// No entry carries case, so restoring changes nothing.
        public var isEmpty: Bool { groups.isEmpty }

        /// `transcript` with every whole-word match of an entry that has a cased scalar replaced by the entry's text.
        public func apply(_ transcript: String) -> String {
            guard !groups.isEmpty else { return transcript }
            return DictionaryText.string(restore(Array(transcript.unicodeScalars)).output)
        }

        /// `CasingRestorer.settle` with this table's entries.
        public func settle(_ words: [String]) -> (count: Int, text: String) {
            guard !groups.isEmpty else { return (words.count, words.joined(separator: " ")) }
            // Every choice made before word `words.count - reach` sees only known words, as it would in the whole
            // transcript: those are the places the scan can be cut.
            let last = words.count - reach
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
            let (output, reached) = restore(input, cuts: cuts)
            guard let (cut, length) = reached else { return (0, "") }
            // Each cut but the end follows a space, which the output keeps as it is.
            let count = cut + 1
            let text = count == words.count ? output[...] : output[..<(length - 1)]
            return (count, DictionaryText.string(text))
        }

        /// The scan behind `apply`, left to right, never rescanning replaced text. `cuts` are ascending positions in
        /// `input`; `reached` is the last of them the scan stopped at rather than replaced across, by its index in
        /// `cuts`, with the output's length there.
        private func restore(_ input: [Unicode.Scalar], cuts: [Int] = []) -> (output: [Unicode.Scalar], reached: (Int, Int)?) {
            let folds = FoldedText(input)
            var output: [Unicode.Scalar] = []
            output.reserveCapacity(input.count)
            var position = 0, nextCut = 0, reached: (Int, Int)?
            func stop() {
                while nextCut < cuts.count && cuts[nextCut] < position { nextCut += 1 }
                if nextCut < cuts.count && cuts[nextCut] == position {
                    reached = (nextCut, output.count)
                    nextCut += 1
                }
            }
            scan: while position < input.count {
                if !cuts.isEmpty { stop() }
                if position == 0 || !DictionaryText.isWordCharacter(input[position - 1]),
                   let candidates = groups[Self.hash(folds.key(at: position))] {
                    for pattern in candidates {
                        if let end = folds.match(pattern.folded, from: position),
                           end == input.count || !DictionaryText.isWordCharacter(input[end]) {
                            output += pattern.text
                            position = end
                            continue scan
                        }
                    }
                }
                output.append(input[position])
                position += 1
            }
            if !cuts.isEmpty { stop() }
            return (output, reached)
        }

        /// Where a fold can match: its run of word characters from the start, or its first scalar when that is not a
        /// word character (".NET", "@MainActor"). A match's fold is a prefix of the transcript's fold from where it
        /// starts, and ends there or before a scalar that is not a word character, whose fold starts with one that is
        /// not either: so the two keys are the same.
        fileprivate static func key(of folded: ArraySlice<Unicode.Scalar>) -> ArraySlice<Unicode.Scalar> {
            guard let first = folded.first, DictionaryText.isWordCharacter(first) else { return folded.prefix(1) }
            return folded.prefix { DictionaryText.isWordCharacter($0) }
        }

        /// 64-bit FNV-1a over the scalar values: cheap to compute on every word, and a collision costs only a
        /// failed match.
        private static func hash(_ key: ArraySlice<Unicode.Scalar>) -> UInt64 {
            var hash: UInt64 = 0xCBF2_9CE4_8422_2325
            for scalar in key {
                hash = (hash ^ UInt64(scalar.value)) &* 0x0000_0100_0000_01B3
            }
            return hash
        }
    }

    private struct Pattern: Sendable {
        let text: [Unicode.Scalar]
        let folded: [Unicode.Scalar]
    }

    /// A transcript's fold, every scalar's lowercase mapping end to end, made once per scan.
    private struct FoldedText {
        let scalars: [Unicode.Scalar]
        /// Where each transcript scalar's fold starts in `scalars`, then `scalars.count`. Nil when each folds to one
        /// scalar, so the fold of transcript scalar `i` is `scalars[i]`.
        let starts: [Int]?

        init(_ input: [Unicode.Scalar]) {
            var scalars: [Unicode.Scalar] = []
            scalars.reserveCapacity(input.count)
            var starts: [Int]?
            for (index, scalar) in input.enumerated() {
                let start = scalars.count
                DictionaryText.appendFold(of: scalar, to: &scalars)
                // Before the first fold of another length, each fold `k` started at `k`.
                if starts == nil, scalars.count != start + 1 { starts = Array(0...index) }
                starts?.append(scalars.count)
            }
            self.scalars = scalars
            self.starts = starts
        }

        private func start(_ position: Int) -> Int { starts?[position] ?? position }

        /// `Table.key(of:)` of the fold from transcript scalar `position` on.
        func key(at position: Int) -> ArraySlice<Unicode.Scalar> {
            Table.key(of: scalars[start(position)...])
        }

        /// End of the shortest transcript run starting at `position` whose folded scalars equal `folded` exactly, so
        /// that each transcript scalar's fold is taken whole, or nil.
        func match(_ folded: [Unicode.Scalar], from position: Int) -> Int? {
            let begin = start(position), end = begin + folded.count
            guard end <= scalars.count, scalars[begin..<end].elementsEqual(folded) else { return nil }
            guard let starts else { return position + folded.count }
            var index = position + 1
            while index < starts.count && starts[index] < end { index += 1 }
            return index < starts.count && starts[index] == end ? index : nil
        }
    }
}
