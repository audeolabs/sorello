//! An ordinary copy for the user (ruling A6): plain text, kept in clipboard history, run in line with the pastes so
//! it never interleaves with one, and answered exactly once.

use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use sorello_core::{Composed, InsertionOutcome};
use sorello_win_insertion::{CopyDone, Inserter, InsertionDiagnostic, NotCopied};

use crate::support::{Event, FakeTicket, Hook, World};

/// How long a test waits for an answer; bounds a hung line, not a slow one.
const PATIENCE: Duration = Duration::from_secs(10);

/// A `done` that hands its answer to the returned receiver.
fn answer() -> (CopyDone, Receiver<Result<(), NotCopied>>) {
    let (sender, answers) = channel();
    (
        Box::new(move |result| {
            let _ = sender.send(result);
        }),
        answers,
    )
}

/// The one answer, and no second.
fn only_answer(answers: &Receiver<Result<(), NotCopied>>) -> Result<(), NotCopied> {
    let answer = answers
        .recv_timeout(PATIENCE)
        .expect("the copy was not answered");
    assert!(
        answers.recv_timeout(Duration::from_millis(50)).is_err(),
        "answered twice"
    );
    answer
}

/// A paste that holds the line, once it has composed, until `release` is dropped.
struct Held {
    ticket: FakeTicket,
    /// Hears the outcome (the ticket's finish needs someone listening).
    _outcomes: Receiver<InsertionOutcome>,
    /// Hears that the paste has composed.
    composing: Receiver<()>,
    /// Dropped to let the paste go on.
    release: std::sync::mpsc::Sender<()>,
}

/// A transaction pasting "Dictated words" with the clipboard restored, held as [`Held`] says.
fn held_paste(world: &World) -> Held {
    let (composed, composing) = channel();
    let (release, released) = channel::<()>();
    let hold: Hook = Box::new(move |_| {
        let _ = composed.send(());
        let _ = released.recv_timeout(PATIENCE);
    });
    let (ticket, outcomes) = world.ticket(
        Composed {
            text: "Dictated words".into(),
            press_enter: false,
        },
        true,
        Some(hold),
    );
    Held {
        ticket,
        _outcomes: outcomes,
        composing,
        release,
    }
}

#[test]
fn a_copy_puts_the_text_on_the_clipboard_plainly_and_history_keeps_it() {
    let world = World::new();
    let inserter: Inserter<FakeTicket> = world.inserter();
    let (done, answers) = answer();
    inserter.copy("Copied words\nsecond line".to_owned(), done);
    assert_eq!(only_answer(&answers), Ok(()));
    let state = world.state();
    assert_eq!(
        state.raw.text().as_deref(),
        Some("Copied words\r\nsecond line"),
        "plain Unicode text, CR LF line ends"
    );
    assert!(
        !state.raw.has_delayed_text(),
        "written with its data, not on demand"
    );
    assert!(
        state.raw.registered.is_empty(),
        "nothing keeps it out of clipboard history or the cloud clipboard: {:?}",
        state.raw.registered
    );
    assert!(
        state.diagnostics.is_empty(),
        "a copy records nothing: {:?}",
        state.diagnostics
    );
}

#[test]
fn a_copy_on_a_busy_clipboard_is_not_copied_and_leaves_it_alone() {
    let world = World::new();
    world.state().raw.held_by_other = true;
    let inserter: Inserter<FakeTicket> = world.inserter();
    let (done, answers) = answer();
    inserter.copy("Copied words".to_owned(), done);
    assert_eq!(only_answer(&answers), Err(NotCopied));
    world.state().raw.held_by_other = false;
    assert_eq!(world.state().raw.text().as_deref(), Some("Earlier clip"));
}

#[test]
fn a_copy_asked_for_during_a_paste_waits_for_its_restore() {
    let world = World::new();
    let inserter = world.inserter();
    let Held {
        ticket,
        _outcomes,
        composing,
        release,
    } = held_paste(&world);
    inserter.submit(ticket);
    composing
        .recv_timeout(PATIENCE)
        .expect("the paste did not begin");

    // The paste is under way: it has copied "Earlier clip" to put back, and will write its own text next.
    let (done, answers) = answer();
    inserter.copy("Copied words".to_owned(), done);
    assert!(
        answers.recv_timeout(Duration::from_millis(100)).is_err(),
        "the copy ran inside the paste"
    );
    drop(release);

    assert_eq!(only_answer(&answers), Ok(()));
    assert!(inserter.wait_idle(PATIENCE));
    assert!(
        world.recorded(InsertionDiagnostic::ClipboardRestored { refused: 0 }),
        "the paste put the earlier clip back, untouched by the copy: {:?}",
        world.state().diagnostics
    );
    assert!(!world.recorded(InsertionDiagnostic::ClipboardLeft));
    let state = world.state();
    assert_eq!(
        state.raw.text().as_deref(),
        Some("Copied words"),
        "the copy came after the restore, so it is what the clipboard holds"
    );
    assert!(
        state.raw.registered.is_empty(),
        "{:?}",
        state.raw.registered
    );
}

#[test]
fn a_paste_asked_for_after_a_copy_puts_the_copied_text_back() {
    let world = World::new();
    let inserter: Inserter<FakeTicket> = world.inserter();
    let (done, answers) = answer();
    inserter.copy("Copied words".to_owned(), done);
    let (ticket, outcomes) = world.ticket(
        Composed {
            text: "Dictated words".into(),
            press_enter: false,
        },
        true,
        None,
    );
    inserter.submit(ticket);
    assert!(inserter.wait_idle(PATIENCE));
    assert_eq!(only_answer(&answers), Ok(()));
    assert_eq!(outcomes.try_recv(), Ok(InsertionOutcome::Inserted));
    assert!(world.recorded(InsertionDiagnostic::ClipboardRestored { refused: 0 }));
    assert_eq!(world.state().raw.text().as_deref(), Some("Copied words"));
}

#[test]
fn idle_waits_for_a_copy() {
    let world = World::new();
    let inserter = world.inserter();
    let Held {
        ticket,
        _outcomes,
        composing,
        release,
    } = held_paste(&world);
    inserter.submit(ticket);
    composing
        .recv_timeout(PATIENCE)
        .expect("the paste did not begin");
    let (done, answers) = answer();
    inserter.copy("Copied words".to_owned(), done);
    drop(release);
    assert!(inserter.wait_idle(PATIENCE));
    assert_eq!(
        answers.try_recv(),
        Ok(Ok(())),
        "idle means the copy has been answered too"
    );
}

#[test]
fn a_copy_not_begun_when_the_inserter_is_dropped_is_answered_not_copied() {
    let world = World::new();
    let inserter = world.inserter();
    let Held {
        ticket,
        _outcomes,
        composing,
        release,
    } = held_paste(&world);
    inserter.submit(ticket);
    composing
        .recv_timeout(PATIENCE)
        .expect("the paste did not begin");
    let (done, answers) = answer();
    inserter.copy("Copied words".to_owned(), done);

    // Dropping waits for the paste under way, which is held; the copy queued behind it is answered meanwhile.
    let dropping = thread::spawn(move || drop(inserter));
    assert_eq!(only_answer(&answers), Err(NotCopied));
    drop(release);
    dropping.join().expect("the drop finished");
    assert_ne!(world.state().raw.text().as_deref(), Some("Copied words"));
}

#[test]
fn copies_and_pastes_run_in_the_order_asked() {
    let world = World::new();
    let inserter = world.inserter();
    let Held {
        ticket,
        _outcomes,
        composing,
        release,
    } = held_paste(&world);
    inserter.submit(ticket);
    composing
        .recv_timeout(PATIENCE)
        .expect("the paste did not begin");
    // A second paste waits behind the first, and the copy behind both.
    let (second, second_outcome) = world.ticket(
        Composed {
            text: "More words".into(),
            press_enter: false,
        },
        true,
        None,
    );
    inserter.submit(second);
    let (finished_before_copy, counted) = channel();
    let counter = world.clone();
    inserter.copy(
        "Copied words".to_owned(),
        Box::new(move |result| {
            let finished = counter
                .kinds()
                .iter()
                .filter(|event| matches!(event, Event::Finished(_)))
                .count();
            let _ = finished_before_copy.send((finished, result));
        }),
    );
    drop(release);
    assert_eq!(
        counted.recv_timeout(PATIENCE),
        Ok((2, Ok(()))),
        "both pastes had finished when the copy ran"
    );
    assert!(inserter.wait_idle(PATIENCE));
    assert_eq!(second_outcome.try_recv(), Ok(InsertionOutcome::Inserted));
    assert_eq!(world.state().raw.text().as_deref(), Some("Copied words"));
}
