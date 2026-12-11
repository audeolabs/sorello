//! What the app in front sees. Every event the hook passes on reaches it, so a swallowed key-up whose key-down was
//! passed leaves a key stuck down in that app, and a passed repeat of a swallowed chord types into it. Each test
//! plays a physical sequence, keeps what was passed on, and checks the app saw whole presses only.

mod support;

use std::collections::BTreeMap;

use sorello_core::bindings::{Bindings, ModifierKey, Modifiers, ShortcutAction, ShortcutBinding};
use sorello_core::{ReleaseOrigin, Trigger};
use sorello_win_shortcuts::{KeyVerdict, RawKey, RecordingResult};
use support::*;

use ModifierKey::*;
use Trigger::*;

const INTERRUPTED: Trigger = HoldReleased(ReleaseOrigin::Interrupted);
/// A key that types nothing, so it may be bound alone.
const F9: u16 = 0x0043;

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

/// A keyboard with the app in front: what the hook passed on, per key.
struct Desk {
    keys: Keyboard,
    /// Passed key-downs (repeats included) and key-ups, per key code.
    seen: BTreeMap<u16, (u32, u32)>,
    /// Keys the app believes down: a passed down not yet followed by a passed up.
    down: BTreeMap<u16, bool>,
}

impl Desk {
    fn new(bindings: Bindings) -> Desk {
        Desk {
            keys: Keyboard::new(bindings),
            seen: BTreeMap::new(),
            down: BTreeMap::new(),
        }
    }

    fn pass(&mut self, code: u16, up: bool, verdict: KeyVerdict) -> KeyVerdict {
        if !verdict.consume {
            let seen = self.seen.entry(code).or_default();
            if up {
                seen.1 += 1;
                self.down.remove(&code);
            } else {
                seen.0 += 1;
                self.down.insert(code, true);
            }
        }
        verdict
    }

    fn down(&mut self, code: u16) -> KeyVerdict {
        let verdict = self.keys.down(code);
        self.pass(code, false, verdict)
    }

    fn up(&mut self, code: u16) -> KeyVerdict {
        let verdict = self.keys.up(code);
        self.pass(code, true, verdict)
    }

    fn press(&mut self, key: ModifierKey) -> KeyVerdict {
        self.down(modifier_key_code(key).get())
    }

    fn release(&mut self, key: ModifierKey) -> KeyVerdict {
        self.up(modifier_key_code(key).get())
    }

    /// The physical key repeats `times` times, 33 ms apart, as Windows' default repeat rate sends them.
    fn repeat(&mut self, code: u16, times: u32) {
        for _ in 0..times {
            self.keys.advance(0.033);
            self.down(code);
        }
    }

    /// An event another program injected, untagged.
    fn injected(&mut self, code: u16, up: bool) -> KeyVerdict {
        let raw = RawKey {
            flags: self.keys.raw(code, up).flags | INJECTED,
            ..self.keys.raw(code, up)
        };
        let verdict = self.keys.send(raw);
        self.pass(code, up, verdict)
    }

    /// Windows removed the hook without notice, a raw keyboard event came with no hook call, and the watchdog
    /// reinstalled the hook: 1.1 s in all, inside the repeat window.
    fn lose_and_reinstall_hook(&mut self) {
        self.keys.advance(0.6);
        let now = self.keys.now();
        assert!(self.keys.core.on_raw_input(now).is_some());
        self.keys.advance(0.5);
        let now = self.keys.now();
        assert!(self.keys.core.on_watchdog(VISIBLE, now), "presumed lost");
        self.keys.core.hook_installed(Ok(()), now);
    }

    /// The app saw `code` go down while the hook could not (it was gone).
    fn app_saw_down_unhooked(&mut self, code: u16) {
        self.seen.entry(code).or_default().0 += 1;
        self.down.insert(code, true);
    }

    /// Every key is physically up now: the app must believe so too.
    fn assert_app_balanced(&self) {
        let stuck: Vec<String> = self
            .down
            .keys()
            .map(|code| format!("{code:#06x}"))
            .collect();
        assert!(stuck.is_empty(), "stuck down in the app: {stuck:?}");
    }

    /// The app never saw `code` at all.
    fn assert_app_never_saw(&self, code: u16) {
        assert_eq!(self.seen.get(&code), None, "{code:#06x} reached the app");
    }
}

mod bindings_changed_mid_press {
    use super::*;

    #[test]
    fn a_key_held_while_it_becomes_bound_passes_its_repeats_and_up() {
        let mut desk = Desk::new(NONE);
        desk.press(LeftCtrl);
        desk.down(T);
        desk.keys.set_bindings(toggle(combo(T, Modifiers::CTRL)));
        desk.repeat(T, 5);
        desk.up(T);
        desk.release(LeftCtrl);
        assert_eq!(desk.keys.take(), [], "a repeat is never a press");
        desk.assert_app_balanced();
        assert_eq!(
            desk.seen[&T],
            (6, 1),
            "every down, repeat and up reached the app"
        );
    }

    #[test]
    fn a_key_held_while_it_becomes_unbound_keeps_every_event_from_the_app() {
        let mut desk = Desk::new(toggle(combo(T, Modifiers::CTRL)));
        desk.press(LeftCtrl);
        desk.down(T);
        desk.keys.set_bindings(NONE);
        desk.repeat(T, 5);
        desk.up(T);
        desk.release(LeftCtrl);
        assert_eq!(desk.keys.take(), [TogglePressed]);
        desk.assert_app_never_saw(T);
        desk.assert_app_balanced();
    }
}

mod recording_started_mid_press {
    use super::*;

    #[test]
    fn a_bound_key_held_when_recording_starts_stays_swallowed_and_does_not_end_it() {
        let mut desk = Desk::new(hold(combo(SPACE, Modifiers::ALT)));
        desk.press(LeftAlt);
        desk.down(SPACE);
        desk.keys.record();
        desk.repeat(SPACE, 5);
        desk.up(SPACE);
        desk.release(LeftAlt);
        assert_eq!(desk.keys.take(), [HoldPressed, INTERRUPTED]);
        assert_eq!(desk.keys.recordings(), [], "still recording");
        desk.assert_app_never_saw(SPACE);
        desk.assert_app_balanced();
    }

    #[test]
    fn keys_held_from_before_pass_whole_and_modifiers_pressed_during_it_are_swallowed_whole() {
        let mut desk = Desk::new(NONE);
        desk.down(A);
        desk.keys.record();
        desk.repeat(A, 3);
        desk.press(LeftShift);
        desk.repeat(modifier_key_code(LeftShift).get(), 3);
        desk.down(F23);
        desk.repeat(F23, 3);
        desk.up(A);
        desk.up(F23);
        desk.release(LeftShift);
        assert_eq!(
            desk.keys.recordings(),
            [RecordingResult::Recorded(combo(F23, Modifiers::SHIFT))]
        );
        desk.assert_app_never_saw(F23);
        desk.assert_app_never_saw(modifier_key_code(LeftShift).get());
        assert_eq!(desk.seen[&A], (4, 1));
        desk.assert_app_balanced();
    }

    #[test]
    fn a_modifier_pressed_during_a_recording_cancelled_by_settings_stays_swallowed() {
        let mut desk = Desk::new(NONE);
        desk.keys.record();
        desk.press(LeftAlt);
        desk.keys.core.cancel_recording();
        desk.repeat(modifier_key_code(LeftAlt).get(), 3);
        desk.release(LeftAlt);
        desk.assert_app_never_saw(modifier_key_code(LeftAlt).get());
        desk.assert_app_balanced();
    }
}

mod injected_between_down_and_up {
    use super::*;

    #[test]
    fn sorellos_own_event_of_the_same_key_changes_nothing() {
        let mut desk = Desk::new(toggle(combo(T, Modifiers::CTRL)));
        desk.press(LeftCtrl);
        desk.down(T);
        for up in [false, true] {
            let own = RawKey {
                flags: desk.keys.raw(T, up).flags | INJECTED,
                extra_info: TAG.get(),
                ..desk.keys.raw(T, up)
            };
            assert_eq!(desk.keys.send(own), KeyVerdict::default());
        }
        desk.repeat(T, 3);
        desk.up(T);
        desk.release(LeftCtrl);
        assert_eq!(desk.keys.take(), [TogglePressed]);
        desk.assert_app_never_saw(T);
        desk.assert_app_balanced();
    }

    #[test]
    fn another_programs_injected_events_of_a_held_key_strand_nothing() {
        let mut desk = Desk::new(toggle(combo(T, Modifiers::CTRL)));
        desk.press(LeftCtrl);
        desk.down(T);
        desk.injected(T, true);
        desk.repeat(T, 3);
        desk.up(T);
        desk.release(LeftCtrl);
        desk.assert_app_balanced();

        let mut desk = Desk::new(toggle(combo(T, Modifiers::CTRL)));
        desk.down(A);
        desk.injected(A, false);
        desk.injected(A, true);
        desk.repeat(A, 3);
        desk.up(A);
        desk.assert_app_balanced();
        assert_eq!(desk.keys.take(), []);
    }
}

mod simulated_events {
    use super::*;

    /// Windows marks the key events it makes up itself with `SCANCODE_SIMULATED` (`0x200`, kbd.h): AltGr's Left Ctrl
    /// (`0x21D`) and the Shift it lifts and restores around a dual-state keypad key when Num Lock is on (`0x22A`,
    /// `0x236`). None is a key the user moved.
    #[test]
    fn a_shift_windows_made_up_is_ignored_like_altgrs_ctrl() {
        for scan in [0x22A, 0x236] {
            let mut keys = Keyboard::new(Bindings::default());
            let fake_shift = RawKey {
                scan,
                vk: if scan == 0x22A { 0xA0 } else { 0xA1 },
                ..keys.raw(modifier_key_code(LeftShift).get(), false)
            };
            assert_eq!(keys.send(fake_shift), KeyVerdict::default());
            keys.press(LeftCtrl);
            keys.press(LeftWindows);
            assert_eq!(
                keys.take(),
                [HoldPressed],
                "a restored Shift that was never lifted is not held"
            );
        }
    }

    #[test]
    fn a_fake_shift_up_does_not_end_a_hold_on_shift() {
        let chord =
            sorello_core::bindings::ModifierChord::new(keys_of(&[LeftCtrl, LeftShift])).unwrap();
        let mut keys = Keyboard::new(hold(ShortcutBinding::Modifiers(chord)));
        keys.press(LeftCtrl);
        keys.press(LeftShift);
        assert_eq!(keys.take(), [HoldPressed]);
        keys.advance(0.5);
        let lifted = RawKey {
            scan: 0x22A,
            ..keys.raw(modifier_key_code(LeftShift).get(), true)
        };
        keys.send(lifted);
        assert_eq!(
            keys.take(),
            [],
            "the Shift Windows lifted for a keypad key is still held"
        );
    }
}

/// After a pause, a system interruption or a lost hook, the hook forgets which keys are held, because their key-ups
/// may have been hidden from it. It keeps when each key last went down or repeated: a key-down within the repeat
/// window of that is still a repeat, so a key held through the interruption neither triggers again nor changes
/// what is swallowed.
mod after_an_interruption {
    use super::*;

    #[derive(Clone, Copy)]
    enum How {
        /// An elevated window came to the front and went.
        Pause,
        /// The session was locked or suspended (`Shortcuts::system_interrupted`).
        System,
        /// Windows removed the hook and the watchdog reinstalled it.
        HookLost,
    }

    fn interrupt(desk: &mut Desk, how: How) {
        match how {
            How::Pause => {
                desk.keys.probe(ELEVATED);
                desk.keys.probe(VISIBLE);
            }
            How::System => desk.keys.system_interrupted(),
            How::HookLost => desk.lose_and_reinstall_hook(),
        }
    }

    /// Alt + Space is bound, so the app never saw Space go down: its repeats after the interruption must not type.
    fn a_swallowed_chords_repeats_never_reach_the_app(how: How) {
        let mut desk = Desk::new(toggle(combo(SPACE, Modifiers::ALT)));
        desk.press(LeftAlt);
        desk.down(SPACE);
        interrupt(&mut desk, how);
        desk.repeat(SPACE, 3);
        desk.up(SPACE);
        desk.release(LeftAlt);
        assert_eq!(desk.keys.take(), [TogglePressed]);
        desk.assert_app_never_saw(SPACE);
        desk.assert_app_balanced();
    }

    /// F9 alone is bound, but it went down with Ctrl held, so the app saw it: after the interruption its repeats
    /// must not trigger, and its key-up must reach the app.
    fn a_key_the_app_saw_go_down_is_never_swallowed(how: How) {
        let mut desk = Desk::new(toggle(combo(F9, Modifiers::NONE)));
        desk.press(LeftCtrl);
        desk.down(F9);
        interrupt(&mut desk, how);
        desk.repeat(F9, 3);
        desk.up(F9);
        desk.release(LeftCtrl);
        assert_eq!(desk.keys.take(), [], "auto-repeat never triggers anything");
        desk.assert_app_balanced();
    }

    #[test]
    fn a_swallowed_chords_repeats_never_reach_the_app_after_a_pause() {
        a_swallowed_chords_repeats_never_reach_the_app(How::Pause);
    }

    #[test]
    fn a_swallowed_chords_repeats_never_reach_the_app_after_a_system_interruption() {
        a_swallowed_chords_repeats_never_reach_the_app(How::System);
    }

    #[test]
    fn a_swallowed_chords_repeats_never_reach_the_app_after_a_lost_hook() {
        a_swallowed_chords_repeats_never_reach_the_app(How::HookLost);
    }

    #[test]
    fn a_key_the_app_saw_go_down_is_never_swallowed_after_a_pause() {
        a_key_the_app_saw_go_down_is_never_swallowed(How::Pause);
    }

    #[test]
    fn a_key_the_app_saw_go_down_is_never_swallowed_after_a_system_interruption() {
        a_key_the_app_saw_go_down_is_never_swallowed(How::System);
    }

    #[test]
    fn a_key_the_app_saw_go_down_is_never_swallowed_after_a_lost_hook() {
        a_key_the_app_saw_go_down_is_never_swallowed(How::HookLost);
    }

    /// The known gap (contract, "The lost hook"). A key pressed while the hook was gone was never seen, so its first
    /// event after the reinstall is a fresh press to the core: it triggers, and its key-up is swallowed, so the app
    /// that saw its key-down keeps it down until the user presses it again. This test pins that behaviour so the day
    /// the core is given the system's "already down" fact (`VERIFICATION.md`, sorello-win-shortcuts, S32), it fails and
    /// is turned around.
    #[test]
    fn a_key_pressed_while_the_hook_was_gone_is_read_as_a_fresh_press_known_gap() {
        let mut desk = Desk::new(toggle(combo(F9, Modifiers::NONE)));
        desk.app_saw_down_unhooked(F9);
        desk.lose_and_reinstall_hook();
        desk.repeat(F9, 3);
        desk.up(F9);
        assert_eq!(desk.keys.take(), [TogglePressed]);
        assert_eq!(
            desk.down.keys().copied().collect::<Vec<_>>(),
            [F9],
            "F9 is left down in the app"
        );
    }
}
