//! The apps the Dictionary offers (ruling A15), through the app's public ways in over the simulated platform: the
//! app in front when each dictation's stream opens is kept in memory, newest first, without repeats, at most 32, and
//! the Dictionary offers them after every app its entries already name.
//!
//! A dictation begins only with the model loaded, so these tests need `SORELLO_MODEL_DIR` and are skipped loudly
//! without it. Each dictation is pressed and at once discarded with Escape: the stream has opened by then, which is
//! when the app is read.

mod support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sorello_app::DICTIONARY_FILE;
use sorello_app::simulated::{Target, simulated};
use sorello_core::{InsertionContext, Trigger};
use sorello_dictionary::{App, AppId, DictionaryStore, Edit, Tokenizer};
use sorello_ui::screens::dictionary::{AppLimit, DictionaryValue};
use sorello_ui::status::ModelStatus;
use sorello_win_insertion::front_app::FrontApp;

use support::{PATIENCE, Running, Scratch};

/// How long a dictation takes to show its app; bounds a hung app thread.
const SOON: Duration = Duration::from_secs(5);

/// How many apps are kept (ruling A15).
const KEPT: usize = 32;

/// The pinned model's files, or `None` after saying loudly that `test` is skipped (failing instead under
/// `SORELLO_REQUIRE_GOLDEN`).
fn model_dir(test: &str) -> Option<PathBuf> {
    match std::env::var_os("SORELLO_MODEL_DIR") {
        Some(directory) => Some(PathBuf::from(directory)),
        None if std::env::var_os("SORELLO_REQUIRE_GOLDEN").is_some() => {
            panic!("{test}: SORELLO_REQUIRE_GOLDEN is set but SORELLO_MODEL_DIR is not")
        }
        None => {
            let _ = writeln!(
                std::io::stderr(),
                "\n*** SKIPPED {test}: SORELLO_MODEL_DIR is not set ***\n"
            );
            None
        }
    }
}

/// The app on `data` with the model installed and loaded. `None` when the test is skipped.
fn with_model(test: &str, data: &Path) -> Option<Running> {
    let model = model_dir(test)?;
    support::install_model(data, &model);
    let (platform, simulation) = simulated(None);
    let running = support::start(data, platform, simulation);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready),
        "the installed model did not become ready"
    );
    Some(running)
}

fn front(executable: &str, name: &str) -> FrontApp {
    FrontApp {
        executable: executable.to_owned(),
        name: name.to_owned(),
    }
}

/// How the Dictionary lists `app`.
fn offered(app: &FrontApp) -> AppLimit {
    AppLimit {
        id: sorello_ui::screens::dictionary::AppId(app.executable.to_lowercase()),
        name: app.name.clone(),
    }
}

fn dictionary(running: &Running) -> Option<DictionaryValue> {
    running.surface.last_main().map(|main| main.dictionary)
}

/// A dictation begun and discarded with `app` in front, then waits until the Dictionary offers it first among the
/// apps it does not already name (`after` of them come first).
fn dictate_into(running: &Running, app: &FrontApp, after: usize) {
    running.simulation.set_target(Target {
        app: Some(app.clone()),
        context: InsertionContext::default(),
        elevated: false,
    });
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    // The session handles inputs in order: by Escape, the press has opened the stream and read the app.
    let _ = running
        .simulation
        .escape(pressed + Duration::from_millis(50));
    assert!(
        running.simulation.wait_microphone_closed(SOON),
        "the discarded dictation kept the microphone"
    );
    let wanted = offered(app);
    assert!(
        running.surface.wait(SOON, |_| dictionary(running)
            .is_some_and(|value| value.known_apps.get(after) == Some(&wanted))),
        "{} is not offered newest: {:?}",
        app.name,
        dictionary(running).map(|value| value.known_apps)
    );
}

fn names(value: &DictionaryValue) -> Vec<String> {
    value
        .known_apps
        .iter()
        .map(|app| app.name.clone())
        .collect()
}

#[test]
fn apps_seen_in_front_are_offered_newest_first_without_repeats() {
    let test = "apps_seen_in_front_are_offered_newest_first_without_repeats";
    let data = Scratch::new("seen-order");
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    let quillpad = front("Quillpad.exe", "Quillpad");
    let inkwell = front("inkwell.exe", "Inkwell");
    let lanternfold = front("lanternfold.exe", "Lanternfold");
    for app in [&quillpad, &inkwell, &lanternfold] {
        dictate_into(&running, app, 0);
    }
    // Seen again, under a new name: moved to the front, named as it is now, listed once.
    let inkwell_renamed = front("Inkwell.exe", "Inkwell Writer");
    dictate_into(&running, &inkwell_renamed, 0);
    let value = dictionary(&running).expect("a Dictionary value");
    assert_eq!(
        names(&value),
        ["Inkwell Writer", "Lanternfold", "Quillpad"],
        "{value:#?}"
    );
    assert!(
        DictionaryStore::open(data.0.join(DICTIONARY_FILE), None)
            .0
            .dictionary()
            .apps()
            .is_empty(),
        "seeing an app stores nothing"
    );
    running.app.quit();
}

#[test]
fn at_most_32_apps_are_kept_and_the_oldest_goes() {
    let test = "at_most_32_apps_are_kept_and_the_oldest_goes";
    let data = Scratch::new("seen-cap");
    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    let apps: Vec<FrontApp> = (0..=KEPT)
        .map(|index| front(&format!("app{index:02}.exe"), &format!("App {index:02}")))
        .collect();
    for app in &apps {
        dictate_into(&running, app, 0);
    }
    let value = dictionary(&running).expect("a Dictionary value");
    let expected: Vec<AppLimit> = apps.iter().rev().take(KEPT).map(offered).collect();
    assert_eq!(value.known_apps, expected);
    assert!(!value.known_apps.contains(&offered(&apps[0])));
    running.app.quit();
}

#[test]
fn an_app_an_entry_names_is_offered_though_not_seen_and_not_twice_when_seen() {
    let test = "an_app_an_entry_names_is_offered_though_not_seen_and_not_twice_when_seen";
    let data = Scratch::new("seen-entry");
    // Written beforehand by a store given an invented vocabulary of letters, as the Dictionary's own tests do.
    let mut pieces = vec!["<unk>".to_owned(), "\u{2581}".to_owned()];
    pieces.extend(('a'..='z').chain('A'..='Z').map(String::from));
    let letters = Arc::new(Tokenizer::from_pieces(&pieces).expect("a vocabulary"));
    let (store, _) = DictionaryStore::open(data.0.join(DICTIONARY_FILE), Some(letters));
    let zephyr = AppId::new("zephyrnote.exe").expect("an app id");
    store
        .apply(Edit::RegisterApp(App::new(zephyr.clone(), "Zephyr Note")))
        .expect("registered");
    store
        .apply(Edit::Save {
            text: "Velmoraine".to_owned(),
            strength: 2.0,
            apps: [zephyr].into_iter().collect(),
            replacing: None,
        })
        .expect("saved");
    drop(store);

    let Some(running) = with_model(test, &data.0) else {
        return;
    };
    let zephyr_note = front("zephyrnote.exe", "Zephyr Note");
    let quillpad = front("quillpad.exe", "Quillpad");
    dictate_into(&running, &quillpad, 1);
    let value = dictionary(&running).expect("a Dictionary value");
    assert_eq!(
        value.known_apps,
        [offered(&zephyr_note), offered(&quillpad)],
        "the entry's app first, though not seen this run"
    );

    // Seen as well: still listed once, where the dictionary lists it.
    dictate_into(&running, &zephyr_note, 0);
    dictate_into(&running, &front("lanternfold.exe", "Lanternfold"), 1);
    let value = dictionary(&running).expect("a Dictionary value");
    assert_eq!(names(&value), ["Zephyr Note", "Lanternfold", "Quillpad"]);
    running.app.quit();
}
