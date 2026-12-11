//! The composition: builds every object once, connects them, owns what the app (not the session) knows, and quits
//! in the session contract's order.
//!
//! Threads: the caller's (on Windows, Rune's UI thread) calls [`Sorello::start`], [`Sorello::start_keyboard`] and
//! [`Sorello::quit`]; the ways in ([`Sorello::main`], [`Sorello::setup`], [`Sorello::tray`], [`Sorello::pill`],
//! [`Sorello::window_shown`]) queue from any thread and never wait. The app thread (`sorello-app`) owns the settings and macro stores and every fact the windows
//! show, and is the only thread that calls the [`Surface`]. The session, the engine, the Run Log's writer and each
//! adapter have threads of their own; each callback the composition registers says on which it runs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use sorello_core::bindings::ShortcutAction;
use sorello_core::{
    Diagnostics, EngineReadiness, Ports, Runtime, SessionHandle, SessionView, Trigger, ViewSink,
    timing,
};
use sorello_dictionary::{App, DictionaryStore};
use sorello_engine::{Engine, ModelOptions, Stream, TranscribeError};
use sorello_model::{Download, DownloadSetup, DownloadState, ModelStore, Pin};
use sorello_persistence::{LogEntry, LogEntryId, MacroStore, RunLogStore, SettingsStore};
use sorello_ui::main_window::{MainAction, MainValue, Section};
use sorello_ui::pill::{LevelFeed, PillEvent, PillValue};
use sorello_ui::setup::{SetupAction, SetupValue};
use sorello_ui::status::MicrophoneAccess;
use sorello_ui::tray::{TrayCommand, TrayValue};
use sorello_win_capture::InputDevice;
use sorello_win_shell::{Identity, LoginItemState, PlaybackReport, Player};
use sorello_win_shortcuts::{InvalidBindings, RecordingResult, ShortcutStatus, ValidBindings};

use crate::diagnostics::AppDiagnostic;
use crate::effects::{Effect, KeyboardOp, SessionOp};
use crate::events;
use crate::facts::{Drafts, Facts, Playback};
use crate::keys::KeyboardLayout;
use crate::pill::pill_value;
use crate::platform::{Clipboard, Insertion, Keyboard, LoginItem, Platform, SettingsPages};
use crate::ports::{InserterPort, LevelPort, SessionTriggers};
use crate::rules::session_rules;
use crate::screens::{Notices, main_effects, main_value};
use crate::setup::{setup_effects, setup_value};
use crate::speech::{MakeRecogniser, SpeechPort, run_model, start_engine};
use crate::status::{StatusFacts, app_status, microphone_access};
use crate::tray::{tray_effects, tray_value};

/// The folder in the data folder that holds the model store (`sorello-model`'s root).
pub const MODELS_FOLDER: &str = "Models";
/// The dictionary's file in the data folder.
pub const DICTIONARY_FILE: &str = "dictionary.json";

/// How long quitting waits for the inserter to go idle, so the paste's Enter is pressed and a clipboard waiting to be
/// put back is: the 3.4 s the insertion adapter's worst path holds after a paste's outcome, and some to spare (the
/// core contract's "Quitting"; ruling W12).
pub const INSERTER_AT_QUIT: Duration = Duration::from_secs(4);
/// How long quitting waits for the Run Log to finish writing what the session handed it last.
pub const RUN_LOG_AT_QUIT: Duration = Duration::from_secs(5);
/// How long quitting waits for the app thread to finish the event it is handling.
pub const APP_THREAD_AT_QUIT: Duration = Duration::from_secs(1);

/// Where the app keeps its files and how it computes. Everything here is decided before the composition starts:
/// on Windows by `main` and `sorello-win-shell`, in tests by the test.
pub struct Config {
    /// The data folder (`%LOCALAPPDATA%\Sorello`, ruling W3), which exists. Settings, macros, the dictionary
    /// ([`DICTIONARY_FILE`]), the Run Log (`history`) and the model store ([`MODELS_FOLDER`]) live in it.
    pub data: PathBuf,
    /// Which build this is (ruling W3): its name is shown in the windows and the tray.
    pub identity: &'static Identity,
    /// The model the app wants: `Pin::bundled()`.
    pub pin: Pin,
    /// How the engine computes: `ModelOptions::recommended()` (ruling A27).
    pub engine: ModelOptions,
    /// Sorello's version, for the download's `User-Agent`.
    pub version: String,
    /// Where every diagnostic goes.
    pub diagnostics: Diagnostics,
}

/// Which of the app's windows the app thread asks the shell to open or bring forward.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Window {
    /// The main window, at this section, or at the one it last showed (`None`).
    Main(Option<Section>),
    /// Setup.
    Setup,
}

/// What the composition draws through. Implemented over Rune's handles on Windows and by the simulator, and by
/// a recording fake in tests. Called only on the app thread; every call returns without waiting for the UI.
pub trait Surface: Send {
    /// The pill's value, whenever what the session shows changes.
    fn pill(&mut self, value: PillValue);
    /// The main window's whole value, whenever it changes; first when the app thread starts.
    fn main(&mut self, value: MainValue);
    /// Setup's whole value, whenever it changes; first when the app thread starts.
    fn setup(&mut self, value: SetupValue);
    /// The tray menu's whole value, whenever it changes; first when the app thread starts.
    fn tray(&mut self, value: TrayValue);
    /// Open `window`, or bring it forward if it is open.
    fn open(&mut self, window: Window);
    /// Close setup, if it is open.
    fn close_setup(&mut self);
    /// End the UI's loop, hiding the pill first; the shell then calls [`Sorello::quit`].
    fn quit(&mut self);
}

/// Why the app could not start. Nothing is left running when it is returned.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StartError {
    /// The system refused a thread the app needs (named by what it was for).
    Thread(&'static str),
}

/// How quitting went: each wait, and whether it ended within its bound.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct QuitReport {
    /// The session thread ended, having recorded the paste under way, within `SESSION_AT_QUIT`.
    pub session_ended: bool,
    /// The inserter was idle (every clipboard put back) within [`INSERTER_AT_QUIT`].
    pub inserter_idle: bool,
    /// The Run Log had written everything handed to it within [`RUN_LOG_AT_QUIT`].
    pub run_log_flushed: bool,
    /// The app thread ended within [`APP_THREAD_AT_QUIT`].
    pub app_thread_ended: bool,
}

/// The running app. Made once by [`Sorello::start`]; [`Sorello::quit`] ends it.
pub struct Sorello {
    session: SessionHandle,
    session_ended: Receiver<()>,
    app: Sender<AppEvent>,
    app_ended: Receiver<()>,
    insertion: Arc<dyn Insertion>,
    keyboard: Arc<dyn Keyboard>,
    run_log: Arc<RunLogStore>,
    download: Arc<Download>,
    levels: LevelFeed,
    diagnostics: Diagnostics,
    /// Whether this launch opens setup, as it was when the app started.
    setup_needed: bool,
}

/// What reaches the app thread, from every other thread.
pub(crate) enum AppEvent {
    /// What the session shows, as it was at `at` (the session thread, through the view port).
    Session(SessionView, Instant),
    /// The engine's readiness (the model thread).
    Engine(EngineReadiness),
    /// The download's state (the thread that started it, or the download's own).
    Download(DownloadState),
    /// The microphones, in the picker's order (the platform's device thread).
    Microphones(Vec<InputDevice>),
    /// Start the keyboard hook, with the keyboard layout as the UI thread read it (the UI thread).
    StartKeyboard { layout: KeyboardLayout },
    /// The keyboard layout, read again on the UI thread ([`Sorello::read_keyboard_layout`]).
    Layout(KeyboardLayout),
    /// The keyboard hook's status (the hook's thread).
    Shortcuts(ShortcutStatus),
    /// Something done in the main window ([`Sorello::main`]).
    Main(MainAction),
    /// Something done in setup ([`Sorello::setup`]).
    Setup(SetupAction),
    /// A tray menu command ([`Sorello::tray`]).
    Tray(TrayCommand),
    /// The pill's Stop or Cancel, clicked at `at` ([`Sorello::pill`]).
    Pill(PillEvent, Instant),
    /// A window came forward ([`Sorello::window_shown`]): launch at login is read again (ruling U17), since the
    /// user may have changed it in Windows' Settings, and the local time's offset is taken as the UI read it. Setup
    /// coming forward for a new run of it fixes its place.
    WindowShown { window: Window, utc_offset: i32 },
    /// The Run Log's entries, newest first (the Run Log's writer).
    RunLog(Vec<LogEntry>),
    /// The keys the hook read for an arming of the recorder, or its cancellation (the hook's thread, or the app
    /// thread).
    Recorded(Arming, RecordingResult),
    /// A Run Log entry's recording, for a retry or to play; `None` when it is gone (the Run Log's writer).
    Samples {
        purpose: SamplesFor,
        samples: Option<Vec<f32>>,
    },
    /// An app read in front as a dictation's stream opened (the session's thread, through the speech port).
    SeenApp(App),
    /// What a playback did (the playback's thread).
    Playback(Playback, PlaybackReport),
    /// What a retry heard (the model thread).
    Retried {
        id: LogEntryId,
        result: Result<String, TranscribeError>,
    },
    /// Stop: the app thread ends after this.
    Quit,
}

/// One arming of the shortcut recorder: the action it reads keys for, and its number among this run's armings. The
/// hook answers every arming once, on its own thread, so the answer to one since cancelled can arrive after the same
/// action's recorder is armed again; its number keeps it from being taken for the new arming's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Arming {
    /// What the keys are for.
    pub(crate) action: ShortcutAction,
    /// Which arming this is.
    pub(crate) number: u64,
}

/// Why a Run Log entry's recording was asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SamplesFor {
    /// To transcribe it again.
    Retry(LogEntryId),
    /// To play it, as this playback.
    Play(Playback),
}

impl Sorello {
    /// Builds and starts everything but the keyboard hook, in order: the stores, the engine (preparing at once), the
    /// download, the session over its ports, the app thread, then the watches of the system and the microphones.
    /// Returns without waiting for the model.
    pub fn start(
        config: Config,
        platform: Platform,
        surface: Box<dyn Surface>,
    ) -> Result<Sorello, StartError> {
        Self::start_with(config, platform, surface, Box::new(run_model))
    }

    /// [`Sorello::start`], with the recogniser the engine runs made from each loaded model by `recogniser`. The app
    /// runs the model itself; a test wraps it, through `simulated::start_with_recogniser` (ruling E27).
    pub(crate) fn start_with(
        config: Config,
        platform: Platform,
        surface: Box<dyn Surface>,
        recogniser: MakeRecogniser,
    ) -> Result<Sorello, StartError> {
        let Config {
            data,
            identity,
            pin,
            engine: options,
            version,
            diagnostics,
        } = config;
        let Platform {
            capture,
            mut microphones,
            insertion,
            front_app,
            keyboard,
            mut system,
            login,
            transport,
            free_space,
            speaker,
            pages,
            // The desktop's look is the shell's, which reads it from the platform before the app starts (ruling A4).
            look: _,
            clipboard,
        } = platform;
        let (app, events) = mpsc::channel();

        let (settings, _) = SettingsStore::open(&data, diagnostics.clone());
        let (macros, _) = MacroStore::open(&data, diagnostics.clone());
        let run_log = Arc::new(RunLogStore::open(
            &data,
            settings.settings().keep_run_log,
            diagnostics.clone(),
        ));
        let (dictionary, _) = DictionaryStore::open(data.join(DICTIONARY_FILE), None);
        let dictionary = Arc::new(dictionary);
        let model_size = pin.size();
        let model_name = pin.model().to_owned();
        let models = Arc::new(ModelStore::new(data.join(MODELS_FOLDER), pin));

        let engine = {
            let app = app.clone();
            start_engine(
                Arc::clone(&models),
                Arc::clone(&dictionary),
                options,
                recogniser,
                move |readiness| {
                    let _ = app.send(AppEvent::Engine(readiness));
                },
                diagnostics.clone(),
            )
            .map_err(|_| StartError::Thread("the speech engine"))?
        };
        let download = {
            let app = app.clone();
            Arc::new(Download::new(
                Arc::clone(&models),
                DownloadSetup {
                    app_version: version.clone(),
                    transport,
                    free_space,
                    on_change: Box::new(move |state| {
                        let _ = app.send(AppEvent::Download(state));
                    }),
                    silence: sorello_model::SILENCE,
                },
            ))
        };
        // Read here, before the settings move to the app thread: the launch's answer, which nothing changes later.
        let setup_needed = crate::setup::needed(settings.settings(), download.state());

        let levels = LevelFeed::new();
        let ports = Ports {
            capture,
            speech: Box::new(SpeechPort {
                engine: engine.clone(),
                dictionary: Arc::clone(&dictionary),
                front_app,
                seen: {
                    let app = app.clone();
                    Box::new(move |seen| {
                        let _ = app.send(AppEvent::SeenApp(seen));
                    })
                },
            }),
            inserter: Box::new(InserterPort(Arc::clone(&insertion))),
            run_log: Box::new(run_log.recorder()),
            levels: Box::new(LevelPort(levels.clone())),
            view: Box::new(ViewPort(app.clone())),
        };
        let runtime = Runtime::new(
            ports,
            settings.settings().session_settings(),
            session_rules(settings.settings(), &macros),
            diagnostics.clone(),
        );
        let session = runtime.handle();
        let (session_done, session_ended) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("sorello-session".into())
            .spawn(move || {
                runtime.run();
                let _ = session_done.send(());
            })
            .map_err(|_| StartError::Thread("the session"))?;

        let state = AppState {
            session: session.clone(),
            engine: engine.clone(),
            download: Arc::clone(&download),
            keyboard: Arc::clone(&keyboard),
            settings,
            macros,
            run_log: Arc::clone(&run_log),
            dictionary,
            login,
            pages,
            clipboard,
            player: Player::new(speaker),
            surface,
            diagnostics: diagnostics.clone(),
            app: app.clone(),
            status: StatusFacts {
                engine: EngineReadiness::Preparing,
                download: download.state(),
                model_size,
                microphone: MicrophoneAccess::Unknown,
                shortcuts: None,
            },
            has_remembered_text: false,
            microphones: Vec::new(),
            // Read on the app thread when it starts: the registry is not the caller's (UI) thread's business.
            login_state: LoginItemState::Off,
            layout: KeyboardLayout::default(),
            hook_started: false,
            binding_problems: None,
            recording: None,
            armings: 0,
            playbacks: 0,
            drafts: Drafts::default(),
            retries: HashMap::new(),
            run_log_entries: Vec::new(),
            seen_apps: Vec::new(),
            utc_offset: 0,
            identity,
            version,
            model_name,
            notices: Notices::bundled(),
            shown: Shown::default(),
        };
        let (app_done, app_ended) = mpsc::sync_channel(1);
        let spawned = thread::Builder::new()
            .name("sorello-app".into())
            .spawn(move || {
                state.run(&events);
                let _ = app_done.send(());
            });
        if spawned.is_err() {
            session.shutdown();
            return Err(StartError::Thread("the app"));
        }

        engine.prepare();
        {
            let app = app.clone();
            // On the Run Log's writer: the whole list now and after every change.
            run_log.subscribe(move |entries| {
                let _ = app.send(AppEvent::RunLog(entries.to_vec()));
            });
        }
        {
            let session = session.clone();
            let keyboard = Arc::clone(&keyboard);
            // On the platform's system thread. Both calls only queue (the shortcuts contract, item 5).
            system.watch(Box::new(move || {
                session.trigger(Trigger::SystemInterrupted, Instant::now());
                keyboard.system_interrupted();
            }));
        }
        {
            let app = app.clone();
            // On the platform's device thread.
            microphones.watch(Box::new(move |list| {
                let _ = app.send(AppEvent::Microphones(list));
            }));
        }

        Ok(Sorello {
            session,
            session_ended,
            app,
            app_ended,
            insertion,
            keyboard,
            run_log,
            download,
            levels,
            diagnostics,
            setup_needed,
        })
    }

    /// Whether this launch opens setup (ruling W4): setup has never been finished, or the model was not installed
    /// when the app started. The launch's answer; it does not change while the app runs.
    pub fn setup_needed(&self) -> bool {
        self.setup_needed
    }

    /// Starts the keyboard hook. Call it on the UI thread once the UI's event loop exists, never before: raw
    /// keyboard input has one target window per process, the last registered (the shortcuts contract, "Start
    /// order"). The keyboard layout is read here, on the UI thread (ruling A12), and the stored bindings are
    /// validated against it on the app thread.
    pub fn start_keyboard(&self) {
        let layout = KeyboardLayout::read(self.keyboard.as_ref());
        let _ = self.app.send(AppEvent::StartKeyboard { layout });
    }

    /// Reads the keyboard layout again (the lock key and every key's name) and gives it to the app thread, which
    /// replaces the one it had: the windows name keys from it, and bindings are checked against its lock key.
    /// Call on the UI thread, whenever the main window or setup opens or comes forward (ruling A12): the keyboard
    /// answers for the calling thread's layout. Returns once the layout is read, without waiting for the app.
    pub fn read_keyboard_layout(&self) {
        let layout = KeyboardLayout::read(self.keyboard.as_ref());
        let _ = self.app.send(AppEvent::Layout(layout));
    }

    /// The voice's level, which the session's level port writes and the pill reads each frame.
    pub fn level_feed(&self) -> LevelFeed {
        self.levels.clone()
    }

    /// Something the user did in the main window. Queues it to the app thread and returns at once; any thread.
    pub fn main(&self, action: MainAction) {
        let _ = self.app.send(AppEvent::Main(action));
    }

    /// Something the user did in setup. Queues it and returns at once; any thread.
    pub fn setup(&self, action: SetupAction) {
        let _ = self.app.send(AppEvent::Setup(action));
    }

    /// A tray menu command. Queues it and returns at once; any thread.
    pub fn tray(&self, command: TrayCommand) {
        let _ = self.app.send(AppEvent::Tray(command));
    }

    /// The pill's Stop or Cancel, timed now and queued to the session through the app thread; returns at once.
    /// The pill's other events (`Controls`, `AtRest`) are the shell's and are ignored here.
    pub fn pill(&self, event: PillEvent) {
        if matches!(event, PillEvent::Stop | PillEvent::Cancel) {
            let _ = self.app.send(AppEvent::Pill(event, Instant::now()));
        }
    }

    /// `window` of the app was opened or came forward. `utc_offset` is the local time's offset from UTC in seconds,
    /// as the UI thread reads it (ruling U1). Launch at login is read again, since the user may have changed it in
    /// Windows. Setup, coming forward with no place yet in this run (never opened, or finished since), fixes its
    /// place there: the welcome, with the optional steps the facts call for now (ui.md, 5). Call it before the
    /// window shows, so that nothing done in it reaches the app first. Queues it and returns at once.
    pub fn window_shown(&self, window: Window, utc_offset: i32) {
        let _ = self.app.send(AppEvent::WindowShown { window, utc_offset });
    }

    /// Quits, in the session contract's order, every wait bounded: the keyboard hook first (nothing more is
    /// pressed); the session, which records the paste under way; the inserter, so the clipboard is put back; the
    /// Run Log, so the last entry reaches the disk; then the download (cancelled, not waited for) and the app
    /// thread. The engine's thread ends by itself once its last handle is gone. Returns within the sum of the bounds
    /// (18 s). An inserter that overran its wait is never dropped (its teardown could wait about 9.6 s more), so the
    /// caller exits the process once this returns.
    pub fn quit(self) -> QuitReport {
        self.keyboard.stop();
        self.session.shutdown();
        let session_ended = self
            .session_ended
            .recv_timeout(timing::SESSION_AT_QUIT)
            .is_ok();
        if !session_ended {
            self.diagnostics.record(AppDiagnostic::SessionOutlivedQuit);
        }
        let inserter_idle = self.insertion.wait_idle(INSERTER_AT_QUIT);
        if !inserter_idle {
            self.diagnostics.record(AppDiagnostic::InserterBusyAtQuit);
            // Dropping the last handle would run the inserter's teardown, which waits for the transaction under way
            // (about 9.6 s more on a hung clipboard owner). The process exits after quitting instead, so this handle
            // is kept for good and the teardown never runs here (the core contract's "Quitting").
            std::mem::forget(Arc::clone(&self.insertion));
        }
        let run_log_flushed = self.run_log.flush(RUN_LOG_AT_QUIT);
        if !run_log_flushed {
            self.diagnostics
                .record(AppDiagnostic::RunLogUnflushedAtQuit);
        }
        self.download.cancel();
        let _ = self.app.send(AppEvent::Quit);
        let app_thread_ended = self.app_ended.recv_timeout(APP_THREAD_AT_QUIT).is_ok();
        QuitReport {
            session_ended,
            inserter_idle,
            run_log_flushed,
            app_thread_ended,
        }
    }
}

/// How often the app thread draws again with nothing new, so the Run Log's "5 min ago" moves on.
const TICK: Duration = Duration::from_secs(30);

/// The values last given to the surface, so each is given only when it changes.
#[derive(Default)]
struct Shown {
    main: Option<MainValue>,
    setup: Option<SetupValue>,
    tray: Option<TrayValue>,
}

/// What the app thread owns: the stores only it changes, every fact the windows show, and the surface.
pub(crate) struct AppState {
    pub(crate) session: SessionHandle,
    pub(crate) engine: Engine,
    pub(crate) download: Arc<Download>,
    pub(crate) keyboard: Arc<dyn Keyboard>,
    pub(crate) settings: SettingsStore,
    pub(crate) macros: MacroStore,
    pub(crate) run_log: Arc<RunLogStore>,
    pub(crate) dictionary: Arc<DictionaryStore>,
    pub(crate) login: Box<dyn LoginItem>,
    pub(crate) pages: Box<dyn SettingsPages>,
    /// Copies the user asks for (ruling A6).
    pub(crate) clipboard: Box<dyn Clipboard>,
    pub(crate) player: Player,
    pub(crate) surface: Box<dyn Surface>,
    /// Where the app thread's own diagnostics go.
    pub(crate) diagnostics: Diagnostics,
    /// The app thread's own inbox, for the callbacks it registers.
    pub(crate) app: Sender<AppEvent>,
    /// What the state line is made of.
    status: StatusFacts,
    has_remembered_text: bool,
    microphones: Vec<InputDevice>,
    pub(crate) login_state: LoginItemState,
    /// The keyboard layout, as the UI thread last read it (ruling A12).
    pub(crate) layout: KeyboardLayout,
    /// Whether the hook has been started, so a new layout's lock key is given to it.
    hook_started: bool,
    /// Why the stored bindings were refused, when they were.
    binding_problems: Option<InvalidBindings>,
    /// The recorder's arming, while one is armed.
    pub(crate) recording: Option<Arming>,
    /// How many times the recorder has been armed in this run.
    pub(crate) armings: u64,
    /// How many playbacks of Run Log recordings have been asked for in this run.
    pub(crate) playbacks: u64,
    pub(crate) drafts: Drafts,
    /// The engine streams of the Run Log retries under way; dropping one cancels it.
    pub(crate) retries: HashMap<LogEntryId, Stream>,
    pub(crate) run_log_entries: Vec<LogEntry>,
    /// The apps read in front as dictations' streams opened during this run, newest first, without repeats, at most
    /// [`SEEN_APPS`] (ruling A15). In memory only.
    seen_apps: Vec<App>,
    utc_offset: i32,
    identity: &'static Identity,
    version: String,
    model_name: String,
    /// The notices file, cut once (About).
    notices: Notices,
    shown: Shown,
}

impl AppState {
    fn run(mut self, events: &Receiver<AppEvent>) {
        // Read here, on the app thread: the registry is not the caller's (UI) thread's business.
        self.perform_all(vec![Effect::ReadLoginItem]);
        self.show();
        loop {
            match events.recv_timeout(TICK) {
                Ok(AppEvent::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(event) => self.handle(event),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.show();
        }
    }

    fn handle(&mut self, event: AppEvent) {
        match event {
            AppEvent::Session(view, at) => {
                self.surface.pill(pill_value(&view.pill, at));
                self.has_remembered_text = view.has_remembered_text;
                self.status.microphone = microphone_access(view.microphone);
            }
            // Each event below records what it says as a fact, and what it asks for is decided by a pure function of
            // the facts and the event (`events`, ruling A36) and done by `perform_all`.
            AppEvent::Engine(readiness) => {
                self.status.engine = readiness;
                self.perform_all(events::engine(readiness));
            }
            AppEvent::Download(state) => {
                let effects = events::download(&self.facts(SystemTime::now()), state);
                self.status.download = state;
                self.perform_all(effects);
            }
            AppEvent::Microphones(list) => {
                let effects = events::microphones(&self.facts(SystemTime::now()), &list);
                self.microphones = list;
                self.perform_all(effects);
            }
            AppEvent::StartKeyboard { layout } => {
                self.layout = layout;
                self.perform_all(events::keyboard_start());
            }
            AppEvent::Layout(layout) => {
                let effects = events::layout(&self.facts(SystemTime::now()), &layout);
                self.layout = layout;
                self.perform_all(effects);
            }
            AppEvent::Shortcuts(status) => self.status.shortcuts = Some(status),
            AppEvent::Main(action) => {
                let effects = main_effects(&self.facts(SystemTime::now()), action);
                self.perform_all(effects);
            }
            AppEvent::Setup(action) => {
                let effects = setup_effects(&self.facts(SystemTime::now()), action);
                self.perform_all(effects);
            }
            AppEvent::Tray(command) => {
                let effects = tray_effects(&self.facts(SystemTime::now()), command);
                self.perform_all(effects);
            }
            AppEvent::Pill(event, at) => {
                let op = match event {
                    PillEvent::Stop => SessionOp::PillStop(at),
                    PillEvent::Cancel => SessionOp::PillCancel(at),
                    PillEvent::Controls(_) | PillEvent::AtRest => return,
                };
                self.perform_all(vec![Effect::Session(op)]);
            }
            AppEvent::WindowShown { window, utc_offset } => {
                self.utc_offset = utc_offset;
                let effects = events::window_shown(&self.facts(SystemTime::now()), window);
                self.perform_all(effects);
            }
            AppEvent::RunLog(entries) => self.run_log_entries = entries,
            AppEvent::Recorded(arming, result) => {
                // An answer for an arming no longer armed (cancelled, or replaced, perhaps by the same action's)
                // changes nothing.
                if self.recording == Some(arming) {
                    self.recording = None;
                    if let RecordingResult::Recorded(binding) = result {
                        self.perform_all(vec![Effect::Keyboard(KeyboardOp::SetBinding(
                            arming.action,
                            Some(binding),
                        ))]);
                    }
                }
            }
            AppEvent::Samples { purpose, samples } => {
                let effects = events::samples(&self.facts(SystemTime::now()), purpose, samples);
                self.perform_all(effects);
            }
            AppEvent::SeenApp(app) => see(&mut self.seen_apps, app),
            AppEvent::Playback(playback, report) => {
                let effects = events::playback(&self.facts(SystemTime::now()), playback, report);
                self.perform_all(effects);
            }
            AppEvent::Retried { id, result } => {
                let effects = events::retried(&self.facts(SystemTime::now()), id, result);
                self.perform_all(effects);
            }
            AppEvent::Quit => {}
        }
    }

    /// Everything the windows are drawn from, now.
    pub(crate) fn facts(&self, now: SystemTime) -> Facts<'_> {
        Facts {
            settings: self.settings.settings(),
            macros: self.macros.macros(),
            dictionary: self.dictionary.dictionary(),
            can_edit: self.dictionary.can_edit(),
            seen_apps: &self.seen_apps,
            // Asked afresh for every value (ruling A21): the draft as it stands against each store as it stands.
            word_problem: self.dictionary.check(&self.drafts.word.save()).err(),
            macro_problem: self.drafts.macro_editor.as_ref().and_then(|editor| {
                self.macros
                    .check(editor.editing, &editor.phrase, &editor.text)
                    .err()
            }),
            run_log: &self.run_log_entries,
            status: app_status(&self.status),
            microphones: &self.microphones,
            login: self.login_state,
            has_remembered_text: self.has_remembered_text,
            layout: &self.layout,
            binding_problems: self.binding_problems,
            recording: self.recording.map(|arming| arming.action),
            keyboard_started: self.hook_started,
            drafts: &self.drafts,
            now,
            utc_offset: self.utc_offset,
            identity: self.identity,
            version: &self.version,
            model_name: &self.model_name,
            model_installed: self.status.download == DownloadState::Installed,
            notices: &self.notices,
        }
    }

    /// Gives the surface every window's value that changed since it was last given.
    fn show(&mut self) {
        let (main, setup, tray) = {
            let facts = self.facts(SystemTime::now());
            (main_value(&facts), setup_value(&facts), tray_value(&facts))
        };
        if self.shown.main.as_ref() != Some(&main) {
            self.surface.main(main.clone());
            self.shown.main = Some(main);
        }
        if self.shown.setup.as_ref() != Some(&setup) {
            self.surface.setup(setup.clone());
            self.shown.setup = Some(setup);
        }
        if self.shown.tray.as_ref() != Some(&tray) {
            self.surface.tray(tray.clone());
            self.shown.tray = Some(tray);
        }
    }

    /// Validates the stored bindings against the layout last read and starts the hook with them, or with the
    /// fallback when some are refused (the shortcuts contract, "Bindings").
    pub(crate) fn start_keyboard(&mut self) {
        self.hook_started = true;
        let bindings = self.valid_bindings();
        let app = self.app.clone();
        // `status` runs on the hook's thread and only queues.
        self.keyboard.start(
            bindings,
            Box::new(SessionTriggers(self.session.clone())),
            Box::new(move |status| {
                let _ = app.send(AppEvent::Shortcuts(status));
            }),
        );
    }

    /// Gives the hook the stored bindings, validated (or their fallback).
    pub(crate) fn give_bindings(&mut self) {
        let bindings = self.valid_bindings();
        self.keyboard.set_bindings(bindings);
    }

    /// The stored bindings if every one is allowed with the lock key, or the fallback; why not is kept for the
    /// Shortcuts screen.
    fn valid_bindings(&mut self) -> ValidBindings {
        match ValidBindings::new(self.settings.settings().shortcuts, self.layout.lock_key) {
            Ok(bindings) => {
                self.binding_problems = None;
                bindings
            }
            Err(invalid) => {
                self.binding_problems = Some(invalid);
                invalid.fallback()
            }
        }
    }
}

/// How many apps seen in front the Dictionary is offered (ruling A15).
const SEEN_APPS: usize = 32;

/// Puts `app` first among the apps seen, in place of an earlier sighting of it (whose name may be older), and lets
/// the oldest go beyond [`SEEN_APPS`].
fn see(seen: &mut Vec<App>, app: App) {
    seen.retain(|earlier| earlier.id() != app.id());
    seen.insert(0, app);
    seen.truncate(SEEN_APPS);
}

/// The session's view port: what the session shows goes to the app thread with the time it was shown, on the
/// session thread, without waiting (ruling S1).
struct ViewPort(Sender<AppEvent>);

impl ViewSink for ViewPort {
    fn show(&mut self, view: &SessionView) {
        let _ = self.0.send(AppEvent::Session(*view, Instant::now()));
    }
}
