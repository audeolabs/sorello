# Verifying Sorello for Windows on Windows

Nothing in `windows/` has run on Windows. Everything that does not need Windows is proved on a Mac by the crates'
own tests (`make check`), and the speech engine is proved there bit for bit against the reference engine's golden
data (`docs/engine/README.md`). The Win32 code has been compiled and linked for ARM64 and x64, and read against
Microsoft's documentation, and nothing more. This document is the list of checks that will say whether it works:
every behaviour that only Windows, or only an x86-64 CPU, can show, each with how to make it happen and what
passes. Until a check has been run and passed, the behaviour it covers is unproved, whatever the code says.

**A row is always cited with its crate**, because the same number means different things in different places: S4 is
a shortcuts row, a shell row, and the number of a ruling. Each crate's section numbers its rows, and the numbers
are the ones the code and `windows/ARCHITECTURE.md` cite. Numbers repeat across crates (the shell and the shortcuts
both have an S1; the persistence and the insertion both have a V1), so a row is cited with its crate: "insertion
V13", "shell S2", "shortcuts S22", "first-run step 5". A letter and number on its own, such as W18, A17 or U7, is a
ruling, recorded in the appendix of `windows/ARCHITECTURE.md`.

**What a row asks for.** "By hand" is done by a person at the Windows machine. "Scripted" or "probe" means a small
developer executable over the crate's public API, never packaged, that prints only what was decided (outcomes,
states, counts, timings, error codes), never audio, text, keys, device names, window titles or paths (rulings W18
and A11). "Record" means the row has no fixed answer yet: write down what Windows did, because the code or the
contract may have to follow it. Test text is invented and test audio synthetic; no real dictation, transcript or
clipboard content goes into a report.

Sections: the first run, in order · `sorello-transcribe` · `sorello-kernels` · `sorello-engine` · `sorello-chunk` ·
`sorello-design` · `sorello-text` · `sorello-core` · `sorello-files` · `sorello-dictionary` · `sorello-persistence`
· `sorello-model` · `sorello-ui` · `sorello-win-shortcuts` · `sorello-win-capture` · `sorello-win-insertion` ·
`sorello-win-shell` · `sorello-app` (the shell).

---

## The first run, in order

The order in which someone with Windows should look, so that the first hour finds the worst problems first:
anything that stops the engine or the app starting, then anything that stops a dictation, then anything that loses
text, then everything else. Each step names the rows in the crates' sections with the detail.

**Machines.** Windows 11 24H2 on ARM64, and Windows 10 22H2 on x64 (the baseline-instruction build, ruling E17). A
user account that is not an administrator. A second account for switching. A USB microphone if there is one.

**Build.** `make -C windows app` on the Mac (both targets), copy `build/<target>/Sorello Dev.exe` and its notices.
For the test runs, also cross-build the test binaries (`cargo test --no-run --target <triple>`) and copy the model
(`kea-b-0.1/compat`) and the golden data; set `SORELLO_MODEL_DIR` and `SORELLO_GOLDEN_DIR` on Windows.

**Step 0: the engine alone.** Before the app, run `sorello-transcribe` (its section below, transcribe T-V1 and
T-V2). It needs no window, microphone, hook or UI, only the model, the golden clips and a console, and in a minute
it says whether the engine loads the pinned model on Windows and hears what it hears on the Mac.

**What the app is.** `sorello_app::run` starts the whole app: one copy, the data folder, the platform, the Rune
shell (main window, setup, the pill's overlays, the tray), the session and the keyboard hook. On the Mac the
composition runs over a simulated platform with the real engine (`cargo test -p sorello-app`); the shell itself
has run only through that simulation.

---

### Hour one: does it start, does a dictation land

| # | Check | How | Passes when | Detail |
|---|---|---|---|---|
| 1 | The executable starts and stays | Double-click `Sorello Dev.exe` on each machine | A tray icon appears within 3 s; no error dialog; Task Manager shows one process; `%LOCALAPPDATA%\Sorello Dev` exists. No `libunwind.dll` or `VCRUNTIME` missing (ruling B5) | shell D1, D4 |
| 2 | One running copy | Launch it again | The first copy's main window comes forward; the second process exits within 1 s | app SH2; ruling W4 |
| 3 | The hook is alive after Rune's loop starts | Hold Left Ctrl + Left Windows (W13) over Notepad | The pill drops in at the top of Notepad's monitor; Start does not open on release | shortcuts S1, S2, **S22** (the start order: the shell starts the hook from an update queued before Rune's loop runs, so on the UI thread once the loop has taken raw input, with or without a window (app SH1); if winit re-registers raw keyboard input later, the watchdog goes deaf and nothing says so) |
| 4 | The download, then ready without a relaunch | Setup's Download on a fresh profile | About 106 MB fetched; the status goes to Preparing then Ready with no relaunch; only the pin's host and its redirects are contacted | model M-V8, M-V12; shell N1; composition: `AppEvent::Download(Installed)` prepares the engine |
| 5 | The engine computes the same bits on Windows | `cargo test -p sorello-engine` with the model and golden data, on both machines | Every test passes, none skipped (`SORELLO_REQUIRE_GOLDEN=1`). On x64 this runs the scalar kernels with their own `fma` and rounding; the DFT basis and position table depend on the C runtime's `f64` `sin`, `cos`, `exp` (U7) | engine EN1, EN2; kernels KR1, KR2 |
| 6 | The composition's own suite on Windows | `cargo test -p sorello-app` with the model and golden data | Every test passes, none skipped. This is the Mac's proof again on Windows' threads, clocks and file system (temporary folders, the Run Log's WAV, the dictionary's replace) | the `sorello-app` section |
| 7 | A real dictation lands | In Notepad, after "Notes:", hold the shortcut and say "send the draft before lunch", release | " Send the draft before lunch." (or what the engine hears) appears at the cursor; the clipboard holds what it held before (copy something first, paste after); the Run Log lists the entry and plays it back at the right pitch | insertion V1; capture 2, 3; shell P1 |
| 8 | Speed | Dictate 10 s; time from release to text, five times, on each machine. Repeat with `ModelOptions::recommended()` at 4 threads (a developer build) | ARM64: under 1 s. x64 baseline: write down the real-time factor (E17 expects 0.25 to 0.8). If the ARM64 laptop has efficiency cores, compare 4 with 8 threads | engine EN3; transcribe T-V5 |

### Hour two: nothing is lost

| # | Check | How | Passes when | Detail |
|---|---|---|---|---|
| 9 | Escape | Hold, speak, press Escape before releasing | The pill leaves, nothing is pasted, and Escape does not reach Notepad. Escape with nothing in progress reaches Notepad | shortcuts S7; the session's rule 6 (`sorello-core`) |
| 10 | An elevated window | Dictate into Notepad run as administrator | The pill says "That window runs as administrator. Press Ctrl+V to paste."; Ctrl+V pastes the text; shortcuts pause while it is in front | insertion V5, V6; shortcuts S12 |
| 11 | Microphone access off | Settings → Privacy & security → Microphone → desktop apps off; dictate | "Microphone access is off in Windows Settings"; its button opens that page. General's microphone row says it is not allowed (ruling A2) | capture 18, 21; W1 |
| 12 | Lock and sleep while recording | Hold to talk, press Win+L while still holding; also close the lid mid-dictation | The recording stops and is transcribed and pasted after unlock or not at all (the window changed: left on the clipboard). No key stays down; the next press works | shell S2, S6; shortcuts S20; composition: `SystemInterrupted` then `system_interrupted` |
| 13 | Quit during a paste | Dictate a long passage, choose Quit from the tray while the pill waits | The app is gone within 18 s at worst (ruling A24; usually under 1 s); the clipboard is the user's again; after relaunch the Run Log has the entry, with audio | insertion V17, V34; ruling A24 |
| 14 | Windows shutting down with Sorello running | Restart Windows mid-dictation and when idle | No "app is preventing shutdown" for long; after sign-in the Run Log is intact. Record whether Rune ran the quit sequence at all (ruling A25) | app SH12 |
| 15 | Clipboard history | Win+V after dictating | The dictation is not listed; the user's earlier clip is listed once | insertion V4; ruling W8 |
| 16 | Quit, and see that the quit sequence ran | Choose Quit from the tray with nothing in progress; then again with a dictation waiting | The quit sequence runs (ruling A30): the hook stops first, as Quit is chosen (rulings A8, A32), then the session's order; the tray icon goes and the process exits within its bounds (ruling A24) | the `sorello-app` and `sorello-win-shell` sections; app SH3, SH15, SH17, SH18, SH19 |
| 17 | No connection but the model's | Watch the app's connections (Resource Monitor, Network, filtered to it) from launch through setup's download and a dictation; repeat with `RUNE_PERF=1` set in the user's environment | The only connections are to the pin's host and the hosts it redirects to, and only after Download is pressed; with `RUNE_PERF=1` nothing connects to a local listener either (ruling A29) | model M-V12; shell N2, N4; the `sorello-app` and `sorello-win-shell` sections |

### After that: the rest, by area

- **The pill and windows.** ui 1 to 15: transparency, click-through, the Stop and Cancel windows (U11),
  placement on the monitor of the window in front with the taskbar on each side (U3: read each time the pill comes
  out of hiding or a new dictation starts), fractional scales, animation effects off, Narrator, no
  DirectComposition (U12), fonts, menus, keyboard, DPI changes, IME.
- **Shortcuts in depth.** shortcuts S3 to S32 (layouts, AltGr, Num Lock, the menu mask, repeats,
  Filter Keys, the lost hook, Remote Desktop, the Copilot key).
- **Capture in depth.** capture 4 to 40 (release, abort, chosen and unplugged devices, stable IDs, format changes,
  exclusive mode, the Insider prompt, stalls). The composition's part: a choice stored before the stable ID is
  upgraded when the device list arrives (capture 36).
- **Insertion in depth.** insertion V2 to V40.
- **Launch at login.** shell L1 to L11; the composition's part: a launch with `--login` opens nothing
  unless setup is needed (ruling W4), and General's switch shows what Windows has after each change (ruling U17).
- **Files, persistence and the model on NTFS.** The `sorello-files`, `sorello-dictionary`, `sorello-persistence`
  and `sorello-model` sections (files held by other processes, Defender, torn markers, free space).
- **No trace of content.** With the developer diagnostics build (a debug build, whose diagnostics go to standard
  error: `sorello.exe 2> file`, ruling A20), run first-run steps 7 to 17 and read every diagnostic: only enums, ids
  and numbers, no text, key, path or device name (rulings W18 and P1).

---

## `sorello-transcribe`: the engine on Windows first

The tool is the first thing to run on a Windows machine: before the app's shell, before the test suites, it says
in a minute whether the engine loads the pinned model there and hears what it hears on the Mac. It needs no window,
no microphone, no hook and no UI, only the model, the golden clips and a console. It is never packaged (ruling
A11).

### Build (on the Mac)

The two `.exe` files, release, statically linked (ruling B5), from the `windows/` directory with the cross settings
the Makefile passes (`LLVM_MINGW` set):

```sh
# with the Makefile's cross_env (LLVM_MINGW and the linker, dlltool and CC settings it derives), for each target:
cargo build --release -p sorello-transcribe --target aarch64-pc-windows-gnullvm
cargo build --release -p sorello-transcribe --target x86_64-pc-windows-gnullvm
```

Built this way on a Mac (and not yet run), they are console executables of about 1.7 MB that import only Windows'
own DLLs and the UCRT API sets. The x64 one holds AVX2 code only in `memchr`'s run-time-selected search, so it runs
on a baseline x86-64 CPU (ruling E17).

Copy to the Windows machine: `<target dir>/<triple>/release/sorello-transcribe.exe` for its architecture, the model
directory `kea-b-0.1/compat` (five files, about 106 MB), and from the golden data `audio/` (the 14 WAV files and
`manifest.json`) and `oracle-a/i8x1/summary.json` and `oracle-a/i8x2/summary.json` (the expected texts are each
clip's `chunked_text`; for every clip it equals `chunked_text_before_tidy`, which is what the tool prints).

To run the tool's own tests there instead (they compare every clip's text for you), cross-build them with `cargo
test --no-run --release -p sorello-transcribe --target <triple>` and copy the `model-*.exe` and `inputs-*.exe` test
binaries from `<target dir>/<triple>/release/deps/` together with `sorello-transcribe.exe`; the tests find the
executable by the absolute path Cargo compiled into them, so for this route keep the same layout or prefer T-V2.

### Checks

Run in PowerShell, in a folder holding the copied files. `$m` is the model directory, `$a` the golden `audio`
folder.

| # | What | How | Passes when |
|---|---|---|---|
| T-V1 | It starts, and says how it runs | `.\sorello-transcribe.exe --model $m $a\short.wav` | Exit code 0 (`$LASTEXITCODE`). Standard error's first line is `sorello-transcribe: tier neon (this CPU runs scalar, neon), precision i8x1, N threads per recognition, release build, aarch64` on ARM64 (or `tier scalar (this CPU runs scalar)` on an ARM64 CPU without the dot-product extension), and `tier scalar (this CPU runs scalar), …, x86_64` on x64. N is the machine's logical processors up to 8. No missing-DLL dialog (`libunwind.dll`, `VCRUNTIME`): ruling B5. Standard output is one line, `Send the draft before launch.` (sic: the engine's text for this clip, the same as the Mac's) |
| T-V2 | The engine hears what it hears on the Mac, at both precisions | `.\sorello-transcribe.exe --model $m --precision i8x1 (gci $a\*.wav \| sort Name) > i8x1.txt`, the same with `i8x2` | Exit code 0. Each file is one line, in the order given (sorted by name: `bias_names`, `dictation_commands`, `fast`, `long_passage`, `medium_20s`, `names`, `numbers`, `pause`, `question`, `quiet_noise`, `short`, `silence`, `tiny_20ms`, `under_half_second`), and each line equals that clip's `chunked_text` in `oracle-a/<precision>/summary.json`, exactly. `quiet_noise`, `silence` and `tiny_20ms` give empty lines. This is the proof on Windows: the kernels' `fma` and rounding, the C runtime's `f64` trigonometry in the DFT basis and position table (ruling U7), and the chunker's `log10` (the `sorello-chunk` section) all feed these texts |
| T-V3 | Tiers and threads change nothing | On ARM64, T-V2 again with `--tier scalar --threads 1`, and with `--threads 3` | Identical output files (`fc.exe /b`) |
| T-V4 | The x64 build under emulation | On an ARM64 machine, run the x64 `.exe` as T-V2 | First line says `x86_64` and `tier scalar`; output identical. (This shows the scalar kernels' own `fma` under Prism emulation; it is not a substitute for a real x64 CPU) |
| T-V5 | Speed (first-run step 8) | `.\sorello-transcribe.exe --model $m --stages $a\long_passage.wav $a\medium_20s.wav $a\short.wav`, three times, on an otherwise idle machine | Write down the per-file `real-time factor` and the per-window stage lines. ARM64: a 15 s window well under 1 s. x64 baseline: E17 expects a real-time factor of 0.25 to 0.8. Note the machine, its power plan and whether it was on battery |
| T-V6 | A dictionary biases as on the Mac | Write `dict.json`: `{"apps":[],"entries":[{"strength":2.0,"text":"Zorvek"},{"strength":1.0,"text":"Quillamore Station"}],"ignore":[],"version":1}`; `.\sorello-transcribe.exe --model $m --dictionary dict.json $a\bias_names.wav` | Output `Take the shuttle to Quillamore Station and ask for Zorvek at the front desk.`, at `--precision i8x1` and `i8x2`; `dict.json` unchanged; nothing left in `%TEMP%` named `sorello-transcribe-*` |
| T-V7 | Paths and refusals on Windows | `--model C:\nowhere`; a model folder with one byte of `export.safetensors` changed (a copy); a 44.1 kHz WAV; a WAV path with non-ASCII characters (`C:\Temp\Prüfung ö\short.wav`) | Exit 2 and `model: there is no model there: …`; exit 2 and `model: its files are not the pinned model's: …`; exit 2 and `<name>.wav: is 44100 Hz, …`; the non-ASCII path transcribes normally. No message prints the model folder's path |
| T-V8 | Its own tests | With `SORELLO_MODEL_DIR`, `SORELLO_GOLDEN_DIR` and `SORELLO_REQUIRE_GOLDEN=1` set, run `cargo test -p sorello-transcribe` on a Windows machine with the toolchain, or the copied test binaries | Every input and model test passes, none skipped |

### What a failure means

- T-V1 fails to start: the static linking (ruling B5) or the `.exe` itself; nothing about the engine is known yet.
- T-V1 says `model: the engine refuses it: …`: the export opened and matched the pin, but `Model::load` refused a
  rule (named in the message) on Windows: a loader difference, most likely in reading the configuration's numbers.
- T-V2 differs on some clips only: compare `--precision` and `--tier scalar`; if the scalar tier differs too, the
  difference is in the C runtime's maths (ruling U7: the DFT basis and position table, the chunker's `log10`) or
  the x86 `fma`; the engine's own suite (`cargo test -p sorello-engine`, first-run step 5) then names the first
  stage that differs.
- T-V2 hangs: the engine's model thread or its scoped worker threads; rerun with `--threads 1`.

---

## `sorello-kernels`

The kernels are the engine's arithmetic, in a scalar tier and a NEON tier that give the same bits (ruling E14:
no AVX2 in v0, so x86-64 runs the scalar tier). On the Mac their tests hold every kernel to the specifications'
worked values, to the reference engine's own kernel vectors, and every tier to the scalar one. Two things only
Windows shows: the scalar code compiled for x86-64, which no Mac runs, and the C runtime's `fmaf` and `rintf`. The
kernels themselves call no maths function: `math::fma` and `math::rne` use the instruction where the target has it
(AArch64; x86-64 only when built with `fma` and `sse4.1`) and exact software of their own (`fma_portable`,
`rne_portable`) elsewhere, because on baseline x86-64 Rust's `f32::mul_add` and `f32::round_ties_even` call the C
runtime (UCRT, imported from `api-ms-win-crt-math`). The tests use those two as the reference, so on baseline x64
the `math` tests prove the portable forms equal to UCRT's.

| # | What | How | Passes when |
|---|---|---|---|
| KR1 | The whole suite on both targets | `cargo test -p sorello-kernels` built for `aarch64-pc-windows-gnullvm` and `x86_64-pc-windows-gnullvm`, run on an ARM64 and an x64 machine, with `SORELLO_GOLDEN_DIR` set and `SORELLO_REQUIRE_GOLDEN=1`, in debug and in release | Every test passes, none skipped. On x64 this is the only run of the scalar code compiled for x86-64 |
| KR2 | The x86-64 arithmetic with the hardware as reference | On an x64 CPU that has FMA and SSE4.1, KR1's `math` tests again with `RUSTFLAGS="-Ctarget-feature=+fma,+sse4.1"`, which makes `f32::mul_add` and `f32::round_ties_even` the instructions | Every test passes. If only KR1's run fails, look at UCRT's `fmaf` or `rintf` before at `fma_portable` or `rne_portable` |
| KR3 | NEON on Windows ARM64 | KR1 on ARM64; note what `Tier::available()` reports | `scalar, neon` on every Windows 11 ARM CPU (all have the dot-product extension); every cross-tier test passes |

---

## `sorello-engine`

The engine is proved on the Mac bit for bit against the reference engine's golden data, at both precisions, on
the scalar and NEON tiers and at 1, 3 and 6 threads, with no tolerance anywhere (`docs/engine/README.md`). What
depends on Windows: three load-time tables built with the C runtime's `f64` functions (the DFT basis's `cos` and
`sin`, part 1, 4.3; the position table's `sin` and `cos`, and its divisors' `exp`, part 2, 6.4; ruling U7), each
pinned by a SHA-256 the tests assert; the whole suite on x86-64, which runs the scalar kernels; and the cost of
starting threads, which the encoder does for every step (ruling E30).

| # | What | How | Passes when |
|---|---|---|---|
| EN1 | The whole suite on both targets | `cargo test --release -p sorello-engine` built for each target and run on an ARM64 and an x64 machine, with `SORELLO_MODEL_DIR`, `SORELLO_GOLDEN_DIR` and `SORELLO_REQUIRE_GOLDEN=1` (first-run step 5) | Every test passes, none skipped |
| EN2 | The two tables built with the C runtime | Within EN1: the unit tests that build the DFT basis and the `T = 188` position table (with its divisors) and assert their hashes (`b6ee99c7…`, `534a9cf8…`, `7d15615e…`) | All three hashes equal, on both architectures. If one differs, the C runtime's `f64` `cos`, `sin` or `exp` is further from correct than the margins in part 1, 4.3 and part 2, 6.4 allow: the engine must carry its own, as it does `logf` |
| EN3 | Speed, and what starting threads costs | First-run step 8 and transcribe T-V5; also time one 15 s chunk at 1 thread and at 6 (`--threads`) | Write down the times with the machine and its power plan. ARM64: a 15 s window well under 1 s. x64 baseline: a real-time factor of 0.25 to 0.8 is expected (ruling E17). The encoder starts its scoped threads per step (about 4,100 thread starts a chunk at 6 threads, measured on a Mac at 30 to 45 ms of a 270 ms chunk); on Windows that cost is estimated to be higher and has not been measured (ruling E30). Speed is never timed under a low-priority job runner (ruling E31) |

---

## `sorello-chunk`

Everything in `sorello-chunk` is checked on the Mac by `cargo test -p sorello-chunk`, except one dependency on the
platform (ruling U7).

| # | What | How | Passes when |
|---|---|---|---|
| CH1 | Speech detection's `log10` on a boundary | "Quick" below, on ARM64 and x64 | `a_frame_exactly_at_the_onset_level_is_not_speech` passes |
| CH2 | The whole suite, the shared vectors included | "Full" below, on ARM64 and x64 | Every test passes |

### What depends on Windows

Speech detection in the silence compactor computes each 10 ms frame's level as
`10 * f64::log10(mean square)` and compares it with thresholds (`src/compactor.rs`, `SpeechDetector::is_speech`).

| | Mac | Windows (`*-pc-windows-gnullvm`, llvm-mingw ucrt) |
|---|---|---|
| Where `log10` comes from | macOS `libm`, the same function the Mac's Swift calls | `ucrtbase.dll`, imported through `api-ms-win-crt-math-l1-1-0.dll` (seen with `llvm-objdump -p` on the cross-built test executables, both architectures) |
| Rounding | Correctly rounded on all 3,787 distinct mean squares the shared vectors produce, checked against 60-digit decimal | Unknown; may differ by Windows build and by architecture |

Nothing else in the crate touches the platform.
- Unicode data is compiled in, from the `unicode-*` crates and Rust's own `char` tables.
- There is no I/O.
- Positions are integers, and every other floating-point operation is an IEEE-754 operation that rounds the same
  everywhere.

### Why it matters little, and where it would show

A different `log10` changes a decision only for a frame whose level lies within a few ulps of a threshold
(`floor + 10` or `floor + 6` dB) or of the floor itself.
- **Real audio essentially never lands there.**
- **The shared vectors stay far away:** their closest frame is 7.1 × 10^10 ulps from a boundary, and a `log10`
  shifted by up to ±1024 ulps decides every vector frame alike. So the vectors pass on Windows unless its `log10`
  is grossly wrong.
- **One contract test sits exactly on a boundary:** `a_frame_exactly_at_the_onset_level_is_not_speech`.
  - Its first frame has mean square `0.0010000000000000002`, whose correctly rounded `log10` is exactly −3, so
    its level is exactly −30.0 dB: not speech, as on the Mac.
  - Its second frame has mean square `0.0010000000000000007` (level −29.999999999999996): speech.
  - A `log10` that is not correctly rounded at those two inputs fails this test.

### How to run it

The check runs on Windows 11 on both ARM64 and x64, because `ucrtbase.dll` differs by architecture. Record the
Windows build (`winver`, or `[Environment]::OSVersion` in PowerShell) with the result.

### Quick: the contract tests alone, cross-built on the Mac

The contract test executable reads no files.

On the Mac, from `windows/` in the worktree:

```sh
export PATH="$LLVM_MINGW/bin:$PATH"   # LLVM_MINGW names the llvm-mingw toolchain's folder (ruling B6)
cargo test -p sorello-chunk --test contract --target aarch64-pc-windows-gnullvm --no-run
cargo test -p sorello-chunk --test contract --target x86_64-pc-windows-gnullvm --no-run
```

Each command prints the path of the executable it built:

```
target/<target>/debug/deps/contract-<hash>.exe
```

Copy that executable to the Windows machine. If it asks for `libunwind.dll`, copy the one for the same
architecture beside it, from the llvm-mingw toolchain:

```
$LLVM_MINGW/<arch>-w64-mingw32/bin/libunwind.dll
```

Then run, in PowerShell:

```powershell
.\contract-<hash>.exe a_frame_exactly_at_the_onset_level_is_not_speech --exact
.\contract-<hash>.exe
```

### Full: every test, including the shared vectors

The vectors test finds `Tests/Vectors/chunking-vectors.json` through the path cargo compiled into it, so it has to
be built where it runs. On the Windows machine, with a checkout of the branch and Rust 1.99.1 (the version in
`windows/rust-toolchain.toml`):

```powershell
cd <checkout>\windows
cargo test -p sorello-chunk
```

Pass `--target aarch64-pc-windows-gnullvm` or `--target x86_64-pc-windows-gnullvm`, with llvm-mingw on `PATH`,
to test the same build the app ships with. Line endings don't matter: the vectors are JSON.

### What passes

- **Quick:** `a_frame_exactly_at_the_onset_level_is_not_speech` passes, and every other contract test passes.
- **Full:** every contract, no-panic and vectors test, and the doctests.

### If it fails

- **The boundary test fails but the vectors pass:** Windows' `log10` rounds differently at 0.001. The Windows
  app may decide a frame differently from the Mac only when that frame sits within an ulp or so of a threshold.
  Record it with the Windows build and architecture. The choices are:
  - accept the difference;
  - carry a correctly rounded `log10` in the crate;
  - compare in the linear domain, which changes the contract.
  Don't weaken the test to make it pass.
- **Any vector case fails:** this is not a rounding difference (the margins are about 10^10 ulps). Treat it as a
  bug and investigate before anything else.

---

## `sorello-design`

Everything in `sorello-design` is checked on the Mac by `cargo test -p sorello-design`, and its choreography was
compared with the Mac's own `PillView`. One thing depends on the platform: the C runtime's maths functions (ruling
U7).

| # | What | How | Passes when |
|---|---|---|---|
| DS1 | The values computed with the C runtime's maths | "How to run it" below, step 1 or 2, on ARM64 and x64 | Every one of the 4,444 values within 1e-6 of the Mac's ("What passes" below) |
| DS2 | The whole suite | Step 3 below, on ARM64 and x64 | Every test passes |

### What depends on Windows

| Function | Where the crate uses it |
|---|---|
| `exp` | The springs (`motion.rs`), the recorder's follower and its Gaussian softening, the shimmer's glow (`wave.rs`) |
| `pow` (`f64::powf`) | How much a level swells the wave (`wave.rs`), the neck's thinning (`bud.rs`), WCAG luminance (`palette.rs`) |
| `sin`, `cos` (`sin_cos`) | The springs, the neck's points and handles |
| `acos`, `hypot` | The neck |
| `log10f` (`f32::log10`) | The level meter's dBFS |
| `fmod` (`%` on `f64`) | The shimmer's sweep; exact by IEEE 754 in any conforming library |
| `floor`, `ceil`, `round` | The pixel grid; exact by IEEE 754; imported only on x64 (ARM64 has instructions) |

`sqrt` is correctly rounded everywhere by IEEE 754 and is an instruction on both architectures.

On the Mac these come from macOS `libm`. In the cross-built Windows test executables they are imported from
`api-ms-win-crt-math-l1-1-0.dll`, which is `ucrtbase.dll`, as `llvm-objdump -p` shows for
`tests/platform.rs` built for `aarch64-pc-windows-gnullvm` and `x86_64-pc-windows-gnullvm`. `ucrtbase.dll`'s
results may differ from Apple's in the last bit, and by architecture.

### Why it matters little

Everything the functions feed is drawn. A difference in the last bit moves a dot or an edge by far less than a
millionth of a DIP. It can matter only where a result is compared with a threshold:
- the spring settling within 0.01, so the pill stops drawing a frame earlier or later;
- the shimmer's glow cut at 0.01;
- the neck appearing at `REACH`;
- the meter's peak.

Even then the result is one frame drawn or not drawn, or a hundredth of a level, never a visible difference.
Nothing here feeds text, storage or the session.

### How to run it

On Windows 11, on both ARM64 and x64, because `ucrtbase.dll` differs by architecture. Record the Windows build
(`winver`) with the result.

1. With the repository and the Rust toolchain on the Windows machine, run from `windows\`:
   `cargo test -p sorello-design --test platform -- --nocapture`.
2. Without a toolchain there, cross-build on the Mac and copy the test executable across. The reference values are
   built into it (`include_str!`), so it needs no other file. Build with:

   ```
   env CARGO_TARGET_<TARGET>_LINKER=<llvm-mingw>/bin/<arch>-w64-mingw32-clang \
     cargo test -p sorello-design --target <arch>-pc-windows-gnullvm --no-run
   ```

   Then run `platform-<hash>.exe --nocapture` on the Windows machine.
3. Also run the whole suite (`cargo test -p sorello-design`) once on each architecture. It holds every other rule,
   and none of its tests sits on one of the thresholds above.

### What passes

The test prints one line, for example
`4444 values, 0 not bit-identical to the Mac's, worst 0e0 at`, and passes when every one of the 4,444 values is
within 1e-6 of the Mac's (`TOLERANCE` in `tests/platform.rs`). The values cover:
- the palette's luminance and contrast;
- 300 levels from the meter;
- the pill in motion at 200 % and 125 %, with and without Reduce Motion. That is every third frame of 4 s of
  showing, changing form and hiding, with the voice heard at 60 frames a second: each outline's edges, radii and
  opacity, the bud and its neck, and each content's opacity and dot sums.

On the Mac every value is identical to the bit.

On Windows:
- **Some values not bit-identical, the worst well under 1e-6:** expected; record the count and the worst value.
- **A failure:** read the label it names.
  - A label in a frame where the body has just settled, or where the neck is just letting go, is a threshold
    landing the other way. Look at the neighbouring frames' values: if they agree to 1e-9, the difference is one
    frame of motion and harmless. Note it, and leave the reference alone.
  - Anything else means a function that differs grossly from the Mac's, and needs a look before release.

The reference values are written by `cargo test -p sorello-design --test platform -- --ignored` on the Mac. That
is an ignored test that writes `tests/data/platform-mac.txt`. Run it only when the values are meant to change,
and never on Windows.

---

## `sorello-text`

`sorello-text` depends on nothing Windows provides: its Unicode tables are compiled in (the `unicode-*` crates and
Rust's own `char` tables), it does no I/O, and it uses no floating-point maths function. Its known differences
from the Mac (Unicode versions, private-use letters) are the same on every platform and are stated in its contract.

| # | What | How | Passes when |
|---|---|---|---|
| TX1 | The suite on both targets | `cargo test -p sorello-text`, built for each target, on ARM64 and x64 | Every test passes, the shared vectors included |

---

## `sorello-core`

`sorello-core`, the session, depends on Windows only through `std`: its threads, channels and monotonic clock.
Every rule is tested on the Mac against a manual clock. The waits that matter on Windows, the 50 ms Escape wait
(ruling S2) and the session's timers, are checked through the adapters that use them (shortcuts S7, and the
first run).

| # | What | How | Passes when |
|---|---|---|---|
| CO1 | The suite on both targets | `cargo test -p sorello-core`, built for each target, on ARM64 and x64 | Every test passes |

---

## `sorello-files`

`sorello-files` is the one home of file policy (ruling F1). Every rule that does not depend on Windows is tested on
the Mac, where the "held by another process" classification is injected, because no open file blocks anything on
macOS; the crate's `cfg(windows)` tests have only been compiled. The Windows-only code is one function,
`held_by_another_process` in `src/patience.rs` (`ERROR_ACCESS_DENIED` 5, `ERROR_SHARING_VIOLATION` 32,
`ERROR_LOCK_VIOLATION` 33, `ERROR_USER_MAPPED_FILE` 1224), and the behaviour of `std`'s `fs` calls on NTFS. Run
every check on Windows 11, ARM64 and x64 if both are at hand, in a scratch folder under `%TEMP%`, with a build of
the crate's tests (`cargo test -p sorello-files --target <triple>`, copied over) or the PowerShell steps given.
Holding a file "without sharing" means `$f = [IO.File]::Open($p, 'Open', 'Read', 'None')` (or `'Read'` sharing
where a row says so), closed with `$f.Close()`.

| # | What | How to make it happen | What passes |
|---|---|---|---|
| F-V1 | The whole suite on Windows | `cargo test -p sorello-files` | The 3 `cfg(windows)` tests and every portable test pass; the `cfg(unix)` ones do not run (F-V7 and F-V8 stand in) |
| F-V2 | A sharing violation is waited out (`replace`, `read`, `move_aside`) | `a_file_held_for_a_moment_is_replaced_read_and_removed` holds the file with sharing 0 for 150 ms during each call | Each call succeeds after a wait under 0.63 s; the file holds the new bytes; nothing but the moved file is left |
| F-V3 | A file held throughout is not replaced and nothing is lost | `a_file_held_throughout_is_not_replaced_and_nothing_is_lost` holds it for 2 s | `replace` fails after 0.6 to 1.5 s; the old bytes are intact; no `.tmp` file is left |
| F-V4 | A stop cuts the waiting short | `a_held_file_gives_way_to_a_stop_promptly` holds a file for 4 s, `remove` with `Patience::long().giving_way_to(..)`, the stop raised at 300 ms | `remove` returns `Interrupted` within 100 ms of the stop |
| F-V5 | A rename over an open file | Hold `settings.json` with `'Read'` sharing only (no `Delete`), then `replace` it | Fails with 32 or 5 and is retried (F-V2's timing). Also with `'ReadWrite, Delete'` sharing: `std::fs::rename` uses POSIX rename semantics where Windows offers them, so the rename succeeds at once and the holder keeps reading the old content. Record which error each case gives |
| F-V6 | Which error a held file gives | For each of read, rename-over, delete and `set_len(0)` on a file held without sharing, print the raw OS error once with a two-line developer tool | Each is one of 5, 32, 33, 1224. Any other code is a gap in `held_by_another_process`: report it |
| F-V7 | A symbolic link below the root is never followed | With Developer Mode on (or as an administrator), `mklink settings.json C:\elsewhere\x.json` in the root; then `read`, `replace`, `write`, `remove` through a small developer tool | `read` is `Unopenable`; `replace` and `write` leave `C:\elsewhere\x.json` untouched and put a regular file at the name; `remove` removes the link only |
| F-V8 | A junction below the root is never followed | `mklink /J model\tokenizer C:\elsewhere` (no privilege needed), then `open_to_append("model/tokenizer/vocab.txt")` and `remove_tree("model/tokenizer")` | `symlink_metadata` reports the junction as a link (Rust's `is_symlink` is true for name-surrogate reparse points); the junction is removed with `remove_dir`, `C:\elsewhere` keeps everything it had, and `model\tokenizer` becomes a real folder |
| F-V9 | Other reparse points are ordinary files | A OneDrive "online-only" placeholder, or a deduplicated file, as the root's file | Read as a file (not a link): `read` gives its bytes (OneDrive hydrates it) |
| F-V10 | Moving aside never overwrites | `move_aside` on NTFS when `settings-unreadable-<now>.json` exists | `CreateHardLinkW` fails with `ERROR_ALREADY_EXISTS` (mapped to `AlreadyExists`), the `-1` name is used, the existing file is untouched |
| F-V11 | Moving aside on a volume without hard links | Data folder on a FAT32 or exFAT USB stick (`%LOCALAPPDATA%` redirected, or a test root there) | `hard_link` fails, the rename fallback moves the file to a free name; record the error code `hard_link` gave |
| F-V12 | A moved-aside file whose old name cannot be removed | Hold the file with `'Read, Write'` sharing (no `Delete`) for 5 s during `move_aside` | Hard link made, removal of the old name fails after 0.6 s, the new link is removed again: `false`, one file, unchanged |
| F-V13 | A full disk | A 20 MB VHD (`diskpart`: `create vdisk file=… maximum=20`, attach, format NTFS) as the root; fill it to a few KB free; `replace` a 1 MB file | `replace` fails; the old file is intact; the temporary file was removed (or, if even that failed, `remove_temporaries` removes it at the next open) |
| F-V14 | Stale temporaries a crash left | Kill a process (`taskkill /F`) in a loop while it `replace`s a file 1000 times, then call `remove_temporaries` | Every `.<name>.*.tmp` is removed and counted; the file is the old or the new content, whole |
| F-V15 | Long and non-ASCII paths | Root `%TEMP%\Søren Ünïcödé\` plus folders taking the path past 260 characters | F-V1 passes: `std` adds `\\?\` to absolute paths itself |
| F-V16 | Names Windows forbids | `replace("con", …)`, `replace("a.", …)` through a developer tool | Refused by the system (Sorello's own names never take these forms; `Folder` refuses only `\`, `:`, empty, `.` and `..` segments itself) |
| F-V17 | A store's file held at open (`open_stored`) | Hold `store.json` with sharing `None` for 0.3 s, then for 5 s, while a store opens | 0.3 s: `Loaded`. 5 s: `Unopenable` after about 0.6 s, the file untouched and not moved aside |

Not provable anywhere without a power cut: that `sync_all` (FlushFileBuffers) before the rename makes the new
content durable when the rename is. NTFS journals the rename; the folder itself is not flushed, because `std`
cannot on Windows.

---

## `sorello-dictionary`

Every rule is tested on the Mac (`cargo test -p sorello-dictionary`), and the bias graph, the decision and the
casing are checked bit for bit against the Mac's own `DictionaryKit`. Nothing in this crate is Windows-specific:
`dictionary.json` is read, replaced, moved aside and waited for through `sorello-files` (`Patience::brief()`,
0.63 s), whose section carries the low-level checks. The rows below check the store's own rules on top of it. Its
two `cfg(windows)` tests have only been compiled.

Run on Windows 11 (ARM64 and x64 if both are at hand) with `cargo test -p sorello-dictionary --target <triple>`, or
a small developer executable over the public API, in a scratch folder under `%TEMP%`.

| # | What | How to check | Pass |
|---|---|---|---|
| D-V1 | The whole suite on Windows | `cargo test -p sorello-dictionary` | Every portable test and the two `cfg(windows)` tests pass; the `cfg(unix)` permission tests do not run (D-V4 and D-V5 stand in) |
| D-V2 | A file held for a moment is saved | `a_file_held_open_for_a_moment_is_saved`: `dictionary.json` held with `FILE_SHARE_READ` only for 100 ms during `apply` | `Ok(true)`; the file reopens equal; only `dictionary.json` in the folder |
| D-V3 | A file held throughout is not saved, and readers do not wait | `a_file_held_open_throughout_is_not_saved` | `NotSaved` after about 0.6 s; bytes, dictionary and revision unchanged; no `.tmp` left; a snapshot taken meanwhile returns in under 50 ms (on a loaded machine this bound can flake: rerun before reporting) |
| D-V4 | A file held at launch is not an empty dictionary | Hold `dictionary.json` with sharing `None` for 0.3 s while the store opens; then again for 5 s | 0.3 s: `Opening::Loaded` (the read waited). 5 s: `Opening::Unopenable`, the dictionary empty meanwhile, the file untouched; the first `apply` after the hold ends adopts the file's words and saves |
| D-V5 | An unreadable file that cannot be moved | Write `damaged` into `dictionary.json`, deny delete on it (`icacls dictionary.json /deny %USERNAME%:D`), open the store | `ReplacedUnreadable { moved: false }`; `can_edit()` true; `apply` is `NotSaved` and the file still says `damaged`. After `icacls dictionary.json /remove:d %USERNAME%`, the next `apply` moves it to `dictionary-unreadable-<n>.json` and saves, with no relaunch |
| D-V6 | Temporary files a crash left are removed at open | Kill the app (`taskkill /F`) in a loop while it saves words; relaunch | No `.dictionary.json.*.tmp` survives the open; `dictionary.json` parses |
| D-V7 | A link at the file is never followed | With Developer Mode on, `mklink dictionary.json C:\elsewhere\d.json`, open the store and save a word | `Opening::Unopenable`; `apply` is `NotSaved`; `C:\elsewhere\d.json` untouched |
| D-V8 | Long and non-ASCII paths | D-V1 with the file under `%TEMP%\Søren Ünïcödé\…` past 260 characters | All pass |

---

## `sorello-persistence`

Every rule is tested on the Mac (`cargo test -p sorello-persistence`). What the Mac cannot show is how Windows'
file system behaves under the same calls. The crate has no Windows-specific code of its own: every file operation
goes through `sorello-files` (`Patience::brief()`), whose section carries the low-level checks. The rows below
check the stores' own rules on top of it. It compiles for both Windows targets and has never run there.

Run each check on Windows 11 (ARM64 and x64 if both are at hand), with a build of the crate's tests (`cargo test -p
sorello-persistence --target <triple>`) or a small developer executable over the public API. Use a scratch data
directory under `%TEMP%`, never the real `%LOCALAPPDATA%\Sorello`.

| # | What | How to check | Pass |
|---|---|---|---|
| V1 | The whole contract suite passes on Windows | `cargo test -p sorello-persistence` on Windows. The `cfg(unix)` permission and pipe tests do not run there; V5–V7 stand in for them | Every test but the Unix-only ones passes, none fail |
| V2 | Replacing a file another process holds briefly succeeds | In PowerShell, open `settings.json` with `[IO.File]::Open(p, 'Open', 'Read', 'Read')` (no `FileShare.Delete`), close it after 200 ms on a timer, and meanwhile call `SettingsStore::update` | `Ok(true)` after a wait under 0.6 s; the file holds the new value; no `.tmp` file left |
| V3 | Replacing a file held for longer fails cleanly | As V2 but hold it 5 s | `Err(NotSaved)` after about 0.6 s; the file is the old one, byte for byte; no `.tmp` left; the settings in memory unchanged |
| V4 | A held index or WAV does not lose the Run Log | Hold `history\index.json` open without share-write for 5 s while the session records | The record is refused (diagnostic `RunLogIndexNotSaved`), its WAV is removed, and the next record after release saves both |
| V5 | A file that cannot be opened is left alone | Deny the user read on `settings.json` (`icacls settings.json /deny %USERNAME%:R`), open the store | `Opening::Unopenable`; the file untouched (same bytes, same ACL); `update` returns `NotSaved`; after `icacls /remove:d`, the next `update` adopts the file's values |
| V6 | An unreadable file that cannot be moved is not written over | Write `damaged` into `macros.json`, deny the user delete on it (`icacls macros.json /deny %USERNAME%:D`), open the store | `ReplacedUnreadable { moved: false }`; `add` returns `NotSaved`; the file still says `damaged`. Remove the deny: the next `add` moves it to `macros-unreadable-<n>.json` and saves |
| V7 | A clear that cannot delete says so | Hold a Run Log WAV open with `FileShare.Read` only for 5 s and clear | `Cleared::SomeFilesRemain`; the list shows the entries still on disk; a second clear after release gives `Everything` and an empty `history` |
| V8 | A virus scanner's real behaviour | With Microsoft Defender's real-time protection on, record 50 dictations in a loop and clear 10 times | No `NotSaved` diagnostic, no leftover `.tmp`, the index always has at most 20 entries, every entry's WAV exists |
| V9 | `rename` over an existing file is atomic | Kill the process (`taskkill /F`) in a loop while settings are written 1,000 times | Every surviving `settings.json` parses with `version: 1`; at most leftover `.tmp` files, which are harmless for settings and removed by the Run Log |
| V10 | Long and non-ASCII profile paths | Run V1 with a data directory whose path has non-ASCII characters (`%TEMP%\Søren Ünïcödé\…`) and is over 260 characters long | All pass: Rust's `std` adds the `\\?\` prefix itself for absolute paths |
| V11 | Files are only in the data directory | After V1–V8, list the scratch directory and `%TEMP%` | Only `settings.json`, `macros.json`, `history\`, moved-aside files, nothing else |
| V12 | The data folder's permissions | `icacls "%LOCALAPPDATA%\Sorello Dev"` after a first launch | The profile's inherited ACL (user, SYSTEM, Administrators); the store adds none (`ARCHITECTURE.md`, section 8: the stores set no permissions of their own) |
| V13 | A clear leaves what is not the log's | Put a folder `notes` with a file in it, and a file `readme.txt`, in `history\`, record two dictations, clear | `Cleared::Everything`; `history\` holds `notes\…` and `readme.txt` and nothing of the log's |
| V14 | Temporary files a crash left are removed at open | Kill the app (`taskkill /F`) in a loop while it changes a setting and a macro and records dictations; relaunch | No `.settings.json.*.tmp`, `.macros.json.*.tmp` or temporary file in `history\` survives the next launch; every file parses |
| V15 | A link is never written through | With Developer Mode on: `mklink settings.json C:\elsewhere\s.json`, open the store and change a setting; then `mklink history\index.json C:\elsewhere\i.json` and record a dictation. (The data folder itself, and `history` as a junction, are the composition's to choose and are followed.) | `settings.json`: `Opening::Unopenable`, `update` is `NotSaved`, `C:\elsewhere\s.json` untouched. The index: unopenable, the record refused with `RunLogWriteRefused`, nothing outside written |

Not a Windows question, but not provable here either: the date a Run Log entry carries is the wall clock's, so a
clock set back between two dictations gives a later entry an earlier date. The order (newest first) follows the
order recorded, and ids still rise.

---

## `sorello-model`

Everything compiles and its decisions are tested on the Mac; these are the behaviours whose outcome depends on
Windows itself. Run on Windows 11, ARM64 and x64, unless a row says otherwise. Every file operation goes through
`sorello-files` (`Patience::long()`, 5.11 s; the download's gives way to its run being stopped), whose section
carries the low-level checks.

| # | What | How to check it |
|---|---|---|
| M-V1 | The whole test suite runs on Windows | `cargo test -p sorello-model` with `SORELLO_MODEL_DIR` set to a copy of `kea-b-0.1/compat`. Every test passes; the `cfg(unix)` ones do not run (symbolic links need a privilege on Windows): in `export.rs` three, in `store.rs` two, in `download.rs` two (`a_link_in_the_store_is_never_written_through`, `a_link_where_the_marker_goes_is_no_marker_and_is_never_written_through`); run M-V6 instead. The two `cfg(windows)` tests run: `a_cancel_is_not_kept_waiting_by_a_file_another_process_holds` and `a_file_held_for_a_moment_does_not_make_the_model_look_corrupt`. No `SKIPPED:` lines. `hashing_what_is_on_disk_is_not_silence` makes a 2 GiB file twice, one after the other (sparse on APFS; NTFS `set_len` allocates real space unless the file is marked sparse, so the test folder needs 2 GiB free), hashes it once itself to set the silence limit to a quarter of that time, and takes a few seconds per case. |
| M-V2 | A file another process holds is retried, not failed | Start a download in the app; while `export.safetensors` grows, Cancel; open it from PowerShell without delete or write sharing (`$f=[IO.File]::Open($p,'Open','Read','Read')`); press Download again, then `$f.Close()` within 5 s. The download goes on (the open is retried for about 5 s). Repeat holding it longer than 5 s: the run fails with the disk sentence and nothing is lost; Try Again afterwards goes on from the part. Repeat, and Cancel while it waits: the state is `Absent` within half a second, not after 5 s. |
| M-V3 | Defender's scan of a freshly written 100 MB file does not fail the install | With real-time protection on (the default), download the model from nothing five times (deleting the `Models` folder between). Every run ends installed. |
| M-V4 | A part is emptied when the server ignores the range | `set_len(0)` on a file opened for writing (not append mode). Covered by M-V1 (`a_server_that_ignores_the_range_sends_the_file_again_from_its_start`), which exercises the same code on NTFS. |
| M-V5 | Paths: canonical `\\?\` paths, `/`-separated pin paths joined per segment, and a data folder with non-ASCII characters | Run M-V1 with `TEMP` pointing at `C:\Temp\Prüfung ö` and with the user profile on a non-system drive if one is available. |
| M-V6 | A link that leads outside the export is refused, and the store's links are never written through | As an administrator (or with Developer Mode on), `mklink tokenizer\vocab.txt C:\elsewhere\vocab.txt` in a copy of the export, then open it through the developer tool: refused with `PathOutsideExport`. Also a directory junction for `tokenizer` (`mklink /J`, no privilege needed). In an installed store: the same junction makes `open()` answer `Damaged` and remove the model's folder whole, `C:\elsewhere` untouched; Download then repairs it. Before a download (no marker): a junction for `tokenizer` and a file link for `export.safetensors` are removed by the download (the links, not their targets) and the model installs; `C:\elsewhere` keeps exactly what it had. |
| M-V7 | The marker is written and read on NTFS; a torn marker is no marker | Kill the app (Task Manager, End task) during the last second of a download several times; on relaunch the model is either installed and opens, or not installed and Download finishes it without fetching complete files again. |
| M-V8 | The real download over WinHTTP (with `sorello-win-shell`'s transport) | In setup, press Download on a fresh profile: installed, about 106 MB fetched. Then: (a) unplug the network part-way: "connection" sentence within 30 s; plug back, Try Again: continues with a range (watch the byte count resume, not restart). (b) Block the app in Windows Firewall part-way: "connection" within 30 s. (c) Cancel part-way and Download at once: one run, continues. (d) Quit part-way, relaunch, Download: continues. |
| M-V9 | Hugging Face's redirects | During M-V8, the resolve address answers with a redirect to its storage host (absolute or relative `Location`), and range requests are honoured there. If the storage host ignores ranges, the file restarts from its start and the download still ends installed. |
| M-V10 | Free space | With a VHD of 50 MB mounted as the data folder's drive (or `%LOCALAPPDATA%` redirected to it), Download fails at once with the disk sentence and sends nothing (the composition's `free_space` uses `GetDiskFreeSpaceExW`). |
| M-V11 | `sync_all` (FlushFileBuffers) after each file and the marker does not stall the UI | The download is on its own thread; watch the setup window stay responsive while a download finishes. |
| M-V12 | No other connection | With Resource Monitor's Network tab filtered to the app, the only connections during setup are to the pin's host and the hosts it redirects to, and none at launch or after a failure until the user presses a button. |
| M-V13 | A verification read blocked by another process | Install the model; quit; open `export.safetensors` from PowerShell with `[IO.File]::Open($p,'Open','Read','None')`; launch the app and close the handle within 3 s. Passes when the engine prepares normally (the read waited). Repeat holding it for 10 s: the engine reports the model as unreadable ("corrupt" in the UI), the marker stays, and the next launch, with the file free, prepares normally. Nothing is deleted |
| M-V14 | The body's end (`Transport`'s promise) | With a local HTTPS server whose certificate the VM trusts, serve the tensor file (a) chunked and cut before the terminating chunk, (b) with a `Content-Length` and closed early, (c) chunked and complete. Passes when (a) and (b): the WinHTTP body's `read` returns `Err`, never `Ok(0)`. (c): `Ok(0)` after the last byte. If (a) gives `Ok(0)`, the transport breaks the promise and must check the chunked terminator itself (`sorello-win-shell`) |
| M-V15 | What WinHTTP sends | The same local HTTPS proxy, capturing request headers during a download and a resume. Passes when only `Host`, possibly `Connection`, `User-Agent: Sorello/<v>`, `Accept-Language: en` and, on a resume, `Range`. No `Accept`, `Accept-Encoding`, `Cookie` or credentials |
| M-V16 | A disk that fills part-way | A VHD smaller than the model as the data folder's drive, and a `free_space` that answers `None` (so the check before sending passes). Passes when the run ends with the disk sentence; the part is kept; Try Again with room goes on from it |
| M-V17 | Two downloads of one store | Not reachable from the app (one `Download` per process, single instance), so checked by M-V1's `a_second_download_of_one_store_waits_then_finds_the_model`. Passes when it passes on NTFS |

---

## `sorello-ui`

What the Mac cannot show about `sorello-ui`. Everything here is about views drawn by Rune on a real desktop; the
views' values, actions and layout are held by `cargo test -p sorello-ui` on the Mac, and their look by
`sorello-snapshots` (`docs/ui.md`, section 8). Run on Windows 11 (ARM64 and x64), and once on Windows 10 1903 or
later. For each item: what to do, what passes.

### The pill

1. **Transparency and stacking.** Dictate over Notepad, a browser and a full-screen video. Passes: only the capsule
   (and bud) is drawn, everything else of the 96 DIP strip shows what is beneath; the pill stays above every
   window, full-screen ones included; it never takes focus (the caret stays in Notepad, typing continues while it
   shows).
2. **Click-through.** With the pill showing in hold mode, click the text under the strip's empty part and under the
   capsule itself. Passes: both clicks reach the app beneath.
3. **The controls (U11).** In Tap to Toggle, click the body: the dictation stops and is pasted. Again, click the
   bud: it is cancelled. Passes for both: the click is taken, focus stays where it was, nothing beneath gets it.
   Try within 0.2 s of the pill appearing: nothing happens (the controls are not placed yet). If a control window
   does not take clicks at all, the keyboard still works (Escape cancels; the shortcut stops), and that is the
   finding to report.
4. **Placement (U3).** Taskbar at the bottom, top, left and right; two monitors at different scales (100 % and
   150 %), the foreground window on each. Passes: the pill hangs 8 DIP below the work area's top, centred on the
   work area, on the monitor of the window in front when the dictation started; with a top taskbar it never covers
   it.
5. **Fractional scales.** At 125 % and 175 %: the capsule's edges and the hairline are crisp, not smeared across
   two pixels; compare with `pill-bottom-*` from the Mac, and with its `pill-bottom-toggle-at-1.25x` and `-1.5x`
   sheets.
6. **Motion and frame rate.** Watch a drop, a change of form and a leave at 60 Hz and at 144 Hz. Passes: no
   stutter; Task Manager shows the app's GPU near idle once the pill is hidden (no frames drawn while at rest).
7. **Animation effects off** (Settings › Accessibility › Visual effects): nothing travels, forms cross-fade.
   **Contrast theme on**: the edge is a full DIP. Both are read by `sorello-app` (`Appearance`); this checks that.
8. **Narrator.** With Narrator on: a notice is read once when it appears; in toggle mode Tab is not needed, but the
   two control windows are found by Narrator's scan as "Stop dictation" and "Cancel dictation" buttons; the moving
   level is never read.
9. **No DirectComposition (U12).** In a VM without GPU acceleration: the pill still shows (on the CPU renderer) or,
   failing that, dictation works with only the tray icon as a sign.

### The main window and General

10. **Fonts (U9).** Text is Inter and the screen title Urbanist, as in the snapshots; nothing falls back to Segoe
    UI.
11. **Pop-up menus.** The microphone menu opens below its face in Windows' dark menu style, the chosen microphone
    checked, and keyboard navigation works (arrows, Enter, Escape).
12. **Keyboard.** Ctrl+1 to Ctrl+6 change the section; with the sidebar focused, Up and Down do; Tab reaches every
    control with a visible white ring; Space flips a switch.
13. **Narrator.** Every control is announced with its name and state: "Keep a Run Log, switch, on"; the model's
    row reads its title and detail; the state line reads its words.
14. **DPI.** Move the window between monitors at 100 % and 150 %: it re-lays out crisply at each.
15. **IME.** Compose Japanese in a field: the candidate window is at
    the caret.

### Not yet known, and no row decides it

- Whether `rune::Tx::popup_menu` on Windows draws dark in a window whose content is dark but whose system theme is
  light.
- Whether a click-through layered overlay 96 DIP tall and as wide as the work area costs measurable GPU time while
  the pill animates (expected small: DirectComposition composites, Rune draws only the frame's elements).

---

## `sorello-win-shortcuts`

Every rule the pure core decides is a `cargo test` on the Mac. These rows are what the compiler and those tests
cannot show. Ruling W18 rules out a key trace in the app, so checks observe outcomes: the session's triggers (the
pill), the status in Settings, Start or a menu opening, and `ShortcutDiagnostic` events, which carry no key codes.
"The probe tool" is a developer executable, never packaged, that may print the decided triggers, statuses and
diagnostics, never keys. Scripts are PowerShell with `Add-Type` declarations of `user32` functions; untagged
`SendInput` events reach low-level hooks like typed keys.

| # | Claim | By hand | Script | Pass |
|---|---|---|---|---|
| S1 | The hook installs from a gnullvm build: `SetWindowsHookExW(WH_KEYBOARD_LL, hook_proc, exe module, 0)` succeeds; status `Running` before `start` returns | Launch; open Settings > Shortcuts | Probe tool prints the first status | `Running`, no `HookInstallFailed` |
| S2 | The default (Left Ctrl + Left Windows) starts and ends a hold in either order, and the release opens no Start menu | Hold both 2 s in each order, release | Inject LCtrl↓ LWin↓ (wait) LWin↑ LCtrl↑; then the other order; read the foreground window's class | `HoldPressed` then `HoldReleased(KeyUp)` each time; Start not open |
| S3 | Modifier scan codes are those of the table (`0x1D`, `0xE01D`, `0x2A`, `0x36`, `0x38`, `0xE038`, `0xE05B`, `0xE05C`) with the extended flag as listed, on a desktop and a laptop keyboard | Record each of the eight modifiers alone in Settings; compare the binding shown | Inject with `KEYEVENTF_SCANCODE` (+`EXTENDEDKEY`) and record | Each records as its own side. Right Shift must not arrive flagged extended (if it does, the table and `modifier_key` change) |
| S4 | AltGr's companion Left Ctrl reads scan `0x21D` (`SCANCODE_SIMULATED` \| `0x1D`), and every event with the `0x200` bit is one Windows made up | German layout: bind Right Alt alone; press it; type AltGr+Q. Then hold AltGr 3 s (the companion repeats too) | By hand only | Right Alt alone starts a hold; AltGr+Q still types `@`; holding AltGr gives one `HoldPressed`. If the companion carries no `0x200` bit (scan `0x1D` or `0`), Right Alt bindings never match on AltGr layouts and `keys.rs` needs another marker |
| S5 | Num Lock Shift fakes: Windows lifts and restores Shift around a dual-state keypad key with scan `0x22A`/`0x236`, and the core ignores them | Num Lock on; bind Left Ctrl + Left Shift as Hold to Talk; hold it, press and release keypad 1, keep holding 1 s, release. Then hold Left Shift, press keypad 1, release Shift before keypad 1, then press the default | By hand (the fakes come from Windows' keypad translation) | The Ctrl+Shift hold is not ended by keypad 1; afterwards the default starts a hold (no Shift left believed down). If the fakes arrive without the `0x200` bit, record their scan codes and flags in a developer build and add a rule |
| S6 | Holding a modifier repeats its key-down in the hook, and repeats never retrigger | Hold Shift 3 s while recording; hold Ctrl+Win 5 s | By hand (injection does not repeat) | One `HoldPressed`; recording's repeats consumed |
| S7 | Escape waits ≤ 50 ms and is swallowed only when something was discarded | Start a toggle recording in Notepad, press Escape; press Escape again with nothing recording | Inject Escape with and without a recording | First Escape: recording discarded, Notepad sees no Escape. Second: Notepad sees it |
| S8 | A key binding swallows its down, repeats and up; the app never sees them | Bind Ctrl+Shift+F23; hold it in Notepad | Inject the binding; check Notepad's text is unchanged | No character typed; trigger fires once |
| S9 | The menu mask (`0xE8`, tagged) stops Start after Windows-chord matches and after consumed Windows+key presses, and stops Alt from activating a menu bar | Bind Right Windows alone, Win+F23, Alt+F23; press each over Notepad | Inject; read foreground class and Notepad's menu state | Start closed; Notepad's menu bar not activated |
| S10 | Sorello's own injected events (tag + `LLKHF_INJECTED`) pass through and do not change key state | Paste Again while holding nothing; then press the default | Run a paste, then inject the default | Paste lands; default still starts a hold |
| S11 | `VK_PACKET` input (touch keyboard, emoji panel) is ignored | Type with the touch keyboard and the Win+. emoji panel, then press the default | By hand | No trigger while typing; the default then starts a hold at once (nothing left believed down) |
| S12 | Elevated window in front: the hook sees nothing and the probe reports elevated | Elevated Notepad in front; hold the default | `Start-Process notepad -Verb RunAs` (one consent click) | Status `Paused(ElevatedApp)`; hold ends within 0.25 s if it was running; back to `Running` when focus returns |
| S13 | Secure desktop: UAC prompt, Ctrl+Alt+Delete screen, lock screen give `InputDesktop::Elsewhere` | Hold the default, raise each | UAC via `Start-Process -Verb RunAs` | Hold ends within 0.25 s; `Paused(SecureDesktop)`; `Running` after |
| S14 | Raw input with `RIDEV_INPUTSINK` reaches the message-only window in the background, and stops while an elevated window is in front | Type in Notepad with Sorello in the background | Probe tool prints raw-event counts (counts only) | Counts rise with typing; no `HookLost` during normal typing for 10 minutes |
| S15 | Windows removes a hook that stalls past 1 s, and the watchdog reinstalls it | A developer-only build whose `TriggerSink::escape` sleeps 1.5 s; press Escape, then keys | Same build, injected keys | `HookLost` once, then the default works again. Never in a shipped build |
| S16 | Another program's hook, installed after ours, that swallows keys does not cause `HookLost`: community reports (no Microsoft statement) say a key swallowed by a low-level hook produces no `WM_INPUT` | Run an AHK script remapping a key to nothing (`a::return`); type it 50 times, then type normally | Same with injected keys | No `HookLost`. If there is one per swallowed key at first, check it stops after the first reinstall (Sorello's hook is then first in the chain); if it repeats, the raw-input ordering assumption is wrong and the watchdog needs a rule |
| S17 | Win+L and Ctrl+Alt+Delete act whatever the hook returns; validation refuses them | Try to save Win+L; then press Win+L during a hold | By hand | Refused in Settings; lock happens; the shell's interruption ends the hold |
| S18 | `lock_key` follows the layout: `MapVirtualKeyW('L')` on AZERTY, Dvorak | Switch layout, open Settings, try Win+(the L key) | By hand | Refused as `LockWorkstation` on each layout |
| S19 | `key_name` gives layout names (capital letters, "Right Ctrl", "Num Del") | Record keys under US and German layouts | By hand | Names follow the UI thread's layout |
| S20 | `system_interrupted` after the shell's lock/suspend notices ends a hold and cancels a recording | Hold the default (or record), Win+L / sleep | `rundll32 user32.dll,LockWorkStation` | `SystemInterrupted` then `HoldReleased(Interrupted)`; recording `Cancelled` |
| S21 | Shutdown: dropping `Shortcuts` removes hook and raw input; no callback after `drop`; thread exits | Quit during a hold and during a recording | Start/stop `Shortcuts` 100 times in the probe tool | `HoldReleased(Interrupted)` and `Cancelled` delivered; no `CallFailed`; process handle count stable |
| S22 | Raw keyboard input stays registered to the shortcut window although Rune's winit registers keyboard and mouse at event-loop creation | Launch; type in Notepad with Sorello in the background; open and close Settings | Developer probe tool: after start, `GetRegisteredRawInputDevices` lists usage page 1 usage 6 with the shortcut window as target; raw-event count rises with typing | The keyboard entry names the shortcut window, the mouse entry winit's. Reversing the start order must make the count stay at zero (proves the hazard) |
| S23 | The poll timer: no timer runs while idle (CPU wakeups) | Idle 1 minute with Settings closed | `powercfg /energy` or Process Explorer context switches on the shortcut thread | Shortcut thread idle (no 1 s wakeups) |
| S24 | Remote Desktop and full-screen games: which keys reach the hook | mstsc full screen in front; a borderless and an exclusive full-screen game | By hand | Record behaviour; no crash, no stuck hold |
| S25 | The Copilot key (LShift + LWin + F23) records as F23 with Shift+Windows and works as a key binding | Hardware with the key | By hand | Recorded and triggers; Start does not open |
| S26 | All of the above on ARM64 and x64, Windows 10 22H2 and 11 | Repeat S1–S15, S20, S21 | Same scripts | Same results |
| S27 | `SendInput` of the menu mask from the shortcut thread (outside the callback) neither stalls the thread nor loses the hook, although the hook for those events runs on the same thread | Bind Right Windows alone; press it 50 times quickly | Inject the binding 200 times | No `HookLost`, no `MenuMaskBlocked`, Start never opens |
| S28 | Right Shift arrives as scan `0x36` without `LLKHF_EXTENDED` (AutoHotkey's source says `VK_RSHIFT` "really is an extended key" when sending) | Record Right Shift alone; bind Right Shift + Right Ctrl and hold it | By hand and injected with `KEYEVENTF_SCANCODE` | Records as Right Shift; the chord holds. If it arrives extended, `modifier_key` must accept `0xE036` |
| S29 | Filter Keys' long repeat delay (up to 20,000 ms, FILTERKEYS): past 1.5 s a held key's first repeat is read as a fresh press (the shortcuts contract's rule for reading an event) | Filter Keys on, RepeatKeys delay 2 s; bind Ctrl+F23 as Tap to Toggle; hold it 4 s. Then the default keyboard settings, longest delay (3) and slowest rate (0): hold it 4 s | By hand (injection does not auto-repeat) | Under Filter Keys: two toggles, as the contract says (the known gap). Under the longest ordinary settings: one toggle. A second toggle there means the 1.5 s window is too short for real hardware: widen `REPEAT_GAP_MS` |
| S30 | Time the shortcut thread spends outside the hook (probe, status, `done`, diagnostics) counts against the 1 s hook limit | Developer build whose `VisibilityProbe` sleeps 1.2 s; hold the default (the probe runs every 0.25 s) and type | Same, injected | Expect `HookLost` after the stall. If none ever comes, the limit counts only time inside the callback and the contract's wording can relax |
| S31 | A key held through an interruption the hook could see across keeps its repeats: within 1.5 s of its last event they are repeats | A developer build that calls `Shortcuts::system_interrupted` 1 s after any key goes down (no lock: the hook keeps seeing the repeats). Bind F9 alone as Tap to Toggle; in Notepad hold Ctrl, press and hold F9 for 3 s, release both | By hand (needs real auto-repeat) | No toggle at any point; afterwards a plain F9 press in Notepad behaves normally (Notepad got F9's key-up) |
| S32 | Inside the hook, `GetAsyncKeyState(vkCode)` gives the key's state *before* this event (LowLevelKeyboardProc: "the callback function is called before the asynchronous state of the key is updated"). Not read in v0 | A developer build of the hook that, for each key-down, reads `GetAsyncKeyState(vkCode) as u16 & 0x8000 != 0` first, and counts it in buckets of (core says repeat, system says down) × (event passed on, event swallowed). It prints only the counts, never a key (ruling W18). (a) Hold A 3 s in Notepad. (b) Hold the bound Ctrl+F23 3 s. (c) Hold F9 alone (unbound), start the developer build's hook while holding, release after 2 s. (d) Hold Left Shift 3 s | Inject A down, A down, A up, and the same for Ctrl+F23 (injection gives no auto-repeat, but a second down without an up is a repeat to Windows); (c) by hand | Pass, all of: (a) and (d) every first down "not down", every repeat "down"; (b) the swallowed key's repeats "not down" (expected: Windows never saw its key-down); (c) the first event seen "down". Then, in the code: give `RawKey` a field `already_down: bool` that the shell fills with that read, first thing in the hook; pass it to `keys.rs`'s `is_repeat` as a third argument; and return `true` whenever it is set. Only "down" may be trusted: by (b), "not down" does not mean a fresh press for a key Sorello swallows. Turn `a_key_pressed_while_the_hook_was_gone_is_read_as_a_fresh_press_known_gap` around (balanced app, no trigger), and drop the contract's known gap. **Fail on (a):** a first down reads "down", meaning the state is already updated. Then never ship it: every fresh press would be taken for a repeat and no shortcut would work |
| S33 | No panic leaves the hook's or the window's procedure (ruling W21): catching it needs the unwinder linked into the Windows build (ruling B5) | — | The crate's tests cross-built for the machine's target (`cargo test -p sorello-win-shortcuts --no-run --target <target>` with the Makefile's cross settings) and run there | `unwind::` passes; the process does not abort |
| S34 | A real panic in the hook's procedure passes the key on and leaves no key down | A developer build that starts `Shortcuts` with a `TriggerSink` that panics on `HoldPressed`: hold Hold to Talk over Notepad, release, then type | — | `HookProcedurePanicked` once per press; the process lives; Notepad gets every key, no key stays down (type after release: letters arrive normally, no Ctrl or Win held); `Running` throughout |

---

## `sorello-win-capture`

The portable half (the resampler, the format table, the choice of microphone, the HRESULT tables, the reporting
rules, and the worker with a fake device) is checked on the Mac by `cargo test -p sorello-win-capture`. Run each
check below on Windows 10 22H2 and on Windows 11 24H2 or later, on x64 and on ARM64, unless the row says otherwise.

**The script.** A developer executable (never packaged; ruling W18's rules apply: it prints counts, timings,
HRESULTs and outcomes, never audio, device names or identifiers) that builds `wasapi_capturer` with a
`Diagnostics` that prints each `CaptureDiagnostic`, implements a feed that counts samples and records reports with
their times, and runs the checks named in the "Scripted" column. Audio input in a virtual machine: the host plays a
synthetic (`say`-made) file into the guest's microphone. First check whether the virtual machine exposes a capture
endpoint at all.

| # | Rule or claim | By hand | Scripted | Passes when |
|---|---|---|---|---|
| 1 | The crate cross-compiles and links | — | `cargo build -p sorello-win-capture --target <both>` inside the app | Links with no unresolved import (`avrt.dll`, `ole32.dll`, `shell32.dll`, `mmdevapi` via COM) |
| 2 | Opens the default microphone and delivers 16 kHz chunks in order | Dictate; the Run Log plays it back at the right pitch | start, 3 s, stop | 48 000 ± 1 600 samples; chunk times increase; reports are `started` then `end` only |
| 3 | `stop` drains: audio up to the stop is in the recording | Say a word that ends at the key-up | play a click 50 ms before `stop` | The click is in the last 100 ms of samples |
| 4 | The microphone is released promptly (`SetEventHandle` before `Start`) | The taskbar's microphone-in-use icon goes within 1 s of the end | time from `stop` to `end`; then open the endpoint exclusively from a helper | `end` within 200 ms; the exclusive open succeeds right after |
| 5 | Abort releases without a drain and still ends the feed | Press Escape while dictating | start, 1 s, drop the handle | `end` arrives; no chunk after the drop; the exclusive helper can open the device |
| 6 | The chosen microphone is opened by its identifier | Pick a USB microphone in Settings; dictate | list; start with each listed id | Each start opens that device (helper compares the endpoint's level meter, or `IAudioMeterInformation`) |
| 7 | A chosen microphone that is unplugged or disabled gives way to the default (`GetDevice` finds it; `GetState` is not active) | Choose a USB mic, unplug it, dictate; then plug it back, disable it in Sound settings, dictate | start with a made-up id; start with the id of an endpoint disabled with `pnputil` | The default opens each time; no `OpenFailed` |
| 8 | The listed device gone by the open → `DeviceUnavailable`, never another device | — | list; disable the endpoint (`pnputil /disable-device`, admin, VM only); start with its id | `failed(DeviceUnavailable)`; `OpenFailed { FindById, code }` recorded; no other device opened |
| 9 | No microphone → `DeviceUnavailable`, and the HRESULT is `0x80070490` | Disable every input; dictate | the same, scripted | `OpenFailed { FindDefault, code: 0x80070490 }` (as `i32`, -2147023728) |
| 10 | `PKEY_AudioEndpoint_StableId` (`{1da5d803-d492-4edd-8c23-e0c0ffee7f0e}`, pid 12, from Microsoft's SDK header as mirrored in `microsoft/win32metadata`) is read, and `GetDevice` accepts it (24H2+) | — | list on 24H2: count ids that differ from the endpoint ID; open each by its id | On 24H2 most devices have a stable id that differs from the endpoint ID, and each opens; on 22H2 every id equals the endpoint ID |
| 11 | The `eConsole` default is the device Settings → Sound → Input calls the default | Set an input there; open the list | print which list entry is the default | The entry Settings shows is the one marked default |
| 12 | A default that changes mid-recording does not move it | Change the default input while dictating | start; change default via the helper (`IPolicyConfig` is undocumented: do it by hand); stop | The whole recording comes from the first device |
| 13 | Unplugged mid-recording → `interrupted` (diagnostic `DeviceRemoved`) | Unplug a USB mic while dictating | `pnputil /disable-device` during a capture | One `interrupted`; `ReadFailed { AUDCLNT_E_DEVICE_INVALIDATED, DeviceRemoved }`; the dictation transcribes what it had |
| 14 | Format change mid-recording → `interrupted` (diagnostic `StreamClosed`) | mmsys.cpl → device → Advanced → change the format while dictating | — | One `interrupted`; `StreamClosed` |
| 15 | Exclusive takeover → `interrupted`; a start while held → `DeviceUnavailable` | Allow exclusive mode; play into it with an exclusive-mode tool | helper opens the endpoint exclusively during a capture, then a start | `StreamClosed` mid-capture; `OpenFailed { Open, AUDCLNT_E_DEVICE_IN_USE }` at start |
| 16 | Audio service stopped mid-capture | — | `net stop audiosrv` (admin, VM only) during a capture | Record which: `interrupted` (`AUDCLNT_E_SERVICE_NOT_RUNNING` or `DEVICE_INVALIDATED`) or `stalled` |
| 17 | Remote Desktop disconnect → `interrupted` | Dictate over RDP with microphone redirection; disconnect | — | `interrupted`, `StreamClosed` |
| 18 | Desktop apps' microphone access off → `AccessDenied`, from which call | Settings → Privacy → Microphone → desktop apps off; dictate; the notice's button opens the page | toggle, then start | `failed(AccessDenied)`; record the step and HRESULT in `OpenFailed` (expected `Open`, `E_ACCESSDENIED`) **[unconfirmed]** |
| 19 | Access switched off mid-recording | Toggle while dictating | — | Record which: `failed(AccessDenied)`, `interrupted`, or silent packets |
| 20 | Insider per-app prompt (Experimental 26340.9233 or later) | First dictation on a fresh profile | time `Activate` → return while the prompt is up | Record whether the open blocks, fails or succeeds, and how long; a start over 3 s is discarded by the session and the next works |
| 21 | `open_microphone_privacy_settings` opens the page | Press the notice's button | call it from the UI thread | Settings opens at Privacy & security → Microphone; returns `Ok` |
| 22 | The MTA worker is sound despite `Initialize`'s Windows 8 STA note (Microsoft's `CaptureSharedEventDriven` sample does the same) | — | 1 000 start/stop cycles | No failure; handle count (Task Manager, or `GetProcessHandleCount`) flat |
| 23 | MMCSS registration succeeds unelevated | — | count `PriorityNotRaised` over 100 captures | Zero |
| 24 | A stall is reported once, at 2.0–2.1 s | — | suspend the endpoint's driver, or 16 if it stalls | One `stalled`, 2.0–2.1 s after the last chunk |
| 25 | Silent packets are zeros and count as heard | Mute the microphone in Settings while dictating | — | No `stalled`; the muted part is silence. Record whether the engine flags `SILENT` |
| 26 | Discontinuities are counted, not reported | Load the machine heavily while dictating | — | `Glitches { count }` at the end when glitches were heard; no report to the session |
| 27 | Real mix formats are read | Set each format mmsys.cpl offers (16/24 bit, 44.1/48/96 kHz) on a USB mic; dictate | log `MixFormat` per start | Every format the driver offers opens; none is refused |
| 28 | The device list updates on plug, unplug, rename and default change | Watch Settings' microphone picker | count watcher lists after each `pnputil` action and a rename in mmsys.cpl | One list per change (dedup holds), each correct |
| 29 | Notification callbacks never block | — | flood with 50 enable/disable cycles | The watcher keeps up; no hang in `pnputil` |
| 30 | Dropping the watcher and the capturer unregisters and leaves COM | Quit Sorello during a dictation | — | The process exits within 1 s; no audio service warning in the event log |
| 31 | Nothing is written to disk by capture | Process Monitor, filtered to the process, file writes, during a dictation | — | No write from the capture threads |
| 32 | A `GetBuffer` with no packet returns zero frames (`AUDCLNT_S_BUFFER_EMPTY`) and is not released | — | count passes with no packet against `ReleaseBuffer` failures | No `AUDCLNT_E_OUT_OF_ORDER` ever |
| 33 | Reading after `IAudioClient::Stop` | — | at stop, count frames from the second drain | Record whether any arrive (undocumented; failures are ignored either way) |
| 34 | Quitting while an open is stuck in a driver is bounded | Suspend the Windows Audio service's process (Process Explorer → Suspend; VM only) and start a dictation, then quit Sorello while the start hangs | the same, with the developer executable timing the drop of `wasapi_capturer` | The process exits within 2 s of quitting; `WorkerDetached` recorded; after resuming the service, no audio-service warning in the event log |
| 35 | Is the first packet after `Start` flagged `DATA_DISCONTINUITY`? | — | 100 captures: count `Glitches` per capture on an idle machine | Record it. If every capture reports one glitch, the count is noise and should skip the first packet (a change to the worker, with a test) |
| 36 | A microphone chosen before an upgrade to 24H2 (stored as an endpoint ID) still opens after the upgrade, and the stored choice becomes its stable ID | Choose a USB mic on 23H2; upgrade; dictate; look at the settings file | — | The USB mic opens; after the watcher's first list the settings hold an identifier that differs from the endpoint ID, and that one opens too |
| 37 | A panic in the watcher's callback leaves nothing registered | — | developer build whose `on_list` panics on the second list; then plug and unplug a device 10 times | No crash; the audio service logs nothing about a dead client |
| 38 | A failure between `SetEventHandle` and `Start` releases the device promptly | — | fault-injection build that fails `GetService`; then open the endpoint exclusively from a helper | The exclusive open succeeds within 1 s (the client is released before its event is closed) |
| 39 | A chosen microphone opens when the list cannot be read or lacks it | — | fault-injection build whose `devices::list` returns an error, then one that skips the chosen entry; start with a listed id | That device opens both times (compare its level meter), not the default |
| 40 | Audio above full scale is saturated, not wrapped, wherever it becomes 16-bit | Record a clipped signal (a `say` file played loud into the VM's microphone); play it back from the Run Log | write the Run Log WAV of a capture of a full-scale square wave; read it back | No sign-flipped samples: every sample that was beyond ±1 is ±32767 in the WAV and in playback (both clamp, checked on the Mac by their own tests) |
| 41 | No panic leaves a device notification (ruling W21): catching it needs the unwinder linked into the Windows build (ruling B5) | — | `cargo test -p sorello-win-capture --no-run --target <target>` with the Makefile's cross settings, run there | `unwind::` passes; the process does not abort |

---

## `sorello-win-insertion`

The decisions are covered by `cargo test -p sorello-win-insertion` on the Mac; these rows check the Win32 half and
Windows' own behaviour.

Setup: one Windows 11 and one Windows 10 22H2 VM, ARM64 and x64 between them; a standard user and an administrator;
clipboard history (Win+V) on. Tools, to be written for the developer executable (ruling W18), never packaged,
reporting only outcomes and counts, never text or keys:

- **probe-target**: a window with a Win32 Edit, a RichEdit and a password Edit. It counts `WM_KEYDOWN` events and
  whether `GetMessageExtraInfo()` equals the tag; it never logs field text.
- **probe-clipboard**: prints `GetClipboardSequenceNumber`, the enumerated format numbers and their sizes, and can
  write invented text, hold the clipboard open for N ms, or own a delayed format and sleep in `WM_RENDERFORMAT`.
- **probe-insert**: builds `Inserter::windows` with a `SystemFacts` stub that answers as told, submits a ticket
  with invented text, and prints the outcome and the diagnostics.

All test text is invented.

| # | Rule or claim | By hand | Script | Pass |
|---|---|---|---|---|
| V1 | Ctrl+V lands and the clipboard comes back | Copy "alpha" in Notepad; insert "beta" into probe-target | probe-clipboard writes "alpha"; probe-insert "beta"; wait 1.2 s | Edit has "beta"; clipboard text is "alpha"; outcome `Inserted`; `ClipboardRestored { refused: 0 }` |
| V2 | When the sequence number moves, and the restore still happens with and without a read | As V1; also into a target that never reads (a window that ignores Ctrl+V) | probe-clipboard logs the number after Sorello's write (before and after its close), at the render, and after the restore | Record each. Expected from Wine's conformance tests: the number moves at `CloseClipboard` after the write, not at the render. Pass: the earlier clip comes back in both cases, `ClipboardRestored`. **Check this first, with V22**: if the restore is `ClipboardLeft` with no other writer, the user's clip is lost on every dictation |
| V3 | A copy made during the wait is kept | Copy something within 1 s of a dictation | probe-clipboard writes "gamma" 300 ms after the paste | "gamma" remains; `ClipboardLeft` |
| V4 | Exclusion formats keep the dictation out of Win+V, and the restored clip is not listed twice (ruling W8) | Restore on: dictate, open Win+V | — | Win+V shows the earlier clip once and no dictation. Restore off: the dictation is listed |
| V5 | Elevated target refused; text pastable by hand | probe-target "Run as administrator"; dictate | Shell's `window_elevation` real; probe-target counts keys | `LeftOnClipboard(TargetElevated)`; target counted 0 injected keys; Ctrl+V by hand pastes |
| V6 | Unknown elevation is refused | Over-the-shoulder elevation with another account | as V5 | as V5 |
| V7 | Paste on other layouts | US-Dvorak, French AZERTY, Russian; dictate into Notepad and probe-target | probe-target logs vk | vk 0x56 with Ctrl; text arrives |
| V8 | The tag reaches the hook | — | probe-target counts tagged `WM_KEYDOWN`; the shortcut hook's test mode counts ignored events | All 4 (and Enter's 2) carry the tag; the hook triggers nothing |
| V9 | Lock, UAC, Ctrl+Alt+Del | Start a delayed insert, then Win+L / a UAC prompt / Ctrl+Alt+Del | real shell `session_available` | `LeftOnClipboard(ScreenLocked)`, nothing posted |
| V10 | Snapshot fidelity | Copy cells in Excel/LibreOffice, a picture in Paint, files in Explorer, rich text in WordPad; dictate; paste back | probe-clipboard compares format lists and sizes before and after | Lists equal (the three exclusion formats added); paste back works. Record which come back `SnapshotSkipped(Incomplete)` |
| V11 | Context read in common apps | Notepad, probe-target, Edge, Chrome, VS Code, Word, Terminal, an Electron app, a game | probe-insert prints whether context came back and its length | Record per app; no crash, no focus change |
| V12 | UIA honours 250 ms timeouts and the 0.3 s deadline | A provider that sleeps 2 s | probe-insert timed | Read returns within ~0.3 s; the next insertion still reads |
| V13 | Frame host resolution | Calculator, Settings: `ForegroundApp::read` | — | `executable` is the app's own exe (e.g. `calculatorapp.exe`), never `applicationframehost.exe`; `None` if not found |
| V14 | Password and read-only fields are not read | probe-target's password Edit; a browser page body | test-mode counter of `GetText` calls | 0 `GetText` calls |
| V15 | Clipboard busy | — | probe-clipboard holds it 1 s / 100 ms | 1 s: `Failed(ClipboardUnavailable)`, nothing posted. 100 ms: `Inserted` |
| V16 | Hung clipboard owner | — | probe-clipboard owns a delayed format and sleeps 5 s in `WM_RENDERFORMAT` | Snapshot gives up at 1 s; the write then fails or lands per V25; later insertions recover once the owner answers |
| V17 | Quit during the restore | Dictate, quit from the tray within 1 s | — | The earlier clip is back (wait_idle), or the dictation is pastable (render-all) |
| V18 | Same app, other window | Two Notepad windows; switch during compose | — | `LeftOnClipboard(TargetChanged)` |
| V19 | Remote Desktop (ruling W11) | Sorello in RDP; Sorello local with mstsc in front | — | Record outcomes; mstsc treated as an ordinary target |
| V20 | Win key guarded | Hold Win through a dictation's end | — | `LeftOnClipboard(ModifiersStillDown)` after 1 s; no Win+Ctrl+V |
| V21 | ANSI-only reader gets delayed Unicode | An app that reads `CF_TEXT` only | — | Text arrives (the system renders from delayed `CF_UNICODETEXT`) |
| V22 | `SetClipboardData(CF_UNICODETEXT, NULL)` succeeds; the code reads success back with `IsClipboardFormatAvailable(CF_UNICODETEXT)` on the clipboard it just emptied | — | probe-insert with restore on, logging `set_delayed_text`'s answer (test build only) | Returns true; text renders on paste. If it reports false, every restoring write fails as `ClipboardUnavailable` and nothing is ever pasted with restore on: check first |
| V23 | The message-only window is a valid clipboard owner and receives `WM_RENDERFORMAT`, `WM_RENDERALLFORMATS`, `WM_DESTROYCLIPBOARD` | covered by V1, V17 | — | As V1 and V17 |
| V24 | Re-entrant `WM_DESTROYCLIPBOARD` during Sorello's own `EmptyClipboard` is harmless | Two dictations within 1 s with restore on | — | No crash; both restore or leave as their rules say |
| V25 | A clipboard errand that began but missed its deadline lands late | — | V16's hung owner during a write (the owner sleeps 3 s in `WM_DESTROYCLIPBOARD` or `WM_RENDERFORMAT`) | Outcome `Failed(ClipboardUnavailable)` reported; when the write lands, the earlier clip is put back at once (restore on) or the text stays plainly (restore off); no crash; next insertions work |
| V26 | Zero-size and non-global registered formats | Copy from an app that sets an empty registered format (KeePass-style markers) | probe-clipboard lists sizes | `GlobalSize` 0 gives `SnapshotSkipped(Incomplete)`; no crash on a non-global handle |
| V27 | Partial `SendInput` releases keys left down | Hard to trigger by hand (another thread blocking input) | Desktop stub cannot help; observe with a hook that blocks input | If it happens: Ctrl is not stuck; `KeysPartlyPosted` |
| V28 | Version-resource names | Notepad, VS Code, a portable exe without resources | `ForegroundApp::read` | Name is FileDescription, else ProductName, else stem; executable folded |
| V29 | The class registers once per process and unregisters at the end | Start and drop two inserters in one process (test build) | — | Second start works; no leak warning; the class is gone after both drop |
| V30 | COM lifetime on the field thread | Drop the inserter (quit) | Application Verifier, if available | No COM objects released after `CoUninitialize` |
| V31 | Stuck UIA call at quit | A provider that hangs | Quit during a read | Quit completes within ~3 s plus 250 ms per stuck call |
| V32 | No text or key reaches diagnostics | Read every diagnostic line in V1 to V31 | — | Only the `InsertionDiagnostic` names and counts appear |
| V33 | A reader that opens the clipboard just as the 1 s restore starts | — | probe-target that reads the clipboard only after 950 ms | Record the outcome. Known risk: the clipboard thread retries `OpenClipboard` with plain sleeps, which do not dispatch the reader's sent `WM_RENDERFORMAT`, so both wait until Sorello's 300 ms open limit; the restore then fails (`ClipboardRestoreFailed`) and the dictation stays on the clipboard |
| V34 | Quitting is bounded | Quit while V16's owner hangs, and while V12's provider hangs | time the process exit | Dropping the inserter returns within about 10 s at worst (transaction bound plus 1 s per worker thread); the process exits |
| V35 | The exclusion formats on a delayed write keep clipboard managers from reading early | A third-party clipboard manager that honours `ExcludeClipboardContentFromMonitorProcessing` | probe-insert, counting renders | One render (the target's) per paste |

### The ordinary copy (ruling A6)

The decisions (plain text, no exclusion formats, in line with the pastes, one answer) are covered on the Mac by
`tests/contract/copy.rs`. These rows check what only Windows shows. probe-insert gains a `copy <text>` mode
that calls `Inserter::copy` with invented text and prints `Ok` or `NotCopied`, never the text.

| # | Rule or claim | By hand | Script | Pass |
|---|---|---|---|---|
| V36 | Clipboard history lists an ordinary copy, once, and the cloud clipboard may take it | Win+V history on; Sorello's tray Copy Last Dictation after a dictation, and the Run Log's Copy | probe-clipboard lists formats after the copy | Win+V shows the copied text at the top, once; the formats are `CF_UNICODETEXT` (plus the system's synthesized `CF_TEXT`, `CF_OEMTEXT`, `CF_LOCALE`) and none of the three exclusion formats; with cloud clipboard on, a second signed-in device receives it |
| V37 | A clipboard another program holds | — | probe-clipboard holds the clipboard open 1 s, then 100 ms, while probe-insert copies | 1 s: `NotCopied` within about 0.3 s, the clipboard unchanged. 100 ms: `Ok`, the text there |
| V38 | A copy during a paste never interleaves with it | Dictate into Notepad with restore on, and pick Copy Last Dictation from the tray within the second after the paste | probe-insert submits a paste into probe-target (which never reads, so the restore waits 1 s) and a copy 200 ms later | The paste lands; `ClipboardRestored { refused: 0 }` is recorded (not `ClipboardLeft`); then the copy is answered `Ok`, about 1 s after the paste; the clipboard holds the copied text; Win+V lists the copied text once and neither the dictation nor a second entry for the earlier clip |
| V39 | A 1 MB text | — | probe-insert copies 1,048,576 invented ASCII characters with a line feed every 80 | `Ok` within 2 s; probe-clipboard reports `CF_UNICODETEXT` of 2 bytes per character, plus 2 per line feed (made CR LF), plus 2 for the null; pasting it into Notepad shows it whole. If it takes longer than 2 s, it is answered `NotCopied` but lands anyway (the contract says so): record the time |
| V40 | A copy queued at quit is waited for | Copy from the Run Log, then quit from the tray at once | — | The text is on the clipboard after Sorello has exited |
| V41 | A panic in one job does not stop the line (ruling W20): catching it needs the unwinder linked into the Windows build (ruling B5) | — | The crate's contract tests cross-built for the machine's target (`cargo test -p sorello-win-insertion --no-run --target <target>` with the Makefile's cross settings) and run there | `panics::`, `real_ticket::a_session_ticket_whose_transaction_panics…` and the library's `unwind::` (ruling W21: no panic leaves the clipboard window's procedure or the enumeration's callback) pass; the process does not abort |

---

## `sorello-win-shell`

Every rule the pure half decides is a `cargo test` on the Mac. This list is the rest: the Win32 half, which has
been compiled, linked for ARM64 and x64, and read against Microsoft's documentation, and never run. Run each on
Windows 11 and Windows 10 22H2, ARM64 and x64 where the machine allows, as a standard user unless the row says
otherwise. "Probe" means a small developer executable, never packaged (ruling W18), that calls the public API and
prints only what was decided (names, numbers, states), never a path, a name or text. Pass means exactly the result
given; anything else is a finding against the contract.

### The session watch (`SystemWatch`, `current_input_desktop`)

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| S1 | `SystemWatch::start` creates its thread, class `<machine name>.system` and hidden top-level window | Start the probe | Probe prints `start` result; `Get-Process` shows one thread named `sorello-system` (Process Explorer) | `Ok`; window never visible; not in Alt+Tab or the taskbar |
| S2 | A lock reaches the window and interrupts once | Win+L while the probe runs; unlock | `rundll32.exe user32.dll,LockWorkStation` from a scheduled task; probe counts interruptions | Exactly one `Locked`; unlock delivers nothing |
| S3 | Fast user switching | Switch user to a second account, then back | Probe logs the interruption order | `Locked` then `ConsoleDisconnected` (record the actual order; the tracker accepts any) |
| S4 | Remote disconnect, with Sorello inside an RDP session | Connect by RDP, start the probe, close the RDP window | Probe logs to a file in its own data folder | `RemoteDisconnected` |
| S5 | Logoff | Sign out with the probe running | Probe appends to a file on each interruption | `LoggedOff` written before the process ends |
| S6 | Sleep interrupts once, even if `WM_POWERBROADCAST` arrives twice (registration and broadcast) | Start > Power > Sleep; wake | `rundll32.exe powrprof.dll,SetSuspendState 0,1,0` (turn hibernation off first) | One `Suspending`; `facts().suspending` true until resume, false after; record whether two `PBT_APMSUSPEND` arrived (a diagnostic count in the probe) |
| S7 | Modern Standby delivers `PBT_APMSUSPEND` to the registered window after screen-off | Real S0 hardware only (`powercfg /a` lists "Standby (S0 Low Power Idle)"): press the power button | — | `Suspending` within the standby entry; a VM cannot show this |
| S8 | Registration at a launch at login, before Remote Desktop Services is up | Turn launch at login on; restart; sign in at once | Probe at login logs `SessionNotifyRetry` if seen | Either no diagnostic, or `SessionNotifyRetry` once followed by working locks (S2 again) |
| S9 | `facts().presence` | Probe prints it once a second while you lock, unlock and switch user | Scheduled task runs the probe while locked | `Unlocked` normally; `Locked` while locked; `Inactive` while switched away |
| S10 | `current_input_desktop()` on the secure desktop | Raise a UAC prompt (`Start-Process notepad -Verb RunAs`), the Ctrl+Alt+Delete screen, a secure screen saver, the lock screen | Probe prints it every 250 ms | `Ours` normally; `Inaccessible` on UAC and Ctrl+Alt+Delete; record what the lock screen and the screen saver give |
| S11 | Readings from any thread | Probe calls `facts()` from a thread that owns no window | — | `Ours` and `Unlocked` on an ordinary desktop |
| S13 | A suspend without a lock (sign-in on wake turned off) ends with a resume | Settings > Accounts > Sign-in options: "If you've been away" Never; sleep; wake | Probe prints `facts().suspending` every second | `true` from `Suspending` until wake, `false` within 1 s of wake. If it stays `true`, insertion refuses until the next unlock: a finding |
| S14 | The watch thread's own desktop equals every other thread's | Probe calls `current_input_desktop()` from the main thread, a new thread and the watch's callback | — | All `Ours` on an ordinary desktop (the code assumes no thread changes desktop; nothing in Sorello or Rune calls `SetThreadDesktop`) |
| S15 | `current_input_desktop()` closes what it opens | — | Probe calls it 4×/s for 10 min on the ordinary desktop; also count `CloseDesktop` failures (a probe-only counter) | Handle count in Task Manager flat. `CloseDesktop` "will fail if … the handle refers to the initial desktop of the calling process": if it fails here, the shortcut probe leaks a handle every 250 ms and the code must keep one open handle instead |
| S16 | A late retry tick does not register twice | S8 with a delayed RDS start (`sc config TermService start= delayed-auto`, restart) | Probe logs `SessionNotifyRetry`, then locks once | One `Locked` per lock after registration; teardown (S12) still leaves no registration behind |
| S12 | Teardown | Drop the watch, start a new one, repeat 100 times | Probe loop | No interruption after `drop` returns; every restart `Ok` (the class was unregistered); handle count stable in Task Manager |

### Integrity (`IntegrityReader`)

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| I1 | An administrator's elevated window | Notepad "Run as administrator", in front | Probe prints `foreground()` every second | `Some(Elevated)` |
| I2 | An ordinary window | Ordinary Notepad in front | Same | `Some(NotElevated)` |
| I3 | Over-the-shoulder elevation (another account) | Standard user; elevate Notepad with an admin's credentials | Same | `Some(Unknown)` (token not openable) or `Some(Elevated)`; never `NotElevated` |
| I4 | Sorello's own window and the desktop | Click the probe's console; press Win+D | Same | Own window `NotElevated`; record what the desktop gives |
| I5 | A process that is gone | `window(handle)` with a handle of a window just closed | Probe | `Unknown` |
| I6 | Own level read | Probe started normally, then "as administrator" | Probe prints whether `OwnIntegrityUnreadable` was recorded | Never recorded; an elevated probe reads an elevated Notepad as `NotElevated` |

### The tag (`INJECTED_TAG`)

| # | Claim | Pass |
|---|---|---|
| T1 | `SendInput` events carrying `INJECTED_TAG` reach a low-level hook with `dwExtraInfo` equal to it on both architectures | Shortcuts' and insertion's own checks (their sections here) see `0x00534F52454C4C4F` |

### Identity and files

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| D1 | `data_folder` creates `%LOCALAPPDATA%\Sorello Dev` (or `\Sorello`) | Run a development and a release build | Probe prints whether it succeeded, not the path; `Test-Path "$env:LOCALAPPDATA\Sorello Dev"` | Both folders exist, separate |
| D2 | It ignores a changed `LOCALAPPDATA` | `set LOCALAPPDATA=C:\Temp` in cmd, then run the probe from it | Same | Folder still made under the real Local AppData |
| D3 | Permissions | — | `icacls "$env:LOCALAPPDATA\Sorello Dev"` | The profile's: the user, SYSTEM, Administrators; nothing added |
| D4 | AppUserModelID | Pin the main window's taskbar button; check grouping of two windows | Probe calls `GetCurrentProcessExplicitAppUserModelID` after `set_app_user_model_id` | Returns `AudeoLabs.Sorello.Dev` (or the release id) |
| D6 | `free_space` | Run the probe on the data folder; on a UNC share (`\\server\share`); on a folder that does not exist | Probe prints the numbers | First equals PowerShell `(Get-PSDrive C).Free` within a few MB (or the quota-limited figure under a quota); share gives `Some`; missing folder gives `None` |
| D5 | Unicode and long profile paths | A user whose profile path has non-ASCII letters | D1 again | Succeeds |

### Launch at login (`LaunchAtLogin`)

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| L1 | Turning on writes the value | `set(true)` | `reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v "Sorello Dev"` | `REG_SZ` `"<exe>" --login`; `state()` is `On` |
| L2 | It starts at sign-in with `--login` | Sign out and in | Probe at login logs `launch_kind` | `AtLogin` |
| L3 | Off in Startup apps | Turn it off in Settings > Apps > Startup, then in Task Manager > Startup apps; turn it on again in each | `reg query HKCU\...\Explorer\StartupApproved\Run /v "Sorello Dev"` before and after each | First byte odd when off, even when on; `state()` `OffInStartupApps` / `On` accordingly. If not, the undocumented reading in `login_item_state` is wrong |
| L4 | A moved executable is off; turning on rewrites | Register, move the folder, run the moved copy | L1's query | `Off`; after `set(true)`, the new path |
| L5 | Turning off deletes, and deleting nothing succeeds | `set(false)` twice | L1's query | Value gone; both `written: Ok` |
| L6 | A refused write | Deny the user Set Value on the Run key (regedit > Permissions), `set(true)` | — | `written: Err(Registry(5))`, `state` read back unchanged; restore the permission after |
| L7 | Names in the listing | Settings > Apps > Startup and Task Manager | — | Record which name and icon each shows |
| L8 | `open_startup_apps` | Call it | — | Settings opens on Startup apps; returns `true` |
| L10 | An executable started through a `\\?\` or 8.3 short path | Start it as `\\?\C:\Tools\Sorello\Sorello Dev.exe` and as `C:\TOOLS\SORELL~1\SORELL~1.EXE`; `set(true)`; sign out and in | L1's query | Record what `current_exe` gave and whether Windows starts the value at sign-in. A value Windows cannot start is a finding (normalise the path before writing) |
| L11 | `open_startup_apps` from any thread | Call it from the UI thread and from a thread already in the multithreaded apartment | — | Settings opens both times; returns `true` |
| L9 | A path of non-ASCII letters | Run from `C:\Tëst\` | L1 | Round trip: `On` |

### The download transport (`WinHttpTransport`)

Setup for T2, T5, T7: mitmproxy (or Fiddler) in the VM with its root certificate installed, set as the system
proxy; remove both after.

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| N1 | The pinned model downloads | Setup's download step on a fresh VM | Model crate's download with this transport | Every file passes its SHA-256 |
| N2 | The request on the wire is exactly the one given | Through the proxy, start a download and resume it | Proxy log | `GET`, `Host`, `User-Agent: Sorello/<version>`, `Accept-Language: en`, `Range` only when resuming, perhaps `Connection`; no `Cookie`, `Accept-Encoding`, `Authorization`, `Referer` |
| N3 | Redirects come back, not followed | Proxy shows Hugging Face's 302 | Model crate's own redirect handling logs the 302 status | The 302 reaches the download with its `Location`; the download, not WinHTTP, sends the next request |
| N4 | The system proxy is used | N2's setup | — | Traffic appears in the proxy |
| N5 | Prompt abort | Cancel in setup during the body, and while connecting to a host that drops packets (Windows Firewall outbound block for the model host) | Probe: `send` on one thread, `abort` from another after 1 s; time the return | `send` or `read` returns `ConnectionAborted` within 0.5 s of `abort` |
| N6 | Abort and drop do not crash or leak | — | Probe: 1,000 cycles of `send`, `abort` at a random moment, drop | No crash; handle count and private bytes flat in Task Manager (HANDLE_CLOSING frees each context) |
| N7 | TLS below 1.2 refused | — | `send` to `https://tls-v1-1.badssl.com:1011/` | `Err`, no response |
| N8 | Bad certificates refused | — | `send` to `expired.`, `self-signed.`, `wrong.host.` `badssl.com` | `Err` (WinHTTP 12175, secure failure) for each |
| N9 | A plain `http://` address never connects | — | `send` with `http://example.com/` while watching with the proxy | `InvalidInput`; nothing in the proxy |
| N10 | Windows 10 accepts the session | Windows 10 22H2 | `WinHttpTransport::new()` | `Ok` (the TLS 1.3 flag may be refused and fall back to TLS 1.2 alone) |
| N11 | A resume: `206` with `Content-Range` | Cut the network mid-download, restore, retry | Download logs status and range start | `206`; the range start equals the bytes kept |
| N13 | No credentials to a proxy | Corporate-style proxy demanding Negotiate or NTLM (Squid with `auth_param negotiate`), set as the system proxy | Proxy log | The download sees `407`; no `Proxy-Authorization` carrying the user's Windows credentials is ever sent. If one is, add `WINHTTP_OPTION_DISABLE_PROXY_AUTH_SCHEMES` |
| N14 | One `User-Agent` | N2's setup | Proxy log | Exactly one `User-Agent` (`Sorello/<version>`); WinHTTP adds none with a null agent, also not on the proxy's `CONNECT` |
| N15 | Windows 10's TLS setting | Windows 10 22H2 | `send` to `https://tls-v1-2.badssl.com:1012/` and to Hugging Face | Both `Ok`. Record whether `SECURE_PROTOCOLS` with the TLS 1.3 bit was accepted or the TLS 1.2 fallback was taken |
| N16 | `HANDLE_CLOSING` frees a request closed before it was sent | — | Probe: 1,000 × (`send` on one thread, `abort` before `WinHttpSendRequest`) | Private bytes flat. If not, `HANDLE_CLOSING` is not delivered for a handle whose context was set after it was created, and the context leaks (never freed early) |
| N17 | An empty address | — | `send` with `url: ""` | `InvalidInput`, no crash |
| N12 | A silent connection is the download's to give up | Pause the proxy's responses for 40 s | — | The download gives up at 30 s (its own rule), not WinHTTP |

### Playback (`Player` over `WaveOut`)

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| P1 | A Run Log recording plays to its end | Play a synthetic (`say`-made) entry | Probe prints the reports | `Started`, `Finished`; audible, right speed and pitch |
| P2 | Stop | Stop mid-way | Probe stops after 1 s | `Stopped` within 100 ms; no click or tail |
| P3 | Another stops the first | Play one, then another | Probe | First's `Stopped` before second's `Started` |
| P4 | No output device | Disable every playback device in Sound settings | Probe | `Failed(NoDevice)` (record the `MMRESULT` if `System`) |
| P5 | Device removed while playing | Unplug USB headphones mid-way | — | Record `Finished` or `Failed`; never a hang |
| P6 | The buffer always comes back | P2 and P3 100 times | Probe counts `PlaybackBufferAbandoned` | Zero |
| P8 | An empty recording | — | Probe plays zero samples | `Started` then `Finished` or `Failed(System(_))`; never a hang |
| P9 | A device that stops returning buffers while nothing stops it | P5 without pressing stop | — | Record whether `WHDR_DONE` arrives. Without a stop the wait has no bound: if it hangs, bound it by the recording's length plus a margin, then reset |
| P7 | A 15-minute recording | Play the longest entry | — | Plays; memory returns to before after `Finished` |

### The desktop's look (`foreground_display`, `appearance`, `light_taskbar`)

The probe for these rows prints only `display(&foreground_display()?)` (the work area in DIPs and the scale),
`appearance()` and `light_taskbar()`: numbers and booleans, never a window, title or path. Where a row says "pill",
it means the app's own pill placed from `Look::display`, checked by screenshot in the VM. Microsoft's pages say
what each call returns; these rows check that the code asks them rightly, in this process's DPI awareness.

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| K1 | The work area and DPI are physical, because the process is per-monitor aware (the manifest, ruling W6) | One monitor at 150 %, taskbar at the bottom | Probe prints the reading; PowerShell `Add-Type` with `GetMonitorInfo` from a per-monitor-aware host (or `[System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea` in a PowerShell 7 started per-monitor aware) | Scale 1.5; work area × 1.5 equals `rcWork` exactly; a build without the manifest would show 96 DPI and DIP-sized `rcWork`: if the probe does, the manifest is not honoured (ruling W6) |
| K2 | `GetDpiForMonitor(MDT_EFFECTIVE_DPI)` gives the monitor's own scale in a per-monitor-aware process | Set 100, 125, 150, 175, 200 % in Settings > Display, without signing out | Probe after each change | Scale 1, 1.25, 1.5, 1.75, 2 at once (Microsoft's remark says the call "is not DPI aware and should not be used if the calling thread is per-monitor DPI aware", while its table says such a process gets "the actual DPI value": this row decides which holds) |
| K3 | Four taskbar positions | Move the taskbar to the bottom, top, left and right (Windows 11's taskbar docks only at the bottom: do top, left and right on Windows 10 22H2) | Probe after each move | The work area excludes the taskbar's side each time; the pill hangs 8 DIP below the work area's top (below a top taskbar), centred |
| K4 | An auto-hidden taskbar | Settings > Personalization > Taskbar > Automatically hide | Probe | Record whether `rcWork` keeps a strip (Windows keeps 2 px for the hidden bar); the pill is not under the bar when it is shown |
| K5 | The foreground window's monitor, two monitors at 100 % and 150 %, the second left of and above the primary | Arrange in Settings > Display; focus Notepad on each; dictate | Probe with Notepad focused on each | Each monitor's own work area (negative origin on the second) and scale; the pill on the monitor Notepad is on, at whole pixels of that monitor |
| K6 | A window across two monitors goes to the one holding most of it | Drag Notepad so 60 % is on one monitor | Probe | That monitor (`MonitorFromWindow`'s largest intersection) |
| K7 | A minimised window and the desktop in front | Minimise everything (Win+D) so the desktop has focus; Alt+Tab to a minimised window | Probe | Win+D: a reading (the desktop window has a monitor) or `None`; record which. Minimised: the monitor it was on before minimising |
| K8 | No window in front | — | Probe calls `foreground_display()` 1,000 times while windows are opened and closed rapidly by a script | Never a crash; `None` sometimes is fine; the app keeps the pill where it last was or skips it |
| K9 | A window on a monitor just unplugged | Two monitors; focus a window on the second; unplug it (or disable it in Settings > Display) | Probe right after | A reading of the remaining monitor (Windows moves the window), never the gone one's numbers |
| K10 | Animation effects off | Settings > Accessibility > Visual effects > Animation effects off, then on | Probe after each; also `SystemParametersInfo(SPI_SETCLIENTAREAANIMATION)` from a script | `reduce_motion` true, then false, without restarting Sorello; record whether `WM_SETTINGCHANGE` arrives (wParam `SPI_SETCLIENTAREAANIMATION`, 0x1043) so the shell can re-read |
| K11 | A contrast theme | Settings > Accessibility > Contrast themes: Aquatic, then None; also Left Alt+Left Shift+Print Screen | Probe after each | `high_contrast` true with a theme, false without |
| K12 | The contrast reading leaks or corrupts nothing | — | Probe calls `appearance()` 100,000 times with a contrast theme on, under Application Verifier's Heaps check | No heap error, and private bytes flat. Microsoft's `HIGHCONTRAST` page says of `lpszDefaultScheme` "The system allocates this buffer, free it with LocalFree"; the code never frees it, because freeing a buffer user32 owns would corrupt the heap. If private bytes grow, the pointer is ours to free: then free it with `LocalFree` and repeat this row |
| K13 | Light and dark taskbar | Settings > Personalization > Colors: "Choose your mode" Custom, Windows mode Light, then Dark (app mode set the other way each time) | `reg query "HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize" /v SystemUsesLightTheme`; probe | `light_taskbar()` true for Light and false for Dark, following the Windows mode, not the app mode; the tray icon's dots are black on light, white on dark |
| K14 | A missing value is dark | Windows 10 1809 or a profile where the value was deleted (`reg delete ... /v SystemUsesLightTheme`) | Probe | `false`; the taskbar is dark there |
| K15 | Readings return at once | — | Probe times each of the three calls 1,000 times while another app hangs its UI thread (a test app that sleeps in its window procedure) and is in front | Each under 5 ms at the 99th percentile; none waits on the hung app |
| K16 | Each call works from any thread | Probe calls the three from its main thread, a new thread, and a thread that owns no window | — | Same answers on every thread (the threads inherit the process's per-monitor awareness) |

### The local time's offset (`local_utc_offset`)

The probe prints only `local_utc_offset()` (a number of seconds or `None`). Check each against
`[System.TimeZoneInfo]::Local.GetUtcOffset([DateTime]::Now).TotalSeconds` in PowerShell, which is .NET's own
reading of the same zone.

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| Z1 | Daylight time in effect | Set the zone to "(UTC-08:00) Pacific Time" in a month with daylight time (set the date to July 1 if needed) | `tzutil /s "Pacific Standard Time"`; probe | `-25200` |
| Z2 | Daylight time not in effect | Same zone, date January 15 | `Set-Date` to January (as administrator, in the VM); probe | `-28800` |
| Z3 | Automatic adjustment off | Settings > Time & language > Date & time: "Adjust for daylight saving time automatically" off, in July, Pacific | `tzutil /s "Pacific Standard Time_dstoff"`; probe; also record what `GetDynamicTimeZoneInformation` reports beside it (a probe-only line: return value and `DynamicDaylightTimeDisabled`) | `-28800`, and the return value `TIME_ZONE_ID_UNKNOWN`; the taskbar clock shows the same hour as the Run Log. If the return value is not UNKNOWN, the rule in the contract is wrong for this case: a finding |
| Z4 | The southern hemisphere | "(UTC+10:00) Canberra, Melbourne, Sydney" in January, then July | `tzutil /s "AUS Eastern Standard Time"`; probe | `39600` in January, `36000` in July |
| Z5 | Half-hour and 45-minute zones, no daylight time | "(UTC+05:30) Chennai, Kolkata", "(UTC+05:45) Kathmandu" | `tzutil /s "India Standard Time"`, `"Nepal Standard Time"`; probe | `19800`, `20700` |
| Z6 | A zone changed while the app runs | With the Run Log open, change the zone in Settings; close the main window and open it again from the tray | `tzutil /s` while running; probe called again | The probe's next call has the new offset at once (`GetTimeZoneInformation` reads the current setting); the reopened Run Log shows the new local times, and the window left open shows the old ones until it comes forward again (A17) |
| Z7 | UTC | "(UTC) Coordinated Universal Time" | `tzutil /s "UTC"`; probe | `0` |
| Z8 | A crossing while the app runs | Set the date and time to five minutes before a daylight-saving change and wait past it | `Set-Date`; probe every minute | The offset changes by 3,600 at the change; entries from before it show an hour off in the Run Log (the known limit, A17) |

### The framework's variables (`set_process_variable`, `remove_process_variable`, ruling A29)

The listener in E1 and E2 is PowerShell's own, so nothing is installed: `$l = [System.Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 27686); $l.Start(); 1..70 | % { if ($l.Pending()) { 'CONNECTED'; $l.AcceptTcpClient().Close() }; Start-Sleep 1 }; $l.Stop()`. It prints nothing unless something connects, and reads nothing that is sent. "Set as a user variable" means `[Environment]::SetEnvironmentVariable('<name>', '<value>', 'User')`, then a new sign-in so Explorer (which starts the app) has it; remove each afterwards with the value `$null`.

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| E1 | The packaged app opens no socket however the user's environment is set | Set `RUNE_PERF=1` as a user variable; start the listener; start the packaged app and use the main window, setup, the tray menu and a dictation for a minute. Repeat with it spelled `rune_perf`, and with it deleted | The listener; `Get-NetTCPConnection -OwningProcess (Get-Process 'Sorello Dev').Id` during the minute | The listener prints nothing in any run, and `Get-NetTCPConnection` lists no connection of Sorello's (the model's download, if setup runs it, is the one exception, to the pinned host) |
| E2 | The same with a developer's collector address set | E1 with `OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:27686` as a user variable as well, in the packaged (release) app and in a debug build of `sorello` | As E1 | Nothing connects in either build. This also proves the variables were cleared before Rune first read them |
| E3 | Nothing is written where `RUNE_READY_DIR` points | Make an empty folder `C:\ready-probe`; set `RUNE_READY_DIR=C:\ready-probe` as a user variable; start the packaged app, use it for a minute, quit it. Repeat with the name spelled `Rune_Ready_Dir` | `Get-ChildItem C:\ready-probe` while it runs and after it quits | The folder stays empty in both runs (without the clearing Rune would write `<exe name>.<pid>` there) |
| E4 | The clearing is the process's alone | With `RUNE_READY_DIR` and `OTEL_EXPORTER_OTLP_ENDPOINT` set as user variables, start the packaged app; open Process Explorer > the app's process > Properties > Environment | `reg query HKCU\Environment` afterwards | Process Explorer lists neither variable and lists `RUNE_PERF=0`; the registry still holds both user variables; a new `cmd` window still sees them |
| E5 | The hand-over between two copies still works | With the app running, quit it from the tray and, within a second, start it again (or have a scheduled task start it as the quit begins) | — | Exactly one copy runs afterwards, and it opens the main window; no second copy starts beside it and none is left waiting. Then the same with `RUNE_INSTANCE_HANDED=abc` set as a user variable: the app starts normally |
| E6 | The functions' refusals come before the call, and Windows' answers are returned | Probe calls `set_process_variable` and `remove_process_variable` with `""`, `"A=B"` and a name of 40,000 characters, and `remove_process_variable("SORELLO_NOT_SET")` | — | `EmptyName`, `EqualsInName`; for the long name either `Ok` or `System(code)` (record which and the code); the missing name `Ok`, and record whether Windows answered success or `ERROR_ENVVAR_NOT_FOUND` (203), which the code also takes as success; never a crash |

### A panic in a function Windows calls (ruling W21)

| # | Claim | By hand | Scripted | Pass |
|---|---|---|---|---|
| X1 | No panic leaves the session watch's window procedure or the download's callback: catching it needs the unwinder linked into the Windows build (ruling B5) | — | `cargo test -p sorello-win-shell --no-run --target <target>` with the Makefile's cross settings, run there | `unwind::` passes; the process does not abort |
| X2 | A real panic in the session watch's window procedure | Probe starts `SystemWatch` with an `on_interruption` that panics; lock with Win+L, unlock | — | `SystemWindowPanicked` once; the process lives; after unlocking, `facts()` says unlocked |

---

## `sorello-app`

The composition's own suite runs on the Mac over the simulated platform with the real engine; first-run step 6
runs it on Windows. The rows below are what only the Windows shell shows.

### The shell (`src/shell/`, `src/windows/run.rs`)

Written from Rune's source at the pinned revision (`bf4b3e4`), not from a run. The pure decisions (placement, the
pill's events, the tray's items, ids and icon, the renderer step, a later launch's arguments, the surface's
handshake, the forwarding) are tested on the Mac (`src/shell/tests.rs`); everything below is what only Windows
shows. First-run steps 1 to 4 and 9 to 15 go through it.

| # | Check | How | Passes when | Why it might not |
|---|---|---|---|---|
| SH1 | The hook starts with no window open | `Sorello Dev.exe --login` with setup finished; hold the shortcut over Notepad | Nothing opens but the tray icon; the pill drops in | The hook is started by an `AppHandle::update` queued before the loop. Rune says such updates run "even while no window shows"; if the windowless main window's state does not exist until it opens, the hook never starts at login |
| SH2 | A later launch | With the app running: launch it again from Start; then run `Sorello Dev.exe --login` | From Start: the main window comes forward, in front of the app that was active, and the second process exits within 1 s. With `--login`: nothing comes forward | The shell handles Rune's `on_open_args` itself (so Rune's own reopen does not run); its `AppHandle::open` + `focus` rely on the second process's `AllowSetForegroundWindow`. Windows' foreground lock may leave the window behind, flashing in the taskbar |
| SH3 | The tray opens its menu every way (W5) | Left click, right click; Win+B, arrows to the icon, then Enter, Space, Shift+F10 and the menu key | Each opens the menu at the icon; each command works; Quit hides the pill and the process ends (first-run step 13's bounds) | `TraySpec::menu_on_primary_click(true)` makes `NIN_KEYSELECT` and `WM_LBUTTONUP` open the menu (Rune's `win32_state.rs`); not watched |
| SH4 | The tray icon | Primary monitor at 100, 125, 150 and 200 %; switch Settings → Personalization → Colors to light, then open the menu | The mark is crisp (16, 20, 24, 32 px); after the switch and opening the menu, its dots are dark | The icon is redrawn only when the menu opens (Rune passes no theme change), and its size is fixed at launch: after the primary monitor's scale changes, Windows scales the bitmap until relaunch |
| SH5 | The menu's text | Open the menu with each shortcut set and unset | Keys sit at the menu's trailing edge ("Win+Ctrl" after a tab, Windows' own order, ruling U21); "Not set" likewise; nothing is underlined | Rune passes labels to `AppendMenuW` as they are; the shell doubles `&` on Windows |
| SH6 | The pill on the right monitor | Two monitors: 100 % primary and 150 % secondary, the secondary to the left and above (negative coordinates); taskbar at the bottom, then at the top and left. Dictate with Notepad on each | The pill is centred 8 DIP below the top of the work area of Notepad's monitor, sharp, never straddling two | The overlay is placed with `DisplayTarget::Id` and `OverlayPlacement::Rect` in points from the monitor's top-left (not its work area); the shell finds the monitor by the work area's top-left pixel in `rune::displays()`. With no Rune window open, `displays()` returns the list last read while one was (Rune's `window/displays.rs`): plug a monitor in after a window has closed, with none open, and dictate there. Before any Rune window has existed the list is empty; the Stop control's overlay, made hidden when the loop starts (ruling A34), is that window: SH20 |
| SH7 | Stop and Cancel (U11) | Tap to Toggle, then click the pill's body; again, then click the bud | Body: the dictation stops and is pasted; bud: it is cancelled. Focus stays in Notepad; both windows are gone within a frame of the pill changing | Each control is placed in the pill overlay's own turn, from the pill's display; `OverlayPlacement::Rect` is assumed to size the window as well as move it |
| SH8 | Showing just as the pill comes to rest | Release, and press again the moment the pill leaves; repeat ten times | The pill always shows for the new dictation | The overlay is hidden at rest only if the pill still shows nothing when Rune runs the hide; a race here would leave a dictation with no pill |
| SH9 | No DirectComposition (U12) | Basic Display Adapter (disable the GPU driver), or a VM without one | Launch, wait a few seconds, dictate: the first pill already shows, on the CPU renderer (a debug build's standard error has Rune's "overlay pill-stop can't show" once, at launch); if the CPU renderer fails too, dictation still pastes and the tray still works | Rune answers when it makes the Stop control's overlay at the loop's start (ruling A34), but the shell reads the answer only when the app thread next gives the pill a value (the availability hook is a `fn` over the control's own state and cannot reach the shell): a dictation started before Rune has answered would still try the GPU first |
| SH10 | The main window | Open it from the tray's sections; close it; reopen from Settings… | It opens at the asked section, in front; closing hides it and releases the GPU (`release_gpu_when_closed`); reopening shows the same section; Ctrl+1 to 6 switch sections; the Run Log's "Copied" goes back to "Copy" | Commands come through the app thread, so the window opens a moment after the click; the foreground lock may apply (see SH2) |
| SH11 | Setup on a first launch (W4, A18) | Fresh profile: launch from Start; then, setup still unfinished, sign out and in (`--login`) | Setup opens both times, in front; finishing it closes it; the next launch from Start opens the main window and the next sign-in opens nothing | `run` asks `Sorello::setup_needed()` (the launch's answer) and opens setup through the same path as the tray's commands; the foreground lock may leave it behind at sign-in (see SH2) |
| SH12 | Windows shutting down (ruling A25; first-run step 14) | Restart Windows while idle, and while a long paste is in progress | Idle: no "preventing shutdown" screen. Mid-paste: after sign-in, the Run Log has the entry | Rune handles `WM_QUERYENDSESSION`/`WM_ENDSESSION` on a hidden `RuneSession` window: it runs each open window's `App::on_quit` (Sorello registers none) for at most 3 s, then the loop ends and `Sorello::quit` runs after `try_run` returns (the shell asks Rune for an orderly exit, ruling A30). Windows may end the process as soon as `WM_ENDSESSION` returns, so the quit sequence may be cut short. Record how far it got |
| SH13 | The Run Log's times (U1, A17) | Dictate; open the Run Log; change the time zone in Settings and bring the window forward again | Times are local; after the change they move by the zone difference once the window comes forward (the offset is read at each opening, never while a window stays in front) | `sorello_win_shell::local_utc_offset()` is read on the UI thread in the shell's opening hook; with none read the times are UTC. An entry from the other side of a daylight-saving change shows an hour off (A17, accepted) |
| SH14 | A start that fails | Deny write access to `%LOCALAPPDATA%\Sorello Dev` (or remove it and make a file of that name), then launch | A message box "Sorello could not start." titled "Sorello Dev"; exit code 1; no second process | `rune::MessageDialog` loads `TaskDialogIndirect` from comctl32 and falls back to `MessageBoxW` |
| SH15 | Quitting leaves nothing | Quit from the tray, then launch again within a second | The tray icon is gone at once; the new launch starts normally (the single-instance name is released after quit, `rune::release_instance`) | A launch during the quit is handed to Rune's relaunch path instead |
| SH16 | A layout changed while the app runs (A12) | Main window open on Shortcuts; add a second keyboard layout where L is elsewhere (French AZERTY), switch to it with Win+Space, close and reopen the main window from the tray | After reopening, the key names follow the new layout, and recording a binding with Win+the key that types L is refused | The layout is read on the UI thread only when the main window or setup opens or comes forward (`Sorello::read_keyboard_layout`, in the shell's opening hook, before `open`): Rune passes no `WM_INPUTLANGCHANGE`, so a switch while a window stays open is seen at the next opening. Whether that is enough is this check's question |
| SH17 | Quit returns from the loop (ruling A30) | A debug build run as `"Sorello Dev.exe" 2> quit.txt`: dictate into Notepad, then choose Quit from the tray while the next dictation is still transcribing; launch again at once | The process ends within the bounds of first-run step 16; after relaunching, the Run Log has the dictation that was transcribing when Quit was chosen (the flush ran); `quit.txt` has no line `GPU warm-up thread(s) did not finish` | Proved on a Mac by `sorello-sim` (its last line on standard error is the `QuitReport`, printed after the loop returns). Rune ends the process without returning if its GPU warm-up threads outlast 10 s; nothing on the Mac has shown that |
| SH18 | The hook stops when Quit is chosen (ruling A32) | Choose Quit from the tray, then at once hold Hold to Talk over Notepad and type a few letters while the windows are still going | No pill, no dictation; the letters reach Notepad and nothing is swallowed; the process ends within first-run step 16's bounds | The app thread stops the hook before it tells the windows to go; Rune then takes its windows down (up to about 10 s) before `Sorello::quit` runs and stops the hook again |
| SH19 | Rune ends the process while quitting (ruling A33) | A debug build run as `"Sorello Dev.exe" 2> quit.txt`; Quit from the tray a few seconds after launch, on a busy machine, repeated | Usually SH17's outcome. If `quit.txt` has `GPU warm-up thread(s) did not finish`, the process ended at once: the Run Log still has every entry recorded before Quit was chosen, and a paste under way may have lost what A24 lists (as when Windows ends the session, A25). Record how often it happened | Rune gives its GPU warm-up threads 10 s after the loop and then ends the process without returning; the quit sequence does not run. Never seen on the Mac |
| SH20 | The first pill after a launch at login, on a second monitor | Two monitors at 100 % (primary) and 150 %, the second to the left. Setup finished; `Sorello Dev.exe --login`, open no window of Sorello's; focus Notepad on the second monitor and dictate. Repeat with the second at 100 % | As SH6: centred 8 DIP below the top of the second monitor's work area, at its scale, not straddling | Rune lists displays only through a window it has made, and clears the list when its loop starts (`window/displays.rs`, `event_loop.rs`); a launch at login opens no window, so the Stop control's overlay is made, hidden, when the loop starts (ruling A34) to be that window. If it was not made (it failed, or Rune made it late), the first placement finds no monitor, falls back to the primary with the rectangle as it is, and lands on the wrong monitor or off-screen; from the second dictation on the list is known. Also record, in Task Manager, Sorello's memory idle after `--login` and whether a "GPU" column shows activity at sign-in: the cost A34 accepted, unmeasured on Windows |

### The app thread (`src/app.rs`)

The app thread makes every window's value and the pill's, and performs every store write, in the order things reach
it; everything it decides is tested on the Mac. What only Windows shows is how long a write held up by another
program holds the pill.

| # | Check | How | Passes when | Why it might not |
|---|---|---|---|---|
| AP1 | The pill behind a held settings file (ruling A40) | In PowerShell, hold `%LOCALAPPDATA%\Sorello Dev\settings.json` open without sharing (`$f = [IO.File]::Open($path, 'Open', 'ReadWrite', 'None')`); flip a General switch and at once hold Hold to Talk over Notepad; then `$f.Close()` and repeat | Record how much later the pill drops in with the file held than without: at most about 0.63 s. The switch springs back (ruling A23), and the dictation is pasted | The settings' write waits out the short patience on the app thread, and the pill's value is made there behind it; a write that waits longer than its patience would mean `sorello-files` is not giving up as its contract says |
