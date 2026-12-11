//! General's contract (ui.md, 4.4): what it shows for each state, and the one
//! action each control reports.

mod support;

use rune::{Key, KeyEvent, Mods};
use sorello_ui::main_window::{MainAction, Section};
use sorello_ui::screens::general::{GeneralAction, MicrophoneId, SignIn};
use sorello_ui::status::{Download, DownloadProblem, MicrophoneAccess, ModelProblem, ModelStatus};
use support::{MODEL_SIZE, click, reported, sample, settle, spoken, window};

fn general(
    change: impl FnOnce(&mut sorello_ui::main_window::MainValue),
) -> (
    rune::Runtime<sorello_ui::main_window::MainWindow>,
    std::sync::mpsc::Receiver<MainAction>,
) {
    let mut value = sample();
    change(&mut value);
    window(value, Section::General)
}

fn missing(download: Download) -> ModelStatus {
    ModelStatus::Missing {
        size: MODEL_SIZE,
        download,
    }
}

#[test]
fn a_ready_model_says_where_it_runs_and_offers_nothing() {
    let (rt, _) = general(|_| {});
    let read = spoken(&rt);
    assert!(read.contains("kea-b-0.1"));
    assert!(read.contains("On this PC, on its processor."));
    for button in [
        "general/model/retry",
        "general/model/download",
        "general/model/cancel",
    ] {
        assert!(rt.find(button).is_none(), "{button}");
    }
}

#[test]
fn each_model_state_offers_its_one_remedy() {
    let cases = [
        (
            ModelStatus::Failed(ModelProblem::CouldNotLoad),
            "general/model/retry",
            GeneralAction::RetryModel,
        ),
        (
            ModelStatus::Failed(ModelProblem::Stopped),
            "general/model/retry",
            GeneralAction::RetryModel,
        ),
        (
            ModelStatus::Damaged { size: MODEL_SIZE },
            "general/model/download",
            GeneralAction::DownloadModel,
        ),
        (
            missing(Download::NotStarted),
            "general/model/download",
            GeneralAction::DownloadModel,
        ),
        (
            missing(Download::Downloading {
                received: 62_400_000,
            }),
            "general/model/cancel",
            GeneralAction::CancelDownload,
        ),
        (
            missing(Download::Failed(DownloadProblem::Server)),
            "general/model/download",
            GeneralAction::DownloadModel,
        ),
    ];
    for (model, button, action) in cases {
        let (mut rt, actions) = general(|v| v.status.model = model);
        click(&mut rt, button);
        assert_eq!(
            reported(&actions),
            vec![MainAction::General(action)],
            "{model:?}"
        );
    }
}

#[test]
fn sizes_come_from_the_value_in_whole_megabytes() {
    let (rt, _) = general(|v| v.status.model = missing(Download::NotStarted));
    assert!(spoken(&rt).contains("Not downloaded yet. 106\u{a0}MB, from Hugging Face."));
    let (rt, _) = general(|v| {
        v.status.model = missing(Download::Downloading {
            received: 62_999_999,
        })
    });
    assert!(
        spoken(&rt).contains("62\u{a0}MB of 106\u{a0}MB"),
        "what has arrived is never rounded up"
    );
    let (rt, _) = general(|v| v.status.model = missing(Download::Failed(DownloadProblem::Disk)));
    assert!(
        spoken(&rt).contains("There isn\u{2019}t enough free space. The model needs 106\u{a0}MB.")
    );
    // Wherever the download is offered, its size is said (rulings U15, A19).
    let (rt, _) = general(|v| v.status.model = ModelStatus::Damaged { size: MODEL_SIZE });
    assert!(
        spoken(&rt)
            .contains("A speech model file is damaged. Downloading it again repairs it. 106\u{a0}MB, from Hugging Face."),
        "{}",
        spoken(&rt)
    );
}

#[test]
fn a_model_that_stopped_says_so_and_offers_to_load_it_again() {
    let (rt, _) = general(|v| v.status.model = ModelStatus::Failed(ModelProblem::Stopped));
    let read = spoken(&rt);
    assert!(
        read.contains("The speech model stopped unexpectedly. Trying again loads it."),
        "{read}"
    );
    assert!(
        read.contains("Loads the speech model again"),
        "Retry's description"
    );
    assert!(rt.find("general/model/download").is_none());
}

#[test]
fn a_blocked_microphone_offers_windows_settings() {
    let (mut rt, actions) = general(|v| v.status.microphone = MicrophoneAccess::Blocked);
    assert!(spoken(&rt).contains("Off in Windows privacy settings, so nothing can be heard."));
    click(&mut rt, "general/microphone-access/open");
    assert_eq!(
        reported(&actions),
        vec![MainAction::General(GeneralAction::OpenMicrophoneSettings)]
    );
    let (rt, _) = general(|v| v.status.microphone = MicrophoneAccess::Unknown);
    assert!(spoken(&rt).contains("Not checked yet"));
    assert!(rt.find("general/microphone-access/open").is_none());
}

#[test]
fn each_switch_reports_its_new_value() {
    let (mut rt, actions) = general(|_| {});
    click(&mut rt, "general/keep-run-log/switch");
    click(&mut rt, "general/restore-clipboard/switch");
    click(&mut rt, "general/open-at-sign-in/switch");
    assert_eq!(
        reported(&actions),
        vec![
            MainAction::General(GeneralAction::SetKeepRunLog(false)),
            MainAction::General(GeneralAction::SetRestoreClipboard(false)),
            MainAction::General(GeneralAction::SetOpenAtSignIn(false)),
        ]
    );
}

#[test]
fn a_switch_shows_the_value_until_the_app_replaces_it() {
    let (mut rt, actions) = general(|_| {});
    click(&mut rt, "general/keep-run-log/switch");
    click(&mut rt, "general/keep-run-log/switch");
    // Nothing changed the value, so both presses asked to turn it off.
    assert_eq!(
        reported(&actions),
        vec![MainAction::General(GeneralAction::SetKeepRunLog(false)); 2]
    );
    let mut value = sample();
    value.general.keep_run_log = false;
    rt.update(|w, _| {
        w.set(value);
    });
    settle(&mut rt);
    click(&mut rt, "general/keep-run-log/switch");
    assert_eq!(
        reported(&actions),
        vec![MainAction::General(GeneralAction::SetKeepRunLog(true))]
    );
}

#[test]
fn sign_in_turned_off_in_startup_apps_cannot_be_turned_on_here() {
    for state in [SignIn::OffInStartupApps, SignIn::Unavailable] {
        let (mut rt, actions) = general(|v| v.general.open_at_sign_in = state);
        rt.click("general/open-at-sign-in/switch");
        settle(&mut rt);
        assert!(reported(&actions).is_empty(), "{state:?}");
    }
    let (rt, _) = general(|v| v.general.open_at_sign_in = SignIn::OffInStartupApps);
    assert!(spoken(&rt).contains("Turned off in Windows Settings, under Startup apps."));
}

/// Ruling U17: sign-in turned off in Windows' Startup apps can be turned back on only there, so the row offers that
/// page, and only in that state.
#[test]
fn sign_in_turned_off_in_startup_apps_offers_that_page() {
    let (mut rt, actions) = general(|v| v.general.open_at_sign_in = SignIn::OffInStartupApps);
    let read = spoken(&rt);
    assert!(
        read.contains("Opens Startup apps in Windows Settings"),
        "{read}"
    );
    click(&mut rt, "general/open-at-sign-in/open");
    assert_eq!(
        reported(&actions),
        vec![MainAction::General(GeneralAction::OpenStartupApps)]
    );
    for state in [SignIn::On, SignIn::Off, SignIn::Unavailable] {
        let (rt, _) = general(|v| v.general.open_at_sign_in = state);
        assert!(
            rt.find("general/open-at-sign-in/open").is_none(),
            "{state:?}"
        );
    }
}

/// The Startup apps button is reached with Tab and pressed with Space, like every button.
#[test]
fn the_startup_apps_button_is_reached_and_pressed_from_the_keyboard() {
    let (mut rt, actions) = general(|v| v.general.open_at_sign_in = SignIn::OffInStartupApps);
    rt.update(|_, tx| tx.focus("general/microphone/menu", true));
    settle(&mut rt);
    let mut reached = false;
    for _ in 0..8 {
        press(&mut rt, Key::Tab);
        if rt.presented_focus_key() == Some("general/open-at-sign-in/open") {
            reached = true;
            break;
        }
    }
    assert!(
        reached,
        "Tab never reached the button: {:?}",
        rt.presented_focus_key()
    );
    press(&mut rt, Key::Text(" ".into()));
    assert_eq!(
        reported(&actions),
        vec![MainAction::General(GeneralAction::OpenStartupApps)]
    );
}

fn press(rt: &mut rune::Runtime<sorello_ui::main_window::MainWindow>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

#[test]
fn the_microphone_menu_lists_the_default_first_and_reports_the_choice() {
    let (mut rt, actions) = general(|_| {});
    assert!(
        spoken(&rt).contains("Microphone Array"),
        "the default's name, captioned Default"
    );
    click(&mut rt, "general/microphone/menu");
    let menu = format!("{:?}", rt.popup_menu().expect("the menu opened"));
    let default = menu
        .find("System default (Microphone Array)")
        .expect("the default first");
    let headset = menu.find("Sample Headset").expect("then each microphone");
    assert!(default < headset);
    rt.resolve_popup(Some("microphone-1")).expect("picked");
    settle(&mut rt);
    click(&mut rt, "general/microphone/menu");
    rt.resolve_popup(Some("default")).expect("picked");
    settle(&mut rt);
    click(&mut rt, "general/microphone/menu");
    rt.resolve_popup(None).expect("dismissed");
    settle(&mut rt);
    assert_eq!(
        reported(&actions),
        vec![
            MainAction::General(GeneralAction::SelectMicrophone(Some(MicrophoneId(
                "headset".into()
            )))),
            MainAction::General(GeneralAction::SelectMicrophone(None)),
        ]
    );
}

#[test]
fn a_chosen_microphone_that_went_away_shows_as_the_default() {
    let (rt, _) = general(|v| v.general.selected_microphone = Some(MicrophoneId("gone".into())));
    assert!(spoken(&rt).contains("Default"));
}
