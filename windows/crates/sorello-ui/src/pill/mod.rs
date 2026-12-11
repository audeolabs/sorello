//! The pill (ui.md, section 2; ruling U5): one overlay that draws, click-through, and two small overlays that take
//! the Stop and Cancel clicks (ruling U11).
//!
//! The drawing overlay's state is a [`Pill`]. `sorello-app` gives it what to show with [`Pill::show`], from inside
//! `OverlayHandle::update`, and registers [`poll`] as the overlay's poll and [`view`] as its view. Each poll asks
//! `sorello-design`'s `PillMotion` for the frame at the overlay's clock and the view draws exactly that frame; the
//! pill holds no motion of its own. What the app must do in answer (move the control windows, hide the overlay once
//! the pill is at rest) arrives as [`PillEvent`]s on the channel it gave.
//!
//! The overlay covers the top strip of the work area, [`window_rect`]; everything the pill draws lies in it.

mod control;
mod draw;
mod level;
mod paint;

use std::sync::mpsc::Sender;
use std::time::Duration;

use rune::{Cx, El, Tx};
use sorello_design::choreography::{Controls, Frames, PillFrame, PillMotion, Showing};
use sorello_design::pill::{self as geometry, Display, NoticeLayout, PillForm};
use sorello_design::{Rect, Size};

pub use control::{ControlKind, PillControl, control_view};
pub use level::LevelFeed;

use crate::glyph::Glyph;
use crate::strings;

/// The overlay's height in DIPs, from the top of the work area: room for the tallest notice card and the springs'
/// overshoot.
pub const WINDOW_HEIGHT: f64 = 96.0;

/// A level not refreshed for this long reads as silence, so a microphone that stalls mid-word does not leave the
/// wave frozen in a swell (the Mac's `LevelFeed.staleAfter`).
pub const STALE_AFTER: f64 = 0.5;

/// Where the drawing overlay goes on `display`: the work area's top strip, [`WINDOW_HEIGHT`] tall, in the work
/// area's coordinates (which are the monitor's, in DIPs).
pub fn window_rect(display: &Display) -> Rect {
    let area = display.work_area;
    Rect::new(
        area.x,
        area.y,
        area.width,
        WINDOW_HEIGHT.min(area.height.max(0.0)),
    )
}

/// What the pill shows.
#[derive(Clone, PartialEq, Debug)]
pub enum PillValue {
    /// Nothing: the pill goes back up and leaves the screen.
    Hidden,
    /// A dictation recording.
    Listening(Listening),
    /// Dictations waiting.
    Waiting(Waiting),
    /// A notice.
    Notice(Notice),
}

/// A dictation recording.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Listening {
    /// Names the dictation: a new number is a new dictation (its wave starts from rest and the content fades in
    /// afresh); the same number in another mode is the same dictation laid out again.
    pub dictation: u64,
    /// Seconds recorded when this value is given; the pill's time counts on from it.
    pub elapsed: f64,
    /// Tap to Toggle or hands-free: the pill is Stop and a cancel bud buds off it.
    pub toggle: bool,
    /// Prompt style: a tag before the time.
    pub prompt: bool,
}

/// Why dictations wait.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Waiting {
    /// Transcribing.
    Transcribing,
    /// The model is still preparing; the wait says so.
    PreparingModel,
}

/// A notice: one line, with a symbol.
#[derive(Clone, PartialEq, Debug)]
pub struct Notice {
    /// Names the notice: a new number is a new notice.
    pub id: u64,
    /// An error's symbol is ember; information's is ink.
    pub tone: Tone,
    /// The symbol.
    pub symbol: NoticeSymbol,
    /// The line, as `sorello-core` words it (ruling S8). Cut with "…" when the card cannot hold it.
    pub text: String,
}

/// A notice's tone.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tone {
    /// Something to know.
    Information,
    /// Something went wrong.
    Error,
}

/// A notice's symbol (ui.md, 2.4).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NoticeSymbol {
    /// Busy.
    Hourglass,
    /// The microphone is blocked or did not start.
    MicrophoneOff,
    /// The model, transcription, or the paste failed.
    Warning,
    /// Nothing was heard.
    NothingHeard,
    /// The text was left on the clipboard.
    Clipboard,
    /// Enter could not be pressed.
    Return,
}

impl NoticeSymbol {
    fn glyph(self) -> Glyph {
        match self {
            NoticeSymbol::Hourglass => Glyph::Hourglass,
            NoticeSymbol::MicrophoneOff => Glyph::MicOff,
            NoticeSymbol::Warning => Glyph::Warning,
            NoticeSymbol::NothingHeard => Glyph::NothingHeard,
            NoticeSymbol::Clipboard => Glyph::Clipboard,
            NoticeSymbol::Return => Glyph::Return,
        }
    }
}

/// What the system asks of the pill's look.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Appearance {
    /// Windows' animation effects are off: nothing travels, everything cross-fades.
    pub reduce_motion: bool,
    /// A contrast theme is on: the edge is a full DIP and secondary ink is brighter.
    pub high_contrast: bool,
}

/// Everything the pill is given, replaced whole.
#[derive(Clone, PartialEq, Debug)]
pub struct PillInput {
    /// What it shows.
    pub value: PillValue,
    /// The monitor it is on: its work area in DIPs and its scale.
    pub display: Display,
    /// The system's settings.
    pub appearance: Appearance,
}

/// What the pill tells `sorello-app`, on the channel it was given.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PillEvent {
    /// Stop was clicked (from the Stop control's window).
    Stop,
    /// Cancel was clicked (from the Cancel control's window).
    Cancel,
    /// The controls that take clicks now, in the work area's coordinates: place each control's window on its
    /// rectangle, or hide it when it has none. Sent whenever they change.
    Controls(Controls),
    /// The pill is hidden and at rest: hide the drawing overlay and both controls.
    AtRest,
}

/// Names what the pill holds, as `PillMotion` and its frames name it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PillKey {
    /// A dictation, by its number.
    Listening(u64),
    /// The wait, by its reason.
    Waiting(Waiting),
    /// A notice, by its id.
    Notice(u64),
}

/// What one key draws besides its dots, kept while it fades out.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Drawn {
    Listening {
        start: f64,
        frozen: Option<u64>,
        prompt: bool,
    },
    Waiting {
        words: bool,
    },
    Notice {
        tone: Tone,
        symbol: NoticeSymbol,
        text: String,
        layout: NoticeLayout,
    },
}

/// At most this many contents remembered: what `PillMotion` may still be fading out, and the current one.
const MOST_DRAWN: usize = 16;

/// The drawing overlay's state.
#[derive(Debug)]
pub struct Pill {
    motion: PillMotion<PillKey>,
    input: PillInput,
    drawn: Vec<(PillKey, Drawn)>,
    digits: usize,
    feed: LevelFeed,
    feed_blocks: u64,
    feed_changed: f64,
    clock: f64,
    frame: PillFrame<PillKey>,
    controls: Controls,
    at_rest: bool,
    events: Sender<PillEvent>,
}

impl Pill {
    /// A hidden pill on `display`, reading the voice from `feed` and reporting on `events`.
    pub fn new(display: Display, feed: LevelFeed, events: Sender<PillEvent>) -> Self {
        let motion = PillMotion::new();
        let frame = motion.frame(0.0);
        Pill {
            motion,
            input: PillInput {
                value: PillValue::Hidden,
                display,
                appearance: Appearance::default(),
            },
            drawn: Vec::new(),
            digits: 0,
            feed,
            feed_blocks: 0,
            feed_changed: f64::NEG_INFINITY,
            clock: 0.0,
            frame,
            controls: Controls::default(),
            at_rest: true,
            events,
        }
    }

    /// Shows `input` from the overlay's clock, as `sorello-app` does from `OverlayHandle::update`, and asks for a
    /// frame.
    pub fn show(&mut self, input: PillInput, tx: &mut Tx) {
        self.show_at(input, tx.clock());
        tx.wake_after(Duration::ZERO);
    }

    /// Shows `input` from `clock`, seconds on the overlay's clock. Giving it what it already shows changes nothing.
    pub fn show_at(&mut self, input: PillInput, clock: f64) {
        if input == self.input {
            return;
        }
        self.clock = clock;
        // A dictation that leaves keeps the time it showed.
        let leaving = self.key();
        let new_key = key_of(&input.value);
        if leaving != new_key
            && let Some(key) = leaving
        {
            let now = self.elapsed_seconds(key);
            if let Some((_, Drawn::Listening { frozen, .. })) =
                self.drawn.iter_mut().find(|(k, _)| *k == key)
            {
                *frozen = Some(now);
            }
        }
        if let PillValue::Listening(l) = &input.value {
            self.remember(
                PillKey::Listening(l.dictation),
                Drawn::Listening {
                    start: clock - l.elapsed.max(0.0),
                    frozen: None,
                    prompt: l.prompt,
                },
            );
        }
        self.input = input;
        self.update_drawn();
        let showing = self.showing();
        self.at_rest = false;
        self.motion.show(
            showing,
            self.input.display,
            self.input.appearance.reduce_motion,
            clock,
        );
        self.advance(clock);
    }

    /// Shows `input` with everything in its place at once: for a picture of one moment (the snapshots).
    pub fn place_at(&mut self, input: PillInput, clock: f64) {
        self.clock = clock;
        if let PillValue::Listening(l) = &input.value {
            self.remember(
                PillKey::Listening(l.dictation),
                Drawn::Listening {
                    start: clock - l.elapsed.max(0.0),
                    frozen: None,
                    prompt: l.prompt,
                },
            );
        }
        self.input = input;
        self.update_drawn();
        let showing = self.showing();
        self.at_rest = false;
        self.motion.place(
            showing,
            self.input.display,
            self.input.appearance.reduce_motion,
            clock,
        );
        self.advance(clock);
    }

    /// Moves the pill to `clock`: hears the voice, lays the time out again when it gains a digit, takes the frame
    /// and reports what changed. Returns whether anything drawn changed.
    pub fn advance(&mut self, clock: f64) -> bool {
        if !clock.is_finite() {
            return false;
        }
        self.clock = clock;
        if let Some(PillKey::Listening(_)) = self.key() {
            let reading = self.feed.read();
            if reading.blocks != self.feed_blocks {
                self.feed_blocks = reading.blocks;
                self.feed_changed = clock;
            }
            let fresh = clock - self.feed_changed <= STALE_AFTER;
            let level = if fresh { f64::from(reading.level) } else { 0.0 };
            self.motion.hear(level, reading.capture, clock);
            let digits = self.time_digits();
            if digits != self.digits {
                self.digits = digits;
                let showing = self.showing();
                self.motion.show(
                    showing,
                    self.input.display,
                    self.input.appearance.reduce_motion,
                    clock,
                );
            }
        }
        let frame = self.motion.frame(clock);
        let changed = frame != self.frame;
        self.frame = frame;
        if self.frame.controls != self.controls {
            self.controls = self.frame.controls;
            let _ = self.events.send(PillEvent::Controls(self.controls));
        }
        if self.frame.outlines.is_empty() && !self.at_rest {
            self.at_rest = true;
            let _ = self.events.send(PillEvent::AtRest);
        }
        changed
    }

    /// The frame drawn now.
    pub fn frame(&self) -> &PillFrame<PillKey> {
        &self.frame
    }

    /// The input shown now.
    pub fn input(&self) -> &PillInput {
        &self.input
    }

    /// The overlay's clock at the last show or poll.
    pub fn clock(&self) -> f64 {
        self.clock
    }

    pub(crate) fn drawn(&self, key: PillKey) -> Option<&Drawn> {
        self.drawn.iter().find(|(k, _)| *k == key).map(|(_, d)| d)
    }

    /// The time a listening key shows now, in whole seconds.
    pub(crate) fn elapsed_seconds(&self, key: PillKey) -> u64 {
        match self.drawn(key) {
            Some(Drawn::Listening {
                frozen: Some(seconds),
                ..
            }) => *seconds,
            Some(Drawn::Listening { start, .. }) => {
                let seconds = (self.clock - start).max(0.0).floor();
                if seconds.is_finite() {
                    seconds as u64
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    fn key(&self) -> Option<PillKey> {
        key_of(&self.input.value)
    }

    fn time_digits(&self) -> usize {
        self.key().map_or(0, |key| {
            strings::pill::elapsed(self.elapsed_seconds(key)).len()
        })
    }

    fn remember(&mut self, key: PillKey, drawn: Drawn) {
        if let Some(entry) = self.drawn.iter_mut().find(|(k, _)| *k == key) {
            // The same dictation keeps its clock; only its look changes.
            if let (Drawn::Listening { start, .. }, Drawn::Listening { prompt, .. }) =
                (&entry.1, &drawn)
            {
                entry.1 = Drawn::Listening {
                    start: *start,
                    frozen: None,
                    prompt: *prompt,
                };
            } else {
                entry.1 = drawn;
            }
            return;
        }
        self.drawn.push((key, drawn));
        if self.drawn.len() > MOST_DRAWN {
            self.drawn.remove(0);
        }
    }

    fn update_drawn(&mut self) {
        let scale = self.input.display.scale;
        match self.input.value.clone() {
            PillValue::Hidden | PillValue::Listening(_) => {}
            PillValue::Waiting(waiting) => {
                self.remember(
                    PillKey::Waiting(waiting),
                    Drawn::Waiting {
                        words: waiting == Waiting::PreparingModel,
                    },
                );
            }
            PillValue::Notice(notice) => {
                let (width, height) = measure(&notice.text, draw::NOTICE_TEXT);
                let max = geometry::maximum_card_content(&self.input.display);
                let layout = NoticeLayout::new(
                    Size::new(draw::NOTICE_SYMBOL_BOX, draw::NOTICE_SYMBOL_BOX),
                    Size::new(width, height),
                    &[],
                    max,
                    scale,
                );
                self.remember(
                    PillKey::Notice(notice.id),
                    Drawn::Notice {
                        tone: notice.tone,
                        symbol: notice.symbol,
                        text: notice.text,
                        layout,
                    },
                );
            }
        }
    }

    fn showing(&mut self) -> Showing<PillKey> {
        let Some(key) = self.key() else {
            return Showing::Hidden;
        };
        let form = match &self.input.value {
            PillValue::Hidden => return Showing::Hidden,
            PillValue::Listening(l) => {
                // The time is as wide as the same number of digits all 0, so the body holds still as it ticks.
                let time = strings::pill::elapsed(self.elapsed_seconds(key));
                self.digits = time.len();
                let zeros: String = time
                    .chars()
                    .map(|c| if c.is_ascii_digit() { '0' } else { c })
                    .collect();
                let mut trailing = measure(&zeros, draw::TIME_TEXT).0;
                if l.prompt {
                    trailing += draw::TAG_SIZE + draw::TAG_GAP;
                }
                PillForm::Listening {
                    trailing,
                    cancel: l.toggle,
                }
            }
            PillValue::Waiting(Waiting::Transcribing) => PillForm::Waiting { trailing: None },
            PillValue::Waiting(Waiting::PreparingModel) => PillForm::Waiting {
                trailing: Some(measure(strings::pill::PREPARING_MODEL, draw::WAIT_TEXT).0),
            },
            PillValue::Notice(_) => match self.drawn(key) {
                Some(Drawn::Notice { layout, .. }) => PillForm::Notice(layout.size),
                _ => return Showing::Hidden,
            },
        };
        Showing::Shown { key, form }
    }
}

fn key_of(value: &PillValue) -> Option<PillKey> {
    match value {
        PillValue::Hidden => None,
        PillValue::Listening(l) => Some(PillKey::Listening(l.dictation)),
        PillValue::Waiting(w) => Some(PillKey::Waiting(*w)),
        PillValue::Notice(n) => Some(PillKey::Notice(n.id)),
    }
}

fn measure(text: &str, style: rune::TextStyle) -> (f64, f64) {
    let (width, height) = rune::text::measure(text, &[], style, None);
    (f64::from(width), f64::from(height))
}

/// The drawing overlay's poll: moves the pill to the overlay's clock and asks for the next frame while anything
/// moves. Register it with `OverlaySpec::poll`.
pub fn poll(pill: &mut Pill, clock: f64, tx: &mut Tx) -> bool {
    let changed = pill.advance(clock);
    if let Frames::Every(seconds) = pill.frame.frames {
        tx.wake_after(Duration::from_secs_f64(seconds.max(0.0)));
    }
    changed
}

/// The drawing overlay's view: the frame, in the overlay's coordinates. Register it with `OverlaySpec::new`.
pub fn view(pill: &Pill, _cx: &mut Cx<Pill>) -> El {
    draw::frame(pill)
}

/// The pill's frame as an element filling a box the size of [`window_rect`], for drawing it over a backdrop (the
/// snapshots). It carries no handler, so it goes in any window's tree.
pub fn draw(pill: &Pill) -> El {
    draw::frame(pill)
}
