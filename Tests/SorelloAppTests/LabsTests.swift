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
