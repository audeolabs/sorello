//! The pin: the one the app is built with, and the rules every pin is read by.

mod common;

use std::path::PathBuf;

use common::{model_files, pin_json, sha256};
use serde_json::{Value, json};
use sorello_model::{FORMAT, Pin, PinError};

#[test]
fn the_bundled_pin_names_kea_b_0_1_and_its_five_files() {
    let pin = Pin::bundled();
    assert_eq!(pin.model(), "kea-b-0.1");
    assert_eq!(pin.repository(), "audeolabs/kea-b-0.1");
    assert_eq!(pin.revision(), "599307ecead5df505a148934484e478197b8f9ac");
    // The address is built from the repository and the revision, at its `compat` directory.
    assert!(pin.source().starts_with("https://"));
    assert!(
        pin.source()
            .contains("/audeolabs/kea-b-0.1/resolve/599307ecead5df505a148934484e478197b8f9ac/")
    );
    assert!(pin.source().ends_with("/compat"));
    let listed: Vec<(&str, u64, &str)> = pin
        .files()
        .iter()
        .map(|f| (f.path.as_str(), f.bytes, f.sha256.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            (
                "manifest.json",
                126_880,
                "0bc0a2a768de2bf47e9470238fcf3befbc8f5a3aba104a629c1d8cb1f71c4a7f"
            ),
            (
                "export.safetensors",
                105_299_804,
                "ec05526ed7aa7c742ee970c09724b1b8ccfaef6eb10f2ff1a11b031e9dfc4995"
            ),
            (
                "tokenizer/tokenizer.model",
                251_396,
                "5a3a82c48998709f9bc9f5db2924d99a899d20bf82550ca52272da7c7557b0a0"
            ),
            (
                "tokenizer/tokenizer.vocab",
                10_393,
                "dbe7ec6bd066c4526080940e1614e6582b9161515e856c2c39a1d49267c88cbc"
            ),
            (
                "tokenizer/vocab.txt",
                5_066,
                "70b25deed256d79365a3c290d6191c31cc2315d952faf18d5c3a334f46e4866e"
            ),
        ]
    );
    assert_eq!(pin.size(), 105_693_539);
    assert_eq!(
        pin.identity(),
        "0bc0a2a768de2bf47e9470238fcf3befbc8f5a3aba104a629c1d8cb1f71c4a7f"
    );
}

/// The pin agrees with the copy of the model `SORELLO_MODEL_DIR` names (ruling M2), file by file, and with that copy's
/// manifest.
#[test]
fn the_bundled_pin_matches_the_model_on_disk() {
    let Some(directory) = std::env::var_os("SORELLO_MODEL_DIR").map(PathBuf::from) else {
        eprintln!(
            "SKIPPED: the_bundled_pin_matches_the_model_on_disk needs SORELLO_MODEL_DIR (…/kea-b-0.1/compat)"
        );
        return;
    };
    let pin = Pin::bundled();
    for file in pin.files() {
        let bytes = std::fs::read(directory.join(&file.path)).expect("a pinned file");
        assert_eq!(bytes.len() as u64, file.bytes, "{}", file.path);
        assert_eq!(sha256(&bytes), file.sha256, "{}", file.path);
    }
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(directory.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["format"], FORMAT);
    let listed = manifest["files"].as_object().unwrap();
    assert_eq!(listed.len(), pin.files().len() - 1);
    for file in pin.files().iter().filter(|f| f.path != "manifest.json") {
        assert_eq!(listed[&file.path], json!(file.sha256), "{}", file.path);
    }
}

fn valid() -> Value {
    pin_json(&model_files(), common::SOURCE)
}

fn parse(value: &Value) -> Result<Pin, PinError> {
    Pin::parse(&serde_json::to_vec(value).unwrap())
}

fn with(change: impl FnOnce(&mut Value)) -> Result<Pin, PinError> {
    let mut value = valid();
    change(&mut value);
    parse(&value)
}

#[test]
fn a_valid_pin_reads_and_derives_its_size_and_identity() {
    let pin = parse(&valid()).unwrap();
    let files = model_files();
    assert_eq!(
        pin.size(),
        files.values().map(|b| b.len() as u64).sum::<u64>()
    );
    assert_eq!(pin.identity(), sha256(&files["manifest.json"]));
    assert_eq!(pin.file("tokenizer/vocab.txt").unwrap().bytes, 1_000);
    assert!(pin.file("nothing").is_none());
    assert_eq!(pin.source(), common::SOURCE);
}

#[test]
fn a_trailing_slash_on_the_source_changes_no_address() {
    let pin = with(|v| v["source"] = json!(format!("{}/", common::SOURCE))).unwrap();
    assert!(pin.source().starts_with(common::SOURCE));
}

#[test]
fn a_pin_that_is_not_json_or_lacks_a_field_is_unreadable() {
    assert_eq!(Pin::parse(b"not json").unwrap_err(), PinError::Unreadable);
    for field in [
        "model",
        "repository",
        "revision",
        "format",
        "source",
        "files",
    ] {
        let result = with(|v| {
            v.as_object_mut().unwrap().remove(field);
        });
        assert_eq!(result.unwrap_err(), PinError::Unreadable, "without {field}");
    }
    assert_eq!(
        with(|v| v["model"] = json!("")).unwrap_err(),
        PinError::Unreadable
    );
    assert_eq!(
        with(|v| v["extra"] = json!(1)).unwrap_err(),
        PinError::Unreadable
    );
    assert_eq!(
        with(|v| v["files"][0]["extra"] = json!(1)).unwrap_err(),
        PinError::Unreadable
    );
}

#[test]
fn only_parakeet_binary_v1_is_pinned() {
    for format in ["keab-8bit-v1", "parakeet-ternary-v1", ""] {
        assert_eq!(
            with(|v| v["format"] = json!(format)).unwrap_err(),
            PinError::UnsupportedFormat
        );
    }
}

#[test]
fn the_source_is_plain_https() {
    for source in [
        "http://models.example/x",
        "ftp://models.example/x",
        "https://user:pass@models.example/x",
        "https://models.example/x?sig=1",
        "https://models.example/x#part",
        "https:///x",
        "models.example/x",
        "https://models.example:abc/x",
        "https://models.example:123456/x",
        "https://models.example:-1/x",
    ] {
        assert_eq!(
            with(|v| v["source"] = json!(source)).unwrap_err(),
            PinError::NotHttps,
            "{source}"
        );
    }
}

#[test]
fn each_file_has_a_safe_path_a_size_and_a_sha256() {
    let bad_paths = [
        "",
        "/etc/x",
        "../x",
        "a/../../x",
        "a//b",
        "./a",
        "a/.",
        "a\\b",
        "c:x",
        "a b",
        "a/%2e",
        ".sorello-complete",
    ];
    for path in bad_paths {
        assert_eq!(
            with(|v| v["files"][2]["path"] = json!(path)).unwrap_err(),
            PinError::Unreadable,
            "{path:?}"
        );
    }
    assert_eq!(
        with(|v| v["files"][2]["bytes"] = json!(0)).unwrap_err(),
        PinError::Unreadable
    );
    assert_eq!(
        with(|v| v["files"][2]["bytes"] = json!(1.5)).unwrap_err(),
        PinError::Unreadable
    );
    assert_eq!(
        with(|v| v["files"][2]["bytes"] = json!("12")).unwrap_err(),
        PinError::Unreadable
    );
    let upper = sha256(b"x").to_uppercase();
    for digest in [upper.as_str(), "abc", ""] {
        assert_eq!(
            with(|v| v["files"][2]["sha256"] = json!(digest)).unwrap_err(),
            PinError::Unreadable
        );
    }
}

#[test]
fn every_file_is_listed_once_and_the_three_the_export_needs_are_there() {
    let duplicate = with(|v| {
        let first = v["files"][1].clone();
        v["files"].as_array_mut().unwrap().push(first);
    });
    assert_eq!(duplicate.unwrap_err(), PinError::Unreadable);
    for needed in [
        "manifest.json",
        "export.safetensors",
        "tokenizer/tokenizer.vocab",
    ] {
        let result = with(|v| {
            v["files"]
                .as_array_mut()
                .unwrap()
                .retain(|f| f["path"] != needed)
        });
        assert_eq!(
            result.unwrap_err(),
            PinError::Unreadable,
            "without {needed}"
        );
    }
    assert_eq!(
        with(|v| v["files"] = json!([])).unwrap_err(),
        PinError::Unreadable
    );
}

#[test]
fn a_path_windows_would_read_as_another_or_as_a_device_is_refused() {
    // Windows drops a trailing dot or space, opens a device for a reserved name in any directory and with any
    // extension, and does not tell names apart by case; macOS's default volume does not either. A pin path that
    // could name another file than it says, or the same file as another, is refused.
    for path in [
        "a.",
        "tokenizer/vocab.txt.",
        "tokenizer./vocab.txt",
        "CON",
        "con",
        "tokenizer/nul",
        "tokenizer/NUL.txt",
        "aux.json",
        "Prn",
        "COM1",
        "com9.bin",
        "LPT1",
        "lpt0.x",
        "COM0",
        "CONIN$",
    ] {
        assert_eq!(
            with(|v| v["files"][2]["path"] = json!(path)).unwrap_err(),
            PinError::Unreadable,
            "{path:?}"
        );
    }
    // Names that only look like those are fine.
    for path in [
        "console",
        "nulls.txt",
        "com10",
        "lpt",
        "a.b",
        "tokenizer/auxiliary.vocab",
    ] {
        assert!(
            with(|v| v["files"][2]["path"] = json!(path)).is_ok(),
            "{path:?}"
        );
    }
    // Two paths that differ only in case are one file on Windows.
    let collide = with(|v| {
        let mut other = v["files"][1].clone();
        other["path"] = json!(other["path"].as_str().unwrap().to_uppercase());
        v["files"].as_array_mut().unwrap().push(other);
    });
    assert_eq!(collide.unwrap_err(), PinError::Unreadable);
}

#[test]
fn the_identity_is_the_manifests_wherever_the_pin_lists_it() {
    let pin = with(|v| {
        let files = v["files"].as_array_mut().unwrap();
        files.rotate_left(1);
        assert_ne!(files[0]["path"], "manifest.json");
    })
    .unwrap();
    assert_eq!(pin.identity(), sha256(&model_files()["manifest.json"]));
}
