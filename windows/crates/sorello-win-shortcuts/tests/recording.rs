//! The shortcut recorder reads the next key or modifier set from the hook (Mac: RecordingTests).

mod support;

use sorello_core::bindings::{
    Bindings, ModifierChord, ModifierKey, Modifiers, ShortcutAction, ShortcutBinding,
};
use sorello_core::{ReleaseOrigin, Trigger};
use std::sync::{Arc, Mutex};

use sorello_win_shortcuts::{RecordingRequest, RecordingResult, ShortcutStatus};
use support::*;

use ModifierKey::*;
use RecordingResult::*;
use Trigger::*;

fn chord(keys: &[ModifierKey]) -> ShortcutBinding {
    ShortcutBinding::Modifiers(ModifierChord::new(keys_of(keys)).unwrap())
}

#[test]
fn a_key_with_modifiers_is_recorded_and_every_event_of_it_consumed() {
    let mut keys = Keyboard::new(Bindings::default());
    keys.record();
    assert!(keys.press(RightAlt).consume);
    assert!(keys.down(SPACE).consume);
    assert_eq!(
        keys.recordings(),
        [Recorded(ShortcutBinding::Key {
            key: key(SPACE),
            modifiers: Modifiers::ALT
        })]
    );
    assert_eq!(
        keys.core.poll_interval(),
        Some(std::time::Duration::from_secs(1)),
        "keys still down"
    );
    assert!(keys.up(SPACE).consume);
    assert!(
        keys.release(RightAlt).consume,
        "a press consumed while recording has its release consumed"
    );
    assert_eq!(keys.take(), []);
}

#[test]
fn modifier_keys_released_together_are_a_modifier_only_binding() {
    let mut keys = Keyboard::new(NONE);
    keys.record();
    keys.press(LeftCtrl);
    keys.press(LeftAlt);
    assert!(keys.release(LeftAlt).consume);
    assert_eq!(keys.recordings(), []);
    assert!(keys.release(LeftCtrl).consume);
    assert_eq!(keys.recordings(), [Recorded(chord(&[LeftCtrl, LeftAlt]))]);
}

#[test]
fn the_largest_set_held_at_once_is_recorded() {
    let mut keys = Keyboard::new(NONE);
    keys.record();
    keys.press(LeftCtrl);
    keys.press(LeftWindows);
    keys.release(LeftCtrl);
    keys.press(LeftShift);
    keys.release(LeftShift);
    keys.release(LeftWindows);
    assert_eq!(
        keys.recordings(),
        [Recorded(chord(&[LeftCtrl, LeftWindows]))]
    );
}

#[test]
fn one_modifier_alone_is_recorded_alone() {
    let mut keys = Keyboard::new(NONE);
    keys.record();
    keys.press(RightCtrl);
    keys.release(RightCtrl);
    assert_eq!(keys.recordings(), [Recorded(chord(&[RightCtrl]))]);
}

#[test]
fn the_copilot_key_is_recorded_as_f23_with_shift_and_windows() {
    let mut keys = Keyboard::new(Bindings::default());
    keys.record();
    keys.press(LeftShift);
    keys.press(LeftWindows);
    assert!(keys.down(F23).consume);
    assert_eq!(
        keys.recordings(),
        [Recorded(ShortcutBinding::Key {
            key: key(F23),
            modifiers: mods(&[Modifiers::SHIFT, Modifiers::WINDOWS])
        })]
    );
}

#[test]
fn a_consumed_modifiers_repeats_are_consumed_too() {
    let mut keys = Keyboard::new(NONE);
    keys.record();
    keys.press(LeftShift);
    keys.advance(0.5);
    assert!(keys.press(LeftShift).consume);
    keys.advance(0.03);
    assert!(keys.press(LeftShift).consume);
}

#[test]
fn nothing_triggers_while_recording_escape_included_and_escape_cancels() {
    let mut keys = Keyboard::new(Bindings::default());
    keys.answer_escape(true);
    keys.record();
    keys.press(LeftCtrl);
    keys.press(LeftWindows);
    let response = keys.down(ESC);
    assert!(response.consume);
    assert_eq!(keys.recordings(), [Cancelled]);
    assert!(keys.up(ESC).consume);
    assert!(keys.release(LeftWindows).consume);
    assert!(keys.release(LeftCtrl).consume);
    assert_eq!(keys.take(), []);
    keys.press(LeftCtrl);
    keys.press(LeftWindows);
    assert_eq!(
        keys.take(),
        [HoldPressed],
        "matching resumes after the recording"
    );
}

#[test]
fn a_modifier_held_from_before_passes_through_and_does_not_end_it() {
    let mut keys = Keyboard::new(NONE);
    keys.press(LeftShift);
    keys.record();
    assert!(!keys.release(LeftShift).consume);
    assert_eq!(keys.recordings(), []);
    keys.press(RightShift);
    keys.release(RightShift);
    assert_eq!(keys.recordings(), [Recorded(chord(&[RightShift]))]);
}

#[test]
fn a_key_repeating_from_before_is_not_recorded() {
    let mut keys = Keyboard::new(NONE);
    keys.down(A);
    keys.record();
    assert!(!keys.down(A).consume);
    assert_eq!(keys.recordings(), []);
    assert!(keys.down(T).consume, "still recording");
}

#[test]
fn starting_to_record_ends_a_hold_as_interrupted() {
    let mut keys = Keyboard::new(Bindings::default());
    keys.press(LeftCtrl);
    keys.press(LeftWindows);
    keys.record();
    assert_eq!(
        keys.take(),
        [HoldPressed, HoldReleased(ReleaseOrigin::Interrupted)]
    );
    assert!(
        !keys.release(LeftWindows).consume,
        "it went down before recording: its release passes"
    );
}

#[test]
fn cancelling_answers_cancelled_and_keeps_key_state_balanced() {
    let mut keys = Keyboard::new(NONE);
    keys.record();
    keys.press(LeftAlt);
    keys.core.cancel_recording();
    assert_eq!(keys.recordings(), [Cancelled]);
    assert!(keys.release(LeftAlt).consume);
    keys.core.cancel_recording();
    assert_eq!(keys.recordings(), [], "answered once");
}

#[test]
fn a_new_recording_cancels_the_one_waiting() {
    let mut keys = Keyboard::new(NONE);
    keys.record();
    keys.record();
    assert_eq!(keys.recordings(), [Cancelled]);
    keys.press(RightCtrl);
    keys.release(RightCtrl);
    assert_eq!(keys.recordings(), [Recorded(chord(&[RightCtrl]))]);
}

#[test]
fn an_interruption_cancels_the_recording() {
    let mut keys = Keyboard::new(NONE);
    keys.record();
    keys.system_interrupted();
    assert_eq!(keys.recordings(), [Cancelled]);
    assert!(!keys.down(T).consume, "no longer recording");
}

#[test]
fn recording_without_a_running_hook_answers_cancelled_at_once() {
    let mut keys = Keyboard::not_installed(NONE, 0);
    keys.record();
    assert_eq!(keys.recordings(), [Cancelled]);

    let mut keys = Keyboard::new(NONE);
    keys.probe(ELEVATED);
    assert_eq!(
        keys.core.status(),
        ShortcutStatus::Paused(sorello_win_shortcuts::PauseReason::ElevatedApp)
    );
    keys.record();
    assert_eq!(keys.recordings(), [Cancelled]);
}

#[test]
fn shutting_down_cancels_the_recording() {
    let mut keys = Keyboard::new(NONE);
    keys.record();
    let now = keys.now();
    keys.core.shut_down(now);
    assert_eq!(keys.recordings(), [Cancelled]);
}

#[test]
fn the_action_the_binding_is_for_does_not_matter_to_the_recorder() {
    let bindings = with(
        Bindings::default(),
        ShortcutAction::PasteAgain,
        Some(chord(&[RightCtrl])),
    );
    let mut keys = Keyboard::new(bindings);
    keys.record();
    keys.press(RightCtrl);
    keys.release(RightCtrl);
    assert_eq!(keys.take(), [], "an existing binding does not trigger");
    assert_eq!(keys.recordings(), [Recorded(chord(&[RightCtrl]))]);
}

/// A request whose answers land in a shared list.
fn request() -> (RecordingRequest, Arc<Mutex<Vec<RecordingResult>>>) {
    let answers = Arc::new(Mutex::new(Vec::new()));
    let kept = answers.clone();
    let request = RecordingRequest::new(Box::new(move |result| kept.lock().unwrap().push(result)));
    (request, answers)
}

#[test]
fn a_request_dropped_unanswered_answers_cancelled_once() {
    let (request, answers) = request();
    drop(request);
    assert_eq!(*answers.lock().unwrap(), [Cancelled]);
}

#[test]
fn a_core_dropped_while_recording_answers_cancelled_once() {
    let mut keys = Keyboard::new(NONE);
    let (request, answers) = request();
    let now = keys.now();
    keys.core.record_binding(request, now);
    drop(keys);
    assert_eq!(*answers.lock().unwrap(), [Cancelled]);
}

/// One way a recording can end, named.
type Ending = (&'static str, fn(&mut Keyboard));

#[test]
fn every_way_a_recording_ends_answers_exactly_once() {
    let endings: [Ending; 7] = [
        ("recorded", |keys| {
            keys.down(F23);
        }),
        ("escape", |keys| {
            keys.down(ESC);
        }),
        ("cancelled", |keys| keys.core.cancel_recording()),
        ("replaced", |keys| keys.record()),
        ("interrupted", |keys| keys.system_interrupted()),
        ("paused", |keys| keys.probe(ELEVATED)),
        ("shut down", |keys| {
            let now = keys.now();
            keys.core.shut_down(now);
        }),
    ];
    for (name, end) in endings {
        let mut keys = Keyboard::new(NONE);
        let (request, answers) = request();
        let now = keys.now();
        keys.core.record_binding(request, now);
        end(&mut keys);
        // Everything that could answer it again.
        keys.core.cancel_recording();
        keys.system_interrupted();
        let now = keys.now();
        keys.core.shut_down(now);
        drop(keys);
        assert_eq!(
            answers.lock().unwrap().len(),
            1,
            "{name}: answered exactly once"
        );
    }
}
