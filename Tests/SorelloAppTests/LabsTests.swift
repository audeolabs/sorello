import DictionaryKit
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

/// ARCHITECTURE.md, section 1, "Rules, not a language model": the scientific units experiment is in Labs, and a
/// dictation follows its switch.
@MainActor
struct ScientificUnitsLabTests {
    @Test func scientificUnitsIsTheFirstExperiment() {
        #expect(Lab.all.first?.experiment.id == "spokenUnits")
        #expect(Lab.all.first?.setting == \SettingsStore.spokenUnits)
    }

    @Test func onlyMyVoiceIsTheFourthExperiment() {
        #expect(Lab.all.map(\.experiment.id)
                == ["spokenUnits", "soundsLike", "spokenContacts", LabsVoiceIsolationState.experimentID,
                    "meetingTranscripts"])
        #expect(Lab.all.dropFirst(3).first?.setting == \SettingsStore.onlyMyVoice)
    }

    @Test func aDictationWritesUnitsAsSymbolsOnlyWhileTheExperimentIsOn() throws {
        let suite = try TemporaryDefaults()
        let settings = SettingsStore(defaults: suite.defaults)
        let spoken = "Add five milliliters per minute."
        #expect(TextRulesSnapshot(settings: settings, macros: []).process(spoken, style: .plain, context: nil).text
                == "Add five milliliters per minute.")
        settings.spokenUnits = true
        #expect(TextRulesSnapshot(settings: settings, macros: []).process(spoken, style: .plain, context: nil).text
                == "Add 5 mL min⁻¹.")
    }
}

/// ARCHITECTURE.md, section 1, "Rules, not a language model": the email and phone experiment is the third in Labs,
/// and a dictation follows its switch.
@MainActor
struct ContactsLabTests {
    /// Its place in the list is checked with the others' (`onlyMyVoiceIsTheFourthExperiment`).
    @Test func contactsSwitchIsItsSetting() {
        #expect(Lab.all.dropFirst(2).first?.setting == \SettingsStore.spokenContacts)
    }

    @Test func aDictationWritesAddressesAndNumbersOnlyWhileTheExperimentIsOn() throws {
        let suite = try TemporaryDefaults()
        let settings = SettingsStore(defaults: suite.defaults)
        let spoken = "Email jane dot doe at example dot com or call four one five five five five zero one two three."
        #expect(TextRulesSnapshot(settings: settings, macros: []).process(spoken, style: .plain, context: nil).text
                == "Email jane dot doe at example dot com or call 4155550123.")
        settings.spokenContacts = true
        #expect(TextRulesSnapshot(settings: settings, macros: []).process(spoken, style: .plain, context: nil).text
                == "Email jane.doe@example.com or call (415) 555-0123.")
    }
}

/// DESIGN §3.7, "Labs": sounds-like spellings are the second experiment. The dictionary the engine reads and the
/// Dictionary screen follow its switch, and turning it off keeps every spelling the user saved.
@MainActor
struct SoundsLikeLabTests {
    @Test func soundsLikeIsTheSecondExperiment() {
        #expect(Lab.all.prefix(2).map(\.experiment.id) == ["spokenUnits", "soundsLike"])
        #expect(Lab.all.dropFirst().first?.setting == \SettingsStore.soundsLike)
    }

    @Test func theEngineAndTheScreenFollowTheSwitch() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let harness = Harness(directory: directory.url, defaults: suite.defaults,
                              model: try makeModelDirectory(in: directory.url))
        harness.app.start()
        let store = harness.app.dictionary.store, screen = harness.windows.main.dictionary
        let labs = harness.windows.main.labs
        #expect(!store.usesSpellings && !screen.showsSoundsLike, "Off until turned on")

        labs.set("soundsLike", true)
        await eventually { store.usesSpellings && screen.showsSoundsLike }
        #expect(screen.actions.add("Sorello", 1, [], "Sarello") == nil)
        await eventually { screen.words.map(\.soundsLike) == [["Sarello"]] }
        #expect(store.snapshot(for: nil).entries.map(\.soundsLike) == [["Sarello"]])

        let id = try #require(screen.words.first?.id)
        screen.editSoundsLike(of: try #require(screen.words.first))
        let before = store.revision
        labs.set("soundsLike", false)
        await eventually { !store.usesSpellings && !screen.showsSoundsLike }
        #expect(screen.editingSoundsLike == nil, "An open editor closes unsaved")
        #expect(store.revision > before, "Engines take a fresh snapshot")
        #expect(store.snapshot(for: nil).entries == [DictionaryEntry(text: "Sorello", strength: 1)])

        // A spelling still means its word, and the refusal says where to see it.
        #expect(screen.actions.validate("sarello") == .wordIsAHiddenSpelling)
        #expect(screen.actions.add("Sarello", 1, [], "") == .wordIsAHiddenSpelling)

        // Off, the screen's edits keep the spellings, and text left in the hidden field is not saved.
        screen.actions.setStrength(id, 4)
        #expect(screen.actions.add("Sorello", 2, [], "Cerello") == nil)
        await eventually { screen.words.map(\.strength) == [2] }
        #expect(harness.app.dictionary.dictionary.dictionary.entries
                == [DictionaryEntry(text: "Sorello", strength: 2, soundsLike: ["Sarello"])])

        labs.set("soundsLike", true)
        await eventually { store.usesSpellings }
        #expect(store.snapshot(for: nil).entries.map(\.soundsLike) == [["Sarello"]], "Back as they were")
    }
}
