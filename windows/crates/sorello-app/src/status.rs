//! The app's state line, from the facts the composition holds: a pure function, read by every window that shows it.

use sorello_core::{EngineFailure, EngineReadiness, MicrophoneState};
use sorello_model::{DownloadFailure, DownloadState};
use sorello_ui::status::{
    AppStatus, Download, DownloadProblem, MicrophoneAccess, ModelProblem, ModelStatus,
    ShortcutsState,
};
use sorello_win_shortcuts::{PauseReason, ShortcutStatus};

/// The facts the state line is made of, each as its one owner last reported it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StatusFacts {
    /// The engine's readiness; `Preparing` until it first says otherwise, since the app prepares at launch.
    pub engine: EngineReadiness,
    /// The model download.
    pub download: DownloadState,
    /// The whole download's size, from the pin (ruling U15).
    pub model_size: u64,
    /// The microphone's access as the session last showed it ([`microphone_access`]).
    pub microphone: MicrophoneAccess,
    /// The keyboard hook's status; `None` until it has started and said.
    pub shortcuts: Option<ShortcutStatus>,
}

/// The app's status.
///
/// A model the engine found missing, or damaged, is `Missing` with the download's state whenever a download has
/// been started or has failed, since downloading is then the way out; a damaged model nobody is downloading is
/// `Damaged`, with the download's size from the pin (ruling A19). A model the engine could not load, or lost to a
/// recogniser's panic (`Stopped`, ruling E27), is `Failed` whatever the download says. A download that has just
/// installed the model shows `Preparing` until the engine answers.
/// Shortcuts that have not reported yet count as working: they start with the UI and report before anything shows.
pub fn app_status(facts: &StatusFacts) -> AppStatus {
    let missing = |download| ModelStatus::Missing {
        size: facts.model_size,
        download,
    };
    let model = match (facts.engine, facts.download) {
        (EngineReadiness::Ready, _) => ModelStatus::Ready,
        (EngineReadiness::Failed(EngineFailure::LoadFailed), _) => {
            ModelStatus::Failed(ModelProblem::CouldNotLoad)
        }
        (EngineReadiness::Failed(EngineFailure::RecogniserPanicked), _) => {
            ModelStatus::Failed(ModelProblem::Stopped)
        }
        (EngineReadiness::Preparing, _) | (_, DownloadState::Installed) => ModelStatus::Preparing,
        (_, DownloadState::Downloading { received }) => missing(Download::Downloading { received }),
        (_, DownloadState::Failed(failure)) => missing(Download::Failed(problem(failure))),
        (EngineReadiness::Failed(EngineFailure::ModelCorrupt), DownloadState::Absent) => {
            ModelStatus::Damaged {
                size: facts.model_size,
            }
        }
        (EngineReadiness::Failed(EngineFailure::ModelMissing), DownloadState::Absent) => {
            missing(Download::NotStarted)
        }
    };
    let shortcuts = match facts.shortcuts {
        None | Some(ShortcutStatus::Running) => ShortcutsState::Working,
        Some(ShortcutStatus::Unavailable) => ShortcutsState::Unavailable,
        Some(ShortcutStatus::Paused(PauseReason::SecureDesktop)) => {
            ShortcutsState::PausedSecureDesktop
        }
        Some(ShortcutStatus::Paused(PauseReason::ElevatedApp)) => ShortcutsState::PausedElevatedApp,
    };
    AppStatus {
        model,
        microphone: facts.microphone,
        shortcuts,
    }
}

const fn problem(failure: DownloadFailure) -> DownloadProblem {
    match failure {
        DownloadFailure::Connection => DownloadProblem::Connection,
        DownloadFailure::Server => DownloadProblem::Server,
        DownloadFailure::Check => DownloadProblem::Check,
        DownloadFailure::Disk => DownloadProblem::Disk,
    }
}

/// The microphone's access as the status line says it, from what the session knows (ruling A2): a capture that
/// opened is allowed, one Windows refused is blocked, and before either it is unknown.
pub const fn microphone_access(state: MicrophoneState) -> MicrophoneAccess {
    match state {
        MicrophoneState::Unknown => MicrophoneAccess::Unknown,
        MicrophoneState::Opened => MicrophoneAccess::Allowed,
        MicrophoneState::Denied => MicrophoneAccess::Blocked,
    }
}
