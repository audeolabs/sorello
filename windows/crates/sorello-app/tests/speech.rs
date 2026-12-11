//! A recogniser that panics, through the running app (rulings E21, E27): the dictation fails, the model is lost and
//! the status says that it stopped, Retry loads it again, and the next dictation is recognised. The engine's own
//! tests prove the panic is caught; this proves the composition tells the user and recovers.
//!
//! The seam: the pinned model does not panic on demand, so the app is started by
//! `simulated::start_with_recogniser`, which differs from `Sorello::start` only in the recogniser it makes of each
//! loaded model. Here that is the real model, wrapped so that it panics on the first chunk it is given; the model
//! Retry loads is wrapped too, disarmed. Needs the model and the golden clips (`SORELLO_MODEL_DIR`,
//! `SORELLO_GOLDEN_DIR`); skipped loudly without them.

mod support;

use std::time::{Duration, Instant};

use sorello_core::{InsertionOutcome, ReleaseOrigin, Trigger};
use sorello_persistence::Settings;
use sorello_text::{CursorContext, DictationStyle, TextRules};
use sorello_ui::main_window::MainAction;
use sorello_ui::screens::general::GeneralAction;
use sorello_ui::setup::SetupAction;
use sorello_ui::status::{ModelProblem, ModelStatus};

use support::{PATIENCE, Recording, Running, Scratch};

/// Holds Hold to Talk while the microphone plays `samples`.
fn hold(running: &Running, samples: &[f32]) {
    running.simulation.speak(samples.to_vec());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    assert!(
        running.simulation.wait_heard(Duration::from_secs(10)),
        "the microphone did not deliver the clip"
    );
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(samples)
    ));
}

fn model_is(surface: &Recording, model: ModelStatus) -> bool {
    surface.wait(PATIENCE, |shown| {
        shown.last_status().map(|status| status.model) == Some(model)
    })
}

#[test]
fn a_recogniser_panic_says_the_model_stopped_and_retry_brings_it_back() {
    let test = "a_recogniser_panic_says_the_model_stopped_and_retry_brings_it_back";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("speech-panic");
    support::install_model(&data.0, &model_dir);
    let running = support::start_panicking(&data.0);
    assert!(
        model_is(&running.surface, ModelStatus::Ready),
        "the installed model did not become ready: {:?}",
        running.surface.last_status()
    );
    let samples = support::clip(&golden, "short");

    // The dictation whose chunk panics fails, and the model it was recognised with is gone.
    hold(&running, &samples);
    let stopped = ModelStatus::Failed(ModelProblem::Stopped);
    assert!(
        model_is(&running.surface, stopped),
        "the status does not say the model stopped: {:?}",
        running.surface.last_status()
    );
    assert!(running.simulation.pasted().is_empty(), "nothing is pasted");
    assert!(
        running
            .kept
            .all()
            .iter()
            .any(|event| event.contains("RecogniserPanicked")),
        "the panic is recorded: {:?}",
        running.kept.all()
    );

    // Retry prepares the model again: preparing is shown, then ready.
    let before = running.surface.shown().len();
    running
        .app
        .main(MainAction::General(GeneralAction::RetryModel));
    assert!(
        model_is(&running.surface, ModelStatus::Ready),
        "Retry did not bring the model back: {:?}",
        running.surface.last_status()
    );
    let after: Vec<ModelStatus> = running.surface.shown()[before..]
        .iter()
        .filter_map(|shown| match shown {
            support::Shown::Main(main) => Some(main.status.model),
            _ => None,
        })
        .collect();
    assert!(
        after.contains(&ModelStatus::Preparing),
        "Retry was not shown preparing: {after:?}"
    );

    // The next dictation is recognised and pasted.
    hold(&running, &samples);
    assert!(
        running.simulation.wait_pasted(1, PATIENCE),
        "the dictation after Retry was not pasted"
    );
    let expected = TextRules::new(&Settings::default().rule_options(), []).process(
        &support::heard(&golden, "short"),
        DictationStyle::Plain,
        CursorContext {
            before: None,
            after: None,
        },
    );
    let pasted = running.simulation.pasted();
    assert_eq!(pasted.len(), 1, "{pasted:?}");
    assert_eq!(pasted[0].composed.text, expected.text);
    assert_eq!(pasted[0].outcome, InsertionOutcome::Inserted);
    running.app.quit();
}

/// Ruling A31 through setup: a model that stopped is setup's to retry too. Setup is given the stopped model (which
/// its window draws as not done, with Retry and Not Now), and Retry from setup loads the model again.
#[test]
fn setup_shows_a_model_that_stopped_and_its_retry_brings_it_back() {
    let test = "setup_shows_a_model_that_stopped_and_its_retry_brings_it_back";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("speech-panic-setup");
    support::install_model(&data.0, &model_dir);
    let running = support::start_panicking(&data.0);
    assert!(
        model_is(&running.surface, ModelStatus::Ready),
        "the installed model did not become ready: {:?}",
        running.surface.last_status()
    );
    hold(&running, &support::clip(&golden, "short"));
    let setup_model = |surface: &Recording| {
        surface
            .shown()
            .into_iter()
            .rev()
            .find_map(|shown| match shown {
                support::Shown::Setup(value) => Some(value.status.model),
                _ => None,
            })
    };
    let stopped = ModelStatus::Failed(ModelProblem::Stopped);
    assert!(
        running
            .surface
            .wait(PATIENCE, |shown| setup_model(shown) == Some(stopped)),
        "setup was not told the model stopped: {:?}",
        setup_model(&running.surface)
    );
    running.app.setup(SetupAction::RetryModel);
    assert!(
        running.surface.wait(PATIENCE, |shown| setup_model(shown)
            == Some(ModelStatus::Ready)),
        "Retry from setup did not bring the model back: {:?}",
        setup_model(&running.surface)
    );
    running.app.quit();
}
