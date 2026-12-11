//! `dictionary.json` and the store that owns it (ARCHITECTURE.md, section 8, "The dictionary's file";
//! DESIGN §3.2, §3.3). Ported from the Mac's `StoreTests` and `AppScopeTests.storeSnapshots`, against real files
//! in a scratch directory.

mod common;

use std::sync::Arc;

use common::{Scratch, app, entry, file, id, loads, loads_with, tokenizer};
use serde_json::json;
use sorello_dictionary::{
    ChangeError, Dictionary, DictionarySnapshot, DictionaryStore, Edit, EditRefusal, EntryError,
    Key, Opening, PreparedCache,
};

fn save(text: &str, strength: f32) -> Edit {
    Edit::Save {
        text: text.into(),
        strength,
        apps: Default::default(),
        replacing: None,
    }
}

fn save_in(text: &str, strength: f32, apps: &[&str]) -> Edit {
    Edit::Save {
        text: text.into(),
        strength,
        apps: apps.iter().map(|a| id(a)).collect(),
        replacing: None,
    }
}

fn open(scratch: &Scratch) -> (DictionaryStore, Opening) {
    DictionaryStore::open(scratch.file(), Some(Arc::new(tokenizer())))
}

fn texts(store: &DictionaryStore) -> Vec<String> {
    store
        .dictionary()
        .entries()
        .iter()
        .map(|e| e.text().to_owned())
        .collect()
}

#[test]
fn the_file_format() {
    let scratch = Scratch::new();
    let (store, _) = open(&scratch);
    for edit in [
        Edit::RegisterApp(app("chat.exe", "Chat")),
        Edit::RegisterApp(app("mail.exe", "Mail")),
        save("Kubernetes", 1.0),
        save_in("Plexa", 1.5, &["mail.exe", "chat.exe"]),
    ] {
        assert_eq!(store.apply(edit), Ok(true));
    }
    let written = String::from_utf8(scratch.read()).unwrap();
    assert_eq!(
        written,
        r#"{"apps":[{"id":"chat.exe","name":"Chat"},{"id":"mail.exe","name":"Mail"}],"entries":[{"strength":1.0,"text":"Kubernetes"},{"apps":["chat.exe","mail.exe"],"strength":1.5,"text":"Plexa"}],"ignore":[],"version":1}"#
    );
}

#[test]
fn a_file_in_the_macs_spelling_loads() {
    // Integral strengths written without a fraction, keys this format does not name, and an ignored key.
    let scratch = Scratch::new();
    scratch.write(
        br#"{"apps":[{"id":"chat.exe","name":"Chat"}],"entries":[{"strength":1,"text":"Kubernetes"},{"apps":["chat.exe"],"soundsLike":["plecks"],"strength":1.5,"text":"Plexa"}],"ignore":["a/b"],"version":1,"extra":true}"#,
    );
    let (store, opening) = open(&scratch);
    assert_eq!(opening, Opening::Loaded);
    let dictionary = store.dictionary();
    assert_eq!(
        dictionary.entries(),
        [entry("Kubernetes", 1.0), entry("Plexa", 1.5)]
    );
    assert_eq!(dictionary.apps_of(&Key::of("plexa")), [id("chat.exe")]);
    // The ignore list round-trips through the next write.
    assert_eq!(store.apply(save("NixOS", 1.0)), Ok(true));
    assert!(
        String::from_utf8(scratch.read())
            .unwrap()
            .contains(r#""ignore":["a/b"]"#)
    );
}

#[test]
fn every_saved_dictionary_loads_again() {
    let scratch = Scratch::new();
    let (store, _) = open(&scratch);
    store
        .apply(Edit::RegisterApp(app("chat.exe", "Chat")))
        .unwrap();
    store.apply(save("NixOS", 1.41)).unwrap();
    store
        .apply(save_in("Plexa Bay", 0.25, &["chat.exe"]))
        .unwrap();
    store.apply(save("x1", 8.0)).unwrap();
    let (again, opening) = open(&scratch);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(again.dictionary(), store.dictionary());
}

#[test]
fn every_strength_in_range_survives_the_file() {
    // Strengths are f32 in the file's decimal; every preset and a sweep across the range comes back bit for bit.
    let scratch = Scratch::new();
    let (store, _) = open(&scratch);
    let mut strengths: Vec<f32> = sorello_dictionary::STRENGTH_PRESETS.to_vec();
    let mut bits = 0.25f32.to_bits();
    while f32::from_bits(bits) <= 8.0 {
        strengths.push(f32::from_bits(bits));
        bits += 65_537;
    }
    strengths.push(8.0);
    for (index, strength) in strengths.iter().take(1000).enumerate() {
        store.apply(save(&format!("w{index}x"), *strength)).unwrap();
    }
    let (again, _) = open(&scratch);
    let loaded: Vec<u32> = again
        .dictionary()
        .entries()
        .iter()
        .map(|e| e.strength().to_bits())
        .collect();
    let saved: Vec<u32> = strengths.iter().take(1000).map(|s| s.to_bits()).collect();
    assert_eq!(loaded, saved);
}

#[test]
fn corrupt_files_are_unreadable() {
    let chat = json!({"id": "chat.exe", "name": "Chat"});
    let corrupt: Vec<Vec<u8>> = vec![
        b"not json".to_vec(),
        br#"["eldar"]"#.to_vec(),
        serde_json::to_vec(&json!({"version": 2, "entries": [], "ignore": [], "apps": []}))
            .unwrap(),
        br#"{"entries":[],"ignore":[],"apps":[]}"#.to_vec(),
        br#"{"version":1,"ignore":[],"apps":[]}"#.to_vec(),
        br#"{"version":1,"entries":[],"apps":[]}"#.to_vec(),
        br#"{"version":1,"entries":[],"ignore":[]}"#.to_vec(),
        file(
            json!([{"text": "NixOS", "strength": 9}]),
            json!([]),
            json!([]),
        ),
        file(
            json!([{"text": "  NixOS", "strength": 1}]),
            json!([]),
            json!([]),
        ),
        file(
            json!([{"text": "New  York", "strength": 1}]),
            json!([]),
            json!([]),
        ),
        file(
            json!([{"text": "NixOS", "strength": 1}, {"text": "nixos", "strength": 2}]),
            json!([]),
            json!([]),
        ),
        file(json!([{"text": "NixOS"}]), json!([]), json!([])),
        file(
            json!([{"text": "1234", "strength": 1}]),
            json!([]),
            json!([]),
        ),
        file(json!([]), json!(["Eldar"]), json!([])),
        file(json!([]), json!(["eldar", "eldar"]), json!([])),
        file(json!([]), json!([""]), json!([])),
        file(
            json!([]),
            json!([]),
            json!([{"id": "a/b.exe", "name": "Chat"}]),
        ),
        file(
            json!([]),
            json!([]),
            json!([{"id": "Chat.exe", "name": "Chat"}]),
        ),
        file(
            json!([]),
            json!([]),
            json!([{"id": "chat.exe", "name": " Chat"}]),
        ),
        file(
            json!([]),
            json!([]),
            json!([{"id": "chat.exe", "name": ""}]),
        ),
        file(json!([]), json!([]), json!([{"id": "chat.exe"}])),
        file(json!([]), json!([]), json!([chat, chat])),
        file(
            json!([{"text": "Zorbik", "strength": 1, "apps": []}]),
            json!([]),
            json!([chat]),
        ),
        file(
            json!([{"text": "Zorbik", "strength": 1, "apps": ["mail.exe"]}]),
            json!([]),
            json!([chat]),
        ),
        file(
            json!([{"text": "Zorbik", "strength": 1, "apps": ["chat.exe", "chat.exe"]}]),
            json!([]),
            json!([chat]),
        ),
        file(
            json!(
                (0..=1000)
                    .map(|i| json!({"text": format!("w{i}x"), "strength": 1}))
                    .collect::<Vec<_>>()
            ),
            json!([]),
            json!([]),
        ),
        file(
            json!([]),
            json!((0..=1000).map(|i| format!("w{i}")).collect::<Vec<_>>()),
            json!([]),
        ),
        file(
            json!([]),
            json!([]),
            json!(
                (0..=32)
                    .map(|i| json!({"id": format!("app{i}.exe"), "name": "App"}))
                    .collect::<Vec<_>>()
            ),
        ),
        vec![b' '; 16 * 1024 * 1024 + 1],
    ];
    for bytes in &corrupt {
        assert!(
            !loads(bytes),
            "must be unreadable: {}",
            String::from_utf8_lossy(&bytes[..bytes.len().min(200)])
        );
    }
    // Exactly at the limits it loads.
    assert!(loads(&file(
        json!(
            (0..1000)
                .map(|i| json!({"text": format!("w{i}x"), "strength": 1}))
                .collect::<Vec<_>>()
        ),
        json!([]),
        json!([])
    )));
    assert!(loads(&file(
        json!([]),
        json!((0..1000).map(|i| format!("w{i}")).collect::<Vec<_>>()),
        json!([])
    )));
}

#[test]
fn an_entry_the_vocabulary_cannot_spell_needs_a_vocabulary_to_be_refused() {
    let bytes = file(
        json!([{"text": "naïve—x", "strength": 1}]),
        json!([]),
        json!([]),
    );
    assert!(
        loads(&bytes),
        "without a vocabulary only the <unk> check is skipped"
    );
    assert!(!loads_with(&bytes, Some(tokenizer())));
    let control = file(
        json!([{"text": "a\u{7}b", "strength": 1}]),
        json!([]),
        json!([]),
    );
    assert!(
        !loads(&control),
        "a control character is unencodable without a vocabulary too"
    );
}

#[test]
fn a_full_dictionary_loads_again() {
    // The largest file this format allows: every entry 100 four-byte scalars limited to all 32 apps with the
    // longest ids, 1000 ignored keys of 300 four-byte scalars, 32 apps with 100-scalar names.
    let wide = |first: u32, count: usize| {
        std::iter::once(char::from_u32(first).unwrap())
            .chain(std::iter::repeat_n('\u{20000}', count - 1))
            .collect::<String>()
    };
    let apps: Vec<serde_json::Value> = (0..32)
        .map(|i| json!({"id": format!("{i:03}{}", "a".repeat(152)), "name": wide(0x20000, 100)}))
        .collect();
    let ids: Vec<String> = (0..32)
        .map(|i| format!("{i:03}{}", "a".repeat(152)))
        .collect();
    let entries: Vec<serde_json::Value> = (0..1000)
        .map(|i| json!({"text": wide(0x20000 + i, 100), "strength": 1.0, "apps": ids}))
        .collect();
    let ignore: Vec<String> = (0..1000).map(|i| wide(0x20000 + i, 300)).collect();
    let bytes = file(json!(entries), json!(ignore), json!(apps));
    assert!(bytes.len() > 4 << 20, "several MiB: {}", bytes.len());

    let scratch = Scratch::new();
    scratch.write(&bytes);
    let (store, opening) = DictionaryStore::open(scratch.file(), None);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(store.dictionary().entries().len(), 1000);
    // What the store writes back loads again. Removing needs a vocabulary but checks no entry against it.
    assert!(store.adopt_tokenizer(Arc::new(tokenizer())));
    assert_eq!(
        store.apply(Edit::Remove(Key::of(&wide(0x20000, 100)))),
        Ok(true)
    );
    let written = scratch.read();
    assert!(written.len() <= 16 << 20);
    let (again, opening) = DictionaryStore::open(scratch.file(), None);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(again.dictionary(), store.dictionary());
}

#[test]
fn a_new_store_starts_empty_and_saves() {
    let scratch = Scratch::new();
    let (store, opening) = open(&scratch);
    assert_eq!(opening, Opening::New);
    assert_eq!(*store.dictionary(), Dictionary::new());
    assert!(store.can_edit());
    assert!(
        !scratch.file().exists(),
        "nothing is written before a change"
    );
    let first = store.revision();
    assert_eq!(first, 1);

    assert_eq!(store.apply(save("  Zorblax ", 1.41)), Ok(true));
    assert_eq!(store.revision(), first + 1, "a change raises the revision");
    assert_eq!(texts(&store), ["Zorblax"]);
    assert_eq!(
        scratch.listing(),
        ["dictionary.json"],
        "no temporary file is left behind"
    );

    // An edit that changes nothing is neither written nor published.
    let written = scratch.read();
    assert_eq!(store.apply(save("Zorblax", 1.41)), Ok(false));
    assert_eq!(store.apply(Edit::Remove(Key::of("absent"))), Ok(false));
    assert_eq!(store.apply(Edit::RemoveApp(id("absent.exe"))), Ok(false));
    assert_eq!(store.revision(), first + 1);
    assert_eq!(scratch.read(), written);

    let (again, opening) = open(&scratch);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(again.dictionary(), store.dictionary());
}

#[test]
fn refused_changes_change_nothing() {
    let scratch = Scratch::new();
    let (store, _) = open(&scratch);
    store.apply(save("Zorblax", 1.0)).unwrap();
    let (before, revision, bytes) = (store.dictionary(), store.revision(), scratch.read());
    assert_eq!(
        store.apply(save("naïve—x", 1.0)),
        Err(ChangeError::Refused(EditRefusal::Invalid(
            EntryError::Unencodable
        )))
    );
    assert_eq!(
        store.apply(save("Quint", 9.0)),
        Err(ChangeError::Refused(EditRefusal::Invalid(
            EntryError::BadStrength
        )))
    );
    assert_eq!(
        store.apply(save_in("Quint", 1.0, &["unknown.exe"])),
        Err(ChangeError::Refused(EditRefusal::UnknownApp))
    );
    assert_eq!(
        (store.dictionary(), store.revision(), scratch.read()),
        (before, revision, bytes)
    );
}

#[cfg(unix)]
fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Fails, saying why, when permissions cannot stop this process (it runs as a superuser): these tests would otherwise
/// pass without testing anything. Run them as an ordinary user.
#[cfg(unix)]
fn needs_permissions_to_bind(scratch: &Scratch) {
    let probe = scratch.directory.join("probe");
    std::fs::write(&probe, b"x").unwrap();
    set_mode(&probe, 0o000);
    let blocked = std::fs::read(&probe).is_err();
    set_mode(&probe, 0o600);
    std::fs::remove_file(&probe).unwrap();
    assert!(
        blocked,
        "file permissions do not bind this process (is it running as root?), so this test cannot run; run it as an \
         ordinary user"
    );
}

#[cfg(unix)]
#[test]
fn a_failed_write_refuses_the_change() {
    let scratch = Scratch::new();
    needs_permissions_to_bind(&scratch);
    let (store, _) = open(&scratch);
    store.apply(save("Zorblax", 1.0)).unwrap();
    let (before, revision, bytes) = (store.dictionary(), store.revision(), scratch.read());
    let folder = scratch.file().parent().unwrap().to_path_buf();
    set_mode(&folder, 0o500);
    assert_eq!(store.apply(save("Quint", 1.0)), Err(ChangeError::NotSaved));
    assert_eq!((store.dictionary(), store.revision()), (before, revision));
    set_mode(&folder, 0o700);
    assert_eq!(scratch.read(), bytes, "the saved dictionary is untouched");
    assert_eq!(
        scratch.listing(),
        ["dictionary.json"],
        "no temporary file is left behind"
    );
    assert_eq!(store.apply(save("Quint", 1.0)), Ok(true));
    assert_eq!(texts(&store), ["Zorblax", "Quint"]);
}

#[test]
fn an_unreadable_file_is_moved_aside() {
    let scratch = Scratch::new();
    let garbage = b"synthetic garbage".to_vec();
    scratch.write(&garbage);
    let (store, opening) = open(&scratch);
    assert_eq!(opening, Opening::ReplacedUnreadable { moved: true });
    let moved_aside = |scratch: &Scratch| -> Vec<String> {
        scratch
            .listing()
            .into_iter()
            .filter(|n| n.starts_with("dictionary-unreadable-") && n.ends_with(".json"))
            .collect()
    };
    let moved = moved_aside(&scratch);
    assert_eq!(moved.len(), 1, "beside it: {:?}", scratch.listing());
    let folder = scratch.file().parent().unwrap().to_path_buf();
    assert_eq!(
        std::fs::read(folder.join(&moved[0])).unwrap(),
        garbage,
        "kept as it was"
    );
    assert_eq!(*store.dictionary(), Dictionary::new());
    assert!(store.can_edit());
    assert!(loads(&scratch.read()), "an empty dictionary replaces it");
    store.apply(save("Zorblax", 1.0)).unwrap();

    // A second unreadable file never overwrites the first one moved aside.
    scratch.write(&garbage);
    let (_, opening) = open(&scratch);
    assert_eq!(opening, Opening::ReplacedUnreadable { moved: true });
    let both = moved_aside(&scratch);
    assert_eq!(both.len(), 2, "{both:?}");
    assert!(both.contains(&moved[0]));
}

#[cfg(unix)]
#[test]
fn an_unmovable_file_is_left_alone_until_it_can_be_moved() {
    let scratch = Scratch::new();
    needs_permissions_to_bind(&scratch);
    scratch.write(b"synthetic garbage");
    let folder = scratch.file().parent().unwrap().to_path_buf();
    set_mode(&folder, 0o500);
    let (store, opening) = open(&scratch);
    assert_eq!(opening, Opening::ReplacedUnreadable { moved: false });
    assert!(
        store.can_edit(),
        "a file that could not be moved does not count against editing: the next change tries again"
    );
    assert_eq!(
        store.apply(save("Zorblax", 1.0)),
        Err(ChangeError::NotSaved)
    );
    set_mode(&folder, 0o700);
    assert_eq!(
        scratch.read(),
        b"synthetic garbage",
        "nothing was written over it"
    );

    // Once it can be moved, the next change moves it aside and saves, with no relaunch.
    assert_eq!(store.apply(save("Zorblax", 1.0)), Ok(true));
    assert_eq!(texts(&store), ["Zorblax"]);
    let names = scratch.listing();
    assert_eq!(names.len(), 2, "{names:?}");
    let moved = names
        .iter()
        .find(|n| n.starts_with("dictionary-unreadable-"))
        .unwrap();
    assert_eq!(
        std::fs::read(folder.join(moved)).unwrap(),
        b"synthetic garbage"
    );
}

#[test]
fn temporary_files_a_crash_left_are_removed_when_it_opens() {
    let scratch = Scratch::new();
    let (writer, _) = open(&scratch);
    writer.apply(save("Zorblax", 1.0)).unwrap();
    let folder = scratch.file().parent().unwrap().to_path_buf();
    std::fs::write(folder.join(".dictionary.json.4242.17.0.tmp"), b"half").unwrap();
    std::fs::write(
        folder.join(".settings.json.4242.17.0.tmp"),
        b"not the dictionary's",
    )
    .unwrap();
    let (store, opening) = open(&scratch);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(texts(&store), ["Zorblax"]);
    assert_eq!(
        scratch.listing(),
        [".settings.json.4242.17.0.tmp", "dictionary.json"]
    );
}

#[test]
fn a_cache_never_confuses_two_stores_or_a_snapshot_made_by_hand() {
    // Two stores at the same revision with different words: what one prepared is never served for the other.
    let (first, second) = (Scratch::new(), Scratch::new());
    let (a, _) = open(&first);
    let (b, _) = open(&second);
    a.apply(save("Zorblax", 1.0)).unwrap();
    b.apply(save("Quint", 1.0)).unwrap();
    assert_eq!(a.revision(), b.revision());
    let tokenizer = tokenizer();
    let mut cache = PreparedCache::new();
    let from_a = cache.prepare(&a.snapshot(None), &tokenizer);
    let from_b = cache.prepare(&b.snapshot(None), &tokenizer);
    assert!(!Arc::ptr_eq(&from_a, &from_b));
    assert_eq!(from_b.restore_casing("quint zorblax"), "Quint zorblax");
    assert!(Arc::ptr_eq(
        &from_b,
        &cache.prepare(&b.snapshot(None), &tokenizer)
    ));

    // A snapshot made by hand, at a revision a store also has, is its own.
    let by_hand = DictionarySnapshot::new(b.revision(), vec![entry("Wexlo", 1.0)], None);
    let prepared = cache.prepare(&by_hand, &tokenizer);
    assert_eq!(prepared.restore_casing("quint wexlo"), "quint Wexlo");
    assert!(
        Arc::ptr_eq(&prepared, &cache.prepare(&by_hand.clone(), &tokenizer)),
        "a copy is the same"
    );
    let again = DictionarySnapshot::new(b.revision(), vec![entry("Quint", 1.0)], None);
    assert!(!Arc::ptr_eq(&from_b, &cache.prepare(&again, &tokenizer)));
}

#[cfg(unix)]
#[test]
fn an_unopenable_file_is_left_alone() {
    let scratch = Scratch::new();
    needs_permissions_to_bind(&scratch);
    let (writer, _) = open(&scratch);
    writer.apply(save("Zorblax", 2.0)).unwrap();
    let saved = scratch.read();
    set_mode(&scratch.file(), 0o000);

    let (store, opening) = open(&scratch);
    assert_eq!(opening, Opening::Unopenable);
    assert_eq!(*store.dictionary(), Dictionary::new());
    assert!(store.can_edit());
    assert_eq!(store.apply(save("Quint", 1.0)), Err(ChangeError::NotSaved));
    assert_eq!(
        scratch.listing(),
        ["dictionary.json"],
        "nothing is moved aside"
    );

    // Once it opens, the next change starts from what it holds.
    set_mode(&scratch.file(), 0o600);
    assert_eq!(scratch.read(), saved, "nothing was written over it");
    let revision = store.revision();
    assert_eq!(store.apply(save("Quint", 1.0)), Ok(true));
    assert_eq!(texts(&store), ["Zorblax", "Quint"]);
    assert_eq!(
        store.revision(),
        revision + 2,
        "adopting the file is a change of its own"
    );
}

#[cfg(unix)]
#[test]
fn an_unsearchable_directory_is_not_an_empty_dictionary() {
    let scratch = Scratch::new();
    needs_permissions_to_bind(&scratch);
    let (writer, _) = open(&scratch);
    writer.apply(save("Zorblax", 2.0)).unwrap();
    let folder = scratch.file().parent().unwrap().to_path_buf();
    set_mode(&folder, 0o000);
    let (store, opening) = open(&scratch);
    assert_eq!(opening, Opening::Unopenable);
    assert_eq!(store.apply(save("Quint", 1.0)), Err(ChangeError::NotSaved));
    set_mode(&folder, 0o700);
    store.apply(save("Quint", 1.0)).unwrap();
    assert_eq!(
        texts(&store),
        ["Zorblax", "Quint"],
        "the hidden dictionary survives"
    );
}

/// Opens the dictionary file the way an indexer, an antivirus scanner or a backup tool might: reading, and letting
/// others read but not write, rename or delete it.
#[cfg(windows)]
fn hold_open(scratch: &Scratch) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(scratch.file())
        .unwrap()
}

/// Ruling F1: a file another process holds open for a moment is still saved, after a short wait.
#[cfg(windows)]
#[test]
fn a_file_held_open_for_a_moment_is_saved() {
    let scratch = Scratch::new();
    let (store, _) = open(&scratch);
    store.apply(save("Zorblax", 1.0)).unwrap();
    let held = hold_open(&scratch);
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(held);
    });
    assert_eq!(store.apply(save("Quint", 1.0)), Ok(true));
    release.join().unwrap();
    assert_eq!(texts(&store), ["Zorblax", "Quint"]);
    let (again, _) = open(&scratch);
    assert_eq!(again.dictionary(), store.dictionary());
    assert_eq!(scratch.listing(), ["dictionary.json"]);
}

/// A file held open for longer is not saved: the change is refused, nothing is lost or half written, and readers of
/// the store do not wait for the attempt.
#[cfg(windows)]
#[test]
fn a_file_held_open_throughout_is_not_saved() {
    let scratch = Scratch::new();
    let (store, _) = open(&scratch);
    store.apply(save("Zorblax", 1.0)).unwrap();
    let (before, revision, bytes) = (store.dictionary(), store.revision(), scratch.read());
    let held = hold_open(&scratch);
    std::thread::scope(|scope| {
        let saving = scope.spawn(|| store.apply(save("Quint", 1.0)));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let started = std::time::Instant::now();
        let snapshot = store.snapshot(None);
        assert!(
            started.elapsed() < std::time::Duration::from_millis(50),
            "a snapshot does not wait for a save"
        );
        assert_eq!(snapshot.revision(), revision);
        assert_eq!(saving.join().unwrap(), Err(ChangeError::NotSaved));
    });
    assert_eq!((store.dictionary(), store.revision()), (before, revision));
    assert_eq!(scratch.read(), bytes, "the saved dictionary is untouched");
    drop(held);
    assert_eq!(
        scratch.listing(),
        ["dictionary.json"],
        "no temporary file is left behind"
    );
    assert_eq!(store.apply(save("Quint", 1.0)), Ok(true));
}

#[test]
fn edits_need_a_vocabulary() {
    let scratch = Scratch::new();
    let (writer, _) = open(&scratch);
    writer
        .apply(Edit::RegisterApp(app("chat.exe", "Chat")))
        .unwrap();
    writer.apply(save("Kubernetes", 1.41)).unwrap();
    let stored = scratch.read();

    let (locked, opening) = DictionaryStore::open(scratch.file(), None);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(locked.dictionary(), writer.dictionary());
    assert!(!locked.can_edit());
    for edit in [
        save("NixOS", 1.0),
        Edit::Remove(Key::of("kubernetes")),
        Edit::RegisterApp(app("notes.exe", "Notes")),
        Edit::RemoveApp(id("chat.exe")),
    ] {
        assert_eq!(
            locked.apply(edit),
            Err(ChangeError::Refused(EditRefusal::NoVocabulary))
        );
    }
    assert_eq!(scratch.read(), stored, "the file is untouched");

    // A vocabulary that arrives later allows edits, without opening the store again; the first one is kept.
    let revision = locked.revision();
    assert!(locked.adopt_tokenizer(Arc::new(tokenizer())));
    assert!(locked.can_edit());
    assert_eq!(locked.revision(), revision, "nothing it held changed");
    assert_eq!(locked.apply(save("NixOS", 1.0)), Ok(true));
    assert_eq!(texts(&locked), ["Kubernetes", "NixOS"]);
    assert!(!locked.adopt_tokenizer(Arc::new(tokenizer())));
}

#[test]
fn snapshots() {
    let scratch = Scratch::new();
    let (store, _) = open(&scratch);
    assert_eq!(
        store.snapshot(Some(&id("chat.exe"))),
        DictionarySnapshot::new(1, Vec::new(), None)
    );
    store
        .apply(Edit::RegisterApp(app("chat.exe", "Chat")))
        .unwrap();
    store.apply(save("Kubernetes", 1.0)).unwrap();
    store.apply(save_in("Zorbik", 2.0, &["chat.exe"])).unwrap();

    let in_chat = store.snapshot(Some(&id("chat.exe")));
    assert_eq!(
        in_chat,
        DictionarySnapshot::new(
            store.revision(),
            vec![entry("Kubernetes", 1.0), entry("Zorbik", 2.0)],
            Some(id("chat.exe"))
        )
    );
    assert_eq!(in_chat.revision(), 4);
    assert_eq!(in_chat.app(), Some(&id("chat.exe")));
    assert_eq!(in_chat.entries().len(), 2);
    assert_eq!(
        store.snapshot(Some(&id("mail.exe"))),
        DictionarySnapshot::new(store.revision(), vec![entry("Kubernetes", 1.0)], None)
    );
    assert_eq!(store.snapshot(None).app(), None);

    store.apply(Edit::RemoveApp(id("chat.exe"))).unwrap();
    let later = store.snapshot(Some(&id("chat.exe")));
    assert!(
        later.revision() > in_chat.revision(),
        "a change makes earlier snapshots older"
    );
    assert_eq!(
        later.entries(),
        [entry("Kubernetes", 1.0)],
        "a word only in the removed app is removed"
    );
    assert_eq!(in_chat.entries().len(), 2, "a snapshot never changes");
}

#[test]
fn the_store_is_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<DictionaryStore>();
    shared::<sorello_dictionary::PreparedDictionary>();
    shared::<sorello_dictionary::Tokenizer>();
}
