//! The app's state as everything that shows it reads it: the sidebar's state line, General, setup and the tray
//! menu. One value, [`AppStatus`], and one function from it to the line, [`AppStatus::line`], so the four never
//! disagree.

use crate::strings;

/// What the app is ready for. `sorello-app` builds it from the engine's readiness, the download's state, the last
/// thing the microphone said and the shortcut hook's status.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AppStatus {
    /// The speech model.
    pub model: ModelStatus,
    /// Whether Windows lets Sorello use the microphone, as far as the app knows.
    pub microphone: MicrophoneAccess,
    /// Whether the shortcuts work now.
    pub shortcuts: ShortcutsState,
}

/// The speech model's state. Every state that offers the download carries its size (rulings U15, A19).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModelStatus {
    /// Loaded and ready.
    Ready,
    /// On the PC and loading. Dictation works; transcripts wait for it.
    Preparing,
    /// Not on the PC, or on its way. `size` is the whole download in bytes, from the model's pin.
    Missing {
        /// Bytes in the whole download.
        size: u64,
        /// Where the download stands.
        download: Download,
    },
    /// On the PC, but a file does not match its pin, so it cannot be used. Downloading it again repairs it.
    Damaged {
        /// Bytes in the whole download, from the model's pin.
        size: u64,
    },
    /// Whole, but not usable now. Loading it again usually works.
    Failed(ModelProblem),
}

/// Why a whole model on the PC cannot be used now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModelProblem {
    /// It could not be loaded. Trying again usually works.
    CouldNotLoad,
    /// It loaded, then stopped: the speech engine failed unexpectedly and let it go (ruling E27). Loading it again
    /// brings it back.
    Stopped,
}

/// A missing model's download.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Download {
    /// Not started, or cancelled.
    NotStarted,
    /// Running, with the bytes on disk so far (never more than the size).
    Downloading {
        /// Bytes on disk so far.
        received: u64,
    },
    /// Stopped for a reason the user is told.
    Failed(DownloadProblem),
}

/// Why a download stopped, in the four ways the user is told.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DownloadProblem {
    /// No connection, or it dropped.
    Connection,
    /// The server did not provide the model.
    Server,
    /// What arrived did not pass its check.
    Check,
    /// Not enough free space.
    Disk,
}

/// Whether Windows lets Sorello use the microphone (ruling W1: Windows says only when a capture opens).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MicrophoneAccess {
    /// A capture has opened since the app started.
    Allowed,
    /// The last capture was refused by the privacy setting.
    Blocked,
    /// No capture has opened yet.
    Unknown,
}

/// Whether the shortcuts work now (the shortcut adapter's status).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShortcutsState {
    /// Working.
    Working,
    /// The keyboard hook could not be installed.
    Unavailable,
    /// Input goes to another desktop (a password prompt, the sign-in screen).
    PausedSecureDesktop,
    /// An app running as administrator is in front.
    PausedElevatedApp,
}

/// The state in one line, with its indicator and the command that mends it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StatusLine {
    /// What is said.
    pub text: &'static str,
    /// The dot or symbol before it.
    pub indicator: Indicator,
    /// What mends it, if anything does.
    pub remedy: Option<Remedy>,
}

/// A state's indicator (ui.md, 1.4, "Status indicator").
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Indicator {
    /// An aurora dot.
    Ready,
    /// A glacier dot that breathes.
    Preparing,
    /// A dim dot.
    Neutral,
    /// An ember warning.
    Problem,
}

/// The command that mends a state.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Remedy {
    /// Load the model again.
    RetryModel,
    /// Open General to download the model.
    DownloadModel,
    /// Open General to see the microphone's access.
    OpenMicrophone,
}

impl AppStatus {
    /// Everything ready: what the samples and most tests start from.
    pub const READY: AppStatus = AppStatus {
        model: ModelStatus::Ready,
        microphone: MicrophoneAccess::Allowed,
        shortcuts: ShortcutsState::Working,
    };

    /// The state line: the first that applies of a model that failed or is damaged, a model that is missing (or
    /// downloading), a blocked microphone, shortcuts that do not work, paused shortcuts, a model preparing, and
    /// ready. A model that failed is mended by loading it again; a damaged one by downloading it again.
    pub fn line(&self) -> StatusLine {
        use strings::status as s;
        let line = |text, indicator, remedy| StatusLine {
            text,
            indicator,
            remedy,
        };
        match self.model {
            ModelStatus::Failed(problem) => {
                let text = match problem {
                    ModelProblem::CouldNotLoad => s::MODEL_UNAVAILABLE,
                    ModelProblem::Stopped => s::MODEL_STOPPED,
                };
                return line(text, Indicator::Problem, Some(Remedy::RetryModel));
            }
            ModelStatus::Damaged { .. } => {
                return line(
                    s::MODEL_DAMAGED,
                    Indicator::Problem,
                    Some(Remedy::DownloadModel),
                );
            }
            ModelStatus::Missing {
                download: Download::Downloading { .. },
                ..
            } => {
                return line(s::DOWNLOADING, Indicator::Preparing, None);
            }
            ModelStatus::Missing { .. } => {
                return line(
                    s::MODEL_MISSING,
                    Indicator::Problem,
                    Some(Remedy::DownloadModel),
                );
            }
            ModelStatus::Ready | ModelStatus::Preparing => {}
        }
        if self.microphone == MicrophoneAccess::Blocked {
            return line(
                s::MICROPHONE_BLOCKED,
                Indicator::Problem,
                Some(Remedy::OpenMicrophone),
            );
        }
        match self.shortcuts {
            ShortcutsState::Unavailable => {
                return line(s::SHORTCUTS_UNAVAILABLE, Indicator::Problem, None);
            }
            ShortcutsState::PausedSecureDesktop => {
                return line(s::SHORTCUTS_PAUSED, Indicator::Neutral, None);
            }
            ShortcutsState::PausedElevatedApp => {
                return line(s::SHORTCUTS_PAUSED_ELEVATED, Indicator::Neutral, None);
            }
            ShortcutsState::Working => {}
        }
        if self.model == ModelStatus::Preparing {
            return line(s::PREPARING, Indicator::Preparing, None);
        }
        line(s::READY, Indicator::Ready, None)
    }
}

/// Between a size's number and its unit: a no-break space, so a wrapped line never parts them (ruling U20).
const NUMBER_UNIT: char = '\u{a0}';

/// Whole megabytes of 10⁶ bytes, the same in every locale, never rounding what has arrived up: "138 MB", its space
/// a no-break space.
pub fn megabytes(bytes: u64) -> String {
    format!("{}{NUMBER_UNIT}MB", bytes / 1_000_000)
}

/// A download's size, rounded to the nearest whole megabyte: what a size to come is called ("138 MB", its space a
/// no-break space).
pub fn size_megabytes(bytes: u64) -> String {
    format!("{}{NUMBER_UNIT}MB", (bytes + 500_000) / 1_000_000)
}
