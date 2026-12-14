import DesignCore
import SwiftUI

/// The dotted backdrop is a still. Rasterize it once so replaying the example only animates the pill.
enum SetupArtwork {
    static var wave: some View {
        Image(decorative: ribbons, scale: 2).accessibilityHidden(true).allowsHitTesting(false)
    }

    private static let ribbons: CGImage = {
        let context = CGContext(data: nil, width: 1200, height: 660, bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpaceCreateDeviceRGB(),
                                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.translateBy(x: 0, y: 660)
        context.scaleBy(x: 2, y: -2)
        func glow(x: CGFloat, y: CGFloat, width: CGFloat, height: CGFloat, color: CGColor) {
            context.saveGState()
            context.translateBy(x: x, y: y)
            context.scaleBy(x: width, y: height)
            let colors = [color, color.copy(alpha: 0)!] as CFArray
            let gradient = CGGradient(colorsSpace: nil, colors: colors, locations: nil)!
            context.drawRadialGradient(gradient, startCenter: .zero, startRadius: 0,
                                       endCenter: .zero, endRadius: 1, options: [])
            context.restoreGState()
        }
        glow(x: 419, y: 164, width: 220, height: 142, color: CGColor(red: 0.25, green: 0.77, blue: 0.55, alpha: 0.21))
        glow(x: 160, y: 183, width: 262, height: 155, color: CGColor(red: 0.44, green: 0.65, blue: 0.73, alpha: 0.15))

        var seed: UInt32 = 25
        func random() -> Double {
            seed = seed &* 1664525 &+ 1013904223
            return Double(seed) / 4_294_967_296
        }
        func dot(_ x: Double, _ y: Double, _ radius: Double, _ alpha: Double) {
            guard alpha > 0.006 else { return }
            if x < 300 {
                context.setFillColor(red: 0.83, green: 0.91, blue: 0.93, alpha: alpha)
            } else {
                context.setFillColor(red: 0.55, green: 0.99, blue: 0.78, alpha: alpha)
            }
            context.fillEllipse(in: CGRect(x: x - radius, y: y - radius, width: 2 * radius, height: 2 * radius))
        }
        for _ in 0..<1600 {
            let x = random() * 600, y = 170 + (random() + random() + random() - 1.5) * 124
            dot(x, y, random() * 0.87, 0.26 * random() * (1 - abs(y - 170) / 153))
        }
        context.setBlendMode(.plusLighter)
        for layer in [0.0, 1.0] {
            for row in 0..<46 {
                let v = Double(row) / 45
                for column in 0..<212 {
                    let x = Double(column) * 3.09 - 24 + v * 9, u = (x - 300) / 300
                    let amplitude = (sin(abs(u) * 2.66) * 78 + 9) * (layer == 0 ? 1 : -0.73)
                    let curl = amplitude * sin(5.65 * u + v * 2.2 + 0.4 + layer * 0.96)
                    let y = 176 + curl + (v - 0.5) * (0.26 + 1.6 * abs(u)) * 53 + 11 * cos(8 * u - v * 2)
                    let light = (0.14 + 0.86 * pow(0.5 + 0.5 * cos(v * 5.8 + u * 3), 3)) * (layer == 0 ? 1 : 0.47)
                    let alpha = light * (0.87 + 0.13 * cos(u * 3)) * (0.48 + 0.52 * sin(.pi * v))
                    dot(x, y, 0.49 + 0.55 * (1 - v) + 0.22 * cos(u * 3), alpha * (0.48 + 0.52 * random()))
                }
            }
        }
        return context.makeImage()!
    }()

    static var microphone: some View {
        Canvas { context, size in
            context.translateBy(x: size.width / 2, y: 120)
            let glow = Gradient(colors: [Theme.aurora.opacity(0.12), .clear])
            context.fill(Path(CGRect(x: -160, y: -120, width: 320, height: 260)),
                         with: .radialGradient(glow, center: .zero, startRadius: 0, endRadius: 130))
            for row in -14...14 {
                let y = Double(row) * 2.5
                let radius = sqrt(361 - pow(max(0, abs(y) - 17), 2))
                for column in -9...9 {
                    let angle = Double(column) * .pi / 19, r = 1.08 + 0.23 * cos(angle)
                    let rect = CGRect(x: radius * sin(angle) - r, y: y - r, width: 2 * r, height: 2 * r)
                    let light = 0.32 + 0.67 * pow(0.5 + 0.5 * cos(angle * 2 + y * 0.038 + 0.7), 2)
                    context.fill(Path(ellipseIn: rect), with: .color((row > 6 ? Theme.aurora : Theme.ink).opacity(light)))
                }
            }
            var stand = Path()
            stand.move(to: CGPoint(x: -28, y: 5))
            stand.addArc(center: CGPoint(x: 0, y: 17), radius: 28, startAngle: .degrees(180),
                         endAngle: .zero, clockwise: true)
            stand.addLine(to: CGPoint(x: 28, y: 5))
            stand.move(to: CGPoint(x: 0, y: 45))
            stand.addLine(to: CGPoint(x: 0, y: 58))
            stand.move(to: CGPoint(x: -13, y: 58))
            stand.addLine(to: CGPoint(x: 13, y: 58))
            context.stroke(stand, with: .color(Theme.ink.opacity(0.83)), style: .init(lineWidth: 2.2, lineCap: .round))
        }.accessibilityHidden(true)
    }
}

/// Drive the real speaking surface with a short synthetic level envelope. No capture session or microphone.
struct SpeakingExample: NSViewRepresentable {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @Environment(\.displayScale) private var scale
    @Environment(\.colorSchemeContrast) private var contrast

    final class Coordinator {
        var playback: Task<Void, Never>?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> PillView {
        let levels = LevelFeed()
        let view = PillView(levels: levels, clock: { CACurrentMediaTime() })
        let screen = ScreenTopology(frame: CGRect(x: 0, y: 0, width: 600, height: 500), safeAreaTop: 0,
                                    housing: nil, menuBarHeight: 24, scale: scale)
        let scene = PillScene(display: .listening(.init(trigger: .hold, started: CACurrentMediaTime())), screen: screen)
        let box = scene.layout.body.frame
        view.origin = CGPoint(x: box.midX - 100, y: box.midY - 24)
        let appearance = PillAppearance(reduceMotion: reduceMotion, increaseContrast: contrast == .increased)
        view.update(scene, appearance: appearance, animated: false)
        context.coordinator.playback = Task { [weak view] in
            let envelope: [Float] = [1, 8, 4, 1, 3, 11, 8, 4, 1, 6, 3, 1, 9, 15, 9, 4, 7, 4, 1, 0]
            for amplitude in envelope {
                levels.heard(Array(repeating: amplitude / 100, count: LevelMeter.blockSize),
                             at: CACurrentMediaTime(), capture: 1)
                // Keep sampling even when AppKit throttles the window’s display link.
                view?.needsLayout = true
                do { try await Task.sleep(for: .milliseconds(100)) } catch { return }
            }
        }
        return view
    }

    func updateNSView(_ view: PillView, context: Context) {}

    static func dismantleNSView(_ view: PillView, coordinator: Coordinator) {
        coordinator.playback?.cancel()
        view.reset()
    }
}
