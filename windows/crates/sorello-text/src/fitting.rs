//! Adjusts a dictation to where it lands. The recognizer writes each dictation as if it were a sentence of its own,
//! with a capital and a closing mark; dropped into the middle of a sentence, those are wrong, and so may be the spaces
//! at either end. This reads a few characters either side of the cursor and corrects all three.

use crate::chars::{
    characters, first, is_horizontal_space, is_letter, is_lowercase, is_newline, is_number,
    is_one_of, is_uppercase, is_whitespace, last, lowercase, same, trim,
};

const CLOSING_PUNCTUATION: &[char] = &['.', ',', ';', ':', '!', '?', ')', ']', '}'];
const OPENING_CHARACTERS: &[char] = &['(', '[', '{', '\u{201C}', '\u{2018}', '\u{AB}'];
const STRAIGHT_QUOTES: &[char] = &['"', '\''];
/// Marks that leave a sentence open: a dictation after one of them, or after a letter or a number, continues it.
const CONTINUING_PUNCTUATION: &[char] = &[',', ';', '\u{2014}'];
/// Marks that, right after the cursor, already close what the dictation says, so its own final mark is dropped.
const FOLLOWING_PUNCTUATION: &[char] = &['.', ',', ';', ':', '!', '?', '\u{2026}'];
const FINAL_PUNCTUATION: &[char] = &['.', ',', ';', ':', '!', '?', '\u{2026}'];
const APOSTROPHES: &[char] = &['\'', '\u{2019}'];

/// `words`, trimmed and adjusted to `before` and `after`: lowercased at the start when the sentence goes on, without a
/// final mark that the following text makes redundant, and with a space at either end where it would otherwise touch a
/// word. A non-empty `prefix` goes in front with one space. Since the prefix then sits against the text before, it is
/// the prefix that is checked for a leading space, while case and the final mark are still judged on `words`. If
/// `words` is empty the result is empty, prefix and all.
pub(crate) fn fit(words: &str, prefix: &str, before: Option<&str>, after: Option<&str>) -> String {
    let mut text = trim(words).to_owned();
    if text.is_empty() {
        return text;
    }
    if before.is_some_and(continues_sentence) {
        text = lowercasing_first_word(&text);
    }
    let mut trailing = "";
    if let Some(after) = after {
        match following(after) {
            Following::Punctuation => text = dropping_final(&text, FINAL_PUNCTUATION),
            Following::Continuation { touching } => {
                // Only a single closing period goes. An ellipsis, a question or an exclamation says something.
                if ends_with_periods(&text) == 1 {
                    text = dropping_final(&text, &['.']);
                }
                if touching {
                    trailing = " ";
                }
            }
            Following::Separate => trailing = " ",
            Following::Other => {}
        }
    }
    if !prefix.is_empty() {
        text = format!("{prefix} {text}");
    }
    let leading = if before.is_some_and(|before| needs_leading_space(&text, before)) {
        " "
    } else {
        ""
    };
    format!("{leading}{text}{trailing}")
}

// MARK: Before

/// Whether the dictation continues a sentence: on the cursor's line, the nearest character before it that is not a
/// space or tab is a letter, a number, or a mark that leaves a sentence open.
fn continues_sentence(before: &str) -> bool {
    characters(before)
        .rev()
        .find(|character| !is_horizontal_space(character))
        .is_some_and(|last| {
            !is_newline(last)
                && (is_letter(last) || is_number(last) || is_one_of(last, CONTINUING_PUNCTUATION))
        })
}

/// `text` with its first letter lowercased when the first word is capitalized only because it began the dictation: one
/// capital followed by lowercase letters. Acronyms, names written with inner capitals and the pronoun "I" (with its
/// contractions) keep theirs.
fn lowercasing_first_word(text: &str) -> String {
    let word: Vec<&str> = characters(text)
        .take_while(|character| is_letter(character) || is_one_of(character, APOSTROPHES))
        .collect();
    let Some((&initial, rest)) = word.split_first() else {
        return text.to_owned();
    };
    if !is_uppercase(initial)
        || !rest
            .iter()
            .all(|character| !is_letter(character) || is_lowercase(character))
    {
        return text.to_owned();
    }
    let is_i = same(initial, "I");
    if is_i
        && (rest.is_empty()
            || rest
                .first()
                .is_some_and(|second| is_one_of(second, APOSTROPHES)))
    {
        return text.to_owned();
    }
    lowercase(initial) + &text[initial.len()..]
}

fn needs_leading_space(text: &str, before: &str) -> bool {
    let Some(last_before) = last(before) else {
        return false;
    };
    if is_whitespace(last_before) {
        return false;
    }
    if first(text).is_some_and(|character| is_one_of(character, CLOSING_PUNCTUATION)) {
        return false;
    }
    if is_one_of(last_before, OPENING_CHARACTERS) {
        return false;
    }
    if is_one_of(last_before, STRAIGHT_QUOTES) {
        // A straight quote is an opening one when what precedes it is a space or an opening mark; after a word it
        // closes, and the dictation needs a space.
        return characters(before).rev().nth(1).is_some_and(|previous| {
            !is_whitespace(previous) && !is_one_of(previous, OPENING_CHARACTERS)
        });
    }
    true
}

// MARK: After

enum Following {
    /// A mark that already closes the clause is right after the cursor.
    Punctuation,
    /// The sentence carries on after the cursor with a lowercase word or a number, which starts right at the cursor
    /// when `touching`, or after spaces when not.
    Continuation { touching: bool },
    /// Something that starts afresh (a capital, an opening bracket or quote) touches the cursor.
    Separate,
    /// Nothing that changes the dictation: an empty field, a line break, or a character none of the above covers.
    Other,
}

fn following(after: &str) -> Following {
    let Some(next) = first(after) else {
        return Following::Other;
    };
    if is_one_of(next, FOLLOWING_PUNCTUATION) {
        return Following::Punctuation;
    }
    if is_horizontal_space(next) {
        let word = characters(after).find(|character| !is_horizontal_space(character));
        return if word.is_some_and(|word| is_lowercase(word) || is_number(word)) {
            Following::Continuation { touching: false }
        } else {
            Following::Other
        };
    }
    if is_lowercase(next) || is_number(next) {
        return Following::Continuation { touching: true };
    }
    if is_uppercase(next) || is_one_of(next, OPENING_CHARACTERS) {
        Following::Separate
    } else {
        Following::Other
    }
}

// MARK: Helpers

/// How many "." characters end `text`, counting no further than two.
fn ends_with_periods(text: &str) -> usize {
    characters(text)
        .rev()
        .take(2)
        .take_while(|character| *character == ".")
        .count()
}

/// `text` with the run of characters from `set` at its end removed, unless the run is all of `text`.
fn dropping_final(text: &str, set: &[char]) -> String {
    let mut end = text.len();
    for character in characters(text).rev() {
        if !is_one_of(character, set) {
            return text[..end].to_owned();
        }
        end -= character.len();
    }
    text.to_owned()
}
