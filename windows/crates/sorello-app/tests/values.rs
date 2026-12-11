//! The composition's pure mappings, from what the session and the app know to what the windows draw: the pill's
//! value and the app's status. No model, no thread.

use std::time::{Duration, Instant};

use sorello_app::{StatusFacts, app_status, microphone_access, pill_value};
use sorello_core::{
    DictationId, EngineFailure, EngineReadiness, MicrophoneState, PillContent, WaitReason,
};
use sorello_model::{DownloadFailure, DownloadState};
use sorello_ui::pill::{PillValue, Waiting};
use sorello_ui::status::{
    Download, DownloadProblem, MicrophoneAccess, ModelProblem, ModelStatus, ShortcutsState,
};
use sorello_win_shortcuts::{PauseReason, ShortcutStatus};

const SIZE: u64 = 105_693_539;

fn facts(engine: EngineReadiness, download: DownloadState) -> StatusFacts {
    StatusFacts {
        engine,
        download,
        model_size: SIZE,
        microphone: MicrophoneAccess::Unknown,
        shortcuts: None,
    }
}

#[test]
fn the_model_line_follows_the_engine_and_the_download() {
    use DownloadState::{Absent, Downloading, Failed, Installed};
    use EngineReadiness::{Failed as EngineFailed, Preparing, Ready};
    let missing = EngineFailed(EngineFailure::ModelMissing);
    let damaged = EngineFailed(EngineFailure::ModelCorrupt);
    let unloadable = EngineFailed(EngineFailure::LoadFailed);
    let panicked = EngineFailed(EngineFailure::RecogniserPanicked);
    let cases = [
        (Ready, Installed, ModelStatus::Ready),
        (Preparing, Absent, ModelStatus::Preparing),
        (Preparing, Installed, ModelStatus::Preparing),
        (
            missing,
            Absent,
            ModelStatus::Missing {
                size: SIZE,
                download: Download::NotStarted,
            },
        ),
        (
            missing,
            Downloading { received: 7 },
            ModelStatus::Missing {
                size: SIZE,
                download: Download::Downloading { received: 7 },
            },
        ),
        (
            missing,
            Failed(DownloadFailure::Disk),
            ModelStatus::Missing {
                size: SIZE,
                download: Download::Failed(DownloadProblem::Disk),
            },
        ),
        // The download has just installed the model; the engine has not answered yet.
        (missing, Installed, ModelStatus::Preparing),
        // A damaged model carries the download's size from the pin (rulings U15, A19).
        (damaged, Absent, ModelStatus::Damaged { size: SIZE }),
        // A damaged model being downloaded again shows the download.
        (
            damaged,
            Downloading { received: 3 },
            ModelStatus::Missing {
                size: SIZE,
                download: Download::Downloading { received: 3 },
            },
        ),
        (
            unloadable,
            Installed,
            ModelStatus::Failed(ModelProblem::CouldNotLoad),
        ),
        // A model lost to a recogniser's panic stopped (ruling E27), whatever the download says.
        (
            panicked,
            Installed,
            ModelStatus::Failed(ModelProblem::Stopped),
        ),
        (panicked, Absent, ModelStatus::Failed(ModelProblem::Stopped)),
    ];
    for (engine, download, expected) in cases {
        assert_eq!(
            app_status(&facts(engine, download)).model,
            expected,
            "{engine:?} with {download:?}"
        );
    }
}

#[test]
fn the_shortcuts_line_follows_the_hook() {
    let cases = [
        (None, ShortcutsState::Working),
        (Some(ShortcutStatus::Running), ShortcutsState::Working),
        (
            Some(ShortcutStatus::Unavailable),
            ShortcutsState::Unavailable,
        ),
        (
            Some(ShortcutStatus::Paused(PauseReason::SecureDesktop)),
            ShortcutsState::PausedSecureDesktop,
        ),
        (
            Some(ShortcutStatus::Paused(PauseReason::ElevatedApp)),
            ShortcutsState::PausedElevatedApp,
        ),
    ];
    for (status, expected) in cases {
        let mut facts = facts(EngineReadiness::Ready, DownloadState::Installed);
        facts.shortcuts = status;
        assert_eq!(app_status(&facts).shortcuts, expected, "{status:?}");
    }
}

#[test]
fn the_pill_counts_from_the_press_and_names_the_dictation_by_the_sessions_id() {
    use sorello_core::{DictationStyle, Listening, TriggerMode};
    let first = Instant::now();
    let listening = |id, since, mode| {
        PillContent::Listening(Listening {
            id: DictationId::new(id),
            mode,
            style: DictationStyle::Plain,
            since,
        })
    };
    let value = pill_value(
        &listening(7, first, TriggerMode::Hold),
        first + Duration::from_millis(1500),
    );
    let PillValue::Listening(shown) = value else {
        panic!("{value:?}");
    };
    assert_eq!(shown.dictation, 7);
    assert!((shown.elapsed - 1.5).abs() < 1e-9);
    assert!(!shown.toggle);

    // The same dictation become hands-free keeps its id (ruling A3: the session numbers, the app does not).
    let value = pill_value(&listening(7, first, TriggerMode::Toggle), first);
    assert!(matches!(value, PillValue::Listening(l) if l.dictation == 7 && l.toggle));

    assert_eq!(
        pill_value(&PillContent::Waiting(WaitReason::PreparingModel), first),
        PillValue::Waiting(Waiting::PreparingModel)
    );

    // A clock that reads before the press counts from zero, never below.
    let second = first + Duration::from_secs(5);
    let value = pill_value(&listening(8, second, TriggerMode::Hold), first);
    assert!(matches!(value, PillValue::Listening(l) if l.dictation == 8 && l.elapsed == 0.0));
}

#[test]
fn the_microphone_line_follows_what_the_session_knows() {
    for (state, expected) in [
        (MicrophoneState::Unknown, MicrophoneAccess::Unknown),
        (MicrophoneState::Opened, MicrophoneAccess::Allowed),
        (MicrophoneState::Denied, MicrophoneAccess::Blocked),
    ] {
        assert_eq!(microphone_access(state), expected, "{state:?}");
    }
}
