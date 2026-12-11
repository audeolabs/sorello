//! A request sent to a worker thread that the sender waits for only so long. The worker claims it before starting;
//! a sender that gives up first abandons it, and the worker then skips it. So work that missed its deadline before
//! it began never runs late. Work that began but finished after the sender gave up hands its answer back to the
//! worker, which can undo what it did (a clipboard write that landed after its failure was reported).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

const PENDING: u8 = 0;
const CLAIMED: u8 = 1;
/// The worker has committed to sending its answer; the sender will take it.
const DONE: u8 = 2;
const ABANDONED: u8 = 3;

/// The worker's half.
pub(crate) struct Errand<T> {
    state: Arc<AtomicU8>,
    reply: SyncSender<T>,
}

/// The sender's half.
pub(crate) struct Awaiting<T> {
    state: Arc<AtomicU8>,
    reply: Receiver<T>,
}

/// A new request's two halves.
pub(crate) fn errand<T>() -> (Errand<T>, Awaiting<T>) {
    let state = Arc::new(AtomicU8::new(PENDING));
    // Room for the one answer, so replying never waits.
    let (reply, answer) = sync_channel(1);
    (
        Errand {
            state: Arc::clone(&state),
            reply,
        },
        Awaiting {
            state,
            reply: answer,
        },
    )
}

impl<T> Errand<T> {
    /// True when the worker may start: the sender has not given up.
    pub(crate) fn claim(&self) -> bool {
        self.state
            .compare_exchange(PENDING, CLAIMED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Hands the answer over. `Some(value)` when the sender stopped waiting before it could take it: nobody will
    /// ever see it, and the worker decides what to do with it.
    pub(crate) fn reply(self, value: T) -> Option<T> {
        if self
            .state
            .compare_exchange(CLAIMED, DONE, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Some(value);
        }
        // The sender waits for a committed answer, so this is taken; if it is gone after all, so is the value.
        let _ = self.reply.try_send(value);
        None
    }
}

impl<T> Awaiting<T> {
    /// The answer, if it comes within `limit`. Otherwise `None`, and the request is abandoned: if it had not begun
    /// it never will, and if it is under way its answer goes back to the worker. An answer the worker committed to
    /// just as the limit passed is still taken.
    pub(crate) fn wait(self, limit: Duration) -> Option<T> {
        match self.reply.recv_timeout(limit) {
            Ok(value) => Some(value),
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => {
                if self.state.swap(ABANDONED, Ordering::AcqRel) == DONE {
                    // The worker sends right after committing, without waiting on anything.
                    self.reply.recv().ok()
                } else {
                    None
                }
            }
        }
    }
}
