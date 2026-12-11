//! A transaction driven from a ticket the session runtime itself handed over, so the port is proved end to end:
//! the session's text rules run with the context read, and the outcome reaches the session.

use std::time::Duration;

use sorello_core::testkit::{LabelRules, Rig};
use sorello_core::{AudioChunk, Inserter as _, SessionSettings, Trigger};
use sorello_win_insertion::Inserter;

use crate::support::{Event, World};

/// A toggle dictation of half a second whose transcript is `transcript`; returns the rig holding its ticket.
fn dictation_ready_to_insert(transcript: &str, restore_clipboard: bool) -> Rig {
    let settings = SessionSettings {
        restore_clipboard,
        ..SessionSettings::new()
    };
    let mut rig = Rig::with(settings, LabelRules::shared("v1"));
    rig.trigger(Trigger::TogglePressed, 0.0);
    let start = rig.capture.take_start().expect("a capture started");
    let stream = rig.speech.stream(0).expect("a stream opened");
    let feed = start.feed.started();
    rig.pump(0.05);
    feed.audio(AudioChunk {
        samples: vec![0.1; 8_000],
        time: rig.at(0.5),
    });
    rig.trigger(Trigger::TogglePressed, 0.5);
    feed.end();
    rig.pump(0.6);
    stream
        .take_reply()
        .expect("a reply")
        .send(Ok(transcript.to_owned()));
    rig.pump(0.7);
    rig
}

fn ended_with(rig: &Rig, outcome: &str) -> bool {
    rig.diagnostics
        .lines()
        .iter()
        .any(|line| line.contains("DictationEnded") && line.contains(outcome))
}

#[test]
fn a_session_ticket_is_composed_with_the_context_read_and_its_outcome_reaches_the_session() {
    let mut rig = dictation_ready_to_insert("hello", false);
    let ticket = rig
        .inserter
        .take()
        .expect("the session handed over a ticket");
    let world = World::new();
    let mut inserter: Inserter = world.inserter();
    inserter.insert(ticket);
    assert!(inserter.wait_idle(Duration::from_secs(10)));
    assert_eq!(
        world.state().raw.text().as_deref(),
        Some("v1 hello after ab"),
        "the rules saw the context"
    );
    assert!(world.kinds().contains(&Event::Posted(
        sorello_win_insertion::keys::paste_strokes(0x1D, 0x2F).to_vec()
    )));
    rig.pump(0.8);
    assert!(
        ended_with(&rig, "Insertion(Inserted)"),
        "{:?}",
        rig.diagnostics.lines()
    );
    assert!(
        !rig.diagnostics
            .lines()
            .iter()
            .any(|line| line.contains("Dropped")),
        "the ticket was finished"
    );
}

#[test]
fn a_session_ticket_on_the_clipboard_route_is_composed_without_context() {
    let mut rig = dictation_ready_to_insert("hello", true);
    let ticket = rig.inserter.take().expect("a ticket");
    let world = World::new();
    world.state().session_available = false;
    let mut inserter: Inserter = world.inserter();
    inserter.insert(ticket);
    assert!(inserter.wait_idle(Duration::from_secs(10)));
    assert_eq!(world.state().raw.text().as_deref(), Some("v1 hello"));
    rig.pump(0.8);
    assert!(
        ended_with(&rig, "LeftOnClipboard(ScreenLocked)"),
        "{:?}",
        rig.diagnostics.lines()
    );
}

/// A transaction that panics after composing (ruling W20): the session's ticket, dropped unfinished as the panic
/// unwinds, ends the dictation `Failed(Abandoned)` and records the dropped handle, each once (rule 9h); the
/// inserter records the panic and goes idle.
#[test]
fn a_session_ticket_whose_transaction_panics_ends_the_dictation_abandoned_once() {
    let mut rig = dictation_ready_to_insert("hello", true);
    let ticket = rig.inserter.take().expect("a ticket");
    let world = World::new();
    world.state().on_write = Some(Box::new(|_| panic!("a fault the test planted")));
    let mut inserter: Inserter = world.inserter();
    inserter.insert(ticket);
    assert!(inserter.wait_idle(Duration::from_secs(10)));
    assert!(world.recorded(sorello_win_insertion::InsertionDiagnostic::InsertionPanicked));
    assert_eq!(
        world.state().raw.text().as_deref(),
        Some("Earlier clip"),
        "the panic came before the text was written"
    );
    rig.pump(0.8);
    let lines = rig.diagnostics.lines();
    let count = |wanted: &str| lines.iter().filter(|line| line.contains(wanted)).count();
    assert_eq!(count("Insertion(Failed(Abandoned))"), 1, "{lines:?}");
    assert_eq!(count("Dropped"), 1, "{lines:?}");
}

#[test]
fn the_inserter_is_the_sessions_insertion_port() {
    let world = World::new();
    let port: Box<dyn sorello_core::Inserter> =
        Box::new(world.inserter::<sorello_core::InsertionTicket>());
    drop(port);
}
