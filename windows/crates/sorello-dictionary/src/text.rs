//! The text units every dictionary rule is written in (DESIGN §1.0). Characters are Unicode scalars and strings
//! compare by exact scalar sequence, which is what `str` equality is: canonically equivalent spellings differ.

use unicode_properties::{GeneralCategory, GeneralCategoryGroup, UnicodeGeneralCategory};

/// Every scalar of `text` through its full lowercase mapping, without context: `İ` gives `i` and U+0307, and `Σ`
/// always gives `σ`. Folding can lengthen text.
pub(crate) fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// `text` with its first scalar through its full uppercase mapping (`ß` gives `SS`) and the rest unchanged.
pub(crate) fn upper1(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The words of `text`: the pieces between runs of `White_Space` scalars, with empty pieces dropped.
pub(crate) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(char::is_whitespace)
        .filter(|word| !word.is_empty())
}

/// General category L*.
pub(crate) fn is_letter(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphabetic();
    }
    c.general_category_group() == GeneralCategoryGroup::Letter
}

/// General category L*, M*, Nd or Pc: what a dictionary match may not be next to.
pub(crate) fn is_word_character(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    match c.general_category_group() {
        GeneralCategoryGroup::Letter | GeneralCategoryGroup::Mark => true,
        _ => matches!(
            c.general_category(),
            GeneralCategory::DecimalNumber | GeneralCategory::ConnectorPunctuation
        ),
    }
}

/// Whether `text` is its own fold, checked without building the fold.
pub(crate) fn is_folded(text: &str) -> bool {
    text.chars().all(|c| {
        let mut lower = c.to_lowercase();
        lower.next() == Some(c) && lower.next().is_none()
    })
}
