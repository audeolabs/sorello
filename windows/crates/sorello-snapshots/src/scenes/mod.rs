//! Every scene, one module per part of the UI, each owned by the piece of work that draws that part. A module
//! gives `scenes()` and, for a screen, `sample()`: its part of the sample value every main window scene starts
//! from (the Mac's samples, `Sources/SorelloUI/Screens/Samples.swift`, made Windows').

mod about;
mod components;
mod dictionary;
mod general;
mod pill;
mod pill_sheets;
mod rules;
mod run_log;
mod setup;
mod shortcuts;
mod tray;

use sorello_ui::main_window::{MainValue, MainWindow, Section};
use sorello_ui::status::AppStatus;

use crate::scene::Scene;

/// Every scene, in the order they are written.
pub fn all() -> Vec<Scene> {
    let mut scenes = Vec::new();
    scenes.extend(pill::scenes());
    scenes.extend(pill_sheets::scenes());
    scenes.extend(general::scenes());
    scenes.extend(shortcuts::scenes());
    scenes.extend(dictionary::scenes());
    scenes.extend(rules::scenes());
    scenes.extend(run_log::scenes());
    scenes.extend(about::scenes());
    scenes.extend(setup::scenes());
    scenes.extend(tray::scenes());
    scenes.extend(components::scenes());
    scenes
}

/// The sample value: everything ready.
pub fn sample() -> MainValue {
    MainValue {
        status: AppStatus::READY,
        general: general::sample(),
        shortcuts: shortcuts::sample(),
        dictionary: dictionary::sample(),
        rules: rules::sample(),
        run_log: run_log::sample(),
        about: about::sample(),
    }
}

/// The main window showing `section` of `value`. Its actions go nowhere.
pub fn main_window(value: MainValue, section: Section) -> MainWindow {
    let (actions, _) = std::sync::mpsc::channel();
    let mut window = MainWindow::new(value, actions);
    window.show_section(section);
    window
}

/// The model download's size, from the pin (ruling U15).
pub fn model_size() -> u64 {
    sorello_model::Pin::bundled().size()
}
