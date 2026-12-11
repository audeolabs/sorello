//! The pill's composite sheets (ui.md, 8.1, the paragraph after the states table), drawn to sit
//! beside the Mac's sheets of the same sequences (`Sources/SorelloUI/Pill/PillSnapshots.swift`): per monitor, a
//! contact sheet of every state and the drop frame by frame; and the toggle state at 1x, 1.25x and 1.5x with each
//! physical pixel shown as a 2 × 2 block, so the pixel snapping at fractional scales can be judged.
//!
//! A sheet's cells are the pill's own scenes, rendered as they are on their own and copied into the sheet pixel for
//! pixel; only the background, the title and the captions are drawn by the sheet. So a cell can never differ from
//! the single image of the same state.

use std::sync::mpsc;

use rune::{Cx, El, Env, Runtime, el, text};
use sorello_design::Rect;
use sorello_ui::pill::{Appearance, LevelFeed, Pill, PillInput, PillValue};
use sorello_ui::theme;

use super::pill::{
    self as states, BOTTOM, Backdrop, Moment, Monitor, SENTENCE, SPOKEN, START, TOP,
};
use crate::scene::{Output, Renderer, Scene};

/// A sheet's title band, and each cell's caption band above its picture, in DIPs (the Mac's sheet's).
const TITLE_BAND: f64 = 34.0;
const CAPTION_BAND: f64 = 22.0;
/// The scale every sheet is drawn at, as the single scenes are.
const SHEET_SCALE: f64 = 2.0;
/// The moments the drop is drawn at, from the start until it has settled (the Mac's `dropMoments`).
const DROP_MOMENTS: [f64; 10] = [0.0, 0.02, 0.04, 0.06, 0.08, 0.11, 0.15, 0.20, 0.28, 0.45];
/// The drop's crop round the top middle, and its columns.
const DROP_CROP: (f64, f64) = (260.0, 96.0);
const DROP_COLUMNS: usize = 5;
/// The fractional-scale pictures: the crop drawn, and how many image pixels show one physical pixel across.
const PIXEL_CROP: (f64, f64) = (400.0, 104.0);
const MAGNIFICATION: usize = 2;

/// The contact sheet and the drop on each monitor, then the toggle state at each scale.
pub fn scenes() -> Vec<Scene> {
    let mut scenes = Vec::new();
    for monitor in [BOTTOM, TOP] {
        scenes.push(contact_sheet(monitor));
        scenes.push(drop_sheet(monitor));
    }
    for (label, scale) in [("1x", 1.0), ("1.25x", 1.25), ("1.5x", 1.5)] {
        scenes.push(pixel_preview(label, Monitor { scale, ..BOTTOM }));
    }
    scenes
}

/// What a monitor is called in a sheet's title.
fn title(monitor: Monitor) -> &'static str {
    match monitor.name {
        "top" => "Taskbar at the top",
        _ => "Taskbar at the bottom",
    }
}

/// A state's caption: the Mac's where the state is the Mac's, else in the same manner. A state the list does not
/// know is captioned with its name, so a new state still shows on the sheet.
fn caption(state: &str) -> &str {
    match state {
        "listening-silent" => "Listening, silence",
        "listening-speaking" => "Listening, mid-sentence",
        "listening-toggle" => "Tap to Toggle, with Cancel",
        "listening-prompt" => "Prompt style",
        "listening-ten-minutes" => "Listening, ten minutes in",
        "waiting" => "Transcribing",
        "waiting-preparing" => "Preparing the model",
        "notice-error" => "An error",
        "notice-information" => "Information",
        "notice-clipboard" => "Left on the clipboard",
        "notice-elevated" => "Left on the clipboard, an administrator\u{2019}s window",
        "contrast-listening" => "Contrast theme",
        "contrast-notice" => "Contrast theme, notice",
        "animations-off-listening" => "Animation effects off, listening",
        "animations-off-waiting" => "Animation effects off, waiting",
        other => other,
    }
}

/// Every state the pill's scenes draw on `monitor`, two columns, a caption over each.
fn contact_sheet(monitor: Monitor) -> Scene {
    Scene {
        name: format!("pill-{}-contact-sheet", monitor.name),
        render: Box::new(move |renderer: &mut Renderer| {
            let prefix = format!("pill-{}-", monitor.name);
            let cells: Vec<(String, Output)> = states::scenes()
                .into_iter()
                .filter_map(|scene| {
                    let state = scene.name.strip_prefix(&prefix)?.to_string();
                    Some((caption(&state).to_string(), (scene.render)(renderer)))
                })
                .collect();
            let first = cells.first().map(|(_, image)| image);
            let cell = first.map_or((600.0, 184.0), dips);
            sheet(renderer, title(monitor).to_string(), cell, 2, cells)
        }),
    }
}

/// Hold to Talk and Tap to Toggle dropping from the work area's top and going back up, at each of the drop's
/// moments.
fn drop_sheet(monitor: Monitor) -> Scene {
    Scene {
        name: format!("pill-{}-drop", monitor.name),
        render: Box::new(move |renderer: &mut Renderer| {
            let rows = [
                ("Hold, down", false, false),
                ("Hold, up", false, true),
                ("Toggle, down", true, false),
                ("Toggle, up", true, true),
            ];
            let mut cells = Vec::new();
            for (name, toggle, leaving) in rows {
                for t in DROP_MOMENTS {
                    let pill = if leaving {
                        going_up(monitor, toggle, t)
                    } else {
                        dropping(monitor, toggle, t)
                    };
                    let caption = format!("{name}, {t:.2} s");
                    cells.push((caption, draw(renderer, pill, monitor, DROP_CROP)));
                }
            }
            sheet(
                renderer,
                format!("{}: the drop", title(monitor)),
                DROP_CROP,
                DROP_COLUMNS,
                cells,
            )
        }),
    }
}

/// A dictation shown on a hidden pill, `t` seconds into its drop. The voice is heard from the moment it is
/// shown, as a dictation's is: the sentence from its first level, a level each tenth of a second, a frame each
/// sixtieth.
fn dropping(monitor: Monitor, toggle: bool, t: f64) -> Pill {
    let feed = LevelFeed::new();
    let (events, _) = mpsc::channel();
    let display = monitor.display();
    let mut pill = Pill::new(display, feed.clone(), events);
    pill.show_at(
        PillInput {
            value: states::listening(12.0, toggle, false),
            display,
            appearance: Appearance::default(),
        },
        START,
    );
    let frames = (t * 60.0 + 1e-9).floor() as usize;
    for frame in 0..frames {
        if frame % 6 == 0 {
            let level = SENTENCE[(frame / 6).min(SENTENCE.len() - 1)];
            feed.heard(&states::block(level));
        }
        pill.advance(START + (frame + 1) as f64 / 60.0);
    }
    pill.advance(START + t);
    pill
}

/// The pill of `listening-speaking` (or `-toggle`) hidden, `t` seconds into its going back up.
fn going_up(monitor: Monitor, toggle: bool, t: f64) -> Pill {
    let moment = Moment::Speaking(states::listening(SPOKEN, toggle, false));
    let mut pill = states::pill_at(monitor, Appearance::default(), &moment);
    let hidden_at = pill.clock();
    let hidden = PillInput {
        value: PillValue::Hidden,
        ..pill.input().clone()
    };
    pill.show_at(hidden, hidden_at);
    pill.advance(hidden_at + t);
    pill
}

/// `pill` over the wallpaper, in a `crop` of `monitor` round its top middle, as the single scenes draw it.
fn draw(renderer: &mut Renderer, pill: Pill, monitor: Monitor, crop: (f64, f64)) -> Output {
    let crop = Rect::new((monitor.size.0 - crop.0) / 2.0, 0.0, crop.0, crop.1);
    let size = (crop.width as f32, crop.height as f32);
    let mut rt = Runtime::new(
        Backdrop {
            pill,
            monitor,
            crop,
        },
        states::backdrop_view,
        size,
        Env::new(true, monitor.scale as f32),
    );
    rt.frame(0.0);
    renderer.draw(&mut rt, size, monitor.scale as f32)
}

/// The toggle state laid out and drawn at `monitor`'s scale, each physical pixel shown as a 2 × 2 block.
fn pixel_preview(label: &'static str, monitor: Monitor) -> Scene {
    Scene {
        name: format!("pill-{}-toggle-at-{label}", monitor.name),
        render: Box::new(move |renderer: &mut Renderer| {
            let toggle = Moment::Speaking(states::listening(SPOKEN, true, false));
            let scene = states::scene(
                String::new(),
                monitor,
                PIXEL_CROP,
                Appearance::default(),
                toggle,
            );
            match (scene.render)(renderer) {
                Output::Image {
                    width,
                    height,
                    rgba,
                } => magnify(width, height, &rgba, MAGNIFICATION),
                text => text,
            }
        }),
    }
}

/// An image's size in DIPs at the sheet's scale.
fn dips(image: &Output) -> (f64, f64) {
    match image {
        Output::Image { width, height, .. } => (
            f64::from(*width) / SHEET_SCALE,
            f64::from(*height) / SHEET_SCALE,
        ),
        Output::Text(_) => (0.0, 0.0),
    }
}

/// The sheet's title and captions, which are all it draws itself.
struct Chrome {
    title: String,
    /// Each caption and the top left of its cell, in DIPs.
    captions: Vec<(String, f64, f64)>,
}

fn chrome_view(chrome: &Chrome, _: &mut Cx<Chrome>) -> El {
    let mut root = el().w_full().h_full().fill(theme::screen()).child(
        el().absolute(14.0, 8.0).child(
            text(chrome.title.as_str())
                .font(theme::body(15.0, 600.0))
                .color(theme::ink()),
        ),
    );
    for (caption, x, y) in &chrome.captions {
        root = root.child(
            el().absolute((x + 14.0) as f32, (y + 4.0) as f32).child(
                text(caption.as_str())
                    .font(theme::body(12.0, 600.0))
                    .color(theme::secondary()),
            ),
        );
    }
    root
}

/// A sheet `columns` cells across, each a `cell`-sized picture (DIPs) under a caption, under a title: the chrome
/// drawn by Rune, then each cell's image copied into it.
fn sheet(
    renderer: &mut Renderer,
    title: String,
    cell: (f64, f64),
    columns: usize,
    cells: Vec<(String, Output)>,
) -> Output {
    let rows = cells.len().div_ceil(columns);
    let size = (
        cell.0 * columns as f64,
        TITLE_BAND + (cell.1 + CAPTION_BAND) * rows as f64,
    );
    let origin = |index: usize| {
        (
            (index % columns) as f64 * cell.0,
            TITLE_BAND + (index / columns) as f64 * (cell.1 + CAPTION_BAND),
        )
    };
    let captions = cells
        .iter()
        .enumerate()
        .map(|(index, (caption, _))| {
            let (x, y) = origin(index);
            (caption.clone(), x, y)
        })
        .collect();
    let dip_size = (size.0 as f32, size.1 as f32);
    let mut rt = Runtime::new(
        Chrome { title, captions },
        chrome_view,
        dip_size,
        Env::new(true, SHEET_SCALE as f32),
    );
    rt.frame(0.0);
    let (width, height, mut rgba) = match renderer.draw(&mut rt, dip_size, SHEET_SCALE as f32) {
        Output::Image {
            width,
            height,
            rgba,
        } => (width, height, rgba),
        text => return text,
    };
    for (index, (_, image)) in cells.iter().enumerate() {
        if let Output::Image {
            width: w,
            height: h,
            rgba: pixels,
        } = image
        {
            let (x, y) = origin(index);
            let at = (
                (x * SHEET_SCALE).round() as usize,
                ((y + CAPTION_BAND) * SHEET_SCALE).round() as usize,
            );
            copy_into(
                (width as usize, height as usize, &mut rgba),
                (*w as usize, *h as usize, pixels),
                at,
            );
        }
    }
    Output::Image {
        width,
        height,
        rgba,
    }
}

/// Copies the RGBA image `from` into `into` with its top left at `at`, cutting whatever falls outside.
fn copy_into(into: (usize, usize, &mut [u8]), from: (usize, usize, &[u8]), at: (usize, usize)) {
    let (width, height, target) = into;
    let (w, h, source) = from;
    let across = w.min(width.saturating_sub(at.0));
    for row in 0..h.min(height.saturating_sub(at.1)) {
        let to = ((at.1 + row) * width + at.0) * 4;
        let start = row * w * 4;
        target[to..to + across * 4].copy_from_slice(&source[start..start + across * 4]);
    }
}

/// The RGBA image with every pixel repeated `k` times across and down.
fn magnify(width: u32, height: u32, rgba: &[u8], k: usize) -> Output {
    let (w, h) = (width as usize, height as usize);
    let mut out = Vec::with_capacity(w * h * 4 * k * k);
    for row in rgba.chunks_exact(w * 4).take(h) {
        let mut wide = Vec::with_capacity(w * 4 * k);
        for pixel in row.as_chunks::<4>().0 {
            for _ in 0..k {
                wide.extend_from_slice(pixel);
            }
        }
        for _ in 0..k {
            out.extend_from_slice(&wide);
        }
    }
    Output::Image {
        width: width * k as u32,
        height: height * k as u32,
        rgba: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnifying_shows_each_pixel_as_a_block() {
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let image: Vec<u8> = [red, blue].concat();
        let Output::Image {
            width,
            height,
            rgba,
        } = magnify(2, 1, &image, 2)
        else {
            panic!("an image")
        };
        assert_eq!((width, height), (4, 2));
        let row: Vec<u8> = [red, red, blue, blue].concat();
        assert_eq!(rgba, [row.clone(), row].concat());
    }

    #[test]
    fn a_cell_is_copied_pixel_for_pixel_and_cut_at_the_edge() {
        let mut sheet = vec![0u8; 3 * 2 * 4];
        let cell = vec![9u8; 2 * 2 * 4];
        copy_into((3, 2, &mut sheet), (2, 2, &cell), (2, 1));
        let mut expected = vec![0u8; 3 * 2 * 4];
        expected[(3 + 2) * 4..(3 + 3) * 4].copy_from_slice(&[9; 4]);
        assert_eq!(sheet, expected);
    }
}
