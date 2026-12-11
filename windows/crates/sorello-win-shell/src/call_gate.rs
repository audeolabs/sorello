//! Making blocking calls out of asynchronous ones, with an abort that may come from any thread at any time.
//!
//! The rules it keeps, for a handle `H` of an asynchronous API whose completions arrive on other threads or on the
//! calling thread itself, inside the call:
//!
//! - no call is made on the handle after it has been closed, from any thread;
//! - the handle is closed exactly once, and never while a call on it is being made;
//! - no lock is held while a call is made or the handle is closed, so a completion delivered inside either cannot
//!   deadlock;
//! - an abort wakes a waiter at once, and every later call fails.
//!
//! The gate makes the calls it is given and closes the handle itself, with the function it was made with, so the
//! whole protocol lives here and its tests exercise the code the transport runs.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// What a completed operation reported: its value (a byte count, or 0), or the system's error number.
pub(crate) type Completion = Result<u32, u32>;

/// Why a call through the gate gave no value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CallError {
    /// The gate was aborted before, during or after the call; the handle is closed or will be.
    Aborted,
    /// The call, or the operation it started, failed with this error number.
    Failed(u32),
}

struct State<H> {
    /// `None` once the handle has been taken to be closed.
    handle: Option<H>,
    in_call: bool,
    aborted: bool,
    completion: Option<Completion>,
}

/// One handle's calls, serialised against its closing.
pub(crate) struct CallGate<H, C: Fn(H)> {
    state: Mutex<State<H>>,
    changed: Condvar,
    close: C,
}

impl<H: Copy, C: Fn(H)> CallGate<H, C> {
    /// A gate for an open handle, which `close` closes when the gate is done with it.
    pub(crate) fn new(handle: H, close: C) -> CallGate<H, C> {
        CallGate {
            state: Mutex::new(State {
                handle: Some(handle),
                in_call: false,
                aborted: false,
                completion: None,
            }),
            changed: Condvar::new(),
            close,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<H>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes one asynchronous call with `issue`, then waits for the completion it started. `issue` returns `Err` with
    /// an error number when the call failed at once (and so started nothing). An abort during the call closes the
    /// handle as soon as the call returns, and the call's result is `Aborted` whatever `issue` said.
    pub(crate) fn call(&self, issue: impl FnOnce(H) -> Result<(), u32>) -> Result<u32, CallError> {
        let handle = self.begin().ok_or(CallError::Aborted)?;
        let issued = issue(handle);
        self.end()?;
        issued.map_err(CallError::Failed)?;
        match self.wait() {
            None => Err(CallError::Aborted),
            Some(Ok(value)) => Ok(value),
            Some(Err(code)) => Err(CallError::Failed(code)),
        }
    }

    /// Makes synchronous calls on the handle, which is not closed under them. `Aborted` when the gate was aborted
    /// before or during them; the handle is then closed when they return.
    pub(crate) fn query<T>(&self, calls: impl FnOnce(H) -> T) -> Result<T, CallError> {
        let handle = self.begin().ok_or(CallError::Aborted)?;
        let result = calls(handle);
        self.end()?;
        Ok(result)
    }

    /// An operation completed. Called from the completion callback, on any thread, inside a call or not.
    pub(crate) fn complete(&self, completion: Completion) {
        self.lock().completion = Some(completion);
        self.changed.notify_all();
    }

    /// Stops the gate for good: wakes any waiter, makes every later call fail, and closes the handle now, or, when a
    /// call is being made, as soon as it returns. The handle is closed once however many times this is called.
    pub(crate) fn abort(&self) {
        let handle = {
            let mut state = self.lock();
            state.aborted = true;
            if state.in_call {
                None
            } else {
                state.handle.take()
            }
        };
        self.changed.notify_all();
        if let Some(handle) = handle {
            (self.close)(handle);
        }
    }

    /// Starts a call: the handle, or `None` when the gate has been aborted or a call is already being made. Forgets
    /// any completion left from before.
    fn begin(&self) -> Option<H> {
        let mut state = self.lock();
        if state.aborted || state.in_call {
            return None;
        }
        state.completion = None;
        let handle = state.handle?;
        state.in_call = true;
        Some(handle)
    }

    /// The call has returned. When an abort came during it, closes the handle and answers `Aborted`.
    fn end(&self) -> Result<(), CallError> {
        let handle = {
            let mut state = self.lock();
            state.in_call = false;
            if !state.aborted {
                return Ok(());
            }
            state.handle.take()
        };
        if let Some(handle) = handle {
            (self.close)(handle);
        }
        Err(CallError::Aborted)
    }

    /// Waits for the operation started by the last call to complete. `None` when the gate was aborted first.
    fn wait(&self) -> Option<Completion> {
        let mut state = self.lock();
        loop {
            if state.aborted {
                return None;
            }
            if let Some(completion) = state.completion.take() {
                return Some(completion);
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// These tests stay beside the gate, though it is private: its only user is the Windows transport, which cannot run
/// here, and these are the only evidence off Windows that a request handle is never used after it is closed, never
/// closed during a call, and closed exactly once. They go through the same `call`, `query` and `abort` the transport
/// makes, with a fake handle whose `close` counts.
#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// A handle that records its closing and whether a call was being made at that moment.
    #[derive(Default)]
    struct Fake {
        closed: AtomicUsize,
        calling: AtomicBool,
        closed_during_a_call: AtomicBool,
    }

    impl Fake {
        fn gate(self: &Arc<Fake>) -> CallGate<(), impl Fn(()) + use<>> {
            let fake = Arc::clone(self);
            CallGate::new((), move |()| {
                if fake.calling.load(Ordering::SeqCst) {
                    fake.closed_during_a_call.store(true, Ordering::SeqCst);
                }
                fake.closed.fetch_add(1, Ordering::SeqCst);
            })
        }

        /// One call's body: it must find the handle open.
        fn use_handle(&self) {
            self.calling.store(true, Ordering::SeqCst);
            assert_eq!(
                self.closed.load(Ordering::SeqCst),
                0,
                "a call on a closed handle"
            );
            thread::yield_now();
            self.calling.store(false, Ordering::SeqCst);
        }

        fn closed(&self) -> usize {
            self.closed.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn a_call_gives_its_completion_value_or_error() {
        let fake = Arc::new(Fake::default());
        let gate = fake.gate();
        assert_eq!(
            gate.call(|()| {
                gate.complete(Ok(5));
                Ok(())
            }),
            Ok(5),
            "a completion delivered inside the call"
        );
        assert_eq!(
            gate.call(|()| {
                gate.complete(Err(12002));
                Ok(())
            }),
            Err(CallError::Failed(12002))
        );
        assert_eq!(fake.closed(), 0);
    }

    #[test]
    fn a_call_that_fails_at_once_waits_for_nothing_and_closes_nothing() {
        let fake = Arc::new(Fake::default());
        let gate = fake.gate();
        assert_eq!(gate.call(|()| Err(12019)), Err(CallError::Failed(12019)));
        assert_eq!(fake.closed(), 0);
        assert_eq!(gate.query(|()| 7), Ok(7), "the handle is still usable");
    }

    #[test]
    fn a_completion_from_before_is_not_taken_for_the_next_call() {
        let fake = Arc::new(Fake::default());
        let gate = Arc::new(fake.gate());
        gate.complete(Ok(9));
        let completer = {
            let gate = Arc::clone(&gate);
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(20));
                gate.complete(Ok(3));
            })
        };
        assert_eq!(gate.call(|()| Ok(())), Ok(3));
        completer.join().unwrap();
    }

    #[test]
    fn abort_while_idle_closes_at_once_and_only_once_and_refuses_every_later_call() {
        let fake = Arc::new(Fake::default());
        let gate = fake.gate();
        gate.abort();
        assert_eq!(fake.closed(), 1);
        gate.abort();
        assert_eq!(fake.closed(), 1);
        assert_eq!(
            gate.call(|()| panic!("called after abort")),
            Err(CallError::Aborted)
        );
        assert_eq!(
            gate.query(|()| panic!("called after abort")),
            Err::<(), _>(CallError::Aborted)
        );
    }

    #[test]
    fn abort_during_a_call_closes_when_the_call_returns_and_the_call_is_aborted() {
        let fake = Arc::new(Fake::default());
        let gate = fake.gate();
        let result = gate.call(|()| {
            fake.use_handle();
            fake.calling.store(true, Ordering::SeqCst);
            gate.abort();
            assert_eq!(fake.closed(), 0, "never closed while a call is made");
            fake.calling.store(false, Ordering::SeqCst);
            gate.complete(Ok(1));
            Ok(())
        });
        assert_eq!(result, Err(CallError::Aborted), "even though it completed");
        assert_eq!(fake.closed(), 1);
        assert!(!fake.closed_during_a_call.load(Ordering::SeqCst));
    }

    #[test]
    fn abort_during_a_query_closes_when_it_returns() {
        let fake = Arc::new(Fake::default());
        let gate = fake.gate();
        let result = gate.query(|()| {
            gate.abort();
            fake.closed()
        });
        assert_eq!(result, Err(CallError::Aborted));
        assert_eq!(fake.closed(), 1);
    }

    #[test]
    fn abort_wakes_a_call_waiting_for_its_completion() {
        let fake = Arc::new(Fake::default());
        let gate = Arc::new(fake.gate());
        let (answered, answer) = std::sync::mpsc::channel();
        {
            let gate = Arc::clone(&gate);
            // Detached: if the abort never wakes it, the test fails on the deadline below rather than hanging.
            thread::spawn(move || answered.send(gate.call(|()| Ok(()))));
        }
        thread::sleep(Duration::from_millis(20));
        gate.abort();
        assert_eq!(
            answer.recv_timeout(Duration::from_secs(2)),
            Ok(Err(CallError::Aborted)),
            "the waiting call must return promptly"
        );
        assert_eq!(fake.closed(), 1);
    }

    /// Calls (completed inside the call or by another thread) and aborts racing from many threads: the handle is
    /// closed exactly once, never during a call, and never used after it was closed.
    #[test]
    fn racing_calls_and_aborts_close_once_and_never_use_a_closed_handle() {
        for round in 0..200 {
            let fake = Arc::new(Fake::default());
            let gate = Arc::new(fake.gate());
            let done = Arc::new(AtomicBool::new(false));
            let completer = {
                let (gate, done) = (Arc::clone(&gate), Arc::clone(&done));
                thread::spawn(move || {
                    while !done.load(Ordering::SeqCst) {
                        gate.complete(Ok(2));
                        thread::yield_now();
                    }
                })
            };
            let caller = {
                let (gate, fake) = (Arc::clone(&gate), Arc::clone(&fake));
                thread::spawn(move || {
                    loop {
                        let result = if round % 2 == 0 {
                            gate.call(|()| {
                                fake.use_handle();
                                gate.complete(Ok(1));
                                Ok(())
                            })
                        } else {
                            gate.query(|()| fake.use_handle()).map(|()| 0)
                        };
                        match result {
                            Ok(_) => {}
                            Err(CallError::Aborted) => return,
                            Err(CallError::Failed(code)) => panic!("unexpected failure {code}"),
                        }
                    }
                })
            };
            let aborters: Vec<_> = (0..3)
                .map(|_| {
                    let gate = Arc::clone(&gate);
                    thread::spawn(move || {
                        thread::yield_now();
                        gate.abort();
                    })
                })
                .collect();
            caller.join().unwrap();
            for aborter in aborters {
                aborter.join().unwrap();
            }
            done.store(true, Ordering::SeqCst);
            completer.join().unwrap();
            assert_eq!(fake.closed(), 1);
            assert!(!fake.closed_during_a_call.load(Ordering::SeqCst));
        }
    }
}
