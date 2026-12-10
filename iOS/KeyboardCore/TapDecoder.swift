import Foundation

/// Which key a soft tap types (ARCHITECTURE.md, "Soft key edges"): the key nearest the touch-down point,
/// unless the tap is outside that key's centre box and a letter or the space bar is likelier by the
/// rule's margin under the prior and the touch model. Pure, Float64. Reference: localflow-swipe
/// `tap/decide.py` (rule "strict") and `tap/touch.py`.
///
/// - Lengths of the touch model are in letter pitches: the distance between neighbouring top-row
///   letter centres (`KeyboardLayout.letterPitch`).
/// - Only letters and the space bar are ever chosen; if the nearest key is anything else, it types.
/// - Ties go to the earlier key in layout order, as `argmax` does.
struct TapDecoder: Equatable, Sendable {
    /// Where a finger lands when it aims at a key: the key's centre (for the space bar, uniform along the
    /// middle `spaceSpread` of its width) plus (0, `offsetY`), plus noise: with weight 1 − `tailWeight` a
    /// Gaussian with sd (`sigma`, `sigma` × `ratio`), with `tailWeight` the same scaled by `tailScale`.
    struct TouchModel: Equatable, Sendable {
        var sigma = 0.25
        var ratio = 1.0
        var offsetY = 0.1
        var tailWeight = 0.05
        var tailScale = 2.0
        var spaceSpread = 0.6

        static let standard = TouchModel()
    }

    /// `centre`: the centre box as a fraction of the key's width and height. `margin`: the posterior
    /// odds an override needs. `maxSurprise`: no override when the recent surprise (bits) exceeds it;
    /// nil turns the gate off.
    struct Rule: Equatable, Sendable {
        var centre: Double
        var margin: Double
        var maxSurprise: Double?
    }

    /// The keyboard's tighter rule (ARCHITECTURE.md, "Soft key edges", Predictive keypress), on top of `rule`:
    /// - the centre box is centred where a finger aiming at the key lands (its centre plus (0, `offsetY`)), kept
    ///   inside the key's frame;
    /// - only a physically plausible key may replace the nearest: a letter whose centre is within `reach` letter
    ///   pitches of the nearest key's, or the space bar for a letter right above it;
    /// - the best must also beat the runner-up (the best of the other plausible keys and the nearest) by
    ///   `runnerUp`:1, so a tap between two rivals types its nearest key.
    struct Predictive: Equatable, Sendable {
        var reach = 1.65
        var runnerUp = 2.0
        var aimed = true

        static let standard = Predictive()
    }

    var touch: TouchModel
    var rule: Rule
    /// Nil: the reference's rule alone, as `TapFixtures` pins it.
    var predictive: Predictive?

    init(touch: TouchModel, rule: Rule, predictive: Predictive? = nil) {
        self.touch = touch
        self.rule = rule
        self.predictive = predictive
    }

    /// The prior's columns: a–z, then the space bar (`TapPrior.output`).
    static let outputCount = 27

    /// The OUTPUT column of a key's action, or nil for keys a prior never chooses.
    static func outputIndex(of action: KeyAction) -> Int? {
        action == .space ? 26 : action.letterIndex
    }

    /// The log density (per square point) of a tap at (x, y) under each key, in `keys` order; −∞ for keys
    /// other than letters and space. Empty without a letter pitch.
    func logLikelihoods(x: Double, y: Double, keys: [PlacedKey], pitch: Double? = nil) -> [Double] {
        guard let pitch = pitch ?? KeyboardLayout.letterPitch(in: keys) else { return [] }
        let sx = touch.sigma * pitch, sy = touch.sigma * touch.ratio * pitch
        let hasTail = touch.tailWeight > 0
        let logMainWeight = hasTail ? log1p(-touch.tailWeight) : 0
        let logTailWeight = hasTail ? log(touch.tailWeight) : 0
        return keys.map { key in
            guard Self.outputIndex(of: key.action) != nil else { return -.infinity }
            let half = key.action == .space ? touch.spaceSpread * key.frame.width / 2 : 0
            let dx0 = x - (key.frame.midX - half), dx1 = x - (key.frame.midX + half)
            let dy = y - (key.frame.midY + touch.offsetY * pitch)
            let main = Self.component(dx0: dx0, dx1: dx1, dy: dy, sx: sx, sy: sy)
            guard hasTail else { return main }
            let tail = Self.component(dx0: dx0, dx1: dx1, dy: dy, sx: sx * touch.tailScale, sy: sy * touch.tailScale)
            return Self.logAddExp(main + logMainWeight, tail + logTailWeight)
        }
    }

    /// Whether (x, y) lies inside `frame`'s centre box, where the nearest key always types without consulting
    /// the prior or touch likelihoods.
    func isInCentreBox(x: Double, y: Double, frame: KeyRect) -> Bool {
        let halfWidth = frame.width * rule.centre / 2, halfHeight = frame.height * rule.centre / 2
        return abs(x - frame.midX) <= halfWidth && abs(y - frame.midY) <= halfHeight
    }

    /// `isInCentreBox` for `Predictive`: the same box centred at the aim point (the centre plus (0, `offsetY` × `pitch`)),
    /// moved back inside `frame` where it would stick out.
    func isInAimedBox(x: Double, y: Double, frame: KeyRect, pitch: Double) -> Bool {
        let halfWidth = frame.width * rule.centre / 2, halfHeight = frame.height * rule.centre / 2
        let aimed = frame.midY + touch.offsetY * pitch
        let centreY = min(max(aimed, frame.y + halfHeight), frame.y + frame.height - halfHeight)
        return abs(x - frame.midX) <= halfWidth && abs(y - centreY) <= halfHeight
    }

    /// Whether `Predictive` lets `candidate` replace `nearest`: a letter within `reach` pitches centre to centre, or the
    /// space bar right below a letter (overlapping it across, its top within half a pitch of the letter's bottom).
    static func isPlausible(_ candidate: PlacedKey, for nearest: PlacedKey, pitch: Double, reach: Double) -> Bool {
        if candidate.action == .space {
            guard nearest.action.letterIndex != nil else { return false }
            let a = nearest.frame, b = candidate.frame
            let overlaps = min(a.x + a.width, b.x + b.width) > max(a.x, b.x)
            return overlaps && b.y >= a.y + a.height - 0.5 * pitch && b.y <= a.y + a.height + 0.5 * pitch
        }
        guard candidate.action.letterIndex != nil else { return false }
        let dx = candidate.frame.midX - nearest.frame.midX, dy = candidate.frame.midY - nearest.frame.midY
        return (dx * dx + dy * dy).squareRoot() <= reach * pitch
    }

    /// The key a tap whose touch-down point is (x, y) types: `logPrior` over the OUTPUT columns
    /// (`outputCount` values) and `surprise` in bits (`TapPrior`). Nil only without keys; the nearest key
    /// when the prior has the wrong size or the keys have no letter pitch.
    func decide(x: Double, y: Double, keys: [PlacedKey], logPrior: [Double], surprise: Double) -> KeyAction? {
        decide(x: x, y: y, keys: keys, logPrior: { logPrior }, surprise: { surprise })
    }

    /// Lazy form of `decide(x:y:keys:logPrior:surprise:)`: checks the O(1) centre-box guard before invoking
    /// `logPrior` or computing touch likelihoods, and invokes `surprise` only if another key beats the nearest
    /// key by at least `log(rule.margin)` and `rule.maxSurprise` is set.
    func decide(x: Double, y: Double, keys: [PlacedKey], pitch: Double? = nil,
                logPrior: () -> [Double]?, surprise: () -> Double) -> KeyAction? {
        guard let near = KeyboardLayout.nearestKey(toX: x, y: y, in: keys) else { return nil }
        return decide(near: near, x: x, y: y, keys: keys, pitch: pitch, logPrior: logPrior, surprise: surprise)
    }

    private func decide(near: Int, x: Double, y: Double, keys: [PlacedKey], pitch: Double?,
                        logPrior: () -> [Double]?, surprise: () -> Double) -> KeyAction {
        let nearest = keys[near]
        guard Self.outputIndex(of: nearest.action) != nil else { return nearest.action }
        if let predictive {
            return decidePredictive(predictive, near: near, x: x, y: y, keys: keys, pitch: pitch, logPrior: logPrior,
                                    surprise: surprise)
        }
        if isInCentreBox(x: x, y: y, frame: nearest.frame) { return nearest.action }
        guard let prior = logPrior(), prior.count == Self.outputCount else { return nearest.action }
        let likelihoods = logLikelihoods(x: x, y: y, keys: keys, pitch: pitch)
        guard likelihoods.count == keys.count else { return nearest.action }
        // The first of equal maxima, as numpy's argmax.
        var best = 0
        var bestScore = -Double.infinity
        var nearScore = -Double.infinity
        for index in keys.indices {
            let score = Self.outputIndex(of: keys[index].action).map { likelihoods[index] + prior[$0] } ?? -.infinity
            if index == near { nearScore = score }
            if index == 0 || score > bestScore {
                best = index
                bestScore = score
            }
        }
        guard best != near, bestScore - nearScore >= log(rule.margin) else { return nearest.action }
        if let maxSurprise = rule.maxSurprise, !(surprise() <= maxSurprise) { return nearest.action }
        return keys[best].action
    }

    /// `decide` under `Predictive`: the aimed box, plausible keys only, and the runner-up's margin.
    private func decidePredictive(_ predictive: Predictive, near: Int, x: Double, y: Double, keys: [PlacedKey], pitch: Double?,
                                  logPrior: () -> [Double]?, surprise: () -> Double) -> KeyAction {
        let nearest = keys[near]
        guard let pitch = pitch ?? KeyboardLayout.letterPitch(in: keys) else { return nearest.action }
        if predictive.aimed ? isInAimedBox(x: x, y: y, frame: nearest.frame, pitch: pitch)
            : isInCentreBox(x: x, y: y, frame: nearest.frame) { return nearest.action }
        guard let prior = logPrior(), prior.count == Self.outputCount else { return nearest.action }
        let likelihoods = logLikelihoods(x: x, y: y, keys: keys, pitch: pitch)
        guard likelihoods.count == keys.count else { return nearest.action }
        // The plausible keys, the nearest included, scored; the best is the first of equal maxima, as `decide`'s.
        var scores = [Double](repeating: -.infinity, count: keys.count)
        for index in keys.indices where index == near
            || Self.isPlausible(keys[index], for: nearest, pitch: pitch, reach: predictive.reach) {
            guard let column = Self.outputIndex(of: keys[index].action) else { continue }
            scores[index] = likelihoods[index] + prior[column]
        }
        var best = near
        for index in keys.indices where scores[index] > scores[best] || (scores[index] == scores[best] && index < best) {
            best = index
        }
        guard best != near, scores[best] - scores[near] >= log(rule.margin) else { return nearest.action }
        // The runner-up: the best of the others, the nearest key included.
        var runnerUp = near
        for index in keys.indices where index != best && scores[index] > scores[runnerUp] { runnerUp = index }
        guard scores[best] - scores[runnerUp] >= log(predictive.runnerUp) else { return nearest.action }
        if let maxSurprise = rule.maxSurprise, !(surprise() <= maxSurprise) { return nearest.action }
        return keys[best].action
    }


    /// What a letter tap recorded as `recorded` (its nearest key at touch-down) types now: `decide`'s letter
    /// or space, but `recorded` itself whenever the keys have changed under the point since (a resize: the
    /// point's nearest key is no longer `recorded`) or `decide` would give anything else.
    func resolve(_ recorded: KeyAction, x: Double, y: Double, keys: [PlacedKey], logPrior: [Double], surprise: Double)
        -> KeyAction {
        resolve(recorded, x: x, y: y, keys: keys, logPrior: { logPrior }, surprise: { surprise })
    }

    /// Lazy form of `resolve(_:x:y:keys:logPrior:surprise:)`, sharing one nearest-key lookup and short-circuiting
    /// centre-box taps and surprise evaluation.
    func resolve(_ recorded: KeyAction, x: Double, y: Double, keys: [PlacedKey], pitch: Double? = nil,
                 logPrior: () -> [Double]?, surprise: () -> Double) -> KeyAction {
        guard let near = KeyboardLayout.nearestKey(toX: x, y: y, in: keys), keys[near].action == recorded else { return recorded }
        let action = decide(near: near, x: x, y: y, keys: keys, pitch: pitch, logPrior: logPrior, surprise: surprise)
        return Self.outputIndex(of: action) != nil ? action : recorded
    }

    // MARK: Densities

    /// The log density of one Gaussian component around a target segment from a to b, given dx0 = x − a
    /// and dx1 = x − b (a point when they are equal): (Φ((x − a) / s) − Φ((x − b) / s)) / (b − a) across.
    private static func component(dx0: Double, dx1: Double, dy: Double, sx: Double, sy: Double) -> Double {
        let root2Pi = (2 * Double.pi).squareRoot()
        let logY = -0.5 * (dy / sy) * (dy / sy) - log(sy * root2Pi)
        if dx0 == dx1 { return logY + (-0.5 * (dx0 / sx) * (dx0 / sx) - log(sx * root2Pi)) }
        let length = dx0 - dx1
        let logSegment: Double
        if dx1 > 0 {
            // Far beyond the segment's upper end both terms vanish; mirrored for stability.
            let upper = logNdtr(-dx1 / sx), lower = logNdtr(-dx0 / sx)
            logSegment = upper + log1p(-exp(min(lower - upper, 0))) - log(length)
        } else {
            let upper = logNdtr(dx0 / sx), lower = logNdtr(dx1 / sx)
            logSegment = upper + log1p(-exp(min(lower - upper, 0))) - log(length)
        }
        return logY + logSegment
    }

    /// log Φ(z), finite for every finite z, as scipy's `log_ndtr`: log1p(−erfc(z/√2)/2) from −1 up, the
    /// log of erfc below, and the asymptotic series where erfc would underflow.
    static func logNdtr(_ z: Double) -> Double {
        let t = z / 2.0.squareRoot()
        if z >= -1 { return log1p(-erfc(t) / 2) }
        if z > -36 { return log(erfc(-t) / 2) }
        // log Φ(z) = −z²/2 − log(−z) − log √(2π) + log(1 − 1/z² + 3/z⁴ − 15/z⁶ + …).
        let z2 = z * z
        var sum = 1.0, term = 1.0
        for k in 1 ... 12 {
            term *= -Double(2 * k - 1) / z2
            sum += term
            if abs(term) < 1e-17 { break }
        }
        return -z2 / 2 - log(-z) - 0.5 * log(2 * Double.pi) + log(sum)
    }

    /// numpy's `logaddexp`.
    static func logAddExp(_ a: Double, _ b: Double) -> Double {
        if a == b { return a + log(2.0) }
        let d = a - b
        if d > 0 { return a + log1p(exp(-d)) }
        if d <= 0 { return b + log1p(exp(d)) }
        return a + b
    }
}

extension TapDecoder.TouchModel {
    init(_ manifest: SoftKeyEdgesManifest.Touch) {
        self.init(sigma: manifest.sigma, ratio: manifest.ratio, offsetY: manifest.offsetY, tailWeight: manifest.tailWeight,
                  tailScale: manifest.tailScale, spaceSpread: manifest.spaceSpread)
    }
}

extension TapDecoder.Rule {
    /// The bundle's rule, with the surprise gate on.
    init(_ manifest: SoftKeyEdgesManifest.Rule) {
        self.init(centre: manifest.centre, margin: manifest.margin, maxSurprise: manifest.maxSurprise)
    }
}
