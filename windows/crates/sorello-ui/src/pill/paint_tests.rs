//! The outline's hairline is one line on the inside of the whole silhouette (body, neck and bud), at every moment
//! the bud buds off or is taken back; and a dot is a circle round its own centre.

use sorello_design::choreography::{Outline, PillMotion, Showing};
use sorello_design::pill::{Display, PillForm};
use sorello_design::{Point, Rect};

use super::{Contour, NEAREST, Segment, circle, dot, neck_contour, outline, rounded_rect};

const EDGE: f32 = 0.5;

fn display() -> Display {
    Display {
        work_area: Rect::new(0.0, 0.0, 1920.0, 1080.0),
        scale: 2.0,
    }
}

const ORIGIN: Point = Point { x: 0.0, y: 0.0 };

/// The drop sheet's moments.
const SHEET: [f64; 10] = [0.0, 0.02, 0.04, 0.06, 0.08, 0.11, 0.15, 0.20, 0.28, 0.45];

/// Every outline drawn as the pill drops down and goes back up, in hold and toggle mode, at the drop sheet's moments
/// and a frame each 1/60 s.
fn outlines() -> Vec<Outline> {
    let mut outlines = Vec::new();
    for cancel in [false, true] {
        let shown = Showing::Shown {
            key: 1u8,
            form: PillForm::Listening {
                trailing: 32.0,
                cancel,
            },
        };
        let mut down = PillMotion::new();
        down.show(shown.clone(), display(), false, 0.0);
        let mut up = PillMotion::new();
        up.place(shown, display(), false, 0.0);
        up.show(Showing::Hidden, display(), false, 0.0);
        for motion in [&down, &up] {
            let moments = SHEET
                .into_iter()
                .chain((0..=36).map(|i| f64::from(i) / 60.0));
            outlines.extend(moments.flat_map(|t| motion.frame(t).outlines));
        }
    }
    outlines
}

/// The outlines with a neck.
fn necked_outlines() -> Vec<Outline> {
    outlines()
        .into_iter()
        .filter(|o| o.bud.is_some_and(|b| b.neck.is_some()))
        .collect()
}

fn inside(contour: &Contour, p: [f32; 2]) -> bool {
    let mut odd = false;
    let n = contour.len();
    for i in 0..n {
        let (a, b) = (contour[i], contour[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            odd = !odd;
        }
    }
    odd
}

fn distance_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((p[0] - a[0] - t * dx).powi(2) + (p[1] - a[1] - t * dy).powi(2)).sqrt()
}

/// The silhouette's parts, drawn far finer than the paint, as the reference.
fn reference(o: &Outline) -> Vec<Contour> {
    let f = o.body.frame;
    let bud = o.bud.expect("a bud");
    vec![
        rounded_rect(
            [f.x as f32, f.y as f32, f.width as f32, f.height as f32],
            o.radii.top as f32,
            o.radii.bottom as f32,
            16.0,
        ),
        circle(
            [bud.circle.centre.x as f32, bud.circle.centre.y as f32],
            bud.circle.radius as f32,
            16.0,
        ),
        neck_contour(&bud.neck.expect("a neck"), ORIGIN),
    ]
}

/// Beyond this depth a point only has to be filled, so nearer segments need not be found.
const DEEP: f32 = 1.5;

/// The outline's pieces, bucketed in squares of `DEEP` so a point's nearest piece is found among its neighbours'.
struct Buckets(std::collections::HashMap<(i32, i32), Vec<Segment>>);

impl Buckets {
    fn new(segments: Vec<Segment>) -> Self {
        let mut map: std::collections::HashMap<(i32, i32), Vec<_>> =
            std::collections::HashMap::new();
        for (a, b) in segments {
            let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            map.entry(((m[0] / DEEP).floor() as i32, (m[1] / DEEP).floor() as i32))
                .or_default()
                .push((a, b));
        }
        Buckets(map)
    }

    /// The distance to the nearest piece, or `DEEP` if none is nearer.
    fn distance(&self, p: [f32; 2]) -> f32 {
        let (cx, cy) = ((p[0] / DEEP).floor() as i32, (p[1] / DEEP).floor() as i32);
        let mut nearest = DEEP;
        for dy in -1..=1 {
            for dx in -1..=1 {
                for &(a, b) in self.0.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                    nearest = nearest.min(distance_to_segment(p, a, b));
                }
            }
        }
        nearest
    }
}

/// How far inside the silhouette `p` is (at most `DEEP`): its distance to the silhouette's outline, the parts of
/// each part's outline that lie outside every other part.
fn depth(parts: &[Contour], outline: &Buckets, p: [f32; 2]) -> Option<f32> {
    parts
        .iter()
        .any(|c| inside(c, p))
        .then(|| outline.distance(p))
}

fn silhouette_outline(parts: &[Contour], area: [f32; 4]) -> Vec<Segment> {
    let mut segments = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let n = part.len();
        for k in 0..n {
            let (a, b) = (part[k], part[(k + 1) % n]);
            if a[0].max(b[0]) < area[0]
                || a[0].min(b[0]) > area[2]
                || a[1].max(b[1]) < area[1]
                || a[1].min(b[1]) > area[3]
            {
                continue;
            }
            // In pieces of 0.01 DIP, so the outline runs right up to the corners where the parts cross.
            let pieces = ((distance_to_segment(a, b, b) / 0.01).ceil() as usize).max(1);
            for m in 0..pieces {
                let lerp = |t: f32| [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
                let (from, to) = (
                    lerp(m as f32 / pieces as f32),
                    lerp((m + 1) as f32 / pieces as f32),
                );
                let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
                if !parts
                    .iter()
                    .enumerate()
                    .any(|(j, other)| j != i && inside(other, middle))
                {
                    segments.push((from, to));
                }
            }
        }
    }
    segments
}

#[test]
fn the_hairline_is_one_line_inside_the_whole_silhouette() {
    let outlines = necked_outlines();
    assert!(outlines.len() >= 8, "only {} necked frames", outlines.len());
    for o in &outlines {
        let paint = outline(o, ORIGIN, EDGE, 2.0);
        let parts = reference(o);
        let neck = o.bud.and_then(|b| b.neck).expect("a neck");
        // Round the neck, where the body, the neck and the bud meet.
        let xs = [neck.p1.x, neck.p2.x, neck.p3.x, neck.p4.x];
        let ys = [neck.p1.y, neck.p2.y, neck.p3.y, neck.p4.y];
        let fold = |v: &[f64], f: fn(f64, f64) -> f64, s: f64| v.iter().copied().fold(s, f) as f32;
        let (x0, x1) = (
            fold(&xs, f64::min, f64::INFINITY) - 3.0,
            fold(&xs, f64::max, f64::NEG_INFINITY) + 3.0,
        );
        let (y0, y1) = (
            fold(&ys, f64::min, f64::INFINITY) - 3.0,
            fold(&ys, f64::max, f64::NEG_INFINITY) + 3.0,
        );
        let segments = Buckets::new(silhouette_outline(
            &parts,
            [x0 - 2.0, y0 - 2.0, x1 + 2.0, y1 + 2.0],
        ));
        let step = 0.15;
        let mut covered_shallow = Vec::new();
        let mut bare_deep = Vec::new();
        let mut silhouette_wrong = Vec::new();
        let mut y = y0;
        while y <= y1 {
            let mut x = x0;
            while x <= x1 {
                let p = [x, y];
                let edged = paint.edge.iter().any(|c| inside(c, p));
                let gap = segments.distance(p);
                if let Some(d) = depth(&parts, &segments, p) {
                    if !edged && d > 0.1 {
                        silhouette_wrong.push((p, d));
                    }
                    let filled = paint.fill.iter().any(|c| inside(c, p));
                    if filled && d < EDGE - 0.05 {
                        covered_shallow.push((p, d));
                    }
                    if !filled && d > EDGE + 0.35 {
                        bare_deep.push((p, d));
                    }
                } else {
                    if paint.fill.iter().any(|c| inside(c, p)) {
                        covered_shallow.push((p, 0.0));
                    }
                    if edged && gap > 0.1 {
                        silhouette_wrong.push((p, -gap));
                    }
                }
                x += step;
            }
            y += step;
        }
        assert!(
            covered_shallow.is_empty(),
            "the fill covers the hairline or reaches outside at {} points, e.g. {:?}, in {o:?}",
            covered_shallow.len(),
            &covered_shallow[..covered_shallow.len().min(3)]
        );
        assert!(
            silhouette_wrong.is_empty(),
            "the edge colour misses the silhouette by more than 0.1 DIP at {} points, e.g. {:?}, in {o:?}",
            silhouette_wrong.len(),
            &silhouette_wrong[..silhouette_wrong.len().min(3)]
        );
        assert!(
            bare_deep.is_empty(),
            "the hairline spreads inside at {} points, e.g. {:?}, in {o:?}",
            bare_deep.len(),
            &bare_deep[..bare_deep.len().min(3)]
        );
    }
}

#[test]
fn a_dot_is_a_circle_round_its_own_centre_at_every_scale() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let centre = Point::new(100.37, 20.81);
        let contour = dot(centre, 1.4, ORIGIN, scale);
        assert!(contour.len() >= 12, "{} points at {scale}", contour.len());
        for [x, y] in contour {
            let r = ((x as f64 - centre.x).powi(2) + (y as f64 - centre.y).powi(2)).sqrt();
            assert!((r - 1.4).abs() < 1e-4, "{r} at {scale}");
        }
    }
}

#[test]
fn no_edge_is_too_short_to_have_a_direction() {
    // Rune antialiases a polygon along each edge's direction; an edge a millionth of a DIP long, where two arcs meet,
    // drew a square box round a moving body.
    for o in outlines() {
        let paint = outline(&o, ORIGIN, EDGE, 2.0);
        for contour in paint.edge.iter().chain(&paint.fill) {
            let n = contour.len();
            for k in 0..n {
                let (a, b) = (contour[k], contour[(k + 1) % n]);
                assert!(
                    (a[0] - b[0]).abs() >= NEAREST || (a[1] - b[1]).abs() >= NEAREST,
                    "an edge from {a:?} to {b:?} in {o:?}"
                );
            }
        }
    }
}
