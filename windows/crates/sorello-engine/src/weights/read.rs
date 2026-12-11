//! Reading one tensor into the form the engine computes with, checking that it is what the architecture needs.

use sorello_kernels::binary::BinaryMatrix;
use sorello_kernels::math::widen_f16;

use super::{Dtype, ExportSource, TensorView};
use crate::error::{LoadError, TensorProblem};

/// The float tensor `name`, which must have exactly `shape` and be F16 (widened exactly, part 1, 2.2) or F32, as
/// `f32` values in its own row-major order.
pub(super) fn floats(
    source: &dyn ExportSource,
    name: &str,
    shape: &[usize],
) -> Result<Vec<f32>, LoadError> {
    let tensor = find(source, name)?;
    match tensor.dtype {
        Dtype::F32 => Ok(checked(tensor, name, shape, 4)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect()),
        Dtype::F16 => Ok(checked(tensor, name, shape, 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|bytes| widen_f16(u16::from_le_bytes(*bytes)))
            .collect()),
        Dtype::U8 | Dtype::I64 => Err(problem(name, TensorProblem::Dtype)),
    }
}

/// The 1-bit projection `module` (part 1, 2.4): `<module>.codes` U8 `[rows][cols / 8]`, `<module>.scale` F32
/// `[rows]` (an F16 scale is refused, and the scale is never rounded), and no `<module>.bias`, which is checked
/// first.
pub(super) fn binary(
    source: &dyn ExportSource,
    module: &str,
    rows: usize,
    cols: usize,
) -> Result<BinaryMatrix, LoadError> {
    let bias = format!("{module}.bias");
    if source.tensor(&bias).is_some() {
        return Err(problem(&bias, TensorProblem::Unexpected));
    }
    let codes_name = format!("{module}.codes");
    let codes = find(source, &codes_name)?;
    if codes.dtype != Dtype::U8 {
        return Err(problem(&codes_name, TensorProblem::Dtype));
    }
    let codes = checked(codes, &codes_name, &[rows, cols / 8], 1)?.to_vec();
    let scale_name = format!("{module}.scale");
    let scale = find(source, &scale_name)?;
    if scale.dtype != Dtype::F32 {
        return Err(problem(&scale_name, TensorProblem::Dtype));
    }
    let scale = checked(scale, &scale_name, &[rows], 4)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect();
    // The shapes were checked against `rows` and `cols` above, so only a `cols` that is not a positive multiple of
    // 8 could fail here, and the architecture has none; it is reported against the codes all the same.
    BinaryMatrix::new(rows, cols, codes, scale)
        .map_err(|_| problem(&codes_name, TensorProblem::Shape))
}

/// The tensor `name`, or `Missing`.
fn find<'a>(source: &'a dyn ExportSource, name: &str) -> Result<TensorView<'a>, LoadError> {
    source
        .tensor(name)
        .ok_or_else(|| problem(name, TensorProblem::Missing))
}

/// The tensor's bytes, if its shape is exactly `shape` and it holds exactly that many elements of `size` bytes.
fn checked<'a>(
    tensor: TensorView<'a>,
    name: &str,
    shape: &[usize],
    size: usize,
) -> Result<&'a [u8], LoadError> {
    let bytes = shape
        .iter()
        .try_fold(size, |product, &dimension| product.checked_mul(dimension));
    if tensor.shape != shape || bytes != Some(tensor.bytes.len()) {
        return Err(problem(name, TensorProblem::Shape));
    }
    Ok(tensor.bytes)
}

/// A [`LoadError::Tensor`].
fn problem(name: &str, problem: TensorProblem) -> LoadError {
    LoadError::Tensor {
        name: name.to_owned(),
        problem,
    }
}
