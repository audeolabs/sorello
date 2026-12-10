import SwiftUI
import Testing
@testable import SorelloUI

/// ARCHITECTURE.md, section 8, "Windows", Main window: the sidebar's sections, in order, each reached with ⌘ and its
/// place in the list. Meeting is listed, after Transcribe, only while meeting transcripts are on.
@MainActor
struct MainSectionTests {
    private static func window(showsMeeting: Bool = false, section: MainSection = .general) -> MainWindowModel {
        let window = MainWindowModel.sample(section: section)
        window.showsMeeting = showsMeeting
        return window
    }

    private static func keys(_ window: MainWindowModel) -> [Character?] {
        MainSection.allCases.map { window.keyEquivalent(for: $0)?.character }
    }

    @Test func withoutTheExperimentTheSidebarListsEightSections() {
        let window = Self.window()
        #expect(window.sections.map(\.title)
                == ["General", "Shortcuts", "Dictionary", "Macros", "Transcribe", "Run Log", "Labs", "About"])
        #expect(window.sections.map { window.keyEquivalent(for: $0)?.character }
                == ["1", "2", "3", "4", "5", "6", "7", "8"])
        #expect(window.keyEquivalent(for: .meeting) == nil)
    }

    @Test func withTheExperimentMeetingFollowsTranscribe() {
        let window = Self.window(showsMeeting: true)
        #expect(window.sections.map(\.title)
                == ["General", "Shortcuts", "Dictionary", "Macros", "Transcribe", "Meeting", "Run Log", "Labs", "About"])
        #expect(window.sections == MainSection.allCases)
        #expect(Self.keys(window) == ["1", "2", "3", "4", "5", "6", "7", "8", "9"])
    }

    @Test func theExperimentIsOffUntilTheAppLayerSaysOtherwise() {
        #expect(!MainWindowModel.sample().showsMeeting)
    }

    /// The section goes with the experiment; if it was showing, Labs shows.
    @Test func turningTheExperimentOffWhileMeetingShowsShowsLabs() {
        let window = Self.window(showsMeeting: true, section: .meeting)
        window.showsMeeting = false
        #expect(window.section == .labs)
        #expect(!window.sections.contains(.meeting))

        let elsewhere = Self.window(showsMeeting: true, section: .runLog)
        elsewhere.showsMeeting = false
        #expect(elsewhere.section == .runLog)
    }

    /// The screen is titled as its row is.
    @Test func theTranscribeScreenIsTitledAsItsRow() {
        #expect(TranscribeWords.title == MainSection.transcribe.title)
    }

    @Test func theLabsScreenIsTitledAsItsRow() {
        #expect(LabsWords.title == MainSection.labs.title)
    }

    @Test func theMeetingScreenIsTitledAsItsRow() {
        #expect(MeetingWords.title == MainSection.meeting.title)
        #expect(MainSection.meeting.symbol == "person.2.wave.2")
    }
}
