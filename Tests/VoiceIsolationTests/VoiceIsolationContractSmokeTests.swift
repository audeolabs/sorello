import Foundation
import Testing
@testable import VoiceIsolation

@Suite struct VoiceIsolationContractSmokeTests {
    @Test func profileDataDefaultsAndEphemeralWindow() {
        let now = Date(timeIntervalSince1970: 1_000)
        let shift = VoiceProfileData.EphemeralShift(embedding: [1, 0], expiresAt: now.addingTimeInterval(60))
        #expect(shift.isActive(at: now))
        #expect(!shift.isActive(at: now.addingTimeInterval(61)))
    }
}
