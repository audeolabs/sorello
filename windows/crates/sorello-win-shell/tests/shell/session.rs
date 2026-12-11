use sorello_win_shell::{
    InputDesktop, Interruption, PowerChange, SessionChange, SessionPresence, SystemNotice,
    SystemTracker, input_desktop, session_presence,
};

use PowerChange as P;
use SessionChange as S;
use SystemNotice::{Power, Session};

#[test]
fn session_codes_decode_as_winuser_h_numbers_them() {
    let table = [
        (1, S::ConsoleConnect),
        (2, S::ConsoleDisconnect),
        (3, S::RemoteConnect),
        (4, S::RemoteDisconnect),
        (5, S::Logon),
        (6, S::Logoff),
        (7, S::Lock),
        (8, S::Unlock),
        (0, S::Other),
        (9, S::Other),
        (0xA, S::Other),
        (usize::MAX, S::Other),
    ];
    for (code, change) in table {
        assert_eq!(SessionChange::from_wparam(code), change, "{code}");
    }
}

#[test]
fn power_codes_decode_as_winuser_h_numbers_them() {
    let table = [
        (4, P::Suspend),
        (7, P::ResumeSuspend),
        (0x12, P::ResumeAutomatic),
        (0xA, P::Other),
        (0x8013, P::Other),
    ];
    for (code, change) in table {
        assert_eq!(PowerChange::from_wparam(code), change, "{code}");
    }
}

#[test]
fn lock_disconnects_logoff_and_suspend_interrupt() {
    let cases = [
        (Session(S::Lock), Interruption::Locked),
        (
            Session(S::ConsoleDisconnect),
            Interruption::ConsoleDisconnected,
        ),
        (
            Session(S::RemoteDisconnect),
            Interruption::RemoteDisconnected,
        ),
        (Session(S::Logoff), Interruption::LoggedOff),
        (Power(P::Suspend), Interruption::Suspending),
    ];
    for (notice, interruption) in cases {
        assert_eq!(
            SystemTracker::new().notice(notice),
            Some(interruption),
            "{notice:?}"
        );
    }
}

#[test]
fn unlock_connect_logon_and_resume_interrupt_nothing() {
    for notice in [
        Session(S::Unlock),
        Session(S::ConsoleConnect),
        Session(S::RemoteConnect),
        Session(S::Logon),
        Session(S::Other),
        Power(P::ResumeAutomatic),
        Power(P::ResumeSuspend),
        Power(P::Other),
    ] {
        assert_eq!(SystemTracker::new().notice(notice), None, "{notice:?}");
    }
}

#[test]
fn every_lock_interrupts_even_one_after_another() {
    let mut tracker = SystemTracker::new();
    assert_eq!(tracker.notice(Session(S::Lock)), Some(Interruption::Locked));
    assert_eq!(
        tracker.notice(Session(S::ConsoleDisconnect)),
        Some(Interruption::ConsoleDisconnected)
    );
    assert_eq!(tracker.notice(Session(S::Lock)), Some(Interruption::Locked));
}

#[test]
fn suspending_lasts_from_suspend_until_a_resume() {
    for resume in [Power(P::ResumeAutomatic), Power(P::ResumeSuspend)] {
        let mut tracker = SystemTracker::new();
        assert!(!tracker.suspending());
        tracker.notice(Power(P::Suspend));
        assert!(tracker.suspending());
        tracker.notice(Session(S::Lock));
        tracker.notice(Power(P::Other));
        assert!(
            tracker.suspending(),
            "nothing but a resume or an unlock ends it"
        );
        tracker.notice(resume);
        assert!(!tracker.suspending());
    }
}

#[test]
fn an_unlock_ends_a_suspension_whose_resume_was_missed() {
    let mut tracker = SystemTracker::new();
    tracker.notice(Power(P::Suspend));
    tracker.notice(Session(S::Unlock));
    assert!(!tracker.suspending());
}

#[test]
fn a_suspend_heard_twice_interrupts_once() {
    let mut tracker = SystemTracker::new();
    assert_eq!(
        tracker.notice(Power(P::Suspend)),
        Some(Interruption::Suspending)
    );
    assert_eq!(tracker.notice(Power(P::Suspend)), None);
    tracker.notice(Power(P::ResumeAutomatic));
    assert_eq!(
        tracker.notice(Power(P::Suspend)),
        Some(Interruption::Suspending),
        "a new sleep interrupts again"
    );
}

#[test]
fn presence_comes_from_the_state_and_the_lock_flags() {
    // WTSActive is 0; WTS_SESSIONSTATE_LOCK is 0 and UNLOCK is 1.
    assert_eq!(session_presence(1, 0, 1), SessionPresence::Unlocked);
    assert_eq!(session_presence(1, 0, 0), SessionPresence::Locked);
    assert_eq!(
        session_presence(1, 0, -1),
        SessionPresence::Unknown,
        "WTS_SESSIONSTATE_UNKNOWN"
    );
    assert_eq!(session_presence(1, 0, 2), SessionPresence::Unknown);
}

#[test]
fn a_session_that_is_not_active_is_inactive_whatever_its_flags() {
    // WTSConnected 1, WTSDisconnected 4, WTSIdle 5, WTSDown 8.
    for state in [1, 2, 4, 5, 8, 9] {
        for flags in [0, 1, -1] {
            assert_eq!(
                session_presence(1, state, flags),
                SessionPresence::Inactive,
                "{state} {flags}"
            );
        }
    }
}

#[test]
fn a_reply_of_another_level_is_unknown() {
    assert_eq!(session_presence(0, 0, 1), SessionPresence::Unknown);
    assert_eq!(session_presence(2, 0, 1), SessionPresence::Unknown);
}

#[test]
fn the_input_desktop_is_ours_only_when_both_names_are_read_and_equal() {
    let default: Vec<u16> = "Default".encode_utf16().collect();
    let saver: Vec<u16> = "Screen-saver".encode_utf16().collect();
    let lower: Vec<u16> = "default".encode_utf16().collect();
    assert_eq!(
        input_desktop(Some(&default), Some(&default)),
        InputDesktop::Ours
    );
    assert_eq!(
        input_desktop(Some(&saver), Some(&default)),
        InputDesktop::Other
    );
    assert_eq!(
        input_desktop(Some(&lower), Some(&default)),
        InputDesktop::Other
    );
    assert_eq!(
        input_desktop(None, Some(&default)),
        InputDesktop::Inaccessible
    );
    assert_eq!(
        input_desktop(Some(&default), None),
        InputDesktop::Inaccessible
    );
    assert_eq!(input_desktop(None, None), InputDesktop::Inaccessible);
}
