//! Opening an export (part 1, 1.3): the checks against the pin and the manifest, the config (part 1, 1.4) and the
//! vocabulary (part 1, 3.1); and the real model, when `SORELLO_MODEL_DIR` names it.

mod common;

use std::path::PathBuf;

use common::{ExportFiles, Scratch, pieces, sha256, tiny_tensors, vocab_file};
use serde_json::{Value, json};
use sorello_model::{
    Dtype, Export, FORMAT, FormatError, OpenError, Pin, TensorFileError, VOCABULARY_SIZE,
    VocabularyError,
};

fn open(files: &ExportFiles) -> Result<Export, OpenError> {
    let scratch = Scratch::new("export");
    let pin = files.write(scratch.path());
    Export::open(scratch.path(), &pin)
}

fn invalid(files: &ExportFiles) -> FormatError {
    match open(files) {
        Err(OpenError::Invalid(reason)) => reason,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn a_valid_export_opens_with_its_tensors_and_vocabulary() {
    let export = open(&ExportFiles::valid()).unwrap();
    assert_eq!(export.vocabulary().len(), VOCABULARY_SIZE);
    assert_eq!(export.vocabulary(), pieces());
    assert_eq!(export.tensors().metadata("format"), Some(FORMAT));
    let codes = export
        .tensors()
        .tensor("layer.codes")
        .unwrap()
        .expect(Dtype::U8, &[2, 2])
        .unwrap();
    assert_eq!(codes.u8s().unwrap(), [0b1001, 0xff, 0x00, 0x80]);
    let (tensors, vocabulary) = export.into_parts();
    assert_eq!((tensors.len(), vocabulary[0].as_str()), (4, "<unk>"));
}

#[test]
fn nothing_there_is_missing() {
    let scratch = Scratch::new("missing");
    let pin = common::pin_for(&ExportFiles::valid().files());
    assert_eq!(
        Export::open(&scratch.path().join("absent"), &pin).unwrap_err(),
        OpenError::Missing
    );
    assert_eq!(
        Export::open(scratch.path(), &pin).unwrap_err(),
        OpenError::Missing
    );
}

#[test]
fn a_file_that_is_absent_or_differs_from_the_pin_is_damage() {
    for path in [
        "manifest.json",
        "export.safetensors",
        "tokenizer/tokenizer.vocab",
        "tokenizer/tokenizer.model",
        "tokenizer/vocab.txt",
    ] {
        let scratch = Scratch::new("damaged");
        let pin = ExportFiles::valid().write(scratch.path());
        let target = scratch.path().join(path);
        let mut bytes = std::fs::read(&target).unwrap();
        // One byte changed: same size, another hash.
        bytes[0] ^= 1;
        std::fs::write(&target, &bytes).unwrap();
        assert_eq!(
            Export::open(scratch.path(), &pin).unwrap_err(),
            OpenError::Damaged,
            "{path} changed"
        );
        // One byte more.
        bytes[0] ^= 1;
        bytes.push(b'\n');
        std::fs::write(&target, &bytes).unwrap();
        assert_eq!(
            Export::open(scratch.path(), &pin).unwrap_err(),
            OpenError::Damaged,
            "{path} longer"
        );
        if path != "manifest.json" {
            std::fs::remove_file(&target).unwrap();
            assert_eq!(
                Export::open(scratch.path(), &pin).unwrap_err(),
                OpenError::Damaged,
                "{path} absent"
            );
        }
    }
}

#[test]
fn the_manifest_must_be_parakeet_binary_v1_and_list_what_the_pin_lists() {
    let mut files = ExportFiles::valid();
    files.format = json!("parakeet-ternary-v1");
    assert_eq!(invalid(&files), FormatError::UnsupportedFormat);
    files.format = json!(1);
    assert_eq!(invalid(&files), FormatError::Manifest);

    // The manifest's list, compared with the pin's (which the test writes from the files themselves).
    let listed = |change: &dyn Fn(&mut serde_json::Map<String, Value>)| {
        let mut files = ExportFiles::valid();
        let mut map: serde_json::Map<String, Value> = files
            .files()
            .iter()
            .filter(|(p, _)| *p != "manifest.json")
            .map(|(p, b)| (p.clone(), json!(sha256(b))))
            .collect();
        change(&mut map);
        files.manifest_files = Some(Value::Object(map));
        invalid(&files)
    };
    assert_eq!(
        listed(&|m| {
            m.remove("tokenizer/vocab.txt");
        }),
        FormatError::ManifestDisagreesWithPin
    );
    assert_eq!(
        listed(&|m| {
            m.insert("extra.bin".into(), json!(sha256(b"x")));
        }),
        FormatError::ManifestDisagreesWithPin
    );
    assert_eq!(
        listed(&|m| {
            m.insert("tokenizer/vocab.txt".into(), json!(sha256(b"x")));
        }),
        FormatError::ManifestDisagreesWithPin
    );
    assert_eq!(
        listed(&|m| {
            m.remove("export.safetensors");
        }),
        FormatError::Manifest
    );
    for path in [
        "../x",
        "/etc/x",
        "a/../../x",
        "",
        "a\\b",
        "c:x",
        "a//b",
        "a/./b",
    ] {
        assert_eq!(
            listed(&|m| {
                m.insert(path.into(), json!(sha256(b"x")));
            }),
            FormatError::Manifest,
            "{path:?}"
        );
    }
    assert_eq!(
        listed(&|m| {
            m.insert("x".into(), json!("abc"));
        }),
        FormatError::Manifest
    );
    assert_eq!(
        listed(&|m| {
            m.insert("x".into(), json!(7));
        }),
        FormatError::Manifest
    );
    // Hashes are compared without regard to case.
    let upper = ExportFiles {
        manifest_files: Some(Value::Object(
            ExportFiles::valid()
                .files()
                .iter()
                .filter(|(p, _)| *p != "manifest.json")
                .map(|(p, b)| (p.clone(), json!(sha256(b).to_uppercase())))
                .collect(),
        )),
        ..ExportFiles::valid()
    };
    assert!(open(&upper).is_ok());
}

#[test]
fn the_tensor_file_must_parse_and_carry_the_manifests_format() {
    let mut files = ExportFiles::valid();
    files.tensors = tiny_tensors("parakeet-ternary-v1");
    assert_eq!(invalid(&files), FormatError::FormatMismatch);
    files.tensors = b"short".to_vec();
    assert_eq!(
        invalid(&files),
        FormatError::TensorFile(TensorFileError::TooShort)
    );
}

#[test]
fn the_architecture_is_the_engines_to_check_not_this_crates() {
    // A config the engine would refuse, a missing config, and a `/joint/vocabulary` that differs from the
    // vocabulary all open here: the pin fixes the manifest, and the engine's adapter checks the architecture
    // (`sorello-engine`, `weights::config`). The config comes through exactly as written.
    let mut files = ExportFiles::valid();
    files.config["encoder"]["n_layers"] = json!(17);
    files.config["decoding"]["strategy"] = json!("beam");
    files.config["joint"]["vocabulary"] = json!("not a list");
    let export = open(&files).expect("opens");
    assert_eq!(export.config(), &files.config);
    assert_eq!(export.vocabulary(), pieces());

    let mut differs = pieces();
    differs[7] = "other".into();
    files.config["joint"]["vocabulary"] = json!(differs);
    assert!(open(&files).is_ok());

    files.config = Value::Null;
    assert_eq!(open(&files).expect("opens").config(), &Value::Null);
}

#[test]
fn the_vocabulary_follows_its_rules() {
    let vocabulary = |bytes: Vec<u8>| {
        let mut files = ExportFiles::valid();
        files.vocab = bytes;
        open(&files).map(|e| e.vocabulary().to_vec())
    };
    let pieces = pieces();
    let refused = |bytes: Vec<u8>| match vocabulary(bytes) {
        Err(OpenError::Invalid(FormatError::Vocabulary(reason))) => reason,
        other => panic!("expected a vocabulary error, got {other:?}"),
    };

    // CRLF line ends and empty lines are allowed.
    let crlf = String::from_utf8(vocab_file(&pieces))
        .unwrap()
        .replace('\n', "\r\n\n");
    assert_eq!(vocabulary(crlf.into_bytes()).unwrap(), pieces);
    assert_eq!(vocabulary(vocab_file(&pieces)).unwrap(), pieces);

    assert_eq!(
        refused(vec![0xff, b'\t', b'0', b'\n']),
        VocabularyError::NotUtf8
    );
    let mut text = String::from_utf8(vocab_file(&pieces)).unwrap();
    text = text.replacen("\u{2581}w5\t-5.5", "\u{2581}w5", 1);
    assert_eq!(
        refused(text.into_bytes()),
        VocabularyError::BadScore { id: 5 }
    );
    let text = String::from_utf8(vocab_file(&pieces))
        .unwrap()
        .replacen("\t-5.5", "\tinf", 1);
    assert_eq!(
        refused(text.into_bytes()),
        VocabularyError::BadScore { id: 5 }
    );
    let text = String::from_utf8(vocab_file(&pieces))
        .unwrap()
        .replacen("\t-5.5", "\t-4.5", 1);
    assert_eq!(
        refused(text.into_bytes()),
        VocabularyError::ScoresNotFalling { id: 5 }
    );
    assert_eq!(
        refused(vocab_file(&pieces[..1023])),
        VocabularyError::WrongCount { count: 1023 }
    );
    let mut renamed = pieces.clone();
    renamed[0] = "<s>".into();
    assert_eq!(
        match vocabulary(vocab_file(&renamed)) {
            Err(OpenError::Invalid(FormatError::Vocabulary(reason))) => reason,
            other => panic!("{other:?}"),
        },
        VocabularyError::FirstNotUnk
    );
}

#[cfg(unix)]
#[test]
fn a_file_that_leads_outside_the_export_is_refused() {
    let scratch = Scratch::new("outside");
    let elsewhere = Scratch::new("elsewhere");
    let files = ExportFiles::valid();
    let pin = files.write(scratch.path());
    let vocab = scratch.path().join("tokenizer/vocab.txt");
    std::fs::rename(&vocab, elsewhere.path().join("vocab.txt")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("vocab.txt"), &vocab).unwrap();
    assert_eq!(
        Export::open(scratch.path(), &pin).unwrap_err(),
        OpenError::Invalid(FormatError::PathOutsideExport)
    );
}

/// The pinned model itself (ruling M2), when `SORELLO_MODEL_DIR` names it: it opens against the bundled pin, and what
/// it holds is what part 1 says.
#[test]
fn the_real_model_opens_against_the_bundled_pin() {
    let Some(directory) = std::env::var_os("SORELLO_MODEL_DIR").map(PathBuf::from) else {
        eprintln!(
            "SKIPPED: the_real_model_opens_against_the_bundled_pin needs SORELLO_MODEL_DIR (…/kea-b-0.1/compat)"
        );
        return;
    };
    let export = Export::open(&directory, &Pin::bundled()).expect("the pinned model");
    let tensors = export.tensors();
    assert_eq!(tensors.len(), 989);
    assert_eq!(tensors.metadata("format"), Some(FORMAT));
    let count = |dtype| {
        tensors
            .names()
            .filter(|n| tensors.tensor(n).unwrap().dtype() == dtype)
            .count()
    };
    assert_eq!(
        (
            count(Dtype::F16),
            count(Dtype::F32),
            count(Dtype::U8),
            count(Dtype::I64)
        ),
        (435, 266, 264, 24)
    );
    tensors
        .tensor("preprocessor.featurizer.fb")
        .unwrap()
        .expect(Dtype::F32, &[1, 128, 257])
        .unwrap();
    tensors
        .tensor("encoder.layers.23.feed_forward1.linear2.codes")
        .unwrap()
        .expect(Dtype::U8, &[1024, 512])
        .unwrap();
    tensors
        .tensor("encoder.layers.7.conv.batch_norm.num_batches_tracked")
        .unwrap()
        .expect(Dtype::I64, &[])
        .unwrap();
    let vocabulary = export.vocabulary();
    assert_eq!((vocabulary.len(), vocabulary[0].as_str()), (1024, "<unk>"));
    assert_eq!(
        (
            vocabulary[819].as_str(),
            vocabulary[891].as_str(),
            vocabulary[841].as_str()
        ),
        ("\u{2581}", "é", ".")
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Bytes that do not match the pin never become an export.

#[test]
fn a_truncated_or_emptied_file_is_damage() {
    for path in [
        "export.safetensors",
        "tokenizer/tokenizer.vocab",
        "tokenizer/tokenizer.model",
    ] {
        let scratch = Scratch::new("truncated");
        let pin = ExportFiles::valid().write(scratch.path());
        let target = scratch.path().join(path);
        let bytes = std::fs::read(&target).unwrap();
        std::fs::write(&target, &bytes[..bytes.len() - 1]).unwrap();
        assert_eq!(
            Export::open(scratch.path(), &pin).unwrap_err(),
            OpenError::Damaged,
            "{path} truncated"
        );
        std::fs::write(&target, b"").unwrap();
        assert_eq!(
            Export::open(scratch.path(), &pin).unwrap_err(),
            OpenError::Damaged,
            "{path} empty"
        );
    }
}

#[test]
fn damage_is_found_before_a_format_rule_is_judged() {
    // The pin matches a tensor file that is malformed, and another file is damaged: the answer is the damage,
    // because no byte is parsed before every file has been checked against the pin.
    let scratch = Scratch::new("damage-first");
    let mut files = ExportFiles::valid();
    files.tensors = b"not a tensor file".to_vec();
    let pin = files.write(scratch.path());
    std::fs::write(
        scratch.path().join("tokenizer/vocab.txt"),
        b"changed!!!!!!!!!!!",
    )
    .unwrap();
    assert_eq!(
        Export::open(scratch.path(), &pin).unwrap_err(),
        OpenError::Damaged
    );
}

#[test]
fn a_file_far_longer_than_its_pin_is_refused_without_being_read_whole() {
    // A 256 MiB file (sparse where the file system allows) in place of each pinned file: refused as damage at once,
    // reading at most one byte past the pinned size (reading and hashing the whole takes many seconds here).
    for path in ["export.safetensors", "tokenizer/vocab.txt"] {
        let scratch = Scratch::new("huge");
        let pin = ExportFiles::valid().write(scratch.path());
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(scratch.path().join(path))
            .unwrap();
        file.set_len(256 << 20).unwrap();
        drop(file);
        let started = std::time::Instant::now();
        assert_eq!(
            Export::open(scratch.path(), &pin).unwrap_err(),
            OpenError::Damaged,
            "{path}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "{path}: {:?}",
            started.elapsed()
        );
    }
}

#[test]
fn a_manifest_that_names_a_path_outside_the_directory_is_refused() {
    // Each of these is refused by the portable rule (`Manifest`) or, being a name the pin does not list, by the
    // comparison with the pin; in no case does the export open or read the named file.
    for path in [
        "..",
        "../manifest.json",
        "/etc/hosts",
        "C:/Windows/win.ini",
        "c:x",
        "tokenizer\\..\\..\\x",
        "\\\\server\\share\\x",
        "CON",
        "tokenizer/NUL.txt",
        "tokenizer/vocab.txt.",
        "tokenizer/vocab.txt ",
        "tokenizer/vocab.txt:stream",
        "tokenizer/vocab.txt::$DATA",
        "export.safetensors\u{0}.x",
        "TOKENIZER/VOCAB.TXT",
    ] {
        let mut files = ExportFiles::valid();
        let mut map: serde_json::Map<String, Value> = files
            .files()
            .iter()
            .filter(|(p, _)| *p != "manifest.json")
            .map(|(p, b)| (p.clone(), json!(sha256(b))))
            .collect();
        map.insert(path.into(), json!(sha256(b"x")));
        files.manifest_files = Some(Value::Object(map));
        assert!(
            matches!(
                open(&files),
                Err(OpenError::Invalid(
                    FormatError::Manifest | FormatError::ManifestDisagreesWithPin
                ))
            ),
            "{path:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_directory_that_leads_outside_the_export_is_refused() {
    // The Unix stand-in for a junction: `tokenizer` is a link to a directory elsewhere holding the same files.
    let scratch = Scratch::new("outside-dir");
    let elsewhere = Scratch::new("elsewhere-dir");
    let pin = ExportFiles::valid().write(scratch.path());
    let tokenizer = scratch.path().join("tokenizer");
    std::fs::rename(&tokenizer, elsewhere.path().join("tokenizer")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("tokenizer"), &tokenizer).unwrap();
    assert_eq!(
        Export::open(scratch.path(), &pin).unwrap_err(),
        OpenError::Invalid(FormatError::PathOutsideExport)
    );
}

#[cfg(unix)]
#[test]
fn the_export_directory_itself_may_be_reached_through_a_link() {
    // The directory is resolved first, so a link to the whole export (a moved data folder) is not "outside".
    let scratch = Scratch::new("linked-root");
    let real = scratch.path().join("real");
    std::fs::create_dir_all(&real).unwrap();
    let pin = ExportFiles::valid().write(&real);
    let link = scratch.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(Export::open(&link, &pin).is_ok());
}

#[test]
fn the_export_gives_the_manifests_config_exactly_as_parsed() {
    // The engine checks the architecture from this value: it is the manifest's `config` object, every key the
    // manifest has (not only the ones this crate checks), numbers parsed correctly rounded.
    let mut files = ExportFiles::valid();
    files.config["preprocessor"]["log_zero_guard_value"] = json!(2f64.powi(-24));
    files.config["extra"] = json!({ "invented": [1, 2.5, "x", null, true] });
    let expected = files.config.clone();
    let export = open(&files).unwrap();
    assert_eq!(export.config(), &expected);
    assert_eq!(
        export
            .config()
            .pointer("/preprocessor/log_zero_guard_value")
            .and_then(Value::as_f64)
            .map(f64::to_bits),
        Some(2f64.powi(-24).to_bits())
    );
    assert_eq!(
        export.config().pointer("/joint/vocabulary").unwrap(),
        &json!(pieces())
    );
}

#[test]
fn a_vocabulary_written_with_windows_line_ends_throughout_opens() {
    // Every line, blank ones included, ends with CR LF: a blank line is "\r", which is empty once its CR is dropped.
    let mut files = ExportFiles::valid();
    files.vocab = String::from_utf8(vocab_file(&pieces()))
        .unwrap()
        .replace('\n', "\r\n\r\n")
        .into_bytes();
    assert_eq!(open(&files).unwrap().vocabulary(), pieces());
}

#[test]
fn scores_must_fall_from_the_third_piece_on() {
    // Pieces 0 and 1 (`<unk>` and the first real piece) may score alike; from id 2 every score is below the one
    // before it, so id 2 matching id 1 is refused and named.
    let mut files = ExportFiles::valid();
    files.vocab = String::from_utf8(vocab_file(&pieces()))
        .unwrap()
        .replacen("\t-2.5\n", "\t-0\n", 1)
        .into_bytes();
    assert_eq!(
        open(&files).unwrap_err(),
        OpenError::Invalid(FormatError::Vocabulary(VocabularyError::ScoresNotFalling {
            id: 2
        }))
    );
}
