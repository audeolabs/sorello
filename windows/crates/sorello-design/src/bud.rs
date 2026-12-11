//! The cancel button as a bud of the pill (the Mac's ARCHITECTURE.md, section 8, "Listening"). In toggle mode it swells
//! out of the pill's trailing end, joined by a neck that thins to nothing as the gap opens, so it pinches free; its ×
//! fades in as it parts. When toggle listening ends the pill takes it back. The pill, the bud and the neck are drawn as
//! one shape, so the × looks like part of the pill. What takes the click is the bud's resting circle
//! (`pill::Regions::Capsule::cancel`), not this.

use std::f64::consts::PI;

use crate::geometry::{Circle, Point, Rect, coordinate, length};
use crate::motion::{self, Movement, SpringValue};

/// The bud at home, hidden in the pill's end: this round...
pub const HOME_RADIUS: f64 = 7.0;
/// ...its centre this far past the end circle's centre, towards the pill's end (15 DIP in from the end of a 36 DIP
/// pill).
pub const HOME_INSET: f64 = 3.0;
/// The neck thins to nothing as the gap between the pill and the bud opens to this, under the resting gap
/// (`pill::BUD_GAP`), so a bud resting beside the pill is never joined to it.
pub const REACH: f64 = 9.0;
/// How far the neck spreads over the two circles while they overlap (0 is a point, 1 their outer tangents).
const SPREAD: f64 = 0.6;

/// The pill's trailing end: the right edge `x` of a capsule whose ends are circles of `radius`, on its middle line
/// `y`. For a body `b` it is `PillEnd { x: b.frame.max_x(), radius: b.frame.height / 2, y: b.frame.mid_y() }`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PillEnd {
    /// The body's right edge.
    pub x: f64,
    /// The end circle's radius: half the body's height.
    pub radius: f64,
    /// The middle line the bud travels along.
    pub y: f64,
}

impl PillEnd {
    fn sane(self) -> Self {
        Self {
            x: coordinate(self.x),
            radius: length(self.radius),
            y: coordinate(self.y),
        }
    }

    /// The end circle's centre on the line.
    fn centre(self) -> f64 {
        self.x - self.radius
    }

    /// Where the bud's centre is at home in this end.
    fn home(self) -> f64 {
        self.centre() + HOME_INSET
    }
}

/// The neck's outline, closed: from `p1` on the pill's end along the top curve (handles `h1`, `h3`) to `p3` on the
/// bud's edge, across to `p4`, and back along the bottom curve (handles `h4`, `h2`) to `p2`. Its straight sides lie
/// inside the two circles, which are drawn with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neck {
    /// The top curve's start, on the pill's end circle.
    pub p1: Point,
    /// The top curve's first handle.
    pub h1: Point,
    /// The top curve's second handle.
    pub h3: Point,
    /// The top curve's end, on the bud's circle.
    pub p3: Point,
    /// The bottom curve's start, on the bud's circle.
    pub p4: Point,
    /// The bottom curve's first handle.
    pub h4: Point,
    /// The bottom curve's second handle.
    pub h2: Point,
    /// The bottom curve's end, on the pill's end circle.
    pub p2: Point,
}

impl Neck {
    /// The metaball bridge between the pill's end circle and the bud's, whose spread narrows to nothing as the gap
    /// between them opens to `REACH`. None once it has, while the bud lies wholly inside the pill's end, for a
    /// circle of no size, or for circles whose centres are not on one horizontal line. Its end points lie on the
    /// circles, and it is the same either way round.
    pub(crate) fn between(pill: Circle, bud: Circle) -> Option<Neck> {
        let (c1, r1, y) = (
            coordinate(pill.centre.x),
            length(pill.radius),
            coordinate(pill.centre.y),
        );
        let (c2, r2) = (coordinate(bud.centre.x), length(bud.radius));
        let d = (c2 - c1).abs();
        let on_line = bud.centre.y.is_finite() && coordinate(bud.centre.y) == y;
        if !on_line || r1 <= 0.0 || r2 <= 0.0 || d <= (r1 - r2).abs() + 0.01 || d >= r1 + r2 + REACH
        {
            return None;
        }
        let (mut u1, mut u2) = (0.0, 0.0);
        if d < r1 + r2 {
            u1 = ((r1 * r1 + d * d - r2 * r2) / (2.0 * r1 * d))
                .clamp(-1.0, 1.0)
                .acos();
            u2 = ((r2 * r2 + d * d - r1 * r1) / (2.0 * r2 * d))
                .clamp(-1.0, 1.0)
                .acos();
        }
        let gap = d - r1 - r2;
        let v = SPREAD
            * if gap > 0.0 {
                (1.0 - gap / REACH).powf(1.6)
            } else {
                1.0
            };
        let towards = if c2 > c1 { 0.0 } else { PI };
        let widest = ((r1 - r2) / d).clamp(-1.0, 1.0).acos();
        let a1 = towards + u1 + (widest - u1) * v;
        let a2 = towards - u1 - (widest - u1) * v;
        let a3 = towards + PI - u2 - (PI - u2 - widest) * v;
        let a4 = towards - PI + u2 + (PI - u2 - widest) * v;
        let on = |centre: f64, angle: f64, radius: f64| {
            Point::new(centre + radius * angle.cos(), y + radius * angle.sin())
        };
        let (p1, p2, p3, p4) = (
            on(c1, a1, r1),
            on(c1, a2, r1),
            on(c2, a3, r2),
            on(c2, a4, r2),
        );
        let handle = (v * 2.4).min((p1.x - p3.x).hypot(p1.y - p3.y) / (r1 + r2))
            * (d * 2.0 / (r1 + r2)).min(1.0);
        // A handle never reaches past the middle line, so the neck's two sides never cross as it thins.
        let from = |point: Point, angle: f64, length: f64| {
            let (sin, cos) = angle.sin_cos();
            let to_line = (y - point.y) / sin;
            let length = if sin != 0.0 && to_line >= 0.0 {
                length.min(to_line)
            } else {
                length
            };
            Point::new(point.x + length * cos, point.y + length * sin)
        };
        Some(Neck {
            p1,
            h1: from(p1, a1 - PI / 2.0, r1 * handle),
            h3: from(p3, a3 + PI / 2.0, r2 * handle),
            p3,
            p4,
            h4: from(p4, a4 - PI / 2.0, r2 * handle),
            h2: from(p2, a2 + PI / 2.0, r1 * handle),
            p2,
        })
    }
}

/// The bud at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BudFrame {
    /// The bud's circle, on the pill's middle line.
    pub circle: Circle,
    /// The neck joining it to the pill, while there is one.
    pub neck: Option<Neck>,
    /// How opaque its × is, 0 to 1.
    pub glyph_alpha: f64,
}

/// The bud over time. The pill tells it to come out (`show`) or be taken back (`take_back`), and draws `frame`
/// while it `needs_frames`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CancelBud {
    centre: SpringValue,
    radius: SpringValue,
    phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// In the pill: nothing to draw.
    Home,
    /// Out of the pill, at rest beside it or on its way there.
    Out,
    /// On its way back into the pill since then; home once it has settled there.
    Absorbing { since: f64 },
}

impl Default for CancelBud {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelBud {
    /// A bud at home in the pill.
    pub fn new() -> Self {
        Self {
            centre: SpringValue::new(0.0),
            radius: SpringValue::new(HOME_RADIUS),
            phase: Phase::Home,
        }
    }

    /// Whether the bud is home at `now`: never sent out, or taken back and settled inside.
    fn is_home(&self, now: f64) -> bool {
        match self.phase {
            Phase::Home => true,
            Phase::Out => false,
            Phase::Absorbing { .. } => self.centre.is_settled(now) && self.radius.is_settled(now),
        }
    }

    /// Whether the bud is out at `now`, or on its way out or back.
    pub fn is_showing(&self, now: f64) -> bool {
        !self.is_home(now)
    }

    /// Sends the bud out to rest on `resting` (the layout's cancel square) from `now`. A bud at home swells out of
    /// the pill's end where it is now, `from`, on the bud's spring; one already out follows the pill as it changes
    /// size, on the body's spring; one being taken back turns round from where it is. `Still`, or at a moment that
    /// is not finite, it is placed at once.
    pub fn show(&mut self, resting: Rect, from: PillEnd, movement: Movement, now: f64) {
        let resting = resting.sane();
        let (centre, radius) = (resting.mid_x(), resting.width / 2.0);
        if movement == Movement::Still || !now.is_finite() {
            self.centre.snap_to(centre);
            self.radius.snap_to(radius);
        } else if self.phase == Phase::Out {
            self.centre.move_to(centre, motion::BODY, now, 0.0);
            self.radius.move_to(radius, motion::BODY, now, 0.0);
        } else {
            if self.is_home(now) {
                self.centre.snap_to(from.sane().home());
                self.radius.snap_to(HOME_RADIUS);
            }
            self.centre.move_to(centre, motion::BUD, now, 0.0);
            self.radius.move_to(radius, motion::BUD, now, 0.0);
        }
        self.phase = Phase::Out;
    }

    /// Takes the bud back into the pill's end where the pill is going, `to`, from `now`: its × fades at once, it
    /// slips inside on the bud's spring, and is gone once it has settled there. `Still`, or at a moment that is not
    /// finite, it is gone at once. A bud at home stays home.
    pub fn take_back(&mut self, to: PillEnd, movement: Movement, now: f64) {
        if self.is_home(now) || movement == Movement::Still || !now.is_finite() {
            self.phase = Phase::Home;
            return;
        }
        if self.phase == Phase::Out {
            self.phase = Phase::Absorbing { since: now };
        }
        self.centre.move_to(to.sane().home(), motion::BUD, now, 0.0);
        self.radius.move_to(HOME_RADIUS, motion::BUD, now, 0.0);
    }

    /// Whether the bud moves at `now`: the pill draws frames only then.
    pub fn needs_frames(&self, now: f64) -> bool {
        match self.phase {
            Phase::Home => false,
            Phase::Out | Phase::Absorbing { .. } => {
                !(self.centre.is_settled(now) && self.radius.is_settled(now))
            }
        }
    }

    /// The bud at `now` beside a pill whose end is `end`; none while it is home.
    pub fn frame(&self, now: f64, end: PillEnd) -> Option<BudFrame> {
        if self.is_home(now) {
            return None;
        }
        let end = end.sane();
        let centre = self.centre.value_at(now);
        let radius = self.radius.value_at(now).max(0.01);
        let pill = Circle {
            centre: Point::new(end.centre(), end.y),
            radius: end.radius,
        };
        let circle = Circle {
            centre: Point::new(centre, end.y),
            radius,
        };
        let gap = (centre - end.centre()).abs() - end.radius - radius;
        let parting = ((gap + 2.0) / 10.0).clamp(0.0, 1.0);
        let glyph_alpha = match self.phase {
            Phase::Absorbing { since } => {
                parting.min((1.0 - (now - since) / motion::HANDOVER).max(0.0))
            }
            Phase::Home | Phase::Out => parting,
        };
        Some(BudFrame {
            circle,
            neck: Neck::between(pill, circle),
            glyph_alpha,
        })
    }
}

#[cfg(test)]
mod tests;
