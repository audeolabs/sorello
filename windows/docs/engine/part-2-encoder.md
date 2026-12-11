# Engine specification, part 2: the encoder and its arithmetic

This document says exactly what the encoder computes, from the log-mel features that part 1 produces to the frame
vectors that part 3 decodes. In the code it is cited as "part 2, 4.2", meaning this document's section 4.2;
[`README.md`](README.md) says what the reference engine and the golden data are. It describes the arithmetic of the
reference engine at the two activation precisions the Windows engine implements, `I8x1` and `I8x2` (ruling E13;
section 1.3), applied to the export the Windows app pins: `audeolabs/kea-b-0.1` at revision
`599307ecead5df505a148934484e478197b8f9ac`, its `compat/` folder (`parakeet-binary-v1`, the format the reference
engine reads). Every encoder tensor name, dtype and shape in that file's header is identical to kea-b 0.0's
(section 2.1). **Read the box in section 1.3 first: Kea-B 0.1 was trained for a different activation rounding than
the one the reference engine computes.** It is written so that someone who has not read the reference engine's code
can reproduce it: bit for bit through every integer stage, and bit for bit through the float stages too, because
every float result below is defined as a fixed sequence of correctly rounded IEEE-754 operations. Nothing in the
encoder's arithmetic is "within a few ULP" by design. The only exceptions are three tables computed once at load
time with library functions, and section 6 shows how to make those exact as well.

Sections:

1. Conventions, and where this part joins parts 1 and 3
2. What the encoder reads from the export, and what it does to it at load time
3. The encoder, stage by stage, in execution order
4. Quantisation and the 1-bit projections
5. Kernel contracts
6. Transcendental functions and load-time tables
7. What the cross-tier equality rests on, and the hazards for each tier
8. Worked examples
9. Where the Swift engine differs
10. Risks
11. The golden data that pins this part
12. The evidence, and how to reproduce it

---

## 1. Conventions, and where this part joins parts 1 and 3

### 1.1 Arithmetic notation

All floating-point values are IEEE-754 binary32 (`f32`) unless a line says `f64`. Every operation rounds to
nearest, ties to even. Subnormal numbers are kept: flush-to-zero and denormals-are-zero must stay off (they are
off by default on x86-64 and AArch64 in Rust; never turn them on).

| Notation | Meaning |
|---|---|
| `a + b`, `a - b`, `a * b`, `a / b`, `sqrt(a)` | one correctly rounded f32 operation each, evaluated in the order written; parentheses are binding |
| `fma(a, b, c)` | `a * b + c` with a single rounding (Rust `f32::mul_add`; x86 `vfmadd`; NEON `vfma`) |
| `MAX(a, b)` | `a` if `a > b`, else `b`. This is x86 `maxps` exactly: if either operand is NaN, or the two compare equal (as `-0` and `+0` do), the result is `b`. |
| `MIN(a, b)` | `a` if `a < b`, else `b` (x86 `minps`). |
| `rne(x)` | round an f32 to the nearest integer, ties to even, giving an f32 (Rust `f32::round_ties_even`) |
| `+0` | positive zero. Several results below are "`acc + 0`", which turns a `-0` into `+0`; that is deliberate and must be kept. |
| `i32` | exact 32-bit signed integer arithmetic; no value in this document comes close to overflowing it |

Plain multiply-then-add (`a * b + c` with two roundings) and fused multiply-add are different results. Each formula
says which one it means; where it says `fma`, it must be fused, and where it writes `*` then `+`, it must not be.
Rust never fuses on its own; do not use compiler flags that allow contraction.

Matrices are row-major. `X[r][c]` is element `c` of row `r`.

### 1.2 The interface

**Input** (from part 1): the normalised log-mel features `F`, `f32`, shape `[M][128]`, row-major, one row per
10 ms frame (`F[m][b]` is mel band `b` of frame `m`). `M = floor(samples / 160)` and `M >= 1`; part 1 rejects
shorter audio. The encoder adds no padding of its own beyond the convolution padding in section 3.1, and uses no
masks: it runs on exactly `M` frames.

**Output** (to part 3): the encoder frames `E`, `f32`, shape `[T][1024]`, row-major, one row per 80 ms, where

    L(n) = 0 if n = 0, else (n - 1) / 2 + 1      (integer division; this is ceil(n / 2))
    T    = L(L(L(M)))

So 15 s of audio (`M = 1500`) gives `T = 188`; 10 s gives 125; 60 s gives 750. `T >= 1` whenever `M >= 1`.

**Failures.** The encoder fails, and the transcription fails with it, if any value that reaches a 1-bit
projection (section 4) is NaN or infinite, or if any value of `E` is NaN or infinite (in this engine,
`Failure::NonFiniteActivation` and `Failure::NonFiniteEncoderOutput`). There is no partial result.

**Length limit.** The reference engine refuses audio longer than 600 s (`M` up to 60 000, `T` up to 7 500). The
Windows engine's limit is ruling E5: one recognition call takes at most 240 000 samples (15 s), so `M <= 1500` and
`T <= 188`. Everything this document says about longer inputs (attention blocks past `T = 512`, position margins
out to `±7499`) describes the reference engine and is informative only; the Windows engine never sees such inputs.

**Cancellation** (ruling E7). The encoder checks the engine's cancellation flag before subsampling and between
conformer layers (after each of the 24 layers). A cancelled encoder returns no frames; there is no partial
result. Where the flag is checked does not change any value the encoder computes.

### 1.3 The precision setting

The reference engine can run the 1-bit projections four ways (`f32`, `i8x1`, `i8x2`, `i8x3`); its own default is
`i8x2`. **The Windows engine implements two of them, as one rule with a parameter** (ruling E13):

| Precision | `n` (INT8 components per activation row) | Role |
|---|---|---|
| `I8x1` | 1 | the app's default (provisional, E13); the reference engine's `i8x1` |
| `I8x2` | 2 | the reference engine's default; the reference engine's `i8x2` |

No other value exists. Section 4 defines the rule for both values of `n`.

**Where the precision is read, and where it is not.**
- It is read **only by `PROJ`** (section 4): the 1-bit projections. That is every projection of the 24 layers,
  including `linear_pos` applied to the position embedding.
- One recognition call uses one precision for all of them. A cache of the projected position embedding (3.2) is
  valid only for the precision it was built with.
- Nothing else reads it, and nothing else changes with it:
  - the subsampling (3.1), the position table (3.2, 6.4) and every kernel of section 5;
  - the transcendental functions (6) and the load-time folds (2.3);
  - the decoder. Part 3's encoder projection is a dense f32 product of `E` and does not read the precision; it
    sees a different `E` only because the projections changed it.

The reference engine's runs at both precisions give the same tokens and text on all 14 golden clips (E13). Their
encoder outputs differ.

> **The rounding Kea-B 0.1 was trained for is not exactly the rounding the reference engine computes, at either
> precision.**
> > Kea-B 0.1's training notes (`TRAINING.md` in the model repository) say the input of every binary matrix went >
through "the i8x1 kernels' per-frame INT8 quantizer" during training: **one** INT8 component per frame, from >
Audeo Labs' GPU kernels (`github.com/audeolabs/kea-kernels`). The kernels' guide calls `x1` "the mode Kea-B 0.1 >
was trained for" and makes it the model's default. `I8x1` has the trained number of components but not the >
trained rule; `I8x2` adds a second component. Section 4.5 sets the rules side by side. In short: > > - **First
component:** the GPU rule divides by the scale (`x / (max/127)`, with PTX's approximate >   `div.full.f32`); the
reference engine multiplies by the reciprocal (`x * (127/max)`) and clamps. With a correctly rounded >   division
in place of `div.full`, they gave different integers for 1 element in 4 096 000 on random rows; the >   real GPU
rate is unmeasured. > - **Second component (`I8x2` only):** the reference engine adds a second component, with a
fixed step `s / 254`, which >   makes the activations reach the weights more precisely than they did in training.
Where the GPU kernels use a >   second part (their `x2`/`x3` modes, not the trained mode), its scale comes from the
residual's own maximum. > - **Tiny rows:** the GPU floors the scale at 1e-30; the reference engine zeroes a row
whose scale would overflow, at a >   threshold that depends on `n` (4.2). > - **Output:** the order of the final
two multiplies differs, at both precisions. > > So this engine does not reproduce the trained rounding bit for bit,
and neither does the reference engine. It > follows the reference engine because that is what can be checked.
Accuracy has not been measured against references at either > precision. The model card says FP32 weights and the
GPU kernels score within 0.05 points of each other.

### 1.4 Shared pieces

Part 1 (front end) uses the dense matrix product of section 5.1 for its DFT and mel products. Part 3 (decoder)
uses the sigmoid and tanh of section 6.2 and 6.3, and the f16 conversions of section 2.4. Those sections are the
single definition; parts 1 and 3 refer to them by number. By ruling E9, `EXP`, `SIGMOID` and `TANH` are
implemented once, in `sorello-kernels`, and the encoder and decoder call the same functions.

The three parts agree where they meet: part 1's section 5 states the same dense-product rule as 5.1 (blocks of
512, a sequential fused chain per block from `+0`, `acc + bias` for the first block and `(acc + 0) + C` for the
rest), and its f16 widening (part 1, 2.2) is the same as 2.4. Part 3's section 8.3 gives the same constants,
operation order and example bits for `exp`, `sigmoid` and `tanh` as section 6.

---

## 2. What the encoder reads, and what it does to it at load time

### 2.1 Tensors

Every encoder tensor, by stage, as read from the header of `kea-b-0.1/compat/export.safetensors` (SHA-256
`ec05526e…c4995`). That header's encoder entries are identical in name, dtype and shape to kea-b 0.0's
(`9873d2f1…b9651`); only the values differ. "F16" tensors are widened to f32 at load (section 2.4) and all
arithmetic is in f32 afterwards. Part 1 has the complete table of the file, including the decoder.

**Subsampling** (`encoder.pre_encode.`):

| Tensor | Dtype | Shape | Use |
|---|---|---|---|
| `conv.0.weight`, `conv.0.bias` | F16 | `[256, 1, 3, 3]`, `[256]` | first 3x3 convolution, 1 to 256 channels |
| `conv.2.weight`, `conv.2.bias` | F16 | `[256, 1, 3, 3]`, `[256]` | depthwise 3x3 |
| `conv.3.weight`, `conv.3.bias` | F16 | `[256, 256, 1, 1]`, `[256]` | pointwise |
| `conv.5.weight`, `conv.5.bias` | F16 | `[256, 1, 3, 3]`, `[256]` | depthwise 3x3 |
| `conv.6.weight`, `conv.6.bias` | F16 | `[256, 256, 1, 1]`, `[256]` | pointwise |
| `out.weight`, `out.bias` | F16 | `[1024, 4096]`, `[1024]` | linear to the model width |

(Indices 1, 4 and 7 of NeMo's `conv` sequence are ReLUs and have no tensors.)

**Each of the 24 layers** (`encoder.layers.<l>.`, `l` = 0 to 23):

| Tensor | Dtype | Shape | Use |
|---|---|---|---|
| `norm_feed_forward1.weight`, `.bias` | F16 | `[1024]` each | layer norm before the first feed-forward |
| `feed_forward1.linear1.codes` / `.scale` | U8 / F32 | `[4096, 128]` / `[4096]` | 1-bit projection 1024 to 4096 |
| `feed_forward1.linear2.codes` / `.scale` | U8 / F32 | `[1024, 512]` / `[1024]` | 1-bit projection 4096 to 1024 |
| `norm_self_att.weight`, `.bias` | F16 | `[1024]` each | layer norm before attention |
| `self_attn.linear_q`, `linear_k`, `linear_v`, `linear_pos`, `linear_out` `.codes` / `.scale` | U8 / F32 | `[1024, 128]` / `[1024]` | 1-bit projections 1024 to 1024 |
| `self_attn.pos_bias_u`, `pos_bias_v` | F16 | `[8, 128]` each | per-head biases (`[head][column]`) |
| `norm_conv.weight`, `.bias` | F16 | `[1024]` each | layer norm before the convolution module |
| `conv.pointwise_conv1.codes` / `.scale` | U8 / F32 | `[2048, 128]` / `[2048]` | 1-bit projection 1024 to 2048 |
| `conv.depthwise_conv.weight` | F16 | `[1024, 1, 9]` | depthwise time convolution, no bias tensor |
| `conv.batch_norm.weight`, `.bias`, `.running_mean`, `.running_var` | F16 | `[1024]` each | batch norm, folded at load (2.3) |
| `conv.batch_norm.num_batches_tracked` | I64 | `[]` | not used |
| `conv.pointwise_conv2.codes` / `.scale` | U8 / F32 | `[1024, 128]` / `[1024]` | 1-bit projection 1024 to 1024 |
| `norm_feed_forward2.weight`, `.bias` | F16 | `[1024]` each | layer norm before the second feed-forward |
| `feed_forward2.linear1`, `.linear2` | as `feed_forward1` | | |
| `norm_out.weight`, `.bias` | F16 | `[1024]` each | layer norm closing the layer |

Every layer has 11 projections, all without bias. The reference engine refuses an export that has a `<module>.bias`
beside any projection's `.codes`.

### 2.2 The 1-bit projection weights

A projection with `O` outputs and `K` inputs is stored as two tensors:

- `<module>.codes`, `uint8`, shape `[O, K / 8]`. Weight code `c(o, i)` is bit `i mod 8` (least significant bit
  first) of byte `i / 8` of row `o`. A set bit is `+1`; a clear bit is `-1`. There are no zero weights. `K` is read
  as `8 * shape[1]`; for kea-b, `K` is 1024 or 4096, so there are no padding bits (the reference engine rejects a
  set padding bit if `K` were not a multiple of 8).
- `<module>.scale`, `f32`, shape `[O]`.

The weight is `W[o][i] = scale[o] * c(o, i)`, but **the scale is never multiplied into the weights**: the product
is computed on the integer codes and the scale is applied to the result (section 4.3). An implementation keeps the
codes as bits (or widens them to `int8` `+1`/`-1`, or to ternary 2-bit codes; the integers are the same) and keeps
`scale` as f32.

`rowsum[o] = sum over i of c(o, i) = 2 * popcount(row o) - K`. It is needed only by implementations that use
the reference engine's offset trick (section 4.3).

For kea-t (`parakeet-ternary-v1`), the same tensors hold 2-bit codes (`[O, K / 4]`, code `i` at bits `2*(i mod 4)`
of byte `i / 4`, `00` = 0, `01` = +1, `10` = -1, `11` invalid). That is the only place the encoder can tell the two
formats apart; everything from section 4.3 on is the same. The Windows engine does not read kea-t: by ruling M3
the model crate refuses every format but `parakeet-binary-v1`, so this paragraph only explains why a kea-t file is
refused rather than misread.

The shapes the reference engine requires: `O` a multiple of 64 and `K` a multiple of 4. Both hold for every kea-b
projection.

### 2.3 Load-time transformations

These change layout or fold constants. They are part of the contract because the values they produce are what
the arithmetic sees.

1. **Batch norm folded into the depthwise convolution**, per channel `c` (0 to 1023), in **f64**, from the
   f32-widened tensors `w = depthwise_conv.weight`, `g = batch_norm.weight`, `b = batch_norm.bias`,
   `mu = running_mean`, `var = running_var`:

       s       = f64(g[c]) / sqrt(f64(var[c]) + 1e-5)          (f64 add, f64 sqrt, f64 divide)
       w'[j][c] = f32( f64(w[c][0][j]) * s )                   for tap j = 0..8
       b'[c]    = f32( f64(b[c]) - f64(mu[c]) * s )            (f64 multiply, then f64 subtract; not fused)

   `f32(...)` is round-to-nearest-even from f64. `1e-5` is the f64 literal. These f64 operations are all
   correctly rounded, so `w'` and `b'` are exact functions of the file. The folded weights are stored tap-major,
   `w'[j][c]`.
2. **Subsampling 3x3 kernels** (`conv.0`, `conv.2`, `conv.5`, each `[256][1][3][3]` as `(out, in, kt, kf)`)
   become tap-major `k[tap][c] = weight[c][0][kt][kf]` with `tap = 3 * kt + kf`, where `kt` runs along time and
   `kf` along frequency.
3. **Pointwise subsampling convolutions** (`conv.3`, `conv.6`, `[256][256][1][1]`) are used as matrices
   `P[out][in]`.
4. **The subsampling output weight is permuted.** NeMo flattens the `[256 channels][16 frequencies]` grid as
   `channel * 16 + frequency`. This engine keeps activations channel-last and flattens as
   `frequency * 256 + channel`, so the weight's columns are reordered: `Wout'[o][f * 256 + ch] =
   out.weight[o][ch * 16 + f]`. **This also fixes the summation order of that product** (section 3.1, step 7): the
   inputs are summed in the order of the permuted index.
5. **Per-head biases** `pos_bias_u` and `pos_bias_v` (`[8][128]`) are used flat: column `h * 128 + c` is head `h`,
   element `c`.

### 2.4 Half precision

Half-precision (IEEE binary16) appears only in storage. Every F16 tensor is widened to f32 once, at load; no
arithmetic is done in f16 anywhere in the encoder. The conversions, shared with part 3:

- **f16 to f32** is exact. Sign to sign. Exponent 0 with mantissa 0 is a signed zero. Exponent 0 with mantissa
  `m != 0` is the subnormal `m * 2^-24`, renormalised. Exponent 31 with mantissa 0 is infinity. Exponent 31 with
  mantissa `m != 0` is a quiet NaN: f32 bits `sign | 0x7fc00000 | (m << 13)`. Otherwise f32 exponent = f16
  exponent + 112, mantissa = f16 mantissa `<< 13`. (Hardware conversions, F16C's `vcvtph2ps` and NEON's `fcvt`,
  give the same bits for every non-NaN input.)
- **f32 to f16** (used by part 3 only, if it stores decoder weights as f16): round to nearest, ties to even, with
  subnormal results rounded correctly; magnitudes that round past 65504 become infinity; infinity stays
  infinity; any NaN becomes `sign | 0x7e00` (the payload is dropped: `0x7c00 | 0x200`).

---

## 3. The encoder, stage by stage

The whole encoder is: subsampling (3.1), the relative position embedding (3.2), 24 conformer layers (3.3), and
the output (3.4). Kernel names in square brackets refer to section 5.

### 3.1 Subsampling (`dw_striding`, factor 8)

Input `F` `[M][128]`. Let `T1 = L(M)`, `T2 = L(T1)`, `T = L(T2)`, and frequency sizes `128 -> 64 -> 32 -> 16`.
All intermediates are channel-last: `A[t][f][ch]`, 256 channels.

1. **conv0 + ReLU** [5.2], 1 to 256 channels: for each `t < T1`, `f < 64`, channel `ch`:
   `A1[t][f][ch] = RELU(conv3x3(F as a one-channel grid, k0, b0)[t][f][ch])`. The input grid is `F[time][band]`.
2. **depthwise 3x3** [5.2]: `A2 = dwconv3x3(A1, k2, b2)`, shape `[T2][32][256]`. No activation.
3. **pointwise + ReLU**: `A3[p][o] = RELU(DG(A2[p], P3[o], b3[o]))` [5.1] for each of the `T2 * 32` positions `p`
   (rows of A2 taken as `[T2 * 32][256]`), `K = 256`.
4. **depthwise 3x3** [5.2]: `A4 = dwconv3x3(A3, k5, b5)`, shape `[T][16][256]`.
5. **pointwise + ReLU**: `A5[p][o] = RELU(DG(A4[p], P6[o], b6[o]))`, `K = 256`.
6. **flatten**: row `t` of `A5` read as one vector of 4096: element `f * 256 + ch` is `A5[t][f][ch]`.
7. **linear**: `X0[t][o] = DG(A5flat[t], Wout'[o], out.bias[o])` [5.1] with `K = 4096`, so 8 blocks of 512
   (section 5.1). `X0` is `[T][1024]`.

`RELU(v) = MAX(v, +0)`: `v` if `v > 0`, else `+0` (so `-0` and NaN both become `+0`).

There is no input scaling (`xscaling` is false) and no dropout.

### 3.2 Relative position embedding

The embedding depends only on `T`. It has `2T - 1` rows of 1024; row `r` stands for relative position
`pos_r = T - 1 - r` (from `T - 1` down to `-(T - 1)`).

    neg_log  = -( ln(10000) / 1024 )                       f32: 0xbc135d8e  (section 6.4)
    div[i]   = exp( f32(2i) * neg_log )   for i = 0..511     f32, correctly rounded (section 6.4)
    arg      = f32(pos_r) * div[i]                           one f32 multiply
    PE[r][2i]     = f32( sin_f64( f64(arg) ) )
    PE[r][2i + 1] = f32( cos_f64( f64(arg) ) )

`f32(pos_r)` is exact. `sin_f64`, `cos_f64` are double-precision sine and cosine; the result is rounded to f32.
Section 6.4 shows that any f64 sine or cosine accurate to a few f64 ULP gives the same f32 bits for every
position this engine can see.

The rows for `T` frames are the centre of the rows for any longer `T'`: row `r` of the embedding for `T` is row `r
+ T' - T` of the embedding for `T'`. That lets an implementation cache the projected embedding (the reference
engine does; this one does not), with bit-identical results, because each row is projected and quantised on its
own. The projected embedding depends on the precision (section 4), so a cache built at one precision must not be
used at the other.

### 3.3 One conformer layer

The state is `X` `[T][1024]`. Each layer runs these steps in this order. `LN(X; name)` is the layer norm of
section 5.4 with that layer's `name.weight` and `name.bias`. `PROJ(module, Y)` is the 1-bit projection of
section 4 at the call's precision (`n` = 1 or 2, section 1.3), applied to every row of `Y`; it is the only step of
a layer that depends on the precision. `ADD(X, Y, s)` is `X[t][c] = fma(Y[t][c], s, X[t][c])` for every
element (section 5.5).

**Feed-forward 1**

    H  = PROJ(feed_forward1.linear1, LN(X; norm_feed_forward1))      [T][4096]
    H  = SILU(H)                                                      elementwise, section 5.5
    Y  = PROJ(feed_forward1.linear2, H)                               [T][1024]
    ADD(X, Y, 0.5)

**Self-attention**

    Z  = LN(X; norm_self_att)
    Q  = PROJ(self_attn.linear_q, Z)
    K  = PROJ(self_attn.linear_k, Z)
    V  = PROJ(self_attn.linear_v, Z)
    P  = PROJ(self_attn.linear_pos, PE)                               [2T - 1][1024]
    A  = ATTENTION(Q, K, V, P, pos_bias_u, pos_bias_v)                section 5.6, [T][1024]
    Y  = PROJ(self_attn.linear_out, A)
    ADD(X, Y, 1.0)

(`Q`, `K` and `V` read the same quantised `Z`; quantising it once or three times gives the same values.)

**Convolution module**

    G2 = PROJ(conv.pointwise_conv1, LN(X; norm_conv))                 [T][2048]
    G  = GLU(G2)                                                      [T][1024], section 5.5
    D  = DWTIME(G, w', b') then SILU                                  section 5.3, [T][1024]
    Y  = PROJ(conv.pointwise_conv2, D)
    ADD(X, Y, 1.0)

**Feed-forward 2**: as feed-forward 1, with `norm_feed_forward2` and `feed_forward2.*`, again `ADD(X, Y, 0.5)`.

**Output norm**: `X = LN(X; norm_out)`.

No dropout, no masks (one utterance at its exact length), no biases on projections. `ADD` with `s = 1.0` is the
same as a plain `X + Y`; with `s = 0.5` it is **not** the same as `X + 0.5 * Y` in every case (the fused form never
loses a bit of `Y` when `Y` is subnormal), so use `fma`.

### 3.4 Output

After layer 23, `E = X`. If any value of `E` is NaN or infinite, the encoder fails (1.2). Part 3 starts from `E`.

---

## 4. Quantisation and the 1-bit projections

`PROJ(module, Y)` maps each row `x` (length `K`) of `Y` to a row `y` (length `O`). Rows are independent: each row
has its own scale, and the result for a row never depends on other rows, on how many rows there are, or on
threads.

**One rule, two values of `n`.** This section defines `PROJ` for the precision's `n` (1 for `I8x1`, 2 for `I8x2`;
section 1.3). **Every step applies to both values unless it is marked `[n = 2]`; a step so marked is skipped
when `n = 1`, and nothing replaces it.** Where a step's value depends on `n`, the step says so with a table or a
formula in `n`. Nothing in this section depends on `n` in any other way.

### 4.1 Constants

| Name | Value | f32 bits | Used |
|---|---|---|---|
| `W1` | 254 | `0x437e0000` | `[n = 2]` |
| `INV1` | `1 / 254` rounded to f32 = 3.937008e-3 | `0x3b810204` | `[n = 2]` |
| `WLAST` | 1 when `n = 1`; 254 when `n = 2` | `0x3f800000`; `0x437e0000` | both: the "too small" test (4.2 step 3) |

(The reference engine writes the general rule with weights 1, 254, 254^2 and reciprocals 1, `1/254`, `1/254^2`.
`WLAST` is the weight of the last component in use. A factor of 1 is written out below where the reference engine
applies it, because multiplying or dividing by 1, or a fused multiply-add with factor 1, is exact and changes
nothing.)

### 4.2 Quantising one row

Given `x[0..K)`:

1. If any `x[i]` is NaN or infinite, the projection fails (section 1.2). Check this first.
2. `m = max over i of |x[i]|`. No NaNs remain and all values are non-negative, so the order of the maximum does
   not matter.
3. **Too small.** If `m == 0`, or `(127 / m) * WLAST` is infinite (two f32 operations, in that order), the row
   quantises to all zeros with scale `s = 0`. The threshold depends on `n`:

   | `n` | The row is all zeros when | That is, `m` below about |
   |---|---|---|
   | 1 | `127 / m` is infinite (the multiply by 1 changes nothing) | 3.73e-37 (`127 / f32::MAX`) |
   | 2 | `(127 / m) * 254` is infinite | 9.5e-35 |

   So a row with `m` between about 3.73e-37 and 9.5e-35 is quantised normally at `n = 1` and is all zeros at
   `n = 2` (example 8.12). At `n = 1`, such a row's `s` is tiny, and can be subnormal; it is kept as computed.
4. Otherwise, at both precisions, `inv = 127 / m` and `s = m / 127`. Each is one f32 division; `s` is **not**
   `1 / inv`. `[n = 2]` Also `mult1 = inv * 254` (f32 multiply) and `step1 = s / 254` (f32 divide), computed once
   per row.
5. For each `i`:

       q0[i] = clamp( rne( x[i] * inv ), -127, 127 )             both precisions
       r     = fma( -q0[i], s, x[i] )                            [n = 2]  (fused; -q0 is the exact negation)
       q1[i] = clamp( rne( r * mult1 ), -127, 127 )              [n = 2]

   `x[i] * inv` is a multiply by the reciprocal, never a division by `s`. `r * mult1` is one f32 multiply by the
   precomputed `mult1`, not `(r * inv) * 254`. Each clamp is applied to the rounded f32 value. The clamped `q0` is
   the one the residual uses. (The reference engine computes one residual more than it reads: at `n = 1` the
   residual after `q0`, at `n = 2` the residual after `q1`. Nothing reads either.) The clamps have never fired on
   real or random data (example 8.4), but they are part of the contract.

The result of a row is the f32 scale `s` and `n` integer vectors, each in `[-127, 127]`:
- `n = 1`: `q0`, with `x ~ s * q0`;
- `n = 2`: `q0` and `q1`, with `x ~ s * (q0 + q1 / 254)`.

`q0` and `s` are the same at both precisions for every row, except a row that is "too small" only at `n = 2`. The
reference engine stores each `q + 128` as a byte for x86's unsigned-by-signed dot instructions; that offset is a
storage detail, not part of the contract.

### 4.3 The product and its conversion back to f32

For output `o`, with codes `c(o, i)` in `{-1, +1}`:

1. **Integer dot products**, one per component: `d0[o] = sum over i of q0[i] * c(o, i)`, and `[n = 2]` the same for
   `d1` with `q1`. Each is exact in `i32`. Any order, any grouping, any instruction (byte dot products, 16-bit pair
   sums, plain loops) gives the same integer. Bounds: `|d| <= 127 * 4096 = 520 192 < 2^24`, so the next step
   converts exactly. The reference engine computes `sum of (q[i] + 128) * c(o, i)` with unsigned bytes and
   subtracts `128 * rowsum[o]`; the difference is exactly `d[o]`.
2. **Combine the components** into `acc`, the last component first, each with one fused multiply-add, starting
   from `+0`:

   | `n` | Steps | Result |
   |---|---|---|
   | 1 | `acc = fma( f32(d0[o]), 1, +0 )` | exactly `f32(d0[o])`, and `+0` when `d0 = 0`. An implementation may write `acc = f32(d0[o])`. |
   | 2 | `acc = fma( f32(d1[o]), INV1, +0 )`, then `acc = fma( f32(d0[o]), 1, acc )` | the rounded product (`+0` when `d1 = 0`), then the rounded sum `f32(d0) + acc`. Two roundings; not one fused `fma(f32(d1), INV1, f32(d0))`. |

   (Running the `n = 2` steps with `d1 = 0` gives the `n = 1` result, so an implementation may share the code
   path, provided `d1` is 0 when `n = 1`.)
3. **Scale**, at both precisions, two multiplies in this order: `y[o] = (acc * scale[o]) * s`. That is the weight
   row's scale first, then the activation row's. At `n = 1` this is `(f32(d0) * scale[o]) * s`; multiplying by
   `s` first gives different bits (example 8.12).

If the row was "too small" (`s = 0`), every `d` is 0 and `y[o] = (+0 * scale[o]) * 0`: `+0` for a positive
`scale[o]`, `-0` for a negative one. This holds at both precisions.

### 4.4 Summary of what is rounded where

| Step | `n = 1` | `n = 2` |
|---|---|---|
| `m`, the clamps, every `d`, `f32(d)` | exact | exact |
| `inv`, `s` | one rounding each | one rounding each |
| `mult1`, `step1` | not computed | one rounding each (`step1` is used only by the unread final residual) |
| `rne(x * inv)` | the product rounds, then rounds to an integer, ties to even | the same |
| residual `r`, `rne(r * mult1)` | not used | one rounding (fused); the product rounds, then rounds to an integer |
| component combination | exact (`acc = f32(d0)`) | two roundings (two fused steps) |
| output | two roundings (two multiplies) | two roundings (two multiplies) |

### 4.5 The GPU kernels' rule, which Kea-B 0.1 was trained with (not implemented)

This describes `github.com/audeolabs/kea-kernels` (commit `aab21619`). It is here so the difference in section
1.3's box is exact. The Windows engine does not implement it.

**Quantising a row, part by part.** Starting with the residual `x`, for each part `p` in turn:

    scale_p = max( max|x| / 127, 1e-30 )        (approximate division, then a floor of 1e-30)
    q_p[i]  = rne( x[i] / scale_p )             (approximate division; then cast to int8; no clamp)
    x[i]    = x[i] - f32(q_p[i]) * scale_p      (multiply, then subtract: two roundings, not fused)

Both divisions are PTX's `div.full.f32`, which is not correctly rounded (PTX allows up to 2 ULP), not an IEEE
division. Every part has its own scale, taken from the maximum of what is left. The kernels are compiled with
floating-point contraction off for this step.

**Combining** the integer dot products `a_p` (exact, like `d` in 4.3), with `alpha` the row scale (`scale[o]`):

| Parts | Output |
|---|---|
| 1 (`x1`, the trained mode) | `(f32(a0) * scale_0) * alpha` |
| 2 | `fma(f32(a0), scale_0, f32(a1) * scale_1) * alpha`, or with the two parts' roles swapped; which one depends on the compiled tile size |
| 3 | `fma(f32(a2), scale_2, <the 2-part sum>) * alpha` |

**Against section 4.2 and 4.3:**

| | kea-kernels `x1` (trained) | reference engine `i8x1` (`I8x1`) | reference engine `i8x2` (`I8x2`) |
|---|---|---|---|
| Components | 1 | 1 | 2 |
| First component | `rne(x / (m/127))`, approximate division, no clamp | `rne(x * (127/m))`, clamped | the same as `I8x1` |
| Second component | none | none | fixed step `s / 254`: `rne(r * (127/m * 254))` |
| Residual | (none needed) | (none needed) | `fma(-q0, s, x)` |
| Tiny rows | scale floored at 1e-30 | all zero with `s = 0` below about 3.73e-37 | all zero with `s = 0` below about 9.5e-35 |
| Output | `(f32(a0) * scale_0) * alpha`: activation scale first | `(f32(d0) * scale[o]) * s`: weight scale first | `((f32(d0) + rounded f32(d1) * INV1) * scale[o]) * s`, as in 4.3 |

On 4000 random rows of 1024 values (normal values with a few 20-times outliers), the two first-component rules gave
different integers for 1 element in 4 096 000. For `I8x2`, the second component and the output order are the
substantive differences. For `I8x1`, the output order is the only substantive one; the first-component rule and the
tiny-row rule differ only rarely.

Also outside the reference engine's arithmetic, and so outside this specification: the GPU kernels fuse the layer
norm into the quantiser using an approximate reciprocal square root, and compute SiLU with an approximate base-2
exponential. Bit-exact agreement with the GPU is therefore impossible for any CPU engine; only the rule's shape
(one component, divide by the scale) could be matched.

---

## 5. Kernel contracts

Each contract says what one output element is, in terms of section 1.1's operations. That definition is the
contract; how the work is split across lanes and threads is free as long as every element comes out as defined.
In particular, **no reduction may be split across threads**, and a vector implementation must vectorise across
output elements (or across the 16 stripes of 5.7), never re-associate a sum.

### 5.1 DG: the dense product, `C = A * B + bias`

Used by: subsampling steps 3, 5 and 7; attention (5.6, three products); and part 1 (DFT and mel products).

One element: row `a` of `A` (length `K`), column `b` of `B` (length `K`), and a bias value (`+0` when the caller
has no bias):

    C = (nothing yet)
    for each block start kb = 0, 512, 1024, ... < K:          (blocks of KC = 512)
        acc = +0
        for i = kb .. min(kb + 512, K) - 1, in increasing order:
            acc = fma( b[i], a[i], acc )
        if kb == 0:  C = acc + bias
        else:        C = (acc + 0) + C

The bias is added once, to the first block's sum. Later blocks add `+0` to their block sum, then add the running
`C`, in that order. When `K <= 512`, `C = acc + bias` (or `acc + 0`). (If `K` were 0 the result is `+0 + bias`, or
`+0`, so a bias of `-0` gives `+0`; it does not happen here. Ruling E23.)

Uses and their `K`: subsampling pointwise 256 (one block); subsampling output 4096 (8 blocks); attention scores
128 (one block); attention output `T` (more than one block once `T > 512`, about 41 s); part 1's DFT 400 and mel
257 (one block each).

Example 8.6 shows that the blocked sum differs from one long chain.

### 5.2 3x3 stride-2 convolutions (subsampling)

Padding 1 on every side, stride 2, along time and frequency. For an output position `(t, f)` and channel `ch`,
the taps run `kt = 0, 1, 2` (outer) and `kf = 0, 1, 2` (inner); the input position is `ti = 2t + kt - 1`,
`fi = 2f + kf - 1`. **A tap whose `ti` or `fi` is outside the input is skipped**, not multiplied by zero.

- conv0 (one input channel): `acc = b0[ch]`; for each tap in range, `acc = fma(k0[tap][ch], F[ti][fi], acc)`;
  then `RELU(acc)`.
- depthwise (`k2`/`b2` and `k5`/`b5`): `acc = b[ch]`; for each tap in range,
  `acc = fma(k[tap][ch], In[ti][fi][ch], acc)`. No activation.

`tap = 3 * kt + kf`. The input row range for the depthwise step is the whole previous stage (`0 .. T1` or
`0 .. T2`); the reference engine computes conv0 in chunks of rows with overlap, which does not change any value.

### 5.3 DWTIME: the depthwise time convolution (conformer convolution module)

Kernel 9, padding 4 each side, along time, per channel. For row `t` and channel `c`:

    acc = b'[c]
    for j = 0 .. 8 in order, skipping j where t + j - 4 < 0 or t + j - 4 >= T:
        acc = fma( w'[j][c], G[t + j - 4][c], acc )
    D[t][c] = SILU(acc)

`w'`, `b'` are the batch-norm-folded weights of 2.3. Taps outside the utterance are skipped, not multiplied by
zero.

### 5.4 LN: layer norm over 1024

For one row `x` (`d = 1024`), with `gamma`, `beta` from the named norm:

    mean = S16(x) / 1024                       (5.7; f32 divide)
    for each stripe l = 0..15:  v_l = +0; for i = l, l+16, l+32, ... in order: c = x[i] - mean; v_l = fma(c, c, v_l)
    var  = R16(v_0 .. v_15) / 1024
    inv  = 1 / sqrt(var + 1e-5)                (f32 add of the f32 constant 1e-5 = 0x3727c5ac, f32 sqrt, f32 divide)
    out[i] = fma( (x[i] - mean) * inv, gamma[i], beta[i] )

The variance is biased (divided by `d`). `(x[i] - mean) * inv` is two roundings (subtract, multiply), then the
`fma`.

### 5.5 Elementwise operations

| Name | Definition |
|---|---|
| `RELU(v)` | `MAX(v, +0)` |
| `SILU(v)` | `v * SIGMOID(v)` (one f32 multiply; `SIGMOID` is 6.2) |
| `GLU(G2)[t][c]` | `G2[t][c] * SIGMOID(G2[t][1024 + c])`, for `c` in 0..1023: the first half of the 2048 columns is the value, the second half the gate |
| `ADD(X, Y, s)` | `X = fma(Y, s, X)` |

### 5.6 ATTENTION: relative-position multi-head attention

8 heads of 128. Head `h` owns columns `h * 128 .. h * 128 + 127` of `Q`, `K`, `V`, `P`, the biases and the
output. For each head:

1. `QU[i][c] = Q[i][h*128 + c] + pos_bias_u[h][c]` and `QV[i][c] = Q[i][h*128 + c] + pos_bias_v[h][c]` (f32 adds).
2. Content scores: `AC[i][j] = DG(QU[i], K[j], +0)` over the head's 128 columns (`K = 128`, one block, so
   `acc` over `c = 0..127` in order, then `acc + 0`).
3. Position scores: `BD[i][j] = DG(QV[i], P[T - 1 - i + j], +0)` over the head's 128 columns. Row
   `T - 1 - i + j` of `P` stands for relative position `i - j`. This is NeMo's `rel_shift` written out; there is
   no padding or reshaping to reproduce.
4. For each query row `i`: `SOFTMAX` (5.7) of the row `AC[i][j] + BD[i][j]` scaled by `SCALE`, over
   `j = 0 .. T - 1`, giving `Pr[i][j]`. `SCALE = 1 / sqrt(128)` computed in f32 (`sqrt` then divide) =
   8.8388346e-2, bits `0x3db504f3`.
5. Output: `A[i][h*128 + c] = DG(Pr[i], V column h*128 + c, +0)` over `j`, with `K = T` (blocks of 512 when
   `T > 512`).

Products in steps 2 and 3 multiply `K`/`P` values by query values in `fma(b, a, acc)` order; the product is
commutative, so the order of the two factors does not matter, only the order of the chain.

### 5.7 S16, R16 and SOFTMAX

**R16**, the fixed reduction of 16 partial sums `s_0 .. s_15`:

    w_j = s_j + s_{j+8}             for j = 0..7
    u_j = w_j + w_{j+4}             for j = 0..3
    R16 = (u_0 + u_2) + (u_1 + u_3)

This is the order of the reference engine's AVX2 reduction, which its code writes out instruction by
instruction, so it holds whatever compiler built it. Its AVX-512 kernels call `_mm512_reduce_add_ps` instead; in
Rust 1.99.1 and nightly 1.101 that intrinsic is written as the same explicit halves, quarters and pairs (in both
toolchains' `core_arch` source), and the two orders give identical bits on 200 000 random 16-lane vectors. The
reference engine's `avx2` and `avx512` tiers give byte-identical golden data (risk 1).

**S16(x)**, the striped sum of a vector of any length: 16 stripes start at `+0`; element `i` is added to stripe `i
mod 16`, in increasing `i` (`s_l = s_l + x[i]`, plain adds, not fused); the result is `R16(s)`. Example 8.5 shows
it differs from a sequential sum.

**SOFTMAX** of a row `x[0..n)` with an optional addend `y` and a scale `sc` (attention uses `x = AC`, `y = BD`,
`sc = SCALE`):

    v[j]  = (x[j] + y[j]) * sc                 (add, then multiply)
    mx    = maximum of v                       (any order; see below)
    e[j]  = EXP(v[j] - mx)                     (6.1)
    sum   = S16(e)
    inv   = 1 / sum
    out[j] = e[j] * inv                        (multiply by the reciprocal; not e[j] / sum)

The maximum: the reference engine keeps 16 striped running maxima (`MAX`), starting at `-inf`, then reduces them in
the R16 tree with `MAX`. Because the values are finite in practice and `MAX` is exact, only the sign of a zero
maximum can depend on the order, and `v - (+0)` and `v - (-0)` give the same `EXP`. An implementation may take the
maximum in any order.

---

## 6. Transcendental functions and load-time tables

The encoder calls no library function at run time. Its exponential, sigmoid and tanh are the polynomials below,
built only from section 1.1's operations, so they are bit-identical everywhere. Three tables built at load time
use library functions; 6.4 says how to make them exact.

### 6.1 EXP

Cephes-style `e^x` for f32, about 1 ULP from the true value. Input `x`:

    x  = MIN( MAX(x, -87.3), 88.3 )           -87.3 = 0xc2ae999a, 88.3 = 0x42b0999a
    k  = rne( x * LOG2E )                     LOG2E = 0x3fb8aa3b (1.442695); the product rounds first
    r  = fma( -k, C1, x )                     C1 = 0x3f318000 (0.693359375, exact)
    r  = fma( -k, C2, r )                     C2 = 0xb95e8083 (-2.1219444e-4)
    p  = P0
    p  = fma(p, r, P1); p = fma(p, r, P2); p = fma(p, r, P3); p = fma(p, r, P4); p = fma(p, r, P5)
    y  = fma( p, r * r, r + 1 )               r * r and r + 1 each round first
    EXP(x) = y * 2^k                          one multiply; 2^k is exact (see below)

| Coefficient | Decimal (as written in the source) | f32 bits |
|---|---|---|
| P0 | 1.9875691e-4 | `0x39506967` |
| P1 | 1.3981999e-3 | `0x3ab743ce` |
| P2 | 8.333452e-3 | `0x3c088908` |
| P3 | 4.1665796e-2 | `0x3d2aa9c1` |
| P4 | 1.6666665e-1 | `0x3e2aaaaa` |
| P5 | 0.5 | `0x3f000000` |

After the clamp, `k` is an integer in `-126 .. 127`, so `2^k` is a normal f32 with bits `(k + 127) << 23`, and `y *
2^k` rounds once. (The reference engine's AVX-512 path uses `vscalefps`, its AVX2 path multiplies by `2^k` built
from the exponent bits; both round the same product once.) The result can be subnormal for very negative inputs
only through later arithmetic (example 8.3: `SIGMOID(-200)`); `EXP` itself returns at least `EXP(-87.3)` =
1.2192433e-38 (`0x0084c38b`), a normal number.

Edge behaviour that follows from `MAX`/`MIN`: `EXP(NaN) = EXP(-87.3)`; `EXP(+inf) = EXP(88.3)` =
2.2294826e38 (`0x7f27ba46`); `EXP(-inf) = EXP(-87.3)`. `k` ties go to even: `x = 0x3eb17218` has
`x * LOG2E = 0.5` exactly, so `k = 0`; `x = 0x3f851592` gives 1.5, so `k = 2`.

### 6.2 SIGMOID

    SIGMOID(x) = 1 / (1 + EXP(0 - x))

`0 - x` (a subtraction from `+0`, not a negation: it maps `+0` and `-0` both to `+0`), then `EXP`, then the add,
then the divide. Used by SILU, GLU and part 3's LSTM gates.

### 6.3 TANH (part 3 only; the encoder does not use it)

    ax    = |x|                                (clear the sign bit)
    z     = x * x
    p     = T0
    p     = fma(p, z, T1); p = fma(p, z, T2); p = fma(p, z, T3); p = fma(p, z, T4)
    small = fma( p * z, x, x )                 p * z rounds first
    e     = EXP( ax + ax )
    big   = 1 - 2 / (e + 1)                    add, divide, subtract
    big   = big with its sign bit set to x's sign bit   (bitwise OR of x's sign into big)
    TANH(x) = small if ax < 0.625, else big    (0.625 = 0x3f200000; a NaN x takes the big branch)

| Coefficient | Decimal | f32 bits |
|---|---|---|
| T0 | -5.7049887e-3 | `0xbbbaf0ea` |
| T1 | 2.063909e-2 | `0x3ca9134f` |
| T2 | -5.3739716e-2 | `0xbd5c1e2d` |
| T3 | 1.3331442e-1 | `0x3e088393` |
| T4 | -3.333328e-1 | `0xbeaaaa99` |

Both branches are computed; the choice is by the comparison. `TANH(+-50) = +-1` exactly.

### 6.4 Load-time tables

1. **`ln(10000)`** in f32 (for `neg_log`, 3.2). The true value lies 0.37 ULP from the nearest f32 rounding
   boundary, so every reasonable `logf` gives `0x41135d8e` (9.2103405). `neg_log = -(0x41135d8e / 1024)` =
   `0xbc135d8e`. An implementation can use the constant.
2. **`div[i] = exp(f32(2i) * neg_log)`**, 512 values. The reference engine calls the platform's f32 `exp` (glibc
   `expf` on Linux). **macOS's `expf` gives different bits for two entries** (`i = 27` and `i = 176`) because their
   true values lie 0.0016 and 0.0038 ULP from a rounding boundary. glibc's `expf` algorithm, emulated exactly with
   glibc's own table and coefficients (both with and without fused multiply-adds), gives the correctly rounded
   value for all 512 entries. So the contract is: **`div[i]` is the correctly rounded f32 of the true `e^(f32(2i) *
   neg_log)`**. Compute it as `f32(exp_f64(f64(arg)))`: the smallest margin, 0.0016 f32 ULP, is about 850 000 f64
   ULPs, so any f64 `exp` gives the right bits. Do not use the platform's f32 `exp`. Check values: `div[0] =
   0x3f800000`, `div[1] = 0x3f7b6f9e`, `div[27] = 0x3f1d8208`, `div[176] = 0x3d2cba15`, `div[255] = 0x3c26d062`,
   `div[511] = 0x38d5859c`. SHA-256 of the 512 values as little-endian f32:
   `534a9cf8f597c106fa2ba0c93c36feb31c4d6356a6b12425f92d80d87f6a092a`. The reference engine's own `pos_div` table
   in the golden data has this hash (section 12).
3. **`sin` and `cos` in f64, rounded to f32** (3.2). For every position from -7499 to 7499 (every `T` up to the 600
   s limit) and every `i`, the f64 value lies at least 1.3e-7 f32 ULP, about 70 f64 ULPs, from an f32 rounding
   boundary. Within the Windows engine's own range (ruling E5: `T <= 188`, positions -187 to 187) the smallest
   margin is about 2 500 f64 ULPs. So any f64 `sin`/`cos` accurate to a few f64 ULPs gives identical f32 results.
   That covers glibc and macOS (the table built on macOS has the hash below); the C runtime a
   `*-pc-windows-gnullvm` build links against has not been checked, because nothing has yet run on Windows. Use
   `f64::sin` and `f64::cos`, then `as f32`. SHA-256 of the embedding for `T = 188` (`[375][1024]` little-endian
   f32): `7d15615e726345b5d07e8facfaeb2d27b44a65ee4d1066eeb39499d52665931a`. **Every embedding the Windows engine
   can use is a centre slice of this one** (section 3.2), so a test that builds the `T = 188` table and checks this
   hash proves the table for every accepted input. The engine's tests do; they must run on each Windows target, not
   only on the Mac, and until they have, the table is unproved on Windows (`windows/VERIFICATION.md`, the engine's
   rows).

The batch-norm fold (2.3) uses only correctly rounded f64 operations and needs nothing more.

---

## 7. What the cross-tier equality rests on, and the hazards for each tier

### 7.1 The properties

The scalar reference and NEON (and AVX2, when it is added) give the same bits because:

1. **Integer stages are exact.** The quantised dot products are integer sums that cannot overflow `i32`, so
   order, grouping and instruction choice do not matter (4.3).
2. **Every float result is a fixed sequence of correctly rounded operations** (`+ - * /`, `sqrt`, `fma`),
   round-to-nearest-even, no flush-to-zero. Each of these gives the same bits on every IEEE-754 machine.
3. **Every reduction has one order**, independent of vector width and thread count: the dense product is a
   sequential FMA chain per output element in blocks of 512 (vectors run across output columns); row reductions
   use 16 stripes and the R16 tree (a 4-, 8- or 16-lane vector holds the stripes exactly).
4. **Conversions are explicit**: float to integer with ties-to-even and a clamp; integer to float only for values
   below `2^24` in magnitude (exact).
5. **Transcendentals are polynomials** of the operations above (section 6); no library function at run time.
6. **Comparisons decide selections** (`MAX`, `MIN`, the tanh branch), so NaNs and signed zeros go the same way
   everywhere.
7. **Load-time tables** are made platform-independent as section 6.4 says.

### 7.2 Hazards, by tier

**All tiers (Rust)**
- Every `fma` is `sorello_kernels::math::fma`, and every `rne` is `math::rne`. They use the instruction where the
  target has it (AArch64; x86-64 only when built with `fma` and `sse4.1`) and exact software of the crate's own
  (`fma_portable`, `rne_portable`) elsewhere, because on baseline x86-64, which the x86-64 build targets (ruling
  E17), Rust's `f32::mul_add` and `f32::round_ties_even` call the C runtime's `fmaf` and `rintf`, whose bits
  nothing here controls.
- Do not use `f32::max`/`f32::min`/`f32::clamp` where `MAX`/`MIN` is specified (`RELU`, `EXP`'s clamp): Rust's
  `max` returns the non-NaN operand and does not promise which zero it returns for `-0` against `+0`. Write the
  comparison. (`clamp` is fine for
  the quantiser's `[-127, 127]` clamp, whose input is never NaN.)
- `rne` is ties to even. Not `round` (ties away from zero).
- Never use `f32::exp`, `f32::ln` or any other libm call at run time in the encoder.
- Do not compute `x - mean` once and reuse a different rounding of it; it is the same value each time it appears.

**NEON (AArch64)**
- `vfmaq_f32` is fused, as required.
- `vmaxq_f32` returns NaN when an input is NaN; `vmaxnmq_f32` returns the number; x86 returns the second operand.
  For `RELU` and `EXP`'s clamp, either use compare-and-select (`vcgtq_f32` + `vbslq_f32`) to get `MAX` exactly,
  or `vmaxnmq_f32`/`vminnmq_f32`, which agree with `MAX(x, c)`/`MIN(x, c)` when the constant `c` is the second
  operand and not NaN, including signed zeros (`vmaxnm(-0, +0) = +0`).
- `vcvtnq_s32_f32` (convert, ties to even) or `vrndnq_f32` gives `rne`.
- Integer dot products: `vdotq_s32` (SDOT, the `dotprod` extension) on signed `q` and signed `+1`/`-1` codes, or
  widening multiplies; any exact method. The `+128` offset of the reference engine is not needed.
- 16 stripes are four `float32x4_t` accumulators: element `i` goes to accumulator `(i mod 16) / 4`, lane `i mod 4`.
  Reduce with R16 exactly as written.
- `2^k` for `EXP`: `vshlq_n_s32(vaddq_s32(k, 127), 23)` reinterpreted, then multiply.

**AVX2 (x86-64, with FMA)**: not in v0 (ruling E14); these are the hazards for when it is added.
- The reference engine's AVX2 kernels are the reference for this tier and match its AVX-512 tier bit for bit.
- `_mm256_round_ps` with `_MM_FROUND_TO_NEAREST_INT` gives `rne` regardless of MXCSR; `_mm256_cvtps_epi32` uses
  MXCSR's mode (default nearest-even). Keep MXCSR at its default.
- `_mm256_max_ps(x, c)` is `MAX(x, c)` exactly when written with `x` first.
- Without AVX-VNNI, `vpmaddubsw` on unsigned `q + 128` and signed codes cannot saturate (each 16-bit pair sum is at
  most 2 * 255 in magnitude) if partial sums are widened to 32 bits at least every 64 quads (64 * 510 = 32 640).
  x86's byte multiplies (`vpmaddubsw`, `vpdpbusd`) take one unsigned and one signed operand, which is why
  the reference engine stores `q + 128` and subtracts `128 * rowsum[o]`.
- The 16 stripes are two 8-lane accumulators: elements `16g + 0..7` go to the first, `16g + 8..15` to the second.

---

## 8. Worked examples

Computed by a scalar program written from this document alone, using a fused multiply-add, round-half-to-even
and the comparison forms of `MAX`/`MIN`. The reference engine's own kernels, run on the inputs of 8.3, 8.4, 8.6,
8.7, 8.8 and 8.9, give the same bits (the golden `kernels.json`, section 12.1); 8.5, 8.10 and 8.12 are computed
from this document only, and 8.11 is part of the golden `pos_emb_188` table. The kernels' tests check the
examples of 8.3 to 8.9 and 8.12 on every tier. Values are decimal, with f32 bits in brackets.

### 8.1 Lengths

`L(1) = 1`, `L(2) = 1`, `L(3) = 2`, `L(9) = 5`. `M = 9` gives `T = L(L(L(9))) = L(L(5)) = L(3) = 2`.
`M = 1500` gives `750 -> 375 -> 188`. `M = 8` gives `4 -> 2 -> 1`.

### 8.2 1-bit unpacking

Byte `0x8d` (`0b1000_1101`) holds codes `i = 0..7`: `+1, -1, +1, +1, -1, -1, -1, +1` (least significant bit
first). Its row sum is 0. For a row of 1024 inputs (128 bytes), input `i` is in byte `i / 8`, bit `i mod 8`.

### 8.3 EXP, SIGMOID, SILU, TANH, RELU

| Input | Result |
|---|---|
| `EXP(0)`, `EXP(-0)` | 1 [`0x3f800000`] |
| `EXP(1)` | 2.7182817 [`0x402df854`] |
| `EXP(-1)` | 0.36787945 [`0x3ebc5ab2`] |
| `EXP(0.5)` | 1.6487212 [`0x3fd3094c`] |
| `EXP(10)` | 22026.465 [`0x46ac14ee`] |
| `EXP(-10)` | 4.539993e-5 [`0x383e6bce`] |
| `EXP(88.0)` | 1.6516363e38 [`0x7ef882b7`] |
| `EXP(88.3)`, `EXP(100)` | 2.2294826e38 [`0x7f27ba46`] (clamped) |
| `EXP(-87.3)`, `EXP(-100)`, `EXP(NaN)` | 1.2192433e-38 [`0x0084c38b`] (clamped) |
| `EXP(1e-8)` | 1 [`0x3f800000`] |
| `EXP(0x3eb17218)` (k tie at 0.5, k = 0) | [`0x3fb504f3`] |
| `EXP(0x3f851592)` (k tie at 1.5, k = 2) | [`0x403504f3`] |
| `SIGMOID(0)`, `SIGMOID(-0)` | 0.5 [`0x3f000000`]; `SILU(0) = +0`, `SILU(-0) = -0` [`0x80000000`] |
| `SIGMOID(1)` | 0.7310586 [`0x3f3b26a8`]; `SILU(1)` the same bits |
| `SIGMOID(-1)` | 0.26894143 [`0x3e89b2b1`]; `SILU(-1)` [`0xbe89b2b1`] |
| `SIGMOID(3.5)` | 0.97068775 [`0x3f787efe`]; `SILU(3.5)` [`0x40596f1e`] |
| `SIGMOID(-20)` | 2.0611537e-9 [`0x310da433`]; `SILU(-20)` [`0xb3310d40`] |
| `SIGMOID(20)`, `SIGMOID(200)` | 1 [`0x3f800000`] |
| `SIGMOID(-200)` | 4.485346e-39 [`0x0030d752`], **a subnormal**: flush-to-zero would give 0. `SILU(-200)` [`0x8398a0e0`] |
| `TANH(0.3)` | 0.29131263 [`0x3e9526ee`] (polynomial branch) |
| `TANH(0x3f1ffffe)` (just below 0.625) | [`0x3f0dfa3e`] (polynomial branch) |
| `TANH(0.625)` | 0.55459976 [`0x3f0dfa40`] (exponential branch); `TANH(-0.625)` [`0xbf0dfa40`] |
| `TANH(2)` | 0.9640276 [`0x3f76ca83`] |
| `TANH(50)`, `TANH(-50)` | 1, -1 |
| `RELU(-0)`, `RELU(NaN)` | `+0` [`0x00000000`] |

### 8.4 Quantisation

In each example below, `q0` and `s` are the result at both precisions. `q1` is the extra vector at `n = 2` only.
The one exception is the "too small" row, whose result depends on `n`.

**Ties and the second component**, a 16-value row with `m = 127`, so `inv = 1` and `s = 1` exactly:

    x  = 127, 0.5, 1.5, 2.5, -0.5, -2.5, 126.5, -127, 0.25, 0.75, 3, -3, 63.5, 64.5, 0, -0
    q0 = 127,   0,   2,   2,    0,   -2,   126, -127,    0,    1, 3, -3,   64,   64, 0,  0
    q1 =   0, 127,-127, 127, -127, -127,   127,    0,   64,  -64, 0,  0, -127,  127, 0,  0

0.5, 2.5, 63.5, 64.5 round to even (0, 2, 64, 64); the half-step residual becomes `+-127` in the second
component.

**A general scale.** `x = 3, 1, -1, 0.1, -2.9, 1.5, 0, 2`: `m = 3`, `inv = 42.333332` [`0x42295555`],
`s = 0.023622047` [`0x3cc18306`].

    q0 = 127, 42, -42,  4, -123,   64, 0,  85
    q1 =   0, 85, -85, 59,   59, -127, 0, -85

**Too small**, where the two precisions part. `x = 1e-35, -5e-36` (bits `0x0554ad2e`, `0x84d4ad2e`):
`127 / m = 1.27e37` [`0x7d18dee5`] is finite, but `1.27e37 * 254` is infinite.
- At `n = 2` the row is all zeros, with `s = 0`.
- At `n = 1` it is quantised normally: `inv` = [`0x7d18dee5`], `s` = [`0x01d659e2`] (about 7.87e-38), and
  `q0 = 127, -63`.

The reference engine's own kernels give exactly these values at both precisions (`kernels.json`,
`quantize.too_small`).

**All zeros at both precisions.** `x = 2.3509887e-38, -1.1754944e-38` (bits `0x01000000`, `0x80800000`):
`127 / m` is infinite, so the row is all zeros with `s = 0` whatever `n` is.

**The clamps** did not change a single value in 20 000 random rows of 1024 values (40 times the cube of a uniform
value in `[-1, 1]`, so most values are small beside the row's maximum).

**One full projection output** (`K = 8`). Codes from byte `0x8d` (8.2), `scale[o] = 0.0234375`
[`0x3cc00000`], `x = 0.9, -0.35, 0.02, 1.27, -1.27, 0.5, -0.0049, 0.333`:

    m = 1.27, s = 0.01 [0x3c23d70a]
    q0 = 90, -35, 2, 127, -127, 50,    0, 33
    q1 =  0,   0, 0,   0,    0,  0, -124, 76
    d0 = 364, d1 = 200
    fma(200, INV1, +0)       = 0.78740156 [0x3f499326]
    fma(364, 1, 0.78740156)  = 364.7874   [0x43b664ca]
    * scale[o]               = [0x4108cb98]
    * s                      = 8.549705e-2 [0x3daf1914]   (unquantised value 8.549765e-2)

The same output at `n = 1` (same `q0`, `s` and `d0`; no `q1`, no `d1`):

    acc = fma(364, 1, +0)    = 364        [0x43b60000]
    * scale[o]               = [0x41088000]
    * s                      = 8.53125e-2 [0x3daeb852]

Neither result changes if the last two multiplies are swapped, so this example does not test that order;
section 8.12 has cases that do, at each precision.

### 8.5 The striped sum

37 values `v_i = 1 + i * 1e-7 * (-3 if i mod 3 == 0 else 7)`, plus `1e7` at `i = 5` and minus `1e7` at `i = 21`:
`S16(v)` = 37.000237 [`0x4214003e`]; the plain left-to-right sum is 37.00015 [`0x42140027`].
Each `v_i` is computed in f32, left to right, one rounding per operation:
`((1 + ((f32(i) * 1e-7) * k)) + A) - B`, with `k` = -3 or 7, `A` = 1e7 at `i = 5` else 0, `B` = 1e7 at `i = 21`
else 0 (all f32 literals).

### 8.6 The dense product's blocks

`K = 1030`, bias 0.25. The inputs come from this generator, a 64-bit LCG with state `seed = 7`: each draw sets
`seed = seed * 6364136223846793005 + 1442695040888963407` (wrapping, `u64`), then returns
`(f32(seed >> 40) / 16777216) * 2 - 1` (f32 operations, in that order). Draw `a[0..1030)` first, then
`b[0..1030)`. The blocked `DG` gives 5.7979436 [`0x40b988c1`]; one FMA chain over all 1030 terms, plus the bias,
gives 5.797939 [`0x40b988b7`].

### 8.7 Layer norm (`d = 32`, using the same rules as `d = 1024`)

`x_i = (i - 10) * 0.37`, plus 5 at `i = 7`; `gamma_i = 1 + (i mod 5) * 0.125`; `beta_i = (i mod 3) * 0.5 - 0.5`
(each computed in f32 as written):

    mean = 2.19125 [0x400c3d71], var = 11.444749 [0x41371db1], inv = 0.29559475 [0x3e975832]
    out[0] = -2.2414227 [0xc00f7378], out[1] = -1.836059 [0xbfeb03fb],
    out[7] = 0.6276769 [0x3f20af6f], out[31] = 1.8551803 [0x3fed768c]

### 8.8 Softmax (`n = 37`, with addend and scale)

`x_j = ((13 j) mod 37) * 0.25 - 4`, `y_j = (j mod 4) * 0.5`, `sc = SCALE` [`0x3db504f3`]:
`out[0]` = 1.6528958e-2 [`0x3c8767bd`], `out[1]` = 2.302476e-2 [`0x3cbc9e6c`],
`out[17]` = 3.827524e-2 [`0x3d1cc680`], `out[36]` = 2.8090853e-2 [`0x3ce61eca`].

### 8.9 Half precision

| f16 | f32 |
|---|---|
| `0x3c00` | 1 [`0x3f800000`] |
| `0xc000` | -2 [`0xc0000000`] |
| `0x0001` | 5.9604645e-8 [`0x33800000`] (smallest subnormal) |
| `0x03ff` | 6.097555e-5 [`0x387fc000`] (largest subnormal) |
| `0x0400` | 6.1035156e-5 [`0x38800000`] |
| `0x7bff` | 65504 [`0x477fe000`] |
| `0x8000` | -0 [`0x80000000`] |
| `0x3555` | 0.33325195 [`0x3eaaa000`] |

### 8.10 Batch-norm fold

`gamma` f16 `0x3c66` (1.0996094), `beta` `0xb266` (-0.19995117), `mean` `0x2e66` (0.099975586), `var` `0x3a00`
(0.75), weight `0x3155` (0.16662598): `s` (f64) = 1.269711072607104; `w'` = 0.21156685 [`0x3e58a4fb`];
`b'` = -0.32689127 [`0xbea75e4b`].

### 8.11 Position embedding (`T = 188`)

Row 0 is position 187; row 187 is position 0; row 374 is position -187.

| Row, pair `i` | sin [bits] | cos [bits] |
|---|---|---|
| 0, 0 | `0xbf7f469a` | `0x3d99f0b6` |
| 0, 1 | `0x3f7e3fb4` | `0x3def22c9` |
| 0, 511 | `0x3c9bf62f` | `0x3f7ff41f` |
| 186, 0 (position 1) | `0x3f576aa4` | `0x3f0a5140` |
| 187, any (position 0) | `+0` [`0x00000000`] | 1 [`0x3f800000`] |

The whole table's SHA-256 is in 6.4.

### 8.12 Cases that catch a misreading of section 4

Each case gives different bits under one plausible misreading of 4.2 or 4.3 and the right bits only under the
rule as written. They were found by searching with the reference engine's arithmetic as its source states it.
Each heading says which precision the case applies to.

**`n = 1`: output order** (4.3 step 3). `d0 = 7`, `scale[o] = 0.0234375` [`0x3cc00000`], `s = 0.01`
[`0x3c23d70a`]: `acc = f32(7)`, `y = (acc * scale[o]) * s` = [`0x3ad70a3d`]. Multiplying by `s` first, as the GPU
kernels order it, gives [`0x3ad70a3e`].

**Both precisions: multiply by `inv`, never divide by `s`** (4.2 step 5).
- The row `x = [0x3ff63d1c, 0xbfa3d604]` (1.9237399, -1.2799687): `inv` = [`0x428408d4`], `s` =
  [`0x3c782d77`]. For the second value, `x * inv` = [`0xc2a90001`], just past -84.5, so `q0 = [127, -85]`.
  `rne(x / s)` lands on -84.5 exactly ([`0xc2a90000`]) and ties to -84.
- The row `x = [0x3f93c2dc, 0x3e8df19d]` (1.1543841, 0.277234): `inv` = [`0x42dc07df`], `s` = [`0x3c14ecb5`],
  `q0 = [127, 30]`; dividing by `s` gives 31.
- The "too small" row of 8.4 at `n = 1` also tells them apart: dividing by `s` gives -64 for its second value,
  not -63.

**Both precisions: `s` is `m / 127`, not `1 / inv`** (4.2 step 4). For `m` = [`0x4061a92e`] (3.5259509),
`m / 127` = [`0x3ce3700e`] and `1 / inv` = [`0x3ce3700d`].

**`n = 1`: the "too small" threshold uses `WLAST = 1`** (4.2 step 3). The row `x = 1e-35, -5e-36` of 8.4 is
quantised at `n = 1` (`q0 = 127, -63`, `s` = [`0x01d659e2`]). Testing with `* 254`, as at `n = 2`, zeroes it.

**`n = 2`: output order** (4.3 step 3). `d0 = 300`, `d1 = -125`, `scale[o] = 0.0234375` [`0x3cc00000`], `s = 0.01`
[`0x3c23d70a`]: `acc` = [`0x4395c102`], `y = (acc * scale[o]) * s` = [`0x3d8fc387`]. Multiplying by `s` first gives
[`0x3d8fc386`].

**`n = 2`: combining the components** (4.3 step 2). `d0 = 8`, `d1 = 125`: the two steps give `acc` =
[`0x4107dfc0`]. One fused `fma(f32(d1), INV1, f32(d0))` gives [`0x4107dfbf`].

**`n = 2`: fused residual** (4.2 step 5). The row `x = [0x3f98f75c, 0x3f5e86ae]` (1.1950488, 0.86924255): `inv` =
[`0x42d48b2b`], `s` = [`0x3c1a2bb3`], `mult1` = [`0x46d2e215`]; `q0 = [127, 92]`, `q1 = [0, 95]`, and the residual
of the second value is `r` = [`0x3b67dcb0`]. An unfused residual `x - q0 * s` gives [`0x3b67dd00`] and `q1 = 96`.

**`n = 2`: the second component's multiplier** (4.2 step 5). The row `x = [0x3f072bb8, 0xbe38c01c]` (0.52801085,
-0.18042034): `inv` = [`0x4370867e`], `s` = [`0x3b883c30`], `mult1` = [`0x476ea571`]; `q0 = [127, -43]`,
`q1 = [0, -100]`, `r` = [`0xbad79dc0`]. Computing `(r * inv) * 254` instead of `r * mult1` gives `q1 = -101` (and
so does an unfused residual).

---

## 9. Where the Swift engine differs

Sorello's Mac engine runs the encoder as an opaque Core ML model of kea-b-0.1, so its arithmetic cannot be
compared operation by operation. What can be said:

| Aspect | Swift (Core ML) | This specification (the reference engine) |
|---|---|---|
| Arithmetic | Core ML's own kernels: 16-bit floats on the Neural Engine, Core ML's CPU kernels on Macs without one; weights unpacked in memory | f32 throughout; activations quantised to one (`I8x1`) or two (`I8x2`) INT8 components for the 1-bit projections; weights kept at 1 bit |
| Input length | a fixed 15 s window, `[1, 128, 1501]` features with `mel_length`, padding masked inside the model | exactly `M` frames, no padding, no masks |
| Input layout | feature-major (`[band][frame]`) | frame-major (`[frame][band]`) |
| Output | `[1, 1024, T]` or `[1, T, 1024]` with `encoder_length` | `[T][1024]` |
| Silence | an all-zero chunk skips the encoder (no frames) | runs the encoder |
| Short input | padded to at least 480 samples before the front end | no padding; fewer than 160 samples is an error |
| Weights | kea-b-0.1 Core ML bundle | kea-b-0.1's `compat/` safetensors export (the model card says `compat/` gives the identical model) |
| Determinism across machines | not promised (ARCHITECTURE.md section 5: the two compute paths may differ on near-ties) | bit-identical on every tier |

The silence and short-input rules belong to the pipeline (part 1), not the encoder; they are listed because they
change what reaches it.

---

## 10. Risks

Most dangerous first.

0. **The trained rounding is not the computed rounding** (section 1.3's box, section 4.5). Kea-B 0.1 was
   trained with one INT8 component per frame by the GPU kernels' rule. This engine, like the reference engine,
   uses the reference engine's rule with one component (`I8x1`) or two (`I8x2`). As a reproduction of the
   reference engine nothing here is wrong, and the two precisions give the same text on all 14 golden clips.
   Neither has been measured against references for accuracy. Matching the GPU rule itself would be a change of
   contract, and could not be checked bit for bit (4.5).
1. **The reference engine's toolchain and `_mm512_reduce_add_ps`: settled.** The golden data was made with rustc
   1.98.1 (ruling E15). The reference engine's `avx2`, `avx2+vnni` and `avx512` tiers gave byte-identical output
   over all 1 383 files of its run, so its AVX-512 reduction sums in the R16 order too. The scalar reference has
   one target.
1a. **The C runtime's `sin` and `cos` on Windows** (section 6.4). The position table is proved on macOS only. The
   hash test in 6.4 must run on each Windows target before the table counts as proved there.
2. **`div[27]` and `div[176]`: settled.** The reference engine's own `pos_div` and `pos_emb_188` tables equal the
   correctly rounded table and the `T = 188` embedding, byte for byte (same SHA-256 as 6.4). macOS's `expf` still
   gives different bits for both entries, so never build the table with the platform's f32 `exp`.
3. **Emulated x86 in the golden data: settled.** The golden data was produced natively on an x86-64 CPU (ruling
   E15), not under emulation.
4. **Signed zeros and NaN in `MAX`.** This document specifies x86's exact behaviour. A NaN that arises after the
   subsampling reaches a projection and fails the transcription. A NaN that arose inside the subsampling (it would
   take overflowing features) would be turned into `+0` by `RELU` and never reported; this engine refuses such
   features before the encoder runs (part 1, 4.7; ruling E25), so it cannot arise here. The rule is specified so
   that every tier treats it the same way, not because it is expected.
5. **Attention with `T > 512`.** The output product's blocking only matters past about 41 s in one call. Ruling E5
   caps a call at 15 s (`T <= 188`), so the Windows engine never reaches it; it matters only when comparing with
   the reference engine on longer single calls.
6. **The clamp in the quantiser** has never fired on real or random data. Its exact semantics (clamp the rounded
   value, then use the clamped value in the residual) are what the reference engine's code does; no data
   exercises it.
7. **The reference engine's kernels do not run on an Arm Mac: settled by golden data.** Its own outputs, made on
   x86-64, agree with this document (section 12).

---

## 11. The golden data that pins this part

[`README.md`](README.md) says how the files are laid out and read. What they hold for the encoder:

- At `I8x2` (`oracle-a/i8x2`): everything listed below except the 8.12 kernel cases.
- At `I8x1` (`oracle-a/i8x1`): per clip, `encoder_out` and the decoder's outputs. There are no layer-0 sub-steps
  at `I8x1`, so `I8x1` is pinned end to end by `encoder_out`, and step by step by the `I8x2` tables of every stage
  that does not depend on the precision: the subsampling, the position table, and `l0.ff1.ln`. The kernel vectors
  include `n = 1` quantiser cases.

Everything comes from the reference engine with the pinned kea-b-0.1 `compat/` export, on synthetic clips, as raw
little-endian values with a JSON index of names, shapes and dtypes; the index records the kernel tier (`avx2`).
Shapes use this document's symbols.

**Per clip, at the encoder's boundary**
- `features` `[M][128]`: the encoder's input (shared with part 1).
- `encoder_out` `[T][1024]`: `E` (shared with part 3).

**Load-time tables (once, not per clip)**
- `pos_div` `[512]`: `div[i]`. Settles risk 2.
- `pos_emb` `[2T - 1][1024]` for one clip's `T`, and `pos_emb_188` for `T = 188`: `PE`.
- `bn_fold.w` `[9][1024]` and `bn_fold.b` `[1024]` for layer 0: the folded depthwise weights.

**Subsampling, per clip**
- `sub.conv2` `[T2][32][256]`: after conv0, ReLU and the first depthwise convolution (the reference engine computes
  these fused, so this is the first observable point).
- `sub.conv3` `[T2][32][256]`: after the first pointwise and ReLU.
- `sub.conv5` `[T][16][256]`: after the second depthwise.
- `sub.conv6` `[T][16][256]`: after the second pointwise and ReLU.
- `sub.out` `[T][1024]`: `X0`.

**Layer 0, every sub-step, per clip**
- `l0.ff1.ln` `[T][1024]`, `l0.ff1.h_silu` `[T][4096]`, `l0.ff1.y` `[T][1024]`, `l0.after_ff1` `[T][1024]`
- `l0.att.ln`, `l0.att.q`, `l0.att.k`, `l0.att.v` `[T][1024]`; `l0.att.p` `[2T - 1][1024]` (one clip);
  `l0.att.out` (before `linear_out`) `[T][1024]`; `l0.after_att` `[T][1024]`
- `l0.conv.pw1` `[T][2048]`, `l0.conv.glu` `[T][1024]`, `l0.conv.dw_silu` `[T][1024]`, `l0.after_conv` `[T][1024]`
- `l0.after_ff2` `[T][1024]`, and the layer's output, `layer.0`
- The quantised form of `l0.ff1.ln`: `q0`, `q1` as `int8 [T][1024]` each and the scales `[T]` f32. This pins
  section 4.2 directly.

**Whole layers, per clip**
- `layer.0` to `layer.23` `[T][1024]` (for the two longest clips, only `layer.0`, `layer.1` and `layer.23`).

**Kernel vectors** (no model; `kernels/kernels.json`): the inputs of section 8's examples run through the reference
engine's own exponential, sigmoid, tanh, layer norm, softmax, quantiser, integer product and dense product on each
of its tiers (all identical). They separate a misreading of this document from a fault in an implementation, and
turn section 8 into tests checked against the real engine.

**Accuracy at the pinned model** (risk 0) is not pinned by anything here. The synthetic clips show whether the
transcripts at `I8x1` and `I8x2` differ (they do not); a real accuracy number needs a test set with references,
which the privacy rules allow only from public corpora.

---

## 12. The evidence, and how to reproduce it

Sections 1 to 7 were written from the reference engine's source (its quantiser, its integer product's epilogue,
its float kernels, its reductions, its attention, its encoder's order of steps, its load-time folds and its half
precision conversion), the pinned export, and Sorello's Swift engine. Each formula, constant, order and tensor name
can be traced to that source.

What can be recomputed without the reference engine:

- **The pinned file's header**: 990 entries (989 tensors and `__metadata__`), no duplicate keys, format
  `parakeet-binary-v1`, and 435 F16, 266 F32, 264 U8 and 24 I64 tensors. Every encoder tensor name, dtype and
  shape in 2.1 is right, for all 24 layers.
- **Every constant** in 4.1, 5.4, 5.6, 6.1, 6.3 and 6.4, and every value in examples 8.3 to 8.10 and the spot
  values of 8.11.
- **The `div` table**, against 60-digit exponentials and against an emulation of glibc's `expf`, built with and
  without fused multiply-adds. All 512 entries are correctly rounded, and the two smallest margins are 0.0016 ULP
  (`i = 27`) and 0.0037 ULP (`i = 93`). The check values and the SHA-256 agree.
- **The `T = 188` embedding's SHA-256**, and the 70 f64-ULP margin over positions ±7499.

Section 9 agrees with `SpeechModel.swift` (the silence skip, the 480-sample padding, the 1501-frame input).
Section 4.5 states the GPU kernels' main points as their source does; it was not checked further.

### 12.1 `I8x1`, and the reference engine's own outputs

Section 4 is one rule with the parameter `n` (ruling E13): a step marked `[n = 2]` is skipped at `n = 1`, and
every other step applies to both precisions. As the reference engine's source states it:
- Its quantiser takes the number of components as a parameter. At one component only the first component is
  formed; the "too small" test multiplies `127 / m` by the last component's weight, which is 1; and the residual
  after the first component is computed but never read.
- Its integer product's epilogue combines the components last first, from `+0`, with weight reciprocals 1 and
  `1/254`. At one component that is `fma(f32(d0), 1, +0)`. Then it multiplies by the weight row's scale and then
  by the activation row's.
- The precision is read nowhere else: not by the subsampling, the attention, the norms, the position table or
  the load-time folds; not by the decoder's encoder projection; only to key the position cache.

**Against the reference engine's own outputs** (the golden data, ruling E15: rustc 1.98.1, run natively on x86-64
at tier `avx2`; its three tiers gave byte-identical output):
- **Kernel vectors** (`kernels.json`): all 224 values computed from this document equal the reference engine's:
  `exp`, `sigmoid`, `silu`, `tanh`, `relu`, the 32-wide layer norm, the 37-wide softmax, and the quantiser cases
  at both precisions, including the "too small" row that is quantised at `n = 1` and zeroed at `n = 2`. Also
  equal: the dense product of 8.6 (`0x40b988c1`), the projection of 8.4 (`0x3daf1914`) and the f16 table of 8.9.
- **Load-time tables:** the reference engine's `pos_div` and `pos_emb_188` have the SHA-256 values of 6.4.
- **The whole encoder, from this document alone.** A scalar program written from sections 2 to 6 alone, reading
  the pinned export and each clip's `features` from the `I8x2` run (the front end does not depend on the
  precision), reproduces to the bit on all 14 golden clips:
  - **at `I8x2`, 660 tensors:** `sub.conv2`, `sub.conv3`, `sub.conv5`, `sub.conv6` and `sub.out`; `pos_emb`, and
    every layer-0 sub-step, including `l0.att.p` and the quantised `l0.ff1.ln.q0`, `.q1` and `.scale`; every
    recorded `layer.k`, and `encoder_out`;
  - **at `I8x1`:** `encoder_out` for all 14 clips.

  `long_passage` (`T = 637`) also exercises the attention output's 512-blocks (5.1), past the Windows limit.
  Nothing needs a tolerance: no value is compared any other way than bit for bit.

The engine's own tests (`crates/sorello-engine/tests/`) make the same comparisons against the engine as built, on
every tier the machine runs and at thread counts 1, 3 and 6. To reproduce the evidence, run them with
`SORELLO_MODEL_DIR` and `SORELLO_GOLDEN_DIR` set (see [`README.md`](README.md)); on Windows, that run is one of
the checks in `windows/VERIFICATION.md`.
