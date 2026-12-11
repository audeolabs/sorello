//! No function panics, on any input. A deterministic generator builds text from the pieces the rules look at
//! (their words, punctuation, every kind of space) mixed with the Unicode that breaks naive string code: combining
//! marks, prepended scalars, joiners, emoji sequences, regional indicators, case mappings that change length and
//! canonical equivalents of ASCII. Each run checks the guarantees the contract states for every input.

use sorello_text::{CursorContext, DictationStyle, MacroKey, RuleOptions, TextRules, VoiceMacro};

/// Foundation's white space, which `process` trims (the contract's set: Unicode `White_Space` and U+200B).
fn trimmed(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{200B}')
}

/// xorshift64*: small, deterministic and good enough to cover the space.
struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    fn text(&mut self, max_pieces: usize) -> String {
        let count = self.below(max_pieces + 1);
        let mut text = String::new();
        for _ in 0..count {
            match self.below(10) {
                0..=4 => text.push_str(self.pick(WORDS)),
                5..=6 => text.push_str(self.pick(SPACES)),
                7 => text.push_str(self.pick(MARKS)),
                8 => text.push_str(self.pick(STRANGE)),
                _ => {
                    // Any scalar at all, from anywhere in the code space.
                    let value = (self.next() % 0x11_0000) as u32;
                    text.push(char::from_u32(value).unwrap_or('\u{FFFD}'));
                }
            }
        }
        text
    }
}

const WORDS: &[&str] = &[
    "quote",
    "end",
    "and",
    "open",
    "close",
    "paren",
    "Peran",
    "bracket",
    "brace",
    "curly",
    "backtick",
    "back",
    "tick",
    "double",
    "asterisk",
    "all",
    "caps",
    "on",
    "off",
    "lowercase",
    "lower",
    "case",
    "unquote",
    "of",
    "left",
    "right",
    "the",
    "a",
    "press",
    "enter",
    "Press",
    "ENTER",
    "pre\u{DF}",
    "pre\u{17F}s",
    "zero",
    "one",
    "two",
    "nine",
    "ten",
    "twelve",
    "nineteen",
    "twenty",
    "ninety",
    "hundred",
    "thousand",
    "million",
    "billion",
    "trillion",
    "oh",
    "point",
    "half",
    "percent",
    "dollars",
    "dollar",
    "cents",
    "euros",
    "bucks",
    "am",
    "pm",
    "p.m.",
    "a.m",
    "first",
    "third",
    "tenth",
    "twenty-first",
    "five-hundred",
    "--",
    "March",
    "may",
    "May",
    "step",
    "Q",
    "G",
    "K",
    "I",
    "I'm",
    "between",
    "to",
    "or",
    "42",
    "$5",
    "\u{20AC}3",
    "3:30",
    "5\u{FE0F}\u{20E3}",
    "NASA",
    "iPhone",
    "\u{C9}lan",
    "Don\u{2019}t",
    "x",
    "\u{4E09}",
    "\u{12038}",
];

const SPACES: &[&str] = &[
    " ", "  ", "\t", "\n", "\r\n", "\r", "\u{B}", "\u{C}", "\u{85}", "\u{A0}", "\u{1680}",
    "\u{2003}", "\u{200B}", "\u{2028}", "\u{2029}", "\u{202F}", "\u{205F}", "\u{3000}",
];

const MARKS: &[&str] = &[
    ".", ",", ";", ":", "!", "?", "-", "\u{2014}", "\u{2026}", "(", ")", "[", "]", "{", "}", "\"",
    "'", "`", "*", "\u{201C}", "\u{201D}", "\u{2018}", "\u{2019}", "\u{AB}", "\u{BB}", "\u{37E}",
    "\u{3002}", "$", "\u{20AC}", "%",
];

const STRANGE: &[&str] = &[
    "\u{301}",
    "\u{345}",
    "\u{600}",
    "\u{200D}",
    "\u{FE0F}",
    "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
    "\u{1F1FA}",
    "\u{1F1F8}",
    "\u{1F600}",
    "\u{DF}",
    "\u{1E9E}",
    "\u{17F}",
    "\u{130}",
    "\u{3A3}",
    "\u{FB01}",
    "\u{149}",
    "\u{390}",
    "\u{212A}",
    "\u{1FEF}",
    "\u{D55C}",
    "\u{1100}\u{1161}",
    "\u{FFFD}",
    "\u{0}",
    "\u{10FFFF}",
    "\u{E0001}",
    "\u{1D7CE}",
    "\u{661}",
    "\u{2160}",
];

fn rules(generator: &mut Generator) -> TextRules {
    let options = RuleOptions {
        press_enter_command: generator.below(2) == 0,
        spoken_numbers: generator.below(2) == 0,
        spoken_delimiters: generator.below(2) == 0,
        prompt_tag: generator.text(3),
    };
    let macros: Vec<VoiceMacro> = (0..generator.below(4))
        .map(|_| VoiceMacro {
            command: generator.text(4),
            text: generator.text(4),
        })
        .collect();
    TextRules::new(&options, &macros)
}

fn optional_text(generator: &mut Generator) -> Option<String> {
    (generator.below(4) != 0).then(|| generator.text(6))
}

#[test]
fn processing_never_panics_and_keeps_its_guarantees() {
    let mut generator = Generator(0x5EED_0F50_4E11_0001);
    for _ in 0..20_000 {
        let rules = rules(&mut generator);
        let transcript = generator.text(24);
        let before = optional_text(&mut generator);
        let after = optional_text(&mut generator);
        let context = CursorContext {
            before: before.as_deref(),
            after: after.as_deref(),
        };
        let plain = rules.process(&transcript, DictationStyle::Plain, context);
        let prompt = rules.process(&transcript, DictationStyle::Prompt, context);
        // The style changes only the tag: never whether Return is pressed, and the tag never goes in alone.
        assert_eq!(plain.press_enter, prompt.press_enter, "{transcript:?}");
        if plain.text.is_empty() {
            assert_eq!(prompt.text, "", "{transcript:?}");
        }
        // Nothing said inserts nothing, whatever the rules, macros and context.
        if trimmed(&transcript).is_empty() {
            assert_eq!(plain.text, "", "{transcript:?}");
            assert!(!plain.press_enter, "{transcript:?}");
        }
    }
}

#[test]
fn with_every_rule_off_the_text_is_the_trimmed_transcript() {
    let mut generator = Generator(0x0FF0_0FF0_0FF0_0FF1);
    let rules = TextRules::new(&RuleOptions::default(), &[]);
    for _ in 0..20_000 {
        let transcript = generator.text(24);
        let processed = rules.process(
            &transcript,
            DictationStyle::Prompt,
            CursorContext::default(),
        );
        assert_eq!(processed.text, trimmed(&transcript), "{transcript:?}");
        assert!(!processed.press_enter);
        assert!(
            transcript.contains(processed.text.as_str()),
            "{transcript:?}"
        );
    }
}

#[test]
fn numbers_never_panic_and_leave_text_without_number_words_alone() {
    let mut generator = Generator(0x1234_5678_9ABC_DEF1);
    let options = RuleOptions {
        spoken_numbers: true,
        ..RuleOptions::default()
    };
    let rules = TextRules::new(&options, &[]);
    for _ in 0..50_000 {
        let text = generator.text(24);
        let written = rules
            .process(&text, DictationStyle::Plain, CursorContext::default())
            .text;
        if !text.chars().any(|c| c.is_ascii_alphabetic()) {
            assert_eq!(written, trimmed(&text));
        }
    }
}

#[test]
fn keys_never_panic_and_ignore_punctuation_at_the_ends() {
    let mut generator = Generator(0xDEAD_BEEF_CAFE_F00D);
    for _ in 0..50_000 {
        let phrase = generator.text(12);
        let key = MacroKey::of(&phrase);
        assert_eq!(
            key,
            MacroKey::of(&format!("\u{201C} {phrase}!? ")),
            "{phrase:?}"
        );
        if key.is_empty() {
            assert_eq!(key, MacroKey::of(""));
        }
    }
}
