//! Recognising "press enter" at the end of a dictation. The search starts at the end and walks back one scalar at a
//! time, so its cost depends on the command and what trails it, never on how long the dictation is.

use crate::chars::is_punctuation_scalar;

/// A position in a string, moved backwards one scalar at a time.
struct Backwards<'a> {
    text: &'a str,
    end: usize,
}

impl Backwards<'_> {
    fn previous(&self) -> Option<char> {
        self.text[..self.end].chars().next_back()
    }

    fn step(&mut self, scalar: char) {
        self.end -= scalar.len_utf8();
    }

    /// Steps back over every scalar that `matches`, and says how many.
    fn take_while(&mut self, matches: impl Fn(char) -> bool) -> usize {
        let mut taken = 0;
        while let Some(scalar) = self.previous().filter(|&scalar| matches(scalar)) {
            self.step(scalar);
            taken += 1;
        }
        taken
    }

    /// Steps back over `word`, which is lowercase ASCII, read as a case-insensitive regular expression reads it.
    fn take_word(&mut self, word: &str) -> bool {
        for letter in word.chars().rev() {
            match self.previous() {
                Some(scalar) if same_letter(scalar, letter) => self.step(scalar),
                _ => return false,
            }
        }
        true
    }
}

/// `scalar` is `letter` in either case, or "ſ" for "s".
fn same_letter(scalar: char, letter: char) -> bool {
    scalar == letter
        || scalar == letter.to_ascii_uppercase()
        || (letter == 's' && scalar == '\u{17F}')
}

/// Space, tab, CR or LF: what may come between "press" and "enter".
fn is_gap(scalar: char) -> bool {
    matches!(scalar, ' ' | '\t' | '\r' | '\n')
}

/// What may come before the command, and goes with it.
fn is_separator(scalar: char) -> bool {
    is_gap(scalar) || matches!(scalar, ',' | ';' | ':' | '-')
}

/// The byte offset where a closing "press enter" begins, separators before it included, or `None`. Reading back from
/// the end: white space and punctuation, then "enter", at least one gap, then "press" (whose "ss" may be "ß" or "ẞ").
/// Before "press" there must be the start of the text or at least one separator.
pub(crate) fn trailing_command(text: &str) -> Option<usize> {
    let mut cursor = Backwards {
        text,
        end: text.len(),
    };
    cursor.take_while(|scalar| scalar.is_whitespace() || is_punctuation_scalar(scalar));
    if !cursor.take_word("enter") || cursor.take_while(is_gap) == 0 {
        return None;
    }
    let found = match cursor.previous() {
        Some(sharp @ ('\u{DF}' | '\u{1E9E}')) => {
            cursor.step(sharp);
            cursor.take_word("pre")
        }
        _ => cursor.take_word("press"),
    };
    if !found {
        return None;
    }
    if cursor.end == 0 || cursor.take_while(is_separator) > 0 {
        Some(cursor.end)
    } else {
        None
    }
}
