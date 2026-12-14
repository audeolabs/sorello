import Foundation

enum DictationProtocol {
    static let schema = 1
    static let heartbeatInterval: TimeInterval = 1          // host rewrites status at least this often while running a session
    static let livenessTimeout: TimeInterval = 3            // keyboard treats an older heartbeat as "host not running"
    static let clockSkewTolerance: TimeInterval = 2
    static let pendingRecordTTL: TimeInterval = 20          // admission window for a record intent (covers launch/bounce)
    static let startupTimeout: TimeInterval = 10            // admission -> first audio buffer, else failed(.startupTimeout)
    static let captureFreshness: TimeInterval = 1           // captureReady requires an input buffer this recent
    static let keyboardPresenceInterval: TimeInterval = 1   // keyboard rewrites presence this often while visible
    static let keyboardPresenceTimeout: TimeInterval = 15   // see "Keyboard presence"
    static let maxDictationDuration: TimeInterval = 300     // host auto-finishes a recording after this
    static let resultTTL: TimeInterval = 60                 // insertion window; expired results are deleted by either process
    static let addedWordTTL: TimeInterval = 60              // an unclaimed added-word.json is deleted by either process after this

    /// Whether a record stamped `timestamp` is still fresh: `-clockSkewTolerance <= age <= ttl`.
    /// A backward clock jump makes records stale rather than fresh.
    static func isFresh(_ timestamp: Date, ttl: TimeInterval, now: Date) -> Bool {
        let age = now.timeIntervalSince(timestamp)
        return age >= -clockSkewTolerance && age <= ttl
    }
}

/// The outcome of reading one shared record.
enum StoreRead<Value> {
    case value(Value)
    /// The file does not exist.
    case absent
    /// The record decodes, but its schema is unknown: the other process is a different version.
    case incompatible
    /// Corrupt, protected while the device is locked, or an I/O error. Treat as absent.
    case unreadable

    var value: Value? {
        if case .value(let value) = self { return value }
        return nil
    }

    var isIncompatible: Bool {
        if case .incompatible = self { return true }
        return false
    }
}

extension StoreRead: Equatable where Value: Equatable {}
extension StoreRead: Sendable where Value: Sendable {}

/// A shared JSON record whose `schema` field identifies its wire version, enabling single-pass decoding.
protocol SchemaVersionedRecord: Decodable {
    var schema: Int { get }
}

struct KeyboardIntent: Codable, Equatable, Sendable, SchemaVersionedRecord {
    /// `stopNote` stops the host's voice note (ARCHITECTURE.md, "Voice notes").
    enum Action: String, Codable, Sendable { case record, finish, cancel, stopNote }
    var schema: Int = DictationProtocol.schema
    var requestID: UUID
    var action: Action
    var keyboardInstanceID: UUID   // the UIInputViewController instance that wrote this action
    var issuedAt: Date
}

struct KeyboardPresence: Codable, Equatable, Sendable, SchemaVersionedRecord {
    var schema: Int = DictationProtocol.schema
    var keyboardInstanceID: UUID
    var seenAt: Date
    var insertion: KeyboardInsertion?
}

/// Content-free evidence of an automatic proxy call. Only used by the practice field.
struct KeyboardInsertion: Codable, Equatable, Sendable {
    static let lifetime: TimeInterval = 2
    var hostRequestID: UUID?  // nil for in-keyboard dictation
    var createdAt: Date
    var sentAt: Date

    func isRecent(at now: Date) -> Bool {
        (0...Self.lifetime).contains(now.timeIntervalSince(sentAt))
    }
}

struct HostStatus: Codable, Equatable, Sendable, SchemaVersionedRecord {
    enum Session: String, Codable, Sendable { case inactive, starting, active }
    enum Model: String, Codable, Sendable { case unavailable, notPrepared, preparing, ready, failed }
    var schema: Int = DictationProtocol.schema
    var hostRunID: UUID            // new for every host process launch
    var sessionID: UUID?
    var session: Session
    var captureReady: Bool         // engine running and an input buffer within captureFreshness
    var heartbeatAt: Date
    var sessionExpiresAt: Date?    // idle expiry; nil while a dictation is in progress
    var model: Model
    var dictation: DictationStatus?
    var level: Float = 0           // 0...1, meaningful only while recording
    var error: HostErrorCode?      // content-free, most recent session-level error
    var voiceNote: VoiceNoteStatus?  // the voice note preparing, recording or saving; absent when none
    var addedWord: AddedWordStatus?  // the last added word's outcome, for addedWordTTL; absent when none
}

/// What the keyboard's bar and the Live Activity need of the host's voice note: phases, dates and a flag, never
/// its text or which note it is (ARCHITECTURE.md, "Voice notes").
struct VoiceNoteStatus: Codable, Equatable, Sendable {
    enum Phase: String, Codable, Sendable { case preparing, recording, saving }
    var phase: Phase
    var startedAt: Date            // when the note started (its start, not its first audio)
    var endsAt: Date?              // when the cap ends it, on battery; nil with power connected
    var onPower: Bool              // power is connected
}

struct DictationStatus: Codable, Equatable, Sendable {
    enum Phase: String, Codable, Sendable {
        case starting, recording, transcribing, completed, failed, cancelled

        var isTerminal: Bool { self == .completed || self == .failed || self == .cancelled }
    }
    var requestID: UUID
    var hostRunID: UUID            // the run that admitted this request
    var phase: Phase
    var error: HostErrorCode?      // set when phase == .failed (or .cancelled by the host)
    var startedAt: Date
    var updatedAt: Date
}

enum HostErrorCode: String, Codable, Sendable {
    case microphonePermissionDenied, audioSessionFailed, startupTimeout, interrupted, deviceLocked,
         keyboardDismissed, sessionInactive, modelUnavailable, modelFailed, transcriptionFailed,
         backgroundTimeExpired, notRecording, tooLong, superseded,
         /// A `record` refused while a voice note prepares or records.
         noteRecording
}

struct DictationResult: Codable, Equatable, Sendable, SchemaVersionedRecord {
    var schema: Int = DictationProtocol.schema
    var requestID: UUID
    var hostRunID: UUID
    var text: String               // already post-processed by the text rules (DictationRules)
    var pressEnter: Bool
    var createdAt: Date
}

/// A word the user tapped "Add to dictionary" for (ARCHITECTURE.md, "Dictation corrections"), on its way to the app
/// in `added-word.json`. The app claims and deletes it at once; either process deletes it after `addedWordTTL`.
struct AddedWord: Codable, Equatable, Sendable, SchemaVersionedRecord {
    var schema: Int = DictationProtocol.schema
    var id: UUID                   // this tap's; the host's outcome names it
    var requestID: UUID            // the dictation the word corrects
    var word: String               // the word or phrase to add, as the offer showed it
    var replacedStart: Int         // the dictation's words it replaces: whitespace-split indices of
    var replacedEnd: Int           //   DictationResult.text, half open (DictionaryKit `CorrectionOffer.replacedWords`)
    var issuedAt: Date
}

/// The app's outcome for the last added word, kept in the status until `addedWordTTL` after `decidedAt`. It names
/// no word: the keyboard still has the word it sent.
struct AddedWordStatus: Codable, Equatable, Sendable {
    enum Outcome: String, Codable, Sendable { case added, alreadyInDictionary, notHeard, notAdded }
    var id: UUID                   // the AddedWord's
    var outcome: Outcome
    var strength: Float?           // the strength saved, with .added only
    var decidedAt: Date
}
