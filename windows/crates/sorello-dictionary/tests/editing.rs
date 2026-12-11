//! The editing rules and app scopes (DESIGN §1.1, §3.3, §3.6), on the pure `Dictionary` value. Ported from the Mac's
//! `EntryTests.dictionaryRules`, `AppScopeTests` and `PublicEditingTests`. Every app and word is invented.

mod common;

use std::collections::BTreeSet;

use common::{app, entry, id, tokenizer};
use sorello_dictionary::{
    APP_CAPACITY, App, AppId, CAPACITY, Dictionary, Edit, EditRefusal, EntryError, Key, Tokenizer,
};

fn save(text: &str, strength: f32, apps: &[&str], replacing: Option<&str>) -> Edit {
    Edit::Save {
        text: text.into(),
        strength,
        apps: apps.iter().map(|a| id(a)).collect(),
        replacing: replacing.map(Key::of),
    }
}

fn k(text: &str) -> Key {
    Key::of(text)
}

fn apply(dictionary: &Dictionary, edit: Edit) -> Dictionary {
    dictionary
        .edited(&edit, &tokenizer())
        .unwrap_or_else(|e| panic!("{edit:?} refused: {e:?}"))
}

fn refusal(dictionary: &Dictionary, edit: Edit) -> EditRefusal {
    dictionary.edited(&edit, &tokenizer()).expect_err("refused")
}

fn texts(dictionary: &Dictionary) -> Vec<&str> {
    dictionary.entries().iter().map(|e| e.text()).collect()
}

fn ids(list: &[&str]) -> Vec<AppId> {
    list.iter().map(|a| id(a)).collect()
}

/// chat.exe and mail.exe known; "Zorbik" in chat only, "Plexa" in chat and mail, "Kubernetes" everywhere.
fn sample() -> Dictionary {
    let mut dictionary = Dictionary::new();
    for edit in [
        Edit::RegisterApp(app("chat.exe", "Chat")),
        Edit::RegisterApp(app("mail.exe", "Mail")),
        save("Kubernetes", 1.0, &[], None),
        save("Zorbik", 2.0, &["chat.exe"], None),
        save("Plexa", 1.41, &["mail.exe", "chat.exe"], None),
    ] {
        dictionary = apply(&dictionary, edit);
    }
    dictionary
}

#[test]
fn app_identity() {
    assert_eq!(AppId::new("chat.exe").unwrap().as_str(), "chat.exe");
    assert_eq!(
        AppId::new("WINWORD.EXE").unwrap(),
        AppId::new("winword.exe").unwrap(),
        "folded"
    );
    assert!(
        AppId::new("My App (x86).exe").is_some(),
        "spaces and brackets are file name characters"
    );
    assert!(AppId::new("Ünïcode.exe").is_some());
    for bad in [
        "", "a/b.exe", "a\\b.exe", "a:b", "a*b", "a?b", "a\"b", "a<b", "a>b", "a|b", "a\u{7}b",
    ] {
        assert!(
            AppId::new(bad).is_none(),
            "{bad:?} is not an executable name"
        );
    }
    assert!(
        AppId::new(&"a".repeat(155)).is_some(),
        "155 bytes is the longest"
    );
    assert!(AppId::new(&"a".repeat(156)).is_none());
    assert!(
        AppId::new(&"é".repeat(78)).is_none(),
        "the limit is in UTF-8 bytes"
    );

    assert_eq!(app("chat.exe", "  Chat\n").name(), "Chat");
    assert_eq!(app("chat.exe", "Ch\u{7}at").name(), "Chat");
    assert_eq!(
        app("chat.exe", " \t ").name(),
        "chat.exe",
        "an empty name falls back to the id"
    );
    assert_eq!(
        app("chat.exe", &"é".repeat(150)).name().chars().count(),
        100
    );
    // A cut that ends in a space is trimmed again, so an app made from its own name is unchanged.
    let cut = app("chat.exe", &format!("{} tail", "a".repeat(99)));
    assert_eq!(cut.name(), "a".repeat(99));
    assert_eq!(App::new(cut.id().clone(), cut.name()), cut);
    assert_eq!(app("chat.exe", "Chat").id(), &id("chat.exe"));
}

#[test]
fn scopes() {
    let dictionary = sample();
    assert_eq!(
        dictionary.apps(),
        [app("chat.exe", "Chat"), app("mail.exe", "Mail")]
    );
    assert_eq!(dictionary.apps_of(&k("kubernetes")), ids(&[]));
    assert_eq!(dictionary.apps_of(&k("ZORBIK")), ids(&["chat.exe"]));
    assert_eq!(
        dictionary.apps_of(&k("plexa")),
        ids(&["chat.exe", "mail.exe"]),
        "sorted"
    );
    assert_eq!(dictionary.apps_of(&k("absent")), ids(&[]));
}

#[test]
fn the_words_a_dictation_uses() {
    let dictionary = sample();
    let words = |app: Option<&str>| {
        let (entries, kept) = dictionary.words_for(app.map(id).as_ref());
        (
            entries
                .iter()
                .map(|e| e.text().to_owned())
                .collect::<Vec<_>>(),
            kept.map(|a| a.as_str().to_owned()),
        )
    };
    assert_eq!(words(None), (vec!["Kubernetes".into()], None));
    assert_eq!(
        words(Some("chat.exe")),
        (
            vec!["Kubernetes".into(), "Zorbik".into(), "Plexa".into()],
            Some("chat.exe".into())
        )
    );
    assert_eq!(
        words(Some("mail.exe")),
        (
            vec!["Kubernetes".into(), "Plexa".into()],
            Some("mail.exe".into())
        )
    );
    // Only an app with limited words is recorded, so every other app shares the global graph.
    assert_eq!(words(Some("other.exe")), (vec!["Kubernetes".into()], None));
    let registered = apply(&dictionary, Edit::RegisterApp(app("notes.exe", "Notes")));
    assert_eq!(registered.words_for(Some(&id("notes.exe"))).1, None);
    let strengths: Vec<f32> = dictionary
        .words_for(Some(&id("chat.exe")))
        .0
        .iter()
        .map(|e| e.strength())
        .collect();
    assert_eq!(strengths, [1.0, 2.0, 1.41]);
}

#[test]
fn saving() {
    let mut dictionary = Dictionary::new();
    dictionary = apply(&dictionary, save("NixOS", 1.0, &[], None));
    // The same key replaces in place.
    dictionary = apply(&dictionary, save("nixos", 2.0, &[], None));
    assert_eq!(dictionary.entries(), [entry("nixos", 2.0)]);
    // Editing an entry into another word removes the word it was.
    dictionary = apply(&dictionary, save("Quint", 2.0, &[], Some("NIXOS")));
    assert_eq!(texts(&dictionary), ["Quint"]);
    // Replacing a key that is not there just saves.
    dictionary = apply(&dictionary, save("Vellum", 1.0, &[], Some("absent")));
    assert_eq!(texts(&dictionary), ["Quint", "Vellum"]);
    // Positions survive removals and replacements.
    for word in ["Alpha", "Bravo", "Charlie"] {
        dictionary = apply(&dictionary, save(word, 1.0, &[], None));
    }
    dictionary = apply(&dictionary, Edit::Remove(k("bravo")));
    dictionary = apply(&dictionary, save("CHARLIE", 4.0, &[], None));
    assert_eq!(texts(&dictionary), ["Quint", "Vellum", "Alpha", "CHARLIE"]);
    dictionary = apply(&dictionary, save("Bravo", 2.0, &[], None));
    assert_eq!(
        texts(&dictionary),
        ["Quint", "Vellum", "Alpha", "CHARLIE", "Bravo"]
    );
    // Saving the same word again changes nothing.
    assert_eq!(
        apply(&dictionary, save("Bravo", 2.0, &[], None)),
        dictionary
    );
    // The original is never changed.
    let before = dictionary.clone();
    let _ = apply(&dictionary, Edit::Remove(k("bravo")));
    assert_eq!(dictionary, before);
}

#[test]
fn refusals() {
    let dictionary = sample();
    assert_eq!(
        refusal(&dictionary, save("", 1.0, &[], None)),
        EditRefusal::Invalid(EntryError::Empty)
    );
    assert_eq!(
        refusal(&dictionary, save("Quint", 9.0, &[], None)),
        EditRefusal::Invalid(EntryError::BadStrength)
    );
    assert_eq!(
        refusal(&dictionary, save("naïve—x", 1.0, &["chat.exe"], None)),
        EditRefusal::Invalid(EntryError::Unencodable)
    );
    assert_eq!(
        refusal(&dictionary, save("Quillon", 1.0, &["unknown.exe"], None)),
        EditRefusal::UnknownApp
    );
    // Removing what is not there changes nothing.
    assert_eq!(apply(&dictionary, Edit::Remove(k("absent"))), dictionary);
    assert_eq!(
        apply(&dictionary, Edit::RemoveApp(id("unknown.exe"))),
        dictionary
    );
}

#[test]
fn capacity_counts_every_entry() {
    let mut dictionary = apply(
        &Dictionary::new(),
        Edit::RegisterApp(app("chat.exe", "Chat")),
    );
    for index in 0..CAPACITY {
        let apps: &[&str] = if index % 2 == 0 { &["chat.exe"] } else { &[] };
        dictionary = apply(&dictionary, save(&format!("word{index}x"), 1.0, apps, None));
    }
    assert_eq!(
        refusal(&dictionary, save("overflow", 1.0, &["chat.exe"], None)),
        EditRefusal::Full
    );
    assert_eq!(
        refusal(&dictionary, save("overflow", 1.0, &[], None)),
        EditRefusal::Full
    );
    // Full is reported before an unknown app.
    assert_eq!(
        refusal(&dictionary, save("overflow", 1.0, &["unknown.exe"], None)),
        EditRefusal::Full
    );
    // An entry already there can still change, and a rename at capacity frees its own place first.
    let replaced = apply(&dictionary, save("WORD0X", 3.0, &[], None));
    assert_eq!(replaced.entries()[0], entry("WORD0X", 3.0));
    let renamed = apply(&dictionary, save("overflow", 1.0, &[], Some("word0x")));
    assert_eq!(renamed.entries().len(), CAPACITY);
}

#[test]
fn editing_apps() {
    let mut dictionary = sample();
    // Saving sets the apps; an edit can widen, narrow or clear them.
    dictionary = apply(
        &dictionary,
        save("Zorbik", 2.0, &["chat.exe", "mail.exe"], Some("zorbik")),
    );
    assert_eq!(
        dictionary.apps_of(&k("zorbik")),
        ids(&["chat.exe", "mail.exe"])
    );
    dictionary = apply(&dictionary, save("Zorbik", 2.0, &[], Some("zorbik")));
    assert_eq!(
        dictionary.apps_of(&k("zorbik")),
        ids(&[]),
        "no apps means everywhere"
    );
    dictionary = apply(
        &dictionary,
        save("Zorbik", 2.0, &["mail.exe"], Some("zorbik")),
    );
    // A new text keeps the apps it is given under the new key, and the old key keeps none.
    dictionary = apply(
        &dictionary,
        save("Zorbix", 2.0, &["mail.exe"], Some("zorbik")),
    );
    assert_eq!(dictionary.apps_of(&k("zorbik")), ids(&[]));
    assert_eq!(dictionary.apps_of(&k("zorbix")), ids(&["mail.exe"]));
    // Removing an entry removes its apps; adding it again starts from what the save says.
    dictionary = apply(&dictionary, Edit::Remove(k("zorbix")));
    assert_eq!(dictionary.apps_of(&k("zorbix")), ids(&[]));
    dictionary = apply(&dictionary, save("Zorbix", 1.0, &[], None));
    assert!(
        dictionary
            .words_for(None)
            .0
            .iter()
            .any(|e| e.text() == "Zorbix"),
        "no stale limit survives"
    );
}

#[test]
fn registering_and_removing_apps() {
    let mut dictionary = sample();
    // A known app is renamed in place.
    dictionary = apply(&dictionary, Edit::RegisterApp(app("chat.exe", "Chat Pro")));
    assert_eq!(
        dictionary.apps(),
        [app("chat.exe", "Chat Pro"), app("mail.exe", "Mail")]
    );
    assert_eq!(
        apply(&dictionary, Edit::RegisterApp(app("chat.exe", "Chat Pro"))),
        dictionary
    );

    // A word only in the removed app is removed, never made global.
    dictionary = apply(&dictionary, Edit::RemoveApp(id("chat.exe")));
    assert_eq!(dictionary.apps(), [app("mail.exe", "Mail")]);
    assert_eq!(texts(&dictionary), ["Kubernetes", "Plexa"]);
    assert_eq!(dictionary.apps_of(&k("plexa")), ids(&["mail.exe"]));
    dictionary = apply(&dictionary, Edit::RemoveApp(id("mail.exe")));
    assert_eq!(texts(&dictionary), ["Kubernetes"]);
    assert!(dictionary.apps().is_empty());

    let mut full = Dictionary::new();
    for index in 0..APP_CAPACITY {
        full = apply(
            &full,
            Edit::RegisterApp(app(&format!("app{index}.exe"), &format!("App {index}"))),
        );
    }
    assert_eq!(
        refusal(&full, Edit::RegisterApp(app("extra.exe", "Extra"))),
        EditRefusal::AppsFull
    );
    let renamed = apply(&full, Edit::RegisterApp(app("app0.exe", "Renamed")));
    assert_eq!(renamed.apps()[0], App::new(id("app0.exe"), "Renamed"));
    assert_eq!(renamed.apps().len(), APP_CAPACITY);
}

#[test]
fn the_tokenizer_checks_every_save() {
    let latin = Tokenizer::from_pieces(&["<unk>", "▁", "a", "b"]).unwrap();
    let dictionary = Dictionary::new();
    assert!(
        dictionary
            .edited(&save("ab", 1.0, &[], None), &latin)
            .is_ok()
    );
    assert_eq!(
        dictionary.edited(&save("abc", 1.0, &[], None), &latin),
        Err(EditRefusal::Invalid(EntryError::Unencodable))
    );
    let empty: BTreeSet<AppId> = BTreeSet::new();
    assert_eq!(
        dictionary
            .edited(
                &Edit::Save {
                    text: "a".into(),
                    strength: 1.0,
                    apps: empty,
                    replacing: None
                },
                &latin
            )
            .unwrap()
            .entries()
            .len(),
        1
    );
}
