//! The mark on every input event Sorello posts (ruling W17), defined here once.

/// The `dwExtraInfo` of every keyboard event Sorello posts with `SendInput`: "SORELLO" in ASCII, most significant
/// byte first. The keyboard hook ignores events that carry it, so Sorello's own paste, Enter and mask keys never
/// trigger a shortcut. Sorello's targets are 64-bit, where `usize` holds all seven bytes.
pub const INJECTED_TAG: usize = 0x0053_4F52_454C_4C4F;
