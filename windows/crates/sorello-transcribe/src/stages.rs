//! `--stages`: each 15 s window of the dictation path recognised once more, with a probe that timestamps every
//! point the engine reports, so the time between two points is the later point's stage. Times only, never values.

use std::convert::Infallible;
use std::fmt;
use std::time::{Duration, Instant};

use sorello_chunk::{Chunk, HeardWord, SAMPLE_RATE, Transcription};
use sorello_dictionary::BiasGraph;
use sorello_engine::{Cancel, Model, Point, Probe, RecogniseError, Value};

/// The stages a window's time is divided into.
#[derive(Clone, Copy)]
enum Stage {
    /// Samples to features (part 1).
    FrontEnd,
    /// The convolutional subsampling and the position table.
    Subsampling,
    /// The 24 conformer layers and the output check.
    Encoder,
    /// The joint projection, the prediction network, the greedy decisions and the words.
    Decoder,
}

/// The stage whose work ends at `point`.
fn stage(point: Point) -> Stage {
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
        Point::Layer { .. } | Point::EncoderOut => Stage::Encoder,
        Point::Projection | Point::Prediction { .. } | Point::Decision { .. } => Stage::Decoder,
    }
}

/// One window's times.
pub(crate) struct WindowTimes {
    /// The window's first sample in the recording.
    start: usize,
    /// Its samples.
    len: usize,
    /// Time per stage, in [`Stage`] order; `None` when the model did not run (a window of digital silence).
    stages: Option<[Duration; 4]>,
    /// The whole recognition.
    total: Duration,
}

impl fmt::Display for WindowTimes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = |samples: usize| samples as f64 / SAMPLE_RATE as f64;
        let ms = |time: Duration| time.as_secs_f64() * 1e3;
        write!(
            f,
            "window at {:.2} s, {:.2} s long: ",
            seconds(self.start),
            seconds(self.len)
        )?;
        match self.stages {
            None => write!(
                f,
                "digital silence, the model did not run ({:.1} ms)",
                ms(self.total)
            ),
            Some([front, sub, encoder, decoder]) => write!(
                f,
                "front end {:.1} ms, subsampling {:.1} ms, encoder {:.1} ms, decoder {:.1} ms, total {:.1} ms",
                ms(front),
                ms(sub),
                ms(encoder),
                ms(decoder),
                ms(self.total)
            ),
        }
    }
}

/// A probe that adds the time since the last point to the stage of each point.
struct Timing {
    last: Instant,
    latest: Option<Stage>,
    stages: [Duration; 4],
}

impl Probe for Timing {
    fn record(&mut self, point: Point, _value: Value<'_>) {
        let now = Instant::now();
        let stage = stage(point);
        self.stages[stage as usize] += now - self.last;
        self.last = now;
        self.latest = Some(stage);
    }
}

/// Times every window of `samples` that the dictation path cuts, recognised as dictation recognises it (biased by
/// `graph` when given one).
pub(crate) fn time_windows(
    model: &Model,
    samples: &[f32],
    graph: Option<&BiasGraph>,
) -> Result<Vec<WindowTimes>, RecogniseError> {
    let mut times = Vec::new();
    for (start, window) in windows(samples) {
        let began = Instant::now();
        let mut timing = Timing {
            last: began,
            latest: None,
            stages: [Duration::ZERO; 4],
        };
        model.recognise(&window, start, graph, &Cancel::new(), &mut timing)?;
        let end = Instant::now();
        // After the last point come the words, which belong to the decoder's stage.
        if let Some(latest) = timing.latest {
            timing.stages[latest as usize] += end - timing.last;
        }
        times.push(WindowTimes {
            start,
            len: window.len(),
            stages: timing.latest.map(|_| timing.stages),
            total: end - began,
        });
    }
    Ok(times)
}

/// The windows the dictation path cuts from `samples`, each with its first sample's position. The cut depends on
/// the audio alone, so a recogniser that hears nothing finds the windows a dictation would recognise.
fn windows(samples: &[f32]) -> Vec<(usize, Vec<f32>)> {
    let mut windows = Vec::new();
    let mut keep = |chunk: &Chunk| -> Result<Vec<HeardWord>, Infallible> {
        windows.push((chunk.start(), chunk.samples().to_vec()));
        Ok(Vec::new())
    };
    let Ok(transcription) = Transcription::recording().append(samples, &mut keep);
    let Ok(_) = transcription.finish(&mut keep);
    windows
}
