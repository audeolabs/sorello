//! The scalar reference of the slice operations: one element at a time, in the specification's operations.

use crate::{Matrix, MatrixMut};

/// `x[i] = RELU(x[i])`.
pub(super) fn relu_in_place(x: &mut [f32]) {
    for value in x {
        *value = super::relu(*value);
    }
}

/// `x[i] = SILU(x[i])`.
pub(super) fn silu_in_place(x: &mut [f32]) {
    for value in x {
        *value = super::silu(*value);
    }
}

/// The gated linear unit; shapes checked by the caller.
pub(super) fn glu(g: Matrix<'_>, mut out: MatrixMut<'_>) {
    let width = out.cols();
    for r in 0..out.rows() {
        let (Some(input), Some(output)) = (g.row(r), out.row_mut(r)) else {
            return;
        };
        let (value, gate) = input.split_at(width);
        for ((out, &value), &gate) in output.iter_mut().zip(value).zip(gate) {
            *out = value * super::sigmoid(gate);
        }
    }
}

/// `x[i] = fma(y[i], s, x[i])`; lengths checked by the caller.
pub(super) fn add_scaled(x: &mut [f32], y: &[f32], s: f32) {
    for (x, &y) in x.iter_mut().zip(y) {
        *x = super::fma(y, s, *x);
    }
}

/// `out[i] = a[i] + b[i]`; lengths checked by the caller.
pub(super) fn add(a: &[f32], b: &[f32], out: &mut [f32]) {
    for ((out, &a), &b) in out.iter_mut().zip(a).zip(b) {
        *out = a + b;
    }
}
