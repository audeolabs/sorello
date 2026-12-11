//! About through the app's public way in (`Sorello::main`) over the simulated platform: the version line, a row for
//! every section of `windows/ThirdPartyNotices.md` (ruling A14), and View showing that section's whole text in the
//! main window until it is closed.
//!
//! The file is read here from disk and cut by its own table of contents (the numbered list of links at its top),
//! not by the app's code, so the app and the file it is built from are checked against each other.

mod support;

use std::time::Duration;

use sorello_app::simulated::simulated;
use sorello_ui::main_window::{MainAction, MainValue};
use sorello_ui::screens::about::{AboutAction, AboutValue, NoticeId, ShownNotice};

use support::{Recording, Running, Scratch, start};

/// How long an action takes to show; bounds a hung app thread.
const SOON: Duration = Duration::from_secs(5);

/// The speech model's section: its row is the Speech model group's, titled by the model's name.
const MODEL_SECTION: &str = "The speech model";

/// The notices file beside the executable, as it is in the repository.
fn notices_file() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ThirdPartyNotices.md");
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The file's sections as its table of contents lists them: "1. [Rust crates](#rust-crates)".
fn contents(file: &str) -> Vec<String> {
    file.lines()
        .take_while(|line| !line.starts_with("## "))
        .filter_map(|line| {
            let (number, rest) = line.split_once(". [")?;
            number.parse::<u32>().ok()?;
            Some(rest.split_once("](#")?.0.to_owned())
        })
        .collect()
}

/// The lines under section `title`'s heading, up to the next listed section's heading, without the blank lines at
/// either end.
fn section_text(file: &str, title: &str) -> String {
    let titles = contents(file);
    let at = titles
        .iter()
        .position(|t| t == title)
        .unwrap_or_else(|| panic!("{title} is not listed"));
    let heading = format!("\n## {title}\n");
    let start = file.find(&heading).expect("the heading") + heading.len();
    let end = match titles.get(at + 1) {
        Some(next) => {
            start
                + file[start..]
                    .find(&format!("\n## {next}\n"))
                    .expect("the next heading")
                + 1
        }
        None => file.len(),
    };
    file[start..end].trim_matches('\n').to_owned()
}

fn running(name: &str) -> (Scratch, Running) {
    let data = Scratch::new(name);
    let (platform, simulation) = simulated(None);
    let running = start(&data.0, platform, simulation);
    (data, running)
}

fn about(surface: &Recording) -> AboutValue {
    assert!(
        surface.wait(SOON, |shown| shown.last_main().is_some()),
        "no main window value"
    );
    surface
        .last_main()
        .map(|main: MainValue| main.about)
        .unwrap_or_else(|| unreachable!())
}

/// Waits until About shows what `done` asks for, and returns it.
fn about_when(surface: &Recording, what: &str, done: impl Fn(&AboutValue) -> bool) -> AboutValue {
    assert!(
        surface.wait(SOON, |shown| shown
            .last_main()
            .is_some_and(|main| done(&main.about))),
        "About never showed {what}"
    );
    about(surface)
}

#[test]
fn the_version_line_has_no_build_number_in_v0() {
    let (_data, running) = running("about-version");
    let value = about(&running.surface);
    assert_eq!(value.version, "0.0.1");
    assert_eq!(
        value.build, None,
        "a Windows build has no build number (ruling A14)"
    );
    assert_eq!(value.app_name, "Sorello Dev");
    assert_eq!(
        value.shown, None,
        "no notice is shown until one is asked for"
    );
}

#[test]
fn every_section_of_the_notices_file_has_a_row_or_is_the_models() {
    let file = notices_file();
    let listed = contents(&file);
    assert!(listed.len() >= 3, "the file lists its sections: {listed:?}");
    assert!(listed.iter().any(|t| t == MODEL_SECTION), "{listed:?}");
    let (_data, running) = running("about-rows");
    let value = about(&running.surface);
    let rows: Vec<&str> = value.notices.iter().map(|row| row.title.as_str()).collect();
    let others: Vec<&str> = listed
        .iter()
        .map(String::as_str)
        .filter(|t| *t != MODEL_SECTION)
        .collect();
    assert_eq!(rows, others, "one row per section, in the file's order");
    for row in &value.notices {
        assert!(!row.detail.is_empty(), "{} has a line", row.title);
    }
    assert_eq!(value.model_notice.title, "kea-b-0.1");
    assert_eq!(
        value.model_notice.detail,
        "Derived from NVIDIA Parakeet v2, CC-BY-4.0. Licence and attribution."
    );
    let mut ids: Vec<&NoticeId> = value.notices.iter().map(|row| &row.id).collect();
    ids.push(&value.model_notice.id);
    let count = ids.len();
    ids.sort_by(|a, b| a.0.cmp(&b.0));
    ids.dedup();
    assert_eq!(ids.len(), count, "every row is told apart by its id");
}

#[test]
fn view_shows_a_sections_whole_text_until_it_is_closed() {
    let file = notices_file();
    let (_data, running) = running("about-view");
    let value = about(&running.surface);
    for row in &value.notices {
        running
            .app
            .main(MainAction::About(AboutAction::ShowNotice(row.id.clone())));
        let shown = about_when(&running.surface, &row.title, |about| {
            about.shown.as_ref().is_some_and(|shown| shown.id == row.id)
        })
        .shown
        .unwrap_or_else(|| unreachable!());
        assert_eq!(shown.title, row.title);
        assert!(
            shown.text.as_str() == section_text(&file, &row.title),
            "{} shows its section's text, whole",
            row.title
        );
        running
            .app
            .main(MainAction::About(AboutAction::CloseNotice));
        about_when(&running.surface, "the notice closed", |about| {
            about.shown.is_none()
        });
    }
    assert!(
        running.surface.opened().is_empty(),
        "nothing is opened in another program"
    );
}

#[test]
fn the_models_view_shows_the_speech_models_section() {
    let file = notices_file();
    let (_data, running) = running("about-model");
    let value = about(&running.surface);
    let id = value.model_notice.id.clone();
    running
        .app
        .main(MainAction::About(AboutAction::ShowNotice(id.clone())));
    let ShownNotice { title, text, .. } =
        about_when(&running.surface, "the model's notice", |about| {
            about.shown.as_ref().is_some_and(|shown| shown.id == id)
        })
        .shown
        .unwrap_or_else(|| unreachable!());
    assert_eq!(title, "kea-b-0.1");
    assert!(text.as_str() == section_text(&file, MODEL_SECTION));
    assert!(text.as_str().contains("CC-BY-4.0"));
}

#[test]
fn a_notice_that_does_not_exist_shows_nothing() {
    let (_data, running) = running("about-unknown");
    let value = about(&running.surface);
    let first = value.notices[0].id.clone();
    running
        .app
        .main(MainAction::About(AboutAction::ShowNotice(NoticeId(
            "no-such-notice".into(),
        ))));
    // An action the app answers with a value, after the one that must change nothing.
    running
        .app
        .main(MainAction::About(AboutAction::ShowNotice(first.clone())));
    about_when(&running.surface, "the first notice", |about| {
        about.shown.as_ref().is_some_and(|shown| shown.id == first)
    });
    let unknown_shown = running.surface.shown().into_iter().any(|shown| {
        matches!(shown, support::Shown::Main(main)
            if main.about.shown.as_ref().is_some_and(|s| s.id.0 == "no-such-notice"))
    });
    assert!(!unknown_shown);
}
