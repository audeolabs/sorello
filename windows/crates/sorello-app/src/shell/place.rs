//! Where the pill's overlays go: the pure half. The pill's geometry answers in the work area's coordinates
//! (`sorello-design`, ruling U6: DIPs in which the monitor's physical pixel `n` is at `n / scale`); Rune places an
//! overlay on one monitor, in points from that monitor's top-left. This module turns one into the other, says when
//! the pill reads the monitor in front again (ruling U3), and what each of the pill's events asks of the overlays.

use sorello_design::Rect;
use sorello_design::pill::Display;
use sorello_ui::pill::{PillEvent, PillValue};

/// One monitor as Rune lists it (`rune::Display`), with what placing an overlay needs. `Id` is Rune's `DisplayId`
/// in the app and a plain number in tests.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Screen<Id> {
    /// The monitor, for `DisplayTarget::Id`.
    pub(crate) id: Id,
    /// Its top-left corner, in physical pixels of the virtual screen.
    pub(crate) position: (i32, i32),
    /// Its size in physical pixels.
    pub(crate) size: (u32, u32),
    /// Its work area (the monitor less the taskbar), top-left corner and size, in the same pixels.
    pub(crate) work_area: ((i32, i32), (u32, u32)),
    /// Physical pixels per point.
    pub(crate) scale: f64,
    /// Whether it is the primary monitor.
    pub(crate) primary: bool,
}

/// Which monitor an overlay is placed on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target<Id> {
    /// This one.
    Screen(Id),
    /// The primary monitor, the rectangle taken as global points: used only when no listed monitor holds the
    /// display, which is exact only where every monitor has one scale.
    Primary,
}

/// Where an overlay goes, as Rune's `OverlayPlacement::Rect` takes it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placement<Id> {
    /// The monitor.
    pub(crate) target: Target<Id>,
    /// `[x, y, width, height]` in points from the target's top-left.
    pub(crate) rect: [f32; 4],
}

/// Where `rect`, given in `display`'s coordinates, goes among `screens`: on the monitor that holds the work area's
/// top-left pixel, moved to that monitor's origin. Its size is unchanged, since a point and a DIP are the same
/// length on one monitor. When no monitor holds it (the list is empty, or out of date), on the primary monitor at
/// `rect` as it is.
pub(crate) fn place<Id: Clone>(
    rect: Rect,
    display: &Display,
    screens: &[Screen<Id>],
) -> Placement<Id> {
    let scale = display.scale;
    let corner = (
        (display.work_area.x * scale).round(),
        (display.work_area.y * scale).round(),
    );
    let holds = |screen: &&Screen<Id>| {
        let (x, y) = (f64::from(screen.position.0), f64::from(screen.position.1));
        let (width, height) = (f64::from(screen.size.0), f64::from(screen.size.1));
        corner.0 >= x && corner.0 < x + width && corner.1 >= y && corner.1 < y + height
    };
    let size = [rect.width as f32, rect.height as f32];
    match screens.iter().find(holds) {
        Some(screen) => Placement {
            target: Target::Screen(screen.id.clone()),
            rect: [
                (rect.x - f64::from(screen.position.0) / scale) as f32,
                (rect.y - f64::from(screen.position.1) / scale) as f32,
                size[0],
                size[1],
            ],
        },
        None => Placement {
            target: Target::Primary,
            rect: [rect.x as f32, rect.y as f32, size[0], size[1]],
        },
    }
}

/// The primary monitor (or else the first listed) as the pill's geometry takes it: its work area divided by its
/// scale. `None` when nothing is listed. The pill goes there when the monitor in front cannot be read.
pub(crate) fn primary<Id>(screens: &[Screen<Id>]) -> Option<Display> {
    let screen = screens
        .iter()
        .find(|screen| screen.primary)
        .or_else(|| screens.first())?;
    let scale = if screen.scale.is_finite() && screen.scale > 0.0 {
        screen.scale
    } else {
        1.0
    };
    let ((x, y), (width, height)) = screen.work_area;
    Some(Display {
        work_area: Rect::new(
            f64::from(x) / scale,
            f64::from(y) / scale,
            f64::from(width) / scale,
            f64::from(height) / scale,
        ),
        scale,
    })
}

/// Whether showing `next` after `shown` reads the monitor in front again (ruling U3): when the pill comes out of
/// hiding, and when a new dictation starts listening. Otherwise the pill stays where it is, so it never jumps
/// between monitors while it shows one dictation.
pub(crate) fn reads_display(shown: &PillValue, next: &PillValue) -> bool {
    match (shown, next) {
        (_, PillValue::Hidden) => false,
        (PillValue::Hidden, _) => true,
        (PillValue::Listening(was), PillValue::Listening(now)) => was.dictation != now.dictation,
        (_, PillValue::Listening(_)) => true,
        _ => false,
    }
}

/// One of the pill's three overlays.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    /// The drawing overlay, click-through.
    Pill,
    /// The Stop control's window.
    Stop,
    /// The Cancel control's window.
    Cancel,
}

/// What a pill event asks of one overlay.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum OverlayOp {
    /// Place it on this rectangle, in the pill's display's coordinates, and show it.
    Show(Part, Rect),
    /// Hide it.
    Hide(Part),
}

/// Where a pill event goes.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum PillRoute {
    /// To the app: Stop and Cancel act on the dictation in progress (ruling U16).
    App(PillEvent),
    /// To the overlays, in this order.
    Overlays(Vec<OverlayOp>),
}

/// Where `event` goes. `Controls` shows each control on its rectangle and hides the one that has none; `AtRest`
/// hides the controls and then the drawing overlay.
pub(crate) fn route(event: PillEvent) -> PillRoute {
    let control = |part, rect: Option<Rect>| match rect {
        Some(rect) => OverlayOp::Show(part, rect),
        None => OverlayOp::Hide(part),
    };
    match event {
        PillEvent::Stop | PillEvent::Cancel => PillRoute::App(event),
        PillEvent::Controls(controls) => PillRoute::Overlays(vec![
            control(Part::Stop, controls.stop),
            control(Part::Cancel, controls.cancel),
        ]),
        PillEvent::AtRest => PillRoute::Overlays(vec![
            OverlayOp::Hide(Part::Stop),
            OverlayOp::Hide(Part::Cancel),
            OverlayOp::Hide(Part::Pill),
        ]),
    }
}
