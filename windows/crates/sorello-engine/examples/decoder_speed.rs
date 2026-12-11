//! How fast the decoder is, part by part, and what one chunk and one whole dictation cost around it. A developer
//! program: never run by the tests.
//!
//! ```sh
//! SORELLO_MODEL_DIR=<compat directory> cargo run -p sorello-engine --release --example decoder_speed -- \
//!     [--tier scalar|neon] [--precision i8x1|i8x2] [--threads N] [--repeat N] [--engine N] <clip.wav>
//! ```
//!
//! The clip (mono 16 kHz 32-bit float) is cut into the dictation path's 15 s windows. For each window it prints:
//!
//! - the decoder alone ([`Model::decode`] on the window's encoder output), `--repeat` times without a probe, and
//!   `--repeat` times with a probe that timestamps every point, which splits the time into the encoder-side
//!   projection, the prediction network's steps and the decisions (the joint, its logits and the choice);
//! - the whole chunk ([`Model::recognise`]) `--repeat` times, split by the same kind of probe into the front end,
//!   the encoder and the decoder with the words.
//!
//! Then the whole clip dictated through [`Engine`] `--engine` times (0 skips it), with the real-time factor.
//!
//! Every figure is given as the fastest and the median run. On a busy machine trust the fastest more, and compare
//! two builds by running them alternately, not one after the other.
#![forbid(unsafe_code)]

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;
use std::{env, fs, process};

use sorello_chunk::Transcription;
use sorello_dictionary::DictionarySnapshot;
use sorello_engine::{
    Cancel, DecisionPart, Engine, Model, ModelOptions, NoProbe, Point, Precision, Probe, Readiness,
    Recognise, Tier, Value,
};

/// The audio's sample rate.
const SAMPLE_RATE: f64 = 16_000.0;

/// What the command line asked for.
struct Settings {
    options: ModelOptions,
    repeat: usize,
    engine: usize,
    model: PathBuf,
    clip: PathBuf,
}

fn main() {
    let settings = match settings(env::args().skip(1).collect()) {
        Ok(settings) => settings,
        Err(problem) => {
            eprintln!("decoder_speed: {problem}");
            eprintln!(
                "usage: decoder_speed [--tier scalar|neon] [--precision i8x1|i8x2] [--threads N] [--repeat N] \
                 [--engine N] [--model DIR] <clip.wav>"
            );
            process::exit(2);
        }
    };
    if let Err(problem) = run(&settings) {
        eprintln!("decoder_speed: {problem}");
        process::exit(1);
    }
}

/// Reads the command line. The model is `--model` or `SORELLO_MODEL_DIR`.
fn settings(arguments: Vec<String>) -> Result<Settings, String> {
    let mut tier = Tier::best();
    let mut precision = Precision::I8x1;
    let mut threads = 6;
    let mut repeat = 9;
    let mut engine = 3;
    let mut model = env::var_os("SORELLO_MODEL_DIR").map(PathBuf::from);
    let mut clip = None;
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or(format!("{argument} needs a value"));
        match argument.as_str() {
            "--tier" => {
                let name = value()?;
                tier = Tier::named(&name).ok_or(format!("this CPU has no tier {name}"))?;
            }
            "--precision" => {
                precision = match value()?.as_str() {
                    "i8x1" => Precision::I8x1,
                    "i8x2" => Precision::I8x2,
                    other => return Err(format!("no precision {other}")),
                }
            }
            "--threads" => threads = value()?.parse().map_err(|_| "--threads takes a number")?,
            "--repeat" => repeat = value()?.parse().map_err(|_| "--repeat takes a number")?,
            "--engine" => engine = value()?.parse().map_err(|_| "--engine takes a number")?,
            "--model" => model = Some(PathBuf::from(value()?)),
            _ if argument.starts_with("--") => return Err(format!("no option {argument}")),
            _ if clip.is_none() => clip = Some(PathBuf::from(argument)),
            _ => return Err("give one clip".to_owned()),
        }
    }
    Ok(Settings {
        options: ModelOptions {
            tier,
            precision,
            threads: NonZeroUsize::new(threads).ok_or("--threads must be at least 1")?,
        },
        repeat: repeat.max(1),
        engine,
        model: model.ok_or("no model: give --model or set SORELLO_MODEL_DIR")?,
        clip: clip.ok_or("no clip given")?,
    })
}

/// Opens the export in `dir`, verified against the app's bundled pin, and loads the model from it.
fn load(dir: &Path, options: ModelOptions) -> Result<Model, String> {
    let export = sorello_model::Export::open(dir, &sorello_model::Pin::bundled())
        .map_err(|error| format!("the model does not open: {error:?}"))?;
    Model::load(&export, options).map_err(|error| format!("the model does not load: {error}"))
}

/// The samples of a mono 16 kHz 32-bit float WAV file.
fn read_wav(path: &Path) -> Result<Vec<f32>, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let bad = |what: &str| format!("{}: {what}", path.display());
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad("not a WAV file"));
    }
    let half = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let mut at = 12;
    let mut format = false;
    while at + 8 <= bytes.len() {
        let (id, size, body) = (&bytes[at..at + 4], word(at + 4) as usize, at + 8);
        if body + size > bytes.len() {
            return Err(bad("a chunk runs past the end"));
        }
        if id == b"fmt " {
            if size < 16
                || !(half(body) == 3 || half(body) == 0xfffe)
                || half(body + 2) != 1
                || word(body + 4) != 16_000
                || half(body + 14) != 32
            {
                return Err(bad("not mono 16 kHz 32-bit float"));
            }
            format = true;
        } else if id == b"data" {
            if !format {
                return Err(bad("data before format"));
            }
            let (samples, _) = bytes[body..body + size].as_chunks::<4>();
            return Ok(samples.iter().map(|b| f32::from_le_bytes(*b)).collect());
        }
        at = body + size + (size & 1);
    }
    Err(bad("no data"))
}

/// The dictation path's windows of `samples`: each window's start and samples.
fn windows(samples: &[f32]) -> Vec<(usize, Vec<f32>)> {
    let mut windows = Vec::new();
    let mut keep = |chunk: &sorello_chunk::Chunk| -> Result<Vec<sorello_chunk::HeardWord>, ()> {
        windows.push((chunk.start(), chunk.samples().to_vec()));
        Ok(Vec::new())
    };
    if let Ok(transcription) = Transcription::recording().append(samples, &mut keep) {
        let _ = transcription.finish(&mut keep);
    }
    windows
}

/// The parts a run is split into, by the point that ends each.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    FrontEnd,
    Encoder,
    Projection,
    Steps,
    Decisions,
}

/// A probe that adds the time since the last point to the part the point ends, and counts steps and decisions.
struct Timing {
    last: Instant,
    seconds: [f64; 5],
    steps: usize,
    decisions: usize,
}

impl Timing {
    fn start() -> Timing {
        Timing {
            last: Instant::now(),
            seconds: [0.0; 5],
            steps: 0,
            decisions: 0,
        }
    }

    fn get(&self, part: Part) -> f64 {
        self.seconds[part as usize]
    }
}

impl Probe for Timing {
    fn record(&mut self, point: Point, _value: Value<'_>) {
        let part = match point {
            Point::Projection => Part::Projection,
            Point::Prediction { step, .. } => {
                self.steps = self.steps.max(step + 1);
                Part::Steps
            }
            Point::Decision { index, part } => {
                if part == DecisionPart::Logits {
                    self.decisions = self.decisions.max(index + 1);
                }
                Part::Decisions
            }
            Point::EncoderOut => Part::Encoder,
            Point::Layer { .. }
            | Point::SubConv2
            | Point::SubConv3
            | Point::SubConv5
            | Point::SubConv6
            | Point::SubOut
            | Point::PositionEmbedding => Part::Encoder,
            Point::Power
            | Point::Mel
            | Point::LogMel
            | Point::NormMean
            | Point::NormInvStd
            | Point::Features => Part::FrontEnd,
        };
        let now = Instant::now();
        self.seconds[part as usize] += (now - self.last).as_secs_f64();
        self.last = now;
    }
}

/// Fastest and median of `values`, in milliseconds.
fn spread(values: &[f64]) -> String {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    format!(
        "{:8.2} ms fastest {:8.2} ms median",
        sorted[0] * 1e3,
        sorted[sorted.len() / 2] * 1e3
    )
}

fn load_average() -> String {
    process::Command::new("sysctl")
        .args(["-n", "vm.loadavg"])
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned())
}

fn run(settings: &Settings) -> Result<(), String> {
    let options = settings.options;
    println!(
        "decoder_speed: tier {}, precision {:?}, {} threads, {} repeats, {} build, load {}",
        options.tier.name(),
        options.precision,
        options.threads,
        settings.repeat,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        load_average()
    );
    let model = load(&settings.model, options)?;
    let samples = read_wav(&settings.clip)?;
    let cancel = Cancel::new();
    let mut recognition = 0.0;
    for (start, window) in windows(&samples) {
        let features = model
            .features(&window, &mut NoProbe)
            .map_err(|error| format!("front end: {error}"))?;
        let encoded = model
            .encode(&features, &cancel, &mut NoProbe)
            .map_err(|error| format!("encoder: {error}"))?;
        let mut tokens = 0;
        let mut plain = Vec::new();
        let mut parts: [Vec<f64>; 5] = Default::default();
        let (mut steps, mut decisions) = (0, 0);
        for _ in 0..settings.repeat {
            let began = Instant::now();
            tokens = model
                .decode(&encoded, None, &cancel, &mut NoProbe)
                .map_err(|error| format!("decoder: {error}"))?
                .len();
            plain.push(began.elapsed().as_secs_f64());
            let mut timing = Timing::start();
            model
                .decode(&encoded, None, &cancel, &mut timing)
                .map_err(|error| format!("decoder: {error}"))?;
            for part in [Part::Projection, Part::Steps, Part::Decisions] {
                parts[part as usize].push(timing.get(part));
            }
            (steps, decisions) = (timing.steps, timing.decisions);
        }
        println!(
            "\nwindow at {:6.2} s, {:5.2} s long: T = {}, {tokens} tokens, {steps} steps, {decisions} decisions",
            start as f64 / SAMPLE_RATE,
            window.len() as f64 / SAMPLE_RATE,
            encoded.frames()
        );
        println!("  decoder, no probe        {}", spread(&plain));
        println!(
            "    projection             {}",
            spread(&parts[Part::Projection as usize])
        );
        let per = |values: &[f64], count: usize| -> Vec<f64> {
            values.iter().map(|v| v / count.max(1) as f64).collect()
        };
        println!(
            "    steps                  {}   per step {}",
            spread(&parts[Part::Steps as usize]),
            spread(&per(&parts[Part::Steps as usize], steps))
        );
        println!(
            "    decisions              {}   per decision {}",
            spread(&parts[Part::Decisions as usize]),
            spread(&per(&parts[Part::Decisions as usize], decisions))
        );

        let mut whole = Vec::new();
        let mut stages: [Vec<f64>; 3] = Default::default();
        for _ in 0..settings.repeat {
            let began = Instant::now();
            model
                .recognise(&window, start, None, &cancel, &mut NoProbe)
                .map_err(|error| format!("recognise: {error}"))?;
            whole.push(began.elapsed().as_secs_f64());
            let mut timing = Timing::start();
            let began = timing.last;
            model
                .recognise(&window, start, None, &cancel, &mut timing)
                .map_err(|error| format!("recognise: {error}"))?;
            let total = began.elapsed().as_secs_f64();
            let front = timing.get(Part::FrontEnd);
            let encoder = timing.get(Part::Encoder);
            stages[0].push(front);
            stages[1].push(encoder);
            stages[2].push(total - front - encoder);
        }
        println!("  chunk, no probe          {}", spread(&whole));
        println!("    front end              {}", spread(&stages[0]));
        println!("    encoder                {}", spread(&stages[1]));
        println!("    decoder and words      {}", spread(&stages[2]));
        let mut sorted = whole.clone();
        sorted.sort_by(f64::total_cmp);
        recognition += sorted[sorted.len() / 2];
    }
    let audio = samples.len() as f64 / SAMPLE_RATE;
    println!(
        "\nclip: {audio:.2} s, windows recognised one after another (medians) {recognition:.3} s, \
         real-time factor {:.4}",
        recognition / audio
    );
    drop(model);
    if settings.engine > 0 {
        dictate(settings, &samples, audio)?;
    }
    Ok(())
}

/// Dictates the whole clip through an [`Engine`] `settings.engine` times, appending it in 0.1 s pieces at once
/// (faster than real time), and times each from the first piece to the text.
fn dictate(settings: &Settings, samples: &[f32], audio: f64) -> Result<(), String> {
    let (dir, options) = (settings.model.clone(), settings.options);
    let (ready_tx, ready_rx) = mpsc::channel();
    let engine = Engine::start(
        move || {
            load(&dir, options)
                .map(|model| Box::new(model) as Box<dyn Recognise>)
                .map_err(|_| sorello_engine::PrepareFailure::LoadFailed)
        },
        move |readiness| {
            let _ = ready_tx.send(readiness);
        },
        || {},
    )
    .map_err(|error| format!("the engine does not start: {error}"))?;
    engine.prepare();
    loop {
        match ready_rx.recv() {
            Ok(Readiness::Ready) => break,
            Ok(Readiness::Preparing) => {}
            Ok(Readiness::Failed(failure)) => return Err(format!("preparation: {failure:?}")),
            Err(_) => return Err("the engine stopped".to_owned()),
        }
    }
    let mut times = Vec::new();
    for _ in 0..settings.engine {
        let (tx, rx) = mpsc::channel();
        let mut stream = engine.open(DictionarySnapshot::empty(), move |text| {
            let _ = tx.send(text);
        });
        let began = Instant::now();
        for piece in samples.chunks(1600) {
            stream.append(piece);
        }
        stream.finish();
        let text = rx
            .recv()
            .map_err(|_| "no reply".to_owned())?
            .map_err(|error| format!("dictation: {error:?}"))?;
        let elapsed = began.elapsed();
        times.push(elapsed.as_secs_f64());
        drop(stream);
        if text.is_empty() {
            return Err("the dictation heard nothing".to_owned());
        }
    }
    let mut sorted = times.clone();
    sorted.sort_by(f64::total_cmp);
    println!(
        "dictation through Engine, from the first piece to the text: {}; real-time factor {:.4} fastest, {:.4} median",
        spread(&times),
        sorted[0] / audio,
        sorted[sorted.len() / 2] / audio
    );
    Ok(())
}
