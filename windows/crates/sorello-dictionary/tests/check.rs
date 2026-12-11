//! `DictionaryStore::check`: what the store would refuse about an edit, answered without making it (ruling A21).
//! The answer is the change's own refusal, by the same rules, and asking changes nothing in memory or on disk. Only a
//! failed write is left for the change to find.

mod common;

use std::sync::Arc;

use common::{Scratch, app, file, id, tokenizer};
use serde_json::json;
use sorello_dictionary::{
    APP_CAPACITY, CAPACITY, ChangeError, DictionaryStore, Edit, EditRefusal, EntryError, Key,
};

fn save(text: &str, strength: f32, apps: &[&str], replacing: Option<&str>) -> Edit {
    Edit::Save {
        text: text.into(),
        strength,
        apps: apps.iter().map(|a| id(a)).collect(),
        replacing: replacing.map(Key::of),
    }
}

/// A store holding two words, one limited to Chat, in a scratch directory of its own.
fn two_words() -> (Scratch, DictionaryStore) {
    let scratch = Scratch::new();
    let (store, _) = DictionaryStore::open(scratch.file(), Some(Arc::new(tokenizer())));
    for edit in [
        Edit::RegisterApp(app("chat.exe", "Chat")),
        save("Zorblax", 1.0, &["chat.exe"], None),
        save("Quint", 2.0, &[], None),
    ] {
        store.apply(edit).expect("seeded");
    }
    (scratch, store)
}

/// Edits of every kind, some allowed and some refused, and what the change itself makes of each.
fn cases() -> Vec<(Edit, Result<(), EditRefusal>)> {
    vec![
        (save("Velmora", 1.41, &[], None), Ok(())),
        (save("Velmora", 1.0, &["chat.exe"], None), Ok(())),
        (save("Zorblax", 8.0, &[], Some("Zorblax")), Ok(())),
        (save("Zorblaxe", 1.0, &[], Some("Zorblax")), Ok(())),
        (
            save("", 1.0, &[], None),
            Err(EditRefusal::Invalid(EntryError::Empty)),
        ),
        (
            save("1234", 1.0, &[], None),
            Err(EditRefusal::Invalid(EntryError::NoLetter)),
        ),
        (
            save("naïve—x", 1.0, &[], None),
            Err(EditRefusal::Invalid(EntryError::Unencodable)),
        ),
        (
            save("Velmora", 9.0, &[], None),
            Err(EditRefusal::Invalid(EntryError::BadStrength)),
        ),
        (
            save("Velmora", 1.0, &["notes.exe"], None),
            Err(EditRefusal::UnknownApp),
        ),
        (Edit::Remove(Key::of("Quint")), Ok(())),
        (Edit::Remove(Key::of("nothing here")), Ok(())),
        (Edit::RegisterApp(app("notes.exe", "Notes")), Ok(())),
        (Edit::RemoveApp(id("chat.exe")), Ok(())),
    ]
}

#[test]
fn a_check_answers_what_the_change_would_refuse() {
    for (edit, expected) in cases() {
        let (_scratch, store) = two_words();
        assert_eq!(store.check(&edit), expected, "{edit:?}");
        let applied = store.apply(edit.clone());
        assert_eq!(
            applied.err(),
            expected.err().map(ChangeError::Refused),
            "the change refuses what the check said: {edit:?}"
        );
    }
}

#[test]
fn a_check_changes_nothing_in_memory_or_on_disk() {
    let (scratch, store) = two_words();
    let before = (store.dictionary(), store.revision(), scratch.read());
    for (edit, _) in cases() {
        let _ = store.check(&edit);
    }
    assert_eq!(
        (store.dictionary(), store.revision(), scratch.read()),
        before
    );
    assert_eq!(
        scratch.listing(),
        ["dictionary.json"],
        "no file was written"
    );
}

#[test]
fn without_a_vocabulary_every_edit_is_refused_for_that_first() {
    let (scratch, writer) = two_words();
    drop(writer);
    let (store, _) = DictionaryStore::open(scratch.file(), None);
    for edit in [
        save("Velmora", 1.0, &[], None),
        save("1234", 1.0, &[], None),
        Edit::Remove(Key::of("Quint")),
        Edit::RegisterApp(app("notes.exe", "Notes")),
    ] {
        assert_eq!(
            store.check(&edit),
            Err(EditRefusal::NoVocabulary),
            "{edit:?}"
        );
    }
    // A vocabulary given later is used by the next check.
    assert!(store.adopt_tokenizer(Arc::new(tokenizer())));
    assert_eq!(
        store.check(&save("1234", 1.0, &[], None)),
        Err(EditRefusal::Invalid(EntryError::NoLetter))
    );
}

#[test]
fn a_check_follows_the_dictionary_as_it_changes() {
    // A full dictionary refuses a new word, never a change to one it holds; removing one makes room.
    let entries: Vec<serde_json::Value> = (0..CAPACITY)
        .map(|i| json!({"text": format!("Word{i}"), "strength": 1.0}))
        .collect();
    let scratch = Scratch::new();
    scratch.write(&file(json!(entries), json!([]), json!([])));
    let (store, _) = DictionaryStore::open(scratch.file(), Some(Arc::new(tokenizer())));
    assert_eq!(store.dictionary().entries().len(), CAPACITY);

    let new = save("Velmora", 1.0, &[], None);
    assert_eq!(store.check(&new), Err(EditRefusal::Full));
    assert_eq!(store.check(&save("Word7", 4.0, &[], Some("Word7"))), Ok(()));
    assert_eq!(store.apply(Edit::Remove(Key::of("Word7"))), Ok(true));
    assert_eq!(store.check(&new), Ok(()));
}

#[test]
fn a_33rd_app_is_refused() {
    let scratch = Scratch::new();
    let (store, _) = DictionaryStore::open(scratch.file(), Some(Arc::new(tokenizer())));
    for i in 0..APP_CAPACITY {
        let edit = Edit::RegisterApp(app(&format!("app{i}.exe"), "An app"));
        assert_eq!(store.check(&edit), Ok(()));
        store.apply(edit).expect("registered");
    }
    assert_eq!(
        store.check(&Edit::RegisterApp(app("one-more.exe", "One more"))),
        Err(EditRefusal::AppsFull)
    );
    // Renaming one it knows is not a 33rd.
    assert_eq!(
        store.check(&Edit::RegisterApp(app("app3.exe", "Renamed"))),
        Ok(())
    );
}

/// A failed write is the one thing a check cannot know: a folder nothing can be written to passes the check and
/// fails the change.
#[cfg(unix)]
#[test]
fn a_write_that_would_fail_passes_the_check() {
    use std::os::unix::fs::PermissionsExt;

    let (scratch, store) = two_words();
    let folder = scratch.file().parent().expect("a folder").to_path_buf();
    let set_mode = |mode| {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode))
            .expect("permissions")
    };
    set_mode(0o500);
    let probe = std::fs::write(folder.join("probe"), b"x").is_err();
    let checked = store.check(&save("Velmora", 1.0, &[], None));
    let applied = store.apply(save("Velmora", 1.0, &[], None));
    set_mode(0o700);
    assert!(
        probe,
        "file permissions do not bind this process (is it running as root?), so this test cannot run"
    );
    assert_eq!(checked, Ok(()));
    assert_eq!(applied, Err(ChangeError::NotSaved));
}
