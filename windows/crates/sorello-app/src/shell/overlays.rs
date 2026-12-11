//! The pill's three overlays in Rune (rulings U5, U11, U12, U16): one that draws and lets every click through, and
//! the Stop and Cancel controls, each a small window that takes clicks without taking focus.
//!
//! Rune decides whether it can show a transparent overlay when it first makes one: an overlay that cannot be made
//! on the GPU (no Direct3D 12 with DirectComposition) reports `Unavailable`, and the three are made again on Rune's
//! CPU renderer. If that fails too, the pill is gone and dictation goes on without it; the tray is then the only sign
//! of the app (U12). The Stop control is made when the loop starts (ruling A34), so Rune has answered before the
//! first pill value, and the shell, which checks at each pill value, draws even the first pill on the renderer that
//! works.

use std::sync::mpsc::Sender;
use std::time::Duration;

use rune::{
    App, AppHandle, Availability, DisplayTarget, KeyPolicy, OverlayHandle, OverlayInput,
    OverlayOptions, OverlayPlacement, OverlaySpec, RendererKind,
};
use sorello_design::Rect;
use sorello_design::pill::Display;
use sorello_ui::main_window::MainWindow;
use sorello_ui::pill::{
    self, Appearance, ControlKind, LevelFeed, Pill, PillControl, PillEvent, PillInput, PillValue,
};

use super::place::{OverlayOp, Part, Screen, Target, place, primary};

/// How long a hidden pill keeps its window and GPU surface before giving them back.
const RELEASE_AFTER: Duration = Duration::from_secs(60);

/// What the overlays are drawn with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Renderer {
    /// Rune's GPU renderer, through DirectComposition: the first choice.
    Gpu,
    /// Rune's CPU renderer, through a layered window: after the GPU could not show them.
    Cpu,
    /// Nothing: neither could. The pill is not drawn.
    Gone,
}

/// What the overlays are drawn with once Rune reported `availability` for them: an overlay that cannot be shown
/// moves them from the GPU to the CPU, and from the CPU to nothing. Nothing else changes the renderer, and nothing
/// moves it back.
pub(crate) fn after(renderer: Renderer, availability: Availability) -> Renderer {
    match (renderer, availability) {
        (Renderer::Gpu, Availability::Unavailable) => Renderer::Cpu,
        (Renderer::Cpu, Availability::Unavailable) => Renderer::Gone,
        (renderer, _) => renderer,
    }
}

/// What makes the overlays again.
struct Build {
    app: AppHandle<MainWindow>,
    feed: LevelFeed,
    events: Sender<PillEvent>,
}

/// The three overlays and what they are drawn with.
pub(crate) struct Overlays {
    pill: OverlayHandle<Pill>,
    stop: OverlayHandle<PillControl>,
    cancel: OverlayHandle<PillControl>,
    renderer: Renderer,
    build: Build,
}

/// Nowhere: the display a pill starts with until it is first shown, which always gives it one.
const NOWHERE: Display = Display {
    work_area: Rect::new(0.0, 0.0, 0.0, 0.0),
    scale: 1.0,
};

impl Overlays {
    /// The three overlays on the GPU, hidden, registered with `app` before its loop runs. The pill reads the voice
    /// from `feed` and reports on `events`.
    pub(crate) fn new(
        app: &mut App<MainWindow>,
        feed: LevelFeed,
        events: Sender<PillEvent>,
    ) -> Overlays {
        let pill = app.overlay(
            pill_spec(RendererKind::Gpu),
            Pill::new(NOWHERE, feed.clone(), events.clone()),
        );
        let stop = app.overlay(
            control_spec(ControlKind::Stop, RendererKind::Gpu),
            PillControl::new(ControlKind::Stop, events.clone()),
        );
        let cancel = app.overlay(
            control_spec(ControlKind::Cancel, RendererKind::Gpu),
            PillControl::new(ControlKind::Cancel, events.clone()),
        );
        Overlays {
            pill,
            stop,
            cancel,
            renderer: Renderer::Gpu,
            build: Build {
                app: app.handle(),
                feed,
                events,
            },
        }
    }

    /// Moves to the next renderer if Rune could not show an overlay on this one, making the three again on it.
    /// Returns without waiting for the UI thread: Rune makes them on its loop.
    fn check(&mut self) {
        let unavailable = [
            self.pill.availability(),
            self.stop.availability(),
            self.cancel.availability(),
        ]
        .contains(&Availability::Unavailable);
        let next = after(
            self.renderer,
            if unavailable {
                Availability::Unavailable
            } else {
                Availability::Available
            },
        );
        if next == self.renderer {
            return;
        }
        self.renderer = next;
        self.pill.close();
        self.stop.close();
        self.cancel.close();
        if next == Renderer::Cpu {
            let kind = RendererKind::Cpu;
            let (feed, events) = (self.build.feed.clone(), self.build.events.clone());
            self.pill = self
                .build
                .app
                .overlay(move || (pill_spec(kind), Pill::new(NOWHERE, feed, events)));
            for (control, handle) in [
                (ControlKind::Stop, &mut self.stop),
                (ControlKind::Cancel, &mut self.cancel),
            ] {
                let events = self.build.events.clone();
                *handle = self.build.app.overlay(move || {
                    (
                        control_spec(control, kind),
                        PillControl::new(control, events),
                    )
                });
            }
        }
    }

    /// Shows `value` on `display` (the primary monitor when `None`) for `appearance`. A pill that is not hidden is
    /// placed on its display's top strip and its overlay shown first, so its entrance plays from its first visible
    /// frame; a hidden one stays where it is and leaves.
    pub(crate) fn show(
        &mut self,
        value: PillValue,
        display: Option<Display>,
        appearance: Appearance,
    ) {
        self.check();
        if self.renderer == Renderer::Gone {
            return;
        }
        let overlay = self.pill.clone();
        self.pill.update(move |pill, tx| {
            let was = pill.input().clone();
            let display = match (&value, display) {
                (PillValue::Hidden, _) => was.display,
                (_, Some(display)) => display,
                (_, None) => primary(&screens()).unwrap_or(was.display),
            };
            if value != PillValue::Hidden
                && (was.value == PillValue::Hidden || was.display != display)
            {
                put(&overlay, pill::window_rect(&display), &display);
            }
            pill.show(
                PillInput {
                    value,
                    display,
                    appearance,
                },
                tx,
            );
        });
    }

    /// Does `ops`, asked by one pill event, on the UI thread in the pill's own turn, so each reads the pill as it is
    /// then: a control is placed on the pill's display, and the pill is hidden at rest only if nothing has been
    /// shown since it came to rest.
    pub(crate) fn apply(&self, ops: Vec<OverlayOp>) {
        if self.renderer == Renderer::Gone {
            return;
        }
        let (pill, stop, cancel) = (self.pill.clone(), self.stop.clone(), self.cancel.clone());
        self.pill.update(move |state, _| {
            let display = state.input().display;
            for op in ops {
                match op {
                    OverlayOp::Show(Part::Stop, rect) => put(&stop, rect, &display),
                    OverlayOp::Show(Part::Cancel, rect) => put(&cancel, rect, &display),
                    OverlayOp::Show(Part::Pill, rect) => put(&pill, rect, &display),
                    OverlayOp::Hide(Part::Stop) => stop.hide(),
                    OverlayOp::Hide(Part::Cancel) => cancel.hide(),
                    OverlayOp::Hide(Part::Pill) => {
                        if state.input().value == PillValue::Hidden {
                            pill.hide();
                        }
                    }
                }
            }
        });
    }

    /// Hides all three at once: the app is quitting.
    pub(crate) fn hide(&self) {
        self.pill.hide();
        self.stop.hide();
        self.cancel.hide();
    }
}

/// The drawing overlay: click-through, never focused, drawing `PillMotion`'s frame at its own clock.
pub(super) fn pill_spec(renderer: RendererKind) -> OverlaySpec<Pill> {
    OverlaySpec::new("pill", (1.0, 1.0), pill::view)
        .poll(pill::poll)
        .options(OverlayOptions {
            keys: KeyPolicy::None,
            input: OverlayInput::None,
            ..OverlayOptions::default()
        })
        .renderer(renderer)
        .release_gpu_after(RELEASE_AFTER)
}

/// A control's window: takes every click on it, never focused. Stop's is made, hidden, when the loop starts and is
/// kept (ruling A34): Rune lists the monitors only through a window it has made, and a launch at sign-in opens none,
/// so without it the first pill could not be placed on a second monitor; and Rune says then, before any pill, whether
/// the GPU can draw an overlay (U12). It has no `release_gpu_after`, so it stays made.
pub(super) fn control_spec(kind: ControlKind, renderer: RendererKind) -> OverlaySpec<PillControl> {
    let name = match kind {
        ControlKind::Stop => "pill-stop",
        ControlKind::Cancel => "pill-cancel",
    };
    OverlaySpec::new(name, (1.0, 1.0), pill::control_view)
        .options(OverlayOptions {
            keys: KeyPolicy::None,
            input: OverlayInput::All,
            prewarm: kind == ControlKind::Stop,
            ..OverlayOptions::default()
        })
        .renderer(renderer)
}

/// The monitors Rune lists now. On the UI thread only: elsewhere Rune lists none.
fn screens() -> Vec<Screen<rune::DisplayId>> {
    rune::displays()
        .into_iter()
        .filter_map(|display| {
            Some(Screen {
                id: display.id.clone()?,
                position: display.position,
                size: display.size,
                work_area: display.work_area(),
                scale: display.scale,
                primary: display.primary,
            })
        })
        .collect()
}

/// Places `overlay` on `rect`, given in `display`'s coordinates, and shows it. On the UI thread.
fn put<T: 'static>(overlay: &OverlayHandle<T>, rect: Rect, display: &Display) {
    let placement = place(rect, display, &screens());
    overlay.set_display(match placement.target {
        Target::Screen(id) => DisplayTarget::Id(id),
        Target::Primary => DisplayTarget::Primary,
    });
    let [x, y, width, height] = placement.rect;
    overlay.set_placement(Some(OverlayPlacement::Rect {
        x,
        y,
        width,
        height,
    }));
    overlay.show();
}
