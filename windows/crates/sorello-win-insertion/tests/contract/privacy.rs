//! Nothing read from the system or dictated reaches a `Debug` output: not clipboard data, not the text Sorello owes,
//! not the context read from a field, not an executable's path (ARCHITECTURE.md, section 11; ruling P1).

use sorello_core::InsertionContext;
use sorello_win_insertion::clipboard::ClipboardBook;
use sorello_win_insertion::field::{FieldToken, ReadField};
use sorello_win_insertion::front_app::NameCache;

use crate::support::{FakeRaw, ManualClock};

const SECRET: &str = "Zebra quartz";

fn shows_nothing_of(debug: &str, what: &str) {
    assert!(!debug.contains(what), "{what:?} leaked into {debug:?}");
}

/// How a list of the secret's first code units or bytes would start in a derived `Debug` output.
fn units_start() -> String {
    let units: Vec<u16> = SECRET.encode_utf16().take(3).collect();
    format!("{units:?}").trim_end_matches(']').to_owned()
}

fn bytes_start() -> String {
    let bytes: Vec<u8> = SECRET
        .encode_utf16()
        .take(2)
        .flat_map(u16::to_le_bytes)
        .collect();
    format!("{bytes:?}").trim_end_matches(']').to_owned()
}

#[test]
fn clipboard_data_and_owed_text_are_not_in_debug_output() {
    let clock = ManualClock::new();
    let mut raw = FakeRaw::holding_text(SECRET);
    let mut book = ClipboardBook::new();
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    shows_nothing_of(&format!("{copy:?}"), &bytes_start());
    let written = book.write(&mut raw, &clock, SECRET, Some(copy)).unwrap();
    shows_nothing_of(&format!("{written:?}"), &bytes_start());
    assert!(book.owes_text());
    shows_nothing_of(&format!("{book:?}"), &units_start());
}

#[test]
fn field_context_is_not_in_debug_output() {
    let read = ReadField {
        context: InsertionContext {
            before: Some(SECRET.into()),
            after: Some("tail words".into()),
        },
        token: FieldToken::new(7),
    };
    let debug = format!("{read:?}");
    shows_nothing_of(&debug, SECRET);
    shows_nothing_of(&debug, "tail words");
}

#[test]
fn cached_paths_are_not_in_debug_output() {
    let mut cache = NameCache::new();
    cache.insert(r"C:\Users\someone\Apps\tool.exe", "Tool");
    let debug = format!("{cache:?}");
    shows_nothing_of(&debug, "someone");
    shows_nothing_of(&debug, "Tool");
}
