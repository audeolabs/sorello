//! The Win32 half: it gathers facts and performs what the portable half decided. Nothing here decides anything a
//! test on the Mac could check instead. Every `unsafe` block says why it is sound.

mod clipboard;
mod desktop;
mod front_app;
mod process;
mod uia;

use std::sync::Arc;

use sorello_core::{Diagnostics, InsertionTicket};

pub use front_app::ForegroundApp;

use crate::field::FieldWorker;
use crate::time::{Clock, SystemClock};
use crate::transaction::{Inserter, InserterParts, StartError, SystemFacts};

impl Inserter<InsertionTicket> {
    /// The app's inserter: the system clipboard on a thread of its own with a message-only owner window, keys
    /// posted with `SendInput` carrying `injected_tag` in `dwExtraInfo` (ruling W17), and the focused field read
    /// through UI Automation on a thread of its own. `system` says whether the session is available and whether a
    /// window is elevated.
    pub fn windows(
        system: Box<dyn SystemFacts>,
        injected_tag: usize,
        diagnostics: Diagnostics,
    ) -> Result<Inserter<InsertionTicket>, StartError> {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let clipboard = clipboard::ClipboardThread::start(Arc::clone(&clock), diagnostics.clone())?;
        let field = FieldWorker::start(uia::UiaSource::create, Arc::clone(&clock))?;
        Inserter::new(InserterParts {
            desktop: Box::new(desktop::Win32Desktop::new(injected_tag)),
            system,
            clipboard: Box::new(clipboard),
            field: Box::new(field),
            clock,
            diagnostics,
        })
    }
}
