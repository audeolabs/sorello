//! The simulated desktop's look: a fixed monitor and settings, each changed when a test says so.

use std::sync::{Arc, Mutex, PoisonError};

use sorello_design::Rect;
use sorello_design::pill::Display;
use sorello_ui::pill::Appearance;

use super::Simulation;
use crate::platform::Look;

/// The simulated monitor until a test changes it: 1920 × 1080 DIPs at 200 % (a 3840 × 2160 panel), less a 48-DIP
/// taskbar at the bottom, the primary monitor at the virtual screen's origin.
pub const SIMULATED_DISPLAY: Display = Display {
    work_area: Rect::new(0.0, 0.0, 1920.0, 1032.0),
    scale: 2.0,
};

/// What the simulated desktop answers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct LookState {
    display: Option<Display>,
    appearance: Appearance,
    light_taskbar: bool,
}

impl Default for LookState {
    /// [`SIMULATED_DISPLAY`], animation effects on, no contrast theme, a dark taskbar: Windows' defaults.
    fn default() -> Self {
        Self {
            display: Some(SIMULATED_DISPLAY),
            appearance: Appearance::default(),
            light_taskbar: false,
        }
    }
}

impl Simulation {
    /// The monitor of the window in front from now on; `None` is no window in front.
    pub fn set_display(&self, display: Option<Display>) {
        self.change_look(|look| look.display = display);
    }

    /// The animation and contrast settings from now on.
    pub fn set_appearance(&self, appearance: Appearance) {
        self.change_look(|look| look.appearance = appearance);
    }

    /// Whether the taskbar is light from now on.
    pub fn set_light_taskbar(&self, light: bool) {
        self.change_look(|look| look.light_taskbar = light);
    }

    fn change_look(&self, change: impl FnOnce(&mut LookState)) {
        change(&mut self.look.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

/// Answers from the state the simulation sets.
pub(super) struct SimulatedLook(pub(super) Arc<Mutex<LookState>>);

impl SimulatedLook {
    fn read(&self) -> LookState {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Look for SimulatedLook {
    fn display(&self) -> Option<Display> {
        self.read().display
    }

    fn appearance(&self) -> Appearance {
        self.read().appearance
    }

    fn light_taskbar(&self) -> bool {
        self.read().light_taskbar
    }
}
