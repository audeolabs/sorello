//! Whether anything may be posted, and whether the target is still the one noted (steps 2, 4 and 6).

use sorello_core::ClipboardReason;

/// Ctrl, Alt, Shift and the Windows keys as read at one moment. Sides are not told apart: either one held counts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct HeldModifiers {
    /// Either Ctrl.
    pub ctrl: bool,
    /// Either Alt.
    pub alt: bool,
    /// Either Shift.
    pub shift: bool,
    /// Either Windows key. Guarded because Win+V opens clipboard history and Win+Ctrl+V is another shortcut.
    pub win: bool,
}

impl HeldModifiers {
    /// True when any guarded modifier is down.
    pub const fn any(self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }
}

/// A top-level window, by its handle's value. Handles are reused, so a window is only ever compared together with
/// its process, as a [`Foreground`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct WindowId(pub usize);

/// The window in front and the process that owns it. Equal only when both are equal (ruling W10).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Foreground {
    /// Its handle.
    pub window: WindowId,
    /// The ID of the process that created it.
    pub pid: u32,
}

/// Whether a window's process runs at a higher integrity level than Sorello's, as the system adapter reads it
/// (ruling W16).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Elevation {
    /// Above Sorello's level: Windows drops the keys Sorello would post there, without telling anyone.
    Elevated,
    /// At or below Sorello's level.
    NotElevated,
    /// The level could not be read.
    Unknown,
}

impl Elevation {
    /// Whether keys may be posted to it. Insertion treats an unknown level as elevated (ruling W16): a wrong guess
    /// must never lose text.
    pub const fn allows_injection(self) -> bool {
        matches!(self, Elevation::NotElevated)
    }
}

/// The window in front with its elevation, read together.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FrontWindow {
    /// The window and its process.
    pub foreground: Foreground,
    /// Its process's elevation.
    pub elevation: Elevation,
}

/// Everything the gate looks at, read at one moment.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Gate {
    /// The user's session can take input: unlocked, connected, the input desktop is Sorello's, not suspending.
    pub session_available: bool,
    /// The window in front; `None` when there is none (the system reports none while activation changes).
    pub front: Option<FrontWindow>,
    /// The guarded modifiers.
    pub held: HeldModifiers,
}

/// Why nothing may be posted now, whatever the target, checked in this order: the session (`ScreenLocked`), an
/// elevated or unreadable window in front (`TargetElevated`), then, with `check_modifiers`, a held modifier
/// (`ModifiersStillDown`). The order matters: the modifiers read as up both on another desktop and behind an
/// elevated window. No window in front is not a reason here; it fails [`post_check`] as `TargetChanged`.
pub fn blocking_reason(gate: &Gate, check_modifiers: bool) -> Option<ClipboardReason> {
    if !gate.session_available {
        return Some(ClipboardReason::ScreenLocked);
    }
    if let Some(front) = gate.front
        && !front.elevation.allows_injection()
    {
        return Some(ClipboardReason::TargetElevated);
    }
    if check_modifiers && gate.held.any() {
        return Some(ClipboardReason::ModifiersStillDown);
    }
    None
}

/// How the field read at step 2 compares now.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FieldCheck {
    /// No field was read, so there is nothing to compare: the paste is a best effort into the same window.
    NotRead,
    /// It still has focus (and, where asked, the same selection).
    Same,
    /// It lost focus, changed selection, became a password field, or could not be checked in time.
    Changed,
}

/// What steps 4 and 6 decided.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PostCheck {
    /// Post the keys.
    Post,
    /// Post nothing, for this reason.
    Blocked(ClipboardReason),
}

/// Steps 4 and 6: [`blocking_reason`] first; then the window in front must be `prepared` (which must exist) and the
/// field must not have changed, or it is `TargetChanged`.
pub fn post_check(
    prepared: Option<Foreground>,
    now: &Gate,
    field: FieldCheck,
    check_modifiers: bool,
) -> PostCheck {
    if let Some(reason) = blocking_reason(now, check_modifiers) {
        return PostCheck::Blocked(reason);
    }
    let same_window =
        matches!((prepared, now.front), (Some(noted), Some(front)) if noted == front.foreground);
    if same_window && field != FieldCheck::Changed {
        PostCheck::Post
    } else {
        PostCheck::Blocked(ClipboardReason::TargetChanged)
    }
}
