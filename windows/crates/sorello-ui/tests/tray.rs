//! The tray menu's rows and the tray icon's pixels (ui.md, 3.1 and 3.2). Windows draws both; these tests hold what
//! Sorello hands it.

use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};
use sorello_ui::status::{
    AppStatus, Download, DownloadProblem, MicrophoneAccess, ModelProblem, ModelStatus, Remedy,
    ShortcutsState,
};
use sorello_ui::tray::{TrayCommand, TrayRow, TrayValue, tray_icon, tray_icon_size};

fn right_ctrl() -> KeyCombo {
    let modifier = Modifier {
        name: ModifierName::Ctrl,
        side: Some(Side::Right),
    };
    KeyCombo::new(vec![modifier], None).expect("not empty")
}

fn ctrl_alt_space() -> KeyCombo {
    let either = |name| Modifier { name, side: None };
    let space = KeyName {
        label: "Space".into(),
        spoken: "Space".into(),
    };
    KeyCombo::new(
        vec![either(ModifierName::Ctrl), either(ModifierName::Alt)],
        Some(space),
    )
    .expect("not empty")
}

fn value(status: AppStatus) -> TrayValue {
    TrayValue {
        app_name: "Sorello Dev".into(),
        status,
        hold: Some(right_ctrl()),
        toggle: Some(ctrl_alt_space()),
        paste_again: None,
        has_last_dictation: true,
    }
}

fn command(command: TrayCommand, title: &str, keys: Option<&str>, enabled: bool) -> TrayRow {
    TrayRow::Command {
        command,
        title: title.into(),
        keys: keys.map(str::to_string),
        enabled,
    }
}

/// Every command, so a test can go through them all.
const COMMANDS: [TrayCommand; 9] = [
    TrayCommand::Remedy(Remedy::RetryModel),
    TrayCommand::Remedy(Remedy::DownloadModel),
    TrayCommand::Remedy(Remedy::OpenMicrophone),
    TrayCommand::OpenShortcuts,
    TrayCommand::CopyLastDictation,
    TrayCommand::OpenDictionary,
    TrayCommand::OpenRunLog,
    TrayCommand::OpenSettings,
    TrayCommand::Quit,
];

fn every_status() -> Vec<AppStatus> {
    let missing = |download| ModelStatus::Missing {
        size: 105_299_804,
        download,
    };
    let models = [
        ModelStatus::Ready,
        ModelStatus::Preparing,
        ModelStatus::Damaged { size: 105_299_804 },
        ModelStatus::Failed(ModelProblem::CouldNotLoad),
        ModelStatus::Failed(ModelProblem::Stopped),
        missing(Download::NotStarted),
        missing(Download::Downloading { received: 1 }),
        missing(Download::Failed(DownloadProblem::Connection)),
    ];
    let microphones = [
        MicrophoneAccess::Allowed,
        MicrophoneAccess::Blocked,
        MicrophoneAccess::Unknown,
    ];
    let shortcuts = [
        ShortcutsState::Working,
        ShortcutsState::Unavailable,
        ShortcutsState::PausedSecureDesktop,
        ShortcutsState::PausedElevatedApp,
    ];
    let mut all = Vec::new();
    for model in models {
        for microphone in microphones {
            for shortcuts in shortcuts {
                all.push(AppStatus {
                    model,
                    microphone,
                    shortcuts,
                });
            }
        }
    }
    all
}

#[test]
fn a_ready_menu_reads_from_the_state_to_quit() {
    assert_eq!(
        value(AppStatus::READY).rows(),
        [
            TrayRow::State("Ready"),
            TrayRow::Separator,
            TrayRow::Heading("Shortcuts"),
            command(
                TrayCommand::OpenShortcuts,
                "Hold to Talk",
                Some("Right Ctrl"),
                true
            ),
            command(
                TrayCommand::OpenShortcuts,
                "Tap to Toggle",
                Some("Ctrl+Alt+Space"),
                true
            ),
            command(
                TrayCommand::OpenShortcuts,
                "Paste Again",
                Some("Not set"),
                true
            ),
            TrayRow::Separator,
            command(
                TrayCommand::CopyLastDictation,
                "Copy Last Dictation",
                None,
                true
            ),
            TrayRow::Separator,
            command(TrayCommand::OpenDictionary, "Dictionary", None, true),
            command(TrayCommand::OpenRunLog, "Run Log", None, true),
            command(TrayCommand::OpenSettings, "Settings\u{2026}", None, true),
            command(TrayCommand::Quit, "Quit Sorello Dev", None, true),
        ]
    );
}

#[test]
fn the_state_that_has_a_remedy_offers_it_under_the_state_line() {
    let cases = [
        (
            ModelStatus::Failed(ModelProblem::CouldNotLoad),
            MicrophoneAccess::Allowed,
            "Speech model unavailable",
            Remedy::RetryModel,
            "Retry",
        ),
        (
            ModelStatus::Failed(ModelProblem::Stopped),
            MicrophoneAccess::Allowed,
            "Speech model stopped",
            Remedy::RetryModel,
            "Retry",
        ),
        (
            ModelStatus::Damaged { size: 1 },
            MicrophoneAccess::Allowed,
            "Speech model damaged",
            Remedy::DownloadModel,
            "Download\u{2026}",
        ),
        (
            ModelStatus::Missing {
                size: 1,
                download: Download::NotStarted,
            },
            MicrophoneAccess::Allowed,
            "Speech model not downloaded",
            Remedy::DownloadModel,
            "Download\u{2026}",
        ),
        (
            ModelStatus::Ready,
            MicrophoneAccess::Blocked,
            "Microphone access needed",
            Remedy::OpenMicrophone,
            "Fix\u{2026}",
        ),
    ];
    for (model, microphone, state, remedy, title) in cases {
        let rows = value(AppStatus {
            model,
            microphone,
            ..AppStatus::READY
        })
        .rows();
        assert_eq!(
            rows[..3],
            [
                TrayRow::State(state),
                command(TrayCommand::Remedy(remedy), title, None, true),
                TrayRow::Separator,
            ],
            "{state}"
        );
    }
}

#[test]
fn the_state_line_is_the_one_every_screen_shows_and_its_remedy_follows_it() {
    for status in every_status() {
        let line = status.line();
        let rows = value(status).rows();
        assert_eq!(rows[0], TrayRow::State(line.text), "{status:?}");
        let remedy = match &rows[1] {
            TrayRow::Command {
                command: TrayCommand::Remedy(remedy),
                enabled,
                ..
            } => {
                assert!(enabled, "a remedy can always be chosen: {status:?}");
                Some(*remedy)
            }
            _ => None,
        };
        assert_eq!(remedy, line.remedy, "{status:?}");
        let remedies = rows
            .iter()
            .filter(|row| {
                matches!(
                    row,
                    TrayRow::Command {
                        command: TrayCommand::Remedy(_),
                        ..
                    }
                )
            })
            .count();
        assert!(remedies <= 1, "{status:?}");
    }
}

#[test]
fn every_state_keeps_the_same_rows_below_its_line() {
    let below = |status| {
        let rows = value(status).rows();
        let first_separator = rows
            .iter()
            .position(|r| *r == TrayRow::Separator)
            .expect("a separator");
        rows[first_separator..].to_vec()
    };
    let ready = below(AppStatus::READY);
    for status in every_status() {
        assert_eq!(below(status), ready, "{status:?}");
    }
}

#[test]
fn copy_last_dictation_is_unavailable_until_there_is_one() {
    let mut without = value(AppStatus::READY);
    without.has_last_dictation = false;
    let copy = |v: &TrayValue| {
        v.rows()
            .into_iter()
            .find(|row| {
                matches!(
                    row,
                    TrayRow::Command {
                        command: TrayCommand::CopyLastDictation,
                        ..
                    }
                )
            })
            .expect("a copy row")
    };
    assert_eq!(
        copy(&without),
        command(
            TrayCommand::CopyLastDictation,
            "Copy Last Dictation",
            None,
            false
        )
    );
    assert_eq!(
        copy(&value(AppStatus::READY)),
        command(
            TrayCommand::CopyLastDictation,
            "Copy Last Dictation",
            None,
            true
        )
    );
    let others_enabled = |v: &TrayValue| {
        v.rows()
            .into_iter()
            .filter(|row| {
                matches!(row, TrayRow::Command { command, enabled: true, .. }
                    if *command != TrayCommand::CopyLastDictation)
            })
            .count()
    };
    assert_eq!(
        others_enabled(&without),
        others_enabled(&value(AppStatus::READY)),
        "only Copy depends on the last dictation"
    );
}

#[test]
fn each_shortcut_shows_its_keys_as_windows_writes_them_or_not_set() {
    let shortcut_rows = |v: TrayValue| -> Vec<(String, Option<String>)> {
        v.rows()
            .into_iter()
            .filter_map(|row| match row {
                TrayRow::Command {
                    command: TrayCommand::OpenShortcuts,
                    title,
                    keys,
                    enabled: true,
                } => Some((title, keys)),
                _ => None,
            })
            .collect()
    };
    let unset = TrayValue {
        hold: None,
        toggle: None,
        paste_again: None,
        ..value(AppStatus::READY)
    };
    let pair = |t: &str, k: &str| (t.to_string(), Some(k.to_string()));
    assert_eq!(
        shortcut_rows(unset),
        [
            pair("Hold to Talk", "Not set"),
            pair("Tap to Toggle", "Not set"),
            pair("Paste Again", "Not set"),
        ]
    );
    let swapped = TrayValue {
        hold: Some(ctrl_alt_space()),
        toggle: None,
        paste_again: Some(right_ctrl()),
        ..value(AppStatus::READY)
    };
    assert_eq!(
        shortcut_rows(swapped),
        [
            pair("Hold to Talk", "Ctrl+Alt+Space"),
            pair("Tap to Toggle", "Not set"),
            pair("Paste Again", "Right Ctrl"),
        ]
    );
}

#[test]
fn quit_names_the_app_it_is_given() {
    let named = TrayValue {
        app_name: "Sorello".into(),
        ..value(AppStatus::READY)
    };
    assert_eq!(
        named.rows().last(),
        Some(&command(TrayCommand::Quit, "Quit Sorello", None, true))
    );
}

#[test]
fn separators_only_ever_part_two_groups() {
    for status in every_status() {
        for has_last_dictation in [false, true] {
            let rows = TrayValue {
                has_last_dictation,
                ..value(status)
            }
            .rows();
            assert_ne!(rows.first(), Some(&TrayRow::Separator));
            assert_ne!(rows.last(), Some(&TrayRow::Separator));
            assert!(
                rows.windows(2)
                    .all(|pair| !(pair[0] == TrayRow::Separator && pair[1] == TrayRow::Separator)),
                "{status:?}"
            );
            assert_eq!(rows.iter().filter(|r| **r == TrayRow::Separator).count(), 3);
        }
    }
}

#[test]
fn a_command_s_id_names_it_and_nothing_else() {
    for command in COMMANDS {
        assert_eq!(TrayCommand::from_id(command.id()), Some(command));
    }
    let mut ids: Vec<&str> = COMMANDS.iter().map(|c| c.id()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), COMMANDS.len(), "ids are distinct");
    assert!(ids.iter().all(|id| !id.is_empty()));
    for unknown in ["", "quit ", "Quit", "tray/", "tray/unknown"] {
        assert_eq!(TrayCommand::from_id(unknown), None, "{unknown:?}");
    }
}

#[test]
fn every_command_is_offered_in_some_state() {
    let mut seen = Vec::new();
    for status in every_status() {
        for row in value(status).rows() {
            if let TrayRow::Command { command, .. } = row
                && !seen.contains(&command)
            {
                seen.push(command);
            }
        }
    }
    for command in COMMANDS {
        assert!(seen.contains(&command), "{command:?} is never offered");
    }
}

#[test]
fn a_small_icon_is_sixteen_pixels_at_100_percent_and_grows_with_the_dpi() {
    let sizes: Vec<u32> = [96, 120, 144, 168, 192, 216, 240, 288, 336, 384, 432, 480]
        .into_iter()
        .map(tray_icon_size)
        .collect();
    assert_eq!(sizes, [16, 20, 24, 28, 32, 36, 40, 48, 56, 64, 72, 80]);
    // A custom scale rounds to the nearest pixel, as Windows' own arithmetic does.
    assert_eq!(tray_icon_size(106), 18);
    assert_eq!(tray_icon_size(100), 17);
}

/// The alpha channel of an icon.
fn alpha(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect()
}

#[test]
fn the_icon_is_white_on_a_dark_taskbar_and_black_on_a_light_one() {
    for size in [16, 20, 24, 32, 48] {
        let dark = tray_icon(size, false);
        let light = tray_icon(size, true);
        let pixels = (size * size * 4) as usize;
        assert_eq!(dark.len(), pixels, "{size}");
        assert_eq!(light.len(), pixels, "{size}");
        for (d, l) in dark.as_chunks::<4>().0.iter().zip(light.as_chunks::<4>().0) {
            if d[3] > 0 {
                assert_eq!(d[..3], [255, 255, 255], "{size}");
            }
            if l[3] > 0 {
                assert_eq!(l[..3], [0, 0, 0], "{size}");
            }
        }
        assert_eq!(
            alpha(&dark),
            alpha(&light),
            "the same shape on both: {size}"
        );
    }
}

#[test]
fn the_mark_spans_the_icon_s_width_centred_in_its_height() {
    for size in [16u32, 20, 24, 28, 32, 40, 48, 64] {
        let a = alpha(&tray_icon(size, false));
        let side = size as usize;
        let column_inked = |x: usize| (0..side).any(|y| a[y * side + x] > 0);
        let row_inked = |y: usize| (0..side).any(|x| a[y * side + x] > 0);
        assert!(column_inked(0), "touches the left edge at {size}");
        assert!(column_inked(side - 1), "touches the right edge at {size}");
        let top = (0..side).find(|&y| row_inked(y)).expect("some ink");
        let bottom = side - 1 - (0..side).rev().find(|&y| row_inked(y)).expect("some ink");
        assert!(top > 0 && bottom > 0, "clear above and below at {size}");
        assert!(
            top.abs_diff(bottom) <= 1,
            "centred at {size}: {top} above, {bottom} below"
        );
        assert!(a.contains(&255), "the aurora dot is solid at {size}");
    }
}

#[test]
fn no_size_gives_no_pixels() {
    assert!(tray_icon(0, false).is_empty());
}
