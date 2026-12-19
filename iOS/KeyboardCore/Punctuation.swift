import Foundation

/// What the bar can show. Never carries selected text, even while a SwiftUI transition keeps the old bar alive.
struct PunctuationOffer: Equatable, Sendable {
    enum Action: String, Sendable {
        case commas, join, uppercase, lowercase, period, question, exclamation

        var mark: Character? {
            switch self {
            case .commas, .join, .uppercase, .lowercase: return nil
            case .period: return "."
            case .question: return "?"
            case .exclamation: return "!"
            }
        }
    }

    let actions: [Action]
    let besideUndo: Bool
    let fingerprint: Int

    enum Control: Hashable {
        case edit(Action), chooseCase, back
    }

    func controls(width: Double, choosingCase: Bool) -> [Control] {
        guard width < 36 * Double(actions.count), actions.contains(.uppercase), actions.contains(.lowercase)
        else { return actions.map(Control.edit) }
        if choosingCase { return [.back, .edit(.uppercase), .edit(.lowercase)] }
        return actions.compactMap {
            switch $0 {
            case .uppercase: return .chooseCase
            case .lowercase: return nil
            default: return .edit($0)
            }
        }
    }
}

/// A short selection can be checked against an earlier, independent view of this field.
/// No text or absolute offsets are retained. Repartitioning the same bytes is allowed.
struct SelectionContext: Equatable {
    static let limit = 64
    private let fingerprint: Int

    init?(before: String, selection: String, after: String, dictation: Bool = false) {
        let length = before.utf16.count + selection.utf16.count + after.utf16.count
        guard length <= (dictation ? 4608 : 512) else { return nil }
        var digest = Hasher()
        for part in [before, selection, after] {
            for byte in part.utf8 { digest.combine(byte) }
        }
        fingerprint = digest.finalize()
    }

}

/// A single proxy read. Rebuilt on tap, never retained by the editor.
struct PunctuationEdit {
    typealias Action = PunctuationOffer.Action
    let offer: PunctuationOffer
    private let characters: [Character]
    private let commas: [Int]
    private let joins: [(point: Int, word: Int)]
    private let last: Int

    init?(_ text: String, besideUndo: Bool, before: String, after: String, generation: Int,
          verified: () -> Bool = { false }) {
        guard !text.isEmpty, text.utf8.count <= 4096,
              !text.contains(where: { $0.isNewline || $0 == "\u{FFFC}" || $0 == "\u{FFFD}" }) else { return nil }
        let chars = Array(text)
        guard let end = chars.lastIndex(where: { !$0.isWhitespace }) else { return nil }
        let mark = chars[end]
        let prior = end > 0 ? chars[end - 1] : before.last
        let next = end + 1 < chars.count ? chars[end + 1] : after.first
        let canEnd = ".?!".contains(mark) && !".?!…".contains(prior ?? " ") && !".?!…".contains(next ?? " ")
            && (next == nil || next?.isWhitespace == true || "\"’”)]}".contains(next ?? " "))
        var actions: [Action] = []
        var commas: [Int] = [], joins: [(point: Int, word: Int)] = []
        if besideUndo {
            guard canEnd else { return nil }
        } else {
            // Even a very short result can be the two ends of a much larger selection.
            let needsEvidence = text.utf16.count > SelectionContext.limit || text.contains("  ")
                || String(chars[..<end]).range(of: #"\p{Sentence_Terminal}|…"#, options: .regularExpression) != nil
            if needsEvidence && !verified() { return nil }
            for i in chars.indices {
                let left = i > 0 ? chars[i - 1] : before.last
                let right = i < chars.count - 1 ? chars[i + 1] : after.first
                if chars[i] == ",", !(left?.isNumber == true && right?.isNumber == true) {
                    commas.append(i)
                }
                if chars[i] == ".", i > 0, i < end, right == " ",
                   left?.isLetter == true || left?.isNumber == true,
                   let word = chars[(i + 1)...].firstIndex(where: { !$0.isWhitespace }), chars[word].isLetter,
                   !Self.cutsWord(chars[..<i].reversed(), adjacent: before.last),
                   !Self.cutsWord(chars[word...], adjacent: after.first),
                   !Self.abbreviation(chars[..<i]) {
                    joins.append((i, word))
                }
            }
            if !commas.isEmpty, commas.count < chars.count { actions.append(.commas) }
            if !joins.isEmpty { actions.append(.join) }
            if text.uppercased() != text { actions.append(.uppercase) }
            if text.lowercased() != text { actions.append(.lowercase) }
        }
        if canEnd {
            actions += [Action.period, .question, .exclamation].filter { $0.mark != mark }
        }
        guard !actions.isEmpty else { return nil }
        var digest = Hasher()
        digest.combine(generation)
        digest.combine(before)
        digest.combine(text)
        digest.combine(after)
        offer = PunctuationOffer(actions: actions, besideUndo: besideUndo, fingerprint: digest.finalize())
        self.commas = commas
        self.joins = joins
        characters = chars
        last = end
    }

    /// A partial word can hide an abbreviation on the left or capitals on the right.
    private static func cutsWord(_ edge: some Sequence<Character>, adjacent: Character?) -> Bool {
        func part(_ c: Character) -> Bool { c.isLetter || c.isNumber || c == "'" || c == "’" }
        return adjacent.map(part) == true && edge.allSatisfy(part)
    }

    private static func abbreviation(_ prefix: ArraySlice<Character>) -> Bool {
        let token = String(prefix.reversed().prefix { $0.isLetter || $0 == "." }.reversed())
        return Autocorrector.abbreviations.contains(token.lowercased())
            || (token.count == 1 && token.first?.isUppercase == true) || token.contains(".")
    }

    func replacement(for action: Action) -> String? {
        guard offer.actions.contains(action) else { return nil }
        var result = characters
        switch action {
        case .uppercase: return String(characters).uppercased()
        case .lowercase: return String(characters).lowercased()
        case .commas:
            for index in commas.reversed() { result.remove(at: index) }
        case .join:
            // Work backwards so a Unicode case expansion cannot shift a later edit.
            for (point, start) in joins.reversed() {
                let word = characters[start...].prefix { $0.isLetter || $0 == "'" || $0 == "’" }
                let rest = word.dropFirst()
                let pronoun = characters[start] == "I" && (rest.isEmpty || rest.first == "'" || rest.first == "’")
                if characters[start].isUppercase, !pronoun, !rest.contains(where: { $0.isUppercase }) {
                    result.replaceSubrange(start...start, with: characters[start].lowercased())
                }
                result.remove(at: point)
            }
        case .period, .question, .exclamation:
            guard let mark = action.mark else { return nil }
            result[last] = mark
        }
        return String(result)
    }
}
