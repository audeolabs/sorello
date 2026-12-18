import Foundation

/// The user's text rules, as they were when a dictation started (ARCHITECTURE.md, section 1, "Rules, not a
/// language model"). A value, so a dictation keeps the rules it started with while the user edits them.
public struct TextRuleOptions: Sendable, Equatable {
    /// Checked in order; the first whose command matches the whole dictation wins.
    public var macros: [VoiceMacro]
    /// A trailing "press enter" is removed from the text and presses Return after the paste.
    public var pressEnterCommand: Bool
    /// "twenty three" becomes "23" (`SpokenNumberFormatter`).
    public var spokenNumbers: Bool
    /// Spoken pairs such as "quote … end quote" become punctuation (`SpokenDelimiterFormatter`).
    public var spokenDelimiters: Bool
    /// A unit after a number is written as journals write it, said or written: "5 milliliters" and "5 ml" → "5 mL",
    /// "1 mg/mL" → "1 mg mL⁻¹" (`SpokenUnitFormatter`). A Labs experiment on the Mac, off unless asked for.
    public var spokenUnits: Bool
    /// An email address said aloud is written as one, and a North American phone number in digits in its usual form:
    /// "jane at example dot com" → "jane@example.com", "4155550123" → "(415) 555-0123" (`SpokenContactFormatter`). A
    /// Labs experiment on the Mac, off unless asked for.
    public var spokenContacts: Bool
    /// Put before a prompt-style dictation so an AI agent reading it knows it was dictated. Trimmed; an empty tag
    /// adds nothing.
    public var promptTag: String

    public init(macros: [VoiceMacro] = [], pressEnterCommand: Bool, spokenNumbers: Bool, spokenDelimiters: Bool,
                spokenUnits: Bool = false, spokenContacts: Bool = false, promptTag: String) {
        self.macros = macros
        self.pressEnterCommand = pressEnterCommand
        self.spokenNumbers = spokenNumbers
        self.spokenDelimiters = spokenDelimiters
        self.spokenUnits = spokenUnits
        self.spokenContacts = spokenContacts
        self.promptTag = promptTag
    }
}

/// What the text rules made of one transcript.
public struct TextRuleResult: Sendable, Equatable {
    /// The recognizer's transcript, exactly as it was given: what the Run Log shows as heard.
    public var heard: String
    /// The transcript trimmed and without its trailing "press enter": the words the rules and macros worked from.
    public var spoken: String
    /// What to insert, fitted to the text around the cursor. Empty when the dictation was only "press enter", or a
    /// macro whose saved text is empty; both are deliberate results, not silence.
    public var text: String
    /// Press Return after the text. May be true with empty `text`.
    public var pressEnter: Bool
    /// `text` is a macro's saved text.
    public var usedMacro: Bool
    /// `text` starts with the prompt tag.
    public var addedPromptTag: Bool

    public init(heard: String, spoken: String, text: String, pressEnter: Bool, usedMacro: Bool,
                addedPromptTag: Bool) {
        self.heard = heard
        self.spoken = spoken
        self.text = text
        self.pressEnter = pressEnter
        self.usedMacro = usedMacro
        self.addedPromptTag = addedPromptTag
    }
}

/// Turns a transcript into the text to insert, with small deterministic rules and no language model. Dictated
/// instructions are always text: nothing here acts on what was said except a trailing "press enter" and a macro's
/// exact command.
public enum DictationRules {

    /// Applies the rules in this order:
    ///
    /// 1. The transcript is trimmed. With the command on, a trailing "press enter" (and the punctuation around it)
    ///    is removed and sets `pressEnter`. What is left is `spoken`.
    /// 2. If `spoken` is exactly a macro's command (`VoiceMacro.matchKey`), the macro's saved text, trimmed, is the
    ///    result. Saved text is the user's own words: it is not fitted to the cursor and never tagged.
    /// 3. Otherwise spoken numbers, then units, then email addresses and phone numbers, then spoken delimiters, are
    ///    applied; the result is fitted to `before` and `after` (`InsertionContextFormatter`); and in prompt style the
    ///    tag goes in front of the fitted words.
    ///    The tag is never inserted alone.
    ///
    /// `before` and `after` are the text either side of the cursor, nil when they could not be read.
    public static func process(_ transcript: String, options: TextRuleOptions, promptStyle: Bool,
                               before: String? = nil, after: String? = nil) -> TextRuleResult {
        var spoken = transcript.trimmingCharacters(in: .whitespacesAndNewlines)
        var pressEnter = false
        if options.pressEnterCommand, let start = trailingPressEnter(in: spoken) {
            spoken.removeSubrange(start...)
            spoken = spoken.trimmingCharacters(in: .whitespacesAndNewlines)
            pressEnter = true
        }

        if !options.macros.isEmpty {
            let key = VoiceMacro.matchKey(for: spoken)
            if !key.isEmpty, let macro = options.macros.first(where: { $0.matchKey == key }) {
                return TextRuleResult(heard: transcript, spoken: spoken,
                                      text: macro.text.trimmingCharacters(in: .whitespacesAndNewlines),
                                      pressEnter: pressEnter, usedMacro: true, addedPromptTag: false)
            }
        }

        let numbered = options.spokenNumbers ? SpokenNumberFormatter.format(spoken) : spoken
        let measured = options.spokenUnits
            ? SpokenUnitFormatter.format(numbered, numberWords: options.spokenNumbers) : numbered
        let contacts = options.spokenContacts ? SpokenContactFormatter.format(measured) : measured
        let dictated = options.spokenDelimiters ? SpokenDelimiterFormatter.format(contacts) : contacts
        let tag = promptStyle ? options.promptTag.trimmingCharacters(in: .whitespacesAndNewlines) : ""
        let text = InsertionContextFormatter.text(for: dictated, prefix: tag, before: before, after: after)
        return TextRuleResult(heard: transcript, spoken: spoken, text: text, pressEnter: pressEnter,
                              usedMacro: false, addedPromptTag: !tag.isEmpty && !text.isEmpty)
    }

    /// Where a trailing "press enter" starts in `text`: "press", one or more spaces, tabs, CRs or LFs, "enter", then
    /// only white space and punctuation to the end. It starts the text or follows one or more spaces, tabs, CRs, LFs,
    /// ",", ";", ":" or "-", which go with it. The letters match in any case, as a case-insensitive regular expression
    /// matches them: "s" is also "ſ", and "ss" also "ß" or "ẞ". Read from the end, so it costs the length of the
    /// command and what follows it, not of the dictation.
    private static func trailingPressEnter(in text: String) -> String.Index? {
        let scalars = text.unicodeScalars
        var index = scalars.endIndex
        func previous() -> Unicode.Scalar? {
            index > scalars.startIndex ? scalars[scalars.index(before: index)] : nil
        }
        func take(while matches: (Unicode.Scalar) -> Bool) -> Int {
            var taken = 0
            while let scalar = previous(), matches(scalar) {
                index = scalars.index(before: index)
                taken += 1
            }
            return taken
        }
        func take(_ word: String) -> Bool {
            for letter in word.unicodeScalars.reversed() {
                guard let scalar = previous(), sameLetter(scalar, letter) else { return false }
                index = scalars.index(before: index)
            }
            return true
        }
        _ = take(while: isWhiteSpaceOrPunctuation)
        guard take("enter"), take(while: isGap) > 0 else { return nil }
        if let last = previous(), last == "\u{DF}" || last == "\u{1E9E}" {
            index = scalars.index(before: index)
            guard take("pre") else { return nil }
        } else {
            guard take("press") else { return nil }
        }
        if index == scalars.startIndex { return index }
        return take(while: isSeparator) > 0 ? index : nil
    }

    private static func sameLetter(_ scalar: Unicode.Scalar, _ letter: Unicode.Scalar) -> Bool {
        scalar == letter || scalar.value == letter.value - 0x20 || (letter == "s" && scalar == "\u{17F}")
    }

    private static func isGap(_ scalar: Unicode.Scalar) -> Bool {
        scalar == " " || scalar == "\t" || scalar == "\r" || scalar == "\n"
    }

    private static func isSeparator(_ scalar: Unicode.Scalar) -> Bool {
        isGap(scalar) || scalar == "," || scalar == ";" || scalar == ":" || scalar == "-"
    }

    /// `White_Space`, or a punctuation category.
    private static func isWhiteSpaceOrPunctuation(_ scalar: Unicode.Scalar) -> Bool {
        if scalar.properties.isWhitespace { return true }
        switch scalar.properties.generalCategory {
        case .connectorPunctuation, .dashPunctuation, .openPunctuation, .closePunctuation, .initialPunctuation,
             .finalPunctuation, .otherPunctuation:
            return true
        default:
            return false
        }
    }
}
