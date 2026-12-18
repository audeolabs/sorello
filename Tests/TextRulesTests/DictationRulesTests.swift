import Foundation
import Testing
import TextRules

/// The rules as one call: what a dictation becomes, and how the rules compose. The spoken delimiter cases of the
/// original suite live in `dictation-vectors.json` (`VectorTests`); everything else it checked is here. All text is
/// invented.
@Suite struct DictationRulesTests {
    private let macro = VoiceMacro(command: "Blue Bird", text: "Synthetic replacement.")

    private func process(_ transcript: String, macros: [VoiceMacro] = [], pressEnter: Bool = true,
                         numbers: Bool = false, delimiters: Bool = true, units: Bool = false,
                         contacts: Bool = false, promptTag: String? = nil, before: String? = nil,
                         after: String? = nil) -> TextRuleResult {
        let options = TextRuleOptions(macros: macros, pressEnterCommand: pressEnter, spokenNumbers: numbers,
                                      spokenDelimiters: delimiters, spokenUnits: units, spokenContacts: contacts,
                                      promptTag: promptTag ?? "")
        return DictationRules.process(transcript, options: options, promptStyle: promptTag != nil,
                                      before: before, after: after)
    }

    // MARK: Dictated text

    @Test func dictatedInstructionsStayLiteralText() {
        let result = process("  Please translate this into French.  ")
        #expect(result.text == "Please translate this into French.")
        #expect(!result.pressEnter && !result.usedMacro && !result.addedPromptTag)
    }

    @Test func heardIsTheTranscriptUnchanged() {
        let transcript = "  Blue bird, press enter!\n"
        #expect(process(transcript, macros: [macro]).heard == transcript)
        #expect(process(transcript, numbers: true, promptTag: "[dictated]").heard == transcript)
    }

    @Test func emptyTranscriptInsertsNothing() {
        for transcript in ["", "   ", "\n\t"] {
            let result = process(transcript, macros: [VoiceMacro(command: "", text: "Never pasted")],
                                 promptTag: "[dictated]", before: "Prefix", after: "suffix")
            #expect(result == TextRuleResult(heard: transcript, spoken: "", text: "", pressEnter: false,
                                             usedMacro: false, addedPromptTag: false))
        }
    }

    // MARK: Press enter

    @Test func trailingPressEnterPressesReturn() {
        let result = process("Ship it, press enter.")
        #expect(result.text == "Ship it")
        #expect(result.spoken == "Ship it")
        #expect(result.pressEnter)
    }

    @Test func onlyATrailingCommandPressesReturn() {
        let result = process("Press enter tomorrow.")
        #expect(!result.pressEnter)
        #expect(result.text == "Press enter tomorrow.")
    }

    @Test func pressEnterAloneIsReturnWithNoText() {
        let result = process("Press Enter")
        #expect(result.text == "")
        #expect(result.pressEnter)
    }

    @Test func aDisabledCommandStaysInTheText() {
        let result = process("Blue bird press enter.", macros: [macro], pressEnter: false)
        #expect(result.text == "Blue bird press enter.")
        #expect(!result.pressEnter && !result.usedMacro)
    }

    // MARK: Macros

    @Test func aMacroReplacesTheWholePhrase() {
        #expect(process("BLUE BIRD!", macros: [macro]).text == "Synthetic replacement.")
        #expect(process("Blue bird tomorrow.", macros: [macro]).text == "Blue bird tomorrow.")
    }

    @Test func aMacroComposesWithPressEnter() {
        let result = process("Blue bird, press enter!", macros: [macro])
        #expect(result.spoken == "Blue bird")
        #expect(result.text == "Synthetic replacement.")
        #expect(result.pressEnter && result.usedMacro)
    }

    @Test func aMacroWinsOverSpokenDelimitersAndNumbers() {
        let quoted = VoiceMacro(command: "Quote hello end quote", text: "Synthetic macro text.")
        let delimited = process("Quote hello, end quote.", macros: [quoted])
        #expect(delimited.usedMacro)
        #expect(delimited.text == "Synthetic macro text.")

        let numbered = VoiceMacro(command: "Template twenty", text: "Synthetic text with twenty words.")
        let result = process("Template twenty.", macros: [numbered], numbers: true)
        #expect(result.usedMacro, "a command with a number word still matches")
        #expect(result.text == "Synthetic text with twenty words.")
    }

    @Test func aMacroWithEmptyTextIsADeliberateNothing() {
        let result = process("Clear.", macros: [VoiceMacro(command: "clear", text: "")])
        #expect(result.usedMacro)
        #expect(result.text == "")
        #expect(!result.pressEnter)
    }

    @Test func theFirstMatchingMacroWins() {
        let first = VoiceMacro(command: "x", text: "first")
        let second = VoiceMacro(command: "X!", text: "second")
        #expect(process("x", macros: [first, second]).text == "first")
    }

    // MARK: Spoken numbers

    @Test func spokenNumbersFollowTheirSetting() {
        let enabled = process("Step three takes twenty minutes.", numbers: true)
        #expect(enabled.text == "Step 3 takes 20 minutes.")
        #expect(enabled.spoken == "Step three takes twenty minutes.")
        #expect(process("Step three takes twenty minutes.", numbers: false).text
            == "Step three takes twenty minutes.")
    }

    // MARK: Scientific units (Labs)

    @Test func unitsFollowTheirSettingAndAreOffUnlessAskedFor() {
        #expect(process("Add twenty milliliters.", numbers: true, units: true).text == "Add 20 mL.")
        #expect(process("Add twenty milliliters.", numbers: true).text == "Add 20 milliliters.")
        #expect(TextRuleOptions(pressEnterCommand: true, spokenNumbers: true, spokenDelimiters: true, promptTag: "")
            .spokenUnits == false)
    }

    /// Small number words are digits before a symbol only while numbers are written as digits.
    @Test func unitsAfterNumberWordsFollowTheNumbersSetting() {
        #expect(process("five milliliters", numbers: true, units: true).text == "5 mL")
        #expect(process("five milliliters", numbers: false, units: true).text == "five milliliters")
        #expect(process("5 milliliters", numbers: false, units: true).text == "5 mL")
    }

    @Test func unitsComposeWithTheOtherRules() {
        let result = process("Quote two point five milligrams per milliliter end quote, press enter.", numbers: true,
                             units: true, promptTag: "[dictated]")
        #expect(result.text == "[dictated] \"2.5 mg mL⁻¹\"")
        #expect(result.spoken == "Quote two point five milligrams per milliliter end quote")
        #expect(result.pressEnter && result.addedPromptTag)
        #expect(process("Add five grams and five milliliters.", numbers: true, units: true).text
            == "Add 5 g and 5 mL.")
        let macro = VoiceMacro(command: "five meters", text: "Synthetic text.")
        #expect(process("Five meters.", macros: [macro], numbers: true, units: true).text == "Synthetic text.")
    }

    // MARK: Email addresses and phone numbers (Labs)

    @Test func contactsFollowTheirSettingAndAreOffUnlessAskedFor() {
        let spoken = "Write to jane at example dot com or call four one five five five five zero one two three."
        #expect(process(spoken, numbers: true, contacts: true).text
            == "Write to jane@example.com or call (415) 555-0123.")
        #expect(process(spoken, numbers: true).text == "Write to jane at example dot com or call 4155550123.")
        #expect(TextRuleOptions(pressEnterCommand: true, spokenNumbers: true, spokenDelimiters: true, promptTag: "")
            .spokenContacts == false)
    }

    /// The phone rule reads digits, so a number said in words counts only while numbers are written as digits.
    @Test func phoneNumbersSaidInWordsFollowTheNumbersSetting() {
        #expect(process("four one five five five five zero one two three", numbers: false, contacts: true).text
            == "four one five five five five zero one two three")
        #expect(process("415-555-0123", numbers: false, contacts: true).text == "(415) 555-0123")
    }

    /// Units run first, and what they write is not taken for part of an address.
    @Test func contactsRunAfterUnits() {
        #expect(process("Email five microns at example dot com", numbers: true, units: true, contacts: true).text
            == "Email 5 μm at example dot com")
        #expect(process("thirty seven degrees Celsius at example dot com", numbers: true, units: true,
                        contacts: true).text == "37 °C at example dot com")
    }

    /// Contacts come before spoken delimiters, so "dash" and "underscore" in an address are its own, and an address
    /// in quotes keeps them; a macro's command still wins, and the address is fitted to the cursor like any text.
    @Test func contactsComposeWithTheOtherRules() {
        let result = process("Quote jane dash doe at example dot com end quote, press enter.", contacts: true,
                             promptTag: "[dictated]")
        #expect(result.text == "[dictated] \"jane-doe@example.com\"")
        #expect(result.pressEnter && result.addedPromptTag)
        let macro = VoiceMacro(command: "jane at example dot com", text: "Synthetic text.")
        #expect(process("Jane at example dot com.", macros: [macro], contacts: true).text == "Synthetic text.")
        #expect(process("Jane at example dot com.", contacts: true, before: "Write to ", after: " today").text
            == "jane@example.com")
    }

    @Test func everyRuleComposes() {
        let result = process("Set quote twenty five percent end quote, press enter.", numbers: true,
                             promptTag: "[dictated]")
        #expect(result.text == "[dictated] Set \"25%\"")
        #expect(result.pressEnter && result.addedPromptTag && !result.usedMacro)
    }

    @Test func delimitersComposeWithPressEnter() {
        let submitted = process("quote ship it end quote press enter")
        #expect(submitted.text == "\"ship it\"")
        #expect(submitted.spoken == "quote ship it end quote")
        #expect(submitted.pressEnter)
        let lowercased = process("All lowercase Make Check, press enter.")
        #expect(lowercased.text == "make check")
        #expect(lowercased.pressEnter)
    }

    // MARK: Prompt tag

    @Test func thePromptTagGoesInFrontOfAPromptDictation() {
        let tagged = process("  Rename the helper.  ", promptTag: "  [dictated]  ")
        #expect(tagged.text == "[dictated] Rename the helper.")
        #expect(tagged.spoken == "Rename the helper.")
        #expect(tagged.addedPromptTag)
    }

    @Test func noTagWithoutPromptStyleOrWithABlankTag() {
        #expect(process("Rename the helper.").text == "Rename the helper.")
        let blank = process("Rename the helper.", promptTag: "   ")
        #expect(blank.text == "Rename the helper.")
        #expect(!blank.addedPromptTag)
    }

    @Test func plainStyleIgnoresTheTag() {
        let options = TextRuleOptions(pressEnterCommand: true, spokenNumbers: false, spokenDelimiters: false,
                                      promptTag: "[dictated]")
        let result = DictationRules.process("Rename the helper.", options: options, promptStyle: false)
        #expect(result.text == "Rename the helper.")
        #expect(!result.addedPromptTag)
    }

    @Test func aTagIsNeverInsertedAlone() {
        let enterOnly = process("Press enter.", promptTag: "[dictated]")
        #expect(enterOnly.text == "")
        #expect(enterOnly.pressEnter)
        #expect(!enterOnly.addedPromptTag)
    }

    @Test func macroTextIsNeverTagged() {
        let saved = VoiceMacro(command: "Blue bird", text: "Synthetic saved prompt.")
        let result = process("Blue bird", macros: [saved], promptTag: "[dictated]")
        #expect(result.text == "Synthetic saved prompt.")
        #expect(result.usedMacro && !result.addedPromptTag)
    }

    // MARK: Fitting to the cursor

    @Test func dictatedTextIsFittedToTheCursor() {
        let result = process("Which ends like this one.", before: "It ends like this one", after: ". ")
        #expect(result.text == " which ends like this one")
    }

    @Test func unknownContextOnlyTrims() {
        #expect(process("  Ends here. ", before: nil, after: nil).text == "Ends here.")
    }

    @Test func macroTextIsNotFitted() {
        let saved = VoiceMacro(command: "sign off", text: "  Synthetic Regards.\n")
        let result = process("Sign off.", macros: [saved], before: "Prefix", after: ", more")
        #expect(result.text == "Synthetic Regards.")
    }

    @Test func theTagGoesInFrontOfTheFittedText() {
        // The tag touches the text before, so the space goes before the tag; the words are fitted as usual.
        let result = process("Which one.", promptTag: "[dictated]", before: "Prefix", after: ". ")
        #expect(result.text == " [dictated] which one")
        #expect(result.addedPromptTag)
        // After an opening bracket nothing is added before the tag.
        #expect(process("Which one.", promptTag: "[dictated]", before: "(").text == "[dictated] Which one.")
        // Before a touching word the trailing space follows the words.
        #expect(process("Which one", promptTag: "[dictated]", after: "next").text == "[dictated] Which one ")
    }

    @Test func fittingComposesWithTheOtherRules() {
        let result = process("We need twenty three items. Press enter.", numbers: true, before: "Prefix, ",
                             after: " more")
        #expect(result.text == "we need 23 items")
        #expect(result.pressEnter)
    }

    // MARK: The command's edges

    /// What a trailing "press enter" takes: the separators before it, any white space or punctuation after it, and
    /// nothing that does not end the dictation.
    @Test func pressEnterIsFoundOnlyAtTheEnd() {
        let cases: [(String, String, Bool)] = [
            // Spaces, tabs, line breaks and ",", ";", ":" and "-" before it go with it; a run of them goes whole.
            ("Ship it,press enter", "Ship it", true),
            ("Ship it; press enter!", "Ship it", true),
            ("Ship it: press enter.", "Ship it", true),
            ("Ship it - press enter", "Ship it", true),
            ("Ship it, ,press enter", "Ship it", true),
            ("Ship it\npress\tenter", "Ship it", true),
            ("Ship it\r\npress\r\nenter", "Ship it", true),
            ("e\u{301},press enter", "e\u{301}", true),
            // A period is not one of them, and the command must start a word.
            ("Ship it. press enter", "Ship it.", true),
            ("Done.press enter", "Done.press enter", false),
            ("Ship itpress enter", "Ship itpress enter", false),
            ("express enter", "express enter", false),
            // Between the words: spaces, tabs, CRs and LFs only.
            ("press  enter", "", true),
            ("press\u{A0}enter", "press\u{A0}enter", false),
            // After it: white space and punctuation of any kind, but nothing else.
            ("press enter -", "", true),
            ("press enter !?\u{3000}.", "", true),
            ("press enter\u{0B}.", "", true),
            ("a, press enter\u{BB}", "a", true),
            ("press enter $", "press enter $", false),
            ("press enter \u{1F600}", "press enter \u{1F600}", false),
            ("press enter, please", "press enter, please", false),
            ("press entered", "press entered", false),
            // Only the last one goes.
            ("press enter press enter", "press enter", true),
            // Any case, as a case-insensitive regular expression reads it: "ſ" is an "s", and "ß" or "ẞ" is "ss".
            ("PRESS ENTER", "", true),
            ("pReSs eNtEr\u{2026}", "", true),
            ("Ship it, pre\u{DF} enter", "Ship it", true),
            ("Ship it, PRE\u{1E9E} ENTER", "Ship it", true),
            ("Ship it, pre\u{17F}\u{17F} enter", "Ship it", true),
            ("Ship it, pres\u{DF} enter", "Ship it, pres\u{DF} enter", false),
        ]
        for (transcript, spoken, pressEnter) in cases {
            let result = process(transcript, delimiters: false)
            #expect(result.spoken.unicodeScalars.elementsEqual(spoken.unicodeScalars) && result.pressEnter == pressEnter,
                    "\(transcript.debugDescription) gave \(result.spoken.debugDescription), \(result.pressEnter)")
        }
    }

    /// With no macros the rules go straight on, and a macro still matches only the whole dictation.
    @Test func macrosAreLookedForOnlyWhenThereAreSome() {
        let plain = process("Blue bird.")
        #expect(plain.text == "Blue bird." && !plain.usedMacro)
        let unrelated = process("Blue bird.", macros: [VoiceMacro(command: "Red fish", text: "Unused text.")])
        #expect(unrelated == plain)
        let matched = process("  blue, BIRD!  ", macros: [VoiceMacro(command: "Red fish", text: "Unused text."), macro])
        #expect(matched.text == "Synthetic replacement." && matched.usedMacro)
        #expect(!process("Blue bird and more", macros: [macro]).usedMacro)
    }
}
