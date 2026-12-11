//! The windows' actions, from the channels `sorello-ui`'s window states report on, to the app: one
//! small named thread per channel, since `std::sync::mpsc` cannot wait on several.

use std::io;
use std::sync::mpsc::Receiver;
use std::thread::{self, JoinHandle};

/// Starts a thread named `name` that hands everything `from` receives to `to`, in the order received, and ends
/// once every sender is gone. `to` runs on that thread and must return promptly. Fails only when the system
/// refuses the thread.
pub(crate) fn forward<T: Send + 'static>(
    name: &str,
    from: Receiver<T>,
    mut to: impl FnMut(T) + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new().name(name.to_owned()).spawn(move || {
        for item in from {
            to(item);
        }
    })
}
