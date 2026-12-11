//! A thread whose owner waits for it to end only so long. The clipboard thread and the field thread call into other
//! apps (a clipboard owner rendering a format, a UI Automation provider), and such a call can hang; dropping the
//! inserter must still return, so a thread that does not end in time is left to end on its own.

use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// A running thread and the signal that it has ended.
pub(crate) struct Worker {
    thread: Option<JoinHandle<()>>,
    /// Disconnected once the thread's body has returned (or unwound) and dropped everything it held. In a mutex
    /// only so the owner can be shared between threads.
    ended: Mutex<Receiver<()>>,
}

/// Starts `body` on a thread named `name`.
pub(crate) fn spawn(name: &str, body: impl FnOnce() + Send + 'static) -> std::io::Result<Worker> {
    let (signal, ended) = channel::<()>();
    let thread = thread::Builder::new().name(name.into()).spawn(move || {
        // Dropped last, after everything `body` owned.
        let _ended = signal;
        body();
    })?;
    Ok(Worker {
        thread: Some(thread),
        ended: Mutex::new(ended),
    })
}

impl Worker {
    /// Waits at most `limit` for the thread to end and joins it if it did. True when it ended; false when it is
    /// still in a call and has been left to finish by itself.
    pub(crate) fn stop_within(&mut self, limit: Duration) -> bool {
        let Some(thread) = self.thread.take() else {
            return true;
        };
        let ended = self.ended.get_mut().unwrap_or_else(PoisonError::into_inner);
        match ended.recv_timeout(limit) {
            Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
                true
            }
            Ok(()) | Err(RecvTimeoutError::Timeout) => false,
        }
    }
}
