//! The main window (ui.md, 4.1 and 4.2): a sidebar of sections with the state line at its foot, and the selected
//! section's page.
//!
//! Its Rune state is a [`MainWindow`]. `sorello-app` makes it with the first [`MainValue`] and the sending end of
//! a channel, registers [`view`] and [`on_key`], replaces the value whole with [`MainWindow::set`] (from
//! `AppHandle::update_if`) whenever anything it shows changes, and handles every [`MainAction`] that arrives on the
//! channel. Which section is shown, and what is being typed, are the window's own.

use std::sync::mpsc::Sender;

use rune::{Cx, El, Key, KeyEvent, Tx, col, el, row, text};

use crate::components::status_label_styled;
use crate::glyph::Glyph;
use crate::screens::{about, dictionary, general, rules, run_log, shortcuts};
use crate::status::AppStatus;
use crate::strings::main_window as words;
use crate::theme::{self, alpha, metrics, text as style};

/// A section of the main window, in the sidebar's order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Section {
    /// General (Ctrl+1).
    General,
    /// Shortcuts (Ctrl+2).
    Shortcuts,
    /// Dictionary (Ctrl+3).
    Dictionary,
    /// Rules (Ctrl+4).
    Rules,
    /// Run Log (Ctrl+5).
    RunLog,
    /// About (Ctrl+6).
    About,
}

impl Section {
    /// Every section, in order.
    pub const ALL: [Section; 6] = [
        Section::General,
        Section::Shortcuts,
        Section::Dictionary,
        Section::Rules,
        Section::RunLog,
        Section::About,
    ];

    /// Its name in the sidebar.
    pub fn title(self) -> &'static str {
        match self {
            Section::General => words::GENERAL,
            Section::Shortcuts => words::SHORTCUTS,
            Section::Dictionary => words::DICTIONARY,
            Section::Rules => words::RULES,
            Section::RunLog => words::RUN_LOG,
            Section::About => words::ABOUT,
        }
    }

    /// The key of its page and everything on it (`"general"`).
    pub fn key(self) -> &'static str {
        match self {
            Section::General => "general",
            Section::Shortcuts => "shortcuts",
            Section::Dictionary => "dictionary",
            Section::Rules => "rules",
            Section::RunLog => "run-log",
            Section::About => "about",
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            Section::General => Glyph::Settings,
            Section::Shortcuts => Glyph::Keyboard,
            Section::Dictionary => Glyph::Book,
            Section::Rules => Glyph::Rules,
            Section::RunLog => Glyph::History,
            Section::About => Glyph::Info,
        }
    }
}

/// Everything the main window shows, replaced whole.
#[derive(Clone, PartialEq, Debug)]
pub struct MainValue {
    /// The app's state: the sidebar's line, General's model and microphone rows.
    pub status: AppStatus,
    /// General.
    pub general: general::GeneralValue,
    /// Shortcuts.
    pub shortcuts: shortcuts::ShortcutsValue,
    /// Dictionary.
    pub dictionary: dictionary::DictionaryValue,
    /// Rules.
    pub rules: rules::RulesValue,
    /// Run Log.
    pub run_log: run_log::RunLogValue,
    /// About.
    pub about: about::AboutValue,
}

/// What the user did in the main window, by section.
#[derive(Clone, PartialEq, Debug)]
pub enum MainAction {
    /// On General.
    General(general::GeneralAction),
    /// On Shortcuts.
    Shortcuts(shortcuts::ShortcutsAction),
    /// On Dictionary.
    Dictionary(dictionary::DictionaryAction),
    /// On Rules.
    Rules(rules::RulesAction),
    /// On the Run Log.
    RunLog(run_log::RunLogAction),
    /// On About.
    About(about::AboutAction),
}

/// What each section keeps for itself: drafts being typed, which row is being edited. One field per section that
/// keeps anything, each owned by its screen's module.
#[derive(Debug, Default)]
pub(crate) struct Local {
    pub dictionary: dictionary::Local,
    pub rules: rules::Local,
    pub run_log: run_log::Local,
}

/// The main window's Rune state.
#[derive(Debug)]
pub struct MainWindow {
    value: MainValue,
    section: Section,
    actions: Sender<MainAction>,
    pub(crate) local: Local,
}

impl MainWindow {
    /// The window showing `value` at General, reporting on `actions`.
    pub fn new(value: MainValue, actions: Sender<MainAction>) -> Self {
        MainWindow {
            value,
            section: Section::General,
            actions,
            local: Local::default(),
        }
    }

    /// Replaces the value. Returns whether it changed, for `AppHandle::update_if`.
    pub fn set(&mut self, value: MainValue) -> bool {
        if value == self.value {
            return false;
        }
        // Each value is observed as it arrives, not only the last one drawn: see `dictionary::Local::observe`.
        self.local.dictionary.observe(&value.dictionary);
        self.local.rules.observe(&value.rules);
        self.value = value;
        true
    }

    /// The value shown now.
    pub fn value(&self) -> &MainValue {
        &self.value
    }

    /// Shows `section`: the user chose it, or the tray asked for it.
    ///
    /// Leaving Shortcuts while a recorder is listening cancels that recording, so no key the user presses on
    /// another screen is taken for a new shortcut. Leaving About while a notice is shown asks to close it, so it is
    /// not there again on coming back.
    pub fn show_section(&mut self, section: Section) {
        if self.section == Section::Shortcuts && section != Section::Shortcuts {
            for kind in self.value.shortcuts.listening() {
                self.report(shortcuts::ShortcutsAction::CancelRecording(kind));
            }
        }
        if self.section == Section::About
            && section != Section::About
            && self.value.about.shown.is_some()
        {
            self.report(about::AboutAction::CloseNotice);
        }
        self.section = section;
    }

    /// The section shown now.
    pub fn section(&self) -> Section {
        self.section
    }

    /// Reports `action` to `sorello-app`. Never waits. A closed channel (the app is quitting) drops it.
    pub fn report(&self, action: impl Into<MainAction>) {
        let _ = self.actions.send(action.into());
    }
}

/// The main window's poll, which the app registers with the window. It lets a screen change with time alone:
/// today, the Run Log's "Copied" going back to "Copy". Returns whether the view must be drawn again.
pub fn poll(w: &mut MainWindow, clock: f64, tx: &mut Tx) -> bool {
    run_log::poll(w, clock, tx)
}

/// The main window's view: sidebar, rule, page.
pub fn view(w: &MainWindow, _cx: &mut Cx<MainWindow>) -> El {
    let page = match w.section {
        Section::General => general::view(w),
        Section::Shortcuts => shortcuts::view(w),
        Section::Dictionary => dictionary::view(w),
        Section::Rules => rules::view(w),
        Section::RunLog => run_log::view(w),
        Section::About => about::view(w),
    };
    row()
        .key("main")
        // Where a screen's dialog is laid, so it covers the sidebar as well as the page.
        .overlay_target("main-window")
        .w_full()
        .h_full()
        .fill(theme::screen())
        .child(sidebar(w))
        .child(
            el().w(1.0)
                .h_full()
                .fill(theme::ink_alpha(alpha::SEPARATOR)),
        )
        .child(col().grow(1.0).h_full().min_w(0.0).child(page))
}

fn sidebar(w: &MainWindow) -> El {
    let mut items = col()
        .key("sidebar/items")
        .gap(2.0)
        .role("tablist")
        .label(words::SECTIONS);
    for section in Section::ALL {
        items = items.child(sidebar_item(section, section == w.section));
    }
    // Up and Down move through the sections while the sidebar has focus.
    let items = items.on_key(|w: &mut MainWindow, event: &KeyEvent, _: &mut Tx| {
        let step: isize = match event.key {
            Key::Up => -1,
            Key::Down => 1,
            _ => return false,
        };
        let index = Section::ALL
            .iter()
            .position(|s| *s == w.section)
            .unwrap_or(0) as isize;
        let next = (index + step).clamp(0, Section::ALL.len() as isize - 1) as usize;
        w.show_section(Section::ALL[next]);
        true
    });
    let line = w.value.status.line();
    col()
        .key("sidebar")
        .w(metrics::SIDEBAR_WIDTH)
        .h_full()
        .px(10.0)
        .pt(16.0)
        .pb(16.0)
        .child(items)
        .child(el().grow(1.0))
        .child(
            status_label_styled(
                "sidebar/status",
                line.indicator,
                line.text,
                style::SIDEBAR_STATUS,
                // The Mac's snapshots draw the sidebar's indicator as large as a row's (docs/ui.md, 1.4, says 7).
                8.0,
            )
            .px(10.0),
        )
}

fn sidebar_item(section: Section, selected: bool) -> El {
    let ink = if selected {
        theme::ink()
    } else {
        theme::secondary()
    };
    let font = if selected {
        theme::body(13.0, 600.0)
    } else {
        style::SIDEBAR_ITEM
    };
    let mut item = row()
        .key(format!("sidebar/{}", section.key()))
        .h(30.0)
        .px(10.0)
        .radius(7.0)
        .center_y()
        .role("tab")
        .label(section.title())
        .a11y_selected(selected)
        .focusable(true)
        .focus_ring(1.0, 0.0, theme::ink_alpha(0.5))
        .child(row().w(18.0).center().child(section.glyph().el(13.0, ink)))
        .child(el().w(10.0))
        .child(text(section.title()).font(font).color(ink).a11y_hidden())
        .on_press(move |w: &mut MainWindow| w.show_section(section));
    item = if selected {
        item.fill(theme::ink_alpha(alpha::SELECTION))
    } else {
        item.hover_fill(theme::ink_alpha(alpha::HOVER))
    };
    item
}

/// The main window's keys: Ctrl+1 to Ctrl+6 choose a section. Register it with `AppSpec::on_key`.
pub fn on_key(w: &mut MainWindow, event: &KeyEvent, _tx: &mut Tx) -> bool {
    if let Key::Command(c) = &event.key
        && let Some(digit) = c.to_digit(10)
        && let Some(section) = Section::ALL.get((digit as usize).wrapping_sub(1))
    {
        w.show_section(*section);
        return true;
    }
    false
}

macro_rules! from_action {
    ($($section:ident :: $action:ident => $variant:ident),* $(,)?) => {$(
        impl From<$section::$action> for MainAction {
            fn from(action: $section::$action) -> Self {
                MainAction::$variant(action)
            }
        }
    )*};
}

from_action! {
    general::GeneralAction => General,
    shortcuts::ShortcutsAction => Shortcuts,
    dictionary::DictionaryAction => Dictionary,
    rules::RulesAction => Rules,
    run_log::RunLogAction => RunLog,
    about::AboutAction => About,
}
