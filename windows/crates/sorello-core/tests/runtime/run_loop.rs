//! The one place the real loop runs: on its own thread, against the real clock. Kept short; every wait is bounded,
//! so a broken loop fails the test instead of hanging it.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use sorello_core::testkit::Rig;
use sorello_core::{AudioChunk, NoticeMessage, PillContent, Trigger};

/// Polls `condition` every millisecond until it holds or `limit` passes.
fn eventually(limit: Duration, condition: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(1));
    }
    condition()
}

/// S1, S2: the loop handles queued triggers, answers Escape within its wait, fires a timer on the real clock, and
/// returns after shutdown.
#[test]
fn the_real_loop_runs_a_dictation_and_shuts_down() {
    let Rig {
        runtime,
        capture,
        speech,
        view,
        ..
    } = Rig::new();
    let handle = runtime.handle();
    let (done, finished) = mpsc::channel();
    let session = thread::spawn(move || {
        runtime.run();
        let _ = done.send(());
    });

    // Escape over a starting dictation is answered, and swallowed.
    handle.trigger(Trigger::TogglePressed, Instant::now());
    assert!(
        handle.escape(Instant::now()),
        "the loop answered within 50 ms"
    );
    assert!(eventually(Duration::from_secs(1), || capture.starts() == 1));

    // A dictation in which nothing is heard shows its notice, which the loop takes down on the real clock.
    handle.trigger(Trigger::TogglePressed, Instant::now());
    assert!(eventually(Duration::from_secs(1), || capture.starts() == 2));
    // The first capture's adapter reports whatever is true; that dictation is gone, so it changes nothing.
    capture
        .take_start()
        .expect("the first start")
        .feed
        .failed(sorello_core::CaptureFailure::Failed);
    let start = capture.take_start().expect("the second start");
    let feed = start.feed.started();
    feed.audio(AudioChunk {
        samples: vec![0.0; 16_000],
        time: Instant::now(),
    });
    handle.trigger(Trigger::TogglePressed, Instant::now());
    feed.end();
    assert!(eventually(Duration::from_secs(1), || speech
        .stream(1)
        .is_some_and(|stream| stream.finishes() == 1)));
    speech
        .stream(1)
        .and_then(|stream| stream.take_reply())
        .expect("a reply")
        .send(Ok(String::new()));
    let nothing_heard = || matches!(view.last().map(|v| v.pill), Some(PillContent::Notice(n)) if n.message() == NoticeMessage::NothingHeard);
    assert!(eventually(Duration::from_secs(1), nothing_heard));
    let hidden = || view.last().map(|v| v.pill) == Some(PillContent::Hidden);
    assert!(
        eventually(Duration::from_secs(3), hidden),
        "the 1.4 s notice expired on the real clock"
    );

    handle.shutdown();
    assert!(
        finished.recv_timeout(Duration::from_secs(2)).is_ok(),
        "run returned after shutdown"
    );
    session.join().expect("the session thread did not panic");
    assert!(
        !handle.escape(Instant::now()),
        "nothing answers after shutdown"
    );
}

/// Drives the real loop to a dictation being inserted, and returns its ticket.
fn paste_under_way(
    handle: &sorello_core::SessionHandle,
    capture: &sorello_core::testkit::FakeCapture,
    speech: &sorello_core::testkit::FakeSpeech,
    inserter: &sorello_core::testkit::FakeInserter,
) -> sorello_core::InsertionTicket {
    handle.trigger(Trigger::TogglePressed, Instant::now());
    assert!(eventually(Duration::from_secs(1), || capture.starts() == 1));
    let feed = capture.take_start().expect("a start").feed.started();
    feed.audio(AudioChunk {
        samples: vec![0.0; 16_000],
        time: Instant::now(),
    });
    handle.trigger(Trigger::TogglePressed, Instant::now());
    feed.end();
    assert!(eventually(Duration::from_secs(1), || speech
        .stream(0)
        .is_some_and(|stream| stream.finishes() == 1)));
    speech
        .stream(0)
        .and_then(|stream| stream.take_reply())
        .expect("a reply")
        .send(Ok("invented words".to_owned()));
    assert!(eventually(Duration::from_secs(1), || inserter.given() == 1));
    inserter.take().expect("the ticket")
}

/// RT11 on the real loop: after shutdown, `run` waits for the paste under way, records it, and returns as soon as
/// it has.
#[test]
fn the_real_loop_records_the_paste_under_way_then_returns() {
    let Rig {
        runtime,
        capture,
        speech,
        inserter,
        run_log,
        ..
    } = Rig::new();
    let handle = runtime.handle();
    let (done, finished) = mpsc::channel();
    let session = thread::spawn(move || {
        runtime.run();
        let _ = done.send(());
    });
    let ticket = paste_under_way(&handle, &capture, &speech, &inserter);

    handle.shutdown();
    assert!(
        finished.recv_timeout(Duration::from_millis(100)).is_err(),
        "still waiting for the paste"
    );
    ticket.finish(sorello_core::InsertionOutcome::Inserted);
    assert!(
        finished.recv_timeout(Duration::from_secs(1)).is_ok(),
        "run returned once the paste reported"
    );
    session.join().expect("the session thread did not panic");
    assert_eq!(run_log.drafts().len(), 1);
}

/// RT11 on the real loop: a paste that never reports holds `run` up for at most `PASTE_AT_QUIT`.
#[test]
fn the_real_loop_gives_up_on_a_paste_that_never_reports() {
    let Rig {
        runtime,
        capture,
        speech,
        inserter,
        run_log,
        ..
    } = Rig::new();
    let handle = runtime.handle();
    let (done, finished) = mpsc::channel();
    let session = thread::spawn(move || {
        runtime.run();
        let _ = done.send(());
    });
    let ticket = paste_under_way(&handle, &capture, &speech, &inserter);

    let asked = Instant::now();
    handle.shutdown();
    assert!(
        finished
            .recv_timeout(sorello_core::timing::PASTE_AT_QUIT + Duration::from_secs(2))
            .is_ok(),
        "run returned within its bound"
    );
    assert!(asked.elapsed() >= sorello_core::timing::PASTE_AT_QUIT);
    session.join().expect("the session thread did not panic");
    drop(ticket);
    assert!(run_log.drafts().is_empty());
}

/// A6 on the real loop: the remembered text is given within the bound, and after the session has ended nothing is,
/// at once.
#[test]
fn the_real_loop_gives_the_remembered_text_and_nothing_after_it_ends() {
    let Rig {
        runtime,
        capture,
        speech,
        inserter,
        ..
    } = Rig::new();
    let handle = runtime.handle();
    let (done, finished) = mpsc::channel();
    let session = thread::spawn(move || {
        runtime.run();
        let _ = done.send(());
    });
    let mut ticket = paste_under_way(&handle, &capture, &speech, &inserter);
    ticket.compose(&sorello_core::Destination::Cursor(
        sorello_core::InsertionContext::default(),
    ));
    ticket.finish(sorello_core::InsertionOutcome::Inserted);
    // The report was queued before the question, so the answer already includes it.
    assert_eq!(
        handle.remembered_text().as_deref(),
        Some("v1 invented words")
    );

    handle.shutdown();
    assert!(finished.recv_timeout(Duration::from_secs(2)).is_ok());
    session.join().expect("the session thread did not panic");
    let asked = Instant::now();
    assert_eq!(handle.remembered_text(), None);
    assert!(asked.elapsed() < sorello_core::timing::REMEMBERED_TEXT_ANSWER);
}
