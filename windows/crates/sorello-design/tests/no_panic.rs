//! No function panics on any input, and every output promised finite is (contract, opening). Deterministic
//! fuzzing through the public interface, with values that are not finite, huge, tiny and negative.

use sorello_design::choreography::{Dots, PillMotion, Showing};
use sorello_design::meter::LevelMeter;
use sorello_design::pill::{self, Display, NoticeLayout, PillBody, PillForm};
use sorello_design::{Dot, Rect, Size, mark};

/// A small deterministic generator of awkward values.
struct Odd(u64);

impl Odd {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 11
    }

    fn f64(&mut self) -> f64 {
        const SPECIAL: [f64; 12] = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -0.0,
            0.0,
            1e300,
            -1e300,
            1e-300,
            f64::MAX,
            f64::MIN,
            0.5,
            1.0,
        ];
        match self.next() % 4 {
            0 => SPECIAL[(self.next() % 12) as usize],
            1 => (self.next() as f64 / (1u64 << 53) as f64) * 4_000.0 - 1_000.0,
            2 => (self.next() as f64 / (1u64 << 53) as f64) * 3.0,
            _ => f64::from_bits((self.next() << 11) | (self.next() % 2048)),
        }
    }

    fn rect(&mut self) -> Rect {
        Rect::new(self.f64(), self.f64(), self.f64(), self.f64())
    }

    fn size(&mut self) -> Size {
        Size::new(self.f64(), self.f64())
    }

    fn bool(&mut self) -> bool {
        self.next().is_multiple_of(2)
    }

    fn form(&mut self) -> PillForm {
        match self.next() % 3 {
            0 => PillForm::Listening {
                trailing: self.f64(),
                cancel: self.bool(),
            },
            1 => PillForm::Waiting {
                trailing: if self.bool() { Some(self.f64()) } else { None },
            },
            _ => PillForm::Notice(self.size()),
        }
    }
}

fn finite_dot(dot: &Dot) -> bool {
    dot.centre.x.is_finite()
        && dot.centre.y.is_finite()
        && dot.radius.is_finite()
        && dot.brightness.is_finite()
}

fn finite_rect(r: &Rect) -> bool {
    r.x.is_finite()
        && r.y.is_finite()
        && r.width.is_finite()
        && r.height.is_finite()
        && r.width >= 0.0
        && r.height >= 0.0
}

const ROUNDS: u32 = 4_000;

#[test]
fn the_meter_never_panics() {
    let mut odd = Odd(1);
    let mut meter = LevelMeter::new();
    for _ in 0..ROUNDS {
        let samples: Vec<f32> = (0..odd.next() % 40).map(|_| odd.f64() as f32).collect();
        meter.update(&samples);
        meter.update_mean_square(odd.f64() as f32, (odd.next() % 5_000) as usize);
        assert!((0.0..=1.0).contains(&meter.level()));
    }
}

#[test]
fn the_notice_the_mark_and_the_radii_never_panic() {
    let mut odd = Odd(2);
    for _ in 0..ROUNDS {
        let display = Display {
            work_area: odd.rect(),
            scale: odd.f64(),
        };
        assert!(pill::maximum_card_content(&display).is_finite());
        let actions: Vec<Size> = (0..odd.next() % 7).map(|_| odd.size()).collect();
        let notice = NoticeLayout::new(odd.size(), odd.size(), &actions, odd.f64(), odd.f64());
        assert!(notice.actions.len() <= 4);
        assert!(
            [notice.symbol, notice.text]
                .iter()
                .chain(&notice.actions)
                .all(finite_rect)
        );
        let fitted = mark::fitted(odd.rect(), odd.f64());
        assert!(
            fitted.row.iter().chain([&fitted.accent]).all(finite_dot) && fitted.scale.is_finite()
        );
        let body = PillBody {
            frame: odd.rect(),
            top_radius: odd.f64(),
            bottom_radius: odd.f64(),
        };
        let radii = body.drawn_radii();
        assert!(radii.top.is_finite() && radii.bottom.is_finite());
    }
}

/// Told anything, heard anything, asked any moment, the pill answers a frame whose every number is finite, whose
/// opacities are 0 to 1, and whose rows are bounded.
#[test]
fn the_pill_in_motion_never_panics() {
    let mut odd = Odd(3);
    let mut motion = PillMotion::<u64>::new();
    for _ in 0..ROUNDS {
        let display = Display {
            work_area: odd.rect(),
            scale: odd.f64(),
        };
        let showing = if odd.next().is_multiple_of(4) {
            Showing::Hidden
        } else {
            Showing::Shown {
                key: odd.next() % 4,
                form: odd.form(),
            }
        };
        match odd.next() % 3 {
            0 => motion.show(showing, display, odd.bool(), odd.f64()),
            1 => motion.place(showing, display, odd.bool(), odd.f64()),
            _ => motion.hear(
                odd.f64(),
                if odd.bool() {
                    Some(odd.next() % 3)
                } else {
                    None
                },
                odd.f64(),
            ),
        }
        let frame = motion.frame(odd.f64());
        assert!(frame.contents.len() <= 16 && frame.outlines.len() <= 2);
        for o in &frame.outlines {
            assert!(finite_rect(&o.body.frame), "{o:?}");
            assert!(o.radii.top.is_finite() && o.radii.bottom.is_finite());
            assert!((0.0..=1.0).contains(&o.opacity));
            if let Some(bud) = o.bud {
                assert!(
                    bud.circle.centre.x.is_finite()
                        && bud.circle.centre.y.is_finite()
                        && bud.circle.radius > 0.0
                );
                assert!((0.0..=1.0).contains(&bud.glyph_alpha));
                if let Some(neck) = bud.neck {
                    let points = [
                        neck.p1, neck.h1, neck.h3, neck.p3, neck.p4, neck.h4, neck.h2, neck.p2,
                    ];
                    assert!(points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
                }
            }
        }
        for c in &frame.contents {
            assert!((0.0..=1.0).contains(&c.opacity));
            match &c.dots {
                Dots::None => {}
                Dots::Wave(wave) => {
                    assert!(
                        wave.dots.len() <= 1_024
                            && wave.dots.iter().chain([&wave.mark]).all(finite_dot)
                    );
                }
                Dots::Shimmer(row) => assert!(row.len() <= 1_024 && row.iter().all(finite_dot)),
            }
        }
        assert!(frame.canvas.is_none_or(|c| finite_rect(&c)));
        assert!(frame.ceiling.is_finite());
    }
}
