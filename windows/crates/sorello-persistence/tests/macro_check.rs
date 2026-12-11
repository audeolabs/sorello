//! `MacroStore::check`: what the store would refuse about saving a macro editor's fields, as a new macro or in
//! place of one, answered without saving (ruling A21). The answer is `add`'s or `update`'s own refusal, by the same
//! rules, and asking changes nothing in memory or on disk. Only a failed write is left for the change to find.
//! Every command and text is invented.

mod support;

use std::fs;

use sorello_core::Diagnostics;
use sorello_persistence::{MacroError, MacroId, MacroRefusal, MacroStore};
use support::TempDir;

fn open(directory: &TempDir) -> MacroStore {
    MacroStore::open(directory.path(), Diagnostics::silent()).0
}

/// A store with two macros, and their ids.
fn two_macros(directory: &TempDir) -> (MacroStore, MacroId, MacroId) {
    let mut store = open(directory);
    let first = store.add("sign off", "Best wishes").expect("added");
    let second = store.add("my address", "1 Invented Lane").expect("added");
    (store, first, second)
}

#[test]
fn a_check_of_a_new_macro_answers_what_adding_it_would_refuse() {
    let long = "x".repeat(MacroStore::MAX_TEXT + 1);
    let cases = [
        ("farewell", "Cheers", Ok(())),
        ("  ...  ", "Cheers", Err(MacroRefusal::EmptyCommand)),
        (
            &*"a".repeat(MacroStore::MAX_COMMAND + 1),
            "Cheers",
            Err(MacroRefusal::CommandTooLong(MacroStore::MAX_COMMAND)),
        ),
        (
            "farewell",
            &*long,
            Err(MacroRefusal::TextTooLong(MacroStore::MAX_TEXT)),
        ),
        ("Sign off!", "Cheers", Err(MacroRefusal::DuplicateCommand)),
    ];
    for (command, text, expected) in cases {
        let directory = TempDir::new();
        let (mut store, _, _) = two_macros(&directory);
        assert_eq!(store.check(None, command, text), expected, "{command:?}");
        assert_eq!(
            store.add(command, text).map(|_| ()),
            expected.map_err(MacroError::Refused),
            "adding refuses what the check said: {command:?}"
        );
    }
}

#[test]
fn a_check_of_an_edit_answers_what_updating_would_refuse() {
    let directory = TempDir::new();
    let (mut store, first, second) = two_macros(&directory);
    // Its own command, however written, is not a duplicate of itself; another's is.
    assert_eq!(
        store.check(Some(first), " Sign Off. ", "Kind regards"),
        Ok(())
    );
    assert_eq!(
        store.check(Some(first), "My address", "x"),
        Err(MacroRefusal::DuplicateCommand)
    );
    assert_eq!(
        store.update(first, "My address", "x"),
        Err(MacroError::Refused(MacroRefusal::DuplicateCommand))
    );

    // A macro that is gone cannot be edited, whatever its fields say.
    store.delete(second).expect("deleted");
    for (command, text) in [("farewell", "Cheers"), ("", "")] {
        assert_eq!(
            store.check(Some(second), command, text),
            Err(MacroRefusal::NotFound),
            "{command:?}"
        );
        assert_eq!(
            store.update(second, command, text),
            Err(MacroError::Refused(MacroRefusal::NotFound))
        );
    }
    // And now nothing else has "my address".
    assert_eq!(store.check(Some(first), "My address", "x"), Ok(()));
}

#[test]
fn a_full_list_refuses_a_new_macro_not_an_edit() {
    let directory = TempDir::new();
    let mut store = open(&directory);
    let mut first = None;
    for n in 0..MacroStore::MAX_MACROS {
        let id = store.add(&format!("macro {n}"), "").expect("added");
        first.get_or_insert(id);
    }
    assert_eq!(
        store.check(None, "one more", ""),
        Err(MacroRefusal::Full(MacroStore::MAX_MACROS))
    );
    assert_eq!(store.check(first, "edited", "x"), Ok(()));
}

#[test]
fn a_check_changes_nothing_in_memory_or_on_disk() {
    let directory = TempDir::new();
    let (store, first, _) = two_macros(&directory);
    let path = directory.path().join(MacroStore::FILE_NAME);
    let (before, bytes) = (store.macros().to_vec(), fs::read(&path).expect("read"));
    let _ = store.check(None, "farewell", "Cheers");
    let _ = store.check(Some(first), "edited", "x");
    let _ = store.check(None, "Sign off", "x");
    assert_eq!(store.macros(), before);
    assert_eq!(fs::read(&path).expect("read"), bytes);
    assert_eq!(directory.names(""), vec![MacroStore::FILE_NAME]);
}

/// A failed write is the one thing a check cannot know.
#[cfg(unix)]
#[test]
fn a_write_that_would_fail_passes_the_check() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    let (mut store, _, _) = two_macros(&directory);
    support::set_mode(directory.path(), 0o500);
    let checked = store.check(None, "farewell", "Cheers");
    let added = store.add("farewell", "Cheers");
    support::set_mode(directory.path(), 0o700);
    assert_eq!(checked, Ok(()));
    assert_eq!(added, Err(MacroError::NotSaved));
}
