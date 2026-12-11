//! The listening wave and the wait's shimmer (the Mac's ARCHITECTURE.md, section 8, "Listening" and "Waiting").
//!
//! The wave is one row of dots along its box's middle line that shows the voice, its dots growing and brightening
//! with what was said, and comes to rest in the aurora dot at its right end. Its shape is the voice's own over the
//! last `SPAN` seconds, the newest beside the aurora dot, so a syllable is a pulse that crosses the row and leaves
//! it. The pill records the level into a `Recorder` every frame; which dot is how large and bright for a moment is
//! decided here, so the view only draws.

use std::collections::VecDeque;

use crate::geometry::{Dot, Rect};

/// The distance between neighbouring dots, in DIPs.
pub const PITCH: f64 = 6.2;
/// A dot at rest: its radius (a calm line, not a texture).
pub const REST_RADIUS: f64 = 1.4;
/// A dot at rest: its brightness.
pub const REST_BRIGHTNESS: f64 = 0.5;
/// A dot at the top of the swell, still clear of its neighbours.
pub const FULL_RADIUS: f64 = 2.85;
/// The aurora dot's radius at rest.
pub const MARK_RADIUS: f64 = 2.55;
/// How much the voice swells the aurora dot, as a fraction of its radius.
pub const MARK_GROWTH: f64 = 0.35;
/// How many seconds of the voice the row shows: a syllable crosses it in this long.
pub const SPAN: f64 = 0.75;
/// One sweep of the wait's shimmer, in seconds, entering at one end and leaving at the other.
pub const SHIMMER_PERIOD: f64 = 1.1;
/// The wave's and the shimmer's frame interval: at most 60 frames a second, even on a faster display.
pub const FRAME_INTERVAL: f64 = 1.0 / 60.0;

/// The row reads the voice this long ago at its newest end, so the softening has samples on both sides there and
/// the dot beside the aurora dot never jumps as a new level arrives (the aurora dot swells with the voice now).
const READ_DELAY: f64 = 0.045;
/// The followed level's time constants: it rises with a syllable at once and falls quickly after it, so syllables
/// read as distinct pulses.
const RISE: f64 = 0.025;
const FALL: f64 = 0.09;
/// A level read back is softened over this many seconds either side (a standard deviation), so levels that arrive
/// ten times a second draw a smooth row.
const BLUR: f64 = 0.06;
/// After a stall the follower catches up as if this long had passed, not all of it at once.
const LONGEST_STEP: f64 = 0.1;
/// The most frames a recorder keeps and the most dots a row holds, so no input can make either grow without bound.
const MOST_FRAMES: usize = 1_024;
const MOST_DOTS: usize = 1_024;
/// The shimmer's resting brightness, and how much of the swell its spot takes.
const SHIMMER_BRIGHTNESS: f64 = 0.45;
const SHIMMER_SWELL: f64 = 0.7;

/// The widest the aurora dot gets.
const MARK_WIDEST: f64 = MARK_RADIUS * (1.0 + MARK_GROWTH);
/// The room the aurora dot takes at the row's right: its widest, and a gap.
const MARK_ROOM: f64 = 2.0 * MARK_WIDEST + PITCH * 0.9;

/// The pill's frame loop for the wave. Once a frame the pill gives it the level read now, the capture it belongs
/// to and the frame's time; it smooths the level and keeps the last `SPAN` seconds of it, which `wave` reads back.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Recorder {
    /// The followed level, 0 to 1.
    level: f64,
    /// (time, followed level) per frame, oldest first, times rising.
    trace: VecDeque<(f64, f64)>,
    last_frame: Option<f64>,
    capture: Option<u64>,
}

impl Recorder {
    /// A recorder that has heard nothing, for no capture.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The level the row shows now, 0 to 1: the input's, followed.
    pub(crate) fn level(&self) -> f64 {
        self.level
    }

    /// Records `level` (clamped to 0 to 1; not a number is silence), heard during `capture`, for the frame at `now`.
    /// A capture other than the last one starts everything from rest first. Only a finite frame time after the
    /// last one moves the row, so drawing the same moment twice changes nothing.
    pub(crate) fn record(&mut self, level: f64, capture: Option<u64>, now: f64) {
        if capture != self.capture {
            *self = Self {
                capture,
                ..Self::default()
            };
        }
        if !now.is_finite() || self.last_frame.is_some_and(|last| now <= last) {
            return;
        }
        let step = (now - self.last_frame.unwrap_or(now)).min(LONGEST_STEP);
        if step > 0.0 {
            let target = unit(level);
            let constant = if target > self.level { RISE } else { FALL };
            self.level += (target - self.level) * (1.0 - (-step / constant).exp());
        }
        self.trace.push_back((now, self.level));
        let oldest = now - SPAN - 4.0 * BLUR;
        while self.trace.len() > MOST_FRAMES || self.trace.front().is_some_and(|&(t, _)| t < oldest)
        {
            self.trace.pop_front();
        }
        self.last_frame = Some(now);
    }

    /// The level heard `age` seconds before `now`, softened; 0 where nothing was recorded.
    fn level_at(&self, age: f64, now: f64) -> f64 {
        let at = now - age;
        if !at.is_finite() {
            return 0.0;
        }
        let reach = 2.5 * BLUR;
        let first = self.trace.partition_point(|&(t, _)| t < at - reach);
        let (sum, weights) = self
            .trace
            .range(first..)
            .take_while(|&&(t, _)| t <= at + reach)
            .fold((0.0, 0.0), |(sum, weights), &(t, level)| {
                let d = (t - at) / BLUR;
                let weight = (-0.5 * d * d).exp();
                (sum + weight * level, weights + weight)
            });
        if weights > 0.0 { sum / weights } else { 0.0 }
    }
}

/// The voice a wave shows.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Voice<'a> {
    /// What `recorder` has recorded, as it was at the moment `now` (on the clock its frames were recorded on).
    Recorded {
        /// The pill's recorder.
        recorder: &'a Recorder,
        /// The moment to draw.
        now: f64,
    },
    /// A voice held at this level (0 to 1) for the whole row: with Reduce Motion the row stands still at each level.
    Held(f64),
}

impl Voice<'_> {
    /// The level heard `age` seconds ago, as the row shows it.
    fn level_at(self, age: f64) -> f64 {
        match self {
            Voice::Recorded { recorder, now } => recorder.level_at(age + READ_DELAY, now),
            Voice::Held(level) => level,
        }
    }

    /// The level now, which the aurora dot swells with.
    fn now(self) -> f64 {
        match self {
            Voice::Recorded { recorder, .. } => recorder.level(),
            Voice::Held(level) => level,
        }
    }
}

/// The wave's dots and the aurora dot they end in.
#[derive(Clone, Debug, PartialEq)]
pub struct Wave {
    /// The white dots, left to right, a `PITCH` apart.
    pub dots: Vec<Dot>,
    /// The aurora dot, right of the row, at brightness 1.
    pub mark: Dot,
}

/// The wave in `area` for `voice`: the row centred on the box's middle line, leaving room at the right for the aurora
/// dot, every dot wholly inside the box. None when the box has no room for three dots or for the largest dot's
/// height.
pub(crate) fn wave(area: Rect, voice: Voice<'_>) -> Option<Wave> {
    let area = area.sane();
    let xs = row(area.width, area.height, MARK_ROOM);
    let (&first, &last) = (xs.first()?, xs.last()?);
    let length = last - first;
    let y = area.mid_y();
    let dots = xs
        .iter()
        .map(|&x| {
            let lift = lift((x - first) / length, voice);
            Dot::new(
                area.x + x,
                y,
                REST_RADIUS + (FULL_RADIUS - REST_RADIUS) * lift,
                REST_BRIGHTNESS + (1.0 - REST_BRIGHTNESS) * lift,
            )
        })
        .collect();
    let radius =
        (MARK_RADIUS * (1.0 + MARK_GROWTH * swell(voice.now()))).min((area.height / 2.0).max(0.01));
    let mark = Dot::new(
        area.x + (area.width - MARK_WIDEST).max(radius),
        y,
        radius,
        1.0,
    );
    Some(Wave { dots, mark })
}

/// Where the wait's spot is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Spot {
    /// Centred this far along the row: 0 at its left end, 1 at its right; outside that it is entering or leaving
    /// (`sweep` gives it for a moment).
    Sweeping(f64),
    /// With Reduce Motion: the row at rest with only its middle dot lit; of two middle dots, the left one.
    Still,
}

/// The wait's shimmer in `area`: the row at rest across the whole box, centred on its middle line, with a brighter,
/// larger spot. Empty when the box has no room for three dots or for the largest dot's height.
pub(crate) fn shimmer(area: Rect, spot: Spot) -> Vec<Dot> {
    let area = area.sane();
    let xs = row(area.width, area.height, 0.0);
    let (Some(&first), Some(&last)) = (xs.first(), xs.last()) else {
        return vec![];
    };
    let length = last - first;
    let spread = (PITCH / length).max(0.22);
    // The row is centred, so the dot nearest the middle is the middle one by index. With an even count the two middle
    // dots tie, and comparing distances would let rounding pick between them; the left one is lit.
    let lit = (xs.len() - 1) / 2;
    xs.iter()
        .enumerate()
        .map(|(index, &x)| {
            let glow = match spot {
                Spot::Sweeping(sweep) => glow((x - first) / length, sweep, spread),
                Spot::Still => f64::from(u8::from(index == lit)),
            };
            Dot::new(
                area.x + x,
                area.mid_y(),
                REST_RADIUS + (FULL_RADIUS - REST_RADIUS) * SHIMMER_SWELL * glow,
                SHIMMER_BRIGHTNESS + (1.0 - SHIMMER_BRIGHTNESS) * glow,
            )
        })
        .collect()
}

/// Where the shimmer's spot is at `time` seconds: it enters before the row's start and leaves after its end, once
/// every `SHIMMER_PERIOD`, running from -0.3 to 1.3. A time that is not finite gives -1, off the row.
pub(crate) fn sweep(time: f64) -> f64 {
    if !time.is_finite() {
        return -1.0;
    }
    let phase = (time % SHIMMER_PERIOD) / SHIMMER_PERIOD;
    let phase = if phase < 0.0 { phase + 1.0 } else { phase };
    phase * 1.6 - 0.3
}

/// The row's dots' x positions in a `width` by `height` box, leaving `trailing` at the right: centred, a pitch apart,
/// with room for the largest dot at each end, and at most `MOST_DOTS` of them.
fn row(width: f64, height: f64, trailing: f64) -> Vec<f64> {
    let margin = FULL_RADIUS;
    let span = width - trailing - 2.0 * margin;
    if height < 2.0 * FULL_RADIUS || !span.is_finite() || span < 2.0 * PITCH {
        return vec![];
    }
    let columns = ((span / PITCH).floor() as usize).min(MOST_DOTS - 1);
    let min_x = margin + (span - columns as f64 * PITCH) / 2.0;
    (0..=columns).map(|i| min_x + i as f64 * PITCH).collect()
}

/// A level clamped to 0 to 1; not a number is silence.
fn unit(level: f64) -> f64 {
    if level.is_nan() {
        0.0
    } else {
        level.clamp(0.0, 1.0)
    }
}

/// How much of the swell a level takes: nothing for the quietest levels, a background murmur, then rising faster
/// than the level, so a loud word looks clearly larger than a quiet one.
fn swell(level: f64) -> f64 {
    ((unit(level) - 0.15).max(0.0) / 0.85).powf(1.5)
}

/// How far the voice lifts the dot `u` of the way along the row (0 at the far end, 1 beside the aurora dot): the dot
/// shows what was said `(1 - u) * SPAN` ago, none of it at the far end, so the voice rises out of the line there,
/// all of it from a little past the middle, a little less beside the aurora dot, which it settles into.
fn lift(u: f64, voice: Voice<'_>) -> f64 {
    fn smooth(a: f64, b: f64, x: f64) -> f64 {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
    let u = if u.is_finite() {
        u.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let envelope = smooth(0.0, 0.6, u) * (1.0 - 0.2 * smooth(0.85, 1.0, u));
    let lift = swell(voice.level_at((1.0 - u) * SPAN)) * envelope;
    if lift.is_finite() {
        lift.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// How bright the spot at `sweep` makes the dot `u` of the way along the row: 1 under it, 0 away from it.
fn glow(u: f64, sweep: f64, spread: f64) -> f64 {
    let sweep = if sweep.is_finite() { sweep } else { -1.0 };
    let d = ((if u.is_finite() { u } else { 0.0 }) - sweep) / spread.max(0.01);
    let glow = (-d * d).exp();
    if glow < 0.01 { 0.0 } else { glow }
}

#[cfg(test)]
mod tests;
