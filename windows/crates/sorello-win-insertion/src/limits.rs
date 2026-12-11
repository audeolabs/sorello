//! Every wait and bound of an insertion, in one place.

use std::time::Duration;

/// Step 1: how long to wait for Ctrl, Alt, Shift and Windows to come up.
pub const MODIFIER_WAIT_LIMIT: Duration = Duration::from_secs(1);
/// Step 1: how often the modifiers are read while waiting.
pub const MODIFIER_POLL: Duration = Duration::from_millis(10);
/// Step 6: the delay between the paste and Enter, so the app has taken the paste first.
pub const RETURN_DELAY: Duration = Duration::from_millis(80);
/// Step 7: the delay after the destination reads the text before the clipboard is put back.
pub const RESTORE_AFTER_READ: Duration = Duration::from_millis(150);
/// Step 7: the latest the clipboard is put back, counted from the paste.
pub const RESTORE_LIMIT: Duration = Duration::from_secs(1);
/// The most UTF-16 units of context kept on each side of the selection.
pub const CONTEXT_SPAN: usize = 16;
/// The most UTF-16 units requested from a provider for one side. A reply this long is discarded.
pub const CONTEXT_READ_CAP: usize = 64;
/// The whole bounded read of the focused field, or one confirmation of it, finishes within this or gives nothing.
pub const FIELD_DEADLINE: Duration = Duration::from_millis(300);
/// UI Automation's connection and transaction timeouts, in milliseconds.
pub const UIA_TIMEOUT_MS: u32 = 250;
/// How long opening the clipboard is retried while another window holds it.
pub const CLIPBOARD_OPEN_LIMIT: Duration = Duration::from_millis(300);
/// How often opening the clipboard is retried.
pub const CLIPBOARD_OPEN_RETRY: Duration = Duration::from_millis(10);
/// The snapshot gives up after this, and nothing is restored.
pub const SNAPSHOT_DEADLINE: Duration = Duration::from_secs(1);
/// How long the insertion thread waits for any other clipboard operation (a write, keeping the text, a restore).
/// It covers the open's retries and a fresh snapshot taken inside a write. Past it the operation is abandoned.
pub const CLIPBOARD_JOB_LIMIT: Duration = Duration::from_secs(2);
/// How long dropping the inserter waits for its clipboard thread, and then its field thread, to end once asked. A
/// thread still in a call into another app after that is left to end on its own, so quitting is never held up by a
/// hung app.
pub const THREAD_STOP_LIMIT: Duration = Duration::from_secs(1);
/// The largest clipboard copied to be put back, in bytes of data.
pub const SNAPSHOT_BYTE_LIMIT: u64 = 32 * 1024 * 1024;
