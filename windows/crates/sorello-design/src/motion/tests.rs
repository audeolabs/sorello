//! Motion (contract: "Motion"): the body on a spring, what leaves fading before what arrives, Reduce Motion
//! cross-fading, and nothing ever drawn above the work area.

use crate::Rect;
use crate::Size;
use crate::motion::{self, Fade, Movement, MovingBody, Spring};
use crate::pill::{self, PillBody, PillForm};
use crate::test_support::displays;

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn the_timings_are_the_contracts() {
    assert_eq!(
        motion::BODY,
        Spring {
            response: 0.26,
            damping_fraction: 0.88
        }
    );
    assert_eq!(
        motion::BUD,
        Spring {
            response: 0.34,
            damping_fraction: 0.74
        }
    );
    assert_eq!(motion::HANDOVER, 0.06);
    assert_eq!(motion::ARRIVAL, 0.12);
    assert_eq!(motion::CROSS_FADE, 0.15);
    assert_eq!(motion::APPEAR, 0.15);
    assert_eq!(motion::DROP, 0.1);
}

/// Leaving, the content fades first and the body after it; with Reduce Motion everything cross-fades at once.
#[test]
fn the_body_fades_after_the_content_leaves() {
    let leaving = motion::body_fade(false, Movement::Animated);
    assert_eq!(
        (leaving.delay, leaving.duration),
        (motion::HANDOVER, motion::APPEAR)
    );
    let showing = motion::body_fade(true, Movement::Animated);
    assert_eq!((showing.delay, showing.duration), (0.0, motion::APPEAR));
    for show in [false, true] {
        let still = motion::body_fade(show, Movement::Still);
        assert_eq!((still.delay, still.duration), (0.0, motion::CROSS_FADE));
    }
}

/// A fade is a straight line from where it is to its target, after its delay, and its value at a moment depends
/// only on the moment. Turned round midway it carries on from where it is; turned round before it began, it never
/// moved.
#[test]
fn fades_are_a_pure_function_of_the_moment() {
    let mut fade = Fade::new(0.0);
    assert!(fade.value_at(5.0) == 0.0 && fade.is_settled(5.0));
    fade.move_to(1.0, 10.0, 0.1, 0.2);
    assert_eq!(fade.target(), 1.0);
    assert!(fade.value_at(10.05) == 0.0 && !fade.is_settled(10.05));
    assert!(near(fade.value_at(10.2), 0.5, 1e-6));
    assert!(fade.value_at(10.3) == 1.0 && fade.is_settled(10.3) && fade.value_at(99.0) == 1.0);
    fade.move_to(0.0, 10.25, 0.0, 0.3);
    assert!(near(fade.value_at(10.25), 0.75, 1e-6));
    assert!(near(fade.value_at(10.4), 0.375, 1e-6));
    assert!(fade.value_at(10.6) == 0.0 && fade.is_settled(10.6));
    let mut early = Fade::new(1.0);
    early.move_to(0.0, 0.0, 0.06, 0.15);
    early.move_to(1.0, 0.03, 0.0, 0.15);
    assert!(
        early.value_at(0.03) == 1.0 && early.value_at(0.1) == 1.0,
        "a fade-out that had not begun dimmed it"
    );
    let mut odd = Fade::new(f64::NAN);
    assert_eq!(odd.value_at(0.0), 0.0);
    odd.move_to(7.0, 0.0, 0.0, -1.0);
    assert_eq!(
        odd.value_at(0.0),
        1.0,
        "a fade beyond fully opaque, or with no duration"
    );
    let before = odd;
    odd.move_to(f64::NAN, 0.0, 0.0, 1.0);
    odd.move_to(0.0, f64::INFINITY, 0.0, 1.0);
    assert_eq!(
        odd, before,
        "a target or moment that is not a number moved it"
    );
    odd.move_to(0.0, 1.0, f64::NAN, f64::NAN);
    assert_eq!(odd.value_at(1.0), 0.0);
    odd.snap_to(0.4);
    assert!(odd.value_at(-3.0) == 0.4 && odd.is_settled(-3.0));
    assert!((0.0..=1.0).contains(&odd.value_at(f64::NAN)));
}

/// A body whose right edge moves 100 DIP on `spring` from `at`.
fn sliding(spring_at: f64) -> (MovingBody, PillBody, PillBody) {
    let from = PillBody {
        frame: Rect::new(0.0, 100.0, 100.0, 36.0),
        top_radius: 18.0,
        bottom_radius: 18.0,
    };
    let to = PillBody {
        frame: Rect::new(0.0, 100.0, 200.0, 36.0),
        top_radius: 18.0,
        bottom_radius: 18.0,
    };
    let mut body = MovingBody::new(from, f64::NEG_INFINITY);
    body.move_to(to, spring_at, 0.0);
    (body, from, to)
}

/// The body moves as SwiftUI's `spring(response:dampingFraction:)` would: from rest, settling in about four
/// responses with a damped harmonic spring's overshoot. A new target keeps its place and speed; a delay holds it
/// still.
#[test]
fn the_body_springs_as_swiftuis_do() {
    let (mut body, from, _) = sliding(1.0);
    let edge = |body: &MovingBody, t: f64| body.body_at(t).frame.max_x();
    assert!(near(edge(&body, 1.0), 100.0, 1e-9));
    // Setting out from rest: barely moved in the first microsecond.
    assert!(edge(&body, 1.000_001) - 100.0 < 1e-6);
    let response = motion::BODY.response;
    assert!(near(edge(&body, 1.0 + 4.0 * response), 200.0, 0.05));
    let zeta = motion::BODY.damping_fraction;
    let overshoot = 100.0 * (-std::f64::consts::PI * zeta / (1.0 - zeta * zeta).sqrt()).exp();
    let peak = (0..4_000)
        .map(|i| edge(&body, 1.0 + f64::from(i) * 0.0005))
        .fold(0.0, f64::max);
    assert!(
        near(peak - 200.0, overshoot, 0.05),
        "overshoot {} not {overshoot}",
        peak - 200.0
    );
    // Retargeted midway it carries on from where it is, as fast.
    let h = 1e-6;
    let before = edge(&body, 1.08);
    let speed = (edge(&body, 1.08) - edge(&body, 1.08 - h)) / h;
    body.move_to(
        PillBody {
            frame: Rect::new(0.0, 100.0, 40.0, 36.0),
            ..from
        },
        1.08,
        0.0,
    );
    assert!(near(edge(&body, 1.08), before, 1e-9));
    assert!(near(
        (edge(&body, 1.08 + h) - edge(&body, 1.08)) / h,
        speed,
        speed.abs() * 1e-3 + 1e-3
    ));
    assert!(near(edge(&body, 3.0), 40.0, 0.05));
    assert!(body.is_settled(3.0) && !body.is_settled(1.1));
    // A delay holds it still, then it sets off from rest.
    let mut held = MovingBody::new(from, f64::NEG_INFINITY);
    held.move_to(
        PillBody {
            frame: Rect::new(0.0, 100.0, 200.0, 36.0),
            ..from
        },
        0.0,
        0.02,
    );
    assert!(near(edge(&held, 0.019), 100.0, 1e-9));
    assert!(edge(&held, 0.05) > 100.0);
}

/// A target or a moment that is not a number changes nothing.
#[test]
fn odd_moves_change_nothing() {
    let (mut body, _, to) = sliding(0.0);
    let before = body;
    let nan = PillBody {
        frame: Rect::new(f64::NAN, 0.0, 10.0, 10.0),
        ..to
    };
    body.move_to(nan, 0.5, 0.0);
    assert_eq!(body.target(), to);
    body.move_to(to, f64::INFINITY, 0.0);
    body.move_to(to, f64::NAN, 0.0);
    assert_eq!(body, before);
    assert_eq!(body.body_at(f64::INFINITY), to);
    let at_nan = body.body_at(f64::NAN);
    assert!(at_nan.frame.x.is_finite() && at_nan.frame.width.is_finite());
}

/// The body's grow is quick (most of the way in 0.2 s) and firm (it overshoots by under a DIP on a 200 DIP
/// change), and its outline at a moment depends only on the moment.
#[test]
fn the_body_morphs_quickly_and_firmly() {
    let from = PillBody {
        frame: Rect::new(790.0, 48.0, 156.0, 36.0),
        top_radius: 18.0,
        bottom_radius: 18.0,
    };
    let to = PillBody {
        frame: Rect::new(690.0, 48.0, 356.0, 120.0),
        top_radius: 20.0,
        bottom_radius: 20.0,
    };
    let mut body = MovingBody::new(from, f64::NEG_INFINITY);
    body.move_to(to, 10.0, 0.0);
    assert_eq!(body.body_at(10.0), from);
    assert_eq!(body.target(), to);
    assert!(body.body_at(10.2).frame.width > 156.0 + 0.9 * 200.0);
    let mut widest = 0.0f64;
    for step in 0..=200 {
        let frame = body.body_at(10.0 + f64::from(step) / 200.0).frame;
        widest = widest.max(frame.width);
        assert!(frame.width >= 0.0 && frame.height >= 0.0);
    }
    assert!(widest - 356.0 < 1.0 && widest >= 356.0 - 0.01);
    assert!(body.is_settled(11.5) && !body.is_settled(10.1));
    assert_eq!(body.body_at(10.13), body.body_at(10.13));
    let halfway = body.body_at(10.1);
    body.move_to(from, 10.1, 0.0);
    assert_eq!(body.body_at(10.1), halfway);
    body.snap_to(to);
    assert!(body.body_at(0.0) == to && body.is_settled(0.0));
    let mut waiting = MovingBody::new(from, f64::NEG_INFINITY);
    waiting.move_to(to, 0.0, 0.06);
    assert!(
        waiting.body_at(0.059) == from && waiting.body_at(0.1) != from && waiting.target() == to
    );
    // A ceiling holds the outline's top below it and keeps it through a snap.
    let mut held = MovingBody::new(to, 60.0);
    assert!(
        held.body_at(0.0).frame.min_y() == 60.0
            && held.body_at(0.0).frame.max_y() == to.frame.max_y()
    );
    held.snap_to(from);
    assert!(held.ceiling == 60.0 && held.body_at(0.0).frame.min_y() == 60.0);
    // A ceiling that is not a number holds nothing.
    let free = MovingBody::new(from, f64::NAN);
    assert_eq!(free.body_at(0.0), from);
}

/// The body drops from the rest, touching the top of the work area, to its place, growing only outward from it,
/// and goes back up the same way. On no frame does any of it reach above the work area: not as the spring
/// overshoots on the way back up, nor when it is sent back midway or called back while it goes.
#[test]
fn the_body_never_rises_above_the_work_area() {
    for display in displays() {
        let rest = pill::rest(&display);
        let ceiling = rest.frame.min_y();
        let forms = [
            PillForm::Listening {
                trailing: 30.0,
                cancel: false,
            },
            PillForm::Listening {
                trailing: 52.0,
                cancel: true,
            },
            PillForm::Waiting { trailing: None },
            PillForm::Notice(Size::new(300.0, 90.0)),
        ];
        for form in forms {
            let target = pill::layout(form, &display).body;
            let mut drop = MovingBody::new(rest, ceiling);
            drop.move_to(target, 0.0, 0.0);
            assert_eq!(drop.body_at(0.0), rest);
            for step in 0..=600 {
                let f = drop.body_at(f64::from(step) / 600.0).frame;
                let r = rest.frame;
                assert!(
                    f.min_x() <= r.min_x() + 1e-9
                        && f.max_x() >= r.max_x() - 1e-9
                        && f.min_y() >= r.min_y() - 1e-9
                        && f.max_y() >= r.max_y() - 1e-9,
                    "{form:?} does not grow out of the rest on {display:?}"
                );
            }
            let settled = drop.body_at(1.0).frame;
            assert!(drop.is_settled(1.0));
            assert!(
                near(settled.min_x(), target.frame.min_x(), 0.01)
                    && near(settled.max_y(), target.frame.max_y(), 0.01)
            );
            for hide in [0.03, 0.1, 0.25, 2.0] {
                for back in [None, Some(0.02), Some(0.08), Some(0.2)] {
                    let mut body = MovingBody::new(rest, ceiling);
                    body.move_to(target, 0.0, 0.0);
                    body.move_to(rest, hide, motion::HANDOVER);
                    if let Some(back) = back {
                        body.move_to(target, hide + back, 0.0);
                    }
                    let highest = (0..=4_000)
                        .map(|i| body.body_at(f64::from(i) / 1000.0).frame.min_y())
                        .fold(f64::MAX, f64::min);
                    assert!(
                        highest >= ceiling - 1e-9,
                        "{form:?} reached {} DIP above the work area",
                        ceiling - highest
                    );
                }
            }
        }
    }
}
