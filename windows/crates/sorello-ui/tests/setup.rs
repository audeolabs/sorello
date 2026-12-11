//! Setup's contract (ui.md, 5): which steps a setup has and in what order,
//! what each step shows for each state, the one action each control reports, the primary button's Enter, and the
//! test field that takes the dictation.

mod support;

use std::sync::mpsc::{Receiver, channel};

use rune::{Env, Key, KeyEvent, Mods, Runtime};
use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};
use sorello_ui::screens::shortcuts::Recorder;
use sorello_ui::setup::{
    self, SetupAction, SetupStep, SetupSteps, SetupValue, SetupWindow, WINDOW_SIZE,
};
use sorello_ui::status::{
    AppStatus, Download, DownloadProblem, MicrophoneAccess, ModelProblem, ModelStatus,
};
use support::{MODEL_SIZE, click, settle, spoken};

fn default_hold() -> KeyCombo {
    KeyCombo::new(
        vec![
            Modifier {
                name: ModifierName::Ctrl,
                side: Some(Side::Left),
            },
            Modifier {
                name: ModifierName::Win,
                side: Some(Side::Left),
            },
        ],
        None,
    )
    .expect("not empty")
}

/// A setup opened with the model missing: welcome, model, shortcut, test; everything else ready.
fn sample() -> SetupValue {
    SetupValue {
        app_name: "Sorello".into(),
        steps: SetupSteps {
            model: true,
            microphone: false,
        },
        step: SetupStep::Welcome,
        status: AppStatus::READY,
        hold: Recorder::Idle {
            keys: Some(default_hold()),
            refusal: None,
        },
        default_hold: default_hold(),
        test_text: String::new(),
    }
}

fn open(value: SetupValue) -> (Runtime<SetupWindow>, Receiver<SetupAction>) {
    let (sender, actions) = channel();
    let mut rt = Runtime::new(
        SetupWindow::new(value, sender),
        setup::view,
        WINDOW_SIZE,
        Env::new(true, 2.0),
    );
    rt.frame(0.0);
    settle(&mut rt);
    (rt, actions)
}

fn at(
    step: SetupStep,
    change: impl FnOnce(&mut SetupValue),
) -> (Runtime<SetupWindow>, Receiver<SetupAction>) {
    let mut value = sample();
    value.step = step;
    change(&mut value);
    open(value)
}

fn reported(actions: &Receiver<SetupAction>) -> Vec<SetupAction> {
    actions.try_iter().collect()
}

fn missing(download: Download) -> ModelStatus {
    ModelStatus::Missing {
        size: MODEL_SIZE,
        download,
    }
}

fn enter() -> KeyEvent {
    KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    }
}

fn press_enter(rt: &mut Runtime<SetupWindow>) -> bool {
    let mut taken = false;
    rt.update(|w, tx| taken = setup::on_key(w, &enter(), tx));
    settle(rt);
    taken
}

fn replace(rt: &mut Runtime<SetupWindow>, value: SetupValue) -> bool {
    let mut changed = false;
    rt.update(|w, tx| changed = w.set(value, tx));
    settle(rt);
    changed
}

// Which steps, in what order.

#[test]
fn a_setup_has_welcome_shortcut_and_test_and_the_optional_steps_it_opened_with() {
    let none = SetupSteps {
        model: false,
        microphone: false,
    };
    let both = SetupSteps {
        model: true,
        microphone: true,
    };
    assert_eq!(
        none.list(SetupStep::Welcome),
        vec![SetupStep::Welcome, SetupStep::Shortcut, SetupStep::Test]
    );
    assert_eq!(both.list(SetupStep::Welcome), SetupStep::ALL.to_vec());
    assert_eq!(
        none.list(SetupStep::Model),
        vec![
            SetupStep::Welcome,
            SetupStep::Model,
            SetupStep::Shortcut,
            SetupStep::Test
        ],
        "a step brought forward joins the list in its place"
    );
}

#[test]
fn next_and_previous_move_through_the_setups_own_steps() {
    let model_only = SetupSteps {
        model: true,
        microphone: false,
    };
    assert_eq!(model_only.next(SetupStep::Welcome), Some(SetupStep::Model));
    assert_eq!(model_only.next(SetupStep::Model), Some(SetupStep::Shortcut));
    assert_eq!(model_only.next(SetupStep::Test), None);
    assert_eq!(
        model_only.previous(SetupStep::Shortcut),
        Some(SetupStep::Model)
    );
    assert_eq!(model_only.previous(SetupStep::Welcome), None);
}

#[test]
fn the_pips_say_where_setup_is() {
    let (rt, _) = at(SetupStep::Model, |_| {});
    assert!(spoken(&rt).contains("Step 2 of 4"), "{}", spoken(&rt));
    let (rt, _) = at(SetupStep::Test, |v| {
        v.steps = SetupSteps {
            model: false,
            microphone: false,
        }
    });
    assert!(spoken(&rt).contains("Step 3 of 3"));
}

// The chrome.

#[test]
fn the_welcome_names_the_app_and_its_promises_and_gets_started() {
    let (mut rt, actions) = open(sample());
    let read = spoken(&rt);
    for words in [
        "Sorello",
        "On this PC",
        "Nothing sent",
        "Kept only here",
        "Get Started",
    ] {
        assert!(read.contains(words), "{words}");
    }
    assert!(
        rt.find("setup/back").is_none(),
        "nothing before the welcome"
    );
    assert!(rt.find("setup/secondary").is_none());
    click(&mut rt, "setup/primary");
    assert_eq!(reported(&actions), vec![SetupAction::Next]);
}

#[test]
fn every_later_step_goes_back() {
    for step in [SetupStep::Model, SetupStep::Shortcut, SetupStep::Test] {
        let (mut rt, actions) = at(step, |_| {});
        click(&mut rt, "setup/back");
        assert_eq!(reported(&actions), vec![SetupAction::Back], "{step:?}");
    }
}

#[test]
fn the_primary_button_answers_enter_except_on_the_test() {
    let cases = [
        (SetupStep::Welcome, AppStatus::READY, SetupAction::Next),
        (
            SetupStep::Model,
            AppStatus {
                model: missing(Download::NotStarted),
                ..AppStatus::READY
            },
            SetupAction::Download,
        ),
        (
            SetupStep::Microphone,
            AppStatus {
                microphone: MicrophoneAccess::Blocked,
                ..AppStatus::READY
            },
            SetupAction::OpenMicrophoneSettings,
        ),
        (SetupStep::Shortcut, AppStatus::READY, SetupAction::Next),
    ];
    for (step, status, action) in cases {
        let (mut rt, actions) = at(step, |v| {
            v.status = status;
            v.steps.microphone = true;
        });
        assert!(press_enter(&mut rt), "{step:?}");
        assert_eq!(reported(&actions), vec![action], "{step:?}");
    }
    // A dictation ending in "press enter" posts Return into the test field; it must not close setup.
    let (mut rt, actions) = at(SetupStep::Test, |_| {});
    assert!(!press_enter(&mut rt));
    assert!(reported(&actions).is_empty());
}

#[test]
fn enter_does_not_leave_the_shortcut_step_while_it_records() {
    let (mut rt, actions) = at(SetupStep::Shortcut, |v| v.hold = Recorder::Listening);
    assert!(!press_enter(&mut rt));
    assert!(reported(&actions).is_empty());
}

// The model's step.

#[test]
fn the_model_step_states_the_size_from_the_value_and_offers_the_download() {
    let (mut rt, actions) = at(SetupStep::Model, |v| {
        v.status.model = missing(Download::NotStarted)
    });
    let read = spoken(&rt);
    assert!(
        read.contains("A one-time download of 106\u{a0}MB. Nothing you say leaves this PC."),
        "{read}"
    );
    assert!(read.contains("Download") && read.contains("Not Now"));
    click(&mut rt, "setup/primary");
    click(&mut rt, "setup/secondary");
    assert_eq!(
        reported(&actions),
        vec![SetupAction::Download, SetupAction::Next]
    );
}

#[test]
fn a_running_download_shows_what_has_arrived_and_the_way_on_is_continue() {
    let (mut rt, actions) = at(SetupStep::Model, |v| {
        v.status.model = missing(Download::Downloading {
            received: 62_999_999,
        })
    });
    let read = spoken(&rt);
    assert!(read.contains("Downloading the speech model"));
    assert!(
        read.contains("62\u{a0}MB of 106\u{a0}MB"),
        "never rounded up: {read}"
    );
    assert!(read.contains("Continue"));
    assert!(rt.find("setup/secondary").is_none());
    click(&mut rt, "setup/primary");
    assert_eq!(reported(&actions), vec![SetupAction::Next]);
}

#[test]
fn a_failed_download_says_why_and_tries_again() {
    let reasons = [
        (
            DownloadProblem::Connection,
            "The connection dropped. Try again when you\u{2019}re online.",
        ),
        (
            DownloadProblem::Server,
            "Hugging Face didn\u{2019}t provide the model. Try again later.",
        ),
        (
            DownloadProblem::Check,
            "The download didn\u{2019}t pass its check. Try again.",
        ),
        (
            DownloadProblem::Disk,
            "There isn\u{2019}t enough free space. The model needs 106\u{a0}MB.",
        ),
    ];
    for (problem, words) in reasons {
        let (mut rt, actions) = at(SetupStep::Model, |v| {
            v.status.model = missing(Download::Failed(problem))
        });
        let read = spoken(&rt);
        assert!(read.contains(words), "{problem:?}: {read}");
        assert!(read.contains("Try Again"));
        click(&mut rt, "setup/primary");
        click(&mut rt, "setup/secondary");
        assert_eq!(
            reported(&actions),
            vec![SetupAction::Download, SetupAction::Next],
            "{problem:?}"
        );
    }
}

/// Ruling A31: only a model that is ready, or loading, is drawn as done with Continue.
#[test]
fn a_model_on_the_pc_is_done() {
    for model in [ModelStatus::Ready, ModelStatus::Preparing] {
        let (mut rt, actions) = at(SetupStep::Model, |v| v.status.model = model);
        let read = spoken(&rt);
        assert!(
            read.contains("The speech model is on this PC."),
            "{model:?}"
        );
        assert!(read.contains("Continue"));
        click(&mut rt, "setup/primary");
        assert_eq!(reported(&actions), vec![SetupAction::Next], "{model:?}");
    }
}

/// Ruling A31: a model that could not load, or that stopped, is not done. The step says why and offers its remedy,
/// Retry (which Enter presses), or Not Now.
#[test]
fn a_model_that_could_not_load_or_stopped_says_why_and_offers_retry() {
    let cases = [
        (
            ModelProblem::CouldNotLoad,
            "The speech model couldn\u{2019}t be loaded. Trying again usually works.",
        ),
        (
            ModelProblem::Stopped,
            "The speech model stopped unexpectedly. Trying again loads it.",
        ),
    ];
    for (problem, words) in cases {
        let (mut rt, actions) = at(SetupStep::Model, |v| {
            v.status.model = ModelStatus::Failed(problem)
        });
        let read = spoken(&rt);
        assert!(read.contains(words), "{problem:?}: {read}");
        assert!(
            read.contains("Retry") && read.contains("Not Now"),
            "{problem:?}: {read}"
        );
        assert!(
            !read.contains("The speech model is on this PC."),
            "{problem:?}: {read}"
        );
        assert!(!read.contains("Continue"), "{problem:?}: {read}");
        click(&mut rt, "setup/primary");
        click(&mut rt, "setup/secondary");
        assert!(press_enter(&mut rt), "{problem:?}");
        assert_eq!(
            reported(&actions),
            vec![
                SetupAction::RetryModel,
                SetupAction::Next,
                SetupAction::RetryModel
            ],
            "{problem:?}"
        );
    }
}

/// Ruling A19: a damaged copy is not done. The step says the download's size, says what is wrong, and offers the
/// download, or Not Now.
#[test]
fn a_damaged_model_is_not_done_and_offers_its_download_with_the_size() {
    let (mut rt, actions) = at(SetupStep::Model, |v| {
        v.status.model = ModelStatus::Damaged { size: MODEL_SIZE }
    });
    let read = spoken(&rt);
    assert!(
        read.contains("A one-time download of 106\u{a0}MB. Nothing you say leaves this PC."),
        "{read}"
    );
    assert!(
        read.contains("A speech model file is damaged. Downloading it again repairs it."),
        "{read}"
    );
    assert!(!read.contains("The speech model is on this PC."), "{read}");
    assert!(!read.contains("Continue"), "{read}");
    click(&mut rt, "setup/primary");
    click(&mut rt, "setup/secondary");
    assert_eq!(
        reported(&actions),
        vec![SetupAction::Download, SetupAction::Next]
    );
}

// The microphone's step (ruling W1: there only while Windows blocks it).

#[test]
fn a_blocked_microphone_opens_windows_settings_or_waits() {
    let (mut rt, actions) = at(SetupStep::Microphone, |v| {
        v.steps.microphone = true;
        v.status.microphone = MicrophoneAccess::Blocked;
    });
    let read = spoken(&rt);
    assert!(read.contains("Allow the microphone"));
    assert!(read.contains(
        "It listens only while you hold the shortcut, and the sound never leaves this PC."
    ));
    assert!(read.contains("Off in Windows privacy settings, so nothing can be heard."));
    assert!(read.contains("Not allowed"));
    assert!(read.contains("Open Settings") && read.contains("Not Now"));
    click(&mut rt, "setup/primary");
    click(&mut rt, "setup/secondary");
    assert_eq!(
        reported(&actions),
        vec![SetupAction::OpenMicrophoneSettings, SetupAction::Next]
    );
}

#[test]
fn a_microphone_no_longer_blocked_continues() {
    for (access, words) in [
        (MicrophoneAccess::Allowed, "Allowed"),
        (MicrophoneAccess::Unknown, "Not checked yet"),
    ] {
        let (mut rt, actions) = at(SetupStep::Microphone, |v| {
            v.steps.microphone = true;
            v.status.microphone = access;
        });
        let read = spoken(&rt);
        assert!(read.contains(words), "{access:?}");
        assert!(
            !read.contains("Off in Windows privacy settings"),
            "{access:?}"
        );
        assert!(rt.find("setup/secondary").is_none(), "{access:?}");
        click(&mut rt, "setup/primary");
        assert_eq!(reported(&actions), vec![SetupAction::Next], "{access:?}");
    }
}

// The shortcut's step.

#[test]
fn the_shortcut_step_shows_hold_to_talk_and_records_it() {
    let (mut rt, actions) = at(SetupStep::Shortcut, |_| {});
    let read = spoken(&rt);
    assert!(read.contains("Choose your shortcut"));
    assert!(read.contains(
        "Hold it to talk and let go to paste. Tap it twice to talk hands-free, and once more to finish."
    ));
    assert!(
        !read.contains("fn "),
        "the Mac's fn sentence is not on Windows"
    );
    assert!(read.contains("Left Windows Left Control"), "{read}");
    assert!(
        rt.find("setup/hold/clear").is_none(),
        "no way back to the default while it is the default"
    );
    click(&mut rt, "setup/hold/well");
    assert_eq!(reported(&actions), vec![SetupAction::RecordShortcut]);
}

#[test]
fn a_recording_shortcut_is_cancelled_by_its_well() {
    let (mut rt, actions) = at(SetupStep::Shortcut, |v| v.hold = Recorder::Listening);
    click(&mut rt, "setup/hold/well");
    assert_eq!(reported(&actions), vec![SetupAction::CancelRecording]);
}

#[test]
fn another_shortcut_can_be_put_back_to_the_default() {
    let other = KeyCombo::new(
        vec![
            Modifier {
                name: ModifierName::Ctrl,
                side: None,
            },
            Modifier {
                name: ModifierName::Alt,
                side: None,
            },
        ],
        Some(KeyName {
            label: "Space".into(),
            spoken: "Space".into(),
        }),
    );
    let (mut rt, actions) = at(SetupStep::Shortcut, |v| {
        v.hold = Recorder::Idle {
            keys: other,
            refusal: None,
        }
    });
    assert!(spoken(&rt).contains("Use Left Win+Left Ctrl for Hold to Talk"));
    click(&mut rt, "setup/hold/clear");
    assert_eq!(reported(&actions), vec![SetupAction::ResetShortcut]);
}

#[test]
fn leaving_the_shortcut_step_while_it_records_cancels_the_recording() {
    let (mut rt, actions) = at(SetupStep::Shortcut, |v| v.hold = Recorder::Listening);
    let mut next = sample();
    next.step = SetupStep::Test;
    next.hold = Recorder::Listening;
    assert!(replace(&mut rt, next));
    assert_eq!(reported(&actions), vec![SetupAction::CancelRecording]);
}

// The test's step.

#[test]
fn the_test_names_the_shortcut_and_takes_the_dictation_in_its_focused_field() {
    let (mut rt, actions) = at(SetupStep::Test, |_| {});
    let read = spoken(&rt);
    assert!(read.contains("Try it"));
    assert!(
        read.contains("Hold Left Win+Left Ctrl and say something. Your words appear here."),
        "{read}"
    );
    assert!(read.contains("Test field"));
    // The dictation arrives by the ordinary paste, into whatever has focus: the field took it as the step appeared.
    rt.paste("Sphinx of black quartz, judge my vow.");
    settle(&mut rt);
    assert_eq!(
        reported(&actions),
        vec![SetupAction::EditTestText(
            "Sphinx of black quartz, judge my vow.".into()
        )]
    );
}

#[test]
fn done_finishes() {
    let (mut rt, actions) = at(SetupStep::Test, |_| {});
    assert!(spoken(&rt).contains("Done"));
    click(&mut rt, "setup/primary");
    assert_eq!(reported(&actions), vec![SetupAction::Finish]);
}

#[test]
fn the_test_says_what_it_waits_for() {
    let cases = [
        (
            missing(Download::Downloading {
                received: 62_400_000,
            }),
            "The speech model is still downloading, 62\u{a0}MB of 106\u{a0}MB. Try it once it has arrived.",
        ),
        (
            missing(Download::NotStarted),
            "The speech model isn\u{2019}t downloaded yet. Download it to try dictating here.",
        ),
        (
            missing(Download::Failed(DownloadProblem::Connection)),
            "The speech model isn\u{2019}t downloaded yet. Download it to try dictating here.",
        ),
        (
            ModelStatus::Preparing,
            "The speech model is still preparing. Your words appear as soon as it is ready.",
        ),
        (
            ModelStatus::Failed(ModelProblem::CouldNotLoad),
            "The speech model couldn\u{2019}t be loaded. Trying again usually works.",
        ),
        (
            ModelStatus::Failed(ModelProblem::Stopped),
            "The speech model stopped unexpectedly. Trying again loads it.",
        ),
        (
            ModelStatus::Damaged { size: MODEL_SIZE },
            "A speech model file is damaged. Downloading it again repairs it. 106\u{a0}MB, from Hugging Face.",
        ),
    ];
    for (model, words) in cases {
        let (rt, _) = at(SetupStep::Test, |v| v.status.model = model);
        assert!(spoken(&rt).contains(words), "{model:?}: {}", spoken(&rt));
    }
}

#[test]
fn the_test_offers_the_remedy_for_a_missing_or_failed_model() {
    let cases = [
        (
            missing(Download::NotStarted),
            "setup/test/download",
            SetupAction::Download,
        ),
        (
            missing(Download::Failed(DownloadProblem::Server)),
            "setup/test/download",
            SetupAction::Download,
        ),
        (
            ModelStatus::Damaged { size: MODEL_SIZE },
            "setup/test/download",
            SetupAction::Download,
        ),
        (
            ModelStatus::Failed(ModelProblem::CouldNotLoad),
            "setup/test/retry",
            SetupAction::RetryModel,
        ),
        (
            ModelStatus::Failed(ModelProblem::Stopped),
            "setup/test/retry",
            SetupAction::RetryModel,
        ),
    ];
    for (model, button, action) in cases {
        let (mut rt, actions) = at(SetupStep::Test, |v| v.status.model = model);
        click(&mut rt, button);
        assert_eq!(reported(&actions), vec![action], "{model:?}");
    }
    let (rt, _) = at(SetupStep::Test, |v| {
        v.status.model = missing(Download::Downloading { received: 1 })
    });
    assert!(
        rt.find("setup/test/download").is_none(),
        "a running download is not offered again"
    );
}

#[test]
fn a_ready_model_says_it_works_once_words_arrive() {
    let (rt, _) = at(SetupStep::Test, |_| {});
    assert!(!spoken(&rt).contains("It works."), "nothing yet");
    let (rt, _) = at(SetupStep::Test, |v| {
        v.test_text = "Sphinx of black quartz, judge my vow.".into()
    });
    assert!(spoken(&rt).contains("It works. You\u{2019}re ready."));
}

// The value.

#[test]
fn the_value_is_replaced_whole_and_an_equal_one_changes_nothing() {
    let (mut rt, _) = at(SetupStep::Model, |v| {
        v.status.model = missing(Download::NotStarted)
    });
    let mut value = rt.state.value().clone();
    assert!(!replace(&mut rt, value.clone()));
    value.status.model = missing(Download::Downloading {
        received: 10_000_000,
    });
    assert!(replace(&mut rt, value.clone()));
    assert!(spoken(&rt).contains("10\u{a0}MB of 106\u{a0}MB"));
    value.step = SetupStep::Shortcut;
    assert!(replace(&mut rt, value));
    assert!(spoken(&rt).contains("Choose your shortcut"));
    assert!(spoken(&rt).contains("Step 3 of 4"));
}

#[test]
fn the_test_field_shows_the_values_text() {
    let (mut rt, actions) = at(SetupStep::Test, |_| {});
    let mut value = rt.state.value().clone();
    value.test_text = "Pack my box with five dozen liquor jugs.".into();
    assert!(replace(&mut rt, value));
    assert!(spoken(&rt).contains("Pack my box with five dozen liquor jugs."));
    assert!(
        reported(&actions).is_empty(),
        "the app's text is not reported back"
    );
}

#[test]
fn typing_the_app_has_not_echoed_survives_an_unrelated_change() {
    let (mut rt, actions) = at(SetupStep::Test, |v| {
        v.status.model = missing(Download::Downloading {
            received: 10_000_000,
        })
    });
    rt.paste("Invented words");
    settle(&mut rt);
    assert_eq!(
        reported(&actions),
        vec![SetupAction::EditTestText("Invented words".into())]
    );
    // The download moves on before the app has echoed the text: the value still holds the old, empty text.
    let mut value = rt.state.value().clone();
    value.status.model = missing(Download::Downloading {
        received: 20_000_000,
    });
    assert!(replace(&mut rt, value));
    let read = spoken(&rt);
    assert!(read.contains("20\u{a0}MB of 106\u{a0}MB"));
    assert!(
        read.contains("Invented words"),
        "the typing was kept: {read}"
    );
}

#[test]
fn return_in_the_test_field_is_a_new_line_not_done() {
    let (mut rt, actions) = at(SetupStep::Test, |_| {});
    rt.key(enter());
    settle(&mut rt);
    let reported = reported(&actions);
    assert!(
        !reported.contains(&SetupAction::Finish) && !reported.contains(&SetupAction::Next),
        "{reported:?}"
    );
    assert_eq!(reported, vec![SetupAction::EditTestText("\n".into())]);
}

#[test]
fn an_echo_and_a_reset_given_in_one_frame_reset_the_test_field() {
    // As in the main window: the app echoes the typing, then puts the field back, before a frame is drawn.
    let (mut rt, _) = at(SetupStep::Test, |_| {});
    rt.key(KeyEvent {
        key: Key::Text("Typed".into()),
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert!(spoken(&rt).contains("Typed"));
    let (mut echo, back) = (sample(), sample());
    (echo.step, echo.test_text) = (SetupStep::Test, "Typed".into());
    let back = SetupValue {
        step: SetupStep::Test,
        ..back
    };
    rt.update(|w, tx| {
        w.set(echo, tx);
        w.set(back, tx);
    });
    settle(&mut rt);
    assert!(
        !spoken(&rt).contains("Typed"),
        "the field still shows the typing the app put back"
    );
}
