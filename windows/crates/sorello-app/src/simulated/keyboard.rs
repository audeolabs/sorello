//! The simulated keyboard hook: presses reach the session through the app's own `TriggerSink`, as the hook's do.
//! A recording stays armed until a test answers it, it is cancelled, or another replaces it (ruling A13), and keys
//! are named from a table a test fills, with a lock key a test can move.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sorello_core::Trigger;
use sorello_core::bindings::KeyCode;
use sorello_win_shortcuts::{
    RecordingDone, RecordingResult, ShortcutStatus, TriggerSink, ValidBindings,
};

use super::{Shared, Simulation};
use crate::platform::Keyboard;

impl Simulation {
    /// Presses or releases as the keyboard hook would report it: the trigger is queued to the session. False when
    /// the hook is not running.
    pub fn press(&self, trigger: Trigger, at: Instant) -> bool {
        let state = self.keyboard.lock();
        match &state.triggers {
            Some(triggers) => {
                triggers.trigger(trigger, at);
                true
            }
            None => false,
        }
    }

    /// Presses Escape as the hook would: waits at most 50 ms for whether it discarded something. `None` when the
    /// hook is not running.
    pub fn escape(&self, at: Instant) -> Option<bool> {
        let state = self.keyboard.lock();
        state.triggers.as_ref().map(|triggers| triggers.escape(at))
    }

    /// Waits, at most `limit`, until the keyboard hook has been started. True when it has.
    pub fn wait_keyboard(&self, limit: Duration) -> bool {
        self.keyboard.wait(limit, |state| state.triggers.is_some())
    }

    /// The bindings the hook was last given, if it has been started.
    pub fn bindings(&self) -> Option<ValidBindings> {
        self.keyboard.lock().bindings
    }

    /// Whether the hook was stopped.
    pub fn keyboard_stopped(&self) -> bool {
        self.keyboard.lock().stopped
    }

    /// Whether a recording is armed: asked for, and not yet answered, cancelled or replaced.
    pub fn recording(&self) -> bool {
        self.keyboard.lock().recording.is_some()
    }

    /// Answers the armed recording with `result`, as the hook does when keys end it. False when none is armed.
    pub fn answer_recording(&self, result: RecordingResult) -> bool {
        let armed = self.keyboard.lock().recording.take();
        armed.map(|done| done(result)).is_some()
    }

    /// From now on the layout's lock key, the key that types L (`Keyboard::lock_key`), is `key`. L's scan code on a
    /// US layout until a test moves it.
    pub fn set_lock_key(&self, key: Option<KeyCode>) {
        self.keyboard.change(|state| state.lock_key = key);
    }

    /// From now on the layout calls `key` `name` (`Keyboard::key_name`). No key has a name until a test gives it one.
    pub fn name_key(&self, key: KeyCode, name: &str) {
        self.keyboard.change(|state| {
            state.names.insert(key, name.to_owned());
        });
    }
}

pub(super) struct KeyboardState {
    triggers: Option<Box<dyn TriggerSink>>,
    bindings: Option<ValidBindings>,
    stopped: bool,
    /// The recording armed, unanswered.
    recording: Option<RecordingDone>,
    /// What the layout calls each key a test named.
    names: HashMap<KeyCode, String>,
    /// The key that types L.
    lock_key: Option<KeyCode>,
}

impl KeyboardState {
    /// A hook not yet started: no bindings, no recording, no key named, and a US layout's lock key.
    pub(super) fn new() -> Self {
        KeyboardState {
            triggers: None,
            bindings: None,
            stopped: false,
            recording: None,
            names: HashMap::new(),
            // L's scan code on a US layout.
            lock_key: Some(KeyCode::new(0x26)),
        }
    }
}

pub(super) struct SimulatedKeyboard(pub(super) Arc<Shared<KeyboardState>>);

impl Keyboard for SimulatedKeyboard {
    fn start(
        &self,
        bindings: ValidBindings,
        triggers: Box<dyn TriggerSink>,
        mut status: Box<dyn FnMut(ShortcutStatus) + Send>,
    ) -> bool {
        self.0.change(|state| {
            state.triggers = Some(triggers);
            state.bindings = Some(bindings);
        });
        status(ShortcutStatus::Running);
        true
    }

    fn set_bindings(&self, bindings: ValidBindings) {
        self.0.change(|state| state.bindings = Some(bindings));
    }

    fn record_binding(&self, done: RecordingDone) {
        let mut state = self.0.lock();
        if state.triggers.is_none() {
            // Not running: answered at once, as the real hook answers.
            drop(state);
            done(RecordingResult::Cancelled);
            return;
        }
        let replaced = state.recording.replace(done);
        drop(state);
        if let Some(replaced) = replaced {
            replaced(RecordingResult::Cancelled);
        }
    }

    fn cancel_recording(&self) {
        let armed = self.0.lock().recording.take();
        if let Some(armed) = armed {
            armed(RecordingResult::Cancelled);
        }
    }

    fn set_ui_watching(&self, _watching: bool) {}

    fn retry(&self) {}

    fn system_interrupted(&self) {}

    fn lock_key(&self) -> Option<KeyCode> {
        self.0.lock().lock_key
    }

    fn key_name(&self, key: KeyCode) -> Option<String> {
        self.0.lock().names.get(&key).cloned()
    }

    fn stop(&self) {
        let mut armed = None;
        self.0.change(|state| {
            state.triggers = None;
            state.stopped = true;
            armed = state.recording.take();
        });
        if let Some(armed) = armed {
            armed(RecordingResult::Cancelled);
        }
    }
}
