import Foundation

/// Writes an email address said aloud as an address, and a North American phone number in digits in its usual form:
/// "jane dot doe at example dot com" → "jane.doe@example.com", "415-555-0123" → "(415) 555-0123". A Labs experiment,
/// off unless the user turns it on (ARCHITECTURE.md, section 1, "Rules, not a language model").
///
/// Email addresses:
/// - An address is a local part, "at" (or "@"), and a domain, each word separated by white space only.
/// - The local part is the word right before "at", and the words joined to it by "dot", "underscore", "dash" or
///   "hyphen" ("jane underscore doe" → "jane_doe"). A word is letters and digits, and may hold the ".", "_", "-" or
///   "+" the recognizer wrote ("jane.doe"); the local part has at least one letter.
/// - A local part of one plain word is as often prose ("learn more at example.com", "prices at amazon.com") as a
///   name, so it is an address only after a word that introduces one ("to", "is", "email", "contact", "cc", "and"…:
///   "write to jane at example dot com"), or when the address is all the text there is. A pronoun or a word that is
///   usually prose before "at" ("me", "is", "look") is never one: "email me at example dot com" stays.
/// - The domain is two or more labels joined by "dot" (or the recognizer's "."), and "dash" or "hyphen" joins words
///   within a label ("my dash site" → "my-site"). It ends at the last label that is a known top-level domain
///   ("com", "org", "io", "uk"…), so "example dot com dot and" is "example.com dot and"; with none, there is no
///   address.
/// - An address is lowercase. Punctuation before its first word and after its last stays where it was; punctuation
///   anywhere inside it means there is no address there.
///
/// Phone numbers:
/// - Ten digits whose area code and exchange each start with 2 to 9, the North American plan's rule, become
///   "(415) 555-0123". They are written as the recognizer writes them: one run ("4155550123"), groups of 3, 3 and 4
///   joined by "-" ("415-555-0123", "415-5550123") or by two "." ("415.555.0123"), or with the area code in
///   parentheses ("(415) 555-0123"). Groups separated by spaces or commas are a list of numbers and stay.
/// - A "1" or "+1" in front, joined directly or by "-" or "." (or a space after "+1"), is the country code:
///   "+1 (415) 555-0123".
/// - The digits are not part of a longer run of letters or digits, a decimal, a price, a thousands-separated number,
///   a word joined by "." or "-", or an email address ("v4155550123", "415.5550123", "$4155550123",
///   "4155550123.sales@example.org"), nor after another country's code ("+44 2079460958"), and a run already in
///   parentheses stays.
///
/// Everything else is kept as written. It reads digits, so a number said in words counts once the number rule has
/// written it in digits.
public enum SpokenContactFormatter {
    /// `text` with its email addresses and phone numbers written as they are typed.
    public static func format(_ text: String) -> String {
        phoneNumbers(in: emailAddresses(in: text))
    }

    // MARK: Email addresses

    /// A word of the text: where it is, the brackets or quotes before it, the word, and the brackets, quotes or
    /// sentence punctuation after it. Anything else, such as "μ", "°" or "/", is part of the word.
    private struct Word {
        let range: Range<String.Index>
        let lead: Substring
        let core: Substring
        let trail: Substring

        init(_ token: Substring) {
            range = token.startIndex..<token.endIndex
            let start = token.firstIndex(where: { !"([{\"'\u{201C}\u{2018}\u{AB}<".contains($0) }) ?? token.endIndex
            let end = token[start...].lastIndex(where: { !".,;:!?)]}\"'\u{201D}\u{2019}\u{BB}>".contains($0) })
                .map(token.index(after:)) ?? start
            lead = token[..<start]
            core = token[start..<end]
            trail = token[end...]
        }

        var lowercased: String { core.lowercased() }
        /// The word alone, in lowercase, when it has no punctuation around it.
        var bare: String? { lead.isEmpty && trail.isEmpty ? lowercased : nil }
    }

    private static func emailAddresses(in text: String) -> String {
        guard text.range(of: "at", options: .caseInsensitive) != nil || text.contains("@") else { return text }
        let words = text.split(whereSeparator: \.isWhitespace).map(Word.init)
        var result = ""
        var copied = text.startIndex
        var next = 0
        var index = 0
        while index < words.count {
            if isAt(words[index]), let start = localStart(before: index, from: next, in: words),
               let (end, domain) = domain(after: index, in: words),
               introduced(start, at: index, end: end, in: words) {
                result += text[copied..<words[start].range.lowerBound]
                result += words[start].lead + localPart(words[start..<index]) + "@" + domain + words[end].trail
                copied = words[end].range.upperBound
                next = end + 1
                index = next
            } else {
                index += 1
            }
        }
        return result + text[copied...]
    }

    private static func isAt(_ word: Word) -> Bool {
        word.bare == "at" || word.bare == "@"
    }

    /// Where the local part before "at" starts, no earlier than `first`; nil when there is none.
    private static func localStart(before at: Int, from first: Int, in words: [Word]) -> Int? {
        guard at - 1 >= first, isLocalWord(words[at - 1]), words[at - 1].trail.isEmpty else { return nil }
        var start = at - 1
        while words[start].lead.isEmpty, start - 2 >= first, let joiner = words[start - 1].bare,
              localJoiners[joiner] != nil, isLocalWord(words[start - 2]), words[start - 2].trail.isEmpty {
            start -= 2
        }
        return words[start..<at].contains(where: { $0.core.contains(where: \.isLetter) }) ? start : nil
    }

    /// A local part of one plain word is an address only after a word that introduces one, or as all of the text.
    private static func introduced(_ start: Int, at: Int, end: Int, in words: [Word]) -> Bool {
        let word = words[start]
        guard start == at - 1, !word.core.contains(where: { "._+-".contains($0) }) else { return true }
        guard !prose.contains(word.lowercased) else { return false }
        return start == 0 ? end == words.count - 1 : introductions.contains(words[start - 1].lowercased)
    }

    /// Letters, digits and the ".", "_", "+" or "-" between them, and not "at" or a joiner.
    private static func isLocalWord(_ word: Word) -> Bool {
        guard let first = word.core.first, let last = word.core.last, isASCIIAlphanumeric(first),
              isASCIIAlphanumeric(last), !word.core.contains("..") else { return false }
        return word.core.allSatisfy { isASCIIAlphanumeric($0) || "._+-".contains($0) }
            && localJoiners[word.lowercased] == nil && word.lowercased != "at"
    }

    /// The words of the local part, from its first to the word before "at", written as one.
    private static func localPart(_ words: ArraySlice<Word>) -> String {
        words.map { localJoiners[$0.lowercased] ?? $0.lowercased }.joined()
    }

    /// Where the domain after "at" ends, and the domain: the longest run of labels that ends in a top-level domain.
    private static func domain(after at: Int, in words: [Word]) -> (Int, String)? {
        var labels: [String] = []
        var best: (Int, String)?
        var index = at + 1
        var joiner: String?
        while index < words.count {
            let word = words[index]
            // "at" is a label only after a joiner, as the ending of "example dot at".
            guard word.lead.isEmpty, joiner != nil || word.lowercased != "at",
                  let parts = domainLabels(word.core) else { break }
            if joiner == "-", let last = labels.popLast() {
                labels.append(last + "-" + parts[0])
                labels += parts.dropFirst()
            } else {
                labels += parts
            }
            if labels.count >= 2, let last = labels.last, topLevelDomains.contains(last) {
                best = (index, labels.joined(separator: "."))
            }
            guard word.trail.isEmpty, index + 2 < words.count, let said = words[index + 1].bare,
                  let next = domainJoiners[said] else { break }
            joiner = next
            index += 2
        }
        return best
    }

    /// A domain word's labels, lowercase: "example" → ["example"], "example.com" → ["example", "com"]; nil when it
    /// is not one.
    private static func domainLabels(_ core: Substring) -> [String]? {
        guard !core.isEmpty, domainJoiners[core.lowercased()] == nil else { return nil }
        let labels = core.lowercased().split(separator: ".", omittingEmptySubsequences: false).map(String.init)
        guard labels.allSatisfy({ label in
            !label.isEmpty && label.first != "-" && label.last != "-"
                && label.allSatisfy { isASCIIAlphanumeric($0) || $0 == "-" }
        }) else { return nil }
        return labels
    }

    private static func isASCIIAlphanumeric(_ character: Character) -> Bool {
        character.isASCII && (character.isLetter || character.isNumber)
    }

    /// Spoken words that join the words of a local part, and what they are written as.
    private static let localJoiners = ["dot": ".", "underscore": "_", "dash": "-", "hyphen": "-"]
    /// Spoken words that join the words of a domain, and what they are written as.
    private static let domainJoiners = ["dot": ".", "dash": "-", "hyphen": "-"]

    /// Endings an address may have: the generic domains people say most, and common country codes.
    private static let topLevelDomains: Set<String> = [
        "com", "org", "net", "edu", "gov", "mil", "int", "io", "co", "ai", "dev", "app", "me", "us", "uk", "ca", "au",
        "nz", "ie", "de", "fr", "es", "it", "nl", "be", "ch", "at", "se", "no", "dk", "fi", "pl", "pt", "br", "mx",
        "jp", "cn", "in", "kr", "sg", "hk", "tw", "info", "biz", "xyz", "tech", "email", "online", "site", "store",
        "cloud", "blog", "news",
    ]

    /// Words after which one plain word before "at" is the start of an address: "write to jane at", "my email is
    /// jane at", "cc jane at", "jane at example.com and sam at".
    private static let introductions: Set<String> = [
        "to", "is", "email", "emails", "emailed", "emailing", "e-mail", "address", "contact", "reach", "cc", "bcc",
        "from", "at", "and", "or", "write", "message", "via",
    ]

    /// Words that are never an address on their own before "at": pronouns, forms of "be", and words that usually
    /// come before "at" in a sentence ("look at", "meet at").
    private static let prose: Set<String> = [
        "i", "me", "you", "we", "us", "he", "him", "she", "her", "they", "them", "it", "this", "that", "there",
        "here", "is", "am", "are", "was", "were", "be", "been", "look", "looking", "stay", "work", "live", "meet",
        "arrive", "arrived", "sign", "log", "apply", "register", "visit", "more",
    ]

    // MARK: Phone numbers

    private static func phoneNumbers(in text: String) -> String {
        guard text.contains(where: \.isNumber), let phone else { return text }
        let source = text as NSString
        var result = ""
        var copied = 0
        for match in phone.matches(in: text, range: NSRange(location: 0, length: source.length)) {
            func group(_ index: Int) -> String? {
                let range = match.range(at: index)
                return range.location == NSNotFound ? nil : source.substring(with: range)
            }
            guard let area = group(2) ?? group(3), let exchange = group(5), let line = group(7) else { continue }
            // "." joins both gaps or neither, so "415.5550123" stays a decimal.
            let gaps = [group(4), group(6)]
            if gaps.contains(".") && gaps != [".", "."] { continue }
            result += source.substring(with: NSRange(location: copied, length: match.range.location - copied))
            result += (group(1) == nil ? "" : "+1 ") + "(\(area)) \(exchange)-\(line)"
            copied = NSMaxRange(match.range)
        }
        return result + source.substring(from: copied)
    }

    /// An optional country code, the area code (in parentheses, or not), the exchange and the line, with the gaps
    /// `format` allows, not inside a longer run of letters or digits, a decimal, a price or parentheses.
    private static let phone: NSRegularExpression? = {
        // Not after a letter, digit, currency sign or the like, nor after another country's code ("+44 ").
        let pattern = "(?<![\\p{L}\\p{N}\\p{Sc}+\\-./,_@(#=])(?<!\\+\\d{1,3} )"
            + "(?:(\\+1 ?|1)[.-]?)?"
            + "(?:\\(([2-9]\\d{2})\\) ?|([2-9]\\d{2})([.-]?))"
            + "([2-9]\\d{2})([.-]?)"
            + "(\\d{4})"
            + "(?![\\p{L}\\p{N}_@+/]|[.,-]\\p{N}|[.-]\\p{L})"
        return try? NSRegularExpression(pattern: pattern)
    }()
}
