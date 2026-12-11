//! The pill's choreography (contract: "The pill in motion"): `PillMotion` is told what the pill should show and
//! answers, for any moment, one whole frame to draw. Every rule here is the Mac's `PillView` and its overlay, held
//! through the frames alone.

mod support;

use sorello_design::choreography::{
    ContentFrame, Dots, Frames, Outline, PillFrame, PillMotion, Showing,
};
use sorello_design::motion::{self, APPEAR, ARRIVAL, CROSS_FADE, DROP, HANDOVER};
use sorello_design::pill::{Display, PillForm, Regions};
use sorello_design::wave::FRAME_INTERVAL;
use sorello_design::{Rect, Size};
use support::*;

type Motion = PillMotion<u32>;

const HOLD: PillForm = PillForm::Listening {
    trailing: 30.0,
    cancel: false,
};
const TOGGLE: PillForm = PillForm::Listening {
    trailing: 30.0,
    cancel: true,
};
const WAIT: PillForm = PillForm::Waiting { trailing: None };
const CARD: PillForm = PillForm::Notice(Size::new(300.0, 40.0));

fn shown(key: u32, form: PillForm) -> Showing<u32> {
    Showing::Shown { key, form }
}

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

fn near_rect(a: Rect, b: Rect, tolerance: f64) -> bool {
    near(a.min_x(), b.min_x(), tolerance)
        && near(a.min_y(), b.min_y(), tolerance)
        && near(a.max_x(), b.max_x(), tolerance)
        && near(a.max_y(), b.max_y(), tolerance)
}

/// The outline the pill is drawn with now: the last one.
fn outline<K>(frame: &PillFrame<K>) -> &Outline {
    frame.outlines.last().expect("an outline")
}

/// What an outline covers: its body and its bud.
fn covers(outline: &Outline) -> Rect {
    let b = outline.body.frame;
    let (mut x0, mut y0, mut x1, mut y1) = (b.min_x(), b.min_y(), b.max_x(), b.max_y());
    if let Some(bud) = outline.bud {
        let c = bud.circle;
        x0 = x0.min(c.centre.x - c.radius);
        x1 = x1.max(c.centre.x + c.radius);
        y0 = y0.min(c.centre.y - c.radius);
        y1 = y1.max(c.centre.y + c.radius);
    }
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

fn content<K: PartialEq>(frame: &PillFrame<K>, key: K) -> Option<&ContentFrame<K>> {
    frame.contents.iter().rev().find(|c| c.key == key)
}

fn opacity_of<K: PartialEq>(frame: &PillFrame<K>, key: K) -> f64 {
    content(frame, key).map_or(0.0, |c| c.opacity)
}

/// The settled frame of `form` on `display`, placed at once.
fn settled(form: PillForm, display: Display) -> PillFrame<u32> {
    let mut motion = Motion::new();
    motion.place(shown(1, form), display, false, 0.0);
    motion.frame(0.0)
}

fn body_of(form: PillForm, display: Display) -> Rect {
    outline(&settled(form, display)).body.frame
}

/// Appearing, the body starts as the rest, unseen, touching the top of the work area, and drops to its place,
/// fading in over `APPEAR` as it grows; what it holds waits `DROP`, then fades in over `ARRIVAL`. Hidden, what it
/// holds fades over `HANDOVER`, the body holds still that long, then goes back up the same way, fading over
/// `APPEAR`, and is at rest, drawing nothing and asking for no frames, only once all of that is done. On no frame
/// does any of it reach above the work area.
#[test]
fn the_pill_drops_down_and_goes_back_up() {
    for display in displays() {
        for form in [HOLD, TOGGLE, WAIT, CARD] {
            let mut motion = Motion::new();
            motion.show(shown(7, form), display, false, 10.0);
            let first = motion.frame(10.0);
            let rest = outline(&first).body;
            let ceiling = first.ceiling;
            assert_eq!(
                rest.frame.min_y(),
                ceiling,
                "the rest does not touch the top on {display:?}"
            );
            assert!(rest.frame.width > 0.0 && rest.frame.height > 0.0);
            assert_eq!(outline(&first).opacity, 0.0);
            assert_eq!(opacity_of(&first, 7), 0.0);
            let target = body_of(form, display);
            let (mut opacity, mut highest) = (0.0, f64::INFINITY);
            for step in 1..=240 {
                let t = 10.0 + f64::from(step) / 120.0;
                let frame = motion.frame(t);
                let o = outline(&frame);
                highest = highest.min(o.body.frame.min_y());
                assert!(o.opacity >= opacity, "it dimmed as it appeared");
                assert!(near(o.opacity, ((t - 10.0) / APPEAR).min(1.0), 1e-9));
                opacity = o.opacity;
                let held = opacity_of(&frame, 7);
                assert!(near(
                    held,
                    ((t - 10.0 - DROP) / ARRIVAL).clamp(0.0, 1.0),
                    1e-9
                ));
                assert!(
                    o.body.frame.min_x() <= rest.frame.min_x() + 1e-9
                        && o.body.frame.max_x() >= rest.frame.max_x() - 1e-9
                );
            }
            let up = motion.frame(12.0);
            assert!(
                near_rect(outline(&up).body.frame, target, 0.01) && outline(&up).opacity == 1.0
            );

            motion.show(Showing::Hidden, display, false, 12.0);
            let holding = motion.frame(12.0 + HANDOVER * 0.9);
            assert!(
                near_rect(outline(&holding).body.frame, outline(&up).body.frame, 1e-9),
                "it moved too soon"
            );
            assert!(
                near(opacity_of(&holding, 7), 0.1, 1e-9),
                "what it holds does not fade over HANDOVER"
            );
            assert_eq!(outline(&holding).opacity, 1.0);
            let mut rested_at = None;
            for step in 0..=480 {
                let t = 12.0 + f64::from(step) / 240.0;
                let frame = motion.frame(t);
                match frame.outlines.last() {
                    Some(o) => {
                        highest = highest.min(o.body.frame.min_y());
                        assert!(o.opacity <= opacity + 1e-12, "it brightened as it left");
                        opacity = o.opacity;
                        let expected = 1.0 - ((t - 12.0 - HANDOVER) / APPEAR).clamp(0.0, 1.0);
                        assert!(near(o.opacity, expected, 1e-9));
                        assert_ne!(frame.frames, Frames::Idle);
                    }
                    None => {
                        rested_at.get_or_insert(t);
                        assert!(frame.contents.is_empty() && frame.canvas.is_none());
                        assert_eq!(frame.frames, Frames::Idle);
                    }
                }
            }
            let rested_at = rested_at.expect("it never came to rest");
            assert!(
                rested_at >= 12.0 + HANDOVER + APPEAR,
                "it came to rest before it had faded"
            );
            assert!(highest >= ceiling - 1e-9);
        }
    }
}

/// In toggle mode the cancel bud waits `DROP`, until the body has nearly dropped onto its line, then sets out from
/// the body's end as it is then, joined by a neck, pinches free, and rests on the layout's cancel square, centred on
/// it, where no neck joins it and its × is fully in.
#[test]
fn the_bud_buds_off_once_the_pill_has_dropped() {
    for display in displays() {
        let toggle = settled(TOGGLE, display);
        let square = match content(&toggle, 1).expect("content").regions {
            Regions::Capsule {
                cancel: Some(c), ..
            } => c,
            ref other => panic!("no cancel square: {other:?}"),
        };
        let mut motion = Motion::new();
        motion.show(shown(1, TOGGLE), display, false, 0.0);
        for step in 0..12 {
            let t = f64::from(step) / 120.0;
            assert!(
                outline(&motion.frame(t)).bud.is_none(),
                "the bud showed before the body had dropped"
            );
        }
        let start = motion.frame(DROP);
        let bud = outline(&start).bud.expect("the bud sets out at DROP");
        let end = outline(&start).body.frame;
        assert!(near(
            bud.circle.radius,
            sorello_design::bud::HOME_RADIUS,
            1e-9
        ));
        // Home is in the end the body has then, with the end circle the body is growing to.
        let radius = body_of(TOGGLE, display).height / 2.0;
        assert!(near(
            bud.circle.centre.x,
            end.max_x() - radius + sorello_design::bud::HOME_INSET,
            1e-9
        ));
        assert_eq!(bud.glyph_alpha, 0.0);
        let necks: Vec<bool> = (0..=60)
            .map(|step| {
                outline(&motion.frame(DROP + f64::from(step) / 120.0))
                    .bud
                    .is_some_and(|b| b.neck.is_some())
            })
            .collect();
        let joined = necks
            .iter()
            .position(|&n| n)
            .expect("never joined by a neck");
        let free = necks.iter().rposition(|&n| n).expect("never joined");
        assert!(necks[joined..=free].iter().all(|&n| n), "the neck rejoined");
        assert!(
            f64::from(u32::try_from(free).expect("small")) / 120.0 <= 0.3,
            "it did not pinch free in 0.3 s"
        );
        let rest = outline(&motion.frame(2.0)).bud.expect("the bud at rest");
        assert!(rest.neck.is_none() && rest.glyph_alpha == 1.0);
        assert_eq!(rest.circle.centre.x, square.mid_x());
        assert_eq!(
            rest.circle.centre.y,
            square.mid_y(),
            "the drawn bud is off its click square"
        );
        assert_eq!(rest.circle.radius, square.width / 2.0);
    }
}

/// A bud already out follows the pill as it changes size, on the body's spring, keeping its gap; taken back as the
/// pill hides, its × fades within `HANDOVER`, it slips into the end of the rest the pill is going to and is gone;
/// called back out while it goes, it turns round from where it is.
#[test]
fn the_bud_follows_is_taken_back_and_turns_round() {
    let display = top_taskbar_2x();
    let mut motion = Motion::new();
    motion.place(shown(1, TOGGLE), display, false, 0.0);
    let wider = PillForm::Listening {
        trailing: 50.0,
        cancel: true,
    };
    motion.show(shown(1, wider), display, false, 1.0);
    let target = settled(wider, display);
    let target_bud = outline(&target).bud.expect("bud");
    let early = outline(&motion.frame(1.05)).bud.expect("bud");
    assert!(early.neck.is_none());
    let later = outline(&motion.frame(1.0 + 4.0 * motion::BODY.response))
        .bud
        .expect("bud");
    assert!(near(
        later.circle.centre.x,
        target_bud.circle.centre.x,
        0.05
    ));

    motion.show(Showing::Hidden, display, false, 3.0);
    let fading = outline(&motion.frame(3.0 + HANDOVER)).bud;
    assert!(
        fading.is_none_or(|b| b.glyph_alpha <= 0.0),
        "the × had not faded within HANDOVER"
    );
    let midway = outline(&motion.frame(3.1))
        .bud
        .expect("the bud on its way back");
    motion.show(shown(1, wider), display, false, 3.1);
    let turned = outline(&motion.frame(3.1))
        .bud
        .expect("the bud turned round");
    assert!(
        near(turned.circle.centre.x, midway.circle.centre.x, 1e-9),
        "it did not turn round where it was"
    );
    let back = outline(&motion.frame(6.0)).bud.expect("the bud back out");
    assert!(
        near(back.circle.centre.x, target_bud.circle.centre.x, 0.01) && back.glyph_alpha == 1.0
    );

    let mut gone = Motion::new();
    gone.place(shown(1, TOGGLE), display, false, 0.0);
    gone.show(Showing::Hidden, display, false, 1.0);
    let mut inside = false;
    let mut vanished = None;
    for step in 0..=240 {
        let t = 1.0 + f64::from(step) / 120.0;
        let frame = gone.frame(t);
        match frame
            .outlines
            .last()
            .and_then(|o| o.bud.map(|b| (o.body.frame, b)))
        {
            Some((body, bud)) => inside |= bud.circle.centre.x <= body.max_x(),
            None => {
                vanished.get_or_insert(t);
            }
        }
    }
    assert!(inside, "it never slipped into the pill's end");
    assert!(vanished.is_some_and(|t| t < 3.0));
}

/// Changing form, what leaves fades out over `HANDOVER` from where it is, and stays where it was drawn, with the dots
/// it had, while it fades; then what arrives fades in over `ARRIVAL`. The same content in a new form (the time
/// gaining a digit) is not faded: it is laid out again in place.
#[test]
fn what_leaves_fades_where_it_was_drawn_then_what_arrives() {
    let display = top_taskbar_2x();
    let mut motion = Motion::new();
    motion.place(shown(1, HOLD), display, false, 0.0);
    for frame in 0..=60 {
        motion.hear(0.9, Some(1), f64::from(frame) / 60.0);
    }
    let before = motion.frame(1.0);
    let leaving = content(&before, 1).expect("the wave").clone();
    motion.show(shown(2, WAIT), display, false, 1.0);
    for frame in 61..=120 {
        motion.hear(0.0, Some(1), f64::from(frame) / 60.0);
    }
    for step in 0..=30 {
        let t = 1.0 + f64::from(step) / 240.0;
        let frame = motion.frame(t);
        let old = frame.contents.iter().find(|c| c.key == 1);
        if t < 1.0 + HANDOVER - 1e-9 {
            let old = old.expect("what leaves is drawn until its fade ends");
            assert!(near(old.opacity, 1.0 - (t - 1.0) / HANDOVER, 1e-9));
            assert_eq!(old.regions, leaving.regions, "what leaves moved");
            assert_eq!(old.dots, leaving.dots, "what leaves changed its dots");
        } else {
            assert!(old.is_none(), "what left is still drawn after its fade");
        }
        let new = opacity_of(&frame, 2);
        assert!(near(
            new,
            ((t - 1.0 - HANDOVER) / ARRIVAL).clamp(0.0, 1.0),
            1e-9
        ));
    }
    // Leaving content is drawn under what arrives.
    let both = motion.frame(1.01);
    assert_eq!(
        both.contents.iter().map(|c| c.key).collect::<Vec<_>>(),
        vec![1, 2]
    );

    // The same content, wider: laid out again at once, not faded; the body springs to it.
    let mut ticking = Motion::new();
    ticking.place(shown(3, HOLD), display, false, 0.0);
    let wider = PillForm::Listening {
        trailing: 40.0,
        cancel: false,
    };
    ticking.show(shown(3, wider), display, false, 1.0);
    let at = ticking.frame(1.0);
    assert_eq!(at.contents.len(), 1);
    assert_eq!(at.contents[0].opacity, 1.0);
    assert_eq!(
        at.contents[0].regions,
        content(&settled(wider, display), 1).expect("c").regions
    );
}

/// A fade-out that has not begun yet never dims the pill when it is shown again, and a pill called back while it is
/// going back up turns round from where it is, as bright as it was, without coming to rest.
#[test]
fn the_body_fade_is_cancelled_or_started_only_by_a_change_of_visibility() {
    let display = top_taskbar_2x();
    let mut quick = Motion::new();
    quick.place(shown(1, HOLD), display, false, 0.0);
    quick.show(Showing::Hidden, display, false, 1.0);
    quick.show(shown(2, HOLD), display, false, 1.03);
    for step in 0..=60 {
        let t = 1.0 + f64::from(step) / 120.0;
        assert_eq!(
            outline(&quick.frame(t)).opacity,
            1.0,
            "a fade-out that had not begun dimmed it at {t}"
        );
    }

    let mut back = Motion::new();
    back.show(shown(1, HOLD), display, false, 0.0);
    back.show(Showing::Hidden, display, false, 1.0);
    let before = back.frame(1.12);
    back.show(shown(2, HOLD), display, false, 1.12);
    let after = back.frame(1.12);
    assert!(near_rect(
        outline(&before).body.frame,
        outline(&after).body.frame,
        1e-9
    ));
    assert!(near(
        outline(&before).opacity,
        outline(&after).opacity,
        1e-12
    ));
    assert!(outline(&after).opacity > 0.0 && outline(&after).opacity < 1.0);
    let settled_frame = back.frame(3.0);
    assert!(near_rect(
        outline(&settled_frame).body.frame,
        body_of(HOLD, display),
        1e-6
    ));
    assert_eq!(outline(&settled_frame).opacity, 1.0);
    for step in 0..=400 {
        assert!(
            !back
                .frame(1.12 + f64::from(step) / 200.0)
                .outlines
                .is_empty(),
            "it came to rest on the way"
        );
    }

    // Changing form while shown leaves the body's opacity alone.
    let mut forms = Motion::new();
    forms.show(shown(1, HOLD), display, false, 0.0);
    forms.show(shown(2, WAIT), display, false, 0.05);
    assert!(near(outline(&forms.frame(0.1)).opacity, 0.1 / APPEAR, 1e-9));
}

/// With Reduce Motion nothing travels: the body is at its place at once and fades in there over `CROSS_FADE`,
/// hidden it fades out there; forms cross-fade over `CROSS_FADE`, what arrives not waiting; the wave stands still at
/// the level heard last and the wait is a still row; the bud is simply there, then simply gone. Changing size, the
/// outline it had fades out under the new one over `CROSS_FADE`.
#[test]
fn with_reduce_motion_nothing_travels() {
    let display = top_taskbar_2x();
    let target = body_of(TOGGLE, display);
    let mut motion = Motion::new();
    motion.show(shown(1, TOGGLE), display, true, 0.0);
    for step in 0..=40 {
        let t = f64::from(step) / 120.0;
        let frame = motion.frame(t);
        let o = outline(&frame);
        assert!(near_rect(o.body.frame, target, 1e-9), "it travelled");
        assert!(near(o.opacity, (t / CROSS_FADE).min(1.0), 1e-9));
        assert!(near(opacity_of(&frame, 1), (t / CROSS_FADE).min(1.0), 1e-9));
        let bud = o.bud.expect("the bud is simply there");
        assert!(bud.neck.is_none() && bud.glyph_alpha == 1.0);
    }
    motion.hear(0.8, Some(1), 1.0);
    let held = motion.frame(1.0);
    let Dots::Wave(wave) = &content(&held, 1).expect("wave").dots else {
        panic!("no wave")
    };
    let mut still = Motion::new();
    still.place(shown(1, HOLD), display, true, 0.0);
    still.hear(0.8, Some(1), 0.0);
    let still_frame = still.frame(5.0);
    let Dots::Wave(other) = &content(&still_frame, 1).expect("wave").dots else {
        panic!("no wave")
    };
    assert_eq!(wave.dots.len(), other.dots.len());
    assert!(
        wave.dots
            .iter()
            .any(|d| d.radius > sorello_design::wave::REST_RADIUS),
        "the held level does not show"
    );
    assert_eq!(wave.mark.radius, other.mark.radius);

    motion.show(shown(2, CARD), display, true, 2.0);
    let crossing = motion.frame(2.05);
    assert!(near(
        opacity_of(&crossing, 1),
        1.0 - 0.05 / CROSS_FADE,
        1e-9
    ));
    assert!(
        near(opacity_of(&crossing, 2), 0.05 / CROSS_FADE, 1e-9),
        "what arrives waited"
    );
    assert_eq!(
        crossing.outlines.len(),
        2,
        "the old outline does not cross-fade"
    );
    assert!(near_rect(
        crossing.outlines[1].body.frame,
        body_of(CARD, display),
        1e-9
    ));
    assert!(near(
        crossing.outlines[0].opacity,
        1.0 - 0.05 / CROSS_FADE,
        1e-9
    ));
    assert!(
        crossing.outlines[0].bud.is_some(),
        "the old outline lost its bud"
    );
    assert!(
        crossing.outlines[1].bud.is_none(),
        "the bud did not go at once"
    );
    assert_eq!(motion.frame(2.0 + CROSS_FADE).outlines.len(), 1);

    let mut wait = Motion::new();
    wait.show(shown(1, WAIT), display, true, 0.0);
    let a = wait.frame(1.0);
    let b = wait.frame(1.37);
    assert_eq!(a.contents, b.contents, "the still wait moved");
    assert_eq!(b.frames, Frames::Idle);

    motion.show(Showing::Hidden, display, true, 3.0);
    let going = motion.frame(3.05);
    assert!(
        near_rect(outline(&going).body.frame, body_of(CARD, display), 1e-9),
        "it travelled as it hid"
    );
    assert!(near(outline(&going).opacity, 1.0 - 0.05 / CROSS_FADE, 1e-9));
    assert!(motion.frame(3.0 + CROSS_FADE).outlines.is_empty());
}

/// A frame depends only on what the pill was told and the moment asked: asking twice, out of order, or not at all
/// changes nothing.
#[test]
fn a_frame_is_a_pure_function_of_the_moment() {
    let display = laptop_125();
    let script = |motion: &mut Motion, ask: &mut dyn FnMut(&Motion, f64)| {
        let events: [(f64, Showing<u32>); 6] = [
            (0.0, shown(1, TOGGLE)),
            (
                0.4,
                shown(
                    1,
                    PillForm::Listening {
                        trailing: 44.0,
                        cancel: true,
                    },
                ),
            ),
            (0.9, shown(2, WAIT)),
            (1.3, shown(3, CARD)),
            (1.35, Showing::Hidden),
            (1.5, shown(4, HOLD)),
        ];
        let mut next = 0;
        for step in 0..=480 {
            let t = f64::from(step) / 240.0;
            motion.hear(((t * 7.0).sin() + 1.0) / 2.0, Some(1), t);
            while next < events.len() && events[next].0 <= t {
                motion.show(events[next].1.clone(), display, false, t);
                next += 1;
            }
            ask(motion, t);
        }
    };
    let mut asked = Motion::new();
    let mut seen = vec![];
    script(&mut asked, &mut |m, t| {
        let frame = m.frame(t);
        assert_eq!(frame, m.frame(t), "asking twice changed the frame");
        let _ = m.frame(t - 0.37);
        let _ = m.frame(t + 5.0);
        assert_eq!(frame, m.frame(t), "asking other moments changed the frame");
        seen.push(frame);
    });
    let mut silent = Motion::new();
    script(&mut silent, &mut |_, _| {});
    assert_eq!(asked, silent, "asking for frames changed the motion");
    // The last state, asked out of order, gives what was asked in order for moments after the last input.
    for t in [2.0, 2.5, 1.9999, 4.0] {
        assert_eq!(asked.frame(t), silent.frame(t));
    }
    assert!(seen.iter().any(|f| f.contents.len() >= 2));
}

/// The pill asks for frames only while something moves, fades or the wave runs, at most 60 a second, and 15 a second
/// with Reduce Motion once the body has settled; a settled notice, a still wait and a pill at rest ask for none, so
/// the pill costs nothing when nothing moves.
#[test]
fn frames_stop_when_nothing_moves() {
    let display = top_taskbar_2x();
    let idle_after = |motion: &Motion, from: f64| {
        (0..=2_000)
            .map(|step| from + f64::from(step) / 400.0)
            .find(|&t| motion.frame(t).frames == Frames::Idle)
    };
    for (form, reduce, idles) in [
        (HOLD, false, false),
        (TOGGLE, false, false),
        (WAIT, false, false),
        (CARD, false, true),
        (HOLD, true, false),
        (WAIT, true, true),
        (CARD, true, true),
    ] {
        let mut motion = Motion::new();
        motion.show(shown(1, form), display, reduce, 0.0);
        let fastest = if reduce { 1.0 / 15.0 } else { FRAME_INTERVAL };
        assert_eq!(motion.frame(0.01).frames, Frames::Every(fastest));
        let idle = idle_after(&motion, 0.0);
        assert_eq!(idle.is_some(), idles, "{form:?} reduce {reduce}");
        if let Some(at) = idle {
            assert!(at < 2.0, "{form:?} kept drawing for {at} s");
            for t in [at, at + 1.0, at + 100.0] {
                assert_eq!(
                    motion.frame(t).frames,
                    Frames::Idle,
                    "it started again at {t}"
                );
            }
        } else if reduce {
            assert_eq!(motion.frame(3.0).frames, Frames::Every(1.0 / 15.0));
        } else {
            assert_eq!(motion.frame(3.0).frames, Frames::Every(FRAME_INTERVAL));
        }
        motion.show(Showing::Hidden, display, reduce, 4.0);
        let rest = idle_after(&motion, 4.0).expect("it never stopped after hiding");
        assert!(rest < 6.0 && motion.frame(rest).outlines.is_empty());
    }
    assert_eq!(Motion::new().frame(0.0).frames, Frames::Idle);
    assert!(Motion::new().frame(0.0).outlines.is_empty());
}

/// Stop takes clicks `DROP + ARRIVAL` after the pill begins to drop, once the body is in place and fully there;
/// Cancel `DROP + BUD.response` after, once its bud has reached its square. A change of form while the pill is up
/// does not make them wait again; hidden, there are none; a hold dictation has none.
#[test]
fn each_control_waits_until_it_is_drawn() {
    let display = top_taskbar_2x();
    let toggle = settled(TOGGLE, display);
    let square = match content(&toggle, 1).expect("c").regions {
        Regions::Capsule {
            cancel: Some(c), ..
        } => c,
        _ => panic!("no square"),
    };
    let body = body_of(TOGGLE, display);
    let mut motion = Motion::new();
    motion.show(shown(1, TOGGLE), display, false, 5.0);
    let stop_at = 5.0 + DROP + ARRIVAL;
    let cancel_at = 5.0 + DROP + motion::BUD.response;
    assert_eq!(motion.frame(stop_at - 1e-6).controls.stop, None);
    let frame = motion.frame(stop_at);
    assert_eq!(frame.controls.stop, Some(body));
    assert_eq!(outline(&frame).opacity, 1.0);
    assert!(
        near_rect(outline(&frame).body.frame, body, 0.5),
        "Stop is not in place yet"
    );
    assert_eq!(motion.frame(cancel_at - 1e-6).controls.cancel, None);
    let frame = motion.frame(cancel_at);
    assert_eq!(frame.controls.cancel, Some(square));
    assert!(
        covers(outline(&frame)).max_x() >= square.max_x() - 0.5,
        "the bud is short of its square"
    );
    let wider = PillForm::Listening {
        trailing: 60.0,
        cancel: true,
    };
    motion.show(shown(1, wider), display, false, 9.0);
    assert!(
        motion.frame(9.0).controls.stop.is_some() && motion.frame(9.0).controls.cancel.is_some()
    );
    motion.show(Showing::Hidden, display, false, 10.0);
    assert_eq!(motion.frame(10.0).controls.stop, None);
    let mut hold = Motion::new();
    hold.place(shown(1, HOLD), display, false, 0.0);
    assert_eq!(hold.frame(5.0).controls.stop, None);
}

/// A change of monitor or work area while the pill shows the same thing puts everything in place at once there; a
/// new dictation on another monitor drops afresh on it, with nothing left on the old one.
#[test]
fn a_new_monitor_places_or_drops_afresh() {
    let (a, b) = (top_taskbar_2x(), left_monitor_100());
    let mut motion = Motion::new();
    motion.place(shown(1, HOLD), a, false, 0.0);
    motion.show(shown(1, HOLD), b, false, 1.0);
    let at = motion.frame(1.0);
    assert!(
        near_rect(outline(&at).body.frame, body_of(HOLD, b), 1e-9) && outline(&at).opacity == 1.0
    );
    assert_eq!(opacity_of(&at, 1), 1.0);
    assert_eq!(at.outlines.len(), 1);

    motion.show(shown(2, HOLD), a, false, 2.0);
    let fresh = motion.frame(2.0);
    assert_eq!(
        fresh.contents.iter().map(|c| c.key).collect::<Vec<_>>(),
        vec![2],
        "the old content stayed"
    );
    assert_eq!(outline(&fresh).opacity, 0.0);
    let drop = outline(&fresh).body.frame;
    assert!(
        drop.width < body_of(HOLD, a).width && near(drop.min_y(), fresh.ceiling, 1e-9),
        "it did not drop afresh"
    );
    assert!(near(fresh.ceiling, a.work_area.min_y(), 1e-9));

    // A change of Reduce Motion while shown is applied at once.
    let mut setting = Motion::new();
    setting.place(shown(1, HOLD), a, false, 0.0);
    setting.show(shown(1, HOLD), a, true, 1.0);
    assert_eq!(setting.frame(1.0).outlines.len(), 1);
    assert_eq!(outline(&setting.frame(1.0)).opacity, 1.0);
}

/// A new dictation's wave starts from rest, whatever the last one heard.
#[test]
fn a_new_dictation_starts_its_wave_from_rest() {
    let display = top_taskbar_2x();
    let mut motion = Motion::new();
    motion.place(shown(1, HOLD), display, false, 0.0);
    for frame in 0..=60 {
        motion.hear(1.0, Some(1), f64::from(frame) / 60.0);
    }
    motion.place(shown(2, HOLD), display, false, 1.0);
    let fresh = motion.frame(1.0);
    let Dots::Wave(wave) = &content(&fresh, 2).expect("wave").dots else {
        panic!("no wave")
    };
    assert!(
        wave.dots
            .iter()
            .all(|d| d.radius == sorello_design::wave::REST_RADIUS)
    );
    assert_eq!(wave.mark.radius, sorello_design::wave::MARK_RADIUS);
}

/// Everything the pill draws from one change to the next lies in the canvas, on whole pixels inside the work area,
/// which grows but never shrinks while the pill is up.
#[test]
fn the_canvas_holds_everything_drawn() {
    for display in displays() {
        let mut motion = Motion::new();
        let steps: [(f64, Showing<u32>); 6] = [
            (0.0, shown(1, TOGGLE)),
            (0.3, shown(2, WAIT)),
            (0.32, shown(3, CARD)),
            (0.8, shown(4, TOGGLE)),
            (0.85, Showing::Hidden),
            (0.9, shown(5, CARD)),
        ];
        let mut next = 0;
        let mut previous: Option<Rect> = None;
        let wa = display.work_area;
        for step in 0..=600 {
            let t = f64::from(step) / 240.0;
            while next < steps.len() && steps[next].0 <= t {
                motion.show(steps[next].1.clone(), display, false, t);
                next += 1;
            }
            let frame = motion.frame(t);
            let Some(canvas) = frame.canvas else { continue };
            assert!(on_pixels(canvas, display.scale), "{canvas:?}");
            assert!(contains(wa, canvas), "the canvas leaves the work area");
            if let Some(p) = previous {
                assert!(
                    contains(canvas, p),
                    "the canvas shrank while the pill was up"
                );
            }
            previous = Some(canvas);
            for o in &frame.outlines {
                let mut drawn = covers(o);
                // What lies above the ceiling is cut off when drawn.
                drawn = Rect::new(
                    drawn.x,
                    drawn.y.max(frame.ceiling),
                    drawn.width,
                    drawn.max_y() - drawn.y.max(frame.ceiling),
                );
                assert!(
                    contains(canvas, drawn),
                    "{drawn:?} outside {canvas:?} at {t} on {display:?}"
                );
            }
            for c in &frame.contents {
                let region = match c.regions {
                    Regions::Capsule { row, .. } => row,
                    Regions::Card { content } => content,
                };
                assert!(contains(canvas, region));
            }
        }
    }
}

/// However often the pill is told something, what it keeps stays bounded.
#[test]
fn memory_is_bounded() {
    let display = top_taskbar_2x();
    let mut motion = Motion::new();
    for step in 0..20_000u32 {
        let t = 1.0 + f64::from(step % 3) * 1e-9;
        motion.show(
            shown(step, if step % 2 == 0 { HOLD } else { CARD }),
            display,
            false,
            t,
        );
        motion.hear(0.5, Some(1), 1.0 + f64::from(step) * 1e-4);
    }
    let frame = motion.frame(1.0);
    assert!(
        frame.contents.len() <= 16,
        "{} contents kept",
        frame.contents.len()
    );
    assert!(frame.outlines.len() <= 2);
}

/// Placed at once, as the snapshots draw it, the pill is its settled self at that moment.
#[test]
fn placed_at_once_it_is_settled() {
    for display in displays() {
        for form in [HOLD, TOGGLE, WAIT, CARD] {
            let mut motion = Motion::new();
            motion.place(shown(1, form), display, false, 3.0);
            let frame = motion.frame(3.0);
            let o = outline(&frame);
            assert_eq!(o.opacity, 1.0);
            assert_eq!(opacity_of(&frame, 1), 1.0);
            assert_eq!(frame.outlines.len(), 1);
            if let PillForm::Listening { cancel: true, .. } = form {
                let bud = o.bud.expect("bud");
                assert!(bud.neck.is_none() && bud.glyph_alpha == 1.0);
                assert!(frame.controls.cancel.is_some() && frame.controls.stop.is_some());
            }
            let r = o.radii;
            assert!(
                r.top <= o.body.frame.width / 2.0 + 1e-9
                    && r.top + r.bottom <= o.body.frame.height + 1e-9
            );
            assert!(on_pixels(o.body.frame, display.scale));
        }
    }
}

/// Inputs that are not finite change nothing.
#[test]
fn odd_inputs_change_nothing() {
    let display = top_taskbar_2x();
    let mut motion = Motion::new();
    motion.place(shown(1, HOLD), display, false, 0.0);
    let before = motion.clone();
    motion.show(shown(2, CARD), display, false, f64::NAN);
    motion.place(shown(2, CARD), display, false, f64::INFINITY);
    motion.hear(0.5, Some(1), f64::NAN);
    assert_eq!(motion, before);
    let frame = motion.frame(f64::NAN);
    assert!(
        frame
            .outlines
            .iter()
            .all(|o| o.body.frame.width.is_finite() && o.opacity.is_finite())
    );
}
