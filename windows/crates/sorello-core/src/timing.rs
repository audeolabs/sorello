//! The session's fixed times. Kept in one place so a test names the boundary it checks instead of repeating a
//! literal.

use std::time::Duration;

/// How long a capture may take to start, including any wait for the previous capture's teardown (rule 1).
pub const CAPTURE_START: Duration = Duration::from_secs(3);
/// How long a stopped capture may take to deliver its last audio before it is aborted (rule 4).
pub const CAPTURE_DRAIN: Duration = Duration::from_secs(2);
/// The longest recording (rule 3).
pub const CAPTURE_LIMIT: Duration = Duration::from_secs(15 * 60);
/// Less audio than this is discarded without a word (rule 4): it was a tap, not speech.
pub const MINIMUM_AUDIO: Duration = Duration::from_millis(150);
/// A recording at least this long that produced no text shows the "nothing heard" notice (rule 8).
pub const NOTHING_HEARD_AFTER: Duration = Duration::from_secs(1);
/// Unless the double tap is off, a hold released sooner than this after its press is a tap (rule 5).
pub const TAP_HOLD: Duration = Duration::from_millis(300);
/// How soon after a tap's release the next Hold to Talk press must come to be the double tap's second press
/// (rule 5). Inclusive at both ends.
pub const TAP_WINDOW: Duration = Duration::from_millis(400);
/// How long an information notice stays (rule 12).
pub const INFORMATION_NOTICE: Duration = Duration::from_millis(1400);
/// How long an error notice stays (rule 12).
pub const ERROR_NOTICE: Duration = Duration::from_secs(4);
/// How long the keyboard hook waits for the session's answer to Escape before letting the key through.
pub const ESCAPE_ANSWER: Duration = Duration::from_millis(50);
/// After shutdown, how long the session still waits for the report of the paste under way, so that its Run Log
/// entry is recorded. It covers the insertion adapter's worst path to its outcome, about 4.6 s (ruling A8).
pub const PASTE_AT_QUIT: Duration = Duration::from_secs(5);
/// How long [`SessionHandle::remembered_text`](crate::SessionHandle::remembered_text) waits for the session's
/// answer before it answers nothing.
pub const REMEMBERED_TEXT_ANSWER: Duration = Duration::from_millis(200);
/// The longest a capture or speech port's `Drop` may wait, to release a device or let a worker thread go
/// (see [`Ports`](crate::Ports)).
pub const PORT_RELEASE: Duration = Duration::from_secs(1);
/// How long the composition waits, after [`SessionHandle::shutdown`](crate::SessionHandle::shutdown), for the
/// session thread to end: [`PASTE_AT_QUIT`], then the ports' drops (capture and speech [`PORT_RELEASE`] each; the
/// inserter port does not wait). Past it, the composition goes on quitting without it.
pub const SESSION_AT_QUIT: Duration = Duration::from_secs(8);
