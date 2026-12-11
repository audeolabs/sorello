//! No `Debug` output prints audio samples, or text read from another app's field: a type that holds either shows
//! how much there is. Dictated text may be shown.

use std::time::Instant;

use sorello_core::testkit::{FakeRunLog, Rig};
use sorello_core::{
    AudioChunk, Destination, InsertionContext, RunLog, RunLogDraft, RunLogOutcome, Trigger,
};

/// A sample value that would be recognisable in any output.
const SAMPLE: f32 = 0.123_456_7;
const PRINTED: &str = "0.1234567";

#[test]
fn an_audio_chunk_shows_how_many_samples_not_what_they_are() {
    let chunk = AudioChunk {
        samples: vec![SAMPLE; 3],
        time: Instant::now(),
    };
    let shown = format!("{chunk:?}");
    assert!(!shown.contains(PRINTED), "{shown}");
    assert!(shown.contains("3 samples"), "{shown}");
}

#[test]
fn a_run_log_draft_shows_its_text_and_how_many_samples() {
    let draft = RunLogDraft {
        heard: "invented words".to_owned(),
        text: "Invented words.".to_owned(),
        outcome: RunLogOutcome::Inserted,
        samples: vec![SAMPLE; 16_000],
    };
    let shown = format!("{draft:?}");
    assert!(!shown.contains(PRINTED), "{shown}");
    assert!(shown.contains("16000 samples"), "{shown}");
    assert!(
        shown.contains("invented words") && shown.contains("Inserted"),
        "{shown}"
    );

    let mut run_log = FakeRunLog::new();
    run_log.record(draft);
    assert!(!format!("{run_log:?}").contains(PRINTED));
}

#[test]
fn the_testkit_stream_probe_shows_how_many_samples() {
    let mut rig = Rig::new();
    rig.trigger(Trigger::TogglePressed, 0.0);
    let start = rig.capture.take_start().expect("a start");
    let feed = start.feed.started();
    feed.audio(AudioChunk {
        samples: vec![SAMPLE; 5],
        time: rig.at(0.1),
    });
    rig.pump(0.1);
    let stream = rig.speech.stream(0).expect("a stream");
    let shown = format!("{stream:?}");
    assert!(!shown.contains(PRINTED), "{shown}");
    assert!(shown.contains("5 samples"), "{shown}");
    assert!(!format!("{rig:?}").contains(PRINTED));
    feed.end();
}

#[test]
fn text_read_from_another_app_is_never_shown() {
    // Invented text, standing in for what the user had typed in another app.
    let context = InsertionContext {
        before: Some("zq-private-before ".to_owned()),
        after: None,
    };
    let shown = format!("{context:?}");
    assert!(!shown.contains("zq-private"), "{shown}");
    assert!(
        shown.contains("18 units") && shown.contains("unread"),
        "{shown}"
    );

    let destination = Destination::Cursor(context);
    let shown = format!("{destination:?}");
    assert!(!shown.contains("zq-private"), "{shown}");
    assert!(shown.contains("Cursor"), "{shown}");
}
