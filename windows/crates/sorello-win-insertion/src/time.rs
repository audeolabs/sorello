//! The clock every wait of a transaction sleeps on, so tests can run the transaction on a manual clock.

use std::thread;
use std::time::Instant;

/// Monotonic time, and sleeping on it.
pub trait Clock: Send + Sync {
    /// The time now.
    fn now(&self) -> Instant;
    /// Returns once `deadline` has passed; at once if it already has.
    fn sleep_until(&self, deadline: Instant);
}

/// The real clock: [`Instant::now`] and [`thread::sleep`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep_until(&self, deadline: Instant) {
        let now = Instant::now();
        if deadline > now {
            thread::sleep(deadline - now);
        }
    }
}
