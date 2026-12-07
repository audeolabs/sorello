import CryptoKit
import Foundation

/// What a record is. Part of the stored format (ARCHITECTURE.md, "Notes", Sealing).
enum NoteRecordKind: UInt8 {
    case body = 1
    case runStart = 2
    case segment = 3
    case recoveryWrap = 4
}

/// What a record is bound to: the note, the kind, the run (none for a body) and the sequence number. It is never
/// stored in the record; the reader takes it from where the record lies, so a record opens only where it was put.
struct NoteRecordIdentity: Equatable {
    var noteID: UUID
    var kind: NoteRecordKind
    var runID: UUID?
    var sequence: UInt32

    static func body(_ noteID: UUID) -> NoteRecordIdentity {
        NoteRecordIdentity(noteID: noteID, kind: .body, runID: nil, sequence: 0)
    }

    static func runStart(_ noteID: UUID, run runID: UUID) -> NoteRecordIdentity {
        NoteRecordIdentity(noteID: noteID, kind: .runStart, runID: runID, sequence: 0)
    }

    static func segment(_ noteID: UUID, run runID: UUID, sequence: UInt32) -> NoteRecordIdentity {
        NoteRecordIdentity(noteID: noteID, kind: .segment, runID: runID, sequence: sequence)
    }

    static let recoveryWrap = NoteRecordIdentity(noteID: NoteSealing.zeroID, kind: .recoveryWrap, runID: nil, sequence: 0)
}

/// Sealing and opening records (ARCHITECTURE.md, "Notes", Sealing): a header (magic, version, kind), key material
/// and a ChaChaPoly box whose associated data binds the record's identity. Bodies and runs are sealed to the
/// vault's public key through HPKE; only the private key opens them.
enum NoteSealing {
    /// Part of the stored format, as every constant here.
    static let magic = Data("SRNT".utf8)
    static let version: UInt8 = 1
    static let ciphersuite = HPKE.Ciphersuite(kem: .Curve25519_HKDF_SHA256, kdf: .HKDF_SHA256, aead: .chaChaPoly)
    private static let hpkeInfo = Data("Sorello notes record 1".utf8)
    private static let contentKeyContext = Data("content key".utf8)
    static let zeroID = UUID(uuid: (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0))

    /// Seals `plaintext` as `identity` to `publicKey`, with an encapsulation of its own.
    static func seal(_ plaintext: Data, as identity: NoteRecordIdentity,
                     to publicKey: Curve25519.KeyAgreement.PublicKey) throws -> Data {
        try NoteRunSealer(publicKey: publicKey).seal(plaintext, as: identity)
    }

    /// The plaintext of `record` if it opens as `identity` with `privateKey`; nil otherwise.
    static func open(_ record: Data, as identity: NoteRecordIdentity,
                     with privateKey: Curve25519.KeyAgreement.PrivateKey) -> Data? {
        guard identity.kind != .recoveryWrap, let parts = parse(record, kind: identity.kind),
              let key = contentKey(for: parts.keyMaterial, with: privateKey)
        else { return nil }
        return openBox(parts.box, key: key, identity: identity)
    }

    /// Opens `record` as `identity` with `privateKey`, caching the HPKE-derived content key by its encapsulated
    /// key in `keyCache` so a run's start and segments share one X25519 decapsulation.
    static func open(_ record: Data, as identity: NoteRecordIdentity,
                     with privateKey: Curve25519.KeyAgreement.PrivateKey,
                     keyCache: inout [Data: SymmetricKey]) -> Data? {
        guard identity.kind != .recoveryWrap, let parts = parse(record, kind: identity.kind) else { return nil }
        let key: SymmetricKey
        if let cached = keyCache[parts.keyMaterial] {
            key = cached
        } else {
            guard let derived = contentKey(for: parts.keyMaterial, with: privateKey) else { return nil }
            // Copy only the small encapsulated key bytes so the cache never retains the full record buffer.
            keyCache[Data(parts.keyMaterial)] = derived
            key = derived
        }
        return openBox(parts.box, key: key, identity: identity)
    }

    /// Derives the symmetric content key for `encapsulatedKey` using `privateKey`.
    static func contentKey(for encapsulatedKey: Data,
                           with privateKey: Curve25519.KeyAgreement.PrivateKey) -> SymmetricKey? {
        guard let recipient = try? HPKE.Recipient(privateKey: privateKey, ciphersuite: ciphersuite, info: hpkeInfo,
                                                  encapsulatedKey: encapsulatedKey)
        else { return nil }
        return try? recipient.exportSecret(context: contentKeyContext, outputByteCount: 32)
    }

    /// The content key and encapsulated key of a new HPKE context to `publicKey`.
    static func makeContentKey(to publicKey: Curve25519.KeyAgreement.PublicKey) throws
        -> (key: SymmetricKey, encapsulatedKey: Data) {
        let sender = try HPKE.Sender(recipientKey: publicKey, ciphersuite: ciphersuite, info: hpkeInfo)
        return (try sender.exportSecret(context: contentKeyContext, outputByteCount: 32), sender.encapsulatedKey)
    }

    /// A record of `identity`'s kind: the header, `keyMaterial` and `plaintext` sealed under `key`.
    static func record(_ plaintext: Data, as identity: NoteRecordIdentity, key: SymmetricKey,
                       keyMaterial: Data) throws -> Data {
        let box = try ChaChaPoly.seal(plaintext, using: key, authenticating: associatedData(identity)).combined
        var record = Data()
        record.reserveCapacity(magic.count + 4 + keyMaterial.count + box.count)
        record.append(magic)
        record.append(version)
        record.append(identity.kind.rawValue)
        record.append(UInt8(keyMaterial.count >> 8))
        record.append(UInt8(keyMaterial.count & 0xFF))
        record.append(keyMaterial)
        record.append(box)
        return record
    }

    /// The key material and the box of `record` if it is a record of `kind`, returned as zero-copy slices.
    static func parse(_ record: Data, kind: NoteRecordKind) -> (keyMaterial: Data, box: Data)? {
        let headerLength = magic.count + 2
        guard record.count >= headerLength + 2 else { return nil }
        let base = record.startIndex
        guard record[base] == 0x53,          // 'S'
              record[base + 1] == 0x52,      // 'R'
              record[base + 2] == 0x4E,      // 'N'
              record[base + 3] == 0x54,      // 'T'
              record[base + 4] == version,
              record[base + 5] == kind.rawValue
        else { return nil }
        let length = Int(record[base + headerLength]) << 8 | Int(record[base + headerLength + 1])
        let keyStart = base + headerLength + 2
        let boxStart = keyStart + length
        guard boxStart <= record.endIndex else { return nil }
        return (record[keyStart ..< boxStart], record[boxStart ..< record.endIndex])
    }

    static func openBox(_ box: Data, key: SymmetricKey, identity: NoteRecordIdentity) -> Data? {
        guard let sealed = try? ChaChaPoly.SealedBox(combined: box) else { return nil }
        return try? ChaChaPoly.open(sealed, using: key, authenticating: associatedData(identity))
    }

    /// The header, the note's ID, the run's ID (zero for none) and the sequence number, big-endian.
    private static func associatedData(_ identity: NoteRecordIdentity) -> Data {
        var data = Data()
        data.reserveCapacity(magic.count + 2 + 16 + 16 + 4)
        data.append(magic)
        data.append(version)
        data.append(identity.kind.rawValue)
        withUnsafeBytes(of: identity.noteID.uuid) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: (identity.runID ?? zeroID).uuid) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: identity.sequence.bigEndian) { data.append(contentsOf: $0) }
        return data
    }
}

/// One content key to the vault's public key, and the records sealed under it: a run's start and segments share
/// one (ARCHITECTURE.md, "Notes", Sealing). Only the public key is needed. The key lives as long as this value.
struct NoteRunSealer {
    private let key: SymmetricKey
    private let encapsulatedKey: Data

    init(publicKey: Curve25519.KeyAgreement.PublicKey) throws {
        (key, encapsulatedKey) = try NoteSealing.makeContentKey(to: publicKey)
    }

    func seal(_ plaintext: Data, as identity: NoteRecordIdentity) throws -> Data {
        try NoteSealing.record(plaintext, as: identity, key: key, keyMaterial: encapsulatedKey)
    }
}
