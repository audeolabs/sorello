//! Row-major views of `f32` matrices, and how work is divided among threads.

use std::fmt;
use std::ops::Range;

/// A kernel was given arguments whose sizes do not fit together. The engine never does this; it is reported, not
/// panicked on, because the kernels are a public interface.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShapeError {
    /// Which sizes disagreed, for a developer reading the error.
    pub what: &'static str,
}

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sizes do not fit: {}", self.what)
    }
}

impl std::error::Error for ShapeError {}

/// The length a `rows` by `cols` view with row stride `stride` needs, or `None` if it overflows.
fn needed(rows: usize, cols: usize, stride: usize) -> Option<usize> {
    if rows == 0 {
        Some(0)
    } else {
        (rows - 1).checked_mul(stride)?.checked_add(cols)
    }
}

/// A read-only view of a row-major `f32` matrix: `rows` rows of `cols` values, row `r` starting at `r * stride`.
///
/// Its `Debug` shows the shape only: a matrix may hold values computed from someone's speech.
#[derive(Clone, Copy)]
pub struct Matrix<'a> {
    data: &'a [f32],
    rows: usize,
    cols: usize,
    stride: usize,
}

impl<'a> Matrix<'a> {
    /// A contiguous matrix: `data` holds exactly `rows * cols` values.
    pub fn new(data: &'a [f32], rows: usize, cols: usize) -> Result<Matrix<'a>, ShapeError> {
        if rows.checked_mul(cols) != Some(data.len()) {
            return Err(ShapeError {
                what: "a contiguous matrix's data is not rows * cols long",
            });
        }
        Matrix::strided(data, rows, cols, cols)
    }

    /// A matrix whose rows start `stride` values apart (`stride >= cols`), such as some columns of a wider one.
    /// `data` must reach the last row's last value; it may be longer.
    pub fn strided(
        data: &'a [f32],
        rows: usize,
        cols: usize,
        stride: usize,
    ) -> Result<Matrix<'a>, ShapeError> {
        match needed(rows, cols, stride) {
            Some(length) if stride >= cols && length <= data.len() => Ok(Matrix {
                data,
                rows,
                cols,
                stride,
            }),
            _ => Err(ShapeError {
                what: "a strided matrix does not fit its data",
            }),
        }
    }

    /// The number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The number of columns.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// How far apart rows start in the data.
    pub fn stride(&self) -> usize {
        self.stride
    }

    /// Row `r`, or `None` past the last row.
    pub fn row(&self, r: usize) -> Option<&'a [f32]> {
        if r >= self.rows {
            return None;
        }
        self.data.get(r * self.stride..r * self.stride + self.cols)
    }

    /// The rows in `range`, or `None` if it reaches past the last row.
    pub fn rows_range(&self, range: Range<usize>) -> Option<Matrix<'a>> {
        if range.start > range.end || range.end > self.rows {
            return None;
        }
        let rows = range.end - range.start;
        let start = (range.start * self.stride).min(self.data.len());
        Matrix::strided(&self.data[start..], rows, self.cols, self.stride).ok()
    }

    /// The columns in `range` of every row, or `None` if it reaches past the last column.
    pub fn cols_range(&self, range: Range<usize>) -> Option<Matrix<'a>> {
        if range.start > range.end || range.end > self.cols {
            return None;
        }
        let start = range.start.min(self.data.len());
        Matrix::strided(
            &self.data[start..],
            self.rows,
            range.end - range.start,
            self.stride,
        )
        .ok()
    }
}

impl fmt::Debug for Matrix<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Matrix")
            .field("rows", &self.rows)
            .field("cols", &self.cols)
            .field("stride", &self.stride)
            .finish_non_exhaustive()
    }
}

/// A writable view of a row-major `f32` matrix, laid out as [`Matrix`]. It divides by rows ([`Split`]), so threads
/// can each write their own rows.
pub struct MatrixMut<'a> {
    data: &'a mut [f32],
    rows: usize,
    cols: usize,
    stride: usize,
}

impl<'a> MatrixMut<'a> {
    /// A contiguous matrix: `data` holds exactly `rows * cols` values.
    pub fn new(data: &'a mut [f32], rows: usize, cols: usize) -> Result<MatrixMut<'a>, ShapeError> {
        if rows.checked_mul(cols) != Some(data.len()) {
            return Err(ShapeError {
                what: "a contiguous matrix's data is not rows * cols long",
            });
        }
        MatrixMut::strided(data, rows, cols, cols)
    }

    /// A matrix whose rows start `stride` values apart (`stride >= cols`). `data` must reach the last row's last
    /// value; it may be longer.
    pub fn strided(
        data: &'a mut [f32],
        rows: usize,
        cols: usize,
        stride: usize,
    ) -> Result<MatrixMut<'a>, ShapeError> {
        match needed(rows, cols, stride) {
            Some(length) if stride >= cols && length <= data.len() => Ok(MatrixMut {
                data,
                rows,
                cols,
                stride,
            }),
            _ => Err(ShapeError {
                what: "a strided matrix does not fit its data",
            }),
        }
    }

    /// The number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The number of columns.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// How far apart rows start in the data.
    pub fn stride(&self) -> usize {
        self.stride
    }

    /// Row `r` to write, or `None` past the last row.
    pub fn row_mut(&mut self, r: usize) -> Option<&mut [f32]> {
        if r >= self.rows {
            return None;
        }
        self.data
            .get_mut(r * self.stride..r * self.stride + self.cols)
    }

    /// The same matrix, read-only.
    pub fn as_matrix(&self) -> Matrix<'_> {
        Matrix {
            data: self.data,
            rows: self.rows,
            cols: self.cols,
            stride: self.stride,
        }
    }

    /// A shorter-lived view of the same matrix, so it can be passed on and used again afterwards.
    pub fn reborrow(&mut self) -> MatrixMut<'_> {
        MatrixMut {
            data: self.data,
            rows: self.rows,
            cols: self.cols,
            stride: self.stride,
        }
    }
}

impl fmt::Debug for MatrixMut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MatrixMut")
            .field("rows", &self.rows)
            .field("cols", &self.cols)
            .field("stride", &self.stride)
            .finish_non_exhaustive()
    }
}

/// An output that can be divided into contiguous parts, each written by one thread.
///
/// The engine's worker pool divides work only through this trait, and every kernel computes each output element
/// whole within one call, which is why results never depend on the number of threads.
pub trait Split: Sized + Send {
    /// How many units (rows) there are to divide.
    fn units(&self) -> usize;

    /// The first `at` units and the rest. `at` past the end is taken as the end.
    fn split_at(self, at: usize) -> (Self, Self);
}

impl Split for MatrixMut<'_> {
    fn units(&self) -> usize {
        self.rows
    }

    fn split_at(self, at: usize) -> (Self, Self) {
        let at = at.min(self.rows);
        let cut = (at * self.stride).min(self.data.len());
        let (first, second) = self.data.split_at_mut(cut);
        (
            MatrixMut {
                data: first,
                rows: at,
                cols: self.cols,
                stride: self.stride,
            },
            MatrixMut {
                data: second,
                rows: self.rows - at,
                cols: self.cols,
                stride: self.stride,
            },
        )
    }
}
