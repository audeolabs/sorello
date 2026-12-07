import Foundation

/// Where the dictation bar's controls are, in the bar's coordinates (ARCHITECTURE.md, "Reach and touch regions",
/// The bar outside its controls): each control's frame as last laid out, plus, for `linger` seconds after a
/// control moved or went, the frame it left. Reported frames are the destination layout, while the bar animates its
/// controls there, so a control still visible where it was stays the bar's. When a recording ends, the island's
/// former area takes no tap for `stopGuard`: Cancel slides into it with the contracting island, and a quick second
/// tap on Stop must neither cancel nor type. Pure.
struct BarControlRegions: Equatable, Sendable {
    /// Longer than the bar's animations: its chips over 0.2 s, the Start capsule with a spring.
    static let linger: TimeInterval = 0.6

    /// Identifies one view instance reporting a control's frame, so an outgoing view's late disappearance during a
    /// transition never clears the incoming view's frame.
    struct Owner: Hashable, Sendable {
        var rawValue: UUID

        init(_ rawValue: UUID = UUID()) { self.rawValue = rawValue }

        static let `default` = Owner(UUID(uuidString: "00000000-0000-0000-0000-000000000000")!)
    }

    private struct Entry: Equatable, Sendable {
        var owner: Owner
        var rect: KeyRect
    }

    private struct LeftKey: Hashable, Sendable {
        var id: String
        var owner: Owner
    }

    private struct Left: Equatable, Sendable {
        var rect: KeyRect
        var until: TimeInterval
    }

    /// Active instances per control id, in registration order; the newest instance defines `frame(of:)`.
    private var active: [String: [Entry]] = [:]
    /// Last departed frame per control instance, kept for `linger` seconds and pruned as newer departures arrive.
    private var left: [LeftKey: Left] = [:]
    /// How long after a recording ends Stop's former area takes no tap and Cancel ignores taps: a double tap's second
    /// tap, or one the user thinks did not register, and longer than Cancel's slide beside the wait's pill.
    static let stopGuard: TimeInterval = 0.45
    /// The island's former area while the guard holds: Stop's tap area as it was, widened to the island's frame.
    private var guarded: Left?
    /// When the guard after the last recording's end ends.
    private var guardUntil = -TimeInterval.infinity

    /// The control `id`'s instance `owner` is now at `rect`, or gone (nil).
    mutating func set(_ id: String, _ rect: KeyRect?, owner: Owner = .default, now: TimeInterval) {
        let key = LeftKey(id: id, owner: owner)
        if let rect {
            var entries = active[id] ?? []
            if let index = entries.firstIndex(where: { $0.owner == owner }) {
                let old = entries[index].rect
                guard old != rect else { return }
                recordLeft(old, for: key, now: now)
                entries[index].rect = rect
                active[id] = entries
            } else {
                if left[key]?.rect == rect {
                    left.removeValue(forKey: key)
                }
                entries.append(Entry(owner: owner, rect: rect))
                active[id] = entries
            }
            return
        }
        guard var entries = active[id], let index = entries.firstIndex(where: { $0.owner == owner }) else { return }
        let removed = entries.remove(at: index)
        if entries.isEmpty {
            active.removeValue(forKey: id)
            recordLeft(removed.rect, for: key, now: now)
        } else {
            active[id] = entries
            if entries.last?.rect != removed.rect {
                recordLeft(removed.rect, for: key, now: now)
            }
        }
    }

    private mutating func recordLeft(_ rect: KeyRect, for key: LeftKey, now: TimeInterval) {
        left = left.filter { $0.value.until > now }
        left[key] = Left(rect: rect, until: now + Self.linger)
    }

    /// The recording ended: Stop was tapped (called with the tap, before the bar moves), or the host ended it (called
    /// as the bar learns of it, when the island may already report the wait's frame). For `stopGuard` the island's
    /// former area (its frame as Stop, with its reach into the top row, and any frame it just left, widened to the
    /// island's frame) takes no tap, and Cancel ignores taps. Ending again while guarded only adds to the area.
    mutating func captureEnded(now: TimeInterval) {
        guardUntil = now + Self.stopGuard
        let activeStarts = active["start"]?.map(\.rect) ?? []
        let leftStarts = left.compactMap { $0.key.id == "start" && $0.value.until > now ? $0.value.rect : nil }
        let frames = activeStarts + leftStarts + (stopGuard(now: now).map { [$0] } ?? [])
        guarded = frames.reduce(nil as KeyRect?) { union, frame in
            let inset = KeyboardMetrics.startHitInset
            let widened = KeyRect(x: frame.x - inset, y: frame.y, width: frame.width + 2 * inset, height: frame.height)
            guard let union else { return widened }
            let minX = min(union.x, widened.x), minY = min(union.y, widened.y)
            return KeyRect(x: minX, y: minY, width: max(union.maxX, widened.maxX) - minX,
                           height: max(union.maxY, widened.maxY) - minY)
        }.map { Left(rect: $0, until: guardUntil) }
    }

    /// The island's former area while the guard holds, in the bar's coordinates; nil otherwise.
    func stopGuard(now: TimeInterval) -> KeyRect? {
        guarded.flatMap { $0.until > now ? $0.rect : nil }
    }

    /// Whether Cancel acts on a tap now: not within `stopGuard` of a recording's end.
    func acceptsCancel(now: TimeInterval) -> Bool { now >= guardUntil }

    /// The control `id`'s frame now, without any it left.
    func frame(of id: String) -> KeyRect? { active[id]?.last?.rect }

    /// Every control's frame now, the frames controls left less than `linger` ago, and Stop's guarded area.
    func rects(now: TimeInterval) -> [KeyRect] {
        active.values.flatMap { $0.map(\.rect) } + left.values.filter { $0.until > now }.map(\.rect)
            + (stopGuard(now: now).map { [$0] } ?? [])
    }
}
