import Persistence
import SorelloUI

/// One experiment in Labs: its row, and the setting its switch is (ARCHITECTURE.md, section 8, "Windows", Labs). The
/// setting is an ordinary one, off by default, so an experiment needs no other storage.
struct Lab {
    let experiment: LabExperiment
    let setting: ReferenceWritableKeyPath<SettingsStore, Bool>

    /// Every experiment, in the order Labs lists them.
    static var all: [Lab] {
        [Lab(experiment: LabExperiment(
                id: "spokenUnits",
                title: String(localized: "Scientific units as symbols"),
                detail: String(localized:
                    "Units after a number are written as journals write them: “5 milliliters” becomes “5 mL”."),
                symbol: "ruler"),
             setting: \.spokenUnits),
         Lab(experiment: LabExperiment(
                id: "soundsLike",
                title: String(localized: "Sounds-like spellings"),
                detail: String(localized:
                    "Dictionary words can list what Sorello mishears them as, and those are written as the word."),
                symbol: "ear"),
             setting: \.soundsLike),
         Lab(experiment: LabExperiment(
                id: "spokenContacts",
                title: String(localized: "Email addresses and phone numbers"),
                detail: String(localized:
                    "Writes “jane at example dot com” as “jane@example.com” and “4155550123” as “(415)\u{00A0}555-0123”."),
                symbol: "at"),
             setting: \.spokenContacts),
         Lab(experiment: LabExperiment(
                id: LabsVoiceIsolationState.experimentID,
                title: String(localized: "Only my voice"),
                detail: String(localized: "Leaves out the TV and other voices, using a voice profile kept on this Mac."),
                symbol: "person.wave.2"),
             setting: \.onlyMyVoice),
         Lab(experiment: LabExperiment(
                id: "meetingTranscripts",
                title: String(localized: "Meeting transcripts"),
                detail: String(localized:
                    "Writes down a call live, as you and the other side. Nothing leaves this Mac, and no audio is kept."),
                symbol: MainSection.meeting.symbol),
             setting: \.meetingTranscripts)]
    }
}

extension WindowModels {
    /// Labs: each experiment's switch, read from its setting and written back when flipped. `all` is every
    /// experiment; tests give their own.
    func connectLabs(_ all: [Lab] = Lab.all) {
        let labs = main.labs, app = self.app
        labs.experiments = all.map(\.experiment)
        follow(for: .main) {
            labs.switches = Dictionary(uniqueKeysWithValues: all.map {
                ($0.experiment.id, app.settings[keyPath: $0.setting])
            })
        }
        labs.actions = LabsActions(setExperiment: { id, on in
            guard let lab = all.first(where: { $0.experiment.id == id }) else { return }
            app.settings[keyPath: lab.setting] = on
        })
        follow(for: .main) { labs.meetingRecovery = app.settings.meetingRecovery }
        labs.changeMeetingRecovery = { app.setMeetingRecovery($0) }
        guard let voice = app.voiceIsolation else { return }
        follow(for: .main) { labs.voiceIsolation = voice.labsUIState }
        labs.voiceIsolationActions = { voice.perform($0) }
    }
}
