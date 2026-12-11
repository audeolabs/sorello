//! Drives a `ShortcutCore` the way the hook callback does, with invented key events and a manual clock, and keeps
//! what it delivered.
#![allow(dead_code)]

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sorello_core::bindings::{
    Bindings, KeyCode, ModifierKey, ModifierKeys, Modifiers, ShortcutAction, ShortcutBinding,
};
use sorello_core::{Diagnostics, Trigger};
pub use sorello_win_shortcuts::modifier_key_code;
use sorello_win_shortcuts::{
    ForegroundElevation, InputDesktop, KeyVerdict, RawKey, RecordingRequest, RecordingResult,
    ShortcutCore, ShortcutPorts, ShortcutStatus, TriggerSink, ValidBindings, Visibility,
};

/// The tag the composition hands over in these tests: "SORELLO" in ASCII.
pub const TAG: NonZeroUsize = NonZeroUsize::new(0x0053_4F52_454C_4C4F).unwrap();

// KBDLLHOOKSTRUCT flags.
pub const EXTENDED: u32 = 0x01;
pub const INJECTED: u32 = 0x10;
pub const UP: u32 = 0x80;

// Key codes (Set 1 make codes; 0xE0 prefix as 0xE000).
pub const ESC: u16 = 0x0001;
pub const SPACE: u16 = 0x0039;
pub const T: u16 = 0x0014;
pub const V: u16 = 0x002F;
pub const A: u16 = 0x001E;
pub const E: u16 = 0x0012;
pub const L: u16 = 0x0026;
pub const DOWN: u16 = 0xE050;
pub const F23: u16 = 0x006E;

#[derive(Default)]
pub struct Shared {
    pub triggers: Mutex<Vec<(Trigger, Instant)>>,
    pub statuses: Mutex<Vec<ShortcutStatus>>,
    pub diagnostics: Mutex<Vec<String>>,
    pub recordings: Mutex<Vec<RecordingResult>>,
    /// What the session answers to Escape.
    pub escape_answer: AtomicBool,
}

struct Sink(Arc<Shared>);

impl TriggerSink for Sink {
    fn trigger(&self, trigger: Trigger, at: Instant) {
        self.0.triggers.lock().unwrap().push((trigger, at));
    }

    fn escape(&self, at: Instant) -> bool {
        self.0
            .triggers
            .lock()
            .unwrap()
            .push((Trigger::CancelPressed, at));
        self.0.escape_answer.load(Ordering::SeqCst)
    }
}

pub const VISIBLE: Visibility = Visibility {
    input_desktop: InputDesktop::Ours,
    foreground: ForegroundElevation::NotElevated,
};
pub const ELEVATED: Visibility = Visibility {
    input_desktop: InputDesktop::Ours,
    foreground: ForegroundElevation::Elevated,
};
pub const SECURE_DESKTOP: Visibility = Visibility {
    input_desktop: InputDesktop::Elsewhere,
    foreground: ForegroundElevation::NotElevated,
};
pub const UNKNOWN_LEVEL: Visibility = Visibility {
    input_desktop: InputDesktop::Ours,
    foreground: ForegroundElevation::Unknown,
};

pub struct Keyboard {
    pub core: ShortcutCore,
    pub shared: Arc<Shared>,
    origin: Instant,
    elapsed: Duration,
    /// `KBDLLHOOKSTRUCT.time` at `origin`.
    time_base: u32,
}

impl Keyboard {
    /// A running core (the hook installed) with these bindings, which the test means to be valid.
    pub fn new(bindings: Bindings) -> Keyboard {
        Keyboard::from_valid(valid(bindings))
    }

    /// A running core with a set already validated.
    pub fn from_valid(bindings: ValidBindings) -> Keyboard {
        let mut keys = Keyboard::not_installed_valid(bindings, 1_000_000);
        let now = keys.now();
        keys.core.hook_installed(Ok(()), now);
        keys
    }

    /// A core whose hook has not been reported yet, with the hook's clock at `time_base` now.
    pub fn not_installed(bindings: Bindings, time_base: u32) -> Keyboard {
        Keyboard::not_installed_valid(valid(bindings), time_base)
    }

    fn not_installed_valid(bindings: ValidBindings, time_base: u32) -> Keyboard {
        let shared = Arc::new(Shared::default());
        let statuses = shared.clone();
        let diagnostics = shared.clone();
        let core = ShortcutCore::new(
            bindings,
            TAG,
            ShortcutPorts {
                triggers: Box::new(Sink(shared.clone())),
                status: Box::new(move |status| statuses.statuses.lock().unwrap().push(status)),
                diagnostics: Diagnostics::new(move |event| {
                    diagnostics
                        .diagnostics
                        .lock()
                        .unwrap()
                        .push(format!("{event:?}"))
                }),
            },
        );
        Keyboard {
            core,
            shared,
            origin: Instant::now(),
            elapsed: Duration::ZERO,
            time_base,
        }
    }

    pub fn now(&self) -> Instant {
        self.origin + self.elapsed
    }

    pub fn advance(&mut self, seconds: f64) {
        self.elapsed += Duration::from_secs_f64(seconds);
    }

    pub fn answer_escape(&self, cancelled: bool) {
        self.shared.escape_answer.store(cancelled, Ordering::SeqCst);
    }

    /// The hook's own clock now.
    pub fn time_ms(&self) -> u32 {
        self.time_base.wrapping_add(self.elapsed.as_millis() as u32)
    }

    pub fn send(&mut self, raw: RawKey) -> KeyVerdict {
        let now = self.now();
        self.core.on_key(raw, now)
    }

    /// The hook call a physical key makes.
    pub fn raw(&self, code: u16, up: bool) -> RawKey {
        let extended = code & 0xFF00 == 0xE000;
        RawKey {
            vk: virtual_key(code),
            scan: u32::from(code & 0xFF),
            flags: if extended { EXTENDED } else { 0 } | if up { UP } else { 0 },
            time_ms: self.time_ms(),
            extra_info: 0,
        }
    }

    /// A key goes down, or repeats if it is already down.
    pub fn down(&mut self, code: u16) -> KeyVerdict {
        let raw = self.raw(code, false);
        self.send(raw)
    }

    pub fn up(&mut self, code: u16) -> KeyVerdict {
        let raw = self.raw(code, true);
        self.send(raw)
    }

    pub fn press(&mut self, key: ModifierKey) -> KeyVerdict {
        self.down(modifier_key_code(key).get())
    }

    pub fn release(&mut self, key: ModifierKey) -> KeyVerdict {
        self.up(modifier_key_code(key).get())
    }

    /// Takes the triggers delivered since the last call.
    pub fn take(&self) -> Vec<Trigger> {
        std::mem::take(&mut *self.shared.triggers.lock().unwrap())
            .into_iter()
            .map(|(trigger, _)| trigger)
            .collect()
    }

    /// Takes the triggers with their times.
    pub fn take_timed(&self) -> Vec<(Trigger, Instant)> {
        std::mem::take(&mut *self.shared.triggers.lock().unwrap())
    }

    pub fn statuses(&self) -> Vec<ShortcutStatus> {
        std::mem::take(&mut *self.shared.statuses.lock().unwrap())
    }

    pub fn diagnostics(&self) -> Vec<String> {
        std::mem::take(&mut *self.shared.diagnostics.lock().unwrap())
    }

    pub fn recordings(&self) -> Vec<RecordingResult> {
        std::mem::take(&mut *self.shared.recordings.lock().unwrap())
    }

    /// Starts recording; the result lands in `recordings()`.
    pub fn record(&mut self) {
        let shared = self.shared.clone();
        let now = self.now();
        self.core.record_binding(
            RecordingRequest::new(Box::new(move |result| {
                shared.recordings.lock().unwrap().push(result)
            })),
            now,
        );
    }

    pub fn set_bindings(&mut self, bindings: Bindings) {
        let now = self.now();
        self.core.set_bindings(valid(bindings), now);
    }

    pub fn probe(&mut self, seen: Visibility) {
        let now = self.now();
        self.core.on_probe(seen, now);
    }

    pub fn system_interrupted(&mut self) {
        let now = self.now();
        self.core.system_interrupted(now);
    }
}

/// A plausible virtual key for each key the tests use; the core reads it only to spot `VK_PACKET`.
fn virtual_key(code: u16) -> u32 {
    match code {
        0x001D => 0xA2,
        0xE01D => 0xA3,
        0x002A => 0xA0,
        0x0036 => 0xA1,
        0x0038 => 0xA4,
        0xE038 => 0xA5,
        0xE05B => 0x5B,
        0xE05C => 0x5C,
        ESC => 0x1B,
        SPACE => 0x20,
        T => 0x54,
        V => 0x56,
        A => 0x41,
        E => 0x45,
        L => 0x4C,
        DOWN => 0x28,
        F23 => 0x86,
        _ => 0x00,
    }
}

/// `bindings` as the core takes them. Every test means its bindings to be valid, the lock key unknown.
pub fn valid(bindings: Bindings) -> ValidBindings {
    ValidBindings::new(bindings, None).expect("the test's bindings are valid")
}

pub fn key(code: u16) -> KeyCode {
    KeyCode::new(code)
}

/// No action bound.
pub const NONE: Bindings = Bindings {
    hold_to_talk: None,
    tap_to_toggle: None,
    paste_again: None,
};

/// `bindings` with `action`'s binding replaced.
pub fn with(
    mut bindings: Bindings,
    action: ShortcutAction,
    binding: Option<ShortcutBinding>,
) -> Bindings {
    match action {
        ShortcutAction::HoldToTalk => bindings.hold_to_talk = binding,
        ShortcutAction::TapToToggle => bindings.tap_to_toggle = binding,
        ShortcutAction::PasteAgain => bindings.paste_again = binding,
    }
    bindings
}

pub fn keys_of(keys: &[ModifierKey]) -> ModifierKeys {
    keys.iter().copied().collect()
}

pub fn mods(modifiers: &[Modifiers]) -> Modifiers {
    modifiers
        .iter()
        .fold(Modifiers::NONE, |all, one| all.union(*one))
}
