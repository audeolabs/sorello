import MeetingTranscription
import Testing
import TextRules

/// `MeetingText`: a line's text, the times, and what Copy and Save… write (ARCHITECTURE.md, section 15).
@Suite("Meeting text")
struct MeetingTextTests {
    /// Every rule on, with a macro and a prompt tag.
    static let everything = TextRuleOptions(
        macros: [VoiceMacro(command: "blue bird", text: "Synthetic replacement.")], pressEnterCommand: true,
        spokenNumbers: true, spokenDelimiters: true, spokenUnits: true, spokenContacts: true,
        promptTag: "[dictated]")
    static let nothing = TextRuleOptions(pressEnterCommand: false, spokenNumbers: false, spokenDelimiters: false,
                                         promptTag: "")

    // MARK: Lines

    @Test func numbersAndUnitsApplyAsTheOptionsSay() {
        // ARCHITECTURE.md, section 1, gives this example's written form.
        #expect(MeetingText.line("twenty five microns", rules: Self.everything) == "25 μm")
        var numbers = Self.nothing
        numbers.spokenNumbers = true
        #expect(MeetingText.line("twenty five microns", rules: numbers) == "25 microns")
        #expect(MeetingText.line("twenty five microns", rules: Self.nothing) == "twenty five microns")
    }

    @Test func contactsApplyAsTheOptionsSay() {
        #expect(MeetingText.line("Write to jane at example dot com.", rules: Self.everything)
                == "Write to jane@example.com.")
        #expect(MeetingText.line("Call four one five five five five zero one two three.", rules: Self.everything)
                == "Call (415) 555-0123.")
        #expect(MeetingText.line("Write to jane at example dot com.", rules: Self.nothing)
                == "Write to jane at example dot com.")
    }

    @Test func aMacroNeverApplies() {
        #expect(MeetingText.line("Blue bird.", rules: Self.everything) == "Blue bird.")
    }

    @Test func pressEnterIsWords() {
        #expect(MeetingText.line("Ship it, press enter.", rules: Self.everything) == "Ship it, press enter.")
    }

    @Test func spokenDelimitersAreWords() {
        #expect(MeetingText.line("Quote hello end quote.", rules: Self.everything) == "Quote hello end quote.")
    }

    @Test func noPromptTag() {
        #expect(MeetingText.line("Step three.", rules: Self.everything) == "Step 3.")
    }

    // MARK: Times

    @Test(arguments: [(0.0, "0:00"), (7, "0:07"), (7.99, "0:07"), (59.999, "0:59"), (60, "1:00"), (760, "12:40"),
                      (3599.5, "59:59"), (3600, "1:00:00"), (3725, "1:02:05"), (36_000, "10:00:00")])
    func clockShowsWholeSecondsRoundedDown(seconds: Double, text: String) {
        #expect(MeetingText.clock(seconds) == text)
    }

    // MARK: The transcript

    @Test func aTranscriptIsTheHeadingThenOneLinePerTurnWithText() {
        let lines = [MeetingLine(id: 1, speaker: .me, start: 7.4, text: "Shall we begin?"),
                     MeetingLine(id: 2, speaker: .them, start: 9, text: nil),
                     MeetingLine(id: 3, speaker: .them, start: 760.9, text: "Yes, the invented plan."),
                     MeetingLine(id: 4, speaker: .me, start: 3725, text: "Thanks.")]
        let text = MeetingText.transcript(lines, heading: "Meeting transcript, an invented date") {
            $0 == .me ? "Me" : "Them"
        }
        #expect(text == """
            Meeting transcript, an invented date

            [0:07] Me: Shall we begin?
            [12:40] Them: Yes, the invented plan.
            [1:02:05] Me: Thanks.

            """)
    }

    @Test func aTranscriptWithNoTextIsTheHeadingAlone() {
        let lines = [MeetingLine(id: 1, speaker: .me, start: 1, text: nil)]
        #expect(MeetingText.transcript(lines, heading: "Heading") { _ in "Name" } == "Heading\n\n")
        #expect(MeetingText.transcript([], heading: "Heading") { _ in "Name" } == "Heading\n\n")
    }
}
