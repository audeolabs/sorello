//! What the inserter records. Names and numbers only: never a key, text, clipboard content, window title or path.

use sorello_core::DiagnosticEvent;

use crate::clipboard::NoSnapshot;

/// Something an insertion did after its outcome was reported, or instead of what it would usually do.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InsertionDiagnostic {
    /// No copy of the clipboard was taken, so the text was written plainly and nothing will be put back.
    SnapshotSkipped(NoSnapshot),
    /// Enter was posted after the paste.
    ReturnPosted,
    /// Enter was not posted after the paste: a check failed, or the system did not take it.
    ReturnSkipped,
    /// The previous clipboard was put back; `refused` formats were left out.
    ClipboardRestored {
        /// Formats the system refused.
        refused: u32,
    },
    /// The clipboard was not put back because someone else wrote to it since.
    ClipboardLeft,
    /// The clipboard could not be opened to put it back.
    ClipboardRestoreFailed,
    /// An insertion panicked (a bug, ruling W20). Its ticket was dropped unfinished, which answers it as abandoned;
    /// the clipboard is as the transaction left it when it panicked; the line went on to the next job.
    InsertionPanicked,
    /// An ordinary copy panicked (a bug, ruling W20). It was answered as not copied; the line went on.
    CopyPanicked,
    /// The clipboard window's procedure panicked (a bug, ruling W21). The message was answered as Windows would answer
    /// one the procedure does not handle; after an errand or a render of everything owed, the clipboard was closed,
    /// and the errand under way answers nothing, so its caller sees a timeout.
    ClipboardWindowPanicked,
    /// The system took only some of the keys; the releases of keys left down were posted.
    KeysPartlyPosted {
        /// How many of the keys it took.
        inserted: u8,
    },
}

impl DiagnosticEvent for InsertionDiagnostic {}
