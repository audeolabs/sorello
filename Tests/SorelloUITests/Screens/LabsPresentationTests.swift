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
