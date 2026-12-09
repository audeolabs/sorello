import Persistence
import SorelloUI
import Testing
@testable import SorelloApp

/// ARCHITECTURE.md, section 8, "Windows", Labs: every experiment is listed, off until the user turns it on, and its
/// switch is its setting.
@MainActor
struct LabsTests {
    @Test func everyExperimentHasItsOwnIdAndSaysWhatItDoes() {
        let experiments = Lab.all.map(\.experiment)
        #expect(Set(experiments.map(\.id)).count == experiments.count)
        for experiment in experiments {
            #expect(!experiment.title.isEmpty)
            #expect(!experiment.detail.isEmpty && experiment.detail != experiment.title)
        }
    }

    @Test func everyExperimentIsOffUntilTurnedOn() throws {
        let suite = try TemporaryDefaults()
        let settings = SettingsStore(defaults: suite.defaults)
        for lab in Lab.all { #expect(!settings[keyPath: lab.setting], "\(lab.experiment.id)") }
    }

    /// The binding itself, with an invented experiment over an existing setting, so it is proved whatever `Lab.all`
    /// holds: Labs lists it, its switch writes the setting, and the setting changed elsewhere moves the switch.
    @Test func aSwitchIsItsSetting() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let harness = Harness(directory: directory.url, defaults: suite.defaults)
        harness.app.start()
        let invented = LabExperiment(id: "invented", title: "Invented", detail: "Does something invented.",
                                     symbol: "flask")
        harness.windows.connectLabs([Lab(experiment: invented, setting: \.pressEnterCommand)])
        let labs = harness.windows.main.labs
        #expect(labs.experiments == [invented])
        await eventually { labs.switches == ["invented": false] }
        labs.set("invented", true)
        #expect(harness.app.settings.pressEnterCommand)
        harness.app.settings.pressEnterCommand = false
        await eventually { !labs.isOn("invented") }
    }

    /// Labs lists every experiment; a switch writes its setting, and a setting changed elsewhere moves the switch.
    @Test func labsShowsEachExperimentsSettingAndChangesIt() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let harness = Harness(directory: directory.url, defaults: suite.defaults)
        harness.app.start()
        let labs = harness.windows.main.labs
        #expect(labs.experiments == Lab.all.map(\.experiment))
        for lab in Lab.all {
            let id = lab.experiment.id
            #expect(!labs.isOn(id))
            labs.set(id, true)
            #expect(harness.app.settings[keyPath: lab.setting])
            harness.app.settings[keyPath: lab.setting] = false
            await eventually { !labs.isOn(id) }
        }
    }
}
