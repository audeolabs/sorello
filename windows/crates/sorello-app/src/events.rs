//! What an event from another thread asks for (ruling A36): the microphones listed, a keyboard layout read, the
//! keyboard's start, the engine's readiness, the download's state, a window coming forward, a Run Log recording read,
//! a retry's text and a playback's report. Each is turned into effects by a pure function of the facts and the event,
//! as a window's action is, and `AppState::perform_all` performs them. The handler only records what the event says
//! as a fact; it writes no store and tells nobody.

use sorello_core::{EngineFailure, EngineReadiness, MicrophoneId};
use sorello_engine::TranscribeError;
use sorello_model::DownloadState;
use sorello_persistence::LogEntryId;
use sorello_win_capture::{InputDevice, upgraded_choice};
use sorello_win_shell::PlaybackReport;

use crate::app::{SamplesFor, Window};
use crate::effects::{Audio, Effect, KeyboardOp, SessionOp, SettingsChange};
use crate::facts::{Facts, Playback};
use crate::keys::KeyboardLayout;
use crate::setup::setup_shown;

/// The microphones, listed anew: a choice stored by a device's endpoint ID is stored again by the identifier the
/// list now gives out for it, so it survives the next driver update.
pub(crate) fn microphones(facts: &Facts, list: &[InputDevice]) -> Vec<Effect> {
    facts
        .settings
        .microphone
        .as_ref()
        .and_then(|stored| upgraded_choice(list, stored.as_str()))
        .map(|better| {
            Effect::Settings(SettingsChange::Microphone(Some(MicrophoneId::new(
                better.to_owned(),
            ))))
        })
        .into_iter()
        .collect()
}

/// The keyboard layout, read again on the UI thread: when the key that types L has moved, a binding the old one
/// allowed may now be Windows + L, or the reverse, so a hook already started is given the bindings checked again.
pub(crate) fn layout(facts: &Facts, read: &KeyboardLayout) -> Vec<Effect> {
    (facts.keyboard_started && read.lock_key != facts.layout.lock_key)
        .then_some(Effect::Keyboard(KeyboardOp::GiveBindings))
        .into_iter()
        .collect()
}

/// The UI's loop exists: the keyboard hook starts, with the stored bindings checked against the layout just read.
pub(crate) fn keyboard_start() -> Vec<Effect> {
    vec![Effect::Keyboard(KeyboardOp::Start)]
}

/// The engine's readiness: the session is told. A model the engine found missing or damaged makes the download look
/// again (the store has removed a damaged copy's marker), so setup and General offer the download rather than call
/// the model installed.
pub(crate) fn engine(readiness: EngineReadiness) -> Vec<Effect> {
    let look_again = matches!(
        readiness,
        EngineReadiness::Failed(EngineFailure::ModelMissing | EngineFailure::ModelCorrupt)
    );
    [Effect::Session(SessionOp::Engine(readiness))]
        .into_iter()
        .chain(look_again.then_some(Effect::DownloadRefresh))
        .collect()
}

/// The download's state: a model that has just been installed is prepared at once, without a relaunch.
pub(crate) fn download(facts: &Facts, state: DownloadState) -> Vec<Effect> {
    (state == DownloadState::Installed && !facts.model_installed)
        .then_some(Effect::PrepareEngine)
        .into_iter()
        .collect()
}

/// A window came forward: launch at login is read again, since the user may have changed it in Windows' Settings;
/// setup coming forward with no place yet in this run has its place fixed (`setup::setup_shown`).
pub(crate) fn window_shown(facts: &Facts, window: Window) -> Vec<Effect> {
    let mut effects = vec![Effect::ReadLoginItem];
    if window == Window::Setup {
        effects.extend(setup_shown(facts));
    }
    effects
}

/// A Run Log entry's recording arrived, or was found missing: transcribe it again or play it, unless what asked for it
/// has since been given up (a retry abandoned, a playback stopped or replaced). A retry whose recording is gone is
/// over; a playback whose recording is gone ends.
pub(crate) fn samples(
    facts: &Facts,
    purpose: SamplesFor,
    samples: Option<Vec<f32>>,
) -> Vec<Effect> {
    let effect = match (purpose, samples) {
        (SamplesFor::Retry(id), Some(samples)) if facts.drafts.retrying.contains(&id) => {
            Some(Effect::Transcribe {
                id,
                audio: Audio(samples),
            })
        }
        (SamplesFor::Retry(id), None) => Some(Effect::EndRetry(id)),
        (SamplesFor::Play(playback), Some(samples)) if facts.drafts.playing == Some(playback) => {
            Some(Effect::PlayRecording {
                playback,
                audio: Audio(samples),
            })
        }
        (SamplesFor::Play(playback), None) if facts.drafts.playing == Some(playback) => {
            Some(Effect::PlaybackEnded)
        }
        _ => None,
    };
    effect.into_iter().collect()
}

/// A retry's text arrived, or its failure: the entry's words are replaced when the retry is still wanted and heard
/// something, and the retry is over either way.
pub(crate) fn retried(
    facts: &Facts,
    id: LogEntryId,
    result: Result<String, TranscribeError>,
) -> Vec<Effect> {
    let apply = match result {
        Ok(heard) if facts.drafts.retrying.contains(&id) => Some(Effect::ApplyRetry { id, heard }),
        _ => None,
    };
    apply.into_iter().chain([Effect::EndRetry(id)]).collect()
}

/// What a playback did: its end, of the playback still wanted, ends it on the screen. The end of one since stopped,
/// perhaps of the same entry, changes nothing.
pub(crate) fn playback(facts: &Facts, playback: Playback, report: PlaybackReport) -> Vec<Effect> {
    let ended = !matches!(report, PlaybackReport::Started);
    (ended && facts.drafts.playing == Some(playback))
        .then_some(Effect::PlaybackEnded)
        .into_iter()
        .collect()
}

/// Each function on facts made by hand: its inputs and the effects it answers, with no thread and no store.
#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sorello_core::bindings::KeyCode;
    use sorello_core::{EngineFailure, EngineReadiness, MicrophoneId};
    use sorello_engine::TranscribeError;
    use sorello_model::{DownloadFailure, DownloadState};
    use sorello_persistence::{LogEntryId, Settings};
    use sorello_ui::main_window::Section;
    use sorello_ui::status::{AppStatus, MicrophoneAccess, ModelStatus, ShortcutsState};
    use sorello_win_capture::InputDevice;
    use sorello_win_shell::{PlaybackFailure, PlaybackReport};

    use super::*;
    use crate::effects::{DraftChange, SettingsChange};
    use crate::facts::{Drafts, SetupDraft};

    const READY: AppStatus = AppStatus {
        model: ModelStatus::Ready,
        microphone: MicrophoneAccess::Unknown,
        shortcuts: ShortcutsState::Working,
    };

    fn device(id: &str, endpoint_id: &str) -> InputDevice {
        InputDevice {
            id: id.to_owned(),
            endpoint_id: endpoint_id.to_owned(),
            name: format!("Microphone {id}"),
            is_default: false,
        }
    }

    fn choosing(stored: Option<&str>) -> Settings {
        Settings {
            microphone: stored.map(|id| MicrophoneId::new(id.to_owned())),
            ..Settings::default()
        }
    }

    #[test]
    fn a_choice_stored_by_its_endpoint_id_is_stored_again_by_the_lists_identifier() {
        let list = [
            device("stable-array", "stable-array"),
            device("stable-usb", "{usb}"),
        ];
        let drafts = Drafts::default();
        let by_endpoint = choosing(Some("{usb}"));
        assert_eq!(
            microphones(&Facts::for_test(&by_endpoint, &drafts, READY), &list),
            vec![Effect::Settings(SettingsChange::Microphone(Some(
                MicrophoneId::new("stable-usb".to_owned())
            )))]
        );
        // Already by the list's identifier, not listed, or nothing chosen: nothing to store.
        for stored in [Some("stable-usb"), Some("{gone}"), None] {
            let settings = choosing(stored);
            assert_eq!(
                microphones(&Facts::for_test(&settings, &drafts, READY), &list),
                Vec::new(),
                "{stored:?}"
            );
        }
    }

    fn layout_with(lock_key: Option<KeyCode>) -> KeyboardLayout {
        KeyboardLayout {
            lock_key,
            names: BTreeMap::new(),
        }
    }

    #[test]
    fn a_lock_key_that_moved_has_a_started_hook_given_the_bindings_checked_again() {
        let settings = Settings::default();
        let drafts = Drafts::default();
        let old = layout_with(Some(KeyCode::new(0x26)));
        let moved = layout_with(Some(KeyCode::new(0x10)));
        let none = layout_with(None);
        let facts = |started| Facts {
            layout: &old,
            keyboard_started: started,
            ..Facts::for_test(&settings, &drafts, READY)
        };
        let again = vec![Effect::Keyboard(KeyboardOp::GiveBindings)];
        assert_eq!(layout(&facts(true), &moved), again);
        assert_eq!(layout(&facts(true), &none), again);
        // Not moved, or no hook yet (it checks them when it starts): nothing.
        assert_eq!(layout(&facts(true), &old), Vec::new());
        assert_eq!(layout(&facts(false), &moved), Vec::new());
    }

    #[test]
    fn the_keyboards_start_starts_the_hook() {
        assert_eq!(keyboard_start(), vec![Effect::Keyboard(KeyboardOp::Start)]);
    }

    #[test]
    fn the_engines_readiness_is_told_to_the_session_and_a_missing_or_damaged_model_makes_the_download_look_again()
     {
        for readiness in [
            EngineReadiness::Preparing,
            EngineReadiness::Ready,
            EngineReadiness::Failed(EngineFailure::LoadFailed),
            EngineReadiness::Failed(EngineFailure::RecogniserPanicked),
        ] {
            assert_eq!(
                engine(readiness),
                vec![Effect::Session(SessionOp::Engine(readiness))],
                "{readiness:?}"
            );
        }
        for failure in [EngineFailure::ModelMissing, EngineFailure::ModelCorrupt] {
            let readiness = EngineReadiness::Failed(failure);
            assert_eq!(
                engine(readiness),
                vec![
                    Effect::Session(SessionOp::Engine(readiness)),
                    Effect::DownloadRefresh
                ],
                "{failure:?}"
            );
        }
    }

    #[test]
    fn a_model_just_installed_is_prepared_and_nothing_else_prepares_it() {
        let settings = Settings::default();
        let drafts = Drafts::default();
        let facts = |installed| Facts {
            model_installed: installed,
            ..Facts::for_test(&settings, &drafts, READY)
        };
        assert_eq!(
            download(&facts(false), DownloadState::Installed),
            vec![Effect::PrepareEngine]
        );
        // Already installed (a refresh that found it so), or not installed: nothing.
        assert_eq!(download(&facts(true), DownloadState::Installed), Vec::new());
        for state in [
            DownloadState::Absent,
            DownloadState::Downloading { received: 10 },
            DownloadState::Failed(DownloadFailure::Check),
        ] {
            assert_eq!(download(&facts(false), state), Vec::new(), "{state:?}");
            assert_eq!(download(&facts(true), state), Vec::new(), "{state:?}");
        }
    }

    #[test]
    fn a_window_coming_forward_reads_launch_at_login_and_setup_fixes_its_place_once() {
        let settings = Settings::default();
        let drafts = Drafts::default();
        let facts = Facts::for_test(&settings, &drafts, READY);
        for window in [Window::Main(None), Window::Main(Some(Section::RunLog))] {
            assert_eq!(window_shown(&facts, window), vec![Effect::ReadLoginItem]);
        }
        let shown = window_shown(&facts, Window::Setup);
        assert_eq!(shown[0], Effect::ReadLoginItem);
        assert_eq!(shown[1..], setup_shown(&facts)[..]);
        assert!(matches!(
            shown[1],
            Effect::Draft(DraftChange::Setup(Some(_)))
        ));
        // Setup already begun keeps its place.
        let begun = Drafts {
            setup: Some(SetupDraft {
                steps: sorello_ui::setup::SetupSteps {
                    model: false,
                    microphone: false,
                },
                step: sorello_ui::setup::SetupStep::Test,
                test_text: String::new(),
            }),
            ..Drafts::default()
        };
        assert_eq!(
            window_shown(&Facts::for_test(&settings, &begun, READY), Window::Setup),
            vec![Effect::ReadLoginItem]
        );
    }

    const ENTRY: LogEntryId = LogEntryId::new(7);
    const OTHER: LogEntryId = LogEntryId::new(8);

    fn retrying(ids: &[LogEntryId]) -> Drafts {
        Drafts {
            retrying: ids.iter().copied().collect(),
            ..Drafts::default()
        }
    }

    fn playing(playback: Option<Playback>) -> Drafts {
        Drafts {
            playing: playback,
            ..Drafts::default()
        }
    }

    const PLAYBACK: Playback = Playback {
        entry: ENTRY,
        number: 3,
    };

    #[test]
    fn a_recording_read_for_a_retry_still_wanted_is_transcribed_and_a_missing_one_ends_the_retry() {
        let settings = Settings::default();
        let drafts = retrying(&[ENTRY]);
        let facts = Facts::for_test(&settings, &drafts, READY);
        let audio = vec![0.25_f32; 16];
        assert_eq!(
            samples(&facts, SamplesFor::Retry(ENTRY), Some(audio.clone())),
            vec![Effect::Transcribe {
                id: ENTRY,
                audio: Audio(audio.clone())
            }]
        );
        assert_eq!(
            samples(&facts, SamplesFor::Retry(ENTRY), None),
            vec![Effect::EndRetry(ENTRY)]
        );
        // A retry abandoned (a clear, a delete) transcribes nothing.
        assert_eq!(
            samples(&facts, SamplesFor::Retry(OTHER), Some(audio)),
            Vec::new()
        );
    }

    #[test]
    fn a_recording_read_for_the_playback_still_wanted_is_played_and_a_missing_one_ends_it() {
        let settings = Settings::default();
        let audio = vec![-0.5_f32; 16];
        let wanted = playing(Some(PLAYBACK));
        let facts = Facts::for_test(&settings, &wanted, READY);
        assert_eq!(
            samples(&facts, SamplesFor::Play(PLAYBACK), Some(audio.clone())),
            vec![Effect::PlayRecording {
                playback: PLAYBACK,
                audio: Audio(audio.clone())
            }]
        );
        assert_eq!(
            samples(&facts, SamplesFor::Play(PLAYBACK), None),
            vec![Effect::PlaybackEnded]
        );
        // Stopped since, or replaced by another playback, even of the same entry: nothing.
        let later = Playback {
            number: 4,
            ..PLAYBACK
        };
        for drafts in [playing(None), playing(Some(later))] {
            let facts = Facts::for_test(&settings, &drafts, READY);
            assert_eq!(
                samples(&facts, SamplesFor::Play(PLAYBACK), Some(audio.clone())),
                Vec::new()
            );
            assert_eq!(
                samples(&facts, SamplesFor::Play(PLAYBACK), None),
                Vec::new()
            );
        }
    }

    #[test]
    fn a_retrys_text_replaces_the_words_only_while_the_retry_is_wanted_and_the_retry_ends_either_way()
     {
        let settings = Settings::default();
        let wanted = retrying(&[ENTRY]);
        let facts = Facts::for_test(&settings, &wanted, READY);
        assert_eq!(
            retried(&facts, ENTRY, Ok("a ferry at dawn".to_owned())),
            vec![
                Effect::ApplyRetry {
                    id: ENTRY,
                    heard: "a ferry at dawn".to_owned()
                },
                Effect::EndRetry(ENTRY)
            ]
        );
        assert_eq!(
            retried(&facts, ENTRY, Err(TranscribeError::Cancelled)),
            vec![Effect::EndRetry(ENTRY)]
        );
        // Abandoned meanwhile: its text is not applied.
        let abandoned = retrying(&[]);
        let facts = Facts::for_test(&settings, &abandoned, READY);
        assert_eq!(
            retried(&facts, ENTRY, Ok("a ferry at dawn".to_owned())),
            vec![Effect::EndRetry(ENTRY)]
        );
    }

    #[test]
    fn only_the_end_of_the_playback_still_wanted_ends_it() {
        let settings = Settings::default();
        let wanted = playing(Some(PLAYBACK));
        let facts = Facts::for_test(&settings, &wanted, READY);
        for report in [
            PlaybackReport::Finished,
            PlaybackReport::Stopped,
            PlaybackReport::Failed(PlaybackFailure::TooLong),
        ] {
            assert_eq!(
                playback(&facts, PLAYBACK, report),
                vec![Effect::PlaybackEnded],
                "{report:?}"
            );
        }
        assert_eq!(
            playback(&facts, PLAYBACK, PlaybackReport::Started),
            Vec::new()
        );
        let earlier = Playback {
            number: 2,
            ..PLAYBACK
        };
        assert_eq!(
            playback(&facts, earlier, PlaybackReport::Stopped),
            Vec::new()
        );
    }
}
