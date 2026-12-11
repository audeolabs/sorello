//! The pill's contract (ui.md, 2; rulings U5 and U11): it draws exactly the frame `PillMotion` gives for what it
//! was shown, lays the time out again only when it gains a digit, and reports what the app must do.

use std::sync::mpsc::{Receiver, channel};

use rune::{Env, Runtime};
use sorello_design::Rect;
use sorello_design::choreography::{Frames, PillMotion, Showing};
use sorello_design::pill::{Display, PillForm};
use sorello_ui::pill::{
    self, Appearance, ControlKind, LevelFeed, Listening, Notice, NoticeSymbol, Pill, PillControl,
    PillEvent, PillInput, PillKey, PillValue, Tone, Waiting,
};

fn display() -> Display {
    Display {
        work_area: Rect::new(0.0, 48.0, 1920.0, 1032.0),
        scale: 2.0,
    }
}

fn pill() -> (Pill, LevelFeed, Receiver<PillEvent>) {
    sorello_ui::theme::register_fonts();
    let feed = LevelFeed::new();
    let (events, received) = channel();
    (Pill::new(display(), feed.clone(), events), feed, received)
}

fn input(value: PillValue) -> PillInput {
    PillInput {
        value,
        display: display(),
        appearance: Appearance::default(),
    }
}

fn listening(dictation: u64, elapsed: f64, toggle: bool) -> PillValue {
    PillValue::Listening(Listening {
        dictation,
        elapsed,
        toggle,
        prompt: false,
    })
}

fn width(pill: &Pill) -> f64 {
    pill.frame()
        .outlines
        .last()
        .expect("drawn")
        .body
        .frame
        .width
}

#[test]
fn a_new_pill_draws_nothing() {
    let (pill, _, _) = pill();
    assert!(pill.frame().outlines.is_empty());
    assert!(pill.frame().contents.is_empty());
}

#[test]
fn it_draws_the_frame_pill_motion_gives_for_what_it_was_shown() {
    let (mut pill, _, _) = pill();
    pill.show_at(input(PillValue::Waiting(Waiting::Transcribing)), 10.0);
    let mut motion = PillMotion::new();
    motion.show(
        Showing::Shown {
            key: PillKey::Waiting(Waiting::Transcribing),
            form: PillForm::Waiting { trailing: None },
        },
        display(),
        false,
        10.0,
    );
    for t in [10.0, 10.05, 10.2, 10.5, 11.3] {
        pill.advance(t);
        assert_eq!(pill.frame(), &motion.frame(t), "at {t}");
    }
}

#[test]
fn the_body_widens_only_when_the_time_gains_a_digit() {
    let (mut pill, _, _) = pill();
    pill.place_at(input(listening(1, 598.5, false)), 0.0);
    let at_nine_minutes = width(&pill);
    pill.advance(1.0); // 9:59
    assert_eq!(width(&pill), at_nine_minutes);
    pill.advance(2.0); // 10:00
    for t in [2.5, 3.0, 4.0] {
        pill.advance(t);
    }
    assert!(
        width(&pill) > at_nine_minutes,
        "{} > {at_nine_minutes}",
        width(&pill)
    );
}

#[test]
fn showing_the_same_thing_again_changes_nothing() {
    let (mut pill, _, _) = pill();
    pill.show_at(input(listening(1, 0.0, false)), 1.0);
    pill.advance(1.5);
    let before = pill.frame().clone();
    pill.show_at(input(listening(1, 0.0, false)), 1.5);
    assert_eq!(pill.frame(), &before);
}

#[test]
fn toggle_listening_reports_its_controls_once_they_take_clicks_and_rest_after_hiding() {
    let (mut pill, _, events) = pill();
    pill.show_at(input(listening(1, 0.0, true)), 0.0);
    let mut t = 0.0;
    while t < 1.0 {
        t += 1.0 / 60.0;
        pill.advance(t);
    }
    let reported: Vec<PillEvent> = events.try_iter().collect();
    let PillEvent::Controls(controls) = reported.last().copied().expect("controls reported") else {
        panic!("{reported:?}")
    };
    assert!(controls.stop.is_some() && controls.cancel.is_some());
    pill.show_at(input(PillValue::Hidden), t);
    while pill.frame().frames != Frames::Idle {
        t += 1.0 / 60.0;
        pill.advance(t);
    }
    let reported: Vec<PillEvent> = events.try_iter().collect();
    assert!(
        reported.contains(&PillEvent::Controls(Default::default())),
        "{reported:?}"
    );
    assert_eq!(reported.last(), Some(&PillEvent::AtRest));
}

#[test]
fn everything_drawn_fits_the_overlay() {
    let (mut pill, _, _) = pill();
    let window = pill::window_rect(&display());
    let long = PillValue::Notice(Notice {
        id: 1,
        tone: Tone::Error,
        symbol: NoticeSymbol::Warning,
        text: "word ".repeat(80),
    });
    for value in [
        listening(1, 0.0, true),
        long,
        PillValue::Waiting(Waiting::PreparingModel),
    ] {
        pill.show_at(input(value), 0.0);
        let mut t = 0.0;
        while t < 1.5 {
            t += 1.0 / 60.0;
            pill.advance(t);
            if let Some(canvas) = pill.frame().canvas {
                assert!(
                    canvas.min_y() >= window.min_y() && canvas.max_y() <= window.max_y(),
                    "{canvas:?}"
                );
                assert!(
                    canvas.min_x() >= window.min_x() && canvas.max_x() <= window.max_x(),
                    "{canvas:?}"
                );
            }
        }
    }
}

#[test]
fn the_view_draws_the_time_and_a_notice_line() {
    let (mut pill, _, _) = pill();
    pill.place_at(input(listening(1, 12.0, false)), 0.0);
    let size = (1920.0, pill::WINDOW_HEIGHT as f32);
    let mut rt = Runtime::new(pill, pill::view, size, Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("pill/time").is_some());
    assert!(rt.accessibility_json().to_string().contains("Listening"));
    rt.update(|p, _| {
        p.place_at(
            PillInput {
                value: PillValue::Notice(Notice {
                    id: 2,
                    tone: Tone::Information,
                    symbol: NoticeSymbol::NothingHeard,
                    text: "Nothing heard".into(),
                }),
                display: display(),
                appearance: Appearance::default(),
            },
            1.0,
        )
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("pill/notice-text").is_some());
    assert!(
        rt.accessibility_json()
            .to_string()
            .contains("Nothing heard")
    );
}

#[test]
fn each_control_window_reports_its_click() {
    for (kind, key, event) in [
        (ControlKind::Stop, "pill/stop", PillEvent::Stop),
        (ControlKind::Cancel, "pill/cancel", PillEvent::Cancel),
    ] {
        let (events, received) = channel();
        let mut rt = Runtime::new(
            PillControl::new(kind, events),
            pill::control_view,
            (28.0, 28.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        rt.click(key);
        rt.frame(1.0 / 60.0);
        assert_eq!(received.try_iter().collect::<Vec<_>>(), vec![event]);
    }
}

#[test]
fn a_feed_that_goes_quiet_reads_as_silence() {
    let (mut pill, feed, _) = pill();
    pill.place_at(input(listening(1, 0.0, false)), 0.0);
    let loud: Vec<f32> = (0..1600).map(|i| 0.3 * (i as f32 * 0.1).sin()).collect();
    let mut t = 0.0;
    for _ in 0..10 {
        feed.heard(&loud);
        for _ in 0..6 {
            t += 1.0 / 60.0;
            pill.advance(t);
        }
    }
    let swollen = mark_radius(&pill);
    // Nothing more arrives: after the stale time the voice is silence and the aurora dot settles back.
    for _ in 0..120 {
        t += 1.0 / 60.0;
        pill.advance(t);
    }
    assert!(
        mark_radius(&pill) < swollen,
        "{} < {swollen}",
        mark_radius(&pill)
    );
}

fn mark_radius(pill: &Pill) -> f64 {
    match &pill.frame().contents.last().expect("content").dots {
        sorello_design::choreography::Dots::Wave(wave) => wave.mark.radius,
        other => panic!("{other:?}"),
    }
}

#[test]
fn no_dot_is_an_element_box_snapped_to_the_pixel_grid() {
    // At 1x a dot 2.8 DIP across, drawn as an element, is moved onto whole pixels and comes out a 3 × 2 oblong.
    // Painted as a shape, it is not an element at all.
    let display = Display {
        work_area: Rect::new(0.0, 0.0, 1280.0, 800.0),
        scale: 1.0,
    };
    let (events, _) = channel();
    let mut pill = Pill::new(display, LevelFeed::new(), events);
    pill.place_at(
        PillInput {
            value: listening(1, 12.0, true),
            display,
            appearance: Appearance::default(),
        },
        0.0,
    );
    pill.advance(0.5);
    let mut rt = Runtime::new(
        pill,
        pill::view,
        (1280.0, pill::WINDOW_HEIGHT as f32),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    let boxes: Vec<[f32; 4]> = rt
        .elements()
        .into_iter()
        .filter(|e| e.fill.a > 0.0 && e.rect[2] <= 6.0 && e.rect[3] <= 6.0)
        .map(|e| e.rect)
        .collect();
    assert!(
        boxes.is_empty(),
        "{} dots drawn as element boxes, e.g. {:?}",
        boxes.len(),
        boxes.first()
    );
}
