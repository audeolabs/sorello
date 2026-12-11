//! The tray menu, through the app's public way in (`Sorello::tray`) over the simulated platform: what it shows, and
//! what each command does.

mod support;

use std::time::{Duration, Instant};

use sorello_app::Window;
use sorello_app::simulated::simulated;
use sorello_core::bindings::{KeyCode, Modifiers, ShortcutBinding};
use sorello_core::{ReleaseOrigin, Trigger};
use sorello_persistence::{Settings, SettingsStore};
use sorello_ui::keys::{Modifier, ModifierName, Side};
use sorello_ui::main_window::Section;
use sorello_ui::status::{ModelProblem, ModelStatus, Remedy};
use sorello_ui::tray::{TrayCommand, TrayRow, TrayValue};

use support::{InventedModel, PATIENCE, Recording, Running, Scratch, Shown, start};

/// How long a command takes to show; bounds a hung app thread.
const SOON: Duration = Duration::from_secs(5);

fn running(name: &str) -> (Scratch, Running) {
    let data = Scratch::new(name);
    let (platform, simulation) = simulated(None);
    let running = start(&data.0, platform, simulation);
    (data, running)
}

fn tray(surface: &Recording) -> TrayValue {
    assert!(
        surface.wait(SOON, |shown| shown.last_tray().is_some()),
        "no tray value"
    );
    surface.last_tray().unwrap_or_else(|| unreachable!())
}

#[test]
fn the_menu_shows_the_build_the_status_and_hold_to_talks_default() {
    let (_data, running) = running("tray-value");
    let value = tray(&running.surface);
    assert_eq!(value.app_name, "Sorello Dev");
    // Every tray value carries the state line the main window was given in the same pass, or last before it. (Read
    // from one record of what was shown: two reads apart could straddle a later pass, as the engine's first answer
    // arrives.)
    let mut main_status = None;
    for shown in running.surface.shown() {
        match shown {
            Shown::Main(main) => main_status = Some(main.status),
            Shown::Tray(tray) => assert_eq!(Some(tray.status), main_status),
            _ => {}
        }
    }

    let hold = value.hold.expect("Hold to Talk always has keys");
    let sided = |name| Modifier {
        name,
        side: Some(Side::Left),
    };
    let expected = sorello_ui::keys::KeyCombo::new(
        vec![sided(ModifierName::Ctrl), sided(ModifierName::Win)],
        None,
    )
    .expect("two modifiers");
    assert_eq!(hold, expected, "Left Ctrl + Left Windows (ruling W13)");
    assert_eq!(value.toggle, None);
    assert_eq!(value.paste_again, None);
    running.app.quit();
}

/// Before any dictation the session remembers no text, so Copy Last Dictation is disabled; picked anyway (from a
/// stale menu), it copies nothing. `tests/clipboard.rs` shows it enabled, and copying, once there is a text.
#[test]
fn before_any_dictation_copy_last_dictation_is_disabled_and_copies_nothing() {
    let (_data, running) = running("tray-copy");
    let value = tray(&running.surface);
    assert!(!value.has_last_dictation);
    let copy = value.rows().into_iter().find_map(|row| match row {
        TrayRow::Command {
            command: TrayCommand::CopyLastDictation,
            enabled,
            ..
        } => Some(enabled),
        _ => None,
    });
    assert_eq!(copy, Some(false));

    // Picked anyway, it does nothing: the command after it is handled, and nothing was copied.
    let before = running.surface.shown().len();
    running.app.tray(TrayCommand::CopyLastDictation);
    running.app.tray(TrayCommand::OpenSettings);
    assert!(running.surface.wait(SOON, |s| !s.opened().is_empty()));
    assert_eq!(running.surface.opened(), [Window::Main(None)]);
    assert!(running.surface.shown().len() > before);
    // A copy, had one been asked for, would be answered on the inserter's line (ruling A35).
    assert!(running.simulation.wait_inserter_idle(SOON));
    assert!(running.simulation.copied().is_empty());
    running.app.quit();
}

/// Ctrl+F5: a binding with a key, which the layout names or not.
const CTRL_F5: ShortcutBinding = ShortcutBinding::Key {
    key: KeyCode::new(0x3F),
    modifiers: Modifiers::CTRL,
};

/// The tray names a binding's key as the keyboard layout last read does, and by its code when the layout names none
/// (ruling A12).
#[test]
fn the_menu_names_keys_as_the_keyboard_layout_last_read_does() {
    let data = Scratch::new("tray-names");
    {
        let (mut store, _) = SettingsStore::open(&data.0, sorello_core::Diagnostics::silent());
        store
            .update(|settings: &mut Settings| settings.shortcuts.tap_to_toggle = Some(CTRL_F5))
            .unwrap_or_else(|error| panic!("the settings were not written: {error:?}"));
    }
    let (platform, simulation) = simulated(None);
    let running = start(&data.0, platform, simulation);
    let toggle_shows = |label: &str| {
        let label = format!("Ctrl+{label}");
        running.surface.wait(SOON, |s| {
            s.last_tray()
                .and_then(|tray| tray.toggle)
                .is_some_and(|keys| keys.inline_label() == label)
        })
    };
    let toggle = || running.surface.last_tray().map(|tray| tray.toggle);
    assert!(
        toggle_shows("Key 0x003F"),
        "a key the layout does not name shows its code: {:?}",
        toggle()
    );
    running.simulation.name_key(KeyCode::new(0x3F), "F5");
    running.app.read_keyboard_layout();
    assert!(toggle_shows("F5"), "{:?}", toggle());
    running.simulation.name_key(KeyCode::new(0x3F), "Fünf");
    running.app.read_keyboard_layout();
    assert!(
        toggle_shows("Fünf"),
        "a layout read again replaces the names: {:?}",
        toggle()
    );
    running.app.quit();
}

#[test]
fn each_open_command_opens_its_window() {
    let (_data, running) = running("tray-open");
    let commands = [
        (
            TrayCommand::OpenShortcuts,
            Window::Main(Some(Section::Shortcuts)),
        ),
        (
            TrayCommand::OpenDictionary,
            Window::Main(Some(Section::Dictionary)),
        ),
        (TrayCommand::OpenRunLog, Window::Main(Some(Section::RunLog))),
        (TrayCommand::OpenSettings, Window::Main(None)),
        // Download… and Fix… open General, where the download and the microphone's access are.
        (
            TrayCommand::Remedy(Remedy::DownloadModel),
            Window::Main(Some(Section::General)),
        ),
        (
            TrayCommand::Remedy(Remedy::OpenMicrophone),
            Window::Main(Some(Section::General)),
        ),
    ];
    for (index, (command, _)) in commands.iter().enumerate() {
        running.app.tray(*command);
        assert!(
            running
                .surface
                .wait(SOON, |s| s.opened().len() == index + 1),
            "{command:?} opened nothing"
        );
    }
    let expected: Vec<Window> = commands.iter().map(|(_, window)| *window).collect();
    assert_eq!(running.surface.opened(), expected);
    assert_eq!(running.surface.quits(), 0);
    running.app.quit();
}

#[test]
fn quit_asks_the_ui_to_end_its_loop() {
    let (_data, running) = running("tray-quit");
    running.app.tray(TrayCommand::Quit);
    assert!(running.surface.wait(SOON, |s| s.quits() == 1));
    assert!(running.surface.opened().is_empty());
    let report = running.app.quit();
    assert!(report.app_thread_ended && report.session_ended);
}

/// Quit stops the keyboard hook before the UI is told to end its loop (ruling A32): the UI can take seconds to take
/// its windows down before `Sorello::quit` runs, and in that time a shortcut must not start a dictation with no pill
/// on screen. Keys then reach other apps, as from a stopped hook: a press is not taken and Escape passes through.
/// `Sorello::quit` stops the hook again, harmlessly, and its report is whole.
#[test]
fn quit_stops_the_keyboard_hook_before_the_windows_go() {
    let (_data, running) = running("tray-quit-hook");
    assert!(
        running
            .simulation
            .press(Trigger::HoldPressed, Instant::now()),
        "the hook takes a press while running"
    );
    assert!(
        running
            .simulation
            .press(Trigger::HoldReleased(ReleaseOrigin::KeyUp), Instant::now())
    );
    running.app.tray(TrayCommand::Quit);
    assert!(running.surface.wait(SOON, |s| s.quits() == 1));
    assert!(
        running.simulation.keyboard_stopped(),
        "the UI was told to quit before the hook stopped"
    );
    let pills = running.surface.pills().len();
    assert!(
        !running
            .simulation
            .press(Trigger::HoldPressed, Instant::now()),
        "a stopped hook took a press"
    );
    assert_eq!(
        running.simulation.escape(Instant::now()),
        None,
        "Escape was not passed through"
    );
    assert!(
        !running
            .surface
            .wait(Duration::from_millis(300), |s| s.pills().len() > pills),
        "a press after Quit changed the pill: {:?}",
        running.surface.pills()
    );
    let report = running.app.quit();
    assert!(
        report.session_ended
            && report.inserter_idle
            && report.run_log_flushed
            && report.app_thread_ended,
        "{report:?}"
    );
}

/// The remedy the tray's menu offers now, as its rows are drawn.
fn offered_remedy(surface: &Recording) -> Option<Remedy> {
    surface
        .last_tray()?
        .rows()
        .into_iter()
        .find_map(|row| match row {
            TrayRow::Command {
                command: TrayCommand::Remedy(remedy),
                enabled: true,
                ..
            } => Some(remedy),
            _ => None,
        })
}

/// The model's state as the tray last showed it.
fn tray_model(surface: &Recording) -> Option<ModelStatus> {
    surface.last_tray().map(|tray| tray.status.model)
}

/// A model lost to a recogniser's panic is stopped (ruling E27), and the tray offers Retry, which loads it again:
/// the tray shows it being prepared, then ready.
#[test]
fn a_stopped_model_offers_retry_which_prepares_it_again() {
    let test = "a_stopped_model_offers_retry_which_prepares_it_again";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("tray-retry");
    support::install_model(&data.0, &model_dir);
    let running = support::start_panicking(&data.0);
    assert!(
        running
            .surface
            .wait(PATIENCE, |s| tray_model(s) == Some(ModelStatus::Ready)),
        "the model did not become ready: {:?}",
        tray_model(&running.surface)
    );
    // A dictation whose chunk panics loses the model.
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
    let stopped = Some(ModelStatus::Failed(ModelProblem::Stopped));
    assert!(
        running.surface.wait(PATIENCE, |s| tray_model(s) == stopped),
        "the model was not stopped: {:?}",
        tray_model(&running.surface)
    );

    assert_eq!(offered_remedy(&running.surface), Some(Remedy::RetryModel));
    let shown_before = running.surface.shown().len();
    running.app.tray(TrayCommand::Remedy(Remedy::RetryModel));
    let after = |s: &Recording| -> Vec<ModelStatus> {
        s.shown()[shown_before..]
            .iter()
            .filter_map(|shown| match shown {
                support::Shown::Tray(tray) => Some(tray.status.model),
                _ => None,
            })
            .collect()
    };
    assert!(
        running.surface.wait(PATIENCE, |s| {
            let after = after(s);
            after
                .iter()
                .position(|model| *model == ModelStatus::Preparing)
                .is_some_and(|at| after[at..].contains(&ModelStatus::Ready))
        }),
        "Retry did not prepare the model again: {:?}",
        after(&running.surface)
    );
    assert!(running.surface.opened().is_empty(), "Retry opens no window");
    running.app.quit();
}

/// A damaged model is offered for download again (ruling A19), with the pin's size, and the tray's Download… opens
/// General, where the download is. Needs no real weights: an invented model, damaged.
#[test]
fn a_damaged_model_offers_download_which_opens_general() {
    let data = Scratch::new("tray-damaged");
    let model = InventedModel::new();
    model.install_damaged(&data.0);
    let (mut platform, simulation) = simulated(None);
    platform.transport = model.server().factory();
    let running = support::start_pinned(&data.0, platform, simulation, model.pin.clone());
    let damaged = Some(ModelStatus::Damaged {
        size: model.pin.size(),
    });
    assert!(
        running.surface.wait(PATIENCE, |s| tray_model(s) == damaged),
        "a damaged model is reported: {:?}",
        tray_model(&running.surface)
    );
    assert_eq!(
        offered_remedy(&running.surface),
        Some(Remedy::DownloadModel)
    );
    running.app.tray(TrayCommand::Remedy(Remedy::DownloadModel));
    assert!(running.surface.wait(SOON, |s| !s.opened().is_empty()));
    assert_eq!(
        running.surface.opened(),
        [Window::Main(Some(Section::General))]
    );
    running.app.quit();
}
