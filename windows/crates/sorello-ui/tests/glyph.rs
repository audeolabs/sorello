//! The glyphs: each draws as large as the Mac's symbol in the same place, without moving anything round it.

use rune::{Cx, El, Env, Runtime, col, row};
use sorello_ui::glyph::Glyph;
use sorello_ui::theme;

struct Sheet;

fn sheet(_: &Sheet, _: &mut Cx<Sheet>) -> El {
    col().items_start().child(
        row()
            .key("sheet")
            .children(Glyph::ALL.iter().map(|g| g.el(14.0, theme::ink()))),
    )
}

#[test]
fn a_glyph_takes_its_size_in_the_layout_and_draws_at_its_optical_scale() {
    let mut rt = Runtime::new(Sheet, sheet, (1400.0, 60.0), Env::new(true, 2.0));
    rt.frame(0.0);
    let icons: Vec<[f32; 4]> = rt
        .elements()
        .into_iter()
        .filter(|e| e.role == "icon")
        .map(|e| e.rect)
        .collect();
    assert_eq!(icons.len(), Glyph::ALL.len());
    for (glyph, rect) in Glyph::ALL.iter().zip(&icons) {
        let drawn = 14.0 * glyph.optical();
        assert!(
            (rect[2] - drawn).abs() < 0.01 && (rect[3] - drawn).abs() < 0.01,
            "{glyph:?} drawn {rect:?}"
        );
    }
    // The row is as wide as the glyphs' boxes alone: drawing larger moves nothing beside them.
    let sheet = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("sheet"))
        .expect("the sheet");
    assert!(
        (sheet.rect[2] - 14.0 * Glyph::ALL.len() as f32).abs() < 0.01,
        "{:?}",
        sheet.rect
    );
}

#[test]
fn every_glyph_is_drawn_near_the_macs_size() {
    // The Mac's symbols are drawn larger than our outlines' 16-unit boxes: every glyph is scaled up, none by more
    // than the most the measurements asked for.
    for glyph in Glyph::ALL {
        let k = glyph.optical();
        assert!((1.0..=2.0).contains(&k), "{glyph:?}: {k}");
    }
}
