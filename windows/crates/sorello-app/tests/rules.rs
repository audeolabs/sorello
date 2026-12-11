//! The Rules screen through the app's public way in (`Sorello::main`) over the simulated platform: an action in,
//! the settings or macros on disk changed (read by stores opened afresh), the screen's new value out; and the
//! session given the new text rules, so a dictation started after a macro changes uses it and one started before
//! does not (the session contract, rule 1).
//!
//! Only the dictation test needs the model and golden data (`SORELLO_MODEL_DIR`, `SORELLO_GOLDEN_DIR`); it is
//! skipped loudly without them.

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use sorello_app::simulated::{Target, simulated};
use sorello_core::{Diagnostics, InsertionContext, ReleaseOrigin, Trigger};
use sorello_persistence::{Macro, MacroStore, Settings, SettingsStore};
use sorello_text::{CursorContext, DictationStyle, TextRules, VoiceMacro};
use sorello_ui::main_window::MainAction;
use sorello_ui::screens::rules::{MacroEditor, MacroId, MacroProblem, RulesAction, RulesValue};
use sorello_ui::status::ModelStatus;
use sorello_win_insertion::front_app::FrontApp;

use support::{PATIENCE, Running, Scratch, start};

/// How long an action takes to show; bounds a hung app thread.
const SOON: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------------------------------------------------------
// Helpers

fn running(data: &Path) -> Running {
    let (platform, simulation) = simulated(None);
    start(data, platform, simulation)
}

/// The screen's last value, once there is one.
fn rules(running: &Running) -> RulesValue {
    running.surface.wait(SOON, |s| s.last_main().is_some());
    running
        .surface
        .last_main()
        .map(|main| main.rules)
        .unwrap_or_else(|| panic!("no main value"))
}

fn act(running: &Running, action: RulesAction) {
    running.app.main(MainAction::Rules(action));
}

/// Waits until the screen's value satisfies `done`, and returns it.
fn shows(running: &Running, what: &str, done: impl Fn(&RulesValue) -> bool) -> RulesValue {
    let shown = running
        .surface
        .wait(SOON, |s| s.last_main().is_some_and(|m| done(&m.rules)));
    let value = rules(running);
    assert!(shown, "Rules did not show {what}: {value:#?}");
    value
}

fn settings_on_disk(data: &Path) -> Settings {
    SettingsStore::open(data, Diagnostics::new(|_| {}))
        .0
        .settings()
        .clone()
}

fn macros_on_disk(data: &Path) -> Vec<(String, String)> {
    MacroStore::open(data, Diagnostics::new(|_| {}))
        .0
        .macros()
        .iter()
        .map(|m: &Macro| (m.command().to_owned(), m.text().to_owned()))
        .collect()
}

/// Writes `macros` into `data` before the app opens it.
fn seed(data: &Path, macros: &[(&str, &str)]) {
    let (mut store, _) = MacroStore::open(data, Diagnostics::new(|_| {}));
    for (command, text) in macros {
        store
            .add(command, text)
            .unwrap_or_else(|error| panic!("{command}: {error:?}"));
    }
}

fn pairs(value: &RulesValue) -> Vec<(&str, &str)> {
    value
        .macros
        .iter()
        .map(|m| (m.phrase.as_str(), m.text.as_str()))
        .collect()
}

fn id_of(value: &RulesValue, phrase: &str) -> MacroId {
    value
        .macros
        .iter()
        .find(|m| m.phrase == phrase)
        .unwrap_or_else(|| panic!("{phrase} is not listed: {value:#?}"))
        .id
}

fn edit(running: &Running, phrase: &str, text: &str) {
    act(
        running,
        RulesAction::EditDraft {
            phrase: phrase.to_owned(),
            text: text.to_owned(),
        },
    );
}

/// Waits until the open editor holds `phrase` and `text`.
fn editing(running: &Running, phrase: &str, text: &str) -> MacroEditor {
    shows(running, "the editor", |v| {
        v.editor
            .as_ref()
            .is_some_and(|e| e.phrase == phrase && e.text == text)
    })
    .editor
    .unwrap_or_else(|| unreachable!())
}

// ---------------------------------------------------------------------------------------------------------------
// The switches

#[test]
fn the_switches_show_the_settings_and_change_them() {
    let data = Scratch::new("rules-switches");
    let running = running(&data.0);
    let defaults = Settings::default();
    let value = rules(&running);
    assert_eq!(
        value,
        RulesValue {
            numbers: defaults.spoken_numbers,
            delimiters: defaults.spoken_delimiters,
            press_enter: defaults.press_enter_command,
            macros: Vec::new(),
            editor: None,
        }
    );

    act(&running, RulesAction::SetNumbers(!defaults.spoken_numbers));
    act(
        &running,
        RulesAction::SetDelimiters(!defaults.spoken_delimiters),
    );
    act(
        &running,
        RulesAction::SetPressEnter(!defaults.press_enter_command),
    );
    let value = shows(&running, "every switch flipped", |v| {
        v.numbers != defaults.spoken_numbers
            && v.delimiters != defaults.spoken_delimiters
            && v.press_enter != defaults.press_enter_command
    });
    assert_eq!(value.macros, []);
    let stored = settings_on_disk(&data.0);
    assert_eq!(stored.spoken_numbers, !defaults.spoken_numbers);
    assert_eq!(stored.spoken_delimiters, !defaults.spoken_delimiters);
    assert_eq!(stored.press_enter_command, !defaults.press_enter_command);
    assert_eq!(
        stored.prompt_tag, defaults.prompt_tag,
        "nothing in v0 edits the tag"
    );

    // And back, one at a time.
    act(
        &running,
        RulesAction::SetPressEnter(defaults.press_enter_command),
    );
    shows(&running, "Press Enter back", |v| {
        v.press_enter == defaults.press_enter_command
    });
    let stored = settings_on_disk(&data.0);
    assert_eq!(stored.press_enter_command, defaults.press_enter_command);
    assert_eq!(
        stored.spoken_numbers, !defaults.spoken_numbers,
        "the others stay"
    );
    running.app.quit();
}

// ---------------------------------------------------------------------------------------------------------------
// The macros

#[test]
fn stored_macros_are_listed_in_order() {
    let data = Scratch::new("rules-stored");
    seed(
        &data.0,
        &[
            ("sign off", "Best wishes,\nRowan"),
            ("my address", "12 Larkspur Row"),
        ],
    );
    let running = running(&data.0);
    let value = rules(&running);
    assert_eq!(
        pairs(&value),
        [
            ("sign off", "Best wishes,\nRowan"),
            ("my address", "12 Larkspur Row")
        ]
    );
    assert_ne!(value.macros[0].id, value.macros[1].id);
    assert_eq!(value.editor, None);
    running.app.quit();
}

#[test]
fn a_new_macro_is_written_saved_and_listed() {
    let data = Scratch::new("rules-add");
    let running = running(&data.0);

    act(&running, RulesAction::OpenEditor(None));
    let value = shows(&running, "an editor", |v| v.editor.is_some());
    let editor = value.editor.unwrap_or_else(|| unreachable!());
    assert_eq!(
        (editor.editing, editor.phrase.as_str(), editor.text.as_str()),
        (None, "", "")
    );

    edit(&running, "sign off", "Best wishes,\nRowan");
    let editor = editing(&running, "sign off", "Best wishes,\nRowan");
    assert_eq!(editor.problem, None);
    assert!(macros_on_disk(&data.0).is_empty(), "typing saves nothing");

    act(&running, RulesAction::Save);
    let value = shows(&running, "the macro", |v| !v.macros.is_empty());
    assert_eq!(value.editor, None, "a save closes the editor");
    assert_eq!(pairs(&value), [("sign off", "Best wishes,\nRowan")]);
    assert_eq!(
        macros_on_disk(&data.0),
        [("sign off".to_owned(), "Best wishes,\nRowan".to_owned())]
    );
    running.app.quit();
}

#[test]
fn editing_a_macro_replaces_it_in_place() {
    let data = Scratch::new("rules-update");
    seed(
        &data.0,
        &[
            ("sign off", "Best wishes,\nRowan"),
            ("my address", "12 Larkspur Row"),
        ],
    );
    let running = running(&data.0);
    let id = id_of(&rules(&running), "sign off");

    act(&running, RulesAction::OpenEditor(Some(id)));
    let editor = editing(&running, "sign off", "Best wishes,\nRowan");
    assert_eq!(editor.editing, Some(id));

    edit(&running, "  close  ", "Kind regards,\nRowan");
    let editor = editing(&running, "  close  ", "Kind regards,\nRowan");
    assert_eq!(editor.editing, Some(id));
    act(&running, RulesAction::Save);
    let value = shows(&running, "the change", |v| v.editor.is_none());
    assert_eq!(
        pairs(&value),
        [
            ("close", "Kind regards,\nRowan"),
            ("my address", "12 Larkspur Row")
        ],
        "replaced in place, the phrase trimmed"
    );
    assert_eq!(value.macros[0].id, id, "the same macro");
    assert_eq!(
        macros_on_disk(&data.0),
        [
            ("close".to_owned(), "Kind regards,\nRowan".to_owned()),
            ("my address".to_owned(), "12 Larkspur Row".to_owned())
        ]
    );
    running.app.quit();
}

#[test]
fn closing_the_editor_saves_nothing() {
    let data = Scratch::new("rules-close");
    seed(&data.0, &[("sign off", "Best wishes,\nRowan")]);
    let running = running(&data.0);
    let id = id_of(&rules(&running), "sign off");

    act(&running, RulesAction::OpenEditor(Some(id)));
    editing(&running, "sign off", "Best wishes,\nRowan");
    edit(&running, "farewell", "Cheers");
    editing(&running, "farewell", "Cheers");
    act(&running, RulesAction::CloseEditor);
    let value = shows(&running, "no editor", |v| v.editor.is_none());
    assert_eq!(pairs(&value), [("sign off", "Best wishes,\nRowan")]);
    assert_eq!(
        macros_on_disk(&data.0),
        [("sign off".to_owned(), "Best wishes,\nRowan".to_owned())]
    );

    // A new editor starts empty, not with the closed one's draft.
    act(&running, RulesAction::OpenEditor(None));
    let value = shows(&running, "an editor", |v| v.editor.is_some());
    let editor = value.editor.unwrap_or_else(|| unreachable!());
    assert_eq!(
        (editor.editing, editor.phrase.as_str(), editor.text.as_str()),
        (None, "", "")
    );
    running.app.quit();
}

#[test]
fn deleting_a_macro_removes_it() {
    let data = Scratch::new("rules-delete");
    seed(
        &data.0,
        &[
            ("sign off", "Best wishes,\nRowan"),
            ("my address", "12 Larkspur Row"),
        ],
    );
    let running = running(&data.0);
    let id = id_of(&rules(&running), "sign off");

    act(&running, RulesAction::Delete(id));
    let value = shows(&running, "one macro", |v| v.macros.len() == 1);
    assert_eq!(pairs(&value), [("my address", "12 Larkspur Row")]);
    assert_eq!(
        macros_on_disk(&data.0),
        [("my address".to_owned(), "12 Larkspur Row".to_owned())]
    );
    running.app.quit();
}

#[test]
fn a_refused_macro_keeps_the_editor_open_and_says_why_until_it_changes() {
    let data = Scratch::new("rules-refused");
    seed(&data.0, &[("sign off", "Best wishes,\nRowan")]);
    let running = running(&data.0);
    let long_phrase = "a".repeat(MacroStore::MAX_COMMAND + 1);
    let long_text = "b".repeat(MacroStore::MAX_TEXT + 1);
    let cases = [
        ("  ...  ", "Cheers", MacroProblem::EmptyPhrase),
        ("Sign off!", "Cheers", MacroProblem::DuplicatePhrase),
        (
            long_phrase.as_str(),
            "Cheers",
            MacroProblem::PhraseTooLong(MacroStore::MAX_COMMAND),
        ),
        (
            "farewell",
            long_text.as_str(),
            MacroProblem::TextTooLong(MacroStore::MAX_TEXT),
        ),
    ];
    act(&running, RulesAction::OpenEditor(None));
    shows(&running, "an editor", |v| v.editor.is_some());
    for (phrase, text, problem) in cases {
        edit(&running, phrase, text);
        act(&running, RulesAction::Save);
        let value = shows(&running, "the refusal", |v| {
            v.editor.as_ref().is_some_and(|e| {
                (e.phrase.as_str(), e.text.as_str()) == (phrase, text) && e.problem == Some(problem)
            })
        });
        let editor = value.editor.unwrap_or_else(|| unreachable!());
        assert_eq!(
            (editor.phrase.as_str(), editor.text.as_str()),
            (phrase, text),
            "the draft is kept"
        );

        // Typing something that can be saved clears it.
        edit(&running, "farewell", "Cheers");
        let editor = editing(&running, "farewell", "Cheers");
        assert_eq!(editor.problem, None, "{problem:?}");
    }
    assert_eq!(
        macros_on_disk(&data.0),
        [("sign off".to_owned(), "Best wishes,\nRowan".to_owned())]
    );
    running.app.quit();
}

#[test]
fn a_full_list_refuses_another_macro() {
    let data = Scratch::new("rules-full");
    let commands: Vec<String> = (0..MacroStore::MAX_MACROS)
        .map(|i| format!("phrase {i}"))
        .collect();
    let seeded: Vec<(&str, &str)> = commands.iter().map(|c| (c.as_str(), "x")).collect();
    seed(&data.0, &seeded);
    let running = running(&data.0);
    assert_eq!(rules(&running).macros.len(), MacroStore::MAX_MACROS);

    act(&running, RulesAction::OpenEditor(None));
    edit(&running, "farewell", "Cheers");
    act(&running, RulesAction::Save);
    let value = shows(&running, "the refusal", |v| {
        v.editor
            .as_ref()
            .is_some_and(|e| e.phrase == "farewell" && e.problem.is_some())
    });
    assert_eq!(
        value.editor.and_then(|e| e.problem),
        Some(MacroProblem::Full(MacroStore::MAX_MACROS))
    );
    assert_eq!(macros_on_disk(&data.0).len(), MacroStore::MAX_MACROS);
    running.app.quit();
}

#[cfg(unix)]
#[test]
fn a_macro_that_cannot_be_written_is_not_saved_and_says_so() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let data = Scratch::new("rules-not-saved");
    let running = running(&data.0);
    let set_mode = |mode| {
        fs::set_permissions(&data.0, fs::Permissions::from_mode(mode))
            .unwrap_or_else(|error| panic!("permissions: {error}"));
    };
    act(&running, RulesAction::OpenEditor(None));
    edit(&running, "farewell", "Cheers");
    editing(&running, "farewell", "Cheers");
    // Nothing can be created in the data folder now, so the macros' file cannot be replaced.
    set_mode(0o555);
    act(&running, RulesAction::Save);
    let refused = running.surface.wait(SOON, |s| {
        s.last_main()
            .and_then(|m| m.rules.editor)
            .is_some_and(|e| e.problem == Some(MacroProblem::NotSaved))
    });
    // Put back before anything can fail, so the scratch folder can be removed.
    set_mode(0o755);
    let value = rules(&running);
    assert!(refused, "no refusal: {value:#?}");
    assert_eq!(
        value.editor.and_then(|e| e.problem),
        Some(MacroProblem::NotSaved)
    );
    assert!(value.macros.is_empty());
    assert!(macros_on_disk(&data.0).is_empty());
    running.app.quit();
}

#[test]
fn actions_on_a_macro_that_is_gone_change_nothing() {
    let data = Scratch::new("rules-stale");
    seed(&data.0, &[("sign off", "Best wishes,\nRowan")]);
    let running = running(&data.0);
    let id = id_of(&rules(&running), "sign off");
    act(&running, RulesAction::Delete(id));
    shows(&running, "no macros", |v| v.macros.is_empty());

    // From a stale screen: edit and delete the macro that was deleted, and type with no editor open.
    act(&running, RulesAction::OpenEditor(Some(id)));
    act(&running, RulesAction::Delete(id));
    edit(&running, "farewell", "Cheers");
    act(&running, RulesAction::Save);
    act(
        &running,
        RulesAction::SetNumbers(!Settings::default().spoken_numbers),
    );
    let value = shows(&running, "the switch", |v| {
        v.numbers != Settings::default().spoken_numbers
    });
    assert_eq!(value.editor, None);
    assert_eq!(value.macros, []);
    assert!(macros_on_disk(&data.0).is_empty());
    running.app.quit();
}

#[test]
fn an_editor_is_checked_as_it_is_typed() {
    let data = Scratch::new("rules-live");
    seed(&data.0, &[("sign off", "Best wishes,\nRowan")]);
    let running = running(&data.0);
    act(&running, RulesAction::OpenEditor(None));
    let value = shows(&running, "an editor", |v| v.editor.is_some());
    assert_eq!(
        value.editor.and_then(|e| e.problem),
        Some(MacroProblem::EmptyPhrase),
        "an empty editor cannot be saved"
    );
    edit(&running, "Sign off!", "Cheers");
    let editor = editing(&running, "Sign off!", "Cheers");
    assert_eq!(editor.problem, Some(MacroProblem::DuplicatePhrase));
    edit(&running, "farewell", "Cheers");
    let editor = editing(&running, "farewell", "Cheers");
    assert_eq!(editor.problem, None, "fixed, the problem goes at once");
    let long_text = "b".repeat(MacroStore::MAX_TEXT + 1);
    edit(&running, "farewell", &long_text);
    let editor = editing(&running, "farewell", &long_text);
    assert_eq!(
        editor.problem,
        Some(MacroProblem::TextTooLong(MacroStore::MAX_TEXT))
    );
    assert_eq!(macros_on_disk(&data.0).len(), 1, "checking saves nothing");
    running.app.quit();
}

#[test]
fn an_edit_keeping_its_own_phrase_is_not_a_duplicate() {
    let data = Scratch::new("rules-live-own");
    seed(&data.0, &[("sign off", "Best wishes,\nRowan")]);
    let running = running(&data.0);
    let id = id_of(&rules(&running), "sign off");
    act(&running, RulesAction::OpenEditor(Some(id)));
    let editor = editing(&running, "sign off", "Best wishes,\nRowan");
    assert_eq!(editor.problem, None);
    edit(&running, "Sign Off.", "Kind regards");
    let editor = editing(&running, "Sign Off.", "Kind regards");
    assert_eq!(editor.problem, None);
    running.app.quit();
}

#[test]
fn a_duplicate_stops_being_one_when_the_other_macro_is_deleted() {
    let data = Scratch::new("rules-live-delete");
    seed(
        &data.0,
        &[
            ("sign off", "Best wishes,\nRowan"),
            ("my address", "12 Larkspur Row"),
        ],
    );
    let running = running(&data.0);
    let taken = id_of(&rules(&running), "sign off");
    act(&running, RulesAction::OpenEditor(None));
    edit(&running, "Sign off!", "Cheers");
    let editor = editing(&running, "Sign off!", "Cheers");
    assert_eq!(editor.problem, Some(MacroProblem::DuplicatePhrase));

    // The editor is unchanged; the list under it changes.
    act(&running, RulesAction::Delete(taken));
    let value = shows(&running, "one macro", |v| v.macros.len() == 1);
    let editor = value
        .editor
        .unwrap_or_else(|| unreachable!("the editor stays open"));
    assert_eq!(
        (editor.phrase.as_str(), editor.text.as_str()),
        ("Sign off!", "Cheers")
    );
    assert_eq!(editor.problem, None);
    running.app.quit();
}

#[test]
fn a_full_list_refuses_a_new_macro_as_it_is_typed_but_not_an_edit() {
    let data = Scratch::new("rules-live-full");
    let commands: Vec<String> = (0..MacroStore::MAX_MACROS)
        .map(|i| format!("phrase {i}"))
        .collect();
    let seeded: Vec<(&str, &str)> = commands.iter().map(|c| (c.as_str(), "x")).collect();
    seed(&data.0, &seeded);
    let running = running(&data.0);
    act(&running, RulesAction::OpenEditor(None));
    edit(&running, "farewell", "Cheers");
    let editor = editing(&running, "farewell", "Cheers");
    assert_eq!(
        editor.problem,
        Some(MacroProblem::Full(MacroStore::MAX_MACROS))
    );
    act(&running, RulesAction::CloseEditor);
    let id = id_of(&rules(&running), "phrase 7");
    act(&running, RulesAction::OpenEditor(Some(id)));
    edit(&running, "farewell", "Cheers");
    let value = shows(&running, "the edit", |v| {
        v.editor
            .as_ref()
            .is_some_and(|e| e.editing == Some(id) && e.phrase == "farewell")
    });
    let editor = value.editor.unwrap_or_else(|| unreachable!());
    assert_eq!(editor.problem, None, "an edit adds nothing");
    running.app.quit();
}

// ---------------------------------------------------------------------------------------------------------------
// The session's rules

/// The text before the cursor in the window the test dictates into.
const BEFORE: &str = "Notes:";

#[test]
fn a_dictation_uses_the_macros_in_force_when_it_started() {
    let test = "a_dictation_uses_the_macros_in_force_when_it_started";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("rules-dictation");
    support::install_model(&data.0, &model_dir);
    let (platform, simulation) = simulated(None);
    simulation.set_target(Target {
        app: Some(FrontApp {
            executable: "notepad.exe".to_owned(),
            name: "Notepad".to_owned(),
        }),
        context: InsertionContext {
            before: Some(BEFORE.to_owned()),
            after: Some(String::new()),
        },
        elevated: false,
    });
    let running = start(&data.0, platform, simulation);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready),
        "the installed model did not become ready"
    );

    // The clip says "Send the draft before launch."; the macro's command is those words.
    let heard = support::heard(&golden, "short");
    let samples = support::clip(&golden, "short");
    let command = heard.trim_end_matches('.').to_lowercase();
    let replacement = "Draft sent to the launch crew.";
    let compose = |macros: &[VoiceMacro]| {
        TextRules::new(&Settings::default().rule_options(), macros)
            .process(
                &heard,
                DictationStyle::Plain,
                CursorContext {
                    before: Some(BEFORE),
                    after: Some(""),
                },
            )
            .text
    };
    let without = compose(&[]);
    let with = compose(&[VoiceMacro {
        command: command.clone(),
        text: replacement.to_owned(),
    }]);
    assert_ne!(without, with, "the macro must change what is pasted");

    // The first dictation starts; the macro is saved while it records.
    running.simulation.speak(samples.clone());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    act(&running, RulesAction::OpenEditor(None));
    edit(&running, &command, replacement);
    editing(&running, &command, replacement);
    act(&running, RulesAction::Save);
    shows(&running, "the macro", |v| !v.macros.is_empty());
    assert!(
        running.simulation.wait_heard(Duration::from_secs(10)),
        "the microphone did not deliver the clip"
    );
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(&samples)
    ));
    assert!(
        running.simulation.wait_pasted(1, PATIENCE),
        "nothing was pasted"
    );
    assert_eq!(
        running.simulation.pasted()[0].composed.text,
        without,
        "a dictation started before the macro was saved does not use it"
    );

    // The second starts after it.
    running.simulation.speak(samples.clone());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    assert!(
        running.simulation.wait_heard(Duration::from_secs(10)),
        "the microphone did not deliver the clip"
    );
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(&samples)
    ));
    assert!(
        running.simulation.wait_pasted(2, PATIENCE),
        "the second was not pasted"
    );
    assert_eq!(
        running.simulation.pasted()[1].composed.text,
        with,
        "a dictation started after the macro was saved uses it"
    );
    let report = running.app.quit();
    assert!(report.session_ended && report.inserter_idle, "{report:?}");
}
