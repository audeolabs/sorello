//! General's scenes (ui.md, 8.3).

use sorello_ui::main_window::{self, MainValue, Section};
use sorello_ui::screens::general::{GeneralValue, Microphone, MicrophoneId, SignIn};
use sorello_ui::status::{
    AppStatus, Download, DownloadProblem, MicrophoneAccess, ModelProblem, ModelStatus,
};
use sorello_ui::theme::metrics;

use super::{main_window as window_with, model_size, sample as main_sample};
use crate::scene::{Scene, window};

/// General's part of the sample: two microphones, the default chosen, every switch on.
pub fn sample() -> GeneralValue {
    GeneralValue {
        model_name: "kea-b-0.1".to_string(),
        microphones: vec![
            Microphone {
                id: MicrophoneId("array".into()),
                name: "Microphone Array".into(),
                is_default: true,
            },
            Microphone {
                id: MicrophoneId("headset".into()),
                name: "Sample Headset".into(),
                is_default: false,
            },
        ],
        selected_microphone: None,
        open_at_sign_in: SignIn::On,
        restore_clipboard: true,
        keep_run_log: true,
    }
}

/// The height that shows General's last card and 28 DIP under it at the default width.
const HEIGHT: f32 = 560.0;

fn general(
    name: &str,
    size: (f32, f32),
    scale: f32,
    change: impl Fn(&mut MainValue) + 'static,
) -> Scene {
    window(
        name,
        size,
        scale,
        move || {
            let mut value = main_sample();
            change(&mut value);
            window_with(value, Section::General)
        },
        main_window::view,
        |_| {},
    )
}

fn missing(download: Download) -> ModelStatus {
    ModelStatus::Missing {
        size: model_size(),
        download,
    }
}

/// Every state the specification lists, at 2x; then the problems at the least size, and the ready state at 1x and
/// 1.5x to judge pixel snapping.
pub fn scenes() -> Vec<Scene> {
    let width = metrics::WINDOW.0;
    let at = |name: &str, change: fn(&mut MainValue)| general(name, (width, HEIGHT), 2.0, change);
    let problems = |v: &mut MainValue| {
        v.status = AppStatus {
            model: ModelStatus::Failed(ModelProblem::CouldNotLoad),
            microphone: MicrophoneAccess::Blocked,
            ..AppStatus::READY
        };
    };
    vec![
        at("main-general", |_| {}),
        at("main-general-problems", problems),
        at("main-general-preparing", |v| {
            v.status.model = ModelStatus::Preparing;
            v.status.microphone = MicrophoneAccess::Unknown;
        }),
        at("main-general-not-downloaded", |v| {
            v.status.model = missing(Download::NotStarted)
        }),
        at("main-general-downloading", |v| {
            v.status.model = missing(Download::Downloading {
                received: 62_400_000,
            });
        }),
        at("main-general-download-failed", |v| {
            v.status.model = missing(Download::Failed(DownloadProblem::Connection));
        }),
        at("main-general-download-full-disk", |v| {
            v.status.model = missing(Download::Failed(DownloadProblem::Disk));
        }),
        at("main-general-damaged", |v| {
            v.status.model = ModelStatus::Damaged { size: model_size() }
        }),
        at("main-general-stopped", |v| {
            v.status.model = ModelStatus::Failed(ModelProblem::Stopped)
        }),
        at("main-general-microphone-chosen", |v| {
            v.general.selected_microphone = Some(MicrophoneId("headset".into()));
        }),
        at("main-general-sign-in-startup-apps", |v| {
            v.general.open_at_sign_in = SignIn::OffInStartupApps
        }),
        at("main-general-switches-off", |v| {
            v.general.open_at_sign_in = SignIn::Off;
            v.general.restore_clipboard = false;
            v.general.keep_run_log = false;
        }),
        general("main-minimum-general", metrics::WINDOW_MIN, 2.0, problems),
        general("main-general-at-1x", metrics::WINDOW, 1.0, |_| {}),
        general("main-general-at-1.5x", metrics::WINDOW, 1.5, |_| {}),
    ]
}
