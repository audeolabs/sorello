//! The notice's inside (contract: "The notice's inside"): a symbol and a line of text, then up to four capsule
//! actions in the fewest rows that hold them.

mod support;

use sorello_design::pill::{self, NoticeLayout};
use sorello_design::{Rect, Size};
use support::on_pixels;

fn sizes(widths: &[f64]) -> Vec<Size> {
    widths.iter().map(|&w| Size::new(w, 26.0)).collect()
}

fn widths(layout: &NoticeLayout) -> Vec<f64> {
    layout.actions.iter().map(|a| a.width).collect()
}

/// The rows' tops, distinct and in order.
fn rows(layout: &NoticeLayout) -> Vec<f64> {
    let mut tops: Vec<f64> = layout.actions.iter().map(|a| a.y).collect();
    tops.dedup();
    tops
}

#[test]
fn the_constants_are_the_contracts() {
    assert_eq!(pill::NOTICE_SYMBOL_GAP, 8.0);
    assert_eq!(pill::NOTICE_ROW_GAP, 12.0);
    assert_eq!(pill::NOTICE_ACTION_GAP, 8.0);
    assert_eq!(pill::NOTICE_MAX_ACTIONS, 4);
}

#[test]
fn rows_are_centred_and_on_pixels() {
    let layout = NoticeLayout::new(
        Size::new(15.3, 15.0),
        Size::new(180.4, 16.2),
        &sizes(&[50.2, 70.0, 96.6]),
        400.0,
        2.0,
    );
    assert_eq!(layout.actions.len(), 3);
    assert_eq!(
        layout.symbol.max_x() + pill::NOTICE_SYMBOL_GAP,
        layout.text.min_x()
    );
    assert!((layout.symbol.min_x() - (layout.size.width - layout.text.max_x())).abs() <= 0.5);
    let first = layout.actions[0].min_x();
    assert!((first - (layout.size.width - layout.actions[2].max_x())).abs() <= 0.5);
    assert!(
        layout
            .actions
            .iter()
            .all(|a| a.min_y() >= layout.text.max_y())
    );
    for rect in [layout.symbol, layout.text].iter().chain(&layout.actions) {
        assert!(on_pixels(*rect, 2.0));
        assert!(rect.min_x() >= 0.0 && rect.max_x() <= layout.size.width + 1e-9);
        assert!(rect.max_y() <= layout.size.height + 1e-9);
    }
    // The symbol and the text share a middle line.
    assert!((layout.symbol.mid_y() - layout.text.mid_y()).abs() <= 0.5);
}

/// Three actions that fit lay out exactly as on the Mac.
#[test]
fn three_actions_that_fit_are_the_macs() {
    let layout = NoticeLayout::new(
        Size::new(15.3, 15.0),
        Size::new(180.4, 16.2),
        &sizes(&[50.2, 70.0, 96.6]),
        400.0,
        2.0,
    );
    assert_eq!(layout.size, Size::new(233.5, 54.5));
    assert_eq!(
        layout.actions,
        vec![
            Rect::new(0.0, 28.5, 50.5, 26.0),
            Rect::new(58.5, 28.5, 70.0, 26.0),
            Rect::new(136.5, 28.5, 97.0, 26.0)
        ]
    );
    assert_eq!(layout.text, Rect::new(38.5, 0.0, 180.5, 16.5));
}

/// Four actions that fit share one row, in order, centred, at their own widths.
#[test]
fn four_actions_that_fit_share_one_row() {
    let given = [126.0, 121.0, 77.0, 111.0];
    let layout = NoticeLayout::new(
        Size::new(18.0, 18.0),
        Size::new(240.0, 16.0),
        &sizes(&given),
        488.0,
        2.0,
    );
    assert_eq!(layout.actions.len(), 4);
    assert_eq!(rows(&layout).len(), 1);
    assert_eq!(widths(&layout), given);
    for pair in layout.actions.windows(2) {
        assert_eq!(pair[1].min_x() - pair[0].max_x(), pill::NOTICE_ACTION_GAP);
    }
    let last = layout.actions[3];
    assert!((layout.actions[0].min_x() - (layout.size.width - last.max_x())).abs() <= 0.5);
    assert_eq!(layout.size.height, 18.0 + pill::NOTICE_ROW_GAP + 26.0);
}

/// Four actions too wide for one row wrap onto a second rather than be cut: every title keeps its width, each row
/// fits and is centred, the rows are a gap apart, and the order reads left to right, top to bottom.
#[test]
fn four_actions_that_do_not_fit_wrap() {
    for given in [
        [226.0, 121.0, 77.0, 111.0],
        [200.0, 120.0, 90.0, 110.0],
        [150.0, 150.0, 150.0, 150.0],
    ] {
        let max_width = 488.0;
        let layout = NoticeLayout::new(
            Size::new(18.0, 18.0),
            Size::new(240.0, 16.0),
            &sizes(&given),
            max_width,
            2.0,
        );
        assert_eq!(widths(&layout), given, "a title was cut");
        let tops = rows(&layout);
        assert_eq!(tops.len(), 2);
        assert_eq!(tops[1] - tops[0], 26.0 + pill::NOTICE_ACTION_GAP);
        for top in &tops {
            let row: Vec<&Rect> = layout.actions.iter().filter(|a| a.y == *top).collect();
            let min_x = row.iter().map(|a| a.min_x()).fold(f64::MAX, f64::min);
            let max_x = row.iter().map(|a| a.max_x()).fold(f64::MIN, f64::max);
            assert!(max_x - min_x <= max_width);
            assert!(
                (min_x - (layout.size.width - max_x)).abs() <= 0.5,
                "a row is off centre"
            );
        }
        for pair in layout.actions.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            assert!(
                b.y > a.y || (b.y == a.y && b.min_x() > a.max_x()),
                "the actions are out of order"
            );
        }
        assert!(layout.size.width <= max_width);
        assert_eq!(
            layout.size.height,
            18.0 + pill::NOTICE_ROW_GAP + 2.0 * 26.0 + pill::NOTICE_ACTION_GAP
        );
    }
    // Four split two and two, even with one long title, and three two over one. Only when two and two cannot fit
    // does the split fall elsewhere.
    let cases: [(&[f64], usize); 4] = [
        (&[150.0, 150.0, 150.0, 150.0], 2),
        (&[202.0, 118.0, 78.0, 112.0], 2),
        (&[230.0, 230.0, 120.0], 2),
        (&[440.0, 60.0, 60.0, 60.0], 1),
    ];
    for (given, first_row) in cases {
        let layout = NoticeLayout::new(
            Size::new(0.0, 0.0),
            Size::new(50.0, 16.0),
            &sizes(given),
            488.0,
            1.0,
        );
        let top = layout.actions[0].y;
        assert_eq!(
            layout.actions.iter().filter(|a| a.y == top).count(),
            first_row,
            "{given:?}"
        );
        assert_eq!(widths(&layout), given);
    }
}

/// Only an action wider than the card is narrowed; the others keep their titles whole.
#[test]
fn only_an_action_wider_than_the_card_is_narrowed() {
    let layout = NoticeLayout::new(
        Size::new(0.0, 0.0),
        Size::new(50.0, 16.0),
        &sizes(&[500.0, 50.0]),
        300.0,
        2.0,
    );
    assert_eq!(widths(&layout), [300.0, 50.0]);
    assert!(layout.size.width <= 300.0);
}

#[test]
fn a_fifth_action_is_dropped_and_crowded_actions_share() {
    let five = NoticeLayout::new(
        Size::new(0.0, 0.0),
        Size::new(50.0, 16.0),
        &sizes(&[60.0; 5]),
        400.0,
        2.0,
    );
    assert_eq!(five.actions.len(), 4);
    let crowded = NoticeLayout::new(
        Size::new(0.0, 0.0),
        Size::new(50.0, 16.0),
        &sizes(&[200.0; 3]),
        300.0,
        2.0,
    );
    assert!(crowded.size.width <= 300.0);
    assert!(
        crowded
            .actions
            .iter()
            .all(|a| a.width == 200.0 && a.max_x() <= 300.0),
        "a title that fits was cut"
    );
    let tops = rows(&crowded);
    assert_eq!(
        tops.len(),
        3,
        "too narrow for two rows, each action takes its own"
    );
    assert!(
        tops.windows(2)
            .all(|p| p[1] - p[0] == 26.0 + pill::NOTICE_ACTION_GAP)
    );
    let none = NoticeLayout::new(
        Size::new(16.0, 16.0),
        Size::new(50.0, 16.0),
        &[],
        400.0,
        1.0,
    );
    assert_eq!(none.size.height, 16.0);
    assert!(none.actions.is_empty());
    let odd = NoticeLayout::new(
        Size::new(f64::NAN, -1.0),
        Size::new(f64::INFINITY, 16.0),
        &[],
        f64::NAN,
        0.0,
    );
    assert_eq!(odd.size.width, 0.0);
}

/// The text gives way first: a line too long for the card is narrowed, and the symbol keeps its place.
#[test]
fn the_text_gives_way_first() {
    let layout = NoticeLayout::new(
        Size::new(18.0, 18.0),
        Size::new(900.0, 16.0),
        &sizes(&[80.0]),
        300.0,
        1.0,
    );
    assert_eq!(layout.symbol.width, 18.0);
    assert_eq!(layout.text.width, 300.0 - 18.0 - pill::NOTICE_SYMBOL_GAP);
    assert_eq!(layout.size.width, 300.0);
    assert_eq!(layout.actions[0].width, 80.0);
}
