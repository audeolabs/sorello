//! The status, the lost-hook watchdog, pausing, system interruptions and when to probe.

mod support;

use std::time::Duration;

use sorello_core::bindings::{Bindings, ModifierKey};
use sorello_core::{ReleaseOrigin, Trigger};
use sorello_win_shortcuts::{
    PauseReason, RawKey, ShortcutCore, ShortcutDiagnostic, ShortcutStatus,
};
use support::*;

use ModifierKey::*;
use ShortcutStatus::*;
use Trigger::*;

const INTERRUPTED: Trigger = HoldReleased(ReleaseOrigin::Interrupted);

fn holding() -> Keyboard {
    let mut keys = Keyboard::new(Bindings::default());
    keys.press(LeftCtrl);
    keys.press(LeftWindows);
    assert_eq!(keys.take(), [HoldPressed]);
    keys
}

fn diagnostic(event: ShortcutDiagnostic) -> String {
    format!("{event:?}")
}

mod status {
    use super::*;

    #[test]
    fn nothing_is_reported_before_the_hook_is_and_then_running() {
        let mut keys = Keyboard::not_installed(Bindings::default(), 0);
        assert_eq!(keys.statuses(), []);
        assert_eq!(keys.core.status(), Unavailable);
        let now = keys.now();
        keys.core.hook_installed(Ok(()), now);
        assert_eq!(keys.statuses(), [Running]);
    }

    #[test]
    fn a_hook_that_cannot_be_installed_is_unavailable_until_a_retry_succeeds() {
        let mut keys = Keyboard::not_installed(Bindings::default(), 0);
        let now = keys.now();
        keys.core.hook_installed(Err(-2147024891), now);
        assert_eq!(keys.statuses(), [Unavailable]);
        assert_eq!(
            keys.diagnostics(),
            [diagnostic(ShortcutDiagnostic::HookInstallFailed {
                hresult: -2147024891
            })]
        );
        keys.core.hook_installed(Err(-2147024891), now);
        assert_eq!(keys.statuses(), [], "only changes are reported");
        keys.core.hook_installed(Ok(()), now);
        assert_eq!(keys.statuses(), [Running]);
    }
}

mod watchdog {
    use super::*;

    #[test]
    fn a_hook_call_shortly_before_or_after_the_raw_event_means_alive() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.advance(5.0);
        keys.down(A);
        keys.advance(0.4);
        let now = keys.now();
        assert_eq!(
            keys.core.on_raw_input(now),
            None,
            "the hook was called 0.4 s before"
        );

        keys.advance(2.0);
        let raw_at = keys.now();
        let due = keys.core.on_raw_input(raw_at).expect("a check is due");
        assert_eq!(due, raw_at + ShortcutCore::HOOK_SILENCE);
        keys.advance(0.4);
        keys.up(A);
        keys.advance(0.1);
        assert!(
            !keys.core.on_watchdog(VISIBLE, keys.now()),
            "the hook was called 0.4 s after"
        );
        assert!(keys.diagnostics().is_empty());
    }

    #[test]
    fn a_raw_event_with_no_hook_call_either_side_means_lost() {
        let mut keys = holding();
        assert_eq!(keys.statuses(), [Running]);
        keys.advance(3.0);
        let raw_at = keys.now();
        assert!(keys.core.on_raw_input(raw_at).is_some());
        keys.advance(0.5);
        assert!(keys.core.on_watchdog(VISIBLE, keys.now()), "reinstall");
        assert_eq!(keys.take(), [INTERRUPTED]);
        assert_eq!(
            keys.diagnostics(),
            [diagnostic(ShortcutDiagnostic::HookLost)]
        );
        assert_eq!(
            keys.core.poll_interval(),
            None,
            "what was known about keys down is forgotten"
        );

        let now = keys.now();
        keys.core.hook_installed(Ok(()), now);
        assert_eq!(
            keys.statuses(),
            [],
            "running throughout, as far as anyone watching can tell"
        );
        keys.press(LeftCtrl);
        keys.press(LeftWindows);
        assert_eq!(keys.take(), [HoldPressed], "the binding works again");
    }

    #[test]
    fn a_lost_hook_cancels_a_recording() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.record();
        keys.advance(3.0);
        let now = keys.now();
        keys.core.on_raw_input(now);
        keys.advance(0.5);
        assert!(keys.core.on_watchdog(VISIBLE, keys.now()));
        assert_eq!(
            keys.recordings(),
            [sorello_win_shortcuts::RecordingResult::Cancelled]
        );
    }

    #[test]
    fn a_check_that_was_never_made_does_not_stop_the_watchdog() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.advance(3.0);
        let now = keys.now();
        assert!(keys.core.on_raw_input(now).is_some());
        keys.advance(0.9);
        let now = keys.now();
        assert_eq!(keys.core.on_raw_input(now), None, "still due");
        keys.advance(0.2);
        let now = keys.now();
        assert_eq!(
            keys.core.on_raw_input(now),
            Some(now + ShortcutCore::HOOK_SILENCE),
            "abandoned and replaced"
        );
    }

    #[test]
    fn the_silence_before_an_install_does_not_count() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.advance(10.0);
        let now = keys.now();
        keys.core.hook_installed(Ok(()), now);
        keys.advance(0.2);
        let now = keys.now();
        assert_eq!(keys.core.on_raw_input(now), None);
    }

    #[test]
    fn only_one_check_is_pending_at_a_time() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.advance(3.0);
        let now = keys.now();
        assert!(keys.core.on_raw_input(now).is_some());
        keys.advance(0.1);
        let now = keys.now();
        assert_eq!(keys.core.on_raw_input(now), None);
        keys.advance(0.4);
        assert!(keys.core.on_watchdog(VISIBLE, keys.now()));
    }

    #[test]
    fn a_lost_hook_is_not_reinstalled_while_input_is_hidden_from_it() {
        for hidden in [ELEVATED, SECURE_DESKTOP] {
            let mut keys = holding();
            keys.advance(3.0);
            let now = keys.now();
            keys.core.on_raw_input(now);
            keys.advance(0.5);
            assert!(!keys.core.on_watchdog(hidden, keys.now()));
            assert_eq!(keys.take(), []);
            assert!(keys.diagnostics().is_empty());
        }
    }

    #[test]
    fn an_unreadable_integrity_level_counts_as_visible() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.advance(3.0);
        let now = keys.now();
        keys.core.on_raw_input(now);
        keys.advance(0.5);
        assert!(keys.core.on_watchdog(UNKNOWN_LEVEL, keys.now()));
    }

    #[test]
    fn nothing_is_watched_while_the_hook_is_not_installed() {
        let mut keys = Keyboard::not_installed(Bindings::default(), 0);
        let now = keys.now();
        keys.core.hook_installed(Err(5), now);
        keys.advance(3.0);
        let now = keys.now();
        assert_eq!(keys.core.on_raw_input(now), None);
        assert!(!keys.core.on_watchdog(VISIBLE, now));
    }

    #[test]
    fn sorellos_own_events_count_as_hook_calls() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.advance(3.0);
        let own = RawKey {
            flags: INJECTED,
            extra_info: TAG.get(),
            ..keys.raw(0x0039, false)
        };
        keys.send(own);
        let now = keys.now();
        assert_eq!(keys.core.on_raw_input(now), None);
    }
}

mod pausing {
    use super::*;

    #[test]
    fn an_elevated_window_pauses_ends_the_hold_and_forgets_keys() {
        let mut keys = holding();
        keys.statuses();
        keys.probe(ELEVATED);
        assert_eq!(keys.statuses(), [Paused(PauseReason::ElevatedApp)]);
        assert_eq!(keys.take(), [INTERRUPTED]);
        keys.release(LeftWindows);
        assert_eq!(keys.take(), [], "the hold already ended");
        keys.probe(ELEVATED);
        assert_eq!(keys.statuses(), [], "unchanged");
    }

    #[test]
    fn another_input_desktop_pauses_as_the_secure_desktop() {
        let mut keys = holding();
        keys.statuses();
        keys.probe(SECURE_DESKTOP);
        assert_eq!(keys.statuses(), [Paused(PauseReason::SecureDesktop)]);
        assert_eq!(keys.take(), [INTERRUPTED]);
    }

    #[test]
    fn an_unknown_integrity_level_changes_nothing() {
        let mut keys = holding();
        keys.statuses();
        keys.probe(UNKNOWN_LEVEL);
        assert_eq!(keys.statuses(), []);
        assert_eq!(keys.take(), []);
        assert_eq!(keys.core.status(), Running);
    }

    #[test]
    fn when_both_clear_shortcuts_run_again_with_no_trigger() {
        let mut keys = Keyboard::new(Bindings::default());
        keys.statuses();
        keys.probe(SECURE_DESKTOP);
        keys.probe(VISIBLE);
        assert_eq!(
            keys.statuses(),
            [Paused(PauseReason::SecureDesktop), Running]
        );
        assert_eq!(keys.take(), []);
    }

    #[test]
    fn a_paused_hook_that_could_not_be_installed_is_still_unavailable() {
        let mut keys = Keyboard::not_installed(Bindings::default(), 0);
        let now = keys.now();
        keys.core.hook_installed(Err(5), now);
        keys.probe(ELEVATED);
        assert_eq!(keys.core.status(), Unavailable);
    }
}

mod system_interruptions {
    use super::*;

    #[test]
    fn an_interruption_ends_a_hold_without_delivering_system_interrupted_itself() {
        let mut keys = holding();
        keys.system_interrupted();
        assert_eq!(keys.take(), [INTERRUPTED]);
    }

    #[test]
    fn it_works_while_paused_and_while_unavailable() {
        let mut keys = holding();
        keys.probe(ELEVATED);
        keys.take();
        // Past the repeat window: a fresh press, not a repeat of the keys held when the pause began.
        keys.advance(1.6);
        keys.press(LeftCtrl);
        keys.press(LeftWindows);
        assert_eq!(
            keys.take(),
            [HoldPressed],
            "a hook that still sees keys while paused still matches"
        );
        keys.system_interrupted();
        assert_eq!(keys.take(), [INTERRUPTED]);

        let mut keys = Keyboard::not_installed(Bindings::default(), 0);
        let now = keys.now();
        keys.core.hook_installed(Err(5), now);
        keys.system_interrupted();
        assert_eq!(keys.take(), []);
    }
}

mod polling {
    use super::*;

    #[test]
    fn idle_with_no_key_down_runs_no_timer() {
        let keys = Keyboard::new(Bindings::default());
        assert_eq!(keys.core.poll_interval(), None);
    }

    #[test]
    fn a_hold_polls_every_quarter_second() {
        let keys = holding();
        assert_eq!(keys.core.poll_interval(), Some(Duration::from_millis(250)));
    }

    #[test]
    fn keys_down_pausing_recording_and_watching_each_poll_every_second() {
        let second = Some(Duration::from_secs(1));

        let mut keys = Keyboard::new(Bindings::default());
        keys.down(A);
        assert_eq!(keys.core.poll_interval(), second, "a key down");
        keys.up(A);
        assert_eq!(keys.core.poll_interval(), None);

        keys.probe(ELEVATED);
        assert_eq!(keys.core.poll_interval(), second, "paused");
        keys.probe(VISIBLE);
        assert_eq!(keys.core.poll_interval(), None);

        keys.record();
        assert_eq!(keys.core.poll_interval(), second, "recording");
        keys.core.cancel_recording();
        assert_eq!(keys.core.poll_interval(), None);

        keys.core.set_ui_watching(true);
        assert_eq!(keys.core.poll_interval(), second, "watched");
        keys.core.set_ui_watching(false);
        assert_eq!(keys.core.poll_interval(), None);
    }

    #[test]
    fn a_consumed_key_whose_up_was_lost_does_not_keep_the_timer_running() {
        let binding = sorello_core::bindings::ShortcutBinding::Key {
            key: key(T),
            modifiers: sorello_core::bindings::Modifiers::CTRL,
        };
        let mut keys = Keyboard::new(with(
            NONE,
            sorello_core::bindings::ShortcutAction::TapToToggle,
            Some(binding),
        ));
        keys.press(LeftCtrl);
        keys.down(T);
        keys.system_interrupted();
        assert_eq!(keys.core.poll_interval(), None);
        assert!(
            keys.up(T).consume,
            "its key-up is still consumed if it comes"
        );
    }
}

mod shutting_down {
    use super::*;

    #[test]
    fn shutting_down_ends_a_hold_as_interrupted() {
        let mut keys = holding();
        let now = keys.now();
        keys.core.shut_down(now);
        assert_eq!(keys.take(), [INTERRUPTED]);
    }
}
