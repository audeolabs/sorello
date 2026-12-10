import Testing
@testable import SorelloUI

/// ARCHITECTURE.md, sections 8 ("Windows") and 15: while meeting transcripts are on, Meeting Transcript… follows
/// Transcribe File…, with "Listening" at its trailing edge while a meeting is being heard. With the experiment off
/// the menu is as it was. The row never carries what was said.
@MainActor
struct StatusMenuMeetingRowTests {
    static func rows(_ meetingListening: Bool?) -> [StatusMenuRow] {
        StatusMenuRow.rows(appName: "Sorello", status: .sampleReady, shortcuts: StatusMenuRowsTests.shortcuts,
                           hasLastDictation: true, meetingListening: meetingListening)
    }

    @Test func withTheExperimentOffThereIsNoRow() {
        let rows = Self.rows(nil)
        #expect(StatusMenuRowsTests.summary(rows) == ["information | Ready", "separator"]
            + StatusMenuRowsTests.shortcutsAndBelow)
        #expect(!rows.contains { $0.id == .meeting || $0.command == .openMeeting })
    }

    @Test func theRowFollowsTranscribeFile() {
        let summary = StatusMenuRowsTests.summary(Self.rows(false))
        let expected = StatusMenuRowsTests.shortcutsAndBelow.flatMap { line in
            line == "command transcribeFile | Transcribe File…"
                ? [line, "command openMeeting | Meeting Transcript…"] : [line]
        }
        #expect(summary == ["information | Ready", "separator"] + expected)
        let row = Self.rows(false).first { $0.id == .meeting }
        #expect(row?.image == .symbol(MainSection.meeting.symbol))
        #expect(row?.isEnabled == true && row?.keyEquivalent == nil && row?.trailing == nil)
        #expect(row?.help?.isEmpty == false)
    }

    @Test func whileAMeetingIsHeardTheRowSaysListening() {
        let rows = Self.rows(true)
        let index = rows.firstIndex { $0.id == .meeting }
        #expect(index == rows.firstIndex { $0.id == .transcribeFile }.map { $0 + 1 })
        let row = rows.first { $0.id == .meeting }
        #expect(row?.title == "Meeting Transcript…" && row?.trailing == "Listening")
        #expect(row?.isEnabled == true && row?.command == .openMeeting)
        #expect(row?.accessibilityLabel?.contains("Listening") == true)
    }

    @Test func theModelGivesTheRowOfItsValue() {
        let model = StatusMenuModel.sample()
        #expect(model.meetingListening == nil && !model.rows.contains { $0.id == .meeting })
        model.meetingListening = true
        #expect(model.rows == Self.rows(true))
    }

    @Test func theCommandReachesItsAction() {
        var opened = 0
        StatusMenuActions(openMeeting: { opened += 1 }).perform(.openMeeting)
        #expect(opened == 1)
    }

    /// The menu as the system draws it: absent, then present, then listening, in place.
    @Test func theOpenMenuFollowsTheExperiment() {
        let model = StatusMenuModel.sample()
        let menu = StatusMenuController(model: model)
        #expect(!menu.text.contains("Meeting Transcript…"))
        model.meetingListening = false
        menu.update()
        let idle = menu.text.split(separator: "\n").first { $0.contains("Meeting Transcript…") }
        #expect(idle?.hasPrefix("command") == true && idle?.hasSuffix("Meeting Transcript…") == true)
        model.meetingListening = true
        menu.update()
        let listening = menu.text.split(separator: "\n").first { $0.contains("Meeting Transcript…") }
        #expect(listening?.hasSuffix("Listening") == true)
    }
}
