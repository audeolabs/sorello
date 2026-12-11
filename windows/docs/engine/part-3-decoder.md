# Engine specification, part 3: the decoder and biasing

Part 3 of the Windows engine's specification. Part 1
([`part-1-model-and-front-end.md`](part-1-model-and-front-end.md)) covers the export, the front end and the
tokenizer. Part 2 ([`part-2-encoder.md`](part-2-encoder.md)) covers the encoder and the shared kernels. This part
covers everything from the encoder's output to timed words: the joint's encoder-side projection, the prediction
network, the joint network, the greedy TDT loop, dictionary biasing, and how tokens become words with times. In the
code it is cited as "part 3, 8.1", meaning this document's section 8.1; [`README.md`](README.md) says what the
reference engine and the golden data are.

The arithmetic here is the reference engine's. Its decoder has two instruction tiers, AVX-512 and AVX2, and both
give the same bits. It has **no** scalar or NEON decoder, so this document defines the scalar reference as the
operation order those two tiers share. NEON (and AVX2, when it is added) must match it bit for bit. Where Sorello's
Swift decoder differs, section 11 says so. This engine follows the reference engine.

Contents: 0 Notation · 1 Where this part meets parts 1 and 2 · 2 Tensors and load-time work · 3 Encoder-side
projection · 4 Prediction network · 5 Joint network and the decision · 6 The greedy TDT loop · 7 Dictionary biasing
· 8 Arithmetic contract · 9 Tokens to timed words · 10 Worked examples · 11 Differences from Sorello's Swift
decoder · 12 Risks · 13 The golden data that pins this part · Appendix A: ln(d) table · The evidence

---

## 0. Notation

- Every value is IEEE 754 binary32 (`f32`) unless marked `f64`. Every `f32` operation rounds once, to nearest with
  ties to even. There is no flush-to-zero and no denormals-are-zero: subnormal inputs and results are kept (section
  8.4).
- `a ⊕ b`, `a ⊗ b` and `a ⊘ b` are the rounded `f32` sum, product and quotient.
- `fma(a, b, c)` is `a·b + c` rounded **once** (fused multiply-add). An operation not written as `fma` is **not**
  fused. Rust never contracts `a * b + c` on its own. Write `sorello_kernels::math::fma` (or a fused instruction in
  a SIMD tier) exactly where this document says `fma`, and nowhere else; on baseline x86-64 `f32::mul_add` calls
  the C runtime's `fmaf` (part 2, 7.2).
- `f64(x)` converts exactly. `f32(y)` rounds an `f64` to nearest even.
- Constants: `V = 1025` token rows (1024 pieces plus blank), `BLANK = 1024`, `H = 640` (prediction hidden size),
  `J = 640` (joint hidden size), `D = 1024` (encoder width), `OUT = 1030` output rows (1025 tokens, then 5
  durations), `DURATIONS = [0, 1, 2, 3, 4]`, `MAX_SYMBOLS = 10`, `SAMPLES_PER_FRAME = 1280`.

## 1. Where this part meets parts 1 and 2

| Join | This part's side, exactly |
|---|---|
| Encoder output (from part 2) | `enc`: `f32`, shape `[T][1024]`, row-major (frame-major, so frame `t`'s 1024 values are contiguous). It is the output of the **last** encoder layer's final LayerNorm (`encoder.layers.23.norm_out`). Part 2 calls this tensor `encoder_out` in golden data (part 2, section 11). |
| Frame count | `T = L(L(L(M)))`, where `M = floor(n / 160)` is the number of mel frames for `n` samples and `L(k) = 0` if `k = 0`, else `floor((k − 1) / 2) + 1`. 15 s (240 000 samples) gives `M = 1500` and `T = 188`. One recognition call takes at most 240 000 samples (ruling E5), so `T ≤ 188`. |
| Frame rate | One encoder frame is 8 mel frames: 80 ms, **1280 samples**. Encoder frame `t` maps to sample `t × 1280` from the chunk's first sample (section 9). |
| Finiteness | Before projection the engine checks that every value of `enc` is finite. If one is not, transcription fails with `Failure::NonFiniteEncoderOutput` and nothing is decoded. |
| Shared transcendental functions | The decoder uses `exp`, `sigmoid` and `tanh` (section 8.3). The encoder uses the same `exp` (softmax) and `sigmoid` (Swish, GLU). Ruling E9: there is **one** implementation of each in `sorello-kernels`, used by both. Part 2 sections 6.1–6.3 (`EXP`, `SIGMOID`, `TANH`) are that definition; section 8.3 here restates it, and every example of either text comes out of one implementation of the other (section 8.3). `tanh` is used only here. |
| Half precision | Every decoder tensor is `F16` in the kea-b export. Conversion to `f32` is exact (section 8.5). It is part 1's conversion. The decoder adds none of its own. |
| Integer arithmetic | None. The decoder is all floating point: no quantisation, no INT8. |
| Tokens out | A list of `(token, frame)` pairs, `token` in `0..1024` (never blank), `frame` in `0..T`, in emission order. Part 1's tokenizer turns token ids into text. Section 9 turns them into Sorello's timed words. |

## 2. Tensors and load-time work

### 2.1 Tensors read

All are read through part 1's tensor reader. Each must have exactly this shape. A tensor may be `F16` or `F32`.
kea-b stores all of them as `F16` (the header of the pinned kea-b-0.1 export says so, and has no duplicate keys).
The decoder is the same whatever weight format the encoder uses.

| Name | Shape | Role |
|---|---|---|
| `decoder.prediction.embed.weight` | `[1025, 640]` | Token embedding. Row 1024 (blank) must be all zeros. |
| `decoder.prediction.dec_rnn.lstm.weight_ih_l0` | `[2560, 640]` | LSTM layer 0, input weights |
| `decoder.prediction.dec_rnn.lstm.weight_hh_l0` | `[2560, 640]` | LSTM layer 0, recurrent weights |
| `decoder.prediction.dec_rnn.lstm.bias_ih_l0` | `[2560]` | LSTM layer 0, input bias |
| `decoder.prediction.dec_rnn.lstm.bias_hh_l0` | `[2560]` | LSTM layer 0, recurrent bias |
| `decoder.prediction.dec_rnn.lstm.weight_ih_l1` | `[2560, 640]` | LSTM layer 1, input weights |
| `decoder.prediction.dec_rnn.lstm.weight_hh_l1` | `[2560, 640]` | LSTM layer 1, recurrent weights |
| `decoder.prediction.dec_rnn.lstm.bias_ih_l1` | `[2560]` | LSTM layer 1, input bias |
| `decoder.prediction.dec_rnn.lstm.bias_hh_l1` | `[2560]` | LSTM layer 1, recurrent bias |
| `joint.enc.weight` | `[640, 1024]` | Encoder-side joint projection |
| `joint.enc.bias` | `[640]` | |
| `joint.pred.weight` | `[640, 640]` | Prediction-side joint projection |
| `joint.pred.bias` | `[640]` | |
| `joint.joint_net.2.weight` | `[1030, 640]` | Joint output: rows 0..1025 are tokens, rows 1025..1030 are durations 0..4 |
| `joint.joint_net.2.bias` | `[1030]` | |

Matrices are row-major `[rows][cols]`, as PyTorch stores them. LSTM matrices hold four gate blocks of 640 rows in
PyTorch order: rows `0..640` input gate `i`, `640..1280` forget gate `f`, `1280..1920` cell candidate `g`,
`1920..2560` output gate `o`. So gate `q` of unit `u` is row `q·640 + u`.

Load-time checks, each a load error:

- every shape above;
- the vocabulary from the embedding (1025) is the tokenizer's 1024 pieces plus one, and `joint.enc.weight` has 1024
  columns (the encoder's width);
- **every value of embedding row 1024 is zero** ("blank embedding row is not zero"). The prediction network's start
  symbol is a zero input, and the decoder feeds the blank row for it.

The decoder-related model-config values that part 1's manifest check must enforce: `/decoder/blank_as_pad = true`,
`/decoder/vocab_size = 1024`, `/decoder/prednet/pred_hidden = 640`, `/decoder/prednet/pred_rnn_layers = 2`,
`/joint/jointnet/joint_hidden = 640`, `/joint/jointnet/activation = "relu"`, `/joint/num_extra_outputs = 5`,
`/joint/num_classes = 1024`, `/decoding/durations = [0, 1, 2, 3, 4]`, `/decoding/model_type = "tdt"`,
`/decoding/greedy/max_symbols = 10`, and `/decoding/strategy` is `"greedy"` or `"greedy_batch"`.

### 2.2 Values derived once per model

Two bias tables are computed when the model loads. Their rounding differs, and the difference is part of the
contract.

**`table0[tok][r]`**, `tok` in `0..1025`, `r` in `0..2560`: the whole input side of LSTM layer 0 for token `tok`,
gate row `r`:

```
s    = Σ_{i = 0..640, ascending} f64(W_ih0[r][i]) · f64(embed[tok][i])     (f64, a running sum from 0)
bias = f64(b_ih0[r]) + f64(b_hh0[r])                                       (f64)
table0[tok][r] = f32(s + bias)                                             (one rounding to f32)
```

All arithmetic is `f64` and is rounded to `f32` once at the end. Because the inputs are `F16`, every product is
exact in `f64`. For the pinned kea-b weights, all 2 624 000 values equal the exactly rounded `f32` of the exact
sum, as an exact integer computation shows (section 10.6; the engine's tests repeat it for every value). So the
order of the `f64` sum cannot change a bit for this model. Keep the ascending order anyway. The sign of a zero
result does not matter (section 8.4).

Row `table0[1024]` (blank) is therefore `f32(f64(b_ih0[r]) + f64(b_hh0[r]))`, since the blank embedding is zero.

**`b1[r]`**, `r` in `0..2560`: `b1[r] = b_ih1[r] ⊕ b_hh1[r]`, an `f32` addition. This is **not**
done in `f64`.

`table0` is `1025 × 2560 × 4` bytes, 10.5 MB. Precomputing it is the contract's arithmetic, not an optimisation:
computing layer 0's input side at run time in `f32` can give different bits. If memory matters more, computing a
row on demand in `f64` gives the same values.

### 2.3 Weight storage

The reference engine can keep the six large matrices (`W_hh0`, `W_ih1`, `W_hh1`, `joint.pred.weight`,
`joint.joint_net.2.weight`, `joint.enc.weight`) as `f16` or `f32` in memory; its dictation uses `f16`. The values
are `f16` in the export either way, so both storages give identical bits. `table0`, `b1` and the four other bias
vectors are always `f32`.

This engine packs the six matrices once at load (`sorello_kernels::dense::PackedMatrix`, ruling E29), in strips of
columns, and on AArch64 holds a matrix in binary16 when every value of it is finite and exactly a binary16 value,
widening each exactly before its multiply-add. The layout is the kernel's own; it cannot change a result.

## 3. Encoder-side joint projection

Computed once per chunk, for all `T` frames, before decoding starts:

```
proj[t][j] = dot_t(joint.enc.weight[j][0..1024], enc[t][0..1024]) ⊕ joint.enc.bias[j]     t in 0..T, j in 0..640
```

**The dot product's order depends on the frame's position**, which is a quirk of the reference engine's kernels
that has to be reproduced. Frames are taken in blocks of six: block `b` holds frames `6b .. min(6b + 6, T)`.

- If the frame's block holds **exactly one** frame (only the last block when `T mod 6 = 1`, including `T = 1`),
  `dot_t` is the **two-chain** dot product (section 8.1).
- Otherwise `dot_t` is the **one-chain** dot product: a single fused chain over `i = 0..1024` ascending.

For `T = 188` (a full 15 s chunk), `188 mod 6 = 2`, so every frame uses one chain. For `T = 13`, frame 12 uses two
chains and frames 0–11 use one. The blocks start at multiples of six from frame 0, whatever the thread count.
Ruling E6 makes this rule normative: the reference engine's bits depend on it (for `synth(13, 1)` on kea-b-0.1 it
changes 609 of frame 12's 640 values, section 10.6).

`proj` is `f32 [T][640]`. The reference engine pads each row to 640 (already a multiple of 64). Padding has no
observable effect.

## 4. Prediction network

State: `h0, c0, h1, c1`, each `f32[640]`, all **zero** at the start of every chunk. The output is `pred`,
`f32[640]` (called `g` in the reference engine), the prediction-side joint projection.

`step(tok)` runs for the start symbol and after each non-blank emission:

**Layer 0.** For every gate row `r` in `0..2560`:

```
pre0[r] = dot2(W_hh0[r], h0) ⊕ table0[tok][r]
```

Then, for every unit `u` in `0..640`, apply the cell update (below) with `pre0` to `c0[u]`, giving `h0'[u]`.

**Layer 1.** For every gate row `r`:

```
pre1[r] = ( dot2(W_ih1[r], h0') ⊕ dot2(W_hh1[r], h1) ) ⊕ b1[r]
```

Bracketing matters: the two dot products are added first, then the bias. Apply the cell update with `pre1` to
`c1[u]`, giving `h1'[u]`. Layer 1 reads the **new** `h0'` and the **old** `h1`.

**Cell update** for unit `u` with pre-activations `pre` and cell `c`:

```
i  = sigmoid(pre[u])
f  = sigmoid(pre[640 + u])
gg = tanh(pre[1280 + u])
o  = sigmoid(pre[1920 + u])
c_new = fma(f, c[u], i ⊗ gg)        (i·gg is rounded first, then fused into f·c + that)
h_new = o ⊗ tanh(c_new)
```

Store `c[u] = c_new` and `h'[u] = h_new`.

**Projection.** For every `j` in `0..640`:

```
pred[j] = dot2(joint.pred.weight[j], h1') ⊕ joint.pred.bias[j]
```

Then `h0 ← h0'` and `h1 ← h1'`. The new state replaces the old only after a step is complete. A step's inputs are
the previous step's `h0` and `h1`. The reference engine double-buffers them, and an implementation may update in
place only if it reads nothing it has already overwritten. `c0` and `c1` are read and written per unit, so updating
them in place is fine.

**Start.** Before the first decision, `step(1024)` (blank) runs on the zero state. Its layer-0
input side is `table0[1024]`, the summed biases.

## 5. Joint network and the decision

At frame `t`, with the current `pred`:

```
z[j]      = relu(proj[t][j] ⊕ pred[j])                         j in 0..640
logit[r]  = dot2(joint.joint_net.2.weight[r], z) ⊕ joint.joint_net.2.bias[r]     r in 0..1030
```

`relu(s)` is `s` if `s > 0`, else `+0.0`. This is x86 `maxps(s, 0)`: NaN gives `+0.0`, and `−0.0` gives `+0.0`.
On NEON, write it as compare-and-select, not `vmaxq_f32`, which returns NaN for a NaN input. NaN cannot reach it
when the encoder output is finite, but the rule keeps the tiers identical regardless. Section 8.4 explains why the
sign of zero cannot change a later result.

**Token.** Unbiased: the **first** row `r` in `0..1025` with the largest `logit[r]`, scanning upward with a
strict `>` from an initial best of `−∞` and best row 0. A NaN logit never wins. If no logit beats `−∞`, the token
is 0. Biased: see section 7.4.

**Duration.** The first row `k` in `0..5` with the largest `logit[1025 + k]`, scanning the same way, from initial
`−∞` and `k = 0`. The duration is `DURATIONS[k] = k`. The duration is never biased.

Threads in the reference engine each take a contiguous range of rows and reduce their maxima in thread order with
strict `>`. That is exactly the global first-maximum above. Any partitioning that keeps first-maximum semantics is
correct.

## 6. The greedy TDT loop

Given `proj` (`T` frames), the bias graph or none, and the state after the start step:

```
frame = 0; last_frame = none; symbols = 0; bias_state = ROOT; emitted = []
while frame < T:
    if the call's cancellation flag is set: fail with the engine's cancelled error   (ruling E7)
    decide (token, duration) at `frame` (section 5, with section 7's rule if there is a graph)
    advance = 1 if (token == BLANK and duration == 0) else duration
    if token != BLANK:
        symbols = symbols + 1 if last_frame == frame else 1
        last_frame = frame
        append (token, frame) to emitted
        bias_state = goto(bias_state, token)          (graph only; section 7.3)
        step(token)                                   (section 4: new pred for the next decision)
        if advance == 0 and symbols >= MAX_SYMBOLS: advance = 1
    frame = frame + advance
return emitted
```

Consequences a test can observe:

- A blank with duration 0 still advances one frame. A blank never runs the prediction network and never moves the
  bias state.
- A non-blank token with duration 0 stays on the frame, so the next decision is on the same frame with the new
  `pred`. At most `MAX_SYMBOLS = 10` non-blank tokens are emitted on one frame. The tenth one forces an advance of
  1 if its duration was 0.
- A non-blank token with duration `d > 0` jumps `d` frames, possibly past `T`. The loop then ends. Frames jumped
  over are never decided.
- The loop ends when `frame >= T`. `T = 0` emits nothing (the start step still runs, unobservably).
- Each token's time is the frame it was **decided** at, `(token, frame)`. There is no other per-token time.
- **Cancellation (ruling E7).** The flag is read before **every** decision, so at every frame and at every symbol
  step on a frame, as Swift's `check()` is (the shared `decode` loop in `SpeechCore.swift`). When it is set,
  decoding stops at once and the call fails with the cancelled error; the tokens emitted so far are discarded, and
  no words are produced. A cancelled decode never returns a partial result. The flag is not read inside a decision
  (the joint and `step` run to completion), nor during the projection of section 3, which is bounded by `T ≤ 188`.
  The reference engine has no cancellation here; it is Sorello's addition and changes no bit of an uncancelled
  decode.

The order of the bias update and `step` does not matter, because they touch different state. The reference engine's
two decoders do them in opposite orders.

## 7. Dictionary biasing

The contract is `docs/dictionary/DESIGN.md` §1.2 (graph and decision) and §3.1 (decoder hook), held by the shared
vectors `graph` and `decision` in `Tests/Vectors/dictionary-vectors.json`. This section states it at the level the
decoder needs. All 65 `graph` and `decision` cases agree with it (section 10.5).

### 7.1 What the decoder is given

An immutable **bias graph** built from a dictionary snapshot, or nothing. `sorello-dictionary` builds it. Its
contract (`windows/ARCHITECTURE.md`, section 6, "The dictionary") gives the engine
`PreparedDictionary::graph() -> Option<&BiasGraph>`, `graph.decide(state, logits: &[f32; 1025]) -> token` (section
7.4's rule) and `graph.step(state, token) -> Step { state, bonus }` (section 7.3). This section is the arithmetic
behind those calls. In this section's terms:

- `ROOT` is the initial state;
- `goto(state, token)` is `step(state, token).state`, for a non-blank token;
- `bonus(state, token)` is `step(state, token).bonus`, which is `bonus_of(goto(state, token))`.

The graph is shared read-only. The decoder keeps its own state (`bias_state`, one `u32`) per decode, starting at
`ROOT` for each chunk. **A graph with no phrases, or no graph at all, takes the unbiased path exactly** (DESIGN
§1.2). Since an `f32`-to-`f64` conversion preserves order, an empty graph through the biased path would give the
same tokens anyway.

Which phrases go in is the dictionary's business (DESIGN §1.2 "Surfaces and phrases", §1.3 BPE encoding;
sounds-like spellings, DESIGN §3.7, are not in v0, ruling E10). Phrase order does not change the graph.

### 7.2 The graph

An Aho-Corasick automaton over token ids:

1. **Validate.** Every phrase is non-empty, every token is in `0..1024`, every strength is finite and `> 0`.
   Otherwise construction fails.
2. **Trie.** Insert each phrase from the root, creating states as needed. For every state on the phrase's path,
   including the last, set `σ(state) = max(σ(state), f64(strength))`. `σ(ROOT) = 0`. A duplicate phrase keeps its
   largest strength through this max.
3. **Failure links and scores, breadth-first from the root**, children of each state in ascending token order (the
   order cannot change a result). For child `c` of state `s` on token `t`, at depth `d(c) = d(s) + 1`:
   - `fail(c) = ROOT` if `s = ROOT`, else `goto(fail(s), t)`;
   - `own(c) = σ(c) × (1.0 + 3.0 × ln(d(c)))` in `f64`, with `ln(d)` from Appendix A. The operations are the `f64`
     product `3.0 × ln d`, then `1.0 +` that, then `σ ×` that, each rounded to nearest;
   - `score(c) = max(own(c), score(fail(c)))`, with `score(ROOT) = 0`;
   - `bonus_of(c) = f32(1.414 × score(c))`, the `f64` product rounded once to `f32`.

   Constants: α = 1.414, C = 1.0, D = 3.0, all `f64`.
4. **`goto(s, t)`.** Walk `s, fail(s), fail(fail(s)), …`. Return the child on `t` of the first state that has one.
   If none does, including the root, return `ROOT`.

`bonus_of(ROOT) = 0`, so a token whose `goto` reaches the root earns nothing.

### 7.3 State across steps

- A non-blank emission moves the state: `bias_state = goto(bias_state, token)`.
- A blank keeps it. Blank decisions in between do not break a phrase: in the vector "G4", path `[1, blank]` and
  token 2 still continue phrase `[1, 2]`.
- The state resets only by failing over to the root. It carries over nothing between chunks.

### 7.4 The biased decision

At every decision, with the state as it is **before** that decision:

```
score[r] = f64(logit[r]) + f64(bonus(bias_state, r))     r in 0..1024   (f64 addition, rounded to nearest)
score[1024] = f64(logit[1024])                                         (blank earns nothing)
token = first r in 0..1025 with the largest score, strict > from −∞, start r = 0
```

The addition is in `f64` so that a bonus cannot round two `f32` logits into a tie. The vector "f64 sum breaks a tie
f32 would make" pins this. The duration is chosen from the `f32` logits as in section 5.

Bonuses are recomputed from the current state at every decision. A state's bonuses can be cached. A correct
shortcut, the one Swift uses: the biased winner is either the unbiased first-maximum or a token that has a trie
edge from a state on `bias_state`'s failure chain. Ties among those must still resolve to the lowest row.

### 7.5 A limit on phrase length

Ruling E8 settles this. `ln(d)` in section 7.2 is read from a fixed table of the correctly rounded `f64` values
for `d = 1..256` (Appendix A), never from the platform's `log`. The table belongs to `sorello-dictionary`, which
builds the graph; the engine never computes `ln`. `BiasGraph::new` **fails** when any phrase has more than 256
tokens, as it fails for an empty phrase, so a depth above 256 never exists.

That limit cannot be reached by a valid entry. A phrase has at most 201 tokens: an entry's text has at most 100
scalars; `fold` at most doubles that (U+0130 is the only scalar whose full lowercase mapping has two scalars, and
none has more); `upper1` adds at most two (U+0390 maps to three); every vocabulary piece covers at least one
scalar, since a surface that needs `<unk>` is skipped; and the leading U+2581 adds one. On macOS, `log` gives the
table's value for every `d` in `1..=320`, so the table changes no bonus that Swift or the reference engine
computes.

## 8. Arithmetic contract

### 8.1 Dot products

`k` is 640 or 1024 here, always even. Accumulators start at `+0.0`.

- **`dot2(w, x)`, two chains**: `e = fma(w[i], x[i], e)` for even `i = 0, 2, 4, …` ascending, and `o = fma(w[i],
  x[i], o)` for odd `i = 1, 3, 5, …` ascending, then `e ⊕ o`. For odd `k`, the last index is even and goes to `e`.
- **`dot1(w, x)`, one chain**: `a = fma(w[i], x[i], a)` for `i = 0..k` ascending.

Used where:

| Product | k | Order | Then |
|---|---|---|---|
| LSTM layer 0, `W_hh0 · h0` | 640 | `dot2` | `⊕ table0[tok][r]` |
| LSTM layer 1, `W_ih1 · h0'` and `W_hh1 · h1` | 640 | `dot2` each | sum the two, then `⊕ b1[r]` |
| `joint.pred.weight · h1'` | 640 | `dot2` | `⊕ joint.pred.bias[j]` |
| `joint.joint_net.2.weight · z` | 640 | `dot2` | `⊕ joint.joint_net.2.bias[r]` |
| `joint.enc.weight · enc[t]` | 1024 | `dot1`, or `dot2` for a lone frame in a block of six (section 3) | `⊕ joint.enc.bias[j]` |
| `table0` (load time) | 640 | `f64` running sum, ascending | `f64` bias, then one rounding |

The multiply is always `f32 × f32`. With `f16` storage, the weight is converted to `f32` exactly before the `fma`.
Never multiply in half precision.

What makes NEON, AVX2 and scalar agree: each output is its own chain of fused operations, in an order that does not
depend on vector width. A 4-lane NEON register holds 4 outputs, not 4 terms of one output. Each output's even and
odd chains are separate registers, combined once at the end. That is what AVX-512 and AVX2 do: 16 or 8 outputs per
register, two registers per group of outputs. **Never** reduce across lanes for these products, and never split
`k` into more than the two chains.

### 8.2 Element-wise operations

- `relu(proj ⊕ pred)`: section 5.
- LSTM cell: section 4. One `fma` (`c_new`), every other operation rounded on its own.
- The biased score: an `f64` addition (section 7.4).
- Argmax: comparisons only, no arithmetic.

### 8.3 Transcendental functions

These are Cephes-style single-precision functions. The bit patterns
in the tables are the `f32` constants exactly as stored. The decimal forms are the source's literals.

Ruling E9: these are part 2's `EXP`, `SIGMOID` and `TANH` (part 2, sections 6.1–6.3), one implementation in
`sorello-kernels`. The two documents give the same constants, the same operations in the same order and the same
NaN and zero behaviour; every example value in part 2's section 8.3 and in section 10.1 here comes out of one
implementation of either text.

**`exp(x)`**

1. Clamp: `x = min(max(x, −87.3), 88.3)`, with x86 semantics: `max(a, b)` returns `b` unless `a > b`, and
   `min(a, b)` returns `b` unless `a < b`. A NaN input therefore becomes −87.3. On NEON, use compare-and-select,
   not `vmaxq`/`vminq`, which propagate NaN.
2. `n = round_ties_even(x ⊗ LOG2E)`. The product is rounded to `f32` first, then rounded to an integral `f32`,
   ties to even (`_MM_FROUND_TO_NEAREST_INT`; NEON `vrndnq_f32`; Rust `f32::round_ties_even`). After the clamp,
   `n` is in `−126..=127`.
3. `r = fma(−n, C1, x)`, then `r = fma(−n, C2, r)`. This is Cody–Waite: x86 `fnmadd(n, C, x)` computes
   `−(n·C) + x`, rounded once.
4. `p = P0`, then `p = fma(p, r, Pk)` for `k = 1..5` in order.
5. `y = fma(p, r ⊗ r, r ⊕ 1.0)`. Both `r ⊗ r` and `r ⊕ 1.0` are rounded before the `fma`.
6. Result `y ⊗ 2ⁿ`, where `2ⁿ` is the `f32` with bit pattern `(n + 127) << 23` (exact, since `n ≥ −126`). The
   product rounds once and may be subnormal. AVX-512's `scalef(y, n)` gives the same bits.

| Constant | Literal | Bits |
|---|---|---|
| clamp low | −87.3 | `0xc2ae999a` |
| clamp high | 88.3 | `0x42b0999a` |
| LOG2E | `std::f32::consts::LOG2_E` | `0x3fb8aa3b` |
| C1 | 0.693_359_4 | `0x3f318000` (exactly 0.693359375) |
| C2 | −2.121_944_4e-4 | `0xb95e8083` |
| P0 | 1.987_569_1e-4 | `0x39506967` |
| P1 | 1.398_199_9e-3 | `0x3ab743ce` |
| P2 | 8.333_452e-3 | `0x3c088908` |
| P3 | 4.166_579_6e-2 | `0x3d2aa9c1` |
| P4 | 1.666_666_5e-1 | `0x3e2aaaaa` |
| P5 | 5e-1 | `0x3f000000` |

**`sigmoid(x)`** = `1.0 ⊘ (1.0 ⊕ exp(0.0 − x))`. It is a true IEEE division, never a reciprocal estimate. The
`0.0 − x` form gives `+0.0` for `x = +0.0`, where negation would give `−0.0`. `exp` gives the same result for both.

**`tanh(x)`**

1. `ax = |x|` (clear the sign bit). `z = x ⊗ x`.
2. `p = T0`, then `p = fma(p, z, Tk)` for `k = 1..4` in order.
3. `small = fma(p ⊗ z, x, x)`. Here `p·z` is rounded first.
4. `e = exp(ax ⊕ ax)`. `big = 1.0 − (2.0 ⊘ (e ⊕ 1.0))`, each operation rounded. Then OR `x`'s sign bit into `big`.
   `big ≥ 0`, so this negates it for negative `x`, and gives `−0.0` for `big = +0.0` with `x < 0`.
5. Result: `small` if `ax < 0.625` (an ordered comparison, false for NaN), else `big`. Both branches are always
   computed. Only the selection depends on `ax`.

| Constant | Literal | Bits |
|---|---|---|
| T0 | −5.704_988_7e-3 | `0xbbbaf0ea` |
| T1 | 2.063_909e-2 | `0x3ca9134f` |
| T2 | −5.373_971_6e-2 | `0xbd5c1e2d` |
| T3 | 1.333_144_2e-1 | `0x3e088393` |
| T4 | −3.333_328e-1 | `0xbeaaaa99` |
| switch point | 0.625 | `0x3f200000` |

Accuracy, as a sanity check for a transcription error (not the contract, which is bits): over `x = −20..20` in
steps of 5e-4, the maximum relative error of `exp` is 1.14e-7, the maximum absolute error of `sigmoid` is 8.8e-8,
and that of `tanh` is 6.6e-8. Expected values: `sigmoid(200) = 1`, `sigmoid(−200)` is a positive subnormal, and
`tanh(±50) = ±1` (section 10.1).

### 8.4 What every tier must do alike

- binary32 with round-to-nearest-even for `⊕ ⊗ ⊘` and `fma`. `fma` is a real fused operation: NEON
  `vfmaq_f32`/`vfmsq_f32`, x86 `vfmadd*`/`vfnmadd*`, or the kernels' exact software `fma_portable`.
- **No flush-to-zero or denormals-are-zero.** Do not set MXCSR.FTZ/DAZ or FPCR.FZ. The defaults on Windows for
  x64 and ARM64 are expected to have them off; that has not been seen on Windows yet. Subnormals occur:
  `sigmoid(−100)`.
- The sign of zero is never observable downstream. A `±0` difference changes no `fma`, sum, product with a finite
  non-zero value, comparison or argmax result here. The rules above still say which zero each operation gives, so
  the tiers agree on zeros too.
- `f16 → f32` is exact (section 8.5). F16C `vcvtph2ps`, NEON `vcvt_f32_f16` and the scalar routine all agree,
  including on subnormal `f16`.
- Results must not depend on the thread count. Every output is computed by exactly one thread with the order
  above, and the argmax is the global first maximum.

### 8.5 `f16` to `f32`

From the 16 bits `h`: sign `s = h >> 15`, exponent `e = (h >> 10) & 31`, mantissa `m = h & 1023`.

- `e = 0, m = 0`: signed zero.
- `e = 0, m ≠ 0`: subnormal, value `(−1)^s · m · 2^−24`, a normal `f32`.
- `e = 31, m = 0`: signed infinity. `e = 31, m ≠ 0`: NaN. A finite export has neither.
- otherwise `(−1)^s · (1024 + m) · 2^(e − 25)`.

Examples: `0x3c00 → 1.0`, `0xc000 → −2.0`, `0x0001 → 2^−24`, `0x7bff → 65504.0`.

## 9. Tokens to timed words

The chunker (`sorello-chunk`) needs words with **start** samples. That is the whole of Sorello's contract: the
`HeardWord` type has a text and a start, and the seam logic and settling use only starts (the Mac's
ARCHITECTURE.md, section 5, "Progress"; `TranscriptAssembler` in `Sources/SpeechEngine/SpeechCore.swift`). Nothing
in the Mac contract needs an end time, and this engine produces none.

The decoder's output is only the `(token, frame)` list. Turning it into words is `sorello-chunk`'s job (its
contract, "Words from tokens", is in `windows/ARCHITECTURE.md`; part 1, 3.4 points to it). This section restates
the rule once more, because it is where token times become sample times. If this text and the chunk contract ever
disagree, the chunk contract and its vectors win.

The rule (Swift's `SpeechCore.words`, in `Sources/SpeechEngine/SpeechCore.swift`), pinned by the `words` section of
`Tests/Vectors/chunking-vectors.json` (11 cases):

- Input: the emitted `(token, frame)` list, the vocabulary (1024 pieces, id = index), and `offset`, the chunk's
  first sample. If any token id is outside the vocabulary, fail with an invalid-model-output error.
- Keep a current word (initially empty) and its start. For each token in order, take its piece and:
  1. replace every U+2581 by U+0020, **except** one whose next scalar in the piece has
     `Grapheme_Cluster_Break = Extend` (a combining mark, a variation selector, an emoji modifier). A following
     ZWJ, spacing mark or a preceding prepended mark does **not** stop the replacement;
  2. split the result into **extended grapheme clusters**, per piece. Clusters never span two tokens. Then, for
     each cluster:
     - if the cluster's **first scalar** has the Unicode `White_Space` property, it separates words: end the
       current word if it is non-empty. The whole cluster is dropped, including any mark it carries;
     - otherwise, if the current word is empty, set its start to `offset + frame × 1280`, where `frame` is this
       token's frame. Then append the cluster.
- At the end, a non-empty current word is a word.
- `<unk>` (id 0) is the literal text `<unk>`. A lone U+2581 piece (id 819 in kea-b) is a boundary. A punctuation
  piece such as `,` (id 839) joins the word before it, but after a lone U+2581 it is a word of its own (vector
  "punctuation piece is a word"). A U+2581 followed by a combining mark stays as text (vector "space before a
  combining mark").

These semantics are Swift's, as running it shows: `replacingOccurrences(of: "▁", with: " ")` turns
`"▁\u{200D}a"` into `[" \u{200D}"] ["a"]`, `"▁\u{903}"` into `[" \u{903}"]` and `"\u{600}▁a"` into
`["\u{600} "] ["a"]`, and leaves `"▁\u{301}"` and `"▁\u{FE0F}"` alone. So the replacement is **not** decided per
grapheme cluster: a cluster `"▁\u{200D}"` is replaced although it is not a lone U+2581. `Character.isWhitespace`
tests the cluster's first scalar: true for `" \u{301}"`, `" \u{200D}"`, U+00A0, U+2028, U+0085 and CR LF; false
for `"\u{600} "`, U+200B and U+001C. The Rust needs `unicode-segmentation` for the clusters and the
`Grapheme_Cluster_Break` property. `char::is_whitespace` is Unicode `White_Space`. No piece of kea-b's
vocabulary contains a mark, a format character or a U+2581 after its first scalar, so for this model the rule
reduces to "a lone U+2581 piece, or a leading U+2581, is a boundary"; the exceptions are pinned by the vectors.

**The text (ruling E3).** The chunk's text is its words joined by single U+0020 spaces, as Sorello's Swift engine
makes it, and nothing more: no space is removed before punctuation. That is **not** the reference engine's text
(the SentencePiece decode, then one space removed before vocabulary punctuation, part 1 section 3.5). The two
differ for `▁ ,` ("a ," here, "a," in the reference engine) and for `<unk>` (" ⁇ " in the reference engine). The
Windows engine produces the Swift text, so the same dictation gives the same text in both of Sorello's apps.

## 10. Worked examples

All values come from two programs written independently, one from this document and one from the reference
engine's source. They agree on every value in sections 10.1–10.5, and on every section 10.6 value. The reference
engine's own decoder, run on x86-64 on section 10.6's synthetic frames (the golden `decoder_synth` sets, section
13A), gives the same start-step and projection values bit for bit (ruling E16), and the engine's tests compare
every recorded value of those runs.

### 10.1 Transcendental functions (input bits → output bits)

| x | bits | exp | sigmoid | tanh |
|---|---|---|---|---|
| 0 | `0x00000000` | `0x3f800000` | `0x3f000000` | `0x00000000` |
| 1 | `0x3f800000` | `0x402df854` | `0x3f3b26a8` | `0x3f42f7d6` |
| −1 | `0xbf800000` | `0x3ebc5ab2` | `0x3e89b2b1` | `0xbf42f7d6` |
| 0.5 | `0x3f000000` | `0x3fd3094c` | `0x3f1f597f` | `0x3eec9a9f` |
| 0.625 (big branch) | `0x3f200000` | `0x3fef22af` | `0x3f26bf32` | `0x3f0dfa40` |
| −0.625 | `0xbf200000` | `0x3f0906e5` | `0x3eb2819d` | `0xbf0dfa40` |
| 0.62499994 (small branch) | `0x3f1fffff` | `0x3fef22ae` | `0x3f26bf32` | `0x3f0dfa3f` |
| 3 | `0x40400000` | `0x41a0af2e` | `0x3f73dbe6` | `0x3f7ebbe9` |
| −10 | `0xc1200000` | `0x383e6bce` | `0x383e6998` | `0xbf800000` |
| 20 | `0x41a00000` | `0x4de75844` | `0x3f800000` | `0x3f800000` |
| 88 | `0x42b00000` | `0x7ef882b7` | `0x3f800000` | `0x3f800000` |
| −87 | `0xc2ae0000` | `0x00b33687` | `0x00b33687` | `0xbf800000` |
| 100 (clamped) | `0x42c80000` | `0x7f27ba46` | `0x3f800000` | `0x3f800000` |
| −100 (clamped) | `0xc2c80000` | `0x0084c38b` | `0x0030d752` (subnormal) | `0xbf800000` |
| 0.001 | `0x3a83126f` | `0x3f8020c9` | `0x3f001062` | `0x3a83126c` |

### 10.2 Rounding ties in `exp`

For `x = 0x3fddce9e` (1.732868), `x ⊗ LOG2E` is exactly 2.5, so ties-to-even gives `n = 2`. Likewise
`x = 0xbeb17218` gives −0.5 (`n = −0`) and `x = 0x3f851592` gives 1.5 (`n = 2`). The results are `0x40b504f3`,
`0x3f3504f3` and `0x403504f3`. Rounding half away from zero would give the same bits at these three points, because
the polynomial covers both neighbouring `r`. Ties-to-even is still the rule, and an implementation should use it,
not count on that.

### 10.3 Reduction order

`w = [1, 1e8, −1e8, 3, 0.5]`, `x = [1, 1, 1, 1, 1]`:

- `dot2`: even chain `1 → 1 − 1e8 = −1e8 → −1e8 + 0.5 = −1e8`, odd chain `1e8 → 1e8 + 3 = 1e8`, sum **0**.
- `dot1`: `1 → 1e8 → 0 → 3 → 3.5`, **3.5**.

The same products give 0 and 3.5. That is why the lone-frame rule in section 3 matters.

### 10.4 One LSTM cell

With gate pre-activations `(i: 0, f: 0, g: 0.5, o: 0)` and `c = 1`: `i = f = o = 0x3f000000` (0.5),
`gg = tanh(0.5) = 0x3eec9a9f`, `i ⊗ gg = 0x3e6c9a9f`, `c_new = fma(0.5, 1, 0x3e6c9a9f) = 0x3f3b26a8` (0.7310586),
`tanh(c_new) = 0x3f1faba0`, and `h_new = 0.5 ⊗ 0x3f1faba0 = 0x3e9faba0`.

### 10.5 Bias graph and decision

All 56 `graph` steps and all 9 `decision` cases of `Tests/Vectors/dictionary-vectors.json` agree with section 7, to
the bit for bonuses. For example, phrase `[1, 2, 3]` at strength 1 gives bonuses `0x3fb4fdf4` (1.414),
`0x408b56ad` (4.3543305) and `0x40c260c6` (6.0743132).

### 10.6 The real decoder (kea-b-0.1, the pinned export)

From `kea-b-0.1/compat/export.safetensors` (SHA-256 `ec05526e…dfc4995`, ruling M1). Every one of the 15 decoder
tensors differs from Kea-B 0.0's, so values computed from Kea-B 0.0 (an earlier draft of this section had them)
do not apply.

- The blank embedding row is all zero.
- `table0`: in all 1025 × 2560 values, every partial `f64` sum is exact (a two-sum error term of zero at every
  addition), so the result is the exactly rounded `f32` of the exact sum whatever the order.
- Start step (`step(1024)` on the zero state): `pred[0..4] = 0xbd631fd0 0x3e78ded3 0xbd33f02c 0x3d4b52e6`,
  `h0[0..2] = 0x3cd320a2 0xbcd7db88`, `c0[0..2] = 0x3d2f94bb 0xbd3182f4`, `h1[0..2] = 0xbd7a56be 0xbca62efa`,
  `c1[0..2] = 0xbe6979c4 0xbd390a08`.
- Synthetic encoder output `synth(T, seed)`: one xorshift64 state `s = seed`, and for each value in row-major
  order, `s ^= s << 13; s ^= s >> 7; s ^= s << 17` (wrapping, u64), then value `((f32(s >> 40) ⊘ 16777216) ⊗ 3) ⊕
  (−1.5)`. (`s >> 40` is below 2^24, so its conversion is exact. For these small seeds the first value is exactly
  −1.5.)
  - `T = 13, seed = 1`: `proj[0][0] = 0x4069f093`, `proj[0][1] = 0x40af9a95`, `proj[12][0] = 0xbf1b6ecc` (frame 12
    is a lone frame, so `dot2`; with `dot1` 609 of its 640 values would differ). The first three decisions are
    blank with duration 1 (blank logits `0x43ed52fa`, `0x43dc391c`, `0x43cb1970`). 13 decisions, nothing emitted.
  - `T = 40, seed = 7`: `proj[0][0] = 0xbff6d24d`, `proj[0][1] = 0x40d2c033`, `proj[39][0] = 0x40d73490`.
    Decisions: blank, duration 2 at frame 0; blank, **duration 0** at frame 2 (so the advance is 1); blank,
    duration 2 at frame 3. 31 decisions, nothing emitted.
  - `T = 188, seed = 3`: `proj[0][0] = 0xbd4962d8`, `proj[0][1] = 0x40b2c145`, `proj[187][0] = 0xc043a009`.
    181 decisions, 44 emissions `(token, frame)`: `(819, 103)`; `(857, 111)` ×10; `(833, 117)` ×10;
    `(857, 128)`; `(821, 140)`; `(857, 140)`; `(826, 165)` ×5; `(819, 178)` ×10; `(841, 181)` ×2; `(841, 185)`;
    `(819, 185)`; `(841, 185)`. Frames 111, 117 and 178 exercise the 10-symbol cap.
  - An `f64` reference decode (everything in `f64` with the platform's `exp` and `tanh`) gives the same emissions
    in all three cases. The smallest top-two token-logit gaps are 10.57, 0.568 and 0.177.

Noise this far from speech gives logits in the hundreds. These frames test the arithmetic and the loop, not
recognition.

## 11. Differences from Sorello's Swift decoder

Swift: `Sources/SpeechEngine/NativeModel.swift` (`NativeWeights`, `NativeMath`), `SpeechCore.swift` (`decode`,
`words`), `SpeechModel.swift` (`CoreMLSpeechModel.project`/`decode`), `Sources/DictionaryKit/BiasGraph.swift`.

The third column is the reference engine. This specification follows it except in the rows marked **(spec:
Swift)**, where a ruling or part 1 makes the Windows engine do what Swift does.

| Aspect | Swift (Mac) | The reference engine |
|---|---|---|
| Weights file | `decoder_joint.f32bin` (f32) with a JSON manifest | the export's `F16` tensors (same names). The two have not been compared value by value; both are made from the same export, and the Mac's Core ML engine and the reference engine give the same text on every golden clip. |
| Layer-0 input side | `bias0 = b_ih0 ⊕ b_hh0` in `f32`, then `cblas_sgemv` adds `W_ih0 · embed` and then `W_hh0 · h0` onto it, in BLAS order | `table0` precomputed in `f64` with one rounding, then `dot2(W_hh0, h0) ⊕ table0` |
| Layer 1 | `b1` in `f32` (same), then two `sgemv` accumulating onto it | `(dot2 ⊕ dot2) ⊕ b1` |
| Dot-product order | Accelerate's, unspecified, may vary by machine | two chains, fused (section 8.1) |
| `exp`, `sigmoid`, `tanh` | `vvexpf`, `vvtanhf`, with sigmoid as negate, exp, add 1, divide | the Cephes functions of section 8.3 |
| Cell update | `c = f ⊗ c`, then `vDSP_vma` adds `i·g` (fusion unspecified) | `c_new = fma(f, c, i ⊗ gg)` |
| Prediction projection | bias first, then `sgemv` onto it | `dot2 ⊕ bias` |
| Encoder projection | one `sgemm` over all frames, then `+ b_enc` | per frame, `dot1` (or `dot2` for a lone frame), then `⊕ b_enc` |
| Joint output | `logits = b_out`, then `sgemv` onto it | `dot2 ⊕ b_out` |
| ReLU | `vDSP_vthr` (values below 0 become 0) | `s > 0 ? s : +0.0` |
| Argmax, durations, loop, 10-symbol cap, advance rule | same rules | same |
| Finite checks | every decision checks all 1030 logits are finite, else invalid-model-output | checks the encoder output is finite before projecting; no per-decision check |
| Range checks | token and duration index checked on every decision | not checked (cannot be out of range) |
| Cancellation **(spec: Swift)** | `check()` before each decision | none inside decode. The spec checks before each decision (section 6, ruling E7) |
| Biased argmax | walks the failure chain's edges from the unbiased best; equal result | full scan of 1025 rows |
| Phrase list | first-seen order, includes sounds-like spellings (DESIGN §3.7, Labs) | sorted; no spellings; the order changes nothing |
| `ln` in the graph | `Foundation.log` | `f64::ln`. The spec uses Appendix A's table (ruling E8); all three agree for `d ≤ 256` on macOS |
| Phrase length | no limit | no limit. The spec rejects phrases over 256 tokens (section 7.5, ruling E8); no valid entry has one |
| Silent or short chunks **(spec: Swift)** | an all-zero chunk is not encoded (no words); chunks under 480 samples are zero-padded to 480 | the reference engine's whole-clip entry point errors below 160 samples; this engine follows Sorello here (part 1, 6.1) |
| Encoder input length | fixed 15 s function, zero-padded, valid length passed in | only the valid frames are encoded (part 1 and 2; ruling E2) |
| Text **(spec: Swift)** | words joined by spaces (section 9) | the same words, then one space removed before vocabulary punctuation (the reference engine's dictation path; part 1, section 7, row T1). The spec makes Swift's text (ruling E3) |

Expect the Mac app and the Windows app to choose different tokens where two candidates score almost alike, and to
agree elsewhere.

## 12. Risks

Most dangerous first.

1. **The scalar order is a reading of x86 kernels: settled by golden data.** The reference engine's decoder has
   only AVX-512 and AVX2 kernels, which an Arm Mac cannot run. The scalar order in section 8.1 was read from both,
   twice independently, and their own test requires that the two agree bit for bit. The reference engine's
   decoder-only runs on x86-64 (section 13A) give section 10.6's start-step and projection values bit for bit
   (ruling E16), and the engine's tests compare every recorded value of them and of every clip's decode.
2. **The lone-frame projection rule (section 3)** is an accident of the reference engine's kernels (a one-row path
   with two chains, multi-row paths with one). It is easy to miss and easy to "fix". It changes bits whenever
   `T mod 6 = 1`. Ruling E6 keeps it. Do not simplify it away.
3. **Words versus text.** Settled by ruling E3: the text is the words joined by spaces, as in Swift (section 9).
   kea-b has a lone U+2581 piece (819) and bare punctuation pieces (`,` 839, `.` 841, `?` 854, and more), so
   "word ▁ ," can occur; Sorello writes "word ," where the reference engine writes "word,". Golden text from the
   reference engine must be compared as words, or as its text before the tidy, not as its tidied text.
4. **`ln` from the platform library.** Settled by ruling E8: Appendix A's table and the 256-token limit
   (section 7.5). The table equals macOS's `log` for every `d ≤ 320`, so it changes nothing relative to Swift or
   the reference engine on the Mac.
5. **NaN and the clamps.** Section 8.3 gives x86's NaN behaviour (NaN becomes −87.3 in `exp`, 0 in `relu`). It is
   unreachable when the encoder output is finite, but NEON's `fmax`/`fmin` differ. Use compare-and-select.
6. **Thread partitioning.** The reference engine's threads share partial argmaxes. Any implementation must keep the
   global first-maximum (section 5). A per-thread "best" reduced in another order, or with `>=`, would break ties
   differently. (This engine decides on one thread.)
7. **Sounds-like spellings.** Not in v0 (ruling E10). They would change which phrases go into the graph, not how
   the decoder uses it.
8. **End times.** The Mac contract has only starts (section 9), and so does this engine. There is no end-time rule.

## 13. The golden data that pins this part

The reference engine on x86-64, tier `avx2`, decoder storage `f16`, with the pinned export (kea-b-0.1, ruling M1;
not Kea-B 0.0). [`README.md`](README.md) says how the files are laid out and read.

### 13A. Decoder-only, independent of the encoder

The reference engine's decoder, built from the pinned export, fed `synth(T, seed)` (section 10.6 gives the exact
generator) and run with no bias, on 1 and 3 threads and at all three of its tiers (all identical). Each set is a
directory `decoder_synth/<T>.<seed>/`; the sets are `13.1`, `40.2`, `40.7`, `40.23` and `188.3`. `40.7` no longer
emits anything with kea-b-0.1's weights, so `40.2` (ten alternating emissions on one frame) and `40.23` (two capped
frames) are there to exercise the 10-symbol cap. Each holds:

- `enc`: the synthetic frames, `f32 [T][1024]`;
- `proj`: `f32 [T][640]` (the padded width is 640, so no stripping);
- `h0`, `c0`, `h1`, `c1`, `pred`: `f32 [steps][640]`, the prediction network after every step, the start step
  first (row 0 is section 10.6's start step);
- `trace`: per decision, `i32` frame, token, duration index and duration; `trace.logits`, the 1030 `f32` logits
  of each decision; `trace.best` and `trace.blank_logit`;
- `emitted`: `i32 [n][2]` `(token, frame)`.

Section 10.6's values are found in these sets.

### 13B. Per clip, through the real encoder

- `encoder_out`: `f32 [T][1024]` (part 2's last table; the decoder's input);
- `dec.proj`: `f32 [T][640]`;
- `dec.trace`, `dec.trace.best`, `dec.trace.blank_logit`, `dec.trace.logits`: as in 13A;
- `dec.h0`, `dec.c0`, `dec.h1`, `dec.c1`, `dec.pred`: as in 13A;
- `dec.emitted`, and `tokens` and `token_frames`;
- in the index, `words` per section 9 with `offset = 0` for a whole clip, and for every clip each 15 s window of
  the dictation path with its own offset, tokens and words.

### 13C. Biased

One clip, `bias_names`, with an invented dictionary of two entries, "Zorvek" (strength 2) and "Quillamore Station"
(1), whose text the unbiased model gets wrong. The set (`clips/bias_names/biased/`) holds the entries, the phrase
token lists and strengths given to the graph, the bonus row at the root (`bonus_root`, `f32 [1024]`), and the
biased decode as in 13B, its trace including each decision's `bias_state` (`u32`) and biased score.

### 13D. Edge cases

A clip whose `T mod 6 = 1` (`dictation_commands`, `T = 49`, which exercises section 3's rule through the real
encoder), the clip under half a second (`under_half_second`, small `T`), a clip of 320 samples padded to 480
(`tiny_20ms`), quiet noise, and silence only. Digital silence, quiet noise and the 20 ms clip give no tokens;
Sorello skips an all-zero chunk without running the model.

## Appendix A: ln(d) as `f64` bit patterns

The correctly rounded `f64` natural logarithm of each integer `d` from 1 to 256, as hexadecimal bit patterns, eight
per row. They are the natural logarithms computed with Python's `decimal` at 60 digits and rounded once to
`f64`. All 320 values for `d = 1..320` match macOS's `log`, and all 256 match Rust's `f64::ln` on an Apple Mac.
Ruling E8: this table is normative and belongs to `sorello-dictionary`, which uses it to build the graph (section
7.5).

| d | ln(d) bits |
|---|---|
| 1–8 | 0000000000000000 3fe62e42fefa39ef 3ff193ea7aad030b 3ff62e42fefa39ef 3ff9c041f7ed8d33 3ffcab0bfa2a2002 3fff2272ae325a57 4000a2b23f3bab73 |
| 9–16 | 400193ea7aad030b 40026bb1bbb55516 40032ee3b77f374c 4003e116bcd39e7d 400485042b318c51 40051cca16d7bba7 4005aa16394d481f 40062e42fefa39ef |
| 17–24 | 4006aa6bc1fa7f7a 40071f7b3a6b9186 40078e360604b32c 4007f7427b73e391 40085b2e946faeb1 4008ba74773dc5c8 4009157dfdd1b3f0 40096ca77c922cf9 |
| 25–32 | 4009c041f7ed8d33 400a1094eaf01acd 400a5ddfb8038490 400aa85ad6964a23 400af038cbcdfe1f 400b35a6f90bd69b 400b78ce48912b5a 400bb9d3beb8c86b |
| 33–40 | 400bf8d8f4d5b8d1 400c35fc81b90df6 400c715a530ff3c5 400cab0bfa2a2002 400ce328ee3ac7bd 400d19c6c5c341a8 400d4ef968880dd6 400d82d33b32720d |
| 41–48 | 400db565458eac4e 400de6bf542e3d2d 400e16f01614ec11 400e460536fc5443 400e740b76a3c9a4 400ea10ebd90426c 400ecd1a2f90f0b6 400ef8383c50bb75 |
| 49–56 | 400f2272ae325a57 400f4bd2b7ac1baf 400f7460ff5100ff 400f9c25aaaea949 400fc32868223cab 400fe97077c2130c 4010078259bafef3 401019f5cb2a6c50 |
| 57–64 | 40102c15a1ad9a59 40103de4c5c6464d 40104f65f9c72979 4010609bdc65328b 40107188eb126c0d 4010822f8427dceb 40109291e8e3181b 4010a2b23f3bab73 |
| 65–72 | 4010b29293942975 4010c234da4a23a6 4010d19af128112d 4010e0c6a0bbce39 4010efb99d941abb 4010fe7589674121 40110cfbf424d6c9 40111b4e5cf4573f |
| 73–80 | 4011296e33222fe6 4011375cd6fcab1d 4011451b9aa2075c 401152abc2c0e812 4011600e874c323c 40116d4514234e29 40117a5089afb173 40118731fd788044 |
| 81–88 | 401193ea7aad030b 4011a07b02a69d65 4011ace48d62e482 4011b92809f665d4 4011c5465ef8a30a 4011d1406ae9bd46 4011dd1704923fd2 4011e8cafb5d7160 |
| 89–96 | 4011f45d17ae8af6 4011ffce1b312c10 40120b1ec1255cbe 4012164fbea76874 40122161c2f3d670 40122c5577a7bf99 4012372b80fdbce3 401241e47e07a4f8 |
| 97–104 | 40124c8108e54bf8 40125701b6f8746a 4012616719161d2b 40126bb1bbb55516 401275e2271bba31 40127ff8df87c7bd 401289f6655913ec 401293db35369be2 |
| 105–112 | 40129da7c8333aa5 4012a75c93f06593 4012b0fa0abf475b 4012ba809bc050c4 4012c3f0b3015506 4012cd4ab99a4631 4012d68f15c8a4a1 4012dfbe2b09b38d |
| 113–120 | 4012e8d85a33835c 4012f1de018ce197 4012facf7ce43d45 401303ad25a58d8b 40130c7752ef47ae 4013152e59a670b7 40131dd28c89d653 401326643c4479c9 |
| 121–128 | 40132ee3b77f374c 401337514af1b34b 40133fad417296e9 401347f7e4072429 4013503179f229e7 4013585a48c25f59 4013607294602e42 4013687a9f1af2b1 |
| 129–136 | 40137072a9b5b6cb 4013785af37370b3 40138033ba22c862 401387fd3a296ae4 40138fb7ae8ef02c 401397635107586b 40139f0059fd2595 4013a68f009b1577 |
| 137–144 | 4013ae0f7ad5809d 4013b581fd7361f9 4013bce6bc170b12 4013c43de946885e 4013cb87b673b91e 4013d2c454041e07 4013d9f3f15861ce 4013e116bcd39e7d |
| 145–152 | 4013e82ce3e2625c 4013ef3693017724 4013f633f5c46dee 4013fd2536dbf25a 4014040a801be72d 40140ae3fa814e9a 401411b1ce380053 4014187422a02f50 |
| 153–160 | 40141f2b1e53c142 401425d6e72b797a 40142c77a243f8fa 4014330d74029567 40143998801a085c 40144018e98ef8b1 4014468ed2bc5f18 40144cfa5d57c782 |
| 161–168 | 4014535baa75708e 401459b2da8c4a48 401460000d79d57b 401466436285e4a3 40146c7cf8663fb5 401472aced422bc0 401478d35eb5d75f 40147ef069d5ad12 |
| 169–176 | 401485042b318c51 40148b0ebed7ea48 401491104058db1c 40149708cac90484 40149cf878c47a87 4014a2df64718710 4014a8bda7835d30 4014ae935b3cb89d |
| 177–184 | 4014b46098726a3b 4014ba25778dd234 4014bfe2108f4858 4014c5967b10734e 4014cb42ce468f2b 4014d0e72104a3fc 4014d68389bdacd0 4014dc181e86afb2 |
| 185–192 | 4014e1a4f518c72b 4014e72a22d31dae 4014eca7bcbcdb63 4014f21dd78706d7 4014f78c878e58de 4014fcf3e0dd0421 40150253f72c70ba 401507acdde6ec36 |
| 193–200 | 40150cfea8294e62 4015124968c49336 4015178d323f6a38 40151cca16d7bba7 40152200288423c1 4015272f78f56469 40152c581997cd86 4015317a1b949c53 |
| 201–208 | 401536958fd351f0 40153baa86fb016f 401540b9117395a5 401545c13f670efb 40154ac320c2b974 40154fbec5385b2a 401554b43c3f5b7d 401559a39515e320 |
| 209–216 | 40155e8cdec1f53c 40156370281281e3 4015684d7fa071fb 40156d24f3cfacd1 401571f692d0178c 401576c26a9e8e99 40157b888905d955 40158048fb9f9802 |
| 217–224 | 40158503cfd52c43 401589b912e09c44 40158e68d1cd70a9 4015931319798d6f 401597b7f69605e5 40159c5775a7ebdf 4015a0f1a3091a36 4015a5868ae8facb |
| 225–232 | 4015aa16394d481f 4015aea0ba12ca9a 4015b32618ee11ab 4015b7a6616c28d5 4015bc219ef348c3 4015c097dcc38483 4015c50925f772fe 4015c9758584d4c9 |
| 233–240 | 4015cddd063d365f 4015d23fb2ce8eec 4015d69d95c3dba8 4015daf6b985b7f5 4015df4b285af236 4015e39aec691d91 4015e7e60fb5209a 4015ec2c9c23c107 |
| 241–248 | 4015f06e9b7a2c7e 4015f4ac175e7e8a 4015f8e5195843cd 4015fd19aad0fa89 40160149d5149079 40160575a151de27 4016099d189b1fbf 40160dc043e66b67 |
| 249–256 | 401611df2c0e2544 401615f9d9d17124 40161a1055d4a1e2 40161e22a8a1a697 40162230daa8759e 4016263af43f7580 40162a40fda3e3cc 40162e42fefa39ef |

## The evidence

This part was written from the reference engine's decoder, biasing and maths source, its configuration and model
checks, its half-precision conversion, Sorello's `SpeechCore.swift`, `SpeechModel.swift`, `NativeModel.swift` and
`BiasGraph.swift`, the chunk and dictionary contracts, part 2, and the pinned kea-b-0.1 export.

- **Traced to source:** every formula, order of operations, constant, tensor name, shape, check and loop rule in
  sections 1–8. The scalar order was read from both the AVX-512 and the AVX2 kernels. In particular the
  frame-position rule of section 3: the reference engine's encoder projection splits frames into blocks of six at
  multiples of six whatever the threads, and sends a one-row block to a two-chain kernel (even and odd `k`, added
  at the end) and two to six rows to a one-chain kernel, in both tiers.
- **Recomputed** by a second, independent program: all 17 constants' bits from the source's literals; every value
  in 10.1–10.5; part 2's section 8.3 `EXP`/`SIGMOID`/`TANH` examples (all equal, so parts 2 and 3 define one
  function); Appendix A against `f64::ln` (256 of 256 equal); the `[1, 2, 3]` bonuses; and all of 10.6 on
  kea-b-0.1.
- **Against the pinned file:** the 15 tensor names, dtypes and shapes, the blank row, and the decoder config keys
  in `compat/manifest.json`; vocabulary ids 0, 819, 839, 841, 844 and 854.
- **Swift's word rule**, by running Swift (section 9).
- **Against the reference engine's own outputs** (section 13): section 10.6's start-step and projection values,
  bit for bit (ruling E16). The engine's tests (`crates/sorello-engine/tests/`) compare the decoder alone on every
  synthetic set and on every clip's encoder output, the biased decode, every chunk's words and every clip's text,
  at every tier the machine runs.
- **Not yet seen:** that Windows on x64 and ARM64 starts with FTZ/DAZ off. Nothing in this document has run on
  Windows; `windows/VERIFICATION.md` lists the engine's checks there.
