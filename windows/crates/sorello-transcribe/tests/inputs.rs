//! What the tool refuses before it runs the model, and how: every refusal exits 2 with a message on standard error
//! and nothing on standard output. None of these needs the model: inputs are checked before it is opened.

mod support;

use std::fs;

use support::{Format, Scratch, float_data, pcm_data, run, tone, wav};

/// Says `what` was refused: exit 2, nothing on standard output, a message on standard error.
fn assert_refused(run: &support::Run, what: &str) {
    assert_eq!(
        run.code,
        Some(2),
        "{what}: exit code; stderr:\n{}",
        run.stderr
    );
    assert_eq!(run.stdout, "", "{what}: standard output");
    assert!(!run.stderr.trim().is_empty(), "{what}: no message");
}

#[test]
fn no_arguments_is_a_usage_error() {
    let run = run::<[&str; 0], &str>([]);
    assert_refused(&run, "no arguments");
    assert!(run.stderr.contains("usage:"), "{}", run.stderr);
}

#[test]
fn help_prints_the_usage_and_succeeds() {
    let run = run(["--help"]);
    assert_eq!(run.code, Some(0));
    assert!(run.stdout.contains("usage:"), "{}", run.stdout);
    assert!(run.stdout.contains("--stages"), "{}", run.stdout);
}

#[test]
fn bad_options_are_usage_errors() {
    let scratch = Scratch::new("bad_options");
    let clip = scratch.file("a.wav", &wav(Format::PCM16, &pcm_data(&tone())));
    let clip = clip
        .to_str()
        .unwrap_or_else(|| panic!("a temporary path is not UTF-8"));
    let model = scratch.path.join("no-model");
    let model = model
        .to_str()
        .unwrap_or_else(|| panic!("a temporary path is not UTF-8"));
    for (what, arguments) in [
        ("an unknown option", vec!["--model", model, "--fast", clip]),
        ("no model", vec![clip]),
        ("no files", vec!["--model", model]),
        ("an option without its value", vec![clip, "--model"]),
        (
            "an unknown tier",
            vec!["--model", model, "--tier", "avx9", clip],
        ),
        (
            "an unknown precision",
            vec!["--model", model, "--precision", "i8x3", clip],
        ),
        (
            "zero threads",
            vec!["--model", model, "--threads", "0", clip],
        ),
        (
            "threads that are not a number",
            vec!["--model", model, "--threads", "many", clip],
        ),
        (
            "an option given twice",
            vec!["--model", model, "--model", model, clip],
        ),
    ] {
        let run = run(&arguments);
        assert_refused(&run, what);
        assert!(run.stderr.contains("usage:"), "{what}: {}", run.stderr);
    }
}

#[test]
fn a_tier_this_cpu_lacks_is_refused_by_name() {
    let scratch = Scratch::new("tier_lacking");
    let clip = scratch.file("a.wav", &wav(Format::PCM16, &pcm_data(&tone())));
    // Each machine lacks one of these: an x86-64 one has no NEON; no machine has a tier called `avx9`.
    let lacking = if cfg!(target_arch = "aarch64") {
        "avx9"
    } else {
        "neon"
    };
    let run = run([
        "--model".as_ref(),
        scratch.path.join("no-model").as_os_str(),
        "--tier".as_ref(),
        lacking.as_ref(),
        clip.as_os_str(),
    ]);
    assert_refused(&run, "a tier this CPU lacks");
    assert!(run.stderr.contains(lacking), "{}", run.stderr);
}

#[test]
fn a_wav_in_another_format_is_refused_naming_the_file() {
    let scratch = Scratch::new("formats");
    let float = float_data(&[0.0; 800]);
    let pcm = pcm_data(&[0; 800]);
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "44100.wav",
            wav(
                Format {
                    rate: 44_100,
                    ..Format::FLOAT32
                },
                &float,
            ),
        ),
        (
            "stereo.wav",
            wav(
                Format {
                    channels: 2,
                    ..Format::PCM16
                },
                &pcm,
            ),
        ),
        (
            "pcm24.wav",
            wav(
                Format {
                    bits: 24,
                    ..Format::PCM16
                },
                &[0; 2400],
            ),
        ),
        (
            "pcm32.wav",
            wav(
                Format {
                    bits: 32,
                    ..Format::PCM16
                },
                &float,
            ),
        ),
        (
            "float64.wav",
            wav(
                Format {
                    bits: 64,
                    ..Format::FLOAT32
                },
                &[0; 6400],
            ),
        ),
        (
            "alaw.wav",
            wav(
                Format {
                    encoding: 6,
                    bits: 8,
                    ..Format::PCM16
                },
                &[0; 800],
            ),
        ),
        (
            "extensible-alaw.wav",
            wav(
                Format {
                    encoding: 6,
                    bits: 16,
                    extensible: true,
                    ..Format::PCM16
                },
                &pcm,
            ),
        ),
        (
            "extensible-other-subformat.wav",
            with_subformat_tail(
                wav(
                    Format {
                        extensible: true,
                        ..Format::PCM16
                    },
                    &pcm,
                ),
                [0xde, 0xad, 0xbe, 0xef, 0x01, 0x02, 0x03, 0x04],
            ),
        ),
        ("riff-not-wave.wav", {
            let mut file = wav(Format::PCM16, &pcm);
            file[8..12].copy_from_slice(b"AVI ");
            file
        }),
        (
            "data-before-format.wav",
            riff(&[(b"data", &pcm), (b"fmt ", &PCM16_MONO_16K)]),
        ),
        ("text.wav", b"These are not samples.".to_vec()),
        ("empty.wav", Vec::new()),
        ("cut.wav", wav(Format::FLOAT32, &float)[..100].to_vec()),
        ("half-sample.wav", wav(Format::FLOAT32, &float[..7])),
        ("no-data.wav", wav(Format::FLOAT32, &float)[..52].to_vec()),
        (
            "not-finite.wav",
            wav(Format::FLOAT32, &float_data(&[0.0, f32::NAN, 0.0])),
        ),
        (
            "infinite.wav",
            wav(Format::FLOAT32, &float_data(&[f32::INFINITY])),
        ),
    ];
    for (name, bytes) in cases {
        let clip = scratch.file(name, &bytes);
        let run = run([
            "--model".as_ref(),
            scratch.path.join("no-model").as_os_str(),
            clip.as_os_str(),
        ]);
        assert_refused(&run, name);
        assert!(
            run.stderr
                .lines()
                .any(|line| line.starts_with(&format!("{name}: "))),
            "{name}: the message does not name the file:\n{}",
            run.stderr
        );
    }
}

/// A file over 1 GiB is refused by its size, before it is read, and the message says the limit (ruling T1). The file
/// is sparse, so it costs no disk; read whole it would cost a gibibyte of memory.
#[test]
fn a_wav_over_one_gibibyte_is_refused_before_it_is_read() {
    let scratch = Scratch::new("too_large");
    let clip = scratch.file("huge.wav", &wav(Format::PCM16, &pcm_data(&[0; 8])));
    std::fs::OpenOptions::new()
        .write(true)
        .open(&clip)
        .and_then(|file| file.set_len((1 << 30) + 1))
        .expect("the sparse file is made");
    let run = run([
        "--model".as_ref(),
        scratch.path.join("no-model").as_os_str(),
        clip.as_os_str(),
    ]);
    assert_refused(&run, "a file over 1 GiB");
    assert!(
        run.stderr
            .lines()
            .any(|line| line.starts_with("huge.wav: ") && line.contains("1 GiB")),
        "the message does not name the file and the limit:\n{}",
        run.stderr
    );
}

#[test]
fn a_missing_wav_is_refused_naming_the_file() {
    let scratch = Scratch::new("missing_wav");
    let run = run([
        "--model".as_ref(),
        scratch.path.join("no-model").as_os_str(),
        scratch.path.join("absent.wav").as_os_str(),
    ]);
    assert_refused(&run, "a missing file");
    assert!(
        run.stderr
            .lines()
            .any(|line| line.starts_with("absent.wav: ")),
        "{}",
        run.stderr
    );
}

/// Each accepted format gets past reading: with no model, the only complaint is the model's.
#[test]
fn float32_and_pcm16_are_accepted_plain_or_extensible() {
    let scratch = Scratch::new("accepted");
    let float = float_data(
        &tone()
            .iter()
            .map(|&s| f32::from(s) / 32_768.0)
            .collect::<Vec<_>>(),
    );
    let pcm = pcm_data(&tone());
    let files = [
        scratch.file("float.wav", &wav(Format::FLOAT32, &float)),
        scratch.file("pcm.wav", &wav(Format::PCM16, &pcm)),
        scratch.file(
            "float-x.wav",
            &wav(
                Format {
                    extensible: true,
                    ..Format::FLOAT32
                },
                &float,
            ),
        ),
        scratch.file(
            "pcm-x.wav",
            &wav(
                Format {
                    extensible: true,
                    ..Format::PCM16
                },
                &pcm,
            ),
        ),
        scratch.file("odd.wav", &wav(Format::PCM16, &pcm_data(&[1, 2, 3]))),
        scratch.file("nothing.wav", &wav(Format::FLOAT32, &[])),
        // A chunk of odd size, then its pad byte, before the format.
        scratch.file(
            "padded.wav",
            &riff(&[
                (b"LIST", b"odd"),
                (b"fmt ", &PCM16_MONO_16K),
                (b"data", &pcm),
            ]),
        ),
    ];
    let mut arguments = vec![
        "--model".into(),
        scratch.path.join("no-model").into_os_string(),
    ];
    arguments.extend(files.iter().map(|file| file.clone().into_os_string()));
    let run = run(&arguments);
    assert_refused(&run, "no model");
    for name in [
        "float.wav",
        "pcm.wav",
        "float-x.wav",
        "pcm-x.wav",
        "odd.wav",
        "nothing.wav",
        "padded.wav",
    ] {
        assert!(
            !run.stderr.contains(name),
            "{name} was refused:\n{}",
            run.stderr
        );
    }
    assert!(run.stderr.contains("model"), "{}", run.stderr);
}

/// A model directory that is not there, or holds no model, or holds files that are not the pinned model: exit 2,
/// saying which, and never printing the directory's path.
#[test]
fn a_missing_or_wrong_model_is_refused_without_its_path() {
    let scratch = Scratch::new("model");
    let clip = scratch.file("a.wav", &wav(Format::PCM16, &pcm_data(&tone())));
    let empty = scratch.path.join("empty-model-dir");
    fs::create_dir(&empty).unwrap_or_else(|error| panic!("{error}"));
    let wrong = scratch.path.join("wrong-model-dir");
    fs::create_dir(&wrong).unwrap_or_else(|error| panic!("{error}"));
    fs::write(wrong.join("manifest.json"), b"{\"invented\": true}")
        .unwrap_or_else(|error| panic!("{error}"));
    let mut messages = Vec::new();
    for (what, directory) in [
        ("absent", scratch.path.join("absent-model-dir")),
        ("empty", empty),
        ("wrong", wrong),
    ] {
        let run = run(["--model".as_ref(), directory.as_os_str(), clip.as_os_str()]);
        assert_refused(&run, what);
        assert!(run.stderr.contains("model"), "{what}: {}", run.stderr);
        for leak in [scratch.path.to_string_lossy().as_ref(), "model-dir"] {
            assert!(
                !run.stderr.contains(leak),
                "{what}: the message names a path:\n{}",
                run.stderr
            );
        }
        messages.push(run.stderr);
    }
    assert_eq!(
        messages[0], messages[1],
        "an absent directory and an empty one are both 'no model'"
    );
    assert_ne!(
        messages[1], messages[2],
        "files that are not the pinned model say so"
    );
}

/// `--dictionary` is read before the model: a file that is not there, or not a dictionary, is refused, and the
/// file is left exactly as it was (the tool reads it; it never moves or rewrites it, as the app's store would).
#[test]
fn a_dictionary_that_cannot_be_used_is_refused_and_left_alone() {
    let scratch = Scratch::new("dictionary");
    let clip = scratch.file("a.wav", &wav(Format::PCM16, &pcm_data(&tone())));
    let broken = scratch.file("broken.json", b"{\"entries\": [");
    for (what, file) in [
        ("absent", scratch.path.join("absent.json")),
        ("broken", broken.clone()),
    ] {
        let run = run([
            "--model".as_ref(),
            scratch.path.join("no-model").as_os_str(),
            "--dictionary".as_ref(),
            file.as_os_str(),
            clip.as_os_str(),
        ]);
        assert_refused(&run, what);
        assert!(run.stderr.contains("dictionary"), "{what}: {}", run.stderr);
    }
    assert_eq!(
        fs::read(&broken).ok().as_deref(),
        Some(&b"{\"entries\": ["[..])
    );
    let mut left: Vec<String> = fs::read_dir(&scratch.path)
        .unwrap_or_else(|error| panic!("{error}"))
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    left.sort();
    assert_eq!(left, ["a.wav", "broken.json"]);
}

/// `file`, an extensible WAV from [`wav`], with the last eight bytes of its subformat GUID replaced by `tail`: a
/// subformat that is neither PCM nor float, though its first field still says 1.
fn with_subformat_tail(mut file: Vec<u8>, tail: [u8; 8]) -> Vec<u8> {
    let fixed = [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71];
    let at = file
        .windows(fixed.len())
        .position(|bytes| bytes == fixed)
        .expect("an extensible WAV holds the subformat GUID's tail");
    file[at..at + fixed.len()].copy_from_slice(&tail);
    file
}

/// A plain format chunk's body: 16-bit PCM, one channel, 16 kHz.
const PCM16_MONO_16K: [u8; 16] = [
    0x01, 0x00, 0x01, 0x00, 0x80, 0x3e, 0x00, 0x00, 0x00, 0x7d, 0x00, 0x00, 0x02, 0x00, 0x10, 0x00,
];

/// A RIFF WAVE file holding `chunks` in the order given, each of odd size followed by its pad byte.
fn riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut body = b"WAVE".to_vec();
    for (id, data) in chunks {
        body.extend(*id);
        body.extend((data.len() as u32).to_le_bytes());
        body.extend(*data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file
}
