//! Text insertion on Windows: the paste at the cursor with the clipboard put back, the Enter key, the context read
//! from the focused field, and the app in front (`windows/ARCHITECTURE.md`, "Text insertion").
//!
//! One insertion is one transaction of seven steps, run by [`Inserter`] on a thread of its own, one at a time, in
//! the order asked. Every decision the transaction makes is plain Rust over small seams ([`Desktop`],
//! [`SystemFacts`], [`Clipboard`], [`FieldReader`], [`Clock`]), so its order, its timing and every refusal are
//! tested without Windows. The Win32 half, compiled only for Windows, gathers facts and performs what was decided:
//! the clipboard calls ([`clipboard::RawClipboard`]), the keys, UI Automation ([`field::FieldSource`]) and the
//! process reads behind [`front_app`].
//!
//! What this crate needs from the rest of the system it states as [`SystemFacts`] (is the session available, is
//! this window elevated) and as the injected-event tag given to [`Inserter::windows`]. The composition supplies
//! both.
// `unsafe` lives only in the Win32 half, where every block carries a `// SAFETY:` comment.
#![deny(unsafe_code)]

pub mod clipboard;
mod copy;
mod diagnostics;
mod errand;
pub mod field;
pub mod front_app;
pub mod gate;
pub mod keys;
pub mod limits;
mod plan;
mod ticket;
mod time;
mod transaction;
#[cfg(any(windows, test))]
mod unwind;
#[cfg(windows)]
#[allow(unsafe_code)]
mod win;
mod worker;

pub use copy::{CopyDone, NotCopied};
pub use diagnostics::InsertionDiagnostic;
pub use plan::{Plan, plan};
pub use ticket::Ticket;
pub use time::{Clock, SystemClock};
pub use transaction::{
    Clipboard, Desktop, FieldReader, Inserter, InserterParts, StartError, SystemFacts,
};
#[cfg(windows)]
pub use win::ForegroundApp;
