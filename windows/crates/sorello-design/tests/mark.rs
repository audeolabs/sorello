//! The mark (contract: "The mark"): a short row of dots rising into the larger aurora dot.

use sorello_design::Rect;
use sorello_design::mark;

#[test]
fn the_row_rises_into_the_aurora_dot() {
    let row = mark::ROW;
    for pair in row.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        assert!(b.radius > a.radius && b.brightness >= a.brightness);
        assert!(
            (b.centre.x - a.centre.x - a.radius - b.radius - mark::GAP).abs() < 1e-9,
            "uneven gaps"
        );
    }
    let last = row[3];
    assert!(mark::ACCENT.radius > last.radius);
    assert!(mark::ACCENT.centre.x - mark::ACCENT.radius - last.centre.x - last.radius > mark::GAP);
    assert!(row.iter().chain([&mark::ACCENT]).all(|d| d.centre.y == 0.0));
    assert_eq!(row[0].brightness, 0.5);
    assert_eq!(mark::ACCENT.brightness, 1.0);
}

/// Fitted into any box, the mark fills it along one side, centred, undistorted, and every dot stays inside.
#[test]
fn the_mark_fits_its_box_centred() {
    for (w, h) in [
        (1024.0, 1024.0),
        (22.0, 16.0),
        (300.0, 20.0),
        (19.0, 19.0),
        (66.0, 16.0),
    ] {
        for weight in [1.0, 1.05, 1.4] {
            let fitted = mark::fitted(Rect::new(10.0, 20.0, w, h), weight);
            let dots: Vec<_> = fitted.row.iter().chain([&fitted.accent]).collect();
            let min_x = dots
                .iter()
                .map(|d| d.centre.x - d.radius)
                .fold(f64::MAX, f64::min);
            let max_x = dots
                .iter()
                .map(|d| d.centre.x + d.radius)
                .fold(f64::MIN, f64::max);
            let min_y = dots
                .iter()
                .map(|d| d.centre.y - d.radius)
                .fold(f64::MAX, f64::min);
            let max_y = dots
                .iter()
                .map(|d| d.centre.y + d.radius)
                .fold(f64::MIN, f64::max);
            assert!(
                min_x >= 10.0 - 1e-9
                    && max_x <= 10.0 + w + 1e-9
                    && min_y >= 20.0 - 1e-9
                    && max_y <= 20.0 + h + 1e-9
            );
            assert!(((min_x + max_x) / 2.0 - (10.0 + w / 2.0)).abs() < 1e-9);
            assert!(((min_y + max_y) / 2.0 - (20.0 + h / 2.0)).abs() < 1e-9);
            assert!((max_x - min_x - w).abs() < 1e-9 || (max_y - min_y - h).abs() < 1e-9);
            let (first, second) = (fitted.row[0], fitted.row[1]);
            let spacing = (mark::ROW[1].centre.x - mark::ROW[0].centre.x) * fitted.scale;
            assert!((second.centre.x - first.centre.x - spacing).abs() < 1e-9);
            assert!((first.radius - mark::ROW[0].radius * weight * fitted.scale).abs() < 1e-9);
            assert_eq!(first.brightness, mark::ROW[0].brightness);
        }
    }
}

/// A box with no room gives a mark of no size at its centre.
#[test]
fn a_box_with_no_room_gives_no_mark() {
    let empty = mark::fitted(Rect::new(0.0, 0.0, -5.0, f64::NAN), 1.0);
    assert_eq!(empty.scale, 0.0);
    assert!(
        empty
            .row
            .iter()
            .chain([&empty.accent])
            .all(|d| d.radius == 0.0 && d.centre.x.is_finite())
    );
    let odd_weight = mark::fitted(Rect::new(0.0, 0.0, 66.0, 16.0), f64::NAN);
    assert_eq!(
        odd_weight,
        mark::fitted(Rect::new(0.0, 0.0, 66.0, 16.0), 1.0)
    );
}
