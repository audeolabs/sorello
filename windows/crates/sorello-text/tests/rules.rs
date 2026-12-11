//! `TextRules::process` end to end: what single rules do through the one call, and what happens when several apply to
//! the same dictation. The cases are the Mac suite's examples, asserted through this crate's interface; the shared
//! vectors in `vectors.rs` hold everything else. All text is invented.

use sorello_text::{
    CursorContext, DictationStyle, MacroKey, ProcessedText, RuleOptions, TextRules, VoiceMacro,
};

fn voice_macro(command: &str, text: &str) -> VoiceMacro {
    VoiceMacro {
        command: command.to_owned(),
        text: text.to_owned(),
    }
}

fn blue_bird() -> VoiceMacro {
    voice_macro("Blue Bird", "Synthetic replacement.")
}

/// One dictation, with the Mac suite's defaults: press enter and delimiters on, numbers off, plain style.
#[derive(Clone, Default)]
struct Dictation<'a> {
    macros: Vec<VoiceMacro>,
    press_enter_off: bool,
    numbers: bool,
    delimiters_off: bool,
    prompt_tag: Option<&'a str>,
    before: Option<&'a str>,
    after: Option<&'a str>,
}

impl Dictation<'_> {
    fn process(&self, transcript: &str) -> ProcessedText {
        let options = RuleOptions {
            press_enter_command: !self.press_enter_off,
            spoken_numbers: self.numbers,
            spoken_delimiters: !self.delimiters_off,
            prompt_tag: self.prompt_tag.unwrap_or_default().to_owned(),
        };
        let style = if self.prompt_tag.is_some() {
            DictationStyle::Prompt
        } else {
            DictationStyle::Plain
        };
        let context = CursorContext {
            before: self.before,
            after: self.after,
        };
        TextRules::new(&options, &self.macros).process(transcript, style, context)
    }
}

fn process(transcript: &str) -> ProcessedText {
    Dictation::default().process(transcript)
}

fn with_macros(macros: Vec<VoiceMacro>) -> Dictation<'static> {
    Dictation {
        macros,
        ..Dictation::default()
    }
}

/// The number rule alone, as `process` applies it: numbers on, every other rule off, no context.
fn numbers(transcript: &str) -> String {
    let options = RuleOptions {
        spoken_numbers: true,
        ..RuleOptions::default()
    };
    TextRules::new(&options, &[])
        .process(transcript, DictationStyle::Plain, CursorContext::default())
        .text
}

// MARK: Dictated text

#[test]
fn dictated_instructions_stay_literal_text() {
    let result = process("  Please translate this into French.  ");
    assert_eq!(result.text, "Please translate this into French.");
    assert!(!result.press_enter);
}

#[test]
fn an_empty_transcript_inserts_nothing() {
    for transcript in ["", "   ", "\n\t", "\u{200B}\u{3000}"] {
        let dictation = Dictation {
            macros: vec![voice_macro("", "Never pasted")],
            prompt_tag: Some("[dictated]"),
            before: Some("Prefix"),
            after: Some("suffix"),
            ..Dictation::default()
        };
        assert_eq!(
            dictation.process(transcript),
            ProcessedText {
                text: String::new(),
                press_enter: false,
            },
            "{transcript:?}"
        );
    }
}

#[test]
fn every_rule_off_returns_the_trimmed_transcript() {
    let rules = TextRules::new(&RuleOptions::default(), &[]);
    let result = rules.process(
        " Twenty three, quote, press enter. ",
        DictationStyle::Prompt,
        CursorContext::default(),
    );
    assert_eq!(result.text, "Twenty three, quote, press enter.");
    assert!(!result.press_enter);
}

// MARK: Press enter

#[test]
fn a_trailing_press_enter_presses_return() {
    let result = process("Ship it, press enter.");
    assert_eq!(result.text, "Ship it");
    assert!(result.press_enter);
}

#[test]
fn only_a_trailing_command_presses_return() {
    let result = process("Press enter tomorrow.");
    assert!(!result.press_enter);
    assert_eq!(result.text, "Press enter tomorrow.");
}

#[test]
fn press_enter_alone_is_return_with_no_text() {
    let result = process("Press Enter");
    assert_eq!(result.text, "");
    assert!(result.press_enter);
}

#[test]
fn a_disabled_command_stays_in_the_text() {
    let dictation = Dictation {
        macros: vec![blue_bird()],
        press_enter_off: true,
        ..Dictation::default()
    };
    let result = dictation.process("Blue bird press enter.");
    assert_eq!(result.text, "Blue bird press enter.");
    assert!(!result.press_enter);
}

/// Exactly which characters go with a closing "press enter", and which strings are not one. Every other rule is off, so
/// the text is exactly what is left.
#[test]
fn press_enter_is_found_only_at_the_end() {
    let cases: &[(&str, &str, bool)] = &[
        // Separators before the command are removed with it, however many there are.
        ("Ship it,press enter", "Ship it", true),
        ("Ship it; press enter!", "Ship it", true),
        ("Ship it: press enter.", "Ship it", true),
        ("Ship it - press enter", "Ship it", true),
        ("Ship it, ,press enter", "Ship it", true),
        ("Ship it\npress\tenter", "Ship it", true),
        ("Ship it\r\npress\r\nenter", "Ship it", true),
        ("e\u{301},press enter", "e\u{301}", true),
        // A full stop is not a separator, and "press" glued to the word before does not count.
        ("Ship it. press enter", "Ship it.", true),
        ("Done.press enter", "Done.press enter", false),
        ("Ship itpress enter", "Ship itpress enter", false),
        ("express enter", "express enter", false),
        // The gap between "press" and "enter" may only be ASCII spaces, tabs and line breaks.
        ("press  enter", "", true),
        ("press\u{A0}enter", "press\u{A0}enter", false),
        // Anything after "enter" other than white space and punctuation means the command did not end the text.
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
        // Letter case is ignored the way the Mac's case-insensitive pattern ignores it, long s and sharp s included.
        ("PRESS ENTER", "", true),
        ("pReSs eNtEr\u{2026}", "", true),
        ("Ship it, pre\u{DF} enter", "Ship it", true),
        ("Ship it, PRE\u{1E9E} ENTER", "Ship it", true),
        ("Ship it, pre\u{17F}\u{17F} enter", "Ship it", true),
        (
            "Ship it, pres\u{DF} enter",
            "Ship it, pres\u{DF} enter",
            false,
        ),
    ];
    let dictation = Dictation {
        delimiters_off: true,
        ..Dictation::default()
    };
    for &(transcript, left, press_enter) in cases {
        let result = dictation.process(transcript);
        assert_eq!(
            (result.text.as_str(), result.press_enter),
            (left, press_enter),
            "{transcript:?}"
        );
    }
}

// MARK: Macros

#[test]
fn a_macro_replaces_the_whole_phrase() {
    let dictation = with_macros(vec![blue_bird()]);
    assert_eq!(
        dictation.process("BLUE BIRD!").text,
        "Synthetic replacement."
    );
    assert_eq!(
        dictation.process("Blue bird tomorrow.").text,
        "Blue bird tomorrow."
    );
    assert_eq!(
        dictation.process("Blue bird and more"),
        process("Blue bird and more")
    );
}

#[test]
fn a_macro_composes_with_press_enter() {
    // The command is removed before the macro is looked up, so the rest is exactly the macro's command.
    let result = with_macros(vec![blue_bird()]).process("Blue bird, press enter!");
    assert_eq!(result.text, "Synthetic replacement.");
    assert!(result.press_enter);
}

#[test]
fn a_macro_wins_over_spoken_delimiters_and_numbers() {
    let quoted = with_macros(vec![voice_macro(
        "Quote hello end quote",
        "Synthetic macro text.",
    )]);
    let result = quoted.process("Quote hello, end quote.");
    assert_eq!(result.text, "Synthetic macro text.");

    let numbered = Dictation {
        macros: vec![voice_macro(
            "Template twenty",
            "Synthetic text with twenty words.",
        )],
        numbers: true,
        ..Dictation::default()
    };
    // A command with a number word still matches.
    let result = numbered.process("Template twenty.");
    assert_eq!(result.text, "Synthetic text with twenty words.");
}

#[test]
fn a_macro_with_empty_text_is_a_deliberate_nothing() {
    let result = with_macros(vec![voice_macro("clear", "")]).process("Clear.");
    assert_eq!(result.text, "");
    assert!(!result.press_enter);
}

#[test]
fn the_first_matching_macro_wins() {
    let dictation = with_macros(vec![voice_macro("x", "first"), voice_macro("X!", "second")]);
    assert_eq!(dictation.process("x").text, "first");
}

#[test]
fn a_macro_whose_command_cannot_be_said_never_matches() {
    let dictation = with_macros(vec![
        voice_macro("?!", "Never typed."),
        voice_macro("  ", "Never typed."),
    ]);
    for transcript in ["!!!", "?", ""] {
        assert_eq!(
            dictation.process(transcript),
            process(transcript),
            "{transcript:?}"
        );
    }
}

#[test]
fn macros_match_only_the_whole_dictation() {
    let plain = process("Blue bird.");
    assert_eq!(plain.text, "Blue bird.");
    let unrelated =
        with_macros(vec![voice_macro("Red fish", "Unused text.")]).process("Blue bird.");
    assert_eq!(unrelated, plain);
    let matched = with_macros(vec![voice_macro("Red fish", "Unused text."), blue_bird()])
        .process("  blue, BIRD!  ");
    assert_eq!(matched.text, "Synthetic replacement.");
}

#[test]
fn macro_text_is_not_fitted_or_tagged() {
    let dictation = Dictation {
        macros: vec![voice_macro("sign off", "  Synthetic Regards.\n")],
        prompt_tag: Some("[dictated]"),
        before: Some("Prefix"),
        after: Some(", more"),
        ..Dictation::default()
    };
    let result = dictation.process("Sign off.");
    assert_eq!(result.text, "Synthetic Regards.");
}

/// The rules are a snapshot: the macros and options they were built from can change without changing them.
#[test]
fn the_rules_are_a_snapshot() {
    let mut options = RuleOptions {
        prompt_tag: "[dictated]".to_owned(),
        ..RuleOptions::default()
    };
    let mut macros = vec![blue_bird()];
    let rules = TextRules::new(&options, &macros);
    options.prompt_tag = "[changed]".to_owned();
    macros[0].text = "Changed.".to_owned();
    macros.clear();
    assert_eq!(
        rules
            .process("Blue bird", DictationStyle::Plain, CursorContext::default())
            .text,
        "Synthetic replacement."
    );
    assert_eq!(
        rules
            .process("Words", DictationStyle::Prompt, CursorContext::default())
            .text,
        "[dictated] Words"
    );
}

#[test]
fn the_rules_can_be_shared_across_threads() {
    fn shareable<T: Send + Sync + Clone + 'static>() {}
    shareable::<TextRules>();
    shareable::<MacroKey>();
}

// MARK: Macro keys

#[test]
fn a_key_ignores_case_punctuation_and_the_ends() {
    assert_eq!(MacroKey::of("  Blue, Bird! "), MacroKey::of("blue bird"));
    assert_eq!(MacroKey::of("CAFÉ"), MacroKey::of("café"));
    assert_eq!(MacroKey::of("Sign-off."), MacroKey::of("signoff"));
    assert_eq!(MacroKey::of("\u{C9}COLE."), MacroKey::of("\u{E9}cole"));
}

#[test]
fn a_key_keeps_inner_spacing_and_drops_punctuation_anywhere() {
    assert_eq!(
        MacroKey::of("\u{201C}Blue\u{201D}  bird"),
        MacroKey::of("blue  bird")
    );
    assert_ne!(MacroKey::of("blue  bird"), MacroKey::of("blue bird"));
    assert_eq!(MacroKey::of("(blue) (bird)"), MacroKey::of("blue bird"));
    assert_eq!(MacroKey::of("blue\u{2014}bird"), MacroKey::of("bluebird"));
    assert_eq!(MacroKey::of("blue\tbird\n"), MacroKey::of("blue\tbird"));
    assert_ne!(MacroKey::of("blue\tbird"), MacroKey::of("blue bird"));
}

#[test]
fn keys_compare_by_canonical_equivalence() {
    assert_eq!(MacroKey::of("a\u{301}!"), MacroKey::of("\u{E1}"));
    assert_eq!(MacroKey::of("Cafe\u{301}"), MacroKey::of("CAF\u{C9}"));
    // Lowercased one scalar at a time, with no final-sigma rule.
    assert_eq!(
        MacroKey::of("\u{39F}\u{394}\u{39F}\u{3A3}"),
        MacroKey::of("\u{3BF}\u{3B4}\u{3BF}\u{3C3}")
    );
    assert_ne!(
        MacroKey::of("\u{39F}\u{394}\u{39F}\u{3A3}"),
        MacroKey::of("\u{3BF}\u{3B4}\u{3BF}\u{3C2}")
    );
    // Foundation's white space includes the zero-width space at the ends.
    assert_eq!(MacroKey::of("Blue bird\u{200B}"), MacroKey::of("blue bird"));
    assert_ne!(MacroKey::of("Blue\u{200B}bird"), MacroKey::of("blue bird"));
}

#[test]
fn a_command_of_only_punctuation_has_no_key() {
    assert!(MacroKey::of("?!").is_empty());
    assert!(MacroKey::of("   ").is_empty());
    assert!(MacroKey::of("").is_empty());
    assert!(!MacroKey::of(" a ").is_empty());
}

// MARK: Spoken numbers

#[test]
fn spoken_numbers_follow_their_setting() {
    let enabled = Dictation {
        numbers: true,
        ..Dictation::default()
    }
    .process("Step three takes twenty minutes.");
    assert_eq!(enabled.text, "Step 3 takes 20 minutes.");
    assert_eq!(
        process("Step three takes twenty minutes.").text,
        "Step three takes twenty minutes."
    );
}

/// A two-word ordinal becomes one token, and the next word's rule sees that token rather than the two words.
#[test]
fn ordinals_see_the_words_before_them_as_rewritten() {
    let cases = [
        ("twenty first twenty second", "21st 22nd"),
        ("the twenty first, twenty second", "the 21st, 22nd"),
        ("the twenty first tenth", "the 21st 10th"),
        ("march fourth twenty first", "March 4th 21st"),
        // A tens word straight after a number word belongs to a year; "a" before an ordinal makes it a fraction.
        ("twenty twenty first quarter", "2020 first quarter"),
        ("nineteen twenty-first", "19 twenty-first"),
        ("twenty-first and a tenth", "21st and a tenth"),
    ];
    for (spoken, written) in cases {
        assert_eq!(numbers(spoken), written, "{spoken}");
    }
}

/// Whether the full stop of "p.m." survives depends on what comes next: it stays when a sentence ends there.
#[test]
fn a_clock_times_period_looks_at_the_word_after_it() {
    let cases = [
        ("at three p.m. then we left", "at 3 PM then we left"),
        ("at three p.m. Then we left", "at 3 PM. Then we left"),
        ("at five p.m. Monday", "at 5 PM. Monday"),
        ("at five p.m. monday", "at 5 PM monday"),
        ("meet at five p.m.", "meet at 5 PM."),
        ("three pm. ten pm. Done", "3 PM. 10 PM. Done"),
    ];
    for (spoken, written) in cases {
        assert_eq!(numbers(spoken), written, "{spoken}");
    }
}

/// Each number takes its own suffix or cents, left to right, and a joined pair is not joined again.
#[test]
fn suffixes_join_in_turn() {
    let cases = [
        ("five percent ten percent", "5% 10%"),
        (
            "twelve thirty pm, five percent, two thousand dollars",
            "12:30 PM, 5%, $2,000",
        ),
        ("two dollars and thirty seven cents.", "$2.37."),
        (
            "twenty dollars and five cents and three dollars and ten cents",
            "$20.05 and $3.10",
        ),
        ("five-hundred twenty-three", "523"),
        ("Forty-Two", "42"),
        ("twenty--one", "twenty--one"),
        ("-five", "-five"),
    ];
    for (spoken, written) in cases {
        assert_eq!(numbers(spoken), written, "{spoken}");
    }
}

/// A letter label is compared canonically, as Swift's sets compare: U+212A KELVIN SIGN is a "K". It is kept as
/// written.
#[test]
fn a_letter_label_compares_by_canonical_equivalence() {
    assert_eq!(numbers("four \u{212A}"), "4\u{212A}");
    assert_eq!(numbers("\u{212A} three"), "\u{212A}3");
}

#[test]
fn the_largest_numbers_are_written_without_overflow() {
    assert_eq!(
        numbers("ninety nine hundred trillion nine hundred ninety nine billion"),
        "9,900,999,000,000,000"
    );
    assert_eq!(
        numbers(
            "nine nine nine nine nine nine nine nine nine nine nine nine nine nine nine nine nine nine nine nine nine"
        ),
        "999999999999999999999"
    );
}

// MARK: Spoken delimiters

/// Every way the recognizer writes "paren" opens and closes a bracket; near misses stay words.
#[test]
fn paren_has_eight_spellings() {
    for spelling in [
        "paran", "paren", "peran", "peren", "parran", "parren", "perran", "perren", "Paran",
        "PERREN",
    ] {
        assert_eq!(
            process(&format!("open {spelling} a close {spelling}")).text,
            "(a)",
            "{spelling}"
        );
    }
    for other in ["parrran", "pirren", "parens", "pran"] {
        let text = format!("open {other} a close {other}");
        assert_eq!(process(&text).text, text, "{other}");
    }
    assert_eq!(process("open paren, a close paran.").text, "(a).");
}

#[test]
fn delimiters_compose_with_press_enter() {
    let submitted = process("quote ship it end quote press enter");
    assert_eq!(submitted.text, "\"ship it\"");
    assert!(submitted.press_enter);
    let lowercased = process("All lowercase Make Check, press enter.");
    assert_eq!(lowercased.text, "make check");
    assert!(lowercased.press_enter);
}

#[test]
fn every_rule_composes() {
    let dictation = Dictation {
        numbers: true,
        prompt_tag: Some("[dictated]"),
        ..Dictation::default()
    };
    let result = dictation.process("Set quote twenty five percent end quote, press enter.");
    assert_eq!(result.text, "[dictated] Set \"25%\"");
    assert!(result.press_enter);
}

// MARK: Prompt tag

#[test]
fn the_prompt_tag_goes_in_front_of_a_prompt_dictation() {
    let tagged = Dictation {
        prompt_tag: Some("  [dictated]  "),
        ..Dictation::default()
    }
    .process("  Rename the helper.  ");
    assert_eq!(tagged.text, "[dictated] Rename the helper.");
}

#[test]
fn no_tag_without_prompt_style_or_with_a_blank_tag() {
    assert_eq!(process("Rename the helper.").text, "Rename the helper.");
    let blank = Dictation {
        prompt_tag: Some("   "),
        ..Dictation::default()
    }
    .process("Rename the helper.");
    assert_eq!(blank.text, "Rename the helper.");
}

#[test]
fn plain_style_ignores_the_tag() {
    let options = RuleOptions {
        prompt_tag: "[dictated]".to_owned(),
        ..RuleOptions::default()
    };
    let result = TextRules::new(&options, &[]).process(
        "Rename the helper.",
        DictationStyle::Plain,
        CursorContext::default(),
    );
    assert_eq!(result.text, "Rename the helper.");
}

#[test]
fn a_tag_is_never_inserted_alone() {
    let enter_only = Dictation {
        prompt_tag: Some("[dictated]"),
        ..Dictation::default()
    }
    .process("Press enter.");
    assert_eq!(enter_only.text, "");
    assert!(enter_only.press_enter);
}

#[test]
fn macro_text_is_never_tagged() {
    let dictation = Dictation {
        macros: vec![voice_macro("Blue bird", "Synthetic saved prompt.")],
        prompt_tag: Some("[dictated]"),
        ..Dictation::default()
    };
    let result = dictation.process("Blue bird");
    assert_eq!(result.text, "Synthetic saved prompt.");
}

// MARK: Fitting to the cursor, through every rule

#[test]
fn dictated_text_is_fitted_to_the_cursor() {
    let dictation = Dictation {
        before: Some("It ends like this one"),
        after: Some(". "),
        ..Dictation::default()
    };
    assert_eq!(
        dictation.process("Which ends like this one.").text,
        " which ends like this one"
    );
}

#[test]
fn the_tag_goes_in_front_of_the_fitted_text() {
    // The space at the start belongs in front of the tag, since the tag meets the text before; the words keep their own
    // fitting.
    let tagged = |before: Option<&'static str>, after: Option<&'static str>, transcript: &str| {
        Dictation {
            prompt_tag: Some("[dictated]"),
            before,
            after,
            ..Dictation::default()
        }
        .process(transcript)
    };
    let result = tagged(Some("Prefix"), Some(". "), "Which one.");
    assert_eq!(result.text, " [dictated] which one");
    // Straight after "(" the tag needs no space.
    assert_eq!(
        tagged(Some("("), None, "Which one.").text,
        "[dictated] Which one."
    );
    // A space at the end goes after the words, which is where the following word is touched.
    assert_eq!(
        tagged(None, Some("next"), "Which one").text,
        "[dictated] Which one "
    );
}

#[test]
fn fitting_composes_with_the_other_rules() {
    let dictation = Dictation {
        numbers: true,
        before: Some("Prefix, "),
        after: Some(" more"),
        ..Dictation::default()
    };
    let result = dictation.process("We need twenty three items. Press enter.");
    assert_eq!(result.text, "we need 23 items");
    assert!(result.press_enter);
}
