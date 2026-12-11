//! The pill's choreography (the Mac's ARCHITECTURE.md, section 8, "The pill" and "Motion"): what it shows, how it drops
//! down, changes form, hands over what it holds and goes back up, all as one value. The pill's view tells a
//! `PillMotion` what the pill should now show and, at each frame, draws the `PillFrame` it answers; the view keeps no
//! motion state of its own.

use crate::Dot;
use crate::bud::{BudFrame, CancelBud, PillEnd};
use crate::geometry::{Grid, Rect};
use crate::motion::{
    self, ARRIVAL, CROSS_FADE, DROP, Fade, HANDOVER, Movement, MovingBody, body_fade,
};
use crate::pill::{self, Display, DrawnRadii, PillBody, PillForm, PillLayout, Regions};
use crate::wave::{self, Recorder, Spot, Voice, Wave};

/// With Reduce Motion, once the body has settled, the wave changes only at each level: this many seconds a frame.
pub const STILL_FRAME_INTERVAL: f64 = 1.0 / 15.0;
/// Around what the pill draws, the canvas leaves this much for the springs' give and the edge: across, and down.
const CANVAS_MARGIN_X: f64 = 24.0;
const CANVAS_MARGIN_Y: f64 = 16.0;
/// The most contents kept fading out at once; the oldest, the furthest faded, goes first.
const MOST_LEAVING: usize = 15;

/// What the pill should show.
#[derive(Clone, Debug, PartialEq)]
pub enum Showing<K> {
    /// Nothing: the pill goes back up to its rest and leaves the screen.
    Hidden,
    /// A form holding the content named `key`. Content with a new key is new: what was shown fades out and it fades
    /// in. The same key in another form (the time gaining a digit) is laid out again in place.
    Shown {
        /// Names what the pill holds: a dictation, the wait, a notice.
        key: K,
        /// The form, with the sizes of what it holds as the caller measured them.
        form: PillForm,
    },
}

/// The pill over time: told what it should show, it answers what to draw at any moment.
///
/// A frame is a pure function of what it has been told so far (`show`, `place`, `hear`) and the moment asked: asking
/// twice, out of order or not at all changes nothing. `K` names content; the caller chooses it.
#[derive(Clone, Debug, PartialEq)]
pub struct PillMotion<K> {
    showing: Showing<K>,
    display: Option<Display>,
    reduce_motion: bool,
    /// The target layout; none while hidden.
    layout: Option<PillLayout>,
    /// The rest of the display the pill is on, and where it leaves from.
    rest: PillBody,
    body: Option<MovingBody>,
    bud: CancelBud,
    /// A bud that sets out once the body has dropped: when, and the square it rests on.
    bud_due: Option<(f64, Rect)>,
    opacity: Fade,
    current: Option<Content<K>>,
    leaving: Vec<Leaving<K>>,
    recorder: Recorder,
    /// The level heard last, which the wave stands still at with Reduce Motion.
    level: f64,
    /// When the pill last began to drop: its controls wait from then.
    dropped_at: f64,
    /// With Reduce Motion, the outline the pill had before it changed size, and when it began to fade under the new.
    crossing: Option<(Outline, f64)>,
    canvas: Option<Rect>,
}

/// What the pill holds now.
#[derive(Clone, Debug, PartialEq)]
struct Content<K> {
    key: K,
    form: PillForm,
    regions: Regions,
    /// When it arrived: the wait's sweep starts from its left end then.
    arrived: f64,
    fade: Fade,
}

/// What the pill held, fading out where it was drawn, with the dots it had then.
#[derive(Clone, Debug, PartialEq)]
struct Leaving<K> {
    key: K,
    regions: Regions,
    dots: Dots,
    fade: Fade,
    /// When it has faded out.
    gone: f64,
}

/// One whole frame of the pill: everything to draw at a moment, in the work area's coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct PillFrame<K> {
    /// The pill's outlines, in drawing order: with Reduce Motion, the one it is cross-fading from, then the one it
    /// has. Empty once the pill is hidden and at rest: then its windows leave the screen.
    pub outlines: Vec<Outline>,
    /// The top of the work area on the pixel grid. Nothing is drawn above it: the caller cuts each outline there (a
    /// bud taken back into the rest is rounder than the rest).
    pub ceiling: f64,
    /// What the pill holds, in drawing order: what is fading out, oldest first, then what it holds now.
    pub contents: Vec<ContentFrame<K>>,
    /// The controls that take clicks now.
    pub controls: Controls,
    /// The part of the work area everything drawn lies in, from the last change until the next, on whole pixels; it
    /// only grows while the pill is up. None when nothing is drawn.
    pub canvas: Option<Rect>,
    /// Whether to draw another frame.
    pub frames: Frames,
}

/// The pill's outline at a moment: the body, and the cancel bud joined to it, drawn as one shape in the pill colour
/// with the edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    /// The body.
    pub body: PillBody,
    /// The body's corner radii as they can be drawn.
    pub radii: DrawnRadii,
    /// The cancel bud and the neck joining it, while it is out. Its × is drawn at `opacity × glyph_alpha`.
    pub bud: Option<BudFrame>,
    /// How opaque the whole outline is, 0 to 1.
    pub opacity: f64,
}

/// One form's content at a moment.
#[derive(Clone, Debug, PartialEq)]
pub struct ContentFrame<K> {
    /// The content's key, as it was shown.
    pub key: K,
    /// Where its parts go: the caller draws the time, the words or the notice in them.
    pub regions: Regions,
    /// How opaque all of it is, 0 to 1.
    pub opacity: f64,
    /// Its dots.
    pub dots: Dots,
}

/// A content's dots.
#[derive(Clone, Debug, PartialEq)]
pub enum Dots {
    /// None: a notice, or a row with no room.
    None,
    /// The listening wave: white dots and the aurora dot.
    Wave(Wave),
    /// The wait's row, in the shimmer colour.
    Shimmer(Vec<Dot>),
}

/// The controls that take clicks now, and where. A control waits until it is drawn where it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Controls {
    /// Toggle listening: the whole body stops the dictation.
    pub stop: Option<Rect>,
    /// Toggle listening: the bud's square cancels it.
    pub cancel: Option<Rect>,
}

/// Whether the pill needs another frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Frames {
    /// Nothing moves: draw nothing more until the pill is told something.
    Idle,
    /// Draw again after this many seconds.
    Every(f64),
}

/// How a change is carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// The body travels on its springs and everything fades.
    Animated,
    /// With Reduce Motion: nothing travels, everything cross-fades.
    Fading,
    /// Everything in its place at once.
    AtOnce,
}

impl<K: Clone + PartialEq> Default for PillMotion<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Clone + PartialEq> PillMotion<K> {
    /// A pill that has shown nothing: it draws nothing.
    pub fn new() -> Self {
        Self {
            showing: Showing::Hidden,
            display: None,
            reduce_motion: false,
            layout: None,
            rest: PillBody {
                frame: Rect::default(),
                top_radius: 0.0,
                bottom_radius: 0.0,
            },
            body: None,
            bud: CancelBud::new(),
            bud_due: None,
            opacity: Fade::new(0.0),
            current: None,
            leaving: vec![],
            recorder: Recorder::new(),
            level: 0.0,
            dropped_at: f64::NEG_INFINITY,
            crossing: None,
            canvas: None,
        }
    }

    /// From `now`, the pill shows `showing` on `display`, with or without Reduce Motion.
    ///
    /// Shown from hidden it drops down from its rest; changing form it springs to the new one, what it held fading
    /// out before what it holds fades in; hidden, it goes back up once what it holds has faded. With Reduce Motion
    /// nothing travels and everything cross-fades. A change of display while the pill is up, with the same content,
    /// or a change of Reduce Motion, puts everything in place at once; new content on another display drops afresh
    /// there, leaving nothing on the old one. Telling it what it already shows changes nothing. A moment that is not
    /// finite changes nothing.
    pub fn show(&mut self, showing: Showing<K>, display: Display, reduce_motion: bool, now: f64) {
        if !now.is_finite()
            || (showing == self.showing
                && self.display == Some(display)
                && reduce_motion == self.reduce_motion)
        {
            return;
        }
        self.settle_due_bud(now);
        let up = self.display.is_some() && !self.rested(now);
        let mut change = if reduce_motion {
            Change::Fading
        } else {
            Change::Animated
        };
        if up {
            let same_content = match (&showing, &self.showing) {
                (Showing::Hidden, Showing::Hidden) => true,
                (Showing::Shown { key: a, .. }, Showing::Shown { key: b, .. }) => a == b,
                _ => false,
            };
            if self.display != Some(display) {
                if same_content {
                    change = Change::AtOnce;
                } else {
                    // A new dictation on another display: the pill leaves this one at once and drops on that one.
                    *self = Self {
                        recorder: self.recorder.clone(),
                        level: self.level,
                        ..Self::new()
                    };
                }
            } else if reduce_motion != self.reduce_motion {
                change = Change::AtOnce;
            }
        }
        self.apply(showing, display, reduce_motion, change, now);
    }

    /// At `now`, the pill shows `showing` on `display` with everything in its place at once: settled, opaque, its
    /// bud out and its controls taking clicks. For a picture of one moment (the snapshots). A moment that is not
    /// finite changes nothing.
    pub fn place(&mut self, showing: Showing<K>, display: Display, reduce_motion: bool, now: f64) {
        if !now.is_finite() {
            return;
        }
        self.settle_due_bud(now);
        self.dropped_at = f64::NEG_INFINITY;
        self.apply(showing, display, reduce_motion, Change::AtOnce, now);
    }

    /// The voice's level now, 0 to 1, heard during `capture`, at `now`. The pill's view hears the level once a frame
    /// while listening, before it asks for the frame. A new capture starts the wave from rest; so does new listening
    /// content. A moment that is not finite changes nothing.
    pub fn hear(&mut self, level: f64, capture: Option<u64>, now: f64) {
        if !now.is_finite() {
            return;
        }
        self.recorder.record(level, capture, now);
        self.level = level;
    }

    /// What to draw at `now`.
    pub fn frame(&self, now: f64) -> PillFrame<K> {
        let Some(body) = self.body.filter(|_| !self.rested(now)) else {
            return PillFrame {
                outlines: vec![],
                ceiling: self.rest.frame.min_y(),
                contents: vec![],
                controls: Controls::default(),
                canvas: None,
                frames: Frames::Idle,
            };
        };
        let mut outlines = vec![];
        if let Some((outline, from)) = self.crossing.filter(|&(_, from)| now < from + CROSS_FADE) {
            let left = 1.0 - ((now - from) / CROSS_FADE).clamp(0.0, 1.0);
            outlines.push(Outline {
                opacity: outline.opacity * left,
                ..outline
            });
        }
        outlines.push(self.outline(body, now));
        let mut contents: Vec<ContentFrame<K>> = self
            .leaving
            .iter()
            .filter(|l| now < l.gone)
            .map(|l| ContentFrame {
                key: l.key.clone(),
                regions: l.regions,
                opacity: l.fade.value_at(now),
                dots: l.dots.clone(),
            })
            .collect();
        if let Some(c) = &self.current {
            contents.push(ContentFrame {
                key: c.key.clone(),
                regions: c.regions,
                opacity: c.fade.value_at(now),
                dots: self.dots(c, now),
            });
        }
        PillFrame {
            outlines,
            ceiling: self.rest.frame.min_y(),
            contents,
            controls: self.controls(now),
            canvas: self.canvas,
            frames: self.frames(body, now),
        }
    }

    /// Carries out a change.
    fn apply(
        &mut self,
        showing: Showing<K>,
        display: Display,
        reduce_motion: bool,
        change: Change,
        now: f64,
    ) {
        let was_hidden = matches!(self.showing, Showing::Hidden);
        let before = self
            .body
            .filter(|_| !self.rested(now))
            .map(|b| self.outline(b, now));
        let previous_target = self.layout.map(|l| l.body.frame);
        let rest = pill::rest(&display);
        let layout = match &showing {
            Showing::Hidden => None,
            Showing::Shown { form, .. } => Some(pill::layout(*form, &display)),
        };
        if was_hidden && !matches!(showing, Showing::Hidden) && change != Change::AtOnce {
            self.dropped_at = now;
        }
        let resting = self.rested(now);
        let grow = !resting && self.display == Some(display);
        self.display = Some(display);
        self.reduce_motion = reduce_motion;
        self.rest = rest;
        self.layout = layout;
        let target = layout.map_or(rest, |l| l.body);
        let travels = change == Change::Animated;
        let fades = change != Change::AtOnce;

        // The body.
        let body = self.body.get_or_insert_with(|| {
            MovingBody::new(if was_hidden { rest } else { target }, rest.frame.min_y())
        });
        body.ceiling = rest.frame.min_y();
        let hidden = layout.is_none();
        if travels {
            // From rest it drops down; called back while it goes up, it turns round where it is.
            if was_hidden && resting {
                body.snap_to(rest);
            }
            // Leaving, it holds still while what it holds fades.
            body.move_to(target, now, if hidden { HANDOVER } else { 0.0 });
        } else if hidden && !was_hidden {
            // Nothing travels: it fades where it is.
            body.snap_to(body.body_at(now));
        } else {
            body.snap_to(target);
        }
        let body = *body;

        // The bud.
        let resting_square = layout.and_then(|l| match l.regions {
            Regions::Capsule { cancel, .. } => cancel,
            Regions::Card { .. } => None,
        });
        let end = PillEnd {
            x: target.frame.max_x(),
            radius: target.frame.height / 2.0,
            y: target.frame.mid_y(),
        };
        let movement = if travels {
            Movement::Animated
        } else {
            Movement::Still
        };
        self.bud_due = None;
        match resting_square {
            Some(square) if travels && was_hidden && !self.bud.is_showing(now) => {
                // Dropping, the bud waits until the body is on its line.
                self.bud_due = Some((now + DROP, square));
            }
            Some(square) => {
                let from = PillEnd {
                    x: body.body_at(now).frame.max_x(),
                    ..end
                };
                self.bud.show(square, from, movement, now);
            }
            None => self.bud.take_back(end, movement, now),
        }

        // What the pill holds.
        self.hand_over(showing.clone(), layout, fades, travels && was_hidden, now);
        self.showing = showing;

        // The body's opacity changes only with visibility.
        let showing_now = !hidden;
        let was_showing = self.opacity.target() > 0.0;
        if was_showing != showing_now && fades {
            let schedule = body_fade(
                showing_now,
                if reduce_motion {
                    Movement::Still
                } else {
                    Movement::Animated
                },
            );
            self.opacity.move_to(
                if showing_now { 1.0 } else { 0.0 },
                now,
                schedule.delay,
                schedule.duration,
            );
        } else if was_showing != showing_now || !fades {
            self.opacity.snap_to(if showing_now { 1.0 } else { 0.0 });
        }

        // With Reduce Motion, an outline that changed fades out under the new one.
        let after = self.outline(body, now);
        self.crossing = match before {
            Some(old)
                if change == Change::Fading
                    && old.opacity > 0.0
                    && (old.body != after.body || old.bud != after.bud) =>
            {
                Some((old, now))
            }
            _ => None,
        };

        self.canvas = Some(self.canvas_for(&display, previous_target, grow));
    }

    /// The content leaves and arrives.
    fn hand_over(
        &mut self,
        showing: Showing<K>,
        layout: Option<PillLayout>,
        fades: bool,
        dropping: bool,
        now: f64,
    ) {
        self.leaving.retain(|l| now < l.gone);
        let (key, form) = match showing {
            Showing::Hidden => (None, None),
            Showing::Shown { key, form } => (Some(key), Some(form)),
        };
        let regions = layout.map(|l| l.regions);
        // The same content in another form is laid out again in place.
        if let (Some(c), Some(key), Some(form), Some(regions)) =
            (&mut self.current, &key, form, regions)
            && &c.key == key
        {
            c.form = form;
            c.regions = regions;
            return;
        }
        let fade_out = if self.reduce_motion {
            CROSS_FADE
        } else {
            HANDOVER
        };
        let replacing = self.current.is_some();
        // What leaves fades out where it was drawn, with the dots it had; placed at once, it is simply gone.
        if let Some(c) = self.current.take()
            && fades
        {
            let mut fade = c.fade;
            fade.move_to(0.0, now, 0.0, fade_out);
            let dots = self.dots(&c, now);
            self.leaving.push(Leaving {
                key: c.key,
                regions: c.regions,
                dots,
                fade,
                gone: now + fade_out,
            });
            if self.leaving.len() > MOST_LEAVING {
                self.leaving.remove(0);
            }
        }
        let (Some(key), Some(form), Some(regions)) = (key, form, regions) else {
            return;
        };
        let mut fade = Fade::new(1.0);
        if fades {
            let delay = if dropping {
                DROP
            } else if replacing && !self.reduce_motion {
                HANDOVER
            } else {
                0.0
            };
            fade = Fade::new(0.0);
            fade.move_to(
                1.0,
                now,
                delay,
                if self.reduce_motion {
                    CROSS_FADE
                } else {
                    ARRIVAL
                },
            );
        }
        if matches!(form, PillForm::Listening { .. }) {
            self.recorder = Recorder::new();
        }
        self.current = Some(Content {
            key,
            form,
            regions,
            arrived: now,
            fade,
        });
    }

    /// The outline at `now`, from `body` as it moves.
    fn outline(&self, body: MovingBody, now: f64) -> Outline {
        let shape = if body.is_settled(now) {
            body.body_at(f64::INFINITY)
        } else {
            body.body_at(now)
        };
        let bud = self.bud_at(&body, now);
        let line = match self.layout.map(|l| l.regions) {
            Some(Regions::Capsule {
                cancel: Some(square),
                ..
            }) => square.mid_y(),
            _ => shape.frame.mid_y(),
        };
        let end = PillEnd {
            x: shape.frame.max_x(),
            radius: shape.frame.height / 2.0,
            y: line,
        };
        let moment = if bud.needs_frames(now) {
            now
        } else {
            f64::INFINITY
        };
        Outline {
            body: shape,
            radii: shape.drawn_radii(),
            bud: bud.frame(moment, end),
            opacity: self.opacity.value_at(now),
        }
    }

    /// The bud as it is at `now`, having set out if it was due to.
    fn bud_at(&self, body: &MovingBody, now: f64) -> CancelBud {
        let mut bud = self.bud;
        if let Some((due, square)) = self.bud_due.filter(|&(due, _)| now >= due) {
            let target = body.target();
            let from = PillEnd {
                x: body.body_at(due).frame.max_x(),
                radius: target.frame.height / 2.0,
                y: target.frame.mid_y(),
            };
            bud.show(square, from, Movement::Animated, due);
        }
        bud
    }

    /// A bud due to set out by `now` sets out, so that a change carries on from it.
    fn settle_due_bud(&mut self, now: f64) {
        if let Some(body) = self.body {
            self.bud = self.bud_at(&body, now);
            if self.bud_due.is_some_and(|(due, _)| now >= due) {
                self.bud_due = None;
            }
        }
    }

    /// Whether the pill is hidden and has come to rest by `now`: gone up, faded, its bud home, nothing leaving.
    fn rested(&self, now: f64) -> bool {
        let Some(body) = self.body else {
            return true;
        };
        let now = if now.is_nan() { f64::INFINITY } else { now };
        matches!(self.showing, Showing::Hidden)
            && body.is_settled(now)
            && self.bud_due.is_none()
            && !self.bud_at(&body, now).is_showing(now)
            && self.opacity.is_settled(now)
            && self.leaving.iter().all(|l| now >= l.gone)
            && self
                .crossing
                .is_none_or(|(_, from)| now >= from + CROSS_FADE)
    }

    /// The dots of content `c` at `now`.
    fn dots(&self, c: &Content<K>, now: f64) -> Dots {
        match (c.form, c.regions) {
            (PillForm::Listening { .. }, Regions::Capsule { row, .. }) => {
                let voice = if self.reduce_motion {
                    Voice::Held(self.level)
                } else {
                    Voice::Recorded {
                        recorder: &self.recorder,
                        now,
                    }
                };
                wave::wave(row, voice).map_or(Dots::None, Dots::Wave)
            }
            (PillForm::Waiting { .. }, Regions::Capsule { row, .. }) => {
                let spot = if self.reduce_motion {
                    Spot::Still
                } else {
                    Spot::Sweeping(wave::sweep(now - c.arrived))
                };
                Dots::Shimmer(wave::shimmer(row, spot))
            }
            _ => Dots::None,
        }
    }

    /// The controls that take clicks at `now`: Stop once the body is in place and fully there, Cancel once its bud has
    /// reached its square.
    fn controls(&self, now: f64) -> Controls {
        let Some(layout) = self.layout else {
            return Controls::default();
        };
        match layout.regions {
            Regions::Capsule {
                cancel: Some(square),
                ..
            } => Controls {
                stop: (now >= self.dropped_at + DROP + ARRIVAL).then_some(layout.body.frame),
                cancel: (now >= self.dropped_at + DROP + motion::BUD.response).then_some(square),
            },
            _ => Controls::default(),
        }
    }

    /// Whether anything moves at `now`.
    fn frames(&self, body: MovingBody, now: f64) -> Frames {
        let moving = !body.is_settled(now)
            || self.bud_at(&body, now).needs_frames(now)
            || self.bud_due.is_some_and(|(due, _)| now < due)
            || !self.opacity.is_settled(now)
            || self.leaving.iter().any(|l| now < l.gone)
            || self
                .current
                .as_ref()
                .is_some_and(|c| !c.fade.is_settled(now))
            || self
                .crossing
                .is_some_and(|(_, from)| now < from + CROSS_FADE);
        let runs = match self.current.as_ref().map(|c| c.form) {
            Some(PillForm::Listening { .. }) => true,
            Some(PillForm::Waiting { .. }) => !self.reduce_motion,
            _ => false,
        };
        if !(moving || runs) {
            Frames::Idle
        } else if self.reduce_motion && body.is_settled(now) {
            Frames::Every(STILL_FRAME_INTERVAL)
        } else {
            Frames::Every(wave::FRAME_INTERVAL)
        }
    }

    /// The canvas after a change: the rest, the form shown and the one before it, the bud's square, and room for the
    /// springs' give, inside the work area, on whole pixels; grown from the last while the pill stays up.
    fn canvas_for(&self, display: &Display, previous: Option<Rect>, grow: bool) -> Rect {
        let grid = Grid::new(display.scale);
        let mut parts = vec![self.rest.frame];
        if let Some(l) = self.layout {
            parts.push(l.body.frame);
            if let Regions::Capsule {
                cancel: Some(c), ..
            } = l.regions
            {
                parts.push(c);
            }
        }
        parts.extend(previous);
        let all = parts
            .iter()
            .copied()
            .reduce(union)
            .unwrap_or(self.rest.frame);
        let wanted = Rect::new(
            all.x - CANVAS_MARGIN_X,
            all.y - CANVAS_MARGIN_Y,
            all.width + 2.0 * CANVAS_MARGIN_X,
            all.height + 2.0 * CANVAS_MARGIN_Y,
        );
        let area = display.work_area.sane();
        let x0 = grid.down(wanted.min_x().max(area.min_x()));
        let y0 = grid.down(wanted.min_y().max(area.min_y()));
        let x1 = grid.up(wanted.max_x().min(area.max_x()));
        let y1 = grid.up(wanted.max_y().min(area.max_y()));
        let wanted = Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0));
        match self.canvas.filter(|_| grow) {
            Some(canvas) => union(canvas, wanted),
            None => wanted,
        }
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.min_x().min(b.min_x()), a.min_y().min(b.min_y()));
    let (x1, y1) = (a.max_x().max(b.max_x()), a.max_y().max(b.max_y()));
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}
