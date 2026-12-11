//! The conformer layer's row-wise steps, each divided among the pool's threads by output rows.
//!
//! Every step here hands each part of its output to one kernel call on the matching input rows, so each output element
//! is computed whole by one call and the bits never depend on the thread count (part 2, 5; ARCHITECTURE.md, section 5).

use std::ops::Range;

use sorello_kernels::binary::{self, BinaryMatrix, Quantised};
use sorello_kernels::{Matrix, MatrixMut, ShapeError, math, norm};

use crate::error::Failure;
use crate::model::Compute;
use crate::weights::NormWeights;

/// `what` as an internal failure: a view that should fit did not, which is a broken invariant of the engine.
pub(super) fn internal(what: &'static str) -> Failure {
    Failure::Internal(ShapeError { what })
}

/// Rows `range` of `matrix`, or an internal failure.
pub(super) fn rows<'a>(matrix: Matrix<'a>, range: Range<usize>) -> Result<Matrix<'a>, Failure> {
    matrix
        .rows_range(range)
        .ok_or_else(|| internal("a part's rows lie outside its input"))
}

/// Row `r` of `matrix`, or an internal failure.
pub(super) fn row(matrix: Matrix<'_>, r: usize) -> Result<&[f32], Failure> {
    matrix
        .row(r)
        .ok_or_else(|| internal("a row lies outside its matrix"))
}

/// Columns `range` of `matrix`, or an internal failure.
pub(super) fn cols<'a>(matrix: Matrix<'a>, range: Range<usize>) -> Result<Matrix<'a>, Failure> {
    matrix
        .cols_range(range)
        .ok_or_else(|| internal("a column range lies outside its matrix"))
}

/// `LN(x; norm)`, part 2, 5.4: a new `[R][D]` from `x` (`[R][D]`).
pub(super) fn layer_norm(
    compute: Compute<'_>,
    x: Matrix<'_>,
    weights: &NormWeights,
) -> Result<Vec<f32>, Failure> {
    let mut out = vec![0.0; x.rows() * x.cols()];
    let target = MatrixMut::new(&mut out, x.rows(), x.cols())?;
    compute.pool.split(target, |range, part| {
        norm::layer_norm(
            compute.tier,
            rows(x, range)?,
            &weights.gamma,
            &weights.beta,
            part,
        )
        .map_err(Failure::from)
    })?;
    Ok(out)
}

/// The rows of `x` quantised at the call's precision (part 2, 4.2). A NaN or an infinity fails with
/// `NonFiniteActivation`.
pub(super) fn quantise(compute: Compute<'_>, x: Matrix<'_>) -> Result<Quantised, Failure> {
    let mut quantised = Quantised::new(compute.precision, x.rows(), x.cols())?;
    compute.pool.split(quantised.as_mut(), |range, part| {
        binary::quantise(compute.tier, rows(x, range)?, part).map_err(Failure::from)
    })?;
    Ok(quantised)
}

/// `PROJ`'s product (part 2, 4.3): `[R][O]` from quantised rows `[R][K]` and a 1-bit matrix of `O` outputs by `K`
/// inputs.
pub(super) fn project(
    compute: Compute<'_>,
    x: &Quantised,
    w: &BinaryMatrix,
) -> Result<Vec<f32>, Failure> {
    let mut out = vec![0.0; x.rows() * w.rows()];
    let target = MatrixMut::new(&mut out, x.rows(), w.rows())?;
    compute.pool.split(target, |range, part| {
        let x = x
            .rows_range(range)
            .ok_or_else(|| internal("a part's rows lie outside the quantised rows"))?;
        binary::project(compute.tier, x, w.all(), part).map_err(Failure::from)
    })?;
    Ok(out)
}

/// `PROJ(w, x)`: [`quantise`] then [`project`].
pub(super) fn quantise_project(
    compute: Compute<'_>,
    x: Matrix<'_>,
    w: &BinaryMatrix,
) -> Result<Vec<f32>, Failure> {
    project(compute, &quantise(compute, x)?, w)
}

/// `x = SILU(x)` for every element of `x`, `[R][width]` (part 2, 5.5).
pub(super) fn silu(compute: Compute<'_>, x: &mut [f32], width: usize) -> Result<(), Failure> {
    let rows = x.len() / width.max(1);
    let target = MatrixMut::new(x, rows, width)?;
    compute.pool.split(target, |_, mut part| {
        for r in 0..part.rows() {
            let row = part
                .row_mut(r)
                .ok_or_else(|| internal("a part's row is missing"))?;
            math::silu_in_place(compute.tier, row);
        }
        Ok(())
    })
}

/// `ADD(X, Y, s)`: `x = fma(y, s, x)` for every element (part 2, 3.3 and 5.5). `x` and `y` are `[R][width]`.
pub(super) fn residual(
    compute: Compute<'_>,
    x: &mut [f32],
    y: &[f32],
    s: f32,
    width: usize,
) -> Result<(), Failure> {
    let rows = x.len() / width.max(1);
    let y = Matrix::new(y, rows, width)?;
    let target = MatrixMut::new(x, rows, width)?;
    compute.pool.split(target, |range, mut part| {
        for (r, frame) in range.enumerate() {
            let y = y
                .row(frame)
                .ok_or_else(|| internal("a row of Y is missing"))?;
            let x = part
                .row_mut(r)
                .ok_or_else(|| internal("a part's row is missing"))?;
            math::add_scaled(compute.tier, x, y, s)?;
        }
        Ok(())
    })
}
