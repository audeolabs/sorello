//! The Mac's shortcut matching rules, on Windows key events: which event triggers what, and which events are
//! swallowed. A pure state machine; which keys are down is the normalizer's to know, and arrives with each event.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use sorello_core::{ReleaseOrigin, Trigger};

use sorello_core::bindings::{
    Bindings, KeyCode, ModifierChord, ModifierKey, ModifierKeys, Modifiers, ShortcutAction,
    ShortcutBinding,
};

use crate::TriggerSink;
use crate::keys::{KeyEvent, Transition};
use crate::modifiers::{count, intersection, modifier_key};

/// How a recording ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecordingResult {
    /// The binding pressed. It has not been validated; Settings asks [`crate::binding_problem`] before saving it.
    Recorded(ShortcutBinding),
    /// Escape was pressed, or the recording was cancelled, replaced or interrupted.
    Cancelled,
}

/// What to do with one event.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Response {
    pub consume: bool,
    pub mask_menu: bool,
    pub recording: Option<RecordingResult>,
}

#[derive(Clone, Copy)]
enum HoldSource {
    Key(KeyCode),
    Modifiers(ModifierKeys),
}

#[derive(Clone, Copy)]
struct Hold {
    source: HoldSource,
    start: Instant,
}

#[derive(Clone, Copy, Debug, Default)]
struct Recorder {
    /// Modifier keys that went down while recording, and the most of them held at once.
    pressed: ModifierKeys,
    peak: ModifierKeys,
}

#[derive(Clone)]
pub(crate) struct ShortcutMatcher {
    bindings: Bindings,
    /// Keys whose key-down was consumed: their repeats and key-up are consumed too.
    consumed_keys: HashSet<KeyCode>,
    /// Modifier keys whose going down was consumed while recording: their repeats and release are consumed too.
    consumed_modifiers: ModifierKeys,
    hold: Option<Hold>,
    recorder: Option<Recorder>,
}

impl ShortcutMatcher {
    /// How soon after a modifier-only hold starts another key turns it into a chord.
    pub const CHORD_WINDOW: Duration = Duration::from_millis(300);

    pub fn new(bindings: Bindings) -> ShortcutMatcher {
        ShortcutMatcher {
            bindings,
            consumed_keys: HashSet::new(),
            consumed_modifiers: ModifierKeys::EMPTY,
            hold: None,
            recorder: None,
        }
    }

    pub fn handle(&mut self, event: KeyEvent, at: Instant, sink: &dyn TriggerSink) -> Response {
        match (modifier_key(event.key), event.transition) {
            (Some(modifier), Transition::Down) => self.modifier_down(modifier, event, at, sink),
            (Some(modifier), Transition::Up) => self.modifier_up(modifier, event, at, sink),
            (Some(modifier), Transition::Repeat) => Response {
                consume: self.consumed_modifiers.contains(modifier),
                ..Response::default()
            },
            (None, Transition::Down) => self.key_down(event, at, sink),
            (None, Transition::Repeat) => Response {
                consume: self.consumed_keys.contains(&event.key),
                ..Response::default()
            },
            (None, Transition::Up) => self.key_up(event.key, at, sink),
        }
    }

    /// Replaces the bindings. A hold whose binding changed ends as `HoldReleased(Interrupted)`; keys already
    /// consumed still have their key-ups consumed.
    pub fn set_bindings(&mut self, bindings: Bindings, at: Instant, sink: &dyn TriggerSink) {
        let hold_changed = bindings.hold_to_talk != self.bindings.hold_to_talk;
        self.bindings = bindings;
        if hold_changed {
            self.end_hold(at, sink);
        }
    }

    /// Ends a hold as interrupted and cancels a recording; consumed keys' ups stay consumed.
    pub fn interrupt(&mut self, at: Instant, sink: &dyn TriggerSink) {
        self.end_hold(at, sink);
        self.recorder = None;
    }

    /// Starts recording the next binding. A hold in progress ends as interrupted, since its release could not be
    /// delivered.
    pub fn start_recording(&mut self, at: Instant, sink: &dyn TriggerSink) {
        self.recorder = Some(Recorder::default());
        self.end_hold(at, sink);
    }

    pub fn cancel_recording(&mut self) {
        self.recorder = None;
    }

    pub fn is_holding(&self) -> bool {
        self.hold.is_some()
    }

    pub fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }

    fn end_hold(&mut self, at: Instant, sink: &dyn TriggerSink) {
        if self.hold.take().is_some() {
            sink.trigger(Trigger::HoldReleased(ReleaseOrigin::Interrupted), at);
        }
    }

    fn key_down(&mut self, event: KeyEvent, at: Instant, sink: &dyn TriggerSink) -> Response {
        let key = event.key;
        // A fresh key-down: whatever was remembered about an earlier press of this key is over.
        self.consumed_keys.remove(&key);
        let mask_menu = masks_menu(event.modifiers);

        if self.recorder.take().is_some() {
            self.consumed_keys.insert(key);
            let recording = if key == KeyCode::ESCAPE {
                RecordingResult::Cancelled
            } else {
                RecordingResult::Recorded(ShortcutBinding::Key {
                    key,
                    modifiers: event.modifiers.sideless(),
                })
            };
            return Response {
                consume: true,
                mask_menu,
                recording: Some(recording),
            };
        }

        if key == KeyCode::ESCAPE {
            // Escape never counts as a chord's second key: during a fresh hold it cancels rather than abandons.
            let cancelled = sink.escape(at);
            if cancelled {
                self.consumed_keys.insert(key);
            }
            return Response {
                consume: cancelled,
                mask_menu: cancelled && mask_menu,
                recording: None,
            };
        }

        if let Some(Hold {
            source: HoldSource::Modifiers(_),
            start,
        }) = self.hold
            && at.saturating_duration_since(start) < Self::CHORD_WINDOW
        {
            self.hold = None;
            sink.trigger(Trigger::HoldAbandoned, at);
        }

        let pressed = ShortcutBinding::Key {
            key,
            modifiers: event.modifiers.sideless(),
        };
        let Some(action) = ShortcutAction::ALL
            .into_iter()
            .find(|action| self.bindings.binding(*action) == Some(pressed))
        else {
            return Response::default();
        };
        self.consumed_keys.insert(key);
        self.fire(action, HoldSource::Key(key), at, sink);
        Response {
            consume: true,
            mask_menu,
            recording: None,
        }
    }

    fn key_up(&mut self, key: KeyCode, at: Instant, sink: &dyn TriggerSink) -> Response {
        let consume = self.consumed_keys.remove(&key);
        if let Some(Hold {
            source: HoldSource::Key(held),
            ..
        }) = self.hold
            && held == key
        {
            self.hold = None;
            sink.trigger(Trigger::HoldReleased(ReleaseOrigin::KeyUp), at);
        }
        Response {
            consume,
            ..Response::default()
        }
    }

    fn modifier_down(
        &mut self,
        modifier: ModifierKey,
        event: KeyEvent,
        at: Instant,
        sink: &dyn TriggerSink,
    ) -> Response {
        let held = event.modifiers;
        if let Some(recorder) = &mut self.recorder {
            recorder.pressed = recorder.pressed.with(modifier);
            self.consumed_modifiers = self.consumed_modifiers.with(modifier);
            let now_held = intersection(held, recorder.pressed);
            if count(now_held) > count(recorder.peak) {
                recorder.peak = now_held;
            }
            return Response {
                consume: true,
                ..Response::default()
            };
        }
        self.consumed_modifiers = self.consumed_modifiers.without(modifier);

        if let Some(Hold {
            source: HoldSource::Modifiers(_),
            start,
        }) = self.hold
            && at.saturating_duration_since(start) < Self::CHORD_WINDOW
        {
            self.hold = None;
            sink.trigger(Trigger::HoldAbandoned, at);
        }

        if event.others_down {
            return Response::default();
        }
        let mut mask_menu = false;
        for action in ShortcutAction::ALL {
            let Some(ShortcutBinding::Modifiers(chord)) = self.bindings.binding(action) else {
                continue;
            };
            if chord.keys() == held && chord.keys().contains(modifier) {
                mask_menu |= masks_menu(chord.keys());
                self.fire(action, HoldSource::Modifiers(chord.keys()), at, sink);
            }
        }
        Response {
            mask_menu,
            ..Response::default()
        }
    }

    fn modifier_up(
        &mut self,
        modifier: ModifierKey,
        event: KeyEvent,
        at: Instant,
        sink: &dyn TriggerSink,
    ) -> Response {
        // A release balances a press consumed while recording, even after the recording ended.
        let consume = self.consumed_modifiers.contains(modifier);
        self.consumed_modifiers = self.consumed_modifiers.without(modifier);

        if let Some(recorder) = &mut self.recorder {
            // Only keys pressed since the recording began count; one held from before passes through.
            let still_held = intersection(event.modifiers, recorder.pressed);
            if still_held.is_empty() && !recorder.peak.is_empty() {
                let peak = recorder.peak;
                self.recorder = None;
                let recording = ModifierChord::new(peak)
                    .map(|chord| RecordingResult::Recorded(ShortcutBinding::Modifiers(chord)));
                return Response {
                    consume,
                    recording,
                    ..Response::default()
                };
            }
            return Response {
                consume,
                ..Response::default()
            };
        }

        if let Some(Hold {
            source: HoldSource::Modifiers(keys),
            ..
        }) = self.hold
            && keys.contains(modifier)
        {
            self.hold = None;
            sink.trigger(Trigger::HoldReleased(ReleaseOrigin::KeyUp), at);
        }
        Response {
            consume,
            ..Response::default()
        }
    }

    fn fire(
        &mut self,
        action: ShortcutAction,
        source: HoldSource,
        at: Instant,
        sink: &dyn TriggerSink,
    ) {
        match action {
            ShortcutAction::HoldToTalk => {
                if self.hold.is_none() {
                    self.hold = Some(Hold { source, start: at });
                    sink.trigger(Trigger::HoldPressed, at);
                }
            }
            ShortcutAction::TapToToggle => sink.trigger(Trigger::TogglePressed, at),
            ShortcutAction::PasteAgain => sink.trigger(Trigger::PasteAgainPressed, at),
        }
    }
}

/// Whether Windows would open Start or a menu bar when these keys are released with nothing seen in between.
fn masks_menu(keys: ModifierKeys) -> bool {
    let sideless = keys.sideless();
    sideless.contains(Modifiers::WINDOWS) || sideless.contains(Modifiers::ALT)
}
