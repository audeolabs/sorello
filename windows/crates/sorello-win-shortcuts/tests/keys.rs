//! What a hook call means on Windows: repeats inferred from the event's own time, Sorello's own events set aside,
//! events with no physical key ignored, sides from key codes, and when to post the menu mask.

mod support;

use sorello_core::bindings::{
    Bindings, ModifierChord, ModifierKey, Modifiers, ShortcutAction, ShortcutBinding,
};
use sorello_core::{ReleaseOrigin, Trigger};
use sorello_win_shortcuts::{KeyVerdict, RawKey, modifier_key};
use support::*;

use ModifierKey::*;
use Trigger::*;

fn toggle(binding: ShortcutBinding) -> Bindings {
    with(NONE, ShortcutAction::TapToToggle, Some(binding))
}

fn chord(keys: &[ModifierKey]) -> ShortcutBinding {
    ShortcutBinding::Modifiers(ModifierChord::new(keys_of(keys)).unwrap())
}

fn ctrl_t() -> ShortcutBinding {
    ShortcutBinding::Key {
        key: key(T),
        modifiers: Modifiers::CTRL,
    }
}

mod repeats {
    use super::*;

    #[test]
    fn a_down_within_the_gap_is_a_repeat_and_after_it_a_fresh_press() {
        let mut keys = Keyboard::new(toggle(ctrl_t()));
        keys.press(LeftCtrl);
        keys.down(T);
        keys.advance(1.4);
        assert!(
            keys.down(T).consume,
            "a repeat of a consumed key is consumed"
        );
        assert_eq!(keys.take(), [TogglePressed]);
        keys.advance(1.4);
        keys.down(T);
        assert_eq!(keys.take(), [], "the gap runs from the last repeat");
        keys.advance(1.6);
        keys.down(T);
        assert_eq!(
            keys.take(),
            [TogglePressed],
            "a key-up was missed: this is a fresh press"
        );
    }

    #[test]
    fn the_gap_is_measured_across_the_hook_clock_wrapping() {
        let mut keys = Keyboard::not_installed(toggle(ctrl_t()), u32::MAX - 500);
        let now = keys.now();
        keys.core.hook_installed(Ok(()), now);
        keys.press(LeftCtrl);
        keys.down(T);
        keys.advance(1.0);
        assert!(keys.time_ms() < 1_000, "the hook's clock has wrapped");
        keys.down(T);
        assert_eq!(keys.take(), [TogglePressed]);
        keys.advance(2.0);
        keys.down(T);
        assert_eq!(keys.take(), [TogglePressed]);
    }

    #[test]
    fn the_gap_is_measured_by_the_events_own_time_not_by_when_the_hook_ran() {
        let mut keys = Keyboard::new(toggle(ctrl_t()));
        keys.press(LeftCtrl);
        let first = keys.raw(T, false);
        keys.send(first);
        keys.advance(5.0);
        let late = RawKey {
            time_ms: first.time_ms + 30,
            ..first
        };
        keys.send(late);
        assert_eq!(
            keys.take(),
            [TogglePressed],
            "30 ms by the event's time is a repeat"
        );
    }
}

mod repeats_across_an_interruption {
    use super::*;

    /// An interruption forgets which keys are held but not when each last went down
    /// or repeated, so a key-down within the repeat window of that is still a repeat.
    #[test]
    fn a_down_within_the_gap_of_its_last_event_is_still_a_repeat_after_an_interruption() {
        let mut keys = Keyboard::new(toggle(ctrl_t()));
        keys.press(LeftCtrl);
        keys.down(T);
        keys.system_interrupted();
        keys.advance(1.4);
        keys.press(LeftCtrl);
        assert!(
            keys.down(T).consume,
            "a repeat of the swallowed key stays swallowed"
        );
        assert_eq!(keys.take(), [TogglePressed], "and does not trigger again");

        keys.system_interrupted();
        keys.advance(1.6);
        keys.press(LeftCtrl);
        assert!(keys.down(T).consume);
        assert_eq!(
            keys.take(),
            [TogglePressed],
            "past the gap it is a fresh press"
        );
    }

    #[test]
    fn an_interruption_still_forgets_which_keys_are_held() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.press(LeftShift);
        keys.system_interrupted();
        keys.press(LeftCtrl);
        keys.press(LeftWindows);
        assert_eq!(
            keys.take(),
            [HoldPressed],
            "a Shift whose release may have been hidden no longer blocks the binding"
        );
        assert_eq!(
            keys.core.poll_interval(),
            Some(sorello_win_shortcuts::ShortcutCore::HOLD_POLL)
        );
    }

    #[test]
    fn a_key_forgotten_by_an_interruption_does_not_keep_the_probe_running() {
        let mut keys = Keyboard::new(NONE);
        keys.down(A);
        keys.system_interrupted();
        assert_eq!(keys.core.poll_interval(), None);
        keys.advance(0.5);
        keys.down(A);
        assert_eq!(
            keys.core.poll_interval(),
            Some(sorello_win_shortcuts::ShortcutCore::IDLE_POLL),
            "a repeat shows it is held again"
        );
    }
}

mod events_that_are_not_the_users_keys {
    use super::*;

    #[test]
    fn sorellos_own_injected_events_pass_untouched_and_change_nothing() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.answer_escape(true);
        let tagged = |raw: RawKey| RawKey {
            flags: raw.flags | INJECTED,
            extra_info: TAG.get(),
            ..raw
        };
        let escape = tagged(keys.raw(ESC, false));
        assert_eq!(keys.send(escape), KeyVerdict::default());
        keys.press(LeftCtrl);
        let windows = tagged(keys.raw(modifier_key_code(LeftWindows).get(), false));
        assert_eq!(keys.send(windows), KeyVerdict::default());
        assert_eq!(keys.take(), [], "neither cancels nor completes the binding");
        keys.press(LeftWindows);
        assert_eq!(
            keys.take(),
            [HoldPressed],
            "the injected Windows key was never believed down"
        );
    }

    #[test]
    fn a_tag_without_the_injected_flag_and_an_injection_without_the_tag_count_as_the_users() {
        let mut keys = Keyboard::new(NONE);
        keys.answer_escape(true);
        let untagged_injected = RawKey {
            flags: INJECTED,
            ..keys.raw(ESC, false)
        };
        assert!(keys.send(untagged_injected).consume);
        keys.up(ESC);
        let tagged_typed = RawKey {
            extra_info: TAG.get(),
            ..keys.raw(ESC, false)
        };
        assert!(keys.send(tagged_typed).consume);
        assert_eq!(keys.take(), [CancelPressed, CancelPressed]);
    }

    #[test]
    fn unicode_packets_and_keys_without_a_scan_code_are_ignored() {
        let mut keys = Keyboard::new(NONE);
        keys.answer_escape(true);
        let packet = RawKey {
            vk: 0xE7,
            ..keys.raw(ESC, false)
        };
        assert_eq!(keys.send(packet), KeyVerdict::default());
        let no_scan = RawKey {
            scan: 0,
            ..keys.raw(ESC, false)
        };
        assert_eq!(keys.send(no_scan), KeyVerdict::default());
        assert_eq!(keys.take(), []);
        assert_eq!(keys.core.poll_interval(), None, "neither was believed down");
    }

    #[test]
    fn altgrs_companion_ctrl_is_ignored_but_a_real_left_ctrl_is_not() {
        let mut keys = Keyboard::new(with(
            NONE,
            ShortcutAction::HoldToTalk,
            Some(chord(&[RightAlt])),
        ));
        let companion = RawKey {
            scan: 0x21D,
            ..keys.raw(modifier_key_code(LeftCtrl).get(), false)
        };
        assert_eq!(keys.send(companion), KeyVerdict::default());
        keys.press(RightAlt);
        assert_eq!(
            keys.take(),
            [HoldPressed],
            "AltGr is seen as Right Alt alone"
        );
        let companion_up = RawKey {
            scan: 0x21D,
            ..keys.raw(modifier_key_code(LeftCtrl).get(), true)
        };
        keys.send(companion_up);
        keys.release(RightAlt);
        assert_eq!(keys.take(), [HoldReleased(ReleaseOrigin::KeyUp)]);

        keys.press(LeftCtrl);
        keys.press(RightAlt);
        assert_eq!(
            keys.take(),
            [],
            "a real Left Ctrl makes it Ctrl + Right Alt"
        );
    }
}

mod sides {
    use super::*;

    #[test]
    fn the_side_comes_from_the_key_code_whatever_the_virtual_key() {
        let mut keys = Keyboard::new(with(
            NONE,
            ShortcutAction::HoldToTalk,
            Some(chord(&[RightCtrl])),
        ));
        let right_ctrl_as_left_vk = RawKey {
            vk: 0xA2,
            ..keys.raw(0xE01D, false)
        };
        keys.send(right_ctrl_as_left_vk);
        assert_eq!(keys.take(), [HoldPressed]);
    }

    #[test]
    fn a_mapped_scan_codes_e0_byte_marks_the_key_extended() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.press(LeftCtrl);
        let mapped_windows = RawKey {
            vk: 0x5B,
            scan: 0xE05B,
            flags: 0,
            time_ms: keys.time_ms(),
            extra_info: 0,
        };
        keys.send(mapped_windows);
        assert_eq!(keys.take(), [HoldPressed]);
    }

    #[test]
    fn every_modifier_key_code_names_its_own_key() {
        for modifier in ModifierKey::ALL {
            assert_eq!(modifier_key(modifier_key_code(modifier)), Some(modifier));
        }
        assert_eq!(modifier_key(key(0x001D)), Some(LeftCtrl));
        assert_eq!(modifier_key(key(0xE05C)), Some(RightWindows));
        assert_eq!(modifier_key(key(A)), None);
    }
}

mod menu_mask {
    use super::*;

    #[test]
    fn a_modifier_only_match_with_windows_or_alt_posts_the_mask() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.press(LeftCtrl);
        assert!(keys.press(LeftWindows).post_mask);

        let mut keys = Keyboard::new(toggle(chord(&[RightAlt])));
        assert!(keys.press(RightAlt).post_mask);
    }

    #[test]
    fn a_ctrl_and_shift_chord_posts_nothing() {
        let mut keys = Keyboard::new(toggle(chord(&[LeftCtrl, LeftShift])));
        keys.press(LeftCtrl);
        assert_eq!(keys.press(LeftShift), KeyVerdict::default());
        assert_eq!(keys.take(), [TogglePressed]);
    }

    #[test]
    fn a_consumed_key_down_with_windows_or_alt_held_posts_the_mask() {
        let win_f23 = ShortcutBinding::Key {
            key: key(F23),
            modifiers: Modifiers::WINDOWS,
        };
        let mut keys = Keyboard::new(toggle(win_f23));
        keys.press(RightWindows);
        assert_eq!(
            keys.down(F23),
            KeyVerdict {
                consume: true,
                post_mask: true
            }
        );
        assert_eq!(
            keys.down(F23),
            KeyVerdict {
                consume: true,
                post_mask: false
            },
            "not for a repeat"
        );
        assert_eq!(
            keys.up(F23),
            KeyVerdict {
                consume: true,
                post_mask: false
            }
        );

        let alt_space = ShortcutBinding::Key {
            key: key(SPACE),
            modifiers: Modifiers::ALT,
        };
        let mut keys = Keyboard::new(toggle(alt_space));
        keys.press(LeftAlt);
        assert!(keys.down(SPACE).post_mask);
    }

    #[test]
    fn a_consumed_key_down_with_only_ctrl_held_posts_nothing() {
        let mut keys = Keyboard::new(toggle(ctrl_t()));
        keys.press(LeftCtrl);
        assert_eq!(
            keys.down(T),
            KeyVerdict {
                consume: true,
                post_mask: false
            }
        );
    }

    #[test]
    fn keys_passed_on_post_nothing() {
        let mut keys = Keyboard::new(NONE);
        keys.press(LeftWindows);
        assert_eq!(keys.down(A), KeyVerdict::default());
        keys.answer_escape(false);
        assert_eq!(keys.down(ESC), KeyVerdict::default(), "Escape passed on");
        keys.up(ESC);
        keys.answer_escape(true);
        assert_eq!(
            keys.down(ESC),
            KeyVerdict {
                consume: true,
                post_mask: true
            },
            "Escape consumed"
        );
    }
}

mod no_trace_of_keys {
    use super::*;

    /// Ruling W18: nothing the crate makes prints which key moved, `Debug` included.
    #[test]
    fn a_raw_key_and_the_core_print_no_key() {
        let mut keys = Keyboard::new(toggle(ctrl_t()));
        keys.press(LeftCtrl);
        keys.down(T);
        let raw = keys.raw(T, false);
        let printed = [
            format!("{raw:?}"),
            format!("{raw:#?}"),
            format!("{:?}", keys.core),
        ];
        for text in printed {
            for field in ["0x54", "84", "0x14", "20", "vk", "scan"] {
                assert!(!text.contains(field), "{text:?} names the key ({field})");
            }
        }
    }
}
