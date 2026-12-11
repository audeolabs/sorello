//! Entries, their validation and their keys (DESIGN §1.1, pin P6).

use std::fmt;

use crate::text::{fold, is_folded, is_letter, words};
use crate::tokenizer::Tokenizer;

/// The most words an entry has.
pub const MAX_WORDS: usize = 8;
/// The most scalars an entry's normalized text has.
pub const MAX_SCALARS: usize = 100;
/// The weakest strength, inclusive.
pub const MIN_STRENGTH: f32 = 0.25;
/// The strongest strength, inclusive.
pub const MAX_STRENGTH: f32 = 8.0;
/// The strength a new word starts at.
pub const DEFAULT_STRENGTH: f32 = 1.0;
/// The strengths the Dictionary screen offers, weakest first.
pub const STRENGTH_PRESETS: [f32; 8] = [0.5, 1.0, 1.41, 2.0, 2.83, 4.0, 5.66, 8.0];
/// The most entries a dictionary holds, whatever their apps.
pub const CAPACITY: usize = 1000;

/// The most scalars a stored key has: folding a valid entry can lengthen it.
const MAX_KEY_SCALARS: usize = 300;

/// An entry's identity: its text folded. Two entries with equal keys are the same entry, so `NixOS` and `nixos` are
/// one entry while canonically equivalent spellings are not. App limits and the ignore list are keyed by it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key(String);

impl Key {
    /// The key of `text`: its fold.
    pub fn of(text: &str) -> Key {
        Key(fold(text))
    }

    /// The folded text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The key `stored` was saved as, if it is one that could have been (pin P6).
    pub(crate) fn from_stored(stored: &str) -> Option<Key> {
        let key = Key(stored.to_owned());
        key.is_valid().then_some(key)
    }

    /// Pin P6: non-empty, at most 300 scalars, at most 8 fields between U+0020s (empty ones count), no control
    /// character, and its own fold.
    pub(crate) fn is_valid(&self) -> bool {
        let text = self.0.as_str();
        !text.is_empty()
            && text.chars().count() <= MAX_KEY_SCALARS
            && text.split(' ').count() <= MAX_WORDS
            && !text.chars().any(char::is_control)
            && is_folded(text)
    }
}

/// A word or phrase the recognizer is biased towards, and how strongly. Made only by validation, so its text is
/// always normalized and its strength in range. Entries compare by exact scalars and strength bits.
#[derive(Clone, Debug)]
pub struct Entry {
    text: String,
    strength: f32,
    key: Key,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Entry) -> bool {
        self.text == other.text && self.strength.to_bits() == other.strength.to_bits()
    }
}

impl Eq for Entry {}

impl Entry {
    /// The entry `text` makes at `strength`, or the first rule it breaks, in this order: no words (`Empty`), more
    /// than 8 (`TooManyWords`), more than 100 scalars once whitespace runs are one U+0020 (`TooLong`), no letter
    /// (`NoLetter`), a control character or a scalar the tokenizer cannot spell (`Unencodable`), a strength that is
    /// not finite or outside [0.25, 8] (`BadStrength`). The entry holds the normalized text.
    pub fn validate(text: &str, strength: f32, tokenizer: &Tokenizer) -> Result<Entry, EntryError> {
        Entry::validate_with(text, strength, Some(tokenizer))
    }

    /// [`Entry::validate`], skipping only the tokenizer's check when there is none: loading saved words before the
    /// model is on the machine.
    pub(crate) fn validate_with(
        text: &str,
        strength: f32,
        tokenizer: Option<&Tokenizer>,
    ) -> Result<Entry, EntryError> {
        let words: Vec<&str> = words(text).take(MAX_WORDS + 1).collect();
        if words.is_empty() {
            return Err(EntryError::Empty);
        }
        if words.len() > MAX_WORDS {
            return Err(EntryError::TooManyWords);
        }
        let normalized = words.join(" ");
        if normalized.chars().count() > MAX_SCALARS {
            return Err(EntryError::TooLong);
        }
        if !normalized.chars().any(is_letter) {
            return Err(EntryError::NoLetter);
        }
        // A control character is never a piece, so it is unencodable even without a vocabulary (pin P6).
        if normalized.chars().any(char::is_control)
            || tokenizer.is_some_and(|t| !t.spells(&normalized))
        {
            return Err(EntryError::Unencodable);
        }
        if !(strength.is_finite() && (MIN_STRENGTH..=MAX_STRENGTH).contains(&strength)) {
            return Err(EntryError::BadStrength);
        }
        let key = Key::of(&normalized);
        Ok(Entry {
            text: normalized,
            strength,
            key,
        })
    }

    /// The normalized text: its words joined by one U+0020.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Between 0.25 and 8; 1 is the default.
    pub fn strength(&self) -> f32 {
        self.strength
    }

    /// The fold of the text.
    pub fn key(&self) -> &Key {
        &self.key
    }
}

/// Why a text cannot be an entry. Messages never quote what was typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntryError {
    /// No words.
    Empty,
    /// More than 8 words.
    TooManyWords,
    /// More than 100 scalars.
    TooLong,
    /// No letter.
    NoLetter,
    /// A control character, or a scalar the speech model cannot produce.
    Unencodable,
    /// A strength that is not finite or is outside [0.25, 8].
    BadStrength,
}

impl EntryError {
    /// A sentence for the person editing the dictionary.
    pub fn message(self) -> &'static str {
        match self {
            EntryError::Empty => "Enter a word or phrase.",
            EntryError::TooManyWords => "Use at most 8 words.",
            EntryError::TooLong => "Use at most 100 characters.",
            EntryError::NoLetter => "Include at least one letter.",
            EntryError::Unencodable => {
                "This text contains characters the speech model can’t produce."
            }
            EntryError::BadStrength => "Choose a strength between ×0.25 and ×8.",
        }
    }
}

impl fmt::Display for EntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for EntryError {}

/// A short label for a strength: `×` and the value to two decimals without trailing zeros, as `×1.41`, `×2`,
/// `×0.5`.
pub fn strength_label(strength: f32) -> String {
    let mut value = format!("{:.2}", f64::from(strength));
    if value.contains('.') {
        let kept = value.trim_end_matches('0').trim_end_matches('.').len();
        value.truncate(kept);
    }
    format!("×{value}")
}
