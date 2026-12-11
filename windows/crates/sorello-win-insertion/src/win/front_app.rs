//! Reading the app in front for the dictionary's per-app words. The composition's speech adapter calls it when a
//! dictation's stream opens (ruling S7).

use std::sync::{Mutex, PoisonError};

use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use super::process::{child_window_pids, image_path, version_strings, window_pid};
use crate::front_app::{
    FrontApp, NameCache, ProcessFacts, file_name, front_app, hosted_content_pid, is_frame_host,
};

/// Names the app in front, by its executable's file name, folded (ruling W7). Names read from version resources
/// are cached by path in memory, so a repeat costs only the process calls.
#[derive(Debug, Default)]
pub struct ForegroundApp {
    names: Mutex<NameCache>,
}

impl ForegroundApp {
    /// A reader with nothing cached.
    pub fn new() -> Self {
        Self::default()
    }

    /// The app in front now. `None` when there is no window in front, the app is Sorello, its process cannot be
    /// opened, or it is a frame host whose content's process cannot be found.
    pub fn read(&self) -> Option<FrontApp> {
        // SAFETY: plain call; null while activation changes, handled below.
        let window = unsafe { GetForegroundWindow() };
        if window.is_invalid() {
            return None;
        }
        let mut pid = window_pid(window)?;
        let mut path = image_path(pid)?;
        if is_frame_host(file_name(&path)) {
            pid = hosted_content_pid(file_name(&path), pid, &child_window_pids(window)?)?;
            path = image_path(pid)?;
        }
        let own_pid = std::process::id();
        let mut names = self.names.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(name) = names.get(&path) {
            let facts = ProcessFacts {
                pid,
                image_file_name: Some(file_name(&path)),
                file_description: Some(&name),
                product_name: None,
            };
            return front_app(&facts, own_pid);
        }
        let (description, product) = version_strings(&path);
        let facts = ProcessFacts {
            pid,
            image_file_name: Some(file_name(&path)),
            file_description: description.as_deref(),
            product_name: product.as_deref(),
        };
        let app = front_app(&facts, own_pid)?;
        names.insert(&path, &app.name);
        Some(app)
    }
}
