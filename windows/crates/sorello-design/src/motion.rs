//! Every timing of the pill (the Mac's ARCHITECTURE.md, section 8, "Motion"), and the values that move by them. Each
//! moving value is computed in closed form from where it set off and when, so its value at a moment is a pure function
//! of that moment: a frame drawn twice is the same frame, and a snapshot is what the screen showed.

use crate::geometry::{Rect, coordinate};
use crate::pill::PillBody;

/// A damped spring as SwiftUI's `spring(response:dampingFraction:)` moves a value: unit mass, stiffness
/// `(2π / response)²`, damping `4π · damping_fraction / response`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Roughly how long, in seconds, one oscillation would take undamped.
    pub response: f64,
    /// 1 is critically damped; below it the value overshoots.
    pub damping_fraction: f64,
}

/// The body growing and shrinking between forms: quick and firm, a touch of give, no wobble.
pub const BODY: Spring = Spring {
    response: 0.26,
    damping_fraction: 0.88,
};
/// The cancel bud budding off the pill and being taken back: a touch behind the body and with a little more give,
/// so it swells out of the pill's end and pinches free.
pub const BUD: Spring = Spring {
    response: 0.34,
    damping_fraction: 0.74,
};
/// At each change of form what leaves fades first, in this long, in seconds.
pub const HANDOVER: f64 = 0.06;
/// How long what arrives takes to fade in, once what left has gone.
pub const ARRIVAL: f64 = 0.12;
/// With Reduce Motion nothing travels: each form cross-fades into the next in this long.
pub const CROSS_FADE: f64 = 0.15;
/// The body fading in as it drops down, and out as it goes back up.
pub const APPEAR: f64 = 0.15;
/// Appearing, what the pill holds and its cancel bud wait this long, until the body has nearly dropped into place.
pub const DROP: f64 = 0.1;

/// Whether things travel: `Still` with Reduce Motion, or when the pill appears on or changes to a monitor and
/// everything is put in place at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Movement {
    /// Things move to their places.
    Animated,
    /// Nothing travels.
    Still,
}

/// When a fade begins and how long it takes, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FadeSchedule {
    /// How long it holds still first.
    pub delay: f64,
    /// How long it then takes.
    pub duration: f64,
}

/// The body's fade as the pill shows (`showing`) or hides: showing, it fades in at once over `APPEAR`; hiding, it
/// waits `HANDOVER` for what it holds to go, then fades over `APPEAR`; `Still`, it cross-fades at once over
/// `CROSS_FADE`.
pub(crate) fn body_fade(showing: bool, movement: Movement) -> FadeSchedule {
    match (movement, showing) {
        (Movement::Still, _) => FadeSchedule {
            delay: 0.0,
            duration: CROSS_FADE,
        },
        (Movement::Animated, true) => FadeSchedule {
            delay: 0.0,
            duration: APPEAR,
        },
        (Movement::Animated, false) => FadeSchedule {
            delay: HANDOVER,
            duration: APPEAR,
        },
    }
}

/// An opacity, 0 to 1, moving in a straight line from where it is to a target in a given time, after a delay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fade {
    target: f64,
    origin: f64,
    /// Long ago until it is moved: a fade that has never moved is settled at any moment.
    start: f64,
    duration: f64,
}

impl Fade {
    /// Settled at `value`, clamped to 0 to 1; not finite is 0.
    pub fn new(value: f64) -> Self {
        let value = opacity(value);
        Self {
            target: value,
            origin: value,
            start: f64::NEG_INFINITY,
            duration: 0.0,
        }
    }

    /// Where it is going.
    pub fn target(&self) -> f64 {
        self.target
    }

    /// Its value at `time`, 0 to 1. A time that is not a number reads as settled.
    pub fn value_at(&self, time: f64) -> f64 {
        if time.is_nan() || time >= self.start + self.duration {
            self.target
        } else if time <= self.start {
            self.origin
        } else {
            self.origin + (self.target - self.origin) * (time - self.start) / self.duration
        }
    }

    /// At its target and not moving any more at `time`.
    pub fn is_settled(&self, time: f64) -> bool {
        time.is_nan() || time >= self.start + self.duration
    }

    /// From where it is at `now` towards `target` (clamped to 0 to 1), taking `duration`, after holding still for
    /// `delay`. A target or a moment that is not finite changes nothing; a delay or duration that is negative or not
    /// finite is 0.
    pub fn move_to(&mut self, target: f64, now: f64, delay: f64, duration: f64) {
        if !target.is_finite() || !now.is_finite() {
            return;
        }
        self.origin = self.value_at(now);
        self.start = now + non_negative(delay);
        self.duration = non_negative(duration);
        self.target = opacity(target);
    }

    /// At `value` at once, as `new`.
    pub fn snap_to(&mut self, value: f64) {
        *self = Self::new(value);
    }
}

/// A value moving under a spring from where it was, at the speed it had, towards a target, in closed form.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpringValue {
    target: f64,
    origin: f64,
    speed: f64,
    start: f64,
    spring: Spring,
}

impl SpringValue {
    /// At rest at `value` (a coordinate: see `geometry::coordinate`).
    pub(crate) fn new(value: f64) -> Self {
        let value = coordinate(value);
        Self {
            target: value,
            origin: value,
            speed: 0.0,
            start: 0.0,
            spring: BODY,
        }
    }

    pub(crate) fn target(&self) -> f64 {
        self.target
    }

    pub(crate) fn value_at(&self, time: f64) -> f64 {
        self.state(time).0
    }

    /// Close enough to its target, slowly enough, to stop drawing: within a hundredth of a DIP and moving under
    /// half a DIP a second.
    pub(crate) fn is_settled(&self, time: f64) -> bool {
        let (value, velocity) = self.state(time);
        (value - self.target).abs() < 0.01 && velocity.abs() < 0.5
    }

    /// From where it is at `now` and as fast towards `target` on `spring`; or, after holding still for `delay`, from
    /// rest. A target or a moment that is not finite changes nothing.
    pub(crate) fn move_to(&mut self, target: f64, spring: Spring, now: f64, delay: f64) {
        if !target.is_finite() || !now.is_finite() {
            return;
        }
        let (value, velocity) = self.state(now);
        let delay = non_negative(delay);
        *self = Self {
            target: coordinate(target),
            origin: value,
            speed: if delay > 0.0 { 0.0 } else { velocity },
            start: now + delay,
            spring,
        };
    }

    /// At `value` at once, at rest. A value that is not finite changes nothing.
    pub(crate) fn snap_to(&mut self, value: f64) {
        if value.is_finite() {
            *self = Self {
                spring: self.spring,
                ..Self::new(value)
            };
        }
    }

    /// The value and the velocity at `time`.
    fn state(&self, time: f64) -> (f64, f64) {
        let t = time - self.start;
        let Spring {
            response,
            damping_fraction,
        } = self.spring;
        if !(t > 0.0 && t.is_finite() && response > 0.0) {
            // Long past, or no spring at all: there. Not yet begun: where it set off.
            return if t > 0.0 {
                (self.target, 0.0)
            } else {
                (self.origin, if t == 0.0 { self.speed } else { 0.0 })
            };
        }
        let natural = 2.0 * std::f64::consts::PI / response;
        let zeta = damping_fraction.max(0.0);
        let offset = self.origin - self.target;
        let (value, velocity) = if zeta < 1.0 {
            let damped = natural * (1.0 - zeta * zeta).sqrt();
            let decay = (-zeta * natural * t).exp();
            let (a, b) = (offset, (self.speed + zeta * natural * offset) / damped);
            let (s, c) = (damped * t).sin_cos();
            let value = decay * (a * c + b * s);
            (
                value,
                decay * (-zeta * natural * (a * c + b * s) + damped * (-a * s + b * c)),
            )
        } else {
            let b = self.speed + natural * offset;
            let decay = (-natural * t).exp();
            (
                (offset + b * t) * decay,
                (b - natural * (offset + b * t)) * decay,
            )
        };
        if value.is_finite() && velocity.is_finite() {
            (self.target + value, velocity)
        } else {
            (self.target, 0.0)
        }
    }
}

/// The pill's body moving between forms: each edge and each corner radius on the body's spring, so one shape morphs
/// into the next (the rest into a capsule, a capsule into a card).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MovingBody {
    min_x: SpringValue,
    min_y: SpringValue,
    max_x: SpringValue,
    max_y: SpringValue,
    top: SpringValue,
    bottom: SpringValue,
    /// No part of the outline rises above this line, even while the spring overshoots on its way up. The pill sets
    /// it to the rest's top, the top of the work area. One that is not finite holds nothing.
    pub ceiling: f64,
}

impl MovingBody {
    /// At rest as `body`, under `ceiling` (`f64::NEG_INFINITY` for none). A field of `body` that is not finite is 0.
    pub fn new(body: PillBody, ceiling: f64) -> Self {
        let f = body.frame;
        Self {
            min_x: SpringValue::new(f.min_x()),
            min_y: SpringValue::new(f.min_y()),
            max_x: SpringValue::new(f.max_x()),
            max_y: SpringValue::new(f.max_y()),
            top: SpringValue::new(body.top_radius),
            bottom: SpringValue::new(body.bottom_radius),
            ceiling,
        }
    }

    /// Where it is going.
    pub fn target(&self) -> PillBody {
        let (x0, y0) = (self.min_x.target(), self.min_y.target());
        PillBody {
            frame: Rect::new(x0, y0, self.max_x.target() - x0, self.max_y.target() - y0),
            top_radius: self.top.target(),
            bottom_radius: self.bottom.target(),
        }
    }

    /// From where it is at `now`, and as fast, towards `body`; or, after holding still for `delay` where it is,
    /// from rest. A body with a field that is not finite, or a moment that is not finite, changes nothing.
    pub fn move_to(&mut self, body: PillBody, now: f64, delay: f64) {
        if !finite(&body) || !now.is_finite() {
            return;
        }
        let f = body.frame;
        for (value, target) in [
            (&mut self.min_x, f.min_x()),
            (&mut self.min_y, f.min_y()),
            (&mut self.max_x, f.max_x()),
            (&mut self.max_y, f.max_y()),
            (&mut self.top, body.top_radius),
            (&mut self.bottom, body.bottom_radius),
        ] {
            value.move_to(target, BODY, now, delay);
        }
    }

    /// At `body` at once, under the same ceiling. A body with a field that is not finite changes nothing.
    pub fn snap_to(&mut self, body: PillBody) {
        if finite(&body) {
            *self = Self::new(body, self.ceiling);
        }
    }

    /// The outline at `now`: its width and height never below 0, its radii never below 0, its top never above the
    /// ceiling, and every field finite.
    pub fn body_at(&self, now: f64) -> PillBody {
        let x0 = self.min_x.value_at(now);
        let mut y0 = self.min_y.value_at(now);
        if self.ceiling.is_finite() {
            y0 = y0.max(coordinate(self.ceiling));
        }
        let x1 = self.max_x.value_at(now).max(x0);
        let y1 = self.max_y.value_at(now).max(y0);
        PillBody {
            frame: Rect::new(x0, y0, x1 - x0, y1 - y0),
            top_radius: self.top.value_at(now).max(0.0),
            bottom_radius: self.bottom.value_at(now).max(0.0),
        }
    }

    /// Whether every edge and radius has settled at `now`, so the pill can stop drawing.
    pub fn is_settled(&self, now: f64) -> bool {
        [
            self.min_x,
            self.min_y,
            self.max_x,
            self.max_y,
            self.top,
            self.bottom,
        ]
        .iter()
        .all(|v| v.is_settled(now))
    }
}

fn finite(body: &PillBody) -> bool {
    let f = body.frame;
    [
        f.x,
        f.y,
        f.width,
        f.height,
        body.top_radius,
        body.bottom_radius,
    ]
    .iter()
    .all(|v| v.is_finite())
}

fn opacity(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn non_negative(value: f64) -> f64 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests;
