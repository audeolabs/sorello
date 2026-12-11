//! The palette (contract: "Colours"): the tokens, and the legibility the Mac's ARCHITECTURE.md, section 8, asks of
//! them.

use sorello_design::palette::{self, Rgb};

#[test]
fn the_tokens_are_section_eights() {
    assert_eq!(palette::AURORA, Rgb::hex(0x6D_FF_A8));
    assert_eq!(palette::GLACIER, Rgb::hex(0x67_E8_F9));
    assert_eq!(palette::EMBER, Rgb::hex(0xF5_C6_6B));
    assert_eq!(palette::CORAL, Rgb::hex(0xFF_7D_5E));
    assert_eq!(palette::SCREEN, Rgb::hex(0x05_08_0A));
    assert_eq!(palette::CARD, Rgb::hex(0x0F_1A_1C));
    assert_eq!(palette::PILL, Rgb::hex(0x09_09_0A));
    assert_eq!(palette::EDGE, Rgb::hex(0x6E_6E_70));
    assert_eq!(palette::INK, Rgb::hex(0xFF_FF_FF));
    assert_eq!(palette::TOGGLE, Rgb::hex(0x3F_D1_7A));
    assert_eq!(palette::SECONDARY_INK_ALPHA, 0.6);
    assert_eq!(palette::NEUTRAL_DOT_ALPHA, 0.4);
    assert_eq!(
        palette::SHIMMER,
        palette::GLACIER.blended(0.55, palette::INK)
    );
    assert_eq!(palette::edge_width(false), 0.5);
    assert_eq!(palette::edge_width(true), 1.0);
}

#[test]
fn hex_luminance_contrast_and_blending_follow_wcag() {
    let red = Rgb::hex(0xFF_00_80);
    assert_eq!(red.red, 1.0);
    assert_eq!(red.green, 0.0);
    assert!((red.blue - 128.0 / 255.0).abs() < 1e-12);
    assert_eq!(Rgb::hex(0).luminance(), 0.0);
    assert!((palette::INK.luminance() - 1.0).abs() < 1e-12);
    assert!((palette::INK.contrast(Rgb::hex(0)) - 21.0).abs() < 1e-9);
    assert_eq!(
        palette::PILL.contrast(palette::INK),
        palette::INK.contrast(palette::PILL)
    );
    assert!((palette::INK.contrast(palette::INK) - 1.0).abs() < 1e-12);
    let half = palette::INK.blended(0.5, Rgb::hex(0));
    assert_eq!((half.red, half.green, half.blue), (0.5, 0.5, 0.5));
}

/// The Mac's section 8: text meets 4.5:1 on its background and accents 3:1.
#[test]
fn the_pills_ink_and_accents_are_legible() {
    let fill = palette::PILL;
    assert!(palette::INK.contrast(fill) >= 4.5);
    assert!(
        palette::INK
            .blended(palette::SECONDARY_INK_ALPHA, fill)
            .contrast(fill)
            >= 4.5
    );
    for accent in [
        palette::AURORA,
        palette::GLACIER,
        palette::EMBER,
        palette::SHIMMER,
    ] {
        assert!(accent.contrast(fill) >= 3.0, "{accent:?}");
    }
    // The wave's resting dots are still a visible row.
    let resting = palette::INK.blended(sorello_design::wave::REST_BRIGHTNESS, fill);
    assert!(resting.contrast(fill) >= 3.0);
    // The hairline sets the pill off from a dark screen.
    assert!(palette::EDGE.contrast(palette::SCREEN) >= 3.0);
}
