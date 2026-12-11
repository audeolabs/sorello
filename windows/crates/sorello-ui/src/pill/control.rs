//! The pill's two clickable controls (ruling U11). Each is a small overlay of its own that takes clicks without
//! taking focus, placed by `sorello-app` on the rectangle the latest [`PillEvent::Controls`](super::PillEvent)
//! gave. It draws nothing (the pill's drawing overlay draws the body and the bud beneath it); it is a target with
//! an accessible name, and a press reports one event.

use std::sync::mpsc::Sender;

use rune::{Color, Cx, El, el};

use super::PillEvent;
use crate::strings;

/// Which control a window is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ControlKind {
    /// The body, in toggle listening: stops the dictation.
    Stop,
    /// The bud: cancels the dictation.
    Cancel,
}

/// A control window's state.
#[derive(Debug)]
pub struct PillControl {
    kind: ControlKind,
    events: Sender<PillEvent>,
}

impl PillControl {
    /// The control `kind`, reporting on `events` (the pill's channel).
    pub fn new(kind: ControlKind, events: Sender<PillEvent>) -> Self {
        PillControl { kind, events }
    }

    /// Which control this is.
    pub fn kind(&self) -> ControlKind {
        self.kind
    }

    fn press(&mut self) {
        let event = match self.kind {
            ControlKind::Stop => PillEvent::Stop,
            ControlKind::Cancel => PillEvent::Cancel,
        };
        let _ = self.events.send(event);
    }
}

/// A control window's view: a button the window's size. Its fill is all but invisible, so that a layered window
/// still hit-tests it (a pixel of alpha 0 lets the click through on Windows).
pub fn control_view(control: &PillControl, _cx: &mut Cx<PillControl>) -> El {
    let (key, name) = match control.kind {
        ControlKind::Stop => ("pill/stop", strings::pill::STOP),
        ControlKind::Cancel => ("pill/cancel", strings::pill::CANCEL),
    };
    el().key(key)
        .w_full()
        .h_full()
        .role("button")
        .label(name)
        .fill(Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0 / 255.0,
        })
        .on_press(|c: &mut PillControl| c.press())
}
