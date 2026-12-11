//! A panic in one job does not stop the inserter's line (ruling W20): the job is answered as abandoned by its own
//! drop, once; a diagnostic that carries no content records it; the line goes idle and runs the next job.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use sorello_core::{Composed, InsertionOutcome};
use sorello_win_insertion::{CopyDone, Inserter, InsertionDiagnostic, NotCopied};

use crate::support::{FakeTicket, Hook, World};

const PATIENCE: Duration = Duration::from_secs(10);

/// A hook that panics, standing for a bug anywhere in a job.
fn fault() -> Hook {
    Box::new(|_| panic!("a fault the test planted"))
}

fn composed(text: &str) -> Composed {
    Composed {
        text: text.into(),
        press_enter: false,
    }
}

fn answer() -> (CopyDone, Receiver<Result<(), NotCopied>>) {
    let (sender, answers) = channel();
    (
        Box::new(move |result| {
            let _ = sender.send(result);
        }),
        answers,
    )
}

/// How many times the inserter recorded `event`.
fn times_recorded(world: &World, event: InsertionDiagnostic) -> usize {
    let wanted = format!("{event:?}");
    world
        .state()
        .diagnostics
        .iter()
        .filter(|line| **line == wanted)
        .count()
}

#[test]
fn a_transaction_that_panics_is_recorded_and_the_line_runs_the_next_one() {
    let world = World::new();
    let inserter: Inserter<FakeTicket> = world.inserter();
    let (failing, failing_outcome) = world.ticket(composed("first words"), true, Some(fault()));
    let (next, next_outcome) = world.ticket(composed("second words"), true, None);
    inserter.submit(failing);
    inserter.submit(next);
    assert!(
        inserter.wait_idle(PATIENCE),
        "the line is still busy after the panic"
    );
    assert!(
        failing_outcome.try_recv().is_err(),
        "the transaction that panicked reported an outcome"
    );
    assert_eq!(next_outcome.try_recv(), Ok(InsertionOutcome::Inserted));
    assert_eq!(
        times_recorded(&world, InsertionDiagnostic::InsertionPanicked),
        1
    );
    assert_eq!(
        world.state().raw.text().as_deref(),
        Some("Earlier clip"),
        "the panic came before the clipboard was touched, and the next paste put the clip back"
    );
}

#[test]
fn a_copy_that_panics_hears_not_copied_once_and_the_next_copy_runs() {
    let world = World::new();
    let inserter: Inserter<FakeTicket> = world.inserter();
    world.state().on_write = Some(fault());
    let (failing, failing_answers) = answer();
    let (next, next_answers) = answer();
    inserter.copy("First copy".to_owned(), failing);
    inserter.copy("Second copy".to_owned(), next);
    assert!(inserter.wait_idle(PATIENCE), "the line is still busy");
    assert_eq!(failing_answers.recv_timeout(PATIENCE), Ok(Err(NotCopied)));
    assert!(failing_answers.try_recv().is_err(), "answered twice");
    assert_eq!(next_answers.recv_timeout(PATIENCE), Ok(Ok(())));
    assert_eq!(times_recorded(&world, InsertionDiagnostic::CopyPanicked), 1);
    assert_eq!(world.state().raw.text().as_deref(), Some("Second copy"));
}
