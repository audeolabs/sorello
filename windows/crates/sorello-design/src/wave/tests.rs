//! The listening wave and the wait's shimmer (contract: "The wave"). Ported with the Mac's tests and numbers.

use crate::wave::{self, Recorder, Spot, Voice};
use crate::{Dot, Rect};

const W: f64 = 90.0;
const H: f64 = 24.0;

fn area(width: f64, height: f64) -> Rect {
    Rect::new(0.0, 0.0, width, height)
}

/// A voice held at `level` for the whole row.
fn held(level: f64, width: f64, height: f64) -> Vec<Dot> {
    wave::wave(area(width, height), Voice::Held(level))
        .map(|w| w.dots)
        .unwrap_or_default()
}

/// The pill's frame loop at 60 frames a second, hearing `level(t)` for t from 0 to `until`.
fn recorded(until: f64, level: impl Fn(f64) -> f64) -> Recorder {
    let mut recorder = Recorder::new();
    for frame in 0..=(until * 60.0).round() as u32 {
        let t = f64::from(frame) / 60.0;
        recorder.record(level(t), Some(1), t);
    }
    recorder
}

fn dots(recorder: &Recorder, now: f64, width: f64, height: f64) -> Vec<Dot> {
    wave::wave(area(width, height), Voice::Recorded { recorder, now })
        .map(|w| w.dots)
        .unwrap_or_default()
}

fn growth(dots: &[Dot]) -> f64 {
    dots.iter().map(|d| d.radius - wave::REST_RADIUS).sum()
}

fn largest(dots: &[Dot]) -> Dot {
    *dots
        .iter()
        .max_by(|a, b| a.radius.total_cmp(&b.radius))
        .expect("dots")
}

/// The wave is one row of dots along the middle line, evenly spaced, and its dots never touch, however loud.
#[test]
fn the_wave_is_one_row_of_dots() {
    let speech = recorded(2.0, |t| 0.5 + 0.5 * (t * 9.0).sin());
    for row in [
        held(0.0, W, H),
        held(0.5, W, H),
        held(1.0, W, H),
        dots(&speech, 2.0, W, H),
    ] {
        assert!(row.len() >= 10);
        assert!(row.iter().all(|d| (d.centre.y - H / 2.0).abs() < 1e-9));
        assert!(
            row.iter()
                .all(|d| d.brightness >= wave::REST_BRIGHTNESS - 1e-9)
        );
        for pair in row.windows(2) {
            assert!(
                (pair[1].centre.x - pair[0].centre.x - wave::PITCH).abs() < 1e-9,
                "uneven spacing"
            );
            assert!(
                pair[1].centre.x - pair[0].centre.x > pair[0].radius + pair[1].radius + 0.3,
                "dots touch"
            );
        }
    }
}

/// The numbers the island settled on.
#[test]
fn it_keeps_the_islands_numbers() {
    assert_eq!(wave::PITCH, 6.2);
    assert_eq!(wave::REST_RADIUS, 1.4);
    assert_eq!(wave::FULL_RADIUS, 2.85);
    assert_eq!(wave::REST_BRIGHTNESS, 0.5);
    assert_eq!(wave::MARK_RADIUS, 2.55);
    assert_eq!(wave::MARK_GROWTH, 0.35);
    assert_eq!(wave::SPAN, 0.75);
    assert_eq!(wave::SHIMMER_PERIOD, 1.1);
    assert_eq!(wave::FRAME_INTERVAL, 1.0 / 60.0);
}

/// In silence the row rests: every dot the same size and brightness. A row that has heard nothing for its whole
/// span is silent again, however loud it was before.
#[test]
fn silence_is_a_flat_row_of_dots() {
    for level in [0.0, -2.0, f64::NAN] {
        let row = held(level, W, H);
        assert!(!row.is_empty());
        assert!(
            row.iter()
                .all(|d| (d.radius - wave::REST_RADIUS).abs() < 1e-9)
        );
        assert!(
            row.iter()
                .all(|d| (d.brightness - wave::REST_BRIGHTNESS).abs() < 1e-9)
        );
    }
    let afterwards = recorded(3.0, |t| if t < 1.0 { 1.0 } else { 0.0 });
    assert!(
        dots(&afterwards, 3.0, W, H)
            .iter()
            .all(|d| (d.radius - wave::REST_RADIUS).abs() < 0.01)
    );
    assert!(
        dots(&Recorder::new(), 5.0, W, H)
            .iter()
            .all(|d| (d.radius - wave::REST_RADIUS).abs() < 1e-9)
    );
}

/// Loud and quiet look clearly different: full level swells the row at least twice as much as half, full level
/// is the whole swell, and bigger is brighter.
#[test]
fn louder_swells_the_row() {
    let levels: Vec<f64> = [0.0, 0.25, 0.5, 0.75, 1.0]
        .iter()
        .map(|&l| growth(&held(l, W, H)))
        .collect();
    for pair in levels.windows(2) {
        assert!(pair[1] >= pair[0] - 1e-9);
    }
    assert!(levels[4] >= 2.0 * levels[2]);
    assert!(levels[2] > 0.0);
    assert!((largest(&held(1.0, W, H)).radius - wave::FULL_RADIUS).abs() < 0.05);
    assert_eq!(held(3.0, W, H), held(1.0, W, H));
    let word = |level: f64| {
        dots(
            &recorded(1.0, |t| if (0.6..0.8).contains(&t) { level } else { 0.0 }),
            1.0,
            W,
            H,
        )
    };
    let quiet = word(0.5);
    let loud = word(1.0);
    assert!(growth(&loud) > 2.0 * growth(&quiet) && growth(&quiet) > 0.0);
    for row in [held(1.0, W, H), loud] {
        let brightest = row.iter().map(|d| d.brightness).fold(0.0, f64::max);
        assert_eq!(largest(&row).brightness, brightest);
        assert!(
            row.iter()
                .all(|d| d.brightness <= 1.0 && d.radius <= wave::FULL_RADIUS + 1e-9)
        );
    }
}

/// The row's shape is the voice's own: the last `SPAN` seconds, the newest beside the aurora dot; what was said
/// moves away as it ages, crosses the row in about `SPAN` and leaves it. The far end rises out of the line.
#[test]
fn the_row_is_the_voice_moving_away() {
    let syllable =
        |until: f64| recorded(until, |t| if (0.2..0.32).contains(&t) { 1.0 } else { 0.0 });
    let peak = |now: f64| {
        let top = largest(&dots(&syllable(now), now, W, H));
        if top.radius > wave::REST_RADIUS + 0.3 {
            top.centre.x
        } else {
            -1.0
        }
    };
    let early = peak(0.45);
    let later = peak(0.8);
    assert!(early > 0.0 && later > 0.0);
    assert!(early > later + 10.0);
    let row = held(0.0, W, H);
    let length = row.last().expect("row").centre.x - row[0].centre.x;
    let speed = (early - later) / 0.35;
    assert!((speed - length / wave::SPAN).abs() < length / wave::SPAN * 0.35);
    assert!(peak(0.26 + wave::SPAN + 0.25) < 0.0);
    let far = held(1.0, W, H)[0];
    assert!(far.radius - wave::REST_RADIUS < (wave::FULL_RADIUS - wave::REST_RADIUS) / 2.0);
    assert_eq!(
        dots(&syllable(0.5), 0.5, W, H),
        dots(&syllable(0.5), 0.5, W, H)
    );
}

/// Syllables read as distinct pulses: the level rises most of a jump within 50 ms and falls under a fifth within
/// 0.2 s, never overshooting; two syllables 0.25 s apart show as two pulses with a dip between.
#[test]
fn syllables_are_distinct_pulses() {
    let mut recorder = Recorder::new();
    assert_eq!(recorder.level(), 0.0);
    let mut frame = 0;
    let mut hear = |recorder: &mut Recorder, level: f64, frames: u32| {
        for _ in 0..frames {
            recorder.record(level, Some(1), f64::from(frame) / 60.0);
            frame += 1;
        }
    };
    hear(&mut recorder, 1.0, 4);
    assert!(recorder.level() >= 0.8 && recorder.level() <= 1.0);
    hear(&mut recorder, 1.0, 60);
    hear(&mut recorder, 0.0, 12);
    assert!(recorder.level() <= 0.2 && recorder.level() >= 0.0);
    hear(&mut recorder, 5.0, 60);
    assert!(recorder.level() <= 1.0);
    hear(&mut recorder, f64::NAN, 60);
    assert!(recorder.level() >= 0.0 && recorder.level() < 0.01);

    let two = recorded(1.0, |t| {
        let sample = (t * 10.0).floor() / 10.0;
        if (0.2..0.3).contains(&sample) || (0.5..0.6).contains(&sample) {
            1.0
        } else {
            0.05
        }
    });
    // Newest first, leaving out the far tenth of the row, where the voice rises out of the line.
    let row = dots(&two, 0.75, W, H);
    let lifts: Vec<f64> = row
        .iter()
        .rev()
        .take(row.len() * 9 / 10)
        .map(|d| (d.radius - wave::REST_RADIUS) / (wave::FULL_RADIUS - wave::REST_RADIUS))
        .collect();
    let highest = lifts.iter().copied().fold(0.0, f64::max);
    assert!(highest > 0.35);
    let dip = (1..lifts.len() - 1)
        .any(|i| lifts[i] < lifts[i - 1] && lifts[i] <= lifts[i + 1] && lifts[i] < 0.6 * highest);
    assert!(dip, "two syllables run together: {lifts:?}");
}

/// Levels that arrive ten times a second draw a row whose neighbours differ by less than half the swell, and no
/// dot changes size by more than a tenth of the swell from one 60 Hz frame to the next.
#[test]
fn ten_levels_a_second_look_continuous() {
    let steps = |until: f64| {
        recorded(until, |t| {
            if ((t * 10.0).floor() % 3.0) == 0.0 {
                1.0
            } else {
                0.2
            }
        })
    };
    let swell = wave::FULL_RADIUS - wave::REST_RADIUS;
    let mut previous: Option<Vec<Dot>> = None;
    for frame in 0..60 {
        let now = 1.2 + f64::from(frame) / 60.0;
        let row = dots(&steps(now), now, W, H);
        for pair in row.windows(2) {
            assert!((pair[0].radius - pair[1].radius).abs() < swell / 2.0);
        }
        if let Some(previous) = previous {
            for (a, b) in previous.iter().zip(&row) {
                assert!((a.radius - b.radius).abs() <= swell / 10.0 + 1e-9);
            }
        }
        previous = Some(row);
    }
}

/// The row comes to rest in the aurora dot at the right: on the middle line past the row, inside the box,
/// swelling a little with the voice.
#[test]
fn the_row_settles_into_the_aurora_dot() {
    for level in [0.0, 0.6, 1.0] {
        let wave = wave::wave(area(W, H), Voice::Held(level)).expect("room");
        let mark = wave.mark;
        assert!((mark.centre.y - H / 2.0).abs() < 1e-9);
        assert!(mark.centre.x + mark.radius <= W + 1e-9 && mark.centre.x - mark.radius >= 0.0);
        let last = wave.dots.last().expect("dots");
        assert!(mark.centre.x - mark.radius > last.centre.x + last.radius + 1.0);
        assert_eq!(mark.brightness, 1.0);
    }
    let mark = |level| {
        wave::wave(area(W, H), Voice::Held(level))
            .expect("room")
            .mark
            .radius
    };
    assert!(mark(1.0) > mark(0.0));
    assert_eq!(mark(0.0), wave::MARK_RADIUS);
    // Recorded, the aurora dot swells with the followed level now.
    let loud = recorded(1.0, |_| 1.0);
    let now = wave::wave(
        area(W, H),
        Voice::Recorded {
            recorder: &loud,
            now: 1.0,
        },
    )
    .expect("room");
    assert_eq!(
        now.mark,
        wave::wave(area(W, H), Voice::Held(loud.level()))
            .expect("room")
            .mark
    );
}

/// Every dot lies wholly inside its box, wherever the box is, for any level; a box with no room draws nothing.
#[test]
fn the_wave_stays_inside_its_box() {
    let loud = recorded(1.0, |_| 1.0);
    for (x, y, w, h) in [
        (0.0, 0.0, 180.0, 24.0),
        (500.5, 53.0, 90.0, 20.0),
        (-40.0, 7.0, 56.0, 24.0),
        (0.0, 0.0, 40.0, 12.0),
    ] {
        let bx = Rect::new(x, y, w, h);
        for level in [0.0, 0.4, 1.0, 7.0, -1.0, f64::NAN, f64::INFINITY] {
            for voice in [
                Voice::Held(level),
                Voice::Recorded {
                    recorder: &loud,
                    now: 1.0,
                },
            ] {
                let wave = wave::wave(bx, voice).expect("room");
                for dot in wave.dots.iter().chain([&wave.mark]) {
                    assert!(
                        dot.centre.x - dot.radius >= x - 1e-9
                            && dot.centre.x + dot.radius <= x + w + 1e-9
                    );
                    assert!(
                        dot.centre.y - dot.radius >= y - 1e-9
                            && dot.centre.y + dot.radius <= y + h + 1e-9
                    );
                    assert!(dot.radius > 0.0 && (0.0..=1.0).contains(&dot.brightness));
                }
            }
        }
    }
    assert!(wave::wave(area(4.0, 24.0), Voice::Held(1.0)).is_none());
    assert!(wave::wave(area(100.0, 2.0), Voice::Held(1.0)).is_none());
    assert!(wave::wave(area(f64::INFINITY, 24.0), Voice::Held(1.0)).is_none());
    // A huge box gives a bounded row.
    assert!(
        wave::wave(area(1e12, 24.0), Voice::Held(1.0))
            .expect("room")
            .dots
            .len()
            <= 1_024
    );
}

/// Odd levels and clocks never break the recorder.
#[test]
fn odd_levels_and_clocks_never_break_the_recorder() {
    let mut odd = Recorder::new();
    for (level, time) in [
        (0.5, 0.0),
        (f64::NAN, 0.1),
        (2.0, 0.05),
        (0.5, f64::NAN),
        (1.0, 0.2),
        (1.0, f64::INFINITY),
    ] {
        odd.record(level, Some(3), time);
    }
    assert!((0.0..=1.0).contains(&odd.level()));
    for now in [0.2, -1.0, f64::NAN, 1e9, f64::INFINITY] {
        for dot in dots(&odd, now, W, H) {
            assert!(dot.radius.is_finite() && (0.0..=1.0).contains(&dot.brightness));
        }
    }
}

/// The recorder is the pill's frame loop: the same moment drawn twice changes nothing, a long stall is caught up
/// as a tenth of a second, and a new capture starts the row from rest.
#[test]
fn the_recorder_starts_each_capture_from_rest() {
    let mut recorder = Recorder::new();
    for frame in 0..=60 {
        recorder.record(1.0, Some(1), f64::from(frame) / 60.0);
    }
    assert!(recorder.level() > 0.99);
    let before = recorder.clone();
    recorder.record(0.0, Some(1), 1.0);
    assert_eq!(recorder, before);
    recorder.record(0.0, Some(1), 0.5);
    assert_eq!(recorder, before, "an earlier frame moved the row");
    recorder.record(0.0, Some(1), 50.0);
    assert!(recorder.level() > 0.2, "a stall dropped the level at once");
    recorder.record(0.0, Some(2), 51.0);
    assert_eq!(recorder.level(), 0.0);
    assert!(
        dots(&recorder, 51.0, W, H)
            .iter()
            .all(|d| d.radius == wave::REST_RADIUS)
    );
    recorder.record(1.0, Some(2), f64::NAN);
    assert_eq!(recorder.level(), 0.0);
    // Before anything was heard the capture is none; the first capture's levels do not reset it again.
    let mut fresh = Recorder::new();
    fresh.record(1.0, None, 0.0);
    fresh.record(1.0, None, 0.1);
    assert!(fresh.level() > 0.9);
}

/// The wait's shimmer is the wave's row with a brighter, larger spot that moves left to right as the sweep runs,
/// entering before the row and leaving after it once every 1.1 s; before it enters the row rests evenly.
#[test]
fn the_shimmer_sweeps_along_the_row() {
    let (w, h) = (120.0, 24.0);
    let mut previous = f64::NEG_INFINITY;
    for sweep in [0.3, 0.5, 0.7] {
        let row = wave::shimmer(area(w, h), Spot::Sweeping(sweep));
        assert!(row.len() >= 10);
        assert!(row.iter().all(|d| (d.centre.y - h / 2.0).abs() < 1e-9));
        let brightest = *row
            .iter()
            .max_by(|a, b| a.brightness.total_cmp(&b.brightness))
            .expect("dots");
        assert!(brightest.centre.x > previous);
        assert_eq!(brightest.radius, largest(&row).radius);
        previous = brightest.centre.x;
        assert!(
            row.iter()
                .all(|d| d.centre.x - d.radius >= -1e-9 && d.centre.x + d.radius <= w + 1e-9)
        );
    }
    let before = wave::shimmer(area(w, h), Spot::Sweeping(-1.0));
    assert!(
        before
            .iter()
            .all(|d| d.brightness == before[0].brightness && d.radius == wave::REST_RADIUS)
    );
    assert!(wave::shimmer(area(2.0, h), Spot::Sweeping(0.5)).is_empty());
    assert!(wave::sweep(0.0) < 0.0);
    assert!(wave::sweep(wave::SHIMMER_PERIOD * 0.999) > 1.0);
    assert!((wave::sweep(3.3 + 0.4) - wave::sweep(0.4)).abs() < 1e-9);
    assert!((wave::sweep(-0.4) - wave::sweep(1.1 - 0.4)).abs() < 1e-9);
    assert_eq!(wave::sweep(f64::NAN), -1.0);
    assert_eq!(wave::sweep(f64::INFINITY), -1.0);
}

/// The wait's row in a box is centred, a pitch apart, and on the box's middle line; the spot sweeps it from left
/// to right.
#[test]
fn the_shimmer_is_one_centred_row() {
    let bx = Rect::new(820.5, 53.0, 96.0, 36.0);
    let mut brightest = vec![];
    for step in 0..=32 {
        let row = wave::shimmer(bx, Spot::Sweeping(-0.3 + f64::from(step) * 0.05));
        assert!(row.len() >= 6);
        for d in &row {
            assert!(d.centre.x - d.radius >= bx.min_x() && d.centre.x + d.radius <= bx.max_x());
            assert!((d.centre.y - bx.mid_y()).abs() < 1e-9);
        }
        for pair in row.windows(2) {
            assert!((pair[1].centre.x - pair[0].centre.x - wave::PITCH).abs() < 1e-9);
        }
        let first = row[0].centre.x - bx.min_x();
        let last = bx.max_x() - row.last().expect("row").centre.x;
        assert!((first - last).abs() < 1e-9, "the row is off centre");
        let lit = row
            .iter()
            .max_by(|a, b| a.brightness.total_cmp(&b.brightness))
            .expect("row");
        if lit.brightness > 0.9 {
            brightest.push(lit.centre.x);
        }
    }
    assert!(
        brightest.windows(2).all(|p| p[0] <= p[1]),
        "the spot does not sweep left to right"
    );
    brightest.dedup();
    assert!(brightest.len() >= 4);
}

/// With Reduce Motion the wait is a still row with only its middle dot lit, in every box with room for a row.
#[test]
fn the_still_wait_lights_its_middle() {
    for w in [18.2, 32.0, 52.0, 96.0, 400.0] {
        let bx = Rect::new(10.0, 0.0, w, 36.0);
        let row = wave::shimmer(bx, Spot::Still);
        assert!(row.len() >= 3, "{w}");
        let lit: Vec<&Dot> = row.iter().filter(|d| d.brightness > 0.9).collect();
        assert_eq!(lit.len(), 1);
        let rest = row
            .iter()
            .filter(|d| d.brightness <= 0.45 + 1e-9 && d.radius == wave::REST_RADIUS)
            .count();
        assert_eq!(rest, row.len() - 1);
        let nearest = row
            .iter()
            .min_by(|a, b| {
                (a.centre.x - bx.mid_x())
                    .abs()
                    .total_cmp(&(b.centre.x - bx.mid_x()).abs())
            })
            .expect("row");
        assert_eq!(lit[0].centre.x, nearest.centre.x);
        assert!(lit[0].radius > wave::REST_RADIUS);
    }
}

/// A still row with an even number of dots has two middle dots, equally near the box's middle: the left one is lit,
/// whatever the row's width and wherever the box is, so the same wait looks the same on every display and at every
/// scale, rather than as the last bits of the arithmetic fall.
#[test]
fn the_still_wait_lights_the_left_of_two_middles() {
    for step in 0..4_000 {
        let w = 18.1 + f64::from(step) * 0.05;
        for x in [0.0, 802.4, -1840.17, 1234.56] {
            let row = wave::shimmer(Rect::new(x, 53.0, w, 36.0), Spot::Still);
            let lit = row
                .iter()
                .position(|d| d.brightness > 0.9)
                .expect("a lit dot");
            assert_eq!(
                lit,
                (row.len() - 1) / 2,
                "{} dots in {w} DIP at x {x}",
                row.len()
            );
        }
    }
}
