//! How long an operation another process blocks is tried again, and what may cut that short.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// The waits of [`Patience::brief`], in milliseconds.
const BRIEF_MS: [u64; 6] = [10, 20, 40, 80, 160, 320];
/// The waits of [`Patience::long`], in milliseconds.
const LONG_MS: [u64; 9] = [10, 20, 40, 80, 160, 320, 640, 1280, 2560];
/// The longest a wait sleeps before it asks whether to stop.
const SLICE: Duration = Duration::from_millis(20);

type Stop = Arc<dyn Fn() -> bool + Send + Sync>;

/// How long an operation is tried again while another process (an indexer, a virus scanner, a backup tool) holds the
/// file it needs, and what may cut that short. Only Windows lets an open file block a read, a rename or a delete;
/// elsewhere every operation is tried once.
#[derive(Clone)]
pub struct Patience {
    waits: &'static [u64],
    stop: Option<Stop>,
}

impl Patience {
    /// Waits of 10, 20, 40, 80, 160 and 320 ms, 0.63 s in all: for a file saved while someone waits on the result
    /// (the dictionary, the settings, the macros, the Run Log).
    pub fn brief() -> Patience {
        Patience {
            waits: &BRIEF_MS,
            stop: None,
        }
    }

    /// The brief waits, then 640, 1280 and 2560 ms, 5.11 s in all: for the model, whose freshly written 100 MB file
    /// a virus scanner reads.
    pub fn long() -> Patience {
        Patience {
            waits: &LONG_MS,
            stop: None,
        }
    }

    /// The same waits, cut short once `stop` answers true: it is asked before every attempt after the first and at
    /// least every 20 ms of a wait, and then the operation is not tried again.
    pub fn giving_way_to(self, stop: impl Fn() -> bool + Send + Sync + 'static) -> Patience {
        Patience {
            waits: self.waits,
            stop: Some(Arc::new(stop)),
        }
    }

    /// Runs `operation` and returns its first success. On Windows, while it fails because another process holds a
    /// file (`ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION`, `ERROR_USER_MAPPED_FILE`), it is
    /// run again after each wait; once the waits are spent the last error is returned, and once the stop answers
    /// true an error of kind `Interrupted` is. Any other error is returned at once.
    pub fn retry<T>(&self, operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        retry_with(
            self.waits,
            &|| self.stop.as_ref().is_some_and(|stop| stop()),
            held_by_another_process,
            thread::sleep,
            operation,
        )
    }
}

impl fmt::Debug for Patience {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Patience")
            .field("total_ms", &self.waits.iter().sum::<u64>())
            .field("gives_way", &self.stop.is_some())
            .finish()
    }
}

/// [`Patience::retry`] with the classification of errors and the sleeping given, so the schedule and the stop can be
/// tested where no open file blocks anything.
fn retry_with<T>(
    waits: &[u64],
    stopped: &dyn Fn() -> bool,
    transient: fn(&io::Error) -> bool,
    mut sleep: impl FnMut(Duration),
    mut operation: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let mut waits = waits.iter();
    loop {
        let error = match operation() {
            Err(error) if transient(&error) => error,
            done => return done,
        };
        let Some(&wait) = waits.next() else {
            return Err(error);
        };
        let mut left = Duration::from_millis(wait);
        while !left.is_zero() {
            if stopped() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let step = left.min(SLICE);
            sleep(step);
            left -= step;
        }
        if stopped() {
            return Err(io::ErrorKind::Interrupted.into());
        }
    }
}

/// Whether a failure may pass once another process lets go of a file: access denied (which Windows also gives for a
/// name whose file is pending deletion), a sharing violation, a lock violation, or a file the indexer has mapped.
#[cfg(windows)]
fn held_by_another_process(error: &io::Error) -> bool {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    const USER_MAPPED_FILE: i32 = 1224;
    matches!(
        error.raw_os_error(),
        Some(ACCESS_DENIED | SHARING_VIOLATION | LOCK_VIOLATION | USER_MAPPED_FILE)
    )
}

/// Elsewhere an open file never blocks these operations.
#[cfg(not(windows))]
fn held_by_another_process(_: &io::Error) -> bool {
    false
}

/// The schedule and the stop, which only Windows exercises through the public API. These stand in for it on every
/// system; the Windows tests in `tests/folder.rs` and `VERIFICATION.md` check the classification itself.
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn held(_: &io::Error) -> bool {
        true
    }

    fn not_held(_: &io::Error) -> bool {
        false
    }

    fn blocked() -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }

    /// Runs a schedule against an operation that always fails as held; returns the attempts and every sleep.
    fn run(waits: &[u64], stop_after_ms: Option<u64>) -> (io::Result<()>, usize, Vec<Duration>) {
        let slept = RefCell::new(Vec::new());
        let attempts = Cell::new(0);
        let asleep = || slept.borrow().iter().sum::<Duration>();
        let stopped = || stop_after_ms.is_some_and(|ms| asleep() >= Duration::from_millis(ms));
        let result = retry_with(
            waits,
            &stopped,
            held,
            |d| slept.borrow_mut().push(d),
            || {
                attempts.set(attempts.get() + 1);
                blocked()
            },
        );
        let slept = slept.into_inner();
        (result, attempts.get(), slept)
    }

    #[test]
    fn a_held_file_is_tried_once_after_each_wait_then_the_last_error_is_returned() {
        for (waits, total_ms) in [(&BRIEF_MS[..], 630), (&LONG_MS[..], 5110)] {
            let (result, attempts, slept) = run(waits, None);
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(attempts, waits.len() + 1);
            assert_eq!(
                slept.iter().sum::<Duration>(),
                Duration::from_millis(total_ms)
            );
            assert!(
                slept.iter().all(|d| *d <= Duration::from_millis(20)),
                "a wait asks about stopping every 20 ms"
            );
        }
    }

    #[test]
    fn a_stop_ends_the_waiting_within_a_slice_and_tries_no_more() {
        let (result, attempts, slept) = run(&LONG_MS, Some(500));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        let asleep: Duration = slept.iter().sum();
        assert!(
            asleep >= Duration::from_millis(500) && asleep < Duration::from_millis(520),
            "{asleep:?}"
        );
        // 10 + 20 + 40 + 80 + 160 = 310 ms of waits were finished: six attempts, and none after the stop.
        assert_eq!(attempts, 6);

        // A stop that comes as a wait ends: the attempt after that wait is not made.
        let (result, attempts, slept) = run(&LONG_MS, Some(310));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(slept.iter().sum::<Duration>(), Duration::from_millis(310));
        assert_eq!(attempts, 5);
    }

    #[test]
    fn other_errors_and_successes_are_returned_at_once() {
        let slept = Cell::new(0);
        let attempts = Cell::new(0);
        let result = retry_with(
            &LONG_MS,
            &|| false,
            not_held,
            |_| slept.set(slept.get() + 1),
            || {
                attempts.set(attempts.get() + 1);
                blocked()
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!((attempts.get(), slept.get()), (1, 0));

        let attempts = Cell::new(0);
        let result = retry_with(
            &LONG_MS,
            &|| false,
            held,
            |_| {},
            || {
                attempts.set(attempts.get() + 1);
                if attempts.get() < 3 {
                    blocked().map(|()| 0)
                } else {
                    Ok(attempts.get())
                }
            },
        );
        assert_eq!(result.unwrap(), 3);
    }
}
