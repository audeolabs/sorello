//! The General screen, through the app's public way in (`Sorello::main`) over the simulated platform, with real
//! stores in a scratch folder: an action in, the store changed (reopened from disk), the main window's next value
//! out. Where the simulated platform cannot show what a test needs (several microphones, launch at login in each of
//! Windows' states, a Settings page asked for, a download that stays in progress) the test puts its own part into
//! the platform, through the platform's public seam.

mod support;

use std::io;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sorello_app::Window;
use sorello_app::platform::{LoginItem, Microphones, Platform, SettingsPages};
use sorello_app::simulated::{Simulation, Target, simulated};
use sorello_core::{
    Diagnostics, InsertionContext, MicrophoneId as StoredMicrophone, ReleaseOrigin, Trigger,
};
use sorello_model::{Pin, Request, Response, Transport};
use sorello_persistence::{LogEntry, RunLogStore, Settings, SettingsStore};
use sorello_ui::main_window::{MainAction, MainValue};
use sorello_ui::screens::general::{GeneralAction, GeneralValue, Microphone, MicrophoneId, SignIn};
use sorello_ui::status::{Download, DownloadProblem, MicrophoneAccess, ModelStatus};
use sorello_win_capture::InputDevice;
use sorello_win_shell::{LoginItemChange, LoginItemProblem, LoginItemState, LoginItemWriteError};

use support::{PATIENCE, Recording, Running, Scratch};

/// Bounds a hung app thread, not a slow one.
const SOON: Duration = Duration::from_secs(10);

fn quiet() -> Diagnostics {
    Diagnostics::new(|_| {})
}

/// The app on `data` over `platform`.
fn start(data: &Scratch, platform: Platform, simulation: Simulation) -> Running {
    support::start(&data.0, platform, simulation)
}

/// The main window's value once `done` holds for it. Fails, with the last value, if it does not within [`SOON`].
fn main_value(surface: &Recording, done: impl Fn(&MainValue) -> bool) -> MainValue {
    let held = surface.wait(SOON, |shown| {
        shown.last_main().is_some_and(|main| done(&main))
    });
    let last = surface.last_main();
    assert!(
        held,
        "the main window never showed what was expected; last: {:?}",
        last.as_ref().map(|main| (&main.status, &main.general))
    );
    last.unwrap_or_else(|| unreachable!())
}

/// General's value once `done` holds for it.
fn general(surface: &Recording, done: impl Fn(&GeneralValue) -> bool) -> GeneralValue {
    main_value(surface, |main| done(&main.general)).general
}

/// The settings as they are on disk now.
fn stored(data: &Scratch) -> Settings {
    SettingsStore::open(&data.0, quiet()).0.settings().clone()
}

/// Writes `change` into the settings on disk, before the app starts.
fn store(data: &Scratch, change: impl FnOnce(&mut Settings)) {
    let (mut settings, _) = SettingsStore::open(&data.0, quiet());
    settings
        .update(change)
        .unwrap_or_else(|error| panic!("the settings were not saved: {error:?}"));
}

fn device(id: &str, endpoint_id: &str, name: &str, is_default: bool) -> InputDevice {
    InputDevice {
        id: id.to_owned(),
        endpoint_id: endpoint_id.to_owned(),
        name: name.to_owned(),
        is_default,
    }
}

/// A device list that never changes, given once when watching starts.
struct Listed(Vec<InputDevice>);

impl Microphones for Listed {
    fn watch(&mut self, mut on_list: Box<dyn FnMut(Vec<InputDevice>) + Send>) -> bool {
        on_list(self.0.clone());
        true
    }
}

/// Launch at login as Windows keeps it: the test sets what Windows says, and a change made from Sorello is read
/// back as Windows would answer it. Only an entry Sorello may change follows the switch: one the user turned off in
/// Startup apps stays off there, and one that cannot be read stays unavailable.
#[derive(Clone)]
struct WindowsLogin(Arc<Mutex<LoginItemState>>);

impl WindowsLogin {
    fn new(state: LoginItemState) -> Self {
        WindowsLogin(Arc::new(Mutex::new(state)))
    }

    /// The user changed it in Windows' own settings.
    fn set_by_user(&self, state: LoginItemState) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }
}

impl LoginItem for WindowsLogin {
    fn state(&self) -> LoginItemState {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, on: bool) -> LoginItemChange {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let written = match *state {
            LoginItemState::On | LoginItemState::Off => {
                *state = if on {
                    LoginItemState::On
                } else {
                    LoginItemState::Off
                };
                Ok(())
            }
            LoginItemState::OffInStartupApps => Ok(()),
            LoginItemState::Unavailable(_) => Err(LoginItemWriteError::Registry(5)),
        };
        LoginItemChange {
            state: *state,
            written,
        }
    }
}

/// Windows' Settings pages, recording which were asked for.
#[derive(Clone, Default)]
struct Pages(Arc<Mutex<Vec<&'static str>>>);

impl Pages {
    fn opened(&self) -> Vec<&'static str> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl SettingsPages for Pages {
    fn open_microphone_privacy(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push("microphone privacy");
        true
    }

    fn open_startup_apps(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push("startup apps");
        true
    }
}

/// A connection that never answers until it is aborted, so a download stays in progress until it is cancelled.
#[derive(Default)]
struct Silent {
    aborted: Mutex<bool>,
    changed: Condvar,
}

impl Transport for Silent {
    fn send(&self, _request: &Request) -> io::Result<Response> {
        let aborted = self.aborted.lock().unwrap_or_else(PoisonError::into_inner);
        let _aborted = self
            .changed
            .wait_while(aborted, |aborted| !*aborted)
            .unwrap_or_else(PoisonError::into_inner);
        Err(io::Error::new(io::ErrorKind::ConnectionAborted, "aborted"))
    }

    fn abort(&self) {
        *self.aborted.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }
}

/// The model's state once the engine has looked for it in an empty data folder: missing, nothing downloading.
fn not_downloaded() -> ModelStatus {
    ModelStatus::Missing {
        size: Pin::bundled().size(),
        download: Download::NotStarted,
    }
}

#[test]
fn a_new_installation_shows_the_pinned_model_the_microphone_and_the_default_switches() {
    let data = Scratch::new("general-new");
    let (platform, simulation) = simulated(None);
    let running = start(&data, platform, simulation);

    let main = main_value(&running.surface, |main| {
        !main.general.microphones.is_empty()
    });
    let value = main.general;
    assert_eq!(value.model_name, Pin::bundled().model());
    assert_eq!(
        value.model_name, "kea-b-0.1",
        "the pin's own name (ruling M1)"
    );
    assert_eq!(
        value.microphones,
        [Microphone {
            id: MicrophoneId("simulated-microphone".to_owned()),
            name: "Simulated Microphone".to_owned(),
            is_default: true,
        }]
    );
    assert_eq!(value.selected_microphone, None, "the system's default");
    assert_eq!(value.open_at_sign_in, SignIn::Off);
    assert!(
        value.restore_clipboard,
        "a new installation restores the clipboard"
    );
    assert!(value.keep_run_log, "a new installation keeps a Run Log");
    // Nothing has opened the microphone yet, so whether Windows allows it is not known (ruling A2).
    assert_eq!(main.status.microphone, MicrophoneAccess::Unknown);
    running.app.quit();
}

#[test]
fn the_microphones_are_shown_in_the_order_the_platform_gives_with_their_names() {
    let data = Scratch::new("general-microphones");
    let (mut platform, simulation) = simulated(None);
    // Deliberately not the picker's order: the screen keeps the order it is given and sorts nothing itself.
    platform.microphones = Box::new(Listed(vec![
        device(
            "stable-usb",
            "{0.0.1.00000000}.{usb}",
            "Desk Microphone",
            false,
        ),
        device("stable-array", "stable-array", "Microphone Array", true),
        device("stable-unnamed", "stable-unnamed", "", false),
    ]));
    let running = start(&data, platform, simulation);

    let value = general(&running.surface, |general| general.microphones.len() == 3);
    let shown: Vec<(&str, &str, bool)> = value
        .microphones
        .iter()
        .map(|m| (m.id.0.as_str(), m.name.as_str(), m.is_default))
        .collect();
    assert_eq!(
        shown,
        [
            ("stable-usb", "Desk Microphone", false),
            ("stable-array", "Microphone Array", true),
            ("stable-unnamed", "", false),
        ],
        "each microphone by the identifier Sorello stores, with Windows' name (empty when it gave none)"
    );
    running.app.quit();
}

#[test]
fn choosing_a_microphone_stores_it_and_shows_it_chosen_and_the_default_can_be_chosen_again() {
    let data = Scratch::new("general-choose");
    let (mut platform, simulation) = simulated(None);
    platform.microphones = Box::new(Listed(vec![
        device("stable-array", "stable-array", "Microphone Array", true),
        device(
            "stable-usb",
            "{0.0.1.00000000}.{usb}",
            "Desk Microphone",
            false,
        ),
    ]));
    let running = start(&data, platform, simulation);
    general(&running.surface, |general| general.microphones.len() == 2);

    let usb = MicrophoneId("stable-usb".to_owned());
    running
        .app
        .main(MainAction::General(GeneralAction::SelectMicrophone(Some(
            usb.clone(),
        ))));
    let value = general(&running.surface, |general| {
        general.selected_microphone.is_some()
    });
    assert_eq!(value.selected_microphone, Some(usb));
    assert_eq!(
        stored(&data).microphone,
        Some(StoredMicrophone::new("stable-usb".to_owned()))
    );

    running
        .app
        .main(MainAction::General(GeneralAction::SelectMicrophone(None)));
    let value = general(&running.surface, |general| {
        general.selected_microphone.is_none()
    });
    assert_eq!(value.selected_microphone, None);
    assert_eq!(
        stored(&data).microphone,
        None,
        "the system's default is stored as no choice"
    );
    running.app.quit();
}

/// A choice stored before the device had a stable ID (Windows 11 before 24H2) names it by its endpoint ID; the
/// screen shows that device chosen, by the identifier the list gives out, and the choice is stored
/// again by that identifier, so it survives the next driver update.
#[test]
fn a_choice_stored_by_its_endpoint_id_shows_its_device_chosen() {
    let data = Scratch::new("general-endpoint-id");
    store(&data, |settings| {
        settings.microphone = Some(StoredMicrophone::new("{0.0.1.00000000}.{usb}".to_owned()));
    });
    let (mut platform, simulation) = simulated(None);
    platform.microphones = Box::new(Listed(vec![
        device("stable-array", "stable-array", "Microphone Array", true),
        device(
            "stable-usb",
            "{0.0.1.00000000}.{usb}",
            "Desk Microphone",
            false,
        ),
    ]));
    let running = start(&data, platform, simulation);

    let value = general(&running.surface, |general| general.microphones.len() == 2);
    assert_eq!(
        value.selected_microphone,
        Some(MicrophoneId("stable-usb".to_owned()))
    );
    // The list's arrival stored the upgrade before the screen showing the list was drawn.
    assert_eq!(
        stored(&data).microphone,
        Some(StoredMicrophone::new("stable-usb".to_owned())),
        "the choice is still stored by its endpoint ID"
    );
    running.app.quit();
}

/// A chosen microphone that is unplugged stays chosen: the screen passes the stored choice on, and the picker
/// shows the system's default for a choice it does not list (sorello-ui's `GeneralValue`), which is also what a
/// capture opens then (`sorello_win_capture::open_plan`). Plugged back in, it is shown chosen again.
#[test]
fn a_chosen_microphone_that_is_not_listed_stays_chosen() {
    let data = Scratch::new("general-unlisted");
    store(&data, |settings| {
        settings.microphone = Some(StoredMicrophone::new("stable-headset".to_owned()));
    });
    let (mut platform, simulation) = simulated(None);
    platform.microphones = Box::new(Listed(vec![device(
        "stable-array",
        "stable-array",
        "Microphone Array",
        true,
    )]));
    let running = start(&data, platform, simulation);

    let value = general(&running.surface, |general| general.microphones.len() == 1);
    assert_eq!(
        value.selected_microphone,
        Some(MicrophoneId("stable-headset".to_owned()))
    );
    assert_eq!(
        stored(&data).microphone,
        Some(StoredMicrophone::new("stable-headset".to_owned())),
        "nothing replaced the choice"
    );
    running.app.quit();
}

#[test]
fn the_clipboard_and_run_log_switches_are_stored_and_shown() {
    let data = Scratch::new("general-switches");
    let (platform, simulation) = simulated(None);
    let running = start(&data, platform, simulation);
    general(&running.surface, |general| {
        general.restore_clipboard && general.keep_run_log
    });

    running
        .app
        .main(MainAction::General(GeneralAction::SetRestoreClipboard(
            false,
        )));
    let value = general(&running.surface, |general| !general.restore_clipboard);
    assert!(value.keep_run_log, "only the clipboard switch changed");
    let on_disk = stored(&data);
    assert!(!on_disk.restore_clipboard && on_disk.keep_run_log);

    running
        .app
        .main(MainAction::General(GeneralAction::SetKeepRunLog(false)));
    let value = general(&running.surface, |general| !general.keep_run_log);
    assert!(!value.restore_clipboard);
    let on_disk = stored(&data);
    assert!(!on_disk.restore_clipboard && !on_disk.keep_run_log);

    running
        .app
        .main(MainAction::General(GeneralAction::SetRestoreClipboard(
            true,
        )));
    running
        .app
        .main(MainAction::General(GeneralAction::SetKeepRunLog(true)));
    general(&running.surface, |general| {
        general.restore_clipboard && general.keep_run_log
    });
    let on_disk = stored(&data);
    assert!(on_disk.restore_clipboard && on_disk.keep_run_log);
    running.app.quit();
}

#[test]
fn open_at_sign_in_shows_what_windows_reports_back() {
    let data = Scratch::new("general-sign-in");
    let login = WindowsLogin::new(LoginItemState::Off);
    let (mut platform, simulation) = simulated(None);
    platform.login = Box::new(login.clone());
    let running = start(&data, platform, simulation);
    general(&running.surface, |general| {
        general.open_at_sign_in == SignIn::Off
    });

    running
        .app
        .main(MainAction::General(GeneralAction::SetOpenAtSignIn(true)));
    general(&running.surface, |general| {
        general.open_at_sign_in == SignIn::On
    });
    assert_eq!(login.state(), LoginItemState::On, "Windows was asked");

    running
        .app
        .main(MainAction::General(GeneralAction::SetOpenAtSignIn(false)));
    general(&running.surface, |general| {
        general.open_at_sign_in == SignIn::Off
    });
    assert_eq!(login.state(), LoginItemState::Off);
    running.app.quit();
}

/// Turned off in Windows' Startup apps, the entry is shown that way when a window comes forward, and asking for it
/// on from Sorello still shows what Windows says, not the switch's wish (rulings U17, U18).
#[test]
fn open_at_sign_in_turned_off_in_startup_apps_is_shown_so_even_when_asked_on() {
    let data = Scratch::new("general-startup-apps");
    let login = WindowsLogin::new(LoginItemState::On);
    let (mut platform, simulation) = simulated(None);
    platform.login = Box::new(login.clone());
    let running = start(&data, platform, simulation);
    general(&running.surface, |general| {
        general.open_at_sign_in == SignIn::On
    });

    login.set_by_user(LoginItemState::OffInStartupApps);
    running.app.window_shown(Window::Main(None), 0);
    general(&running.surface, |general| {
        general.open_at_sign_in == SignIn::OffInStartupApps
    });

    let before = running.surface.shown().len();
    running
        .app
        .main(MainAction::General(GeneralAction::SetOpenAtSignIn(true)));
    // A later action, handled after it in order: once its change shows, the first has been handled too.
    running
        .app
        .main(MainAction::General(GeneralAction::SelectMicrophone(Some(
            MicrophoneId("simulated-microphone".to_owned()),
        ))));
    let value = general(&running.surface, |general| {
        general.selected_microphone.is_some()
    });
    assert_eq!(value.open_at_sign_in, SignIn::OffInStartupApps);
    let shown_on = running.surface.shown()[before..].iter().any(|shown| {
        matches!(shown, support::Shown::Main(main) if main.general.open_at_sign_in == SignIn::On)
    });
    assert!(!shown_on, "the switch's wish was shown");
    running.app.quit();
}

/// An entry Windows can no longer read is shown unavailable when a window comes forward, and asking for it on
/// changes nothing.
#[test]
fn open_at_sign_in_that_windows_cannot_read_is_unavailable() {
    let data = Scratch::new("general-sign-in-unavailable");
    let login = WindowsLogin::new(LoginItemState::On);
    let (mut platform, simulation) = simulated(None);
    platform.login = Box::new(login.clone());
    let running = start(&data, platform, simulation);
    general(&running.surface, |general| {
        general.open_at_sign_in == SignIn::On
    });

    login.set_by_user(LoginItemState::Unavailable(
        LoginItemProblem::RegistryUnreadable,
    ));
    running.app.window_shown(Window::Main(None), 0);
    general(&running.surface, |general| {
        general.open_at_sign_in == SignIn::Unavailable
    });
    running
        .app
        .main(MainAction::General(GeneralAction::SetOpenAtSignIn(true)));
    running
        .app
        .main(MainAction::General(GeneralAction::SetRestoreClipboard(
            false,
        )));
    let value = general(&running.surface, |general| !general.restore_clipboard);
    assert_eq!(value.open_at_sign_in, SignIn::Unavailable);
    running.app.quit();
}

#[test]
fn the_microphone_privacy_button_opens_windows_microphone_settings() {
    let data = Scratch::new("general-privacy");
    let pages = Pages::default();
    let (mut platform, simulation) = simulated(None);
    platform.pages = Box::new(pages.clone());
    let running = start(&data, platform, simulation);

    running
        .app
        .main(MainAction::General(GeneralAction::OpenMicrophoneSettings));
    assert!(
        running.surface.wait(SOON, |_| !pages.opened().is_empty()),
        "no page was opened"
    );
    assert_eq!(pages.opened(), ["microphone privacy"]);
    assert!(
        running.surface.opened().is_empty(),
        "no window of the app opens"
    );
    running.app.quit();
}

/// Ruling U17: the Startup apps button opens Windows' Startup apps page, and no window of the app.
#[test]
fn the_startup_apps_button_opens_windows_startup_apps() {
    let data = Scratch::new("general-startup-apps-page");
    let pages = Pages::default();
    let (mut platform, simulation) = simulated(None);
    platform.pages = Box::new(pages.clone());
    let running = start(&data, platform, simulation);

    running
        .app
        .main(MainAction::General(GeneralAction::OpenStartupApps));
    assert!(
        running.surface.wait(SOON, |_| !pages.opened().is_empty()),
        "no page was opened"
    );
    assert_eq!(pages.opened(), ["startup apps"]);
    assert!(
        running.surface.opened().is_empty(),
        "no window of the app opens"
    );
    running.app.quit();
}

/// Without a model folder the simulated platform serves nothing, so a download fails as a connection problem.
#[test]
fn download_starts_the_models_download() {
    let data = Scratch::new("general-download");
    let (platform, simulation) = simulated(None);
    let running = start(&data, platform, simulation);
    main_value(&running.surface, |main| {
        main.status.model == not_downloaded()
    });

    running
        .app
        .main(MainAction::General(GeneralAction::DownloadModel));
    let failed = ModelStatus::Missing {
        size: Pin::bundled().size(),
        download: Download::Failed(DownloadProblem::Connection),
    };
    main_value(&running.surface, |main| main.status.model == failed);
    running.app.quit();
}

#[test]
fn cancel_stops_a_download_in_progress() {
    let data = Scratch::new("general-cancel");
    let (mut platform, simulation) = simulated(None);
    platform.transport = Box::new(|| Ok(Box::new(Silent::default()) as Box<dyn Transport>));
    let running = start(&data, platform, simulation);
    main_value(&running.surface, |main| {
        main.status.model == not_downloaded()
    });

    running
        .app
        .main(MainAction::General(GeneralAction::DownloadModel));
    main_value(&running.surface, |main| {
        matches!(
            main.status.model,
            ModelStatus::Missing {
                download: Download::Downloading { .. },
                ..
            }
        )
    });

    running
        .app
        .main(MainAction::General(GeneralAction::CancelDownload));
    main_value(&running.surface, |main| {
        main.status.model == not_downloaded()
    });
    running.app.quit();
}

/// Retry loads the model again: a damaged model reports `Damaged`, and Retry shows it being prepared again, after
/// which the download is offered. Needs the model (`SORELLO_MODEL_DIR`); skipped loudly without it.
#[test]
fn retry_loads_the_model_again() {
    let Some((model_dir, _)) = support::model_and_golden("retry_loads_the_model_again") else {
        return;
    };
    let data = Scratch::new("general-retry");
    support::install_model(&data.0, &model_dir);
    let export = data
        .0
        .join(sorello_app::MODELS_FOLDER)
        .join(Pin::bundled().identity())
        .join("export.safetensors");
    let mut bytes = std::fs::read(&export).unwrap_or_else(|error| panic!("{error}"));
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    std::fs::write(&export, bytes).unwrap_or_else(|error| panic!("{error}"));

    let (platform, simulation) = simulated(None);
    let running = start(&data, platform, simulation);
    let damaged = ModelStatus::Damaged {
        size: Pin::bundled().size(),
    };
    assert!(
        running
            .surface
            .wait(PATIENCE, |s| s.last_status().map(|s| s.model)
                == Some(damaged)),
        "a damaged model is reported: {:?}",
        running.surface.last_status()
    );

    let shown_before = running.surface.shown().len();
    running
        .app
        .main(MainAction::General(GeneralAction::RetryModel));
    let prepared_again = |s: &Recording| {
        s.shown()[shown_before..].iter().any(|shown| {
            matches!(shown, support::Shown::Main(main) if main.status.model == ModelStatus::Preparing)
        })
    };
    assert!(
        running.surface.wait(PATIENCE, prepared_again),
        "Retry prepared nothing"
    );
    // The store let go of the copy it found damaged, so the second load finds no model and the download is
    // offered (the composition contract, "Readiness").
    assert!(
        running
            .surface
            .wait(PATIENCE, |s| s.last_status().map(|s| s.model)
                == Some(not_downloaded())),
        "the damaged copy is gone and the download offered: {:?}",
        running.surface.last_status()
    );
    running.app.quit();
}

/// The Run Log's entries on disk, once its writer has read them.
fn run_log_on_disk(data: &Scratch) -> Vec<LogEntry> {
    let log = RunLogStore::open(&data.0, true, quiet());
    let (sender, lists) = mpsc::channel();
    log.subscribe(move |entries| {
        let _ = sender.send(entries.to_vec());
    });
    lists
        .recv_timeout(SOON)
        .unwrap_or_else(|error| panic!("the Run Log did not list its entries: {error}"))
}

/// One Hold to Talk dictation of `samples`, waited for until the `count`th paste.
fn dictate(running: &Running, samples: &[f32], count: usize) {
    running.simulation.speak(samples.to_vec());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    assert!(
        running.simulation.wait_heard(SOON),
        "the microphone did not deliver the clip"
    );
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(samples)
    ));
    assert!(
        running.simulation.wait_pasted(count, PATIENCE),
        "dictation {count} was not pasted"
    );
}

/// Turning the Run Log off stops the next dictation being recorded, and keeps what was recorded before. Needs the
/// model and the golden clips (`SORELLO_MODEL_DIR`, `SORELLO_GOLDEN_DIR`); skipped loudly without them.
#[test]
fn turning_the_run_log_off_stops_recording_dictations() {
    let Some((model_dir, golden)) =
        support::model_and_golden("turning_the_run_log_off_stops_recording_dictations")
    else {
        return;
    };
    let data = Scratch::new("general-keeping");
    support::install_model(&data.0, &model_dir);
    let (platform, simulation) = simulated(None);
    simulation.set_target(Target {
        app: None,
        context: InsertionContext::default(),
        elevated: false,
    });
    let running = start(&data, platform, simulation);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready)
    );
    let samples = support::clip(&golden, "short");

    dictate(&running, &samples, 1);
    running
        .app
        .main(MainAction::General(GeneralAction::SetKeepRunLog(false)));
    general(&running.surface, |general| !general.keep_run_log);
    dictate(&running, &samples, 2);
    let report = running.app.quit();
    assert!(report.session_ended && report.run_log_flushed);

    assert_eq!(
        run_log_on_disk(&data).len(),
        1,
        "the dictation before the switch was recorded, the one after it was not"
    );
}

/// The access row follows what the session learned (ruling A2): unknown at launch, blocked once Windows refuses a
/// capture. Needs the model, since a dictation starts only with one; skipped loudly without it.
#[test]
fn the_microphone_access_row_shows_blocked_once_windows_refuses_a_capture() {
    let Some((model_dir, _)) = support::model_and_golden(
        "the_microphone_access_row_shows_blocked_once_windows_refuses_a_capture",
    ) else {
        return;
    };
    let data = Scratch::new("general-blocked");
    support::install_model(&data.0, &model_dir);
    let (platform, simulation) = simulated(None);
    simulation.set_microphone(sorello_app::simulated::MicrophoneAccess::Denied);
    let running = start(&data, platform, simulation);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready)
    );
    assert_eq!(
        running
            .surface
            .last_status()
            .map(|status| status.microphone),
        Some(MicrophoneAccess::Unknown)
    );

    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    main_value(&running.surface, |main| {
        main.status.microphone == MicrophoneAccess::Blocked
    });
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + Duration::from_millis(500)
    ));
    running.app.quit();
}
