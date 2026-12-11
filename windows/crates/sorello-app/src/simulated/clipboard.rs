//! The simulated clipboard for the user's own copies (ruling A6): it keeps every text copied, in memory, for a test
//! or a developer to read, and can be made to refuse. A copy keeps the real one's order (ruling A35): it waits its
//! turn on the simulated inserter's line, after a paste under way and its restore, is answered on that line's thread,
//! and is answered as not copied if the inserter stops before its turn, as `sorello-win-insertion` promises.

use std::sync::Arc;
use std::time::Duration;

use sorello_win_insertion::{CopyDone, NotCopied};

use super::insertion::SimulatedInserter;
use super::{Shared, Simulation};
use crate::platform::Clipboard;

impl Simulation {
    /// Every text copied for the user, oldest first.
    pub fn copied(&self) -> Vec<String> {
        self.clipboard.lock().copied.clone()
    }

    /// Waits, at most `limit`, until `count` texts have been copied. True when they have.
    pub fn wait_copied(&self, count: usize, limit: Duration) -> bool {
        self.clipboard
            .wait(limit, |state| state.copied.len() >= count)
    }

    /// From now on, every copy is refused (`NotCopied`), as a clipboard another program holds; `false` lets them
    /// through again.
    pub fn refuse_copies(&self, refusing: bool) {
        self.clipboard.change(|state| state.refusing = refusing);
    }
}

#[derive(Default)]
pub(super) struct ClipboardState {
    copied: Vec<String>,
    refusing: bool,
}

/// Queues each copy on the simulated inserter's line. Like the real clipboard, which holds the inserter it copies
/// through, it keeps the inserter running while the platform holds it.
pub(super) struct SimulatedClipboard(pub(super) Arc<SimulatedInserter>);

impl Clipboard for SimulatedClipboard {
    fn copy(&self, text: String, done: CopyDone) {
        self.0.copy(CopyRequest {
            text,
            done: Some(done),
        });
    }
}

/// One copy waiting its turn on the simulated line. Dropped without running (the inserter stopped first), it answers
/// [`NotCopied`], so every copy is answered exactly once, as the real one's.
pub(super) struct CopyRequest {
    text: String,
    done: Option<CopyDone>,
}

impl CopyRequest {
    /// Copies the text, or refuses it when the test says the clipboard is held, and answers, on the line's thread.
    pub(super) fn run(mut self, clipboard: &Shared<ClipboardState>) {
        let mut result = Ok(());
        let text = std::mem::take(&mut self.text);
        clipboard.change(|state| {
            if state.refusing {
                result = Err(NotCopied);
            } else {
                state.copied.push(text);
            }
        });
        if let Some(done) = self.done.take() {
            done(result);
        }
    }
}

impl Drop for CopyRequest {
    fn drop(&mut self) {
        if let Some(done) = self.done.take() {
            done(Err(NotCopied));
        }
    }
}
