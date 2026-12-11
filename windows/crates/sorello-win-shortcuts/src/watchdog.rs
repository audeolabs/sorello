//! Noticing a hook Windows removed without saying so. Every raw keyboard event should come with a hook call near
//! it; a raw event with none within [`HookWatchdog::SILENCE`] either side means the hook is gone. Raw events are
//! only counted: which key one names is never read (ruling W18).

use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HookHealth {
    Alive,
    Lost,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct HookWatchdog {
    /// The latest hook call, or the latest install.
    last_call: Option<Instant>,
    /// The first raw event not yet matched by a hook call, awaiting its check.
    pending: Option<Instant>,
}

impl HookWatchdog {
    pub const SILENCE: Duration = Duration::from_millis(500);

    /// Every hook call, Sorello's own events included.
    pub fn hook_called(&mut self, at: Instant) {
        if self.last_call.is_none_or(|last| at > last) {
            self.last_call = Some(at);
        }
    }

    /// A raw keyboard event arrived. Returns when to call [`HookWatchdog::check`], if a check is needed and none
    /// is already due. A check still pending `2 × SILENCE` after its raw event was never made (its timer could not
    /// be armed); it is dropped, so the watchdog does not stop for good.
    pub fn raw_input(&mut self, at: Instant) -> Option<Instant> {
        let due_check = self.pending.is_some_and(|raw| at < raw + 2 * Self::SILENCE);
        if due_check || self.heard_since(at) {
            return None;
        }
        self.pending = Some(at);
        Some(at + Self::SILENCE)
    }

    /// Whether the hook was called within `SILENCE` before the pending raw event, or at any time after it. Called
    /// when the check is due, so "after" is at least `SILENCE`.
    pub fn check(&mut self) -> HookHealth {
        match self.pending.take() {
            Some(raw) if !self.heard_since(raw) => HookHealth::Lost,
            _ => HookHealth::Alive,
        }
    }

    /// After the hook is installed: the silence before it does not count.
    pub fn reset(&mut self, at: Instant) {
        self.last_call = Some(at);
        self.pending = None;
    }

    fn heard_since(&self, raw: Instant) -> bool {
        let Some(last) = self.last_call else {
            return false;
        };
        match raw.checked_sub(Self::SILENCE) {
            Some(window_start) => last >= window_start,
            None => true,
        }
    }
}
