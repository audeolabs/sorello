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
        /// Entries that can restore anything (`carriesCase`), each matching its fold and replaced by its text, in
        /// DESIGN §1.4's order: longest first by scalar count of the entry text, then by entry text in scalar order.
        let replacer: WholeWordReplacer

        public init(entries: [DictionaryEntry]) {
            var all: [WholeWordReplacer.Pattern] = []
            for entry in entries {
                let text = Array(entry.text.unicodeScalars)
                guard !DictionaryText.isAlreadyFolded(text) else { continue }
                all.append(WholeWordReplacer.Pattern(order: text, folded: DictionaryText.fold(text), replacement: text))
            }
            replacer = WholeWordReplacer(all)
        }

        /// No entry carries case, so restoring changes nothing.
        public var isEmpty: Bool { replacer.isEmpty }

        /// `transcript` with every whole-word match of an entry that has a cased scalar replaced by the entry's text.
        public func apply(_ transcript: String) -> String {
            guard !replacer.isEmpty else { return transcript }
            return DictionaryText.string(replacer.apply(Array(transcript.unicodeScalars)))
        }

        /// `CasingRestorer.settle` with this table's entries.
        public func settle(_ words: [String]) -> (count: Int, text: String) {
            guard !replacer.isEmpty else { return (words.count, words.joined(separator: " ")) }
            // Every choice made before word `words.count - reach` sees only known words, as it would in the whole
            // transcript: those are the places the scan can be cut.
            let last = words.count - replacer.reach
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
            let (output, reached, _) = replacer.restore(input, cuts: cuts)
            guard let (cut, length) = reached.last else { return (0, "") }
            // Each cut but the end follows a space, which the output keeps as it is.
            let count = cut + 1
            let text = count == words.count ? output[...] : output[..<(length - 1)]
            return (count, DictionaryText.string(text))
        }
    }
}
