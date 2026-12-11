//! Turns the recognizer's transcript into the text Sorello inserts: number words as digits, spoken brackets and quotes
//! as marks, voice macros, a closing "press enter", the prompt-style tag, and fitting to the text around the cursor.
//! Each is a fixed rule, with no language model. Whatever the user dictates is inserted as text; the only words that
//! cause anything else are a closing "press enter" and a dictation that is exactly a macro's command.
//!
//! The behaviour is the Mac's `TextRules`, held to it by the shared vectors in `Tests/Vectors`.
#![forbid(unsafe_code)]

mod chars;
mod delimiters;
mod fitting;
mod numbers;
mod press_enter;

use chars::{is_punctuation_scalar, is_trimmed_space, trim};

/// The user's switches and prompt tag, as the settings hold them. The default turns every rule off and has no tag.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RuleOptions {
    /// Whether a dictation ending in "press enter" loses those words and has Return pressed after its text.
    pub press_enter_command: bool,
    /// Whether number words are written as digits.
    pub spoken_numbers: bool,
    /// Whether spoken pairs ("open paren … close paren", "all caps … all caps off") become their marks or a change of
    /// case.
    pub spoken_delimiters: bool,
    /// Text written in front of a prompt-style dictation, telling the model that reads it that it was spoken. Its ends
    /// are trimmed when the rules are built, and one that is then empty is not written.
    pub prompt_tag: String,
}

/// A command the user says and the saved text Sorello inserts in its place.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct VoiceMacro {
    /// What the user says, compared by its [`MacroKey`].
    pub command: String,
    /// The text to insert, with its ends trimmed. An empty text is allowed: saying the command then inserts nothing, on
    /// purpose.
    pub text: String,
}

/// What a command and a transcript are reduced to before they are compared: lowercase, no punctuation anywhere, no
/// white space at the ends, and the spaces between words exactly as they were. Keys are equal when the phrases would be
/// heard as the same command; two Unicode spellings of one text (a precomposed "é" or "e" with a combining accent) give
/// equal keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MacroKey(String);

impl MacroKey {
    /// The key of `phrase`: each scalar lowercased by its full mapping, without context; punctuation (general
    /// category P*) dropped wherever it is; white space dropped at the ends.
    pub fn of(phrase: &str) -> Self {
        let mut key = String::with_capacity(phrase.len());
        // Leading white space is never pushed. Trailing white space is pushed but cut off at the end, by truncating to
        // just after the last scalar that is neither white space nor punctuation.
        let mut end = 0;
        for scalar in phrase.chars().flat_map(char::to_lowercase) {
            if is_punctuation_scalar(scalar) {
                continue;
            }
            let space = is_trimmed_space(scalar);
            if space && end == 0 {
                continue;
            }
            key.push(scalar);
            if !space {
                end = key.len();
            }
        }
        key.truncate(end);
        // Kept in normalization form C, so equal keys are equal strings.
        MacroKey(chars::canonical(&key).into_owned())
    }

    /// True when the phrase has nothing but punctuation and white space, so no transcript can ever match it.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// How a dictation was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DictationStyle {
    /// Plain dictation.
    #[default]
    Plain,
    /// Dictation meant for an AI model: the prompt tag is written in front.
    Prompt,
}

/// The neighbourhood of the cursor, as far as the inserter managed to read it. The rules look at only a handful of
/// characters on each side and store nothing. With both sides unknown, the default, the dictation is only trimmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CursorContext<'a> {
    /// The text just before the cursor (the selection's start), `None` when it could not be read.
    pub before: Option<&'a str>,
    /// The text just after the cursor (the selection's end), `None` when it could not be read.
    pub after: Option<&'a str>,
}

/// The result of the rules for one transcript, in the form the inserter needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessedText {
    /// The text to insert. It can be empty with nothing gone wrong: the user said nothing but the Return command, or
    /// said a command whose saved text is blank.
    pub text: String,
    /// Whether Return is pressed after `text`; it can be pressed with no text at all.
    pub press_enter: bool,
}

/// The user's text rules, frozen when a dictation starts. Building it copies everything it needs, so later edits
/// to the settings or the macros change nothing for a dictation that holds it.
#[derive(Clone, Debug)]
pub struct TextRules {
    /// As given, with the prompt tag trimmed.
    options: RuleOptions,
    /// Each macro with a key that can be said, in the order given, with its text trimmed.
    macros: Vec<(MacroKey, String)>,
}

impl TextRules {
    /// The rules `options` and `macros` say now. Macros are checked in the order given, and the first whose key
    /// matches wins; a macro whose key is empty can never match.
    pub fn new<'a>(
        options: &RuleOptions,
        macros: impl IntoIterator<Item = &'a VoiceMacro>,
    ) -> Self {
        let macros = macros
            .into_iter()
            .map(|saved| (MacroKey::of(&saved.command), trim(&saved.text).to_owned()))
            .filter(|(key, _)| !key.is_empty())
            .collect();
        let options = RuleOptions {
            prompt_tag: trim(&options.prompt_tag).to_owned(),
            ..*options
        };
        TextRules { options, macros }
    }

    /// What to insert for `transcript`. In order: the ends are trimmed and a closing "press enter" taken off; if what
    /// is left is exactly a macro's command, that macro's text is the answer. Otherwise numbers, then spoken pairs, are
    /// rewritten as their switches say, and the result is fitted to `context`, behind the tag in prompt style.
    pub fn process(
        &self,
        transcript: &str,
        style: DictationStyle,
        context: CursorContext<'_>,
    ) -> ProcessedText {
        let mut spoken = trim(transcript);
        let mut press_enter = false;
        if self.options.press_enter_command
            && let Some(start) = press_enter::trailing_command(spoken)
        {
            spoken = trim(&spoken[..start]);
            press_enter = true;
        }

        if !self.macros.is_empty() {
            let key = MacroKey::of(spoken);
            if let Some((_, text)) = self.macros.iter().find(|(command, _)| *command == key) {
                return ProcessedText {
                    text: text.clone(),
                    press_enter,
                };
            }
        }

        let numbered = if self.options.spoken_numbers {
            numbers::format(spoken)
        } else {
            spoken.to_owned()
        };
        let dictated = if self.options.spoken_delimiters {
            delimiters::format(&numbered)
        } else {
            numbered
        };
        let tag = match style {
            DictationStyle::Prompt => self.options.prompt_tag.as_str(),
            DictationStyle::Plain => "",
        };
        ProcessedText {
            text: fitting::fit(&dictated, tag, context.before, context.after),
            press_enter,
        }
    }
}
