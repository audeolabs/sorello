//! The pill (ui.md, 2). Its notices' words come from `sorello-core` (ruling S8).

/// The wait's words while the model prepares.
pub const PREPARING_MODEL: &str = "Preparing model";
/// The pill's Stop control.
pub const STOP: &str = "Stop dictation";
/// The pill's Cancel control.
pub const CANCEL: &str = "Cancel dictation";
/// What the listening pill says to a screen reader (the level is never exposed).
pub const LISTENING: &str = "Listening";
/// What the waiting pill says to a screen reader.
pub const TRANSCRIBING: &str = "Transcribing";

/// The elapsed time as the pill writes it: "m:ss", minutes unbounded ("0:12", "12:30", "100:00").
pub fn elapsed(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
