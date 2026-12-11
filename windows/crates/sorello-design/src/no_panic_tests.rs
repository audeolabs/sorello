//! No function panics on any input, and every output it promises finite is finite (contract, first section). A
//! fixed pseudo-random generator feeds every entry point odd numbers: NaN, infinities, negative zero, huge,
//! tiny and ordinary values.

use crate::bud::{CancelBud, Neck, PillEnd};
use crate::meter::LevelMeter;
use crate::motion::{self, Fade, Movement, MovingBody};
use crate::pill::{self, Display, NoticeLayout, PillBody, PillForm, Regions};
use crate::wave::{self, Recorder, Spot, Voice};
use crate::{Circle, Dot, Point, Rect, Size, mark};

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

    fn movement(&mut self) -> Movement {
        if self.bool() {
            Movement::Animated
        } else {
            Movement::Still
        }
    }

    fn body(&mut self) -> PillBody {
        PillBody {
            frame: self.rect(),
            top_radius: self.f64(),
            bottom_radius: self.f64(),
        }
    }
}

fn finite_dot(dot: &Dot) -> bool {
    dot.centre.x.is_finite()
        && dot.centre.y.is_finite()
        && dot.radius.is_finite()
        && dot.brightness.is_finite()
}

const ROUNDS: u32 = 4_000;

#[test]
fn the_wave_and_the_meter_never_panic() {
    let mut odd = Odd(1);
    let mut recorder = Recorder::new();
    let mut meter = LevelMeter::new();
    for _ in 0..ROUNDS {
        recorder.record(
            odd.f64(),
            if odd.bool() {
                Some(odd.next() % 3)
            } else {
                None
            },
            odd.f64(),
        );
        assert!((0.0..=1.0).contains(&recorder.level()));
        let samples: Vec<f32> = (0..odd.next() % 40).map(|_| odd.f64() as f32).collect();
        meter.update(&samples);
        meter.update_mean_square(odd.f64() as f32, (odd.next() % 5_000) as usize);
        assert!((0.0..=1.0).contains(&meter.level()));
        let area = odd.rect();
        let voice = if odd.bool() {
            Voice::Held(odd.f64())
        } else {
            Voice::Recorded {
                recorder: &recorder,
                now: odd.f64(),
            }
        };
        if let Some(wave) = wave::wave(area, voice) {
            assert!(wave.dots.len() <= 1_024);
            assert!(wave.dots.iter().chain([&wave.mark]).all(finite_dot));
        }
        let spot = if odd.bool() {
            Spot::Still
        } else {
            Spot::Sweeping(odd.f64())
        };
        let row = wave::shimmer(odd.rect(), spot);
        assert!(row.len() <= 1_024 && row.iter().all(finite_dot));
        assert!(wave::sweep(odd.f64()).is_finite());
    }
}

#[test]
fn the_geometry_never_panics() {
    let mut odd = Odd(2);
    for _ in 0..ROUNDS {
        let display = Display {
            work_area: odd.rect(),
            scale: odd.f64(),
        };
        let form = match odd.next() % 4 {
            0 => PillForm::Waiting { trailing: None },
            1 => PillForm::Listening {
                trailing: odd.f64(),
                cancel: odd.bool(),
            },
            2 => PillForm::Waiting {
                trailing: if odd.bool() { Some(odd.f64()) } else { None },
            },
            _ => PillForm::Notice(odd.size()),
        };
        let layout = pill::layout(form, &display);
        let mut rects = vec![layout.body.frame, pill::rest(&display).frame];
        match layout.regions {
            Regions::Capsule {
                row,
                trailing,
                cancel,
            } => rects.extend([Some(row), trailing, cancel].into_iter().flatten()),
            Regions::Card { content } => rects.push(content),
        }
        for r in rects {
            assert!(
                r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite(),
                "{form:?} {display:?}"
            );
            assert!(r.width >= 0.0 && r.height >= 0.0);
        }
        let radii = layout.body.drawn_radii();
        assert!(radii.top.is_finite() && radii.bottom.is_finite());
        assert!(pill::maximum_card_content(&display).is_finite());
        let actions: Vec<Size> = (0..odd.next() % 7).map(|_| odd.size()).collect();
        let notice = NoticeLayout::new(odd.size(), odd.size(), &actions, odd.f64(), odd.f64());
        assert!(notice.actions.len() <= 4);
        for r in [notice.symbol, notice.text].iter().chain(&notice.actions) {
            assert!(
                r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()
            );
        }
        let fitted = mark::fitted(odd.rect(), odd.f64());
        assert!(
            fitted.row.iter().chain([&fitted.accent]).all(finite_dot) && fitted.scale.is_finite()
        );
    }
}

#[test]
fn the_motion_never_panics() {
    let mut odd = Odd(3);
    let mut fade = Fade::new(odd.f64());
    let mut body = MovingBody::new(odd.body(), odd.f64());
    let mut bud = CancelBud::new();
    for _ in 0..ROUNDS {
        fade.move_to(odd.f64(), odd.f64(), odd.f64(), odd.f64());
        if odd.bool() {
            fade.snap_to(odd.f64());
        }
        assert!((0.0..=1.0).contains(&fade.value_at(odd.f64())));
        fade.is_settled(odd.f64());
        body.move_to(odd.body(), odd.f64(), odd.f64());
        if odd.next().is_multiple_of(8) {
            body.snap_to(odd.body());
        }
        let now = body.body_at(odd.f64());
        let f = now.frame;
        assert!(
            f.x.is_finite() && f.y.is_finite() && f.width >= 0.0 && f.height >= 0.0,
            "{now:?}"
        );
        assert!(
            f.width.is_finite()
                && f.height.is_finite()
                && now.top_radius >= 0.0
                && now.bottom_radius >= 0.0
        );
        body.is_settled(odd.f64());
        let end = PillEnd {
            x: odd.f64(),
            radius: odd.f64(),
            y: odd.f64(),
        };
        if odd.bool() {
            bud.show(odd.rect(), end, odd.movement(), odd.f64());
        } else {
            bud.take_back(end, odd.movement(), odd.f64());
        }
        let t = odd.f64();
        bud.needs_frames(t);
        bud.is_showing(t);
        if let Some(frame) = bud.frame(t, end) {
            assert!((0.0..=1.0).contains(&frame.glyph_alpha));
            assert!(
                frame.circle.centre.x.is_finite()
                    && frame.circle.centre.y.is_finite()
                    && frame.circle.radius > 0.0
            );
            if let Some(neck) = frame.neck {
                let points = [
                    neck.p1, neck.h1, neck.h3, neck.p3, neck.p4, neck.h4, neck.h2, neck.p2,
                ];
                assert!(points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
            }
        }
        let circle = |odd: &mut Odd| Circle {
            centre: Point::new(odd.f64(), odd.f64()),
            radius: odd.f64(),
        };
        let _ = Neck::between(circle(&mut odd), circle(&mut odd));
        let _ = motion::body_fade(odd.bool(), odd.movement());
    }
}
