//! The C runtime's maths on another platform (ruling U7). The crate calls `exp`, `pow`, `sin`, `cos`,
//! `acos`, `hypot` and, for the meter, `log10` on `f32`, which may differ in the last bit between the Mac and
//! Windows. These values pass through every one of those calls; `tests/data/platform-mac.txt` holds them as this
//! crate computed them on the Mac. On any platform every value must be within `TOLERANCE` of the Mac's: a
//! millionth of a DIP, or of an opacity, is far below anything drawn. See `VERIFICATION.md`, sorello-design.

use sorello_design::choreography::{Dots, PillFrame, PillMotion, Showing};
use sorello_design::meter::LevelMeter;
use sorello_design::palette;
use sorello_design::pill::{Display, PillForm};
use sorello_design::{Rect, Size};

const TOLERANCE: f64 = 1e-6;
const REFERENCE: &str = "tests/data/platform-mac.txt";

fn push(values: &mut Vec<(String, f64)>, label: String, value: f64) {
    values.push((label, value));
}

/// One frame summed into a few numbers per part, so a difference anywhere shows.
fn frame_values(values: &mut Vec<(String, f64)>, label: &str, frame: &PillFrame<u32>) {
    for (i, o) in frame.outlines.iter().enumerate() {
        let b = o.body.frame;
        for (name, v) in [
            ("x", b.x),
            ("y", b.y),
            ("w", b.width),
            ("h", b.height),
            ("top", o.radii.top),
            ("bottom", o.radii.bottom),
            ("opacity", o.opacity),
        ] {
            push(values, format!("{label} o{i} {name}"), v);
        }
        if let Some(bud) = o.bud {
            push(values, format!("{label} o{i} bud x"), bud.circle.centre.x);
            push(values, format!("{label} o{i} bud r"), bud.circle.radius);
            push(values, format!("{label} o{i} glyph"), bud.glyph_alpha);
            if let Some(n) = bud.neck {
                let points = [n.p1, n.h1, n.h3, n.p3, n.p4, n.h4, n.h2, n.p2];
                push(
                    values,
                    format!("{label} o{i} neck x"),
                    points.iter().map(|p| p.x).sum(),
                );
                push(
                    values,
                    format!("{label} o{i} neck y"),
                    points.iter().map(|p| p.y).sum(),
                );
            }
        }
    }
    for c in &frame.contents {
        push(values, format!("{label} c{} opacity", c.key), c.opacity);
        let dots = match &c.dots {
            Dots::None => vec![],
            Dots::Wave(w) => w.dots.iter().chain([&w.mark]).copied().collect(),
            Dots::Shimmer(row) => row.clone(),
        };
        for (name, sum) in [
            ("x", dots.iter().map(|d| d.centre.x).sum::<f64>()),
            ("r", dots.iter().map(|d| d.radius).sum::<f64>()),
            ("b", dots.iter().map(|d| d.brightness).sum::<f64>()),
            ("r2", dots.iter().map(|d| d.radius * d.radius).sum::<f64>()),
        ] {
            push(values, format!("{label} c{} {name}", c.key), sum);
        }
    }
}

/// Every value, labelled, in order.
fn values() -> Vec<(String, f64)> {
    let mut values = vec![];
    let tokens = [
        ("aurora", palette::AURORA),
        ("glacier", palette::GLACIER),
        ("ember", palette::EMBER),
        ("coral", palette::CORAL),
        ("screen", palette::SCREEN),
        ("card", palette::CARD),
        ("pill", palette::PILL),
        ("edge", palette::EDGE),
        ("toggle", palette::TOGGLE),
        ("shimmer", palette::SHIMMER),
    ];
    for (name, colour) in tokens {
        push(&mut values, format!("luminance {name}"), colour.luminance());
        push(
            &mut values,
            format!("contrast {name}"),
            colour.contrast(palette::PILL),
        );
    }

    let mut meter = LevelMeter::new();
    for block in 0..300u32 {
        // Inputs from integer arithmetic alone, so that they are the same everywhere: 1e-7 to 1.
        let mantissa = ((block * 7_919) % 1_000 + 1) as f32 / 1_000.0;
        let mean_square = mantissa * 0.1f32.powi((block % 7) as i32);
        meter.update_mean_square(mean_square, 1_600);
        push(
            &mut values,
            format!("meter {block}"),
            f64::from(meter.level()),
        );
    }

    let toggle = PillForm::Listening {
        trailing: 28.5,
        cancel: true,
    };
    let displays = [
        (
            "200",
            Display {
                work_area: Rect::new(0.0, 45.0, 1728.0, 1072.0),
                scale: 2.0,
            },
        ),
        (
            "125",
            Display {
                work_area: Rect::new(0.0, 0.0, 1536.0, 825.6),
                scale: 1.25,
            },
        ),
    ];
    for (name, display) in displays {
        for reduce in [false, true] {
            let mut motion = PillMotion::new();
            let script: [(f64, Showing<u32>); 5] = [
                (
                    0.0,
                    Showing::Shown {
                        key: 1,
                        form: toggle,
                    },
                ),
                (
                    1.2,
                    Showing::Shown {
                        key: 2,
                        form: PillForm::Waiting { trailing: None },
                    },
                ),
                (
                    2.0,
                    Showing::Shown {
                        key: 3,
                        form: PillForm::Notice(Size::new(250.0, 18.0)),
                    },
                ),
                (
                    2.6,
                    Showing::Shown {
                        key: 4,
                        form: toggle,
                    },
                ),
                (3.0, Showing::Hidden),
            ];
            let mut next = 0;
            for frame in 0..=240u32 {
                let t = f64::from(frame) / 60.0;
                while next < script.len() && script[next].0 <= t {
                    motion.show(script[next].1.clone(), display, reduce, t);
                    next += 1;
                }
                let level = f64::from((frame * 37) % 101) / 100.0;
                motion.hear(level, Some(u64::from(next > 3)), t);
                if frame % 3 == 0 {
                    frame_values(
                        &mut values,
                        &format!("{name}{} {frame}", if reduce { "r" } else { "" }),
                        &motion.frame(t),
                    );
                }
            }
        }
    }
    values
}

/// The Mac's values, built into the test so that its executable can be copied to Windows and run there alone.
const MAC_VALUES: &str = include_str!("data/platform-mac.txt");

/// Every value is within `TOLERANCE` of the Mac's. On the Mac itself every value is the same to the bit.
#[test]
fn the_maths_agrees_with_the_macs() {
    let ours = values();
    let theirs: Vec<(String, f64)> = MAC_VALUES
        .lines()
        .map(|line| {
            let (label, bits) = line.rsplit_once('\t').expect("label and bits");
            let bits = u64::from_str_radix(bits, 16).expect("hex bits");
            (label.to_string(), f64::from_bits(bits))
        })
        .collect();
    assert_eq!(ours.len(), theirs.len(), "a different number of values");
    let mut differ = 0;
    let mut worst = (0.0f64, String::new());
    for ((label, a), (their_label, b)) in ours.iter().zip(&theirs) {
        assert_eq!(label, their_label, "the values are in another order");
        if a.to_bits() != b.to_bits() {
            differ += 1;
            let gap = (a - b).abs();
            if gap > worst.0 || gap.is_nan() {
                worst = (gap, label.clone());
            }
        }
    }
    println!(
        "{} values, {differ} not bit-identical to the Mac's, worst {:e} at {}",
        ours.len(),
        worst.0,
        worst.1
    );
    assert!(
        worst.0 <= TOLERANCE,
        "{} is {:e} from the Mac's",
        worst.1,
        worst.0
    );
}

/// Writes the reference values. Run on the Mac only, when the values are meant to change:
/// `cargo test -p sorello-design --test platform -- --ignored`.
#[test]
#[ignore = "writes the Mac's reference values"]
fn write_the_macs_values() {
    let text: String = values()
        .iter()
        .map(|(label, v)| format!("{label}\t{:016x}\n", v.to_bits()))
        .collect();
    std::fs::write(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(REFERENCE),
        text,
    )
    .expect("written");
}
