//! The decoder: the encoder-side joint projection, the prediction network, the joint network and the greedy TDT
//! loop with dictionary biasing (part 3). Single-threaded but for the projection: its steps are small, and its bits
//! do not depend on threads anyway.

use sorello_chunk::Token;
use sorello_dictionary::{BiasGraph, BiasState, LOGIT_ROWS};
use sorello_kernels::dense::{Chains, matvec};
use sorello_kernels::math::{add, fma, relu_in_place, sigmoid, tanh};
use sorello_kernels::{Matrix, MatrixMut, ShapeError, Tier};

use crate::cancel::Cancel;
use crate::dims::{D_MODEL, GATES, HIDDEN, JOINT, OUTPUTS, TOKEN_ROWS, VOCABULARY};
use crate::error::{Failure, RecogniseError};
use crate::model::{Compute, EncoderOutput};
use crate::probe::{DecisionPart, Point, PredictionPart, Probe, Value};
use crate::weights::DecoderWeights;

/// The blank's token id and logit row (part 3, 0).
const BLANK: usize = VOCABULARY;
/// The most non-blank tokens emitted on one frame (part 3, 6).
const MAX_SYMBOLS: usize = 10;
/// The encoder-side projection takes frames in blocks of this many; a frame alone in its block takes two chains
/// (part 3, 3; ruling E6).
const PROJECTION_BLOCK: usize = 6;

/// Part 3, sections 3 to 7: the projection of every frame (one chain, or two for a frame alone in its block of
/// six; ruling E6), the start step on the blank, then decisions until the frame passes `T`, each biased by `graph`
/// when given one. The cancellation flag is read before every decision; a cancelled decode returns no tokens
/// (rulings E7, E11).
pub(crate) fn decode(
    compute: Compute<'_>,
    weights: &DecoderWeights,
    encoded: &EncoderOutput,
    graph: Option<&BiasGraph>,
    cancel: &Cancel,
    probe: &mut dyn Probe,
) -> Result<Vec<Token>, RecogniseError> {
    let tier = compute.tier;
    let views = Views::new(weights).map_err(Failure::from)?;
    let frames = encoded.frames();
    let projection = project(compute, &views, encoded).map_err(Failure::from)?;
    probe.record(Point::Projection, Value::F32(&projection));

    let mut network = Network::new();
    network.step(tier, &views, BLANK).map_err(Failure::from)?;
    network.record(0, probe);
    let mut steps = 1;

    let mut joint = Joint::new();
    let mut tokens = Vec::new();
    let mut state = BiasState::ROOT;
    let mut frame = 0;
    let mut last_frame = None;
    let mut symbols = 0;
    let mut index = 0;
    while frame < frames {
        cancel.check()?;
        let row = projection
            .get(frame * JOINT..(frame + 1) * JOINT)
            .ok_or(Failure::Internal(SHAPE))?;
        let logits = joint
            .logits(tier, &views, row, &network.pred)
            .map_err(Failure::from)?;
        let token = match graph {
            None => first_maximum(&logits[..TOKEN_ROWS]),
            Some(graph) => graph.decide(state, token_rows(logits)?) as usize,
        };
        // Durations are 0 to 4, so the duration is its row's index; it is never biased.
        let duration = first_maximum(&logits[TOKEN_ROWS..]);
        probe.record(
            Point::Decision {
                index,
                part: DecisionPart::Logits,
            },
            Value::F32(logits),
        );
        probe.record(
            Point::Decision {
                index,
                part: DecisionPart::Choice,
            },
            Value::I32(&[frame as i32, token as i32, duration as i32, duration as i32]),
        );
        if let Some(graph) = graph {
            // The blank keeps the state and earns nothing.
            let step = graph.step(state, token as u32);
            let score = f64::from(logits[token]) + f64::from(step.bonus);
            probe.record(
                Point::Decision {
                    index,
                    part: DecisionPart::Score,
                },
                Value::F64(&[score]),
            );
            state = step.state;
        }
        index += 1;

        let mut advance = if token == BLANK && duration == 0 {
            1
        } else {
            duration
        };
        if token != BLANK {
            symbols = if last_frame == Some(frame) {
                symbols + 1
            } else {
                1
            };
            last_frame = Some(frame);
            tokens.push(Token { id: token, frame });
            network.step(tier, &views, token).map_err(Failure::from)?;
            network.record(steps, probe);
            steps += 1;
            if advance == 0 && symbols >= MAX_SYMBOLS {
                advance = 1;
            }
        }
        frame += advance;
    }
    Ok(tokens)
}

/// The error of a size the engine's own invariants guarantee, should one ever be broken.
const SHAPE: ShapeError = ShapeError {
    what: "decoder: a weight or a frame does not have its architecture's size",
};

/// The decoder's weights, their sizes checked once per decode.
struct Views<'a> {
    weights: &'a DecoderWeights,
}

impl<'a> Views<'a> {
    fn new(weights: &'a DecoderWeights) -> Result<Views<'a>, ShapeError> {
        let vectors = [
            (weights.table0.len(), TOKEN_ROWS * GATES),
            (weights.b1.len(), GATES),
            (weights.pred_bias.len(), JOINT),
            (weights.enc_bias.len(), JOINT),
            (weights.joint_bias.len(), OUTPUTS),
        ];
        let matrices = [
            (&weights.enc, D_MODEL, JOINT),
            (&weights.w_hh0, HIDDEN, GATES),
            (&weights.w_ih1, HIDDEN, GATES),
            (&weights.w_hh1, HIDDEN, GATES),
            (&weights.pred, HIDDEN, JOINT),
            (&weights.joint, JOINT, OUTPUTS),
        ];
        if vectors.iter().any(|(length, expected)| length != expected)
            || matrices
                .iter()
                .any(|(w, rows, cols)| w.rows() != *rows || w.cols() != *cols)
        {
            return Err(SHAPE);
        }
        Ok(Views { weights })
    }
}

/// Part 3, 3: `proj[t] = dot(joint.enc.weight, enc[t]) ⊕ joint.enc.bias` for every frame, `[T][640]`. Frames are
/// divided among the pool's threads; each frame's chains depend only on its position.
fn project(
    compute: Compute<'_>,
    views: &Views<'_>,
    encoded: &EncoderOutput,
) -> Result<Vec<f32>, ShapeError> {
    let frames = encoded.frames();
    let input = Matrix::new(encoded.as_slice(), frames, D_MODEL)?;
    let mut projection = vec![0.0; frames * JOINT];
    let output = MatrixMut::new(&mut projection, frames, JOINT)?;
    compute.pool.split(output, |range, mut part| {
        let mut product = vec![0.0; JOINT];
        for (offset, frame) in range.enumerate() {
            // Blocks of six start at frame 0 whatever the threads; only the last can hold one frame alone.
            let alone = frames % PROJECTION_BLOCK == 1 && frame + 1 == frames;
            let chains = if alone { Chains::Two } else { Chains::One };
            let x = input.row(frame).ok_or(SHAPE)?;
            matvec(compute.tier, chains, &views.weights.enc, x, &mut product)?;
            let out = part.row_mut(offset).ok_or(SHAPE)?;
            add(compute.tier, &product, &views.weights.enc_bias, out)?;
        }
        Ok(())
    })?;
    Ok(projection)
}

/// The prediction network (part 3, 4): two LSTM layers and the prediction-side joint projection, with its state
/// and the buffers one step works in.
struct Network {
    h0: Vec<f32>,
    c0: Vec<f32>,
    h1: Vec<f32>,
    c1: Vec<f32>,
    /// The prediction-side joint projection after the last step, `[640]`.
    pred: Vec<f32>,
    /// The new hidden states, swapped in once a step is complete.
    h0_next: Vec<f32>,
    h1_next: Vec<f32>,
    /// `[2560]` each: gate pre-activations and the products they are summed from.
    gates: Vec<f32>,
    product: Vec<f32>,
    other: Vec<f32>,
    /// `[640]`: the projection's product before its bias.
    projected: Vec<f32>,
}

impl Network {
    /// The zero state every chunk starts from.
    fn new() -> Network {
        Network {
            h0: vec![0.0; HIDDEN],
            c0: vec![0.0; HIDDEN],
            h1: vec![0.0; HIDDEN],
            c1: vec![0.0; HIDDEN],
            pred: vec![0.0; JOINT],
            h0_next: vec![0.0; HIDDEN],
            h1_next: vec![0.0; HIDDEN],
            gates: vec![0.0; GATES],
            product: vec![0.0; GATES],
            other: vec![0.0; GATES],
            projected: vec![0.0; JOINT],
        }
    }

    /// `step(token)`: layer 0 from `table0[token]` and the old `h0`, layer 1 from the new `h0` and the old `h1`,
    /// then `pred`. The hidden states are replaced only once the step is complete.
    fn step(&mut self, tier: Tier, views: &Views<'_>, token: usize) -> Result<(), ShapeError> {
        let weights = views.weights;
        let table = weights
            .table0
            .get(token * GATES..(token + 1) * GATES)
            .ok_or(SHAPE)?;
        matvec(
            tier,
            Chains::Two,
            &weights.w_hh0,
            &self.h0,
            &mut self.product,
        )?;
        add(tier, &self.product, table, &mut self.gates)?;
        cell(&self.gates, &mut self.c0, &mut self.h0_next);

        // (dot2(W_ih1, h0') ⊕ dot2(W_hh1, h1)) ⊕ b1: the two products first, then the bias.
        matvec(
            tier,
            Chains::Two,
            &weights.w_ih1,
            &self.h0_next,
            &mut self.product,
        )?;
        matvec(tier, Chains::Two, &weights.w_hh1, &self.h1, &mut self.other)?;
        add(tier, &self.product, &self.other, &mut self.gates)?;
        add(tier, &self.gates, &weights.b1, &mut self.product)?;
        cell(&self.product, &mut self.c1, &mut self.h1_next);

        matvec(
            tier,
            Chains::Two,
            &weights.pred,
            &self.h1_next,
            &mut self.projected,
        )?;
        add(tier, &self.projected, &weights.pred_bias, &mut self.pred)?;

        std::mem::swap(&mut self.h0, &mut self.h0_next);
        std::mem::swap(&mut self.h1, &mut self.h1_next);
        Ok(())
    }

    /// Shows `probe` the state after step `step`.
    fn record(&self, step: usize, probe: &mut dyn Probe) {
        for (part, values) in [
            (PredictionPart::H0, &self.h0),
            (PredictionPart::C0, &self.c0),
            (PredictionPart::H1, &self.h1),
            (PredictionPart::C1, &self.c1),
            (PredictionPart::Pred, &self.pred),
        ] {
            probe.record(Point::Prediction { step, part }, Value::F32(values));
        }
    }
}

/// The LSTM cell update of part 3, 4 for every unit: gates `i, f, g, o` in PyTorch's order, `c' = fma(f, c, i ⊗ g)`
/// and `h' = o ⊗ tanh(c')`. `c` is updated in place: each unit reads only its own cell.
fn cell(gates: &[f32], c: &mut [f32], h: &mut [f32]) {
    let (input, rest) = gates.split_at(HIDDEN);
    let (forget, rest) = rest.split_at(HIDDEN);
    let (candidate, output) = rest.split_at(HIDDEN);
    let units = input
        .iter()
        .zip(forget)
        .zip(candidate)
        .zip(output)
        .zip(c.iter_mut().zip(h.iter_mut()));
    for ((((&i, &f), &g), &o), (c, h)) in units {
        let (i, f, g, o) = (sigmoid(i), sigmoid(f), tanh(g), sigmoid(o));
        let next = fma(f, *c, i * g);
        *c = next;
        *h = o * tanh(next);
    }
}

/// The joint network (part 3, 5) and its buffers.
struct Joint {
    /// `[640]`: `relu(proj[t] ⊕ pred)`.
    z: Vec<f32>,
    /// `[1030]`: the product before its bias.
    product: Vec<f32>,
    /// `[1030]`: the logits, 1025 token rows then 5 durations.
    logits: Vec<f32>,
}

impl Joint {
    fn new() -> Joint {
        Joint {
            z: vec![0.0; JOINT],
            product: vec![0.0; OUTPUTS],
            logits: vec![0.0; OUTPUTS],
        }
    }

    /// `logits = dot2(joint.joint_net.2.weight, relu(projection ⊕ pred)) ⊕ joint.joint_net.2.bias`.
    fn logits(
        &mut self,
        tier: Tier,
        views: &Views<'_>,
        projection: &[f32],
        pred: &[f32],
    ) -> Result<&[f32], ShapeError> {
        add(tier, projection, pred, &mut self.z)?;
        relu_in_place(tier, &mut self.z);
        matvec(
            tier,
            Chains::Two,
            &views.weights.joint,
            &self.z,
            &mut self.product,
        )?;
        add(
            tier,
            &self.product,
            &views.weights.joint_bias,
            &mut self.logits,
        )?;
        Ok(&self.logits)
    }
}

/// The token rows of the logits, as the bias graph takes them.
fn token_rows(logits: &[f32]) -> Result<&[f32; LOGIT_ROWS], Failure> {
    logits
        .get(..LOGIT_ROWS)
        .and_then(|rows| rows.try_into().ok())
        .ok_or(Failure::Internal(SHAPE))
}

/// The first row with the largest value: scanned upward with a strict `>` from `-inf`, so a NaN never wins and
/// row 0 is the answer when nothing beats `-inf` (part 3, 5).
fn first_maximum(values: &[f32]) -> usize {
    let mut best = 0;
    let mut best_value = f32::NEG_INFINITY;
    for (row, &value) in values.iter().enumerate() {
        if value > best_value {
            best = row;
            best_value = value;
        }
    }
    best
}
