import CoreGraphics
import DesignCore
import Testing

@Suite("Screen note ink")
struct InkPathTests {
    @Test("The stroke follows the latest point and holds its shape on release")
    func endpoints() {
        let start = CGPoint(x: 10, y: 20)
        let tip = CGPoint(x: 51, y: 19)
        let points = [start, CGPoint(x: 20, y: 22), CGPoint(x: 40, y: 25), CGPoint(x: 50, y: 20), tip]
        let path = InkPath.smoothed(points)
        #expect(path.boundingBoxOfPath.minX == start.x)
        var first: CGPoint?
        path.applyWithBlock { element in
            if element.pointee.type == .moveToPoint, first == nil { first = element.pointee.points[0] }
        }
        #expect(first == start)
        #expect(path.currentPoint == tip)
        #expect(InkPath.smoothed(points + [tip]) == path)
    }

    @Test("Two samples give a straight line and a stationary pointer gives no ink")
    func shortStrokes() {
        let start = CGPoint(x: 4, y: 8)
        let tip = CGPoint(x: 30, y: 8)
        #expect(InkPath.smoothed([]).isEmpty)
        #expect(InkPath.smoothed([start, start]).isEmpty)
        #expect(InkPath.smoothed([start, tip]).boundingBoxOfPath == CGRect(x: 4, y: 8, width: 26, height: 0))
    }

    @Test("A fast turn rounds off near the corner and stays inside the original bounds")
    func fastCorner() {
        let path = InkPath.smoothed([.zero, CGPoint(x: 120, y: 0), CGPoint(x: 120, y: 80)])
        #expect(path.boundingBoxOfPath == CGRect(x: 0, y: 0, width: 120, height: 80))
        let ink = path.copy(strokingWithWidth: 4, lineCap: .round, lineJoin: .round, miterLimit: 1)
        #expect(ink.contains(CGPoint(x: 118, y: 2)))
        #expect(!ink.contains(CGPoint(x: 120, y: 0)))
        let corner = CGPoint(x: 120, y: 0)
        #expect(InkPath.smoothed([.zero, corner, corner, CGPoint(x: 120, y: 80)]) == path)
    }

    @Test("Small alternating shakes settle close to the centre of an underline")
    func jitter() {
        var points = [CGPoint.zero]
        for x in 1 ..< 80 {
            points.append(CGPoint(x: x, y: x.isMultiple(of: 2) ? 2 : -2))
        }
        points.append(CGPoint(x: 80, y: 0))
        let path = InkPath.smoothed(points)
        #expect(path.boundingBoxOfPath.minY >= -1)
        #expect(path.boundingBoxOfPath.maxY <= 1)
    }
}
