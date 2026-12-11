//! The pill's geometry (contract: "The pill"): one pill on every display, hung below the work area's top edge and
//! centred on it, held to the invariants every form must keep.

use crate::pill::{self, NoticeLayout, PillBody, PillForm, Regions};
use crate::test_support::*;
use crate::{Rect, Size};

#[test]
fn the_constants_are_the_contracts() {
    assert_eq!(pill::HEIGHT, 36.0);
    assert_eq!(pill::GAP, 8.0);
    assert_eq!(pill::REST_WIDTH, 40.0);
    assert_eq!(pill::REST_HEIGHT, 12.0);
    assert_eq!(pill::END_PADDING, 12.0);
    assert_eq!(pill::SPLIT, 14.0);
    assert_eq!(pill::WAVE_WIDTH, 88.0);
    assert_eq!(pill::SHIMMER_WIDTH, 96.0);
    assert_eq!(pill::SHORT_SHIMMER_WIDTH, 52.0);
    assert_eq!(pill::LEAST_LEADING, 32.0);
    assert_eq!(pill::BUD_GAP, 12.0);
    assert_eq!(pill::BUD_DIAMETER, 28.0);
    assert_eq!(pill::MARGIN, 8.0);
    assert_eq!(pill::CARD_RADIUS, 20.0);
    assert_eq!(pill::CARD_PADDING, 16.0);
    assert_eq!(pill::CARD_VERTICAL_PADDING, 14.0);
    assert_eq!(pill::CARD_MIN_WIDTH, 240.0);
    assert_eq!(pill::CARD_MAX_WIDTH, 520.0);
}

/// At 200 % the pill is the Mac's at 2x to the pixel: a 156 DIP capsule 8 DIP below the top of the work area,
/// centred on it, the wave then the time; in toggle mode the bud hangs off the trailing end and the body stays.
#[test]
fn at_two_hundred_percent_the_pill_is_the_macs() {
    let display = top_taskbar_2x();
    let listening = pill::layout(
        PillForm::Listening {
            trailing: 30.0,
            cancel: false,
        },
        &display,
    );
    assert_eq!(
        listening.body,
        PillBody {
            frame: Rect::new(790.0, 53.0, 156.0, 36.0),
            top_radius: 18.0,
            bottom_radius: 18.0
        }
    );
    assert_eq!(
        listening.regions,
        Regions::Capsule {
            row: Rect::new(802.0, 53.0, 88.0, 36.0),
            trailing: Some(Rect::new(904.0, 53.0, 30.0, 36.0)),
            cancel: None,
        }
    );
    let toggle = pill::layout(
        PillForm::Listening {
            trailing: 30.0,
            cancel: true,
        },
        &display,
    );
    assert_eq!(toggle.body, listening.body);
    assert_eq!(parts(&toggle).2, Some(Rect::new(958.0, 57.0, 28.0, 28.0)));
}

/// The drop starts from a small capsule touching the top of the work area, centred.
#[test]
fn the_rest_is_a_small_capsule_at_the_top() {
    let rest = pill::rest(&top_taskbar_2x());
    assert_eq!(
        rest,
        PillBody {
            frame: Rect::new(848.0, 45.0, 40.0, 12.0),
            top_radius: 6.0,
            bottom_radius: 6.0
        }
    );
    let left = pill::rest(&left_monitor_100());
    assert_eq!(left.frame, Rect::new(-980.0, 0.0, 40.0, 12.0));
}

/// The same content gives the same pill on every display of the same scale that is wide enough: the same size,
/// corners and regions, each placed by its work area's top and middle.
#[test]
fn the_same_content_gives_the_same_pill() {
    let pairs = [
        (top_taskbar_2x(), second_2x()),
        (left_monitor_100(), display(0.0, 30.0, 1366.0, 738.0, 1.0)),
    ];
    for (a, b) in pairs {
        for form in forms() {
            let (la, lb) = (pill::layout(form, &a), pill::layout(form, &b));
            let shape = |l: &pill::PillLayout| {
                let o = l.body.frame;
                let (row, trailing, cancel, card) = parts(l);
                [Some(o), row, trailing, cancel, card]
                    .map(|r| r.map(|r| Rect::new(r.x - o.x, r.y - o.y, r.width, r.height)))
            };
            assert_eq!(shape(&la), shape(&lb), "{form:?} differs between displays");
            assert_eq!(la.body.top_radius, lb.body.top_radius);
            assert_eq!(la.body.bottom_radius, lb.body.bottom_radius);
            for (d, l) in [(&a, &la), (&b, &lb)] {
                assert!(
                    (l.body.frame.mid_x() - d.work_area.mid_x()).abs() <= 0.5 / d.scale,
                    "{form:?} off centre"
                );
            }
        }
    }
}

/// Every form on every display: the body never reaches above the work area, and every form but the rest hangs
/// exactly a gap below it; it is centred unless a side holds it back; content lies inside the body; everything
/// keeps the margin from the work area's sides; every edge is on a whole pixel; the capsules are capsules, the
/// bud a circle beside the body; and the rest lies inside every form's span.
#[test]
fn every_form_keeps_the_invariants() {
    for display in displays() {
        let scale = display.scale;
        let wa = display.work_area;
        let foot = foot(&display);
        let gap = (pill::GAP * scale).round() / scale;
        let margin = (pill::MARGIN * scale).round() / scale;
        let rest_body = pill::rest(&display);
        let rest = rest_body.frame;
        // The rest touches the top, is a capsule on whole pixels, and keeps the margin.
        assert_eq!(rest.min_y(), foot, "the rest on {display:?}");
        assert!(on_pixels(rest, scale));
        assert_eq!(rest_body.top_radius, rest.height / 2.0);
        assert_eq!(rest_body.bottom_radius, rest.height / 2.0);
        assert!(
            rest.min_x() >= wa.min_x() + margin - 1e-9
                && rest.max_x() <= wa.max_x() - margin + 1e-9
        );
        for form in forms() {
            let layout = pill::layout(form, &display);
            let body = layout.body.frame;
            let (row, trailing, cancel, card) = parts(&layout);
            let what = format!("{form:?} on {display:?}");
            assert!(
                (body.min_y() - (foot + gap)).abs() < 1e-9,
                "{what}: not a gap below the top"
            );
            let right = cancel.map_or(body.max_x(), |c| c.max_x());
            if body.min_x() > wa.min_x() + margin + 1e-9 && right < wa.max_x() - margin - 1e-9 {
                assert!(
                    (body.mid_x() - wa.mid_x()).abs() <= 0.5 / scale + 1e-9,
                    "{what}: off the middle"
                );
            }
            for region in [row, trailing, card].into_iter().flatten() {
                assert!(contains(body, region), "{what}: content outside the body");
            }
            assert!(
                body.min_x() >= wa.min_x() + margin - 1e-9 && right <= wa.max_x() - margin + 1e-9,
                "{what}"
            );
            for rect in [Some(body), row, trailing, cancel, card]
                .into_iter()
                .flatten()
            {
                assert!(on_pixels(rect, scale), "{what}: {rect:?} is between pixels");
                assert!(rect.width >= 0.0 && rect.height >= 0.0);
            }
            match form {
                PillForm::Notice(_) => {
                    assert_eq!(layout.body.top_radius, pill::CARD_RADIUS);
                    assert_eq!(layout.body.bottom_radius, pill::CARD_RADIUS);
                }
                _ => {
                    assert_eq!(
                        layout.body.top_radius,
                        body.height / 2.0,
                        "{what}: not a capsule"
                    );
                    assert_eq!(
                        layout.body.bottom_radius,
                        body.height / 2.0,
                        "{what}: not a capsule"
                    );
                }
            }
            if let Some(cancel) = cancel {
                assert_eq!(cancel.width, cancel.height);
                let bud_gap = (pill::BUD_GAP * scale).round() / scale;
                assert!(
                    (cancel.min_x() - body.max_x() - bud_gap).abs() < 1e-9,
                    "{what}"
                );
                assert!((cancel.mid_y() - body.mid_y()).abs() <= 0.5 / scale + 1e-9);
            }
            assert!(
                rest.min_x() >= body.min_x() - 1e-9 && rest.max_x() <= body.max_x() + 1e-9,
                "the rest pokes out of {what}"
            );
        }
    }
}

/// The lengths are the Mac's wherever they are whole pixels, and the nearest whole pixels elsewhere.
#[test]
fn lengths_snap_to_whole_pixels() {
    let at = |display| {
        pill::layout(
            PillForm::Listening {
                trailing: 30.0,
                cancel: true,
            },
            &display,
        )
    };
    let l = at(laptop_125());
    let (row, trailing, cancel, _) = parts(&l);
    let (row, trailing, cancel) = (row.unwrap(), trailing.unwrap(), cancel.unwrap());
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(near(l.body.frame.height, 36.0));
    assert!(near(row.min_x() - l.body.frame.min_x(), 12.0));
    // 14 DIP is 17.5 pixels at 125 %: the split is 18 pixels.
    assert!(near(trailing.min_x() - row.max_x(), 18.0 / 1.25));
    assert!(near(cancel.min_x() - l.body.frame.max_x(), 12.0));
    let odd = at(custom_110());
    // 36 DIP is 39.6 pixels at 110 %: the pill is 40 pixels tall.
    assert!((odd.body.frame.height - 40.0 / 1.1).abs() < 1e-9);
}

/// The listening body depends only on what it holds: the bud never moves it, the same time's width never changes
/// it, and a wider time widens it about the same middle.
#[test]
fn listening_holds_still_until_the_time_widens() {
    for display in [
        top_taskbar_2x(),
        laptop_125(),
        left_monitor_100(),
        right_monitor_150(),
    ] {
        let hold = pill::layout(
            PillForm::Listening {
                trailing: 28.0,
                cancel: false,
            },
            &display,
        );
        let toggle = pill::layout(
            PillForm::Listening {
                trailing: 28.0,
                cancel: true,
            },
            &display,
        );
        assert_eq!(hold.body, toggle.body);
        assert_eq!(parts(&hold).0, parts(&toggle).0);
        assert_eq!(parts(&hold).1, parts(&toggle).1);
        let wider = pill::layout(
            PillForm::Listening {
                trailing: 36.0,
                cancel: false,
            },
            &display,
        );
        assert!((wider.body.frame.width - hold.body.frame.width - 8.0).abs() < 1e-9);
        assert!(
            (wider.body.frame.mid_x() - hold.body.frame.mid_x()).abs()
                <= 0.5 / display.scale + 1e-9
        );
        assert_eq!(
            parts(&wider).0.map(|r| r.width),
            parts(&hold).0.map(|r| r.width),
            "the wave gave way"
        );
    }
}

/// On a work area too narrow for the content the row gives way first, down to room for a few dots, and only then
/// is the text cut.
#[test]
fn a_narrow_work_area_narrows_the_row_before_the_text() {
    let waiting = pill::layout(
        PillForm::Waiting {
            trailing: Some(104.3),
        },
        &narrow_100(),
    );
    let (row, words, _, _) = parts(&waiting);
    let (row, words) = (row.unwrap(), words.unwrap());
    assert!(row.width < pill::SHORT_SHIMMER_WIDTH && row.width >= pill::LEAST_LEADING);
    assert_eq!(
        words.width, 105.0,
        "the words were cut while the row could still give way"
    );
    let long = pill::layout(
        PillForm::Listening {
            trailing: 300.0,
            cancel: true,
        },
        &narrow_100(),
    );
    let (row, time, _, _) = parts(&long);
    assert_eq!(row.unwrap().width, pill::LEAST_LEADING);
    let time = time.unwrap();
    assert!(time.width > 0.0 && time.width < 300.0);
}

/// A waiting pill holds the short row before words, and the long one alone; content of no width has no box.
#[test]
fn the_wait_holds_its_row_and_its_words() {
    let d = top_taskbar_2x();
    let alone = pill::layout(PillForm::Waiting { trailing: None }, &d);
    assert_eq!(parts(&alone).0.unwrap().width, pill::SHIMMER_WIDTH);
    assert_eq!(parts(&alone).1, None);
    assert_eq!(
        alone.body.frame.width,
        pill::SHIMMER_WIDTH + 2.0 * pill::END_PADDING
    );
    let words = pill::layout(
        PillForm::Waiting {
            trailing: Some(104.3),
        },
        &d,
    );
    assert_eq!(parts(&words).0.unwrap().width, pill::SHORT_SHIMMER_WIDTH);
    assert_eq!(parts(&words).1.unwrap().width, 104.5);
    let nothing = pill::layout(
        PillForm::Listening {
            trailing: 0.0,
            cancel: false,
        },
        &d,
    );
    assert_eq!(parts(&nothing).1, None);
    assert_eq!(
        nothing.body.frame.width,
        pill::WAVE_WIDTH + 2.0 * pill::END_PADDING
    );
}

/// A notice is a card as wide as its content and padding, at least the least width, centred, holding its
/// content centred inside.
#[test]
fn a_notice_is_a_card_round_its_content() {
    let d = top_taskbar_2x();
    let card = pill::layout(PillForm::Notice(Size::new(300.0, 90.0)), &d);
    assert_eq!(
        card.body.frame,
        Rect::new(868.0 - 166.0, 53.0, 332.0, 118.0)
    );
    assert_eq!(
        card.regions,
        Regions::Card {
            content: Rect::new(718.0, 67.0, 300.0, 90.0)
        }
    );
    let small = pill::layout(PillForm::Notice(Size::new(10.0, 10.0)), &d);
    assert_eq!(small.body.frame.width, pill::CARD_MIN_WIDTH);
    assert_eq!(pill::maximum_card_content(&d), 520.0 - 32.0);
    assert_eq!(
        pill::maximum_card_content(&narrow_100()),
        200.0 - 16.0 - 32.0
    );
}

/// A suggestion's four actions, wrapping for a long app name, on every display: every action lies in the card,
/// below the top, inside the margins, on whole pixels, and no title is cut unless it alone is wider than the card.
#[test]
fn four_actions_fit_the_card_on_every_display() {
    for display in displays() {
        let widest = pill::maximum_card_content(&display);
        for titles in [[126.0, 121.0, 77.0, 111.0], [262.0, 121.0, 77.0, 111.0]] {
            let actions: Vec<Size> = titles.iter().map(|&w| Size::new(w, 26.0)).collect();
            let notice = NoticeLayout::new(
                Size::new(18.0, 18.0),
                Size::new(260.0, 16.0),
                &actions,
                widest,
                display.scale,
            );
            let layout = pill::layout(PillForm::Notice(notice.size), &display);
            let card = parts(&layout).3.expect("card");
            assert_eq!(notice.actions.len(), 4);
            let cap = (widest * display.scale + 1e-6).floor() / display.scale;
            let widths: Vec<f64> = notice.actions.iter().map(|a| a.width).collect();
            // Each title on whole pixels (126 DIP is 157.5 pixels at 125 %: 158), and no wider than the card.
            let up = |t: f64| (t * display.scale - 1e-6).ceil() / display.scale;
            let expected: Vec<f64> = titles.iter().map(|&t| up(t).min(cap)).collect();
            assert_eq!(widths, expected, "{display:?}");
            let margin = (pill::MARGIN * display.scale).round() / display.scale;
            for action in &notice.actions {
                let frame = Rect::new(
                    action.x + card.x,
                    action.y + card.y,
                    action.width,
                    action.height,
                );
                assert!(contains(card, frame) && contains(layout.body.frame, frame));
                assert!(frame.min_y() >= foot(&display));
                assert!(frame.min_x() >= display.work_area.min_x() + margin - 1e-9);
                assert!(frame.max_x() <= display.work_area.max_x() - margin + 1e-9);
                assert!(
                    on_pixels(frame, display.scale),
                    "{frame:?} is between pixels on {display:?}"
                );
            }
        }
    }
}

/// A notice wider than the work area allows is narrowed to fit, and its text cut by the layout inside it.
#[test]
fn a_long_notice_fits_the_work_area() {
    for display in displays() {
        let widest = pill::maximum_card_content(&display);
        let card = parts(&pill::layout(
            PillForm::Notice(Size::new(4000.0, 20.0)),
            &display,
        ))
        .3
        .expect("card");
        assert!(card.width <= widest + 1e-9);
        let notice = NoticeLayout::new(
            Size::new(16.0, 16.0),
            Size::new(4000.0, 16.0),
            &[],
            widest,
            display.scale,
        );
        assert!(notice.size.width <= widest + 1e-9);
        assert!(notice.text.max_x() <= widest + 1e-9);
    }
}

/// The radii as drawn never exceed half the width nor, together, the height, so any outline can be drawn.
#[test]
fn radii_are_always_drawable() {
    let tall = PillBody {
        frame: Rect::new(0.0, 0.0, 20.0, 30.0),
        top_radius: 25.0,
        bottom_radius: 25.0,
    };
    let r = tall.drawn_radii();
    assert!(r.top <= 10.0 && r.bottom <= 10.0);
    let flat = PillBody {
        frame: Rect::new(0.0, 0.0, 200.0, 30.0),
        top_radius: 20.0,
        bottom_radius: 20.0,
    };
    assert!((flat.drawn_radii().top + flat.drawn_radii().bottom - 30.0).abs() < 1e-9);
    let negative = PillBody {
        frame: Rect::new(0.0, 0.0, 0.0, 0.0),
        top_radius: -3.0,
        bottom_radius: 4.0,
    };
    assert_eq!(
        (negative.drawn_radii().top, negative.drawn_radii().bottom),
        (0.0, 0.0)
    );
    let odd = PillBody {
        frame: Rect::new(0.0, 0.0, f64::NAN, 10.0),
        top_radius: f64::NAN,
        bottom_radius: 5.0,
    };
    assert!(odd.drawn_radii().top.is_finite() && odd.drawn_radii().bottom.is_finite());
}
