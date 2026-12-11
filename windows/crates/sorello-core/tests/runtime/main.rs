//! Contract tests for the runtime (`windows/ARCHITECTURE.md`, "The session" and "Ports"), over the testkit's fakes and
//! its manual clock. Each test names its rule by its label in `windows/ARCHITECTURE.md`, section 3. One thread, no
//! sleeps, except in `run_loop.rs`, the one place the real loop runs on a real thread against the real clock.

mod basics;
mod debug;
mod exits;
mod handles;
mod remembered;
mod run_loop;
mod soak;
mod support;
mod threads;
mod timers;
