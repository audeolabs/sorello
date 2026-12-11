//! Keeping a panic inside a function Windows calls (ruling W21). Rust ends the process when a panic tries to leave
//! an `extern "system"` function (a window procedure, a hook procedure, a COM callback's shim), so each such function
//! runs its body through [`contain`], which turns a panic into the function's own safe answer. A panic is still a bug;
//! it costs one operation, not the app. Portable, so its behaviour is tested on every system.

use std::panic::{self, UnwindSafe};

/// Runs `body` and returns its value. If `body` panics, runs `recover` (once) and returns its value instead: what
/// leaves Windows consistent, and a diagnostic. If `recover` panics too, returns `last` without trying anything more.
/// No panic leaves this function. A panic's payload is never read, since its message could hold text, and is leaked
/// rather than dropped, since dropping one can itself panic; a panic is rare enough for the few bytes not to matter.
pub(crate) fn contain<R>(
    body: impl FnOnce() -> R + UnwindSafe,
    recover: impl FnOnce() -> R + UnwindSafe,
    last: R,
) -> R {
    match panic::catch_unwind(body) {
        Ok(value) => value,
        Err(payload) => {
            std::mem::forget(payload);
            match panic::catch_unwind(recover) {
                Ok(value) => value,
                Err(payload) => {
                    std::mem::forget(payload);
                    last
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::panic::AssertUnwindSafe;

    use super::contain;

    #[test]
    fn a_body_that_returns_gives_its_value_and_recovery_never_runs() {
        let recovered = Cell::new(0);
        let value = contain(
            || 7,
            AssertUnwindSafe(|| {
                recovered.set(recovered.get() + 1);
                1
            }),
            0,
        );
        assert_eq!(value, 7);
        assert_eq!(recovered.get(), 0);
    }

    #[test]
    fn a_body_that_panics_gives_the_recovery_s_value_and_runs_it_once() {
        let recovered = Cell::new(0);
        let value = contain(
            || -> i32 { panic!("a fault the test planted") },
            AssertUnwindSafe(|| {
                recovered.set(recovered.get() + 1);
                1
            }),
            0,
        );
        assert_eq!(value, 1);
        assert_eq!(recovered.get(), 1);
    }

    #[test]
    fn a_recovery_that_panics_too_gives_the_last_answer() {
        let value = contain(
            || -> i32 { panic!("a fault the test planted") },
            || -> i32 { panic!("a second fault the test planted") },
            0,
        );
        assert_eq!(value, 0);
    }
}
