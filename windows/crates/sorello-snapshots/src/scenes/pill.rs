//! The pill's scenes (ui.md, 8.1): every state on two monitors, over the Mac's dusk
//! wallpaper, cropped 600 × 184 DIP round the top middle at 2x.

use std::sync::mpsc;

use rune::{Color, Cx, El, Pixels, Runtime, el};
use sorello_core::{ClipboardReason, NoticeMessage};
use sorello_design::Rect;
use sorello_design::pill::Display;
use sorello_ui::pill::{
    self, Appearance, LevelFeed, Listening, Notice, NoticeSymbol, Pill, PillInput, PillValue, Tone,
    Waiting,
};

use crate::scene::{Renderer, Scene};

/// A monitor the scenes are drawn on: its size, its work area's top (the band above is a taskbar at the top) and
/// its scale.
#[derive(Clone, Copy)]
pub(super) struct Monitor {
    pub(super) name: &'static str,
    pub(super) size: (f64, f64),
    pub(super) band: f64,
    pub(super) scale: f64,
}

pub(super) const BOTTOM: Monitor = Monitor {
    name: "bottom",
    size: (1920.0, 1080.0),
    band: 0.0,
    scale: 2.0,
};
pub(super) const TOP: Monitor = Monitor {
    name: "top",
    size: (1920.0, 1080.0),
    band: 48.0,
    scale: 2.0,
};
const NARROW: Monitor = Monitor {
    name: "narrow",
    size: (640.0, 480.0),
    band: 0.0,
    scale: 1.0,
};

impl Monitor {
    pub(super) fn display(self) -> Display {
        Display {
            work_area: Rect::new(0.0, self.band, self.size.0, self.size.1 - self.band),
            scale: self.scale,
        }
    }
}

/// The scene's state: a pill on a monitor, and the crop drawn.
pub(super) struct Backdrop {
    pub(super) pill: Pill,
    pub(super) monitor: Monitor,
    pub(super) crop: Rect,
}

pub(super) fn backdrop_view(b: &Backdrop, _: &mut Cx<Backdrop>) -> El {
    let scale = b.monitor.scale;
    let (width, height) = (
        (b.crop.width * scale).round() as u32,
        (b.crop.height * scale).round() as u32,
    );
    let backdrop = Pixels::new();
    backdrop.set(width, height, wallpaper(width, height));
    let window = pill::window_rect(&b.pill.input().display);
    let mut root = el()
        .w_full()
        .h_full()
        .child(el().absolute(0.0, 0.0).w_full().h_full().pixels(&backdrop))
        .child(
            el().absolute((window.x - b.crop.x) as f32, (window.y - b.crop.y) as f32)
                .size(window.width as f32, window.height as f32)
                .child(pill::draw(&b.pill)),
        );
    if b.monitor.band > 0.0 {
        let band = Color {
            r: 0.0116,
            g: 0.0116,
            b: 0.0116,
            a: 0.9,
        };
        root = root.child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h((b.monitor.band - b.crop.y) as f32)
                .fill(band),
        );
    }
    root
}

/// The Mac's dusk wallpaper (ui.md 8.1; the Mac's `PillStage`), `width` × `height` pixels, straight sRGB RGBA:
/// deep blue at the top left into violet at the bottom right, along the crop's diagonal, and a warm light 35 %
/// opaque centred 80 % along the bottom edge, fading out over 0.6 of the width and 0.9 of the height. Both are
/// mixed in sRGB, as Core Animation mixes them.
pub(super) fn wallpaper(width: u32, height: u32) -> Vec<u8> {
    const FROM: [f64; 3] = [0.10, 0.16, 0.32];
    const TO: [f64; 3] = [0.30, 0.22, 0.46];
    const GLOW: [f64; 3] = [0.85, 0.45, 0.40];
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let v = (f64::from(y) + 0.5) / f64::from(height);
        for x in 0..width {
            let u = (f64::from(x) + 0.5) / f64::from(width);
            let t = ((u + v) / 2.0).clamp(0.0, 1.0);
            let r = (((u - 0.8) / 0.6).powi(2) + ((v - 1.0) / 0.9).powi(2)).sqrt();
            let glow = 0.35 * (1.0 - r).max(0.0);
            let channel = |k: usize| {
                let base = FROM[k] + (TO[k] - FROM[k]) * t;
                ((base * (1.0 - glow) + GLOW[k] * glow) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            rgba.extend_from_slice(&[channel(0), channel(1), channel(2), 255]);
        }
    }
    rgba
}

/// The time every scene starts at, on the pill's clock.
pub(super) const START: f64 = 100.0;
/// The Mac's invented sentence: levels at ten a second.
pub(super) const SENTENCE: [f32; 15] = [
    0.05, 0.2, 0.75, 0.95, 0.6, 0.15, 0.4, 0.85, 1.0, 0.7, 0.3, 0.1, 0.55, 0.9, 0.8,
];

/// How the pill is brought to the moment drawn.
#[derive(Clone)]
pub(super) enum Moment {
    /// Placed, then this long later.
    Placed(PillValue, f64),
    /// Placed, then hearing the sentence at 60 frames a second.
    Speaking(PillValue),
    /// Placed, then hearing one level for a second.
    Held(PillValue, f32),
}

/// A block of 1,600 samples whose RMS puts `level` in the meter's range (-45 dBFS for 0 to -12 for 1).
pub(super) fn block(level: f32) -> Vec<f32> {
    let rms = 10f32.powf((-45.0 + 33.0 * level) / 20.0);
    let amplitude = rms * std::f32::consts::SQRT_2;
    (0..1600)
        .map(|i| amplitude * (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / 16_000.0).sin())
        .collect()
}

fn hear(pill: &mut Pill, feed: &LevelFeed, levels: &[f32], from: f64) -> f64 {
    let mut clock = from;
    for &level in levels {
        feed.heard(&block(level));
        for _ in 0..6 {
            clock += 1.0 / 60.0;
            pill.advance(clock);
        }
    }
    clock
}

pub(super) fn pill_at(monitor: Monitor, appearance: Appearance, moment: &Moment) -> Pill {
    let feed = LevelFeed::new();
    let (events, _) = mpsc::channel();
    let display = monitor.display();
    let mut pill = Pill::new(display, feed.clone(), events);
    let input = |value: PillValue| PillInput {
        value,
        display,
        appearance,
    };
    match moment.clone() {
        Moment::Placed(value, later) => {
            pill.place_at(input(value), START);
            pill.advance(START + later);
        }
        Moment::Speaking(value) => {
            pill.place_at(input(value), START);
            hear(&mut pill, &feed, &SENTENCE, START);
        }
        Moment::Held(value, level) => {
            pill.place_at(input(value), START);
            hear(&mut pill, &feed, &[level; 10], START);
        }
    }
    pill
}

pub(super) fn scene(
    name: String,
    monitor: Monitor,
    crop: (f64, f64),
    appearance: Appearance,
    moment: Moment,
) -> Scene {
    Scene {
        name,
        render: Box::new(move |renderer: &mut Renderer| {
            let pill = pill_at(monitor, appearance, &moment);
            let crop = Rect::new((monitor.size.0 - crop.0) / 2.0, 0.0, crop.0, crop.1);
            let size = (crop.width as f32, crop.height as f32);
            let mut rt = Runtime::new(
                Backdrop {
                    pill,
                    monitor,
                    crop,
                },
                backdrop_view,
                size,
                rune::Env::new(true, monitor.scale as f32),
            );
            rt.frame(0.0);
            renderer.draw(&mut rt, size, monitor.scale as f32)
        }),
    }
}

pub(super) fn listening(elapsed: f64, toggle: bool, prompt: bool) -> PillValue {
    PillValue::Listening(Listening {
        dictation: 7,
        elapsed,
        toggle,
        prompt,
    })
}

fn notice(id: u64, tone: Tone, symbol: NoticeSymbol, message: NoticeMessage) -> PillValue {
    PillValue::Notice(Notice {
        id,
        tone,
        symbol,
        text: message.text().to_string(),
    })
}

/// The sentence lasts 1.5 s: start it so the time reads 0:12 when drawn, half a second into that second.
pub(super) const SPOKEN: f64 = 12.5 - 1.5;

/// The states, on the bottom and top monitors, then the narrow monitor's long notice.
pub fn scenes() -> Vec<Scene> {
    let plain = Appearance::default();
    let contrast = Appearance {
        high_contrast: true,
        ..plain
    };
    let still = Appearance {
        reduce_motion: true,
        ..plain
    };
    let error = notice(
        1,
        Tone::Error,
        NoticeSymbol::MicrophoneOff,
        NoticeMessage::MicrophoneUnavailable,
    );
    let states: Vec<(&str, Appearance, Moment)> = vec![
        (
            "listening-silent",
            plain,
            Moment::Placed(listening(12.0, false, false), 0.0),
        ),
        (
            "listening-speaking",
            plain,
            Moment::Speaking(listening(SPOKEN, false, false)),
        ),
        (
            "listening-toggle",
            plain,
            Moment::Speaking(listening(SPOKEN, true, false)),
        ),
        (
            "listening-prompt",
            plain,
            Moment::Speaking(listening(SPOKEN, false, true)),
        ),
        (
            "listening-ten-minutes",
            plain,
            Moment::Speaking(listening(754.5 - 1.5, false, false)),
        ),
        (
            "waiting",
            plain,
            Moment::Placed(PillValue::Waiting(Waiting::Transcribing), 0.62),
        ),
        (
            "waiting-preparing",
            plain,
            Moment::Placed(PillValue::Waiting(Waiting::PreparingModel), 0.62),
        ),
        ("notice-error", plain, Moment::Placed(error.clone(), 0.0)),
        (
            "notice-information",
            plain,
            Moment::Placed(
                notice(
                    2,
                    Tone::Information,
                    NoticeSymbol::NothingHeard,
                    NoticeMessage::NothingHeard,
                ),
                0.0,
            ),
        ),
        (
            "notice-clipboard",
            plain,
            Moment::Placed(
                notice(
                    3,
                    Tone::Error,
                    NoticeSymbol::Clipboard,
                    NoticeMessage::LeftOnClipboard(ClipboardReason::ModifiersStillDown),
                ),
                0.0,
            ),
        ),
        (
            "notice-elevated",
            plain,
            Moment::Placed(
                notice(
                    4,
                    Tone::Error,
                    NoticeSymbol::Clipboard,
                    NoticeMessage::LeftOnClipboard(ClipboardReason::TargetElevated),
                ),
                0.0,
            ),
        ),
        (
            "contrast-listening",
            contrast,
            Moment::Speaking(listening(SPOKEN, true, false)),
        ),
        (
            "contrast-notice",
            contrast,
            Moment::Placed(error.clone(), 0.0),
        ),
        (
            "animations-off-listening",
            still,
            Moment::Held(listening(12.5 - 1.0, false, false), 0.8),
        ),
        (
            "animations-off-waiting",
            still,
            Moment::Placed(PillValue::Waiting(Waiting::Transcribing), 0.62),
        ),
    ];
    let mut scenes = Vec::new();
    for monitor in [BOTTOM, TOP] {
        for (state, appearance, moment) in &states {
            scenes.push(scene(
                format!("pill-{}-{state}", monitor.name),
                monitor,
                (600.0, 184.0),
                *appearance,
                moment.clone(),
            ));
        }
    }
    let long = PillValue::Notice(Notice {
        id: 5,
        tone: Tone::Error,
        symbol: NoticeSymbol::Warning,
        text: "A notice longer than any the session words, so the card reaches its widest and the line is cut".into(),
    });
    scenes.push(scene(
        "pill-narrow-notice-long".into(),
        NARROW,
        (640.0, 120.0),
        plain,
        Moment::Placed(long, 0.0),
    ));
    scenes
}

#[cfg(test)]
mod tests {
    use super::wallpaper;

    fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * width + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }

    #[test]
    fn the_wallpaper_runs_from_the_top_left_to_the_bottom_right_with_a_warm_glow_low_on_the_right()
    {
        let (w, h) = (600, 184);
        let rgba = wallpaper(w, h);
        // The gradient's ends, at the two corners on its axis.
        let near = |a: [u8; 4], b: [u8; 3]| (0..3).all(|k| a[k].abs_diff(b[k]) <= 2);
        assert!(
            near(pixel(&rgba, w, 0, 0), [26, 41, 82]),
            "{:?}",
            pixel(&rgba, w, 0, 0)
        );
        // Half way along the axis, the other two corners are the same colour: the glow reaches neither.
        assert_eq!(pixel(&rgba, w, w - 1, 0), pixel(&rgba, w, 0, h - 1));
        // The glow, centred 80 % along the bottom edge, warms it: redder there than the gradient ever is (0.30 × 255).
        let glow = pixel(&rgba, w, w * 8 / 10, h - 1);
        assert!(glow[0] > 77 + 30, "{glow:?}");
    }
}
