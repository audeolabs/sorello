//! The model's weights in the form the stages compute with, and how they are read from an export.
//!
//! The structures here are the interface between the loader and every stage: each field says its shape and layout.
//! Two layout rules hold throughout:
//!
//! - Every float matrix a stage multiplies by is `k`-major, `[inputs][outputs]` (see `sorello_kernels::dense`).
//! - Every 3x3 or time-convolution kernel is tap-major, `[taps][channels]`.
//!
//! Only `names.rs` and `read.rs` know how the export spells and encodes things (ruling M3).

mod config;
mod fold;
pub(crate) mod names;
mod read;
mod source;

pub use source::{Dtype, ExportSource, TensorView};

use sorello_kernels::Matrix;
use sorello_kernels::binary::BinaryMatrix;
use sorello_kernels::dense::PackedMatrix;

use crate::dims::{
    BINS, CONV_INNER, CONV_TAPS, D_MODEL, FF, GATES, HEAD_DIM, HEADS, HIDDEN, JOINT, LAYERS, MELS,
    OUTPUTS, SUB_CHANNELS, SUB_FREQ, TOKEN_ROWS, WINDOW,
};
use crate::error::{LoadError, TensorProblem};

/// Everything the model reads, loaded and transformed once.
#[derive(Debug)]
pub(crate) struct Weights {
    /// The front end's constants.
    pub(crate) front: FrontEndWeights,
    /// The encoder's weights.
    pub(crate) encoder: EncoderWeights,
    /// The decoder's weights and tables.
    pub(crate) decoder: DecoderWeights,
    /// The 1024 vocabulary pieces in id order, `<unk>` first.
    pub(crate) vocabulary: Vec<String>,
}

/// The front end's constants (part 1, 4). Read, never recomputed.
#[derive(Debug)]
pub(crate) struct FrontEndWeights {
    /// `[400]`: the analysis window.
    pub(crate) window: Vec<f32>,
    /// `[257][128]`, `k`-major: `filterbank[k][b]` is the export's `fb[0][b][k]`.
    pub(crate) filterbank: Vec<f32>,
}

/// The encoder's weights (part 2, 2).
#[derive(Debug)]
pub(crate) struct EncoderWeights {
    /// The subsampling.
    pub(crate) subsampling: SubsamplingWeights,
    /// The 24 conformer layers, in order.
    pub(crate) layers: Vec<LayerWeights>,
}

/// The subsampling's weights (part 2, 2.1 and 2.3 items 2 to 4).
#[derive(Debug)]
pub(crate) struct SubsamplingWeights {
    /// `[9][256]`, tap-major: conv 0 (one input channel).
    pub(crate) conv0_taps: Vec<f32>,
    /// `[256]`.
    pub(crate) conv0_bias: Vec<f32>,
    /// `[9][256]`, tap-major: depthwise conv 2.
    pub(crate) conv2_taps: Vec<f32>,
    /// `[256]`.
    pub(crate) conv2_bias: Vec<f32>,
    /// `[256 in][256 out]`, `k`-major: pointwise conv 3.
    pub(crate) conv3: Vec<f32>,
    /// `[256]`.
    pub(crate) conv3_bias: Vec<f32>,
    /// `[9][256]`, tap-major: depthwise conv 5.
    pub(crate) conv5_taps: Vec<f32>,
    /// `[256]`.
    pub(crate) conv5_bias: Vec<f32>,
    /// `[256 in][256 out]`, `k`-major: pointwise conv 6.
    pub(crate) conv6: Vec<f32>,
    /// `[256]`.
    pub(crate) conv6_bias: Vec<f32>,
    /// `[4096][1024]`, `k`-major, input `frequency * 256 + channel` (permuted; part 2, 2.3 item 4).
    pub(crate) out: Vec<f32>,
    /// `[1024]`.
    pub(crate) out_bias: Vec<f32>,
}

/// A layer norm's two vectors, `[1024]` each.
#[derive(Debug)]
pub(crate) struct NormWeights {
    /// `gamma`, the export's `.weight`.
    pub(crate) gamma: Vec<f32>,
    /// `beta`, the export's `.bias`.
    pub(crate) beta: Vec<f32>,
}

/// One conformer layer's weights (part 2, 2.1). Every projection is 1-bit, `[outputs][inputs]`.
#[derive(Debug)]
pub(crate) struct LayerWeights {
    /// Before the first feed-forward module.
    pub(crate) norm_ff1: NormWeights,
    /// 4096 x 1024.
    pub(crate) ff1_linear1: BinaryMatrix,
    /// 1024 x 4096.
    pub(crate) ff1_linear2: BinaryMatrix,
    /// Before attention.
    pub(crate) norm_att: NormWeights,
    /// 1024 x 1024.
    pub(crate) q: BinaryMatrix,
    /// 1024 x 1024.
    pub(crate) k: BinaryMatrix,
    /// 1024 x 1024.
    pub(crate) v: BinaryMatrix,
    /// 1024 x 1024: projects the position embedding.
    pub(crate) pos: BinaryMatrix,
    /// 1024 x 1024: attention's output.
    pub(crate) out: BinaryMatrix,
    /// `[8 * 128]`: `pos_bias_u`, column `h * 128 + c` for head `h`.
    pub(crate) bias_u: Vec<f32>,
    /// `[8 * 128]`: `pos_bias_v`.
    pub(crate) bias_v: Vec<f32>,
    /// Before the convolution module.
    pub(crate) norm_conv: NormWeights,
    /// 2048 x 1024, before the gated linear unit.
    pub(crate) pw1: BinaryMatrix,
    /// `[9][1024]`, tap-major: the depthwise time convolution with the batch norm folded in.
    pub(crate) dw_taps: Vec<f32>,
    /// `[1024]`: the folded bias.
    pub(crate) dw_bias: Vec<f32>,
    /// 1024 x 1024.
    pub(crate) pw2: BinaryMatrix,
    /// Before the second feed-forward module.
    pub(crate) norm_ff2: NormWeights,
    /// 4096 x 1024.
    pub(crate) ff2_linear1: BinaryMatrix,
    /// 1024 x 4096.
    pub(crate) ff2_linear2: BinaryMatrix,
    /// The layer's final norm.
    pub(crate) norm_out: NormWeights,
}

/// The decoder's weights and load-time tables (part 3, 2). Every matrix is `k`-major, `[inputs][outputs]`, and
/// packed for `matvec` (which may hold it in binary16: the export's values are binary16, and the storage cannot
/// change a result, part 3, 2.3).
#[derive(Debug)]
pub(crate) struct DecoderWeights {
    /// `[1025][2560]`: layer 0's whole input side per token, in `f64` with one rounding (part 3, 2.2).
    pub(crate) table0: Vec<f32>,
    /// `[640][2560]`: `W_hh0`.
    pub(crate) w_hh0: PackedMatrix,
    /// `[640][2560]`: `W_ih1`.
    pub(crate) w_ih1: PackedMatrix,
    /// `[640][2560]`: `W_hh1`.
    pub(crate) w_hh1: PackedMatrix,
    /// `[2560]`: `b_ih1 + b_hh1` in `f32`.
    pub(crate) b1: Vec<f32>,
    /// `[640][640]`: `joint.pred.weight`.
    pub(crate) pred: PackedMatrix,
    /// `[640]`.
    pub(crate) pred_bias: Vec<f32>,
    /// `[1024][640]`: `joint.enc.weight`.
    pub(crate) enc: PackedMatrix,
    /// `[640]`.
    pub(crate) enc_bias: Vec<f32>,
    /// `[640][1030]`: `joint.joint_net.2.weight`.
    pub(crate) joint: PackedMatrix,
    /// `[1030]`.
    pub(crate) joint_bias: Vec<f32>,
}

/// Reads and checks everything the model needs from `source`: the configuration and vocabulary first, then every
/// tensor, in the order of part 1, 2.3.
pub(crate) fn load(source: &dyn ExportSource) -> Result<Weights, LoadError> {
    config::check(source.config(), source.vocabulary())?;
    let filterbank = read::floats(source, names::FILTERBANK, &[1, MELS, BINS])?;
    Ok(Weights {
        front: FrontEndWeights {
            window: read::floats(source, names::WINDOW, &[WINDOW])?,
            filterbank: fold::k_major(filterbank, MELS, BINS),
        },
        encoder: EncoderWeights {
            subsampling: subsampling(source)?,
            layers: (0..LAYERS)
                .map(|index| layer(source, index))
                .collect::<Result<_, _>>()?,
        },
        decoder: decoder(source)?,
        vocabulary: source.vocabulary().to_vec(),
    })
}

/// The subsampling's weights.
fn subsampling(source: &dyn ExportSource) -> Result<SubsamplingWeights, LoadError> {
    let floats =
        |part: &str, shape: &[usize]| read::floats(source, &names::pre_encode(part), shape);
    let taps = |part: &str| -> Result<Vec<f32>, LoadError> {
        Ok(fold::taps_3x3(
            floats(part, &[SUB_CHANNELS, 1, 3, 3])?,
            SUB_CHANNELS,
        ))
    };
    let pointwise = |part: &str| -> Result<Vec<f32>, LoadError> {
        let weight = floats(part, &[SUB_CHANNELS, SUB_CHANNELS, 1, 1])?;
        Ok(fold::k_major(weight, SUB_CHANNELS, SUB_CHANNELS))
    };
    Ok(SubsamplingWeights {
        conv0_taps: taps("conv.0.weight")?,
        conv0_bias: floats("conv.0.bias", &[SUB_CHANNELS])?,
        conv2_taps: taps("conv.2.weight")?,
        conv2_bias: floats("conv.2.bias", &[SUB_CHANNELS])?,
        conv3: pointwise("conv.3.weight")?,
        conv3_bias: floats("conv.3.bias", &[SUB_CHANNELS])?,
        conv5_taps: taps("conv.5.weight")?,
        conv5_bias: floats("conv.5.bias", &[SUB_CHANNELS])?,
        conv6: pointwise("conv.6.weight")?,
        conv6_bias: floats("conv.6.bias", &[SUB_CHANNELS])?,
        out: fold::subsampling_out(floats("out.weight", &[D_MODEL, SUB_CHANNELS * SUB_FREQ])?),
        out_bias: floats("out.bias", &[D_MODEL])?,
    })
}

/// Conformer layer `index`'s weights.
fn layer(source: &dyn ExportSource, index: usize) -> Result<LayerWeights, LoadError> {
    let name = |part: &str| names::layer(index, part);
    let floats = |part: &str, shape: &[usize]| read::floats(source, &name(part), shape);
    let norm = |module: &str| -> Result<NormWeights, LoadError> {
        Ok(NormWeights {
            gamma: floats(&format!("{module}.weight"), &[D_MODEL])?,
            beta: floats(&format!("{module}.bias"), &[D_MODEL])?,
        })
    };
    let binary =
        |module: &str, rows: usize, cols: usize| read::binary(source, &name(module), rows, cols);
    let (dw_taps, dw_bias) = fold::batch_norm(
        &floats("conv.depthwise_conv.weight", &[D_MODEL, 1, CONV_TAPS])?,
        &floats("conv.batch_norm.weight", &[D_MODEL])?,
        &floats("conv.batch_norm.bias", &[D_MODEL])?,
        &floats("conv.batch_norm.running_mean", &[D_MODEL])?,
        &floats("conv.batch_norm.running_var", &[D_MODEL])?,
    );
    Ok(LayerWeights {
        norm_ff1: norm("norm_feed_forward1")?,
        ff1_linear1: binary("feed_forward1.linear1", FF, D_MODEL)?,
        ff1_linear2: binary("feed_forward1.linear2", D_MODEL, FF)?,
        norm_att: norm("norm_self_att")?,
        q: binary("self_attn.linear_q", D_MODEL, D_MODEL)?,
        k: binary("self_attn.linear_k", D_MODEL, D_MODEL)?,
        v: binary("self_attn.linear_v", D_MODEL, D_MODEL)?,
        pos: binary("self_attn.linear_pos", D_MODEL, D_MODEL)?,
        out: binary("self_attn.linear_out", D_MODEL, D_MODEL)?,
        bias_u: floats("self_attn.pos_bias_u", &[HEADS, HEAD_DIM])?,
        bias_v: floats("self_attn.pos_bias_v", &[HEADS, HEAD_DIM])?,
        norm_conv: norm("norm_conv")?,
        pw1: binary("conv.pointwise_conv1", CONV_INNER, D_MODEL)?,
        dw_taps,
        dw_bias,
        pw2: binary("conv.pointwise_conv2", D_MODEL, D_MODEL)?,
        norm_ff2: norm("norm_feed_forward2")?,
        ff2_linear1: binary("feed_forward2.linear1", FF, D_MODEL)?,
        ff2_linear2: binary("feed_forward2.linear2", D_MODEL, FF)?,
        norm_out: norm("norm_out")?,
    })
}

/// The decoder's weights and tables.
fn decoder(source: &dyn ExportSource) -> Result<DecoderWeights, LoadError> {
    let floats = |name: &str, shape: &[usize]| read::floats(source, name, shape);
    let lstm = |part: &str, layer: usize, shape: &[usize]| floats(&names::lstm(part, layer), shape);
    let matrix = |name: &str, outputs: usize, inputs: usize| -> Result<PackedMatrix, LoadError> {
        let k_major = fold::k_major(floats(name, &[outputs, inputs])?, outputs, inputs);
        // `floats` has checked the shape, so the view always fits.
        let view = Matrix::new(&k_major, inputs, outputs).map_err(|_| LoadError::Tensor {
            name: name.to_owned(),
            problem: TensorProblem::Shape,
        })?;
        Ok(PackedMatrix::new(view))
    };
    let (table0, b1) = fold::decoder_tables(
        &floats(names::EMBED, &[TOKEN_ROWS, HIDDEN])?,
        &lstm("weight_ih", 0, &[GATES, HIDDEN])?,
        &lstm("bias_ih", 0, &[GATES])?,
        &lstm("bias_hh", 0, &[GATES])?,
        &lstm("bias_ih", 1, &[GATES])?,
        &lstm("bias_hh", 1, &[GATES])?,
    )?;
    Ok(DecoderWeights {
        table0,
        w_hh0: matrix(&names::lstm("weight_hh", 0), GATES, HIDDEN)?,
        w_ih1: matrix(&names::lstm("weight_ih", 1), GATES, HIDDEN)?,
        w_hh1: matrix(&names::lstm("weight_hh", 1), GATES, HIDDEN)?,
        b1,
        pred: matrix(&names::joint("pred.weight"), JOINT, HIDDEN)?,
        pred_bias: floats(&names::joint("pred.bias"), &[JOINT])?,
        enc: matrix(&names::joint("enc.weight"), JOINT, D_MODEL)?,
        enc_bias: floats(&names::joint("enc.bias"), &[JOINT])?,
        joint: matrix(&names::joint("joint_net.2.weight"), OUTPUTS, JOINT)?,
        joint_bias: floats(&names::joint("joint_net.2.bias"), &[OUTPUTS])?,
    })
}
