//! The model as functions: loading it, and running its stages on one chunk.

use std::fmt;
use std::num::NonZeroUsize;
use std::sync::Arc;

use sorello_chunk::{Chunk, HeardWord, Token};
use sorello_dictionary::{BiasGraph, Tokenizer};
use sorello_kernels::binary::Precision;
use sorello_kernels::{ShapeError, Tier};

use crate::cancel::Cancel;
use crate::dims::{D_MODEL, MELS};
use crate::encoder::PositionTable;
use crate::error::{Failure, LoadError, RecogniseError};
use crate::frontend::DftBasis;
use crate::pool::Pool;
use crate::probe::{NoProbe, Probe};
use crate::weights::{ExportSource, Weights};
use crate::{decoder, encoder, frontend, weights};

/// The most samples one recognition takes: 15 s (ruling E5). The chunker never gives more.
pub const MAX_CHUNK_SAMPLES: usize = 240_000;

// Every chunk the dictation path cuts must be one the model takes, or every long dictation would fail.
const _: () = assert!(sorello_chunk::CHUNK_SAMPLES <= MAX_CHUNK_SAMPLES);

/// How a [`Model`] computes. Each is a value the caller chooses; none changes a result except `precision`, which
/// selects one of the two roundings the reference engine computes (ruling E13). [`ModelOptions::recommended`] is what
/// the app chooses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ModelOptions {
    /// The instruction-set tier. Every tier gives the same bits; [`Tier::best`] is the fastest this CPU runs.
    pub tier: Tier,
    /// How activations are quantised for the 1-bit projections.
    pub precision: Precision,
    /// How many threads one recognition uses, the calling thread included. The result is the same for any count;
    /// the machine's performance cores is a good choice. It bounds a recognition only: loading the model may use
    /// every core (ruling E28).
    pub threads: NonZeroUsize,
}

impl ModelOptions {
    /// The options the app computes with (ruling A27): the fastest tier this CPU runs ([`Tier::best`]), the
    /// rounding Kea-B 0.1 was trained with ([`Precision::I8x1`], ruling E13, provisional), and one thread per core
    /// up to eight, as `std::thread::available_parallelism` counts them (one when it cannot say). It lives here
    /// rather than in the app so that the developer tool that runs first on Windows computes as the app does
    /// without depending on it.
    pub fn recommended() -> ModelOptions {
        let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        ModelOptions {
            tier: Tier::best(),
            precision: Precision::I8x1,
            threads: NonZeroUsize::new(cores.min(8)).unwrap_or(NonZeroUsize::MIN),
        }
    }
}

/// What one stage needs to compute: the tier and precision, and the threads to divide work among.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Compute<'a> {
    /// The tier every kernel call is given.
    pub(crate) tier: Tier,
    /// The activation precision of every 1-bit projection.
    pub(crate) precision: Precision,
    /// Divides each step's output among threads.
    pub(crate) pool: &'a Pool,
}

/// The encoder's input: `frames` normalised log-mel frames of 128 bands, frame-major, every value finite (part 1,
/// 6.2; ruling E25).
#[derive(Clone, PartialEq)]
pub struct Features {
    frames: usize,
    data: Vec<f32>,
}

impl Features {
    /// The bands per frame.
    pub const WIDTH: usize = MELS;

    /// Features from frame-major values: at least one frame of exactly [`Features::WIDTH`], every value finite.
    pub fn new(data: Vec<f32>) -> Result<Features, ShapeError> {
        if data.is_empty()
            || !data.len().is_multiple_of(Features::WIDTH)
            || !data.iter().all(|value| value.is_finite())
        {
            return Err(ShapeError {
                what: "features are one or more frames of 128 finite bands",
            });
        }
        Ok(Features {
            frames: data.len() / Features::WIDTH,
            data,
        })
    }

    /// The number of frames, `F`.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The values, frame-major: band `b` of frame `t` at `t * 128 + b`.
    pub fn as_slice(&self) -> &[f32] {
        &self.data
    }
}

impl fmt::Debug for Features {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Features")
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

/// The encoder's output: `frames` frames of 1024 values, one per 80 ms, frame-major, every value finite (part 2,
/// 1.2; part 3, 1).
#[derive(Clone, PartialEq)]
pub struct EncoderOutput {
    frames: usize,
    data: Vec<f32>,
}

impl EncoderOutput {
    /// The values per frame.
    pub const WIDTH: usize = D_MODEL;

    /// An encoder output from frame-major values, for decoding frames made elsewhere (the decoder-only tests): at
    /// least one frame of exactly [`EncoderOutput::WIDTH`], every value finite.
    pub fn new(data: Vec<f32>) -> Result<EncoderOutput, ShapeError> {
        if data.is_empty()
            || !data.len().is_multiple_of(EncoderOutput::WIDTH)
            || !data.iter().all(|value| value.is_finite())
        {
            return Err(ShapeError {
                what: "an encoder output is one or more frames of 1024 finite values",
            });
        }
        Ok(EncoderOutput {
            frames: data.len() / EncoderOutput::WIDTH,
            data,
        })
    }

    /// The number of frames, `T`.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The values, frame-major: value `c` of frame `t` at `t * 1024 + c`.
    pub fn as_slice(&self) -> &[f32] {
        &self.data
    }
}

impl fmt::Debug for EncoderOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncoderOutput")
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

/// Kea-B 0.1, loaded: everything needed to turn samples into words, computed exactly as the reference engine computes
/// it.
///
/// A model is immutable once loaded, so its methods take `&self`; one recognition runs at a time per caller, using
/// up to [`ModelOptions::threads`] threads.
pub struct Model {
    options: ModelOptions,
    pool: Pool,
    weights: Weights,
    basis: DftBasis,
    positions: PositionTable,
    tokenizer: Arc<Tokenizer>,
}

impl Model {
    /// Loads the model from a verified export: checks its configuration and vocabulary, reads and checks every
    /// tensor, and builds the load-time tables (the DFT basis, the position table, the decoder's bias tables).
    pub fn load(source: &dyn ExportSource, options: ModelOptions) -> Result<Model, LoadError> {
        let weights = weights::load(source)?;
        let tokenizer =
            Tokenizer::from_pieces(&weights.vocabulary).map_err(|_| LoadError::Vocabulary)?;
        Ok(Model {
            options,
            pool: Pool::new(options.threads),
            weights,
            basis: DftBasis::new(),
            positions: PositionTable::new(),
            tokenizer: Arc::new(tokenizer),
        })
    }

    /// The options it was loaded with.
    pub fn options(&self) -> ModelOptions {
        self.options
    }

    /// The 1024 vocabulary pieces, in id order.
    pub fn vocabulary(&self) -> &[String] {
        &self.weights.vocabulary
    }

    /// The vocabulary as a tokenizer, for the dictionary: the composition gives it to the dictionary store once the
    /// engine is ready.
    pub fn tokenizer(&self) -> &Arc<Tokenizer> {
        &self.tokenizer
    }

    /// The front end (part 1, 4): `floor(n / 160)` frames of normalised log-mel features from `n` samples, which
    /// must be at least 160, at most [`MAX_CHUNK_SAMPLES`] and all finite. Samples so large that the features are
    /// not finite fail with [`Failure::NonFiniteAudio`] too (ruling E25), so every [`Features`] it returns is finite.
    /// Records `Power` to `Features` once they are all computed; a refusal records nothing.
    pub fn features(&self, samples: &[f32], probe: &mut dyn Probe) -> Result<Features, Failure> {
        frontend::features(
            self.compute(),
            &self.weights.front,
            &self.basis,
            samples,
            probe,
        )
    }

    /// The encoder (part 2): `ceil(F / 8)` frames from `F` feature frames. Checks the cancellation flag before the
    /// subsampling and after each layer, and fails if any output value is not finite. Records `SubConv2` to
    /// `EncoderOut`.
    pub fn encode(
        &self,
        features: &Features,
        cancel: &Cancel,
        probe: &mut dyn Probe,
    ) -> Result<EncoderOutput, RecogniseError> {
        encoder::encode(
            self.compute(),
            &self.weights.encoder,
            &self.positions,
            features,
            cancel,
            probe,
        )
    }

    /// The decoder (part 3): the encoder-side projection, then the greedy TDT loop, biased by `graph` when given
    /// one, giving the non-blank tokens with the frames they were emitted at. Checks the cancellation flag before
    /// every decision. Records `Projection`, `Prediction` and `Decision` values.
    pub fn decode(
        &self,
        encoded: &EncoderOutput,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
        probe: &mut dyn Probe,
    ) -> Result<Vec<Token>, RecogniseError> {
        decoder::decode(
            self.compute(),
            &self.weights.decoder,
            encoded,
            graph,
            cancel,
            probe,
        )
    }

    /// One chunk, from samples to words (part 1, 6): non-finite samples fail; all-zero samples give no words
    /// without running the model; fewer than 480 samples are padded with zeros to 480; more than
    /// [`MAX_CHUNK_SAMPLES`] fail. Then [`Model::features`], [`Model::encode`] and [`Model::decode`], and
    /// `sorello_chunk::words` with `start` as the chunk's first position. Checks the cancellation flag first.
    pub fn recognise(
        &self,
        samples: &[f32],
        start: usize,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
        probe: &mut dyn Probe,
    ) -> Result<Vec<HeardWord>, RecogniseError> {
        /// The shortest input the front end is given: three frames, so the deviation is defined (part 1, 6.1).
        const MIN_SAMPLES: usize = 480;
        cancel.check()?;
        if !samples.iter().all(|sample| sample.is_finite()) {
            return Err(Failure::NonFiniteAudio.into());
        }
        // `-0.0 == 0.0`, so a chunk of negative zeros is silence too; an empty chunk is silence as well.
        if samples.iter().all(|&sample| sample == 0.0) {
            return Ok(Vec::new());
        }
        if samples.len() > MAX_CHUNK_SAMPLES {
            return Err(Failure::AudioTooLong.into());
        }
        // Below 480 samples the front end would have fewer than three frames and no deviation to normalise by
        // (part 1, 6.1 step 3). Longer chunks go in at their own length, never padded to 15 s (ruling E2).
        let padded;
        let samples = if samples.len() < MIN_SAMPLES {
            let mut copy = samples.to_vec();
            copy.resize(MIN_SAMPLES, 0.0);
            padded = copy;
            &padded[..]
        } else {
            samples
        };
        let features = self.features(samples, probe)?;
        let encoded = self.encode(&features, cancel, probe)?;
        let tokens = self.decode(&encoded, graph, cancel, probe)?;
        sorello_chunk::words(&tokens, self.vocabulary(), start)
            .map_err(|error| Failure::Words(error).into())
    }

    /// What every stage is given.
    fn compute(&self) -> Compute<'_> {
        Compute {
            tier: self.options.tier,
            precision: self.options.precision,
            pool: &self.pool,
        }
    }
}

impl fmt::Debug for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Model")
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

/// Recognises one chunk at a time for an [`Engine`](crate::Engine): what the engine's model thread holds once
/// preparation has succeeded. [`Model`] is the implementation; the engine's tests bring fakes, so the threading and
/// preparation rules are tested without the model.
pub trait Recognise {
    /// The words heard in `chunk`, biased by `graph` when given one: [`Model::recognise`] with no probe.
    fn chunk_words(
        &self,
        chunk: &Chunk,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
    ) -> Result<Vec<HeardWord>, RecogniseError>;

    /// The vocabulary as a tokenizer, which the dictionary's bias graphs and the casing table are built with.
    fn tokenizer(&self) -> &Arc<Tokenizer>;
}

impl Recognise for Model {
    fn chunk_words(
        &self,
        chunk: &Chunk,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
    ) -> Result<Vec<HeardWord>, RecogniseError> {
        self.recognise(chunk.samples(), chunk.start(), graph, cancel, &mut NoProbe)
    }

    fn tokenizer(&self) -> &Arc<Tokenizer> {
        &self.tokenizer
    }
}

/// The decoder's load-time tables, checked whole. The golden data steps only 316 of the 1025 tokens, so the other
/// rows of `table0` are proven here, against an exact integer computation, as part 3, 2.2 states them: every value
/// is the correctly rounded `f32` of the exact sum `Σ W_ih0[r][i] · embed[tok][i] + b_ih0[r] + b_hh0[r]`. Needs the
/// pinned export (`SORELLO_MODEL_DIR`); skipped loudly without it, failed with `SORELLO_REQUIRE_GOLDEN`.
#[cfg(test)]
mod tests {
    use std::io::Write;

    use sorello_kernels::math::widen_f16;

    use super::*;
    use crate::dims::{GATES, HIDDEN, TOKEN_ROWS};
    use crate::weights::{Dtype, names};

    /// The tensor `name`'s values, from F16 or F32 bytes.
    fn values(source: &dyn ExportSource, name: &str) -> Vec<f32> {
        let tensor = source
            .tensor(name)
            .unwrap_or_else(|| panic!("the export has no {name}"));
        match tensor.dtype {
            Dtype::F16 => tensor
                .bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|bytes| widen_f16(u16::from_le_bytes(*bytes)))
                .collect(),
            Dtype::F32 => tensor
                .bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| f32::from_le_bytes(*bytes))
                .collect(),
            other => panic!("{name} is {other:?}"),
        }
    }

    /// `value * 2^24` as an integer. Every `f16` is a whole multiple of `2^-24` below `2^16`, so this is exact for
    /// the pinned export's decoder, whose tensors are all F16 (part 3, 1); anything else fails the test.
    fn fixed(value: f32) -> i64 {
        let scaled = f64::from(value) * 16_777_216.0;
        assert!(
            scaled.fract() == 0.0 && scaled.abs() < 2f64.powi(40),
            "{value:e} is not a half-precision value"
        );
        scaled as i64
    }

    #[test]
    fn every_row_of_the_decoders_tables_is_the_exactly_rounded_sum() {
        let Some(dir) = std::env::var_os("SORELLO_MODEL_DIR") else {
            assert!(
                std::env::var_os("SORELLO_REQUIRE_GOLDEN").is_none(),
                "SORELLO_REQUIRE_GOLDEN is set but SORELLO_MODEL_DIR is not"
            );
            let _ = writeln!(
                std::io::stderr(),
                "\n*** SKIPPED every_row_of_the_decoders_tables_is_the_exactly_rounded_sum: \
                 SORELLO_MODEL_DIR is not set ***\n"
            );
            return;
        };
        let export =
            sorello_model::Export::open(std::path::Path::new(&dir), &sorello_model::Pin::bundled())
                .unwrap_or_else(|error| panic!("the export does not open: {error:?}"));
        let model = Model::load(
            &export,
            ModelOptions {
                tier: Tier::SCALAR,
                precision: Precision::I8x1,
                threads: NonZeroUsize::MIN,
            },
        )
        .unwrap_or_else(|error| panic!("the export does not load: {error}"));
        let fixed_all =
            |name: &str| -> Vec<i64> { values(&export, name).into_iter().map(fixed).collect() };
        let embed = fixed_all(names::EMBED);
        let weight = fixed_all(&names::lstm("weight_ih", 0));
        let b_ih0 = fixed_all(&names::lstm("bias_ih", 0));
        let b_hh0 = fixed_all(&names::lstm("bias_hh", 0));
        // Each product of two counts below 2^31 fits an `i64`; only the sum needs `i128`.
        assert!(
            embed
                .iter()
                .chain(&weight)
                .all(|value| value.abs() < 1 << 31),
            "a weight or embedding is too large for the products to fit an i64"
        );
        let table0 = &model.weights.decoder.table0;
        assert_eq!(table0.len(), TOKEN_ROWS * GATES);
        // Each value is an integer count of `2^-48`: products of two counts of `2^-24`, and the biases scaled up.
        // `i128 as f32` rounds to nearest even, and scaling by a power of two is then exact, since a nonzero
        // count is at least 1, far above `f32`'s subnormals once scaled.
        let scale = 2f32.powi(-48);
        let mismatches: usize = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|worker| {
                    let (embed, weight, b_ih0, b_hh0) = (&embed, &weight, &b_ih0, &b_hh0);
                    scope.spawn(move || {
                        let mut wrong = 0;
                        for token in (worker..TOKEN_ROWS).step_by(8) {
                            let e = &embed[token * HIDDEN..(token + 1) * HIDDEN];
                            for row in 0..GATES {
                                let w = &weight[row * HIDDEN..(row + 1) * HIDDEN];
                                let sum: i128 = w
                                    .iter()
                                    .zip(e)
                                    .map(|(&w, &e)| i128::from(w * e))
                                    .sum::<i128>()
                                    + (i128::from(b_ih0[row]) + i128::from(b_hh0[row])) * (1 << 24);
                                let exact = (sum as f32) * scale;
                                let got = table0[token * GATES + row];
                                // The sign of a zero does not matter (part 3, 2.2 and 8.4).
                                if got != exact {
                                    wrong += 1;
                                }
                            }
                        }
                        wrong
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().expect("a worker finished"))
                .sum()
        });
        assert_eq!(
            mismatches, 0,
            "table0 values that are not the exactly rounded sum"
        );
        // `b1` is an `f32` addition, not `f64` (part 3, 2.2).
        let (b_ih1, b_hh1) = (
            values(&export, &names::lstm("bias_ih", 1)),
            values(&export, &names::lstm("bias_hh", 1)),
        );
        let b1: Vec<u32> = b_ih1
            .iter()
            .zip(&b_hh1)
            .map(|(a, b)| (a + b).to_bits())
            .collect();
        let got: Vec<u32> = model
            .weights
            .decoder
            .b1
            .iter()
            .map(|v| v.to_bits())
            .collect();
        assert!(b1 == got, "b1 is not b_ih1 + b_hh1 in f32");
    }
}
