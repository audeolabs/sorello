//! Relative-position multi-head self-attention (part 2, 5.6), with its projections.

use std::ops::Range;

use sorello_kernels::{Matrix, MatrixMut, Tier, dense, math, norm};

use super::steps;
use crate::dims::{D_MODEL, HEAD_DIM, HEADS};
use crate::error::Failure;
use crate::model::Compute;
use crate::probe::{LayerStep, Point, Probe, Value};
use crate::weights::LayerWeights;

/// The softmax's scale, `1 / sqrt(128)` computed in `f32` (a square root, then a division): 8.8388346e-2 (part 2,
/// 5.6 step 4).
const SCALE: f32 = f32::from_bits(0x3db5_04f3);

/// The self-attention module of layer `index` on `z` (the layer norm's output, `[frames][1024]`): the queries,
/// keys, values and projected position embedding, the eight heads, and `linear_out`. Returns `Y`, `[frames][1024]`,
/// which the layer adds to `X`. Records `AttQ`, `AttK`, `AttV`, `AttP` and `AttOut`.
pub(super) fn run(
    compute: Compute<'_>,
    weights: &LayerWeights,
    index: usize,
    z: Matrix<'_>,
    embedding: Matrix<'_>,
    probe: &mut dyn Probe,
) -> Result<Vec<f32>, Failure> {
    let frames = z.rows();
    let positions = embedding.rows();
    let mut record = |step, values: &[f32]| {
        probe.record(Point::Layer { layer: index, step }, Value::F32(values));
    };

    // Q, K and V read one quantised Z (part 2, 3.3).
    let quantised = steps::quantise(compute, z)?;
    let q = steps::project(compute, &quantised, &weights.q)?;
    record(LayerStep::AttQ, &q);
    let k = steps::project(compute, &quantised, &weights.k)?;
    record(LayerStep::AttK, &k);
    let v = steps::project(compute, &quantised, &weights.v)?;
    record(LayerStep::AttV, &v);
    let p = steps::quantise_project(compute, embedding, &weights.pos)?;
    record(LayerStep::AttP, &p);

    // K and P transposed, so a head's columns are rows of a `k`-major right-hand matrix for `dense`, and the
    // window of P a query row needs is a column range of them: a view, not a copy.
    let k_t = transpose(&k, frames);
    let p_t = transpose(&p, positions);
    let heads = Heads {
        tier: compute.tier,
        q: Matrix::new(&q, frames, D_MODEL)?,
        k_t: Matrix::new(&k_t, D_MODEL, frames)?,
        p_t: Matrix::new(&p_t, D_MODEL, positions)?,
        v: Matrix::new(&v, frames, D_MODEL)?,
        bias_u: &weights.bias_u,
        bias_v: &weights.bias_v,
    };
    let mut out = vec![0.0; frames * D_MODEL];
    compute
        .pool
        .split(MatrixMut::new(&mut out, frames, D_MODEL)?, |range, part| {
            heads.rows(range, part)
        })?;
    record(LayerStep::AttOut, &out);

    steps::quantise_project(compute, Matrix::new(&out, frames, D_MODEL)?, &weights.out)
}

/// `[rows][1024]` frame-major values as `[1024][rows]`: element `c` of row `r` at `c * rows + r`.
fn transpose(values: &[f32], rows: usize) -> Vec<f32> {
    let mut out = vec![0.0; values.len()];
    for (r, row) in values.as_chunks::<D_MODEL>().0.iter().enumerate() {
        for (c, &value) in row.iter().enumerate() {
            out[c * rows + r] = value;
        }
    }
    out
}

/// What the eight heads read: the projections, two of them transposed, and the per-head biases.
struct Heads<'a> {
    tier: Tier,
    /// `[T][1024]`.
    q: Matrix<'a>,
    /// `[1024][T]`: `K` transposed.
    k_t: Matrix<'a>,
    /// `[1024][2T - 1]`: `P` transposed.
    p_t: Matrix<'a>,
    /// `[T][1024]`.
    v: Matrix<'a>,
    /// `[1024]`: `pos_bias_u`, head `h` in columns `h * 128 ..`.
    bias_u: &'a [f32],
    /// `[1024]`: `pos_bias_v`.
    bias_v: &'a [f32],
}

impl Heads<'_> {
    /// Every head's output for query rows `range` into `out` (`[range.len()][1024]`), part 2, 5.6 steps 1 to 5.
    fn rows(&self, range: Range<usize>, mut out: MatrixMut<'_>) -> Result<(), Failure> {
        let tier = self.tier;
        let (rows, frames) = (range.len(), self.v.rows());
        // Step 1, for all heads at once: each element is one addition of its own.
        let mut qu = vec![0.0; rows * D_MODEL];
        let mut qv = vec![0.0; rows * D_MODEL];
        for (r, i) in range.clone().enumerate() {
            let q = steps::row(self.q, i)?;
            let span = r * D_MODEL..(r + 1) * D_MODEL;
            math::add(tier, q, self.bias_u, &mut qu[span.clone()])?;
            math::add(tier, q, self.bias_v, &mut qv[span])?;
        }
        let qu = Matrix::new(&qu, rows, D_MODEL)?;
        let qv = Matrix::new(&qv, rows, D_MODEL)?;

        let mut content = vec![0.0; rows * frames];
        let mut position = vec![0.0; rows * frames];
        let mut weights = vec![0.0; rows * frames];
        let mut head = vec![0.0; rows * HEAD_DIM];
        for h in 0..HEADS {
            let columns = h * HEAD_DIM..(h + 1) * HEAD_DIM;
            // Step 2: AC[i][j] = DG(QU[i], K[j]) over the head's columns.
            dense::dense(
                tier,
                steps::cols(qu, columns.clone())?,
                steps::rows(self.k_t, columns.clone())?,
                None,
                MatrixMut::new(&mut content, rows, frames)?,
            )?;
            let p_h = steps::rows(self.p_t, columns.clone())?;
            let qv_h = steps::cols(qv, columns.clone())?;
            for (r, i) in range.clone().enumerate() {
                let span = r * frames..(r + 1) * frames;
                // Step 3: BD[i][j] = DG(QV[i], P[T - 1 - i + j]), the window of P for relative positions i - j.
                let first = frames - 1 - i;
                dense::dense(
                    tier,
                    steps::rows(qv_h, r..r + 1)?,
                    steps::cols(p_h, first..first + frames)?,
                    None,
                    MatrixMut::new(&mut position[span.clone()], 1, frames)?,
                )?;
                // Step 4.
                norm::softmax(
                    tier,
                    &content[span.clone()],
                    &position[span.clone()],
                    SCALE,
                    &mut weights[span],
                )?;
            }
            // Step 5: A[i][h * 128 + c] = DG(Pr[i], V column h * 128 + c) over j.
            dense::dense(
                tier,
                Matrix::new(&weights, rows, frames)?,
                steps::cols(self.v, columns.clone())?,
                None,
                MatrixMut::new(&mut head, rows, HEAD_DIM)?,
            )?;
            for (r, values) in head.as_chunks::<HEAD_DIM>().0.iter().enumerate() {
                let row = out
                    .row_mut(r)
                    .and_then(|row| row.get_mut(columns.clone()))
                    .ok_or_else(|| steps::internal("attention: an output row is missing"))?;
                row.copy_from_slice(values);
            }
        }
        Ok(())
    }
}
