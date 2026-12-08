import Foundation

/// The swipe trace's shape (ARCHITECTURE.md, "Swipe typing", Swipe trace): the last moments of a running
/// swipe's samples, as points that taper and fade from the finger back to the tail. Pure; the key area
/// draws it. Built from samples in memory only.
enum SwipeTrail {
    /// One point of the trail, in key-area points: the stroke's width there, its opacity, and how far along the trail
    /// it is (0 at the tail, 1 at the finger).
    struct Point: Equatable, Sendable {
        var x: Double
        var y: Double
        var width: Double
        var alpha: Double
        var fraction: Double
    }

    /// How far back the trail reaches, in seconds of samples.
    static let duration: TimeInterval = 0.15
    /// The stroke's width at the finger, in points; it narrows to nothing at the tail.
    static let maximumWidth: Double = 8
    /// The stroke's opacity at the finger by default; it fades to transparent at the tail. The keyboard passes its
    /// palette's (`BrandPalette.trailAlpha`).
    static let maximumAlpha: Double = 0.45

    /// The trail's points, oldest first and the finger (the newest sample) last: every sample at most
    /// `window` seconds older than the finger, walking back from it, and at least the last two. A sample
    /// stamped later than one after it counts as no newer than that one, so ages never decrease towards
    /// the tail. Width and opacity follow the age: full at the finger, zero at the oldest point (by
    /// position along the trail when every age is the same). Fewer than two samples draw nothing.
    static func points(from samples: [SwipeSample], window: TimeInterval = duration,
                       maximumWidth: Double = maximumWidth, maximumAlpha: Double = maximumAlpha) -> [Point] {
        guard samples.count >= 2, let now = samples.last?.t else { return [] }
        var ages: [Double] = [0]
        var age = 0.0
        for sample in samples.dropLast().reversed() {
            age = max(age, now - sample.t)
            guard age <= window || ages.count < 2 else { break }
            ages.append(age)
        }
        let first = samples.count - ages.count
        let span = ages.last ?? 0
        let last = Double(ages.count - 1)
        return samples[first...].enumerated().map { offset, sample in
            let fraction = span > 0 ? 1 - ages[ages.count - 1 - offset] / span : Double(offset) / last
            return Point(x: sample.x, y: sample.y, width: maximumWidth * fraction, alpha: maximumAlpha * fraction, fraction: fraction)
        }
    }
}

// MARK: Outline

extension SwipeTrail {
    /// A corner of a segment's outline, in key-area points.
    struct Vertex: Equatable, Sendable {
        var x: Double
        var y: Double
    }

    /// The segments drawn at one opacity.
    struct Fill: Equatable, Sendable {
        /// The opacity every segment here is drawn at.
        var alpha: Double
        /// The segments' outlines: simple polygons (no two sides cross), each wound so its signed area (x right, y
        /// down) is positive. A segment is one quadrilateral, or the two triangles its sides make where they cross (a
        /// sharp turn). Alike, overlapping polygons of one fill are filled once rather than cancelling out.
        var polygons: [[Vertex]]
    }

    /// The finger's round end: a disc as wide as the trail there, at its opacity. It replaces whatever segments lie
    /// under it rather than adding to them, so the end is no brighter than the finger.
    struct Cap: Equatable, Sendable {
        var x: Double
        var y: Double
        var radius: Double
        var alpha: Double
    }

    /// A trail's outline, ready to fill: one fill per opacity level, faintest first, and the finger's end.
    struct Outline: Equatable, Sendable {
        /// Always `opacityLevels` long, so the key area draws any trail with the same few layers.
        var fills: [Fill]
        var cap: Cap?
    }

    /// How many opacities a trail is drawn with: each segment takes the nearest step of the finger's opacity to its
    /// own, at most half a step off; one fainter than half a step is not drawn.
    static let opacityLevels = 16

    /// The outline of a trail: each segment is the quadrilateral between its ends' widths, edged along the normals it
    /// shares with its neighbours so they meet without gaps, at the mean of its ends' opacities. A segment with no
    /// width or no opacity, and a trail of fewer than two points or with no finite opacity at the finger, has none.
    static func outline(of points: [Point], levels: Int = opacityLevels) -> Outline {
        precondition(levels > 0, "a trail needs at least one opacity level")
        let top = points.last.map { $0.alpha.isFinite && $0.alpha > 0 ? $0.alpha : 0 } ?? 0
        let step = top / Double(levels)
        var fills = (1 ... levels).map { Fill(alpha: step * Double($0), polygons: []) }
        guard points.count >= 2, step > 0 else { return Outline(fills: fills, cap: nil) }
        let normals = points.indices.map { normal(at: $0, of: points) }
        for index in points.indices.dropLast() {
            let a = points[index], b = points[index + 1]
            let alpha = (a.alpha + b.alpha) / 2
            guard alpha > 0, a.width + b.width > 0 else { continue }
            let na = normals[index], nb = normals[index + 1]
            let ha = a.width / 2, hb = b.width / 2
            let steps = (alpha / step).rounded()
            guard steps >= 1, steps.isFinite else { continue }
            let level = Int(min(Double(levels), steps))
            let corners = [Vertex(x: a.x + na.x * ha, y: a.y + na.y * ha), Vertex(x: b.x + nb.x * hb, y: b.y + nb.y * hb),
                           Vertex(x: b.x - nb.x * hb, y: b.y - nb.y * hb), Vertex(x: a.x - na.x * ha, y: a.y - na.y * ha)]
            for polygon in simple(corners) {
                fills[level - 1].polygons.append(signedArea(polygon) < 0 ? polygon.reversed() : polygon)
            }
        }
        let finger = points[points.count - 1]
        let cap = finger.width > 0 ? Cap(x: finger.x, y: finger.y, radius: finger.width / 2, alpha: finger.alpha) : nil
        return Outline(fills: fills, cap: cap)
    }

    /// A quadrilateral as simple polygons: itself, or, where two opposite sides cross, the two triangles they make
    /// (which a nonzero fill of the crossed quadrilateral covers, one wound each way). Polygons with no area are
    /// dropped.
    private static func simple(_ q: [Vertex]) -> [[Vertex]] {
        let pieces: [[Vertex]]
        if let x = crossing(q[0], q[1], q[2], q[3]) {
            pieces = [[x, q[1], q[2]], [x, q[3], q[0]]]
        } else if let x = crossing(q[1], q[2], q[3], q[0]) {
            pieces = [[q[0], q[1], x], [x, q[2], q[3]]]
        } else {
            pieces = [q]
        }
        return pieces.filter { signedArea($0) != 0 }
    }

    /// Where segments p1–p2 and p3–p4 cross, strictly inside both; nil if they do not, or are parallel.
    private static func crossing(_ p1: Vertex, _ p2: Vertex, _ p3: Vertex, _ p4: Vertex) -> Vertex? {
        let d1x = p2.x - p1.x, d1y = p2.y - p1.y, d2x = p4.x - p3.x, d2y = p4.y - p3.y
        let denominator = d1x * d2y - d1y * d2x
        guard denominator != 0 else { return nil }
        let t = ((p3.x - p1.x) * d2y - (p3.y - p1.y) * d2x) / denominator
        let u = ((p3.x - p1.x) * d1y - (p3.y - p1.y) * d1x) / denominator
        guard t > 0, t < 1, u > 0, u < 1 else { return nil }
        return Vertex(x: p1.x + t * d1x, y: p1.y + t * d1y)
    }

    /// Twice a polygon's signed area, by the shoelace formula.
    private static func signedArea(_ corners: [Vertex]) -> Double {
        zip(corners, corners.dropFirst() + corners.prefix(1)).reduce(0) { $0 + $1.0.x * $1.1.y - $1.1.x * $1.0.y }
    }

    /// The unit normal at a point: perpendicular to the average direction of its segments.
    private static func normal(at index: Int, of points: [Point]) -> (x: Double, y: Double) {
        func direction(_ from: Int, _ to: Int) -> (x: Double, y: Double) {
            guard points.indices.contains(from), points.indices.contains(to) else { return (0, 0) }
            let dx = points[to].x - points[from].x, dy = points[to].y - points[from].y
            let length = (dx * dx + dy * dy).squareRoot()
            return length > 0 ? (dx / length, dy / length) : (0, 0)
        }
        let before = direction(index - 1, index), after = direction(index, index + 1)
        var dx = before.x + after.x, dy = before.y + after.y
        var length = (dx * dx + dy * dy).squareRoot()
        if length == 0 {
            let fallback = after.x != 0 || after.y != 0 ? after : before
            dx = fallback.x
            dy = fallback.y
            length = (dx * dx + dy * dy).squareRoot()
        }
        return length > 0 ? (-dy / length, dx / length) : (0, 0)
    }
}
