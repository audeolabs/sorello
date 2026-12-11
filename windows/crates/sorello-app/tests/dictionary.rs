//! The Dictionary screen through the app's public way in (`Sorello::main`) over the simulated platform: an action
//! in, the dictionary on disk changed (read by a store opened afresh), the screen's new value out.
//!
//! Words can change only once the speech model's vocabulary is there, so the tests that change the dictionary
//! install and load the real model (`SORELLO_MODEL_DIR`) and are skipped loudly without it. What the screen shows
//! of a stored dictionary, and that nothing changes without the model, need no model: those dictionaries are
//! written beforehand by a store given an invented vocabulary of single letters.

mod support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sorello_app::DICTIONARY_FILE;
use sorello_app::simulated::{Target, simulated};
use sorello_core::{InsertionContext, ReleaseOrigin, Trigger};
use sorello_dictionary::{
    APP_CAPACITY, App, AppId, CAPACITY, Dictionary, DictionaryStore, Edit, Key, Tokenizer,
};
use sorello_ui::main_window::{MainAction, MainValue};
use sorello_ui::screens::dictionary::{
    AppId as UiAppId, AppLimit, DictionaryAction, DictionaryProblem, DictionaryValue,
    StrengthPreset, WordDraft, WordId, WordRow,
};
use sorello_ui::status::ModelStatus;
use sorello_win_insertion::front_app::FrontApp;

use support::{PATIENCE, Running, Scratch, install_model, start};

/// How long an action takes to show; bounds a hung app thread.
const SOON: Duration = Duration::from_secs(5);

/// An app words are limited to in the stored dictionaries.
const ZEPHYR: &str = "zephyrnote.exe";

// ---------------------------------------------------------------------------------------------------------------
// Helpers

/// The pinned model's files (`SORELLO_MODEL_DIR`, ruling M2), or `None` after saying loudly that `test` is
/// skipped. With `SORELLO_REQUIRE_GOLDEN` set, a missing variable fails the test instead.
fn model_dir(test: &str) -> Option<PathBuf> {
    match std::env::var_os("SORELLO_MODEL_DIR") {
        Some(directory) => Some(PathBuf::from(directory)),
        None if std::env::var_os("SORELLO_REQUIRE_GOLDEN").is_some() => {
            panic!("{test}: SORELLO_REQUIRE_GOLDEN is set but SORELLO_MODEL_DIR is not")
        }
        None => {
            // To the stderr handle itself: the harness hides `eprintln!` for a passing test.
            let _ = writeln!(
                std::io::stderr(),
                "\n*** SKIPPED {test}: SORELLO_MODEL_DIR is not set ***\n"
            );
            None
        }
    }
}

/// An invented vocabulary: every ASCII letter as a piece of its own, and the word boundary. Enough to write any
/// word of letters; it is never the model's.
fn letters() -> Arc<Tokenizer> {
    let mut pieces = vec!["<unk>".to_owned(), "\u{2581}".to_owned()];
    pieces.extend(('a'..='z').chain('A'..='Z').map(String::from));
    Arc::new(Tokenizer::from_pieces(&pieces).unwrap_or_else(|error| panic!("{error:?}")))
}

fn app_id(executable: &str) -> AppId {
    AppId::new(executable).unwrap_or_else(|| panic!("{executable} is not an app id"))
}

/// A save of a new word, as a test seeds it.
fn save(text: &str, strength: f32, apps: &[&str]) -> Edit {
    Edit::Save {
        text: text.to_owned(),
        strength,
        apps: apps.iter().map(|a| app_id(a)).collect(),
        replacing: None,
    }
}

/// Writes `edits` into `data`'s dictionary before the app opens it.
fn seed(data: &Path, edits: impl IntoIterator<Item = Edit>) {
    let (store, _) = DictionaryStore::open(data.join(DICTIONARY_FILE), Some(letters()));
    for edit in edits {
        store
            .apply(edit.clone())
            .unwrap_or_else(|error| panic!("{edit:?} was refused: {error:?}"));
    }
}

/// The dictionary on disk, read by a store opened afresh.
fn on_disk(data: &Path) -> Arc<Dictionary> {
    DictionaryStore::open(data.join(DICTIONARY_FILE), None)
        .0
        .dictionary()
}

/// `count` different words of letters only: "Word" and the index written in the letters a to j.
fn many_words(count: usize) -> Vec<String> {
    (0..count)
        .map(|index| {
            let digits: String = index
                .to_string()
                .chars()
                .map(|d| char::from(b'a' + d.to_digit(10).unwrap_or(0) as u8))
                .collect();
            format!("Word{digits}")
        })
        .collect()
}

/// The app on `data` with no model.
fn without_model(data: &Path) -> Running {
    let (platform, simulation) = simulated(None);
    start(data, platform, simulation)
}

/// The app on `data` with the real model installed and loaded, so the dictionary can change. `None` when the test
/// is skipped.
fn with_model(test: &str, data: &Path) -> Option<Running> {
    let model = model_dir(test)?;
    install_model(data, &model);
    let (platform, simulation) = simulated(None);
    let running = start(data, platform, simulation);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready),
        "the installed model did not become ready"
    );
    assert!(
        running.surface.wait(SOON, |s| dictionary(s).editable),
        "the dictionary did not become editable with the model"
    );
    Some(running)
}

/// A dictation into the app `executable`, which reads it as the app in front; a second of silence is enough.
fn dictate_into(running: &Running, executable: &str, name: &str) {
    running.simulation.set_target(Target {
        app: Some(FrontApp {
            executable: executable.to_owned(),
            name: name.to_owned(),
        }),
        context: InsertionContext::default(),
        elevated: false,
    });
    running.simulation.speak(vec![0.0; 16_000]);
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    assert!(running.simulation.wait_heard(Duration::from_secs(10)));
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + Duration::from_secs(1)
    ));
}

/// The screen's last value, once there is one.
fn dictionary(surface: &support::Recording) -> DictionaryValue {
    surface.wait(SOON, |s| s.last_main().is_some());
    surface
        .last_main()
        .map(|main: MainValue| main.dictionary)
        .unwrap_or_else(|| panic!("no main value"))
}

/// Sends `action` to the Dictionary screen.
fn act(running: &Running, action: DictionaryAction) {
    running.app.main(MainAction::Dictionary(action));
}

/// Waits until the screen's value satisfies `done`, and returns it.
fn shows(
    running: &Running,
    what: &str,
    done: impl Fn(&DictionaryValue) -> bool,
) -> DictionaryValue {
    let shown = running
        .surface
        .wait(SOON, |s| s.last_main().is_some_and(|m| done(&m.dictionary)));
    let value = dictionary(&running.surface);
    assert!(shown, "the Dictionary did not show {what}: {value:#?}");
    value
}

/// Waits until the app thread has handled every action sent before: types a marker into the add field and waits
/// for it.
fn settle(running: &Running, marker: &str) -> DictionaryValue {
    act(running, DictionaryAction::EditDraft(marker.to_owned()));
    shows(running, "the marker", |v| v.draft.text == marker)
}

fn word_id(text: &str) -> WordId {
    WordId(Key::of(text).as_str().to_owned())
}

fn ui_app(executable: &str) -> UiAppId {
    UiAppId(app_id(executable).as_str().to_owned())
}

fn row<'a>(value: &'a DictionaryValue, text: &str) -> &'a WordRow {
    value
        .words
        .iter()
        .find(|w| w.text == text)
        .unwrap_or_else(|| panic!("{text} is not listed: {value:#?}"))
}

fn entry_strength(dictionary: &Dictionary, text: &str) -> f32 {
    dictionary
        .entries()
        .iter()
        .find(|e| e.text() == text)
        .unwrap_or_else(|| panic!("{text} is not on disk"))
        .strength()
}

fn texts(dictionary: &Dictionary) -> Vec<&str> {
    dictionary.entries().iter().map(|e| e.text()).collect()
}

fn ids(apps: &[&str]) -> Vec<AppId> {
    apps.iter().map(|a| app_id(a)).collect()
}

/// A stored dictionary of two words, one limited to Zephyr Note at ×2, one everywhere at ×1.
fn two_words(data: &Path) {
    seed(
        data,
        [
            Edit::RegisterApp(App::new(app_id(ZEPHYR), "Zephyr Note")),
            save("Velmoraine", 2.0, &[ZEPHYR]),
            save("Quillamore Station", 1.0, &[]),
        ],
    );
}

// ---------------------------------------------------------------------------------------------------------------
// What the screen shows

#[test]
fn a_new_dictionary_without_the_model_is_empty_and_cannot_change() {
    let data = Scratch::new("dictionary-new");
    let running = without_model(&data.0);
    let value = dictionary(&running.surface);
    assert_eq!(
        value,
        DictionaryValue {
            words: Vec::new(),
            capacity: CAPACITY,
            known_apps: Vec::new(),
            draft: WordDraft {
                text: String::new(),
                strength: StrengthPreset::X1,
                apps: Vec::new(),
                problem: Some(DictionaryProblem::NeedsModel),
            },
            editable: false,
        }
    );
    running.app.quit();
}

#[test]
fn stored_words_show_with_their_strengths_and_apps() {
    let data = Scratch::new("dictionary-stored");
    two_words(&data.0);
    let running = without_model(&data.0);
    let value = dictionary(&running.surface);
    let zephyr = AppLimit {
        id: ui_app(ZEPHYR),
        name: "Zephyr Note".to_owned(),
    };
    assert_eq!(
        value.words,
        [
            WordRow {
                id: word_id("Velmoraine"),
                text: "Velmoraine".to_owned(),
                strength: StrengthPreset::X2,
                apps: vec![zephyr.clone()],
            },
            WordRow {
                id: word_id("Quillamore Station"),
                text: "Quillamore Station".to_owned(),
                strength: StrengthPreset::X1,
                apps: Vec::new(),
            },
        ]
    );
    assert_eq!(value.known_apps, [zephyr]);
    assert_eq!(value.capacity, CAPACITY);
    assert!(!value.editable, "no model, no changes");
    running.app.quit();
}

#[test]
fn a_stored_strength_shows_as_the_nearest_preset() {
    let data = Scratch::new("dictionary-nearest");
    // 3 is nearer 2.83 than 4; 6.8 is nearer 5.66 than 8 by difference (the Mac's rule), though not by ratio.
    let cases = [
        ("Aldermoor", 0.25, StrengthPreset::X0_5),
        ("Brindlecap", 1.41, StrengthPreset::X1_41),
        ("Corvantis", 3.0, StrengthPreset::X2_83),
        ("Dunmerrow", 4.5, StrengthPreset::X4),
        ("Eskerholt", 6.8, StrengthPreset::X5_66),
        ("Fallowmere", 8.0, StrengthPreset::X8),
    ];
    seed(
        &data.0,
        cases
            .iter()
            .map(|(text, strength, _)| save(text, *strength, &[])),
    );
    let running = without_model(&data.0);
    let value = dictionary(&running.surface);
    for (text, _, preset) in cases {
        assert_eq!(row(&value, text).strength, preset, "{text}");
    }
    running.app.quit();
}

#[test]
fn a_full_dictionary_lists_as_many_words_as_its_capacity() {
    let data = Scratch::new("dictionary-full-value");
    seed(
        &data.0,
        many_words(CAPACITY).iter().map(|w| save(w, 1.0, &[])),
    );
    let running = without_model(&data.0);
    let value = dictionary(&running.surface);
    assert_eq!(value.words.len(), CAPACITY);
    assert_eq!(value.capacity, CAPACITY);
    running.app.quit();
}

// ---------------------------------------------------------------------------------------------------------------
// Without the model

#[test]
fn the_add_card_follows_what_is_typed_and_chosen_without_the_model() {
    let data = Scratch::new("dictionary-draft");
    two_words(&data.0);
    let running = without_model(&data.0);
    act(
        &running,
        DictionaryAction::SetDraftStrength(StrengthPreset::X4),
    );
    act(
        &running,
        DictionaryAction::SetDraftApps(vec![ui_app(ZEPHYR)]),
    );
    act(
        &running,
        DictionaryAction::EditDraft("Orrindale".to_owned()),
    );
    let value = shows(&running, "the draft", |v| v.draft.text == "Orrindale");
    assert_eq!(value.draft.strength, StrengthPreset::X4);
    assert_eq!(value.draft.apps, [ui_app(ZEPHYR)]);
    assert_eq!(
        value.draft.problem,
        Some(DictionaryProblem::NeedsModel),
        "the store cannot change, whatever is typed (ruling A21)"
    );
    running.app.quit();
}

#[test]
fn without_the_model_a_draft_says_the_model_is_needed_not_what_is_wrong_with_it() {
    let data = Scratch::new("dictionary-no-model-draft");
    let running = without_model(&data.0);
    for text in ["1234", "Orrindale", ""] {
        act(&running, DictionaryAction::EditDraft(text.to_owned()));
        let value = shows(&running, "the draft", |v| v.draft.text == text);
        assert!(!value.editable);
        assert_eq!(
            value.draft.problem,
            Some(DictionaryProblem::NeedsModel),
            "{text:?}"
        );
    }
    running.app.quit();
}

#[test]
fn without_the_model_nothing_changes_and_the_screen_says_it_needs_the_model() {
    let data = Scratch::new("dictionary-no-model");
    two_words(&data.0);
    let before = on_disk(&data.0);
    let running = without_model(&data.0);

    act(
        &running,
        DictionaryAction::EditDraft("Orrindale".to_owned()),
    );
    act(&running, DictionaryAction::Add);
    let value = shows(&running, "a refusal", |v| {
        v.draft.text == "Orrindale" && v.draft.problem == Some(DictionaryProblem::NeedsModel)
    });
    assert_eq!(value.draft.problem, Some(DictionaryProblem::NeedsModel));
    assert_eq!(
        value.draft.text, "Orrindale",
        "a refused add keeps the draft"
    );

    act(
        &running,
        DictionaryAction::SetStrength(word_id("Velmoraine"), StrengthPreset::X8),
    );
    act(
        &running,
        DictionaryAction::SetApps(word_id("Velmoraine"), Vec::new()),
    );
    act(
        &running,
        DictionaryAction::Delete(word_id("Quillamore Station")),
    );
    let value = settle(&running, "marker");
    assert_eq!(value.words.len(), 2);
    assert_eq!(row(&value, "Velmoraine").strength, StrengthPreset::X2);
    assert_eq!(on_disk(&data.0), before, "nothing was written");
    running.app.quit();
}

// ---------------------------------------------------------------------------------------------------------------
// With the model

#[test]
fn adding_a_word_saves_it_and_clears_the_draft_but_keeps_its_strength() {
    let test = "adding_a_word_saves_it_and_clears_the_draft_but_keeps_its_strength";
    let data = Scratch::new("dictionary-add");
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    act(
        &running,
        DictionaryAction::EditDraft("Velmoraine".to_owned()),
    );
    act(
        &running,
        DictionaryAction::SetDraftStrength(StrengthPreset::X2_83),
    );
    act(&running, DictionaryAction::Add);
    let value = shows(&running, "the word", |v| !v.words.is_empty());
    assert_eq!(
        value.words,
        [WordRow {
            id: word_id("Velmoraine"),
            text: "Velmoraine".to_owned(),
            strength: StrengthPreset::X2_83,
            apps: Vec::new(),
        }]
    );
    assert_eq!(
        value.draft,
        WordDraft {
            text: String::new(),
            strength: StrengthPreset::X2_83,
            apps: Vec::new(),
            // Nothing typed: refused as empty, which the screen does not say until something is typed (A21).
            problem: Some(DictionaryProblem::Empty),
        }
    );
    let stored = on_disk(&data.0);
    assert_eq!(texts(&stored), ["Velmoraine"]);
    assert_eq!(entry_strength(&stored, "Velmoraine"), 2.83);
    assert_eq!(stored.apps_of(&Key::of("Velmoraine")), Vec::<AppId>::new());
    running.app.quit();
}

#[test]
fn a_refused_word_says_why_until_the_draft_changes() {
    let test = "a_refused_word_says_why_until_the_draft_changes";
    let data = Scratch::new("dictionary-refused");
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    let cases = [
        ("1234", DictionaryProblem::NoLetter),
        ("   ", DictionaryProblem::Empty),
        (
            "one two three four five six seven eight nine",
            DictionaryProblem::TooManyWords(8),
        ),
        (&"Velmoraine".repeat(11), DictionaryProblem::TooLong(100)),
    ];
    for (text, problem) in cases {
        act(&running, DictionaryAction::EditDraft(text.to_owned()));
        act(&running, DictionaryAction::Add);
        let value = shows(&running, "the refusal", |v| {
            v.draft.problem == Some(problem)
        });
        assert_eq!(value.draft.text, text, "a refused add keeps the draft");
        assert!(value.words.is_empty());

        // A word that can be added, typed over it, clears the refusal.
        act(
            &running,
            DictionaryAction::EditDraft("Velmoraine".to_owned()),
        );
        let value = shows(&running, "the new draft", |v| v.draft.text == "Velmoraine");
        assert_eq!(value.draft.problem, None, "{text}");
    }
    assert!(on_disk(&data.0).entries().is_empty());
    running.app.quit();
}

#[test]
fn a_word_typed_that_the_model_cannot_spell_is_refused() {
    let test = "a_word_typed_that_the_model_cannot_spell_is_refused";
    let data = Scratch::new("dictionary-unencodable");
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    // A private-use character: no vocabulary spells it.
    act(
        &running,
        DictionaryAction::EditDraft("Vel\u{E000}moraine".to_owned()),
    );
    act(&running, DictionaryAction::Add);
    let value = shows(&running, "the refusal", |v| {
        v.draft.text.contains('\u{E000}') && v.draft.problem.is_some()
    });
    assert_eq!(value.draft.problem, Some(DictionaryProblem::Unencodable));
    assert!(on_disk(&data.0).entries().is_empty());
    running.app.quit();
}

#[test]
fn a_word_limited_to_an_app_while_drafted_is_saved_with_it() {
    let test = "a_word_limited_to_an_app_while_drafted_is_saved_with_it";
    let data = Scratch::new("dictionary-draft-apps");
    two_words(&data.0);
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    let zephyr = AppLimit {
        id: ui_app(ZEPHYR),
        name: "Zephyr Note".to_owned(),
    };
    assert_eq!(
        dictionary(&running.surface).known_apps,
        std::slice::from_ref(&zephyr),
        "an app a word names is offered (ruling A15)"
    );
    act(
        &running,
        DictionaryAction::SetDraftApps(vec![zephyr.id.clone()]),
    );
    act(
        &running,
        DictionaryAction::EditDraft("Orrindale".to_owned()),
    );
    act(&running, DictionaryAction::Add);
    let value = shows(&running, "the word", |v| v.words.len() == 3);
    assert_eq!(row(&value, "Orrindale").apps, [zephyr]);
    assert!(
        value.draft.apps.is_empty(),
        "an add clears the draft's apps"
    );
    assert_eq!(
        on_disk(&data.0).apps_of(&Key::of("Orrindale")),
        ids(&[ZEPHYR])
    );
    running.app.quit();
}

#[test]
fn a_words_strength_and_apps_change_in_place() {
    let test = "a_words_strength_and_apps_change_in_place";
    let data = Scratch::new("dictionary-change");
    two_words(&data.0);
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    let quill = word_id("Quillamore Station");

    act(
        &running,
        DictionaryAction::SetStrength(quill.clone(), StrengthPreset::X8),
    );
    let value = shows(&running, "×8", |v| {
        row(v, "Quillamore Station").strength == StrengthPreset::X8
    });
    assert_eq!(
        value
            .words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>(),
        ["Velmoraine", "Quillamore Station"],
        "the order is kept"
    );
    assert_eq!(entry_strength(&on_disk(&data.0), "Quillamore Station"), 8.0);

    act(
        &running,
        DictionaryAction::SetApps(quill.clone(), vec![ui_app(ZEPHYR)]),
    );
    let value = shows(&running, "the app", |v| {
        !row(v, "Quillamore Station").apps.is_empty()
    });
    assert_eq!(
        row(&value, "Quillamore Station").strength,
        StrengthPreset::X8,
        "the strength is kept"
    );
    let stored = on_disk(&data.0);
    assert_eq!(
        stored.apps_of(&Key::of("Quillamore Station")),
        ids(&[ZEPHYR])
    );
    assert_eq!(entry_strength(&stored, "Quillamore Station"), 8.0);

    act(&running, DictionaryAction::SetApps(quill, Vec::new()));
    shows(&running, "everywhere", |v| {
        row(v, "Quillamore Station").apps.is_empty()
    });
    let stored = on_disk(&data.0);
    assert!(stored.apps_of(&Key::of("Quillamore Station")).is_empty());
    assert_eq!(texts(&stored), ["Velmoraine", "Quillamore Station"]);
    running.app.quit();
}

#[test]
fn deleting_a_word_removes_it() {
    let test = "deleting_a_word_removes_it";
    let data = Scratch::new("dictionary-delete");
    two_words(&data.0);
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    act(&running, DictionaryAction::Delete(word_id("Velmoraine")));
    let value = shows(&running, "one word", |v| v.words.len() == 1);
    assert_eq!(value.words[0].text, "Quillamore Station");
    let stored = on_disk(&data.0);
    assert_eq!(texts(&stored), ["Quillamore Station"]);
    assert!(stored.apps_of(&Key::of("Velmoraine")).is_empty());
    assert!(
        value.known_apps.is_empty(),
        "an app no word names, and not seen in this run, is not offered (ruling A15)"
    );

    // A word that is no longer there (a stale row) is ignored.
    act(&running, DictionaryAction::Delete(word_id("Velmoraine")));
    act(
        &running,
        DictionaryAction::SetStrength(word_id("Velmoraine"), StrengthPreset::X8),
    );
    let value = settle(&running, "marker");
    assert_eq!(value.words.len(), 1);
    assert_eq!(value.draft.problem, None);
    assert_eq!(texts(&on_disk(&data.0)), ["Quillamore Station"]);
    running.app.quit();
}

#[test]
fn a_full_dictionary_refuses_another_word() {
    let test = "a_full_dictionary_refuses_another_word";
    let data = Scratch::new("dictionary-full");
    seed(
        &data.0,
        many_words(CAPACITY).iter().map(|w| save(w, 1.0, &[])),
    );
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    act(
        &running,
        DictionaryAction::EditDraft("Velmoraine".to_owned()),
    );
    act(&running, DictionaryAction::Add);
    let value = shows(&running, "the refusal", |v| {
        v.draft.text == "Velmoraine" && v.draft.problem.is_some()
    });
    assert_eq!(value.draft.problem, Some(DictionaryProblem::Full(CAPACITY)));
    assert_eq!(on_disk(&data.0).entries().len(), CAPACITY);
    running.app.quit();
}

#[cfg(unix)]
#[test]
fn a_change_that_cannot_be_written_is_not_made_and_says_so() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let test = "a_change_that_cannot_be_written_is_not_made_and_says_so";
    let data = Scratch::new("dictionary-not-saved");
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    // Nothing can be created in the data folder now, so the dictionary's file cannot be replaced.
    let set_mode = |mode| {
        fs::set_permissions(&data.0, fs::Permissions::from_mode(mode))
            .unwrap_or_else(|error| panic!("permissions: {error}"));
    };
    set_mode(0o555);
    act(
        &running,
        DictionaryAction::EditDraft("Velmoraine".to_owned()),
    );
    act(&running, DictionaryAction::Add);
    let refused = running.surface.wait(SOON, |s| {
        dictionary(s).draft.problem == Some(DictionaryProblem::NotSaved)
    });
    // Put back before anything can fail, so the scratch folder can be removed.
    set_mode(0o755);
    let value = dictionary(&running.surface);
    assert!(refused, "no refusal: {value:#?}");
    assert_eq!(value.draft.problem, Some(DictionaryProblem::NotSaved));
    assert!(value.words.is_empty());
    assert!(on_disk(&data.0).entries().is_empty());
    running.app.quit();
}

#[test]
fn an_app_seen_in_front_is_offered_and_a_word_can_be_limited_to_it() {
    let test = "an_app_seen_in_front_is_offered_and_a_word_can_be_limited_to_it";
    let data = Scratch::new("dictionary-seen");
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    dictate_into(&running, "Quillpad.exe", "Quillpad");

    let quillpad = AppLimit {
        id: ui_app("Quillpad.exe"),
        name: "Quillpad".to_owned(),
    };
    let value = shows(&running, "Quillpad offered", |v| {
        v.known_apps.contains(&quillpad)
    });
    assert_eq!(value.known_apps, std::slice::from_ref(&quillpad));
    assert!(
        on_disk(&data.0).apps().is_empty(),
        "seeing an app stores nothing"
    );

    act(
        &running,
        DictionaryAction::SetDraftApps(vec![quillpad.id.clone()]),
    );
    shows(&running, "Quillpad chosen", |v| {
        v.draft.apps == [quillpad.id.clone()]
    });
    assert_eq!(
        on_disk(&data.0).apps().len(),
        1,
        "choosing an app registers it, as on the Mac"
    );
    act(
        &running,
        DictionaryAction::EditDraft("Velmoraine".to_owned()),
    );
    act(&running, DictionaryAction::Add);
    let value = shows(&running, "the word", |v| !v.words.is_empty());
    assert_eq!(row(&value, "Velmoraine").apps, [quillpad]);
    let stored = on_disk(&data.0);
    assert_eq!(
        stored
            .apps()
            .iter()
            .map(|a| (a.id().as_str(), a.name()))
            .collect::<Vec<_>>(),
        [("quillpad.exe", "Quillpad")]
    );
    assert_eq!(
        stored.apps_of(&Key::of("Velmoraine")),
        ids(&["Quillpad.exe"])
    );
    running.app.quit();
}

#[test]
fn a_draft_is_checked_as_it_is_typed() {
    let test = "a_draft_is_checked_as_it_is_typed";
    let data = Scratch::new("dictionary-live");
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    act(&running, DictionaryAction::EditDraft("1234".to_owned()));
    let value = shows(&running, "the draft", |v| v.draft.text == "1234");
    assert_eq!(value.draft.problem, Some(DictionaryProblem::NoLetter));
    act(&running, DictionaryAction::EditDraft("1234a".to_owned()));
    let value = shows(&running, "the draft", |v| v.draft.text == "1234a");
    assert_eq!(value.draft.problem, None, "fixed, the problem goes at once");
    for (text, problem) in [
        ("", DictionaryProblem::Empty),
        (
            "one two three four five six seven eight nine",
            DictionaryProblem::TooManyWords(8),
        ),
        ("Vel\u{E000}moraine", DictionaryProblem::Unencodable),
    ] {
        act(&running, DictionaryAction::EditDraft(text.to_owned()));
        let value = shows(&running, "the draft", |v| v.draft.text == text);
        assert_eq!(value.draft.problem, Some(problem), "{text:?}");
    }
    assert!(
        on_disk(&data.0).entries().is_empty(),
        "checking saves nothing"
    );
    running.app.quit();
}

#[test]
fn a_draft_the_full_dictionary_refuses_is_allowed_once_a_word_is_deleted() {
    let test = "a_draft_the_full_dictionary_refuses_is_allowed_once_a_word_is_deleted";
    let data = Scratch::new("dictionary-live-full");
    let words = many_words(CAPACITY);
    seed(&data.0, words.iter().map(|w| save(w, 1.0, &[])));
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    act(
        &running,
        DictionaryAction::EditDraft("Orrindale".to_owned()),
    );
    let value = shows(&running, "the draft", |v| v.draft.text == "Orrindale");
    assert_eq!(value.draft.problem, Some(DictionaryProblem::Full(CAPACITY)));

    // The draft is unchanged; the dictionary under it changes.
    act(&running, DictionaryAction::Delete(word_id(&words[0])));
    let value = shows(&running, "one word fewer", |v| {
        v.words.len() == CAPACITY - 1
    });
    assert_eq!(value.draft.text, "Orrindale");
    assert_eq!(value.draft.problem, None);
    running.app.quit();
}

#[test]
fn the_apps_offered_are_those_words_name_and_those_seen_and_no_others() {
    let test = "the_apps_offered_are_those_words_name_and_those_seen_and_no_others";
    let data = Scratch::new("dictionary-offered");
    seed(
        &data.0,
        [
            Edit::RegisterApp(App::new(app_id(ZEPHYR), "Zephyr Note")),
            // Known to the dictionary, but no word names it and it is not seen: not offered (rulings A15, A22).
            Edit::RegisterApp(App::new(app_id("orphan.exe"), "Orphan")),
            save("Velmoraine", 2.0, &[ZEPHYR]),
        ],
    );
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    dictate_into(&running, "Quillpad.exe", "Quillpad");
    let value = shows(&running, "Quillpad offered", |v| v.known_apps.len() > 1);
    assert_eq!(
        value.known_apps,
        [
            AppLimit {
                id: ui_app(ZEPHYR),
                name: "Zephyr Note".to_owned(),
            },
            AppLimit {
                id: ui_app("Quillpad.exe"),
                name: "Quillpad".to_owned(),
            },
        ]
    );
    running.app.quit();
}

#[test]
fn limiting_a_word_to_an_app_neither_known_nor_seen_is_not_made() {
    // Only a stale menu can ask for it. The dictionary refuses it, and the screen says the change was not made.
    let test = "limiting_a_word_to_an_app_neither_known_nor_seen_is_not_made";
    let data = Scratch::new("dictionary-unknown-app");
    two_words(&data.0);
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    let before = on_disk(&data.0);
    act(
        &running,
        DictionaryAction::SetApps(word_id("Quillamore Station"), vec![ui_app("nowhere.exe")]),
    );
    let value = shows(&running, "the refusal", |v| {
        v.draft.problem == Some(DictionaryProblem::NotSaved)
    });
    assert_eq!(value.draft.problem, Some(DictionaryProblem::NotSaved));
    assert!(row(&value, "Quillamore Station").apps.is_empty());
    assert_eq!(on_disk(&data.0), before);
    running.app.quit();
}

#[test]
fn a_word_cannot_be_limited_to_a_33rd_app() {
    let test = "a_word_cannot_be_limited_to_a_33rd_app";
    let data = Scratch::new("dictionary-apps-full");
    // 32 apps, each named by a word of its own, so each is offered.
    let words = many_words(APP_CAPACITY);
    let executables: Vec<String> = (0..APP_CAPACITY)
        .map(|i| format!("app{i:02}.exe"))
        .collect();
    seed(
        &data.0,
        executables
            .iter()
            .enumerate()
            .map(|(i, exe)| Edit::RegisterApp(App::new(app_id(exe), &format!("App {i:02}"))))
            .chain(
                words
                    .iter()
                    .zip(&executables)
                    .map(|(word, exe)| save(word, 1.0, &[exe.as_str()])),
            )
            .collect::<Vec<_>>(),
    );
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    let before = on_disk(&data.0);
    dictate_into(&running, "lanternfold.exe", "Lanternfold");
    let lanternfold = ui_app("lanternfold.exe");
    let value = shows(&running, "Lanternfold offered", |v| {
        v.known_apps.iter().any(|app| app.id == lanternfold)
    });
    assert_eq!(value.known_apps.len(), APP_CAPACITY + 1);

    act(
        &running,
        DictionaryAction::EditDraft("Orrindale".to_owned()),
    );
    // Choosing it registers it, as on the Mac; a 33rd is refused there and then, and the draft keeps no app.
    act(&running, DictionaryAction::SetDraftApps(vec![lanternfold]));
    let value = shows(&running, "the refusal", |v| {
        v.draft.problem == Some(DictionaryProblem::AppsFull(APP_CAPACITY))
    });
    assert!(value.draft.apps.is_empty(), "the refused app is not chosen");
    assert_eq!(value.draft.text, "Orrindale");
    assert_eq!(on_disk(&data.0), before, "the app was not stored");
    running.app.quit();
}
