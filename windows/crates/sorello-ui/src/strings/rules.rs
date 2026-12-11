//! Rules (ui.md, 4.6; ruling U2): the text rules' switches and the macros.

/// Group title.
pub const TEXT: &str = "Text";
/// Switch.
pub const NUMBERS: &str = "Numbers as digits";
/// Switch.
pub const DELIMITERS: &str = "Spoken quotes and brackets";
/// Switch.
pub const PRESS_ENTER: &str = "Say \u{201C}press enter\u{201D} to send";

/// Group title.
pub const MACROS: &str = "Macros";
/// Button that opens a new macro's editor.
pub const ADD_MACRO: &str = "Add Macro";
/// The empty list's title.
pub const NO_MACROS: &str = "No macros yet";
/// The empty list's sentence.
pub const NO_MACROS_SENTENCE: &str = "A macro turns a short phrase, said by itself, into text you use often: an address, a sign-off, a snippet.";

/// A macro's phrase as its row shows it, in curly quotes.
pub fn quoted(phrase: &str) -> String {
    format!("\u{201C}{phrase}\u{201D}")
}
/// A macro whose text is empty.
pub const PASTES_NOTHING: &str = "Pastes nothing";
/// Accessible name of a row's edit button.
pub fn edit(phrase: &str) -> String {
    format!("Edit {phrase}")
}
/// Accessible name of a row's delete button.
pub fn delete(phrase: &str) -> String {
    format!("Delete {phrase}")
}

/// The phrase field's caption and accessible name.
pub const WHEN_I_SAY: &str = "When I say";
/// The phrase field's placeholder.
pub const PHRASE_PLACEHOLDER: &str = "sample sign-off";
/// The text field's caption.
pub const PASTE: &str = "Paste";
/// The text field's placeholder.
pub const TEXT_PLACEHOLDER: &str = "The text to paste";
/// The text field's accessible name.
pub const TEXT_TO_PASTE: &str = "Text to paste";
/// Button that closes the editor without saving.
pub const CANCEL: &str = "Cancel";
/// Button that saves the editor's macro.
pub const SAVE: &str = "Save";

/// No phrase.
pub const EMPTY_PHRASE: &str = "Enter what you\u{2019}ll say.";
/// Another macro has the phrase.
pub const DUPLICATE_PHRASE: &str = "Another macro already uses this phrase.";
/// A phrase over the limit. The limit itself is allowed, so the words say "at most".
pub fn phrase_too_long(limit: usize) -> String {
    format!("Use at most {} characters for the phrase.", grouped(limit))
}
/// A text over the limit.
pub fn text_too_long(limit: usize) -> String {
    format!("Use at most {} characters for the text.", grouped(limit))
}
/// The list is at its limit. New on Windows: the macro store holds at most this many.
pub fn full(limit: usize) -> String {
    format!("You have {} macros, the most there can be.", grouped(limit))
}
/// A save that failed.
pub const NOT_SAVED: &str = "The macro couldn\u{2019}t be saved. Try again.";

/// `n` with its thousands separated by commas ("10,000"), as the Mac writes the text's limit. English only.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
