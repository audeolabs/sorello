//! The tray's scenes (ui.md, 8.2): the menu's rows as text, since Windows alone draws the menu, and
//! the icon's pixels on a taskbar's colour, since Windows alone draws those too. Neither goes through Rune's
//! renderer: the menu is text and the icon is the very bytes `rune::Tray` is given, laid over a backdrop the way
//! Windows blends a 32-bit icon (straight alpha, in sRGB).

use sorello_ui::components::mark_pixels;
use sorello_ui::screens::shortcuts::Recorder;
use sorello_ui::status::{
    AppStatus, Download, MicrophoneAccess, ModelProblem, ModelStatus, ShortcutsState,
};
use sorello_ui::tray::{TrayRow, TrayValue, tray_icon, tray_icon_size};

use super::{model_size, shortcuts};
use crate::scene::{Output, Scene};

/// The sample menu: the shortcuts' sample keys (Hold to Talk on Left Ctrl+Left Win, Tap to Toggle on
/// Ctrl+Alt+Space, Paste Again unset), a last dictation to copy, and the release build's name.
fn sample(status: AppStatus) -> TrayValue {
    let shortcuts = shortcuts::sample();
    let keys = |recorder: Recorder| match recorder {
        Recorder::Idle { keys, .. } => keys,
        Recorder::Listening => None,
    };
    TrayValue {
        app_name: "Sorello".into(),
        status,
        hold: keys(shortcuts.hold),
        toggle: keys(shortcuts.toggle),
        paste_again: keys(shortcuts.paste_again),
        has_last_dictation: true,
    }
}

/// The menu as the Mac's snapshot tool writes its own (`menu-*.txt`): a line per row saying what it is (heading,
/// separator, command, unavailable, or not a command), its glyph (none on Windows), its title and its trailing
/// keys, the first three columns padded to the widest entry plus two spaces, trailing spaces trimmed.
fn menu_text(rows: &[TrayRow]) -> String {
    let lines: Vec<Vec<&str>> = rows
        .iter()
        .map(|row| match row {
            TrayRow::Separator => vec!["separator"],
            TrayRow::State(text) => vec!["not a command", "", text, ""],
            TrayRow::Heading(text) => vec!["heading", "", text, ""],
            TrayRow::Command {
                title,
                keys,
                enabled,
                ..
            } => vec![
                if *enabled { "command" } else { "unavailable" },
                "",
                title,
                keys.as_deref().unwrap_or(""),
            ],
        })
        .collect();
    let width = |column: usize| {
        lines
            .iter()
            .filter_map(|fields| fields.get(column))
            .map(|field| field.chars().count())
            .max()
            .unwrap_or(0)
    };
    let widths = [width(0), width(1), width(2)];
    let mut text = String::new();
    for fields in &lines {
        let mut line = String::new();
        for (column, field) in fields.iter().enumerate() {
            line.push_str(field);
            if let Some(width) = widths.get(column) {
                let pad = width + 2 - field.chars().count();
                line.extend(std::iter::repeat_n(' ', pad));
            }
        }
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

fn menu(name: &str, value: TrayValue) -> Scene {
    let text = menu_text(&value.rows());
    Scene {
        name: name.to_string(),
        render: Box::new(move |_| Output::Text(text.clone())),
    }
}

/// A dark taskbar's colour on Windows 11.
const DARK_TASKBAR: [u8; 3] = [0x20, 0x20, 0x20];
/// A light taskbar's colour on Windows 11.
const LIGHT_TASKBAR: [u8; 3] = [0xF3, 0xF3, 0xF3];

/// An opaque RGBA picture being put together.
struct Canvas {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Canvas {
    fn new(width: u32, height: u32, fill: [u8; 3]) -> Self {
        let rgba = (0..width * height)
            .flat_map(|_| [fill[0], fill[1], fill[2], 255])
            .collect();
        Canvas {
            width,
            height,
            rgba,
        }
    }

    /// Lays the straight-alpha `icon` (`side` × `side`) over the canvas at (`left`, `top`), each icon pixel drawn as
    /// a `zoom` × `zoom` block.
    fn lay(&mut self, icon: &[u8], side: u32, left: u32, top: u32, zoom: u32) {
        for (i, pixel) in icon.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i as u32 % side, i as u32 / side);
            let alpha = u32::from(pixel[3]);
            for dy in 0..zoom {
                for dx in 0..zoom {
                    let (cx, cy) = (left + x * zoom + dx, top + y * zoom + dy);
                    if cx >= self.width || cy >= self.height {
                        continue;
                    }
                    let at = ((cy * self.width + cx) * 4) as usize;
                    for (under, &over) in self.rgba[at..at + 3].iter_mut().zip(&pixel[..3]) {
                        let (under32, over32) = (u32::from(*under), u32::from(over));
                        *under = ((over32 * alpha + under32 * (255 - alpha) + 127) / 255) as u8;
                    }
                }
            }
        }
    }

    fn output(self) -> Output {
        Output::Image {
            width: self.width,
            height: self.height,
            rgba: self.rgba,
        }
    }
}

/// Scales at which the tray icon is shown as Windows shows it: each in a slot of the taskbar at that scale.
const TASKBAR_SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];
/// The DPI of every scale Windows offers, 100 % to 500 %: every size the icon can be asked for.
const EVERY_DPI: [u32; 12] = [96, 120, 144, 168, 192, 216, 240, 288, 336, 384, 432, 480];

/// The icon at 100 %, 125 %, 150 % and 200 % side by side, each centred in a 32 × 48 DIP slot of a taskbar at its
/// scale, pixel for pixel as the screen shows it.
fn on_the_taskbar(name: &str, light: bool) -> Scene {
    Scene {
        name: name.to_string(),
        render: Box::new(move |_| {
            let slots: Vec<(u32, u32, u32)> = TASKBAR_SCALES
                .iter()
                .map(|&scale| {
                    let side = tray_icon_size((96.0 * scale) as u32);
                    ((32.0 * scale) as u32, (48.0 * scale) as u32, side)
                })
                .collect();
            let width = slots.iter().map(|s| s.0).sum();
            let height = slots.iter().map(|s| s.1).max().unwrap_or(0);
            let mut canvas = Canvas::new(width, height, backdrop(light));
            let mut left = 0;
            for (slot_w, _, side) in slots {
                let icon = tray_icon(side, light);
                canvas.lay(
                    &icon,
                    side,
                    left + (slot_w - side) / 2,
                    (height - side) / 2,
                    1,
                );
                left += slot_w;
            }
            canvas.output()
        }),
    }
}

/// The icon at every size Windows can ask for, 16 to 80 pixels, 8 pixels apart, pixel for pixel.
fn every_size(name: &str, light: bool) -> Scene {
    let sizes: Vec<u32> = EVERY_DPI.iter().map(|&dpi| tray_icon_size(dpi)).collect();
    strip(name, light, sizes, 1)
}

/// The four sizes of the common scales, every pixel drawn as an 8 × 8 block, to judge a dot under two pixels
/// across.
fn magnified(name: &str, light: bool) -> Scene {
    let sizes = TASKBAR_SCALES
        .iter()
        .map(|&scale| tray_icon_size((96.0 * scale) as u32))
        .collect();
    strip(name, light, sizes, 8)
}

/// Four dot weights side by side, one row each, top to bottom: the mark's own (1), the Mac's menu bar's (1.12,
/// which the icon uses), a heavier one (1.3) and 1.5. Above about 1.41 neighbouring dots meet, so the row loses its
/// even gaps.
const WEIGHTS: [f32; 4] = [1.0, 1.12, 1.3, 1.5];

/// The icon at each of [`WEIGHTS`] and at 16, 20, 24 and 32 pixels, on a dark taskbar, every pixel a 6 × 6 block.
/// Only the middle half of each square is drawn, where the mark is.
fn weights(name: &str) -> Scene {
    Scene {
        name: name.to_string(),
        render: Box::new(|_| {
            let zoom = 6;
            let gap = 8 * zoom;
            let sizes: Vec<u32> = TASKBAR_SCALES
                .iter()
                .map(|&scale| tray_icon_size((96.0 * scale) as u32))
                .collect();
            let pitch = 16 * zoom;
            let width = sizes.iter().map(|s| s * zoom + gap).sum::<u32>() + gap;
            let height = pitch * WEIGHTS.len() as u32 + gap;
            let mut canvas = Canvas::new(width, height, DARK_TASKBAR);
            for (row, &weight) in WEIGHTS.iter().enumerate() {
                let middle = gap / 2 + pitch * row as u32 + pitch / 2;
                let mut left = gap;
                for &side in &sizes {
                    // The middle half of the square's rows: the whole mark at every weight here.
                    let icon = mark_pixels(side, [255, 255, 255], weight);
                    let row_bytes = (side * 4) as usize;
                    let band =
                        &icon[row_bytes * (side / 4) as usize..row_bytes * (side * 3 / 4) as usize];
                    canvas.lay(band, side, left, middle - side * zoom / 4, zoom);
                    left += side * zoom + gap;
                }
            }
            canvas.output()
        }),
    }
}

fn strip(name: &str, light: bool, sizes: Vec<u32>, zoom: u32) -> Scene {
    Scene {
        name: name.to_string(),
        render: Box::new(move |_| {
            let gap = 8 * zoom;
            let width = sizes.iter().map(|s| s * zoom + gap).sum::<u32>() + gap;
            let height = sizes.iter().max().copied().unwrap_or(0) * zoom + 2 * gap;
            let mut canvas = Canvas::new(width, height, backdrop(light));
            let mut left = gap;
            for &side in &sizes {
                let icon = tray_icon(side, light);
                canvas.lay(&icon, side, left, (height - side * zoom) / 2, zoom);
                left += side * zoom + gap;
            }
            canvas.output()
        }),
    }
}

fn backdrop(light: bool) -> [u8; 3] {
    if light { LIGHT_TASKBAR } else { DARK_TASKBAR }
}

/// Every menu state ui.md 8.2 lists (with Copy available where the Mac's menu of that state has it), then the icon
/// on a dark and a light taskbar, and the icon at several weights beside the one ruling U19 chose.
pub fn scenes() -> Vec<Scene> {
    let missing = |download| ModelStatus::Missing {
        size: model_size(),
        download,
    };
    let state = |status: AppStatus, has_last_dictation: bool| TrayValue {
        has_last_dictation,
        ..sample(status)
    };
    let ready = AppStatus::READY;
    vec![
        menu("menu-ready", state(ready, true)),
        menu(
            "menu-preparing",
            state(
                AppStatus {
                    model: ModelStatus::Preparing,
                    ..ready
                },
                false,
            ),
        ),
        menu(
            "menu-microphone-blocked",
            state(
                AppStatus {
                    microphone: MicrophoneAccess::Blocked,
                    ..ready
                },
                false,
            ),
        ),
        menu(
            "menu-model-failed",
            state(
                AppStatus {
                    model: ModelStatus::Failed(ModelProblem::CouldNotLoad),
                    ..ready
                },
                false,
            ),
        ),
        menu(
            "menu-model-stopped",
            state(
                AppStatus {
                    model: ModelStatus::Failed(ModelProblem::Stopped),
                    ..ready
                },
                false,
            ),
        ),
        menu(
            "menu-model-damaged",
            state(
                AppStatus {
                    model: ModelStatus::Damaged { size: model_size() },
                    ..ready
                },
                false,
            ),
        ),
        menu(
            "menu-model-not-downloaded",
            state(
                AppStatus {
                    model: missing(Download::NotStarted),
                    ..ready
                },
                false,
            ),
        ),
        menu(
            "menu-model-downloading",
            state(
                AppStatus {
                    model: missing(Download::Downloading {
                        received: model_size() / 2,
                    }),
                    ..ready
                },
                false,
            ),
        ),
        menu("menu-no-last-dictation", state(ready, false)),
        menu(
            "menu-shortcuts-paused",
            state(
                AppStatus {
                    shortcuts: ShortcutsState::PausedSecureDesktop,
                    ..ready
                },
                true,
            ),
        ),
        on_the_taskbar("mark-tray-dark", false),
        on_the_taskbar("mark-tray-light", true),
        every_size("mark-tray-dark-every-size", false),
        every_size("mark-tray-light-every-size", true),
        magnified("mark-tray-dark-magnified", false),
        magnified("mark-tray-light-magnified", true),
        weights("mark-tray-weights"),
    ]
}
