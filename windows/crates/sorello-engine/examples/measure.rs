//! How fast the engine recognises, and where the time goes. A developer program: never run by the tests.
//!
//! ```sh
//! SORELLO_MODEL_DIR=<compat directory> cargo run -p sorello-engine --release --example measure -- \
//!     [--tier scalar|neon] [--precision i8x1|i8x2] [--threads N] [--repeat N] <clip.wav | golden directory>...
//! ```
//!
//! Each clip is cut into the dictation path's 15 s windows (`sorello_chunk::Transcription::recording()`), and each
//! window is recognised with [`Model::recognise`] `--repeat` times without a probe (what dictation does) and once
//! more with a probe that timestamps every point, which attributes the time between two points to the later one.
//! It prints, per clip, the windows' times and the real-time factor (recognition time over the clip's duration),
//! and the time per stage: the front end, the subsampling, each layer's 1-bit projections, attention and the rest,
//! and the decoder. A golden directory stands for every WAV in its `audio/` directory.
#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, process};

use sorello_chunk::{HeardWord, Transcription};
use sorello_engine::{
    Cancel, LayerStep, Model, ModelOptions, NoProbe, Point, Precision, Probe, Tier, Value,
};

/// The audio's sample rate.
const SAMPLE_RATE: f64 = 16_000.0;

/// The conformer layers.
const LAYERS: usize = 24;

/// What the command line asked for.
struct Settings {
    options: ModelOptions,
    repeat: usize,
    model: PathBuf,
    clips: Vec<PathBuf>,
}

fn main() {
    let settings = match settings(env::args().skip(1).collect()) {
        Ok(settings) => settings,
        Err(problem) => {
            eprintln!("measure: {problem}");
            eprintln!(
                "usage: measure [--tier scalar|neon] [--precision i8x1|i8x2] [--threads N] [--repeat N] \
                 [--model DIR] <clip.wav | golden directory>..."
            );
            process::exit(2);
        }
    };
    if let Err(problem) = run(&settings) {
        eprintln!("measure: {problem}");
        process::exit(1);
    }
}

/// Reads the command line. The model is `--model` or `SORELLO_MODEL_DIR`.
fn settings(arguments: Vec<String>) -> Result<Settings, String> {
    let mut tier = Tier::best();
    let mut precision = Precision::I8x1;
    let mut threads = 6;
    let mut repeat = 3;
    let mut model = env::var_os("SORELLO_MODEL_DIR").map(PathBuf::from);
    let mut clips = Vec::new();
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
            "--model" => model = Some(PathBuf::from(value()?)),
            _ if argument.starts_with("--") => return Err(format!("no option {argument}")),
            _ => clips.extend(wavs(Path::new(&argument))?),
        }
    }
    let threads = NonZeroUsize::new(threads).ok_or("--threads must be at least 1")?;
    if clips.is_empty() {
        return Err("no clips given".to_owned());
    }
    Ok(Settings {
        options: ModelOptions {
            tier,
            precision,
            threads,
        },
        repeat: repeat.max(1),
        model: model.ok_or("no model: give --model or set SORELLO_MODEL_DIR")?,
        clips,
    })
}

/// The WAV files `path` names: itself, or every `.wav` in a golden directory's `audio/`, sorted.
fn wavs(path: &Path) -> Result<Vec<PathBuf>, String> {
    if !path.is_dir() {
        return Ok(vec![path.to_path_buf()]);
    }
    let audio = path.join("audio");
    let mut found: Vec<PathBuf> = fs::read_dir(&audio)
        .map_err(|error| format!("cannot list {}: {error}", audio.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "wav"))
        .collect();
    found.sort();
    Ok(found)
}

/// The export in `dir`, verified against the app's bundled pin. The engine reads it directly (`ExportSource` is
/// implemented for `sorello_model::Export`).
fn open(dir: &Path) -> Result<sorello_model::Export, String> {
    sorello_model::Export::open(dir, &sorello_model::Pin::bundled())
        .map_err(|error| format!("the model does not open: {error:?}"))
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
            if size < 16 {
                return Err(bad("the format chunk is short"));
            }
            let tag = half(body);
            if !(tag == 3 || tag == 0xfffe)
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
    let mut keep = |chunk: &sorello_chunk::Chunk| -> Result<Vec<HeardWord>, Infallible> {
        windows.push((chunk.start(), chunk.samples().to_vec()));
        Ok(Vec::new())
    };
    let Ok(transcription) = Transcription::recording().append(samples, &mut keep);
    let Ok(_) = transcription.finish(&mut keep);
    windows
}

/// Where time is spent. The time between two points belongs to the later one's stage.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    FrontEnd,
    Subsampling,
    /// A part of layer `.0`.
    Layer(usize, Part),
    /// The encoder output's finiteness check.
    EncoderTail,
    /// A part of the decoder.
    Decoder(DecoderPart),
}

/// A part of the decoder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DecoderPart {
    /// The encoder-side joint projection of every frame.
    Projection,
    /// The prediction network's steps (two LSTM layers and the prediction-side projection).
    Steps,
    /// The decisions: the joint, its logits, the choice (and the bias).
    Decisions,
    /// From the last decoder point to the end of the call: the words.
    Words,
}

const DECODER_PARTS: [DecoderPart; 4] = [
    DecoderPart::Projection,
    DecoderPart::Steps,
    DecoderPart::Decisions,
    DecoderPart::Words,
];

/// A part of a conformer layer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    /// The eleven 1-bit projections, each with its activations' quantisation, and their residuals.
    Projections,
    /// Scores, softmax and the weighted sum of values (up to `att.out`, before `linear_out`).
    Attention,
    /// The gated linear unit and the depthwise time convolution with SiLU.
    Convolution,
    /// The five layer norms.
    Norms,
    /// SiLU of the feed-forward modules and their residuals.
    Elementwise,
}

const PARTS: [Part; 5] = [
    Part::Projections,
    Part::Attention,
    Part::Convolution,
    Part::Norms,
    Part::Elementwise,
];

/// The stage whose work ends at `point`.
fn stage(point: Point) -> Stage {
    use LayerStep::*;
    match point {
        Point::Power
        | Point::Mel
        | Point::LogMel
        | Point::NormMean
        | Point::NormInvStd
        | Point::Features => Stage::FrontEnd,
        Point::SubConv2
        | Point::SubConv3
        | Point::SubConv5
        | Point::SubConv6
        | Point::SubOut
        | Point::PositionEmbedding => Stage::Subsampling,
        Point::Layer { layer, step } => Stage::Layer(
            layer,
            match step {
                Ff1LnQ0 | Ff1LnQ1 | Ff1LnScale | Ff1H | Ff1Y | AttQ | AttK | AttV | AttP
                | AfterAtt | ConvPw1 | AfterConv | Ff2H | Ff2Y => Part::Projections,
                AttOut => Part::Attention,
                ConvGlu | ConvDwSilu => Part::Convolution,
                Ff1Ln | AttLn | ConvLn | Ff2Ln | Out => Part::Norms,
                Ff1HSilu | Ff2HSilu | AfterFf1 | AfterFf2 => Part::Elementwise,
            },
        ),
        Point::EncoderOut => Stage::EncoderTail,
        Point::Projection => Stage::Decoder(DecoderPart::Projection),
        Point::Prediction { .. } => Stage::Decoder(DecoderPart::Steps),
        Point::Decision { .. } => Stage::Decoder(DecoderPart::Decisions),
    }
}

/// Seconds per stage, summed over recognitions.
#[derive(Default, Clone)]
struct Times {
    front_end: f64,
    subsampling: f64,
    layers: [[f64; PARTS.len()]; LAYERS],
    encoder_tail: f64,
    decoder: [f64; DECODER_PARTS.len()],
}

impl Times {
    fn add(&mut self, stage: Stage, seconds: f64) {
        match stage {
            Stage::FrontEnd => self.front_end += seconds,
            Stage::Subsampling => self.subsampling += seconds,
            Stage::Layer(layer, part) => {
                let at = PARTS.iter().position(|&p| p == part).unwrap_or(0);
                if let Some(layer) = self.layers.get_mut(layer) {
                    layer[at] += seconds;
                }
            }
            Stage::EncoderTail => self.encoder_tail += seconds,
            Stage::Decoder(part) => {
                let at = DECODER_PARTS.iter().position(|&p| p == part).unwrap_or(0);
                self.decoder[at] += seconds;
            }
        }
    }

    fn part(&self, part: Part) -> f64 {
        let at = PARTS.iter().position(|&p| p == part).unwrap_or(0);
        self.layers.iter().map(|layer| layer[at]).sum()
    }

    fn encoder_layers(&self) -> f64 {
        self.layers.iter().flatten().sum()
    }

    fn total(&self) -> f64 {
        self.front_end
            + self.subsampling
            + self.encoder_layers()
            + self.encoder_tail
            + self.decoder.iter().sum::<f64>()
    }
}

/// A probe that timestamps every point and adds the time since the one before to the point's stage.
struct Timing {
    last: Instant,
    times: Times,
}

impl Probe for Timing {
    fn record(&mut self, point: Point, _value: Value<'_>) {
        let now = Instant::now();
        self.times
            .add(stage(point), (now - self.last).as_secs_f64());
        self.last = now;
    }
}

fn median(mut values: Vec<Duration>) -> Duration {
    values.sort();
    values[values.len() / 2]
}

fn run(settings: &Settings) -> Result<(), String> {
    let ModelOptions {
        tier,
        precision,
        threads,
    } = settings.options;
    println!(
        "measure: tier {}, precision {precision:?}, {threads} threads, {} repeats, {} build",
        tier.name(),
        settings.repeat,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    let started = Instant::now();
    let export = open(&settings.model)?;
    let opened = started.elapsed();
    let model = Model::load(&export, settings.options)
        .map_err(|error| format!("the model does not load: {error}"))?;
    drop(export);
    println!(
        "model: opened and verified in {:.2} s, loaded in {:.2} s",
        opened.as_secs_f64(),
        (started.elapsed() - opened).as_secs_f64()
    );
    let mut all = Times::default();
    let (mut all_seconds, mut all_audio) = (0.0, 0.0);
    for path in &settings.clips {
        let samples = read_wav(path)?;
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let audio = samples.len() as f64 / SAMPLE_RATE;
        println!("\n{name}: {audio:.2} s of audio");
        let mut clip = Times::default();
        let mut clip_seconds = 0.0;
        for (start, window) in windows(&samples) {
            let cancel = Cancel::new();
            let mut runs = Vec::new();
            for _ in 0..settings.repeat {
                let began = Instant::now();
                model
                    .recognise(&window, start, None, &cancel, &mut NoProbe)
                    .map_err(|error| format!("{name} at {start}: {error}"))?;
                runs.push(began.elapsed());
            }
            let wall = median(runs.clone()).as_secs_f64();
            let mut timing = Timing {
                last: Instant::now(),
                times: Times::default(),
            };
            let began = timing.last;
            let words = model
                .recognise(&window, start, None, &cancel, &mut timing)
                .map_err(|error| format!("{name} at {start}: {error}"))?;
            let end = Instant::now();
            timing.times.add(
                Stage::Decoder(DecoderPart::Words),
                (end - timing.last).as_secs_f64(),
            );
            let probed = (end - began).as_secs_f64();
            println!(
                "  window at {:6.2} s, {:5.2} s long: {wall:.3} s (median of {}; fastest {:.3} s; with the timing \
                 probe {probed:.3} s), {} words",
                start as f64 / SAMPLE_RATE,
                window.len() as f64 / SAMPLE_RATE,
                settings.repeat,
                runs.iter().min().map_or(0.0, Duration::as_secs_f64),
                words.len(),
            );
            clip_seconds += wall;
            add_all(&mut clip, &timing.times);
        }
        println!(
            "  recognition {clip_seconds:.3} s, real-time factor {:.4}",
            clip_seconds / audio
        );
        print_stages(&clip);
        all_seconds += clip_seconds;
        all_audio += audio;
        add_all(&mut all, &clip);
    }
    if settings.clips.len() > 1 {
        println!(
            "\nall clips: {all_audio:.2} s of audio, recognition {all_seconds:.3} s, real-time factor {:.4}",
            all_seconds / all_audio
        );
        print_stages(&all);
    }
    Ok(())
}

fn add_all(into: &mut Times, from: &Times) {
    into.front_end += from.front_end;
    into.subsampling += from.subsampling;
    for (a, b) in into.layers.iter_mut().zip(&from.layers) {
        for (x, y) in a.iter_mut().zip(b) {
            *x += y;
        }
    }
    into.encoder_tail += from.encoder_tail;
    for (x, y) in into.decoder.iter_mut().zip(&from.decoder) {
        *x += y;
    }
}

/// Prints the stages of `times` (the probed runs), with each one's share of their total.
fn print_stages(times: &Times) {
    let total = times.total();
    let line = |what: &str, seconds: f64| {
        println!(
            "    {what:<32} {seconds:8.3} s {:6.1} %",
            100.0 * seconds / total.max(f64::MIN_POSITIVE)
        )
    };
    println!("  per stage, from the timing probe's runs:");
    line("front end", times.front_end);
    line("subsampling and positions", times.subsampling);
    line("24 layers", times.encoder_layers());
    for part in PARTS {
        line(&format!("  {part:?}"), times.part(part));
    }
    line("encoder output check", times.encoder_tail);
    line("decoder and words", times.decoder.iter().sum());
    for (part, seconds) in DECODER_PARTS.iter().zip(times.decoder) {
        line(&format!("  {part:?}"), seconds);
    }
    line("total", total);
    println!("    per layer (ms): projections / attention / convolution / norms / element-wise");
    for (index, layer) in times.layers.iter().enumerate() {
        let ms: Vec<String> = layer.iter().map(|s| format!("{:7.2}", s * 1e3)).collect();
        println!("      layer {index:2}: {}", ms.join(" "));
    }
}
