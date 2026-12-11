//! The cancel bud (contract: "The cancel bud"): it swells out of the pill's end, pinches free, rests a clear gap
//! away with no neck, and is taken back on the way out.

use crate::bud::{self, CancelBud, Neck, PillEnd};
use crate::motion::{self, Movement};
use crate::pill;
use crate::{Circle, Point, Rect};

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

/// A pill whose end circle is 16 DIP round with its right end at x 1000 on the line y 20, and the bud's resting
/// circle beside it.
const END: PillEnd = PillEnd {
    x: 1000.0,
    radius: 16.0,
    y: 20.0,
};

fn resting() -> Rect {
    Rect::new(1000.0 + pill::BUD_GAP, 8.0, 24.0, 24.0)
}

const RESTING_CENTRE: f64 = 1000.0 + 12.0 + 12.0;

#[test]
fn the_constants_are_the_contracts() {
    assert_eq!(bud::HOME_RADIUS, 7.0);
    assert_eq!(bud::HOME_INSET, 3.0);
    assert_eq!(bud::REACH, 9.0);
}

// A bud resting beside the pill would be joined to it.
const _: () = assert!(bud::REACH < pill::BUD_GAP);

/// The bud starts hidden inside the pill's end, joins it by a neck as it swells, pinches free within 0.3 s, and
/// rests exactly at its place with its × fully in; once free it never rejoins and asks for no more frames.
#[test]
fn the_bud_starts_inside_the_pill_and_pinches_free() {
    let mut model = CancelBud::new();
    assert!(model.frame(0.0, END).is_none());
    assert!(!model.is_showing(0.0));
    model.show(resting(), END, Movement::Animated, 0.0);
    let first = model.frame(0.0, END).expect("a frame");
    assert!(
        first.circle.centre.x + first.circle.radius <= END.x && first.circle.radius < END.radius
    );
    assert_eq!(first.circle.centre.y, END.y);
    assert_eq!(first.glyph_alpha, 0.0);
    let mut necks = vec![];
    let mut overshoot = 0.0f64;
    for step in 0..=60 {
        let t = f64::from(step) / 60.0;
        let frame = model.frame(t, END).expect("a frame");
        if frame.neck.is_some() {
            necks.push(step);
        }
        overshoot =
            overshoot.max(frame.circle.centre.x + frame.circle.radius - (RESTING_CENTRE + 12.0));
    }
    let (joined, free) = (necks[0], *necks.last().expect("a neck"));
    assert!(f64::from(free) / 60.0 <= 0.3);
    assert_eq!(
        necks.len(),
        (free - joined + 1) as usize,
        "the neck rejoins"
    );
    assert!(overshoot < pill::BUD_GAP);
    let last = model.frame(1.0, END).expect("a frame");
    assert!(
        near(last.circle.centre.x, RESTING_CENTRE, 0.01) && near(last.circle.radius, 12.0, 0.01)
    );
    assert!(last.glyph_alpha == 1.0 && last.neck.is_none());
    assert!(!model.needs_frames(1.0) && model.is_showing(1.0));
}

/// When the pill grows as the bud sets out, the bud swells from the end the pill has now, not the one it is
/// growing to, so it never starts detached from the body.
#[test]
fn the_bud_sets_out_from_where_the_pill_is_now() {
    let mut model = CancelBud::new();
    let (now, growing) = (969.5, 1005.5);
    let resting = Rect::new(growing + pill::BUD_GAP, 8.0, 24.0, 24.0);
    model.show(resting, PillEnd { x: now, ..END }, Movement::Animated, 0.0);
    let first = model
        .frame(0.0, PillEnd { x: now, ..END })
        .expect("a frame");
    assert!(first.circle.centre.x + first.circle.radius <= now);
    assert_eq!(first.glyph_alpha, 0.0);
}

/// At home the bud is `HOME_RADIUS` round, its centre `HOME_INSET` past the end circle's centre towards the end:
/// where it sets out from, and where it is taken back to.
#[test]
fn home_is_just_past_the_end_circles_centre() {
    let mut model = CancelBud::new();
    model.show(resting(), END, Movement::Animated, 0.0);
    let out = model.frame(0.0, END).expect("a frame").circle;
    assert_eq!(out.radius, bud::HOME_RADIUS);
    assert!(near(
        out.centre.x,
        END.x - END.radius + bud::HOME_INSET,
        1e-9
    ));
    let narrower = PillEnd { x: 900.0, ..END };
    model.take_back(narrower, Movement::Animated, 1.0);
    // On its way back it closes on that home in the end the pill is going to, and once settled there it is gone.
    let almost = model.frame(1.4, narrower).expect("still going back");
    assert!(near(almost.circle.centre.x, 900.0 - 16.0 + 3.0, 2.0));
    assert!(model.frame(3.0, narrower).is_none() && !model.is_showing(3.0));
}

/// A bud resting beside the pill is never joined to it, and follows it as it changes size.
#[test]
fn a_bud_beside_the_pill_has_no_neck_and_follows_it() {
    let mut model = CancelBud::new();
    model.show(resting(), END, Movement::Still, 0.0);
    let frame = model.frame(0.0, END).expect("a frame");
    assert!(frame.neck.is_none() && frame.glyph_alpha == 1.0);
    assert_eq!(
        frame.circle,
        Circle {
            centre: Point::new(RESTING_CENTRE, END.y),
            radius: 12.0
        }
    );
    assert!(!model.needs_frames(0.0));
    // The pill widens by 20: the bud follows on the body's spring and keeps its gap at rest.
    let wider = PillEnd { x: 1020.0, ..END };
    model.show(
        Rect::new(1020.0 + pill::BUD_GAP, 8.0, 24.0, 24.0),
        wider,
        Movement::Animated,
        1.0,
    );
    assert!(model.needs_frames(1.05));
    let settled = model
        .frame(1.0 + 4.0 * motion::BODY.response, wider)
        .expect("a frame");
    assert!(near(settled.circle.centre.x, RESTING_CENTRE + 20.0, 0.05));
    assert_eq!(settled.glyph_alpha, 1.0);
}

/// The neck meets both circles, thins steadily as the gap opens and is under half a DIP thick before it lets go
/// at `REACH`; it is the same either way round.
#[test]
fn the_neck_thins_to_nothing_before_it_lets_go() {
    let (r1, r2, y, c1) = (19.0, 16.0, 28.0, 300.0);
    let circle = |x: f64, r: f64| Circle {
        centre: Point::new(x, y),
        radius: r,
    };
    let waist = |neck: &Neck| y - (neck.p1.y + 3.0 * neck.h1.y + 3.0 * neck.h3.y + neck.p3.y) / 8.0;
    let mut previous = f64::INFINITY;
    for step in 0..=90 {
        let gap = f64::from(step) / 10.0 - 0.05;
        let c2 = c1 - r1 - r2 - gap;
        let neck = Neck::between(circle(c1, r1), circle(c2, r2)).expect("a neck");
        for p in [neck.p1, neck.p2] {
            assert!(near((p.x - c1).hypot(p.y - y), r1, 1e-6));
        }
        for p in [neck.p3, neck.p4] {
            assert!(near((p.x - c2).hypot(p.y - y), r2, 1e-6));
        }
        let thickness = waist(&neck);
        if gap > 0.0 {
            assert!(thickness < previous + 1e-9);
            previous = thickness;
        }
        assert!(thickness > 0.0);
        let mirrored = Neck::between(circle(-c1, r1), circle(-c2, r2)).expect("a neck");
        assert!(near(mirrored.p1.x, -neck.p1.x, 1e-6) && near(mirrored.p3.x, -neck.p3.x, 1e-6));
    }
    assert!(previous < 0.5);
    for gap in [bud::REACH, bud::REACH + 0.5, 30.0] {
        assert!(Neck::between(circle(c1, r1), circle(c1 - r1 - r2 - gap, r2)).is_none());
    }
    assert!(
        Neck::between(circle(c1, r1), circle(c1 - 2.0, 7.0)).is_none(),
        "a bud inside the end has no neck"
    );
    let off_line = Circle {
        centre: Point::new(c1 - r1 - r2, y + 3.0),
        radius: r2,
    };
    assert!(
        Neck::between(circle(c1, r1), off_line).is_none(),
        "circles off one line have no neck"
    );
}

/// When toggle listening ends the pill takes the bud back: its × fades at once, it slips inside the pill's end,
/// and is gone, asking for no more frames.
#[test]
fn the_pill_takes_the_bud_back() {
    let mut model = CancelBud::new();
    model.show(resting(), END, Movement::Still, 0.0);
    model.take_back(END, Movement::Animated, 1.0);
    assert!(
        model
            .frame(1.0 + motion::HANDOVER, END)
            .map_or(0.0, |f| f.glyph_alpha)
            <= 0.0
    );
    let mut gone = None;
    let mut inside = false;
    for step in 0..=90 {
        let t = 1.0 + f64::from(step) / 60.0;
        match model.frame(t, END) {
            Some(frame) => inside |= frame.circle.centre.x + frame.circle.radius <= END.x,
            None if gone.is_none() => gone = Some(t),
            None => {}
        }
    }
    assert!(inside);
    let gone = gone.expect("the bud is never gone");
    assert!((1.15..=2.5).contains(&gone));
    assert!(!model.needs_frames(2.5) && !model.is_showing(2.5));
    // Sent out again once it is home, it swells from the pill's end again.
    model.show(resting(), END, Movement::Animated, 3.0);
    let again = model.frame(3.0, END).expect("a frame");
    assert!(again.circle.centre.x + again.circle.radius <= END.x && again.glyph_alpha == 0.0);
}

/// Called back out while it is being taken back, it turns round from where it is.
#[test]
fn a_bud_called_back_turns_round() {
    let mut model = CancelBud::new();
    model.show(resting(), END, Movement::Still, 0.0);
    model.take_back(END, Movement::Animated, 1.0);
    let midway = model.frame(1.05, END).expect("a frame");
    model.show(resting(), END, Movement::Animated, 1.05);
    let turned = model.frame(1.05, END).expect("a frame");
    assert!(near(turned.circle.centre.x, midway.circle.centre.x, 1e-9));
    let back = model.frame(2.5, END).expect("a frame");
    assert!(near(back.circle.centre.x, RESTING_CENTRE, 0.01) && back.glyph_alpha == 1.0);
}

/// With Reduce Motion nothing travels: the bud is simply there, then simply gone.
#[test]
fn reduce_motion_moves_nothing() {
    let mut model = CancelBud::new();
    model.show(resting(), END, Movement::Still, 1.0);
    assert_eq!(
        model.frame(1.0, END).map(|f| f.circle.centre.x),
        Some(RESTING_CENTRE)
    );
    assert!(!model.needs_frames(1.0));
    model.take_back(END, Movement::Still, 2.0);
    assert!(model.frame(2.0, END).is_none());
    assert!(!model.needs_frames(2.0) && !model.is_showing(2.0));
    // Taken back when it is not out, nothing happens.
    let mut home = CancelBud::new();
    home.take_back(END, Movement::Animated, 0.0);
    assert!(!home.is_showing(0.0) && home.frame(0.0, END).is_none());
}
