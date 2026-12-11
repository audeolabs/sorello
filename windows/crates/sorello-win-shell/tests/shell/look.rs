use sorello_win_shell::{
    DesktopAppearance, DipRect, DisplayReading, MAX_SCALE, PixelRect, REG_BINARY, REG_DWORD,
    REG_SZ, RegistryValue, desktop_appearance, display, uses_light_taskbar,
};

/// The scales Windows offers in Settings > Display, as effective DPIs: 100 %, 125 %, 150 %, 175 %, 200 %.
const DPIS: [(u32, f64); 5] = [(96, 1.0), (120, 1.25), (144, 1.5), (168, 1.75), (192, 2.0)];

fn reading(left: i32, top: i32, right: i32, bottom: i32, dpi: u32) -> DisplayReading {
    DisplayReading {
        work_area: PixelRect {
            left,
            top,
            right,
            bottom,
        },
        dpi,
    }
}

/// Every edge of `dips`, multiplied back by `scale`, lands on the physical edge it came from (ruling U6).
fn assert_on_pixels(read: &DisplayReading, dips: DipRect, scale: f64) {
    let area = read.work_area;
    let edges = [
        (dips.x, area.left),
        (dips.y, area.top),
        (dips.x + dips.width, area.right),
        (dips.y + dips.height, area.bottom),
    ];
    for (dip, pixel) in edges {
        assert!(
            (dip * scale - f64::from(pixel)).abs() < 1e-9,
            "{dip} DIP × {scale} is not pixel {pixel}"
        );
    }
}

#[test]
fn the_scale_is_the_dpi_over_96_at_every_setting_windows_offers() {
    for (dpi, scale) in DPIS {
        let shown = display(&reading(0, 0, 3840, 2112, dpi));
        assert_eq!(shown.scale, scale, "dpi {dpi}");
    }
}

#[test]
fn the_work_area_is_its_pixels_over_the_scale() {
    for (dpi, scale) in DPIS {
        let read = reading(0, 0, 3840, 2112, dpi);
        let shown = display(&read);
        assert_eq!(shown.work_area.x, 0.0);
        assert_eq!(shown.work_area.y, 0.0);
        assert!((shown.work_area.width - 3840.0 / scale).abs() < 1e-9);
        assert!((shown.work_area.height - 2112.0 / scale).abs() < 1e-9);
        assert_on_pixels(&read, shown.work_area, shown.scale);
    }
}

#[test]
fn a_monitor_left_of_and_above_the_primary_keeps_its_negative_origin() {
    // A 1920 × 1080 DIP monitor at 150 %, left of the primary and raised 80 DIPs, taskbar at the bottom.
    let read = reading(-2880, -120, 0, 1428, 144);
    let shown = display(&read);
    assert_eq!(shown.scale, 1.5);
    assert_eq!(
        shown.work_area,
        DipRect {
            x: -1920.0,
            y: -80.0,
            width: 1920.0,
            height: 1032.0
        }
    );
    for (dpi, scale) in DPIS {
        let read = reading(-2561, -1443, -7, 13, dpi);
        let shown = display(&read);
        assert!(shown.work_area.x < 0.0 && shown.work_area.y < 0.0);
        assert_on_pixels(&read, shown.work_area, scale);
    }
}

#[test]
fn every_taskbar_position_is_already_outside_the_work_area() {
    // A 2560 × 1440 monitor at 125 % with a 60-pixel taskbar at each edge in turn: the reading is the work area,
    // so the display is exactly what is left.
    let scale = 1.25;
    for (read, expected) in [
        (reading(0, 0, 2560, 1380, 120), (0.0, 0.0, 2048.0, 1104.0)),
        (reading(0, 60, 2560, 1440, 120), (0.0, 48.0, 2048.0, 1104.0)),
        (reading(60, 0, 2560, 1440, 120), (48.0, 0.0, 2000.0, 1152.0)),
        (reading(0, 0, 2500, 1440, 120), (0.0, 0.0, 2000.0, 1152.0)),
    ] {
        let shown = display(&read);
        let (x, y, width, height) = expected;
        assert_eq!(
            shown.work_area,
            DipRect {
                x,
                y,
                width,
                height
            },
            "{read:?}"
        );
        assert_on_pixels(&read, shown.work_area, scale);
    }
}

#[test]
fn a_dpi_of_zero_is_100_percent() {
    let shown = display(&reading(-100, 20, 1820, 1060, 0));
    assert_eq!(shown.scale, 1.0);
    assert_eq!(
        shown.work_area,
        DipRect {
            x: -100.0,
            y: 20.0,
            width: 1920.0,
            height: 1040.0
        }
    );
}

#[test]
fn the_scale_is_held_to_the_design_crates_limit_and_the_area_agrees_with_it() {
    let read = reading(0, -6400, 12800, 6400, 96 * 100);
    let shown = display(&read);
    assert_eq!(shown.scale, MAX_SCALE);
    assert_eq!(
        shown.work_area,
        DipRect {
            x: 0.0,
            y: -100.0,
            width: 200.0,
            height: 200.0
        }
    );
    let largest = display(&reading(0, 0, 64, 64, u32::MAX));
    assert_eq!(largest.scale, MAX_SCALE);
    assert_eq!(largest.work_area.width, 1.0);
}

#[test]
fn the_smallest_dpi_is_still_a_positive_scale() {
    let shown = display(&reading(0, 0, 1, 1, 1));
    assert!(shown.scale > 0.0 && shown.scale.is_finite());
    assert_eq!(shown.work_area.width, 96.0);
}

#[test]
fn an_inside_out_work_area_has_no_size() {
    let shown = display(&reading(300, 200, 100, 50, 192));
    assert_eq!(
        shown.work_area,
        DipRect {
            x: 150.0,
            y: 100.0,
            width: 0.0,
            height: 0.0
        }
    );
}

#[test]
fn the_widest_coordinates_do_not_overflow() {
    let shown = display(&reading(i32::MIN, i32::MIN, i32::MAX, i32::MAX, 96));
    let span = f64::from(u32::MAX);
    assert_eq!(shown.work_area.width, span);
    assert_eq!(shown.work_area.height, span);
    assert_eq!(shown.work_area.x, f64::from(i32::MIN));
}

#[test]
fn windows_defaults_ask_for_nothing() {
    assert_eq!(
        desktop_appearance(Some(true), Some(0)),
        DesktopAppearance::default()
    );
}

#[test]
fn animation_effects_off_reduce_motion() {
    assert!(desktop_appearance(Some(false), Some(0)).reduce_motion);
    assert!(!desktop_appearance(Some(true), Some(0)).reduce_motion);
}

#[test]
fn only_the_on_bit_means_a_contrast_theme() {
    assert!(desktop_appearance(Some(true), Some(0x1)).high_contrast);
    // HCF_HIGHCONTRASTON with HCF_AVAILABLE and HCF_HOTKEYACTIVE, as Windows reports it with a theme on.
    assert!(desktop_appearance(Some(true), Some(0x7)).high_contrast);
    // Available and with a hot key, but off.
    assert!(!desktop_appearance(Some(true), Some(0x6)).high_contrast);
    assert!(!desktop_appearance(Some(true), Some(!0x1)).high_contrast);
}

#[test]
fn a_setting_that_cannot_be_read_is_windows_default() {
    assert_eq!(desktop_appearance(None, None), DesktopAppearance::default());
    assert_eq!(
        desktop_appearance(None, Some(0x1)),
        DesktopAppearance {
            reduce_motion: false,
            high_contrast: true
        }
    );
    assert_eq!(
        desktop_appearance(Some(false), None),
        DesktopAppearance {
            reduce_motion: true,
            high_contrast: false
        }
    );
}

fn dword(value: u32) -> RegistryValue {
    RegistryValue::Present {
        kind: REG_DWORD,
        data: value.to_le_bytes().to_vec(),
    }
}

#[test]
fn a_dword_of_one_is_a_light_taskbar() {
    assert!(uses_light_taskbar(&dword(1)));
    assert!(!uses_light_taskbar(&dword(0)));
}

#[test]
fn any_dword_but_zero_is_light() {
    assert!(uses_light_taskbar(&dword(2)));
    assert!(uses_light_taskbar(&dword(0x0100_0000)));
}

#[test]
fn a_missing_or_unreadable_value_is_dark() {
    assert!(!uses_light_taskbar(&RegistryValue::Missing));
    assert!(!uses_light_taskbar(&RegistryValue::Unreadable));
}

#[test]
fn a_value_of_another_type_or_size_is_dark() {
    let one = 1u32.to_le_bytes().to_vec();
    for value in [
        RegistryValue::Present {
            kind: REG_SZ,
            data: "1\0".encode_utf16().flat_map(u16::to_le_bytes).collect(),
        },
        RegistryValue::Present {
            kind: REG_BINARY,
            data: one.clone(),
        },
        // REG_QWORD, from winnt.h.
        RegistryValue::Present {
            kind: 11,
            data: 1u64.to_le_bytes().to_vec(),
        },
        RegistryValue::Present {
            kind: REG_DWORD,
            data: vec![1, 0, 0],
        },
        RegistryValue::Present {
            kind: REG_DWORD,
            data: vec![1, 0, 0, 0, 0],
        },
        RegistryValue::Present {
            kind: REG_DWORD,
            data: Vec::new(),
        },
    ] {
        assert!(!uses_light_taskbar(&value), "{value:?}");
    }
}
