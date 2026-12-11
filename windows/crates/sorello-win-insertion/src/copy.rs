//! An ordinary copy for the user (ruling A6; `windows/ARCHITECTURE.md`, "An ordinary copy"): the text written
//! plainly, as text that belongs to the user, by the same clipboard code as the pastes, on the inserter's line so it
//! never runs inside a paste.

use std::fmt;

use crate::transaction::Clipboard;

/// An ordinary copy did not put the text on the clipboard. It says nothing more: nothing more is known that the
/// user could act on.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NotCopied;

/// Hears how an ordinary copy ended, exactly once, on the insertion thread or on the thread dropping the inserter.
/// It must not wait.
pub type CopyDone = Box<dyn FnOnce(Result<(), NotCopied>) + Send>;

/// One copy waiting its turn. Dropped without running, it answers [`NotCopied`], so every copy is answered once.
pub(crate) struct CopyRequest {
    text: String,
    done: Option<CopyDone>,
}

impl CopyRequest {
    pub(crate) fn new(text: String, done: CopyDone) -> Self {
        CopyRequest {
            text,
            done: Some(done),
        }
    }

    /// Writes the text plainly, with its data and nothing that keeps it out of clipboard history, and answers.
    pub(crate) fn run(mut self, clipboard: &dyn Clipboard) {
        let written = clipboard.write(&self.text, None);
        self.answer(written.map(|_| ()).map_err(|_| NotCopied));
    }

    fn answer(&mut self, result: Result<(), NotCopied>) {
        if let Some(done) = self.done.take() {
            done(result);
        }
    }
}

impl Drop for CopyRequest {
    fn drop(&mut self) {
        self.answer(Err(NotCopied));
    }
}

impl fmt::Debug for CopyRequest {
    /// The length only: the text is the user's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CopyRequest({} bytes)", self.text.len())
    }
}
