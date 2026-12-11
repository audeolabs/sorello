//! `sorello-transcribe`: transcribes WAV files with the engine the app uses, and says how fast. A developer tool,
//! never packaged (ruling A11); on Windows it is the first thing run to prove the engine there.
//!
//! ```text
//! sorello-transcribe --model <compat dir> [--tier scalar|neon|best] [--precision i8x1|i8x2] [--threads N]
//!                    [--dictionary <dictionary.json>] [--stages] <file.wav>...
//! ```
//!
//! What it guarantees:
//!
//! - **Inputs first.** The arguments, every WAV file and the dictionary are read and checked before the model is
//!   opened, so a wrong input is reported at once. A file must be 16 kHz mono WAV, 32-bit float (finite) or 16-bit
//!   PCM (read as `value / 32768`), plain or extensible; anything else is refused, never converted.
//! - **The app's model and path.** The export is opened with `sorello_model::Export::open` against the pin the app
//!   carries (every file's size and SHA-256), loaded with `Model::load`, and each file is dictated through one
//!   `Engine` `Stream`, appended in 100 ms pieces as the microphone delivers them: the app's chunking, joining and
//!   dictionary casing, and no text rules. The defaults for tier, precision and threads are the app's
//!   (`ModelOptions::recommended`, ruling A27), so the tool does not depend on the app, its interface or Rune.
//! - **`--dictionary`** biases with a `dictionary.json` as the app does for no app in front
//!   (`DictionaryStore::snapshot(None)`). The tool opens a private copy, so the file itself is only read: the app's
//!   store would move an unreadable file aside, and the tool never touches the developer's file.
//! - **Standard output** holds each transcribed file's text on one line, in the order given, and nothing else. A
//!   file whose transcription fails gives no line.
//! - **Standard error** says first how the engine runs (`tier T (this CPU runs …), precision P, N threads per
//!   recognition, debug or release build, architecture`; loading may use every core, ruling E28), then how long the model took to open and load, the dictionary's size, and per
//!   file its audio length, its transcription time and the real-time factor. `--stages` adds, per 15 s window of
//!   the dictation path, the time of each stage (front end, subsampling, encoder, decoder) from a second
//!   recognition of the window with a timing probe. Never samples, features or any other value, and never the
//!   dictionary's words; a path only as a file's name, and the model's directory never.
//! - **Exit status** 0 when every file was transcribed; 1 when a transcription failed (the others are still
//!   transcribed); 2 when it stopped before transcribing: a usage error (with the usage), a file or dictionary
//!   refused, or a model that does not open or load.
#![forbid(unsafe_code)]

/// Writes one line to standard error in a single write. Standard error is unbuffered and `eprintln!` writes each
/// piece of its format separately, so when both streams go to one place (`2>&1`) a text line could land inside it.
macro_rules! note {
    ($($argument:tt)*) => {{
        use std::io::Write as _;
        let line = format!("{}\n", format_args!($($argument)*));
        let _ = std::io::stderr().lock().write_all(line.as_bytes());
    }};
}

mod options;
mod stages;
mod wav;

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::time::Instant;
use std::{env, fs};

use sorello_chunk::{Chunk, HeardWord};
use sorello_dictionary::{
    BiasGraph, DictionarySnapshot, DictionaryStore, Opening, PreparedDictionary, Tokenizer,
};
use sorello_engine::{Cancel, Engine, Model, Recognise, RecogniseError};
use sorello_model::{Export, OpenError, Pin};

use crate::options::{Request, Settings, USAGE, precision_name, tier_names};

/// How much audio each append carries: 100 ms, as the microphone delivers it.
const PIECE: usize = wav::SAMPLE_RATE as usize / 10;

fn main() -> ExitCode {
    match run(env::args_os().skip(1).collect()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(Stop::Usage(problem)) => {
            note!("sorello-transcribe: {problem}\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Stop::Refused(problem)) => {
            note!("{problem}");
            ExitCode::from(2)
        }
    }
}

/// Why the tool stopped before transcribing.
enum Stop {
    /// The command line is wrong.
    Usage(String),
    /// An input, or the model, cannot be used; the message is whole.
    Refused(String),
}

/// One file, read and checked.
struct Clip {
    /// Its file name, which is all of its path that is printed.
    name: String,
    samples: Vec<f32>,
}

/// Runs the tool. `Ok(true)` when every file was transcribed.
fn run(arguments: Vec<OsString>) -> Result<bool, Stop> {
    let settings = match options::parse(arguments, sorello_engine::ModelOptions::recommended()) {
        Ok(Request::Help) => {
            println!("{USAGE}");
            return Ok(true);
        }
        Ok(Request::Run(settings)) => settings,
        Err(problem) => return Err(Stop::Usage(problem)),
    };
    let clips = settings
        .files
        .iter()
        .map(|path| read_clip(path))
        .collect::<Result<Vec<Clip>, Stop>>()?;
    let dictionary = settings
        .dictionary
        .as_deref()
        .map(read_dictionary)
        .transpose()?;
    say_how(&settings);

    let started = Instant::now();
    let export = Export::open(&settings.model, &Pin::bundled())
        .map_err(|error| Stop::Refused(format!("model: {}", open_problem(&error))))?;
    let opened = started.elapsed();
    let model = Model::load(&export, settings.options)
        .map_err(|error| Stop::Refused(format!("model: the engine refuses it: {error}")))?;
    drop(export);
    note!(
        "model: opened and checked against the pin in {:.2} s, loaded in {:.2} s",
        opened.as_secs_f64(),
        (started.elapsed() - opened).as_secs_f64()
    );
    let model = Arc::new(model);
    let snapshot = dictionary.unwrap_or_else(DictionarySnapshot::empty);
    if settings.dictionary.is_some() {
        note!("dictionary: {} entries", snapshot.entries().len());
    }
    let prepared = settings
        .stages
        .then(|| PreparedDictionary::new(snapshot.entries(), model.tokenizer()));

    let lent = Arc::clone(&model);
    let engine = Engine::start(
        move || Ok(Box::new(Shared(Arc::clone(&lent))) as Box<dyn Recognise>),
        |_| {},
        || {},
    )
    .map_err(|error| Stop::Refused(format!("the engine's thread did not start: {error}")))?;
    engine.prepare();

    let mut all_transcribed = true;
    for clip in &clips {
        all_transcribed &= transcribe(&engine, &snapshot, clip);
        if let Some(prepared) = &prepared
            && !time_stages(&model, prepared.graph(), clip)
        {
            all_transcribed = false;
        }
    }
    Ok(all_transcribed)
}

/// The largest WAV file the tool reads (ruling T1): about 4.7 hours of 32-bit float audio at 16 kHz, 9.3 of 16-bit.
const MOST_WAV_BYTES: u64 = 1 << 30;
/// Why a larger one is refused.
const TOO_LARGE: &str = "is larger than 1 GiB, the most the tool reads";

/// The first line: how the engine runs.
fn say_how(settings: &Settings) {
    let options = settings.options;
    note!(
        "sorello-transcribe: tier {} (this CPU runs {}), precision {}, {} threads per recognition, {} build, {}",
        options.tier.name(),
        tier_names(),
        precision_name(options.precision),
        options.threads,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        env::consts::ARCH,
    );
}

/// The file at `path`, read and checked; refused with its name and the reason.
fn read_clip(path: &Path) -> Result<Clip, Stop> {
    let name = path
        .file_name()
        .map_or_else(|| "(no file name)".into(), |name| name.to_string_lossy());
    let refused = |why: &str| Stop::Refused(format!("{name}: {why}"));
    let unreadable = |error: io::Error| refused(&format!("cannot be read: {}", error.kind()));
    let file = fs::File::open(path).map_err(unreadable)?;
    // By its size first, so a larger file is never read; then by what was read, for a file whose size the system
    // does not know in advance (a pipe).
    if file.metadata().map_err(unreadable)?.len() > MOST_WAV_BYTES {
        return Err(refused(TOO_LARGE));
    }
    let mut bytes = Vec::new();
    file.take(MOST_WAV_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() as u64 > MOST_WAV_BYTES {
        return Err(refused(TOO_LARGE));
    }
    let samples =
        wav::samples(&bytes).map_err(|refusal| Stop::Refused(format!("{name}: {refusal}")))?;
    Ok(Clip {
        name: name.into_owned(),
        samples,
    })
}

/// The words a dictionary file holds for no app in front. The file is copied into a private directory and opened
/// there, so the store's handling of an unreadable file (moving it aside) never reaches the developer's own.
fn read_dictionary(path: &Path) -> Result<DictionarySnapshot, Stop> {
    let refused = |why: String| Stop::Refused(format!("dictionary: {why}"));
    let bytes =
        fs::read(path).map_err(|error| refused(format!("cannot be read: {}", error.kind())))?;
    let private =
        Private::new().map_err(|error| refused(format!("no private copy: {}", error.kind())))?;
    let copy = private.0.join("dictionary.json");
    fs::write(&copy, bytes)
        .map_err(|error| refused(format!("no private copy: {}", error.kind())))?;
    let (store, opening) = DictionaryStore::open(&copy, None);
    match opening {
        Opening::Loaded => Ok(store.snapshot(None)),
        Opening::New | Opening::Unopenable => Err(refused("cannot be opened".to_owned())),
        Opening::ReplacedUnreadable { .. } => Err(refused("is not a dictionary file".to_owned())),
    }
}

/// A directory of this process's own under the system's temporary directory, removed when dropped.
struct Private(std::path::PathBuf);

impl Private {
    fn new() -> std::io::Result<Private> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.subsec_nanos());
        let path =
            env::temp_dir().join(format!("sorello-transcribe-{}-{nanos}", std::process::id()));
        // `create_dir`, not `create_dir_all`: a directory already there is someone else's.
        fs::create_dir(&path)?;
        Ok(Private(path))
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What is wrong with the model, in words that name no path.
fn open_problem(error: &OpenError) -> String {
    match error {
        OpenError::Missing => "there is no model there: the directory or its manifest.json is missing".to_owned(),
        OpenError::Damaged => {
            "its files are not the pinned model's: one is missing, the wrong size or fails its SHA-256".to_owned()
        }
        OpenError::Invalid(rule) => format!("its files match the pin but break a rule of the format: {rule:?}"),
        OpenError::Unreadable(kind) => format!("its files cannot be read: {kind}"),
    }
}

/// Dictates `clip` through one stream; prints its text, or says why there is none. Returns whether it worked.
fn transcribe(engine: &Engine, snapshot: &DictionarySnapshot, clip: &Clip) -> bool {
    let (sender, reply) = mpsc::channel();
    let began = Instant::now();
    let mut stream = engine.open(snapshot.clone(), move |result| {
        let _ = sender.send(result);
    });
    for piece in clip.samples.chunks(PIECE) {
        stream.append(piece);
    }
    stream.finish();
    let result = reply.recv();
    let took = began.elapsed().as_secs_f64();
    drop(stream);
    let audio = clip.samples.len() as f64 / f64::from(wav::SAMPLE_RATE);
    match result {
        Ok(Ok(text)) => {
            println!("{text}");
            note!(
                "{}: {audio:.2} s of audio, transcribed in {took:.3} s, real-time factor {:.3}",
                clip.name,
                took / audio.max(f64::MIN_POSITIVE)
            );
            true
        }
        Ok(Err(error)) => {
            note!("{}: transcription failed: {error}", clip.name);
            false
        }
        Err(_) => {
            note!(
                "{}: transcription failed: the engine's thread ended without a reply",
                clip.name
            );
            false
        }
    }
}

/// `--stages` for `clip`: one line per window. Returns whether every window was recognised.
fn time_stages(model: &Model, graph: Option<&BiasGraph>, clip: &Clip) -> bool {
    match stages::time_windows(model, &clip.samples, graph) {
        Ok(windows) => {
            for window in windows {
                note!("  {window}");
            }
            true
        }
        Err(error) => {
            note!("{}: timing the stages failed: {error}", clip.name);
            false
        }
    }
}

/// The loaded model, shared between the engine's thread and `--stages`.
struct Shared(Arc<Model>);

impl Recognise for Shared {
    fn chunk_words(
        &self,
        chunk: &Chunk,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
    ) -> Result<Vec<HeardWord>, RecogniseError> {
        self.0.chunk_words(chunk, graph, cancel)
    }

    fn tokenizer(&self) -> &Arc<Tokenizer> {
        self.0.tokenizer()
    }
}
