//! The desktop's look through the platform seam: the simulated platform's answers, and the shell's reading of a
//! monitor carried into the pill's geometry (rulings U3 and U6).

use sorello_app::simulated::{SIMULATED_DISPLAY, simulated};
use sorello_design::Rect;
use sorello_design::choreography::{PillMotion, Showing};
use sorello_design::pill::{Display, GAP, PillForm};
use sorello_ui::pill::Appearance;
use sorello_win_shell::{DisplayReading, PixelRect, display};

#[test]
fn the_simulated_desktop_starts_as_windows_ships() {
    let (platform, _simulation) = simulated(None);
    assert_eq!(platform.look.display(), Some(SIMULATED_DISPLAY));
    assert_eq!(SIMULATED_DISPLAY.scale, 2.0);
    assert_eq!(
        SIMULATED_DISPLAY.work_area,
        Rect::new(0.0, 0.0, 1920.0, 1032.0)
    );
    assert_eq!(platform.look.appearance(), Appearance::default());
    assert!(!platform.look.light_taskbar());
}

#[test]
fn the_simulation_changes_each_answer() {
    let (platform, simulation) = simulated(None);
    let other = Display {
        work_area: Rect::new(-1280.0, 32.0, 1280.0, 768.0),
        scale: 1.5,
    };
    simulation.set_display(Some(other));
    assert_eq!(platform.look.display(), Some(other));
    simulation.set_display(None);
    assert_eq!(platform.look.display(), None);

    let accessible = Appearance {
        reduce_motion: true,
        high_contrast: true,
    };
    simulation.set_appearance(accessible);
    assert_eq!(platform.look.appearance(), accessible);

    simulation.set_light_taskbar(true);
    assert!(platform.look.light_taskbar());
    simulation.set_light_taskbar(false);
    assert!(!platform.look.light_taskbar());
}

/// The shell's reading as the Windows platform hands it to the pill (`src/windows/look.rs`).
fn as_design(reading: &DisplayReading) -> Display {
    let shown = display(reading);
    let area = shown.work_area;
    Display {
        work_area: Rect::new(area.x, area.y, area.width, area.height),
        scale: shown.scale,
    }
}

#[test]
fn a_pill_hangs_8_dip_below_the_work_area_on_whole_pixels_of_any_monitor() {
    // Negative-origin monitors (left of and above the primary) and a taskbar along the top, at every scale Windows
    // offers.
    for dpi in [96u32, 120, 144, 168, 192] {
        let scale = f64::from(dpi) / 96.0;
        for (left, top, right, bottom) in [
            (0, 0, 2560, 1392),
            (-2561, -1441, -1, -1),
            (-1920, 63, 0, 1080),
            (3840, -7, 7680, 2153),
        ] {
            let reading = DisplayReading {
                work_area: PixelRect {
                    left,
                    top,
                    right,
                    bottom,
                },
                dpi,
            };
            let mut motion = PillMotion::new();
            motion.place(
                Showing::Shown {
                    key: 1u8,
                    form: PillForm::Waiting { trailing: None },
                },
                as_design(&reading),
                false,
                0.0,
            );
            let frame = motion.frame(0.0);
            let body = frame.outlines[0].body.frame;
            let pixel = |dip: f64| {
                let px = dip * scale;
                assert!((px - px.round()).abs() < 1e-6, "{dip} DIP at {scale}");
                px.round() as i64
            };
            assert_eq!(pixel(frame.ceiling), i64::from(top), "{reading:?}");
            assert_eq!(
                pixel(body.y),
                i64::from(top) + (GAP * scale).round() as i64,
                "{reading:?}"
            );
            let (left_px, right_px) = (pixel(body.x), pixel(body.x + body.width));
            assert!(left_px >= i64::from(left) && right_px <= i64::from(right));
            let centre = (left_px + right_px) as f64 / 2.0;
            let middle = (f64::from(left) + f64::from(right)) / 2.0;
            assert!((centre - middle).abs() <= 1.0, "{reading:?}");
        }
    }
}
