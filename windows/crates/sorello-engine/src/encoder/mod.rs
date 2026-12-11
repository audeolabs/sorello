//! The encoder: subsampling, the relative position embedding, 24 conformer layers (part 2, section 3).

mod attention;
mod layer;
mod position;
mod steps;
mod subsampling;

pub(crate) use position::PositionTable;

use sorello_kernels::Matrix;

use crate::cancel::Cancel;
use crate::dims::D_MODEL;
use crate::error::{Failure, RecogniseError};
use crate::model::{Compute, EncoderOutput, Features};
use crate::probe::{Point, Probe, Value};
use crate::weights::EncoderWeights;

/// `L(n)`: the output length of a stride-2 convolution with padding 1, `ceil(n / 2)` (part 2, 1.2).
pub(crate) fn halved(n: usize) -> usize {
    n.div_ceil(2)
}

/// The encoder frames `T = L(L(L(M)))` for `M` feature frames (part 2, 1.2).
pub(crate) fn output_frames(features: usize) -> usize {
    halved(halved(halved(features)))
}

/// Part 2, section 3, with cancellation (ruling E7: a block is one conformer layer): the flag is read before the
/// subsampling, after it, and after each of the 24 layers, and a cancelled encoder returns nothing. Fails if a value
/// reaching a 1-bit projection, or any output value, is not finite. Records `PositionEmbedding` after the
/// subsampling and `EncoderOut` last.
pub(crate) fn encode(
    compute: Compute<'_>,
    weights: &EncoderWeights,
    positions: &PositionTable,
    features: &Features,
    cancel: &Cancel,
    probe: &mut dyn Probe,
) -> Result<EncoderOutput, RecogniseError> {
    cancel.check()?;
    let frames = output_frames(features.frames());
    let mut x = subsampling::run(compute, &weights.subsampling, features, probe)?;
    cancel.check()?;
    let rows = positions.for_frames(frames)?;
    probe.record(Point::PositionEmbedding, Value::F32(rows));
    let embedding = Matrix::new(rows, 2 * frames - 1, D_MODEL).map_err(Failure::Internal)?;
    for (index, layer) in weights.layers.iter().enumerate() {
        layer::run(compute, layer, index, &mut x, frames, embedding, probe)?;
        cancel.check()?;
    }
    if !x.iter().all(|value| value.is_finite()) {
        return Err(Failure::NonFiniteEncoderOutput.into());
    }
    probe.record(Point::EncoderOut, Value::F32(&x));
    Ok(EncoderOutput::new(x).map_err(Failure::Internal)?)
}
