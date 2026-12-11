//! Sorello for Windows' composition root: it builds each object once and connects them, and is the only crate that
//! knows every other one (`windows/ARCHITECTURE.md`, "The composition").
//!
//! [`Sorello::start`] joins the session, the engine and the model, the dictionary, the text rules, the stores and
//! the Run Log over a [`Platform`](platform::Platform): everything Windows gives, as a few small traits. The Win32
//! assembly of that platform is compiled only for Windows; the `simulated` feature fakes it, so everything but the
//! Win32 calls themselves runs on any system.
#![forbid(unsafe_code)]

mod app;
mod diagnostics;
mod effects;
mod environment;
mod events;
mod facts;
mod keys;
mod pill;
pub mod platform;
mod ports;
mod rules;
mod screens;
mod setup;
pub mod shell;
#[cfg(feature = "simulated")]
pub mod simulated;
mod speech;
mod status;
mod tray;
#[cfg(windows)]
pub mod windows;

pub use app::{
    APP_THREAD_AT_QUIT, Config, DICTIONARY_FILE, INSERTER_AT_QUIT, MODELS_FOLDER, QuitReport,
    RUN_LOG_AT_QUIT, Sorello, StartError, Surface, Window,
};
pub use diagnostics::AppDiagnostic;
pub use environment::{
    CLEARING_PASSES, COLLECTOR_ADDRESS, FRAMEWORK_PREFIX, HAND_OVER, clear_framework_variables,
    framework_variables,
};
pub use pill::pill_value;
pub use status::{StatusFacts, app_status, microphone_access};
#[cfg(windows)]
pub use windows::run;
