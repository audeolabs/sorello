//! Ruling A6: the app thread may read the text the session remembers for Paste Again (the tray's Copy Last
//! Dictation), through `SessionHandle::remembered_text`, which waits a bounded time like `escape`. The text never
//! travels in a view or a diagnostic. Here with the manual clock: the asker waits on a thread of its own while the
//! test pumps.

use std::thread;
use std::time::{Duration, Instant};

use sorello_core::testkit::Rig;
use sorello_core::{Destination, InsertionContext, InsertionOutcome, SessionHandle, timing};

use crate::support::{record_toggle, ticket, transcript};

/// Asks from another thread, pumping at `now` until the answer comes or the asker gives up.
fn ask(rig: &mut Rig, handle: &SessionHandle, now: f64) -> (Option<String>, Duration) {
    let handle = handle.clone();
    let asking = thread::spawn(move || {
        let asked = Instant::now();
        let answer = handle.remembered_text();
        (answer, asked.elapsed())
    });
    while !asking.is_finished() {
        rig.pump(now);
        thread::yield_now();
    }
    asking.join().expect("the asker did not panic")
}

/// A dictation inserted as "v1 invented words": the text Paste Again would paste.
fn remember(rig: &mut Rig) {
    let probes = record_toggle(rig, 0.0, 1.0);
    transcript(rig, &probes, "invented words", 1.5);
    let mut ticket = ticket(rig);
    ticket.compose(&Destination::Cursor(InsertionContext::default()));
    ticket.finish(InsertionOutcome::Inserted);
    rig.pump(2.0);
}

#[test]
fn a6_the_remembered_text_is_given_to_the_asker_and_nowhere_else() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    remember(&mut rig);
    let (answer, _) = ask(&mut rig, &handle, 3.0);
    assert_eq!(answer.as_deref(), Some("v1 invented words"));
    assert!(rig.view.last().is_some_and(|view| view.has_remembered_text));
    for view in rig.view.views() {
        assert!(!format!("{view:?}").contains("invented"), "{view:?}");
    }
    for line in rig.diagnostics.lines() {
        assert!(!line.contains("invented"), "{line}");
    }
}

#[test]
fn a6_nothing_remembered_answers_nothing() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    let (answer, waited) = ask(&mut rig, &handle, 0.0);
    assert_eq!(answer, None);
    assert!(
        waited < timing::REMEMBERED_TEXT_ANSWER,
        "answered, not timed out: {waited:?}"
    );
}

/// Clearing the Run Log forgets it (rule 11c), and the next ask hears so.
#[test]
fn a6_a_forgotten_text_is_not_given() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    remember(&mut rig);
    handle.forget_last();
    let (answer, _) = ask(&mut rig, &handle, 3.0);
    assert_eq!(answer, None);
}

/// With no one to answer, the asker gives up after its bound.
#[test]
fn a6_unanswered_the_asker_gives_up_after_its_bound() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    remember(&mut rig);
    let asked = Instant::now();
    assert_eq!(handle.remembered_text(), None);
    let waited = asked.elapsed();
    assert!(waited >= timing::REMEMBERED_TEXT_ANSWER, "{waited:?}");
    assert!(waited < timing::REMEMBERED_TEXT_ANSWER * 20, "{waited:?}");
    rig.pump(3.0); // the late question is dropped harmlessly
}

/// After shutdown nothing is given, and the answer comes at once rather than after the bound.
#[test]
fn a6_after_shutdown_nothing_is_given() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    remember(&mut rig);
    handle.shutdown();
    rig.pump(3.0);
    let (answer, waited) = ask(&mut rig, &handle, 3.5);
    assert_eq!(answer, None);
    assert!(waited < timing::REMEMBERED_TEXT_ANSWER, "{waited:?}");
}
