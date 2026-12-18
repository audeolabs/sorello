import CoreGraphics

/// Screen note ink in display points, shared by the live overlay and saved frames (section 14, "Marks").
public enum InkPath {
    private static let sampleRadius: CGFloat = 12
    private static let turnRadius: CGFloat = 8

    public static func smoothed(_ points: [CGPoint]) -> CGPath {
        let path = CGMutablePath()
        // A release can repeat the last position with a later time. Count the tip only once.
        guard let tip = points.last, let previous = points.lastIndex(where: { $0 != tip }) else { return path }
        let last = previous + 1
        path.move(to: points[0])
        var control = points[0]

        for i in 1 ... last {
            let next = i == last ? tip : average(points, at: i, last: last)
            // Join curves at the midpoint with a common tangent. Leave the middle of long
            // segments straight so the rounding stays close to the corner.
            let dx = next.x - control.x, dy = next.y - control.y
            let distance = hypot(dx, dy)
            if distance == 0 { continue }
            let fraction = turnRadius / max(2 * turnRadius, distance)
            let exit = CGPoint(x: control.x + fraction * dx, y: control.y + fraction * dy)
            path.addQuadCurve(to: exit, control: control)
            if distance > 2 * turnRadius {
                path.addLine(to: CGPoint(x: next.x - fraction * dx, y: next.y - fraction * dy))
            }
            control = next
        }
        path.addLine(to: tip)
        return path
    }

    /// Nearby samples soften a shake. A point more than 12 pt away has no pull on a fast turn.
    private static func average(_ points: [CGPoint], at i: Int, last: Int) -> CGPoint {
        let point = points[i]
        var x = point.x, y = point.y, total: CGFloat = 1
        for j in max(0, i - 2) ... min(last, i + 2) where j != i {
            let other = points[j]
            let distance = hypot(other.x - point.x, other.y - point.y)
            let weight = max(0, 1 - distance / sampleRadius) / CGFloat(abs(i - j))
            x += weight * other.x
            y += weight * other.y
            total += weight
        }
        return CGPoint(x: x / total, y: y / total)
    }
}
