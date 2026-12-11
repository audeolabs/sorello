//! The user's own copies (ruling A6), made by the inserter that pastes, so a copy waits its turn behind a paste
//! and never interleaves with one (`sorello-win-insertion`, "An ordinary copy").

use std::sync::Arc;

use sorello_core::InsertionTicket;
use sorello_win_insertion::{CopyDone, Inserter};

use crate::platform::Clipboard;

/// The inserter the session pastes through, shared with the insertion part.
pub(super) struct WindowsClipboard(pub(super) Arc<Inserter<InsertionTicket>>);

impl Clipboard for WindowsClipboard {
    fn copy(&self, text: String, done: CopyDone) {
        self.0.copy(text, done);
    }
}
