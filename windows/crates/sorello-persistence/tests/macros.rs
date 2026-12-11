//! Voice macros in `macros.json`. Every command and text is invented.

mod support;

use std::fs;

use serde_json::{Value, json};
use sorello_core::Diagnostics;
use sorello_persistence::{
    MacroError, MacroId, MacroRefusal, MacroStore, Opening, Settings, text_rules,
};
use sorello_text::{CursorContext, DictationStyle};
use support::{Generator, TempDir};

fn open(directory: &TempDir) -> (MacroStore, Opening) {
    MacroStore::open(directory.path(), Diagnostics::silent())
}

fn listed(store: &MacroStore) -> Vec<(String, String)> {
    store
        .macros()
        .iter()
        .map(|m| (m.command().to_owned(), m.text().to_owned()))
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(c, t)| ((*c).to_owned(), (*t).to_owned()))
        .collect()
}

fn write(directory: &TempDir, bytes: &[u8]) {
    fs::write(directory.path().join("macros.json"), bytes).expect("write");
}

fn file(directory: &TempDir) -> Value {
    serde_json::from_slice(&fs::read(directory.path().join("macros.json")).expect("read"))
        .expect("json")
}

#[test]
fn a_missing_file_is_an_empty_list_and_nothing_is_written() {
    let directory = TempDir::new();
    let (store, opening) = open(&directory);
    assert_eq!(opening, Opening::New);
    assert!(store.macros().is_empty());
    assert!(directory.names("").is_empty());
}

#[test]
fn macros_survive_a_relaunch_in_order() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store
        .add("  sample sign-off \n", "Best wishes,\n  Sam ")
        .expect("added");
    store.add("home address", "1 Invented Lane").expect("added");
    store.add("shrug", "").expect("an empty text is allowed");
    let expected = pairs(&[
        ("sample sign-off", "Best wishes,\n  Sam "),
        ("home address", "1 Invented Lane"),
        ("shrug", ""),
    ]);
    assert_eq!(
        listed(&store),
        expected,
        "the command trimmed, the text exactly as given"
    );
    let (reopened, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(listed(&reopened), expected);
}

#[test]
fn the_file_is_the_stated_format() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store.add("sample sign-off", "Best wishes").expect("added");
    store.add("shrug", "").expect("added");
    assert_eq!(
        file(&directory),
        json!({ "version": 1, "macros": [
            { "command": "sample sign-off", "text": "Best wishes" },
            { "command": "shrug", "text": "" }
        ] })
    );
}

#[test]
fn a_command_that_cannot_be_said_is_refused() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    for command in ["", "   ", "?!", " ... ", "\u{200B}", "«»"] {
        assert_eq!(
            store.add(command, "text"),
            Err(MacroError::Refused(MacroRefusal::EmptyCommand)),
            "{command:?}"
        );
        assert_eq!(
            store.check(None, command, "text"),
            Err(MacroRefusal::EmptyCommand)
        );
    }
    assert!(store.macros().is_empty());
    assert!(directory.names("").is_empty());
}

#[test]
fn a_command_the_matcher_would_confuse_is_refused() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store.add("Blue bird.", "one").expect("added");
    assert_eq!(
        store.add("blue, bird", "two"),
        Err(MacroError::Refused(MacroRefusal::DuplicateCommand))
    );
    assert_eq!(
        store.add("BLUE BIRD", "two"),
        Err(MacroError::Refused(MacroRefusal::DuplicateCommand))
    );
    assert_eq!(store.add("cafe\u{301}", "x").map(|_| ()), Ok(()));
    assert_eq!(
        store.add("caf\u{e9}", "y"),
        Err(MacroError::Refused(MacroRefusal::DuplicateCommand)),
        "canonically equal"
    );
    store
        .add("blue  bird", "two spaces is another command")
        .expect("added");
    assert_eq!(store.macros().len(), 3);
}

#[test]
fn the_limits_are_the_contracts() {
    assert_eq!(MacroStore::MAX_COMMAND, 100);
    assert_eq!(MacroStore::MAX_TEXT, 10_000);
    assert_eq!(MacroStore::MAX_MACROS, 500);

    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    let longest = "é".repeat(100);
    store
        .add(&format!("  {longest}  "), "x")
        .expect("100 scalars after trimming is allowed");
    assert_eq!(
        store.add(&"ü".repeat(101), "x"),
        Err(MacroError::Refused(MacroRefusal::CommandTooLong(100)))
    );
    store
        .add("long text", &"ß".repeat(10_000))
        .expect("10,000 scalars is allowed");
    assert_eq!(
        store.add("longer text", &"ß".repeat(10_001)),
        Err(MacroError::Refused(MacroRefusal::TextTooLong(10_000)))
    );
    assert_eq!(store.macros().len(), 2);
}

#[test]
fn the_problems_are_found_in_the_contracts_order() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store.add("taken", "x").expect("added");
    let long_text = "x".repeat(10_001);
    assert_eq!(
        store.check(None, "...", &long_text),
        Err(MacroRefusal::EmptyCommand)
    );
    assert_eq!(
        store.check(None, &"a".repeat(101), &long_text),
        Err(MacroRefusal::CommandTooLong(100))
    );
    assert_eq!(
        store.check(None, "taken", &long_text),
        Err(MacroRefusal::TextTooLong(10_000))
    );
    assert_eq!(
        store.check(None, "Taken!", "x"),
        Err(MacroRefusal::DuplicateCommand)
    );
    assert_eq!(store.check(None, "free", "x"), Ok(()));
}

#[test]
fn a_full_list_refuses_another() {
    let directory = TempDir::new();
    let list: Vec<Value> = (0..500)
        .map(|n| json!({ "command": format!("macro {n}"), "text": "" }))
        .collect();
    write(
        &directory,
        &serde_json::to_vec(&json!({ "version": 1, "macros": list })).unwrap(),
    );
    let (mut store, _) = open(&directory);
    assert_eq!(store.macros().len(), 500);
    assert_eq!(
        store.check(None, "one more", ""),
        Err(MacroRefusal::Full(500))
    );
    assert_eq!(
        store.add("one more", ""),
        Err(MacroError::Refused(MacroRefusal::Full(500)))
    );
    let first = store.macros()[0].id();
    store
        .update(first, "edited", "still allowed when full")
        .expect("an edit adds nothing");
}

#[test]
fn editing_keeps_the_place_and_checks_the_command() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store.add("first", "1").unwrap();
    let second = store.add("second", "2").unwrap();
    store.add("third", "3").unwrap();

    store
        .update(second, " Second! ", "two")
        .expect("its own command, rewritten, is still its own");
    assert_eq!(
        listed(&store),
        pairs(&[("first", "1"), ("Second!", "two"), ("third", "3")])
    );
    assert_eq!(
        store.update(second, "third", "x"),
        Err(MacroError::Refused(MacroRefusal::DuplicateCommand))
    );
    assert_eq!(store.check(Some(second), "second", "x"), Ok(()));
    assert_eq!(
        store.check(Some(second), "First", "x"),
        Err(MacroRefusal::DuplicateCommand)
    );
    assert_eq!(
        store.update(second, "", "x"),
        Err(MacroError::Refused(MacroRefusal::EmptyCommand))
    );
    assert_eq!(
        store.update(MacroId::new(9_999), "new", "x"),
        Err(MacroError::Refused(MacroRefusal::NotFound))
    );
    let (reopened, _) = open(&directory);
    assert_eq!(
        listed(&reopened),
        pairs(&[("first", "1"), ("Second!", "two"), ("third", "3")])
    );
}

#[test]
fn delete_removes_one_and_ids_are_never_reused() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    let first = store.add("first", "1").unwrap();
    let second = store.add("second", "2").unwrap();
    assert_ne!(first, second);
    store.delete(first).expect("deleted");
    assert_eq!(
        store.delete(first),
        Ok(()),
        "deleting one that is not there changes nothing"
    );
    let third = store.add("third", "3").unwrap();
    assert!(third != first && third != second);
    assert_eq!(
        store.macros().iter().map(|m| m.id()).collect::<Vec<_>>(),
        vec![second, third]
    );
    assert_eq!(MacroId::new(third.get()), third);
    let (reopened, _) = open(&directory);
    assert_eq!(listed(&reopened), pairs(&[("second", "2"), ("third", "3")]));
}

#[test]
fn a_list_written_by_hand_loads_as_it_is() {
    let directory = TempDir::new();
    write(
        &directory,
        br#"{ "version": 1, "unknown": 3, "macros": [
            { "command": "same", "text": "first", "colour": "blue" },
            { "command": "Same.", "text": "second" },
            { "command": "...", "text": "never said" } ] }"#,
    );
    let (store, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(
        listed(&store),
        pairs(&[
            ("same", "first"),
            ("Same.", "second"),
            ("...", "never said")
        ])
    );
    let ids: Vec<MacroId> = store.macros().iter().map(|m| m.id()).collect();
    assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
    let rules = text_rules(&Settings::default(), &store);
    assert_eq!(
        rules
            .process("same", DictationStyle::Plain, CursorContext::default())
            .text,
        "first"
    );
}

#[test]
fn an_unreadable_file_is_moved_aside_and_replaced_with_an_empty_list() {
    let cases: Vec<&[u8]> = vec![
        b"not json",
        b"",
        br#"{"version":2,"macros":[]}"#,
        br#"{"macros":[]}"#,
        br#"{"version":1}"#,
        br#"{"version":1,"macros":{}}"#,
        br#"{"version":1,"macros":[{"command":"x"}]}"#,
        br#"{"version":1,"macros":[{"command":3,"text":""}]}"#,
        br#"{"version":1,"macros":[null]}"#,
        br#"[1]"#,
    ];
    for contents in cases {
        let directory = TempDir::new();
        write(&directory, contents);
        let (mut store, opening) = open(&directory);
        assert_eq!(
            opening,
            Opening::ReplacedUnreadable { moved: true },
            "for {:?}",
            String::from_utf8_lossy(contents)
        );
        assert!(store.macros().is_empty());
        let moved: Vec<String> = directory
            .names("")
            .into_iter()
            .filter(|n| n.starts_with("macros-unreadable-") && n.ends_with(".json"))
            .collect();
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert_eq!(
            fs::read(directory.path().join(&moved[0])).unwrap(),
            contents
        );
        assert_eq!(file(&directory), json!({ "version": 1, "macros": [] }));
        store.add("works again", "x").expect("added");
    }
}

#[cfg(unix)]
#[test]
fn a_change_that_cannot_be_saved_changes_nothing() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    let kept = store.add("kept", "x").unwrap();
    support::set_mode(directory.path(), 0o500);
    assert_eq!(store.add("new", "x"), Err(MacroError::NotSaved));
    assert_eq!(
        store.update(kept, "renamed", "x"),
        Err(MacroError::NotSaved)
    );
    assert_eq!(store.delete(kept), Err(MacroError::NotSaved));
    support::set_mode(directory.path(), 0o700);
    assert_eq!(listed(&store), pairs(&[("kept", "x")]));
    assert_eq!(directory.names(""), vec!["macros.json"]);
    assert_eq!(
        file(&directory),
        json!({ "version": 1, "macros": [{ "command": "kept", "text": "x" }] })
    );
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_opened_is_kept_not_replaced() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    let path = directory.path().join("macros.json");
    fs::write(
        &path,
        br#"{"version":1,"macros":[{"command":"saved","text":"earlier"}]}"#,
    )
    .unwrap();
    support::set_mode(&path, 0o000);
    let (mut store, opening) = open(&directory);
    assert_eq!(opening, Opening::Unopenable);
    assert!(store.macros().is_empty());
    assert_eq!(store.add("new", "x"), Err(MacroError::NotSaved));
    support::set_mode(&path, 0o600);
    store
        .add("new", "x")
        .expect("the file opens now, and the change goes on top of it");
    assert_eq!(listed(&store), pairs(&[("saved", "earlier"), ("new", "x")]));
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_that_cannot_be_moved_is_never_overwritten() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    write(&directory, b"damaged");
    support::set_mode(directory.path(), 0o500);
    let (mut store, opening) = open(&directory);
    assert_eq!(opening, Opening::ReplacedUnreadable { moved: false });
    assert_eq!(store.add("new", "x"), Err(MacroError::NotSaved));
    support::set_mode(directory.path(), 0o700);
    assert_eq!(
        fs::read(directory.path().join("macros.json")).unwrap(),
        b"damaged"
    );
    store.add("new", "x").expect("moved aside now");
    assert_eq!(directory.names("").len(), 2);
}

#[test]
fn no_file_content_makes_opening_panic() {
    let mut generator = Generator::new(0x0AC2_0517);
    let directory = TempDir::new();
    for round in 0..400 {
        let length = generator.below(200);
        let mut bytes = generator.bytes(length);
        if round % 2 == 0 {
            let mut start = br#"{"version":1,"macros":[{"command":"#.to_vec();
            start.append(&mut bytes);
            bytes = start;
        }
        write(&directory, &bytes);
        let (mut store, _) = open(&directory);
        let _ = store.add("fuzzed", "x");
        for name in directory.names("") {
            if name != "macros.json" {
                let _ = fs::remove_file(directory.path().join(name));
            }
        }
    }
}

// MARK: Later versions, cut writes and crashes

#[test]
fn a_file_from_a_later_version_with_an_added_field_loads() {
    let directory = TempDir::new();
    write(
        &directory,
        br#"{ "version": 1, "order": "manual",
              "macros": [ { "command": "sample sign-off", "text": "Best wishes", "enabled": true } ] }"#,
    );
    let (store, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(listed(&store), pairs(&[("sample sign-off", "Best wishes")]));
}

#[test]
fn a_write_cut_short_leaves_the_old_file_in_force() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store.add("sample sign-off", "Best wishes").unwrap();
    drop(store);
    fs::write(
        directory.path().join(".macros.json.1.2.0.tmp"),
        br#"{ "version": 1, "macros": [ { "comm"#,
    )
    .unwrap();
    let (store, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(listed(&store), pairs(&[("sample sign-off", "Best wishes")]));
}

#[test]
fn temporary_files_a_crash_left_are_removed_when_it_opens() {
    let directory = TempDir::new();
    fs::write(directory.path().join(".macros.json.4242.17.0.tmp"), b"half").unwrap();
    fs::write(
        directory.path().join(".settings.json.4242.17.0.tmp"),
        b"not mine",
    )
    .unwrap();
    let (_, opening) = open(&directory);
    assert_eq!(opening, Opening::New);
    assert_eq!(directory.names(""), [".settings.json.4242.17.0.tmp"]);
}
