//! S2: the session handle queues and never waits, except for Escape's answer, which it waits for at most 50 ms.

use std::time::Instant;

use sorello_core::testkit::Rig;
use sorello_core::{EngineFailure, EngineReadiness, PillContent, Trigger, timing};

use crate::support::begin_recording;

/// S2: a trigger through the handle is queued and handled at the next pump.
#[test]
fn s2_a_queued_trigger_is_handled_at_the_next_pump() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    handle.trigger(Trigger::TogglePressed, rig.at(0.0));
    assert_eq!(rig.capture.starts(), 0, "queued, not handled");
    rig.pump(0.1);
    assert_eq!(rig.capture.starts(), 1);
}

/// S2: with no one to answer, Escape gives up after 50 ms and lets the key through; the cancel still happens.
#[test]
fn s2_escape_gives_up_after_its_wait_and_the_cancel_still_happens() {
    let mut rig = Rig::new();
    let (_feed, probes) = begin_recording(&mut rig, Trigger::HoldPressed, 0.0);
    let handle = rig.runtime.handle();
    let asked = Instant::now();
    assert!(!handle.escape(rig.at(1.0)), "no answer in time");
    let waited = asked.elapsed();
    assert!(waited >= timing::ESCAPE_ANSWER, "waited {waited:?}");
    assert!(waited < timing::ESCAPE_ANSWER * 20, "waited {waited:?}");
    rig.pump(1.0);
    assert!(probes.released(), "the cancel was handled anyway");
}

/// S2: after the runtime is gone, Escape answers false at once.
#[test]
fn s2_escape_after_the_session_is_gone_is_false() {
    let rig = Rig::new();
    let handle = rig.runtime.handle();
    let at = rig.at(0.0);
    drop(rig);
    assert!(!handle.escape(at));
    handle.trigger(Trigger::HoldPressed, at);
    handle.shutdown();
}

/// The engine's readiness reaches the state through the handle.
#[test]
fn the_engine_readiness_is_told_through_the_handle() {
    let mut rig = Rig::new();
    let handle = rig.runtime.handle();
    handle.engine(EngineReadiness::Failed(EngineFailure::ModelMissing));
    rig.pump(0.0);
    assert_eq!(
        rig.runtime.state().engine(),
        EngineReadiness::Failed(EngineFailure::ModelMissing)
    );
    assert!(!rig.trigger(Trigger::HoldPressed, 1.0));
    assert!(matches!(
        rig.view.last().map(|view| view.pill),
        Some(PillContent::Notice(_))
    ));
    assert_eq!(rig.capture.starts(), 0);
}
