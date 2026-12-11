//! Swift's string semantics, which the rules were written in and the shared vectors pin. A "character" here is an
//! extended grapheme cluster, as Swift's `Character` is; its properties are read from its first scalar, its case as
//! Swift decides it for a whole cluster, and two strings are equal when they are canonically equivalent.

use std::borrow::Cow;

use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};
use unicode_properties::{GeneralCategory, GeneralCategoryGroup, UnicodeGeneralCategory};
use unicode_segmentation::UnicodeSegmentation;

/// Foundation's `CharacterSet.whitespacesAndNewlines`, which every trim uses. Unlike Unicode's `White_Space` it
/// includes U+200B ZERO WIDTH SPACE.
pub(crate) fn is_trimmed_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{D}'
            | ' '
            | '\u{85}'
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200B}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
    )
}

/// `text` without Foundation white space at either end.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_trimmed_space)
}

/// A scalar in a punctuation general category (P*), which is also Foundation's `punctuationCharacters`.
pub(crate) fn is_punctuation_scalar(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Punctuation
}

/// The characters of `text`, in order.
pub(crate) fn characters(text: &str) -> unicode_segmentation::Graphemes<'_> {
    text.graphemes(true)
}

/// The characters of `text` with the byte offset each starts at.
pub(crate) fn indexed(text: &str) -> unicode_segmentation::GraphemeIndices<'_> {
    text.grapheme_indices(true)
}

/// The last character of `text`.
pub(crate) fn last(text: &str) -> Option<&str> {
    characters(text).next_back()
}

/// The first character of `text`.
pub(crate) fn first(text: &str) -> Option<&str> {
    characters(text).next()
}

fn first_scalar(character: &str) -> char {
    character.chars().next().unwrap_or('\0')
}

fn single_scalar(character: &str) -> Option<char> {
    let mut scalars = character.chars();
    match (scalars.next(), scalars.next()) {
        (Some(scalar), None) => Some(scalar),
        _ => None,
    }
}

/// `Character.isWhitespace`: the first scalar is `White_Space`.
pub(crate) fn is_whitespace(character: &str) -> bool {
    first_scalar(character).is_whitespace()
}

/// `Character.isNewline`.
pub(crate) fn is_newline(character: &str) -> bool {
    matches!(
        first_scalar(character),
        '\u{A}'..='\u{D}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// White space that does not end a line.
pub(crate) fn is_horizontal_space(character: &str) -> bool {
    is_whitespace(character) && !is_newline(character)
}

/// `Character.isLetter`: the first scalar is `Alphabetic`.
pub(crate) fn is_letter(character: &str) -> bool {
    first_scalar(character).is_alphabetic()
}

/// `Character.isPunctuation`: the first scalar is in a punctuation general category.
pub(crate) fn is_punctuation(character: &str) -> bool {
    is_punctuation_scalar(first_scalar(character))
}

/// `Character.isNumber`: the first scalar has a `Numeric_Type`. That is general category N*, and the ideographs
/// Unihan gives a numeric value outside it.
pub(crate) fn is_number(character: &str) -> bool {
    let scalar = first_scalar(character);
    scalar.is_numeric() || NUMERIC_LETTERS.binary_search(&scalar).is_ok()
}

/// The scalars outside N* whose `Numeric_Type` is not `None` (Unicode 16, as Swift reports them): CJK and cuneiform
/// numerals that are letters.
const NUMERIC_LETTERS: [char; 99] = [
    '\u{3405}',
    '\u{3483}',
    '\u{382A}',
    '\u{3B4D}',
    '\u{4E00}',
    '\u{4E03}',
    '\u{4E07}',
    '\u{4E09}',
    '\u{4E24}',
    '\u{4E5D}',
    '\u{4E8C}',
    '\u{4E94}',
    '\u{4E96}',
    '\u{4EAC}',
    '\u{4EBF}',
    '\u{4EC0}',
    '\u{4EDF}',
    '\u{4EE8}',
    '\u{4F0D}',
    '\u{4F70}',
    '\u{4FE9}',
    '\u{5006}',
    '\u{5104}',
    '\u{5146}',
    '\u{5169}',
    '\u{516B}',
    '\u{516D}',
    '\u{5341}',
    '\u{5343}',
    '\u{5344}',
    '\u{5345}',
    '\u{534C}',
    '\u{53C1}',
    '\u{53C2}',
    '\u{53C3}',
    '\u{53C4}',
    '\u{56DB}',
    '\u{58F1}',
    '\u{58F9}',
    '\u{5E7A}',
    '\u{5EFE}',
    '\u{5EFF}',
    '\u{5F0C}',
    '\u{5F0D}',
    '\u{5F0E}',
    '\u{5F10}',
    '\u{62D0}',
    '\u{62FE}',
    '\u{634C}',
    '\u{67D2}',
    '\u{6D1E}',
    '\u{6F06}',
    '\u{7396}',
    '\u{767E}',
    '\u{7695}',
    '\u{79ED}',
    '\u{8086}',
    '\u{842C}',
    '\u{8CAE}',
    '\u{8CB3}',
    '\u{8D30}',
    '\u{920E}',
    '\u{94A9}',
    '\u{9621}',
    '\u{9646}',
    '\u{964C}',
    '\u{9678}',
    '\u{96F6}',
    '\u{F96B}',
    '\u{F973}',
    '\u{F978}',
    '\u{F9B2}',
    '\u{F9D1}',
    '\u{F9D3}',
    '\u{F9FD}',
    '\u{12038}',
    '\u{12039}',
    '\u{12079}',
    '\u{12226}',
    '\u{1222B}',
    '\u{1230B}',
    '\u{1230D}',
    '\u{12399}',
    '\u{20001}',
    '\u{20064}',
    '\u{200E2}',
    '\u{20121}',
    '\u{2092A}',
    '\u{20983}',
    '\u{2098C}',
    '\u{2099C}',
    '\u{20AEA}',
    '\u{20AFD}',
    '\u{20B19}',
    '\u{22390}',
    '\u{22998}',
    '\u{23B1B}',
    '\u{2626D}',
    '\u{2F890}',
];

fn is_cased_scalar(scalar: char) -> bool {
    scalar.is_lowercase()
        || scalar.is_uppercase()
        || scalar.general_category() == GeneralCategory::TitlecaseLetter
}

/// `Character.isUppercase`, as Swift decides it for a cluster of more than one scalar: unchanged by uppercasing,
/// and cased.
pub(crate) fn is_uppercase(character: &str) -> bool {
    if single_scalar(character).is_some_and(char::is_uppercase) {
        return true;
    }
    same(character, &uppercase(character)) && is_cased(character)
}

/// `Character.isLowercase`, as [`is_uppercase`] is for uppercase.
pub(crate) fn is_lowercase(character: &str) -> bool {
    if single_scalar(character).is_some_and(char::is_lowercase) {
        return true;
    }
    same(character, &lowercase(character)) && is_cased(character)
}

fn is_cased(character: &str) -> bool {
    if single_scalar(character).is_some_and(is_cased_scalar) {
        return true;
    }
    !same(character, &uppercase(character)) || !same(character, &lowercase(character))
}

/// `String.lowercased()`: each scalar's full lowercase mapping, without context, so a final capital sigma becomes
/// "σ", not "ς".
pub(crate) fn lowercase(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// `String.uppercased()`: each scalar's full uppercase mapping ("ß" becomes "SS").
pub(crate) fn uppercase(text: &str) -> String {
    text.chars().flat_map(char::to_uppercase).collect()
}

/// Swift's `==` on strings: canonical equivalence.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a == b || a.nfd().eq(b.nfd())
}

/// Whether `text` is canonically equivalent to one of `set`. Every scalar in `set` must be its own canonical
/// decomposition, as ASCII and the quotes, dashes and ellipsis the rules name are.
pub(crate) fn is_one_of(text: &str, set: &[char]) -> bool {
    let mut decomposed = text.nfd();
    match (decomposed.next(), decomposed.next()) {
        (Some(scalar), None) => set.contains(&scalar),
        _ => false,
    }
}

/// `text` in normalization form C, the form two canonically equivalent strings share, so that comparing it with
/// `==` compares as Swift does.
pub(crate) fn canonical(text: &str) -> Cow<'_, str> {
    if is_nfc_quick(text.chars()) == IsNormalized::Yes {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.nfc().collect())
    }
}

/// `text` lowercased, in the canonical form: what a word is compared by.
pub(crate) fn folded(text: &str) -> String {
    canonical(&lowercase(text)).into_owned()
}

/// The byte range of a word without its leading and trailing punctuation characters.
pub(crate) fn core_range(word: &str) -> (usize, usize) {
    let start = indexed(word)
        .find(|&(_, character)| !is_punctuation(character))
        .map_or(word.len(), |(offset, _)| offset);
    let end = indexed(&word[start..])
        .rev()
        .find(|&(_, character)| !is_punctuation(character))
        .map_or(start, |(offset, character)| {
            start + offset + character.len()
        });
    (start, end)
}

/// Splits `text` into whitespace-separated words, each with the white space before it, and the white space after
/// the last word. Characters, not scalars, are white space: a space carrying a combining mark is still one.
pub(crate) fn words(text: &str) -> (Vec<(&str, &str)>, &str) {
    let mut words = Vec::new();
    let mut separator_start = 0;
    let mut word_start = None;
    for (offset, character) in indexed(text) {
        match (is_whitespace(character), word_start) {
            (true, Some(start)) => {
                words.push((&text[separator_start..start], &text[start..offset]));
                separator_start = offset;
                word_start = None;
            }
            (false, None) => word_start = Some(offset),
            _ => {}
        }
    }
    match word_start {
        Some(start) => {
            words.push((&text[separator_start..start], &text[start..]));
            (words, "")
        }
        None => (words, &text[separator_start..]),
    }
}
