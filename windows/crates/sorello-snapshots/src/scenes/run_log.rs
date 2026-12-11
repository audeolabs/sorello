//! The Run Log's scenes (ui.md, 8.3): one entry of every kind, empty, off, the Clear All dialog, and
//! the least size with the problems status. Every text is invented.

use sorello_ui::main_window::{self, MainValue, Section};
use sorello_ui::screens::run_log::{Activity, EntryId, Outcome, RunLogRow, RunLogValue, Words};
use sorello_ui::status::{AppStatus, MicrophoneAccess, ModelProblem, ModelStatus};
use sorello_ui::theme::metrics;

use super::{main_window as window_with, sample as main_sample};
use crate::scene::{Scene, window};

/// Wed 11 Nov 2026 15:30 UTC, the samples' now.
pub const NOW: i64 = 1_794_411_000;

/// The Run Log's part of the sample: one entry of every kind.
pub fn sample() -> RunLogValue {
    let row = |id, ago: i64, words, outcome, activity| RunLogRow {
        id: EntryId(id),
        saved_at: NOW - ago,
        words,
        outcome,
        duration_seconds: 3,
        activity,
    };
    RunLogValue::On {
        entries: vec![
            row(
                6,
                20,
                Words::Text("Sphinx of black quartz, judge my vow.".into()),
                Outcome::Pasted,
                Activity::Playing,
            ),
            row(
                5,
                300,
                Words::CommandOnly {
                    heard: "press enter".into(),
                },
                Outcome::Pasted,
                Activity::Idle,
            ),
            row(
                4,
                7_200,
                Words::Text("The five boxing wizards jump quickly.".into()),
                Outcome::LeftOnClipboard,
                Activity::Idle,
            ),
            row(
                3,
                90_000,
                Words::None,
                Outcome::CouldNotTranscribe,
                Activity::Idle,
            ),
            row(
                2,
                200_000,
                Words::Text("Pack my box with five dozen liquor jugs.".into()),
                Outcome::Pasted,
                Activity::Retrying,
            ),
            row(
                1,
                9 * 86_400,
                Words::Text("How vexingly quick daft zebras jump.".into()),
                Outcome::Pasted,
                Activity::Idle,
            ),
        ],
        now: NOW,
        utc_offset: 0,
        confirming_clear: false,
    }
}

/// The height that shows the sample's card and 28 DIP under it at the default width.
const HEIGHT: f32 = 466.0;

fn run_log(name: &str, size: (f32, f32), change: impl Fn(&mut MainValue) + 'static) -> Scene {
    window(
        name,
        size,
        2.0,
        move || {
            let mut value = main_sample();
            change(&mut value);
            window_with(value, Section::RunLog)
        },
        main_window::view,
        |_| {},
    )
}

/// The sample, empty, off and confirming, at the default width; then the sample at the least size with the
/// problems status.
pub fn scenes() -> Vec<Scene> {
    let width = metrics::WINDOW.0;
    vec![
        run_log("main-runlog", (width, HEIGHT), |_| {}),
        run_log("main-runlog-empty", metrics::WINDOW, |v| {
            v.run_log = RunLogValue::On {
                entries: Vec::new(),
                now: NOW,
                utc_offset: 0,
                confirming_clear: false,
            };
        }),
        run_log("main-runlog-off", metrics::WINDOW, |v| {
            v.run_log = RunLogValue::Off
        }),
        run_log("main-runlog-confirm-clear", (width, HEIGHT), |v| {
            if let RunLogValue::On {
                confirming_clear, ..
            } = &mut v.run_log
            {
                *confirming_clear = true;
            }
        }),
        run_log("main-minimum-runlog", metrics::WINDOW_MIN, |v| {
            v.status = AppStatus {
                model: ModelStatus::Failed(ModelProblem::CouldNotLoad),
                microphone: MicrophoneAccess::Blocked,
                ..AppStatus::READY
            };
        }),
    ]
}
