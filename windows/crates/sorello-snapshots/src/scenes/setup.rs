//! Setup's scenes (ui.md, 8.4): every step and state Windows has, 600 × 620 at 2x.

use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};
use sorello_ui::screens::shortcuts::{Recorder, Refusal};
use sorello_ui::setup::{self, SetupStep, SetupSteps, SetupValue, SetupWindow, WINDOW_SIZE};
use sorello_ui::status::{
    AppStatus, Download, DownloadProblem, MicrophoneAccess, ModelProblem, ModelStatus,
};

use super::model_size;
use crate::scene::{Scene, window};

fn sided(name: ModifierName, side: Side) -> Modifier {
    Modifier {
        name,
        side: Some(side),
    }
}

/// Hold to Talk's default (ruling W13): Left Ctrl and Left Windows, held together.
fn default_hold() -> KeyCombo {
    KeyCombo::new(
        vec![
            sided(ModifierName::Ctrl, Side::Left),
            sided(ModifierName::Win, Side::Left),
        ],
        None,
    )
    .expect("not empty")
}

/// Every sided modifier and a key: the longest shortcut, whose caps wrap.
fn longest_hold() -> KeyCombo {
    let mut modifiers = Vec::new();
    for name in [
        ModifierName::Win,
        ModifierName::Ctrl,
        ModifierName::Alt,
        ModifierName::Shift,
    ] {
        modifiers.push(sided(name, Side::Left));
        modifiers.push(sided(name, Side::Right));
    }
    KeyCombo::new(
        modifiers,
        Some(KeyName {
            label: "Space".into(),
            spoken: "Space".into(),
        }),
    )
    .expect("not empty")
}

/// Setup at `step` with no optional steps, everything ready, Hold to Talk on its default, the test field empty.
fn sample(step: SetupStep) -> SetupValue {
    SetupValue {
        app_name: "Sorello".into(),
        steps: SetupSteps {
            model: false,
            microphone: false,
        },
        step,
        status: AppStatus::READY,
        hold: Recorder::Idle {
            keys: Some(default_hold()),
            refusal: None,
        },
        default_hold: default_hold(),
        test_text: String::new(),
    }
}

fn missing(download: Download) -> ModelStatus {
    ModelStatus::Missing {
        size: model_size(),
        download,
    }
}

fn scene(name: &str, step: SetupStep, change: impl Fn(&mut SetupValue) + 'static) -> Scene {
    window(
        name,
        WINDOW_SIZE,
        2.0,
        move || {
            let mut value = sample(step);
            change(&mut value);
            let (actions, _) = std::sync::mpsc::channel();
            SetupWindow::new(value, actions)
        },
        setup::view,
        |_| {},
    )
}

/// A setup opened without the model: the model's step joins it.
fn with_model(value: &mut SetupValue, model: ModelStatus) {
    value.steps.model = true;
    value.status.model = model;
}

/// A setup opened while Windows blocked the microphone.
fn with_microphone(value: &mut SetupValue, access: MicrophoneAccess) {
    value.steps.microphone = true;
    value.status.microphone = access;
}

const PANGRAM: &str = "Sphinx of black quartz, judge my vow.";
const LONG_PANGRAM: &str = "Pack my box with five dozen liquor jugs, then carry it up the hill. ";

/// Every step and state ui.md 8.4 lists for Windows, and a refused shortcut.
pub fn scenes() -> Vec<Scene> {
    use SetupStep::{Microphone, Model, Shortcut, Test, Welcome};
    vec![
        scene("setup-welcome", Welcome, |_| {}),
        scene("setup-welcome-every-step", Welcome, |v| {
            v.steps = SetupSteps {
                model: true,
                microphone: true,
            };
            v.status.model = missing(Download::NotStarted);
            v.status.microphone = MicrophoneAccess::Blocked;
        }),
        scene("setup-model", Model, |v| {
            with_model(v, missing(Download::NotStarted))
        }),
        scene("setup-model-downloading", Model, |v| {
            with_model(
                v,
                missing(Download::Downloading {
                    received: 62_400_000,
                }),
            );
        }),
        scene("setup-model-failed", Model, |v| {
            with_model(v, missing(Download::Failed(DownloadProblem::Connection)));
        }),
        scene("setup-model-failed-disk", Model, |v| {
            with_model(v, missing(Download::Failed(DownloadProblem::Disk)));
        }),
        scene("setup-model-done", Model, |v| {
            with_model(v, ModelStatus::Preparing)
        }),
        scene("setup-model-damaged", Model, |v| {
            with_model(v, ModelStatus::Damaged { size: model_size() })
        }),
        scene("setup-model-could-not-load", Model, |v| {
            with_model(v, ModelStatus::Failed(ModelProblem::CouldNotLoad))
        }),
        scene("setup-model-stopped", Model, |v| {
            with_model(v, ModelStatus::Failed(ModelProblem::Stopped))
        }),
        scene("setup-microphone-blocked", Microphone, |v| {
            with_microphone(v, MicrophoneAccess::Blocked)
        }),
        scene("setup-microphone-allowed", Microphone, |v| {
            with_microphone(v, MicrophoneAccess::Allowed)
        }),
        scene("setup-shortcut", Shortcut, |_| {}),
        scene("setup-shortcut-recording", Shortcut, |v| {
            v.hold = Recorder::Listening
        }),
        scene("setup-shortcut-refused", Shortcut, |v| {
            v.hold = Recorder::Idle {
                keys: Some(default_hold()),
                refusal: Some(Refusal::TypingKey),
            };
        }),
        scene("setup-shortcut-longest", Shortcut, |v| {
            v.hold = Recorder::Idle {
                keys: Some(longest_hold()),
                refusal: None,
            };
        }),
        scene("setup-test", Test, |_| {}),
        scene("setup-test-preparing", Test, |v| {
            v.status.model = ModelStatus::Preparing
        }),
        scene("setup-test-done", Test, |v| v.test_text = PANGRAM.into()),
        scene("setup-test-failed", Test, |v| {
            v.status.model = ModelStatus::Failed(ModelProblem::CouldNotLoad)
        }),
        scene("setup-test-stopped", Test, |v| {
            v.status.model = ModelStatus::Failed(ModelProblem::Stopped)
        }),
        scene("setup-test-damaged", Test, |v| {
            v.status.model = ModelStatus::Damaged { size: model_size() }
        }),
        scene("setup-test-full", Test, |v| {
            v.test_text = LONG_PANGRAM.repeat(8).trim_end().to_string()
        }),
        scene("setup-test-downloading", Test, |v| {
            with_model(
                v,
                missing(Download::Downloading {
                    received: 62_400_000,
                }),
            );
        }),
        scene("setup-test-not-downloaded", Test, |v| {
            with_model(v, missing(Download::NotStarted))
        }),
    ]
}
