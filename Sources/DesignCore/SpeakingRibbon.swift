import Foundation

/// The dictation outline stays the same weight as the pill opens, buds off Cancel and shrinks to wait.
public enum DictationPill {
    public static func edgeWidth(highContrast: Bool) -> Double { highContrast ? 1.5 : 1 }
}

extension DotWave.Dot {
    /// The ribbon's cool white to aurora gradient, in sRGB before applying brightness.
    public var ribbonColor: (red: Double, green: Double, blue: Double) {
        ((245 - 136 * tint) / 255, (248 + 7 * tint) / 255, (255 - 87 * tint) / 255)
    }
}

/// Shared by the Mac pill, iPhone keyboard and app. Each cross-section travels with the sound that made it:
/// its bend, twist and highlight all use the time the sound was heard, never the current frame's phase.
enum SpeakingRibbon {
    static let spacing = DotWave.pitch / 4
    static let radius = 0.625

    static func smooth(_ value: Double) -> Double {
        let t = min(1, max(0, value))
        return t * t * (3 - 2 * t)
    }

    static func brightness(_ u: Double) -> Double { 0.52 + 0.2 * smooth(u) }
    static func tint(_ u: Double) -> Double { smooth((0.83 * u - 0.18) / 0.69) }

    /// In screen points, y down. A held level draws the same still fold at any time (Reduce Motion).
    static func dots(in box: CGRect, trace: DotWave.Trace, now: Double, heldLevel: Double? = nil,
                     mirrored: Bool = false) -> [DotWave.Dot] {
        let row = DotWave.dots(level: 0, width: box.size.width, height: box.size.height)
        guard let start = row.first, now.isFinite else { return [] }
        // Four beads per coarse pitch, including one more pitch towards the separate state dot. While speaking,
        // sample halfway between beads too, so the steepest folds still read as one surface.
        let count = row.count * 8
        let step = DotWave.span / Double(count)
        let lag = Int((0.094 / step).rounded())
        let levels = (0 ... count + 2 * lag).map { i in
            DotWave.voice(heldLevel ?? trace.level(age: Double(i) * step + DotWave.readDelay, now: now))
        }
        var dots = [DotWave.Dot]()
        dots.reserveCapacity(levels.contains(where: { $0 > 0 }) ? (count + 1) * 11 : count / 2 + 1)
        let scale = min(1, (box.size.height / 2 - radius) / 11.42)
        for j in 0 ... count {
            let u = Double(j) / Double(count), index = count - j
            let x = start.x + Double(j) * spacing / 2
            let near = levels[index], older = levels[index + lag], tail = levels[index + 2 * lag]
            let active = smooth((near + 0.74 * older + 0.6 * tail) / 0.43)
            let color = tint(u)
            func add(_ dx: Double, _ dy: Double, _ radius: Double, _ opacity: Double) {
                guard opacity > 0.001 else { return }
                let px = mirrored ? box.size.width - (x + dx) : x + dx
                dots.append(DotWave.Dot(x: box.origin.x + px, y: box.origin.y + box.size.height / 2 + dy * scale,
                                        radius: radius, brightness: opacity, tint: color))
            }
            guard active > 0 else {
                if j.isMultiple(of: 2) { add(0, 0, radius, brightness(u)) }
                continue
            }
            // Sample just inside the taper. A zero at either end would leave a single bead pinned to the baseline.
            let power = active * pow(sin(.pi * (0.025 + 0.95 * u)), 0.63)
            let broad = 0.54 * near + 0.32 * older + 0.14 * tail
            let t = (heldLevel == nil ? now : 0) - Double(index) * step
            let phase = 13.4 * t + 0.95 * sin(4.47 * t + 0.8) + 0.31 * sin(9.3 * t - 0.6)
            let twist = 9.2 * t + 0.84 * sin(5.94 * t) + 1.5
            let arc = power * ((4.2 + 5 * broad) * sin(phase) + 1.05 * sin(1.64 * phase + 1.9))
            let span = power * (2.35 + 4.9 * broad)
            if j.isMultiple(of: 2) { add(0, arc, radius, brightness(u) * (1 - active)) }
            let fill = j.isMultiple(of: 2) ? 1 : 0.65 * power
            let light = 1.6 * cos(twist) + 0.32 * sin(phase)
            for k in 0 ... 10 {
                let v = Double(k) / 10, w = 2 * v - 1
                let ripple = sin(phase + 3 * v)
                let bend = w * cos(twist) + 0.54 * (w * w - 0.42) * sin(twist + 0.45) + 0.19 * ripple
                let y = arc + span * bend
                let dy = abs(y) < 8 ? y : copysign(8 + 3.42 * tanh((abs(y) - 8) / 3.42), y)
                let dx = power * (w * 2.45 * sin(twist) + 0.96 * ripple)
                let front = 0.5 + 0.5 * cos(4.9 * v + light)
                let glint = front * front * front
                let strength = (0.125 + 0.82 * glint) * (0.65 + 0.35 * broad) * active * fill
                add(dx, dy, 0.382 + 0.159 * glint, strength)
            }
        }
        return dots
    }
}
