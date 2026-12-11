//! The Mac matcher's rules (Tests/MacPlatformTests/Input/ShortcutMatcherTests.swift), on Windows key events. Fn
//! becomes Left Ctrl + Left Windows, Hold to Talk's default.

mod support;

use sorello_core::bindings::{
    Bindings, ModifierChord, ModifierKey, Modifiers, ShortcutAction, ShortcutBinding,
};
use sorello_core::{ReleaseOrigin, Trigger};
use support::*;

use ModifierKey::*;
use Trigger::*;

const KEY_UP: Trigger = HoldReleased(ReleaseOrigin::KeyUp);
const INTERRUPTED: Trigger = HoldReleased(ReleaseOrigin::Interrupted);

fn chord(keys: &[ModifierKey]) -> ShortcutBinding {
    ShortcutBinding::Modifiers(ModifierChord::new(keys_of(keys)).unwrap())
}

fn combo(code: u16, modifiers: Modifiers) -> ShortcutBinding {
    ShortcutBinding::Key {
        key: key(code),
        modifiers,
    }
}

fn hold(binding: ShortcutBinding) -> Bindings {
    with(NONE, ShortcutAction::HoldToTalk, Some(binding))
}

fn toggle(binding: ShortcutBinding) -> Bindings {
    with(NONE, ShortcutAction::TapToToggle, Some(binding))
}

fn alt_space() -> ShortcutBinding {
    combo(SPACE, Modifiers::ALT)
}

fn ctrl_t() -> ShortcutBinding {
    combo(T, Modifiers::CTRL)
}

/// Presses Left Ctrl, then Left Windows.
fn press_default(keys: &mut Keyboard) {
    keys.press(LeftCtrl);
    keys.press(LeftWindows);
}

fn release_default(keys: &mut Keyboard) {
    keys.release(LeftWindows);
    keys.release(LeftCtrl);
}

mod modifier_hold {
    use super::*;

    #[test]
    fn the_default_is_left_ctrl_and_left_windows() {
        assert_eq!(Bindings::default(), hold(chord(&[LeftCtrl, LeftWindows])));
        assert_eq!(Bindings::default().tap_to_toggle, None);
        assert_eq!(Bindings::default().paste_again, None);
    }

    #[test]
    fn the_default_starts_on_the_second_key_in_either_order_and_consumes_nothing() {
        for (first, second) in [(LeftCtrl, LeftWindows), (LeftWindows, LeftCtrl)] {
            let mut keys = Keyboard::new(Bindings::default());
            assert!(!keys.press(first).consume);
            assert_eq!(keys.take(), []);
            assert!(!keys.press(second).consume);
            assert_eq!(keys.take(), [HoldPressed]);
            keys.advance(2.0);
            assert!(!keys.release(second).consume);
            assert_eq!(keys.take(), [KEY_UP]);
            assert!(!keys.release(first).consume);
            assert_eq!(keys.take(), []);
        }
    }

    #[test]
    fn the_hold_and_its_release_carry_the_times_they_happened() {
        let mut keys = Keyboard::new(Bindings::default());
        press_default(&mut keys);
        let pressed = keys.now();
        keys.advance(1.5);
        keys.release(LeftCtrl);
        let released = keys.now();
        assert_eq!(
            keys.take_timed(),
            [(HoldPressed, pressed), (KEY_UP, released)]
        );
    }

    #[test]
    fn another_key_within_the_chord_window_abandons_the_hold_and_reaches_the_app() {
        let mut keys = Keyboard::new(Bindings::default());
        press_default(&mut keys);
        keys.advance(0.29);
        assert!(!keys.down(E).consume);
        assert_eq!(keys.take(), [HoldPressed, HoldAbandoned]);
        keys.up(E);
        release_default(&mut keys);
        assert_eq!(keys.take(), [], "an abandoned hold has no release");
    }

    #[test]
    fn another_modifier_within_the_chord_window_abandons_the_hold() {
        let mut keys = Keyboard::new(Bindings::default());
        press_default(&mut keys);
        keys.advance(0.1);
        keys.press(LeftShift);
        assert_eq!(keys.take(), [HoldPressed, HoldAbandoned]);
        keys.release(LeftShift);
        release_default(&mut keys);
        assert_eq!(keys.take(), []);
    }

    #[test]
    fn a_key_after_the_chord_window_leaves_the_hold_running() {
        let mut keys = Keyboard::new(Bindings::default());
        press_default(&mut keys);
        keys.advance(0.31);
        keys.down(A);
        keys.up(A);
        keys.press(LeftShift);
        assert_eq!(keys.take(), [HoldPressed]);
        keys.release(LeftWindows);
        assert_eq!(
            keys.take(),
            [KEY_UP],
            "the release matches the press despite Shift"
        );
        keys.release(LeftShift);
        keys.release(LeftCtrl);
        assert_eq!(keys.take(), []);
    }

    #[test]
    fn after_an_abandoned_chord_only_a_fresh_press_triggers() {
        let mut keys = Keyboard::new(Bindings::default());
        press_default(&mut keys);
        keys.down(E);
        keys.up(E);
        assert_eq!(keys.take(), [HoldPressed, HoldAbandoned]);
        keys.advance(1.0);
        keys.release(LeftWindows);
        keys.press(LeftWindows);
        assert_eq!(keys.take(), [HoldPressed]);
    }

    #[test]
    fn it_matches_only_exactly_its_keys() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.press(LeftShift);
        press_default(&mut keys);
        keys.release(LeftShift);
        assert_eq!(keys.take(), [], "releasing Shift is not a fresh press");
        release_default(&mut keys);
        assert_eq!(keys.take(), []);
    }

    #[test]
    fn it_does_not_match_while_another_key_is_held() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.down(A);
        press_default(&mut keys);
        assert_eq!(keys.take(), []);
        release_default(&mut keys);
        keys.up(A);
        press_default(&mut keys);
        assert_eq!(keys.take(), [HoldPressed]);
    }

    #[test]
    fn sides_are_tracked_per_physical_key() {
        let mut keys = Keyboard::new(hold(chord(&[RightAlt])));
        keys.press(LeftAlt);
        keys.release(LeftAlt);
        assert_eq!(keys.take(), [], "Left Alt is not Right Alt");
        keys.press(RightAlt);
        keys.press(LeftAlt);
        assert_eq!(keys.take(), [HoldPressed, HoldAbandoned]);
    }

    #[test]
    fn releasing_the_other_side_of_the_same_modifier_does_not_end_the_hold() {
        let mut keys = Keyboard::new(hold(chord(&[RightCtrl])));
        keys.press(RightCtrl);
        keys.advance(1.0);
        keys.press(LeftCtrl);
        keys.release(LeftCtrl);
        assert_eq!(keys.take(), [HoldPressed]);
        keys.release(RightCtrl);
        assert_eq!(keys.take(), [KEY_UP]);
    }

    #[test]
    fn a_two_key_binding_ends_when_either_key_comes_up() {
        let mut keys = Keyboard::new(Bindings::default());
        press_default(&mut keys);
        keys.advance(1.0);
        keys.release(LeftCtrl);
        assert_eq!(keys.take(), [HoldPressed, KEY_UP]);
        keys.release(LeftWindows);
        assert_eq!(keys.take(), []);
    }

    #[test]
    fn a_held_modifier_repeating_triggers_nothing_more() {
        let mut keys = Keyboard::new(Bindings::default());
        press_default(&mut keys);
        for _ in 0..40 {
            keys.advance(0.033);
            assert!(
                !keys.press(LeftWindows).consume,
                "a repeat of the binding passes on"
            );
        }
        assert_eq!(keys.take(), [HoldPressed]);
        keys.release(LeftWindows);
        assert_eq!(keys.take(), [KEY_UP]);
    }

    #[test]
    fn escape_during_a_fresh_hold_cancels_rather_than_abandons() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.answer_escape(true);
        press_default(&mut keys);
        keys.advance(0.1);
        assert!(keys.down(ESC).consume);
        assert_eq!(keys.take(), [HoldPressed, CancelPressed]);
        assert!(keys.up(ESC).consume);
        keys.release(LeftWindows);
        assert_eq!(
            keys.take(),
            [KEY_UP],
            "the session ignores a release with no hold"
        );
    }
}

mod key_bindings {
    use super::*;

    #[test]
    fn a_key_hold_consumes_its_down_repeats_and_up() {
        let mut keys = Keyboard::new(hold(alt_space()));
        keys.press(LeftAlt);
        assert!(keys.down(SPACE).consume);
        assert_eq!(keys.take(), [HoldPressed]);
        assert!(keys.down(SPACE).consume);
        assert!(keys.down(SPACE).consume);
        assert_eq!(keys.take(), [], "auto-repeat triggers nothing");
        assert!(keys.up(SPACE).consume);
        assert_eq!(keys.take(), [KEY_UP]);
    }

    #[test]
    fn releasing_the_modifier_first_does_not_stop_the_key_ending_the_hold() {
        let mut keys = Keyboard::new(hold(alt_space()));
        keys.press(RightAlt);
        keys.down(SPACE);
        keys.release(RightAlt);
        assert_eq!(keys.take(), [HoldPressed]);
        assert!(keys.up(SPACE).consume);
        assert_eq!(keys.take(), [KEY_UP]);
    }

    #[test]
    fn modifiers_must_match_exactly_and_the_bare_key_passes_through() {
        let mut keys = Keyboard::new(toggle(alt_space()));
        assert!(!keys.down(SPACE).consume);
        assert!(!keys.up(SPACE).consume);
        keys.press(LeftAlt);
        keys.press(LeftShift);
        assert!(!keys.down(SPACE).consume);
        assert!(!keys.up(SPACE).consume);
        assert_eq!(keys.take(), []);
    }

    #[test]
    fn either_side_of_a_modifier_satisfies_a_key_binding() {
        let mut keys = Keyboard::new(toggle(alt_space()));
        keys.press(RightAlt);
        keys.down(SPACE);
        keys.up(SPACE);
        assert_eq!(keys.take(), [TogglePressed]);
    }

    #[test]
    fn toggle_triggers_once_per_fresh_key_down() {
        let mut keys = Keyboard::new(toggle(ctrl_t()));
        keys.press(LeftCtrl);
        keys.down(T);
        keys.down(T);
        keys.up(T);
        keys.down(T);
        keys.up(T);
        assert_eq!(keys.take(), [TogglePressed, TogglePressed]);
    }

    #[test]
    fn paste_again_is_its_own_trigger() {
        let binding = combo(V, mods(&[Modifiers::CTRL, Modifiers::SHIFT]));
        let mut keys = Keyboard::new(with(NONE, ShortcutAction::PasteAgain, Some(binding)));
        keys.press(LeftCtrl);
        keys.press(LeftShift);
        assert!(keys.down(V).consume);
        assert!(keys.up(V).consume);
        assert_eq!(keys.take(), [PasteAgainPressed]);
    }

    #[test]
    fn a_consumed_key_down_has_its_key_up_consumed_after_the_bindings_change() {
        let mut keys = Keyboard::new(toggle(ctrl_t()));
        keys.press(LeftCtrl);
        keys.down(T);
        keys.set_bindings(NONE);
        assert!(keys.down(T).consume, "its repeat");
        assert!(keys.up(T).consume);
        assert!(
            !keys.down(T).consume,
            "a fresh press is judged by the new bindings"
        );
    }

    #[test]
    fn a_key_held_from_before_passes_its_repeats_and_up_through() {
        let mut keys = Keyboard::new(toggle(ctrl_t()));
        keys.down(T);
        keys.press(LeftCtrl);
        assert!(!keys.down(T).consume);
        assert!(!keys.up(T).consume);
        assert_eq!(keys.take(), [], "a repeat is never a press");
    }

    #[test]
    fn a_modifier_only_toggle_triggers_on_press_and_a_hold_can_turn_into_it() {
        let bindings = with(
            Bindings::default(),
            ShortcutAction::TapToToggle,
            Some(chord(&[LeftCtrl, LeftWindows, LeftShift])),
        );
        let mut keys = Keyboard::new(bindings);
        press_default(&mut keys);
        keys.advance(0.1);
        keys.press(LeftShift);
        assert_eq!(keys.take(), [HoldPressed, HoldAbandoned, TogglePressed]);
        keys.release(LeftShift);
        release_default(&mut keys);
        assert_eq!(keys.take(), []);
    }
}

mod hold_as_the_session_sees_it {
    use super::*;

    #[test]
    fn a_modifier_hold_is_delivered_press_by_press_whatever_the_session_answers() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.answer_escape(false);
        for _ in 0..3 {
            press_default(&mut keys);
            keys.advance(0.1);
            release_default(&mut keys);
            keys.advance(0.2);
        }
        assert_eq!(keys.take(), [HoldPressed, KEY_UP].repeat(3));
    }

    #[test]
    fn a_key_hold_is_delivered_press_by_press() {
        let mut keys = Keyboard::new(hold(alt_space()));
        keys.press(LeftAlt);
        for _ in 0..3 {
            assert!(keys.down(SPACE).consume);
            keys.advance(0.1);
            assert!(keys.up(SPACE).consume);
            keys.advance(0.2);
        }
        assert_eq!(keys.take(), [HoldPressed, KEY_UP].repeat(3));
    }

    #[test]
    fn a_modifier_hold_abandoned_as_a_chord_delivers_nothing_more() {
        for key_first in [false, true] {
            let mut keys = Keyboard::new(Bindings::default());
            press_default(&mut keys);
            keys.advance(0.1);
            keys.down(DOWN);
            assert_eq!(keys.take(), [HoldPressed, HoldAbandoned]);
            keys.advance(1.0);
            if key_first {
                keys.up(DOWN);
                release_default(&mut keys);
            } else {
                release_default(&mut keys);
                keys.up(DOWN);
            }
            assert_eq!(keys.take(), [], "no release follows an abandoned hold");
        }
    }

    #[test]
    fn a_key_hold_is_never_abandoned() {
        let mut keys = Keyboard::new(hold(alt_space()));
        keys.press(LeftAlt);
        keys.down(SPACE);
        keys.advance(0.05);
        keys.down(E);
        keys.up(E);
        keys.press(LeftShift);
        assert_eq!(keys.take(), [HoldPressed]);
        keys.up(SPACE);
        assert_eq!(keys.take(), [KEY_UP]);
    }
}

mod escape {
    use super::*;

    #[test]
    fn escape_is_consumed_only_when_the_session_discarded_something() {
        let mut keys = Keyboard::new(NONE);
        keys.answer_escape(false);
        assert!(!keys.down(ESC).consume);
        assert!(!keys.up(ESC).consume);
        keys.answer_escape(true);
        assert!(keys.down(ESC).consume);
        assert!(keys.down(ESC).consume, "its repeat");
        assert!(keys.up(ESC).consume);
        assert_eq!(keys.take(), [CancelPressed, CancelPressed]);
    }

    #[test]
    fn escape_repeats_never_cancel_again() {
        let mut keys = Keyboard::new(NONE);
        keys.down(ESC);
        assert!(!keys.down(ESC).consume);
        assert_eq!(keys.take(), [CancelPressed]);
    }

    #[test]
    fn escape_with_any_modifier_is_still_cancel() {
        let mut keys = Keyboard::new(NONE);
        for modifier in ModifierKey::ALL {
            keys.press(modifier);
            keys.answer_escape(true);
            assert!(keys.down(ESC).consume);
            assert!(keys.up(ESC).consume);
            keys.answer_escape(false);
            assert!(!keys.down(ESC).consume);
            assert!(!keys.up(ESC).consume);
            keys.release(modifier);
        }
        assert_eq!(keys.take(), [CancelPressed].repeat(16));
    }

    /// The core is given only a validated set, so Escape cannot be bound at all: a set
    /// binding it is refused, and its fallback leaves Escape meaning only Cancel.
    #[test]
    fn escape_cannot_be_bound_so_it_only_ever_cancels() {
        let invalid =
            sorello_win_shortcuts::ValidBindings::new(toggle(combo(ESC, Modifiers::NONE)), None)
                .expect_err("Escape cannot be bound");
        let mut keys = Keyboard::from_valid(invalid.fallback());
        keys.down(ESC);
        assert_eq!(keys.take(), [CancelPressed]);
    }
}

mod interruptions {
    use super::*;

    #[test]
    fn changing_the_holds_binding_ends_it_and_its_key_up_is_still_consumed() {
        let mut keys = Keyboard::new(hold(alt_space()));
        keys.press(LeftAlt);
        keys.down(SPACE);
        assert_eq!(keys.take(), [HoldPressed]);
        keys.set_bindings(Bindings::default());
        assert_eq!(keys.take(), [INTERRUPTED]);
        assert!(keys.up(SPACE).consume);
        assert_eq!(
            keys.take(),
            [],
            "the release was already delivered as interrupted"
        );
    }

    #[test]
    fn changing_another_actions_binding_leaves_a_hold_alone() {
        let mut keys = Keyboard::new(Bindings::default());
        press_default(&mut keys);
        keys.set_bindings(with(
            Bindings::default(),
            ShortcutAction::TapToToggle,
            Some(ctrl_t()),
        ));
        release_default(&mut keys);
        assert_eq!(keys.take(), [HoldPressed, KEY_UP]);
    }

    #[test]
    fn an_interruption_ends_a_hold_once_and_forgets_stale_key_state() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.down(A);
        keys.system_interrupted();
        press_default(&mut keys);
        assert_eq!(
            keys.take(),
            [HoldPressed],
            "the key-up lost meanwhile no longer blocks the binding"
        );
        keys.system_interrupted();
        assert_eq!(keys.take(), [INTERRUPTED]);
        keys.system_interrupted();
        assert_eq!(keys.take(), []);
        release_default(&mut keys);
        assert_eq!(keys.take(), []);
    }

    #[test]
    fn a_key_consumed_before_an_interruption_still_has_its_key_up_consumed() {
        let mut keys = Keyboard::new(hold(alt_space()));
        keys.press(LeftAlt);
        keys.down(SPACE);
        keys.system_interrupted();
        assert_eq!(keys.take(), [HoldPressed, INTERRUPTED]);
        assert!(keys.up(SPACE).consume);
        assert_eq!(keys.take(), []);
    }
}
