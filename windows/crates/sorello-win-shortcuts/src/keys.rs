//! Turning hook calls into key events. The hook tells only which key moved and whether it went up; this module
//! keeps which keys are down, infers repeats from that, takes modifier sides from key codes, and sets aside
//! events that are not the user's keys.

use std::fmt;

use sorello_core::bindings::{KeyCode, ModifierKeys};

use crate::modifiers::modifier_key;

/// One hook call, as the callback read it from `KBDLLHOOKSTRUCT`. Every field is passed as Windows gave it, except
/// that a zero scan code has been replaced by `MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX)`, whose `0xE0` high byte
/// marks an extended key.
///
/// Its `Debug` output names no field: which key moved is what the user typed (ruling W18).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RawKey {
    /// `vkCode`.
    pub vk: u32,
    /// `scanCode`, before the extended flag is folded in.
    pub scan: u32,
    /// `flags`: `LLKHF_EXTENDED`, `LLKHF_INJECTED`, `LLKHF_UP` and the rest.
    pub flags: u32,
    /// `time`, in milliseconds, wrapping. Used only to tell a repeat from a fresh press.
    pub time_ms: u32,
    /// `dwExtraInfo`.
    pub extra_info: usize,
}

impl fmt::Debug for RawKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RawKey { .. }")
    }
}

// KBDLLHOOKSTRUCT flag bits, from the structure's page on learn.microsoft.com (and `windows` 0.62's LLKHF_*).
/// `LLKHF_EXTENDED`.
const EXTENDED: u32 = 0x01;
/// `LLKHF_INJECTED`.
const INJECTED: u32 = 0x10;
/// `LLKHF_UP`.
const UP: u32 = 0x80;

/// `VK_PACKET`: a Unicode character with no key behind it (Virtual-Key Codes).
const VK_PACKET: u32 = 0xE7;

/// `SCANCODE_SIMULATED` (`FAKE_KEYSTROKE >> 16`, in the Windows Driver Kit's kbd.h): the bit Windows sets in the scan
/// code of a key event it makes up itself. The left Ctrl it adds to Right Alt on AltGr layouts reads `0x21D`, and the
/// Shift it lifts and restores around a keypad key when Num Lock is on reads `0x22A` or `0x236` (observed by other hook
/// authors, not documented by Microsoft; `VERIFICATION.md`, sorello-win-shortcuts, S4 and S5). No physical key's scan
/// code has it, nor does `MapVirtualKeyW`'s `0xE0`/`0xE1` form.
const SIMULATED: u32 = 0x200;

/// The key code a scan code names. `scan`'s low byte is the make code; an `0xE0` high byte (as
/// `MapVirtualKeyW` reports it) or `extended` marks an extended key. `None` when the make code is zero.
pub(crate) const fn key_code(scan: u32, extended: bool) -> Option<KeyCode> {
    let make = (scan & 0xFF) as u16;
    if make == 0 {
        return None;
    }
    let extended = extended || scan & 0xFF00 == 0xE000;
    Some(KeyCode::new(if extended { 0xE000 | make } else { make }))
}

/// What a key did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Transition {
    Down,
    Repeat,
    Up,
}

/// A key event after normalization, with the state of the keyboard after it.
#[derive(Clone, Copy)]
pub(crate) struct KeyEvent {
    pub key: KeyCode,
    pub transition: Transition,
    /// Every modifier key down after the event.
    pub modifiers: ModifierKeys,
    /// Whether any key that is not a modifier is down after the event.
    pub others_down: bool,
}

/// What the normalizer made of one hook call.
#[derive(Clone, Copy)]
pub(crate) enum Reading {
    /// Carries Sorello's tag and is marked injected: Sorello's own. Passed on; the matcher never sees it.
    Sorello,
    /// No physical key: `VK_PACKET`, no scan code, or an event Windows made up (AltGr's Ctrl, a Num Lock Shift).
    /// Passed on.
    Ignored,
    Event(KeyEvent),
}

/// One key the normalizer has seen go down and not come up.
#[derive(Clone, Copy)]
struct Seen {
    key: KeyCode,
    /// The event time of its last down or repeat.
    last_ms: u32,
    /// Whether it is believed held. An interruption clears this but keeps `last_ms`, because the key-up may have
    /// been hidden from the hook while the key's repeats were not.
    held: bool,
}

/// The keys seen down: which are believed held, and when each last went down or repeated.
#[derive(Clone, Default)]
pub(crate) struct KeyNormalizer {
    seen: Vec<Seen>,
}

impl KeyNormalizer {
    /// A key-down this long or more after the same key's last down or repeat is a fresh press; sooner, it is a
    /// repeat, even across an interruption.
    ///
    /// Why 1.5 s: the longest gap between a held key's events under Windows' keyboard settings is the repeat delay,
    /// which SystemParametersInfo documents as 0 to 3, "approximately 250 ms" to "approximately 1 second", "may
    /// vary depending on the hardware"; the slowest repeat rate is "approximately 2.5 repetitions per second"
    /// (400 ms), off by "as much as 20%" (480 ms). 1.5 s leaves half again the longest delay. It does not cover
    /// Filter Keys, whose repeat delay and interval go up to 20,000 ms (FILTERKEYS, Remarks): no constant can, since
    /// a window that long would also make a real re-press after an interruption read as a repeat for 20 s. Under
    /// Filter Keys with a delay past 1.5 s, a held key's first repeat is read as a fresh press (contract, "Reading
    /// an event"; `VERIFICATION.md`, sorello-win-shortcuts, S29).
    pub const REPEAT_GAP_MS: u32 = 1_500;

    pub fn read(&mut self, raw: &RawKey, tag: usize) -> Reading {
        if raw.extra_info == tag && raw.flags & INJECTED != 0 {
            return Reading::Sorello;
        }
        if raw.vk == VK_PACKET || raw.scan & SIMULATED != 0 {
            return Reading::Ignored;
        }
        let Some(key) = key_code(raw.scan, raw.flags & EXTENDED != 0) else {
            return Reading::Ignored;
        };
        let now = raw.time_ms;
        // Keys an interruption let go of are kept only while a repeat of them could still come.
        self.seen
            .retain(|seen| seen.held || seen.key == key || !is_stale(seen.last_ms, now));
        let known = self.seen.iter().position(|seen| seen.key == key);
        let transition = if raw.flags & UP != 0 {
            if let Some(index) = known {
                self.seen.swap_remove(index);
            }
            Transition::Up
        } else {
            let last_ms = known.map(|index| self.seen[index].last_ms);
            let repeat = is_repeat(last_ms, now);
            match known {
                Some(index) => {
                    let seen = &mut self.seen[index];
                    seen.last_ms = now;
                    seen.held = true;
                }
                None => self.seen.push(Seen {
                    key,
                    last_ms: now,
                    held: true,
                }),
            }
            if repeat {
                Transition::Repeat
            } else {
                Transition::Down
            }
        };
        Reading::Event(KeyEvent {
            key,
            transition,
            modifiers: self.modifiers(),
            others_down: self.held().any(|key| modifier_key(key).is_none()),
        })
    }

    /// Forgets which keys are held, after anything that may have hidden key-ups from the hook. When each last went
    /// down or repeated is kept, so a key still held is recognised by its next repeat.
    pub fn forget(&mut self) {
        for seen in &mut self.seen {
            seen.held = false;
        }
    }

    pub fn has_keys_down(&self) -> bool {
        self.held().next().is_some()
    }

    fn held(&self) -> impl Iterator<Item = KeyCode> + '_ {
        self.seen
            .iter()
            .filter(|seen| seen.held)
            .map(|seen| seen.key)
    }

    fn modifiers(&self) -> ModifierKeys {
        self.held()
            .filter_map(modifier_key)
            .fold(ModifierKeys::EMPTY, ModifierKeys::with)
    }
}

/// Whether a key-down at `now_ms` repeats the same key's last down or repeat, at `last_ms` (event times, wrapping), or
/// `None` when the core has no record of the key going down. The one place this is decided. The system's own "this key
/// was already down" fact, once `VERIFICATION.md`'s row S32 (sorello-win-shortcuts) has passed on Windows, joins here
/// as one more argument: a key the system had down is a repeat whatever the core recorded.
fn is_repeat(last_ms: Option<u32>, now_ms: u32) -> bool {
    last_ms.is_some_and(|last_ms| !is_stale(last_ms, now_ms))
}

/// Whether no repeat of an event at `last_ms` can still come at `now_ms`.
fn is_stale(last_ms: u32, now_ms: u32) -> bool {
    now_ms.wrapping_sub(last_ms) >= KeyNormalizer::REPEAT_GAP_MS
}
