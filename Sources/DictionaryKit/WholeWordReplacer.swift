import Foundation

// DESIGN refers to docs/dictionary/DESIGN.md.

/// The scan behind casing restoration (DESIGN §1.4) and sounds-like spellings (§3.7): left to right, at each position
/// that starts the transcript or follows a non-word character, the first pattern whose fold matches a whole-word run
/// of the transcript, each transcript scalar's fold taken whole, is replaced by its replacement, and the scan goes on
/// after it without rescanning what it wrote. Made once for a list of patterns, to scan any number of transcripts.
struct WholeWordReplacer: Sendable {
    struct Pattern: Sendable {
        /// What the pattern is ordered by: longest first by scalar count, then in scalar order.
        let order: [Unicode.Scalar]
        /// What it matches, as a fold. Never empty, and never begins or ends with a space.
        let folded: [Unicode.Scalar]
        /// What a match is replaced by.
        let replacement: [Unicode.Scalar]
        /// A match stands for as many words as its fold has, since only a space folds to a space; whether the
        /// replacement has another number.
        let changesWordCount: Bool

        init(order: [Unicode.Scalar], folded: [Unicode.Scalar], replacement: [Unicode.Scalar]) {
            self.order = order
            self.folded = folded
            self.replacement = replacement
            changesWordCount = folded.count(where: { $0 == " " }) != replacement.count(where: { $0 == " " })
        }
    }

    /// The patterns, grouped by the hash of their key (`key(of:)`), each group in order. A match can only start
    /// where the transcript's fold starts with the same key, so the first pattern of that one group that matches is
    /// the first of all of them that does. Keys that share a hash share a group, which only adds patterns that cannot
    /// match.
    private let groups: [UInt64: [Pattern]]
    /// A match takes one space of the transcript for each space in its fold, since nothing else folds to a space, so
    /// it ends at most `reach` words after the word it starts in.
    let reach: Int

    init(_ patterns: [Pattern]) {
        let sorted = patterns.sorted { lhs, rhs in
            if lhs.order.count != rhs.order.count { return lhs.order.count > rhs.order.count }
            return lhs.order.lexicographicallyPrecedes(rhs.order) { $0.value < $1.value }
        }
        groups = Dictionary(grouping: sorted) { Self.hash(Self.key(of: $0.folded[...])) }
        reach = sorted.map { $0.folded.count(where: { $0 == " " }) }.max() ?? 0
    }

    /// No pattern, so scanning changes nothing.
    var isEmpty: Bool { groups.isEmpty }

    /// `input` with every match replaced.
    func apply(_ input: [Unicode.Scalar]) -> [Unicode.Scalar] {
        guard !groups.isEmpty else { return input }
        return restore(input).output
    }

    /// `apply`, or nil when a match is replaced by another number of words than it stands for, so the output's words
    /// are no longer the input's, one for one.
    func applyWordForWord(_ input: [Unicode.Scalar]) -> [Unicode.Scalar]? {
        guard !groups.isEmpty else { return input }
        let result = restore(input)
        return result.changesWordCount ? nil : result.output
    }

    /// The scan, stopping at `cuts`: ascending positions in `input`. `reached` holds each cut the scan stopped at
    /// rather than replaced across, by its index in `cuts`, with the output's length there, in order.
    /// `changesWordCount` says whether any match's replacement has another number of words than the match.
    func restore(_ input: [Unicode.Scalar], cuts: [Int] = [])
        -> (output: [Unicode.Scalar], reached: [(cut: Int, length: Int)], changesWordCount: Bool) {
        let folds = FoldedText(input)
        var output: [Unicode.Scalar] = []
        output.reserveCapacity(input.count)
        var position = 0, nextCut = 0, changesWordCount = false
        var reached: [(cut: Int, length: Int)] = []
        func stop() {
            while nextCut < cuts.count && cuts[nextCut] < position { nextCut += 1 }
            if nextCut < cuts.count && cuts[nextCut] == position {
                reached.append((nextCut, output.count))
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
                        output += pattern.replacement
                        changesWordCount = changesWordCount || pattern.changesWordCount
                        position = end
                        continue scan
                    }
                }
            }
            output.append(input[position])
            position += 1
        }
        if !cuts.isEmpty { stop() }
        return (output, reached, changesWordCount)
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

        /// `WholeWordReplacer.key(of:)` of the fold from transcript scalar `position` on.
        func key(at position: Int) -> ArraySlice<Unicode.Scalar> {
            WholeWordReplacer.key(of: scalars[start(position)...])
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
