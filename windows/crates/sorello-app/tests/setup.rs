//! Setup and the model's download, through the app's public way in (`Sorello::setup`) over the simulated platform,
//! with real stores in a fresh data folder: what setup shows, where its buttons go, and what they change on disk.
//!
//! Then proof 3: the download, started from setup. End to end, over the simulated mirror of the pinned files
//! (`SORELLO_MODEL_DIR`): the status goes from not downloaded, through the bytes arriving, to preparing and ready
//! without a relaunch, and the real engine then transcribes a dictation; that test needs `SORELLO_MODEL_DIR` and
//! `SORELLO_GOLDEN_DIR`, and is skipped loudly without them. The faults need no real weights, so they run on an
//! invented model served by the model crate's test server with the faults a test gives it (ruling A5): a dropped
//! connection fails as a connection and the next download continues the file with a range; a corrupted byte fails
//! the check; a damaged copy on disk is found, offered again and repaired by downloading; and Retry loads a damaged
//! copy again. The engine cannot load invented files, so where the real model would then be ready, the invented
//! one is a model that could not load: its files were installed, checked against the pin and handed to the engine.

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use sorello_app::simulated::{Simulation, Target, simulated};
use sorello_app::{MODELS_FOLDER, Window};
use sorello_core::bindings::{KeyCode, Modifiers, ShortcutBinding};
use sorello_core::{Diagnostics, InsertionContext, InsertionOutcome, ReleaseOrigin, Trigger};
use sorello_model::testkit::Behaviour;
use sorello_model::{MakeTransport, ModelStore, Pin, TENSOR_FILE};
use sorello_persistence::{Settings, SettingsStore};
use sorello_text::{CursorContext, DictationStyle, TextRules};
use sorello_ui::main_window::MainAction;
use sorello_ui::screens::general::GeneralAction;
use sorello_ui::screens::shortcuts::{Recorder, Refusal};
use sorello_ui::setup::{SetupAction, SetupStep, SetupSteps, SetupValue};
use sorello_ui::status::{Download, DownloadProblem, ModelProblem, ModelStatus};
use sorello_win_insertion::front_app::FrontApp;
use sorello_win_shortcuts::RecordingResult;
use support::{InventedModel, PATIENCE, Recording, Running, Scratch, Shown};

/// Bounds a hung app thread, not a slow one.
const SOON: Duration = Duration::from_secs(10);

/// Ctrl+F5, a binding other than Hold to Talk's default.
const CTRL_F5: ShortcutBinding = ShortcutBinding::Key {
    key: KeyCode::new(0x3F),
    modifiers: Modifiers::CTRL,
};

fn missing(download: Download) -> ModelStatus {
    missing_of(&Pin::bundled(), download)
}

/// The model `pin` names, not installed, with `download`.
fn missing_of(pin: &Pin, download: Download) -> ModelStatus {
    ModelStatus::Missing {
        size: pin.size(),
        download,
    }
}

/// Every value setup was given, in order.
fn setups(surface: &Recording) -> Vec<SetupValue> {
    surface
        .shown()
        .into_iter()
        .filter_map(|shown| match shown {
            Shown::Setup(value) => Some(*value),
            _ => None,
        })
        .collect()
}

fn last_setup(surface: &Recording) -> Option<SetupValue> {
    setups(surface).pop()
}

/// Waits until setup's last value satisfies `done`, and returns it; fails the test with every value shown if it
/// does not within `limit`.
fn wait_setup(
    surface: &Recording,
    limit: Duration,
    what: &str,
    done: impl Fn(&SetupValue) -> bool,
) -> SetupValue {
    let reached = surface.wait(limit, |shown| last_setup(shown).is_some_and(|v| done(&v)));
    let models: Vec<ModelStatus> = setups(surface).iter().map(|v| v.status.model).collect();
    assert!(
        reached,
        "setup never showed {what}; the model went {models:?}"
    );
    last_setup(surface).unwrap_or_else(|| unreachable!())
}

fn wait_model(surface: &Recording, limit: Duration, model: ModelStatus) -> SetupValue {
    wait_setup(surface, limit, &format!("{model:?}"), |value| {
        value.status.model == model
    })
}

fn wait_step(surface: &Recording, step: SetupStep) -> SetupValue {
    wait_setup(surface, SOON, &format!("{step:?}"), |value| {
        value.step == step
    })
}

/// The settings as a store opened afresh reads them from `data`.
fn stored(data: &Path) -> Settings {
    SettingsStore::open(data, Diagnostics::silent())
        .0
        .settings()
        .clone()
}

/// The app on a fresh data folder with no model and nothing to download from.
fn fresh(name: &str) -> (Scratch, Running) {
    let data = Scratch::new(name);
    let (platform, simulation) = simulated(None);
    let running = support::start(&data.0, platform, simulation);
    (data, running)
}

#[test]
fn a_new_install_shows_setup_at_the_welcome_with_the_model_step_and_the_pins_size() {
    let (_data, running) = fresh("setup-welcome");
    let value = wait_model(&running.surface, SOON, missing(Download::NotStarted));
    assert_eq!(value.app_name, "Sorello Dev");
    assert_eq!(value.step, SetupStep::Welcome);
    assert_eq!(
        value.steps,
        SetupSteps {
            model: true,
            microphone: false
        }
    );
    assert_eq!(value.test_text, "");
    assert_eq!(
        value.hold,
        Recorder::Idle {
            keys: Some(value.default_hold.clone()),
            refusal: None
        },
        "Hold to Talk starts on its default"
    );
    // Setup draws the same state line as the main window.
    assert_eq!(
        running.surface.last_status().map(|status| status.model),
        Some(value.status.model)
    );
    running.app.quit();
}

/// Setup's steps are fixed as setup comes forward, from what is known then (ui.md, 5). Opened at launch, before
/// the engine has said anything about a model the store does not have, setup has the model's step: Get Started
/// goes to it, and it offers the download once the engine answers that the model is missing.
#[test]
fn setup_opened_while_the_engine_prepares_has_the_model_step_and_offers_the_download() {
    let (_data, running) = fresh("setup-opened-preparing");
    running.app.window_shown(Window::Setup, 0);
    running.app.setup(SetupAction::Next);
    let value = wait_step(&running.surface, SetupStep::Model);
    assert!(value.steps.model, "{value:?}");
    let value = wait_model(&running.surface, SOON, missing(Download::NotStarted));
    assert_eq!(value.step, SetupStep::Model);
    running.app.quit();
}

#[test]
fn setup_walks_its_steps_keeps_the_test_text_and_finishing_saves_that_it_is_done() {
    let (data, running) = fresh("setup-walk");
    let surface = &running.surface;
    wait_model(surface, SOON, missing(Download::NotStarted));
    assert!(!stored(&data.0).setup_completed);

    running.app.setup(SetupAction::Back);
    running.app.setup(SetupAction::Next);
    wait_step(surface, SetupStep::Model);
    // No microphone step: Windows has not refused the microphone.
    running.app.setup(SetupAction::Next);
    wait_step(surface, SetupStep::Shortcut);
    running.app.setup(SetupAction::Back);
    wait_step(surface, SetupStep::Model);
    running.app.setup(SetupAction::Next);
    running.app.setup(SetupAction::Next);
    wait_step(surface, SetupStep::Test);
    running
        .app
        .setup(SetupAction::EditTestText("Testing one two".to_owned()));
    let value = wait_setup(surface, SOON, "the test text", |value| {
        value.test_text == "Testing one two"
    });
    assert_eq!(value.step, SetupStep::Test);
    // The model's step stays though nothing about the model changed: the steps are kept once setup has begun.
    assert!(value.steps.model);
    // Past the last step, Next goes nowhere.
    running.app.setup(SetupAction::Next);

    running.app.setup(SetupAction::Finish);
    assert!(
        surface.wait(SOON, |shown| shown.shown().contains(&Shown::CloseSetup)),
        "setup was not closed"
    );
    // Its place is forgotten, the test text with it. The value after Finish is drawn once the whole list is done,
    // its record last (ruling A38), so the record is on disk by then.
    let value = wait_step(surface, SetupStep::Welcome);
    assert_eq!(value.test_text, "");
    assert!(stored(&data.0).setup_completed, "setup's end was not saved");
    // Between the test and the welcome after Finish, the extra Next showed no other step.
    let values = setups(surface);
    let typed = values
        .iter()
        .rposition(|v| v.test_text == "Testing one two")
        .unwrap_or_else(|| unreachable!());
    assert!(
        values[typed..]
            .iter()
            .all(|v| matches!(v.step, SetupStep::Test | SetupStep::Welcome)),
        "{:?}",
        values[typed..].iter().map(|v| v.step).collect::<Vec<_>>()
    );
    running.app.quit();
}

#[test]
fn the_shortcut_step_puts_hold_to_talks_default_back() {
    let data = Scratch::new("setup-reset");
    {
        let (mut store, _) = SettingsStore::open(&data.0, Diagnostics::silent());
        store
            .update(|settings| settings.shortcuts.hold_to_talk = Some(CTRL_F5))
            .unwrap_or_else(|error| panic!("settings: {error:?}"));
    }
    let (platform, simulation) = simulated(None);
    let running = support::start(&data.0, platform, simulation);
    let value = wait_model(&running.surface, SOON, missing(Download::NotStarted));
    let Recorder::Idle {
        keys: Some(keys), ..
    } = &value.hold
    else {
        panic!("Hold to Talk has keys: {:?}", value.hold)
    };
    assert_ne!(keys, &value.default_hold, "the stored keys are shown");

    running.app.setup(SetupAction::ResetShortcut);
    let value = wait_setup(&running.surface, SOON, "the default keys", |value| {
        value.hold
            == Recorder::Idle {
                keys: Some(value.default_hold.clone()),
                refusal: None,
            }
    });
    assert_eq!(value.step, SetupStep::Welcome);
    assert_eq!(
        stored(&data.0).shortcuts.hold_to_talk,
        Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT)
    );
    running.app.quit();
}

/// The app on a fresh install, at setup's shortcut step.
fn at_shortcut_step(name: &str) -> (Scratch, Running) {
    let (data, running) = fresh(name);
    wait_model(&running.surface, SOON, missing(Download::NotStarted));
    running.app.setup(SetupAction::Next);
    running.app.setup(SetupAction::Next);
    wait_step(&running.surface, SetupStep::Shortcut);
    (data, running)
}

/// Waits until the simulated hook has a recording armed (`true`) or none (`false`).
fn wait_recording(simulation: &Simulation, armed: bool) -> bool {
    let deadline = Instant::now() + SOON;
    while Instant::now() < deadline {
        if simulation.recording() == armed {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    simulation.recording() == armed
}

#[test]
fn the_shortcut_step_records_hold_to_talks_new_keys_from_the_hook() {
    let (data, running) = at_shortcut_step("setup-record");
    running.app.setup(SetupAction::RecordShortcut);
    wait_setup(&running.surface, SOON, "the recorder listening", |value| {
        value.hold == Recorder::Listening
    });
    assert!(
        wait_recording(&running.simulation, true),
        "the hook reads no keys"
    );

    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(CTRL_F5))
    );
    let value = wait_setup(
        &running.surface,
        SOON,
        "the new keys",
        |value| matches!(&value.hold, Recorder::Idle { keys: Some(keys), refusal: None } if *keys != value.default_hold),
    );
    assert_eq!(value.step, SetupStep::Shortcut);
    assert_eq!(stored(&data.0).shortcuts.hold_to_talk, Some(CTRL_F5));
    running.app.quit();
}

#[test]
fn the_recorder_names_keys_as_the_keyboard_layout_does() {
    let (_data, running) = at_shortcut_step("setup-layout");
    running.simulation.name_key(KeyCode::new(0x3F), "F5");
    running.app.read_keyboard_layout();
    running.app.setup(SetupAction::RecordShortcut);
    assert!(
        wait_recording(&running.simulation, true),
        "the hook reads no keys"
    );
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(CTRL_F5))
    );
    let value = wait_setup(
        &running.surface,
        SOON,
        "the new keys",
        |value| matches!(&value.hold, Recorder::Idle { keys: Some(keys), .. } if *keys != value.default_hold),
    );
    let Recorder::Idle {
        keys: Some(keys), ..
    } = &value.hold
    else {
        unreachable!()
    };
    assert_eq!(keys.inline_label(), "Ctrl+F5");
    running.app.quit();
}

#[test]
fn keys_the_hook_reports_that_may_not_be_used_are_refused_and_not_saved() {
    let (data, running) = at_shortcut_step("setup-refused");
    running.app.setup(SetupAction::RecordShortcut);
    assert!(
        wait_recording(&running.simulation, true),
        "the hook reads no keys"
    );
    let escape = ShortcutBinding::Key {
        key: KeyCode::ESCAPE,
        modifiers: Modifiers::NONE,
    };
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(escape))
    );
    let value = wait_setup(&running.surface, SOON, "the refusal", |value| {
        matches!(
            value.hold,
            Recorder::Idle {
                refusal: Some(_),
                ..
            }
        )
    });
    assert_eq!(
        value.hold,
        Recorder::Idle {
            keys: Some(value.default_hold.clone()),
            refusal: Some(Refusal::Escape)
        }
    );
    assert_eq!(
        stored(&data.0).shortcuts.hold_to_talk,
        Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT)
    );
    running.app.quit();
}

#[test]
fn cancelling_or_leaving_the_shortcut_step_stops_the_recorder_and_changes_nothing() {
    let (data, running) = at_shortcut_step("setup-cancel");
    running.app.setup(SetupAction::RecordShortcut);
    assert!(
        wait_recording(&running.simulation, true),
        "the hook reads no keys"
    );
    running.app.setup(SetupAction::CancelRecording);
    assert!(
        wait_recording(&running.simulation, false),
        "the recording is still armed"
    );
    wait_setup(&running.surface, SOON, "the recorder idle", |value| {
        matches!(value.hold, Recorder::Idle { .. })
    });

    running.app.setup(SetupAction::RecordShortcut);
    assert!(
        wait_recording(&running.simulation, true),
        "the hook reads no keys"
    );
    running.app.setup(SetupAction::Next);
    // Stopping the recorder and moving on are one list of effects, so the test step never shows it listening.
    let value = wait_step(&running.surface, SetupStep::Test);
    assert!(
        matches!(value.hold, Recorder::Idle { .. }),
        "{:?}",
        value.hold
    );
    assert!(
        wait_recording(&running.simulation, false),
        "leaving the step left it armed"
    );
    assert_eq!(
        stored(&data.0).shortcuts.hold_to_talk,
        Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT)
    );
    running.app.quit();
}

// --- Proof 3: the download ---

/// The app on `data`, wanting the model `pin` names and downloading it through `transport`.
fn start_with(data: &Path, transport: MakeTransport, pin: &Pin) -> Running {
    let (mut platform, simulation) = simulated(None);
    platform.transport = transport;
    support::start_pinned(data, platform, simulation, pin.clone())
}

/// Whether the model `pin` names is installed in `data`, as the store's marker says.
fn installed(data: &Path, pin: &Pin) -> bool {
    ModelStore::new(data.join(MODELS_FOLDER), pin.clone()).is_installed()
}

/// Quits, asserting every bound held.
fn quit(running: Running) {
    let report = running.app.quit();
    assert!(report.session_ended, "{report:?}");
    assert!(report.inserter_idle, "{report:?}");
    assert!(report.run_log_flushed, "{report:?}");
    assert!(report.app_thread_ended, "{report:?}");
}

/// What the engine makes of a whole copy of the invented model: it cannot load it.
const NOT_A_MODEL: ModelStatus = ModelStatus::Failed(ModelProblem::CouldNotLoad);

/// What the model's status is, with the bytes of a download in progress set aside.
fn kind(model: ModelStatus) -> &'static str {
    match model {
        ModelStatus::Ready => "ready",
        ModelStatus::Preparing => "preparing",
        ModelStatus::Damaged { .. } => "damaged",
        ModelStatus::Failed(ModelProblem::CouldNotLoad) => "could not load",
        ModelStatus::Failed(ModelProblem::Stopped) => "stopped",
        ModelStatus::Missing {
            download: Download::NotStarted,
            ..
        } => "not downloaded",
        ModelStatus::Missing {
            download: Download::Downloading { .. },
            ..
        } => "downloading",
        ModelStatus::Missing {
            download: Download::Failed(_),
            ..
        } => "failed",
    }
}

#[test]
fn downloading_in_setup_installs_the_model_without_a_relaunch_and_a_dictation_then_transcribes() {
    let test = "downloading_in_setup_installs_the_model_without_a_relaunch_and_a_dictation_then_transcribes";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("setup-download");
    let mirror = Simulation::mirror(model_dir);
    // About two seconds for the tensor file, so the progress can be seen to grow.
    mirror.slow(TENSOR_FILE, Duration::from_millis(20));
    let running = start_with(&data.0, mirror.transport(), &Pin::bundled());
    let surface = &running.surface;
    wait_model(surface, SOON, missing(Download::NotStarted));
    let shown_before = setups(surface).len() - 1;
    running.app.setup(SetupAction::Next);
    wait_step(surface, SetupStep::Model);
    running.app.setup(SetupAction::Download);
    wait_model(surface, PATIENCE, ModelStatus::Ready);
    assert!(installed(&data.0, &Pin::bundled()));

    let values = &setups(surface)[shown_before..];
    let mut kinds: Vec<&str> = Vec::new();
    for value in values {
        let kind = kind(value.status.model);
        if kinds.last() != Some(&kind) {
            kinds.push(kind);
        }
    }
    assert_eq!(
        kinds,
        ["not downloaded", "downloading", "preparing", "ready"],
        "{:?}",
        values.iter().map(|v| v.status.model).collect::<Vec<_>>()
    );
    let received: Vec<u64> = values
        .iter()
        .filter_map(|value| match value.status.model {
            ModelStatus::Missing {
                download: Download::Downloading { received },
                ..
            } => Some(received),
            _ => None,
        })
        .collect();
    assert!(
        received.windows(2).all(|pair| pair[0] < pair[1]),
        "the bytes received only grow: {received:?}"
    );
    assert!(
        received.len() >= 3,
        "the progress was seen to grow: {received:?}"
    );
    assert!(received.iter().all(|&bytes| bytes <= Pin::bundled().size()));
    // Setup stayed on the model's step, which stayed in its steps, while the model arrived.
    assert!(
        values[1..]
            .iter()
            .all(|v| v.step == SetupStep::Model && v.steps.model),
        "{values:?}"
    );

    // A dictation now transcribes, through the engine the download prepared.
    let before = "Notes:";
    running.simulation.set_target(Target {
        app: Some(FrontApp {
            executable: "notepad.exe".to_owned(),
            name: "Notepad".to_owned(),
        }),
        context: InsertionContext {
            before: Some(before.to_owned()),
            after: Some(String::new()),
        },
        elevated: false,
    });
    let samples = support::clip(&golden, "short");
    running.simulation.speak(samples.clone());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    assert!(
        running.simulation.wait_heard(SOON),
        "the clip was not heard"
    );
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(&samples)
    ));
    assert!(
        running.simulation.wait_pasted(1, PATIENCE),
        "nothing was pasted"
    );
    let pasted = running.simulation.pasted();
    let expected = TextRules::new(&Settings::default().rule_options(), []).process(
        &support::heard(&golden, "short"),
        DictationStyle::Plain,
        CursorContext {
            before: Some(before),
            after: Some(""),
        },
    );
    assert_eq!(pasted[0].composed.text, expected.text);
    assert_eq!(pasted[0].outcome, InsertionOutcome::Inserted);
    quit(running);
}

#[test]
fn a_dropped_connection_fails_as_a_connection_and_download_again_continues_with_a_range() {
    let data = Scratch::new("setup-cut");
    let model = InventedModel::new();
    let server = model.server();
    let cut = 40_000;
    server.plan(
        TENSOR_FILE,
        vec![Behaviour::CutAfter(cut), Behaviour::Serve { ranges: true }],
    );
    let running = start_with(&data.0, server.factory(), &model.pin);
    let surface = &running.surface;
    wait_model(surface, SOON, missing_of(&model.pin, Download::NotStarted));
    running.app.setup(SetupAction::Next);
    wait_step(surface, SetupStep::Model);

    running.app.setup(SetupAction::Download);
    wait_model(
        surface,
        PATIENCE,
        missing_of(&model.pin, Download::Failed(DownloadProblem::Connection)),
    );
    let first = server.requests_for(TENSOR_FILE);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(
        !first[0].headers.iter().any(|(name, _)| *name == "Range"),
        "nothing was on disk to continue: {first:?}"
    );
    assert!(!installed(&data.0, &model.pin));

    running.app.setup(SetupAction::Download);
    wait_model(surface, PATIENCE, NOT_A_MODEL);
    let requests = server.requests_for(TENSOR_FILE);
    assert_eq!(requests.len(), 2, "{requests:?}");
    let range: Vec<&String> = requests[1]
        .headers
        .iter()
        .filter(|(name, _)| *name == "Range")
        .map(|(_, value)| value)
        .collect();
    assert_eq!(
        range,
        [&format!("bytes={cut}-")],
        "the second run continues the part"
    );
    // Every byte of the model was sent exactly once: the second run sent only what the first had not, and the files
    // the first run completed were checked and kept, not asked for again.
    assert_eq!(server.body_bytes_read() as u64, model.pin.size());
    assert_eq!(server.requests_for(sorello_model::MANIFEST).len(), 1);
    assert!(installed(&data.0, &model.pin));
    quit(running);
}

#[test]
fn a_mirror_serving_a_corrupted_byte_fails_the_check() {
    let data = Scratch::new("setup-check");
    let model = InventedModel::new();
    let server = model.server();
    let mut corrupted = model.files[TENSOR_FILE].clone();
    corrupted[1_000] ^= 0xFF;
    server.plan(TENSOR_FILE, vec![Behaviour::Bytes(corrupted)]);
    let running = start_with(&data.0, server.factory(), &model.pin);
    let surface = &running.surface;
    wait_model(surface, SOON, missing_of(&model.pin, Download::NotStarted));
    running.app.setup(SetupAction::Next);
    wait_step(surface, SetupStep::Model);
    running.app.setup(SetupAction::Download);
    let failed = missing_of(&model.pin, Download::Failed(DownloadProblem::Check));
    let value = wait_model(surface, PATIENCE, failed);
    assert_eq!(value.step, SetupStep::Model);
    assert!(
        !installed(&data.0, &model.pin),
        "a file that failed its check installed"
    );
    assert_eq!(
        running.surface.last_status().map(|status| status.model),
        Some(failed)
    );
    quit(running);
}

#[test]
fn a_damaged_copy_is_found_offered_again_in_setup_and_downloading_repairs_it() {
    let data = Scratch::new("setup-damaged");
    let model = InventedModel::new();
    model.install_damaged(&data.0);

    let server = model.server();
    let running = start_with(&data.0, server.factory(), &model.pin);
    let surface = &running.surface;
    // The engine finds the damage, the store forgets the model, and the download looks again: setup offers the
    // model's step.
    let damaged = ModelStatus::Damaged {
        size: model.pin.size(),
    };
    let value = wait_model(surface, PATIENCE, damaged);
    assert!(!installed(&data.0, &model.pin));
    assert_eq!(value.step, SetupStep::Welcome);
    assert!(value.steps.model, "the model's step is offered: {value:?}");
    running.app.setup(SetupAction::Next);
    // The model's step is not finished: it shows the damaged copy, with the pin's size for its download (ruling
    // A19), which `sorello-ui` draws as the download offered.
    let value = wait_step(surface, SetupStep::Model);
    assert_eq!(value.status.model, damaged);

    running.app.setup(SetupAction::Download);
    wait_model(surface, PATIENCE, NOT_A_MODEL);
    assert!(installed(&data.0, &model.pin));
    // Only the damaged file came again, whole; the others were checked and kept.
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(server.requests_for(TENSOR_FILE).len(), 1, "{requests:?}");
    assert!(!requests[0].headers.iter().any(|(name, _)| *name == "Range"));
    assert_eq!(
        server.body_bytes_read() as u64,
        model.pin.file(TENSOR_FILE).map_or(0, |file| file.bytes)
    );
    quit(running);
}

/// Setup's steps are fixed as setup opens, not at the user's first action: a model that arrives (here downloaded
/// from General) while setup waits at its welcome does not take away the model's step it opened with. (The invented
/// model then could not load, a state setup opening would not give the model's step.)
#[test]
fn setup_keeps_the_steps_it_opened_with_when_the_model_arrives_before_the_first_action() {
    let data = Scratch::new("setup-fixed-at-open");
    let model = InventedModel::new();
    let server = model.server();
    let running = start_with(&data.0, server.factory(), &model.pin);
    let surface = &running.surface;
    running.app.window_shown(Window::Setup, 0);
    wait_model(surface, SOON, missing_of(&model.pin, Download::NotStarted));
    running
        .app
        .main(MainAction::General(GeneralAction::DownloadModel));
    wait_model(surface, PATIENCE, NOT_A_MODEL);
    running.app.setup(SetupAction::Next);
    let value = wait_step(surface, SetupStep::Model);
    assert!(value.steps.model, "{value:?}");
    quit(running);
}

/// Setup opened with the model ready has no model step: Get Started goes to the shortcut.
#[test]
fn setup_opened_with_the_model_ready_has_no_model_step() {
    let test = "setup_opened_with_the_model_ready_has_no_model_step";
    let Some((model_dir, _)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("setup-opened-ready");
    support::install_model(&data.0, &model_dir);
    let (platform, simulation) = simulated(None);
    let running = support::start(&data.0, platform, simulation);
    let surface = &running.surface;
    wait_model(surface, PATIENCE, ModelStatus::Ready);
    running.app.window_shown(Window::Setup, 0);
    running.app.setup(SetupAction::Next);
    let value = wait_step(surface, SetupStep::Shortcut);
    assert_eq!(
        value.steps,
        SetupSteps {
            model: false,
            microphone: false
        }
    );
    quit(running);
}

/// Retry loads the model again: after a damaged copy (a preparation that found something, so the next announces
/// itself, ruling E18), Retry shows the model being prepared again, then the engine's new answer.
#[test]
fn retry_in_setup_loads_the_model_again() {
    let data = Scratch::new("setup-retry");
    let model = InventedModel::new();
    model.install_damaged(&data.0);
    let (platform, simulation) = simulated(None);
    let running = support::start_pinned(&data.0, platform, simulation, model.pin.clone());
    let surface = &running.surface;
    wait_model(
        surface,
        PATIENCE,
        ModelStatus::Damaged {
            size: model.pin.size(),
        },
    );
    let before = setups(surface).len();
    running.app.setup(SetupAction::RetryModel);
    let after = |shown: &Recording| -> Vec<ModelStatus> {
        setups(shown)[before..]
            .iter()
            .map(|v| v.status.model)
            .collect()
    };
    assert!(
        surface.wait(PATIENCE, |shown| {
            let after = after(shown);
            after
                .iter()
                .position(|model| *model == ModelStatus::Preparing)
                .is_some_and(|at| after[at..].iter().any(|m| *m != ModelStatus::Preparing))
        }),
        "the model was not loaded again: {:?}",
        after(surface)
    );
    running.app.quit();
}

/// Where setup opens (ruling A37), on a first launch: at the welcome, from which Get Started goes on to the model.
#[test]
fn a_first_launch_opens_setup_at_the_welcome() {
    let (_data, running) = fresh("setup-first-launch");
    assert!(running.app.setup_needed());
    running.app.window_shown(Window::Setup, 0);
    running.app.setup(SetupAction::Next);
    wait_step(&running.surface, SetupStep::Model);
    let before: Vec<SetupStep> = setups(&running.surface)
        .iter()
        .map(|value| value.step)
        .take_while(|step| *step != SetupStep::Model)
        .collect();
    assert!(
        !before.is_empty() && before.iter().all(|step| *step == SetupStep::Welcome),
        "setup showed {before:?} before the model's step"
    );
    quit(running);
}

/// Where setup opens (ruling A37), when it was finished before and opens again because the model is absent: at the
/// model's step, as on the Mac; Back still reaches the welcome, and Next goes on from the model.
#[test]
fn setup_finished_before_opens_again_for_a_missing_model_at_the_models_step() {
    let data = Scratch::new("setup-again-for-the-model");
    {
        let (mut store, _) = SettingsStore::open(&data.0, Diagnostics::silent());
        store
            .update(|settings| settings.setup_completed = true)
            .unwrap_or_else(|error| panic!("the settings were not written: {error:?}"));
    }
    let (platform, simulation) = simulated(None);
    let running = support::start(&data.0, platform, simulation);
    assert!(running.app.setup_needed(), "the model is missing");
    running.app.window_shown(Window::Setup, 0);
    let value = wait_step(&running.surface, SetupStep::Model);
    assert!(value.steps.model, "{value:?}");
    running.app.setup(SetupAction::Back);
    wait_step(&running.surface, SetupStep::Welcome);
    running.app.setup(SetupAction::Next);
    wait_step(&running.surface, SetupStep::Model);
    running.app.setup(SetupAction::Next);
    wait_step(&running.surface, SetupStep::Shortcut);
    quit(running);
}

/// Done closes setup even when "setup completed" cannot be saved (ruling A38): the user is never left on a button
/// that does nothing. Setup then opens again at the next launch, which is the truth of what is on disk. The model is
/// installed (an invented one), so only setup's own record decides whether a launch opens it.
#[cfg(unix)]
#[test]
fn done_closes_setup_when_its_end_cannot_be_saved_and_the_next_launch_opens_it_again() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let data = Scratch::new("setup-done-not-saved");
    let model = InventedModel::new();
    model.install(&data.0);
    let running = start_with(&data.0, model.server().factory(), &model.pin);
    assert!(running.app.setup_needed(), "setup was never finished");
    running.app.window_shown(Window::Setup, 0);
    let set_mode = |mode| {
        fs::set_permissions(&data.0, fs::Permissions::from_mode(mode))
            .unwrap_or_else(|error| panic!("permissions: {error}"));
    };
    // Nothing can be created in the data folder now, so the settings' file cannot be replaced.
    set_mode(0o555);
    running.app.setup(SetupAction::Finish);
    let closed = running
        .surface
        .wait(SOON, |shown| shown.shown().contains(&Shown::CloseSetup));
    // Put back before anything can fail, so the scratch folder can be removed.
    set_mode(0o755);
    assert!(closed, "Done left setup open");
    assert!(
        !stored(&data.0).setup_completed,
        "setup's end was saved into a folder that refuses writes"
    );
    quit(running);

    let again = start_with(&data.0, model.server().factory(), &model.pin);
    assert!(
        again.app.setup_needed(),
        "the next launch does not open setup"
    );
    quit(again);
}
