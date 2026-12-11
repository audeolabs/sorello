//! RT2: how timers armed while other timers fire count their time.

use sorello_core::testkit::Rig;
use sorello_core::{NoticeMessage, PillContent, SpeechFailure, Trigger};

use crate::support::record_toggle;

/// RT2: a timer armed by a timer that fires counts from the time the runtime was given, not from the deadline that
/// fired. So a late pump does not always end where pumping at each deadline would: here the start timer (due at
/// 13 s) fires at a pump at 20 s, and the notice it shows stays its full 4 s from 20 s. The real loop wakes at each
/// deadline, so there the two agree to within the loop's own delay.
#[test]
fn rt2_a_timer_armed_while_timers_fire_counts_from_the_pump() {
    let mut rig = Rig::new();
    let first = record_toggle(&mut rig, 0.0, 1.0);
    rig.trigger(Trigger::HoldPressed, 10.0); // its capture never starts: start timer due at 13 s
    first
        .stream
        .take_reply()
        .expect("a reply")
        .send(Err(SpeechFailure::Failed));
    rig.pump(10.5); // "Transcription failed", due to expire at 14.5 s

    rig.pump(20.0);
    let shown = match rig.view.last().map(|view| view.pill) {
        Some(PillContent::Notice(notice)) => Some(notice.message()),
        _ => None,
    };
    assert_eq!(shown, Some(NoticeMessage::MicrophoneUnavailable));
    assert_eq!(
        rig.runtime.next_deadline(),
        Some(rig.at(24.0)),
        "the new notice's 4 s count from the pump at 20 s; the replaced notice's timer is gone"
    );
}

/// Quitting: the composition's wait for the session thread covers the wait for the paste under way and the
/// longest the ports may take to let go (`Ports`' docs): capture and speech one `PORT_RELEASE` each. The inserter
/// port does not wait (ruling A8): the composition keeps the inserter and waits for it itself.
#[test]
fn the_session_thread_bound_covers_the_paste_and_the_ports() {
    use sorello_core::timing::{PASTE_AT_QUIT, PORT_RELEASE, SESSION_AT_QUIT};
    assert!(SESSION_AT_QUIT >= PASTE_AT_QUIT + PORT_RELEASE * 2);
}

/// A8: the paste wait covers the insertion adapter's measured worst path to its outcome, about 4.6 s.
#[test]
fn the_paste_wait_covers_the_inserters_worst_path_to_its_outcome() {
    let worst = std::time::Duration::from_millis(4_600);
    assert!(sorello_core::timing::PASTE_AT_QUIT >= worst);
}
