//! The tray menu's rows and the tray icon's pixels (ui.md, 3.1 and 3.2). Windows draws both: the menu is a Win32
//! pop-up menu and the icon a bitmap, so this module hands over plain values and holds no Rune handle. `sorello-app`
//! turns the rows into `rune::TrayItem`s each time the menu opens, maps a picked item's id back with
//! [`TrayCommand::from_id`], and gives `rune::Tray` the pixels of [`tray_icon`] at the size [`tray_icon_size`] says.
//!
//! The menu never shows dictated text. It is told only whether there is a last dictation to copy.

use crate::components::mark_pixels;
use crate::keys::KeyCombo;
use crate::status::{AppStatus, Remedy};
use crate::strings::{keys as key_words, shortcuts as shortcut_words, tray as words};

/// Everything the tray menu shows. `sorello-app` builds it from the session's view (whether there is a remembered
/// text, ruling S3), the shortcut bindings and the app's status, whenever the menu is about to open.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TrayValue {
    /// The app's name as the build gives it ("Sorello", "Sorello Dev"), for Quit.
    pub app_name: String,
    /// What the app is ready for; its line heads the menu.
    pub status: AppStatus,
    /// Hold to Talk's keys.
    pub hold: Option<KeyCombo>,
    /// Tap to Toggle's keys, `None` when it is not set.
    pub toggle: Option<KeyCombo>,
    /// Paste Again's keys, `None` when it is not set.
    pub paste_again: Option<KeyCombo>,
    /// Whether there is a last dictation to copy.
    pub has_last_dictation: bool,
}

/// What choosing a row asks the app to do.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TrayCommand {
    /// Mend the state line's problem: load the model again, or open General to download it or to see the
    /// microphone's access.
    Remedy(Remedy),
    /// Open the Shortcuts screen (any of the three shortcut rows).
    OpenShortcuts,
    /// Put the last dictation's text on the clipboard.
    CopyLastDictation,
    /// Open the Dictionary screen.
    OpenDictionary,
    /// Open the Run Log screen.
    OpenRunLog,
    /// Open the main window at the screen it last showed.
    OpenSettings,
    /// Quit the app.
    Quit,
}

/// One row of the tray menu, from the top.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TrayRow {
    /// The state line: words to read, never a command, so drawn unavailable.
    State(&'static str),
    /// A row that does something when chosen and `enabled`.
    Command {
        /// What it does.
        command: TrayCommand,
        /// Its words.
        title: String,
        /// The keys shown at its trailing edge, after a tab as Windows writes a menu's keys ("Ctrl+Alt+Space",
        /// "Not set"). Only the shortcut rows have them.
        keys: Option<String>,
        /// Whether it can be chosen now.
        enabled: bool,
    },
    /// A heading over the rows below it. Win32 menus have none, so it is drawn as an unavailable row.
    Heading(&'static str),
    /// A line between two groups of rows.
    Separator,
}

impl TrayValue {
    /// The menu, from the top: the state line and its remedy if it has one; the Shortcuts heading and the three
    /// shortcuts with their keys or "Not set" (each opens Shortcuts); Copy Last Dictation, unavailable without one;
    /// Dictionary, Run Log, Settings… and Quit. A separator parts each group from the next and nothing else. Every
    /// row but the state line and the heading is a command, and every command but Copy is always enabled.
    pub fn rows(&self) -> Vec<TrayRow> {
        let line = self.status.line();
        let mut rows = vec![TrayRow::State(line.text)];
        if let Some(remedy) = line.remedy {
            rows.push(command(TrayCommand::Remedy(remedy), remedy_title(remedy)));
        }
        rows.push(TrayRow::Separator);
        rows.push(TrayRow::Heading(words::SHORTCUTS));
        for (title, keys) in [
            (shortcut_words::HOLD_TO_TALK, &self.hold),
            (shortcut_words::TAP_TO_TOGGLE, &self.toggle),
            (shortcut_words::PASTE_AGAIN, &self.paste_again),
        ] {
            let keys = keys
                .as_ref()
                .map_or_else(|| key_words::NOT_SET.to_string(), KeyCombo::inline_label);
            rows.push(TrayRow::Command {
                command: TrayCommand::OpenShortcuts,
                title: title.to_string(),
                keys: Some(keys),
                enabled: true,
            });
        }
        rows.push(TrayRow::Separator);
        rows.push(TrayRow::Command {
            command: TrayCommand::CopyLastDictation,
            title: words::COPY_LAST_DICTATION.to_string(),
            keys: None,
            enabled: self.has_last_dictation,
        });
        rows.push(TrayRow::Separator);
        rows.push(command(TrayCommand::OpenDictionary, words::DICTIONARY));
        rows.push(command(TrayCommand::OpenRunLog, words::RUN_LOG));
        rows.push(command(TrayCommand::OpenSettings, words::SETTINGS));
        rows.push(command(TrayCommand::Quit, &words::quit(&self.app_name)));
        rows
    }
}

/// An enabled command without keys.
fn command(command: TrayCommand, title: &str) -> TrayRow {
    TrayRow::Command {
        command,
        title: title.to_string(),
        keys: None,
        enabled: true,
    }
}

fn remedy_title(remedy: Remedy) -> &'static str {
    match remedy {
        Remedy::RetryModel => words::RETRY,
        Remedy::DownloadModel => words::DOWNLOAD,
        Remedy::OpenMicrophone => words::FIX,
    }
}

/// Every command with its id, the one table both directions read.
const IDS: [(TrayCommand, &str); 9] = [
    (TrayCommand::Remedy(Remedy::RetryModel), "tray/retry-model"),
    (
        TrayCommand::Remedy(Remedy::DownloadModel),
        "tray/download-model",
    ),
    (
        TrayCommand::Remedy(Remedy::OpenMicrophone),
        "tray/open-microphone",
    ),
    (TrayCommand::OpenShortcuts, "tray/shortcuts"),
    (TrayCommand::CopyLastDictation, "tray/copy-last-dictation"),
    (TrayCommand::OpenDictionary, "tray/dictionary"),
    (TrayCommand::OpenRunLog, "tray/run-log"),
    (TrayCommand::OpenSettings, "tray/settings"),
    (TrayCommand::Quit, "tray/quit"),
];

impl TrayCommand {
    /// The menu item's id: fixed, distinct for each command, never empty. The three shortcut rows share
    /// [`TrayCommand::OpenShortcuts`]'s.
    pub fn id(self) -> &'static str {
        IDS.iter()
            .find(|(command, _)| *command == self)
            .map_or("", |(_, id)| id)
    }

    /// The command whose [`id`](Self::id) is `id`, or `None` for any other string.
    pub fn from_id(id: &str) -> Option<TrayCommand> {
        IDS.iter()
            .find(|(_, known)| *known == id)
            .map(|(command, _)| *command)
    }
}

/// The ink's weight in the tray icon: the Mac's own menu-bar weight. A little heavier than the mark's, so the small
/// dots read at 16 pixels, and light enough that the five stay apart (above about 1.41 neighbours touch).
const TRAY_WEIGHT: f32 = 1.12;

/// The side in pixels of a small icon at `dpi`, which is what Windows' notification area draws a tray icon at: 16
/// at 96 DPI (100 %), 20 at 120, 24 at 144, 32 at 192, and in general 16 × `dpi` / 96 rounded to the nearest
/// pixel, the arithmetic of `GetSystemMetricsForDpi(SM_CXSMICON, dpi)`.
///
/// `sorello-app` asks it with the effective DPI of the monitor that holds the notification area (the primary
/// monitor's, `GetDpiForMonitor(.., MDT_EFFECTIVE_DPI)`), not with the system DPI, and gives `rune::Tray` only the
/// one bitmap of that size: Rune picks among several by the system DPI, which stays at its sign-in value when the
/// primary monitor's scale changes later.
pub fn tray_icon_size(dpi: u32) -> u32 {
    let scaled = u64::from(dpi) * 16 + 48;
    u32::try_from(scaled / 96).unwrap_or(u32::MAX)
}

/// The tray icon: `size_px` × `size_px` pixels of straight (not premultiplied) RGBA, rows from the top, as
/// `rune::TrayIcon::rgba` takes them. The mark spans the square's width at the tray's weight, centred in its height, all
/// in one ink: white on a dark taskbar, black on a light one (`light_taskbar`, Windows' `SystemUsesLightTheme`), so
/// the app redraws it when that setting changes. Both inks give the same alpha. A `size_px` of 0 gives no bytes.
pub fn tray_icon(size_px: u32, light_taskbar: bool) -> Vec<u8> {
    let ink = if light_taskbar {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    };
    mark_pixels(size_px, ink, TRAY_WEIGHT)
}
