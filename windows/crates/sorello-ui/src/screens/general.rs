//! General (ui.md, 4.4): the speech model and its download, the microphone's access and choice, and the app's
//! switches. The pattern every screen follows: a value, an action enum, and `view(&MainWindow) -> El` built from
//! `components`, every handler reporting one action.

use rune::{El, PopupItem, PopupMenu, Tx, row, text};

use crate::components::{
    Button, ButtonSize, Group, Inset, Row, card, glacier_bar, indicator, menu_face, page,
    status_label, switch,
};
use crate::glyph::Glyph;
use crate::main_window::MainWindow;
use crate::status::{
    Download, DownloadProblem, Indicator, MicrophoneAccess, ModelProblem, ModelStatus, megabytes,
    size_megabytes,
};
use crate::strings::{general as words, main_window as titles};
use crate::theme::{self, text as style};

/// What General shows besides the app's status (which the main window's value carries).
#[derive(Clone, PartialEq, Debug)]
pub struct GeneralValue {
    /// The model's name, from its pin (`kea-b-0.1`).
    pub model_name: String,
    /// The microphones Windows lists, in the picker's order (the default first).
    pub microphones: Vec<Microphone>,
    /// The chosen microphone, or `None` for the system's default. One no longer listed shows as the default.
    pub selected_microphone: Option<MicrophoneId>,
    /// Open at sign-in, as Windows has it (not as last asked).
    pub open_at_sign_in: SignIn,
    /// Restore the clipboard after a paste.
    pub restore_clipboard: bool,
    /// Keep a Run Log.
    pub keep_run_log: bool,
}

/// A microphone Windows lists.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Microphone {
    /// What Sorello stores for it. Opaque.
    pub id: MicrophoneId,
    /// The name Windows shows; empty when Windows gave none.
    pub name: String,
    /// Whether it is Windows' default now.
    pub is_default: bool,
}

/// A microphone's opaque identifier, as the capture adapter gave it.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct MicrophoneId(pub String);

/// Open at sign-in, as Windows has it (the shell's `LoginItemState`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SignIn {
    /// Sorello opens at sign-in.
    On,
    /// It does not.
    Off,
    /// Its entry is there, but the user turned it off in Windows' Startup apps, which only they can change: the
    /// switch shows off and cannot be turned on here.
    OffInStartupApps,
    /// It cannot be read or changed: the switch shows off and cannot be used.
    Unavailable,
}

/// What the user did on General.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GeneralAction {
    /// Load the model again.
    RetryModel,
    /// Start (or restart) the model's download.
    DownloadModel,
    /// Stop the download; what arrived is kept.
    CancelDownload,
    /// Open Windows' microphone privacy settings (`ms-settings:privacy-microphone`).
    OpenMicrophoneSettings,
    /// Open Windows' Startup apps settings, the one place where sign-in turned off there can be turned on again
    /// (ruling U17). Offered only while sign-in is [`SignIn::OffInStartupApps`].
    OpenStartupApps,
    /// Use this microphone, or `None` for the system's default.
    SelectMicrophone(Option<MicrophoneId>),
    /// Turn opening at sign-in on or off.
    SetOpenAtSignIn(bool),
    /// Turn restoring the clipboard on or off.
    SetRestoreClipboard(bool),
    /// Turn the Run Log on or off.
    SetKeepRunLog(bool),
}

/// General's page.
pub(crate) fn view(w: &MainWindow) -> El {
    let value = &w.value().general;
    let status = w.value().status;
    page(
        "general",
        titles::GENERAL,
        None,
        [
            Group::new("general/model-group")
                .title(words::SPEECH_MODEL)
                .build(card(
                    "general/model-card",
                    Inset::Glyphs,
                    [model_row(&value.model_name, status.model)],
                )),
            Group::new("general/permissions-group")
                .title(words::PERMISSIONS)
                .build(card(
                    "general/permissions-card",
                    Inset::Glyphs,
                    [access_row(status.microphone)],
                )),
            Group::new("general/input-group")
                .title(words::INPUT)
                .build(card(
                    "general/input-card",
                    Inset::Glyphs,
                    [microphone_row(value)],
                )),
            Group::new("general/app-group")
                .title(words::APP)
                .build(card("general/app-card", Inset::Glyphs, app_rows(value))),
        ],
    )
}

fn report(action: GeneralAction) -> impl Fn(&mut MainWindow, &mut Tx) + 'static {
    move |w: &mut MainWindow, _: &mut Tx| w.report(action.clone())
}

/// A trailing pair: something that shows the state, then what to do about it.
fn trailing(parts: impl IntoIterator<Item = El>) -> El {
    row().gap(8.0).center_y().children(parts)
}

fn words_el(content: &'static str) -> El {
    text(content).font(style::STATUS).color(theme::ink())
}

fn model_row(name: &str, model: ModelStatus) -> El {
    let row = Row::new("general/model", name).glyph(Glyph::Chip);
    let retry = || {
        Button::primary("general/model/retry", words::RETRY)
            .size(ButtonSize::Compact)
            .help(words::RETRY_HELP)
            .build(report(GeneralAction::RetryModel))
    };
    let download = |label: &'static str, help: &'static str| {
        Button::primary("general/model/download", label)
            .size(ButtonSize::Compact)
            .help(help)
            .build(report(GeneralAction::DownloadModel))
    };
    let problem = || indicator(Indicator::Problem, 8.0);
    match model {
        ModelStatus::Ready => row
            .detail(words::MODEL_READY_DETAIL)
            .accessory(status_label(
                "general/model/state",
                Indicator::Ready,
                words::READY,
            )),
        ModelStatus::Preparing => row
            .detail(words::MODEL_PREPARING_DETAIL)
            .accessory(trailing([
                glacier_bar("general/model/bar", 72.0, None),
                words_el(words::PREPARING),
            ])),
        ModelStatus::Failed(ModelProblem::CouldNotLoad) => row
            .detail(words::MODEL_COULD_NOT_LOAD)
            .accessory(trailing([problem(), retry()])),
        ModelStatus::Failed(ModelProblem::Stopped) => row
            .detail(words::MODEL_STOPPED)
            .accessory(trailing([problem(), retry()])),
        ModelStatus::Damaged { size } => row
            .detail(words::model_damaged(&size_megabytes(size)))
            .accessory(trailing([
                problem(),
                download(words::DOWNLOAD, words::DOWNLOAD_HELP),
            ])),
        ModelStatus::Missing {
            size,
            download: Download::NotStarted,
        } => row
            .detail(words::model_not_downloaded(&size_megabytes(size)))
            .accessory(download(words::DOWNLOAD, words::DOWNLOAD_HELP)),
        ModelStatus::Missing {
            size,
            download: Download::Downloading { received },
        } => {
            let fraction = if size == 0 {
                0.0
            } else {
                received.min(size) as f64 / size as f64
            };
            row.detail(words::model_progress(
                &megabytes(received.min(size)),
                &size_megabytes(size),
            ))
            .accessory(trailing([
                glacier_bar("general/model/bar", 72.0, Some(fraction)),
                Button::quiet("general/model/cancel", words::CANCEL)
                    .help(words::CANCEL_HELP)
                    .build(report(GeneralAction::CancelDownload)),
            ]))
        }
        ModelStatus::Missing {
            size,
            download: Download::Failed(why),
        } => {
            let detail = match why {
                DownloadProblem::Connection => words::DOWNLOAD_CONNECTION.to_string(),
                DownloadProblem::Server => words::DOWNLOAD_SERVER.to_string(),
                DownloadProblem::Check => words::DOWNLOAD_CHECK.to_string(),
                DownloadProblem::Disk => words::download_disk(&size_megabytes(size)),
            };
            row.detail(detail).accessory(trailing([
                problem(),
                download(words::TRY_AGAIN, words::TRY_AGAIN_HELP),
            ]))
        }
    }
    .build()
}

fn access_row(access: MicrophoneAccess) -> El {
    let row = Row::new("general/microphone-access", words::MICROPHONE);
    match access {
        MicrophoneAccess::Allowed => row.glyph(Glyph::Mic).accessory(status_label(
            "general/microphone-access/state",
            Indicator::Ready,
            words::ALLOWED,
        )),
        MicrophoneAccess::Unknown => row.glyph(Glyph::Mic).accessory(status_label(
            "general/microphone-access/state",
            Indicator::Neutral,
            words::NOT_CHECKED,
        )),
        MicrophoneAccess::Blocked => row
            .glyph(Glyph::MicOff)
            .detail(words::MICROPHONE_BLOCKED_DETAIL)
            .accessory(trailing([
                indicator(Indicator::Problem, 8.0),
                Button::primary("general/microphone-access/open", words::OPEN_SETTINGS)
                    .size(ButtonSize::Compact)
                    .build(report(GeneralAction::OpenMicrophoneSettings)),
            ])),
    }
    .build()
}

/// The microphone that is shown chosen: the selected one if Windows lists it, otherwise none (the default).
fn chosen(value: &GeneralValue) -> Option<&Microphone> {
    let id = value.selected_microphone.as_ref()?;
    value.microphones.iter().find(|m| &m.id == id)
}

fn name_of(microphone: &Microphone) -> &str {
    if microphone.name.is_empty() {
        words::UNNAMED_MICROPHONE
    } else {
        &microphone.name
    }
}

fn microphone_row(value: &GeneralValue) -> El {
    let default = value.microphones.iter().find(|m| m.is_default);
    let (caption, shown) = match chosen(value) {
        Some(microphone) => (None, name_of(microphone).to_string()),
        None => (
            Some(words::DEFAULT),
            default.map_or(words::SYSTEM_DEFAULT, name_of).to_string(),
        ),
    };
    let ids: Vec<MicrophoneId> = value.microphones.iter().map(|m| m.id.clone()).collect();
    let menu = microphone_menu(value);
    let face = menu_face(
        "general/microphone/menu",
        words::MICROPHONE,
        caption,
        shown,
        true,
        move |_: &mut MainWindow, tx: &mut Tx| {
            let ids = ids.clone();
            tx.popup_menu(
                menu.clone(),
                "general/microphone/menu",
                move |w: &mut MainWindow, picked: Option<&str>, _: &mut Tx| {
                    let Some(picked) = picked else { return };
                    let choice = match picked.strip_prefix("microphone-") {
                        Some(index) => match index.parse::<usize>().ok().and_then(|i| ids.get(i)) {
                            Some(id) => Some(id.clone()),
                            None => return,
                        },
                        None => None,
                    };
                    w.report(GeneralAction::SelectMicrophone(choice));
                },
            );
        },
    );
    Row::new("general/microphone", words::MICROPHONE)
        .glyph(Glyph::Mic)
        .accessory(face)
        .build()
}

/// The microphone menu: the system's default first, a separator, then each microphone, the chosen one checked.
fn microphone_menu(value: &GeneralValue) -> PopupMenu {
    let chosen = chosen(value).map(|m| m.id.clone());
    let default_title = match value.microphones.iter().find(|m| m.is_default) {
        Some(default) => words::system_default(name_of(default)),
        None => words::SYSTEM_DEFAULT.to_string(),
    };
    let mut menu = PopupMenu::new()
        .item(PopupItem::new("default", default_title).checked(chosen.is_none()))
        .separator();
    for (index, microphone) in value.microphones.iter().enumerate() {
        menu = menu.item(
            PopupItem::new(format!("microphone-{index}"), name_of(microphone))
                .checked(Some(&microphone.id) == chosen.as_ref()),
        );
    }
    menu
}

fn app_rows(value: &GeneralValue) -> Vec<El> {
    let sign_in = value.open_at_sign_in;
    let (on, enabled, detail) = match sign_in {
        SignIn::On => (true, true, None),
        SignIn::Off => (false, true, None),
        SignIn::OffInStartupApps => (false, false, Some(words::SIGN_IN_OFF_IN_STARTUP_APPS)),
        SignIn::Unavailable => (false, false, Some(words::SIGN_IN_UNAVAILABLE)),
    };
    // Sign-in turned off in Startup apps can be turned on only there, so the row offers that page (ruling U17).
    let open_startup_apps = (sign_in == SignIn::OffInStartupApps).then(|| {
        Button::primary("general/open-at-sign-in/open", words::OPEN_SETTINGS)
            .size(ButtonSize::Compact)
            .help(words::OPEN_STARTUP_APPS_HELP)
            .build(report(GeneralAction::OpenStartupApps))
    });
    let switch_row = |key: &str,
                      title: &'static str,
                      glyph,
                      on: bool,
                      enabled,
                      detail: Option<&str>,
                      remedy: Option<El>,
                      action: fn(bool) -> GeneralAction| {
        let toggle = switch(
            format!("{key}/switch"),
            title,
            on,
            enabled,
            move |w: &mut MainWindow, _: &mut Tx| w.report(action(!on)),
        );
        Row::new(key, title)
            .glyph(glyph)
            .detail_opt(detail.map(str::to_string))
            .accessory(match remedy {
                Some(button) => trailing([button, toggle]),
                None => toggle,
            })
            .build()
    };
    vec![
        switch_row(
            "general/open-at-sign-in",
            words::OPEN_AT_SIGN_IN,
            Glyph::Power,
            on,
            enabled,
            detail,
            open_startup_apps,
            GeneralAction::SetOpenAtSignIn,
        ),
        switch_row(
            "general/restore-clipboard",
            words::RESTORE_CLIPBOARD,
            Glyph::Clipboard,
            value.restore_clipboard,
            true,
            None,
            None,
            GeneralAction::SetRestoreClipboard,
        ),
        switch_row(
            "general/keep-run-log",
            words::KEEP_RUN_LOG,
            Glyph::History,
            value.keep_run_log,
            true,
            None,
            None,
            GeneralAction::SetKeepRunLog,
        ),
    ]
}
