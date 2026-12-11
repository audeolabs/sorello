//! Step 3: what the transaction does with what `compose` returned, decided before the clipboard is touched.

use sorello_core::{ClipboardReason, Composed};

/// What the transaction does after composing.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Plan {
    /// No text and no Enter: `NothingToInsert`, and nothing is touched.
    NothingToInsert,
    /// Clipboard-only route with text: write it plainly and report `LeftOnClipboard(reason)`.
    LeaveOnClipboard(ClipboardReason),
    /// Clipboard-only route with Enter alone: `Failed(CommandNotPosted)`, and nothing is written.
    CommandNotPosted,
    /// Cursor route with text: steps 4 to 7, then Enter when asked.
    Paste {
        /// Press Enter after the paste.
        press_enter: bool,
    },
    /// Cursor route with Enter alone: step 4's checks, then Enter. The clipboard is not touched.
    ReturnAlone,
}

/// Empty text and no Enter is `NothingToInsert` on either route; otherwise the route decides.
pub fn plan(clipboard_only: Option<ClipboardReason>, composed: &Composed) -> Plan {
    let has_text = !composed.text.is_empty();
    match (clipboard_only, has_text, composed.press_enter) {
        (_, false, false) => Plan::NothingToInsert,
        (Some(reason), true, _) => Plan::LeaveOnClipboard(reason),
        (Some(_), false, true) => Plan::CommandNotPosted,
        (None, true, press_enter) => Plan::Paste { press_enter },
        (None, false, true) => Plan::ReturnAlone,
    }
}
