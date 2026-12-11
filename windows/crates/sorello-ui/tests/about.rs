//! About's contract (ui.md, 4.9): what it shows from its
//! value, the one action each View reports, and the mark as `components` draws it, as elements and as the tray's
//! pixels, where `sorello_design::mark::fitted` puts it.

mod support;

use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, el};
use sorello_design::mark::{self, FittedMark};
use sorello_design::{Dot, Rect};
use sorello_ui::components::{mark, mark_emblem, mark_pixels};
use sorello_ui::main_window::{MainAction, MainValue, MainWindow, Section};
use sorello_ui::screens::about::{AboutAction, NoticeId, NoticeRow, NoticeText, ShownNotice};
use sorello_ui::theme::metrics;
use support::{click, reported, sample, settle, spoken, window};

fn about(
    change: impl FnOnce(&mut MainValue),
) -> (Runtime<MainWindow>, std::sync::mpsc::Receiver<MainAction>) {
    let mut value = sample();
    change(&mut value);
    window(value, Section::About)
}

fn notice(id: &str, title: &str, detail: &str) -> NoticeRow {
    NoticeRow {
        id: NoticeId(id.into()),
        title: title.into(),
        detail: detail.into(),
    }
}

/// The sample with the model's notice and two others, as the app gives them.
fn with_notices(v: &mut MainValue) {
    v.about.model_notice = notice(
        "model",
        "kea-b-0.1",
        "Derived from NVIDIA Parakeet v2, CC-BY-4.0. Licence and attribution.",
    );
    v.about.notices = vec![
        notice("urbanist", "Urbanist", "SIL Open Font License 1.1."),
        notice("rune", "Rune", "MIT, and the crates it brings."),
    ];
}

#[test]
fn the_name_and_version_are_the_values_never_the_codes() {
    let (rt, _) = about(|v| {
        v.about.app_name = "Sorello Dev".into();
        v.about.version = "9.8.7".into();
        v.about.build = Some("654".into());
    });
    let read = spoken(&rt);
    assert!(read.contains("Sorello Dev"), "{read}");
    assert!(read.contains("Version 9.8.7 (654)"), "{read}");
    assert!(rt.find("about/emblem").is_some());
    assert!(rt.find("about/name").is_some());
    assert!(rt.find("about/version").is_some());
}

#[test]
fn the_privacy_promise_names_the_pc_and_the_app() {
    let (rt, _) = about(|v| v.about.app_name = "Sorello Dev".into());
    let read = spoken(&rt);
    assert!(read.contains("Nothing you say leaves this PC."), "{read}");
    assert!(
        read.contains(
            "Speech is recognised here, and the Run Log, the dictionary and your settings stay here. \
             Sorello Dev connects to the network only to download its speech model."
        ),
        "{read}"
    );
    assert!(read.contains("Privacy"), "{read}");
}

#[test]
fn every_notice_is_listed_with_its_line_under_its_group() {
    let (rt, _) = about(with_notices);
    let read = spoken(&rt);
    for words in [
        "Speech model",
        "kea-b-0.1",
        "Derived from NVIDIA Parakeet v2, CC-BY-4.0. Licence and attribution.",
        "Acknowledgements",
        "Urbanist",
        "SIL Open Font License 1.1.",
        "Rune",
        "MIT, and the crates it brings.",
    ] {
        assert!(read.contains(words), "{words} in {read}");
    }
}

#[test]
fn each_view_is_named_for_its_notice_and_reports_that_notice() {
    let (mut rt, actions) = about(with_notices);
    let read = spoken(&rt);
    for name in ["View kea-b-0.1", "View Urbanist", "View Rune"] {
        assert!(read.contains(name), "{name} in {read}");
    }
    let cases = [
        ("about/model/view", "model"),
        ("about/notice-0/view", "urbanist"),
        ("about/notice-1/view", "rune"),
    ];
    for (button, id) in cases {
        click(&mut rt, button);
        assert_eq!(
            reported(&actions),
            vec![MainAction::About(AboutAction::ShowNotice(NoticeId(
                id.into()
            )))],
            "{button}"
        );
    }
}

#[test]
fn two_notices_with_one_title_are_told_apart_by_their_ids() {
    let (mut rt, actions) = about(|v| {
        v.about.notices = vec![
            notice("first", "Same", "One."),
            notice("second", "Same", "Two."),
        ];
    });
    click(&mut rt, "about/notice-1/view");
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::ShowNotice(NoticeId(
            "second".into()
        )))]
    );
}

#[test]
fn the_copyright_line_shows_only_when_the_build_has_one() {
    let (rt, _) = about(with_notices);
    assert!(!spoken(&rt).contains("Copyright"));
    let (rt, _) = about(|v| {
        with_notices(v);
        v.about.copyright = Some("Copyright 2026 Example Maker.".into());
    });
    assert!(spoken(&rt).contains("Copyright 2026 Example Maker."));
}

#[test]
fn without_other_notices_there_is_no_acknowledgements_group_but_the_copyright_stays() {
    let (rt, _) = about(|v| {
        v.about.notices = Vec::new();
        v.about.copyright = Some("Copyright 2026 Example Maker.".into());
    });
    let read = spoken(&rt);
    assert!(!read.contains("Acknowledgements"), "{read}");
    assert!(rt.find("about/notices-group").is_none());
    assert!(read.contains("Copyright 2026 Example Maker."), "{read}");
    assert!(rt.find("about/model/view").is_some());
}

#[test]
fn the_page_fits_the_least_window_and_scrolls_to_its_last_notice() {
    let mut value = sample();
    with_notices(&mut value);
    let (sender, actions) = std::sync::mpsc::channel();
    let mut window = MainWindow::new(value, sender);
    window.show_section(Section::About);
    let mut rt = Runtime::new(
        window,
        sorello_ui::main_window::view,
        sorello_ui::theme::metrics::WINDOW_MIN,
        Env::new(true, 2.0),
    );
    rt.frame(0.0);
    rt.wheel(500.0, 300.0, -2000.0);
    support::settle(&mut rt);
    click(&mut rt, "about/notice-1/view");
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::ShowNotice(NoticeId(
            "rune".into()
        )))]
    );
}

// The version line (ruling A14: a build number in brackets only when the build has one).

#[test]
fn the_version_line_has_a_build_number_only_when_the_build_has_one() {
    let (rt, _) = about(|v| {
        v.about.version = "0.0.1".into();
        v.about.build = None;
    });
    let read = spoken(&rt);
    assert!(read.contains("Version 0.0.1"), "{read}");
    assert!(
        !read.contains("Version 0.0.1 ("),
        "no brackets without a build: {read}"
    );
    let (rt, _) = about(|v| {
        v.about.version = "0.0.1".into();
        v.about.build = Some("7".into());
    });
    assert!(spoken(&rt).contains("Version 0.0.1 (7)"));
}

// The notice dialog.

/// An invented licence of `lines` numbered lines, with a blank line after every seventh.
fn invented_licence(lines: usize) -> String {
    let mut text = String::new();
    for n in 1..=lines {
        text.push_str(&format!("Line {n} of an invented licence.\n"));
        if n % 7 == 0 {
            text.push('\n');
        }
    }
    text
}

fn showing(v: &mut MainValue, id: &str, title: &str, text: &str) {
    with_notices(v);
    v.about.shown = Some(ShownNotice {
        id: NoticeId(id.into()),
        title: title.into(),
        text: NoticeText::new(text),
    });
}

const SHORT: &str =
    "Copyright 2026 Example Type Foundry.\n\nPermission is granted to use this invented font.\n";

fn press(rt: &mut Runtime<MainWindow>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

fn focused(rt: &Runtime<MainWindow>) -> String {
    rt.presented_focus_key().unwrap_or_default().to_string()
}

/// The app's answer: the value replaced, as `sorello-app` replaces it.
fn answer(rt: &mut Runtime<MainWindow>, change: impl FnOnce(&mut MainValue)) {
    rt.update(move |w, _| {
        let mut value = w.value().clone();
        change(&mut value);
        w.set(value);
    });
    settle(rt);
}

#[test]
fn view_asks_and_the_dialog_is_the_values_not_the_clicks() {
    let (mut rt, actions) = about(with_notices);
    click(&mut rt, "about/notice-0/view");
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::ShowNotice(NoticeId(
            "urbanist".into()
        )))]
    );
    assert!(rt.find("about/notice-dialog").is_none());
}

#[test]
fn the_dialog_shows_the_notices_title_and_text_as_a_dialog_over_the_window() {
    let (rt, _) = about(|v| showing(v, "urbanist", "Urbanist", SHORT));
    let read = spoken(&rt);
    for words in [
        "Urbanist",
        "Copyright 2026 Example Type Foundry.",
        "Permission is granted to use this invented font.",
        "Close",
        "Urbanist, full text",
        "\"dialog\"",
    ] {
        assert!(read.contains(words), "{words} in {read}");
    }
    assert!(
        !read.contains("Privacy"),
        "the page behind is hidden from a screen reader: {read}"
    );
    assert!(!read.contains("Sections"), "and so is the sidebar: {read}");
    // It covers the whole window, sidebar too.
    let (scrim, _) = rt
        .presented("about/notice-dialog")
        .expect("the dialog is drawn");
    assert_eq!(scrim, [0.0, 0.0, metrics::WINDOW.0, metrics::WINDOW.1]);
}

#[test]
fn close_and_escape_each_ask_once_to_close_and_leave_it_to_the_app() {
    let (mut rt, actions) = about(|v| showing(v, "urbanist", "Urbanist", SHORT));
    click(&mut rt, "about/notice-dialog/close");
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::CloseNotice)]
    );
    assert!(
        rt.find("about/notice-dialog").is_some(),
        "shown until the app says otherwise"
    );
    press(&mut rt, Key::Escape);
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::CloseNotice)]
    );
    answer(&mut rt, |v| v.about.shown = None);
    assert!(rt.find("about/notice-dialog").is_none());
    assert!(reported(&actions).is_empty());
}

#[test]
fn leaving_about_asks_to_close_a_notice_and_nothing_else() {
    let (mut rt, actions) = about(|v| showing(v, "urbanist", "Urbanist", SHORT));
    rt.update(|w, _| w.show_section(Section::Rules));
    settle(&mut rt);
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::CloseNotice)]
    );
    assert!(
        rt.find("about/notice-dialog").is_none(),
        "not drawn over another section"
    );

    let (mut rt, actions) = about(with_notices);
    rt.update(|w, _| w.show_section(Section::Rules));
    settle(&mut rt);
    rt.update(|w, _| w.show_section(Section::About));
    settle(&mut rt);
    assert!(
        reported(&actions).is_empty(),
        "nothing shown, nothing to close"
    );
}

#[test]
fn focus_goes_into_the_dialog_stays_there_and_comes_back_to_its_view() {
    let (mut rt, actions) = about(with_notices);
    rt.update(|_, tx| tx.focus("about/notice-1/view", true));
    settle(&mut rt);
    assert_eq!(focused(&rt), "about/notice-1/view");
    press(&mut rt, Key::Text(" ".into()));
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::ShowNotice(NoticeId(
            "rune".into()
        )))]
    );
    answer(&mut rt, |v| {
        v.about.shown = Some(ShownNotice {
            id: NoticeId("rune".into()),
            title: "Rune".into(),
            text: NoticeText::new(&invented_licence(300)),
        })
    });
    assert_eq!(
        focused(&rt),
        "about/notice-dialog/text",
        "the text takes focus, to be scrolled by keys"
    );
    for _ in 0..6 {
        press(&mut rt, Key::Tab);
        let now = focused(&rt);
        assert!(
            now.starts_with("about/notice-dialog/"),
            "Tab stays in the dialog: {now}"
        );
    }
    press(&mut rt, Key::Escape);
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::CloseNotice)]
    );
    answer(&mut rt, |v| v.about.shown = None);
    assert_eq!(focused(&rt), "about/notice-1/view");
}

#[test]
fn the_longest_texts_first_and_last_lines_are_both_reached_by_scrolling() {
    let text = invented_licence(8_000);
    let (mut rt, _) = about(|v| showing(v, "licence-texts", "Licence texts", &text));
    let read = spoken(&rt);
    assert!(
        read.contains("Line 1 of an invented licence."),
        "the first line shows at once"
    );
    assert!(!read.contains("Line 8000 of"), "the last is far below");
    press(&mut rt, Key::End);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        spoken(&rt).contains("Line 8000 of an invented licence."),
        "End reaches the last line"
    );
    press(&mut rt, Key::Home);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        spoken(&rt).contains("Line 1 of an invented licence."),
        "Home goes back to the first"
    );
}

#[test]
fn the_dialog_and_its_close_fit_the_least_window() {
    let mut value = sample();
    showing(
        &mut value,
        "licence-texts",
        "Licence texts",
        &invented_licence(500),
    );
    let (sender, actions) = std::sync::mpsc::channel();
    let mut window = MainWindow::new(value, sender);
    window.show_section(Section::About);
    let (width, height) = metrics::WINDOW_MIN;
    let mut rt = Runtime::new(
        window,
        sorello_ui::main_window::view,
        (width, height),
        Env::new(true, 2.0),
    );
    rt.frame(0.0);
    settle(&mut rt);
    let ([x, y, w, h], _) = rt
        .presented("about/notice-dialog/close")
        .expect("Close is drawn");
    assert!(
        x >= 0.0 && y >= 0.0 && x + w <= width && y + h <= height,
        "{x} {y} {w} {h}"
    );
    let ([x, y, w, h], _) = rt
        .presented("about/notice-dialog/card")
        .expect("the card is drawn");
    assert!(
        x >= 0.0 && y >= 0.0 && x + w <= width && y + h <= height,
        "{x} {y} {w} {h}"
    );
    click(&mut rt, "about/notice-dialog/close");
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::CloseNotice)]
    );
}

#[test]
fn a_notices_fences_are_not_shown_and_its_headings_are_read_as_headings() {
    let text = "### Text 1\n\nUsed by: invented-crate 1.0.\n\n```text\nInvented Licence\nVersion 1\n```\n\n\
                ~~~\nA second ``` block, quoted.\n~~~\n";
    let (rt, _) = about(|v| showing(v, "licence-texts", "Licence texts", text));
    let read = spoken(&rt);
    assert!(
        read.contains(r#""name":"Text 1","role":"heading""#),
        "{read}"
    );
    for shown in [
        "Used by: invented-crate 1.0.",
        "Invented Licence",
        "Version 1",
        "A second ``` block, quoted.",
    ] {
        assert!(read.contains(shown), "{shown} in {read}");
    }
    assert!(!read.contains("```text"), "{read}");
    assert!(!read.contains("~~~"), "{read}");
    assert!(!read.contains("###"), "{read}");
}

#[test]
fn a_notice_text_is_equal_to_another_with_the_same_characters_and_keeps_them() {
    let a = NoticeText::new(SHORT);
    assert_eq!(a, NoticeText::new(SHORT));
    assert_ne!(a, NoticeText::new("Something else.\n"));
    assert_eq!(a.as_str(), SHORT);
    assert_eq!(
        format!("{a:?}"),
        format!("NoticeText({} bytes)", SHORT.len())
    );
}

// The mark, as elements.

/// A runtime drawing only `content` at the window's top left, 400 × 200, dark, at 2x.
fn alone(content: fn() -> El) -> Runtime<fn() -> El> {
    fn view(content: &fn() -> El, _: &mut Cx<fn() -> El>) -> El {
        el().w_full().h_full().child(content())
    }
    let mut rt = Runtime::new(content, view, (400.0, 200.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt
}

/// Where `key` is drawn: its box, `[x, y, width, height]`, and its opacity.
fn drawn<S: 'static>(rt: &Runtime<S>, key: &str) -> ([f32; 4], f32) {
    rt.presented(key)
        .unwrap_or_else(|| panic!("{key} is not drawn"))
}

fn dot_box(dot: &Dot) -> [f32; 4] {
    let r = dot.radius as f32;
    [
        dot.centre.x as f32 - r,
        dot.centre.y as f32 - r,
        2.0 * r,
        2.0 * r,
    ]
}

fn assert_box(actual: [f32; 4], expected: [f32; 4], what: &str) {
    for (a, e) in actual.iter().zip(expected) {
        assert!(
            (a - e).abs() < 0.01,
            "{what}: drawn {actual:?}, fitted {expected:?}"
        );
    }
}

fn assert_dots_where_fitted<S: 'static>(rt: &Runtime<S>, key: &str, fitted: &FittedMark) {
    for (index, dot) in fitted.row.iter().enumerate() {
        assert_box(
            drawn(rt, &format!("{key}/dot-{index}")).0,
            dot_box(dot),
            &format!("dot {index}"),
        );
    }
    assert_box(
        drawn(rt, &format!("{key}/aurora")).0,
        dot_box(&fitted.accent),
        "aurora dot",
    );
}

#[test]
fn the_mark_draws_every_dot_where_the_design_fits_it() {
    let rt = alone(|| mark("m", (200.0, 60.0), 1.0));
    assert_box(drawn(&rt, "m").0, [0.0, 0.0, 200.0, 60.0], "the mark's box");
    assert_dots_where_fitted(
        &rt,
        "m",
        &mark::fitted(Rect::new(0.0, 0.0, 200.0, 60.0), 1.0),
    );
    let rt = alone(|| mark("m", (40.0, 40.0), 1.5));
    assert_dots_where_fitted(
        &rt,
        "m",
        &mark::fitted(Rect::new(0.0, 0.0, 40.0, 40.0), 1.5),
    );
}

#[test]
fn the_mark_is_decorative() {
    let contents: [fn() -> El; 2] = [|| mark("m", (200.0, 60.0), 1.0), || mark_emblem("m", 1.0)];
    for content in contents {
        let rt = alone(content);
        let read = spoken(&rt);
        for field in ["\"name\"", "\"description\"", "\"value\"", "focusable"] {
            assert!(!read.contains(field), "{field} in {read}");
        }
    }
}

#[test]
fn the_emblem_is_an_island_capsule_with_the_mark_at_its_centre_and_the_glow_on_the_aurora_dot() {
    for scale in [1.0_f32, 1.4] {
        let rt = alone(if scale == 1.0 {
            || mark_emblem("e", 1.0)
        } else {
            || mark_emblem("e", 1.4)
        });
        let s = f64::from(scale);
        let (w, h) = (106.0 * s, 40.0 * s);
        assert_box(
            drawn(&rt, "e").0,
            [0.0, 0.0, w as f32, h as f32],
            "the capsule",
        );
        let fitted = mark::fitted(
            Rect::new(
                (w - 66.0 * s) / 2.0,
                (h - 16.0 * s) / 2.0,
                66.0 * s,
                16.0 * s,
            ),
            1.05,
        );
        assert_dots_where_fitted(&rt, "e", &fitted);
        let glow = 15.0 * scale;
        let (cx, cy) = (fitted.accent.centre.x as f32, fitted.accent.centre.y as f32);
        assert_box(
            drawn(&rt, "e/glow").0,
            [cx - glow, cy - glow, 2.0 * glow, 2.0 * glow],
            "the glow",
        );
    }
}

// The mark, as the tray's pixels.

fn alpha_at(pixels: &[u8], size: u32, x: u32, y: u32) -> u8 {
    pixels[((y * size + x) * 4 + 3) as usize]
}

#[test]
fn the_tray_pixels_are_a_square_of_one_ink() {
    for (size, ink) in [
        (16, [255, 255, 255]),
        (20, [0, 0, 0]),
        (24, [12, 34, 56]),
        (32, [255, 255, 255]),
    ] {
        let pixels = mark_pixels(size, ink, 1.5);
        assert_eq!(pixels.len(), (size * size * 4) as usize, "{size} px");
        let (pixels, rest) = pixels.as_chunks::<4>();
        assert!(rest.is_empty());
        for pixel in pixels {
            assert_eq!(&pixel[..3], &ink, "{size} px");
        }
    }
    assert!(mark_pixels(0, [255, 255, 255], 1.5).is_empty());
}

#[test]
fn the_tray_mark_spans_the_square_and_is_centred_in_its_height() {
    for size in [16_u32, 20, 24, 32, 64] {
        let pixels = mark_pixels(size, [255, 255, 255], 1.5);
        let column_inked = |x: u32| (0..size).any(|y| alpha_at(&pixels, size, x, y) > 0);
        assert!(
            column_inked(0) && column_inked(size - 1),
            "{size} px: fills the width"
        );
        for y in 0..size {
            for x in 0..size {
                let (a, b) = (
                    alpha_at(&pixels, size, x, y),
                    alpha_at(&pixels, size, x, size - 1 - y),
                );
                assert!(
                    a.abs_diff(b) <= 1,
                    "{size} px: rows {y} and its mirror differ at {x}"
                );
            }
        }
        let rows_inked =
            (0..size).filter(|&y| (0..size).any(|x| alpha_at(&pixels, size, x, y) > 0));
        assert!(
            rows_inked.count() < size as usize,
            "{size} px: the mark is a row, not a block"
        );
    }
}

#[test]
fn the_tray_mark_covers_what_its_dots_cover() {
    for size in [16_u32, 32, 64] {
        let weight = 1.5;
        let fitted = mark::fitted(
            Rect::new(0.0, 0.0, f64::from(size), f64::from(size)),
            weight,
        );
        let area = |d: &Dot| std::f64::consts::PI * d.radius * d.radius;
        let expected: f64 = fitted
            .row
            .iter()
            .map(|d| area(d) * (0.35 + 0.65 * d.brightness))
            .sum::<f64>()
            + area(&fitted.accent);
        let pixels = mark_pixels(size, [255, 255, 255], weight as f32);
        let covered: f64 = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| f64::from(p[3]) / 255.0)
            .sum();
        assert!(
            (covered - expected).abs() / expected < 0.03,
            "{size} px: covered {covered:.2} px², the dots {expected:.2}"
        );
    }
}

#[test]
fn the_tray_mark_rises_from_its_faintest_dot_to_a_solid_aurora_dot() {
    let size = 64;
    let fitted = mark::fitted(Rect::new(0.0, 0.0, 64.0, 64.0), 1.5);
    let pixels = mark_pixels(size, [255, 255, 255], 1.5);
    let at_centre = |d: &Dot| {
        alpha_at(
            &pixels,
            size,
            d.centre.x.floor() as u32,
            d.centre.y.floor() as u32,
        )
    };
    assert_eq!(at_centre(&fitted.accent), 255);
    let row: Vec<u8> = fitted.row.iter().map(at_centre).collect();
    assert_eq!(row[0], (255.0 * (0.35 + 0.65 * 0.5_f64)).round() as u8);
    assert_eq!(row[3], 255);
    assert!(row.windows(2).all(|pair| pair[0] < pair[1]), "{row:?}");
}

/// A View clicked with the pointer takes focus as it is pressed (Rune focuses a focusable control on a press unless
/// told not to), so focus has somewhere to come back to when the notice closes, as it does from the keyboard.
#[test]
fn a_clicked_view_has_focus_back_when_its_notice_closes() {
    let (mut rt, actions) = about(with_notices);
    click(&mut rt, "about/notice-1/view");
    assert_eq!(focused(&rt), "about/notice-1/view");
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::ShowNotice(NoticeId(
            "rune".into()
        )))]
    );
    answer(&mut rt, |v| {
        v.about.shown = Some(ShownNotice {
            id: NoticeId("rune".into()),
            title: "Rune".into(),
            text: NoticeText::new(&invented_licence(30)),
        })
    });
    click(&mut rt, "about/notice-dialog/close");
    assert_eq!(
        reported(&actions),
        vec![MainAction::About(AboutAction::CloseNotice)]
    );
    answer(&mut rt, |v| v.about.shown = None);
    assert_eq!(focused(&rt), "about/notice-1/view");
}
