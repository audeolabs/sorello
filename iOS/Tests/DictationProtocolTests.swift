import Foundation

enum DictationProtocolTests {
    static var tests: [TestCase] {
        [
            ("constantsMatchContract", testConstantsMatchContract),
            ("recordsRoundTripThroughJSON", testRecordsRoundTripThroughJSON),
            ("wireFormatUsesSortedKeysAndUnixSeconds", testWireFormatUsesSortedKeysAndUnixSeconds),
            ("newRecordsUseCurrentSchema", testNewRecordsUseCurrentSchema),
            ("missingSchemaFailsToDecode", testMissingSchemaFailsToDecode),
            ("freshnessToleratesSmallSkewOnly", testFreshnessToleratesSmallSkewOnly),
            ("terminalPhases", testTerminalPhases),
            ("storeReadAccessors", testStoreReadAccessors),
            ("statusWithoutAVoiceNoteIsUnchanged", testStatusWithoutAVoiceNoteIsUnchanged),
            ("statusWithoutAnAddedWordIsUnchanged", testStatusWithoutAnAddedWordIsUnchanged),
        ]
    }

    private static func testConstantsMatchContract() {
        TestSupport.expectEqual(DictationProtocol.schema, 1)
        TestSupport.expectEqual(DictationProtocol.heartbeatInterval, 1)
        TestSupport.expectEqual(DictationProtocol.livenessTimeout, 3)
        TestSupport.expectEqual(DictationProtocol.clockSkewTolerance, 2)
        TestSupport.expectEqual(DictationProtocol.pendingRecordTTL, 20)
        TestSupport.expectEqual(DictationProtocol.startupTimeout, 10)
        TestSupport.expectEqual(DictationProtocol.captureFreshness, 1)
        TestSupport.expectEqual(DictationProtocol.keyboardPresenceInterval, 1)
        TestSupport.expectEqual(DictationProtocol.keyboardPresenceTimeout, 15)
        TestSupport.expectEqual(DictationProtocol.maxDictationDuration, 300)
        TestSupport.expectEqual(DictationProtocol.resultTTL, 60)
        TestSupport.expectEqual(DictationProtocol.addedWordTTL, 60)
    }

    private static func roundTrip<T: Codable & Equatable>(_ value: T) {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .secondsSince1970
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .secondsSince1970
        TestSupport.expectEqual(try! decoder.decode(T.self, from: try! encoder.encode(value)), value)
    }

    private static func testRecordsRoundTripThroughJSON() {
        for action in [KeyboardIntent.Action.record, .finish, .cancel, .stopNote] { roundTrip(Fixture.intent(action)) }
        roundTrip(Fixture.presence())
        var presence = Fixture.presence()
        for id in [Fixture.requestID, nil] {
            presence.insertion = KeyboardInsertion(hostRequestID: id, createdAt: Fixture.now - 1, sentAt: Fixture.now)
            roundTrip(presence)
        }
        roundTrip(Fixture.status(.inactive, captureReady: false))
        roundTrip(Fixture.status(.starting, error: .microphonePermissionDenied))
        for phase in [DictationStatus.Phase.starting, .recording, .transcribing, .completed, .failed, .cancelled] {
            roundTrip(Fixture.status(dictation: Fixture.dictation(phase, error: .superseded), level: 0.25, error: .tooLong))
        }
        let codes: [HostErrorCode] = [
            .microphonePermissionDenied, .audioSessionFailed, .startupTimeout, .interrupted, .deviceLocked,
            .keyboardDismissed, .sessionInactive, .modelUnavailable, .modelFailed, .transcriptionFailed,
            .backgroundTimeExpired, .notRecording, .tooLong, .superseded, .noteRecording,
        ]
        for code in codes { roundTrip(Fixture.dictation(.failed, error: code)) }
        var bare = Fixture.status()
        bare.sessionID = nil
        bare.sessionExpiresAt = nil
        roundTrip(bare)
        for phase in [VoiceNoteStatus.Phase.preparing, .recording, .saving] {
            var noting = Fixture.status()
            noting.voiceNote = VoiceNoteStatus(phase: phase, startedAt: Fixture.now, endsAt: Fixture.now + 3600, onPower: false)
            roundTrip(noting)
            noting.voiceNote = VoiceNoteStatus(phase: phase, startedAt: Fixture.now, endsAt: nil, onPower: true)
            roundTrip(noting)
        }
        roundTrip(Fixture.result(text: "Synthetic \"quoted\" text with émoji 🎙️\nand a newline", pressEnter: true))
        roundTrip(Fixture.result(text: ""))
        roundTrip(Fixture.addedWord("Quint Morrow", range: 0..<3))
        for outcome in [AddedWordStatus.Outcome.added, .alreadyInDictionary, .notHeard, .notAdded] {
            var status = Fixture.status()
            status.addedWord = AddedWordStatus(id: Fixture.addedWordID, outcome: outcome,
                                               strength: outcome == .added ? 2.83 : nil, decidedAt: Fixture.now)
            roundTrip(status)
        }
    }

    private static func testWireFormatUsesSortedKeysAndUnixSeconds() {
        let directory = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let store = SharedDictationStore(directory: directory)
        try! store.writeIntent(Fixture.intent(.record))
        let json = String(data: try! Data(contentsOf: store.intentURL), encoding: .utf8)!
        let keys = ["action", "issuedAt", "keyboardInstanceID", "requestID", "schema"]
        let offsets = keys.map { json.range(of: "\"\($0)\"")!.lowerBound }
        TestSupport.expectEqual(offsets, offsets.sorted())
        let object = try! JSONSerialization.jsonObject(with: Data(json.utf8)) as! [String: Any]
        TestSupport.expectEqual(object["issuedAt"] as? Double, 1_800_000_000)
        TestSupport.expectEqual(object["schema"] as? Int, 1)
        TestSupport.expectEqual(object["action"] as? String, "record")
    }

    /// Schema 1 still: a status with no voice note is written as before, without the key, and a status written
    /// before voice notes existed reads with none (ARCHITECTURE.md, "Types", Schema).
    private static func testStatusWithoutAVoiceNoteIsUnchanged() {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .secondsSince1970
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .secondsSince1970
        let status = Fixture.status(dictation: Fixture.dictation(.recording))
        let object = try! JSONSerialization.jsonObject(with: try! encoder.encode(status)) as! [String: Any]
        TestSupport.expect(object["voiceNote"] == nil, "a status with no voice note names one")
        var older = object
        older.removeValue(forKey: "voiceNote")
        let decoded = try! decoder.decode(HostStatus.self, from: try! JSONSerialization.data(withJSONObject: older))
        TestSupport.expectEqual(decoded, status)
        TestSupport.expectEqual(decoded.voiceNote, nil)
    }

    /// Schema 1 still: a status with no added word's outcome is written without the key, and a status written before
    /// added words existed reads with none (ARCHITECTURE.md, "Types", Schema).
    private static func testStatusWithoutAnAddedWordIsUnchanged() {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .secondsSince1970
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .secondsSince1970
        let status = Fixture.status(dictation: Fixture.dictation(.completed))
        let object = try! JSONSerialization.jsonObject(with: try! encoder.encode(status)) as! [String: Any]
        TestSupport.expect(object["addedWord"] == nil, "a status with no added word names one")
        var older = object
        older.removeValue(forKey: "addedWord")
        let decoded = try! decoder.decode(HostStatus.self, from: try! JSONSerialization.data(withJSONObject: older))
        TestSupport.expectEqual(decoded, status)
        TestSupport.expectEqual(decoded.addedWord, nil)
        // The outcome names no word.
        var deciding = status
        deciding.addedWord = AddedWordStatus(id: Fixture.addedWordID, outcome: .added, strength: 2, decidedAt: Fixture.now)
        let json = String(data: try! encoder.encode(deciding), encoding: .utf8)!
        TestSupport.expect(!json.contains("Xylo") && !json.contains("\"word\""), "the status names a word")
    }

    private static func testNewRecordsUseCurrentSchema() {
        TestSupport.expectEqual(Fixture.intent(.record).schema, DictationProtocol.schema)
        TestSupport.expectEqual(Fixture.presence().schema, DictationProtocol.schema)
        TestSupport.expectEqual(Fixture.status().schema, DictationProtocol.schema)
        TestSupport.expectEqual(Fixture.result().schema, DictationProtocol.schema)
        TestSupport.expectEqual(Fixture.addedWord().schema, DictationProtocol.schema)
    }

    private static func testMissingSchemaFailsToDecode() {
        let json = #"{"action":"record","issuedAt":1800000000,"keyboardInstanceID":"00000000-0000-4000-8000-0000000000A1","requestID":"00000000-0000-4000-8000-000000000001"}"#
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .secondsSince1970
        TestSupport.expect((try? decoder.decode(KeyboardIntent.self, from: Data(json.utf8))) == nil,
                           "decoded an intent without a schema")
    }

    private static func testFreshnessToleratesSmallSkewOnly() {
        let stamp = Fixture.now
        func fresh(_ age: TimeInterval) -> Bool { DictationProtocol.isFresh(stamp, ttl: 3, now: stamp + age) }
        TestSupport.expect(fresh(0), "age 0")
        TestSupport.expect(fresh(3), "age at the TTL")
        TestSupport.expect(!fresh(3.001), "age past the TTL")
        TestSupport.expect(fresh(-2), "stamp at the skew tolerance ahead of now")
        TestSupport.expect(!fresh(-2.001), "stamp beyond the skew tolerance: a backward clock jump fails closed")
        TestSupport.expect(!fresh(-3_600), "stamp an hour ahead of now")
    }

    private static func testTerminalPhases() {
        let terminal = [DictationStatus.Phase.starting, .recording, .transcribing, .completed, .failed, .cancelled]
            .filter(\.isTerminal)
        TestSupport.expectEqual(terminal, [.completed, .failed, .cancelled])
    }

    private static func testStoreReadAccessors() {
        TestSupport.expectEqual(StoreRead.value(7).value, 7)
        TestSupport.expectEqual(StoreRead<Int>.absent.value, nil)
        TestSupport.expectEqual(StoreRead<Int>.unreadable.value, nil)
        TestSupport.expectEqual(StoreRead<Int>.incompatible.value, nil)
        TestSupport.expect(StoreRead<Int>.incompatible.isIncompatible, "incompatible")
        TestSupport.expect(!StoreRead<Int>.unreadable.isIncompatible, "unreadable is not incompatible")
        TestSupport.expect(!StoreRead.value(7).isIncompatible, "a value is not incompatible")
    }
}
