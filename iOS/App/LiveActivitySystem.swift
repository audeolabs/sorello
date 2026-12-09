import ActivityKit
import Foundation

/// ActivityKit's calls for `QueuedActivityBackend` (HostCore), which decides when each is made, for
/// `SessionActivityDriver`, which makes every decision (ARCHITECTURE.md, "Live Activity"). Updates carry no alert, so
/// they never sound or wake the screen, but the one the driver asks for (ARCHITECTURE.md, "Live Activity", Alert).
@MainActor
final class LiveActivitySystem: SessionActivitySystem {
    private let authorizationInfo = ActivityAuthorizationInfo()
    private var cachedActivitiesEnabled: Bool
    private var enablementTask: Task<Void, Never>?
    var onEnablementChanged: (@MainActor () -> Void)?

    /// Cached from `ActivityAuthorizationInfo` and updated asynchronously via `activityEnablementUpdates`, avoiding
    /// repeated synchronous ActivityKit XPC queries when Live Activities are disabled.
    var areActivitiesEnabled: Bool { cachedActivitiesEnabled }

    init() {
        cachedActivitiesEnabled = authorizationInfo.areActivitiesEnabled
        let updates = authorizationInfo.activityEnablementUpdates
        enablementTask = Task { @MainActor [weak self] in
            for await enabled in updates {
                guard let self else { return }
                guard self.cachedActivitiesEnabled != enabled else { continue }
                self.cachedActivitiesEnabled = enabled
                self.onEnablementChanged?()
            }
        }
    }

    deinit {
        enablementTask?.cancel()
    }

    func refreshEnablement() {
        let enabled = authorizationInfo.areActivitiesEnabled
        guard cachedActivitiesEnabled != enabled else { return }
        cachedActivitiesEnabled = enabled
        onEnablementChanged?()
    }

    func activities() -> [Activity<SessionActivityAttributes>] {
        Activity<SessionActivityAttributes>.activities
    }

    func request(_ content: SessionActivityContent) throws -> Activity<SessionActivityAttributes> {
        try Activity.request(attributes: SessionActivityAttributes(), content: Self.content(content))
    }

    func update(_ activity: Activity<SessionActivityAttributes>, _ content: SessionActivityContent,
                alert: SessionActivityAlert?) async {
        let configuration = alert.map {
            AlertConfiguration(title: "\($0.title)", body: "\($0.body)", sound: .default)
        }
        await activity.update(Self.content(content), alertConfiguration: configuration)
    }

    func end(_ activity: Activity<SessionActivityAttributes>) async {
        await activity.end(nil, dismissalPolicy: .immediate)
    }

    func removal(of activity: Activity<SessionActivityAttributes>) async -> Bool {
        for await state in activity.activityStateUpdates where state == .ended || state == .dismissed { return true }
        return false
    }

    private static func content(_ content: SessionActivityContent) -> ActivityContent<SessionActivityState> {
        ActivityContent(state: content.state, staleDate: content.staleDate)
    }
}
