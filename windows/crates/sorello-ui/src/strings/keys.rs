//! Key names as Windows writes them (ui.md, 4.3).

/// Cap and inline names of the modifiers: Win, Ctrl, Alt, Shift.
pub const SHORT: [&str; 4] = ["Win", "Ctrl", "Alt", "Shift"];
/// Spoken names of the modifiers.
pub const LONG: [&str; 4] = ["Windows", "Control", "Alt", "Shift"];
/// The small side word on a sided modifier's cap.
pub const LEFT_CAP: &str = "left";
/// See [`LEFT_CAP`].
pub const RIGHT_CAP: &str = "right";
/// A sided modifier inline or spoken: "Left Ctrl".
pub fn left(name: &str) -> String {
    format!("Left {name}")
}
/// See [`left`].
pub fn right(name: &str) -> String {
    format!("Right {name}")
}
/// A shortcut that is not set.
pub const NOT_SET: &str = "Not set";
