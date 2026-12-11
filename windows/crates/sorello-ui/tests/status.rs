//! The state line: one function of the status, shared by the sidebar, General, setup and the tray.

use rune::{Cx, El, Env, Runtime, col, text};
use sorello_ui::status::{
    AppStatus, Download, DownloadProblem, Indicator, MicrophoneAccess, ModelProblem, ModelStatus,
    Remedy, ShortcutsState, megabytes, size_megabytes,
};
use sorello_ui::theme;

fn line(
    model: ModelStatus,
    microphone: MicrophoneAccess,
    shortcuts: ShortcutsState,
) -> (&'static str, Indicator, Option<Remedy>) {
    let line = AppStatus {
        model,
        microphone,
        shortcuts,
    }
    .line();
    (line.text, line.indicator, line.remedy)
}

#[test]
fn the_first_problem_that_applies_is_the_line() {
    use MicrophoneAccess::*;
    use ShortcutsState::*;
    let missing = |download| ModelStatus::Missing { size: 1, download };
    // A damaged model is mended by downloading it again (ruling A19), a model that failed by loading it again.
    assert_eq!(
        line(ModelStatus::Damaged { size: 1 }, Blocked, Unavailable),
        (
            "Speech model damaged",
            Indicator::Problem,
            Some(Remedy::DownloadModel)
        )
    );
    assert_eq!(
        line(
            ModelStatus::Failed(ModelProblem::CouldNotLoad),
            Blocked,
            Unavailable
        ),
        (
            "Speech model unavailable",
            Indicator::Problem,
            Some(Remedy::RetryModel)
        )
    );
    // A model lost to a recogniser's panic stopped; it did load (ruling E27).
    assert_eq!(
        line(
            ModelStatus::Failed(ModelProblem::Stopped),
            Blocked,
            Unavailable
        ),
        (
            "Speech model stopped",
            Indicator::Problem,
            Some(Remedy::RetryModel)
        )
    );
    assert_eq!(
        line(
            missing(Download::Failed(DownloadProblem::Check)),
            Blocked,
            Working
        ),
        (
            "Speech model not downloaded",
            Indicator::Problem,
            Some(Remedy::DownloadModel)
        )
    );
    assert_eq!(
        line(
            missing(Download::Downloading { received: 0 }),
            Blocked,
            Working
        ),
        ("Downloading speech model", Indicator::Preparing, None)
    );
    assert_eq!(
        line(ModelStatus::Preparing, Blocked, Working),
        (
            "Microphone access needed",
            Indicator::Problem,
            Some(Remedy::OpenMicrophone)
        )
    );
    assert_eq!(
        line(ModelStatus::Preparing, Allowed, Unavailable).1,
        Indicator::Problem
    );
    assert_eq!(
        line(ModelStatus::Preparing, Unknown, PausedElevatedApp).1,
        Indicator::Neutral
    );
    assert_eq!(
        line(ModelStatus::Preparing, Unknown, Working),
        ("Preparing model", Indicator::Preparing, None)
    );
    assert_eq!(
        line(ModelStatus::Ready, Unknown, Working),
        ("Ready", Indicator::Ready, None)
    );
}

/// Ruling U20: the number and its unit are joined by a no-break space, so a wrapped line never parts them.
#[test]
fn megabytes_are_whole_and_never_round_what_arrived_up() {
    assert_eq!(megabytes(62_999_999), "62\u{a0}MB");
    assert_eq!(size_megabytes(105_693_539), "106\u{a0}MB");
    assert_eq!(size_megabytes(138_084_519), "138\u{a0}MB");
    assert_eq!(megabytes(0), "0\u{a0}MB");
}

/// How tall `words` are, laid out as wrapping body text in a box `width` wide.
fn laid_out_height(words: String, width: f32) -> f32 {
    struct Words(String, f32);
    fn view(w: &Words, _: &mut Cx<Words>) -> El {
        col().child(
            text(w.0.clone())
                .key("words")
                .font(theme::body(13.0, 400.0))
                .wrap()
                .w(w.1),
        )
    }
    let mut rt = Runtime::new(
        Words(words, width),
        view,
        (400.0, 200.0),
        Env::new(true, 2.0),
    );
    rt.frame(0.0);
    rt.presented("words").map_or(0.0, |(rect, _)| rect[3])
}

/// Ruling U20, as laid out: a size in a box too narrow for it stays one line rather than parting its number from
/// its unit, where the same words with an ordinary space wrap.
#[test]
fn a_size_too_wide_for_its_box_is_never_parted_from_its_unit() {
    let one_line = laid_out_height("106 MB".replace(' ', "\u{a0}"), 400.0);
    let parted = laid_out_height("106 MB".to_owned(), 30.0);
    assert!(
        parted > one_line,
        "the probe's box is narrow enough to wrap"
    );
    assert_eq!(laid_out_height(size_megabytes(105_693_539), 30.0), one_line);
    assert_eq!(laid_out_height(megabytes(62_999_999), 30.0), one_line);
}
