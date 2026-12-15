import CoreGraphics
import QuartzCore
#if os(macOS)
import DesignCore
#endif

/// A single small image for the whole ribbon. A dense fold can contain a thousand beads, far too many
/// individual layers to update on every display tick. Coordinates are in points, y down.
struct RibbonDrawing {
    private static let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    private var previous: [DotWave.Dot] = []
    private var bounds = CGRect.zero
    private var resolution: CGFloat = 0

    /// Silence and a held level can repeat for many ticks. Keep the layer's bitmap until something changes.
    mutating func update(_ layer: CALayer, dots: [DotWave.Dot], in box: CGRect, scale: CGFloat) {
        guard layer.contents == nil || bounds != box || resolution != scale || previous != dots else { return }
        bounds = box
        resolution = scale
        previous = dots
        layer.contents = Self.image(dots, in: box, scale: scale)
    }

    private static func image(_ dots: [DotWave.Dot], in box: CGRect, scale: CGFloat) -> CGImage? {
        guard !dots.isEmpty, !box.isEmpty,
              let width = Int(exactly: ceil(box.width * scale)), width > 0,
              let height = Int(exactly: ceil(box.height * scale)), height > 0 else { return nil }
        guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: colorSpace,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        context.translateBy(x: 0, y: CGFloat(height))
        context.scaleBy(x: CGFloat(width) / box.width, y: -CGFloat(height) / box.height)
        context.translateBy(x: -box.minX, y: -box.minY)
        draw(dots, in: context)
        return context.makeImage()
    }

    static func draw(_ dots: [DotWave.Dot], in context: CGContext) {
        context.saveGState()
        context.setBlendMode(.plusLighter)
        var tint = -1.0
        for dot in dots where dot.brightness > 0 {
            if tint != dot.tint {
                tint = dot.tint
                let color = dot.ribbonColor
                context.setFillColor(red: color.red, green: color.green, blue: color.blue, alpha: 1)
            }
            context.setAlpha(dot.brightness)
            let r = dot.radius
            context.fillEllipse(in: CGRect(x: dot.x - r, y: dot.y - r, width: 2 * r, height: 2 * r))
        }
        context.restoreGState()
    }
}
