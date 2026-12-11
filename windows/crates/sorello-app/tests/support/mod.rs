//! What the composition's tests share: the model and golden data from the environment (skipped loudly when
//! absent), an invented model for tests that need no real weights, a scratch data folder, a surface that records
//! what it is shown, diagnostics kept in memory, and a recogniser that panics on demand.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sorello_app::platform::Platform;
use sorello_app::simulated::{Simulation, simulated, start_with_recogniser};
use sorello_app::{Config, MODELS_FOLDER, Sorello, Surface, Window};
use sorello_chunk::{Chunk, HeardWord};
use sorello_core::Diagnostics;
use sorello_dictionary::{BiasGraph, Tokenizer};
use sorello_engine::{Cancel, Model, ModelOptions, Recognise, RecogniseError};
use sorello_model::testkit::{SOURCE, Server, pin_for, pin_json};
use sorello_model::{
    Download, DownloadSetup, DownloadState, FORMAT, MANIFEST, MakeTransport, ModelStore, Pin,
    TENSOR_FILE,
};
use sorello_ui::main_window::MainValue;
use sorello_ui::pill::PillValue;
use sorello_ui::setup::SetupValue;
use sorello_ui::status::{AppStatus, ModelStatus};
use sorello_ui::tray::TrayValue;
use sorello_win_shell::{Channel, Identity};

/// How long a test waits for the model to load, or a dictation to be transcribed. Bounds a hung app, not a slow one.
pub const PATIENCE: Duration = Duration::from_secs(300);

/// A directory named by `variable`, or `None` after saying loudly that `test` is skipped. With
/// `SORELLO_REQUIRE_GOLDEN` set, a missing variable fails the test instead.
fn directory(variable: &str, test: &str) -> Option<PathBuf> {
    match std::env::var_os(variable) {
        Some(directory) => Some(PathBuf::from(directory)),
        None if std::env::var_os("SORELLO_REQUIRE_GOLDEN").is_some() => {
            panic!("{test}: SORELLO_REQUIRE_GOLDEN is set but {variable} is not")
        }
        None => {
            // To the stderr handle itself: the harness hides `eprintln!` for a passing test.
            let _ = writeln!(
                std::io::stderr(),
                "\n*** SKIPPED {test}: {variable} is not set ***\n"
            );
            None
        }
    }
}

/// The pinned export's directory (`SORELLO_MODEL_DIR`, ruling M2) and the golden data (`SORELLO_GOLDEN_DIR`,
/// ruling E15), or `None` (skipped loudly).
pub fn model_and_golden(test: &str) -> Option<(PathBuf, PathBuf)> {
    let model = directory("SORELLO_MODEL_DIR", test);
    let golden = directory("SORELLO_GOLDEN_DIR", test);
    Some((model?, golden?))
}

/// A data folder of its own, removed when dropped.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "sorello-app-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_else(|error| panic!("scratch folder: {error}"));
        Scratch(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Installs the pinned model into `data`'s model store the way setup does: the model crate's download, over the
/// simulated platform's transport, which serves the files in `model_dir`.
pub fn install_model(data: &Path, model_dir: &Path) {
    let (platform, _) = simulated(Some(model_dir.to_path_buf()));
    install(data, Pin::bundled(), platform.transport);
}

/// Downloads the model `pin` names into `data`'s model store through `transport`, and waits until it is installed.
fn install(data: &Path, pin: Pin, transport: MakeTransport) {
    let store = Arc::new(ModelStore::new(data.join(MODELS_FOLDER), pin));
    let download = Download::new(
        store,
        DownloadSetup {
            app_version: "0.0.1".to_owned(),
            transport,
            free_space: Box::new(|_| None),
            on_change: Box::new(|_| {}),
            silence: sorello_model::SILENCE,
        },
    );
    download.start();
    assert_eq!(
        download.wait(),
        DownloadState::Installed,
        "the model did not install"
    );
}

/// A model of invented files, pinned as they are, for tests of the download and the store that need no real
/// weights: a manifest that names the other files by their hashes, as an export's does, and invented bytes for
/// the rest. The store, the download and the app take it as they take the pinned model; the engine cannot load
/// it, so a whole copy of it is a model that could not load, and a damaged one is damaged.
pub struct InventedModel {
    /// Each file's path under the pin's source, and its bytes.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The pin for exactly these files, under the test server's invented source.
    pub pin: Pin,
}

impl InventedModel {
    pub fn new() -> InventedModel {
        let mut files = BTreeMap::new();
        // Large enough to be cut off part-way and continued.
        files.insert(TENSOR_FILE.to_owned(), noise(200_000, 1));
        files.insert("tokenizer/tokenizer.model".to_owned(), noise(5_000, 2));
        files.insert("tokenizer/tokenizer.vocab".to_owned(), noise(3_000, 3));
        files.insert("tokenizer/vocab.txt".to_owned(), noise(1_000, 4));
        // The manifest lists every other file's hash, so a damaged file is found as damage, not as a bad manifest.
        let listed: serde_json::Map<String, serde_json::Value> = pin_json(&files, SOURCE)["files"]
            .as_array()
            .expect("the pin lists files")
            .iter()
            .map(|file| {
                (
                    file["path"].as_str().unwrap_or_default().to_owned(),
                    file["sha256"].clone(),
                )
            })
            .collect();
        let manifest = serde_json::json!({
            "format": FORMAT, "file": TENSOR_FILE, "files": listed, "config": {},
        });
        files.insert(
            MANIFEST.to_owned(),
            serde_json::to_vec_pretty(&manifest).unwrap_or_default(),
        );
        let pin = pin_for(&files).expect("the invented model's pin");
        InventedModel { files, pin }
    }

    /// A download server holding these files, each served whole and every range honoured.
    pub fn server(&self) -> Server {
        Server::with(&self.files)
    }

    /// Installs this model into `data`'s model store, through the model crate's download from its own server.
    pub fn install(&self, data: &Path) {
        install(data, self.pin.clone(), self.server().factory());
    }

    /// Installs this model into `data`, then inverts one byte of its tensor file, as a disk error would. The store's
    /// marker still says installed.
    pub fn install_damaged(&self, data: &Path) {
        self.install(data);
        let tensors = data
            .join(MODELS_FOLDER)
            .join(self.pin.identity())
            .join(TENSOR_FILE);
        let mut bytes =
            fs::read(&tensors).unwrap_or_else(|error| panic!("the tensor file: {error}"));
        bytes[1_000] ^= 0xFF;
        fs::write(&tensors, bytes).unwrap_or_else(|error| panic!("the tensor file: {error}"));
        assert!(
            ModelStore::new(data.join(MODELS_FOLDER), self.pin.clone()).is_installed(),
            "the marker is still there"
        );
    }
}

/// Deterministic invented bytes that are not all alike.
fn noise(length: usize, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        })
        .collect()
}

/// Something the surface was shown, or asked to do.
#[derive(Clone, PartialEq, Debug)]
pub enum Shown {
    Pill(PillValue),
    Main(Box<MainValue>),
    Setup(Box<SetupValue>),
    Tray(Box<TrayValue>),
    Open(Window),
    CloseSetup,
    Quit,
}

/// A surface that keeps everything it is shown, and that a test can hold the app thread in.
#[derive(Clone, Default)]
pub struct Recording(Arc<Mutex<Vec<Shown>>>, Arc<Held>);

/// Whether the app thread is to wait inside its next call to the surface, and whether it is waiting there.
#[derive(Default)]
pub struct Held {
    /// Held, and the app thread waiting.
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl Recording {
    pub fn shown(&self) -> Vec<Shown> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// From now on the app thread waits inside its next call to the surface until [`Recording::release`], so the
    /// actions a test sends meanwhile wait in its inbox together and are then handled one after another.
    pub fn hold(&self) {
        self.1
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0 = true;
    }

    /// Waits, at most `limit`, until the app thread waits inside a call to the surface. True when it does.
    pub fn wait_held(&self, limit: Duration) -> bool {
        let state = self.1.state.lock().unwrap_or_else(PoisonError::into_inner);
        let (state, _) = self
            .1
            .changed
            .wait_timeout_while(state, limit, |(_, waiting)| !*waiting)
            .unwrap_or_else(PoisonError::into_inner);
        state.1
    }

    /// Lets the app thread go on.
    pub fn release(&self) {
        self.1
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0 = false;
        self.1.changed.notify_all();
    }

    fn keep(&self, shown: Shown) {
        {
            let mut state = self.1.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.0 {
                state.1 = true;
                self.1.changed.notify_all();
                let (mut state, _) = self
                    .1
                    .changed
                    .wait_timeout_while(state, PATIENCE, |(held, _)| *held)
                    .unwrap_or_else(PoisonError::into_inner);
                state.1 = false;
            }
        }
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(shown);
    }

    pub fn pills(&self) -> Vec<PillValue> {
        self.shown()
            .into_iter()
            .filter_map(|shown| match shown {
                Shown::Pill(value) => Some(value),
                _ => None,
            })
            .collect()
    }

    /// The main window's last value.
    pub fn last_main(&self) -> Option<MainValue> {
        self.shown()
            .into_iter()
            .rev()
            .find_map(|shown| match shown {
                Shown::Main(value) => Some(*value),
                _ => None,
            })
    }

    /// The tray menu's last value.
    pub fn last_tray(&self) -> Option<TrayValue> {
        self.shown()
            .into_iter()
            .rev()
            .find_map(|shown| match shown {
                Shown::Tray(value) => Some(*value),
                _ => None,
            })
    }

    /// The app's state as the main window last showed it.
    pub fn last_status(&self) -> Option<AppStatus> {
        self.last_main().map(|main| main.status)
    }

    /// Every window the app asked to open, in order.
    pub fn opened(&self) -> Vec<Window> {
        self.shown()
            .into_iter()
            .filter_map(|shown| match shown {
                Shown::Open(window) => Some(window),
                _ => None,
            })
            .collect()
    }

    /// How many times the app asked the UI to quit.
    pub fn quits(&self) -> usize {
        self.shown()
            .iter()
            .filter(|shown| matches!(shown, Shown::Quit))
            .count()
    }

    /// Waits, at most `limit`, until `done` holds for what has been shown. True when it does.
    pub fn wait(&self, limit: Duration, done: impl Fn(&Recording) -> bool) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        done(self)
    }

    /// Waits until the model is ready, or has failed for good.
    pub fn wait_model(&self, limit: Duration) -> Option<ModelStatus> {
        self.wait(limit, |shown| {
            !matches!(
                shown.last_status().map(|s| s.model),
                Some(ModelStatus::Preparing) | None
            )
        });
        self.last_status().map(|status| status.model)
    }
}

impl Surface for Recording {
    fn pill(&mut self, value: PillValue) {
        self.keep(Shown::Pill(value));
    }

    fn main(&mut self, value: MainValue) {
        self.keep(Shown::Main(Box::new(value)));
    }

    fn setup(&mut self, value: SetupValue) {
        self.keep(Shown::Setup(Box::new(value)));
    }

    fn tray(&mut self, value: TrayValue) {
        self.keep(Shown::Tray(Box::new(value)));
    }

    fn open(&mut self, window: Window) {
        self.keep(Shown::Open(window));
    }

    fn close_setup(&mut self) {
        self.keep(Shown::CloseSetup);
    }

    fn quit(&mut self) {
        self.keep(Shown::Quit);
    }
}

/// Diagnostics kept, as their `Debug` text, for a test to read.
#[derive(Clone, Default)]
pub struct Kept(Arc<Mutex<Vec<String>>>);

impl Kept {
    pub fn diagnostics(&self) -> Diagnostics {
        let kept = Arc::clone(&self.0);
        Diagnostics::new(move |event| {
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(format!("{event:?}"));
        })
    }

    pub fn all(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A running app over a simulated platform, with what it showed and recorded.
pub struct Running {
    pub app: Sorello,
    pub simulation: Simulation,
    pub surface: Recording,
    pub kept: Kept,
}

/// Starts the app on `data` over `platform`, and starts its keyboard as the UI thread does once its event loop
/// exists.
pub fn start(data: &Path, platform: Platform, simulation: Simulation) -> Running {
    start_pinned(data, platform, simulation, Pin::bundled())
}

/// As [`start`], for the model `pin` names instead of the bundled pin's.
pub fn start_pinned(data: &Path, platform: Platform, simulation: Simulation, pin: Pin) -> Running {
    let surface = Recording::default();
    let kept = Kept::default();
    let app = Sorello::start(
        config(data, pin, &kept),
        platform,
        Box::new(surface.clone()),
    )
    .unwrap_or_else(|error| panic!("the app did not start: {error:?}"));
    started(app, simulation, surface, kept)
}

/// The app's configuration for a test: `data`, the development build, `pin`, the engine's recommended options, and
/// diagnostics kept in `kept`.
fn config(data: &Path, pin: Pin, kept: &Kept) -> Config {
    Config {
        data: data.to_path_buf(),
        identity: Identity::of(Channel::Development),
        pin,
        engine: ModelOptions::recommended(),
        version: "0.0.1".to_owned(),
        diagnostics: kept.diagnostics(),
    }
}

/// The real model, which panics on the first chunk it is given while `armed` is set.
struct PanicsOnce {
    model: Model,
    armed: Arc<AtomicBool>,
}

impl Recognise for PanicsOnce {
    fn chunk_words(
        &self,
        chunk: &Chunk,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
    ) -> Result<Vec<HeardWord>, RecogniseError> {
        if self.armed.swap(false, Ordering::SeqCst) {
            panic!("a recogniser panic, made on purpose by the test");
        }
        self.model.chunk_words(chunk, graph, cancel)
    }

    fn tokenizer(&self) -> &Arc<Tokenizer> {
        self.model.tokenizer()
    }
}

/// The app on `data`, as [`start`] starts it over a new simulated platform, but with every model the engine loads
/// wrapped so that the first chunk any of them is given panics (rulings E21, E27): the pinned model does not panic
/// on demand. The model a Retry loads afterwards recognises as the model does.
pub fn start_panicking(data: &Path) -> Running {
    let armed = Arc::new(AtomicBool::new(true));
    start_recognising(data, move |model| {
        Box::new(PanicsOnce {
            model,
            armed: Arc::clone(&armed),
        })
    })
}

/// The app on `data`, as [`start`] starts it over a new simulated platform, but with the engine running what
/// `recogniser` makes of each model it loads (`simulated::start_with_recogniser`).
pub fn start_recognising(
    data: &Path,
    recogniser: impl Fn(Model) -> Box<dyn Recognise> + Send + 'static,
) -> Running {
    let (platform, simulation) = simulated(None);
    let surface = Recording::default();
    let kept = Kept::default();
    let app = start_with_recogniser(
        config(data, Pin::bundled(), &kept),
        platform,
        Box::new(surface.clone()),
        recogniser,
    )
    .unwrap_or_else(|error| panic!("the app did not start: {error:?}"));
    started(app, simulation, surface, kept)
}

/// `app`, with its keyboard started as the UI thread starts it once its event loop exists.
fn started(app: Sorello, simulation: Simulation, surface: Recording, kept: Kept) -> Running {
    app.start_keyboard();
    assert!(
        simulation.wait_keyboard(Duration::from_secs(5)),
        "the keyboard hook was not started"
    );
    Running {
        app,
        simulation,
        surface,
        kept,
    }
}

/// A golden clip's samples (`audio/<clip>.wav`: mono, 16 kHz, 32-bit IEEE float), exactly as stored.
pub fn clip(golden: &Path, name: &str) -> Vec<f32> {
    let bytes = fs::read(golden.join("audio").join(format!("{name}.wav")))
        .unwrap_or_else(|error| panic!("{name}.wav: {error}"));
    // RIFF, then chunks of a four-byte id and a little-endian length; the samples are the `data` chunk.
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let length =
            u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
                as usize;
        let body = at + 8;
        if id == b"data" {
            return bytes[body..body + length]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
        }
        at = body + length + (length & 1);
    }
    panic!("{name}.wav has no data chunk")
}

/// The reference engine's text for `clip` at the app's precision (`I8x1`), before its tidy (ruling E3): what the
/// engine must reply.
pub fn heard(golden: &Path, clip: &str) -> String {
    let index = golden
        .join("oracle-a/i8x1/clips")
        .join(clip)
        .join("index.json");
    let index: serde_json::Value = serde_json::from_slice(
        &fs::read(&index).unwrap_or_else(|error| panic!("{clip}'s index: {error}")),
    )
    .unwrap_or_else(|error| panic!("{clip}'s index: {error}"));
    index["chunked_text_before_tidy"]
        .as_str()
        .unwrap_or_else(|| panic!("{clip}: no chunked_text_before_tidy"))
        .to_owned()
}

/// A clip's length as the session's clock counts it.
pub fn duration(samples: &[f32]) -> Duration {
    Duration::from_secs_f64(samples.len() as f64 / 16_000.0)
}
