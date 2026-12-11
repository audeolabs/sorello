import Foundation
import MeetingTranscription
import Persistence
import Testing
@testable import SorelloApp

@MainActor
@Suite struct MeetingRecoveryTests {
    @Test func memoryOnlyUntilEnabledAndTurningOffRemovesTheDraftButKeepsTheMeeting() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let store = rig.app.meetingDrafts
        _ = try await rig.heard()
        #expect(!rig.app.settings.meetingRecovery)
        #expect(try store.read() == nil)
        rig.harness.windows.main.labs.setMeetingRecovery(true)
        await eventually { (try? store.read()) != nil }
        rig.harness.windows.main.labs.setMeetingRecovery(false)
        await eventually { (try? store.read()) == nil }
        #expect(rig.screen.rows.count == 2)
    }

    @Test func relaunchRestoresCompletedLinesWithoutStartingCaptureAndResumeAddsToThem() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let first = MeetingRig(directory.url, suite.defaults)
        first.harness.windows.main.labs.setMeetingRecovery(true)
        let capture = try await first.live()
        capture.speak(.them, seconds: 0.6, at: 0)
        capture.speak(.me, seconds: 0.6, at: 3)
        await eventually { (try? first.app.meetingDrafts.read())?.lines.count == 1 }
        let next = MeetingRig(directory.url, suite.defaults)
        await eventually { next.screen.stage == .stopped }
        #expect(next.runtime.state.meeting?.began == first.runtime.state.meeting?.began)
        #expect(next.screen.rows.count == 1 && next.screen.rows.first?.voice == .them)
        #expect(next.capturing.requests.isEmpty && next.permission.requests == 0)
        let resumed = try await next.live()
        resumed.speak(.me, seconds: 0.6, at: 1)
        next.runtime.stop()
        await eventually { next.screen.canCopyAndSave && next.screen.rows.count == 2 }
        #expect(next.screen.rows.map(\.voice) == [.them, .me])
        next.screen.perform(.clear)
        #expect(try next.app.meetingDrafts.read() == nil)
        first.runtime.stop()
        first.runtime.clear()
    }

    @Test func cancelOrFailedSaveKeepsTheDraftOnlyConfirmedExportRetiresIt() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        rig.harness.windows.main.labs.setMeetingRecovery(true)
        _ = try await rig.heard()
        rig.app.navigation.saveText = { _, _, completed in completed(false) }
        rig.screen.perform(.save)
        #expect(try rig.app.meetingDrafts.read()?.lines.count == 2)
        #expect(rig.runtime.state.needsQuitDecision)
        rig.app.navigation.saveText = { _, _, completed in completed(true) }
        rig.screen.perform(.save)
        #expect(try rig.app.meetingDrafts.read() == nil)
        #expect(!rig.runtime.state.needsQuitDecision)
        let capture = try await rig.live()
        capture.speak(.me, seconds: 0.6, at: 1)
        rig.runtime.stop()
        await eventually { (try? rig.app.meetingDrafts.read())?.lines.count == 3 }
        rig.harness.windows.main.labs.set("meetingTranscripts", false)
        await eventually { rig.runtime.state.meeting == nil }
        #expect(try rig.app.meetingDrafts.read() == nil)
    }

    @Test func quitWaitsForTheLastWordsAndARejectedExportCancelsQuit() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let binding = try #require(rig.harness.windows.meeting)
        let capture = try await rig.live()
        capture.speak(.them, seconds: 0.6, at: 0)
        #expect(!(await binding.prepareToQuit(choose: { .cancel }, save: { _, _ in true })))
        #expect(!capture.stopped)
        var text = ""
        let quits = await binding.prepareToQuit(choose: { .save }, save: { value, _ in text = value; return false })
        #expect(!quits && capture.stopped && text.contains("] Them: "))
        #expect(rig.runtime.state.needsQuitDecision)
        #expect(await binding.prepareToQuit(choose: { .save }, save: { value, _ in value == text }))
        #expect(!rig.runtime.state.needsQuitDecision)
    }

    @Test func theLastLineCanArriveWhileTheQuitQuestionIsOpen() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let binding = try #require(rig.harness.windows.meeting)
        let capture = try await rig.live()
        let quits = await binding.prepareToQuit(choose: {
            capture.speak(.them, seconds: 0.6, at: 1)
            await eventually { !rig.screen.rows.isEmpty }
            return .save
        }, save: { text, _ in text.contains("] Them: ") })
        #expect(quits && !rig.runtime.state.needsQuitDecision)
    }

    @Test func aSlowStopTimesOutWithoutExportingAPartialTranscript() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        let binding = try #require(rig.harness.windows.meeting)
        let capture = try await rig.live()
        capture.speak(.me, seconds: 0.6, at: 1)
        capture.holdStop()
        var warned = false
        let quits = await binding.prepareToQuit(choose: { .save }, save: { _, _ in
            Issue.record("Tried to export before Stop completed")
            return true
        }, limit: .zero, timedOut: { warned = true })
        capture.releaseStop()
        #expect(warned && !quits)
        await eventually { rig.screen.canCopyAndSave }
        #expect(rig.runtime.state.needsQuitDecision)
    }

    @Test func draftIsPrivateExcludedFromBackupAndRemovedAfterEarlierWrites() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        rig.harness.windows.main.labs.setMeetingRecovery(true)
        _ = try await rig.heard()
        let store = rig.app.meetingDrafts
        let draft = try #require(try store.read())
        #expect(draft.lines.count == 2)
        let folder = directory.url.appendingPathComponent("MeetingRecovery.noindex", isDirectory: true)
        let flags = try folder.resourceValues(forKeys: [.isExcludedFromBackupKey])
        #expect(flags.isExcludedFromBackup == true)
        let manager = FileManager.default
        let file = folder.appendingPathComponent("draft.json")
        #expect(try manager.attributesOfItem(atPath: folder.path)[.posixPermissions] as? Int == 0o700)
        #expect(try manager.attributesOfItem(atPath: file.path)[.posixPermissions] as? Int == 0o600)
        let json = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
        #expect(Set(json.keys) == ["version", "began", "lines"])
        let lines = try #require(json["lines"] as? [[String: Any]])
        #expect(lines.allSatisfy { Set($0.keys) == ["start", "speaker", "text"] })
        let meeting = try #require(rig.runtime.state.meeting)
        store.write(meeting) { Issue.record("Write failed") }
        rig.screen.perform(.clear)
        #expect(try store.read() == nil)
        #expect(!manager.fileExists(atPath: folder.path))
    }

    @Test func aDamagedDraftDoesNotLaunchCaptureOrGetOverwritten() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let settings = SettingsStore(defaults: suite.defaults)
        settings.meetingTranscripts = true
        settings.meetingRecovery = true
        let folder = directory.url.appendingPathComponent("MeetingRecovery.noindex", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let file = folder.appendingPathComponent("draft.json")
        let damaged = Data("{".utf8)
        try damaged.write(to: file)
        let rig = MeetingRig(directory.url, suite.defaults)
        #expect(rig.runtime.state.meeting == nil && rig.capturing.requests.isEmpty)
        _ = try await rig.heard()
        #expect(try Data(contentsOf: file) == damaged)
        rig.screen.perform(.save)
        #expect(!rig.runtime.state.needsQuitDecision)
        rig.screen.perform(.clear)
        #expect(try Data(contentsOf: file) == damaged)
        rig.harness.windows.main.labs.setMeetingRecovery(false)
        #expect(!FileManager.default.fileExists(atPath: folder.path))
    }

    @Test func aFailedWriteFromAClearedMeetingCannotDisableTheNextOne() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        _ = try await rig.heard()
        try Data().write(to: directory.url.appendingPathComponent("MeetingRecovery.noindex"))
        // Hold the main actor until the failed write and the following removal have both completed.
        rig.harness.windows.main.labs.setMeetingRecovery(true)
        rig.screen.perform(.clear)
        _ = try await rig.heard()
        #expect(try rig.app.meetingDrafts.read()?.lines.count == 2)
    }

    @Test func noninteractiveShutdownLeavesTheCurrentDraftAndNeverRestartsTheMicrophone() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        _ = try await rig.heard()
        rig.harness.windows.main.labs.setMeetingRecovery(true)
        await rig.app.shutdown()
        let reopened = MeetingRig(directory.url, suite.defaults)
        #expect(reopened.runtime.state.meeting?.lines.count == 2)
        #expect(reopened.capturing.requests.isEmpty)
        #expect(reopened.runtime.state.needsQuitDecision)
    }

    @Test func anOffExperimentCannotSilentlyEnableRecoveryWhenTurnedBackOn() throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let settings = SettingsStore(defaults: suite.defaults)
        settings.meetingRecovery = true
        let rig = MeetingRig(directory.url, suite.defaults, on: false)
        rig.harness.windows.main.labs.set("meetingTranscripts", true)
        #expect(!rig.app.settings.meetingRecovery)
    }

    @Test func discardOnQuitForgetsTheDraftEvenWhileListening() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = MeetingRig(directory.url, suite.defaults)
        rig.harness.windows.main.labs.setMeetingRecovery(true)
        _ = try await rig.heard()
        _ = try await rig.live()
        let binding = try #require(rig.harness.windows.meeting)
        #expect(await binding.prepareToQuit(choose: { .discard }, save: { _, _ in false }))
        #expect(rig.runtime.state.meeting == nil)
        #expect(try rig.app.meetingDrafts.read() == nil)
    }
}
