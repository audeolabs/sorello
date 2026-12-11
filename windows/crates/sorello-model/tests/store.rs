//! The store: a model is installed only after a download checked every file, opening it checks every file again,
//! and a damaged copy stops being installed.

mod common;

use std::time::Duration;

use common::{ExportFiles, Scratch, Server, harness};
use sorello_model::{DownloadState, ModelStore, OpenError, Pin};

#[test]
fn an_empty_store_has_no_model() {
    let scratch = Scratch::new("store-empty");
    let store = ModelStore::new(scratch.path().join("Models"), Pin::bundled());
    assert!(!store.is_installed());
    assert_eq!(store.open().unwrap_err(), OpenError::Missing);
    assert_eq!(store.vocabulary().unwrap_err(), OpenError::Missing);
    assert_eq!(store.bytes_on_disk(), 0);
    assert_eq!(
        store.directory(),
        scratch
            .path()
            .join("Models")
            .join("0bc0a2a768de2bf47e9470238fcf3befbc8f5a3aba104a629c1d8cb1f71c4a7f")
    );
    // Asking touched nothing.
    assert!(!scratch.path().join("Models").exists());
}

#[test]
fn files_without_the_downloads_completion_are_not_a_model() {
    // Every file in place, but no download finished them: never mistaken for a model.
    let scratch = Scratch::new("store-unmarked");
    let files = ExportFiles::valid().files();
    let store = ModelStore::new(scratch.path(), common::pin_for(&files));
    common::write_files(&store.directory(), &files);
    assert!(!store.is_installed());
    assert_eq!(store.open().unwrap_err(), OpenError::Missing);
    assert_eq!(store.bytes_on_disk(), store.pin().size());
}

fn installed(scratch: &Scratch) -> common::Harness {
    let files = ExportFiles::valid().files();
    let h = harness(
        scratch.path(),
        &files,
        Server::with(&files),
        Duration::from_secs(5),
        None,
    );
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    h
}

#[test]
fn a_downloaded_model_opens_and_its_vocabulary_reads_alone() {
    let scratch = Scratch::new("store-open");
    let h = installed(&scratch);
    assert!(h.store.is_installed());
    let export = h.store.open().unwrap();
    assert_eq!(export.vocabulary(), common::pieces());
    assert_eq!(h.store.vocabulary().unwrap(), common::pieces());
    // Opening again checks again, and still opens.
    assert!(h.store.open().is_ok());
}

#[test]
fn a_damaged_copy_stops_being_installed_and_the_next_download_fetches_only_what_is_wrong() {
    let scratch = Scratch::new("store-damaged");
    let h = installed(&scratch);
    let damaged = h.store.directory().join("tokenizer/vocab.txt");
    let mut bytes = std::fs::read(&damaged).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&damaged, bytes).unwrap();

    assert_eq!(h.store.open().unwrap_err(), OpenError::Damaged);
    assert!(!h.store.is_installed());
    assert_eq!(h.store.open().unwrap_err(), OpenError::Missing);

    // The download sees it, after a refresh, and repairs it by fetching that one file.
    assert_eq!(h.download.state(), DownloadState::Installed);
    h.download.refresh();
    assert_eq!(h.download.state(), DownloadState::Absent);
    let before = h.server.requests().len();
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let after: Vec<String> = h.server.requests()[before..]
        .iter()
        .map(|r| r.url.clone())
        .collect();
    assert_eq!(after, [format!("{}/tokenizer/vocab.txt", common::SOURCE)]);
    assert!(h.store.open().is_ok());
}

#[test]
fn a_missing_file_in_an_installed_copy_is_damage() {
    let scratch = Scratch::new("store-missing-file");
    let h = installed(&scratch);
    std::fs::remove_file(h.store.directory().join("manifest.json")).unwrap();
    assert_eq!(h.store.vocabulary().unwrap_err(), OpenError::Damaged);
    assert!(!h.store.is_installed());
}

#[test]
fn installing_a_model_removes_other_models_and_nothing_else() {
    let scratch = Scratch::new("store-garbage");
    let other_model = scratch.path().join("a".repeat(64));
    std::fs::create_dir_all(other_model.join("tokenizer")).unwrap();
    std::fs::write(other_model.join("tokenizer/old"), b"old").unwrap();
    let not_a_model = scratch.path().join("notes");
    std::fs::create_dir_all(&not_a_model).unwrap();
    std::fs::write(
        scratch.path().join("b".repeat(64)),
        b"a file, not a model's directory",
    )
    .unwrap();

    let h = installed(&scratch);
    assert!(!other_model.exists());
    assert!(not_a_model.exists());
    assert!(scratch.path().join("b".repeat(64)).exists());
    assert!(h.store.directory().exists());
}

/// The pinned model itself (ruling M2), when `SORELLO_MODEL_DIR` names it: served by the tests' transport at the
/// bundled pin's addresses, cut off once part-way, downloaded into a store, installed and opened.
#[test]
fn the_real_model_downloads_resumes_installs_and_opens() {
    let Some(directory) = std::env::var_os("SORELLO_MODEL_DIR").map(std::path::PathBuf::from)
    else {
        eprintln!(
            "SKIPPED: the_real_model_downloads_resumes_installs_and_opens needs SORELLO_MODEL_DIR (…/kea-b-0.1/compat)"
        );
        return;
    };
    let pin = Pin::bundled();
    let server = Server::default();
    for file in pin.files() {
        let url = format!("{}/{}", pin.source(), file.path);
        server.put(&url, std::fs::read(directory.join(&file.path)).unwrap());
        if file.path == "export.safetensors" {
            server.plan_url(
                &url,
                vec![
                    common::Behaviour::CutAfter(40_000_000),
                    common::Behaviour::Serve { ranges: true },
                ],
            );
        }
    }
    let scratch = Scratch::new("store-real");
    let store = std::sync::Arc::new(ModelStore::new(scratch.path(), pin));
    let download = sorello_model::Download::new(
        store.clone(),
        sorello_model::DownloadSetup {
            app_version: "0.0.1".into(),
            transport: server.factory(),
            free_space: Box::new(|_| None),
            on_change: Box::new(|_| {}),
            silence: sorello_model::SILENCE,
        },
    );
    download.start();
    assert_eq!(
        download.wait(),
        DownloadState::Failed(sorello_model::DownloadFailure::Connection)
    );
    download.start();
    assert_eq!(download.wait(), DownloadState::Installed);
    let export = store.open().unwrap();
    assert_eq!(
        (export.tensors().len(), export.vocabulary().len()),
        (989, 1024)
    );
    assert_eq!(store.vocabulary().unwrap(), export.vocabulary());
}

// ---------------------------------------------------------------------------------------------------------------
// The marker is never taken at its word.

#[test]
fn a_marker_with_no_files_behind_it_opens_nothing_and_stops_being_installed() {
    let scratch = Scratch::new("store-bare-marker");
    let files = ExportFiles::valid().files();
    let store = ModelStore::new(scratch.path(), common::pin_for(&files));
    std::fs::create_dir_all(store.directory()).unwrap();
    std::fs::write(
        store.directory().join(".sorello-complete"),
        store.pin().identity(),
    )
    .unwrap();
    assert!(store.is_installed());
    assert_eq!(store.vocabulary().unwrap_err(), OpenError::Damaged);
    assert!(!store.is_installed());

    std::fs::write(
        store.directory().join(".sorello-complete"),
        store.pin().identity(),
    )
    .unwrap();
    assert_eq!(store.open().unwrap_err(), OpenError::Damaged);
    assert!(!store.is_installed());
}

#[test]
fn a_marker_that_does_not_hold_exactly_the_identity_is_no_marker() {
    let scratch = Scratch::new("store-torn-marker");
    let files = ExportFiles::valid().files();
    let store = ModelStore::new(scratch.path(), common::pin_for(&files));
    common::write_files(&store.directory(), &files);
    let marker = store.directory().join(".sorello-complete");
    let identity = store.pin().identity().to_owned();
    for content in [
        String::new(),
        identity[..32].to_owned(),
        format!("{identity}\n"),
        identity.to_uppercase(),
        "0".repeat(64),
    ] {
        std::fs::write(&marker, &content).unwrap();
        assert!(!store.is_installed(), "{content:?}");
        assert_eq!(store.open().unwrap_err(), OpenError::Missing, "{content:?}");
    }
}

#[test]
fn a_file_swapped_after_the_marker_was_written_is_found_at_the_next_open() {
    let scratch = Scratch::new("store-swapped");
    let h = installed(&scratch);
    assert!(h.store.open().is_ok());
    // Same size, other bytes: only the hash can tell.
    let path = h.store.directory().join("export.safetensors");
    let mut bytes = std::fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x80;
    std::fs::write(&path, &bytes).unwrap();
    assert_eq!(h.store.open().unwrap_err(), OpenError::Damaged);
    assert!(!h.store.is_installed());
}

#[cfg(unix)]
#[test]
fn a_link_in_the_store_is_damage_a_download_repairs() {
    // A file of the installed model replaced by a link to an identical copy outside the store. The copy can never
    // open (`PathOutsideExport`), so it must not stay installed, and the next download must leave a model that
    // opens: otherwise setup offers nothing and the engine fails for good.
    let scratch = Scratch::new("store-linked");
    let elsewhere = Scratch::new("store-linked-elsewhere");
    let h = installed(&scratch);
    let vocab = h.store.directory().join("tokenizer/vocab.txt");
    std::fs::rename(&vocab, elsewhere.path().join("vocab.txt")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("vocab.txt"), &vocab).unwrap();

    assert!(h.store.open().is_err());
    assert!(
        !h.store.is_installed(),
        "a copy that cannot open is not installed"
    );
    h.download.refresh();
    assert_eq!(h.download.state(), DownloadState::Absent);
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert!(h.store.open().is_ok(), "the download repaired it");
    assert!(
        elsewhere.path().join("vocab.txt").exists(),
        "nothing outside the store is touched"
    );
}

#[cfg(unix)]
#[test]
fn removing_other_models_never_follows_a_link_out_of_the_root() {
    let scratch = Scratch::new("store-gc-link");
    let elsewhere = Scratch::new("store-gc-elsewhere");
    std::fs::write(elsewhere.path().join("keep"), b"not the store's").unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), scratch.path().join("c".repeat(64))).unwrap();
    let _h = installed(&scratch);
    assert!(elsewhere.path().join("keep").exists());
    // A link is not a model's directory, whatever its name: it stays too.
    assert!(
        std::fs::symlink_metadata(scratch.path().join("c".repeat(64)))
            .is_ok_and(|m| m.file_type().is_symlink())
    );
}

#[test]
fn opening_the_model_removes_other_models_but_a_failed_open_removes_nothing() {
    let scratch = Scratch::new("store-gc-open");
    let h = installed(&scratch);
    let other = scratch.path().join("d".repeat(64));
    std::fs::create_dir_all(&other).unwrap();
    // Damage the model: a failed open leaves the other directory.
    let damaged = h.store.directory().join("tokenizer/vocab.txt");
    let good = std::fs::read(&damaged).unwrap();
    std::fs::write(&damaged, b"x").unwrap();
    assert_eq!(h.store.open().unwrap_err(), OpenError::Damaged);
    assert!(other.exists());
    // Repaired and opened: it goes.
    std::fs::write(&damaged, good).unwrap();
    std::fs::write(
        h.store.directory().join(".sorello-complete"),
        h.store.pin().identity(),
    )
    .unwrap();
    assert!(h.store.open().is_ok());
    assert!(!other.exists());
}

#[test]
fn bytes_on_disk_counts_each_file_up_to_its_size() {
    let scratch = Scratch::new("store-bytes");
    let files = ExportFiles::valid().files();
    let store = ModelStore::new(scratch.path(), common::pin_for(&files));
    let mut partial = files.clone();
    // A part of one file, and another file longer than it should be.
    partial.insert(
        "export.safetensors".into(),
        files["export.safetensors"][..10].to_vec(),
    );
    let mut long = files["tokenizer/vocab.txt"].clone();
    long.extend_from_slice(&[0; 1000]);
    partial.insert("tokenizer/vocab.txt".into(), long);
    common::write_files(&store.directory(), &partial);
    let expected = store.pin().size() - files["export.safetensors"].len() as u64 + 10;
    assert_eq!(store.bytes_on_disk(), expected);
}

#[test]
fn the_vocabulary_alone_is_read_only_from_a_manifest_that_matches_the_pin() {
    // A manifest that still parses, and still lists the pinned files, but is not the pinned manifest.
    let scratch = Scratch::new("store-vocab-manifest");
    let h = installed(&scratch);
    let manifest = h.store.directory().join("manifest.json");
    let mut bytes = std::fs::read(&manifest).unwrap();
    bytes.push(b'\n');
    std::fs::write(&manifest, bytes).unwrap();
    assert_eq!(h.store.vocabulary().unwrap_err(), OpenError::Damaged);
    assert!(!h.store.is_installed());
}

/// Windows only: a file another process holds for a moment (a backup tool, a scanner) does not make the model look
/// corrupt: verification waits for it.
#[cfg(windows)]
#[test]
fn a_file_held_for_a_moment_does_not_make_the_model_look_corrupt() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let scratch = Scratch::new("store-held");
    let h = installed(&scratch);
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(h.store.directory().join("export.safetensors"))
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        drop(held);
    });
    assert!(h.store.open().is_ok());
    release.join().unwrap();
    assert!(h.store.is_installed());
}
