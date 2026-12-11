//! About's scenes and the mark's (ui.md, 8.3 and 4.9; the mark as the Mac's `mark.png` draws it).

use rune::{Cx, El, Runtime, col};
use sorello_ui::components::mark;
use sorello_ui::main_window::{self, MainValue, MainWindow, Section};
use sorello_ui::screens::about::{AboutValue, NoticeId, NoticeRow, NoticeText, ShownNotice};
use sorello_ui::status::{AppStatus, MicrophoneAccess, ModelProblem, ModelStatus};
use sorello_ui::theme::{self, metrics};

use super::{main_window as window_with, sample as main_sample};
use crate::scene::{Scene, window};

/// About's part of the sample.
pub fn sample() -> AboutValue {
    let notice = |id: &str, title: &str, detail: &str| NoticeRow {
        id: NoticeId(id.into()),
        title: title.into(),
        detail: detail.into(),
    };
    AboutValue {
        app_name: "Sorello".into(),
        version: "0.0.1".into(),
        build: None,
        copyright: None,
        model_notice: notice(
            "model",
            "kea-b-0.1",
            "Derived from NVIDIA Parakeet v2, CC-BY-4.0. Licence and attribution.",
        ),
        // The rows the app makes from `ThirdPartyNotices.md`'s sections, with its lines.
        notices: vec![
            notice(
                "rust-crates",
                "Rust crates",
                "Every crate the app is built from, with the licence it declares.",
            ),
            notice(
                "the-rust-standard-library",
                "The Rust standard library",
                "Apache License 2.0 or MIT, at your option.",
            ),
            notice(
                "the-toolchain-s-runtime",
                "The toolchain's runtime",
                "The mingw-w64 runtime and LLVM\u{2019}s libunwind, linked into the app.",
            ),
            notice(
                "rune-and-its-fonts",
                "Rune and its fonts",
                "Rune\u{2019}s own notices, and the IBM Plex Mono and Inter fonts.",
            ),
            notice("urbanist", "Urbanist", "SIL Open Font License 1.1."),
            notice(
                "licence-texts",
                "Licence texts",
                "The full text of each licence the Rust crates name.",
            ),
        ],
        shown: None,
    }
}

/// The height that shows About's last card and 28 DIP under it at the default width.
const HEIGHT: f32 = 886.0;

fn about(name: &str, size: (f32, f32), change: impl Fn(&mut MainValue) + 'static) -> Scene {
    window(
        name,
        size,
        2.0,
        move || {
            let mut value = main_sample();
            change(&mut value);
            window_with(value, Section::About)
        },
        main_window::view,
        |_| {},
    )
}

/// The mark alone, 200 × 60 in a 320 × 140 scene on the window's background, as the Mac's `mark` scene has it.
fn mark_scene(_: &(), _: &mut Cx<()>) -> El {
    col()
        .w_full()
        .h_full()
        .center()
        .fill(theme::screen())
        .child(mark("mark", (200.0, 60.0), 1.0))
}

/// The notices file the app is built with, whose real sections the notice scenes show.
static NOTICES: &str = include_str!("../../../../ThirdPartyNotices.md");

/// The lines under the notices file's `## {title}` up to `## {next}` (or the end), as the app cuts them.
fn section(title: &str, next: Option<&str>) -> &'static str {
    let heading = format!("\n## {title}\n");
    let start = NOTICES.find(&heading).map_or(0, |at| at + heading.len());
    let end = next
        .and_then(|next| NOTICES[start..].find(&format!("\n## {next}\n")))
        .map_or(NOTICES.len(), |at| start + at);
    NOTICES[start..end].trim_matches('\n')
}

/// About showing a notice's dialog, after `settle` has acted on it.
fn notice(
    name: &str,
    size: (f32, f32),
    (id, title, text): (&'static str, &'static str, &'static str),
    settle: impl Fn(&mut Runtime<MainWindow>) + 'static,
) -> Scene {
    window(
        name,
        size,
        2.0,
        move || {
            let mut value = main_sample();
            value.about.shown = Some(ShownNotice {
                id: NoticeId(id.into()),
                title: title.into(),
                text: NoticeText::new(text),
            });
            window_with(value, Section::About)
        },
        main_window::view,
        settle,
    )
}

/// About at the default size (with a copyright line, as the Mac's sample has), at the least size with the problems
/// status, and the mark; then the notice dialog: the top of a short notice, the top and the middle of the longest,
/// and the longest at the least size.
pub fn scenes() -> Vec<Scene> {
    let short = (
        "urbanist",
        "Urbanist",
        section("Urbanist", Some("The speech model")),
    );
    let longest = (
        "licence-texts",
        "Licence texts",
        section("Licence texts", None),
    );
    vec![
        notice("main-about-notice", metrics::WINDOW, short, |_| {}),
        notice(
            "main-about-notice-longest",
            metrics::WINDOW,
            longest,
            |_| {},
        ),
        notice(
            "main-about-notice-longest-middle",
            metrics::WINDOW,
            longest,
            |rt| {
                // About half the text's height: some 4,000 lines of 15 DIP.
                for _ in 0..30 {
                    rt.wheel(440.0, 320.0, -2000.0);
                    rt.frame(1.0 / 60.0);
                }
            },
        ),
        notice(
            "main-minimum-about-notice",
            metrics::WINDOW_MIN,
            longest,
            |_| {},
        ),
        about("main-about", (metrics::WINDOW.0, HEIGHT), |v| {
            v.about.copyright = Some("Copyright 2026 Audeo Labs".into());
        }),
        about("main-minimum-about", metrics::WINDOW_MIN, |v| {
            v.status = AppStatus {
                model: ModelStatus::Failed(ModelProblem::CouldNotLoad),
                microphone: MicrophoneAccess::Blocked,
                ..AppStatus::READY
            };
        }),
        window("mark", (320.0, 140.0), 2.0, || (), mark_scene, |_| {}),
    ]
}
