//! The buttons' looks that a caller and a screen reader can tell apart (ui.md, 1.4 and 4.8): an icon button is
//! secondary at rest and ink or coral only under the pointer, an island one is ink on the island, and a primary
//! button may carry coral words.

use rune::{Cx, El, Env, Runtime, col};
use sorello_ui::components::{Button, IconButton};
use sorello_ui::glyph::Glyph;
use sorello_ui::theme;

fn view(_: &(), _: &mut Cx<()>) -> El {
    col()
        .gap(12.0)
        .padding(20.0)
        .child(
            IconButton::new("delete", Glyph::Trash, "Delete")
                .destructive()
                .build(|_: &mut (), _| {}),
        )
        .child(IconButton::new("copy", Glyph::Copy, "Copy").build(|_: &mut (), _| {}))
        .child(
            IconButton::new("play", Glyph::Play, "Play")
                .diameter(28.0)
                .island()
                .nudge(1.0)
                .help("The recording of this dictation")
                .build(|_: &mut (), _| {}),
        )
        .child(Button::quiet("cancel", "Cancel").build(|_: &mut (), _| {}))
        .child(Button::primary_destructive("clear", "Clear All").build(|_: &mut (), _| {}))
}

fn window() -> Runtime<()> {
    let mut rt = Runtime::new((), view, (300.0, 320.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt
}

fn element(rt: &Runtime<()>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("{key} is not on the screen"))
}

fn ink_of(rt: &Runtime<()>, key: &str) -> rune::Color {
    element(rt, key).text_color.expect("a colour")
}

fn hover(rt: &mut Runtime<()>, key: &str) {
    let (x, y) = rt.find(key).expect(key);
    rt.pointer_move(x, y);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

fn same(a: rune::Color, b: rune::Color) -> bool {
    (a.r - b.r).abs() < 0.01
        && (a.g - b.g).abs() < 0.01
        && (a.b - b.b).abs() < 0.01
        && (a.a - b.a).abs() < 0.01
}

#[test]
fn a_destructive_icon_button_is_secondary_at_rest_and_coral_under_the_pointer() {
    let mut rt = window();
    assert!(
        same(ink_of(&rt, "delete/glyph"), theme::secondary()),
        "{:?}",
        ink_of(&rt, "delete/glyph")
    );
    hover(&mut rt, "delete");
    assert!(
        same(ink_of(&rt, "delete/glyph"), theme::coral()),
        "{:?}",
        ink_of(&rt, "delete/glyph")
    );
}

#[test]
fn an_icon_button_turns_to_ink_under_the_pointer() {
    let mut rt = window();
    assert!(same(ink_of(&rt, "copy/glyph"), theme::secondary()));
    hover(&mut rt, "copy");
    assert!(
        same(ink_of(&rt, "copy/glyph"), theme::ink()),
        "{:?}",
        ink_of(&rt, "copy/glyph")
    );
}

#[test]
fn an_island_icon_button_is_ink_on_the_island_nudged_and_described() {
    let rt = window();
    assert!(same(ink_of(&rt, "play/glyph"), theme::ink()));
    let button = element(&rt, "play");
    assert!(same(button.fill, theme::pill()), "{:?}", button.fill);
    assert!(button.border_color.is_some(), "the island's edge");
    let (glyph_x, _) = rt.find("play/glyph").expect("glyph");
    let (button_x, _) = rt.find("play").expect("button");
    assert!(
        (glyph_x - button_x - 1.0).abs() < 0.26,
        "1 DIP right: {}",
        glyph_x - button_x
    );
    assert!(
        rt.accessibility_json()
            .to_string()
            .contains("The recording of this dictation")
    );
}

#[test]
fn a_quiet_button_turns_to_ink_under_the_pointer() {
    let mut rt = window();
    assert!(same(ink_of(&rt, "cancel/label"), theme::secondary()));
    hover(&mut rt, "cancel");
    assert!(
        same(ink_of(&rt, "cancel/label"), theme::ink()),
        "{:?}",
        ink_of(&rt, "cancel/label")
    );
}

#[test]
fn a_primary_destructive_button_has_coral_words_on_the_island() {
    let rt = window();
    assert!(same(ink_of(&rt, "clear/label"), theme::coral()));
    assert!(same(element(&rt, "clear").fill, theme::pill()));
}
