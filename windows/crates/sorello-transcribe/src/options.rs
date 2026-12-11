//! The command line, read into what the run needs. Nothing here opens a file.

use std::ffi::OsString;
use std::num::NonZeroUsize;
use std::path::PathBuf;

use sorello_engine::{ModelOptions, Precision, Tier};

/// The usage text, printed by `--help` and after every usage error.
pub(crate) const USAGE: &str = "\
usage: sorello-transcribe --model <compat dir> [options] <file.wav>...
  --model DIR         the pinned export's compat directory; every file is checked against the pin
  --tier NAME         scalar, neon or best (default: the app's, the best this CPU runs)
  --precision NAME    i8x1 or i8x2 (default: the app's)
  --threads N         threads per recognition, 1 or more (default: the app's); loading uses every core
  --dictionary FILE   bias with this dictionary.json, as the app does for no app in front; the file is only read
  --stages            also time each stage of each 15 s window
Each file is 16 kHz mono WAV, 32-bit float or 16-bit PCM. Each file's text is one line of standard output, in the
order given; how the engine ran and how long each file took go to standard error.
Exit status: 0 every file transcribed; 1 a transcription failed; 2 refused before transcribing (arguments, a file,
the model or the dictionary).";

/// What the command line asked for.
#[derive(Debug)]
pub(crate) enum Request {
    /// `--help`.
    Help,
    /// Transcribe.
    Run(Settings),
}

/// A run's settings, every default filled in.
#[derive(Debug)]
pub(crate) struct Settings {
    /// The export's directory.
    pub(crate) model: PathBuf,
    /// How the model computes.
    pub(crate) options: ModelOptions,
    /// The dictionary file, if any.
    pub(crate) dictionary: Option<PathBuf>,
    /// Whether to time each window's stages.
    pub(crate) stages: bool,
    /// The WAV files, in order; at least one.
    pub(crate) files: Vec<PathBuf>,
}

/// Reads `arguments` (without the program's name). `defaults` are the app's options. `Err` says what is wrong in
/// one line, for a usage error.
pub(crate) fn parse(
    arguments: impl IntoIterator<Item = OsString>,
    defaults: ModelOptions,
) -> Result<Request, String> {
    let mut model = None;
    let mut tier = None;
    let mut precision = None;
    let mut threads = None;
    let mut dictionary = None;
    let mut stages = false;
    let mut files = Vec::new();
    let mut arguments = arguments.into_iter();
    let mut only_files = false;
    while let Some(argument) = arguments.next() {
        if only_files {
            files.push(PathBuf::from(argument));
            continue;
        }
        let Some(option) = argument.to_str().filter(|text| text.starts_with('-')) else {
            files.push(PathBuf::from(argument));
            continue;
        };
        let option = option.to_owned();
        let mut value = || arguments.next().ok_or(format!("{option} needs a value"));
        match option.as_str() {
            "-h" | "--help" => return Ok(Request::Help),
            "--" => only_files = true,
            "--stages" if !stages => stages = true,
            "--model" if model.is_none() => model = Some(PathBuf::from(value()?)),
            "--dictionary" if dictionary.is_none() => dictionary = Some(PathBuf::from(value()?)),
            "--tier" if tier.is_none() => tier = Some(parse_tier(&text(value()?, &option)?)?),
            "--precision" if precision.is_none() => {
                precision = Some(match text(value()?, &option)?.as_str() {
                    "i8x1" => Precision::I8x1,
                    "i8x2" => Precision::I8x2,
                    other => return Err(format!("no precision {other:?}: i8x1 or i8x2")),
                });
            }
            "--threads" if threads.is_none() => {
                threads = Some(
                    text(value()?, &option)?
                        .parse::<NonZeroUsize>()
                        .map_err(|_| "--threads takes a whole number, 1 or more".to_owned())?,
                );
            }
            "--stages" | "--model" | "--dictionary" | "--tier" | "--precision" | "--threads" => {
                return Err(format!("{option} is given twice"));
            }
            _ => return Err(format!("no option {option}")),
        }
    }
    let model = model.ok_or("--model is required")?;
    if files.is_empty() {
        return Err("no WAV files given".to_owned());
    }
    Ok(Request::Run(Settings {
        model,
        options: ModelOptions {
            tier: match tier {
                None => defaults.tier,
                Some(named) => named.unwrap_or_else(Tier::best),
            },
            precision: precision.unwrap_or(defaults.precision),
            threads: threads.unwrap_or(defaults.threads),
        },
        dictionary,
        stages,
        files,
    }))
}

/// An option's value as text.
fn text(value: OsString, option: &str) -> Result<String, String> {
    value
        .into_string()
        .map_err(|_| format!("{option}'s value is not text"))
}

/// `Some(tier)` for a named tier this CPU runs, `None` for `best`, or why not.
fn parse_tier(name: &str) -> Result<Option<Tier>, String> {
    if name == "best" {
        return Ok(None);
    }
    Tier::named(name).map(Some).ok_or_else(|| {
        format!(
            "this CPU has no tier {name:?}; it runs {}, or best",
            tier_names()
        )
    })
}

/// The tiers this CPU runs, by name: `scalar, neon`.
pub(crate) fn tier_names() -> String {
    Tier::available()
        .iter()
        .map(|tier| tier.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The precision's name on the command line.
pub(crate) fn precision_name(precision: Precision) -> &'static str {
    match precision {
        Precision::I8x1 => "i8x1",
        Precision::I8x2 => "i8x2",
    }
}
