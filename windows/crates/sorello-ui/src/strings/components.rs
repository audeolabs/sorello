//! What the shared controls say for themselves (ui.md, 1.4). Everything a control shows that names the caller's
//! data (a title, a placeholder, a button's name) is the caller's and comes in as an argument.

/// A recorder listening for keys: what its well shows.
pub const PRESS_KEYS: &str = "Press keys\u{2026}";
/// A recorder's accessible name: "Hold to Talk shortcut".
pub fn shortcut(title: &str) -> String {
    format!("{title} shortcut")
}
/// A listening recorder's accessible value.
pub const RECORDING: &str = "Recording. Press the new keys.";
/// What pressing an idle recorder's well does.
pub const RECORDS: &str = "Records a new shortcut";
/// What pressing a listening recorder's well does.
pub const CANCELS_RECORDING: &str = "Cancels recording";
