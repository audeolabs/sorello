import Testing
@testable import SorelloUI

/// ARCHITECTURE.md, section 8, "Windows", Labs: experiments are off until turned on, a flipped switch shows its new
/// value and tells the app layer, and the section says when it has none.
@MainActor
struct LabsPresentationTests {
    private let experiment = LabExperiment(id: "invented", title: "Invented experiment",
                                           detail: "Does something invented.", symbol: "flask")

    @Test func anExperimentTheAppLayerHasNotSetIsOff() {
        #expect(!LabsModel(experiments: [experiment]).isOn("invented"))
    }

    @Test func flippingASwitchShowsItAndTellsTheAppLayer() {
        var told: [(String, Bool)] = []
        let model = LabsModel(experiments: [experiment],
                              actions: LabsActions(setExperiment: { told.append(($0, $1)) }))
        model.set("invented", true)
        #expect(model.isOn("invented"))
        model.set("invented", false)
        #expect(!model.isOn("invented"))
        #expect(told.map(\.0) == ["invented", "invented"])
        #expect(told.map(\.1) == [true, false])
    }

    @Test func withNoExperimentsTheSectionSaysThereAreNone() {
        #expect(LabsModel().experiments.isEmpty)
        #expect(!LabsWords.emptyTitle.isEmpty)
        #expect(!LabsWords.emptyMessage.isEmpty)
    }
}

/// Labs' "Only my voice" card: shown only while its switch is on, offering what the models and enrollment allow now.
@MainActor
struct VoiceIsolationPresentationTests {
    private func state(_ models: LabsVoiceIsolationState.Models = .ready(overlapAvailable: true),
                       _ enrollment: LabsVoiceIsolationState.Enrollment = .notEnrolled) -> LabsVoiceIsolationState {
        LabsVoiceIsolationState(models: models, separateOverlaps: true, enrollment: enrollment)
    }

    @Test func theCardIsShownOnlyWhileTheExperimentIsOn() {
        let model = LabsModel(voiceIsolation: state())
        #expect(model.voiceIsolationPanel == nil)
        model.set(LabsVoiceIsolationState.experimentID, true)
        #expect(model.voiceIsolationPanel == state())
    }

    @Test func theOverlapSwitchShowsItsValueAndTellsTheAppLayer() {
        var told: [LabsVoiceIsolationAction] = []
        let model = LabsModel(voiceIsolation: state(), voiceIsolationActions: { told.append($0) })
        model.perform(.separateOverlaps(false))
        #expect(model.voiceIsolation?.separateOverlaps == false)
        #expect(told == [.separateOverlaps(false)])
    }

    @Test func theModelsRowSaysWhereTheModelsAre() {
        #expect(state().canSeparateOverlaps && state().modelsReady)
        #expect(!state(.ready(overlapAvailable: false)).canSeparateOverlaps)
        let download = state(.download(.notStarted(size: 137_000_000)))
        #expect(!download.modelsReady && !download.canSeparateOverlaps)
        #expect(download.modelsDetail.contains("137"))
        #expect(download.separateOverlapsDetail == "Available once the voice models are downloaded.")
        #expect(state(.missing).modelsDetail == "Not installed. Put the models in their folder, then Reload.")
        #expect(state(.failed("damaged")).modelsDetail.contains("damaged"))
    }

    @Test func enrollmentOffersWhatAppliesNow() {
        #expect(state().controls == [.enroll])
        #expect(state(.ready(overlapAvailable: true), .recording(elapsedSeconds: 3.9, targetSeconds: 10, level: 0.5))
            .controls == [.cancelEnrollment])
        let recording = state(.ready(overlapAvailable: true), .recording(elapsedSeconds: 4, targetSeconds: 10, level: 2))
        #expect(recording.controls == [.finishEarly, .cancelEnrollment])
        #expect(recording.recording?.progress == 0.4 && recording.recording?.level == 1)
        #expect(recording.enrollmentStatus == "Read this aloud in your usual voice:")
        #expect(state(.ready(overlapAvailable: true), .processing).controls.isEmpty)
        let enrolled = state(.ready(overlapAvailable: true), .enrolled(micCount: 2, hasTemporaryShift: true))
        #expect(enrolled.controls == [.reEnroll, .clearTemporaryShift, .forgetVoice])
        #expect(enrolled.enrollmentStatus == "Enrolled \u{00B7} 2 microphones")
        #expect(state(.ready(overlapAvailable: true), .enrolled(micCount: 1, hasTemporaryShift: false)).controls
                == [.reEnroll, .forgetVoice])
        let failedKept = state(.ready(overlapAvailable: true), .failed("Too short", keptProfile: true))
        #expect(failedKept.controls == [.reEnroll, .forgetVoice])
        #expect(failedKept.enrollmentStatus == "Enrolled \u{00B7} previous profile kept")
        let failed = state(.ready(overlapAvailable: true), .failed("Too short"))
        #expect(failed.controls == [.enroll] && failed.enrollmentStatus == "Not enrolled")
    }
}
