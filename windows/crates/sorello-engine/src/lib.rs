//! Sorello's speech engine: Kea-B 0.1 on the CPU, from samples to the words a dictation heard.
//!
//! Two layers, each usable on its own:
//!
//! - [`Model`] is the arithmetic, a pure function of its inputs: the front end ([`Model::features`]), the encoder
//!   ([`Model::encode`]), the greedy TDT decoder with dictionary biasing ([`Model::decode`]), and one chunk from
//!   samples to timed words ([`Model::recognise`]). It computes exactly what the reference engine computes (rulings E1,
//!   E13), bit for bit, on every tier and at every thread count. A [`Probe`] can watch every intermediate value.
//! - [`Engine`] is what dictation uses: one model thread that loads the model when asked ([`Engine::prepare`]), and
//!   [`Stream`]s that take audio without ever waiting for the model, cut it into chunks with `sorello-chunk`,
//!   recognise them one at a time on that thread, and answer each dictation once with its text.
//!
//! The engine does not depend on `sorello-core`; the composition adapts [`Engine`] and [`Stream`] to the session's
//! speech port, and finds the model through `sorello-model` ([`ExportSource`]).
#![forbid(unsafe_code)]

mod cancel;
mod decoder;
mod dims;
mod encoder;
mod error;
mod frontend;
mod model;
mod pool;
mod probe;
mod runtime;
mod weights;

pub use cancel::Cancel;
pub use error::{
    Failure, LoadError, PrepareFailure, RecogniseError, TensorProblem, TranscribeError,
};
pub use model::{EncoderOutput, Features, MAX_CHUNK_SAMPLES, Model, ModelOptions, Recognise};
pub use probe::{DecisionPart, LayerStep, NoProbe, Point, PredictionPart, Probe, Value};
pub use runtime::{Engine, Readiness, Stream};
pub use sorello_kernels::Tier;
pub use sorello_kernels::binary::Precision;
pub use weights::{Dtype, ExportSource, TensorView};
