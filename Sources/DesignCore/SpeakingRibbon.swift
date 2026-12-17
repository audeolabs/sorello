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
    enum Response { case mac, phone }

    /// Extra drawing room at the capsule end. Resting dots leave it clear.
    static let overhang = 4.0
    private static let minimumPitch = 4.5
    private static let samplesPerGap = 6

    private static func smooth(_ value: Double) -> Double {
        let t = min(1, max(0, value))
        return t * t * (3 - 2 * t)
    }

    private static func brightness(_ u: Double) -> Double { 0.66 + 0.09 * smooth(u) }
    private static func tint(_ u: Double) -> Double { smooth((0.83 * u - 0.18) / 0.69) }

    /// Full-size circles at rest. The opening lands on the same centres used by the live ribbon.
    static func rest(in box: CGRect, mirrored: Bool = false) -> [DotWave.Dot] {
        let inset = 2.0 + overhang
        let trailing = 2 * DotWave.markRadius * (1 + DotWave.markGrowth) + DotWave.restRadius + 2
        let length = box.width - inset - trailing
        guard box.height >= 2 * DotWave.fullRadius, let gaps = Int(exactly: floor(length / minimumPitch)),
              gaps >= 2 else { return [] }
        return (0 ... gaps).map { i in
            let u = Double(i) / Double(gaps)
            let offset = inset + length * u
            return DotWave.Dot(x: mirrored ? box.maxX - offset : box.minX + offset, y: box.midY,
                               radius: DotWave.restRadius, brightness: brightness(u), tint: tint(u))
        }
    }

    private static let phoneFloor = DotWave.voice(0.42)
    private static let phoneFull = DotWave.voice(0.56)

    /// Walk back from the newest sound. A pause fades only sounds before it,
    /// so starting another word never brings an earlier fold back to life.
    private static func phoneActivity(_ levels: ArraySlice<Double>, step: Double) -> [Double] {
        var gap = 0.0, longest = 0.0
        return levels.map { level in
            gap = level <= phoneFloor ? gap + step : 0
            longest = max(longest, gap)
            let fade = smooth((longest - 0.12) / 0.38)
            return (1 - fade) * smooth((level - phoneFloor) / (phoneFull - phoneFloor))
        }
    }

    /// In screen points, y down. A held level draws the same still fold at any time (Reduce Motion).
    static func dots(_ response: Response, in box: CGRect, trace: DotWave.Trace, now: Double, heldLevel: Double? = nil,
                     mirrored: Bool = false) -> [DotWave.Dot] {
        let row = rest(in: box, mirrored: mirrored)
        guard let start = row.first, let end = row.last, now.isFinite else { return [] }
        let held = heldLevel.map(DotWave.voice)
        let floor = response == .phone ? phoneFloor : 0
        if let held, held <= floor { return row }
        // Resolve each gap into fine samples as the voice reaches it, without moving the resting centres.
        let count = (row.count - 1) * samplesPerGap
        let step = DotWave.span / Double(count)
        let lag = Int((0.094 / step).rounded())
        let levels = (0 ... count + 2 * lag).map { i in
            held ?? DotWave.voice(trace.level(age: Double(i) * step + DotWave.readDelay, now: now))
        }
        guard levels.contains(where: { $0 > floor }) else { return row }
        let activity = response == .phone ? phoneActivity(levels.prefix(count + 1), step: step) : nil
        var dots = [DotWave.Dot]()
        dots.reserveCapacity((count + 1) * 11)
        let scale = min(1.22, (box.height / 2 - 0.65) / 11.42)
        for j in 0 ... count {
            let u = Double(j) / Double(count), index = count - j
            let x = start.x + (end.x - start.x) * u
            let near = levels[index], older = levels[index + lag], tail = levels[index + 2 * lag]
            let active = activity?[index] ?? smooth((near + 0.74 * older + 0.6 * tail) / 0.43)
            let color = tint(u)
            // The outer quarters follow the capsule and the space around the indicator.
            // Both arcs bend the same way. Leave the twist in the middle untouched.
            let leading = 1 - smooth(4 * u)
            let trailing = 1 - smooth(4 * (1 - u))
            func add(_ dx: Double, _ dy: Double, _ radius: Double, _ opacity: Double) {
                guard opacity > 0.001 else { return }
                let y = dy * scale
                // Follow a shallow parabola on both sides of the middle line.
                let bow = y * y / 23
                let shift = dx * (1 - leading - trailing)
                    + active * (leading * (bow - overhang - 0.5) + trailing * (bow + 1))
                dots.append(DotWave.Dot(x: mirrored ? x - shift : x + shift, y: box.midY + y,
                                        radius: radius, brightness: opacity, tint: color))
            }
            guard active > 0 else {
                if j.isMultiple(of: samplesPerGap) { dots.append(row[j / samplesPerGap]) }
                continue
            }
            // The tips keep about half the depth of the fold. Taper their travel more sharply
            // so they still move without reaching the pill edge or the recording indicator.
            let taper = pow(sin(.pi * (0.025 + 0.95 * u)), 0.63)
            let travel = active * (0.16 + 0.84 * taper)
            let depth = active * (0.40 + 0.60 * taper)
            let broad = 0.54 * near + 0.32 * older + 0.14 * tail
            let t = (heldLevel == nil ? now : 0) - Double(index) * step
            let phase = 13.4 * t + 0.95 * sin(4.47 * t + 0.8) + 0.31 * sin(9.3 * t - 0.6)
            let twist = 9.2 * t + 0.84 * sin(5.94 * t) + 1.5
            let arc = travel * ((5.15 + 5 * broad) * sin(phase) + 1.05 * sin(1.64 * phase + 1.9))
            let span = depth * (3.6 + 4.55 * broad)
            if j.isMultiple(of: samplesPerGap) {
                add(0, arc, DotWave.restRadius, brightness(u) * (1 - active))
            }
            let fill = j.isMultiple(of: 2) ? 1 : 0.65 * depth
            let light = 1.6 * cos(twist) + 0.32 * sin(phase)
            for k in 0 ... 10 {
                let v = Double(k) / 10, w = 2 * v - 1
                let ripple = sin(phase + 3 * v)
                let bend = w * cos(twist) + 0.54 * (w * w - 0.42) * sin(twist + 0.45) + 0.19 * ripple
                let y = arc + span * bend
                // Near the height limit the rows crowd together. Reduce their additive light
                // in proportion to the compression to keep the highlight from turning solid.
                let compression = abs(y) > 8 ? tanh((abs(y) - 8) / 3.42) : 0
                let dy = abs(y) <= 8 ? y : copysign(8 + 3.42 * compression, y)
                let shade = 1 - 0.68 * compression * compression
                let dx = travel * (w * 2.45 * sin(twist) + 0.96 * ripple)
                let front = 0.5 + 0.5 * cos(4.9 * v + light)
                let glint = front * front * front
                let strength = (0.125 + 0.82 * glint) * (0.65 + 0.35 * broad) * active * fill
                add(dx, dy, 0.415 + 0.175 * glint, strength * shade)
            }
        }
        return dots
    }
}
