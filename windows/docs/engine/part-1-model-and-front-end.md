# Engine specification, part 1: the export, the front end, the tokenizer, the pipeline

Part 2 ([`part-2-encoder.md`](part-2-encoder.md)) and part 3 ([`part-3-decoder.md`](part-3-decoder.md)) continue
from section 6.2 (what enters the encoder) and section 6.3 (what the decoder hands back). In the code these parts
are cited as "part 1, 4.5", meaning this document's section 4.5. [`README.md`](README.md) says what the reference
engine and the golden data are.

The engine computes what the reference engine computes, bit for bit, wherever the features are finite (4.7). Where
Sorello's Swift engine differs, section 7 lists it. The model the Windows app pins is **kea-b-0.1**
(`audeolabs/kea-b-0.1`, revision `599307ecead5df505a148934484e478197b8f9ac`, the files under `compat/`; ruling M1).
Every fact below about the header, the tensors, the front-end constants and the tokenizer is a fact of that export,
and can be checked again by parsing its files. Kea-B 0.0 (`rajb3/kea-b`, ruling M4) has a byte-identical header,
front-end tensors, tokenizer files and `config`; its weights differ.

Conventions. `f32` and `f64` are IEEE 754 binary32 and binary64 with round-to-nearest-even; every operation named
is one correctly rounded operation unless it says otherwise. `fma(a, b, c)` is `a * b + c` rounded once. No
operation in this document is contracted into a fused multiply-add unless it says `fma`. Arrays are row-major;
`[A][B]` means index `a * B + b`. "Byte-exact" means the bits must match; "read from the export" means do not
recompute.

Sections:

1. The export directory and how it is checked
2. The tensor file
3. The tokenizer
4. The audio front end
5. The dense float matrix product the front end uses
6. The pipeline
7. Where Sorello's Swift engine differs
8. Risks
9. The golden data that pins this part

---

## 1. The export directory and how it is checked

### 1.1 Files

The pinned model is Hugging Face `audeolabs/kea-b-0.1`, revision `599307ecead5df505a148934484e478197b8f9ac`
(ruling M1). The export the engine reads is the repository's `compat/` directory (format `parakeet-binary-v1`):

| File (under `compat/`) | Bytes | SHA-256 | Read by the engine |
|---|---|---|---|
| `export.safetensors` | 105 299 804 | `ec05526ed7aa7c742ee970c09724b1b8ccfaef6eb10f2ff1a11b031e9dfc4995` | yes: every weight and front-end constant |
| `manifest.json` | 126 880 | `0bc0a2a768de2bf47e9470238fcf3befbc8f5a3aba104a629c1d8cb1f71c4a7f` | yes: format, file hashes, model config |
| `tokenizer/tokenizer.vocab` | 10 393 | `dbe7ec6bd066c4526080940e1614e6582b9161515e856c2c39a1d49267c88cbc` | yes: the vocabulary |
| `tokenizer/tokenizer.model` | 251 396 | `5a3a82c48998709f9bc9f5db2924d99a899d20bf82550ca52272da7c7557b0a0` | no (hashed only) |
| `tokenizer/vocab.txt` | 5 066 | `70b25deed256d79365a3c290d6191c31cc2315d952faf18d5c3a334f46e4866e` | no (hashed only) |

`manifest.json` lists the other four (`export.safetensors` and the three tokenizer files); it does not list itself.
The repository's `NOTICE` (7 371 bytes, `2e0d685475ee3e11eac1fac85ca63ac81a3d10f055b864cdca74d50325e54446`) and
`LICENSE` (18 657 bytes, `9ba9550ad48438d0836ddab3da480b3b69ffa0aac7b7878b5a0039e7ab429411`) sit at the repository
root, outside `compat/`; the engine never reads them. The app's own pin (whatever `sorello-model` pins) is what
covers `manifest.json` itself. The export's hash is also Sorello's Mac pin (`export_sha256` in
`Models/model.lock.json`).

Not to be confused with the model the reference engine downloads by default: `rajb3/kea-b` revision
`cfb1353488655282683ba699c402ae3b16b6de30`, Kea-B 0.0 (ruling M4), whose `export.safetensors` is `9873d2f1...b9651`
and `manifest.json` `f3737a53...91dbd`. Same format, same header, same tokenizer files, different weights. Golden
data must come from the reference engine run on the kea-b-0.1 export, not on the model it downloads itself (section
9).

`tokenizer.model` is SentencePiece's protobuf and `vocab.txt` a WordPiece-style list (1023 lines: the pieces after
`<unk>`, with a leading `▁` removed and `##` put on pieces that continue a word). Neither is needed: everything
`tokenizer.model` would give is reproduced by the rules in section 3.

### 1.2 `manifest.json`

A JSON object. Fields the engine reads:

- `format` (string, required): `"parakeet-binary-v1"` for kea-b. The only other value the reference engine
  accepts is `"parakeet-ternary-v1"` (kea-t). The engine accepts only `"parakeet-binary-v1"` and refuses anything
  else, kea-t included (ruling M3).
- `files` (object, required): relative path to lowercase hex SHA-256. Each value must be a string. Each path must
  be non-empty and made only of normal components (no `..`, no root, no `.`; `../x`, `/etc/x`, `a/../../x` and `""`
  are refused). Each hash must be exactly 64 ASCII hex digits (either case); it is stored and compared lowercased.
  The reference engine applies Rust's Unix path rules, which quietly accept `a//b` and `a/./b`; this engine runs on
  Windows, where `\` and drive prefixes also mean something, so it uses one portable rule: split the path on `/`;
  every segment must be non-empty, must not be `.` or `..`, and must not contain `\`, `:` or NUL. (Stricter than
  the reference engine, ruling E12; the pinned manifest's four paths pass either rule.)
- `config` (object): the NeMo model configuration, checked as in 1.4. Its `/joint/vocabulary` (an array of 1024
  strings) cross-checks the tokenizer (section 3.2).

Other fields are informative and not read: `file`, `sha256` (the tensor file again), `base_model`
(`nvidia/parakeet-tdt-0.6b-v2`, revision `ae9ad07059c7c739ffaf932226a8fe64ae2620b0`, CC-BY-4.0), `model_class`,
`quantization_device`, `quantizer` (`"binary: per-row scale max(mean|W|, 1e-8), code +1 for W >= 0 else -1"`),
`bit_layout` (agrees with 2.4), `quantizer_source_sha256`, `versions` (NeMo 3.0.0, torch 2.11.0),
`quantized_layers` (264 entries: 24 layers by 11 projections, each `bias: false`), `fp32_buffers` (the window and
the filterbank), `code_histogram`, `parameter_accounting`, `bytes`, `extra` (kea-b-0.1: `stage` `keab-prime`,
`run`, `arm`, `model_sha256`, `labels_sha256`, `teacher`, and `keab`, which names the repository's other format,
`keab-8bit-v1`, and its training form; Kea-B 0.0's `extra` had `selected_step` 250 000 instead). Note:
`config.tokenizer.dir` holds an absolute training-machine path; do not copy it anywhere.

### 1.3 Opening an export (the checks, in the reference engine's order)

1. Resolve the directory to its canonical path.
2. Read and parse `manifest.json` (1.2). Refuse an unknown `format`.
3. `files` must list `export.safetensors`.
4. Read `export.safetensors` whole, parse it (section 2), and hash the bytes read; the hash must equal the
   manifest's. Hashing the same bytes that are parsed matters: a file rewritten between hashing and reading
   cannot slip through.
5. Hash every other listed file; each must match.
6. Every path is resolved through symbolic links and must stay inside the canonical directory.
7. The tensor file's `__metadata__.format` must equal the manifest's `format`.
8. Check the config (1.4), then load the tokenizer (section 3) from the verified bytes of
   `tokenizer/tokenizer.vocab`.

Any failure refuses the whole export. The engine never reads an unlisted file.

### 1.4 Config checks

The engine hard-codes the architecture, so it refuses a config that disagrees. Each JSON pointer below must exist
and equal the value. A value that is a single number is compared after parsing both as `f64` (so `16000.0` equals
`16000`); arrays, strings, booleans and null are compared exactly, element by element (`att_context_size` and
`durations` are compared as JSON arrays of integers, so `[0.0, 1.0, ...]` is refused). `config` is absent in no
real export; a missing `config` is treated as null, which then fails the first check. `/decoding/strategy` is
checked first, then this table in order, then the optional keys; the order only decides which error is reported.

| Pointer | Value |
|---|---|
| `/preprocessor/sample_rate` | 16000 |
| `/preprocessor/normalize` | `"per_feature"` |
| `/preprocessor/window_size` | 0.025 |
| `/preprocessor/window_stride` | 0.01 |
| `/preprocessor/window` | `"hann"` |
| `/preprocessor/features` | 128 |
| `/preprocessor/n_fft` | 512 |
| `/preprocessor/log` | true |
| `/preprocessor/frame_splicing` | 1 |
| `/preprocessor/pad_to` | 0 |
| `/encoder/feat_in` | 128 |
| `/encoder/n_layers` | 24 |
| `/encoder/d_model` | 1024 |
| `/encoder/use_bias` | false |
| `/encoder/subsampling` | `"dw_striding"` |
| `/encoder/subsampling_factor` | 8 |
| `/encoder/subsampling_conv_channels` | 256 |
| `/encoder/causal_downsampling` | false |
| `/encoder/ff_expansion_factor` | 4 |
| `/encoder/self_attention_model` | `"rel_pos"` |
| `/encoder/n_heads` | 8 |
| `/encoder/att_context_size` | `[-1, -1]` |
| `/encoder/xscaling` | false |
| `/encoder/untie_biases` | true |
| `/encoder/conv_kernel_size` | 9 |
| `/encoder/conv_norm_type` | `"batch_norm"` |
| `/encoder/conv_context_size` | null (must be present and null) |
| `/decoder/blank_as_pad` | true |
| `/decoder/vocab_size` | 1024 |
| `/decoder/prednet/pred_hidden` | 640 |
| `/decoder/prednet/pred_rnn_layers` | 2 |
| `/joint/jointnet/joint_hidden` | 640 |
| `/joint/jointnet/activation` | `"relu"` |
| `/joint/num_extra_outputs` | 5 |
| `/joint/num_classes` | 1024 |
| `/decoding/durations` | `[0, 1, 2, 3, 4]` |
| `/decoding/model_type` | `"tdt"` |
| `/decoding/greedy/max_symbols` | 10 |

`/decoding/strategy` must be `"greedy"` or `"greedy_batch"` (kea-b: `"greedy_batch"`).

These are checked only if present, and then must equal the value: `/preprocessor/exact_pad` false,
`/preprocessor/mel_norm` `"slaney"`, `/preprocessor/mag_power` 2.0, `/preprocessor/log_zero_guard_type` `"add"`,
`/preprocessor/log_zero_guard_value` 2^-24 (5.9604644775390625e-8), `/preprocessor/preemph` 0.97,
`/preprocessor/lowfreq` 0, `/preprocessor/highfreq` null, `/preprocessor/nb_augmentation_prob` 0.0,
`/encoder/reduction` null. (kea-b's config has none of the preprocessor ones and has `reduction: null`.)

kea-b's config also has `/preprocessor/dither` = 1e-5 and `/preprocessor/pad_value` = 0.0. Dither is a
training-time noise; inference does not add it, and the engine ignores the key.

---

## 2. The tensor file

### 2.1 Container

`export.safetensors` is the safetensors format:

- Bytes 0..8: the header length `H`, unsigned 64-bit little-endian. kea-b: `H = 108 872`.
- Bytes 8..8+H: a UTF-8 JSON object. kea-b's ends with six spaces of padding; a parser must accept trailing
  whitespace.
- Bytes 8+H..end: the data section. kea-b: data starts at byte 108 880 and is 105 190 924 bytes long.

The header object maps each tensor name to `{"dtype": D, "shape": [..], "data_offsets": [start, end]}`, plus one
key `__metadata__` whose value is an object of string to string (kea-b: `{"format": "parakeet-binary-v1"}`;
non-string values there are ignored). Offsets are relative to the start of the data section.

Checks (each failure refuses the file): the file is at least 8 bytes; `8 + H` does not overflow and is at most the
file length; the header is a JSON object; every entry has a known dtype, a shape of non-negative integers and
exactly two offsets; `start <= end <= data length`; `end - start` equals the element count times the dtype size,
computed with overflow checks (a 0-dimensional shape has one element); no two tensors' byte ranges overlap (gaps
are allowed; kea-b has none).

Dtypes accepted: `U8` (1 byte), `F16` (2), `F32` (4), `I64` (8). All little-endian. kea-b uses all four:
435 F16, 266 F32, 264 U8 and 24 I64 tensors, 989 in all.

Alignment: data starts at a multiple of 8, but tensor offsets are only guaranteed to be multiples of 4 (the minimum
in kea-b). Read values with explicit little-endian decoding from bytes, never by casting a pointer.

Duplicate names: the reference engine's JSON parser keeps the last of duplicate keys. kea-b-0.1's header has none.
This engine refuses a header with a duplicate key, at any level of the header object (ruling E5; stricter, and
changes nothing for the pinned file).

### 2.2 Half-precision widening

Every F16 tensor is widened to `f32` exactly on load. For a binary16 value with sign bit `s`, 5-bit exponent `e`
and 10-bit mantissa `m`, the binary32 bits are:

- `e = 0, m = 0`: `s << 31` (signed zero).
- `e = 0, m != 0` (subnormal, value `m * 2^-24`): let `k` be the number of leading zeros of `m` as a 32-bit integer
  minus 21 (so `m << k` has bit 10 set); bits = `s << 31 | (113 - k) << 23 | ((m << k) & 0x3ff) << 13`.
- `e = 31, m = 0`: `s << 31 | 0x7f800000` (infinity).
- `e = 31, m != 0`: `s << 31 | 0x7fc00000 | m << 13` (NaN, quiet bit set).
- otherwise: `s << 31 | (e + 112) << 23 | m << 13`.

Examples: `0x3c00` -> 1.0, `0xc000` -> -2.0, `0x0001` -> 2^-24, `0x7bff` -> 65504.0.

(The decoder can store its weights back in half precision with round-to-nearest-even; part 3 owns that.)

### 2.3 Every tensor

The tables list every entry of kea-b-0.1's header (Kea-B 0.0's is identical in every name, dtype, shape and
offset). `{L}` is the layer, 0 to 23 (decimal, no padding: `encoder.layers.7...`, `encoder.layers.23...`). "Count"
is the number of tensors the row stands for.

**Front end**

| Name | Dtype | Shape | Count | Use |
|---|---|---|---|---|
| `preprocessor.featurizer.fb` | F32 | [1, 128, 257] | 1 | mel filterbank `[band][bin]` (4.4) |
| `preprocessor.featurizer.window` | F32 | [400] | 1 | analysis window (4.2) |

**Subsampling** (part 2)

| Name | Dtype | Shape | Count | Use |
|---|---|---|---|---|
| `encoder.pre_encode.conv.0.weight` | F16 | [256, 1, 3, 3] | 1 | conv 0, 1 -> 256 channels, 3x3 (out, in, time, freq) |
| `encoder.pre_encode.conv.0.bias` | F16 | [256] | 1 | conv 0 |
| `encoder.pre_encode.conv.2.weight` | F16 | [256, 1, 3, 3] | 1 | depthwise conv 2, 3x3 |
| `encoder.pre_encode.conv.2.bias` | F16 | [256] | 1 | depthwise conv 2 |
| `encoder.pre_encode.conv.3.weight` | F16 | [256, 256, 1, 1] | 1 | pointwise conv 3, [out][in] |
| `encoder.pre_encode.conv.3.bias` | F16 | [256] | 1 | pointwise conv 3 |
| `encoder.pre_encode.conv.5.weight` | F16 | [256, 1, 3, 3] | 1 | depthwise conv 5, 3x3 |
| `encoder.pre_encode.conv.5.bias` | F16 | [256] | 1 | depthwise conv 5 |
| `encoder.pre_encode.conv.6.weight` | F16 | [256, 256, 1, 1] | 1 | pointwise conv 6, [out][in] |
| `encoder.pre_encode.conv.6.bias` | F16 | [256] | 1 | pointwise conv 6 |
| `encoder.pre_encode.out.weight` | F16 | [1024, 4096] | 1 | output projection; input index is `channel * 16 + freq` |
| `encoder.pre_encode.out.bias` | F16 | [1024] | 1 | output projection |

(Indices 1 and 4 are the ReLUs of NeMo's sequential module and hold no tensors.)

**Each of the 24 conformer layers** (part 2)

| Name | Dtype | Shape | Count | Use |
|---|---|---|---|---|
| `encoder.layers.{L}.norm_feed_forward1.weight` / `.bias` | F16 | [1024] | 24 each | layer norm before FF1 (gamma / beta) |
| `encoder.layers.{L}.feed_forward1.linear1.codes` | U8 | [4096, 128] | 24 | 1-bit codes, 4096 x 1024 |
| `encoder.layers.{L}.feed_forward1.linear1.scale` | F32 | [4096] | 24 | per-row scale |
| `encoder.layers.{L}.feed_forward1.linear2.codes` | U8 | [1024, 512] | 24 | 1-bit codes, 1024 x 4096 |
| `encoder.layers.{L}.feed_forward1.linear2.scale` | F32 | [1024] | 24 | per-row scale |
| `encoder.layers.{L}.norm_self_att.weight` / `.bias` | F16 | [1024] | 24 each | layer norm before attention |
| `encoder.layers.{L}.self_attn.linear_q.codes` / `.scale` | U8 / F32 | [1024, 128] / [1024] | 24 each | query, 1024 x 1024 |
| `encoder.layers.{L}.self_attn.linear_k.codes` / `.scale` | U8 / F32 | [1024, 128] / [1024] | 24 each | key |
| `encoder.layers.{L}.self_attn.linear_v.codes` / `.scale` | U8 / F32 | [1024, 128] / [1024] | 24 each | value |
| `encoder.layers.{L}.self_attn.linear_pos.codes` / `.scale` | U8 / F32 | [1024, 128] / [1024] | 24 each | position projection |
| `encoder.layers.{L}.self_attn.linear_out.codes` / `.scale` | U8 / F32 | [1024, 128] / [1024] | 24 each | attention output |
| `encoder.layers.{L}.self_attn.pos_bias_u` | F16 | [8, 128] | 24 | relative-position bias u, `[head][d_head]` |
| `encoder.layers.{L}.self_attn.pos_bias_v` | F16 | [8, 128] | 24 | relative-position bias v, `[head][d_head]` |
| `encoder.layers.{L}.norm_conv.weight` / `.bias` | F16 | [1024] | 24 each | layer norm before the convolution module |
| `encoder.layers.{L}.conv.pointwise_conv1.codes` / `.scale` | U8 / F32 | [2048, 128] / [2048] | 24 each | 2048 x 1024, before the GLU |
| `encoder.layers.{L}.conv.depthwise_conv.weight` | F16 | [1024, 1, 9] | 24 | depthwise time convolution, kernel 9 |
| `encoder.layers.{L}.conv.batch_norm.weight` / `.bias` | F16 | [1024] | 24 each | batch norm gamma / beta (eval) |
| `encoder.layers.{L}.conv.batch_norm.running_mean` / `.running_var` | F16 | [1024] | 24 each | batch norm statistics |
| `encoder.layers.{L}.conv.batch_norm.num_batches_tracked` | I64 | [] | 24 | **not read** (training counter) |
| `encoder.layers.{L}.conv.pointwise_conv2.codes` / `.scale` | U8 / F32 | [1024, 128] / [1024] | 24 each | 1024 x 1024 |
| `encoder.layers.{L}.norm_feed_forward2.weight` / `.bias` | F16 | [1024] | 24 each | layer norm before FF2 |
| `encoder.layers.{L}.feed_forward2.linear1.codes` / `.scale` | U8 / F32 | [4096, 128] / [4096] | 24 each | 4096 x 1024 |
| `encoder.layers.{L}.feed_forward2.linear2.codes` / `.scale` | U8 / F32 | [1024, 512] / [1024] | 24 each | 1024 x 4096 |
| `encoder.layers.{L}.norm_out.weight` / `.bias` | F16 | [1024] | 24 each | final layer norm of the layer |

No projection has a bias: for every module that has `.codes`, a tensor named `<module>.bias` must be absent, and
the export is refused if one exists. The depthwise convolution has no bias tensor either.

**Decoder and joint** (part 3)

| Name | Dtype | Shape | Count |
|---|---|---|---|
| `decoder.prediction.embed.weight` | F16 | [1025, 640] | 1 |
| `decoder.prediction.dec_rnn.lstm.weight_ih_l0`, `weight_hh_l0`, `weight_ih_l1`, `weight_hh_l1` | F16 | [2560, 640] | 4 |
| `decoder.prediction.dec_rnn.lstm.bias_ih_l0`, `bias_hh_l0`, `bias_ih_l1`, `bias_hh_l1` | F16 | [2560] | 4 |
| `joint.enc.weight` | F16 | [640, 1024] | 1 |
| `joint.enc.bias` | F16 | [640] | 1 |
| `joint.pred.weight` | F16 | [640, 640] | 1 |
| `joint.pred.bias` | F16 | [640] | 1 |
| `joint.joint_net.2.weight` | F16 | [1030, 640] | 1 |
| `joint.joint_net.2.bias` | F16 | [1030] | 1 |

Totals: 2 front-end + 12 subsampling + 24 x 40 per layer (39 read, 1 not) + 15 decoder = 989. The engine reads 965.

Every float tensor is read with its shape checked exactly as listed; a mismatch refuses the export. Either F16 or
F32 is accepted for every float tensor except the 1-bit scales, and F16 is widened (2.2). The scales
(`<module>.scale`) must be F32: an F16 scale is refused. (The reference engine checks only a scale's element count,
not its shape; this engine checks the shape `[rows]`, ruling E12.) The front-end constants are F32 in kea-b. In
kea-b-0.1 every one of the 264 scales is exactly representable in half precision (its manifest says the scales were
trained as `fp16`); the engine must still read them as F32 and must not round them.

### 2.4 The 1-bit weight encoding (`parakeet-binary-v1`)

Each of the 11 projections per layer is two tensors, `<module>.codes` and `<module>.scale`:

- `codes`: U8, 2-D, `[rows, row_bytes]`. The matrix has `rows` outputs and `cols = row_bytes * 8` inputs. Code `j`
  of row `r` is bit `j mod 8` (least significant first) of byte `r * row_bytes + floor(j / 8)`. Bit 1 means +1, bit
  0 means -1. No code is zero.
- `scale`: F32, `[rows]`.
- The weight is `W[r][j] = scale[r] * code(r, j)`. The export stores no bias.
- Because `cols` is defined as `row_bytes * 8`, a row has no unused bits, and a check of padding bits can never
  fire for a file. The real check is the next one: `cols` must equal the architecture's input width, all of
  which (1024 or 4096) are multiples of 8.
- The scale tensor must be F32 with `rows` elements, and `<module>.bias` must not exist (checked before the codes).
- Shapes are checked against the architecture: FF linear1 4096 x 1024, FF linear2 1024 x 4096, q/k/v/pos/out
  1024 x 1024, pointwise_conv1 2048 x 1024, pointwise_conv2 1024 x 1024 (rows x cols).
- The row sum of codes, `2 * popcount(row bytes) - cols`, is a quantity part 2 may use.

Example: a 1 x 10 matrix with bytes `0b0000_1001, 0b0000_0001` has codes
`+1, -1, -1, +1, -1, -1, -1, -1, +1, -1` and row sum -4. A 2 x 16 matrix with bytes `ff 00 01 80` has row sum 0
for row 0, and row 1 codes `+1` at column 0, `-1` at column 1, `+1` at column 15.

How the codes are multiplied (activation quantisation, integer products, rescaling) is part 2.

**Where kea-t differs** (the only place a reader must tell the two apart): `format` is `"parakeet-ternary-v1"`,
and `codes` is `[rows, ceil(cols / 4)]` with four 2-bit fields per byte, code `j` at bits `2 * (j mod 4)` of byte
`floor(j / 4)`: `00` = 0, `01` = +1, `10` = -1, `11` refused, nonzero padding refused; `cols = row_bytes * 4`. The
config, tokenizer and every other tensor have the same names and shapes. Sorello for Windows reads kea-b only and
refuses any other format (ruling M3).

---

## 3. The tokenizer

### 3.1 The vocabulary file

`tokenizer/tokenizer.vocab` is UTF-8 text, one piece per line: the piece, a tab, its score. The id of a piece is
its position among the non-empty lines, from 0. Parsing:

- Not UTF-8: refuse.
- Lines are split on `\n`, and a `\r` directly before `\n` is dropped (kea-b has none). Empty lines are skipped and
  do not take an id.
- The piece is the text before the first tab (the whole line if there is no tab). The score is the next
  tab-separated field, trimmed of surrounding whitespace, parsed as `f64`; it must be present and finite.
- Scores must fall strictly from id 2 on: `score[i] < score[i-1]` for every `i >= 2`. (Id 0, `<unk>`, has score 0
  and id 1 has `-0`, so the first comparison is skipped.) This guarantees that a piece's id is its BPE merge rank.
- There must be exactly 1024 pieces, and piece 0 must be `<unk>`.
- If the config has `/joint/vocabulary`, it must be an array of exactly the same 1024 strings in the same order.
  (kea-b: it does, and it matches. Its `/labels` is the same list too.) The reference engine ignores a
  `/joint/vocabulary` that is not an array; this engine refuses it (ruling E12).
- Order of checks, the reference engine's: UTF-8, then each line's score, then the falling scores, then the count
  of 1024, then the config list, then `<unk>` first. Only the error reported depends on it.

Facts about kea-b-0.1's 1024 pieces (its `tokenizer.vocab` is byte-identical to Kea-B 0.0's): id 0 `<unk>`; id 819
is a lone `▁` (U+2581); `▁` occurs only as a piece's first character; no piece contains a combining mark, a format
character or a joiner; most other pieces are word pieces, and those starting with `▁` begin a word; ids 855-884
include the digits `0`-`9` as single pieces; ids 885-1023 are single characters, mostly non-ASCII letters and
symbols (for example 891 `é`, 905 `μ`, 919 `€`) but with ASCII among them (885 `!`, 886 `%`, 887 `Q`, 888 `$`, 889
`Z`, 890 `X`, 892 `/`, 918 `^`); no duplicates. Pieces that contain punctuation: 839 `,`, 841 `.`, 844 `'`, 854
`?`, 857 `-`, 875 `:`, 885 `!`, 886 `%`, 892 `/`, 904 `¿`, 1012 `¡`.

### 3.2 Ids

- Token ids 0..1023 are the pieces above. The decoder has 1025 outputs for tokens; id **1024 is the blank** (the
  last row of `decoder.prediction.embed.weight`, which must be all zeros). The blank is never
  emitted as a token and never reaches the tokenizer.
- `<unk>` (id 0) is a real output the model could in principle emit.

### 3.3 The word-boundary marker

U+2581 `▁` marks the start of a word inside a piece. Encoding puts it before the text and in place of each ASCII
space; decoding turns it back into a space.

### 3.4 From tokens to words (what Sorello uses)

The engine's output to the chunker is words with start times. The engine does not build them itself and this
document does not restate the rule: it calls `sorello_chunk::words(&tokens, &vocabulary, chunk.start())`, whose
rule has one home, the crate `sorello-chunk` (its contract is in `windows/ARCHITECTURE.md`), pinned by the `words`
cases of `Tests/Vectors/chunking-vectors.json`. Its inputs are `tokens: &[Token]` (`Token { id, frame }`: the
vocabulary index, never the blank, and the encoder frame it was emitted at), `vocabulary: &[String]` (the 1024
pieces of 3.1 in id order, `<unk>` included as the text `<unk>`) and the chunk's first position. It returns
`Vec<HeardWord>` (`text`, `start`) or a `WordsError` (`TokenOutsideVocabulary`, `PositionOverflow`), which fails
the chunk and with it the dictation.

The reference engine's dictation path builds words by its own variant of that rule, which differs from Sorello's
only for a `▁` followed in the same piece by a scalar that joins its grapheme cluster without being
Grapheme_Cluster_Break=Extend (a joiner, a spacing mark). No kea-b piece has one (3.1), so for this vocabulary the
two give the same words and the golden `words` can be compared directly. After joining chunks with single spaces,
the reference engine's dictation path also applies the punctuation tidy of 3.6 to the whole text. Sorello does
not, on either platform (ruling E3; section 7, row T1): the Windows engine never applies 3.6 to dictation text.

### 3.5 From tokens to text (SentencePiece decoding, the reference engine's whole-clip transcript)

Not used for dictation (3.4), and not implemented by this engine: it is how the golden data's whole-clip
transcripts (`text_transcriber`, section 9) were made, so that a reader can compare with them. Given token ids (no
blank):

1. Start with an empty string and a flag `at_start = true`.
2. For each id: if the piece is `<unk>`, its surface is the three characters space, U+2047 `⁇`, space. Otherwise,
   if `at_start`, remove one leading `▁` from the piece if it has one; then replace every `▁` with an ASCII space.
   If the surface is not empty, set `at_start = false`. Append the surface.
3. Apply 3.6 to the result.

An id of 1024 or more is an error. Examples (with a vocabulary where 1 = `▁he`, 2 = `llo`, 3 = `▁world`, 4 = `▁`):
`[1, 2, 3]` -> `hello world`; `[4, 4, 1]` -> `he` (each leading `▁` piece loses its marker until a surface is
non-empty); `[1, 4, 4, 3]` -> `he   world` (three spaces); `[0, 1]` -> ` ⁇  he`; `[1, 0]` -> `he ⁇ `; `[]` -> ``.

### 3.6 Space before punctuation (NeMo's tidy)

The reference engine applies this to its transcripts; this engine does not implement it (3.4, ruling E3). It is
stated so that the golden texts made with it (`text_transcriber`, `chunked_text`) can be told from those made
without it (`text_before_tidy`, `chunked_text_before_tidy`).

The punctuation set is computed from the vocabulary: every character of general category P (Pc, Pd, Ps, Pe, Pi,
Pf, Po) in every piece that is not "special". A piece is special if any of: it starts with `[` and ends with `]`
and is at least 2 bytes; it starts with `<` and ends with `>` and is at least 2 bytes; it starts with `##`; it
starts with `▁`; or every character in it is whitespace (Python's `str.isspace`, which is Unicode White_Space plus
U+001C..U+001F; an empty piece counts as all-whitespace). For kea-b the set is exactly
`! % ' , - . / : ? ¡ ¿` (U+0021, 0025, 0027, 002C, 002D, 002E, 002F, 003A, 003F, 00A1, 00BF).

The tidy scans the text's characters left to right: when a whitespace character (same definition) is followed
directly by a character in the set, output only the punctuation character and continue after it; otherwise output
the character and move on by one. So one whitespace is removed per mark, matches do not overlap, and nothing is
removed at the very start. Examples: `he ?` -> `he?`; `he  ?` -> `he ?`; `he ? ?` -> `he??`; `a\u{a0}?` -> `a?`;
`a\u{200b}?` unchanged (U+200B is not White_Space).

### 3.7 Encoding text to ids

Needed for dictionary biasing, and specified by `docs/dictionary/DESIGN.md` §1.3, which `sorello-dictionary`
implements. The reference engine's implementation agrees with it: `▁` prepended and in place of each ASCII space;
one symbol per Unicode scalar; repeatedly merge the adjacent pair whose concatenation is the piece with the lowest
id, the leftmost on ties; each maximal run of final symbols that are not pieces becomes one `<unk>`. Empty pieces
and `<unk>` itself never match. Part 3 and the dictionary crate own this; nothing in the engine adds to it.

---

## 4. The audio front end

Input: `n` samples of 16 kHz mono `f32`, `n >= 160`, all finite (the pipeline guarantees `n >= 480`, see 6.1).
Output: `F = floor(n / 160)` frames of 128 normalised log-mel features, `f32`, laid out `[F][128]` (frame-major).

Constants:

| Name | Value | Exact bits |
|---|---|---|
| sample rate | 16 000 | |
| hop | 160 samples (10 ms) | |
| window length | 400 samples (25 ms) | |
| FFT size | 512 | |
| bins | 257 (= 512 / 2 + 1) | |
| mel bands | 128 | |
| pre-emphasis | 0.97 as `f32` = 0.9700000286102295 | `0x3F7851EC` |
| log guard | 2^-24 as `f32` = 5.9604644775390625e-8 | `0x33800000` |
| normalisation epsilon | 1e-5 as `f32`, then widened: 9.99999974737875163555145263671875e-6 | `f64` `0x3EE4F8B580000000` |

The epsilon is the `f32` value widened to `f64`, not the `f64` 1e-5. This matters for the bits.

### 4.1 Pre-emphasis

`pre[0] = x[0]`; for `i >= 1`, `pre[i] = x[i] - p` where `p = 0.97f32 * x[i-1]` rounded to `f32` (a separate
multiply and subtract, both `f32`, no fused multiply-add). The padding of 4.2 is applied after this, so the first
sample is not filtered against a zero.

### 4.2 Framing and windowing

Frame `t` (0 <= t < F) is the centred 512-sample frame of a signal padded with 256 zeros on each side; the
400-sample window sits in the middle of the 512, at offset 56. In terms of `pre`:

- `start(t) = 160 * t - 200` (that is `160 t + 56 - 256`).
- For `m` in 0..400: `framed[t][m] = pre[start(t) + m] * window[m]` (one `f32` multiply) when
  `0 <= start(t) + m < n`, and `+0.0` otherwise.

`window` is `preprocessor.featurizer.window`, read from the export. It is a symmetric Hann window
(`0.5 - 0.5 cos(2 pi m / 399)`) as PyTorch computed it in `f32`; only 111 of its 400 values equal that formula
evaluated in `f64` and rounded, so **read it, never recompute it**. `window[0] = window[399] = 0`,
`window[1] = 6.198883056640625e-5`, `window[199] = window[200] = 0.9999845027923584`.

Only `F = floor(n / 160)` frames are made. A centred STFT would give `F + 1`; NeMo masks the last one, and the
reference engine never computes it. At the start, frame 0 reads `pre[-200..200)`, so its first 200 window taps see
zeros. At the end, frame `F - 1` reads up to index `160 F + 39`, which may be past `n`; those taps see zeros.

### 4.3 Spectrum

A direct real DFT, as a matrix product against a fixed basis (section 5), not an FFT.

The basis `B` is `[400][514]` `f32`, built once:

- For `m` in 0..400 and `j` in 0..257: `q = (j * m) mod 512` (integer arithmetic);
  `angle = ((2.0 * pi) * q) / 512.0` in `f64`, in that order (`2.0 * pi` is exact, the multiply by `q` rounds, the
  division by 512 is exact), with `pi` the `f64` nearest to pi;
  `B[m][j] = f32(cos(angle))` and `B[m][257 + j] = f32(sin(angle))`, the `f64` cosine and sine rounded to `f32`.
- The DFT index is the window tap `m`, not `m + 56`. The offset only rotates the phase, which the power spectrum
  does not see, and the reference engine uses `m`.
- The basis has no exact zeros where trigonometry has them: `cos` at `q = 128` is `f32` `0x248D3132`
  (6.123234e-17), `sin` at `q = 256` is `0x250D3132`, `cos` at `q = 384` is `0xA553C9CA`. Use the formula.
- Robustness: over all 1024 values, the `f64` result lies at least 33 896 `f64` ulps from the nearest `f32`
  rounding midpoint, so any `f64` `cos`/`sin` accurate to within a few thousand ulps (every real libm) gives the
  same `f32` table. Rust's `f64::cos` and `f64::sin` on Windows call the C runtime and are expected to give it; the
  hash below is the check, and it has not yet run on Windows (`windows/VERIFICATION.md`, the engine's rows).

Examples: `q = 1`: cos `0x3F7FFB11`, sin `0x3C490E90`; `q = 64`: both `0x3F3504F3`; `q = 511`: cos `0x3F7FFB11`,
sin `0xBC490E90`.

Whole-table check: the basis laid out `[400][514]` (`m` major; per row the 257 cosines then the 257 sines), each
value as 4 little-endian bytes, is 822 400 bytes with SHA-256
`b6ee99c70feca5ba452436355ed4521d481e19314659145f2cfba9cf9ab4112b`. Apple's libm and glibc 2.42's both give this
hash, and the golden `dft_basis` table has it. The engine's tests build the table with the platform's
`f64::cos`/`f64::sin` and assert the hash, so a run of them on Windows shows whether its C runtime gives the same
table.

Then `S[t][c] = sum over m of framed[t][m] * B[m][c]` for `c` in 0..514, computed by the product of section 5 with
`K = 400`: for each `(t, c)`, `acc = +0.0`, then for `m = 0, 1, ..., 399` in order `acc = fma(B[m][c],
framed[t][m], acc)`, then `S[t][c] = acc + 0.0`. (The final `+ 0.0` turns a `-0.0` into `+0.0`; it cannot change
anything else.)

`re = S[t][j]`, `im = S[t][257 + j]` (the sine sign is opposite to the usual DFT convention; it does not matter).

### 4.4 Power and mel energies

For `j` in 0..257, in `f32`, each step rounded, no fused multiply-add:
`a = re * re`; `b = im * im`; `s = a + b`; `mag = sqrt(s)` (IEEE square root); `P[t][j] = mag * mag`.
`P` is generally not equal to `s`; this mirrors PyTorch computing the magnitude, then squaring it.

`fb` is `preprocessor.featurizer.fb`, shape `[1, 128, 257]`, read as `[128][257]` (band, bin). It is the
Slaney-style mel filterbank (librosa, 0-8000 Hz, Slaney normalisation); 32 686 of its 32 896 values equal that
formula evaluated in `f64` and rounded, the rest are 1 ulp away, so **read it, never recompute it**. It has 504
nonzero values; bins 0 and 256 are zero in every band; band 0 has one nonzero value (bin 1, 0.02837754227221012);
band 127 covers bins 244-255.

`E[t][b] = sum over k of P[t][k] * fb[b][k]` for `b` in 0..128, computed by the product of section 5 with `K =
257`: `acc = +0.0`, for `k = 0..256` in order `acc = fma(fb[b][k], P[t][k], acc)`, then `E[t][b] = acc + 0.0`. All
257 terms are included, zeros too.

### 4.5 Log

`L[t][b] = logf(E[t][b] + 2^-24)`: the addition in `f32`, then the natural logarithm in `f32`.

`logf` must be **glibc's** single-precision logarithm (glibc 2.27 and later; the code descends from Arm's
optimized-routines), because that is what the reference engine's `f32::ln` calls on Linux. It is not correctly
rounded (up to 0.818 ulp). Over all 2 130 706 432 positive normal `f32`, it differs from `f32(log_f64(x))` on
416 747 inputs; Apple's `logf` differs from that on 13 536. Windows' C runtime `logf`, and Rust's `f32::ln` on
Windows (which calls it), are therefore not acceptable. The engine implements the following itself, in safe Rust
(`sorello_kernels::math::logf`):

For `x` = the `f32` input with bits `ix` (unsigned 32-bit):

1. If `ix == 0x3F800000` (x = 1.0), return `+0.0`.
2. If `ix - 0x00800000 >= 0x7F800000 - 0x00800000` (unsigned, wrapping): if `2 * ix == 0` (wrapping; x is +-0)
   return negative infinity; if `ix == 0x7F800000` return `+inf`; if the sign bit is set or `2 * ix >= 0xFF000000`
   (wrapping) return NaN; otherwise x is subnormal: `ix = bits(x * 2^23)` (an `f32` multiply, exact) and then
   `ix = ix - (23 << 23)`. (Neither case can occur here: inputs are at least 2^-24, which is normal.)
3. `tmp = ix - 0x3F330000` (wrapping); `i = (tmp >> 19) mod 16`; `k = (tmp as i32) >> 23` (arithmetic shift);
   `iz = ix - (tmp & 0xFF800000)`; `z = f64(f32::from_bits(iz))` (exact).
4. In `f64`: `r = z * invc[i] - 1`; `y0 = logc[i] + f64(k) * ln2`; `r2 = r * r`; `y = A1 * r + A2`;
   `y = A0 * r2 + y`; `y = y * r2 + (y0 + r)`; return `f32(y)` (round to nearest).

Fused multiply-add: on a CPU with FMA and AVX2, glibc selects a build of this code compiled with FMA contraction
(`z * invc - 1`, `k * ln2 + logc`, `A1 * r + A2`, `A0 * r2 + y`, `y * r2 + (y0 + r)` fused; `r * r` not). The
fused and unfused evaluations give the same `f32` for every positive normal input. So either is correct; the
engine uses the unfused one (one rule on every CPU; ruling E4).

Against glibc itself: the unfused evaluation above, written from these constants, gives the same bits as glibc
2.42's `logf` (x86-64, a CPU with AVX2 and FMA, so glibc's FMA build) on every one of the
2 139 095 039 positive finite nonzero `f32`, subnormals included, and on `+0`, `-0`, `+inf`, NaN and 1.0. The one
difference seen is the sign of the NaN returned for a negative input (glibc `0xFFC00000`, a plain `NaN` constant
`0x7FC00000`), which the front end can never produce: its inputs are at least 2^-24.

Constants (hexadecimal `f64` literals, exact):

`ln2 = 0x1.62e42fefa39efp-1`; `A0 = -0x1.00ea348b88334p-2`; `A1 = 0x1.5575b0be00b6ap-2`;
`A2 = -0x1.ffffef20a4123p-2`.

| i | invc[i] | logc[i] |
|---|---|---|
| 0 | `0x1.661ec79f8f3bep+0` | `-0x1.57bf7808caadep-2` |
| 1 | `0x1.571ed4aaf883dp+0` | `-0x1.2bef0a7c06ddbp-2` |
| 2 | `0x1.49539f0f010bp+0` | `-0x1.01eae7f513a67p-2` |
| 3 | `0x1.3c995b0b80385p+0` | `-0x1.b31d8a68224e9p-3` |
| 4 | `0x1.30d190c8864a5p+0` | `-0x1.6574f0ac07758p-3` |
| 5 | `0x1.25e227b0b8eap+0` | `-0x1.1aa2bc79c81p-3` |
| 6 | `0x1.1bb4a4a1a343fp+0` | `-0x1.a4e76ce8c0e5ep-4` |
| 7 | `0x1.12358f08ae5bap+0` | `-0x1.1973c5a611cccp-4` |
| 8 | `0x1.0953f419900a7p+0` | `-0x1.252f438e10c1ep-5` |
| 9 | `0x1p+0` | `0x0p+0` |
| 10 | `0x1.e608cfd9a47acp-1` | `0x1.aa5aa5df25984p-5` |
| 11 | `0x1.ca4b31f026aap-1` | `0x1.c5e53aa362eb4p-4` |
| 12 | `0x1.b2036576afce6p-1` | `0x1.526e57720db08p-3` |
| 13 | `0x1.9c2d163a1aa2dp-1` | `0x1.bc2860d22477p-3` |
| 14 | `0x1.886e6037841edp-1` | `0x1.1058bc8a07ee1p-2` |
| 15 | `0x1.767dcf5534862p-1` | `0x1.4043057b6ee09p-2` |

Rust has no hexadecimal float literals; write each as `f64::from_bits` of its bit pattern (compute the patterns
once with a script and check them against these literals in a test).

Worked values (computed with the unfused and fused evaluations, which agree):

| x | bits | logf(x) | bits |
|---|---|---|---|
| 2^-24 | `0x33800000` | -16.635532 (`-0x1.0a2b24p+4`) | `0xC1851592` |
| 1e-3 (`0x1.0624dep-10`) | `0x3A83126F` | `-0x1.ba18aap+2` | `0xC0DD0C55` |
| 0.5 | `0x3F000000` | `-0x1.62e43p-1` | `0xBF317218` |
| 2.0 | `0x40000000` | `0x1.62e43p-1` | `0x3F317218` |
| 3.0 | `0x40400000` | `0x1.193ea8p+0` | `0x3F8C9F54` |
| 10.0 | `0x41200000` | `0x1.26bb1cp+1` | `0x40135D8E` |
| 1234.5 | `0x449A5000` | `0x1.c79436p+2` | `0x40E3CA1B` |

An exhaustive comparison is cheap: the evaluation over all 2^31 positive floats takes about 7 s in C. The
kernels' tests hold `logf` to the reference engine's own outputs on the golden sweep of 96 257 inputs
(`logf_sweep`, section 9), and the engine's tests hold the front end to the golden `log_mel` of every clip.

### 4.6 Per-feature normalisation

Over the `F` frames, for each band `b`, in `f64`:

1. `sum = 0.0`; for `t = 0..F-1` in order, `sum = sum + f64(L[t][b])`. `mean[b] = sum / F`.
2. `ss = 0.0`; for `t = 0..F-1` in order, `d = f64(L[t][b]) - mean[b]`, `ss = ss + d * d` (the square is a plain
   multiply; no fused multiply-add).
3. `std = sqrt(ss / (F - 1))` if `F > 1`; `std = 0.0` if `F == 1` (NeMo's 0/0 turned into 0).
4. `inv[b] = 1.0 / (std + eps)`, `eps` the widened `f32` epsilon above.
5. For every `t`: `feat[t][b] = f32((f64(L[t][b]) - mean[b]) * inv[b])`, rounded once to nearest.

The standard deviation is the unbiased one (divide by `F - 1`). Every frame counts; there is no padding inside `F`.
With `F == 1` every feature is exactly `+0.0`.

### 4.7 Edge cases and failures

- `n < 160`: error ("audio is shorter than one 10 ms frame"); the pipeline never asks (it pads to 480, 6.1).
- Any non-finite sample: error, before any work.
- Finite but huge samples (from about 3e18) can overflow the power to infinity, and then the features are not
  finite (NaN once the normalisation subtracts an infinite mean). The reference engine does not check: the
  subsampling's `RELU` (part 2, 1.1: `MAX(v, +0)` with `maxps` semantics) turns every NaN into `+0`, nothing
  reaches the encoder output's check, and the chunk ends in words. This engine departs from it here (ruling E25):
  once the features are computed, if any is not finite the chunk fails with the non-finite-audio error, before the
  encoder runs and with nothing recorded. Wherever the features are finite, the two engines agree bit for bit. No
  capture produces such samples.
- The result does not depend on how many threads ran it (each output element is computed by one thread; the
  normalisation is serial).

---

## 5. The dense float matrix product the front end uses

One `f32` product, `C[M][N] = A[M][K] * B[K][N] (+ bias[N])`, serves the front end and the float parts of the
encoder (subsampling; part 2 says what it uses there). Its reduction order, which every tier (scalar and NEON in
v0, AVX2 when it is added) must reproduce:

- K is cut into blocks of 512: block `b` covers `k` in `[512 b, min(512 b + 512, K))`.
- For each output element and each block, `acc = +0.0`, then for each `k` of the block in increasing order
  `acc = fma(B[k][n], A[m][k], acc)`. One sequential chain per element per block: never split across lanes or
  threads.
- Block 0: `C = acc + bias[n]` (or `acc + 0.0` without a bias). Block `b > 0`: `C = (acc + 0.0) + C`, an `f32`
  addition of the block's sum to what is stored.
- Results do not depend on how rows and columns are divided among threads or SIMD lanes, because vectorisation
  runs across output columns `n`, never across `k`.

For the front end, `K = 400` and `K = 257`, both one block, no bias.

---

## 6. The pipeline

### 6.1 What a caller gives

The engine is called once per chunk by the `sorello-chunk` driver (its contract is `windows/ARCHITECTURE.md`,
section 5, "Chunking"): 1 to 240 000 samples of model input and the chunk's start position, plus the dictionary's
bias graph, or none (part 3). Before the model:

1. Any non-finite sample: the chunk fails.
2. Every sample exactly zero (`-0.0` counts as zero): no words, the model does not run.
3. Fewer than 480 samples: append zeros up to 480 (so `F >= 3` and the deviation is defined).
4. Otherwise the samples go in exactly as given, **at their own length**. The reference engine does not pad a chunk
   to 15 s, and padding would change every feature (the normalisation covers all frames) and the encoder's
   attention. See section 8, risk 1.

The reference engine's lower-level entry point refuses more than 600 s (attention memory grows with the square of
the length). This engine refuses more than 240 000 samples in one recognition call (ruling E5); the chunker never
hands it more. Step 4 is ruling E2.

Order: the non-finite check comes first, then the silence check, then the padding. An empty chunk (0 samples) is
"all zero" and has no words; the chunk contract never makes one.

### 6.2 What enters the encoder (the join with part 2)

- `features`: `f32`, `[F][128]`, frame-major: element `(t, b)` at `t * 128 + b`, `t` the 10 ms frame, `b` the mel
  band in increasing frequency. `F = floor(n' / 160)` where `n'` is the length after step 3 of 6.1. No extra
  trailing frame, no mask, no length tensor: the encoder sees exactly `F` frames.
- The encoder subsamples by 8 in time with three stride-2 convolutions, each giving `ceil(len / 2)` outputs
  (`len > 0`), so `T = ceil(ceil(ceil(F / 2) / 2) / 2) = ceil(F / 8)` encoder frames of 80 ms. A full 15 s chunk:
  `n = 240 000`, `F = 1500`, `T = 188`. 480 samples: `F = 3`, `T = 1`. 0.4 s: `F = 40`, `T = 5`.
- In NeMo's terms the subsampling input is one channel with time as the first spatial axis and the 128 bands as
  the second, and `encoder.pre_encode.out.weight` expects its 4096 inputs ordered `channel * 16 + freq`. Part 2
  specifies the layout it computes in.
- The encoder's output is `[T][1024]` `f32`.

### 6.3 What comes back (the join with part 3)

- The pipeline checks the encoder output: any non-finite value fails the chunk ("encoder produced non-finite
  output"), before the decoder runs.
- The decoder (part 3) returns the emitted non-blank tokens in order, each a `sorello_chunk::Token { id, frame }`
  (token id in 0..1023, encoder frame in 0..T). Several tokens may share a frame. Nothing else crosses: no scores,
  no durations, no end times.
- Words: `sorello_chunk::words(&tokens, &vocabulary, chunk.start())` (3.4) gives the chunk's `Vec<HeardWord>`, each
  word's `start` being `chunk.start() + frame * 1280` (80 ms per frame). Neither engine produces an end time. A
  `WordsError` fails the chunk, and a failed chunk fails the dictation (`windows/ARCHITECTURE.md`, section 5,
  "Chunking").
- The engine returns the words from the recognise function it gives `Transcription::append` and `finish`; the
  transcription joins them in order, and the chunk contract owns everything after that. A cancelled recognition
  is that function returning the engine's own cancelled error (ruling E11).
- The whole-clip text of 3.5 (SentencePiece decoding with the tidy) is the reference engine's; this engine does not
  produce it.

Frame rates: audio 16 000 Hz; features 100 Hz (10 ms); encoder and decoder 12.5 Hz (80 ms, 1280 samples).

### 6.4 Settings

The reference engine's dictation runs with these settings, and the golden data was made with them unless its path
says otherwise:

- Encoder precision `i8x2`: activations split into two residual 8-bit components (part 2). It also offers `f32`,
  `i8x1` and `i8x3`; they change results.
- Decoder weights stored as half precision (part 3, 2.3).
- At load, one warm-up transcription of 15 s of zeros. It only fills caches; it changes no result.
- A per-layer position-projection cache: bit-identical with or without it (part 2).

This engine implements exactly two precisions, `I8x1` and `I8x2` (ruling E13), each proved against the reference
engine's run at that precision; the app computes at `I8x1` (provisional). It does no warm-up transcription and
keeps no position-projection cache; neither changes a bit. Its decoder weights are part 3, 2.3's.

### 6.5 Threading (high level)

Each parallel step divides its outputs into contiguous ranges: with `L` units and `P` parts, part `i` takes
`floor(L / P)` units plus one more if `i < L mod P`, starting at `i * floor(L / P) + min(i, L mod P)`. Every output
element is computed whole by one thread, so the result never depends on the number of threads or on which thread
computes which part. The reference engine runs these steps on a pool of worker threads pinned one per physical
core, at most 16. This engine runs them on threads scoped to the step (`std::thread::scope`), cutting each step
into several parts per thread taken from a shared queue (ruling E30); `ModelOptions::threads` bounds them, and the
app asks for one per core up to eight. Loading may use every core (ruling E28). In the front end: framing with the
DFT product and the power, the mel product, and the log run in parallel, each output row computed whole by one
thread; the mean and deviation are one serial pass.

Chunks are recognised one at a time, in order, on the engine's model thread, while recording continues; chunk
`k + 1`'s audio is appended while chunk `k` is being recognised. Nothing runs two chunks at once.

Privacy: the framed copy of the waveform inside the front end is cleared as soon as the spectrum is computed.
(Pre-emphasis is computed into the frames directly, so there is no other copy.)

---

## 7. Where Sorello's Swift engine differs

The Swift engine (`Sources/SpeechEngine/NativeModel.swift` `VDSPFrontEnd`, `SpeechModel.swift`, `SpeechCore.swift`)
runs the same front-end idea feeding a Core ML encoder. This engine follows the reference engine; these are the
differences.

Inputs and constants that are the same: the window and the filterbank are byte-identical to the
export's (`frontend.f32bin` of kea-b-0.1 equals the export's two F32 tensors); the 1024 pieces of
`vocabulary.json` equal `tokenizer.vocab`'s in order; pre-emphasis, log guard and epsilon values; dither off;
digital silence skipped; short input padded with zeros to 480 samples; non-finite samples refused.

| # | Stage | This engine (and the reference engine) | Swift |
|---|---|---|---|
| F1 | Frames made | exactly `F = floor(n / 160)` | `F + 1`; the last is zeroed after normalisation |
| F2 | Layout and length | `[F][128]`, frame-major, exact length | `[128][1501]` feature-major in a fixed 15 s buffer; frames past `F` zero; `mel_length = F` passed to Core ML |
| F3 | Padding to 15 s | none | features zero-padded to 1501 frames; what the opaque encoder does with them past `mel_length` is unknown |
| F4 | Spectrum | direct DFT: 400-term sequential FMA chain per bin against an `f32` cos/sin basis indexed by window tap | vDSP real FFT of the 512-sample frame (window at offset 56), with a scale calibrated on an impulse; different rounding |
| F5 | DC and Nyquist power | same formula as every bin | computed from the real part alone (`sqrt(r*r)` squared) |
| F6 | Mel product | sequential FMA chain over 257 bins | `cblas_sgemm` (Accelerate's own, unspecified order) |
| F7 | Log | glibc `logf` | Apple's `logf` (differs from glibc's on some inputs) |
| F8 | Mean | `f64` sum, `f64` mean, kept in `f64` | `f64` sum, mean rounded to `f32` |
| F9 | Deviation | `f64(L) - mean` in `f64`, squared in `f64` | `L - mean` in `f32`, widened, squared in `f64`; std rounded to `f32`, then `+ 1e-5` in `f32` |
| F10 | Normalise | `f32((f64(L) - mean) * (1 / (std + eps)))`, one rounding | `(L - mean) / std` in `f32` (subtract, then divide) |
| F11 | Single frame | `std = 0` because `F == 1` | `std = 0` via a NaN check; same result, never reached after padding |
| T1 | Text | The reference engine: words joined by single spaces, then one space stripped before vocabulary punctuation (3.6). **This engine follows Swift here (ruling E3)** | words joined by single spaces, no stripping: a lone `▁` token then `,` gives `word ,` |
| T2 | `<unk>` | word text `<unk>` (in the dictation path); `" ⁇ "` in the reference engine's whole-clip text (3.5) | word text `<unk>` |
| T3 | Vocabulary source | `tokenizer.vocab`, checked as in 3.1 and against the config | `vocabulary.json` (`{"id": piece}`, 1024 entries), no score or config check |
| M1 | Model | kea-b-0.1's `compat/export.safetensors` (`ec05526e...c4995`, ruling M1); the reference engine's own default download is Kea-B 0.0 (`rajb3/kea-b`), different weights (ruling M4) | Core ML bundle made from that same export (`export_sha256` in `Models/model.lock.json` is `ec05526e...c4995`); the Core ML conversion of the encoder is opaque |

The Swift decoder's differences are part 3's.

---

## 8. Risks

Most dangerous first. The first three are settled by rulings; they are kept because an engine that ignored them
would still run.

1. **Chunks are not padded to 15 s** (ruling E2). A chunk is recognised at its own length, padded only below 480
   samples (6.1). An engine that padded would change the normalisation, every encoder frame (attention is global)
   and the transcript, and nothing could be compared with the reference engine.
2. **No space is stripped before punctuation** (ruling E3). The reference engine's transcripts are tidied, so they
   differ from this engine's text wherever the model emits `▁` before punctuation. The golden data records both
   (section 9); compare against the untidied one.
3. **The model is kea-b-0.1** (rulings M1, M4). The danger is golden data made from the wrong file: the reference
   engine's own download is Kea-B 0.0 (`rajb3/kea-b`), which has the same header and tokenizer and different
   weights, so a harness pointed at it runs, and every tensor after the front end disagrees. The golden data
   records the export's SHA-256 (`ec05526e...c4995`) with every run.
4. **`logf`.** The engine carries its own glibc-compatible `logf` (4.5). A glibc older than 2.27 (2018) has a
   different `logf`, and golden data made with it would not match. A one-ulp difference in one log-mel value can
   move an 8-bit activation rounding in the encoder, so "close" is not enough here. The golden `logf_sweep`
   (section 9) pins the reference engine's `logf` directly, and the kernels' tests hold this one to it.
5. **The reference engine's tiers.** The dense products are FMA chains. The reference engine has two x86-64 tiers,
   `avx512` and `avx2` (with or without VNNI); its dense product is one FMA chain per element in both (section 5).
   Its runs at `avx2`, `avx2` with VNNI and `avx512`, and at 3 and 8 threads, are byte-identical, and the golden
   data was made natively (not under emulation) at `avx2`, the tier recorded with the data. A golden set made at
   another tier, or a run that is not reproducible, is not to be trusted.
6. **A SIMD front end that sums across lanes.** The natural way to vectorise a 400-term dot product (several
   running sums) changes the bits. Section 5's rule (vectorise across output columns only) is the contract.
7. **`cos`/`sin`.** Shown robust (4.3); no risk unless someone replaces the formula with a "clean" table.
8. **NeMo itself.** This front end, like the reference engine's, is not bit-identical to NeMo's PyTorch one (DFT
   instead of FFT, `F` frames instead of `F + 1` masked). Comparing the engine with PyTorch shows small
   differences; that is expected.
9. **JSON details.** Duplicate keys (2.1) and numbers compared as `f64` (1.4) cannot matter for the pinned files.

---

## 9. The golden data that pins this part

The reference engine, run on the kea-b-0.1 `compat/` export (its SHA-256 recorded in every index) at precision
`i8x2`, decoder storage F16, the dictation path, tier `avx2`; a second run at `i8x1` holds the encoder output, the
decoder's values, the tokens and the texts. [`README.md`](README.md) says how the files are laid out and read. What
this part's tests compare:

Once per model (`model/`):

- `dft_basis`: `[400][514]` `f32`, the basis before packing (4.3), 822 400 bytes.
- `punctuation` (in the index): the 11 characters of 3.6, as a JSON string.
- `logf_sweep.in`, `logf_sweep.out`: the reference engine's `logf` on a fixed set of inputs: every `f32` from
  `0x33800000` (2^-24) to `0x4B000000` (2^23) with a stride of 4096 bit patterns, both ends included (96 257
  values), as `[N]` `u32` input bits and `[N]` `u32` output bits. It pins 4.5 directly on the reference engine's
  glibc.

Per clip (after the 480-sample padding, if any):

- `samples_in`: `[n]` `f32`, what entered the front end, and `n`, `F`, `T` in the index.
- `power`: `[F][257]` `f32` (after 4.4's squaring). Pins the DFT and the power formula.
- `mel`: `[F][128]` `f32`, before the log. Pins the mel product.
- `log_mel`: `[F][128]` `f32`, after the log, before normalisation. Pins `logf` on real inputs.
- `norm_mean`, `norm_inv_std`: `[128]` `f64` each (4.6 steps 1 and 4).
- `features`: `[F][128]` `f32`, the encoder input (6.2). This is the hand-off to part 2.
- `tokens`, `token_frames`: `[K]` `u32` each, the decoder's output (6.3).
- In the index: `text_transcriber` (3.5, with the tidy) and `text_before_tidy`; `words`, a list of
  `[text, start]` with offset 0.
- For every clip, the dictation path: `chunked_text` (tidied) **and** `chunked_text_before_tidy` (risk 2), plus
  each chunk's `start`, length, `T`, tokens and `words`, and a directory per chunk with its `samples_in`,
  `features`, `encoder_out` and decoder values.

Tokenizer, model-independent (`tokenizer/index.json`, no audio): for each of these id sequences, the reference
engine's two decodings and its words: every single id 0..1023; `[819, p]` and `[5, 819, p]` for each punctuation
piece `p` in 839, 841, 844, 854, 857, 875, 885, 886, 892, 904, 1012; `[0]`, `[0, 5]`, `[5, 0]`, `[819, 819, 5]`,
`[5, 819, 819, 5]`, `[]`. Words are computed with each token at the frame equal to its position, offset 0.

### How this part can be checked again

Every fact of sections 1 to 3 is a fact of the pinned files: parse the export's header (989 tensors: 435 F16, 266
F32, 264 U8, 24 I64; header 108 872 bytes with six trailing spaces; no duplicate keys, no gaps, minimum alignment
4; file 105 299 804 bytes), the manifest's `config` and `tokenizer.vocab`, and compare with the tables. The window
and filterbank can be compared with their formulas (4.2, 4.4). The `logf` of 4.5 can be compared with glibc 2.42's
over every positive finite `f32` (there are no differences), and the DFT basis's hash recomputed under any libm.
The engine's own tests do the rest, bit for bit, against the golden data: every front-end stage of every clip, and
the tokenizer vectors.
