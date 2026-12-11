# The speech engine's specification

These three documents say exactly what Sorello for Windows' speech engine computes, operation by operation, so
that the result is one exact value on every CPU and at every thread count. They are the contract that
`sorello-kernels` and `sorello-engine` are written against, and that their tests hold them to.

What the engine computes is defined by **the reference engine**: the CPU speech engine of another application,
LocalFlow, which runs the same model on Linux. It is not an earlier version of Sorello and shares no code with it.
Its outputs on a set of synthetic clips, recorded at many points along the way, are **the golden data**, and the
tests require Sorello's engine to give the same bits at every one of those points.

| Part | Covers | The code |
|---|---|---|
| [Part 1](part-1-model-and-front-end.md) | The model's export and its checks, the tensor file, the tokenizer, the audio front end (samples to log-mel features), the dense product the front end uses, and the pipeline around the model | `sorello-model`, `sorello-engine` (`frontend.rs`, `weights/`, `model.rs`), `sorello-kernels::math::logf` |
| [Part 2](part-2-encoder.md) | The encoder: subsampling, the 24 conformer layers, the quantisation of activations and the 1-bit projections, every kernel's contract, the transcendental functions and load-time tables, and what each instruction-set tier must do alike | `sorello-kernels`, `sorello-engine` (`encoder/`) |
| [Part 3](part-3-decoder.md) | The decoder: the joint projection, the prediction network, the joint network, the greedy TDT loop, dictionary biasing, and tokens to timed words | `sorello-engine` (`decoder.rs`), `sorello-dictionary` (the bias graph and its `ln` table) |

The code cites them as "part 2, 5.1": part 2, section 5.1. Section numbers are stable; a later change adds a
section rather than renumbering one. A citation such as "ruling E13" is a decision recorded in the appendix of
[`windows/ARCHITECTURE.md`](../../ARCHITECTURE.md).

## The reference engine

The engine is not a translation of Sorello's Mac engine, which runs the encoder through Core ML and whose
arithmetic cannot be compared operation by operation. It computes what LocalFlow's Linux engine computes:
LocalFlow is a separate dictation application, and its engine runs Kea-B on x86-64 with AVX2 and AVX-512
kernels. These documents call it **the reference engine**. Its code was read to learn the model's file format and
arithmetic, which the documents describe in their own words; none of its code is in this repository.

"Bit for bit" means: run on the same audio with the same model, Sorello's engine gives the same `f32` bits as the
reference engine at every point the golden data records, at both activation precisions (`I8x1` and `I8x2`, ruling
E13), on every tier and at every thread count. There is one deliberate exception: audio so loud that its features
are not finite is refused here, where the reference engine answers with words (part 1, 4.7; ruling E25). Where the
two Sorello apps differ (the Mac's Core ML engine and this one), section 7 of part 1, section 9 of part 2 and
section 11 of part 3 say how; the Windows engine follows Sorello's Mac app, not the reference engine, in how words
become text (ruling E3).

## The golden data

The golden data is the reference engine's own outputs at recorded points, on synthetic clips, made with the
pinned model. The tests compare the engine with it, with no tolerance anywhere. It is not in the repository: it is
about 430 MB, and it is the output of code that is not Sorello's. A maintainer who has a copy points
`SORELLO_GOLDEN_DIR` at its root, and `SORELLO_MODEL_DIR` at the pinned model's `compat/` folder.

### How it was made

- **Model:** Kea-B 0.1, `audeolabs/kea-b-0.1` at revision `599307ecead5df505a148934484e478197b8f9ac`,
  `compat/export.safetensors` (`parakeet-binary-v1`, SHA-256 `ec05526e…c4995`, ruling M1).
- **Engine:** the reference engine, built with rustc 1.98.1 for `x86_64-unknown-linux-gnu` in its own release
  profile, run natively (not under emulation) on an x86-64 CPU with AVX-512, AVX-VNNI, AVX2, FMA and F16C. The
  canonical run forces tier `avx2` (AVX2, FMA and F16C, no VNNI), 8 threads, activations `i8x2`, decoder weights
  `f16` (ruling E15). It records intermediate values through a copy of its code changed only to record them;
  an unchanged copy gives the same tokens, text and projections on every clip.
- **Determinism:** a repeat run, the `avx2+vnni` tier and the `avx512` tier are byte-identical over all 1 383 files
  of the canonical run, and 3 threads instead of 8 is identical over the files it wrote. So the scalar reference
  has one target.
- **Clips:** 14 synthetic clips made with macOS's `say` from invented text, mono 16 kHz 32-bit float WAV, pinned by
  SHA-256 (`say` is not deterministic, so the clips are kept, not remade): `short` (1.8 s), `numbers` (9.5 s),
  `names` (5.9 s), `question` (4.3 s), `dictation_commands` (3.9 s, `T = 49`, so `T mod 6 = 1`), `fast` (4.0 s,
  260 words a minute), `medium_20s` (20.7 s, two windows), `long_passage` (51.0 s, four windows), `pause` (9.8 s
  with 5 s of digital silence in the middle), `under_half_second` (0.43 s), `tiny_20ms` (320 samples, padded to
  480), `silence` (3 s of zeros), `quiet_noise` (3 s, amplitude 0.001, not digital silence) and `bias_names`
  (4.0 s, invented names, for the biased decode).

### Layout

```
audio/manifest.json          the clips: name, file, invented text, voice, samples, seconds, SHA-256
audio/<clip>.wav             mono 16 kHz 32-bit IEEE-float WAV
oracle-a/i8x2/               the canonical run (everything below is from it unless the path says otherwise)
  run.json                   tier, threads, precision, compiler, target, decoder storage, shapes
  summary.json               per clip: whole-clip text, chunked text, T
  clips/<clip>/index.json    per clip: metadata, texts, tokens, words, chunks, and the tensor list
  clips/<clip>/<name>.<dtype>
  clips/<clip>/chunk<k>/     each 15 s window of the dictation path: samples_in, features, encoder_out, dec.*
  clips/bias_names/biased/   the decode with an invented dictionary (part 3, 13C)
  model/                     load-time tables (dft_basis, pos_div, pos_emb_188, bn_fold.*), the logf sweep,
                             the punctuation set
  tokenizer/index.json       decodings and words for fixed id sequences (part 1, section 9)
  kernels/kernels.json       part 2, section 8's inputs through the reference engine's own kernels, per tier
  decoder_synth/<T>.<seed>/  the decoder alone on synthetic encoder output (part 3, 13A)
oracle-a/i8x1/               the same clips at I8x1: encoder_out, dec.*, tokens, texts
comparison.json              each clip's text from the reference engine, the Mac's Core ML engine and NeMo, side by side
```

The golden folder also holds runs at the reference engine's other precisions (`oracle-a/i8x3`, `oracle-a/f32`),
transcripts from the Mac's Core ML engine (`oracle-b/`) and from the model in 32-bit NeMo (`oracle-c-*.json`), and
a set made with Kea-B 0.0 (`second-data-point-kea-b-0.0/`), which is not golden for v0. No test reads them.

Every directory with tensors has an `index.json` whose `tensors` list gives, for each, `name`, `file`, `dtype`
(`f32`, `f64`, `i32`, `u32`, `i8`) and `shape` (row-major, little-endian, no header). A test finds a clip by name,
`oracle-a/<precision>/clips/<clip>/index.json`, then the tensor by `name`. What each tensor is, by name, is listed
in section 9 of part 1, section 11 of part 2 and section 13 of part 3. A clip's index also holds its texts:
`text_transcriber` and `text_before_tidy` (the whole clip), `chunked_text` and `chunked_text_before_tidy` (the
dictation path), `words` (`[text, start_sample]`, offset 0), and `chunks` (each window's start, length, `T`, tokens
and words). The texts "before tidy" are what Sorello's engine must give (ruling E3).

For the two longest clips (`medium_20s`, `long_passage`), the subsampling's intermediate values, the layer-0
sub-steps and layers 2 to 22 are left out to save space; their index lists what was left out under `trimmed`.

### Names in the golden data

The data was made outside Sorello, and some of its file names and index keys use that work's own words. What
each means here:

| Name | Where | Means |
|---|---|---|
| `oracle-a` | directory | the reference engine's runs (`oracle-b` is the Mac's Core ML engine, `oracle-c` NeMo; "oracle" means only "a source of expected answers") |
| `text_transcriber`, `transcriber_agrees` | clip index, `summary.json` | the reference engine's whole-clip text, made by its whole-clip entry point (part 1, 3.5, with the tidy of 3.6); whether that entry point and the recorded pipeline gave the same result |
| `text_before_tidy` | clip index | the same whole-clip text before the tidy of part 1, 3.6 |
| `chunked_text`, `chunked_text_before_tidy` | clip index, `summary.json` | the dictation path's text, in 15 s windows, as the reference engine types it (tidied), and before its tidy; Sorello's engine must give the second (ruling E3) |
| `decode`, `sentencepiece_decode`, `words` | `tokenizer/index.json` | the reference engine's ways of turning ids into text: `sentencepiece_decode` is part 1, 3.5's steps 1 and 2, `decode` adds the tidy of step 3 (so `[5, 819, 839]` gives `the ,` and `the,`); `words` is its word rule, which for kea-b's vocabulary is Sorello's (part 1, 3.4) |
| `digital_silence`, `padded_to_480`, `samples_in_file` | clip index | whether the clip is all zeros; whether it was padded to 480 samples (part 1, 6.1); its length before padding |
| `rustc`, `tier`, `available_tiers`, `threads` | `run.json`, indexes | how the reference engine was built and run: its compiler, the tier it was forced to (`avx2`), the tiers its CPU offered, its thread count |
| `avx2`, `avx2+vnni`, `avx512` | keys of `kernels/kernels.json` | the reference engine's instruction-set tiers; the vectors are identical under each |
| `n1`, `n2`, `n3` | quantiser cases in `kernels.json` | one, two or three INT8 components: `I8x1`, `I8x2`, and a third precision Sorello does not implement |
| `agreement.json` | `decoder_synth/` | the decoder-only runs compared across thread counts and tiers (all identical) |
| `note` | indexes | a sentence for a human reader; no test reads it |


The whole-clip run pads to 480 samples as the dictation path does, but runs digital silence through the model; the
dictation path skips an all-zero chunk. So `silence` has tensors.

### Using it

- `SORELLO_GOLDEN_DIR` (the golden folder's root) and `SORELLO_MODEL_DIR` (the pinned model's `compat/` folder)
  turn on the tests that need them, in `sorello-kernels`, `sorello-engine`, `sorello-transcribe` and
  `sorello-app`. A test that needs a folder that is not set prints that it was skipped, loudly, and passes.
- `SORELLO_REQUIRE_GOLDEN=1` makes such a test fail instead, so a full run cannot pass by skipping.
- `make check` runs the tests, then, when both folders are set, a golden pass over the engine's crates: in release
  (debug builds skip the engine's long clips and its scalar-against-NEON comparison), with
  `SORELLO_REQUIRE_GOLDEN=1`.
- On Windows the same tests, built for the Windows targets, are the proof that the engine computes the same bits
  there; [`windows/VERIFICATION.md`](../../VERIFICATION.md) says how to run them. They have not yet run on
  Windows.
