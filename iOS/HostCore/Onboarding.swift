import Foundation

/// The four stops of setup. Ready replaces the practice field on the last step.
enum OnboardingStep: Int, CaseIterable {
    case welcome, microphone, keyboard, practice

    enum Action {
        case prepare, later, request, settings, skipMicrophone, next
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
        case .keyboard: return [.settings, .later]
        case .practice: return [.later]
        }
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
    private var edit: (since: Date, at: Date, words: String)?

    init(focusedAt: Date) {
        self.focusedAt = focusedAt
    }

    mutating func edited(_ replacement: String, at now: Date) {
        edit = (edit?.at ?? focusedAt, now, replacement.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    func connected(_ presence: KeyboardPresence?, now: Date) -> Bool {
        guard let seen = presence?.seenAt else { return false }
        return seen >= focusedAt && seen <= now && now.timeIntervalSince(seen) <= 2 * DictationProtocol.keyboardPresenceInterval
    }

    func delivered(_ presence: KeyboardPresence?, _ dictation: DictationStatus?, now: Date) -> String? {
        guard connected(presence, now: now), let receipt = presence?.insertion,
              receipt.createdAt >= focusedAt, receipt.createdAt <= receipt.sentAt, receipt.isRecent(at: now),
              let edit, !edit.words.isEmpty, edit.since < receipt.sentAt, receipt.sentAt <= edit.at, edit.at <= now
        else { return nil }
        if let id = receipt.hostRequestID {
            guard let dictation, dictation.requestID == id, dictation.phase == .completed,
                  dictation.startedAt >= focusedAt else { return nil }
        }
        return edit.words
    }
}
