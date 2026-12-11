//! The shared vectors `Tests/Vectors/number-vectors.json` and `dictation-vectors.json`, which the Mac's tests run too,
//! read in place and run in full. A field this file does not know makes its case fail, so a vector the harness cannot
//! check is never passed over.
//!
//! The vectors name some facts the Mac's result carries and this crate's does not: `raw` (the transcript without
//! its "press enter"), `used_macro`, `added_prompt_tag` and the `status` built from them. Each is checked by what a
//! caller can observe of it, from the order the rules run in:
//! - `raw` is the text when only the "press enter" switch is as the case says and nothing else runs.
//! - A macro was used exactly when the case's macros change the text. A macro whose text equals what the rules
//!   would have made could hide one, so such a case fails here rather than passing unseen.
//! - The tag was added exactly when the case is prompt style and its text differs from the same case in plain style.

use serde_json::{Map, Value};
use sorello_text::{
    CursorContext, DictationStyle, ProcessedText, RuleOptions, TextRules, VoiceMacro,
};

/// Foundation's white space, which `process` trims (the contract's set: Unicode `White_Space` and U+200B).
fn trimmed(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{200B}')
}

fn read(name: &str) -> Value {
    let path = format!(
        "{}/../../../Tests/Vectors/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn object<'a>(value: &'a Value, known: &[&str], label: &str) -> &'a Map<String, Value> {
    let object = value
        .as_object()
        .unwrap_or_else(|| panic!("{label}: not an object"));
    let unknown: Vec<&String> = object
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .collect();
    assert!(
        unknown.is_empty(),
        "{label}: unknown vector fields {unknown:?}"
    );
    object
}

fn string(object: &Map<String, Value>, key: &str, label: &str) -> Option<String> {
    object.get(key).map(|value| {
        value
            .as_str()
            .unwrap_or_else(|| panic!("{label}: {key} is not a string"))
            .to_owned()
    })
}

fn boolean(object: &Map<String, Value>, key: &str, label: &str) -> Option<bool> {
    object.get(key).map(|value| {
        value
            .as_bool()
            .unwrap_or_else(|| panic!("{label}: {key} is not a bool"))
    })
}

fn cases<'a>(file: &'a Value, section: &str) -> &'a Vec<Value> {
    file.get(section)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("no section {section}"))
}

#[test]
fn number_vectors() {
    let file = read("number-vectors.json");
    assert_eq!(file["version"], 1);
    let cases = cases(&file, "format");
    assert!(cases.len() >= 100, "{} cases", cases.len());
    // The number rule as `process` applies it: numbers on, every other rule off, no context. `process` trims the
    // transcript first, so white space at a case's ends is not observable and is trimmed from what it expects; the
    // white space inside is compared as written.
    let options = RuleOptions {
        spoken_numbers: true,
        ..RuleOptions::default()
    };
    let rules = TextRules::new(&options, &[]);
    let mut failures = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let label = format!("format[{index}]");
        let case = object(case, &["rule", "input", "expected"], &label);
        let input = string(case, "input", &label).expect("input");
        let expected = string(case, "expected", &label).expect("expected");
        let expected = trimmed(&expected);
        let got = rules
            .process(&input, DictationStyle::Plain, CursorContext::default())
            .text;
        if got != expected {
            failures.push(format!(
                "{label} {input:?}: got {got:?}, expected {expected:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The vectors' `status`, the history label of the app Sorello replaced. It is built from the three flags alone, so
/// comparing it compares them.
fn status(used_macro: bool, tagged: bool, press_enter: bool) -> String {
    let mut status = if used_macro {
        "Local voice macro".to_owned()
    } else {
        "Local transcription".to_owned()
    };
    if tagged {
        status += "; added prompt tag";
    }
    if press_enter {
        status += "; detected press enter command";
    }
    status
}

fn run_process_section(section: &str, minimum: usize) {
    let file = read("dictation-vectors.json");
    assert_eq!(file["version"], 1);
    let cases = cases(&file, section);
    assert!(cases.len() >= minimum, "{section}: {} cases", cases.len());
    let mut failures = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let label = format!("{section}[{index}]");
        let case = object(
            case,
            &[
                "input",
                "macros",
                "expected",
                "origin",
                "comment",
                "press_enter_enabled",
                "spoken_numbers_enabled",
                "spoken_delimiters_enabled",
                "prompt_tag",
            ],
            &label,
        );
        let input = string(case, "input", &label).expect("input");
        let macros: Vec<VoiceMacro> = case
            .get("macros")
            .map(|macros| {
                macros
                    .as_array()
                    .expect("macros")
                    .iter()
                    .map(|item| {
                        let item = object(item, &["command", "payload"], &label);
                        VoiceMacro {
                            command: string(item, "command", &label).expect("command"),
                            text: string(item, "payload", &label).expect("payload"),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let prompt_tag = string(case, "prompt_tag", &label);
        let options = RuleOptions {
            press_enter_command: boolean(case, "press_enter_enabled", &label).unwrap_or(true),
            spoken_numbers: boolean(case, "spoken_numbers_enabled", &label).unwrap_or(true),
            spoken_delimiters: boolean(case, "spoken_delimiters_enabled", &label).unwrap_or(true),
            prompt_tag: prompt_tag.clone().unwrap_or_default(),
        };
        // A case with a `prompt_tag` is a prompt-style dictation, one without is plain; no case gives a context.
        let style = if prompt_tag.is_some() {
            DictationStyle::Prompt
        } else {
            DictationStyle::Plain
        };
        let run = |options: &RuleOptions, macros: &[VoiceMacro], style| -> ProcessedText {
            TextRules::new(options, macros).process(&input, style, CursorContext::default())
        };
        let got = run(&options, &macros, style);
        let used_macro = got != run(&options, &[], style);
        let tagged = style == DictationStyle::Prompt
            && got.text != run(&options, &macros, DictationStyle::Plain).text;
        let raw_options = RuleOptions {
            press_enter_command: options.press_enter_command,
            ..RuleOptions::default()
        };
        let got_raw = run(&raw_options, &[], DictationStyle::Plain).text;

        let expected = object(
            case.get("expected").expect("expected"),
            &[
                "raw",
                "output",
                "press_enter",
                "used_macro",
                "added_prompt_tag",
                "status",
            ],
            &label,
        );
        assert!(!expected.is_empty(), "{label} checks nothing");
        let mut check = |field: &str, ok: bool, got: String| {
            if !ok {
                failures.push(format!("{label} {input:?}: {field} was {got}"));
            }
        };
        if let Some(raw) = string(expected, "raw", &label) {
            check(
                "raw",
                got_raw == raw,
                format!("{got_raw:?}, expected {raw:?}"),
            );
        }
        if let Some(output) = string(expected, "output", &label) {
            check(
                "output",
                got.text == output,
                format!("{:?}, expected {output:?}", got.text),
            );
        }
        if let Some(press_enter) = boolean(expected, "press_enter", &label) {
            check(
                "press_enter",
                got.press_enter == press_enter,
                got.press_enter.to_string(),
            );
        }
        if let Some(want) = boolean(expected, "used_macro", &label) {
            check("used_macro", used_macro == want, used_macro.to_string());
        }
        if let Some(want) = boolean(expected, "added_prompt_tag", &label) {
            check("added_prompt_tag", tagged == want, tagged.to_string());
        }
        if let Some(want) = string(expected, "status", &label) {
            let got_status = status(used_macro, tagged, got.press_enter);
            check(
                "status",
                got_status == want,
                format!("{got_status:?}, expected {want:?}"),
            );
        }
    }
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn process_vectors() {
    run_process_section("process", 50);
}

#[test]
fn prompt_tag_vectors() {
    run_process_section("prompt_tag", 10);
}

#[test]
fn spoken_delimiter_vectors() {
    let file = read("dictation-vectors.json");
    let cases = cases(&file, "spoken_delimiters");
    assert!(cases.len() >= 100, "{} cases", cases.len());
    let from_swift = cases
        .iter()
        .filter(|case| case["origin"] == "swift")
        .count();
    assert!(
        from_swift >= 86,
        "every case of the original suite is here: {from_swift}"
    );
    let mut failures = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let label = format!("spoken_delimiters[{index}]");
        let case = object(
            case,
            &["input", "expected", "expected_disabled", "origin"],
            &label,
        );
        let input = string(case, "input", &label).expect("input");
        let expected = string(case, "expected", &label).expect("expected");
        let disabled = string(case, "expected_disabled", &label).unwrap_or_else(|| input.clone());
        // Numbers are off here: these cases are about delimiters, and number-vectors.json covers numbers.
        for (enabled, want) in [(true, expected), (false, disabled)] {
            let options = RuleOptions {
                press_enter_command: true,
                spoken_numbers: false,
                spoken_delimiters: enabled,
                prompt_tag: String::new(),
            };
            let got = TextRules::new(&options, &[])
                .process(&input, DictationStyle::Plain, CursorContext::default())
                .text;
            if got != want {
                failures.push(format!(
                    "{label}{} {input:?}: got {got:?}, expected {want:?}",
                    if enabled { "" } else { " disabled" }
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
