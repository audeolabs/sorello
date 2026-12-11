//! The tray, the pure half (rulings U8, U19, W5): the menu's rows as Rune's items, what each tray event asks for,
//! and the icon's pixels at the notification area's size.

use rune::{TrayEvent, TrayIcon, TrayItem};
use sorello_ui::tray::{TrayCommand, TrayRow, TrayValue, tray_icon, tray_icon_size};

/// The id of the state line's row. Drawn unavailable, so never picked.
pub(crate) const STATE_ID: &str = "tray/state";
/// The id of a heading's row. Drawn unavailable, so never picked.
pub(crate) const HEADING_ID: &str = "tray/heading";

/// The menu `value` shows, as Rune's items, in `TrayValue::rows`' order. A command's id is
/// [`TrayCommand::id`]; its keys follow its title after a tab, which Windows draws at the menu's trailing edge.
/// With `mnemonics` (Windows, whose menus take `&` as the next letter's underline), every `&` in a label is
/// doubled so it shows as itself.
pub(crate) fn items(value: &TrayValue, mnemonics: bool) -> Vec<TrayItem> {
    let label = |text: &str| {
        if mnemonics {
            text.replace('&', "&&")
        } else {
            text.to_owned()
        }
    };
    value
        .rows()
        .into_iter()
        .map(|row| match row {
            TrayRow::State(text) => TrayItem::action(STATE_ID, label(text)).enabled(false),
            TrayRow::Heading(text) => TrayItem::action(HEADING_ID, label(text)).enabled(false),
            TrayRow::Command {
                command,
                title,
                keys,
                enabled,
            } => {
                let text = match keys {
                    Some(keys) => format!("{}\t{}", label(&title), label(&keys)),
                    None => label(&title),
                };
                TrayItem::action(command.id(), text).enabled(enabled)
            }
            TrayRow::Separator => TrayItem::Separator,
        })
        .collect()
}

/// What a tray event asks of the shell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TrayAction {
    /// A command was picked: the app does it.
    Command(TrayCommand),
    /// The menu is about to open: the icon is drawn again if the taskbar's theme changed.
    Opening,
    /// Nothing: a row that is not a command, or an event the shell does not use.
    Ignore,
}

/// What `event` asks. With the menu opened by every click (ruling W5, `TraySpec::menu_on_primary_click`), a primary
/// click never arrives on its own; if it did, it is ignored rather than guessed at.
pub(crate) fn action(event: &TrayEvent) -> TrayAction {
    match event {
        TrayEvent::Menu(id) => {
            TrayCommand::from_id(id).map_or(TrayAction::Ignore, TrayAction::Command)
        }
        TrayEvent::MenuOpened => TrayAction::Opening,
        _ => TrayAction::Ignore,
    }
}

/// The tray icon for a notification area at `scale` (the primary monitor's: Windows draws the tray there) on a
/// light or dark taskbar: one bitmap, [`tray_icon_size`] pixels square at that scale's DPI, so Windows never scales
/// it. A scale that is not a positive finite number is 100 %.
pub(crate) fn icon(scale: f64, light_taskbar: bool) -> TrayIcon {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    // At most 64 (MAX_SCALE in `sorello-win-shell`) × 96, well inside u32.
    let dpi = (scale.min(64.0) * 96.0).round() as u32;
    let size = tray_icon_size(dpi);
    TrayIcon::rgba(size, size, tray_icon(size, light_taskbar))
}

/// What the tray icon was last drawn for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Drawn {
    /// The primary monitor's scale.
    pub(crate) scale: f64,
    /// Whether the taskbar was light.
    pub(crate) light: bool,
}

/// What the icon is drawn for now, when it must be drawn again: the taskbar's theme or the primary monitor's scale
/// changed since `drawn`. A scale that could not be read (`None`) keeps the one drawn.
pub(crate) fn redraw(drawn: Drawn, scale: Option<f64>, light: bool) -> Option<Drawn> {
    let now = Drawn {
        scale: scale.unwrap_or(drawn.scale),
        light,
    };
    (now != drawn).then_some(now)
}
