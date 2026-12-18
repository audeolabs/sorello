import Testing
import TextRules

/// The email and phone rule, a Labs experiment (ARCHITECTURE.md, section 1, "Rules, not a language model"): an email
/// address said aloud is written as one, a North American phone number in digits is written in its usual form, and
/// nothing else changes. All text is invented; the phone numbers use 555-01xx, which is set aside for fiction.
@Suite struct SpokenContactFormatterTests {
    private func check(_ cases: [(String, String)], sourceLocation: SourceLocation = #_sourceLocation) {
        for (spoken, written) in cases {
            #expect(SpokenContactFormatter.format(spoken) == written, "\(spoken)", sourceLocation: sourceLocation)
        }
    }

    private func unchanged(_ cases: [String], sourceLocation: SourceLocation = #_sourceLocation) {
        for spoken in cases {
            #expect(SpokenContactFormatter.format(spoken) == spoken, "\(spoken)", sourceLocation: sourceLocation)
        }
    }

    // MARK: Email addresses

    @Test func aSpokenAddressIsWrittenAsOne() {
        check([
            ("jane at example dot com", "jane@example.com"),
            ("My email is jane dot doe at example dot com.", "My email is jane.doe@example.com."),
            ("Send it to j underscore doe at mail dot example dot org, please",
             "Send it to j_doe@mail.example.org, please"),
            ("jane dash doe at my dash site dot io", "jane-doe@my-site.io"),
            ("jane hyphen doe at example dot co dot uk", "jane-doe@example.co.uk"),
            ("Write to team at example dot dev and jane at example dot com",
             "Write to team@example.dev and jane@example.com"),
            ("jane dot 42 dot doe at example dot com", "jane.42.doe@example.com"),
            ("Email contact at example dot com.", "Email contact@example.com."),
            ("jane at example dot at", "jane@example.at"),
            ("Email jane dot 42 at example dot com", "Email jane.42@example.com"),
            ("jane+news at example dot com", "jane+news@example.com"),
        ])
    }

    /// One plain word before "at" is as often prose as a name, so it is an address only after a word that introduces
    /// one, or when the address is all the text.
    @Test func aOneWordLocalPartNeedsAnIntroduction() {
        check([
            ("Write to support at example.io", "Write to support@example.io"),
            ("My email is jane at example dot com", "My email is jane@example.com"),
            ("cc sam at example.org", "cc sam@example.org"),
            ("contact at example dot com", "contact@example.com"),
            ("jane at example.com", "jane@example.com"),
        ])
        unchanged([
            "Learn more at example.com.",
            "Learn more at example dot com.",
            "Prices at amazon.com went up.",
            "There's a bug at github.com today",
            "It's on sale at amazon dot com.",
            "Docs at example.io now",
            "Register at example dot org today",
            "More information at example.com.",
        ])
    }

    /// The recognizer sometimes writes part of an address itself.
    @Test func writtenPartsAreKept() {
        check([
            ("jane.doe at example.com", "jane.doe@example.com"),
            ("Ask alex.morgan at example.com today", "Ask alex.morgan@example.com today"),
            ("jane at example.com.", "jane@example.com."),
            ("jane_doe at example dot com", "jane_doe@example.com"),
            ("jane @ example dot com", "jane@example.com"),
        ])
    }

    @Test func anAddressIsLowercase() {
        check([("Jane Dot Doe At Example Dot Com", "jane.doe@example.com")])
    }

    @Test func punctuationAroundAnAddressStays() {
        check([
            ("(jane at example dot com)", "(jane@example.com)"),
            ("\"jane at example dot com\"", "\"jane@example.com\""),
            ("Email jane at example dot com, or call.", "Email jane@example.com, or call."),
        ])
    }

    /// The domain ends at the last known top-level domain, so words after it stay words.
    @Test func theDomainEndsAtItsTopLevelDomain() {
        check([
            ("Email jane at example dot com dot and more", "Email jane@example.com dot and more"),
            ("Email jane at example dot com dot whatever", "Email jane@example.com dot whatever"),
        ])
    }

    /// "at" in prose: no domain after it, a domain without a known ending, or a word before it that is prose.
    @Test func proseWithAtStays() {
        unchanged([
            "Meet me at the office.",
            "We arrived at home dot by dot.",
            "jane at example dot banana",
            "jane at example",
            "Look at example dot com",
            "Email me at example dot com",
            "I'm at example dot com",
            "It is at example dot com",
            "at example dot com",
            "jane at dot com",
            "jane at example dot. com",
            "jane, at example dot com",
            "jane dot at example dot com",
            "Email 42 at example dot com",
            "to jane at at dot com",
            "(dot at example dot com)",
            "\"dash at example dot com\"",
            "Email jane..doe at example dot com",
            "Email @jane at example dot com",
            "Email Émile at example dot com",
            "Email jane at example dot comé",
            "Email jane at example dot com/",
        ])
    }

    @Test func aWrittenAddressStays() {
        unchanged(["jane@example.com", "Write to jane.doe@example.org."])
    }

    // MARK: Phone numbers

    /// Written as the recognizer writes a number: one run, hyphens, two dots, or the area code in parentheses.
    @Test func tenDigitsAreAPhoneNumber() {
        check([
            ("Call me at 4155550123.", "Call me at (415) 555-0123."),
            ("4155550123", "(415) 555-0123"),
            ("415-555-0123", "(415) 555-0123"),
            ("415-5550123", "(415) 555-0123"),
            ("415.555.0123", "(415) 555-0123"),
            ("(415) 555-0123", "(415) 555-0123"),
            ("(415)555-0123", "(415) 555-0123"),
        ])
    }

    /// Groups separated by spaces or commas are a list of numbers, and one "." is a decimal point.
    @Test func listsAndDecimalsStay() {
        unchanged([
            "415 555 0123",
            "Call 415, 555, 0123 today",
            "Sizes 250, 500, 1000 mL",
            "I scored 300 450 2000 points",
            "1 250 500 1000",
            "415.5550123 meters",
            "415555.0123",
            "(415) 555.0123",
        ])
    }

    @Test func aCountryCodeOfOneIsKept() {
        check([
            ("14155550123", "+1 (415) 555-0123"),
            ("+1 415-555-0123", "+1 (415) 555-0123"),
            ("+14155550123", "+1 (415) 555-0123"),
            ("1-415-555-0123", "+1 (415) 555-0123"),
            ("1-800-5550142", "+1 (800) 555-0142"),
            ("1.415.555.0123", "+1 (415) 555-0123"),
            ("+1 (415) 555-0123", "+1 (415) 555-0123"),
        ])
    }

    /// Only a number that could be dialled in North America: its area code and exchange start with 2 to 9.
    @Test func otherDigitsStay() {
        unchanged([
            "1234567890",
            "4150550123",
            "Order 415555012",
            "41555501234",
            "Order 4155550123456",
            "$4155550123",
            "v4155550123",
            "4155550123x",
            "4,155,550,123",
            "3.4155550123",
            "415 555 01234",
            "1 2 3",
            "Room 415, floor 5",
            "4155550123.5",
            "-4155550123",
            "Her number (4155550123) is new",
            "4155550123.sales@example.org",
            "4155550123-b",
            "4155550123+tag@example.com",
            "4155550123/2",
            "4155550123.pdf",
            "#4155550123",
            "id=4155550123",
            "¥4155550123",
            "+91 9876543210",
            "+44 2079460958",
        ])
    }

    @Test func emailAndPhoneTogether() {
        check([
            ("Email jane at example dot com or 415-555-0123.", "Email jane@example.com or (415) 555-0123."),
            ("Email sales dot 4155550123 at example dot org", "Email sales.4155550123@example.org"),
        ])
    }

    @Test func textWithNeitherComesBackUnchanged() {
        unchanged(["", "Hello there.", "  spaced  out  ", "Add 5 mL at 37 °C."])
    }
}
