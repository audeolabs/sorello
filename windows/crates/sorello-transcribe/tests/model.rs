//! The tool with the real model (`SORELLO_MODEL_DIR`) on the golden clips (`SORELLO_GOLDEN_DIR`): each file's text
//! is one line of standard output, in the order given, and equals the reference engine's; standard error names how the
//! engine ran. Skipped loudly without both directories.

mod support;

use std::ffi::OsString;
use std::path::PathBuf;

use support::{Format, Scratch, float_data, model_and_golden, pcm_data, run, wav};

/// `--model <model>`, then `options`, then `files`.
fn arguments(model: &PathBuf, options: &[&str], files: &[PathBuf]) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = vec!["--model".into(), model.into()];
    arguments.extend(options.iter().map(OsString::from));
    arguments.extend(files.iter().map(OsString::from));
    arguments
}

/// The lines a run's standard output holds for `texts`: one each, every one ended by a newline.
fn lines(texts: &[String]) -> String {
    texts.iter().map(|text| format!("{text}\n")).collect()
}

/// Every golden clip, at both precisions, in one run each: one line per clip, the reference engine's text before its
/// tidy.
#[test]
fn every_golden_clip_gives_the_reference_engines_text_at_both_precisions() {
    let test = "every_golden_clip_gives_the_reference_engines_text_at_both_precisions";
    let Some((model, golden)) = model_and_golden(test) else {
        return;
    };
    let clips = golden.clips();
    assert_eq!(clips.len(), 14, "the golden data has 14 clips");
    let files: Vec<PathBuf> = clips.iter().map(|clip| golden.wav(clip)).collect();
    for precision in ["i8x1", "i8x2"] {
        let run = run(arguments(&model, &["--precision", precision], &files));
        assert_eq!(run.code, Some(0), "at {precision}; stderr:\n{}", run.stderr);
        let expected: Vec<String> = clips
            .iter()
            .map(|clip| golden.text(precision, clip))
            .collect();
        assert_eq!(run.stdout, lines(&expected), "at {precision}");
        assert!(
            run.stderr.contains(&format!("precision {precision}")),
            "{}",
            run.stderr
        );
        for clip in &clips {
            assert!(
                run.stderr.contains(&format!("{clip}.wav: ")),
                "no timing for {clip}:\n{}",
                run.stderr
            );
        }
    }
}

/// Without options the tool computes as the app does (`ModelOptions::recommended`, ruling A27), and says so first.
#[test]
fn the_defaults_are_the_apps_and_the_first_line_says_them() {
    let test = "the_defaults_are_the_apps_and_the_first_line_says_them";
    let Some((model, golden)) = model_and_golden(test) else {
        return;
    };
    let options = sorello_engine::ModelOptions::recommended();
    let precision = match options.precision {
        sorello_engine::Precision::I8x1 => "i8x1",
        sorello_engine::Precision::I8x2 => "i8x2",
    };
    let run = run(arguments(&model, &[], &[golden.wav("short")]));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout, lines(&[golden.text(precision, "short")]));
    let first = run.stderr.lines().next().unwrap_or_default();
    for said in [
        format!("tier {}", options.tier.name()),
        format!("precision {precision}"),
        format!("{} threads", options.threads),
    ] {
        assert!(
            first.contains(&said),
            "{said:?} is not in the first line: {first:?}"
        );
    }
}

/// `--tier`, `--precision` and `--threads` reach the engine, the first line says them, and the text is the same.
#[test]
fn the_options_given_are_the_ones_run_and_said() {
    let test = "the_options_given_are_the_ones_run_and_said";
    let Some((model, golden)) = model_and_golden(test) else {
        return;
    };
    let run = run(arguments(
        &model,
        &["--tier", "scalar", "--precision", "i8x2", "--threads", "3"],
        &[golden.wav("short"), golden.wav("under_half_second")],
    ));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        run.stdout,
        lines(&[
            golden.text("i8x2", "short"),
            golden.text("i8x2", "under_half_second")
        ])
    );
    let first = run.stderr.lines().next().unwrap_or_default();
    for said in ["tier scalar", "precision i8x2", "3 threads"] {
        assert!(
            first.contains(said),
            "{said:?} is not in the first line: {first:?}"
        );
    }
}

/// 16-bit PCM is read as `value / 32768`: a clip in 16-bit PCM and the same values in 32-bit float give one text.
#[test]
fn pcm16_reads_as_the_same_values_in_float() {
    let test = "pcm16_reads_as_the_same_values_in_float";
    let Some((model, golden)) = model_and_golden(test) else {
        return;
    };
    let scratch = Scratch::new(test);
    let values: Vec<i16> = golden
        .samples("question")
        .iter()
        .map(|&sample| (sample * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16)
        .collect();
    let floats: Vec<f32> = values
        .iter()
        .map(|&value| f32::from(value) / 32_768.0)
        .collect();
    let pcm = scratch.file("pcm.wav", &wav(Format::PCM16, &pcm_data(&values)));
    let float = scratch.file("float.wav", &wav(Format::FLOAT32, &float_data(&floats)));
    let run = run(arguments(&model, &[], &[pcm, float]));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let texts: Vec<&str> = run.stdout.lines().collect();
    assert_eq!(texts.len(), 2, "{}", run.stdout);
    assert_eq!(texts[0], texts[1]);
    assert!(!texts[0].is_empty(), "the clip gave no text");
}

/// `--dictionary` biases as the app does: the invented names in `bias_names` are spelled as the dictionary spells
/// them, at both precisions; the dictionary's words are not printed anywhere but in the text.
#[test]
fn a_dictionary_file_spells_the_names_it_holds() {
    let test = "a_dictionary_file_spells_the_names_it_holds";
    let Some((model, golden)) = model_and_golden(test) else {
        return;
    };
    let scratch = Scratch::new(test);
    let dictionary = scratch.file(
        "dictionary.json",
        br#"{"apps":[],"entries":[{"strength":2.0,"text":"Zorvek"},{"strength":1.0,"text":"Quillamore Station"}],"ignore":[],"version":1}"#,
    );
    let dictionary = dictionary
        .to_str()
        .unwrap_or_else(|| panic!("a temporary path is not UTF-8"));
    for precision in ["i8x1", "i8x2"] {
        let run = run(arguments(
            &model,
            &["--precision", precision, "--dictionary", dictionary],
            &[golden.wav("bias_names")],
        ));
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        assert_eq!(
            run.stdout,
            "Take the shuttle to Quillamore Station and ask for Zorvek at the front desk.\n",
            "at {precision}"
        );
        assert!(!run.stderr.contains("Zorvek"), "{}", run.stderr);
        assert!(
            run.stderr.contains("dictionary: 2 entries"),
            "{}",
            run.stderr
        );
    }
}

/// `--stages` adds, per 15 s window of the dictation path, one line of stage times to standard error; the text is
/// unchanged.
#[test]
fn stages_adds_one_line_per_window_and_leaves_the_text() {
    let test = "stages_adds_one_line_per_window_and_leaves_the_text";
    let Some((model, golden)) = model_and_golden(test) else {
        return;
    };
    let clips = ["medium_20s", "short", "silence"];
    let files: Vec<PathBuf> = clips.iter().map(|clip| golden.wav(clip)).collect();
    let run = run(arguments(&model, &["--stages"], &files));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let texts: Vec<String> = clips.iter().map(|clip| golden.text("i8x1", clip)).collect();
    assert_eq!(run.stdout, lines(&texts));
    let windows: usize = clips
        .iter()
        .map(|clip| {
            golden.index("i8x1", clip)["chunks"]
                .as_array()
                .unwrap_or_else(|| panic!("{clip}: no chunks"))
                .len()
        })
        .sum();
    let window_lines = run
        .stderr
        .lines()
        .filter(|line| line.trim_start().starts_with("window "))
        .count();
    assert_eq!(window_lines, windows, "{}", run.stderr);
    for stage in ["front end", "subsampling", "encoder", "decoder"] {
        assert!(
            run.stderr.contains(stage),
            "no {stage} time:\n{}",
            run.stderr
        );
    }
}
