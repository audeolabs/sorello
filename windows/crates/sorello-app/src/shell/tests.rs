//! The shell's decisions, tested on any system without a GPU or a window: where an overlay goes, when the pill reads
//! the monitor in front, which overlay each pill event shows or hides, the tray's items, events and icon, the
//! renderer after an overlay could not be shown, a later launch's arguments, the surface's handshake with the app
//! thread, and the forwarding of what the windows report. The surface and the forwarding run against the real app
//! over the simulated platform. What only Rune and Windows can show is listed in `VERIFICATION.md`.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rune::{Availability, TrayEvent, TrayIcon, TrayItem};
use sorello_design::Rect;
use sorello_design::choreography::Controls;
use sorello_design::pill::Display;
use sorello_ui::main_window::{MainAction, MainValue, Section};
use sorello_ui::pill::{
    Appearance, Listening, Notice, NoticeSymbol, PillEvent, PillValue, Tone, Waiting,
};
use sorello_ui::screens::general::GeneralAction;
use sorello_ui::setup::{SetupAction, SetupValue};
use sorello_ui::tray::{TrayCommand, TrayRow, TrayValue, tray_icon};
use sorello_win_shell::{Channel, Identity};

use super::forward::forward;
use super::menu::{self, Drawn, HEADING_ID, STATE_ID, TrayAction};
use super::overlays::{Renderer, after, control_spec, pill_spec};
use super::place::{
    OverlayOp, Part, PillRoute, Placement, Screen, Target, place, primary, reads_display, route,
};
use super::surface::{FirstValues, Shared, ShellSurface, Ui};
use super::{Running, Shell, forward_all, later_launch_opens};
use crate::app::{Config, Sorello, Surface, Window};
use crate::platform::Look;
use crate::simulated::simulated;
use sorello_model::Pin;

/// Bounds a hung thread, not a slow one.
const SOON: Duration = Duration::from_secs(10);

/// A data folder of its own, removed when dropped. (`tests/support` has one too, but the effects' tests already
/// include that module in this test binary, and a module loaded twice is refused.)
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "sorello-shell-{name}-{}-{}",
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

// --- Where an overlay goes ---

fn screen(
    id: u32,
    position: (i32, i32),
    size: (u32, u32),
    taskbar: u32,
    scale: f64,
) -> Screen<u32> {
    Screen {
        id,
        position,
        size,
        work_area: (position, (size.0, size.1 - taskbar)),
        scale,
        primary: position == (0, 0),
    }
}

/// The display `sorello-win-shell` reads for a monitor's work area in physical pixels.
fn display(work: ((i32, i32), (u32, u32)), scale: f64) -> Display {
    let ((x, y), (width, height)) = work;
    Display {
        work_area: Rect::new(
            f64::from(x) / scale,
            f64::from(y) / scale,
            f64::from(width) / scale,
            f64::from(height) / scale,
        ),
        scale,
    }
}

/// A primary monitor at 100 %, one at 150 % to its right, and one at 125 % to its left and above.
fn desk() -> Vec<Screen<u32>> {
    vec![
        screen(1, (0, 0), (1920, 1080), 48, 1.0),
        screen(2, (1920, 0), (2880, 1620), 72, 1.5),
        screen(3, (-2400, -200), (2400, 1350), 60, 1.25),
    ]
}

#[test]
fn an_overlay_on_the_primary_monitor_keeps_its_rectangle() {
    let screens = desk();
    let shown = display(screens[0].work_area, 1.0);
    assert_eq!(
        place(Rect::new(0.0, 0.0, 1920.0, 96.0), &shown, &screens),
        Placement {
            target: Target::Screen(1),
            rect: [0.0, 0.0, 1920.0, 96.0],
        }
    );
}

#[test]
fn an_overlay_on_another_monitor_is_placed_from_that_monitors_corner() {
    let screens = desk();
    let right = display(screens[1].work_area, 1.5);
    assert_eq!(right.work_area.x, 1280.0);
    assert_eq!(
        place(Rect::new(1280.0 + 100.0, 8.0, 50.0, 30.0), &right, &screens),
        Placement {
            target: Target::Screen(2),
            rect: [100.0, 8.0, 50.0, 30.0],
        }
    );
    let left = display(screens[2].work_area, 1.25);
    assert_eq!((left.work_area.x, left.work_area.y), (-1920.0, -160.0));
    assert_eq!(
        place(
            Rect::new(-1920.0 + 10.0, -160.0 + 8.0, 20.0, 24.0),
            &left,
            &screens
        ),
        Placement {
            target: Target::Screen(3),
            rect: [10.0, 8.0, 20.0, 24.0],
        }
    );
}

#[test]
fn a_taskbar_at_the_top_moves_the_pill_below_it() {
    let monitor = Screen {
        id: 7,
        position: (0, 0),
        size: (2560, 1440),
        work_area: ((0, 96), (2560, 1344)),
        scale: 2.0,
        primary: true,
    };
    let shown = display(monitor.work_area, 2.0);
    let strip = sorello_ui::pill::window_rect(&shown);
    assert_eq!(
        place(strip, &shown, &[monitor]),
        Placement {
            target: Target::Screen(7),
            rect: [0.0, 48.0, 1280.0, 96.0],
        }
    );
}

#[test]
fn a_display_no_listed_monitor_holds_goes_on_the_primary_as_it_is() {
    let away = display(((10_000, 0), (1920, 1032)), 1.0);
    let rect = Rect::new(10_100.0, 8.0, 40.0, 40.0);
    let expected = Placement {
        target: Target::Primary,
        rect: [10_100.0, 8.0, 40.0, 40.0],
    };
    assert_eq!(place(rect, &away, &desk()), expected);
    assert_eq!(place::<u32>(rect, &away, &[]), expected);
}

#[test]
fn the_primary_monitor_is_its_work_area_at_its_scale() {
    let mut screens = desk();
    screens.rotate_left(1);
    assert_eq!(
        primary(&screens),
        Some(Display {
            work_area: Rect::new(0.0, 0.0, 1920.0, 1032.0),
            scale: 1.0,
        })
    );
    // No monitor says it is primary: the first listed.
    let mut unmarked = vec![screen(2, (1920, 0), (2880, 1620), 72, 1.5)];
    unmarked[0].primary = false;
    assert_eq!(
        primary(&unmarked),
        Some(Display {
            work_area: Rect::new(1280.0, 0.0, 1920.0, 1032.0),
            scale: 1.5,
        })
    );
    // A scale that is not a positive number is 100 %.
    unmarked[0].scale = f64::NAN;
    assert_eq!(primary(&unmarked).map(|d| d.scale), Some(1.0));
    assert_eq!(primary::<u32>(&[]), None);
}

// --- When the pill reads the monitor in front ---

fn listening(dictation: u64, elapsed: f64) -> PillValue {
    PillValue::Listening(Listening {
        dictation,
        elapsed,
        toggle: false,
        prompt: false,
    })
}

fn notice(id: u64) -> PillValue {
    PillValue::Notice(Notice {
        id,
        tone: Tone::Error,
        symbol: NoticeSymbol::NothingHeard,
        text: "Nothing was heard".to_owned(),
    })
}

const WAITING: PillValue = PillValue::Waiting(Waiting::Transcribing);

#[test]
fn the_pill_reads_the_monitor_when_it_comes_out_and_when_a_dictation_starts() {
    let hidden = PillValue::Hidden;
    let cases = [
        (&hidden, listening(1, 0.0), true),
        (&hidden, notice(4), true),
        (&hidden, WAITING, true),
        (&hidden, PillValue::Hidden, false),
        (&listening(1, 0.0), listening(1, 2.5), false),
        (&listening(1, 0.0), listening(2, 0.0), true),
        (&listening(1, 0.0), WAITING, false),
        (&WAITING, listening(2, 0.0), true),
        (&WAITING, notice(4), false),
        (&notice(4), notice(5), false),
        (&notice(4), PillValue::Hidden, false),
        (&listening(1, 3.0), PillValue::Hidden, false),
    ];
    for (shown, next, reads) in cases {
        assert_eq!(
            reads_display(shown, &next),
            reads,
            "{shown:?} then {next:?}"
        );
    }
}

// --- What each pill event asks ---

#[test]
fn stop_and_cancel_go_to_the_app() {
    assert_eq!(route(PillEvent::Stop), PillRoute::App(PillEvent::Stop));
    assert_eq!(route(PillEvent::Cancel), PillRoute::App(PillEvent::Cancel));
}

#[test]
fn each_control_is_shown_on_its_rectangle_or_hidden() {
    let body = Rect::new(800.0, 8.0, 160.0, 36.0);
    let bud = Rect::new(966.0, 12.0, 28.0, 28.0);
    let cases = [
        (
            Some(body),
            Some(bud),
            [
                OverlayOp::Show(Part::Stop, body),
                OverlayOp::Show(Part::Cancel, bud),
            ],
        ),
        (
            Some(body),
            None,
            [
                OverlayOp::Show(Part::Stop, body),
                OverlayOp::Hide(Part::Cancel),
            ],
        ),
        (
            None,
            Some(bud),
            [
                OverlayOp::Hide(Part::Stop),
                OverlayOp::Show(Part::Cancel, bud),
            ],
        ),
        (
            None,
            None,
            [OverlayOp::Hide(Part::Stop), OverlayOp::Hide(Part::Cancel)],
        ),
    ];
    for (stop, cancel, ops) in cases {
        assert_eq!(
            route(PillEvent::Controls(Controls { stop, cancel })),
            PillRoute::Overlays(ops.to_vec())
        );
    }
}

#[test]
fn at_rest_hides_the_controls_then_the_pill() {
    assert_eq!(
        route(PillEvent::AtRest),
        PillRoute::Overlays(vec![
            OverlayOp::Hide(Part::Stop),
            OverlayOp::Hide(Part::Cancel),
            OverlayOp::Hide(Part::Pill),
        ])
    );
}

// --- The renderer ---

#[test]
fn an_overlay_that_cannot_be_shown_moves_the_pill_to_the_cpu_then_to_nothing() {
    use Availability::{Available, Unavailable, Unknown};
    let cases = [
        (Renderer::Gpu, Unknown, Renderer::Gpu),
        (Renderer::Gpu, Available, Renderer::Gpu),
        (Renderer::Gpu, Unavailable, Renderer::Cpu),
        (Renderer::Cpu, Unknown, Renderer::Cpu),
        (Renderer::Cpu, Available, Renderer::Cpu),
        (Renderer::Cpu, Unavailable, Renderer::Gone),
        (Renderer::Gone, Available, Renderer::Gone),
        (Renderer::Gone, Unavailable, Renderer::Gone),
    ];
    for (renderer, availability, next) in cases {
        assert_eq!(
            after(renderer, availability),
            next,
            "{renderer:?} {availability:?}"
        );
    }
}

/// Ruling A34: the Stop control's overlay is made when the loop starts, on either renderer, so Rune knows the
/// monitors and whether the GPU can draw an overlay before the first pill; the pill and Cancel are made at their
/// first show.
#[test]
fn the_stop_control_is_made_when_the_loop_starts_and_the_others_at_their_first_show() {
    use rune::RendererKind::{Cpu, Gpu};
    use sorello_ui::pill::ControlKind::{Cancel, Stop};
    for renderer in [Gpu, Cpu] {
        assert!(
            control_spec(Stop, renderer).options.prewarm,
            "Stop on {renderer:?}"
        );
        assert!(
            !control_spec(Cancel, renderer).options.prewarm,
            "Cancel on {renderer:?}"
        );
        assert!(
            !pill_spec(renderer).options.prewarm,
            "the pill on {renderer:?}"
        );
    }
}

// --- A later launch ---

#[test]
fn a_later_launch_by_the_user_brings_the_window_forward_and_one_at_login_does_not() {
    let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
    assert!(later_launch_opens(&args(&[])));
    assert!(later_launch_opens(&args(&["--something-else"])));
    assert!(!later_launch_opens(&args(&["--login"])));
    assert!(!later_launch_opens(&args(&["--other", "--login"])));
    // The program's name is not among a later launch's arguments, so a first argument is one.
    assert!(!later_launch_opens(&args(&["--login", "--other"])));
}

// --- The tray ---

/// The first values the real app gives its windows, from a scratch folder over the simulated platform.
fn first_values(name: &str) -> FirstValues {
    let data = Scratch::new(name);
    let (platform, _simulation) = simulated(None);
    let (shell, surface, platform) = Shell::new(identity(), platform, || None);
    let app = Sorello::start(config(&data), platform, surface).expect("the app starts");
    let values = shell.shared.first(SOON).expect("the first values");
    let report = app.quit();
    assert!(report.app_thread_ended, "{report:?}");
    values
}

fn identity() -> &'static Identity {
    Identity::of(Channel::Development)
}

fn config(data: &Scratch) -> Config {
    Config {
        data: data.0.clone(),
        identity: identity(),
        pin: Pin::bundled(),
        engine: sorello_engine::ModelOptions::recommended(),
        version: "0.0.1".to_owned(),
        diagnostics: sorello_core::Diagnostics::new(|_| {}),
    }
}

fn tray_value() -> TrayValue {
    first_values("shell-tray").tray
}

#[test]
fn the_tray_menu_has_one_item_per_row_with_the_commands_ids() {
    let value = tray_value();
    let rows = value.rows();
    let items = menu::items(&value, false);
    assert_eq!(items.len(), rows.len());
    for (row, item) in rows.iter().zip(&items) {
        let expected = match row {
            TrayRow::State(text) => TrayItem::action(STATE_ID, *text).enabled(false),
            TrayRow::Heading(text) => TrayItem::action(HEADING_ID, *text).enabled(false),
            TrayRow::Command {
                command,
                title,
                keys: Some(keys),
                enabled,
            } => TrayItem::action(command.id(), format!("{title}\t{keys}")).enabled(*enabled),
            TrayRow::Command {
                command,
                title,
                keys: None,
                enabled,
            } => TrayItem::action(command.id(), title.clone()).enabled(*enabled),
            TrayRow::Separator => TrayItem::Separator,
        };
        assert_eq!(item, &expected);
    }
    // Every command row's id is its command's, both ways: a pick reaches the app as the command the row shows.
    for row in &rows {
        if let TrayRow::Command { command, .. } = row {
            assert_eq!(
                menu::action(&TrayEvent::Menu(command.id().to_owned())),
                TrayAction::Command(*command)
            );
        }
    }
    assert!(rows.iter().any(|row| matches!(
        row,
        TrayRow::Command {
            command: TrayCommand::Quit,
            ..
        }
    )));
}

#[test]
fn windows_menus_show_an_ampersand_as_itself() {
    let mut value = tray_value();
    value.app_name = "Fish & Chips".to_owned();
    let quit = |items: &[TrayItem]| {
        items
            .iter()
            .find(
                |item| matches!(item, TrayItem::Action { id, .. } if id == TrayCommand::Quit.id()),
            )
            .cloned()
    };
    let label = |item: Option<TrayItem>| match item {
        Some(TrayItem::Action { label, .. }) => label,
        other => panic!("no Quit item: {other:?}"),
    };
    assert!(label(quit(&menu::items(&value, true))).contains("Fish && Chips"));
    assert!(label(quit(&menu::items(&value, false))).contains("Fish & Chips"));
}

#[test]
fn only_a_command_picked_reaches_the_app() {
    assert_eq!(
        menu::action(&TrayEvent::Menu(TrayCommand::Quit.id().to_owned())),
        TrayAction::Command(TrayCommand::Quit)
    );
    assert_eq!(
        menu::action(&TrayEvent::Menu(STATE_ID.to_owned())),
        TrayAction::Ignore
    );
    assert_eq!(
        menu::action(&TrayEvent::Menu(HEADING_ID.to_owned())),
        TrayAction::Ignore
    );
    assert_eq!(
        menu::action(&TrayEvent::Menu("elsewhere".to_owned())),
        TrayAction::Ignore
    );
    assert_eq!(menu::action(&TrayEvent::MenuOpened), TrayAction::Opening);
    assert_eq!(
        menu::action(&TrayEvent::Activate { token: None }),
        TrayAction::Ignore
    );
}

#[test]
fn the_tray_icon_is_the_marks_pixels_at_the_notification_areas_size() {
    for (scale, side) in [(1.0, 16), (1.25, 20), (1.5, 24), (2.0, 32), (3.0, 48)] {
        for light in [false, true] {
            assert_eq!(
                menu::icon(scale, light),
                TrayIcon::rgba(side, side, tray_icon(side, light)),
                "scale {scale}, light {light}"
            );
        }
    }
    for odd in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            menu::icon(odd, false),
            TrayIcon::rgba(16, 16, tray_icon(16, false))
        );
    }
    assert_ne!(menu::icon(1.0, false), menu::icon(1.0, true));
}

#[test]
fn the_tray_icon_is_drawn_again_when_the_taskbar_or_the_primary_scale_changes() {
    let drawn = Drawn {
        scale: 1.0,
        light: false,
    };
    assert_eq!(menu::redraw(drawn, Some(1.0), false), None);
    assert_eq!(
        menu::redraw(drawn, None, false),
        None,
        "an unread scale keeps the one drawn"
    );
    assert_eq!(
        menu::redraw(drawn, Some(1.0), true),
        Some(Drawn {
            scale: 1.0,
            light: true
        })
    );
    assert_eq!(
        menu::redraw(drawn, Some(1.5), false),
        Some(Drawn {
            scale: 1.5,
            light: false
        })
    );
    assert_eq!(
        menu::redraw(drawn, None, true),
        Some(Drawn {
            scale: 1.0,
            light: true
        })
    );
}

// --- Forwarding ---

#[test]
fn a_forwarding_thread_keeps_the_order_and_ends_with_its_senders() {
    let (send, receive) = mpsc::channel();
    let got = Arc::new(Mutex::new(Vec::new()));
    let thread = {
        let got = Arc::clone(&got);
        forward("sorello-test-forward", receive, move |n: u32| {
            got.lock().unwrap_or_else(PoisonError::into_inner).push(n);
        })
        .expect("a thread")
    };
    assert_eq!(thread.thread().name(), Some("sorello-test-forward"));
    for n in 0..100 {
        send.send(n).expect("the thread listens");
    }
    drop(send);
    thread.join().expect("the thread ends");
    assert_eq!(
        *got.lock().unwrap_or_else(PoisonError::into_inner),
        (0..100).collect::<Vec<_>>()
    );
}

/// A recording of what the surface gave the windows.
#[derive(Clone, PartialEq, Debug)]
enum Call {
    Main(Box<MainValue>),
    Setup(Box<SetupValue>),
    Tray(TrayValue),
    Pill(PillValue, Option<Display>, Appearance),
    Open(Window),
    CloseSetup,
    Quit,
}

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Call>>>);

impl Recorder {
    fn calls(&self) -> Vec<Call> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn keep(&self, call: Call) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }

    /// Waits until `done` holds for the calls, at most [`SOON`].
    fn wait(&self, done: impl Fn(&[Call]) -> bool) -> bool {
        let deadline = Instant::now() + SOON;
        while Instant::now() < deadline {
            if done(&self.calls()) {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        done(&self.calls())
    }
}

impl Ui for Recorder {
    fn main(&mut self, value: MainValue) {
        self.keep(Call::Main(Box::new(value)));
    }
    fn setup(&mut self, value: SetupValue) {
        self.keep(Call::Setup(Box::new(value)));
    }
    fn tray(&mut self, value: TrayValue) {
        self.keep(Call::Tray(value));
    }
    fn pill(&mut self, value: PillValue, display: Option<Display>, appearance: Appearance) {
        self.keep(Call::Pill(value, display, appearance));
    }
    fn open(&mut self, window: Window) {
        self.keep(Call::Open(window));
    }
    fn close_setup(&mut self) {
        self.keep(Call::CloseSetup);
    }
    fn quit(&mut self) {
        self.keep(Call::Quit);
    }
}

#[test]
fn the_windows_actions_reach_the_app_and_the_pills_events_their_overlays() {
    let data = Scratch::new("shell-forward");
    let (platform, _simulation) = simulated(None);
    let (shell, surface, platform) = Shell::new(identity(), platform, || None);
    let app = Sorello::start(config(&data), platform, surface).expect("the app starts");
    let first = shell.shared.first(SOON).expect("the first values");
    assert!(
        first.main.general.keep_run_log,
        "the Run Log is kept by default"
    );
    let windows = Recorder::default();
    shell.shared.attach(Box::new(windows.clone()));

    let running = Running::new(app);
    let (main, main_rx) = mpsc::channel();
    let (setup, setup_rx) = mpsc::channel();
    let (pill, pill_rx) = mpsc::channel();
    let asked = Arc::new(Mutex::new(Vec::new()));
    {
        let asked = Arc::clone(&asked);
        forward_all(&running, main_rx, setup_rx, pill_rx, move |ops| {
            asked
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(ops);
        });
    }

    main.send(MainAction::General(GeneralAction::SetKeepRunLog(false)))
        .expect("forwarded");
    assert!(
        windows.wait(|calls| calls
            .iter()
            .any(|call| matches!(call, Call::Main(value) if !value.general.keep_run_log))),
        "the main window's switch reached the app, which drew the change"
    );
    setup.send(SetupAction::Finish).expect("forwarded");
    assert!(
        windows.wait(|calls| calls.contains(&Call::CloseSetup)),
        "setup's Finish reached the app, which closed setup"
    );
    pill.send(PillEvent::AtRest).expect("forwarded");
    let deadline = Instant::now() + SOON;
    while asked
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_empty()
        && Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        *asked.lock().unwrap_or_else(PoisonError::into_inner),
        vec![vec![
            OverlayOp::Hide(Part::Stop),
            OverlayOp::Hide(Part::Cancel),
            OverlayOp::Hide(Part::Pill),
        ]]
    );

    let app = running.take().expect("the app is still there");
    let report = app.quit();
    assert!(
        report.session_ended && report.app_thread_ended,
        "{report:?}"
    );
    // Once the app is taken, what the windows report goes nowhere and nothing waits.
    main.send(MainAction::General(GeneralAction::SetKeepRunLog(true)))
        .expect("the thread still listens");
}

// --- The surface ---

/// A desktop whose monitor in front and appearance a test sets.
#[derive(Default)]
struct Desktop(Mutex<(Option<Display>, Appearance)>);

impl Desktop {
    fn set(&self, display: Option<Display>, appearance: Appearance) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = (display, appearance);
    }
}

impl Look for Desktop {
    fn display(&self) -> Option<Display> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).0
    }
    fn appearance(&self) -> Appearance {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).1
    }
    fn light_taskbar(&self) -> bool {
        false
    }
}

const LEFT: Display = Display {
    work_area: Rect::new(0.0, 0.0, 1920.0, 1032.0),
    scale: 1.0,
};
const RIGHT: Display = Display {
    work_area: Rect::new(1280.0, 0.0, 1920.0, 1032.0),
    scale: 1.5,
};
const CALM: Appearance = Appearance {
    reduce_motion: true,
    high_contrast: false,
};

fn attached_surface() -> (ShellSurface, Arc<Desktop>, Recorder) {
    let shared = Shared::new();
    let desktop = Arc::new(Desktop::default());
    let surface = ShellSurface::new(Arc::clone(&shared), Arc::clone(&desktop) as Arc<dyn Look>);
    let windows = Recorder::default();
    shared.attach(Box::new(windows.clone()));
    (surface, desktop, windows)
}

#[test]
fn the_pill_stays_on_its_monitor_for_a_dictation_and_moves_for_the_next() {
    let (mut surface, desktop, windows) = attached_surface();
    desktop.set(Some(LEFT), Appearance::default());
    surface.pill(listening(1, 0.0));
    desktop.set(Some(RIGHT), CALM);
    surface.pill(listening(1, 1.0));
    surface.pill(WAITING);
    surface.pill(PillValue::Hidden);
    surface.pill(notice(9));
    desktop.set(Some(LEFT), Appearance::default());
    surface.pill(listening(2, 0.0));
    assert_eq!(
        windows.calls(),
        vec![
            Call::Pill(listening(1, 0.0), Some(LEFT), Appearance::default()),
            Call::Pill(listening(1, 1.0), Some(LEFT), Appearance::default()),
            Call::Pill(WAITING, Some(LEFT), Appearance::default()),
            Call::Pill(PillValue::Hidden, Some(LEFT), Appearance::default()),
            Call::Pill(notice(9), Some(RIGHT), CALM),
            Call::Pill(listening(2, 0.0), Some(LEFT), Appearance::default()),
        ]
    );
}

#[test]
fn a_monitor_that_cannot_be_read_leaves_the_pill_where_it_was() {
    let (mut surface, desktop, windows) = attached_surface();
    surface.pill(listening(1, 0.0));
    desktop.set(Some(RIGHT), Appearance::default());
    surface.pill(listening(2, 0.0));
    desktop.set(None, CALM);
    surface.pill(listening(3, 0.0));
    assert_eq!(
        windows.calls(),
        vec![
            // Never read: the windows put it on the primary monitor.
            Call::Pill(listening(1, 0.0), None, Appearance::default()),
            Call::Pill(listening(2, 0.0), Some(RIGHT), Appearance::default()),
            Call::Pill(listening(3, 0.0), Some(RIGHT), CALM),
        ]
    );
}

#[test]
fn what_comes_before_the_windows_is_kept_and_given_once_in_order() {
    let values = first_values("shell-pending");
    let shared = Shared::new();
    let desktop = Arc::new(Desktop::default());
    desktop.set(Some(LEFT), Appearance::default());
    let mut surface = ShellSurface::new(Arc::clone(&shared), desktop as Arc<dyn Look>);

    let mut older = values.main.clone();
    older.general.keep_run_log = !older.general.keep_run_log;
    surface.main(older);
    surface.main(values.main.clone());
    surface.setup(values.setup.clone());
    surface.tray(values.tray.clone());
    surface.pill(listening(1, 0.0));
    let first = shared.first(SOON).expect("all three were given");
    assert_eq!(first.main, values.main, "the latest main value");
    assert_eq!(first.setup, values.setup);
    assert_eq!(first.tray, values.tray);

    let mut later = values.tray.clone();
    later.has_last_dictation = !later.has_last_dictation;
    surface.tray(later.clone());
    surface.open(Window::Setup);
    surface.pill(PillValue::Hidden);
    surface.close_setup();
    surface.open(Window::Main(Some(Section::RunLog)));
    surface.quit();
    let windows = Recorder::default();
    shared.attach(Box::new(windows.clone()));
    assert_eq!(
        windows.calls(),
        vec![
            Call::Tray(later),
            Call::Pill(PillValue::Hidden, Some(LEFT), Appearance::default()),
            Call::Open(Window::Setup),
            Call::CloseSetup,
            Call::Open(Window::Main(Some(Section::RunLog))),
            Call::Quit,
        ],
        "the first values are not given again; the rest are, values first, then requests in order"
    );

    surface.setup(values.setup.clone());
    shared.open(Window::Main(None));
    assert_eq!(
        &windows.calls()[6..],
        &[
            Call::Setup(Box::new(values.setup)),
            Call::Open(Window::Main(None))
        ],
        "once attached, every call goes straight to the windows"
    );
    assert!(
        shared.first(Duration::ZERO).is_none(),
        "no first values once attached"
    );
}

#[test]
fn the_shell_waits_for_the_first_values_and_no_longer_than_its_bound() {
    let values = first_values("shell-first");
    let shared = Shared::new();
    let mut surface = ShellSurface::new(
        Arc::clone(&shared),
        Arc::new(Desktop::default()) as Arc<dyn Look>,
    );
    surface.main(values.main.clone());
    surface.setup(values.setup.clone());
    let started = Instant::now();
    assert!(
        shared.first(Duration::from_millis(50)).is_none(),
        "no tray value yet"
    );
    assert!(started.elapsed() < SOON);

    let giver = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        surface.tray(values.tray);
    });
    let started = Instant::now();
    assert!(shared.first(SOON).is_some(), "woken by the last value");
    assert!(started.elapsed() < Duration::from_secs(5));
    giver.join().expect("the giver ends");
}

#[test]
fn the_real_app_draws_through_the_shell_and_quits_through_it() {
    let data = Scratch::new("shell-app");
    let (platform, simulation) = simulated(None);
    let (shell, surface, platform) = Shell::new(identity(), platform, || None);
    // The shell reads the platform's own look, which the app keeps.
    simulation.set_display(Some(RIGHT));
    assert_eq!(shell.look.display(), Some(RIGHT));
    assert_eq!(platform.look.display(), Some(RIGHT));
    let app = Sorello::start(config(&data), platform, surface).expect("the app starts");
    let first = shell.shared.first(SOON).expect("the first values");
    assert_eq!(first.tray.app_name, identity().display_name());
    let windows = Recorder::default();
    shell.shared.attach(Box::new(windows.clone()));

    app.tray(TrayCommand::OpenDictionary);
    app.tray(TrayCommand::Quit);
    assert!(windows.wait(|calls| calls.contains(&Call::Quit)));
    assert!(
        windows
            .calls()
            .contains(&Call::Open(Window::Main(Some(Section::Dictionary))))
    );
    let report = app.quit();
    assert!(
        report.session_ended && report.app_thread_ended,
        "{report:?}"
    );
}
