//! How a dictation is adjusted to the text on either side of the cursor: the spaces at its ends, the capital it starts
//! with and the mark it ends with. Every other rule is switched off, so only fitting can change the text. All text is
//! invented.

use sorello_text::{CursorContext, DictationStyle, RuleOptions, TextRules};

fn text(transcript: &str, before: Option<&str>, after: Option<&str>) -> String {
    TextRules::new(&RuleOptions::default(), &[])
        .process(
            transcript,
            DictationStyle::Plain,
            CursorContext { before, after },
        )
        .text
}

fn before(transcript: &str, before: &str) -> String {
    text(transcript, Some(before), None)
}

fn after(transcript: &str, after: &str) -> String {
    text(transcript, None, Some(after))
}

#[test]
fn unknown_context_only_trims() {
    assert_eq!(
        text("  Synthetic words. \n\t", None, None),
        "Synthetic words."
    );
    assert_eq!(text("Synthetic words.", None, None), "Synthetic words.");
}

#[test]
fn an_empty_transcript_inserts_nothing() {
    for transcript in ["", "   ", "\n\t "] {
        assert_eq!(text(transcript, None, None), "");
        assert_eq!(text(transcript, Some("Prefix"), Some(" suffix")), "");
    }
}

/// Why fitting exists: the user puts the cursor just before the full stop of something already written and keeps
/// talking.
#[test]
fn inserting_into_the_middle_of_a_sentence() {
    assert_eq!(
        text(
            "Which ends like this one.",
            Some("It ends like this one"),
            Some(". ")
        ),
        " which ends like this one"
    );
    assert_eq!(
        text("Middle words.", Some("Start of it"), Some(" end of it.")),
        " middle words"
    );
}

#[test]
fn no_space_at_the_start_or_after_white_space() {
    assert_eq!(text("synthetic", None, None), "synthetic");
    for context in ["", "Prefix ", "Prefix\n", "Prefix\t", "Prefix\u{A0}"] {
        assert_eq!(before("synthetic", context), "synthetic", "{context:?}");
    }
}

#[test]
fn a_space_after_words_and_punctuation() {
    for context in [
        "Prefix",
        "Prefix.",
        "Prefix,",
        "Prefix:",
        "Prefix)",
        "Prefix]",
        "Prefix}",
        "42",
        "-",
        "\u{2026}",
        "Prefix\u{201D}",
        "Prefix\u{2019}",
        "\u{1F399}\u{FE0F}",
    ] {
        assert_eq!(before("synthetic", context), " synthetic", "{context:?}");
    }
}

#[test]
fn no_space_after_an_opening_bracket_or_quote() {
    for context in [
        "(",
        "Prefix [",
        "Prefix {",
        "Prefix \u{201C}",
        "Prefix \u{2018}",
        "Prefix \u{AB}",
    ] {
        assert_eq!(before("synthetic", context), "synthetic", "{context:?}");
    }
}

#[test]
fn straight_quotes_open_or_close() {
    for context in ["\"", "Prefix \"", "Prefix '", "(\"", "Prefix\n\""] {
        assert_eq!(before("synthetic", context), "synthetic", "{context:?}");
    }
    for context in ["\"Prefix\"", "Prefix'", "Prefix.\""] {
        assert_eq!(before("synthetic", context), " synthetic", "{context:?}");
    }
}

#[test]
fn no_space_before_closing_punctuation() {
    for transcript in [
        ".", ", then", "; more", ": list", "! yes", "? no", ") end", "] end", "} end",
    ] {
        assert_eq!(before(transcript, "Prefix"), transcript);
    }
    assert_eq!(before("- item", "Prefix"), " - item");
}

/// Text before the cursor that leaves a sentence open makes the dictation's capital go. The rule cannot tell a name
/// from a sentence start, so a name there loses its capital too; the contract accepts that.
#[test]
fn lowercases_the_first_word_mid_sentence() {
    for context in [
        "Prefix",
        "Prefix ",
        "Prefix,",
        "Prefix, ",
        "Prefix;",
        "Prefix \u{A0}",
        "Prefix 42",
        "Prefix\u{2014}",
    ] {
        assert_eq!(
            before("Which words", context).trim_start(),
            "which words",
            "{context:?}"
        );
    }
    assert_eq!(before("A Synthetic Title", "Prefix "), "a Synthetic Title");
    assert_eq!(before("Don't stop", "Prefix "), "don't stop");
    assert_eq!(before("Don\u{2019}t stop", "Prefix "), "don\u{2019}t stop");
    assert_eq!(before("\u{C9}lan here", "Prefix "), "\u{E9}lan here");
    // A letter in any script continues the sentence. U+4E09 is also a numeral, but as a letter (Lo) it continues
    // whatever `is_number` says; `numerals_outside_the_number_categories_continue_the_sentence` tests the numerals.
    assert_eq!(before("Which words", "Prefix \u{4E09}"), " which words");
}

#[test]
fn keeps_the_capital_at_a_sentence_start() {
    for context in [
        "",
        "   ",
        "Done.",
        "Done. ",
        "Really?",
        "Wow! ",
        "Done.\" ",
        "Line\n",
        "Line\n  ",
        "Note:",
        "List:\n- ",
        "(",
        "\"",
        "Prefix-",
        "(aside) ",
        "e.g.",
    ] {
        assert_eq!(
            before("Which words", context).trim_start(),
            "Which words",
            "{context:?}"
        );
    }
}

#[test]
fn keeps_words_that_are_not_plainly_capitalized() {
    for transcript in [
        "I think so",
        "I'm here",
        "I\u{2019}ll go",
        "I'd say",
        "I've seen",
        "NASA said",
        "SwiftUI runs",
        "iPhone works",
        "\"Quoted\" words",
        "42 Words",
        "OK then",
    ] {
        assert_eq!(before(transcript, "Prefix "), transcript);
    }
}

/// When the text after the cursor already starts with a mark that closes the clause, the dictation's own final mark
/// would be a second one, so it goes.
#[test]
fn drops_punctuation_before_punctuation() {
    for context in [".", ". Next", ",", ", more", ";", ":", "!", "?", "\u{2026}"] {
        assert_eq!(after("Ends here.", context), "Ends here", "{context:?}");
    }
    assert_eq!(after("Really?", "."), "Really");
    assert_eq!(after("Wait...", "."), "Wait");
    assert_eq!(after("Ends here", "."), "Ends here");
}

/// When the sentence carries on after the cursor, a closing full stop would cut it in two and goes. A question or
/// exclamation mark carries meaning and is not touched.
#[test]
fn drops_the_period_before_a_continuation() {
    for context in [" and more", "  and more", "\u{A0}and more", " 42 more"] {
        assert_eq!(after("Ends here.", context), "Ends here", "{context:?}");
    }
    assert_eq!(after("Really?", " and more"), "Really?");
    assert_eq!(after("Wow!", " and more"), "Wow!");
    assert_eq!(after("Wait...", " and more"), "Wait...");
}

#[test]
fn keeps_punctuation_before_a_new_sentence_or_line_end() {
    assert_eq!(text("Ends here.", None, None), "Ends here.");
    for context in [
        "",
        " ",
        "\n",
        " \nNext",
        " Next",
        "  The next",
        " \"Quoted\"",
        ")",
        "\"",
        "\u{201D}",
        " - item",
    ] {
        assert_eq!(after("Ends here.", context), "Ends here.", "{context:?}");
    }
}

/// Text that would touch the next word, or an opening bracket, gets a space after it. The full stop goes only when what
/// follows is lowercase.
#[test]
fn a_space_before_a_touching_word() {
    assert_eq!(after("Ends here.", "and more"), "Ends here ");
    assert_eq!(after("Ends here.", "42"), "Ends here ");
    assert_eq!(after("Ends here.", "Next one"), "Ends here. ");
    assert_eq!(after("No period", "Next"), "No period ");
    assert_eq!(text("Middle", Some("Prefix"), Some("suffix")), " middle ");
    assert_eq!(after("Done.", "(More details.)"), "Done. ");
    assert_eq!(
        text("See", Some("Prefix "), Some("\u{201C}quoted\u{201D}")),
        "see "
    );
}

#[test]
fn a_punctuation_only_transcript_is_kept() {
    assert_eq!(text(".", Some("Prefix"), Some(".")), ".");
    assert_eq!(after("?", " and more"), "?");
}

/// Characters are compared as Swift compares them, by canonical equivalence: U+037E GREEK QUESTION MARK is a ";".
#[test]
fn context_characters_compare_by_canonical_equivalence() {
    assert_eq!(before("Which words", "Prefix\u{37E}"), " which words");
    assert_eq!(after("Ends here.", "\u{37E} more"), "Ends here");
}

/// Swift's `Character.isNumber` is `Numeric_Type`, not general category N*, so these 99 CJK and cuneiform
/// numerals, which are letters (Lo), are numbers too: a word or a number touching the cursor's right continues the
/// sentence. The list is Swift's answer (Swift 6.4.2, Unicode 16): every scalar outside N* whose one-scalar
/// `Character` has `isNumber`. Against an ordinary letter the period stays.
#[test]
fn numerals_outside_the_number_categories_continue_the_sentence() {
    const SWIFT_NUMERIC_LETTERS: [u32; 99] = [
        0x3405, 0x3483, 0x382A, 0x3B4D, 0x4E00, 0x4E03, 0x4E07, 0x4E09, 0x4E24, 0x4E5D, 0x4E8C,
        0x4E94, 0x4E96, 0x4EAC, 0x4EBF, 0x4EC0, 0x4EDF, 0x4EE8, 0x4F0D, 0x4F70, 0x4FE9, 0x5006,
        0x5104, 0x5146, 0x5169, 0x516B, 0x516D, 0x5341, 0x5343, 0x5344, 0x5345, 0x534C, 0x53C1,
        0x53C2, 0x53C3, 0x53C4, 0x56DB, 0x58F1, 0x58F9, 0x5E7A, 0x5EFE, 0x5EFF, 0x5F0C, 0x5F0D,
        0x5F0E, 0x5F10, 0x62D0, 0x62FE, 0x634C, 0x67D2, 0x6D1E, 0x6F06, 0x7396, 0x767E, 0x7695,
        0x79ED, 0x8086, 0x842C, 0x8CAE, 0x8CB3, 0x8D30, 0x920E, 0x94A9, 0x9621, 0x9646, 0x964C,
        0x9678, 0x96F6, 0xF96B, 0xF973, 0xF978, 0xF9B2, 0xF9D1, 0xF9D3, 0xF9FD, 0x12038, 0x12039,
        0x12079, 0x12226, 0x1222B, 0x1230B, 0x1230D, 0x12399, 0x20001, 0x20064, 0x200E2, 0x20121,
        0x2092A, 0x20983, 0x2098C, 0x2099C, 0x20AEA, 0x20AFD, 0x20B19, 0x22390, 0x22998, 0x23B1B,
        0x2626D, 0x2F890,
    ];
    for value in SWIFT_NUMERIC_LETTERS {
        let numeral = char::from_u32(value).expect("a scalar").to_string();
        assert_eq!(after("Ends here.", &numeral), "Ends here ", "U+{value:04X}");
    }
    // Neighbours of the numerals that Swift does not call numbers.
    for letter in ["\u{4E2D}", "\u{4E01}", "\u{12037}", "\u{F96A}"] {
        assert_eq!(after("Ends here.", letter), "Ends here.", "{letter:?}");
    }
}

/// Case is decided for the whole character, as Swift decides it: a character of more than one scalar is uppercase
/// when uppercasing leaves it unchanged and it has case. "A" with U+0345 uppercases to "AΙ", so it is not a capital,
/// though its first scalar is; "E" with a combining acute is one. A titlecase "ǅ" is neither.
#[test]
fn case_is_decided_for_the_whole_character() {
    assert_eq!(before("E\u{301}lan here", "Prefix "), "e\u{301}lan here");
    assert_eq!(before("A\u{345}bc here", "Prefix "), "A\u{345}bc here");
    assert_eq!(before("Ab\u{345}c here", "Prefix "), "ab\u{345}c here");
    assert_eq!(before("\u{1C5}emal here", "Prefix "), "\u{1C5}emal here");
    assert_eq!(after("Ends here.", "E\u{301}lan"), "Ends here. ");
    assert_eq!(after("Ends here.", "e\u{301}lan"), "Ends here ");
    assert_eq!(after("Ends here.", "A\u{345}bc"), "Ends here.");
    assert_eq!(after("Ends here.", "a\u{345}bc"), "Ends here ");
    assert_eq!(after("Ends here.", "\u{1C5}emal"), "Ends here.");
}
