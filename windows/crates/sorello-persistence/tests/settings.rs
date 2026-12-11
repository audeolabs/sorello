//! Settings: one typed value in `settings.json`, replaced whole. Every value here is invented.

mod support;

use std::fs;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use sorello_core::bindings::{
    Bindings, KeyCode, ModifierChord, ModifierKey, ModifierKeys, Modifiers, ShortcutBinding,
};
use sorello_core::{Diagnostics, DoubleTap, MicrophoneId};
use sorello_persistence::{MacroStore, NotSaved, Opening, Settings, SettingsStore, text_rules};
use sorello_text::{CursorContext, DictationStyle, RuleOptions};
use support::{Generator, TempDir};

fn open(directory: &TempDir) -> (SettingsStore, Opening) {
    SettingsStore::open(directory.path(), Diagnostics::silent())
}

fn read_json(directory: &TempDir, name: &str) -> Value {
    serde_json::from_slice(&fs::read(directory.path().join(name)).expect("read")).expect("json")
}

fn write(directory: &TempDir, name: &str, bytes: &[u8]) {
    fs::write(directory.path().join(name), bytes).expect("write");
}

fn key(code: u16, modifiers: Modifiers) -> ShortcutBinding {
    ShortcutBinding::Key {
        key: KeyCode::new(code),
        modifiers,
    }
}

fn chord(keys: &[ModifierKey]) -> ShortcutBinding {
    ShortcutBinding::Modifiers(
        ModifierChord::new(keys.iter().copied().collect::<ModifierKeys>()).expect("non-empty"),
    )
}

/// Every setting changed from its default.
fn everything_changed() -> Settings {
    Settings {
        shortcuts: Bindings {
            hold_to_talk: Some(chord(&[ModifierKey::RightCtrl])),
            tap_to_toggle: Some(key(0x39, Modifiers::CTRL.union(Modifiers::ALT))),
            paste_again: Some(key(0xE04D, Modifiers::WINDOWS.union(Modifiers::SHIFT))),
        },
        double_tap: DoubleTap::Prompt,
        prompt_tag: "[spoken]".into(),
        microphone: Some(MicrophoneId::new("{0.0.1.00000000}.{invented-endpoint}")),
        restore_clipboard: false,
        keep_run_log: false,
        spoken_numbers: false,
        spoken_delimiters: true,
        press_enter_command: true,
        setup_completed: true,
    }
}

// MARK: Defaults

#[test]
fn the_defaults_are_the_contracts() {
    let defaults = Settings::default();
    assert_eq!(
        defaults.shortcuts,
        Bindings {
            hold_to_talk: Some(chord(&[ModifierKey::LeftCtrl, ModifierKey::LeftWindows])),
            tap_to_toggle: None,
            paste_again: None,
        }
    );
    assert_eq!(defaults.shortcuts, Bindings::new());
    assert_eq!(defaults.double_tap, DoubleTap::HandsFree);
    assert_eq!(defaults.prompt_tag, "[dictated]");
    assert_eq!(defaults.microphone, None);
    assert!(defaults.restore_clipboard);
    assert!(defaults.keep_run_log);
    assert!(defaults.spoken_numbers);
    assert!(!defaults.spoken_delimiters);
    assert!(!defaults.press_enter_command);
    assert!(!defaults.setup_completed);
}

#[test]
fn a_first_launch_has_the_defaults_and_writes_nothing() {
    let directory = TempDir::new();
    let (store, opening) = open(&directory);
    assert_eq!(opening, Opening::New);
    assert_eq!(store.settings(), &Settings::default());
    assert!(directory.names("").is_empty());
}

#[test]
fn a_missing_data_directory_is_made_on_the_first_change() {
    let directory = TempDir::new();
    let nested = directory.path().join("Sorello Dev");
    let (mut store, opening) = SettingsStore::open(&nested, Diagnostics::silent());
    assert_eq!(opening, Opening::New);
    assert_eq!(store.update(|s| s.setup_completed = true), Ok(true));
    assert!(nested.join("settings.json").is_file());
}

// MARK: Saving

#[test]
fn every_setting_survives_a_relaunch() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    assert_eq!(store.update(|s| *s = everything_changed()), Ok(true));
    assert_eq!(store.settings(), &everything_changed());

    let (reopened, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(reopened.settings(), &everything_changed());
}

#[test]
fn a_removed_shortcut_stays_removed() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store
        .update(|s| s.shortcuts.paste_again = Some(key(25, Modifiers::CTRL)))
        .expect("saved");
    store
        .update(|s| s.shortcuts.paste_again = None)
        .expect("saved");
    let (reopened, _) = open(&directory);
    assert_eq!(reopened.settings().shortcuts.paste_again, None);
    assert_eq!(
        read_json(&directory, "settings.json")["paste_again"],
        Value::Null
    );
}

#[test]
fn hold_to_talk_always_has_keys() {
    // A stored `null` (which no screen can make: Hold to Talk is only ever changed to other keys or back to the
    // default) reads as the default, and is counted as a value not of its form.
    let directory = TempDir::new();
    write(
        &directory,
        "settings.json",
        br#"{"version":1,"hold_to_talk":null,"spoken_delimiters":true}"#,
    );
    let (diagnostics, heard) = recording_diagnostics();
    let (mut store, opening) = SettingsStore::open(directory.path(), diagnostics);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(
        store.settings().shortcuts.hold_to_talk,
        Settings::default().shortcuts.hold_to_talk
    );
    assert!(store.settings().spoken_delimiters);
    assert_eq!(*heard.lock().unwrap(), ["SettingsValuesReset { count: 1 }"]);
    // A change that would leave it without keys leaves it with the default ones, in memory and on disk.
    store
        .update(|s| s.shortcuts.hold_to_talk = Some(key(57, Modifiers::CTRL)))
        .expect("saved");
    assert_eq!(store.update(|s| s.shortcuts.hold_to_talk = None), Ok(true));
    let default = Settings::default().shortcuts.hold_to_talk;
    assert_eq!(store.settings().shortcuts.hold_to_talk, default);
    assert_ne!(
        read_json(&directory, "settings.json")["hold_to_talk"],
        Value::Null
    );
    let (reopened, _) = open(&directory);
    assert_eq!(reopened.settings().shortcuts.hold_to_talk, default);
    assert_eq!(
        store.update(|s| s.shortcuts.hold_to_talk = None),
        Ok(false),
        "already the default: nothing changed"
    );
}

#[test]
fn temporary_files_a_crash_left_are_removed_when_it_opens() {
    let directory = TempDir::new();
    write(&directory, "settings.json", br#"{"version":1}"#);
    write(
        &directory,
        ".settings.json.4242.17.0.tmp",
        br#"{"version":1,"prompt_tag":"half"#,
    );
    write(&directory, ".macros.json.4242.17.0.tmp", b"not mine");
    let (_, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(
        directory.names(""),
        [".macros.json.4242.17.0.tmp", "settings.json"]
    );
}

/// The diagnostics recorded, by their `Debug` form, which is all an event can be read as.
fn recording_diagnostics() -> (Diagnostics, Arc<Mutex<Vec<String>>>) {
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = heard.clone();
    let diagnostics =
        Diagnostics::new(move |event| sink.lock().unwrap().push(format!("{event:?}")));
    (diagnostics, heard)
}

/// The one file `stem` was moved aside to, by name.
fn moved_aside(directory: &TempDir, stem: &str) -> String {
    let moved: Vec<String> = directory
        .names("")
        .into_iter()
        .filter(|n| n.starts_with(&format!("{stem}-unreadable-")) && n.ends_with(".json"))
        .collect();
    assert_eq!(moved.len(), 1, "{moved:?}");
    moved[0].clone()
}

#[test]
fn choosing_the_system_microphone_again_forgets_the_choice() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store
        .update(|s| s.microphone = Some(MicrophoneId::new("invented")))
        .expect("saved");
    store.update(|s| s.microphone = None).expect("saved");
    let (reopened, _) = open(&directory);
    assert_eq!(reopened.settings().microphone, None);
}

#[test]
fn a_change_that_changes_nothing_is_neither_written_nor_announced() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    let heard = Arc::new(Mutex::new(0));
    let counter = heard.clone();
    store.subscribe(move |_| *counter.lock().unwrap() += 1);
    assert_eq!(store.update(|s| s.restore_clipboard = true), Ok(false));
    assert!(directory.names("").is_empty());
    assert_eq!(*heard.lock().unwrap(), 0);
}

#[test]
fn listeners_hear_the_whole_new_value_after_it_is_saved() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    let heard: Arc<Mutex<Vec<Settings>>> = Arc::default();
    for _ in 0..2 {
        let heard = heard.clone();
        let path = directory.path().join("settings.json");
        store.subscribe(move |settings| {
            assert!(path.is_file(), "announced only once written");
            heard.lock().unwrap().push(settings.clone());
        });
    }
    assert!(
        heard.lock().unwrap().is_empty(),
        "subscribing announces nothing"
    );
    store.update(|s| s.keep_run_log = false).expect("saved");
    let expected = Settings {
        keep_run_log: false,
        ..Settings::default()
    };
    assert_eq!(*heard.lock().unwrap(), vec![expected.clone(), expected]);
}

// MARK: The file

#[test]
fn the_file_is_the_stated_format() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store.update(|s| s.setup_completed = true).expect("saved");
    assert_eq!(
        read_json(&directory, "settings.json"),
        json!({
            "version": 1,
            "hold_to_talk": { "modifier_keys": ["left_ctrl", "left_windows"] },
            "tap_to_toggle": null,
            "paste_again": null,
            "double_tap": "hands_free",
            "prompt_tag": "[dictated]",
            "microphone": null,
            "restore_clipboard": true,
            "keep_run_log": true,
            "spoken_numbers": true,
            "spoken_delimiters": false,
            "press_enter_command": false,
            "setup_completed": true
        })
    );

    store.update(|s| *s = everything_changed()).expect("saved");
    assert_eq!(
        read_json(&directory, "settings.json"),
        json!({
            "version": 1,
            "hold_to_talk": { "modifier_keys": ["right_ctrl"] },
            "tap_to_toggle": { "key": 57, "modifiers": ["ctrl", "alt"] },
            "paste_again": { "key": 0xE04D, "modifiers": ["shift", "windows"] },
            "double_tap": "prompt",
            "prompt_tag": "[spoken]",
            "microphone": "{0.0.1.00000000}.{invented-endpoint}",
            "restore_clipboard": false,
            "keep_run_log": false,
            "spoken_numbers": false,
            "spoken_delimiters": true,
            "press_enter_command": true,
            "setup_completed": true
        })
    );
}

#[test]
fn every_name_of_every_list_is_written_in_its_order() {
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    let every_key: Vec<ModifierKey> = ModifierKey::ALL.iter().rev().copied().collect();
    let every_modifier = Modifiers::ALL
        .iter()
        .fold(Modifiers::NONE, |all, m| all.union(*m));
    store
        .update(|s| {
            s.shortcuts.hold_to_talk = Some(chord(&every_key));
            s.shortcuts.tap_to_toggle = Some(key(0x1E, every_modifier));
            s.shortcuts.paste_again = Some(key(0x3B, Modifiers::NONE));
        })
        .expect("saved");
    let file = read_json(&directory, "settings.json");
    assert_eq!(
        file["hold_to_talk"],
        json!({ "modifier_keys": ["left_ctrl", "right_ctrl", "left_shift", "right_shift", "left_alt",
                                 "right_alt", "left_windows", "right_windows"] })
    );
    assert_eq!(
        file["tap_to_toggle"],
        json!({ "key": 0x1E, "modifiers": ["ctrl", "alt", "shift", "windows"] })
    );
    assert_eq!(file["paste_again"], json!({ "key": 0x3B, "modifiers": [] }));
    let (reopened, _) = open(&directory);
    assert_eq!(reopened.settings(), store.settings());
}

#[test]
fn a_hand_written_file_reads_as_written() {
    let directory = TempDir::new();
    write(
        &directory,
        "settings.json",
        br#"{ "version": 1, "hold_to_talk": { "key": 57, "modifiers": ["windows", "ctrl"] },
             "double_tap": "off", "spoken_numbers": false, "prompt_tag": "" }"#,
    );
    let (store, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(
        store.settings(),
        &Settings {
            shortcuts: Bindings {
                hold_to_talk: Some(key(57, Modifiers::CTRL.union(Modifiers::WINDOWS))),
                ..Bindings::new()
            },
            double_tap: DoubleTap::Off,
            spoken_numbers: false,
            prompt_tag: String::new(),
            ..Settings::default()
        }
    );
}

#[test]
fn a_value_not_of_its_form_reads_as_its_default_and_the_others_are_kept() {
    let bad: Vec<(&str, Value)> = vec![
        ("hold_to_talk", json!({ "modifier_keys": [] })),
        (
            "hold_to_talk",
            json!({ "modifier_keys": ["left_ctrl", "left_ctrl"] }),
        ),
        ("hold_to_talk", json!({ "modifier_keys": ["ctrl"] })),
        ("hold_to_talk", json!({ "modifier_keys": "left_ctrl" })),
        ("hold_to_talk", json!({ "key": 0, "modifiers": [] })),
        ("hold_to_talk", json!({ "key": 0x1234, "modifiers": [] })),
        ("hold_to_talk", json!({ "key": 0xE000, "modifiers": [] })),
        ("hold_to_talk", json!({ "key": 65536, "modifiers": [] })),
        ("hold_to_talk", json!({ "key": -1, "modifiers": [] })),
        ("hold_to_talk", json!({ "key": 57.5, "modifiers": [] })),
        ("hold_to_talk", json!({ "key": 57 })),
        (
            "hold_to_talk",
            json!({ "key": 57, "modifiers": ["left_ctrl"] }),
        ),
        (
            "hold_to_talk",
            json!({ "key": 57, "modifiers": ["ctrl", "ctrl"] }),
        ),
        (
            "hold_to_talk",
            json!({ "key": 57, "modifiers": [], "modifier_keys": ["left_ctrl"] }),
        ),
        ("hold_to_talk", json!({})),
        ("hold_to_talk", json!("fn")),
        ("hold_to_talk", json!(true)),
        ("double_tap", json!("handsFree")),
        ("double_tap", json!(null)),
        ("prompt_tag", json!(null)),
        ("prompt_tag", json!(7)),
        ("microphone", json!("")),
        ("microphone", json!(12)),
        ("restore_clipboard", json!("true")),
        ("restore_clipboard", json!(1)),
        ("keep_run_log", json!(null)),
        ("setup_completed", json!("yes")),
    ];
    for (name, value) in bad {
        let directory = TempDir::new();
        let mut file = json!({ "version": 1, "spoken_delimiters": true, "paste_again": { "key": 25, "modifiers": ["ctrl"] } });
        file[name] = value.clone();
        write(
            &directory,
            "settings.json",
            &serde_json::to_vec(&file).unwrap(),
        );
        let (store, opening) = open(&directory);
        assert_eq!(opening, Opening::Loaded, "{name} = {value}");
        let expected = Settings {
            spoken_delimiters: true,
            shortcuts: Bindings {
                paste_again: Some(key(25, Modifiers::CTRL)),
                ..Bindings::new()
            },
            ..Settings::default()
        };
        assert_eq!(store.settings(), &expected, "{name} = {value}");
    }
}

#[test]
fn names_this_version_does_not_know_are_ignored() {
    let directory = TempDir::new();
    write(
        &directory,
        "settings.json",
        br#"{ "version": 1, "screen_notes": true, "keep_run_log": false, "launch_at_login": true }"#,
    );
    let (store, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(
        store.settings(),
        &Settings {
            keep_run_log: false,
            ..Settings::default()
        }
    );
}

#[test]
fn an_unreadable_file_is_moved_aside_and_replaced_with_the_defaults() {
    let too_large = {
        let mut bytes = br#"{"version":1,"prompt_tag":""#.to_vec();
        bytes.extend(std::iter::repeat_n(b'x', 1 << 20));
        bytes.extend_from_slice(br#""}"#);
        bytes
    };
    let cases: Vec<Vec<u8>> = vec![
        b"not json".to_vec(),
        Vec::new(),
        b"[]".to_vec(),
        b"{}".to_vec(),
        br#"{"version":2}"#.to_vec(),
        br#"{"version":"1"}"#.to_vec(),
        br#"{"version":1.5}"#.to_vec(),
        br#"{"version":0}"#.to_vec(),
        br#"{"version":1,"#.to_vec(),
        too_large,
    ];
    for contents in cases {
        let directory = TempDir::new();
        write(&directory, "settings.json", &contents);
        let (store, opening) = open(&directory);
        assert_eq!(
            opening,
            Opening::ReplacedUnreadable { moved: true },
            "for {:?}",
            String::from_utf8_lossy(&contents[..contents.len().min(40)])
        );
        assert_eq!(store.settings(), &Settings::default());
        let name = moved_aside(&directory, "settings");
        let moved = directory.path().join(&name);
        assert_eq!(fs::read(&moved).expect("moved"), contents, "kept as it was");
        assert!(
            name.starts_with("settings-unreadable-") && name.ends_with(".json"),
            "{name}"
        );
        assert_eq!(read_json(&directory, "settings.json")["version"], json!(1));
        assert_eq!(directory.names("").len(), 2);
    }
}

#[test]
fn a_file_moved_aside_never_replaces_another() {
    let directory = TempDir::new();
    let mut moved = Vec::new();
    for round in 0..3 {
        write(
            &directory,
            "settings.json",
            format!("damaged {round}").as_bytes(),
        );
        let before = directory.names("");
        let (_, opening) = open(&directory);
        assert_eq!(opening, Opening::ReplacedUnreadable { moved: true });
        let after = directory.names("");
        let added: Vec<&String> = after.iter().filter(|n| !before.contains(n)).collect();
        assert_eq!(added.len(), 1, "{after:?}");
        moved.push(directory.path().join(added[0]));
    }
    for (round, path) in moved.iter().enumerate() {
        assert_eq!(
            fs::read(path).unwrap(),
            format!("damaged {round}").as_bytes()
        );
    }
}

// MARK: Failures

#[test]
fn a_directory_that_is_a_file_refuses_changes_and_changes_nothing() {
    let directory = TempDir::new();
    let not_a_directory = directory.path().join("data");
    fs::write(&not_a_directory, b"invented").unwrap();
    let (mut store, _) = SettingsStore::open(&not_a_directory, Diagnostics::silent());
    let heard = Arc::new(Mutex::new(0));
    let counter = heard.clone();
    store.subscribe(move |_| *counter.lock().unwrap() += 1);
    assert_eq!(store.update(|s| s.keep_run_log = false), Err(NotSaved));
    assert_eq!(store.settings(), &Settings::default());
    assert_eq!(*heard.lock().unwrap(), 0);
    assert_eq!(fs::read(&not_a_directory).unwrap(), b"invented");
}

#[cfg(unix)]
#[test]
fn a_change_that_cannot_be_written_changes_nothing() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store.update(|s| s.spoken_delimiters = true).expect("saved");
    let before = fs::read(directory.path().join("settings.json")).unwrap();
    support::set_mode(directory.path(), 0o500);
    assert_eq!(store.update(|s| s.keep_run_log = false), Err(NotSaved));
    support::set_mode(directory.path(), 0o700);
    assert!(store.settings().keep_run_log);
    assert_eq!(
        fs::read(directory.path().join("settings.json")).unwrap(),
        before
    );
    assert_eq!(
        directory.names(""),
        vec!["settings.json"],
        "no temporary file left"
    );
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_opened_is_left_alone_until_it_opens() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    let path = directory.path().join("settings.json");
    fs::write(&path, br#"{"version":1,"spoken_delimiters":true}"#).unwrap();
    support::set_mode(&path, 0o000);

    let (mut store, opening) = open(&directory);
    assert_eq!(opening, Opening::Unopenable);
    assert_eq!(store.settings(), &Settings::default());
    assert_eq!(store.update(|s| s.keep_run_log = false), Err(NotSaved));
    assert_eq!(directory.names(""), vec!["settings.json"]);

    support::set_mode(&path, 0o600);
    let heard: Arc<Mutex<Vec<Settings>>> = Arc::default();
    let sink = heard.clone();
    store.subscribe(move |s| sink.lock().unwrap().push(s.clone()));
    assert_eq!(store.update(|s| s.keep_run_log = false), Ok(true));
    let expected = Settings {
        spoken_delimiters: true,
        keep_run_log: false,
        ..Settings::default()
    };
    assert_eq!(
        store.settings(),
        &expected,
        "the change applies to what the file held"
    );
    assert_eq!(heard.lock().unwrap().last(), Some(&expected));
    let (reopened, _) = open(&directory);
    assert_eq!(reopened.settings(), &expected);
}

#[cfg(unix)]
#[test]
fn a_directory_that_cannot_be_searched_hides_nothing_that_is_written_over() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    let data = directory.path().join("data");
    fs::create_dir(&data).unwrap();
    fs::write(
        data.join("settings.json"),
        br#"{"version":1,"keep_run_log":false}"#,
    )
    .unwrap();
    support::set_mode(&data, 0o000);
    let (mut store, opening) = SettingsStore::open(&data, Diagnostics::silent());
    assert_eq!(opening, Opening::Unopenable);
    assert_eq!(store.update(|s| s.setup_completed = true), Err(NotSaved));
    support::set_mode(&data, 0o700);
    assert_eq!(
        fs::read(data.join("settings.json")).unwrap(),
        br#"{"version":1,"keep_run_log":false}"#
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_that_cannot_be_moved_is_never_written_over() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    write(&directory, "settings.json", b"damaged");
    support::set_mode(directory.path(), 0o500);
    let (mut store, opening) = open(&directory);
    assert_eq!(opening, Opening::ReplacedUnreadable { moved: false });
    assert_eq!(store.update(|s| s.setup_completed = true), Err(NotSaved));
    support::set_mode(directory.path(), 0o700);
    assert_eq!(
        fs::read(directory.path().join("settings.json")).unwrap(),
        b"damaged"
    );

    assert_eq!(
        store.update(|s| s.setup_completed = true),
        Ok(true),
        "moved aside once it can be"
    );
    let names = directory.names("");
    assert_eq!(names.len(), 2, "{names:?}");
    let moved = names
        .iter()
        .find(|n| n.starts_with("settings-unreadable-"))
        .expect("moved aside");
    assert_eq!(fs::read(directory.path().join(moved)).unwrap(), b"damaged");
    assert!(store.settings().setup_completed);
}

// MARK: What the settings mean

#[test]
fn the_session_reads_its_three_settings() {
    let settings = everything_changed();
    let session = settings.session_settings();
    assert_eq!(session.double_tap, DoubleTap::Prompt);
    assert!(!session.restore_clipboard);
    assert_eq!(
        session.microphone,
        Some(MicrophoneId::new("{0.0.1.00000000}.{invented-endpoint}"))
    );
    assert_eq!(
        Settings::default().session_settings(),
        sorello_core::SessionSettings::new()
    );
}

#[test]
fn the_text_rules_read_their_switches_and_the_tag() {
    assert_eq!(
        everything_changed().rule_options(),
        RuleOptions {
            press_enter_command: true,
            spoken_numbers: false,
            spoken_delimiters: true,
            prompt_tag: "[spoken]".into(),
        }
    );
}

#[test]
fn the_rules_come_from_the_settings_and_the_macros() {
    let directory = TempDir::new();
    let (macros_store, _) = MacroStore::open(directory.path(), Diagnostics::silent());
    let mut macros = macros_store;
    macros
        .add("sample sign-off", "  Best wishes  ")
        .expect("added");
    let settings = Settings {
        press_enter_command: true,
        ..Settings::default()
    };
    let rules = text_rules(&settings, &macros);

    let out = rules.process(
        "Sample sign-off. Press enter.",
        DictationStyle::Plain,
        CursorContext::default(),
    );
    assert_eq!(out.text, "Best wishes");
    assert!(out.press_enter);

    let out = rules.process(
        "twenty three",
        DictationStyle::Prompt,
        CursorContext::default(),
    );
    assert_eq!(out.text, "[dictated] 23");

    let off = Settings {
        spoken_numbers: false,
        ..Settings::default()
    };
    let out = text_rules(&off, &macros).process(
        "twenty three",
        DictationStyle::Plain,
        CursorContext::default(),
    );
    assert_eq!(out.text, "twenty three");
}

// MARK: Never panics

#[test]
fn no_file_content_makes_opening_panic() {
    let mut generator = Generator::new(0x5E77_1265);
    let directory = TempDir::new();
    for round in 0..400 {
        let length = generator.below(200);
        let mut bytes = generator.bytes(length);
        if round % 2 == 0 {
            // Most rounds start as a real file, so the fields are reached.
            let mut file = br#"{"version":1,"hold_to_talk":"#.to_vec();
            file.append(&mut bytes);
            bytes = file;
        }
        write(&directory, "settings.json", &bytes);
        let (mut store, _) = open(&directory);
        let _ = store.update(|s| s.setup_completed = !s.setup_completed);
        for name in directory.names("") {
            if name != "settings.json" {
                let _ = fs::remove_file(directory.path().join(name));
            }
        }
    }
}

// MARK: Defaults, cut writes and later versions

#[test]
fn the_sessions_defaults_are_stated_once() {
    // The core states what a session does before anything is configured; the settings' defaults must be the same
    // values, not a second statement that could drift from them.
    assert_eq!(
        Settings::default().session_settings(),
        sorello_core::SessionSettings::default()
    );
}

#[test]
fn a_write_cut_short_leaves_the_old_file_in_force() {
    // A crash or power cut before the rename leaves the temporary file beside the old one; the old one is read.
    let directory = TempDir::new();
    let (mut store, _) = open(&directory);
    store.update(|s| s.keep_run_log = false).unwrap();
    drop(store);
    write(
        &directory,
        ".settings.json.1.2.0.tmp",
        br#"{ "version": 1, "keep_run_log": tr"#,
    );
    let (store, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert!(!store.settings().keep_run_log);
}

#[test]
fn a_file_from_a_later_version_with_an_added_setting_loads_and_keeps_the_rest() {
    let directory = TempDir::new();
    let later = Settings {
        spoken_delimiters: true,
        ..Settings::default()
    };
    write(
        &directory,
        "settings.json",
        br#"{ "version": 1, "spoken_delimiters": true, "spoken_units": true,
              "hold_to_talk": { "modifier_keys": ["left_ctrl", "left_windows"], "hand": "left" } }"#,
    );
    let (store, opening) = open(&directory);
    assert_eq!(opening, Opening::Loaded);
    assert_eq!(
        store.settings(),
        &later,
        "an added name inside a binding is ignored too"
    );
}
