//! What the pill paints, as polygons in the overlay's coordinates: pure geometry, so the tests can measure it.
//! Rune fills each polygon with an antialiased edge and never moves it onto the pixel grid, which an element's
//! box would be.

use sorello_design::Point;
use sorello_design::bud::Neck;
use sorello_design::choreography::Outline;

/// A closed polygon, its last point joined to its first.
pub(crate) type Contour = Vec<[f32; 2]>;

/// A straight piece of an outline, from one point to another.
pub(crate) type Segment = ([f32; 2], [f32; 2]);

/// How the pill's outline is painted: `edge` in the edge colour, then `fill` over it in the pill colour. Together
/// they leave exactly the edge's width of edge colour inside the silhouette, all the way round.
#[derive(Clone, Debug, Default)]
pub(crate) struct OutlinePaint {
    /// The silhouette: the body, the bud and the neck, overlapping.
    pub edge: Vec<Contour>,
    /// The silhouette eroded by the edge's width.
    pub fill: Vec<Contour>,
}

/// The longest a flattened curve's segment may be, in physical pixels.
const SEGMENT_PIXELS: f32 = 0.5;

fn local(point: Point, origin: Point) -> [f32; 2] {
    [(point.x - origin.x) as f32, (point.y - origin.y) as f32]
}

/// A circle of `radius` round `centre`, flattened finely enough at `scale` to look round. Empty for no radius.
pub(crate) fn circle(centre: [f32; 2], radius: f32, scale: f32) -> Contour {
    if radius.is_nan() || radius <= 0.0 {
        return Vec::new();
    }
    let around = std::f32::consts::TAU * radius * scale.max(1.0);
    let n = ((around / SEGMENT_PIXELS).ceil() as usize).clamp(12, 512);
    (0..n)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / n as f32;
            [centre[0] + radius * a.cos(), centre[1] + radius * a.sin()]
        })
        .collect()
}

/// A rectangle `[x, y, width, height]` with its top corners rounded by `top` and its bottom ones by `bottom`
/// (each clamped to fit), flattened. Empty for no area.
pub(crate) fn rounded_rect(rect: [f32; 4], top: f32, bottom: f32, scale: f32) -> Contour {
    let [x, y, w, h] = rect;
    if !(w > 0.0 && h > 0.0) {
        return Vec::new();
    }
    let limit = (w / 2.0).min(h / 2.0);
    let (top, bottom) = (top.clamp(0.0, limit), bottom.clamp(0.0, limit));
    let mut contour = Vec::new();
    // Corners clockwise from the top right, each a quarter turn round its own centre.
    let corners = [
        ([x + w - top, y + top], top, -0.25),
        ([x + w - bottom, y + h - bottom], bottom, 0.0),
        ([x + bottom, y + h - bottom], bottom, 0.25),
        ([x + top, y + top], top, 0.5),
    ];
    for (centre, radius, start) in corners {
        let n = ((std::f32::consts::FRAC_PI_2 * radius * scale.max(1.0) / SEGMENT_PIXELS).ceil()
            as usize)
            .clamp(1, 128);
        for i in 0..=n {
            let a = std::f32::consts::TAU * (start + 0.25 * i as f32 / n as f32);
            contour.push([centre[0] + radius * a.cos(), centre[1] + radius * a.sin()]);
        }
    }
    contour
}

/// A cubic Bézier from `p0` to `p3`, flattened into `n` segments (its end points included).
fn cubic(p0: [f32; 2], c1: [f32; 2], c2: [f32; 2], p3: [f32; 2], n: usize) -> Vec<[f32; 2]> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            [
                a * p0[0] + b * c1[0] + c * c2[0] + d * p3[0],
                a * p0[1] + b * c1[1] + c * c2[1] + d * p3[1],
            ]
        })
        .collect()
}

/// The neck as a polygon: the top curve from the pill's end to the bud, across, and the bottom curve back.
pub(crate) fn neck_contour(neck: &Neck, origin: Point) -> Contour {
    let p = |point| local(point, origin);
    let mut contour = cubic(p(neck.p1), p(neck.h1), p(neck.h3), p(neck.p3), 48);
    contour.extend(cubic(p(neck.p4), p(neck.h4), p(neck.h2), p(neck.p2), 48));
    contour
}

/// The outline's paint: the body with its drawn radii, the bud and its neck.
pub(crate) fn outline(
    outline: &Outline,
    origin: Point,
    edge_width: f32,
    scale: f32,
) -> OutlinePaint {
    let w = edge_width;
    let [x, y] = local(
        Point::new(outline.body.frame.x, outline.body.frame.y),
        origin,
    );
    let (width, height) = (
        outline.body.frame.width as f32,
        outline.body.frame.height as f32,
    );
    let (top, bottom) = (outline.radii.top as f32, outline.radii.bottom as f32);
    let mut paint = OutlinePaint::default();
    paint
        .edge
        .push(rounded_rect([x, y, width, height], top, bottom, scale));
    let inset_body = rounded_rect(
        [x + w, y + w, width - 2.0 * w, height - 2.0 * w],
        top - w,
        bottom - w,
        scale,
    );
    match &outline.bud {
        None => paint.fill.push(inset_body),
        Some(bud) => {
            let centre = local(bud.circle.centre, origin);
            let radius = bud.circle.radius as f32;
            paint.edge.push(circle(centre, radius, scale));
            match &bud.neck {
                // Apart, or the bud wholly inside, the body and the bud erode exactly by their own insets.
                None => {
                    paint.fill.push(inset_body);
                    paint.fill.push(circle(centre, radius - w, scale));
                }
                // Joined by a neck they are one silhouette, whose outline has corners where the neck meets them:
                // erode the whole of it, measuring from its own outline. The whole, not only round the neck, so the
                // eroded contour is never cut where the silhouette goes on: a cut makes the contour turn back on
                // itself, and Rune's antialiasing draws a spike out of such a turn.
                // The silhouette itself is contoured the same way (at depth 0) and painted as one shape, rather than
                // as three overlapping parts: a thin neck alone is an hourglass Rune draws badly.
                Some(neck) => {
                    let parts = [
                        paint.edge.remove(0),
                        paint.edge.remove(0),
                        neck_contour(neck, origin),
                    ];
                    let (mut x0, mut y0, mut x1, mut y1) = (
                        f32::INFINITY,
                        f32::INFINITY,
                        f32::NEG_INFINITY,
                        f32::NEG_INFINITY,
                    );
                    for part in &parts {
                        let (a0, b0, a1, b1) = bounds(part);
                        (x0, y0, x1, y1) = (x0.min(a0), y0.min(b0), x1.max(a1), y1.max(b1));
                    }
                    let area = [x0 - 1.0, y0 - 1.0, x1 + 1.0, y1 + 1.0];
                    let whole = union_outline(&parts, area);
                    let [edge, fill] = contoured(area, [0.0, w], scale, &parts, whole);
                    (paint.edge, paint.fill) = (edge, fill);
                }
            }
        }
    }
    for contour in paint.edge.iter_mut().chain(paint.fill.iter_mut()) {
        clean(contour);
    }
    paint.edge.retain(|c| c.len() >= 3);
    paint.fill.retain(|c| c.len() >= 3);
    paint
}

/// The nearest two neighbouring points of a contour may be, in DIPs.
const NEAREST: f32 = 1e-3;

/// `contour` without points nearer than `NEAREST` to the one before (the last compared with the first), nor points
/// within `STRAIGHT` of the line between their neighbours. Where two arcs meet, or a contour crosses a grid edge at
/// a corner, points can be a millionth apart, and an edge that short has no direction for Rune to antialias along;
/// and a marching-squares contour holds long runs of points in a line, which only make slivers.
fn clean(contour: &mut Contour) {
    let near =
        |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < NEAREST && (a[1] - b[1]).abs() < NEAREST;
    contour.dedup_by(|b, a| near(*a, *b));
    while contour.len() > 1 && near(contour[0], contour[contour.len() - 1]) {
        contour.pop();
    }
    let mut k = 0;
    while contour.len() > 3 && k < contour.len() {
        let n = contour.len();
        let (a, p, b) = (contour[(k + n - 1) % n], contour[k], contour[(k + 1) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = (dx * dx + dy * dy).sqrt();
        let off = ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / length.max(f32::MIN_POSITIVE);
        let between = (p[0] - a[0]) * dx + (p[1] - a[1]) * dy >= 0.0
            && (p[0] - b[0]) * dx + (p[1] - b[1]) * dy <= 0.0;
        if off < STRAIGHT && between && length >= NEAREST {
            contour.remove(k);
        } else {
            k += 1;
        }
    }
}

/// How far from the line between its neighbours a point may be and still be dropped, in DIPs (a fiftieth of a
/// physical pixel at 2x).
const STRAIGHT: f32 = 0.01;

/// The smallest box `[x0, y0, x1, y1]` holding `contour`.
fn bounds(contour: &Contour) -> (f32, f32, f32, f32) {
    contour.iter().fold(
        (
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ),
        |(x0, y0, x1, y1), &[x, y]| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
    )
}

/// Whether `p` is inside `contour` (crossings counted).
fn inside(contour: &Contour, p: [f32; 2]) -> bool {
    let n = contour.len();
    let mut odd = false;
    for k in 0..n {
        let (a, b) = (contour[k], contour[(k + n - 1) % n]);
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

/// The silhouette's own outline within `area` (`[x0, y0, x1, y1]`): each part's segments that lie outside every
/// other part.
fn union_outline(parts: &[Contour], area: [f32; 4]) -> Vec<Segment> {
    // A segment counts if its box meets the area: a long straight side crossing it has both ends far outside.
    let meets = |a: [f32; 2], b: [f32; 2]| {
        a[0].max(b[0]) >= area[0]
            && a[0].min(b[0]) <= area[2]
            && a[1].max(b[1]) >= area[1]
            && a[1].min(b[1]) <= area[3]
    };
    let mut segments = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let n = part.len();
        for k in 0..n {
            let (a, b) = (part[k], part[(k + 1) % n]);
            if !meets(a, b) {
                continue;
            }
            // In short pieces, so a segment that crosses into another part keeps its outer piece: the outline
            // reaches the corners where the parts meet.
            let pieces = ((distance_to_segment(a, b, b) / OUTLINE_PIECE).ceil() as usize).max(1);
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

/// The longest piece of the silhouette's outline measured from, in DIPs.
const OUTLINE_PIECE: f32 = 0.05;

/// Within `area` (`[x0, y0, x1, y1]`, which must hold the whole silhouette with a margin), for each of `depths`,
/// the points of the silhouette (`parts` overlapping) at least that deep inside, measured from its `outline`, as
/// contours, found by marching squares on a grid of a quarter of a physical pixel (coarser for a large area). A part
/// thinner than twice a depth erodes to nothing at it, so a neck thinning towards letting go is all edge, as the Mac
/// draws it.
fn contoured<const N: usize>(
    area: [f32; 4],
    depths: [f32; N],
    scale: f32,
    parts: &[Contour],
    outline: Vec<Segment>,
) -> [Vec<Contour>; N] {
    let [x0, y0, x1, y1] = area;
    if !((x1 - x0).is_finite() && (y1 - y0).is_finite() && x1 > x0 && y1 > y0) {
        return std::array::from_fn(|_| Vec::new());
    }
    let deepest = depths.iter().copied().fold(0.0f32, f32::max);
    let mut step = 0.25 / scale.max(1.0);
    while ((x1 - x0) / step) * ((y1 - y0) / step) > 160_000.0 {
        step *= 1.5;
    }
    let (nx, ny) = (
        ((x1 - x0) / step).ceil() as usize + 1,
        ((y1 - y0) / step).ceil() as usize + 1,
    );
    let at = |i: usize, j: usize| [x0 + i as f32 * step, y0 + j as f32 * step];
    // Distances matter only near the depths, where the contours are placed: farther than `reach` is "far", and only
    // its side counts. The outline is bucketed in squares of `reach`, so each point looks at its neighbours' alone.
    let reach = deepest + 2.0 * step;
    let cell = |p: [f32; 2]| {
        (
            ((p[0] - x0) / reach).floor() as i32,
            ((p[1] - y0) / reach).floor() as i32,
        )
    };
    let mut buckets: std::collections::HashMap<(i32, i32), Vec<Segment>> =
        std::collections::HashMap::new();
    for (a, b) in outline {
        buckets
            .entry(cell([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]))
            .or_default()
            .push((a, b));
    }
    let mut value = vec![-reach; nx * ny];
    let mut crossings: Vec<Vec<f32>> = vec![Vec::new(); parts.len()];
    // The border stays outside, so every contour closes.
    for j in 1..ny - 1 {
        let y = at(0, j)[1];
        // Where each part's edges cross this row, so inside-ness along it is a count.
        for (xs, part) in crossings.iter_mut().zip(parts) {
            xs.clear();
            let n = part.len();
            for k in 0..n {
                let (a, b) = (part[k], part[(k + n - 1) % n]);
                if (a[1] > y) != (b[1] > y) {
                    xs.push((b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0]);
                }
            }
            xs.sort_by(f32::total_cmp);
        }
        for i in 1..nx - 1 {
            let p = at(i, j);
            let inside = crossings
                .iter()
                .any(|xs| xs.partition_point(|&x| x <= p[0]) % 2 == 1);
            let (cx, cy) = cell(p);
            let mut nearest = reach;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    for &(a, b) in buckets.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                        nearest = nearest.min(distance_to_segment(p, a, b));
                    }
                }
            }
            value[j * nx + i] = if inside { nearest } else { -nearest };
        }
    }
    depths.map(|depth| {
        // A level exactly on a grid value has no side; nudging it by a millionth gives every vertex one.
        let level: Vec<f32> = value.iter().map(|v| v - depth - 1e-6).collect();
        marching_squares(&level, nx, ny, at)
    })
}

/// The closed contours where `value` (on an `nx` × `ny` grid, `at` giving each vertex's place) crosses 0, around
/// the positive side. The grid's border must be negative.
fn marching_squares(
    value: &[f32],
    nx: usize,
    ny: usize,
    at: impl Fn(usize, usize) -> [f32; 2],
) -> Vec<Contour> {
    use std::collections::HashMap;
    // A crossing is named by the grid edge it lies on: horizontal from (i, j) to (i + 1, j), or vertical from (i, j)
    // to (i, j + 1). Each crossing joins exactly two segments, so following them walks each contour once.
    type Edge = (bool, usize, usize);
    let v = |i: usize, j: usize| value[j * nx + i];
    let mut point: HashMap<Edge, [f32; 2]> = HashMap::new();
    let mut joined: HashMap<Edge, Vec<Edge>> = HashMap::new();
    let mut crossing = |edge: Edge| {
        let (horizontal, i, j) = edge;
        let (i2, j2) = if horizontal { (i + 1, j) } else { (i, j + 1) };
        let (fa, fb) = (v(i, j), v(i2, j2));
        let t = (fa / (fa - fb)).clamp(0.0, 1.0);
        let (a, b) = (at(i, j), at(i2, j2));
        point
            .entry(edge)
            .or_insert([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
        edge
    };
    let mut link = |a: Edge, b: Edge| {
        joined.entry(a).or_default().push(b);
        joined.entry(b).or_default().push(a);
    };
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let corners = [
                v(i, j) > 0.0,
                v(i + 1, j) > 0.0,
                v(i + 1, j + 1) > 0.0,
                v(i, j + 1) > 0.0,
            ];
            // The cell's edges, each between two corners: top, right, bottom, left.
            let edges: [Edge; 4] = [
                (true, i, j),
                (false, i + 1, j),
                (true, i, j + 1),
                (false, i, j),
            ];
            let crosses: Vec<usize> = (0..4)
                .filter(|&e| corners[e] != corners[(e + 1) % 4])
                .collect();
            match crosses.len() {
                2 => link(crossing(edges[crosses[0]]), crossing(edges[crosses[1]])),
                4 => {
                    // A saddle: the centre's side decides which corners are cut off on their own.
                    let centre =
                        (v(i, j) + v(i + 1, j) + v(i + 1, j + 1) + v(i, j + 1)) / 4.0 > 0.0;
                    for corner in 0..4 {
                        if corners[corner] != centre {
                            // Corner k lies between edges k - 1 and k.
                            link(crossing(edges[(corner + 3) % 4]), crossing(edges[corner]));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut contours = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut starts: Vec<Edge> = joined.keys().copied().collect();
    starts.sort_unstable();
    for start in starts {
        if !seen.insert(start) {
            continue;
        }
        let mut contour = vec![point[&start]];
        let (mut previous, mut here) = (start, start);
        loop {
            let next = joined[&here]
                .iter()
                .copied()
                .find(|&e| e != previous && !seen.contains(&e));
            match next {
                Some(next) => {
                    seen.insert(next);
                    contour.push(point[&next]);
                    (previous, here) = (here, next);
                }
                None => break,
            }
        }
        if contour.len() >= 3 {
            contours.push(contour);
        }
    }
    contours
}

/// A dot as a circle: never moved onto the pixel grid, so it stays round at every scale.
pub(crate) fn dot(centre: Point, radius: f64, origin: Point, scale: f32) -> Contour {
    circle(local(centre, origin), radius.max(0.0) as f32, scale)
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
