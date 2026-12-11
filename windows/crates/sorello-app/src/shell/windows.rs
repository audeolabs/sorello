//! The windows as Rune's handles drive them: the [`Ui`] the surface gives every value and request to once the shell
//! has built them. Each call queues to Rune's loop and returns; none waits for the UI thread.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rune::{AppHandle, Tray, TraySpec};
use sorello_design::pill::Display;
use sorello_ui::main_window::{MainValue, MainWindow};
use sorello_ui::pill::{Appearance, PillValue};
use sorello_ui::setup::{SetupValue, SetupWindow};
use sorello_ui::tray::TrayValue;

use super::menu::{self, Drawn};
use super::overlays::Overlays;
use super::surface::Ui;
use crate::app::Window;
use crate::platform::Look;

/// Whether menu labels double their `&`: Windows' menus take a lone one as the next letter's underline.
const MNEMONICS: bool = cfg!(windows);

/// The handles, and what to do as a window comes forward.
pub(super) struct RuneWindows {
    pub(super) main: AppHandle<MainWindow>,
    pub(super) setup: AppHandle<SetupWindow>,
    pub(super) tray: Arc<RuneTray>,
    pub(super) overlays: Arc<Mutex<Overlays>>,
    /// Run on the UI thread as the main window or setup is opened or brought forward, with the window: the app reads
    /// the keyboard layout again (ruling A12), and launch at login, the local time's offset and setup's place
    /// (`Sorello::window_shown`).
    pub(super) opened: Arc<dyn Fn(Window) + Send + Sync>,
}

impl RuneWindows {
    fn overlays(&self) -> MutexGuard<'_, Overlays> {
        self.overlays.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The tray icon, once made, and what it was drawn for. Its menu and its icon change from any thread.
pub(super) struct RuneTray {
    tray: Mutex<Option<Tray>>,
    look: Arc<dyn Look>,
    drawn: Mutex<Drawn>,
}

impl RuneTray {
    /// The tray's spec for `value`'s menu, every click opening it (ruling W5), drawn for the primary monitor's scale
    /// and the taskbar's theme now; and the tray that keeps it once made (`made`).
    pub(super) fn spec(
        id: &str,
        name: &str,
        value: &TrayValue,
        look: Arc<dyn Look>,
    ) -> (TraySpec, RuneTray) {
        let drawn = Drawn {
            scale: rune::primary_display_scale().map_or(1.0, f64::from),
            light: look.light_taskbar(),
        };
        let spec = TraySpec::new(id, name, menu::icon(drawn.scale, drawn.light))
            .tooltip(name)
            .menu(menu::items(value, MNEMONICS))
            .menu_on_primary_click(true);
        let tray = RuneTray {
            tray: Mutex::new(None),
            look,
            drawn: Mutex::new(drawn),
        };
        (spec, tray)
    }

    /// Keeps the tray Rune made (`None`: the system has no tray, or refused it; the app runs on without one).
    pub(super) fn made(&self, tray: Option<Tray>) {
        *self.tray.lock().unwrap_or_else(PoisonError::into_inner) = tray;
    }

    /// Draws the icon again if the taskbar's theme or the primary monitor's scale changed since it was drawn. Rune
    /// passes neither change on, so this runs whenever the menu opens and whenever its value changes. The scale is
    /// Rune's reading of the primary monitor's effective DPI, which on Windows works on any thread.
    pub(super) fn refresh(&self) {
        let mut drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        let scale = rune::primary_display_scale().map(f64::from);
        if let Some(now) = menu::redraw(*drawn, scale, self.look.light_taskbar())
            && let Some(tray) = self
                .tray
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
            && tray.set_icon(menu::icon(now.scale, now.light)).is_ok()
        {
            *drawn = now;
        }
    }

    /// Takes the icon off the notification area now.
    pub(super) fn remove(&self) {
        let tray = self
            .tray
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(tray);
    }
}

impl Ui for RuneWindows {
    fn main(&mut self, value: MainValue) {
        self.main.update_if(move |window, _| window.set(value));
    }

    fn setup(&mut self, value: SetupValue) {
        self.setup
            .update_if(move |window, tx| window.set(value, tx));
    }

    fn tray(&mut self, value: TrayValue) {
        self.tray.refresh();
        if let Some(tray) = self
            .tray
            .tray
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            tray.set_menu(menu::items(&value, MNEMONICS));
        }
    }

    fn pill(&mut self, value: PillValue, display: Option<Display>, appearance: Appearance) {
        self.overlays().show(value, display, appearance);
    }

    fn open(&mut self, window: Window) {
        match window {
            Window::Main(section) => {
                let opened = Arc::clone(&self.opened);
                self.main.update(move |window, _| {
                    if let Some(section) = section {
                        window.show_section(section);
                    }
                    opened(Window::Main(section));
                });
                self.main.open();
                self.main.focus();
            }
            Window::Setup => {
                let opened = Arc::clone(&self.opened);
                self.setup.update_if(move |_, _| {
                    opened(Window::Setup);
                    false
                });
                self.setup.open();
                self.setup.focus();
            }
        }
    }

    fn close_setup(&mut self) {
        self.setup.close();
    }

    fn quit(&mut self) {
        self.overlays().hide();
        self.main.quit();
    }
}
