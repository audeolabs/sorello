import Foundation

/// Sorello's refinements of the reference corrector (ARCHITECTURE.md, "Word autocorrect", Refinements): what it scores and
/// may put in, where the false-positive guards (`AutocorrectGuards`, the runner-up gate among them) decide whether to. A
/// built-in spelling channel for words outside the lexicon, the lexicon's tail tier, two-slip short words, grapheme rewrites
/// and British spellings. The reference has none of them: `none` scores and decides exactly as it does (every fixture
/// holds), and the keyboard's corrector (`AutocorrectLoader`) takes `standard`. Pure values, no state.
struct AutocorrectRefinements: Equatable, Sendable {
    /// The spelling channel's tables for a word outside the lexicon when the bundle has none of its own, with this weight;
    /// nil for none. A lexicon word is scored as before, and a bundle with its own tables decides with them (`wSpelling`
    /// 0 is the motor channel).
    var spelling: SpellingTables?
    var spellingWeight = 1.0
    /// The fewest letters a word scored by the built-in spelling channel has: people rarely misspell the shortest words,
    /// and one vowel away from them is another word.
    var spellingLength = 1

    /// The tail tier, by AOSP frequency (0–255): a form below `targetFloor` (`shortTargetFloor` for a key of at most two
    /// letters) is never put in by a commit key, only offered.
    var targetFloor = 0
    var shortTargetFloor = 0
    /// A lexicon word typed with a frequency below `tailFrequency` (`shortTailFrequency` for a key of at most three
    /// letters) is replaced at `tailMargin` instead of `marginKnown`, by a target at least `tailLead` more frequent; its
    /// runner-up gate is a word outside the lexicon's (`AutocorrectGuards.unknownRivalMargin`).
    var tailFrequency = 0
    var shortTailFrequency = 0
    var tailMargin = Double.infinity
    var tailLead = 0

    /// A word outside the lexicon of exactly `shortSlipLength` letters, beyond `maxEditsShort` 1: the lexicon keys of the
    /// same length with two of its letters slipped onto neighbouring keys, scored by the touch channel and the word model,
    /// replacing it only at `shortSlipMargin` against keeping it. 0 for none.
    var shortSlipLength = 0
    var shortSlipMargin = Double.infinity

    /// For a bundle without its own spelling tables (as `spelling`), a word outside the lexicon of at least `graphemeLength`
    /// letters: the lexicon keys one grapheme rewrite away
    /// (`GraphemeRewrites`), at most `graphemeVariants` of them, scored keeping's channel plus log `graphemeCost` plus the
    /// word model. 0 for none.
    var graphemeLength = 0
    var graphemeVariants = 8
    var graphemeCost = 0.0

    /// A word outside the lexicon spelt the British way (`BritishSpellings`: "colour", "realise", "centre"), its American
    /// spelling a common lexicon word, is kept as typed.
    var keepsBritishSpellings = false

    /// The reference corrector, unchanged.
    static let none = AutocorrectRefinements()

    /// The keyboard's: chosen on the development half of the autocorrect benchmark (ARCHITECTURE.md, "Word autocorrect",
    /// Refinements).
    static let standard = AutocorrectRefinements(
        spelling: SpellingTables.builtIn, spellingWeight: 6, spellingLength: 7,
        targetFloor: 1, shortTargetFloor: 100,
        tailFrequency: 1, shortTailFrequency: 100, tailMargin: 3, tailLead: 60,
        shortSlipLength: 3, shortSlipMargin: 3000,
        graphemeLength: 4, graphemeVariants: 8, graphemeCost: 0.05,
        keepsBritishSpellings: true
    )
}

/// The built-in spelling channel (ARCHITECTURE.md, "Word autocorrect", Refinements): a writer's misspellings by class of
/// English orthographic error, not by word. Natural-log probabilities of each kind of edit, every one finite and at most
/// 0, expanded into `SpellingTables` (`SpellingTables.classModel`).
struct SpellingClasses: Equatable, Sendable {
    /// A vowel (a, e, i, o, u, y) written for another.
    var vowel = -3.5
    /// A consonant written for one that sounds alike (`soundAlike`).
    var soundAlike = -4.5
    /// Any other letter for another.
    var otherSubstitution = -14.0
    /// A doubled letter written once, or a single one twice.
    var doubleOmitted = -2.0
    var doubleInserted = -2.5
    /// A vowel left out or written extra.
    var vowelOmitted = -4.0
    var vowelInserted = -4.5
    /// A letter often silent (`silent`) left out.
    var silentOmitted = -5.0
    /// Any other letter left out or written extra.
    var otherOmitted = -12.0
    var otherInserted = -13.0
    /// Two vowels written in swapped order ("ei" for "ie"), or any other two letters.
    var vowelSwap = -2.5
    var otherSwap = -4.5

    static let standard = SpellingClasses()

    /// Consonants that sound alike in English spelling, both ways: c and k ("electrisity"), c and s, s and z, g and j,
    /// f and v, b and p, d and t, m and n, k and q, c and q.
    static let soundAlike: [(Character, Character)] = [
        ("c", "k"), ("c", "s"), ("s", "z"), ("g", "j"), ("f", "v"), ("b", "p"), ("d", "t"), ("m", "n"), ("k", "q"), ("c", "q"),
    ]
    /// Letters English often leaves silent (knife, write, honest, climb, listen, gnome, walk, autumn, psych, scene, island).
    static let silent: Set<Character> = ["b", "c", "d", "g", "h", "k", "l", "n", "p", "s", "t", "w"]
    static let vowels: Set<Character> = ["a", "e", "i", "o", "u", "y"]
}

extension SpellingTables {
    /// The built-in tables (`SpellingClasses.standard`), made once per process.
    static let builtIn: SpellingTables = classModel(.standard)

    /// Tables from class probabilities (`SpellingClasses`): `sub[c, x]` by whether c and x are both vowels or sound alike,
    /// `dele[p, c]` by whether c doubles p, is a vowel or often silent, `ins[p, x]` by whether x doubles p or is a vowel,
    /// `trans[c, d]` by whether both are vowels. START (a word's first letter) is never a double.
    static func classModel(_ classes: SpellingClasses) -> SpellingTables {
        func letter(_ code: Int) -> Character { Character(UnicodeScalar(UInt8(ascii: "a") + UInt8(code))) }
        let vowel = (0 ..< 26).map { SpellingClasses.vowels.contains(letter($0)) }
        let silent = (0 ..< 26).map { SpellingClasses.silent.contains(letter($0)) }
        var alike = Set<Int>()
        for (a, b) in SpellingClasses.soundAlike {
            let x = Int(a.asciiValue! - 97), y = Int(b.asciiValue! - 97)
            alike.insert(x * 26 + y)
            alike.insert(y * 26 + x)
        }
        var sub = [Double](repeating: 0, count: 26 * 26), trans = sub
        var dele = [Double](repeating: 0, count: 27 * 26), ins = dele
        for c in 0 ..< 26 {
            for x in 0 ..< 26 {
                if c == x {
                    sub[c * 26 + x] = -.infinity
                    trans[c * 26 + x] = -.infinity
                    continue
                }
                sub[c * 26 + x] = vowel[c] && vowel[x] ? classes.vowel
                    : alike.contains(c * 26 + x) ? classes.soundAlike : classes.otherSubstitution
                trans[c * 26 + x] = vowel[c] && vowel[x] ? classes.vowelSwap : classes.otherSwap
            }
        }
        for p in 0 ... 26 {
            for c in 0 ..< 26 {
                dele[p * 26 + c] = p == c ? classes.doubleOmitted : vowel[c] ? classes.vowelOmitted
                    : silent[c] ? classes.silentOmitted : classes.otherOmitted
                ins[p * 26 + c] = p == c ? classes.doubleInserted : vowel[c] ? classes.vowelInserted : classes.otherInserted
            }
        }
        // Every value is finite and at most 0 off the diagonals by construction.
        return try! SpellingTables(sub: sub, dele: dele, ins: ins, trans: trans)
    }
}

/// English grapheme rewrites (ARCHITECTURE.md, "Word autocorrect", Refinements): spellings of one sound written for
/// another, both ways, as whole chunks the letter-by-letter channel would count as several edits.
enum GraphemeRewrites {
    static let pairs: [(String, String)] = [
        ("ph", "f"), ("ck", "k"), ("ck", "c"), ("gh", "f"), ("gh", ""), ("tion", "sion"), ("tion", "shun"),
        ("ance", "ence"), ("ant", "ent"), ("able", "ible"), ("ough", "uff"), ("ough", "ow"), ("ough", "o"),
        ("ould", "ud"), ("wh", "w"), ("kn", "n"), ("wr", "r"), ("mb", "m"), ("x", "cks"), ("qu", "kw"),
        ("ture", "cher"), ("dge", "ge"), ("ous", "us"), ("sc", "s"), ("ps", "s"), ("ei", "ie"),
    ]

    /// The pairs' chunks as bytes, each pair both ways (from, to), in `pairs` order; never from an empty chunk.
    private static let directions: [(from: [UInt8], to: [UInt8])] = pairs.flatMap { a, b in
        [(Array(a.utf8), Array(b.utf8)), (Array(b.utf8), Array(a.utf8))].filter { !$0.0.isEmpty }
    }

    /// Every key one rewrite away from `key` (each pair both ways, at each place its chunk occurs), in a fixed order
    /// (pair, direction, place), without repeats or `key` itself, of at most `maxLength` letters, that `accept` takes: the
    /// first `limit` of them, generated only until they are found.
    static func variants(of key: String, maxLength: Int = .max, limit: Int = .max,
                         where accept: (String) -> Bool = { _ in true }) -> [String] {
        let bytes = Array(key.utf8)
        var seen = Set<String>([key])
        var out: [String] = []
        guard limit > 0 else { return out }
        for (from, to) in directions where from.count <= bytes.count && bytes.count - from.count + to.count <= maxLength {
            for start in 0 ... bytes.count - from.count {
                var matches = true
                for offset in from.indices where bytes[start + offset] != from[offset] {
                    matches = false
                    break
                }
                guard matches else { continue }
                let variant = String(decoding: bytes[..<start] + to + bytes[(start + from.count)...], as: UTF8.self)
                guard seen.insert(variant).inserted, accept(variant) else { continue }
                out.append(variant)
                if out.count == limit { return out }
            }
        }
        return out
    }
}

/// British spellings of words the lexicon has in American spelling (ARCHITECTURE.md, "Word autocorrect", Refinements): the
/// orthographic rules that turn one into the other, not a list of words.
enum BritishSpellings {
    /// The least AOSP frequency of the American spelling that makes a word British: a common word, so that a rare form
    /// of the lexicon ("tim" for "timme") does not count.
    static let commonFrequency = 64

    /// The British `-ence` stems that correspond to American `-ense` ("defence", "offence", "licence", "pretence" and
    /// their inflections): a general `ence` → `ense` rule would keep typos such as "nonsence", "expence" and "intence".
    private static let britishEnceStems = ["defence", "offence", "licence", "pretence", "selfdefence", "unlicenced"]

    /// The American keys of `key` read as a British spelling, one rule at one place each: "our" for "or" after two letters
    /// ("colour"), "is"/"ys" for "iz"/"yz" before e, i or a ("realise", "organisation", "analyse"), "ence" for "ense" on
    /// the British stems ("defence", "offence", "licence", "pretence"; not "nonsence" or "expence"), a final "tre" or "bre"
    /// (and "tres", "bres") for "ter" or "ber" ("centre", "fibre"), "ll" for "l" after a vowel before a suffix "ed", "er" or
    /// "ing" ("cancelled", "traveller", "travelling"; not a bare "e": "whille" is a typo), a final "ogue" for "og"
    /// ("catalogue"), a final "mme" for "m" ("programme"), "dgement" for "dgment" ("judgement").
    static func americanKeys(of key: String) -> Set<String> {
        let b = Array(key.utf8)
        let n = b.count
        var out = Set<String>()
        func emit(_ start: Int, _ length: Int, _ replacement: String) {
            out.insert(String(decoding: Array(b[..<start]) + Array(replacement.utf8) + Array(b[(start + length)...]), as: UTF8.self))
        }
        func at(_ i: Int, _ text: String) -> Bool {
            let t = Array(text.utf8)
            return i >= 0 && i + t.count <= n && Array(b[i ..< i + t.count]) == t
        }
        let vowels = Set("aeiouy".utf8)
        let britishEnce = britishEnceStems.contains { key.hasPrefix($0) }
        for i in 0 ..< n {
            if i >= 2, at(i, "our") { emit(i, 3, "or") }
            if i >= 2, at(i, "is") || at(i, "ys"), i + 2 < n, [UInt8(ascii: "e"), UInt8(ascii: "i"), UInt8(ascii: "a")].contains(b[i + 2]) {
                emit(i, 2, b[i] == UInt8(ascii: "i") ? "iz" : "yz")
            }
            if britishEnce, i >= 2, at(i, "ence") { emit(i, 4, "ense") }
            if i >= 2, b[i - 1] == UInt8(ascii: "t") || b[i - 1] == UInt8(ascii: "b"), (i + 2 == n && at(i, "re")) || (i + 3 == n && at(i, "res")) {
                emit(i, 2, "er")
            }
            if i >= 1, vowels.contains(b[i - 1]), at(i, "ll"), at(i + 2, "ed") || at(i + 2, "er") || at(i + 2, "ing") {
                emit(i, 2, "l")
            }
            if i >= 1, i + 4 == n, at(i, "ogue") { emit(i, 4, "og") }
            if i >= 1, i + 3 == n, at(i, "mme") { emit(i, 3, "m") }
            if at(i, "dgement") { emit(i, 7, "dgment") }
        }
        out.remove(key)
        return out
    }
}
