//! The [`Surface`] the app thread draws through, and what it keeps until the windows exist.
//!
//! The app thread starts with [`Sorello::start`](crate::Sorello::start) and gives each window its first value at
//! once, before Rune has built anything: Rune builds a window's state from a first value, and only the app thread
//! makes one. So the surface keeps what it is given ([`Pending`]) until the shell attaches the real windows
//! ([`Shared::attach`]); the shell waits for the first values ([`Shared::first`]) to build them. From then on every
//! call goes straight to the windows. Nothing is dropped and nothing is given twice.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sorello_design::pill::Display;
use sorello_ui::main_window::MainValue;
use sorello_ui::pill::{Appearance, PillValue};
use sorello_ui::setup::SetupValue;
use sorello_ui::tray::TrayValue;

use super::place::reads_display;
use crate::app::{Surface, Window};
use crate::platform::Look;

/// The windows as the surface drives them: Rune's handles in the app, a recording in tests. Called with the
/// surface's lock held, on the app thread (or on the UI thread while the shell attaches it); no call may wait for
/// the UI thread.
pub(crate) trait Ui: Send {
    /// The main window's whole value.
    fn main(&mut self, value: MainValue);
    /// Setup's whole value.
    fn setup(&mut self, value: SetupValue);
    /// The tray menu's whole value.
    fn tray(&mut self, value: TrayValue);
    /// The pill's value, on `display` (the primary monitor when `None`), drawn for `appearance`.
    fn pill(&mut self, value: PillValue, display: Option<Display>, appearance: Appearance);
    /// Open `window` or bring it forward.
    fn open(&mut self, window: Window);
    /// Close setup.
    fn close_setup(&mut self);
    /// Hide the pill and end the UI's loop.
    fn quit(&mut self);
}

/// A request that is not a value: kept in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Request {
    /// [`Surface::open`].
    Open(Window),
    /// [`Surface::close_setup`].
    CloseSetup,
    /// [`Surface::quit`].
    Quit,
}

impl Request {
    fn send(self, ui: &mut dyn Ui) {
        match self {
            Request::Open(window) => ui.open(window),
            Request::CloseSetup => ui.close_setup(),
            Request::Quit => ui.quit(),
        }
    }
}

/// What was given before the windows existed: the latest value of each, and the requests in order.
#[derive(Default)]
pub(crate) struct Pending {
    main: Option<MainValue>,
    setup: Option<SetupValue>,
    tray: Option<TrayValue>,
    pill: Option<(PillValue, Option<Display>, Appearance)>,
    requests: Vec<Request>,
}

/// The first value of each window: what the shell builds them with.
#[derive(Debug)]
pub(crate) struct FirstValues {
    /// The main window's.
    pub(crate) main: MainValue,
    /// Setup's.
    pub(crate) setup: SetupValue,
    /// The tray menu's.
    pub(crate) tray: TrayValue,
}

enum Inner {
    Waiting(Box<Pending>),
    Attached(Box<dyn Ui>),
}

/// What the surface (on the app thread) and the shell (on the UI thread) share.
pub(crate) struct Shared {
    inner: Mutex<Inner>,
    given: Condvar,
}

impl Shared {
    /// Nothing given yet, no windows.
    pub(crate) fn new() -> Arc<Shared> {
        Arc::new(Shared {
            inner: Mutex::new(Inner::Waiting(Box::default())),
            given: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits at most `limit` until the main window, setup and the tray have each been given a value, and takes
    /// them: the windows are built with them, so they are not given again. `None` when they did not all come in
    /// time, or the windows are already attached.
    pub(crate) fn first(&self, limit: Duration) -> Option<FirstValues> {
        let deadline = Instant::now() + limit;
        let mut inner = self.lock();
        loop {
            let Inner::Waiting(pending) = &mut *inner else {
                return None;
            };
            if pending.main.is_some() && pending.setup.is_some() && pending.tray.is_some() {
                return Some(FirstValues {
                    main: pending.main.take()?,
                    setup: pending.setup.take()?,
                    tray: pending.tray.take()?,
                });
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            inner = self
                .given
                .wait_timeout(inner, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Sends every later call to `ui`, after giving it what is still pending: the main window's, setup's and the
    /// tray's latest values, then the pill's, then the requests in the order they came.
    pub(crate) fn attach(&self, mut ui: Box<dyn Ui>) {
        let mut inner = self.lock();
        if let Inner::Waiting(pending) = &mut *inner {
            let pending = std::mem::take(pending);
            if let Some(value) = pending.main {
                ui.main(value);
            }
            if let Some(value) = pending.setup {
                ui.setup(value);
            }
            if let Some(value) = pending.tray {
                ui.tray(value);
            }
            if let Some((value, display, appearance)) = pending.pill {
                ui.pill(value, display, appearance);
            }
            for request in pending.requests {
                request.send(ui.as_mut());
            }
        }
        *inner = Inner::Attached(ui);
    }

    /// Opens `window` (or brings it forward) once the windows are attached: the shell's first window.
    pub(crate) fn open(&self, window: Window) {
        self.request(Request::Open(window));
    }

    /// Does `request` on the windows, or keeps it, after any kept before it.
    fn request(&self, request: Request) {
        self.give(|slot| match slot {
            Slot::Ui(ui) => request.send(ui),
            Slot::Pending(pending) => pending.requests.push(request),
        });
    }

    /// Hands `give` the windows when they are attached, or what is pending.
    fn give(&self, give: impl FnOnce(Slot<'_>)) {
        let mut inner = self.lock();
        match &mut *inner {
            Inner::Attached(ui) => give(Slot::Ui(ui.as_mut())),
            Inner::Waiting(pending) => {
                give(Slot::Pending(pending));
                self.given.notify_all();
            }
        }
    }
}

/// Where a call goes: to the windows, or into what is pending.
enum Slot<'a> {
    Ui(&'a mut dyn Ui),
    Pending(&'a mut Pending),
}

/// The app thread's surface. It also decides which monitor the pill is on: the one in front, read again when the
/// pill comes out of hiding or a new dictation starts (ruling U3), with the system's appearance read at the same
/// moment.
pub(crate) struct ShellSurface {
    shared: Arc<Shared>,
    look: Arc<dyn Look>,
    shown: PillValue,
    display: Option<Display>,
    appearance: Appearance,
}

impl ShellSurface {
    /// A surface over `shared`, reading the desktop through `look`.
    pub(crate) fn new(shared: Arc<Shared>, look: Arc<dyn Look>) -> ShellSurface {
        ShellSurface {
            shared,
            look,
            shown: PillValue::Hidden,
            display: None,
            appearance: Appearance::default(),
        }
    }
}

impl Surface for ShellSurface {
    fn pill(&mut self, value: PillValue) {
        if reads_display(&self.shown, &value) {
            // A monitor that cannot be read leaves the pill where it was.
            self.display = self.look.display().or(self.display);
            self.appearance = self.look.appearance();
        }
        self.shown = value.clone();
        let (display, appearance) = (self.display, self.appearance);
        self.shared.give(|slot| match slot {
            Slot::Ui(ui) => ui.pill(value, display, appearance),
            Slot::Pending(pending) => pending.pill = Some((value, display, appearance)),
        });
    }

    fn main(&mut self, value: MainValue) {
        self.shared.give(|slot| match slot {
            Slot::Ui(ui) => ui.main(value),
            Slot::Pending(pending) => pending.main = Some(value),
        });
    }

    fn setup(&mut self, value: SetupValue) {
        self.shared.give(|slot| match slot {
            Slot::Ui(ui) => ui.setup(value),
            Slot::Pending(pending) => pending.setup = Some(value),
        });
    }

    fn tray(&mut self, value: TrayValue) {
        self.shared.give(|slot| match slot {
            Slot::Ui(ui) => ui.tray(value),
            Slot::Pending(pending) => pending.tray = Some(value),
        });
    }

    fn open(&mut self, window: Window) {
        self.shared.request(Request::Open(window));
    }

    fn close_setup(&mut self) {
        self.shared.request(Request::CloseSetup);
    }

    fn quit(&mut self) {
        self.shared.request(Request::Quit);
    }
}
