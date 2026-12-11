//! Cooperative cancellation (rulings E7, E11).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::RecogniseError;

/// A flag that asks a recognition to stop. Clones share one flag; once set it stays set.
///
/// The engine reads it before each chunk, before the subsampling, after each conformer layer and before each
/// decoder decision (rulings E7, E11; part 2, 1.2; part 3, 6), and a recognition that sees it fails with
/// [`RecogniseError::Cancelled`] and returns nothing it had computed. Where it is read changes no value computed.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// A flag that is not set.
    pub fn new() -> Cancel {
        Cancel::default()
    }

    /// Sets the flag. Safe from any thread; returns at once.
    pub fn cancel(&self) {
        // Nothing is published through the flag, so no ordering with other memory is needed.
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether the flag is set.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// `Err(Cancelled)` once the flag is set: the one way the engine's stages read it.
    pub(crate) fn check(&self) -> Result<(), RecogniseError> {
        if self.is_cancelled() {
            Err(RecogniseError::Cancelled)
        } else {
            Ok(())
        }
    }
}
