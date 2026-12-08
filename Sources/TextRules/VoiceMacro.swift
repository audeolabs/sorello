import Foundation

/// A spoken phrase that pastes saved text instead of itself. Saying exactly the command, and nothing else, inserts
/// `text` as it was saved: no spoken numbers, delimiters, fitting or prompt tag touch it.
public struct VoiceMacro: Identifiable, Codable, Hashable, Sendable {
    /// Stays the same when the macro is edited, so a list can follow it.
    public var id: UUID
    /// What the user says. Matched ignoring case, punctuation and the space around it (`matchKey`).
    public var command: String
    /// What is pasted. May be empty: the command then inserts nothing, which is a deliberate result.
    public var text: String

    public init(id: UUID = UUID(), command: String, text: String) {
        self.id = id
        self.command = command
        self.text = text
    }

    /// The form of `command` that a transcript is compared in. Two macros with the same key would be the same
    /// spoken command, and a macro whose key is empty could never be said.
    public var matchKey: String { Self.matchKey(for: command) }

    /// Lowercased, with punctuation removed and the ends trimmed, so "Blue bird." and "blue, bird" are the same
    /// phrase. Inner spacing is kept as written: the recognizer writes one space between words.
    public static func matchKey(for phrase: String) -> String {
        // One pass over the lowercased scalars, writing UTF-8: punctuation is dropped as it is read, white space is
        // written only after something else, and the key ends after the last scalar that is neither.
        let lowered = phrase.lowercased()
        var key: [UInt8] = []
        key.reserveCapacity(lowered.utf8.count)
        var end = 0
        for scalar in lowered.unicodeScalars {
            switch kind(of: scalar) {
            case .punctuation:
                continue
            case .whiteSpace:
                if end > 0 { append(scalar, to: &key) }
            case .other:
                append(scalar, to: &key)
                end = key.count
            }
        }
        return String(decoding: key[..<end], as: UTF8.self)
    }

    private static func append(_ scalar: Unicode.Scalar, to bytes: inout [UInt8]) {
        if scalar.isASCII {
            bytes.append(UInt8(scalar.value))
        } else {
            UTF8.encode(scalar) { bytes.append($0) }
        }
    }

    private enum Kind { case punctuation, whiteSpace, other }

    /// What `CharacterSet.punctuationCharacters` and `.whitespacesAndNewlines` say of a scalar, read once for ASCII.
    private static func kind(of scalar: Unicode.Scalar) -> Kind {
        scalar.isASCII ? asciiKinds[Int(scalar.value)] : setKind(of: scalar)
    }

    private static let asciiKinds: [Kind] = (0..<128).map { setKind(of: Unicode.Scalar(UInt8($0))) }

    private static func setKind(of scalar: Unicode.Scalar) -> Kind {
        if CharacterSet.punctuationCharacters.contains(scalar) { return .punctuation }
        return CharacterSet.whitespacesAndNewlines.contains(scalar) ? .whiteSpace : .other
    }
}
