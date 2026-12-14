import Foundation

/// The four stops of setup. Ready replaces the practice field on the last step.
enum OnboardingStep: Int, CaseIterable {
    case welcome, microphone, keyboard, practice

    enum Action {
        case prepare, later, request, settings, skipMicrophone, next, tryNow
    }

    static func afterWelcome(permission: CapturePermission) -> Self {
        permission == .granted ? .keyboard : .microphone
    }

    func actions(permission: CapturePermission) -> [Action] {
        switch self {
        case .welcome: return [.prepare, .later]
        case .microphone:
            switch permission {
            case .undetermined: return [.request]
            case .denied: return [.settings, .skipMicrophone]
            case .granted: return [.next]
            }
        case .keyboard: return [.settings, .tryNow, .later]
        case .practice: return [.later]
        }
    }

    func back(fromPractice: Bool) -> Self {
        fromPractice ? .practice : Self(rawValue: rawValue - 1) ?? .welcome
    }

    func returnFromSettings(permission: CapturePermission) -> Self {
        switch self {
        case .keyboard: return .practice
        case .microphone where permission == .granted: return .keyboard
        default: return self
        }
    }
}

/// One uninterrupted focus of the practice field. The proxy call and the presence write travel independently.
/// Only the first edit after that call is eligible. The field supplies the replacement, never the whole draft.
struct OnboardingTrial {
    let focusedAt: Date
    private var edits: [(at: Date, words: String)] = []
    private var consumedThrough: Date?

    init(focusedAt: Date) {
        self.focusedAt = focusedAt
    }

    /// Include a retry that failed at admission, even if its first published state is terminal.
    func includes(_ request: DictationStatus, bounceShown: Bool) -> Bool {
        !bounceShown && request.startedAt >= focusedAt
    }

    mutating func edited(_ replacement: String, at now: Date) {
        edits.append((now, replacement.trimmingCharacters(in: .whitespacesAndNewlines)))
    }

    func connected(_ presence: KeyboardPresence?, now: Date) -> Bool {
        guard let seen = presence?.seenAt else { return false }
        return seen >= focusedAt && seen <= now && now.timeIntervalSince(seen) <= 2 * DictationProtocol.keyboardPresenceInterval
    }

    mutating func delivered(_ presence: KeyboardPresence?, _ dictation: DictationStatus?, now: Date) -> String? {
        edits.removeAll { now.timeIntervalSince($0.at) > KeyboardInsertion.lifetime }
        guard connected(presence, now: now), let receipt = presence?.insertion,
              receipt.createdAt >= focusedAt, receipt.createdAt <= receipt.sentAt, receipt.isRecent(at: now),
              receipt.sentAt > (consumedThrough ?? focusedAt),
              let edit = edits.first(where: { $0.at >= receipt.sentAt }), edit.at <= now, !edit.words.isEmpty
        else { return nil }
        if let id = receipt.hostRequestID {
            guard let dictation, dictation.requestID == id, dictation.phase == .completed,
                  dictation.startedAt >= focusedAt else { return nil }
        }
        consumedThrough = edit.at
        return edit.words
    }
}
