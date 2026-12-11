//! Dictionary (ui.md, 4.7). Numbers are written the English way, grouped by thousands with commas (v0 is English
//! only, as ruling U1 rules for times).

/// Group title.
pub const ADD_A_WORD: &str = "Add a word";
/// Group title.
pub const WORDS: &str = "Words";

/// The count at the title's trailing end: "5 of 1,000 words".
pub fn count(words: usize, capacity: usize) -> String {
    format!("{} of {} words", grouped(words), grouped(capacity))
}

/// The add field's placeholder and accessible name.
pub const WORD_OR_PHRASE: &str = "Word or phrase";
/// Button.
pub const ADD: &str = "Add";
/// The label before the preset picker, and the accessible name of a word's strength menu.
pub const STRENGTH: &str = "Strength";
/// The label before the draft's apps menu.
pub const USE_IN: &str = "Use in";
/// The accessible name of every apps menu.
pub const APPS: &str = "Apps";

/// A strength as the picker and the menus show it: "×1.41".
pub fn strength(number: &str) -> String {
    format!("\u{00D7}{number}")
}
/// A strength as a screen reader reads it: "Strength 1.41".
pub fn strength_spoken(number: &str) -> String {
    format!("Strength {number}")
}

/// The apps menu's first item, and what a word limited to no app shows.
pub const EVERYWHERE: &str = "Everywhere";
/// The apps menu's heading over the known apps.
pub const ONLY_IN: &str = "Only in";
/// What a word's chips read as: "Only in Terminal and Notepad".
pub fn only_in(names: &[&str]) -> String {
    format!("Only in {}", list(names))
}

/// Names joined as an English list: "Notepad", "Notepad and Terminal", "Notepad, Terminal, and Code".
pub fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_string(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// A word's delete button.
pub fn delete(word: &str) -> String {
    format!("Delete {word}")
}

/// The empty list's title.
pub const NO_WORDS_YET: &str = "No words yet";
/// The empty list's sentence.
pub const NO_WORDS_SENTENCE: &str =
    "Add names and terms that get misheard. A higher strength pulls harder toward the spelling.";

/// Nothing typed.
pub const PROBLEM_EMPTY: &str = "Enter a word or phrase.";
/// Too many words.
pub fn problem_too_many_words(limit: usize) -> String {
    format!("Use at most {} words.", grouped(limit))
}
/// Too many characters.
pub fn problem_too_long(limit: usize) -> String {
    format!("Use at most {} characters.", grouped(limit))
}
/// No letter.
pub const PROBLEM_NO_LETTER: &str = "Include at least one letter.";
/// Characters the model cannot write.
pub const PROBLEM_UNENCODABLE: &str = "This has characters the speech model can\u{2019}t write.";
/// The dictionary is full.
pub fn problem_full(capacity: usize) -> String {
    format!("The dictionary is full ({} words).", grouped(capacity))
}
/// No more apps can be known.
pub fn problem_apps_full(capacity: usize) -> String {
    format!(
        "Words can be limited to at most {} apps.",
        grouped(capacity)
    )
}
/// No model.
pub const PROBLEM_NEEDS_MODEL: &str =
    "The dictionary can\u{2019}t be changed until the speech model is available.";
/// The last change was not saved.
pub const PROBLEM_NOT_SAVED: &str = "The dictionary couldn\u{2019}t be saved. Nothing was changed.";

/// `n` with its thousands separated by commas: 1000 → "1,000".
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
