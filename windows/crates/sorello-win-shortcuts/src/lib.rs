//! Sorello's keyboard shortcuts on Windows: the low-level keyboard hook, matching bindings, the shortcut
//! recorder, pausing while Sorello cannot see input, and noticing a hook Windows removed. `windows/ARCHITECTURE.md`,
//! section 7, "Shortcuts", is the contract.
//!
//! Everything decided is pure and builds on every target: [`ShortcutCore`] holds every decision the shortcut
//! thread makes, and [`binding_problem`] says which bindings may be saved. The Win32 half, `Shortcuts`, exists
//! only on Windows; it owns the shortcut thread, feeds the core what the system reports and carries out what the
//! core answers.
//!
//! What it needs from the rest of the app it states as [`TriggerSink`] (the session) and [`VisibilityProbe`]
//! (the input desktop and the integrity of the window in front, which `sorello-win-shell` reads), plus the tag
//! that marks Sorello's own injected events and a call to `Shortcuts::system_interrupted` when the session is
//! locked, disconnected, logged off or about to sleep.
#![deny(unsafe_code)]

mod core;
mod keys;
mod matcher;
mod modifiers;
#[cfg(any(windows, test))]
mod unwind;
mod validation;
mod watchdog;
#[cfg(windows)]
#[allow(unsafe_code)]
mod win32;

pub use crate::core::{
    ForegroundElevation, InputDesktop, KeyVerdict, PauseReason, RecordingDone, RecordingRequest,
    ShortcutCall, ShortcutCore, ShortcutDiagnostic, ShortcutPorts, ShortcutStatus, TriggerSink,
    Visibility, VisibilityProbe,
};
pub use crate::keys::RawKey;
pub use crate::matcher::RecordingResult;
pub use crate::modifiers::{modifier_key, modifier_key_code};
pub use crate::validation::{
    BindingProblem, InvalidBindings, SystemShortcut, ValidBindings, binding_problem, types_or_edits,
};
#[cfg(windows)]
pub use crate::win32::{ShortcutSetup, Shortcuts, StartError};

/// The virtual key posted, down then up, so that releasing a Windows or Alt key opens neither Start nor a menu
/// bar. Microsoft's Virtual-Key Codes page lists `0xE8` as unassigned.
pub const MENU_MASK_VK: u16 = 0xE8;
