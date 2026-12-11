//! The simulated inserter: one transaction at a time on a thread of its own, composing with the target's cursor
//! context and recording what it would have pasted, promptly, slowly or not until released; and the app in front.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use sorello_core::{ClipboardReason, Destination, InsertionOutcome, InsertionTicket};
use sorello_win_insertion::front_app::FrontApp;

use super::clipboard::{ClipboardState, CopyRequest};
use super::{Pasted, Shared, Simulation, Target};
use crate::platform::{FrontApps, Insertion};

/// How long a dropped inserter waits at most for the transaction under way: about the insertion adapter's own worst
/// teardown (9.6 s on a hung clipboard owner; the core contract's "Quitting").
const TEARDOWN: Duration = Duration::from_secs(10);

impl Simulation {
    /// The window in front from now on.
    pub fn set_target(&self, target: Target) {
        *self.target.lock().unwrap_or_else(PoisonError::into_inner) = target;
    }

    /// Every transaction the inserter carried out, in order.
    pub fn pasted(&self) -> Vec<Pasted> {
        self.inserter.lock().pasted.clone()
    }

    /// Waits, at most `limit`, until the inserter has carried out `count` transactions. True when it has.
    pub fn wait_pasted(&self, count: usize, limit: Duration) -> bool {
        self.inserter
            .wait(limit, |state| state.pasted.len() >= count)
    }

    /// Transactions begun from now on take `report` after composing before they tell the ticket the outcome (the
    /// paste being posted), then `restore` more before the inserter is idle (the clipboard being put back). Neither
    /// wait can be cut short, as a real transaction's cannot (rule 6c). `Duration::ZERO` for both (the default) is
    /// prompt.
    pub fn slow_pastes(&self, report: Duration, restore: Duration) {
        self.inserter.change(|state| {
            state.report = report;
            state.restore = restore;
        });
    }

    /// From now on, a transaction composes and then neither tells the ticket nor lets the inserter go idle until
    /// [`Simulation::release_pastes`]: an inserter that never answers.
    pub fn hang_pastes(&self) {
        self.inserter.change(|state| state.hung = true);
    }

    /// A transaction held by [`Simulation::hang_pastes`] carries on, and later ones do not hang.
    pub fn release_pastes(&self) {
        self.inserter.change(|state| state.hung = false);
    }

    /// Waits, at most `limit`, until the inserter's line is idle: every transaction and copy asked of it so far has
    /// finished, restore included, and each copy has been answered. True when it is.
    pub fn wait_inserter_idle(&self, limit: Duration) -> bool {
        self.inserter
            .wait(limit, |state| !state.busy && state.waiting.is_empty())
    }

    /// Waits, at most `limit`, until a transaction has composed its text and not yet told the ticket the outcome:
    /// a paste under way. True when one is.
    pub fn wait_pasting(&self, limit: Duration) -> bool {
        self.inserter.wait(limit, |state| state.unreported)
    }
}

/// What the line runs, one at a time, in the order asked: a transaction, or an ordinary copy (ruling A35).
enum Job {
    Insert(InsertionTicket),
    Copy(CopyRequest),
}

pub(super) struct InserterState {
    waiting: VecDeque<Job>,
    busy: bool,
    pasted: Vec<Pasted>,
    /// The inserter was dropped: its thread ends once the line is empty.
    closing: bool,
    /// A transaction has composed and not yet told its ticket.
    unreported: bool,
    report: Duration,
    restore: Duration,
    hung: bool,
}

impl InserterState {
    /// A prompt inserter with nothing queued.
    pub(super) fn new() -> Self {
        Self {
            waiting: VecDeque::new(),
            busy: false,
            pasted: Vec::new(),
            closing: false,
            unreported: false,
            report: Duration::ZERO,
            restore: Duration::ZERO,
            hung: false,
        }
    }
}

/// One transaction at a time on a thread of its own, composing with the target's context, as the real inserter.
pub(super) struct SimulatedInserter {
    pub(super) state: Arc<Shared<InserterState>>,
}

impl SimulatedInserter {
    pub(super) fn start(simulation: &Simulation) -> Self {
        let state = Arc::clone(&simulation.inserter);
        let target = Arc::clone(&simulation.target);
        let clipboard: Arc<Shared<ClipboardState>> = Arc::clone(&simulation.clipboard);
        let worker = Arc::clone(&state);
        // A thread that cannot start leaves tickets waiting; the session's quit bound still holds.
        let _ = thread::Builder::new()
            .name("simulated-insertion".into())
            .spawn(move || {
                loop {
                    let job = {
                        let guard = worker.lock();
                        let mut guard = worker
                            .changed
                            .wait_while(guard, |state| state.waiting.is_empty() && !state.closing)
                            .unwrap_or_else(PoisonError::into_inner);
                        let Some(job) = guard.waiting.pop_front() else {
                            return;
                        };
                        guard.busy = true;
                        job
                    };
                    match job {
                        Job::Insert(ticket) => transact(ticket, &target, &worker),
                        Job::Copy(request) => request.run(&clipboard),
                    }
                    worker.change(|state| state.busy = false);
                }
            });
        Self { state }
    }

    /// Queues a copy behind everything asked of the line before it; once the inserter has stopped, answers it as not
    /// copied, outside the line's lock.
    pub(super) fn copy(&self, request: CopyRequest) {
        let mut request = Some(request);
        self.state.change(|state| {
            if !state.closing
                && let Some(request) = request.take()
            {
                state.waiting.push_back(Job::Copy(request));
            }
        });
        drop(request);
    }
}

/// One transaction: where the text goes, the ticket composed for it, the outcome told after the paste's time, and
/// the clipboard's restore.
fn transact(mut ticket: InsertionTicket, target: &Mutex<Target>, state: &Shared<InserterState>) {
    let target = target
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let destination = if target.elevated {
        Destination::Clipboard(ClipboardReason::TargetElevated)
    } else {
        Destination::Cursor(target.context)
    };
    let composed = ticket.compose(&destination);
    let outcome = match (&destination, composed.text.is_empty(), composed.press_enter) {
        (_, true, false) => InsertionOutcome::NothingToInsert,
        (Destination::Clipboard(reason), _, _) => InsertionOutcome::LeftOnClipboard(*reason),
        (Destination::Cursor(_), _, _) => InsertionOutcome::Inserted,
    };
    let (report, restore) = {
        // An inserter that never answers holds here until it is released.
        let mut guard = state.lock();
        guard.unreported = true;
        state.changed.notify_all();
        let guard = state
            .changed
            .wait_while(guard, |state| state.hung)
            .unwrap_or_else(PoisonError::into_inner);
        (guard.report, guard.restore)
    };
    thread::sleep(report);
    ticket.finish(outcome);
    state.change(|state| {
        state.unreported = false;
        state.pasted.push(Pasted {
            destination,
            composed,
            outcome,
        });
    });
    thread::sleep(restore);
}

impl Drop for SimulatedInserter {
    /// As the insertion adapter's own: drops the transactions and copies not yet begun (each ticket unfinished, each
    /// copy answered as not copied) and waits for the one under way, for at most [`TEARDOWN`].
    fn drop(&mut self) {
        let mut dropped = VecDeque::new();
        self.state.change(|state| {
            state.closing = true;
            dropped = std::mem::take(&mut state.waiting);
        });
        drop(dropped);
        self.state.wait(TEARDOWN, |state| !state.busy);
    }
}

impl Insertion for SimulatedInserter {
    fn submit(&self, ticket: InsertionTicket) {
        self.state
            .change(|state| state.waiting.push_back(Job::Insert(ticket)));
    }

    fn wait_idle(&self, limit: Duration) -> bool {
        self.state
            .wait(limit, |state| !state.busy && state.waiting.is_empty())
    }
}

pub(super) struct SimulatedFront(pub(super) Arc<Mutex<Target>>);

impl FrontApps for SimulatedFront {
    fn read(&self) -> Option<FrontApp> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .app
            .clone()
    }
}
