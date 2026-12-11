//! The Shortcuts screen, through the app's public way in (`Sorello::main`) over the simulated platform with real
//! stores in a scratch folder: each action in, the settings reopened from disk, the bindings the hook was given,
//! and the screen's next value as the surface last showed it.

mod support;

use std::path::Path;
use std::time::Duration;

use sorello_app::simulated::simulated;
use sorello_core::Diagnostics;
use sorello_core::bindings::{
    Bindings, KeyCode, ModifierChord, ModifierKey, ModifierKeys, Modifiers, ShortcutBinding,
};
use sorello_persistence::{Settings, SettingsStore};
use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};
use sorello_ui::main_window::MainAction;
use sorello_ui::screens::shortcuts::{
    DoubleTap, Recorder, Refusal, ShortcutKind, ShortcutsAction, ShortcutsValue,
};

use sorello_win_shortcuts::RecordingResult;

use support::{Recording, Running, Scratch, start};

/// Bounds a hung app thread, not a slow one.
const SOON: Duration = Duration::from_secs(10);

/// F5 with Ctrl: a binding any layout allows.
const CTRL_F5: ShortcutBinding = ShortcutBinding::Key {
    key: KeyCode::new(0x3F),
    modifiers: Modifiers::CTRL,
};

/// F6 with Ctrl and Shift.
const CTRL_SHIFT_F6: ShortcutBinding = ShortcutBinding::Key {
    key: KeyCode::new(0x40),
    modifiers: Modifiers::CTRL.union(Modifiers::SHIFT),
};

/// The simulated hook's lock key: the key that types L on a US layout.
const L: KeyCode = KeyCode::new(0x26);

fn quiet() -> Diagnostics {
    Diagnostics::new(|_| {})
}

/// Modifiers held alone.
fn chord(keys: &[ModifierKey]) -> ShortcutBinding {
    let keys: ModifierKeys = keys.iter().copied().collect();
    ShortcutBinding::Modifiers(ModifierChord::new(keys).expect("at least one modifier"))
}

/// The app on a data folder whose settings were first changed by `before`, as an earlier run (or a hand edit)
/// left them.
fn running_with(name: &str, before: impl FnOnce(&mut Settings)) -> (Scratch, Running) {
    let data = Scratch::new(name);
    {
        let (mut store, _) = SettingsStore::open(&data.0, quiet());
        store
            .update(before)
            .unwrap_or_else(|error| panic!("the settings were not written: {error:?}"));
    }
    let (platform, simulation) = simulated(None);
    let running = start(&data.0, platform, simulation);
    (data, running)
}

fn running(name: &str) -> (Scratch, Running) {
    running_with(name, |_| {})
}

fn act(running: &Running, action: ShortcutsAction) {
    running.app.main(MainAction::Shortcuts(action));
}

fn last(surface: &Recording) -> Option<ShortcutsValue> {
    surface.last_main().map(|main| main.shortcuts)
}

/// Waits until the screen's value satisfies `done`, and returns it.
fn shown(surface: &Recording, done: impl Fn(&ShortcutsValue) -> bool) -> ShortcutsValue {
    assert!(
        surface.wait(SOON, |s| last(s).is_some_and(|value| done(&value))),
        "Shortcuts never showed what was expected; last shown: {:#?}",
        last(surface)
    );
    last(surface).unwrap_or_else(|| unreachable!())
}

/// What the settings file holds now.
fn stored(data: &Path) -> Settings {
    SettingsStore::open(data, quiet()).0.settings().clone()
}

/// The bindings the keyboard hook was last given.
fn given(running: &Running) -> Bindings {
    running
        .simulation
        .bindings()
        .expect("the hook was started")
        .get()
}

/// Every action queued before this has been handled: a double-tap choice is made and seen (the app thread's inbox
/// is first in, first out). Leaves the choice at `choice`.
fn settle(running: &Running, choice: DoubleTap) -> ShortcutsValue {
    act(running, ShortcutsAction::SetDoubleTap(choice));
    shown(&running.surface, |value| value.double_tap == choice)
}

fn sided(name: ModifierName, side: Side) -> Modifier {
    Modifier {
        name,
        side: Some(side),
    }
}

fn either(name: ModifierName) -> Modifier {
    Modifier { name, side: None }
}

fn hold_default() -> KeyCombo {
    KeyCombo::new(
        vec![
            sided(ModifierName::Ctrl, Side::Left),
            sided(ModifierName::Win, Side::Left),
        ],
        None,
    )
    .expect("two modifiers")
}

/// The recorder's keys, which must be set.
fn keys(recorder: &Recorder) -> KeyCombo {
    match recorder {
        Recorder::Idle {
            keys: Some(keys), ..
        } => keys.clone(),
        other => panic!("expected a recorder showing keys, got {other:?}"),
    }
}

fn refusal(recorder: &Recorder) -> Option<Refusal> {
    match recorder {
        Recorder::Idle { refusal, .. } => *refusal,
        Recorder::Listening => panic!("expected an idle recorder"),
    }
}

/// Asserts that `combo` is `modifiers` (either side) then one key. The key's name is the keyboard layout's, which
/// this test does not pin.
fn assert_key_with(combo: &KeyCombo, modifiers: &[ModifierName]) {
    let expected = KeyCombo::new(modifiers.iter().copied().map(either).collect(), None)
        .map(|modifiers| modifiers.caps())
        .unwrap_or_default();
    let caps = combo.caps();
    assert_eq!(
        caps.len(),
        expected.len() + 1,
        "{combo:?}: modifiers then one key"
    );
    assert_eq!(caps[..expected.len()], expected[..], "{combo:?}");
    assert_eq!(
        caps[expected.len()].side,
        None,
        "{combo:?}: the key is not a modifier"
    );
}

const IDLE_UNSET: Recorder = Recorder::Idle {
    keys: None,
    refusal: None,
};

#[test]
fn a_new_installation_shows_hold_to_talks_default_and_nothing_else() {
    let (_data, running) = running("shortcuts-new");
    let value = shown(&running.surface, |_| true);
    assert_eq!(
        value,
        ShortcutsValue {
            hold: Recorder::Idle {
                keys: Some(hold_default()),
                refusal: None,
            },
            toggle: IDLE_UNSET,
            paste_again: IDLE_UNSET,
            default_hold: hold_default(),
            double_tap: DoubleTap::HandsFree,
            prompt_tag: "[dictated]".to_owned(),
        },
        "Left Ctrl + Left Windows, the rest unset, a hands-free double tap (ruling W13, the settings' defaults)"
    );
    assert!(value.listening().is_empty());
    running.app.quit();
}

#[test]
fn stored_keys_the_double_tap_and_the_prompt_tag_are_shown() {
    let (_data, running) = running_with("shortcuts-stored", |settings| {
        settings.shortcuts.hold_to_talk = Some(chord(&[ModifierKey::RightCtrl]));
        settings.shortcuts.tap_to_toggle = Some(CTRL_F5);
        settings.shortcuts.paste_again = Some(CTRL_SHIFT_F6);
        settings.double_tap = sorello_core::DoubleTap::Prompt;
        settings.prompt_tag = "[spoken aloud]".to_owned();
    });
    let value = shown(&running.surface, |_| true);

    let right_ctrl = KeyCombo::new(vec![sided(ModifierName::Ctrl, Side::Right)], None);
    assert_eq!(
        Some(keys(&value.hold)),
        right_ctrl,
        "modifiers alone keep their side"
    );
    assert_key_with(&keys(&value.toggle), &[ModifierName::Ctrl]);
    assert_key_with(
        &keys(&value.paste_again),
        &[ModifierName::Ctrl, ModifierName::Shift],
    );
    for kind in ShortcutKind::ALL {
        assert_eq!(refusal(value.recorder(kind)), None, "{kind:?}");
    }
    assert_eq!(
        value.default_hold,
        hold_default(),
        "the Undo button's keys stay the default"
    );
    assert_eq!(value.double_tap, DoubleTap::Prompt);
    assert_eq!(value.prompt_tag, "[spoken aloud]", "shown verbatim");
    running.app.quit();
}

#[test]
fn the_double_tap_choice_is_stored_and_shown() {
    let (data, running) = running("shortcuts-double-tap");
    for (choice, stored_as) in [
        (DoubleTap::Off, sorello_core::DoubleTap::Off),
        (DoubleTap::Prompt, sorello_core::DoubleTap::Prompt),
        (DoubleTap::HandsFree, sorello_core::DoubleTap::HandsFree),
    ] {
        let value = settle(&running, choice);
        assert_eq!(value.double_tap, choice);
        assert_eq!(stored(&data.0).double_tap, stored_as, "{choice:?} on disk");
    }
    // Choosing what is already chosen changes nothing.
    let before = stored(&data.0);
    let value = settle(&running, DoubleTap::HandsFree);
    assert_eq!(stored(&data.0), before);
    assert_eq!(value.double_tap, DoubleTap::HandsFree);
    running.app.quit();
}

#[test]
fn clearing_unsets_tap_to_toggle_and_paste_again() {
    let (data, running) = running_with("shortcuts-clear", |settings| {
        settings.shortcuts.tap_to_toggle = Some(CTRL_F5);
        settings.shortcuts.paste_again = Some(CTRL_SHIFT_F6);
    });
    shown(&running.surface, |value| value.toggle != IDLE_UNSET);
    assert_eq!(given(&running).tap_to_toggle, Some(CTRL_F5));

    act(&running, ShortcutsAction::Clear(ShortcutKind::TapToToggle));
    let value = shown(&running.surface, |value| value.toggle == IDLE_UNSET);
    assert_ne!(value.paste_again, IDLE_UNSET, "only the one cleared");
    let on_disk = stored(&data.0).shortcuts;
    assert_eq!(on_disk.tap_to_toggle, None);
    assert_eq!(on_disk.paste_again, Some(CTRL_SHIFT_F6));
    assert_eq!(
        given(&running).tap_to_toggle,
        None,
        "the hook stops matching it"
    );

    act(&running, ShortcutsAction::Clear(ShortcutKind::PasteAgain));
    let value = shown(&running.surface, |value| value.paste_again == IDLE_UNSET);
    assert_eq!(keys(&value.hold), hold_default(), "Hold to Talk untouched");
    assert_eq!(stored(&data.0).shortcuts, Bindings::new());
    assert_eq!(given(&running), Bindings::new());

    // Clearing what is not set changes nothing.
    act(&running, ShortcutsAction::Clear(ShortcutKind::PasteAgain));
    let value = settle(&running, DoubleTap::Off);
    assert_eq!(value.paste_again, IDLE_UNSET);
    assert_eq!(stored(&data.0).shortcuts, Bindings::new());
    running.app.quit();
}

#[test]
fn clearing_hold_to_talk_puts_its_default_back() {
    let (data, running) = running_with("shortcuts-clear-hold", |settings| {
        settings.shortcuts.hold_to_talk = Some(CTRL_F5);
    });
    let value = shown(&running.surface, |_| true);
    assert_key_with(&keys(&value.hold), &[ModifierName::Ctrl]);

    act(&running, ShortcutsAction::Clear(ShortcutKind::HoldToTalk));
    let value = shown(&running.surface, |value| {
        value.hold
            == Recorder::Idle {
                keys: Some(hold_default()),
                refusal: None,
            }
    });
    assert_eq!(value.toggle, IDLE_UNSET);
    assert_eq!(
        stored(&data.0).shortcuts.hold_to_talk,
        Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT),
        "Hold to Talk always has keys (ruling W13)"
    );
    assert_eq!(
        given(&running).hold_to_talk,
        Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT)
    );
    running.app.quit();
}

#[test]
fn a_stored_set_that_is_refused_shows_why_and_the_hook_runs_on_the_fallback() {
    let (data, running) = running_with("shortcuts-refused-set", |settings| {
        settings.shortcuts.hold_to_talk = Some(ShortcutBinding::Key {
            key: KeyCode::ESCAPE,
            modifiers: Modifiers::CTRL,
        });
        // A on its own types.
        settings.shortcuts.tap_to_toggle = Some(ShortcutBinding::Key {
            key: KeyCode::new(0x1E),
            modifiers: Modifiers::NONE,
        });
        settings.shortcuts.paste_again = Some(ShortcutBinding::Key {
            key: L,
            modifiers: Modifiers::WINDOWS,
        });
    });
    // The stored set is checked when the hook starts, with the lock key the UI thread read.
    let value = shown(&running.surface, |value| {
        ShortcutKind::ALL
            .into_iter()
            .all(|kind| refusal(value.recorder(kind)).is_some())
    });
    assert_eq!(refusal(&value.hold), Some(Refusal::Escape));
    assert_eq!(refusal(&value.toggle), Some(Refusal::TypingKey));
    assert_eq!(refusal(&value.paste_again), Some(Refusal::Reserved));
    // What is stored is shown, so the message under it explains those keys.
    assert_key_with(&keys(&value.hold), &[ModifierName::Ctrl]);
    assert_key_with(&keys(&value.toggle), &[]);
    assert_key_with(&keys(&value.paste_again), &[ModifierName::Win]);
    assert_eq!(
        given(&running),
        Bindings::new(),
        "every refused action on its default"
    );

    // Clearing one refused binding leaves the others' problems shown.
    act(&running, ShortcutsAction::Clear(ShortcutKind::PasteAgain));
    let value = shown(&running.surface, |value| value.paste_again == IDLE_UNSET);
    assert_eq!(refusal(&value.hold), Some(Refusal::Escape));
    assert_eq!(refusal(&value.toggle), Some(Refusal::TypingKey));
    assert_eq!(stored(&data.0).shortcuts.paste_again, None);

    // Hold to Talk back on its default, Tap to Toggle unset: nothing is refused any more.
    act(&running, ShortcutsAction::Clear(ShortcutKind::HoldToTalk));
    act(&running, ShortcutsAction::Clear(ShortcutKind::TapToToggle));
    let value = shown(&running.surface, |value| value.toggle == IDLE_UNSET);
    assert_eq!(
        value.hold,
        Recorder::Idle {
            keys: Some(hold_default()),
            refusal: None,
        }
    );
    assert_eq!(stored(&data.0).shortcuts, Bindings::new());
    assert_eq!(given(&running), Bindings::new());
    running.app.quit();
}

#[test]
fn keys_two_actions_share_and_a_modifier_bound_as_a_key_are_refused() {
    let (data, running) = running_with("shortcuts-shared", |settings| {
        settings.shortcuts.tap_to_toggle = Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT);
        // Left Ctrl's own scan code as the key.
        settings.shortcuts.paste_again = Some(ShortcutBinding::Key {
            key: KeyCode::new(0x1D),
            modifiers: Modifiers::ALT,
        });
    });
    let value = shown(&running.surface, |value| {
        ShortcutKind::ALL
            .into_iter()
            .all(|kind| refusal(value.recorder(kind)).is_some())
    });
    assert_eq!(
        refusal(&value.hold),
        Some(Refusal::UsedBy(ShortcutKind::TapToToggle))
    );
    assert_eq!(
        refusal(&value.toggle),
        Some(Refusal::UsedBy(ShortcutKind::HoldToTalk))
    );
    assert_eq!(refusal(&value.paste_again), Some(Refusal::Unusable));
    assert_eq!(keys(&value.toggle), hold_default());

    act(&running, ShortcutsAction::Clear(ShortcutKind::TapToToggle));
    let value = shown(&running.surface, |value| value.toggle == IDLE_UNSET);
    assert_eq!(refusal(&value.hold), None, "no longer shared");
    assert_eq!(refusal(&value.paste_again), Some(Refusal::Unusable));
    assert_eq!(stored(&data.0).shortcuts.tap_to_toggle, None);
    running.app.quit();
}

#[test]
fn hold_to_talks_default_is_refused_while_another_action_has_it() {
    let (data, running) = running_with("shortcuts-default-taken", |settings| {
        settings.shortcuts.hold_to_talk = Some(CTRL_F5);
        settings.shortcuts.tap_to_toggle = Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT);
    });
    let value = shown(&running.surface, |_| true);
    assert_eq!(refusal(&value.hold), None);
    assert_eq!(refusal(&value.toggle), None);

    // Putting Hold to Talk back on its default would give two actions the same keys: refused, nothing changes,
    // and the reason is shown under Hold to Talk.
    act(&running, ShortcutsAction::Clear(ShortcutKind::HoldToTalk));
    let value = shown(&running.surface, |value| {
        matches!(
            value.hold,
            Recorder::Idle {
                refusal: Some(_),
                ..
            }
        )
    });
    assert_eq!(
        refusal(&value.hold),
        Some(Refusal::UsedBy(ShortcutKind::TapToToggle))
    );
    assert_key_with(&keys(&value.hold), &[ModifierName::Ctrl]);
    assert_eq!(refusal(&value.toggle), None);
    assert_eq!(stored(&data.0).shortcuts.hold_to_talk, Some(CTRL_F5));
    assert_eq!(given(&running).hold_to_talk, Some(CTRL_F5));

    // Once Tap to Toggle lets them go, the refusal is gone and the default can be put back.
    act(&running, ShortcutsAction::Clear(ShortcutKind::TapToToggle));
    let value = shown(&running.surface, |value| value.toggle == IDLE_UNSET);
    assert_eq!(
        refusal(&value.hold),
        None,
        "a change made clears the last refusal"
    );
    act(&running, ShortcutsAction::Clear(ShortcutKind::HoldToTalk));
    shown(&running.surface, |value| {
        value.hold
            == Recorder::Idle {
                keys: Some(hold_default()),
                refusal: None,
            }
    });
    assert_eq!(stored(&data.0).shortcuts, Bindings::new());
    running.app.quit();
}

/// Arms `kind`'s recorder and waits until the screen shows it listening, and the hook recording.
fn record(running: &Running, kind: ShortcutKind) -> ShortcutsValue {
    act(running, ShortcutsAction::Record(kind));
    let value = shown(&running.surface, |value| value.listening() == [kind]);
    assert!(
        running.simulation.recording(),
        "the hook was asked to record"
    );
    value
}

#[test]
fn a_recorder_listens_until_the_hook_answers() {
    let (data, running) = running("shortcuts-record");
    let before = stored(&data.0);
    let value = record(&running, ShortcutKind::TapToToggle);
    assert_eq!(
        keys(&value.hold),
        hold_default(),
        "the others keep showing their keys"
    );
    assert_eq!(value.paste_again, IDLE_UNSET);

    // Still listening once everything queued has been handled: only the hook's answer ends it.
    let value = settle(&running, DoubleTap::Off);
    assert_eq!(value.listening(), [ShortcutKind::TapToToggle]);

    // The hook gives up (paused, interrupted): the recorder shows its keys again, unchanged.
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Cancelled)
    );
    let value = shown(&running.surface, |value| value.listening().is_empty());
    assert_eq!(value.toggle, IDLE_UNSET);
    assert_eq!(stored(&data.0).shortcuts, before.shortcuts);
    running.app.quit();
}

#[test]
fn recorded_keys_are_saved_and_given_to_the_hook() {
    let (data, running) = running("shortcuts-recorded");
    record(&running, ShortcutKind::TapToToggle);
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(CTRL_F5))
    );
    let value = shown(&running.surface, |value| {
        value.toggle != Recorder::Listening
    });
    assert_key_with(&keys(&value.toggle), &[ModifierName::Ctrl]);
    assert_eq!(refusal(&value.toggle), None);
    assert_eq!(stored(&data.0).shortcuts.tap_to_toggle, Some(CTRL_F5));
    assert_eq!(given(&running).tap_to_toggle, Some(CTRL_F5));

    // Hold to Talk takes modifiers alone, with their sides.
    record(&running, ShortcutKind::HoldToTalk);
    let right_alt = chord(&[ModifierKey::RightAlt]);
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(right_alt))
    );
    let value = shown(&running.surface, |value| value.hold != Recorder::Listening);
    assert_eq!(
        Some(keys(&value.hold)),
        KeyCombo::new(vec![sided(ModifierName::Alt, Side::Right)], None)
    );
    assert_eq!(stored(&data.0).shortcuts.hold_to_talk, Some(right_alt));
    assert_eq!(given(&running).hold_to_talk, Some(right_alt));
    running.app.quit();
}

#[test]
fn recorded_keys_that_cannot_be_used_are_refused_and_the_reason_shown() {
    let (data, running) = running("shortcuts-recorded-refused");
    record(&running, ShortcutKind::PasteAgain);
    let win_l = ShortcutBinding::Key {
        key: L,
        modifiers: Modifiers::WINDOWS,
    };
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(win_l))
    );
    let value = shown(&running.surface, |value| {
        value.paste_again != Recorder::Listening
    });
    assert_eq!(
        value.paste_again,
        Recorder::Idle {
            keys: None,
            refusal: Some(Refusal::Reserved),
        },
        "nothing saved, and why under the recorder"
    );
    assert_eq!(stored(&data.0).shortcuts.paste_again, None);
    assert_eq!(given(&running).paste_again, None);

    // Arming it again clears the refusal; Hold to Talk's keys are refused as taken.
    record(&running, ShortcutKind::PasteAgain);
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(
                ShortcutBinding::HOLD_TO_TALK_DEFAULT
            ))
    );
    let value = shown(&running.surface, |value| {
        value.paste_again != Recorder::Listening
    });
    assert_eq!(
        refusal(&value.paste_again),
        Some(Refusal::UsedBy(ShortcutKind::HoldToTalk))
    );
    assert_eq!(
        refusal(&value.hold),
        None,
        "the refusal is shown under the recorder refused"
    );
    assert_eq!(stored(&data.0).shortcuts, Bindings::new());

    // A usable binding then saves, and the refusal goes.
    record(&running, ShortcutKind::PasteAgain);
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(CTRL_F5))
    );
    let value = shown(&running.surface, |value| {
        value.paste_again != Recorder::Listening
    });
    assert_eq!(refusal(&value.paste_again), None);
    assert_eq!(stored(&data.0).shortcuts.paste_again, Some(CTRL_F5));
    running.app.quit();
}

#[test]
fn cancelling_a_listening_recorder_ends_the_hooks_recording() {
    let (data, running) = running("shortcuts-cancel-listening");
    record(&running, ShortcutKind::HoldToTalk);
    act(
        &running,
        ShortcutsAction::CancelRecording(ShortcutKind::HoldToTalk),
    );
    let value = shown(&running.surface, |value| value.listening().is_empty());
    assert_eq!(
        value.hold,
        Recorder::Idle {
            keys: Some(hold_default()),
            refusal: None,
        }
    );
    assert!(
        !running.simulation.recording(),
        "the hook stops reading keys"
    );
    assert!(
        !running
            .simulation
            .answer_recording(RecordingResult::Recorded(CTRL_F5))
    );
    assert_eq!(stored(&data.0).shortcuts, Bindings::new());
    running.app.quit();
}

#[test]
fn recording_another_action_replaces_the_one_listening() {
    let (data, running) = running("shortcuts-replace");
    record(&running, ShortcutKind::TapToToggle);
    record(&running, ShortcutKind::PasteAgain);
    // Asking again for the one listening keeps it listening.
    act(&running, ShortcutsAction::Record(ShortcutKind::PasteAgain));
    let value = settle(&running, DoubleTap::Off);
    assert_eq!(value.listening(), [ShortcutKind::PasteAgain]);
    assert!(running.simulation.recording());

    // The keys go to the action listening, not the one replaced.
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(CTRL_F5))
    );
    let value = shown(&running.surface, |value| value.listening().is_empty());
    assert_key_with(&keys(&value.paste_again), &[ModifierName::Ctrl]);
    assert_eq!(value.toggle, IDLE_UNSET);
    let on_disk = stored(&data.0).shortcuts;
    assert_eq!(on_disk.paste_again, Some(CTRL_F5));
    assert_eq!(on_disk.tap_to_toggle, None);
    running.app.quit();
}

#[test]
fn clearing_a_listening_recorder_cancels_it() {
    let (data, running) = running_with("shortcuts-clear-listening", |settings| {
        settings.shortcuts.tap_to_toggle = Some(CTRL_F5);
    });
    record(&running, ShortcutKind::TapToToggle);
    act(&running, ShortcutsAction::Clear(ShortcutKind::TapToToggle));
    let value = shown(&running.surface, |value| value.toggle == IDLE_UNSET);
    assert!(value.listening().is_empty());
    assert!(
        !running.simulation.recording(),
        "keys read later cannot undo the Clear"
    );
    assert!(
        !running
            .simulation
            .answer_recording(RecordingResult::Recorded(CTRL_SHIFT_F6))
    );
    assert_eq!(stored(&data.0).shortcuts.tap_to_toggle, None);
    assert_eq!(given(&running).tap_to_toggle, None);
    running.app.quit();
}

#[test]
fn cancelling_a_recorder_that_is_not_listening_changes_nothing() {
    let (data, running) = running_with("shortcuts-cancel", |settings| {
        settings.shortcuts.tap_to_toggle = Some(CTRL_F5);
    });
    let before = shown(&running.surface, |_| true);
    let bindings = given(&running);

    // Nothing listening.
    for kind in ShortcutKind::ALL {
        act(&running, ShortcutsAction::CancelRecording(kind));
    }
    // As the main window reports when Shortcuts stops being shown, after the hook has already answered.
    record(&running, ShortcutKind::HoldToTalk);
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Cancelled)
    );
    act(
        &running,
        ShortcutsAction::CancelRecording(ShortcutKind::HoldToTalk),
    );
    // A recorder other than the one listening.
    record(&running, ShortcutKind::PasteAgain);
    act(
        &running,
        ShortcutsAction::CancelRecording(ShortcutKind::TapToToggle),
    );
    let after = settle(&running, DoubleTap::Off);
    assert_eq!(
        after.listening(),
        [ShortcutKind::PasteAgain],
        "still listening"
    );
    assert!(running.simulation.recording());
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Cancelled)
    );
    let after = shown(&running.surface, |value| value.listening().is_empty());

    assert_eq!(
        ShortcutsValue {
            double_tap: before.double_tap,
            ..after
        },
        before,
        "only the double tap changed"
    );
    assert_eq!(stored(&data.0).shortcuts.tap_to_toggle, Some(CTRL_F5));
    assert_eq!(given(&running), bindings);
    running.app.quit();
}

/// Windows + X: allowed while L's key is the lock key; Windows + L's place when X's key is.
const WIN_X: ShortcutBinding = ShortcutBinding::Key {
    key: KeyCode::new(0x2D),
    modifiers: Modifiers::WINDOWS,
};

/// Ctrl and a key the layout calls `label`.
fn ctrl_and(label: &str) -> KeyCombo {
    KeyCombo::new(
        vec![either(ModifierName::Ctrl)],
        Some(KeyName {
            label: label.to_owned(),
            spoken: label.to_owned(),
        }),
    )
    .expect("a modifier and a key")
}

#[test]
fn keys_are_named_by_the_layout_last_read() {
    let (_data, running) = running_with("shortcuts-names", |settings| {
        settings.shortcuts.tap_to_toggle = Some(CTRL_F5);
    });
    // The layout read when the hook started names no key: the key shows its code.
    shown(&running.surface, |value| {
        value.toggle
            == Recorder::Idle {
                keys: Some(ctrl_and("Key 0x003F")),
                refusal: None,
            }
    });

    running.simulation.name_key(KeyCode::new(0x3F), "F5");
    running.app.read_keyboard_layout();
    shown(&running.surface, |value| {
        keys(&value.toggle) == ctrl_and("F5")
    });

    // Read again, the layout's names replace the old ones.
    running.simulation.name_key(KeyCode::new(0x3F), "Fünf");
    running.app.read_keyboard_layout();
    let value = shown(&running.surface, |value| {
        keys(&value.toggle) == ctrl_and("Fünf")
    });
    assert_eq!(value.paste_again, IDLE_UNSET);

    // A key just recorded is named at once, and one the layout does not name by its code.
    running.simulation.name_key(KeyCode::new(0x40), "F6");
    running.app.read_keyboard_layout();
    record(&running, ShortcutKind::PasteAgain);
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(CTRL_SHIFT_F6))
    );
    let value = shown(&running.surface, |value| {
        value.paste_again != Recorder::Listening
    });
    let ctrl_shift_f6 = KeyCombo::new(
        vec![either(ModifierName::Ctrl), either(ModifierName::Shift)],
        Some(KeyName {
            label: "F6".to_owned(),
            spoken: "F6".to_owned(),
        }),
    );
    assert_eq!(Some(keys(&value.paste_again)), ctrl_shift_f6);
    record(&running, ShortcutKind::HoldToTalk);
    let ctrl_f7 = ShortcutBinding::Key {
        key: KeyCode::new(0x41),
        modifiers: Modifiers::CTRL,
    };
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(ctrl_f7))
    );
    let value = shown(&running.surface, |value| value.hold != Recorder::Listening);
    assert_eq!(keys(&value.hold), ctrl_and("Key 0x0041"));
    running.app.quit();
}

#[test]
fn moving_the_lock_key_onto_a_stored_binding_refuses_it_until_it_moves_away() {
    let (data, running) = running_with("shortcuts-lock-key", |settings| {
        settings.shortcuts.tap_to_toggle = Some(WIN_X);
    });
    shown(&running.surface, |value| {
        matches!(
            value.toggle,
            Recorder::Idle {
                keys: Some(_),
                refusal: None
            }
        )
    });
    assert_eq!(given(&running).tap_to_toggle, Some(WIN_X));

    // A layout where X's key types L: Windows + that key locks the computer.
    running.simulation.set_lock_key(Some(KeyCode::new(0x2D)));
    running.app.read_keyboard_layout();
    let value = shown(&running.surface, |value| refusal(&value.toggle).is_some());
    assert_eq!(refusal(&value.toggle), Some(Refusal::Reserved));
    assert_key_with(&keys(&value.toggle), &[ModifierName::Win]);
    assert_eq!(
        given(&running).tap_to_toggle,
        None,
        "the hook runs on the fallback"
    );
    assert_eq!(
        stored(&data.0).shortcuts.tap_to_toggle,
        Some(WIN_X),
        "what is stored is kept"
    );

    // Back to a layout where it does not.
    running.simulation.set_lock_key(Some(L));
    running.app.read_keyboard_layout();
    let value = shown(&running.surface, |value| refusal(&value.toggle).is_none());
    assert_key_with(&keys(&value.toggle), &[ModifierName::Win]);
    assert_eq!(given(&running).tap_to_toggle, Some(WIN_X));
    running.app.quit();
}

#[test]
fn recorded_keys_are_checked_against_the_lock_key_last_read() {
    let (data, running) = running("shortcuts-lock-key-recorded");
    running.simulation.set_lock_key(Some(KeyCode::new(0x2D)));
    running.app.read_keyboard_layout();
    record(&running, ShortcutKind::TapToToggle);
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(WIN_X))
    );
    let value = shown(&running.surface, |value| {
        value.toggle != Recorder::Listening
    });
    assert_eq!(
        value.toggle,
        Recorder::Idle {
            keys: None,
            refusal: Some(Refusal::Reserved),
        }
    );
    assert_eq!(stored(&data.0).shortcuts.tap_to_toggle, None);

    // With the lock key back on L's key, the same keys are taken.
    running.simulation.set_lock_key(Some(L));
    running.app.read_keyboard_layout();
    record(&running, ShortcutKind::TapToToggle);
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(WIN_X))
    );
    let value = shown(&running.surface, |value| {
        value.toggle != Recorder::Listening
    });
    assert_eq!(refusal(&value.toggle), None);
    assert_eq!(stored(&data.0).shortcuts.tap_to_toggle, Some(WIN_X));
    running.app.quit();
}

/// A recorder cancelled and armed again before the hook has answered the cancel listens, and saves the keys it then
/// reads: the hook's answer to the cancelled arming (on Windows it comes from the hook's own thread, after both
/// clicks) is not taken for the new one's.
#[test]
fn a_recorder_cancelled_and_armed_again_at_once_listens_and_saves_what_it_reads() {
    let (data, running) = running("recorder-armed-again");
    settle(&running, DoubleTap::HandsFree);
    act(&running, ShortcutsAction::Record(ShortcutKind::TapToToggle));
    shown(&running.surface, |value| {
        value.toggle == Recorder::Listening
    });
    // The app thread is held inside its next drawing, so the cancel and the new arming wait in its inbox together,
    // and the cancel's answer comes after both.
    running.surface.hold();
    act(&running, ShortcutsAction::SetDoubleTap(DoubleTap::Off));
    assert!(
        running.surface.wait_held(SOON),
        "the app thread did not draw"
    );
    act(
        &running,
        ShortcutsAction::CancelRecording(ShortcutKind::TapToToggle),
    );
    act(&running, ShortcutsAction::Record(ShortcutKind::TapToToggle));
    running.surface.release();
    let value = settle(&running, DoubleTap::Prompt);
    assert!(
        running.simulation.recording(),
        "the hook is not reading keys"
    );
    assert_eq!(
        value.toggle,
        Recorder::Listening,
        "the hook reads keys for Tap to Toggle, but the screen does not say so"
    );
    assert!(
        running
            .simulation
            .answer_recording(RecordingResult::Recorded(CTRL_F5))
    );
    shown(&running.surface, |value| {
        matches!(
            value.toggle,
            Recorder::Idle {
                keys: Some(_),
                refusal: None
            }
        )
    });
    assert_eq!(stored(&data.0).shortcuts.tap_to_toggle, Some(CTRL_F5));
    assert_eq!(given(&running).tap_to_toggle, Some(CTRL_F5));
}
