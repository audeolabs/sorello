//! The simulated system: lock, sleep and the rest are reported when a test says so; launch at login, the
//! speaker and Windows' Settings pages do nothing but answer.

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

use sorello_win_shell::{AudioOut, LoginItemChange, LoginItemState, PlayEnd, PlaybackFailure};

use super::{Simulation, Watcher};
use crate::platform::{LoginItem, SettingsPages, SystemEvents};

impl Simulation {
    /// The session was locked, or the computer is going to sleep: the platform reports it. False when nothing
    /// watches.
    pub fn interrupt(&self) -> bool {
        let watcher = self.system.lock().unwrap_or_else(PoisonError::into_inner);
        match watcher.as_ref() {
            Some(interrupted) => {
                interrupted();
                true
            }
            None => false,
        }
    }
}

pub(super) struct SimulatedSystem(pub(super) Watcher);

impl SystemEvents for SimulatedSystem {
    fn watch(&mut self, interrupted: Box<dyn Fn() + Send + Sync>) -> bool {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(interrupted);
        true
    }
}

pub(super) struct SimulatedLogin(pub(super) Mutex<LoginItemState>);

impl LoginItem for SimulatedLogin {
    fn state(&self) -> LoginItemState {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, on: bool) -> LoginItemChange {
        let state = if on {
            LoginItemState::On
        } else {
            LoginItemState::Off
        };
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = state;
        LoginItemChange {
            state,
            written: Ok(()),
        }
    }
}

/// Plays nothing, at once.
pub(super) struct SimulatedSpeaker;

impl AudioOut for SimulatedSpeaker {
    fn play(
        &self,
        _pcm: Vec<i16>,
        _stop: &AtomicBool,
        started: &mut dyn FnMut(),
    ) -> Result<PlayEnd, PlaybackFailure> {
        started();
        Ok(PlayEnd::Finished)
    }
}

pub(super) struct SimulatedPages;

impl SettingsPages for SimulatedPages {
    fn open_microphone_privacy(&self) -> bool {
        true
    }

    fn open_startup_apps(&self) -> bool {
        true
    }
}
