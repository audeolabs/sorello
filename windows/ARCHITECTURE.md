# Sorello for Windows: architecture contract

Sorello for Windows is a tray dictation app for Windows 10 and 11, on ARM64 and x64 PCs. You hold a key, speak, and
release; the words appear at the cursor. Speech recognition runs on the PC, with a model Sorello downloads once,
during setup. That download is the only network connection Sorello makes.

This document is the contract the code under `windows/` is written against. It states what each part does, where
the boundaries are, and why. When behaviour and this document disagree, one of them is wrong: fix the code, or
change the contract here in the same change and say why. The code cites the decisions behind it by number ("ruling
E13", "W12"); each is in the appendix, "Decisions", under that number, and folded into the section it governs.

The Windows app is a new application in Rust. It shares no code with the Mac app. It shares the Mac app's behaviour
(the repository's `ARCHITECTURE.md`, cited here as "the Mac contract"), the test vectors in `Tests/Vectors`, the
speech model's weights and the look. Where this document is silent on a behaviour the Mac contract states, the Mac
contract holds.

**Nothing in `windows/` has run on Windows.** Every crate builds for both Windows targets and every decision that
does not need Windows is tested on a Mac; what only Windows can show is listed, check by check, in
`VERIFICATION.md`. Section 13 says what that means for anything this document says about Windows.

- [1. What the app does](#1-what-the-app-does)
- [2. Crates](#2-crates)
- [3. The session](#3-the-session)
- [4. Ports](#4-ports)
- [5. The speech engine](#5-the-speech-engine)
- [6. Text rules and the dictionary](#6-text-rules-and-the-dictionary)
- [7. Windows adapters](#7-windows-adapters)
- [8. Stores and files](#8-stores-and-files)
- [9. Look and motion](#9-look-and-motion)
- [10. The composition](#10-the-composition)
- [11. Privacy and security invariants](#11-privacy-and-security-invariants)
- [12. Build, identity, the model's pin and notices](#12-build-identity-the-models-pin-and-notices)
- [13. Testing and verification](#13-testing-and-verification)
- [14. Provenance](#14-provenance)
- [15. Known limits of v0](#15-known-limits-of-v0)
- [Appendix: Decisions](#appendix-decisions)

## 1. What the app does

Version 0.0.1 is the first Windows version, called v0 here.

- **Dictate.** A global shortcut starts a dictation. *Hold to Talk* records while its keys are down; by default it
  is Left Ctrl and Left Windows held together (ruling W13, provisional). Tapping it twice starts a hands-free
  dictation instead, which goes on until it is tapped once more; the double tap can be set to start a prompt
  instead, or to do nothing. *Tap to Toggle* starts on one press and stops on the next; it is unset until the user
  binds it. Escape cancels. Audio is transcribed while it is recorded, in 15 second chunks, so the wait after
  release covers only the last chunk.
- **Show it.** A black pill near the top of the monitor that holds the window in front shows the voice as a row of
  dots while recording, a shimmer while the last words are transcribed, and a short notice when something needs
  saying. In toggle mode the pill is Stop and a small bud beside it is Cancel.
- **Insert.** The text is pasted at the cursor. The previous clipboard is restored afterwards unless the user turns
  that off. *Paste Again* inserts the last dictation again. When the text cannot be pasted (the screen is locked,
  the window in front runs as administrator, the window changed), it is left on the clipboard and a notice says so.
- **Fit.** Just before pasting, up to 16 characters on each side of the cursor are read, so a dictation placed
  inside a sentence is lowercased and loses redundant final punctuation. Nothing read is kept.
- **Rules, not a language model.** Spoken numbers become digits. Spoken quotes and brackets become punctuation.
  Voice macros replace a complete spoken phrase with saved text. A trailing "press enter" presses Enter after the
  paste. Prompt style puts a tag in front of the text so an AI agent knows it was dictated.
- **Dictionary.** Names and terms bias the recogniser, each with its own strength, optionally limited to apps the
  user has dictated into.
- **Run Log.** The last 20 dictations are kept on the PC with their audio, to play, transcribe again, copy or
  delete.
- **Setup and the app.** A first launch opens setup: welcome, the speech model's download, the microphone when
  Windows blocks it, the shortcut, and a live test. Afterwards Sorello lives in the tray. Its main window has
  General, Shortcuts, Dictionary, Rules, Run Log and About. It can open at sign-in.

**Not in v0:** screen notes, meeting transcripts, transcribing files and the `sorello` command, updates, correction
suggestions, avoiding Bluetooth microphones, sounds-like spellings in the dictionary (ruling E10), the Labs
experiments (scientific units among them), an installer, code signing, AVX-512 and AVX2, and tuning x86-64 speed.

**Two targets.** `aarch64-pc-windows-gnullvm` and `x86_64-pc-windows-gnullvm`, cross-compiled on a Mac with
llvm-mingw (ruling B1). The ARM64 build runs the speech engine's NEON tier where the CPU has the dot-product
extension, as every Windows 11 ARM CPU does. The x64 build is compiled for the baseline x86-64 instruction set and
runs the scalar tier (rulings E14, E17), so it runs on every PC Windows 10 runs on and is slow.

## 2. Crates

One Cargo workspace (`windows/Cargo.toml`), Rust 2024, toolchain 1.99.1 (`windows/rust-toolchain.toml`).

| Crate | Kind | Depends on | Hides |
|---|---|---|---|
| `sorello-core` | pure | nothing | The session state machine (`reduce`), its runtime and thread, the ports and their single-use handles, the binding types, `Diagnostics`, the notice wording |
| `sorello-files` | neutral | nothing | How the app's own files are read, replaced, moved aside and removed; patience with a file another process holds; never following a link below a root |
| `sorello-text` | pure | `unicode-*` | Numbers, spoken delimiters, macros, "press enter", the prompt tag, fitting text to the cursor, and Swift's string semantics |
| `sorello-dictionary` | neutral | `sorello-files`, `unicode-properties`, `serde`, `serde_json` | Entries and validation, the tokenizer, the bias graph and its decision rule, casing, app scopes, editing, `dictionary.json` and its store |
| `sorello-design` | pure | nothing | Palette, level meter, wave and shimmer, pill geometry, the pill's motion (`PillMotion`), the mark |
| `sorello-chunk` | pure | `unicode-*` | Silence compaction, 15 s chunks with 2 s overlap, words from tokens, joining at seams |
| `sorello-kernels` | arithmetic | nothing | The engine's arithmetic as exact IEEE sequences, in a scalar tier and a NEON tier that give the same bits |
| `sorello-model` | neutral | `sorello-files`, `serde`, `serde_json`, `sha2` | The pin, the store and its marker, the download and its rules, opening and verifying the export, the tensor file |
| `sorello-engine` | neutral | `sorello-kernels`, `sorello-chunk`, `sorello-dictionary`, `sorello-model`, `serde_json` | Kea-B 0.1's front end, encoder and decoder; the model thread and its streams |
| `sorello-persistence` | neutral | `sorello-core`, `sorello-files`, `sorello-text`, `serde`, `serde_json` | Settings, voice macros and the Run Log, with their file formats |
| `sorello-ui` | UI | `sorello-design`, `rune`, `rune-kit-core` | The pill's drawing, every screen and control, every user-facing string but the notices |
| `sorello-win-shortcuts` | Windows adapter | `sorello-core`; `windows` | The keyboard hook, binding rules and matching, the recorder, the lost-hook watchdog |
| `sorello-win-capture` | Windows adapter | `sorello-core`; `windows`, `windows-core` | WASAPI capture, our converter and resampler to 16 kHz mono, the microphone list and its changes |
| `sorello-win-insertion` | Windows adapter | `sorello-core`; `windows` | The insertion transaction, the clipboard, the keys, reading the focused field, the app in front, the ordinary copy |
| `sorello-win-shell` | Windows adapter | `sorello-core`, `sorello-model`; `windows` | Session and power notices, integrity levels, the injected-event tag, identity and data folder, launch at login, the WinHTTP transport, free space, playback, the desktop's look, the local time's offset |
| `sorello-app` | composition | everything above but `sorello-files`, `sorello-kernels` and `sorello-chunk` directly; `rune` | Builds the objects and connects them; the app thread, its facts and effects; the platform seam and its simulation; the shell (Rune's loop, windows, overlays, tray) |
| `sorello` | executable | `sorello-app`, `sorello-win-shell` (Windows only) | `main` and the executable's resources |
| `sorello-snapshots` | developer executable | `sorello-ui`, `sorello-design`, `sorello-core`, `sorello-model`, `rune` | Renders every pill state and screen to PNG on the Mac |
| `sorello-transcribe` | developer executable | `sorello-engine`, `sorello-model`, `sorello-dictionary`, `sorello-chunk` | Transcribes WAV files with the app's engine and says how fast; reaches neither the app nor the UI |
| `sorello-sim` | developer executable | `sorello-app` (with `simulated`), `sorello-core`, `sorello-engine`, `sorello-model`, `sorello-ui`, the portable halves of the shortcuts, insertion and shell adapters, `rune` | Runs the real composition and shell on a Mac over the simulated platform |

`windows` and `windows-core` are named only under `cfg(windows)`. "Pure" means no I/O, no threads but the core's
runtime, and nothing outside `std` but the `unicode-*` crates (and `serde_json` to read test vectors in tests).
"Neutral" means it builds and is tested on every platform but may touch files or start threads.

### The layering

- **The adapters' two halves.** Each `sorello-win-*` crate is a portable half that holds every decision (which
  binding matches, what an HRESULT means, how to resample, which microphone to open, whether a login item is on)
  and is tested on the Mac, and a Win32 half (`src/win/`, `src/win32/` or `src/win32.rs`, compiled only for
  Windows) that gathers facts, hands them to the portable half and does what it decided. The Win32 half is kept
  thin because a Mac cannot run it.
- **Adapters depend on `sorello-core`, never on each other.** Each states what it needs from the system as a small
  trait of its own (`VisibilityProbe`, `SystemFacts`, `Transport`), and the composition joins them. The shell
  adapter also depends on `sorello-model`, for the `Transport` trait it implements.
- **`sorello-ui` draws values and reports actions.** It names no type of the session, the engine, the model or
  storage, holds no thread, and does no I/O (ruling U13). `sorello-app` maps state to its values.
- **The engine does not depend on `sorello-core`.** The composition adapts `Engine` and `Stream` to the session's
  speech port, so the engine and its tests know nothing of dictation state.
- **No globals.** `sorello-app` makes each object once and hands it to what needs it. The one piece of thread-local
  state is the keyboard hook's, because a low-level hook procedure has no context parameter (ruling W19).
- **`unsafe`** is allowed only in the SIMD tiers' `neon.rs` files and the adapters' Win32 halves; every block
  carries a `// SAFETY:` comment. Every other crate says `#![forbid(unsafe_code)]`.
- **Errors are explicit enums.** Library code does not panic on bad input: every parser, every file reader and
  every pure function in the pure crates is total.
- **No async runtime.** Threads and channels from `std`.
- The workspace denies warnings, clippy's default lints, missing docs and undocumented `unsafe` blocks. Every
  public item says what it guarantees.

### The rule checks

`scripts/check-rules.py` checks what the compiler cannot. It reads Rust with comments and string literals blanked,
and some rules skip `#[cfg(test)]` items. It catches the obvious mistakes; it does not prove the invariants, and
review does. `--self-test` runs cases that break each rule, and `scripts/check-rules.sh` runs those first. Each
rule, and why it exists:

| Rule | What it refuses | Why |
|---|---|---|
| `dependencies` | An outside crate not in the list below | Every dependency is chosen, not accreted |
| `windows-crate` | `windows` or `windows-core` outside a `sorello-win-*` crate's `cfg(windows)` table | Win32 stays in the adapters' Win32 halves (B3, B8) |
| `rune` | Rune named by any crate but `sorello-ui`, `sorello-app` and the developer executables | No adapter depends on the UI framework (U13, A11) |
| `pure` | A dependency of `sorello-core`, `-text`, `-design` or `-chunk` other than `unicode-*` (and `serde_json` for tests) | Pure crates are decisions only |
| `adapters` | An adapter depending on another adapter | The composition joins adapters |
| `engine-core` | `sorello-kernels` or `sorello-engine` reaching `sorello-core` | The engine knows nothing of dictation |
| `ui-knows` | `sorello-ui` depending on the session, speech, storage, the adapters or the app | U13 |
| `network-feature` | A Win32 networking feature turned on outside `sorello-win-shell` | One home for the network |
| `unsafe` | `unsafe` outside `neon.rs` files and the adapters' Win32 halves | Section 2, "The layering" |
| `forbid-unsafe` | A crate other than the kernels and the adapters without `#![forbid(unsafe_code)]` | The same |
| `network` | A network API outside `sorello-win-shell`'s `src/win32/winhttp.rs` | One file holds the network code (section 11) |
| `file-io` | File I/O in the pure crates, the UI or capture, or in the dictionary outside its store | Decisions do no I/O; capture never writes audio |
| `file-policy` | A Win32 file-sharing error code or a temporary file's name outside `sorello-files` | One home for file policy (F1) |
| `print` | Printing or logging outside the developer executables, the executable's non-Windows `main`, and the debug build's diagnostics sink under `cfg(debug_assertions)` | No content in logs (section 11; W18, A11, A20) |
| `leak` | Leaked memory where a diagnostic event is defined or built | A leaked `&'static str` could smuggle text into an event |
| `leftover` | `todo!`, `unimplemented!`, `dbg!` | Unfinished work is named, not left in code |
| `engine-math` | The C runtime's `f32` maths, or a fused multiply-add of the engine's own, in the engine; an `f64` table built without a hash test pinning it | The engine's bits do not depend on a C runtime (E4, E9, E17) |
| `avx2` | AVX2 code | SIMD that has never run is not shipped (E14) |
| `rune-hooks` | Rune's global-shortcut hook or its region input | Both install global hooks Sorello does not want (U8, U11) |
| `host` | A source naming the model's host | Addresses come from the pin alone (M1) |
| `personal-path` | A path of someone's machine in a committed file | B6 and the privacy rules |
| `fonts` | A font file in `windows/` | U9 |
| `x86-baseline` | CPU features turned on for x86-64 | E17 |
| `diagnostic-fields` | A diagnostic event field that could hold text | Events carry names and numbers only (section 11) |
| `testkit` | The core's or the model's test kit turned on outside dev-dependencies and developer executables | The app never carries fakes (A5) |
| `simulated` | `sorello-app`'s simulated platform turned on the same way | A10 |
| `release-build` | A Makefile build of the shipped executable that is not by name alone | Cargo cannot unify a test-only feature into it |
| `never-packaged` | A developer executable in the shipped executable's graph | A11 |
| `shipped-diagnostics` | Code that makes a diagnostics sink and touches files, in the shipped graph | Nothing is kept on disk (A9) |

The developer executables are listed once, at the top of the script: `sorello-snapshots`, `sorello-sim` and
`sorello-transcribe`.

### Dependencies

Each outside crate is listed in `[workspace.dependencies]`, `Cargo.lock` holds one version of it for the whole
workspace, and a crate uses it only where it needs it. Adding one needs the owner's approval.

| Crate | Used by | Why it earned its place |
|---|---|---|
| `rune`, `rune-kit-core` | `sorello-ui`, `sorello-app`, `sorello-snapshots` | The UI framework: windows, the pill's overlays, the tray, single instance, text, and off-screen rendering for snapshots. Pinned to one revision with its patches repeated (B4) |
| `windows`, `windows-core` (0.62) | the `sorello-win-*` crates, under `cfg(windows)` | Win32 bindings, the version Rune's own tree uses, so the app carries one copy (B3). `windows-core` only where `#[implement]` needs its path (B8) |
| `serde`, `serde_json` | the stores, the model, the engine (the manifest's config) and tests | Files the app reads and writes, the model's manifest and tensor header, and the shared test vectors. `serde_json` with `float_roundtrip`, so a number read is the nearest float to what was written |
| `sha2` | `sorello-model`, the engine's tests | Checking the model against its pin |
| `unicode-normalization`, `unicode-properties`, `unicode-segmentation` | `sorello-text`, `sorello-chunk`, `sorello-dictionary` | Swift's string semantics where the shared vectors pin them: canonical equivalence, general categories, grapheme clusters |

`ThirdPartyNotices.md` lists everything the executable is built from (section 12).

## 3. The session

A *dictation* is one recording and what becomes of it. Each has a `DictationId`, a number that only grows. All
dictation state lives in one value, `SessionState`, changed only by one pure function in `sorello-core`:

```rust
pub fn reduce(state: &mut SessionState, event: SessionEvent, settings: &SessionSettings) -> Vec<SessionEffect>
```

`reduce` reads no clock and calls no port. The `Runtime` owns the state on a thread of its own, the session thread
(ruling S1). It feeds events to `reduce`, performs the returned effects through ports, and turns what the ports
report into events. Nothing else changes dictation state, and nothing checks whether a report is stale: an event
that names a dictation the state no longer holds, a timer that is no longer armed, or a replay that no longer holds
the output is dropped at the top of `reduce`. Do not add flags, generation counters or staleness checks beside it;
add an event.

Two things are deliberately outside `reduce`:

- **Resources.** For each dictation the runtime holds its capture handle, its speech stream and its recording.
  Dropping them releases the microphone and cancels the stream, and every way a dictation leaves drops them.
  Decisions are the reducer's; cleanup is the runtime's.
- **Audio.** Samples pass through the session thread on their way from the capture to the stream, the recording and
  the level meter, but never through the state.

The session thread owns the state, the ports and the timers. Every port call returns without waiting on another
thread, so the session thread blocks only while it waits for its next input or timer. Adapters report back only
through the typed, single-use handle they were given (section 4). Other threads reach the session through a
`SessionHandle`, whose calls queue an input and return (ruling S2):

- `trigger(trigger, at)` queues and never waits. Every caller uses it, the UI thread included.
- `escape(at) -> bool` queues `CancelPressed` and waits at most 50 ms (`timing::ESCAPE_ANSWER`) for whether
  something was discarded; false on a timeout or after shutdown. Only the keyboard hook uses it, because Escape is
  swallowed only when the answer is yes (ruling W15).
- `remembered_text()` asks for the text Paste Again would insert and waits at most 200 ms
  (`timing::REMEMBERED_TEXT_ANSWER`); `None` when nothing is remembered, when the wait runs out, and at once after
  shutdown. Only the app thread calls it, for Copy Last Dictation (ruling A6).
- `shutdown()` (below, "Quitting").

When queued inputs and timers are both due, the inputs are handled first (ruling S9).

### State

```
SessionState
  capture:    idle | starting(dictation, then: record | stop) | recording(dictation)
  pipeline:   [dictation]  audio stopped; each is draining, transcribing or ready; oldest first
  output:     free | inserting(dictation) | replaying(ReplayId)
  engine:     preparing | ready | failed
  microphone: unknown | opened | denied
  notice:     Notice?      one short message for the pill, with its own id
  last:       the last inserted text, for Paste Again; never empty
  tap:        the double tap's arm, if any
```

At most one dictation uses the microphone, and at most three exist at once (the one recording, the pipeline and the
one being inserted). A second dictation can start while the first is still being transcribed; text is inserted in
the order it was spoken, one insertion at a time.

There is no permission state. Windows gives a desktop app no way to ask whether it may use the microphone and no
prompt of its own to show (ruling W1); when Windows' privacy settings keep Sorello from the microphone, a capture
fails to start with `AccessDenied`, and the session says where to change that (rule 10). What is known of the
microphone (`MicrophoneState`: `Unknown`, `Opened`, `Denied`, ruling A2) is state, changed only by `reduce`,
because the session learns it only from events `reduce` already handles. It is `Unknown` at launch. `Started` for
the dictation that is starting makes it `Opened`; `Failed(AccessDenied)` for it makes it `Denied`; a later start
that succeeds clears a denial. A start that fails for another reason, or that the start timer gives up on, leaves
it as it was.

### Events

- Triggers, each with the monotonic `Instant` it happened: `HoldPressed`, `HoldReleased(origin)`, `HoldAbandoned`,
  `TogglePressed`, `CancelPressed`, `PasteAgainPressed`, `PillStopClicked`, `PillCancelClicked`,
  `SystemInterrupted`. `origin` is `KeyUp` or `Interrupted` (the shortcut ended without a genuine key release).
  `HoldAbandoned` means the hold turned out to be the start of a chord. `SystemInterrupted` means the session was
  locked, switched to another user or disconnected, the user is logging off, or the PC is about to sleep.
- Capture, each with its `DictationId`: `Started`, `Failed(reason)`, `Stalled`, `Interrupted`, `Ended { audio }`.
- `Transcript(id, result)`, `Insertion(id, report)`, `Reinsertion(replay, outcome)`, `Timer(timer)`,
  `Engine(readiness)`, `ForgetLast`.

### Effects

- `Begin { id, microphone }`: open the dictation's speech stream and start its capture. The text rules in force now
  stay with the dictation.
- `StopCapture(id)`: finish, and deliver what was heard.
- `AbortCapture(id)`: stop producing audio now; what was already delivered still counts.
- `FinishStream(id)`.
- `Discard(id)`: throw the dictation away. Its capture and stream are released, its audio is dropped, and nothing
  of it is transcribed or inserted.
- `Insert(request)` and `Reinsert { replay, text, restore_clipboard }`.
- `SetTimer(timer, after)` and `CancelTimer(timer)`.
- `Record(entry)`: the Run Log.
- `Complete(id, ending)`: the dictation has left the session. Exactly once for every dictation that began.

Timers are typed: `CaptureStart(id)`, `CaptureDrain(id)`, `CaptureLimit(id)` and `Notice(id)`. A timer is armed
exactly while the phase it guards lasts, so the state says which are armed; a timer event is acted on only if that
exact timer is still armed, and a dictation that leaves a phase cancels that phase's timer.

### Timing

Every fixed time is a constant in `sorello_core::timing`, so a test names the boundary it checks.

| Constant | Value | Rule |
|---|---|---|
| `CAPTURE_START` | 3 s | How long a capture may take to start, including the previous capture's teardown (rule 1) |
| `CAPTURE_DRAIN` | 2 s | How long a stopped capture may take to deliver its last audio (rule 4) |
| `CAPTURE_LIMIT` | 15 min | The longest recording (rule 3) |
| `MINIMUM_AUDIO` | 0.15 s | Less audio is discarded without a word (rule 4) |
| `NOTHING_HEARD_AFTER` | 1 s | A recording this long that gave no text shows "nothing heard" (rule 8) |
| `TAP_HOLD` | 0.3 s | A hold released sooner is a tap (rule 5) |
| `TAP_WINDOW` | 0.4 s | How soon the double tap's second press must come (rule 5; inclusive at both ends) |
| `INFORMATION_NOTICE`, `ERROR_NOTICE` | 1.4 s, 4 s | How long a notice stays (rule 12) |
| `ESCAPE_ANSWER` | 50 ms | How long Escape waits for the session's answer |
| `REMEMBERED_TEXT_ANSWER` | 200 ms | How long Copy Last Dictation waits for the remembered text |
| `PASTE_AT_QUIT` | 5 s | After shutdown, how long the session waits for the paste under way |
| `PORT_RELEASE` | 1 s | The longest a capture or speech port's `Drop` may wait |
| `SESSION_AT_QUIT` | 8 s | How long the composition waits for the session thread to end |

Time is `std::time::Instant` everywhere. Triggers carry the time they happened; the runtime is given the time it is
with every call, keeps its timers' deadlines itself, and its loop waits on its channel until the next one. A timer
counts from the time the runtime was given when it was armed, even when a timer firing armed it. A test makes its
own instants and so has a manual clock.

### Rules

The rules keep the Mac contract's numbers. Rule 2 (asking for microphone permission) has no Windows counterpart.

1. **Start.** A Hold to Talk or Tap to Toggle press while the microphone is free starts a dictation: allocate the
   id, `Begin` with the microphone the settings name, and set `CaptureStart(id)` for 3 s, which includes any wait
   for the previous capture's teardown. The text rules and the app in front are read once, now, and stay with the
   dictation. If three dictations already exist, show the busy notice and start nothing. If the engine has
   `failed`, show the engine notice and start nothing. An engine that is still `preparing` does not block
   recording: the transcript waits behind preparation.
2. *(None on Windows: nothing asks for the microphone. See rule 10.)*
3. **Recording.** `Started` moves `starting` to `recording`, cancels the start timer and sets `CaptureLimit(id)`
   for 15 minutes. A stop that was asked for while starting is applied now.
4. **Stop.** Releasing Hold to Talk, pressing Tap to Toggle again, tapping Hold to Talk during a toggle recording
   (rule 5), clicking the pill in toggle mode, the limit timer, `SystemInterrupted`, and `Stalled`, `Interrupted`
   and `Failed` while recording all do the same thing: `StopCapture`, cancel the limit timer, set
   `CaptureDrain(id)` for 2 s, move the dictation into the pipeline as `draining`, and free the microphone. The
   microphone can be asked for again at once; the capture adapter finishes one capture's teardown before it starts
   the next.

   `Ended` is the only thing that finishes a draining dictation. It cancels the drain timer and moves the dictation
   to `transcribing` with `FinishStream`, unless less than 0.15 s of audio was captured, in which case the
   dictation is discarded and nothing shown. If the drain timer fires first it sends only `AbortCapture`: the
   capture stops producing at once, every chunk it already handed over still reaches the stream, and `Ended` then
   arrives as usual. A capture that ends by itself while recording is stopped and goes straight to its transcript.
   A capture event for a dictation that is not `starting`, `recording` or `draining` does nothing.
5. **Double tap.** What a double tap of Hold to Talk does is a setting: a hands-free dictation (the default), a
   prompt, or nothing. Unless it is nothing, a hold released within 0.3 s of its press, by the triggers' own times
   and whether it was `starting` or `recording`, is discarded and arms the tap. A Hold to Talk press within 0.4 s
   of that release uses the arm up and starts what the setting says at that moment: hands-free starts a toggle
   recording, prompt starts a hold in prompt style. The tap arms only if nothing at all was in progress when it was
   pressed, it is in plain style, and it ended with a genuine `KeyUp`. Any other trigger, and an abandoned hold,
   clears the arm. Turned to nothing, the double tap forgets its arm and the hold in progress leaves it.

   A hands-free recording is a toggle recording like one Tap to Toggle started. Releasing the press that started it
   does nothing, and whatever stops or cancels a toggle recording stops or cancels it. If that press turns out to
   be the start of a chord (`HoldAbandoned`), the recording is discarded like any abandoned hold.

   Hold to Talk stops a toggle recording, however it was started. A press that arrives while the recording is
   `starting` or `recording`, and is then released with a genuine `KeyUp` while the recording is still there, stops
   it as in rule 4, at the release. If that press is abandoned as a chord or ends `Interrupted`, nothing happens
   and the recording goes on. Such a press never arms the tap.
6. **Cancel.** Escape, or the pill's cancel button:
   - with a dictation `starting` or `recording`, discards that dictation and leaves the pipeline alone;
   - otherwise, discards every pipeline item, draining ones included. The dictation being inserted, and a replay,
     are left alone: a paste is never retracted.

   Escape is consumed only if something was discarded.
7. **Other triggers.** A toggle press during a hold recording is ignored. A hold press during a toggle recording
   starts nothing: it can only stop that recording (rule 5). `HoldAbandoned` discards the hold's dictation like a
   cancel, with no notice. A hold release with no hold in progress is ignored, so a key still down after the 15
   minute limit starts nothing until it is pressed again. `SystemInterrupted` stops a recording in either mode as
   in rule 4 and discards a dictation that is still `starting`. Nothing resumes by itself when the session comes
   back.
8. **Order.** A transcript of nothing but white space (what the Mac's `whitespacesAndNewlines` trims: Unicode
   `White_Space` and also U+200B ZERO WIDTH SPACE) removes the item; if the recording lasted a second or more, the
   "nothing heard" notice is shown. Otherwise the item is `ready`. Whenever `output` is `free` and the oldest
   pipeline item is `ready`, the reducer claims `output` and emits `Insert`. Later items wait for it, even if they
   were ready first.
9. **Insertion.** Every `Insertion(id, report)` frees `output`, removes the item, and applies rule 8 again.
   `Inserted` and `LeftOnClipboard` record the Run Log entry and, when the text is not empty, remember it for Paste
   Again; `LeftOnClipboard` also shows a notice telling the user to paste, which names the reason when the window
   changed or runs as administrator ("That window runs as administrator. Press Ctrl+V to paste."). A dictation that
   only pressed Enter leaves the remembered text as it was. `NothingToInsert` (a macro whose saved text is empty)
   does nothing more. `Failed` records the entry and shows an error notice; an Enter that could not be pressed says
   so. Once a paste has been posted for a dictation, nothing is ever posted for it again automatically.
10. **Failures.** The start timer firing in `starting`, or `Failed` in `starting`, discards the dictation and shows
    the microphone-unavailable notice; `Failed(AccessDenied)` shows instead that microphone access is off in
    Windows Settings (the UI offers a button that opens `ms-settings:privacy-microphone`, ruling W1). The next
    press tries again. A failed transcript removes its item, records the entry with its audio so it can be retried,
    and shows an error notice. An engine that fails while a dictation records does not interrupt it; its transcript
    fails in the ordinary way.
11. **Paste Again.** When the microphone is free, the pipeline is empty, `output` is `free` and there is a last
    text, the reducer claims `output` as `replaying` and emits `Reinsert`. `Reinsertion` frees it. A replay pastes
    the same text, never presses Enter, and is not recorded. If the text was left on the clipboard or could not be
    pasted, the same notice as in rule 9 says so. Clearing the Run Log makes the session forget the text
    (`ForgetLast`).
12. **Notices** expire by their own timer: 1.4 s for information ("nothing heard" is the only one), 4 s for errors.
    Starting a dictation dismisses the notice.

The wording of every notice is in `sorello-core`, as on the Mac, since only the core knows which notices exist
(ruling S8); every other user-facing string is in `sorello-ui`. Each engine failure has a line of its own and is
otherwise handled alike: a model lost to a recogniser's panic (`EngineFailure::RecogniserPanicked`, ruling E27)
says "The speech model stopped unexpectedly", since it did load, where one that could not load says so; a press, a
dictation waiting for the model and a transcript the engine could not make treat the two the same.

When a dictation leaves the session the runtime drops its capture and stream and records
`SessionDiagnostic::DictationEnded` with how it ended.

### The rules, numbered

The rules above, split into statements that can each be tested. These labels belong to the session's rules and are
cited bare in `sorello-core`, in comments and in test names (`r5g_…`, `p1_…`, `rt11_…`): `5g`, `P1`, `RT11`. The
appendix's decisions are cited as "ruling X", or by number beside a label ("9h, S4"). Three letters are used by
both (P, D and M); in `sorello-core` a bare `P1` to `P6`, `D1`, `D2` or `M1` to `M4` is always one of the labels
below. **(R)** marks what `reduce` alone decides, tested in `tests/session/`; **(RT)** and the `RT` labels mark
what the runtime decides, tested in `tests/runtime/` over the testkit's fakes and a manual clock. There is no rule
2.

**General**

- **G1** (R) A capture report, transcript or insertion report naming a dictation the state does not hold, a timer
  that is not armed, or a reinsertion for a replay that does not hold the output, changes nothing and yields
  nothing.
- **G2** (R) Dictation, notice and replay numbers only grow.
- **G3** (R) At most one capture is wanted at a time, at most three dictations exist, and the held dictations are
  in order of their ids.
- **G4** (R) Every dictation that began completes exactly once, in the step it leaves the state, and never while
  held.
- **G5** (R) A timer is armed at most once, cancelled only while armed, and never both fired and cancelled; the
  armed timers are exactly the ones the state implies.
- **G6** (R) Per dictation: at most one `StopCapture`, at most one `AbortCapture` and only after its stop, at most
  one `FinishStream`, at most one `Insert`; a blank transcript is never inserted and an empty text never replayed.

**Rule 1, start**

- **1a** (R) A Hold to Talk or Tap to Toggle press while the microphone is free begins a dictation: `Begin` with
  the next id and the microphone from the settings, then `SetTimer(CaptureStart, 3 s)`. It is starting, in the
  press's mode, plain, with the press's time.
- **1b** (R) The microphone is the one the settings name at the press.
- **1c** (R) With three dictations, a press shows the busy notice and begins nothing.
- **1d** (R) With the engine failed, a press shows that failure and begins nothing. Busy is checked first.
- **1e** (R) An engine still preparing does not stop a press.
- **1f** (R) Beginning dismisses the notice on the pill, cancelling its timer.
- **1g** (RT) The text rules in force at `Begin` stay with the dictation, whatever changes later.
- **1h** (RT) The app in front is read once, by the speech port, when the stream opens (ruling S7).

**Rule 3, recording**

- **3a** (R) `Started` while starting cancels the start timer, arms the 15-minute limit, and records.
- **3b** (R) A stop asked for while starting is applied at `Started`: the start timer is cancelled, the capture
  stopped and drained, and no limit timer armed.
- **3c** (R) `Started` while recording or draining does nothing.
- **3d** (R) `Stalled`, `Interrupted` or `Ended` while starting does nothing.

**Rule 4, stop**

- **4a** (R) Releasing a hold (key-up or interrupted), Tap to Toggle in toggle mode, the pill's Stop in toggle
  mode, `SystemInterrupted`, and `Stalled`, `Interrupted` or `Failed` while recording each stop: `StopCapture`,
  `CancelTimer(CaptureLimit)`, `SetTimer(CaptureDrain, 2 s)`; the dictation joins the pipeline as draining and the
  microphone is free.
- **4b** (R) The limit timer stops the same way without cancelling itself.
- **4c** (R) A press right after a stop begins the next dictation.
- **4d** (R) `Ended` while draining cancels the drain timer and finishes the stream; the dictation is transcribing.
- **4e** (R) With less than 0.15 s of audio it is discarded and completed instead, silently; exactly 0.15 s is
  transcribed.
- **4f** (R) The drain timer only aborts; the later `Ended` then cancels nothing.
- **4g** (R) Any other capture report while draining, and any capture report for a dictation past draining, does
  nothing.
- **4h** (R) `Ended` while recording stops it and goes straight to finishing the stream (or 4e).
- **4i** (RT) Every audio chunk the capture handed over reaches the stream and the recording before `Ended` is
  reduced.

**Rule 5, double tap**

- **5a** (R) The default is hands-free.
- **5b** (R) Unless the double tap is off, a hold released less than 0.3 s after its press (by the triggers'
  times), starting or recording, is discarded and completed instead of stopped. Exactly 0.3 s is an ordinary stop.
- **5c** (R) That tap arms the double tap at its release time only if nothing was in progress at its press, it came
  up with a genuine key-up, it is plain, and no other trigger arrived while it was held.
- **5d** (R) A Hold to Talk press with the microphone free and nothing in progress, at or after the arm and at most
  0.4 s later, uses the arm up and begins what the setting says at that moment: hands-free, a plain toggle
  recording whose starting press is down; prompt, a hold in prompt style.
- **5e** (R) Every trigger clears the arm, except the press that uses it. A press later than 0.4 s is an ordinary
  hold.
- **5f** (R) Another trigger while a first hold is down stops it arming; a quick release still discards it.
- **5g** (R) Hands-free: releasing its starting press does nothing, starting or recording; `HoldAbandoned` for that
  press before it came up discards the recording silently; after it came up, `HoldAbandoned` does nothing. It stops
  and cancels like any toggle recording.
- **5h** (R) Whatever the setting, a Hold to Talk press during a toggle recording begins nothing; its key-up
  release stops the recording (deferred to `Started` if it is starting). An interrupted release or `HoldAbandoned`
  of that press does nothing, nor does any release after it; the next genuine press and release stop it. It never
  arms.
- **5i** (R) A Hold to Talk press that belongs to no current toggle recording (one that ended another way
  meanwhile, or one that began after the press) stops nothing at its release.
- **5j** (R) Turned off, the double tap forgets its arm and takes a hold in progress out (it is released like any
  hold and never arms). A hold pressed while off stays out. A hands-free recording stays one whatever the setting
  becomes.
- **5k** (R) Off: a quick hold is an ordinary hold, and two taps begin nothing special.
- **5m** (R) A prompt dictation keeps prompt style through its insertion; the next is plain.
- **5n** (R) A quick prompt hold is discarded and never arms.

**Rule 6, cancel**

- **6a** (R) Escape or the pill's cancel button with a dictation starting or recording discards it (cancelling its
  start or limit timer) and leaves the pipeline alone.
- **6b** (R) Otherwise every pipeline item is discarded, oldest first, cancelling a draining item's armed drain
  timer.
- **6c** (R) The dictation being inserted and a replay are left alone: an insertion is never cancelled once begun.
- **6d** (R) Escape is consumed exactly when something was discarded (`escape_consumed`).

**Rule 7, other triggers**

- **7a** (R) A toggle press during a hold recording is ignored; a hold press during a toggle recording begins
  nothing.
- **7b** (R) `HoldAbandoned` discards a hold's dictation, starting or recording, silently; during a toggle
  recording not started by that press it does nothing.
- **7c** (R) A hold release with no hold in progress is ignored, so a key still down after the limit begins
  nothing.
- **7d** (R) `SystemInterrupted` discards a dictation still starting, silently, stops a recording in either mode,
  and leaves the pipeline alone. Nothing resumes by itself.
- **7e** (R) The pill's Stop during a hold recording does nothing.

**Rule 8, order**

- **8a** (R) A blank transcript (white space only, as the Mac's `whitespacesAndNewlines` counts it: Unicode
  `White_Space` and U+200B ZERO WIDTH SPACE) removes the dictation and completes it as nothing heard; with 1 s or
  more of audio it shows the "nothing heard" notice. It is not recorded.
- **8b** (R) Any other transcript makes the dictation ready, a zero width space beside other text included.
- **8c** (R) After every event, if the output is free and the oldest pipeline item is ready, it takes the output
  and `Insert` carries its transcript, style and the restore setting of that moment. Later items wait.
- **8d** (R) A ready item waits for a replay to finish.
- **8e** (R) A transcript for a draining dictation, or a second one, is dropped.

**Rule 9, insertion**

- **9a** (R) Any insertion report for the dictation being inserted frees the output, removes it, and applies 8c.
- **9b** (R) `Inserted` records the entry (heard: the transcript; text: what the rules made) and remembers the text
  for Paste Again unless it is empty.
- **9c** (R) `LeftOnClipboard(reason)` records, remembers, and shows that reason's notice, an error.
- **9d** (R) `NothingToInsert` records nothing and shows nothing.
- **9e** (R) `Failed(failure)` records and shows that failure's notice; nothing is remembered.
- **9f** (R) A transaction that ended before the rules ran records the transcript as heard and an empty text.
- **9g** (R) A report for a dictation not being inserted is dropped; no dictation is inserted twice.
- **9h** (RT) A ticket dropped without `finish` reports `Failed(Abandoned)`, which frees the output so the next
  dictation goes on, and is recorded as a dropped handle (ruling S4).

**Rule 10, failures**

- **10a** (R) The start timer firing while starting discards the dictation and shows the microphone-unavailable
  notice; the fired timer is not cancelled.
- **10b** (R) `Failed` while starting, for any reason but access, cancels the start timer, discards, and shows the
  microphone-unavailable notice.
- **10c** (R) `Failed(AccessDenied)` while starting does the same but shows that microphone access is off in
  Windows Settings. The next press tries again.
- **10d** (R) The start timer and a start failure, in either order, end the dictation once.
- **10e** (R) The engine failing during a recording does not interrupt it; its transcript fails in the ordinary
  way.
- **10f** (R) A failed transcript removes the dictation, records an entry with empty texts (the audio goes with it,
  for a retry), shows that transcription failed, and completes it with the failure.

**Rule 11, Paste Again**

- **11a** (R) With the microphone free, the pipeline empty, the output free and a remembered text, Paste Again
  takes the output as a new replay and `Reinsert`s that text with the restore setting of that moment. Otherwise
  nothing.
- **11b** (R) The reinsertion report frees the output; `LeftOnClipboard` and `Failed` show their notices; nothing
  is recorded or completed.
- **11c** (R) `ForgetLast` forgets the text, so Paste Again and Copy Last Dictation have nothing until the next
  dictation.

**Rule 12, notices**

- **12a** (R) One notice at a time; showing one cancels the previous one's timer. Information lasts 1.4 s, errors 4
  s.
- **12b** (R) A notice's timer removes it.
- **12c** (R) A replaced notice's timer cannot remove its successor.

**The pill** (`PillContent::of`)

- **P1** (R) Listening while a dictation starts or records, with its id (ruling A3), mode, style and press time;
  this outranks everything.
- **P2** (R) Otherwise an error notice; otherwise, while any dictation exists, waiting, explained as preparing the
  model when the engine is not ready.
- **P3** (R) Otherwise an information notice.
- **P4** (R) Otherwise hidden.
- **P5** (R) Every notice has a line of text, and none names a Mac key.
- **P6** (RT) The view sink is given the first view, then a view after a step only when it changed. The view is the
  pill's content, whether a text is remembered, and the microphone's state (rulings S3, A2).

**The microphone** (ruling A2; tested in `tests/session/microphone.rs`)

- **M1** (R) Nothing is known (`Unknown`) until a capture has been tried.
- **M2** (R) `Started` for the dictation that is starting makes it `Opened`.
- **M3** (R) `Failed(AccessDenied)` for it makes it `Denied`; a later start that succeeds clears the denial.
- **M4** (R) A start that fails for another reason, or that the start timer gives up on, says nothing about access:
  what was known stays. A report for a dictation the session no longer holds changes nothing (G1).

**Diagnostics**

- **D1** (R) Every diagnostic event type is `Copy + 'static`, checked when it compiles.
- **D2** (R) Events reach the sink in the order recorded; `Diagnostics::silent()` records nothing.

**The runtime**

- **RT1** A trigger's answer is `escape_consumed` of its effects; Escape's is sent before the effects are
  performed.
- **RT2** A timer fires exactly when the runtime is given a time at or past its deadline, never before, and due
  timers fire in deadline order. A timer armed while timers fire counts from the time the runtime was given, not
  from the deadline that fired, so a late pump does not always end where pumping at each deadline would; the real
  loop wakes at each deadline.
- **RT3** Every way a dictation leaves (discard, too little audio, nothing heard, failure, insertion) drops its
  capture handle and stream.
- **RT4** The level sink hears only the newest dictation that has sent audio, and rests when that dictation's
  capture ends or it is discarded; an older dictation's audio still reaches its stream.
- **RT5** A `Record` draft carries the dictation's whole recording.
- **RT6** Settings and text rules apply from the next input on; a dictation keeps the rules it began with.
- **RT7** Queued inputs are handled before due timers (ruling S9).
- **RT8** `SessionHandle::trigger` queues and returns; `escape` waits at most 50 ms, then answers false and the
  cancel still happens; after the session is gone it answers false (ruling S2).
- **RT9** Each handle dropped unreported records `HandleDropped` and ends its work: a starting feed as `Failed`, a
  recording feed as ended, a reply as a failed transcript, a ticket as `Failed(Abandoned)` (ruling S4).
- **RT10** Whatever a discarded dictation's adapters report afterwards changes nothing: no audio appended, nothing
  drawn, no state change.
- **RT11** Shutdown discards what is not being pasted and releases every capture and stream. It then waits for the
  report of the insertion under way, at most `PASTE_AT_QUIT` (5 s), and records it with its audio; everything else
  is ignored meanwhile, a replay is not waited for, a report after the bound is ignored, and handles let go of
  after shutdown are not recorded as dropped.
- **RT12** A capture's handle is dropped as soon as its capture has ended.
- **RT13** The real loop, on a thread with the real clock, handles queued triggers, answers Escape within 50 ms,
  fires a timer on time, and returns after shutdown once the paste under way has reported or its bound has passed.

### What draws the session

`PillContent::of` is a pure function of `SessionState`: `Listening` (the dictation's id, its mode, its style, and
the press's `Instant`, from which the pill counts) while starting or recording; otherwise an error notice;
otherwise `Waiting` while any dictation remains, explained as preparing the model when the engine is not ready;
otherwise an information notice; otherwise `Hidden`.

Everything that draws the session, the pill and the tray menu, is given one `SessionView` through one sink,
`ViewSink::show(&SessionView)` (ruling S3): the pill's content, whether there is a remembered text for Paste Again,
and what is known of the microphone. The runtime gives it first, and then whenever it changes. A later screen that
needs more gets a field there, not a sink of its own. The listening content names its dictation (ruling A3), so
nothing that draws the pill numbers dictations itself; the pill's Stop and Cancel name none (ruling U16) and act on
whatever is listening when they arrive.

The remembered text itself never travels in the view or in a diagnostic; the app thread reads it with
`SessionHandle::remembered_text` when the user asks to copy it. The voice's level does not come through the view
either: the runtime hands each captured chunk of the newest dictation to the `LevelSink`, and once a newer
dictation has sent audio it ignores older ones, so a draining dictation's last chunks never disturb the wave.

### Shortcut bindings

`sorello_core::bindings` holds what the user presses for each action, as plain values the session never reads
(rulings S6, W14): a physical key (`KeyCode`, its Set 1 scan code with the `0xE0` extended prefix, so a binding
stays on the same key when the layout changes), the eight modifier keys with left and right told apart, a binding
that is a key with modifiers or modifiers alone (never none), and the bindings of the three actions. A new
installation binds Hold to Talk to Left Ctrl and Left Windows held together and leaves Tap to Toggle and Paste
Again unset (ruling W13). Persistence stores them; they live in the core because persistence may not depend on an
adapter.

They are unvalidated values: anything can be built, including bindings no one may use. Whether a binding is
allowed, and matching, belong to the shortcut adapter's portable half (section 7), which refuses a whole set that
fails, so nothing invalid is ever matched. The one rule in the core is `KeyCode::is_valid`: a non-zero make code
with no prefix or the `0xE0` prefix. `KeyCode::is_extended` is exactly the `0xE0` prefix.

### Quitting

`SessionHandle::shutdown` discards every dictation not being inserted (rule 6, twice), releases every capture and
stream, and stops drawing. A paste already under way is never retracted: its transaction finishes on the inserter's
thread, and the session keeps listening for that one report for at most `PASTE_AT_QUIT` (5 s, which covers the
insertion adapter's worst path to its outcome, about 4.6 s), so that its Run Log entry is recorded with its audio.
Then `Runtime::run` returns and the ports are dropped on the session thread as it ends. Nothing else is handled
after shutdown: triggers begin nothing, Escape is answered false at once, a late transcript is not inserted,
nothing is drawn, and a handle let go of afterwards is not recorded as an adapter's mistake. A Paste Again under
way is not waited for, since it is never recorded.

No port's `Drop` may wait without a bound. The runtime drops the ports in field order as `run` ends: capture and
speech may wait at most `PORT_RELEASE` (1 s) each, to release a device or let a worker thread go, and leave a
thread behind rather than wait longer; the inserter, the Run Log, the level sink and the view sink do not wait.
`SESSION_AT_QUIT` covers 5 + 1 + 1 s with a second to spare. A capture handle's or a stream's `Drop` never waits at
all, since the runtime performs those while the session runs. The order the whole app quits in, and what an
overrunning inserter loses, are in section 10, "Quitting".

### Diagnostics

`Diagnostics` is the only way Sorello records what happened. An event is a value of a type that is `Copy` and
`'static`, so it cannot own a `String` or a `Vec` or borrow runtime text: a transcript, clipboard text, a window
title or a path cannot get into one by accident. The type alone does not stop it on purpose (a fixed-size array or
a leaked `&'static str` is `Copy` and `'static` too), so an event type's fields are enums, ids and numbers, and the
`diagnostic-fields` and `leak` rule checks and review keep them so. `Diagnostics` is a handle passed to whatever
records; the composition decides where events go (section 11), and nothing keeps them on disk.

### Testing against the session

`sorello-core`'s `testkit` feature adds the `testkit` module: the fake ports, a manual clock (`Timeline`) and a
`Rig` that builds a runtime over them. A crate enables the feature only in `[dev-dependencies]`, so the app never
carries it (the `testkit` rule check). An adapter's own tests use the core's real handles, not a trait of their own
that mirrors them. The testkit hands them out, each with a probe that reports what the session would have heard, in
order: `capture_feed()` (a `StartingFeed` and its `FeedProbe`), `dictation_ticket(...)` and `replay_ticket(...)`
(an `InsertionTicket` and its `TicketProbe`). A handle dropped without its report shows as `Dropped`, followed by
the fallback the session would apply.

## 4. Ports

Defined in `sorello-core`. Each is small enough to fake in a test, and each reports back through a handle it was
given for one dictation, transaction or replay, which can report nothing else.

| Port | Implemented by | Purpose |
|---|---|---|
| `AudioCapture`, `CaptureHandle` | `sorello-win-capture` | Start a capture on the default or a chosen microphone; deliver 16 kHz mono `f32` chunks in order and without dropping; stop; abort by dropping |
| `Speech`, `SpeechStream` | the composition, over `sorello-engine` | Open a stream (reading the app in front for per-app words), append samples, finish with text, cancel by dropping |
| `Inserter` | `sorello-win-insertion` | Run one insertion transaction: find the destination, read the text around the cursor, ask the ticket to compose, paste; report the outcome |
| `TextRules` | the composition, over `sorello-text` | An immutable snapshot of the user's text rules: transcript, style and insertion context in; text and Enter out |
| `RunLog` | `sorello-persistence` | Save a Run Log entry and its samples, dated when saved |
| `LevelSink` | the composition, over the pill's `LevelFeed` | Hear the newest dictation's chunks, to show the voice |
| `ViewSink` | the composition, mapping to `sorello-ui`'s values on the app thread | Show the session: the pill, and Paste Again's state in the tray menu |

Every call into a port returns without waiting for another thread. Each handle is owned by one thread at a time:
the feeds and the ticket are `Send` but not `Sync`, so a feed's chunks arrive in the order its one thread sends
them. The handles:

- **`StartingFeed` and `RecordingFeed`** (capture). `StartingFeed::started` turns into a `RecordingFeed`; `failed`
  ends it, with `AccessDenied` (the microphone privacy setting), `DeviceUnavailable` or `Failed` (ruling S5). Only
  a `RecordingFeed` can deliver audio, report `stalled`, `interrupted` (the device went away, whatever took it) or
  `failed`, and `end`, which consumes it, after its last chunk.
- **`TranscriptReply`** (speech). `send` consumes it, so a stream reports once.
- **`InsertionTicket`** (insertion). `compose` runs the dictation's text rules, the ones read when it started, with
  the destination the inserter found, or returns a replay's text verbatim without Enter; a second call returns the
  first answer. `finish` consumes it. The session never cancels an insertion once it has begun, so the ticket has
  no cancellation (ruling W12).

An adapter reports through each handle explicitly. A handle dropped without its report still ends its work, so
nothing waits forever: a starting feed as `Failed`, a recording feed as ended, a reply as a failed transcript, a
ticket as `Failed(Abandoned)`. Each such drop is also recorded as `SessionDiagnostic::HandleDropped` (ruling S4),
because it is the adapter's mistake and should not hide behind an ordinary failure.

How the runtime uses them:

- **Capture.** `start` returns at once with the handle that owns the capture; the adapter opens the device on its
  own thread. It needs no timer of its own: the session's start timer gives up after 3 s and drops the handle, and
  the adapter then reports `failed(Failed)` as soon as an open in progress returns. The runtime drops the handle as
  soon as the capture has ended, and on abort and discard. Dropping the handle aborts: the capture stops producing,
  anything not yet delivered is dropped, the feed ends, and the device is released as soon as an open in progress
  returns. Starts and teardowns run one at a time, in the order asked. Audio stays in memory. A microphone is named
  by an opaque string the capture adapter gave out (`MicrophoneId`).
- **Speech.** A stream is its own object, so `append` never waits for the model. `finish` is called once; dropping
  the stream wins over it. Dropping a stream answers its reply with `Cancelled` if it is not answered yet, and
  returns without waiting for the model's thread. Preparing the model is the composition's, not the session's
  (ruling S7): it calls the engine at launch, on Retry and after a download, and forwards readiness to the session.
  The app in front is read by the composition's speech adapter when a dictation's stream opens; the session never
  holds an app.
- **Text.** The rules are a snapshot taken when the dictation starts, so editing a macro while a dictation waits
  changes nothing for it. Insertion context is read only when the dictation reaches the head of the pipeline, after
  the text before it has landed.
- **Insertion.** The adapter runs one transaction at a time on its own thread (ruling W12). It waits for the
  shortcut's modifiers, finds the destination, reads the context, and only then calls `compose`, telling it where
  the text is going: to the cursor (with the context, which may be empty) or only to the clipboard (with the
  reason). So the text rules run once, when the destination is known. It reads from the ticket whether the
  clipboard is to be restored, and calls `finish` when the outcome of posting is known; Enter and the clipboard's
  restore finish afterwards on its own account, before the next transaction. v0 has no correction watch, so a
  destination carries no field token.

## 5. The speech engine

Sorello for Windows recognises speech with Kea-B 0.1, a 1-bit-weight FastConformer encoder with a TDT decoder, on
the CPU. The arithmetic is defined, operation by operation, in three specifications in `docs/engine/`:
`part-1-model-and-front-end.md`, `part-2-encoder.md` and `part-3-decoder.md`, cited in the code as "part 2, 5.1".
Each kernel and stage is a fixed sequence of correctly rounded IEEE-754 operations, so its result is one exact
value. The specifications describe what an earlier CPU engine for the same model (LocalFlow's Linux engine, called
the reference engine here) computes; that engine's outputs at recorded points are the golden data the tests compare
against (section 13).

The engine computes what the reference engine computes for Kea-B 0.1 at its activation precisions, bit for bit
(ruling E1), with one stated exception (ruling E25, below). Where the reference engine and the Mac's Swift engine
assemble text differently, the Swift engine's rules win, so the same dictation gives the same text in both of
Sorello's apps (ruling E3); the shared chunking vectors pin them.

### The model and its pin (`sorello-model`)

`sorello-model` knows the model as files and bytes: which model the app wants (the pin), where it is kept (the
store), how it gets there (the download), and the proof that what is on disk is what was pinned (opening the
export). What the tensors mean, and checking the manifest's configuration against the architecture, are the
engine's (ruling F6).

**The pin** is `windows/Models/model.lock.json`, compiled into the crate (`Pin::bundled()`). It pins
`audeolabs/kea-b-0.1` on Hugging Face at revision `599307ecead5df505a148934484e478197b8f9ac` and the five files
under `compat/` as they are, each with its size and SHA-256 (ruling M1):

| File | Bytes |
|---|---|
| `manifest.json` | 126,880 |
| `export.safetensors` | 105,299,804 |
| `tokenizer/tokenizer.model` | 251,396 |
| `tokenizer/tokenizer.vocab` | 10,393 |
| `tokenizer/vocab.txt` | 5,066 |

The format is `parakeet-binary-v1`. There is no conversion and no second copy hosted anywhere. It is the export
Sorello's Core ML bundle for the Mac was made from (`export_sha256` in the repository's `Models/model.lock.json`).
The crate refuses any other format (ruling M3); the repository's newer `keab-8bit-v1` layout and Kea-T are not in
v0, and the knowledge of tensor names and encodings is kept in one module of the engine (`weights`) so another
layout can be added without touching the rest.

`Pin::parse` refuses the whole pin on the first failure: every field required and no other allowed; `format`
exactly `parakeet-binary-v1`; `source` plain HTTPS with a host, an optional numeric port and no user, password,
query or fragment; each file listed once with a size above zero and 64 lowercase hex digits, including
`manifest.json`, `export.safetensors` and `tokenizer/tokenizer.vocab`; each path of ASCII letters, digits, `.`, `-`
and `_` in `/`-separated segments, none empty, `.`, `..`, starting with `.sorello`, ending with `.`, or a device
name Windows keeps (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9`); two paths that differ only in case
are the same file. The address of a file is `source + "/" + path`; no source file names a host. Derived, not
stored: `size()` is the sum of the files (105,693,539 bytes), the download's size wherever the UI shows it (ruling
U15); `identity()` is the SHA-256 of `manifest.json`.

**Opening an export** (`Export::open(directory, pin)`, part 1, 1.3) refuses the whole export on the first failure,
in this order: the directory resolved to its canonical path (`Missing`); `manifest.json` with the pin's size and
hash (`Damaged`), a JSON object whose `format` is `parakeet-binary-v1` and whose `files` map paths passing the
portable rule (no segment empty, `.` or `..`, none containing `\`, `:` or NUL; ruling E12) to hashes that are
exactly the pin's other files; `export.safetensors` and `tokenizer/tokenizer.vocab` read whole and hashed (the
bytes hashed are the bytes later parsed), every other pinned file hashed a block at a time, each read at most one
byte past its pinned size and each required to resolve inside the canonical directory (`PathOutsideExport`); the
tensor file parsed; the manifest's `config` kept exactly as parsed for the engine; the vocabulary (UTF-8, one piece
and score per line, scores strictly falling from id 2, exactly 1024 pieces, `<unk>` first). Hashes are checked
before anything is parsed, so damage is never reported as a format error. Reading is patient (`Patience::long`,
section 8): a file another process holds is waited for about 5 s before it is `Unreadable`, so a moment's hold
never looks like damage. Holding an `Export` is the proof; nothing about it is checked again.

**The tensor file** (`TensorFile::parse`, part 1, 2.1) refuses: under 8 bytes; a header length that overflows or
runs past the end; a header that is not UTF-8 JSON (a number out of range, a lone surrogate escape and nesting
deeper than 128 levels are not JSON here); a duplicate key in any object at any level (ruling E5); a header that is
not an object; a `__metadata__` that is not an object; an entry without a known dtype, a shape and exactly two
offsets; a range out of bounds, of the wrong size (computed with overflow checks), or overlapping another. Values
decode little-endian, never by casting, because offsets are only 4-aligned; binary16 comes out as raw bits, since
widening is the kernels' (ruling E9).

Opening the pinned model on an Apple M-series Mac (release build) takes about 0.2 s, every file hashed and the
header parsed; the 105 MB tensor file is held once. The store, the download and their rules are in section 8, "The
model's store".

### The kernels and their tiers (`sorello-kernels`)

Every kernel is defined by the specifications as a fixed sequence of operations. The scalar code follows that
sequence literally; it is the reference, and it is also what x86-64 runs in v0.

- A `Tier` is a value every tiered kernel takes. `Tier::SCALAR` exists everywhere; `Tier::available()` lists the
  tiers this CPU runs, scalar first; `Tier::best()` is the last; `Tier::named("scalar" | "neon")` finds one. A
  `Tier` can be had only for an instruction set the CPU runs.
- **v0's tiers are scalar and NEON** (ruling E14). NEON needs AArch64 with the dot-product extension
  (`FEAT_DotProd`, detected at run time); a CPU without it runs scalar. There is no AVX2 code: it cannot be
  executed where v0 was built, and SIMD that has never run is not shipped. x86-64 runs scalar. A tier is added
  inside this crate only (a variant, one detection line, an `avx2.rs` beside each `neon.rs`, an arm in each
  dispatch); callers and tests change nothing, and the cross-tier tests pick it up from `Tier::available()`.
- **Every tier gives exactly the scalar tier's bits, for every input**, infinities, signed zeros and subnormals
  included. One exception (ruling E22): where a result is NaN it is NaN on every tier, but its sign and payload are
  not promised, because Rust leaves them unspecified and ARM and x86 choose differently when two NaNs meet; nothing
  reads one. No test pins the order of a commutative operation's operands. A vector lane always holds a different
  output (or one of a fixed reduction's stripes), never a part of one chain, and no tier reassociates, contracts or
  flushes to zero.
- **No C runtime in the bits.** `math::fma` and `math::rne` are the only ways a kernel computes a fused
  multiply-add or rounds to an integer: the instruction where the target has it (AArch64; x86-64 only when built
  with `fma` and `sse4.1`, which v0 is not) and exact software (`fma_portable`, `rne_portable`) elsewhere, because
  on baseline x86-64 Rust's `f32::mul_add` and `f32::round_ties_even` call the C runtime. No kernel calls `exp`,
  `ln`, `sin` or any other library function. The engine carries its own `logf` (glibc's, unfused `f64` evaluation;
  ruling E4) and one implementation of each transcendental function (`exp`, `sigmoid`, `tanh`, `silu`), used by
  encoder and decoder alike, so where parts 2 and 3 both define one it is the same function bit for bit (ruling
  E9).
- `unsafe` is allowed only in the `neon.rs` files, each starting `#![allow(unsafe_code)]` in a crate that is
  `#![deny(unsafe_code)]`, with a `SAFETY` comment on every block.
- Sizes are checked; a mismatch is a `ShapeError`, never a panic. A dense product over no inputs (`K = 0`) is `+0 +
  bias`, so a bias of `-0` gives `+0` (ruling E23; the engine never has `K = 0`). A 1-bit matrix is at most
  `binary::MAX_COLS` = 132,104 inputs wide, the widest at which its integer dot products convert to `f32` exactly;
  `BinaryMatrix::new` refuses a wider one (ruling E24); the model's widest is 4,096.
- The decoder's six matrices are packed once at load (`dense::PackedMatrix`), in strips of columns, and on AArch64
  held in binary16 where every value is exactly a binary16 value, widened exactly before each multiply-add (ruling
  E29; part 3, 2.3 allows it). The layout is the kernel's own business and moves no bit; it halves the six
  matrices' memory on AArch64 (26.6 MB to 13.4 MB) and is what makes the decoder fast.
- Work is divided among threads only by `Split` (rows of an output), and every kernel computes each output element
  within one call, so results never depend on how the work was divided.

Each kernel's documentation names the specification section it follows.

### The engine (`sorello-engine`)

The engine depends on `sorello-kernels`, `sorello-chunk`, `sorello-dictionary`, `sorello-model` and `serde_json`;
not on `sorello-core`. It does no I/O: the model arrives through `ExportSource`, which `sorello_model::Export`
implements (ruling A1). Two layers, each usable on its own:

**`Model`, the arithmetic.** `Model::load(&dyn ExportSource, ModelOptions)` checks the export's configuration
against the architecture (part 1, 1.4), the vocabulary (part 1, 3.1, and against the configuration's
`/joint/vocabulary`), and every tensor's name, dtype and shape (part 1, 2.3 and 2.4; part 3, 2.1, the blank
embedding row all zero), then builds the load-time values: weights widened to `f32` and laid out for the kernels,
batch norm folded in `f64`, the decoder's `table0` and `b1`, the DFT basis and the position table. It keeps nothing
borrowed from the export, so the export can be dropped once the model is built. Any failure is a `LoadError` naming
the rule (a JSON pointer, a tensor name), never content. A loaded model is immutable. Its stages:

| Method | From | To |
|---|---|---|
| `features` | 160 to 240,000 finite samples | `floor(n / 160)` frames of 128 log-mel values, all finite (part 1, 4) |
| `encode` | at most 1,504 feature frames | `ceil(F / 8)` frames of 1,024, all finite (part 2) |
| `decode` | encoder output, an optional bias graph | the non-blank tokens with their encoder frames (part 3) |
| `recognise` | one chunk | its words, each starting at `start + frame * 1280` (part 1, 6) |

`recognise` applies part 1, 6.1 in order: a non-finite sample fails; all-zero samples (or none) give no words
without running the model; fewer than 480 samples are padded with zeros to 480; more than `MAX_CHUNK_SAMPLES`
(240,000, 15 s; ruling E5) fails. A chunk is recognised at its own length and never padded to 15 s; 15 s is the
Core ML engine's limit, not the model's (ruling E2). Words come from `sorello_chunk::words`, so the rule has one
home; the engine never applies the reference engine's punctuation tidy (ruling E3).

**The one departure from the reference engine** (ruling E25): audio whose features are not all finite (samples near
1e19, which no capture produces) is refused with `NonFiniteAudio`, the error a non-finite sample gets, before the
encoder runs. The reference engine let the subsampling's `RELU` turn such features into zeros and answered with
words. Wherever the features are finite the engine is bit-identical to it.

**Cancellation is cooperative and prompt** (ruling E7). A `Cancel` flag is read before each chunk, before the
subsampling, after each of the 24 conformer layers, and before every decoder decision; a recognition that sees it
fails with `RecogniseError::Cancelled`, its own error, and returns nothing it computed, tokens already decoded for
that chunk included (ruling E11). Where it is read changes no value.

A `Probe` is shown every intermediate value the specifications' golden-data lists name, in order, as it is
computed; `NoProbe` is what dictation uses.

**`Engine`, what dictation uses.** `Engine::start(load, readiness, recogniser_panicked)` starts one model thread
and returns. Loading and every recognition run on that thread, one at a time. Every `Engine` clone and every
`Stream` talks to it over one channel; nothing a caller does waits for model work. The thread ends by itself when
the last handle is gone.

- `prepare()` asks for an attempt: concurrent calls share one; after a failure a call starts another; when ready it
  does nothing. An attempt calls `load`, which finds the model afresh (so a model that arrives later becomes ready
  without a relaunch). `readiness` is told `Preparing` when an attempt starts, then `Ready` or `Failed`, never the
  same value twice in a row. After an attempt that found no model, the next goes straight to its outcome without
  announcing `Preparing` (ruling E18).
- A stream that needs the model when no attempt was ever made starts the first one; a stream never starts one after
  a failure, and one opened after a failure is answered `Unavailable` at once.
- `open(snapshot, reply)` makes a `Stream` for one dictation with the dictionary snapshot of the app in front (or
  of no app, for a Run Log retry). `append(samples)` copies the samples to the thread; `finish()` ends the audio.
  The thread owns the stream's `sorello_chunk::Transcription`, recognises each chunk as it completes, biased by the
  snapshot's graph, then restores the dictionary's casing on the finished text.
- `reply` is called exactly once, on the model thread: with the text after `finish`; `Unavailable(failure)` as soon
  as the attempt the stream waits for fails or the model is lost; `Failed(failure)` if a chunk failed; `Cancelled`
  if the stream is dropped first. Dropping a stream cancels it: a recognition running for it stops at its next
  check, and no further chunk of it is recognised.

**Turns between streams** (rulings E20, E26). A dictation never waits behind more than one chunk of another
stream's work. Streams with work take turns one at a time, round robin. A turn gives the stream's waiting audio to
its transcription at most 1 s at a time and stops as soon as one chunk has been recognised or the audio has run
out. Once `finish` has been called and no audio waits, a turn ends the transcription (`Transcription::end`, which
recognises nothing) or takes one step of it (`Finishing::step`, which recognises exactly one chunk); every turn
recognises at most one chunk, a finishing turn included. Before each turn the thread reads every message already
sent, so a stream that becomes ready while a chunk is being recognised goes ahead of the rest of that chunk's
stream. Hence a silent 15-minute Run Log retry holds a live dictation up for at most the chunk running, and within
a stream the text is exactly what the stream would give alone, however its turns fell.

**A recogniser that panics does not kill the engine** (ruling E21). The panic is caught where the recogniser is
called. The stream being recognised is answered `Failed(RecogniserPanicked)` at once; the model is dropped, since
its state can no longer be trusted; `recogniser_panicked` is called with no argument, so the diagnostic carries no
content; readiness becomes `Failed(RecogniserPanicked)`, a value of its own rather than a failed load, since the
model did load (ruling E27; the core's `EngineFailure::RecogniserPanicked`, which the app shows with Retry); every
other open stream is answered `Unavailable(RecogniserPanicked)`, as for a failed preparation; and the next
`prepare()` loads the model afresh. This relies on panics unwinding (no `panic = "abort"` profile). A panic in
`load`, `readiness`, `recogniser_panicked` or a reply is the caller's bug and is not
caught: the thread ends, and the replies it held are dropped uncalled (the session records each, ruling S4).

**Threads within a recognition.** A step's output rows are divided among `ModelOptions::threads` threads in
contiguous parts by part 1, 6.5's rule, taken from a shared queue, each computed whole by one kernel call; the bits
are the same for any count. The threads are scoped to each step (`std::thread::scope`), so there is no `unsafe` and
nothing is held between steps (ruling E30): about 826 splits and 4,100 thread starts per 15 s chunk at 6 threads,
which cost 30 to 45 ms of a 270 ms chunk on an Apple M-series Mac and probably more on Windows, where a thread
costs more to start (an estimate; not measured). A persistent pool is the first item of the speed work after v0.
The decoder runs on one thread. `threads` bounds a recognition only: loading the model may use every core, because
the decoder's `table0` is built on `available_parallelism` threads (ruling E28).

Errors: `RecogniseError::{Cancelled, Failed(Failure)}`; `Failure::{NonFiniteAudio, AudioTooShort, AudioTooLong,
NonFiniteActivation, NonFiniteEncoderOutput, Words, Internal, RecogniserPanicked}`; `LoadError::{Config,
Vocabulary, Tensor}`; `PrepareFailure::{ModelMissing, ModelCorrupt, LoadFailed, RecogniserPanicked}` (the last
only the engine gives, after a panic); `TranscribeError::{Unavailable,
Cancelled, Failed}`. The last two map one to one onto the core's `EngineFailure` and `SpeechFailure`. No error and
no `Debug` carries audio, text, features or a path.

### The precision

`ModelOptions { tier, precision, threads }` are three independent values, each the caller's choice. `tier` and
`threads` change no result. `precision` chooses how activations are rounded for the 1-bit projections, and has two
values (ruling E13): `I8x1` (one 8-bit component, the rounding Kea-B 0.1 was trained with) and `I8x2` (a second,
residual component; the reference engine's default). The engine implements both from the specification and proves
both against the reference engine; on all 14 golden clips they give the same tokens and text. The app uses `I8x1`:
it is the trained rounding and half the integer work. The choice is provisional; the owner may choose. No other
precision exists.

The app's options are the engine's recommendation, `ModelOptions::recommended()` (ruling A27): the best tier
this CPU runs, `I8x1`, and one thread per core up to eight, as the standard library counts them (one when it cannot
say). It is in the engine rather than the app so that `sorello-transcribe`, the developer tool that runs first on
Windows, computes as the app does without depending on the app, its interface or Rune.

### Chunking (`sorello-chunk`)

A pure crate: no model, no threads, no I/O, no clock. It decides which samples the engine recognises and in what
pieces, and joins what the engine heard into one text. The shared vectors in `Tests/Vectors/chunking-vectors.json`
pin every rule, on the Mac and here. Audio is 16 kHz mono `f32`; every position is a sample index into the *model
input*, the recording with its long silences compacted.

- **Silence compaction** (`SilenceCompactor`) shortens silence so pauses cost no encoder time. Speech is decided
  per 10 ms frame by its level in dB against a noise floor that follows the room (onset 10 dB over the floor,
  release 6 dB, the floor within -70 to -40 dB and rising 3 dB/s outside speech). Leading silence keeps its last
  0.3 s, trailing silence its first 0.3 s, and a pause longer than 0.8 s becomes exactly 0.8 s. A frame holding a
  non-finite sample is speech, so the engine rejects it. A recording with no speech at all is held whole and passed
  on unchanged when it ends. The output is the input's own runs, spliced without resampling, gain or fades, and
  depends only on the samples, never on how they were split across appends. The level calls `f64::log10`, the one
  value the crate does not compute itself; on Windows that is the C runtime's, which a different rounding can
  change only for a frame within a few ulps of a threshold (ruling U7; `VERIFICATION.md` says how it is checked
  there).
- **Chunks** (`ChunkLayout`, `Chunker`): windows of exactly 240,000 samples (15 s) starting 208,000 apart, so
  consecutive chunks share 32,000 (2 s). Only the last may be shorter, and it exists only if it holds audio no
  earlier window covered.
- **Words from tokens** (`words`): each token's vocabulary piece with `▁` made a space (as the Mac's string
  replacement does, grapheme clusters and all), split at white space; a word starts at the sample where its first
  token was emitted, `chunk.start() + frame * 1280`.
- **Joining** (`TranscriptAssembler`): where two chunks overlap, the seam is placed on a word both heard near the
  middle of the shared audio. Candidates are paired by a folded key within 6,400 samples (5 encoder frames) of each
  other; the pairs are the longest common subsequence; the anchor is the pair nearest the overlap's middle; the
  seam word takes its start and letters from the earlier chunk and what follows its last letter from the later one.
  With no pair, the overlap is cut at its middle.
- **The transcription** (`Transcription`) composes them for one recording. `append` compacts and chunks the samples
  and calls the caller's recognise function once for each chunk they complete, before it returns. `end` ends the
  audio and recognises nothing; it gives `Step::More(Finishing)` with the next chunk already cut, or `Step::Done`
  with the text. `Finishing::step` calls recognise exactly once (ruling E26). `finish` is `end` then `step` until
  done, the loop over the steps, not a second implementation. Every chunk is recognised exactly once, in order; a
  recognise error drops the transcription and is returned, so a half-joined text cannot be used by accident. Each
  takes its value by value, so appending after the end or stepping after a failure cannot be written.

The Mac's progress reporting (settled and provisional text), bounding leading silence and `heardSpeech` are not in
v0. No type that holds audio prints it through `Debug` (ruling P1).

### What "bit for bit" means, and against what

The engine's tests compare every stage with the reference engine's recorded outputs with no tolerance: the front
end's five stages, the subsampling's five, the position table (and its SHA-256), every layer-0 sub-step and every
recorded layer at `I8x2`, every clip's encoder output at both precisions, the decoder alone and on every clip's
encoder output, the biased decode, every chunk's words and every clip's text. Every value of the decoder's `table0`
is checked against an exact integer sum. The tiers (scalar and NEON) and the thread counts 1, 3 and 6 give
identical results. "Identical" means equal bits for every value that is not a NaN (ruling E22).

The golden data comes from Kea-B 0.1 only (ruling M4: `rajb3/kea-b` is Kea-B 0.0, an older model in the same
format, and nothing numerical comes from it). It was recorded from the reference engine at its AVX2 tier, built
with rustc 1.98.1, on 14 synthetic clips made with `say` from invented text; that engine's three tiers and its
thread counts give byte-identical output, so the scalar reference has one target (ruling E15). The decoder
specification's worked values, computed from the document alone, equal the reference engine's recorded values bit
for bit (ruling E16). `docs/engine/README.md` describes the golden data's layout; tests find it through
`SORELLO_GOLDEN_DIR` and the model through `SORELLO_MODEL_DIR` (section 13).

What has not been proved: the x86-64 build's arithmetic has run nowhere. It shares the scalar code paths the Mac
runs, with software `fma` and `rne` in place of instructions; the kernels' `math` tests hold those to the hardware
on millions of inputs on the Mac, and `VERIFICATION.md` lists the runs on x86-64 that would prove the rest.

### Memory and speed

Memory, computed from the sizes rather than measured as a process: the 105 MB export is held while the model loads
and dropped once it is built; the loaded model holds its 1-bit codes (about 75 MB), the decoder's packed matrices
(13.4 MB on AArch64, 26.6 MB elsewhere), `table0` (10.5 MB) and smaller tables.

Speed was measured on an Apple M-series Mac with 6 performance cores, in release builds, while other builds ran
(load averages 17 to 79), so every figure is an upper bound for that Mac. Nothing has been timed on Windows, and
the scalar tier on the Mac is not x86-64's speed: there `fma` and `rne` are instructions, on baseline x86-64 they
are software. Real-time factor is the time to recognise every window of a clip divided by its duration, for a 51 s
clip of four windows, 6 threads, after the decoder's matrices were packed (ruling E29):

| Tier, precision | 15 s window | its decoder | the whole 51 s clip | real-time factor |
|---|---|---|---|---|
| NEON, `I8x1` | 276 ms | 23 ms | 1.09 s | 0.021 |
| NEON, `I8x2` | 434 ms | 24 ms | 1.71 s | 0.034 |
| scalar, `I8x1` | 818 ms | 97 ms | 2.65 s | 0.052 |
| scalar, `I8x2` | 1,195 ms | 80 ms | 4.62 s | 0.091 |

The 1-bit projections are about two thirds of the time, attention about an eighth, the decoder about a twelfth. On
x86-64 at the baseline instruction set the real-time factor is estimated at 0.25 to 0.8 (ruling E17), unmeasured.
Compiling for AVX2 and FMA, or adding an AVX2 tier, is the first x86-64 speed step once an x86-64 machine can run
the tests. Speed is never measured under a tool that lowers a process's priority: a figure taken that way is void
(ruling E31). `sorello-engine/examples/decoder_speed.rs` and `sorello-transcribe --stages` take these figures.

## 6. Text rules and the dictionary

### The text rules (`sorello-text`)

The Rust home of the Mac's `TextRules` (the Mac contract, section 1, "Rules, not a language model"): small
deterministic rules and no language model. Dictated instructions are always text: nothing here acts on what was
said except a trailing "press enter" and a macro's exact command. The shared vectors
`Tests/Vectors/number-vectors.json` and `dictation-vectors.json` hold this crate and the Mac's to the same
behaviour; the tests run every case of both from where they are. The Labs experiment that writes scientific units
as symbols is not in v0, so the rules run as the Mac's do with that switch off.

```rust
let rules = TextRules::new(&options, &macros);           // when a dictation starts; immutable from then on
let out = rules.process(transcript, style, context);    // once the inserter knows where the text goes
```

- `TextRules` is a value: building it copies what it needs, so editing a macro or a setting while a dictation waits
  changes nothing for that dictation. It is `Send + Sync + Clone`, and `process` takes `&self`, so the insertion
  adapter's thread can call it through the ticket.
- `RuleOptions` holds three switches (`press_enter_command`, `spoken_numbers`, `spoken_delimiters`) and the prompt
  tag. `VoiceMacro` is a command and its saved text. `DictationStyle` is `Plain` or `Prompt`. `CursorContext` is
  the text just before and just after the cursor, each `None` when it could not be read; the default knows neither,
  and a clipboard-only insertion and a Run Log retry pass it. `ProcessedText` is `text` and `press_enter`, the two
  things the insertion port takes.
- `sorello-persistence` builds the options and macros from what is stored and validates a macro's command with
  `MacroKey`; `text_rules(&settings, &macros)` there is the one place the rules are built, so the same settings
  always mean the same rules.

`process` applies the rules in this order, and in no other:

1. **Trim** the transcript of Foundation's `whitespacesAndNewlines` (Unicode `White_Space` and also U+200B).
2. **Press enter.** With the switch on, a trailing "press enter" (any case; after the start of the text or a word
   break; nothing but white space or punctuation after it) is removed with what goes with it, and `press_enter` is
   true. What is left is the spoken words.
3. **Macros.** If the spoken words' `MacroKey` is not empty and equals a macro's, that macro's saved text, trimmed,
   is the text, and nothing below runs: saved text is the user's own words. When two macros share a key, the first
   wins. A key is the phrase lowercased scalar by scalar, punctuation dropped, white space dropped at the ends and
   kept inside, compared by canonical equivalence.
4. **Spoken numbers**, if on, then **spoken delimiters**, if on (the Mac's `SpokenNumberFormatter` and
   `SpokenDelimiterFormatter`, pinned by the vectors).
5. **Fitting** to the cursor's context, with the prompt tag in front in prompt style. The tag is written only when
   the style is `Prompt`, the trimmed tag is not empty and the fitted words are not empty: it is never inserted
   alone.

**Fitting** (the Mac contract, section 1, "Fit"): if the last character before the cursor on its line that is not
horizontal space is a letter, a number, ",", ";" or "—", the sentence goes on and a plainly capitalized first word
is lowercased ("I", its contractions, and words with other capitals are kept). A leading space is added when the
character before the cursor is not white space, unless the text starts with closing punctuation or the character
before opens a bracket or quote. If the text after the cursor starts with punctuation, the dictation's own final
punctuation is dropped; if it continues the sentence, a lone final period is dropped and a space added where a word
touches. Unknown context only trims. Nothing read is kept.

**Swift's string semantics.** Where the Mac's rules read characters, the crate reads extended grapheme clusters and
gives the answers Swift's `Character` gives, with equality by canonical equivalence, through the three `unicode-*`
crates. Two differences are known and kept: the platforms read Unicode's tables at different versions (Swift on
macOS at 16.0, Rust's and the crates' later), so text with a scalar assigned since then can be fitted, split or
matched differently; and Swift on macOS reads 35 private-use scalars as letters, which this crate, like Unicode,
does not.

No function panics on any input; every function is total and deterministic. With every switch off, no macros, plain
style and unknown context, `process` returns the trimmed transcript.

### The dictionary (`sorello-dictionary`)

Words and phrases the recogniser is biased towards, each with a strength and optionally the apps it is limited to.
The crate holds every rule about them that does not need the model or the screen. Its contract is the repository's
`docs/dictionary/DESIGN.md` and `DESIGN-pins.md`, adapted to Windows as below, and
`Tests/Vectors/dictionary-vectors.json` holds both apps to it. It is pure but for one file, `dictionary.json`,
which it reads and writes at a path it is given; its store is `Send + Sync`, so the engine can take a snapshot on
its thread while the Dictionary screen edits.

Not in v0, and absent from the crate: correction candidates and suggestions, verification and the strength ladder,
offers, the correction watch, reading text fields, sounds-like spellings (ruling E10: the bias graph is built from
the entries' own text only), and reading the file without a store. The ignore list is kept in the file and
round-trips, but nothing in v0 adds to it or shows it.

- **Text units.** Characters are Unicode scalars; strings compare by exact scalar sequence. `fold` is every
  scalar's full lowercase mapping, without context. White space is the `White_Space` property.
- **Tokenizer.** Built from the model's 1,024 vocabulary pieces in id order; a piece's id is its merge rank. Text
  is prefixed with U+2581, each space becomes U+2581, and adjacent pairs are merged lowest id first, leftmost on
  ties; a run of symbols that are not pieces becomes one `<unk>` (id 0).
- **Entries.** An entry is a text and an `f32` strength; its key is `fold(text)`. `Entry::validate` refuses, in
  order: no words or more than 8; more than 100 scalars or no letter; a control character, or text that encodes
  with `<unk>`; a strength not finite or outside 0.25 to 8. The strength presets are 0.5, 1, 1.41, 2, 2.83, 4, 5.66
  and 8, shown as `×1.41`. At most 1,000 entries, 1,000 ignored keys and 32 apps. Error messages never quote an
  entry or an app.
- **The bias graph.** `phrases` turns each entry into up to four token sequences (the text, its fold, its first
  letter uppercased, and each word so), skipping any that encode with `<unk>` and keeping the largest strength
  where two coincide. `BiasGraph` is an Aho-Corasick trie over token ids. A state's bonus is `σ · (1.0 + 3.0 · ln
  d)` in `f64`, `d` its depth (at most 256 tokens) and `σ` the largest strength through it, with `ln d` read from a
  fixed table of correctly rounded values, never from the platform's `log`, so every platform gives the same
  bonuses (ruling E8; part 3, Appendix A). A non-blank token moves to the deepest state it reaches and earns `1.414
  ·` that state's score; the blank keeps the state and earns nothing.
- **The decision.** Over rows 0 to 1,024 (1,024 is the blank), the decoder takes the first argmax of `f64(logit) +
  f64(bonus)`, scanning upward with a strict `>` from −∞, so a NaN logit never wins. An empty graph decides exactly
  as the unbiased decoder does. The bias state starts at the root for each chunk.
- **Casing.** `CasingTable` restores the entries' own casing on the raw transcript of every dictation, before the
  text rules: entries whose text folding changes, tried longest first, matched on word boundaries by fold.
- **Apps** (DESIGN §3.6, adapted to Windows; ruling W7). An app is its executable's file name (`winword.exe`),
  folded, for every app, packaged or not. An `AppId` is 1 to 155 bytes after folding, with no control character and
  none of `< > : " / \ | ? *`. An app's name is the last display name seen for it, trimmed and cut to 100 scalars.
  A word limited to apps is boosted only when dictating into one of them; a word with no apps applies everywhere.
- **Editing.** The whole dictionary is one value, `Dictionary`. An edit is a value, `Edit` (`Save`, `Remove`,
  `RegisterApp`, `RemoveApp`), and `Dictionary::edited` returns the dictionary it makes or the first reason it is
  refused (`EditRefusal`); the original is never changed. Removing an app removes every entry whose only app it
  was, never making it global.
- **Checking an edit as it is typed** (ruling A21). `DictionaryStore::check(&edit)` answers what applying the edit
  now would refuse, by the same function the change itself calls, against the dictionary and vocabulary the store
  holds. It changes nothing and reads no file, so it cannot know a failed write. Without a vocabulary the answer is
  `NoVocabulary`: nothing in the dictionary can change until the model is on the PC.
- **Snapshots.** A dictation decodes with one immutable `DictionarySnapshot`, taken when its stream opens: the
  revision, the entries that apply everywhere plus those limited to its app, and the app, recorded only when it has
  limited words. No app (a Run Log retry, or Sorello itself in front) gets the words that apply everywhere.
  `PreparedCache` keeps up to 4 prepared graphs for the newest store and revision, keyed by app; which store made a
  snapshot is part of it, so two stores are never confused. `DictionarySnapshot::new` stays public: a snapshot made
  by hand is its own source, so no cache can take it for a store's (ruling F2). Tests and developer executables use
  it; the app takes its snapshots from the store.

The file and the store are in section 8.

## 7. Windows adapters

Four crates hold everything Sorello asks of Windows. Each has a portable half, which decides and is tested on the
Mac, and a Win32 half, which gathers facts, asks the portable half and does what it decided (section 2, "The
layering"). None of the Win32 halves has run on Windows; each adapter's checks for a Windows machine are in
`VERIFICATION.md` under the numbers the code cites.

**No panic leaves a function Windows calls** (ruling W21). Rust ends the process when a panic unwinds out of an
`extern "system"` function, so every function a Win32 half hands Windows (a window procedure, the keyboard hook's
procedure, a callback for an enumeration or for WinHTTP, the methods of a COM object) runs its body through one
small portable helper per crate (`unwind::contain`, tested on the Mac). After a panic it does the least that leaves
Windows consistent, records a diagnostic that carries no content, and goes on; a panic is still a bug, and costs
one operation, not the app. Nothing reads the panic's message; Rust's default panic hook still writes it to
standard error, which a release build sends nowhere. Threads are Rust's own (`std::thread`): a panic there ends the
thread, and its owner sees that as the thread's failure.

### Shortcuts (`sorello-win-shortcuts`)

**What the composition must do.**

1. **Start order.** Build Rune's event loop *before* `Shortcuts::start`, and never call winit's
   `listen_device_events`. Raw keyboard input has one target window per process, the last one registered, and winit
   registers keyboard and mouse when its event loop is built. Started the other way round, the lost-hook watchdog
   never hears a raw event and nothing reports it.
2. **Bindings.** Give the adapter only `ValidBindings`. Call `ValidBindings::new(loaded, lock_key)` on what is
   loaded from settings; on `Err(invalid)`, show `invalid.problem(action)` for each action in Settings and run with
   `invalid.fallback()`.
3. **The injected-event tag** is `sorello_win_shell::INJECTED_TAG` (ruling W17).
4. **What runs on the hook's thread.** `TriggerSink::trigger` and `escape`, a recording's `done`, `status`,
   `VisibilityProbe::probe` (every 0.25 s during a hold) and the `Diagnostics` sink all run on the shortcut thread.
   None may lock what another thread holds, wait (beyond `escape`'s 50 ms), pump messages, panic or drop
   `Shortcuts`. Each must return within milliseconds: Windows' 1 s hook limit is assumed to count time the thread
   spends in any of them, and a panic aborts the process, because an `extern "system"` callback cannot unwind.
5. **System interruptions.** On the shell's lock, disconnect, logoff or suspend notice: first
   `session.trigger(SystemInterrupted, at)`, then `shortcuts.system_interrupted()`.
6. **Threads.** Call `Shortcuts::lock_key` and `key_name` on the UI thread, whose keyboard layout the user sees
   (ruling A12). Marshal `status` and `done` to the app without waiting.

**Bindings.** A binding is a key with modifiers, or a set of modifier keys alone (the core's values, section 3).

- A key is named by its *key code*: the Set 1 make code Windows reports, plus `0xE000` when the key sends the
  `0xE0` prefix (`0xE01D` is Right Ctrl). It stays on the same physical key when the layout changes (ruling W14). A
  modifier's side comes from its key code, never from its virtual key.
- `binding_problem(binding, action, bindings, lock_key)` says why a binding cannot be saved, in this order:
  `UnknownKey` (a code the hook never reports); `Escape`, with any modifiers; `ModifierAsKey`; `TypingKey` (a key
  that types or edits, with no modifier or Shift alone); `Reserved(LockWorkstation)` (Windows with the key that
  types L in the current layout); `Reserved(SecureAttention)` (Ctrl, Alt and either Delete); `UsedBy(action)`.
- **Only a valid set is matched.** `ValidBindings` can be made only from a set that passes `binding_problem` for
  every action. A refused set comes back as `InvalidBindings`, with its problem per action and `fallback()`: each
  refused action on its default, or unset where its default would clash with a binding that was kept. So a
  hand-edited settings file cannot make the hook swallow Escape or a typing key.

**The hook.** One low-level keyboard hook (`WH_KEYBOARD_LL`) reads every key event on this desktop. A thread of its
own, `sorello-shortcuts`, installs it, owns a message-only window, and does nothing but pump messages. The hook's
state is in a `thread_local!` on that thread (ruling W19). Windows removes a hook that takes longer than 1 s,
without notice, so the callback reads the event, asks the portable core (`ShortcutCore`), and returns. It never
posts input, never makes a UI Automation call, and never waits on another thread, with one exception: Escape.

**Triggers** are queued to the session and never wait (rulings S2, W15). Escape is the exception:
`TriggerSink::escape` queues `CancelPressed` and waits at most 50 ms for whether something was discarded. Escape is
swallowed only when the answer is yes; if the wait runs out, Escape passes through and the trigger is still
handled.

**Reading an event.**

- An event that carries Sorello's injected-event tag *and* is marked injected is passed on untouched. A tagged
  event without the injected flag, and another program's untagged injected event, count as the user's.
- An event with no physical key (`VK_PACKET`, or a scan code of zero even after mapping the virtual key) is ignored
  and passed on.
- An event Windows made up itself, marked `SCANCODE_SIMULATED` (`0x200`), is ignored and passed on: the left Ctrl
  Windows adds to Right Alt on AltGr layouts, and the Shift it lifts and restores around a keypad key with Num Lock
  on.
- The hook has no repeat flag. A key-down for a key seen down and not yet up is a repeat if it came within 1.5 s of
  that key's previous down or repeat, by the event's own time; later, it is a fresh press whose key-up was missed.
  An interruption (a pause, a system interruption, a lost hook) forgets which keys are held, not when each last
  went down. With Filter Keys' repeat delay above 1.5 s a held key's first repeat is a fresh press; that is a known
  gap.

**Matching** follows the Mac's rules on Windows events. A key binding consumes its own key-down, its repeats and
its key-up; a key-up whose key-down was consumed is always consumed. A modifier-only binding consumes nothing: it
matches when one of its keys goes down and leaves exactly its keys down. A modifier-only hold that sees another key
or modifier go down within 0.3 s was a chord: `HoldAbandoned`. A hold ends when one of its own keys comes up
(`HoldReleased(KeyUp)`). Auto-repeat never triggers anything. Escape, with any modifiers, is `CancelPressed`, and
is never a chord's second key. When two actions could match one event: Hold to Talk, then Tap to Toggle, then Paste
Again.

**Start and menu bars.** Windows opens Start, or activates a menu bar, when a Windows or Alt key goes down and up
with nothing in between. So after a consumed key-down while a Windows or Alt key is down, and after a modifier-only
match whose chord holds one, the adapter posts a mask key (`MENU_MASK_VK`, `0xE8`, unassigned), down then up,
tagged, from the window procedure after the callback has returned (ruling W17).

**The recorder.** `Shortcuts::record_binding(done)` reads the next binding from the same hook (ruling U14); the
UI's own key events are not used to record. While it records, nothing triggers and every key pressed is consumed.
It ends with Escape (`Cancelled`), with a key and the modifiers held with it, or with the largest set of modifier
keys held at once when the last is released. `done` is called exactly once on every path; a request dropped
unanswered answers `Cancelled`.

**What a hook cannot see, and pausing.** A hook sees input only on its own desktop, and a process that is not
elevated does not see input meant for an elevated window. The adapter asks `VisibilityProbe` whether input goes to
Sorello's desktop and whether the window in front is elevated (yes, no or unknown; ruling W16). Unknown counts as
not elevated, because a wrong guess must never end a dictation. When input goes elsewhere (a UAC prompt, the
Ctrl+Alt+Delete screen, the lock screen) or an elevated window is in front, shortcuts are `Paused(SecureDesktop)`
or `Paused(ElevatedApp)`; entering a pause ends a hold as `HoldReleased(Interrupted)`, cancels a recording and
forgets which keys are held. The probe runs every 0.25 s during a hold, and every 1 s while a key is believed down,
shortcuts are paused, a binding is being recorded or something on screen shows the status; idle, the thread runs no
timer.

**The lost hook.** The shortcut thread also registers for raw keyboard input (`RIDEV_INPUTSINK`). It never reads a
raw event's data, only notes that one arrived (ruling W18). A raw event with no hook call within 0.5 s means the
hook is gone, unless the probe says input is hidden from Sorello now; the adapter then reinstalls it, ends a hold
as interrupted, cancels a recording, forgets which keys are held and records `HookLost`. A key pressed while the
hook was gone and still held after the reinstall is read as a fresh press; if it matches a binding, its key-up is
swallowed and it stays down in the app in front. That is a known gap of v0.

**A panic in the hook's procedure** (ruling W21) passes the key on, never swallowing it, and has the core reset as
after a lost hook (a hold ends as interrupted, a recording is cancelled, held keys are forgotten), so a key-up
whose down the reset forgot passes too and no key is held back from the app in front; `HookProcedurePanicked`
records it. A panic in the shortcut window's procedure is answered as for a message it does not handle, resets the
core the same way and records `WindowProcedurePanicked`; one during a stop's teardown ends the thread's loop, so
the stop returns.

**Status.** `Running`, `Unavailable` (the hook could not be installed; `retry` tries again) or `Paused(reason)`,
reported whenever it changes, the first time before `start` returns.

**No trace of keys** (ruling W18). Nothing in the adapter prints or records a key event, in any build. Its
diagnostics carry names and Win32 result codes, never a key code, and the types that hold keys print no key through
`Debug`. Aids for checking the adapters on Windows belong in a developer executable that reports only what was
decided (which trigger, which outcome), never which keys or what text.

**Shutting down.** Dropping `Shortcuts` removes the hook and the raw-input registration, ends a hold as
interrupted, answers a recording `Cancelled`, destroys the window, and joins the thread. Nothing arrives after
`drop` returns. One `Shortcuts` per process.

### Audio capture (`sorello-win-capture`)

The crate implements the core's capture port (`Capturer` is an `AudioCapture`; each capture's `CaptureControl` is
its `CaptureHandle`), lists the microphones and watches for changes, and opens Windows' microphone privacy page.
The worker reaches the device only through two traits, `OpenSource` and `RunningSource`, which the Win32 half
implements with WASAPI and the tests with a fake that runs in lockstep with a manual clock; the worker reports
straight to the core's feeds.

**WASAPI, shared mode, event driven** (ruling W2). The worker activates an `IAudioClient` on one `IMMDevice`, reads
the engine's mix format, and initialises a shared stream in that format with `AUDCLNT_STREAMFLAGS_EVENTCALLBACK`.
Shared mode always accepts the engine's own mix format, so nothing is negotiated, and the audio client's own
conversion flag is not used. A closed stream ends the recording.

**Conversion is ours.** A packet in the mix format (PCM of 16, 24 or 32 bits, IEEE float of 32 or 64 bits, plain or
extensible, any channel count, any rate from 8 to 384 kHz) is decoded, its channels averaged, and resampled to 16
kHz mono `f32`. Any other format fails the start with `Failed`. A packet flagged silent is that many zeros. The
output depends only on the frames pushed, never on how they were split into packets.

**The resampler** is a Kaiser-windowed sinc (cut-off 0.45 of the lower rate, half-width 32 samples, β = 9) read
from a table with linear interpolation, with positions computed in integers, so each output sample is a fixed
function of its index and the input. It adds no delay. At 16 kHz it is the identity, bit for bit. The table is
computed with `+ − × ÷`, `sqrt` and `floor` alone, so it is the same on every machine (ruling U7). Each rule is a
test: identity at 16 kHz; exactly `ceil(n · 16000 / rate)` samples for `n` frames; any split gives the same output;
pass band within ±0.1 dB; stop band and images at least 70 dB down; every integer rate from 8,000 to 384,000
accepted. Measured on the Mac: pass band within ±0.00022 dB, stop band −91 dB or lower. Samples may pass ±1 after
resampling (a full-scale step overshoots by 7 to 13 %); the adapter never clamps, and whatever converts audio to
integers (the Run Log's WAV writer, playback) clamps first.

**One worker thread** owns every open, read and teardown, one at a time in the order asked, so a new capture never
gets the microphone before the previous one has let go of it. It joins the multithreaded apartment, because it
waits on kernel events and never pumps messages, and is registered with MMCSS as "Audio" while a capture runs. Each
pass first looks at what its owner asked (stop or abort), drains every packet available, delivers one chunk, checks
for a stall, then waits up to 100 ms. It never waits on the session.

**Port calls never wait** (ruling S1). `start` queues and returns the handle. `stop` asks and returns; the worker
drains, stops, releases the device and delivers the tail, then `end`. Dropping the handle aborts: the device is
released without a drain and nothing more is delivered. A start given up while still queued never opens the device;
one given up while opening is released as soon as the open returns. The adapter has no start timer of its own: the
session's discards the dictation and drops the handle. Dropping the `Capturer` waits at most `PORT_RELEASE` (1 s)
for the worker; past that, the worker is let go and finishes on its own.

**Which microphone.** A microphone has two identifiers: its `PKEY_AudioEndpoint_StableId` where Windows has one (11
24H2 and later) and its endpoint ID. The list gives each out by the stable ID when there is one, otherwise by the
endpoint ID; settings store the one given out, and the core sees only that opaque string (ruling S5). A stored
choice names a listed device by either identifier. `upgraded_choice` gives the composition the better identifier to
store when a device gains a stable ID. A start opens: a chosen and listed microphone by its identifier, and fails
with `DeviceUnavailable` rather than open another; a chosen microphone that is not listed, directly, falling back
to the default only when it cannot be found active; with no choice, the default. A capture keeps its device when
the default changes during a recording.

**Failures.** No microphone, a device gone by the open, unplugged, disabled or held exclusively:
`DeviceUnavailable`. `E_ACCESSDENIED` from any step: `AccessDenied` (ruling W1; that Windows reports privacy denial
this way is unconfirmed until it runs there). An unreadable mix format or anything else: `Failed`. While running, a
device invalidated, a stream's resources invalidated, or the audio service stopping is `interrupted`; a capture
that hears no packet for 2 s reports `stalled` once.

**Listing and watching.** `EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)`, each endpoint's identifier, friendly
name and whether it is the default; listing never opens a stream. `DeviceWatcher` registers an
`IMMNotificationClient` whose callbacks only signal an event; its own thread reads the list again and hands it to
the app in picker order (default first, then by name) only when it changed.

**Microphone privacy** (ruling W1). Windows gives an unpackaged app no supported way to read or request access, so
nothing is read and nothing is requested; denial is learned when a dictation opens the microphone.
`open_microphone_privacy_settings` opens `ms-settings:privacy-microphone`. Sorello never prompts and never changes
the setting; Windows itself may show its own notice.

**Privacy.** Audio stays in memory and goes nowhere but the feed. Nothing in the crate opens a file. Diagnostics
and `Debug` show sizes, formats and counts, never samples, a device's name or its identifier.

**A panic in a device notification** (ruling W21) is recorded (`DeviceNotificationPanicked`) and the notification
answered `S_OK`, so the audio service carries on; the list is read again at the next notification.

### Text insertion (`sorello-win-insertion`)

The crate implements the core's insertion port for `InsertionTicket`: `Inserter::windows(system, injected_tag,
diagnostics)`. What it needs from the shell adapter is its own trait, `SystemFacts` (`session_available()`:
connected, unlocked, the input desktop Sorello's and not suspending; and `window_elevation(window)`: elevated, not
elevated or unknown, ruling W16), which the composition implements over `sorello-win-shell`. It also gives
`wait_idle(limit)`, the ordinary copy (below), and the app in front.

One insertion is one transaction, run one at a time on the adapter's insertion thread in the order given. It holds
its turn from step 1 until its Enter and its restore have finished. Every path finishes its ticket exactly once.

1. **Modifiers.** Wait up to 1 s, reading every 10 ms, until no Ctrl, Alt, Shift or Windows key is down (ruling
   W10). The Windows key is guarded because Win+V opens clipboard history.
2. **Where the text can go.** Read, at one moment, whether the session is available, the window in front (its
   handle and process), its elevation and the modifiers. The text can go only to the clipboard when the session is
   unavailable (`ScreenLocked`); when the window in front is elevated or of unknown elevation (`TargetElevated`,
   ruling W9: Windows drops input injected into a higher-integrity process without telling anyone, and an unknown
   level must never lose text); or when a guarded modifier is still down (`ModifiersStillDown`). Otherwise the
   window in front is noted and its focused field read ("Reading the focused field").
3. **Compose once**, with `Destination::Clipboard(reason)` or `Destination::Cursor(context)`. No text and no Enter:
   `NothingToInsert`. Clipboard route with text: write it plainly, `LeftOnClipboard(reason)`. Enter alone on the
   clipboard route: `Failed(CommandNotPosted)`. Enter alone to the cursor: step 4's checks, then Enter, with the
   clipboard untouched.
4. **Copy, write, check.** When restoring, the clipboard is copied while the field is confirmed (same element, not
   a password field, same selection), and the text is written. Then, immediately before the first key: the session
   available, the same window in front (the same handle and the same process, ruling W10) and not elevated or
   unknown, no guarded modifier down, and a field that was read still confirmed. If a check fails, no key is posted
   and the text is kept on the clipboard for the user, `LeftOnClipboard(TargetChanged)` or the reason that applies.
   A field that could not be read still gets a best-effort paste into the same window. Sorello never brings a
   window forward.
5. **Paste.** `SendInput` with Ctrl down, V down, V up, Ctrl up in one call. If the system took all four, the
   ticket hears `Inserted`: the keys were accepted into the input stream, which is all Windows can tell. If it took
   fewer, the keys left down are released and the outcome is `Failed(EventPostFailed)`.
6. **Enter after text**, 80 ms after the paste, under step 4's checks except the selection. A failed check skips
   Enter; the paste stays `Inserted`. Nothing is retried on unlock, switch-back or wake.
7. **Restore.** Once the destination reads the text (Windows asks Sorello to render it), wait 150 ms, never past 1
   s after the paste; if nothing reads it, restore 1 s after the paste anyway, and the outcome is still `Inserted`,
   which means the paste was posted (ruling W8). The copy is put back only if the clipboard's sequence number is
   still the one this transaction produced, checked while Sorello holds the clipboard open. The next transaction
   starts only after this step.

The session never cancels a transaction once handed over (ruling W12). On quitting, the composition waits up to 4 s
for the line to go idle (section 10).

### The clipboard

- **One owner window.** A message-only window on a clipboard thread of its own makes every clipboard call. The
  insertion thread hands it work as errands and waits at most 1 s for a snapshot and 2 s for anything else; an
  errand not begun by then never runs, and one already begun is undone if it wrote over a clip that must come back.
  Opening the clipboard is retried every 10 ms for up to 300 ms.
- **The snapshot** is taken in one open, within 1 s, at most 32 MB, in memory only. Every standard text, image,
  file-list and audio format, every registered format and enhanced metafiles are copied; `CF_BITMAP`, `CF_PALETTE`
  and `CF_METAFILEPICT` are skipped where the system rebuilds them from another format. Any other format, or a
  format whose data cannot be read, makes the copy incomplete, and **a snapshot that could not be taken in full is
  not restored, in whole or in part** (ruling W8).
- **The write.** When the copy will be put back, the text is written by delayed rendering, with the three formats
  that keep it out of clipboard history and cloud sync (`ExcludeClipboardContentFromMonitorProcessing`,
  `CanIncludeInClipboardHistory` and `CanUploadToCloudClipboard`, each holding 0). Otherwise the text is written
  plainly, with nothing else: that text belongs to the user.
- **Keeping the text for the user** (step 4 blocked): if the clipboard is still Sorello's, the delayed text is
  rewritten plainly, without the exclusion formats. If the clipboard has moved on, it is someone else's and is left
  alone.
- **The restore** puts back every copied format in its original order, then the three exclusion formats, so the
  user's earlier clip is not listed twice in clipboard history or uploaded again (ruling W8).
- On quitting with delayed text owed, the owner renders it first (`WM_RENDERALLFORMATS`).
- **A panic in the owner window's procedure** (ruling W21) is answered as for a message it does not handle and
  recorded (`ClipboardWindowPanicked`). After an errand, or a render of everything owed, the clipboard is closed;
  the errand that panicked answers nothing, so its caller sees a timeout, and the errands behind it still run.
  During `WM_RENDERFORMAT` the reader holds the clipboard open, so it is left open.

### An ordinary copy

Two things copy text because the user asked: the tray's Copy Last Dictation and the Run Log's Copy (ruling A6).
`Inserter::copy(text, done)` puts the text on the clipboard as an ordinary copy: Unicode text and nothing else, so
clipboard history lists it and the cloud clipboard may sync it. It is the same plain write the clipboard route
makes, on the same thread and owner window with the same bounds; there is no second copy of that policy. A copy is
queued on the same line as the transactions and runs between them, never inside one, so a paste's restore never
puts the earlier clip back over it. `done` is called exactly once: `Ok(())`, or `Err(NotCopied)` when the clipboard
could not be opened within 300 ms, refused the text, its thread did not answer in 2 s, or the inserter was dropped
first. `wait_idle` counts a copy as work. The text is held only until it is written and appears in no `Debug`
output or diagnostic.

### Keys

`SendInput` with a virtual key and its scan code for the layout of the window in front, without
`KEYEVENTF_SCANCODE`, so the virtual key decides: Ctrl+V does not depend on the layout. Every event carries the
injected-event tag in `dwExtraInfo` (ruling W17).

### Reading the focused field

All UI Automation runs on one field thread, in the multithreaded apartment, with connection and transaction
timeouts of 250 ms. COM objects never leave that thread. A field is eligible when it belongs to the window in
front's process (or its hosted content process) and not to Sorello, is not a password field (a failed read counts
as a password field), is an Edit or Document control with the Text pattern, and is not read-only. It must have
exactly one selection, not read-only. Each side of the selection is read 16 UTF-16 units at a time, re-checking
before each read that the focused element is the same and still not a password field. The read, and each
confirmation, finishes within 0.3 s or gives nothing; a hung provider holds the field thread for at most 250 ms per
call. Nothing read is logged or kept after the transaction, and text from an ineligible field is never requested.
Remote Desktop's client is an ordinary target: what a UI Automation provider computes inside its own process is
outside Sorello's bound; what crosses to Sorello is bounded (ruling W11).

### The app in front

An app is its executable's file name, folded as the dictionary folds (ruling W7), for every app, packaged or not;
no AppUserModelID is read. `ForegroundApp::read` takes `GetForegroundWindow`, its process and
`QueryFullProcessImageNameW`. A window hosted by `ApplicationFrameHost.exe` is resolved to the process that owns
its content; if none is found, the app is unknown, never the host. Sorello's own process is never reported. The
name is the version resource's `FileDescription`, else `ProductName`, else the file name; names are cached in
memory by path, 64 at most. The path is used to read the version resource and is never logged. The composition's
speech port reads the app when a dictation's stream opens (ruling S7). If the enumeration of the frame host's child
windows is stopped by a panic in its callback (ruling W21), the app is unknown; nothing is recorded, since that
path holds no diagnostics and its body cannot panic short of a bug in the bindings.

### A panic in one job (ruling W20)

A panic inside a transaction or a copy is a bug, and is caught where the line runs the job. Unwinding drops what
the job held, and nothing else answers it: a ticket not yet finished answers itself `Failed(Abandoned)` and records
the dropped handle (rule 9h); a copy not yet answered hears `NotCopied`; a ticket already finished (a panic during
the Enter or the restore) is not answered again. `InsertionPanicked` or `CopyPanicked` is recorded, the line goes
idle, and the next job runs. A transaction has no guard that puts anything back, so the clipboard stays as the
panic found it: before the write (steps 1 to 3 and the snapshot) it is untouched; after the write and before the
restore (steps 4 to 7) it holds the dictated text as written, with the exclusion formats and offered on demand, and
the user's earlier clip is not put back. The field read stays with the field worker until its next read. The
clipboard's own work runs on the clipboard thread, inside its window procedure, where a panic cannot unwind: there
it ends the process, and this does not catch it.

### Stopping the inserter

Dropping the inserter drops the transactions not begun, waits for the one under way (at most about 7.6 s on the
worst path, about 1.1 s after a paste on the usual one), then waits at most 1 s each for the clipboard and field
threads. So dropping returns within about 9.6 s at worst. That is longer than quitting allows, so the composition
never drops an inserter that overran its idle wait (ruling A24; section 10).

**Diagnostics and `Debug`** carry names and counts only: never clipboard data, owed text, field context or a path.

### The shell (`sorello-win-shell`)

What the system gives the rest of the app. Every decision is in modules that build on every platform and are tested
on the Mac; the Win32 half gathers facts and does what they decide.

**Session and power.** One `SystemWatch` per process owns a thread (`sorello-system`) and a hidden top-level window
(not message-only: message-only windows get no broadcasts) registered for this session's changes and for suspend
and resume. Lock, console disconnect, remote disconnect, logoff and suspend are delivered at once to the one
callback; unlock, connect, logon and resume deliver nothing, since nothing resumes by itself. If registration fails
because Remote Desktop Services has not started yet (as at a launch at login), it is retried every second.
`facts()` reads, from any thread: presence (unlocked, locked, inactive or unknown, by the WTS session flags), the
input desktop (ours, another, or inaccessible, as on a UAC prompt) and whether a suspend was heard since the last
resume or unlock. `current_input_desktop()` alone calls no other process, so the hook's probe may call it four
times a second. Insertion's rule: the session is available only when unlocked, on Sorello's desktop and not
suspending.

**Integrity** (ruling W16). One reading, in one module: `IntegrityReader` reads Sorello's own level once and a
window's process's level on demand, answering `Elevated` (above Sorello's), `NotElevated` (same or lower, and
always for Sorello's own process) or `Unknown` (a level that cannot be read, as for a process elevated with another
account's credentials, or a window that is gone). Shortcuts count unknown as not elevated; insertion counts it as
elevated.

**The injected-event tag** (ruling W17): `INJECTED_TAG = 0x0053_4F52_454C_4C4F`, "SORELLO" in ASCII, in the
`dwExtraInfo` of every event Sorello posts.

**Identity and the data folder** (ruling W3). Two channels, chosen when the executable is built: Development (the
default) and Release (`SORELLO_CHANNEL=release` at build time). `Identity::of(channel)` gives the display name
("Sorello Dev" or "Sorello"), the executable name, the AppUserModelID (`AudeoLabs.Sorello.Dev` or
`AudeoLabs.Sorello`), the machine name (`com.audeolabs.sorello.dev` or `com.audeolabs.sorello`) and the data
folder's name; no field of one equals the other's, so both can be installed side by side. These are kept for good
once published, so an update replaces the app people already have and keeps their settings. `set_app_user_model_id`
is the first thing `main` does. `data_folder` is `<Local AppData>\Sorello Dev` or `<Local AppData>\Sorello`, from
`SHGetKnownFolderPath(FOLDERID_LocalAppData)` (never the environment variable), created with default security if
missing; it fails with an error that carries no path.

**Launching** (ruling W4). `launch_kind(args)` is `AtLogin` when an argument is exactly `--login`.
`first_window(kind, setup_needed)` is setup whenever setup is needed, else the main window for a launch by the user
and nothing at login. A second launch brings the first one's window forward and exits (section 10).

**Launch at login** is Sorello's own, not Rune's (ruling U8). On: one `REG_SZ` value under
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, named the display name, holding `"<this executable>" --login`
(at most 260 UTF-16 units). Off: the value is deleted. `state()` reads everything again each time and nothing is
stored: `On`; `OffInStartupApps` when the user turned it off in Windows' Startup apps (the
`...\Explorer\StartupApproved\Run` value's odd first byte, which Sorello reads and never writes); `Off` (no value,
or one for another path); or `Unavailable`. `set(on)` writes or deletes, then reads back. `open_startup_apps()`
opens `ms-settings:startupapps`, the only place to turn it back on once the user turned it off there (ruling U17).

**The download transport.** `WinHttpTransport` implements `sorello_model::Transport` over WinHTTP, in the one file
that holds Sorello's network code, `src/win32/winhttp.rs`. One session per download run: asynchronous, the system's
proxy settings, redirects never followed, no cookies, no stored credentials or automatic logon, no decompression,
TLS 1.2 or later. `send` refuses an address WinHTTP does not read as HTTPS with a host and no user or password, and
a header that is not a token or holds CR, LF or NUL; it sends one GET with exactly the request's headers and
returns once the headers arrive. `abort()`, from any thread, closes every request in flight at once and makes every
later call fail; asynchronous mode is what makes a prompt abort possible, since Microsoft forbids closing a
synchronous request from another thread. A body's `Ok(0)` promises that the whole message arrived (`Content-Length`
reached or the chunked terminator read); the download does not yet rely on that promise.

**Free space.** `free_space(path)` is the bytes free to this user on the volume holding `path`, quotas counted, or
`None` when Windows cannot say; the download then skips its check.

**Playback.** `Player::play(samples, report)` plays a Run Log recording through waveOut on the default device,
converted to 16-bit PCM (clamped, NaN silent), on a thread of its own; one recording at a time. Each playback
reports `Started`, then exactly one of `Finished`, `Stopped` or `Failed`. A device that does not return its buffer
within 2 s of a reset keeps it rather than have it freed while it might still be used.

**The desktop's look** (ruling A4). Three readings, made afresh when asked, from any thread, without waiting on
another thread; none reads a window's title or a path.

- `foreground_display()`: the monitor of the window in front (`MONITOR_DEFAULTTONEAREST`), its work area (the
  monitor less the taskbar and docked bars) in physical pixels and its effective DPI; `None` when no window is in
  front or the monitor cannot be read. `display(&reading)` converts it to the coordinates `sorello-design` answers
  in (ruling U6): the scale is the DPI over 96, and the work area is each edge divided by that scale.
- `appearance()`: whether Windows' animation effects are off (the pill's Reduce Motion) and whether a contrast
  theme is on. A failed reading counts as Windows' default.
- `light_taskbar()`: whether the taskbar uses the light theme, so the tray icon's dots are drawn dark.

**The local time's offset** (rulings U1, A17). `local_utc_offset()` is the offset from UTC in effect now, read
afresh each call from `GetTimeZoneInformation`; an offset a day or more from UTC is refused, never clamped, so a
failed reading shows UTC rather than a wrong local time.

**Variables in this process's environment** (ruling A29). `set_process_variable(name, value)` sets one variable in
Sorello's own environment block with `SetEnvironmentVariableW`, and `remove_process_variable(name)` removes one
(the same call with a null value; a name that is not there is success), so a later `std::env::var` in the process,
and any child it starts afterwards, sees the change. They change nothing else: not the user's or the system's
variables, not the registry, not another process. A name that is empty or holds `=`, and a name or value that holds
NUL, are refused before the call; otherwise Windows' answer is returned. They know nothing of what a variable is
for.

**Diagnostics** carry names and Win32 numbers only.

**A panic in the session watch's window procedure or the download's WinHTTP callback** (ruling W21) is recorded
(`SystemWindowPanicked`, `DownloadCallbackPanicked`). The window answers as for a message it does not handle, and
an interruption the message carried may go unreported until the next notice; the callback fails the call it was
completing, so the download ends as a failed connection instead of waiting for an answer that will not come.

## 8. Stores and files

Everything Sorello keeps is under its data folder (section 7, "The shell"), which the composition gives each store;
no store decides where it lives.

| What | Path under the data folder | Crate |
|---|---|---|
| Settings | `settings.json` | `sorello-persistence` |
| Voice macros | `macros.json` | `sorello-persistence` |
| The Run Log | `history\index.json` and `history\<id>.wav` | `sorello-persistence` |
| The dictionary | `dictionary.json` | `sorello-dictionary` |
| The model | `Models\<identity>\…` | `sorello-model` |

`%LOCALAPPDATA%` is readable only by the user; the stores set no permissions of their own.

### `sorello-files`: one policy for the app's files

On Windows another process (an indexer, a virus scanner, a backup tool) may hold any of these files open for a
moment. How a file is replaced, how long and for which errors an operation is tried again, when that gives way to a
cancel, how much is read, how a file is moved aside, which leftovers are removed and which links are never followed
are one policy, and it lives in `sorello-files` (ruling F1). The stores decide what their files mean; this crate
decides how they are touched. No other crate names a Win32 file error code, a retry wait or a temporary file's name
(the `file-policy` rule check).

- **Patience.** On Windows an operation that fails with `ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`,
  `ERROR_LOCK_VIOLATION` or `ERROR_USER_MAPPED_FILE` is tried again after each wait of its schedule; any other
  error is returned at once. `Patience::brief()` waits 10, 20, 40, 80, 160 and 320 ms (0.63 s), for files saved
  while someone waits on the result; `Patience::long()` adds 640, 1,280 and 2,560 ms (5.11 s), for the model, whose
  freshly written 100 MB file a virus scanner reads. A `Patience` given a stop condition asks it before every retry
  and gives way within about 20 ms. On other systems nothing is retried.
- **Names and links.** A name is a `/`-separated path relative to the folder's root; anything else is refused.
  Links at or above the root are the caller's; below it, a symbolic link or a junction is never followed: it reads
  as there but not readable, and is removed itself, never what it leads to, before anything is written through it.
  A link made by another process between the look and the operation can still be followed; the threat is another
  process of the same user, and nothing in `std` closes that window.
- **Reading** is bounded: at most one byte past the caller's bound is read to find a file too large. `Missing` only
  when the system says nothing is there; anything else that cannot be read is `Unopenable`, and may be perfectly
  good, so it is never written over.
- **Replacing** (`replace`) writes a new file beside the old one (`.<name>.<pid>.<nanoseconds>.<n>.tmp`, created
  exclusively), flushes it to the disk and renames it over the name: whole or not at all. Any failure removes the
  new file and leaves the old one exactly as it was.
- **Moving aside** (`move_aside`) renames a file beside itself as `<stem>-unreadable-<seconds since 1970>[-<n>]`,
  never over another file (a hard link at the new name, then the old name removed).
- **Temporary files a crash left** are removed when a store opens, one store per file.

**A store's file** (ruling A7). Every store that keeps one file (`dictionary.json`, `settings.json`, `macros.json`)
opens it with `Folder::open_stored`, so there is one policy in code as well as here:

1. The temporary files a crash left for it are removed.
2. Nothing there: the store starts empty and writes nothing until its first change.
3. Something that cannot be read (a permission, another process holding it past the store's patience, a directory,
   a link): left exactly as it is. The store starts empty, writes nothing over it, and opens it again before each
   change; a change is refused while it still cannot be read, and once it can, what it holds is adopted before the
   change applies.
4. Read, but not the store's (it does not decode, or is too large): moved aside and the store's empty file written
   in its place. If it cannot be moved, it is treated as in 3 and moved aside once it can be, with no relaunch.
5. The store reports what it found (`New`, `Loaded`, `Unopenable`, `ReplacedUnreadable { moved }`), whether the
   file moved but never where: the path names the user's profile.

**The one exception is the Run Log's index** (ruling F7): an index that is read but is not an index is deleted,
with the audio it named, never moved aside, as on the Mac. It holds transcripts, and a copy left beside the store
would outlive the user's clearing of the log.

Every function is total on any name, file content or file system state; errors are `io::Error`s that carry no text
made from content, and no `Debug` shows a path.

### Persistence

`sorello-persistence` keeps the settings, the voice macros and the Run Log. Every file is a JSON object with
`version: 1`. Names never change once shipped. A later version that only adds names keeps version 1, and this
version reads its files: names it does not know are ignored and are not kept when this version next writes the file
(ruling F3). A later version that needs more than added names raises `version`, which makes the file unreadable
here, so a later version must not add a value to an existing enumeration without raising it. Sizes are bounded
before reading: settings 1 MiB, macros 64 MiB, the Run Log's index 16 MiB, one recording the longest the Run Log
keeps (twice the 15-minute capture limit). The app never fails to launch over data. Failures are recorded as
`PersistenceDiagnostic`, which carries counts only.

**Settings.** One typed value, `Settings`, whose `Default` is the one statement of the defaults:

| Field | Default | Read by |
|---|---|---|
| `shortcuts` | Hold to Talk Left Ctrl + Left Windows; the others unset (W13) | the hook, Shortcuts, setup, the tray |
| `double_tap` | hands-free | the session |
| `prompt_tag` | `[dictated]` | the text rules |
| `microphone` | `None`, the system default | the session |
| `restore_clipboard` | on | the session |
| `keep_run_log` | on | the Run Log |
| `spoken_numbers` | on | the text rules |
| `spoken_delimiters` | off | the text rules |
| `press_enter_command` | off | the text rules |
| `setup_completed` | off | the composition: a launch opens setup until it is on |

Launch at login is not stored: the registry's Run value is its only source of truth. Each setting is read on its
own: one that is missing or of the wrong form reads as its default and the others are unaffected. Hold to Talk
always has keys: a stored `null` reads as the default, and the store never writes it unset (ruling F5). A binding
is written as `{ "key": <code>, "modifiers": [...] }` or `{ "modifier_keys": [...] }` with sided names
(`left_ctrl`, `right_windows`, ...). `SettingsStore::update(|settings| …)` is the only way a setting changes: a
copy equal to the current value is neither written nor announced; otherwise the whole value is written, adopted,
then announced to the listeners. A failed write is `NotSaved` and changes nothing.

**Voice macros.** A list in the user's order, which is the order the rules try them. Each has an opaque `MacroId`,
never reused while the store exists and never written to the file. A change is refused, in order, for: an empty
command key, a command over 100 scalars, a text over 10,000 scalars, a command whose key is another macro's, a
501st macro; an update naming no macro is `NotFound`. `MacroStore::check` answers what a change would refuse now,
by the same rules (ruling A21), without changing anything or touching the disk. What is loaded is kept as it is:
the rules apply to changes, not to the file.

**The Run Log.** The last 20 dictations, each with its text, what was heard, how it ended, when, and its audio; in
storage Sorello manages, audio and transcripts exist only here. `RunLogStore::open` starts the store's own thread,
the one writer, which does every read, write and delete in the order asked; nothing that calls the store waits for
the disk except `flush`. The session's `RunLog` port (`RunLogRecorder::record`) returns at once; the writer writes
the WAV file first and then the index that names it, so an entry is listed only once its audio is on disk. A 21st
entry evicts the oldest. Turning "Keep a Run Log" off stops recording and deletes nothing. `apply_retry` replaces
an entry's words after a retry, keeping its date, audio and place. `clear` deletes the index, every audio file and
every temporary file, and nothing else in `history`. Pending saves are not capped: each waits at most the long
patience before it fails with a diagnostic, so the queue is bounded by time, and a pending save holds one recording
(ruling F4). Callbacks run on the writer's thread; one that panics is caught, recorded and dropped, and the writer
goes on.

`history\index.json` holds `id`, `date_ms` (UTC), `heard`, `text`, `outcome` (`inserted`, `left_on_clipboard`,
`insertion_failed`, `transcription_failed`) and `duration_ms` per entry. `history\<id>.wav` is 16 kHz mono 16-bit
PCM, each sample clamped to ±1 (NaN as 0) and written as `round(x · 32767)`.

### The dictionary's file

`dictionary.json` is compact JSON with sorted keys, the format the Mac writes:
`{"apps":[{"id":…,"name":…}],"entries":[{"apps":[…],"strength":…,"text":…}],"ignore":[…],"version":1}`. Loading
accepts at most 16 MiB and validates everything (limits, normalization, no repeats, every entry's apps known); any
failure makes the whole file unreadable. Every change is validated, written by `replace`, and only then published
with the revision raised by one; a failed write is `NotSaved` and changes nothing in memory or on disk. Changes are
made one at a time, and the store's state is locked only to read or publish, never across disk work, so taking a
snapshot never waits for a save. Without the model's vocabulary nothing can change (`NoVocabulary`);
`adopt_tokenizer` gives the store one once the model loads.

### The model's store

`ModelStore::new(root, pin)`, with `root` the data folder's `Models`, which holds nothing else. The model lives in
`<root>/<identity>/`, its files at the pin's paths, written there directly by the download. A file
`.sorello-complete` holding exactly the identity is the **marker**.

- **Installed** means the marker is there and holds the identity, one small read. It is written only after a
  download checked every file, and flushed; a torn marker reads as none.
- **Nothing is used on the marker's word.** `open()` verifies every file every time. `vocabulary()` verifies the
  manifest and the vocabulary file and reads the pieces, so the dictionary has its tokenizer at launch without the
  tensor file.
- **Damage.** A file absent, of the wrong size or with the wrong hash removes the marker and answers `Damaged`; the
  download is offered again, keeps the good files and fetches only what is wrong. A file that resolves outside the
  model's directory is damage too, and the model's directory is removed whole. Other refusals change nothing.
- **Other models.** Once the model is installed or opens, every other directory in the root named by 64 hex digits
  is removed, best effort.
- **One process, one writer.** A run of a download holds the model's files for its whole length; another `Download`
  on the same store waits for it, then looks again. Two processes never share a store: the app is single-instance
  per channel and channels have separate data folders. There is no lock file.
- **Why in place.** The files are written where they will be used, not into a directory renamed at the end as on
  the Mac: on Windows a rename fails while a virus scanner has a just-written file open, which is exactly when a
  100 MB file has just been written. The only file created after the download is the 64-byte marker, which nothing
  else opens. Every operation another process can block is retried with the long patience.

**The download** (`Download`) runs only when asked: on `start()`, which the app calls only when the user presses
Download or Try Again, never at launch, on a timer, or again by itself after a failure or a quit. `cancel()` aborts
the transport at once; what was fetched is kept for the next run. For each file the pin lists, `manifest.json`
first: complete and matching, kept; complete but wrong, or too long, fetched again; shorter, continued with `Range:
bytes=<size on disk>-`; absent, fetched. A 301, 302, 303, 307 or 308 is followed to HTTPS without a user or
password, at most five times per file. A 200 that declares less than the file's size is a portal's page, not the
file, and nothing of it is written. Nothing is written past a file's pinned size. When a file reaches its size its
hash must match, or it is removed and the run fails the check. A run that needs more space than `free_space`
reports fails before anything is sent. Each request carries exactly `User-Agent: Sorello/<version>`,
`Accept-Language: en` and, when continuing, `Range`. A connection silent for 30 s is aborted by a watchdog; hashing
a part on disk counts as the run working, not silence. The app sees `DownloadState`: `Absent`, `Downloading {
received }` (at most ten reports a second), `Failed(Connection | Server | Check | Disk)` (none carrying an address
or a file name) and `Installed`.

## 9. Look and motion

Sorello for Windows looks like Sorello for the Mac. Its windows and the pill are always dark, whatever the Windows
theme; controls are white ink on near-black with a hairline edge, and colour marks only small things that show a
state. Sizes are in device-independent pixels (DIPs, 1/96 inch), equal to the Mac's numbers in points, and whatever
the Mac snaps to whole pixels is snapped to whole physical pixels at the monitor's scale, fractional scales
included. The interface's full specification, screen by screen, is `docs/ui.md`, cited in the code as "ui.md, 4.9".

### `sorello-design`

The look and the motion as numbers, the Windows home of the Mac's `DesignCore`: the palette (aurora `#6DFFA8`,
glacier `#67E8F9`, ember `#F5C66B`, coral `#FF7D5E`, screen `#05080A`, card `#0F1A1C`, pill `#09090A`, edge
`#6E6E70`, ink white, toggle `#3FD17A`, held by tests to 4.5:1 for text and 3:1 for accents), the level meter, the
listening wave and the wait's shimmer, the pill's geometry and its notice card, the motion of the body and the
cancel bud, and the mark. It keeps the Mac's numbers: at 100 % and 200 % every rectangle it gives is the one the
Mac gives at 1x and 2x. It is pure: no clock, no drawing, nothing that panics, every animated quantity a pure
function of its inputs and the moment asked about.

- **The mark**: four white dots rising in size and brightness into the larger aurora dot. The tray icon, setup's
  welcome and About draw it from here; the tray icon's dots are drawn at weight 1.12, the Mac's menu-bar weight,
  since above about 1.41 neighbouring dots touch (ruling U19).
- **The C runtime's maths functions** the crate calls (`exp`, `powf`, `sin_cos`, `acos`, `hypot`, `log10`) may
  differ in the last bit between the Mac and Windows (ruling U7). `tests/platform.rs` holds 4,444 values computed
  through them against the Mac's recorded ones, each to within a millionth of a DIP or of an opacity;
  `VERIFICATION.md` says how it is run on Windows.

The subsections below are the rules `sorello-design`'s modules and tests cite by title. `docs/ui.md` gives the same
numbers as the interface uses them (section 1.1, the palette; 2.2 and 2.3, the pill's geometry and forms; 2.5, its
motion).

#### Colours

`Rgb` is a colour as sRGB components from 0 to 1, with its WCAG relative luminance, the WCAG contrast ratio of two
colours (1 to 21), and a colour at an opacity composited over a backdrop. The palette (`palette`) is the Mac's:

| Token | Value | Use |
|---|---|---|
| `AURORA` | `#6DFFA8` | The mark's dot: ready, live, done |
| `GLACIER` | `#67E8F9` | The wait's shimmer, and preparing |
| `EMBER` | `#F5C66B` | An error's symbol, never a dot |
| `CORAL` | `#FF7D5E` | Destructive actions only |
| `SCREEN` | `#05080A` | Window background |
| `CARD` | `#0F1A1C` | Rows and cards |
| `PILL` | `#09090A` | The pill and primary buttons |
| `EDGE` | `#6E6E70` | The pill's hairline edge |
| `INK` | `#FFFFFF` | Text and controls |
| `TOGGLE` | `#3FD17A` | A switch that is on |

Secondary text is `INK` at 0.6 (`SECONDARY_INK_ALPHA`); a state's dot without an accent is `INK` at 0.4
(`NEUTRAL_DOT_ALPHA`); the shimmer's cool white, `SHIMMER`, is glacier at 0.55 over white. The edge is 0.5 DIP
wide, 1 DIP with a contrast theme on (`edge_width`). The tests hold the palette to its promises: the pill's ink,
secondary ink and accents meet 4.5:1 and 3:1 on the pill colour, the wave's resting dots 3:1, and the edge 3:1 on
the screen colour. Left out of v0: the Mac's colours for screen notes and the nightly's icon.

#### The level meter

`LevelMeter` turns 16 kHz mono audio, in 100 ms blocks (`BLOCK_SIZE`, 1,600 samples), into how loud the voice is,
from 0 to 1. A block's RMS in dBFS is placed in a window that follows the speaker's own range: its top is the
recording's recent loudest moment, a peak that holds 1.2 s and then sinks 6 dB a second, never below −30 dBFS; its
bottom is 27 dB under the peak, never below the −45 dBFS gate. The level moves towards that place with a fast
attack (0.8 of the way per block) and a release that still falls between syllables (0.55). So a soft, a normal and
a loud speaker (−32, −22, −12 dBFS) all reach near the top on their syllables and dip between them, and a quiet
room below the gate stays at 0. A block can be given as samples or as its mean square and length, and both read the
same. An empty block, and a block whose RMS is not finite, change nothing.

#### The wave

The listening wave is one row of white dots, 6.2 DIP apart (`PITCH`), along the middle line of its box, ending in
the aurora dot. A resting dot is 1.4 DIP round at brightness 0.5; a dot at the top of the swell is 2.85 DIP round
at brightness 1; the aurora dot is 2.55 DIP round and swells by up to 35 % with the voice now. The row shows the
last 0.75 s (`SPAN`) of the voice, newest beside the aurora dot, so a syllable is a pulse that crosses the row and
leaves it. A level swells nothing up to 0.15, then `((level − 0.15) / 0.85)^1.5`, so a loud word looks clearly
larger than a quiet one.

- **The recorder** (fed by `PillMotion::hear`, once a frame) smooths the level so it rises with a syllable at once
  (time constant 0.025 s) and falls quickly after it (0.09 s), keeps the smoothed levels over the row's span, and
  reads them back softened over 0.06 s either side, so levels that arrive ten times a second draw a smooth row and
  no dot jumps from frame to frame. Only a frame later than the last one moves it; a stall is caught up as at most
  0.1 s; a level that is not a number is silence; a level from a new capture starts everything from rest, so one
  dictation's voice never runs into the next's row. It keeps at most 1,024 frames.
- **In its box** every dot lies wholly inside the box, on its middle line; a box without room for three dots or for
  the largest dot's height gives no wave. A row has at most 1,024 dots. With Reduce Motion the row stands still at
  the level heard last.
- **The shimmer** (the wait) is the same row across its whole box at brightness 0.45, with a brighter, larger spot
  sweeping it from left to right every 1.1 s (`SHIMMER_PERIOD`). Still, the row rests and only its middle dot is
  lit; with an even number of dots, the left of the two middle ones.
- Frames come at most 60 a second (`FRAME_INTERVAL`).

#### Where it sits

Windows has no menu bar and no camera housing (rulings U3, U6). The pill sits on the monitor the overlay was told
to use, inside that monitor's **work area** (the monitor less the taskbar and docked bars): it hangs 8 DIP below
the work area's top edge, centred on its horizontal middle, and keeps 8 DIP from its sides. The work area's top
edge is the Mac's foot of the top band: the pill never draws above it, so it never covers a taskbar docked at the
top. The caller gives the work area in DIPs in coordinates where the display's physical pixels fall on multiples of
`1 / scale`, and the geometry answers in the same coordinates. Which monitor the pill is on is the composition's
(section 10, "The shell"), not this crate's.

- **Whole pixels.** Every rectangle the geometry gives has its four edges on whole physical pixels at the display's
  scale. The spacing constants (height 36, gap 8, paddings, split, bud gap and diameter, margin, least row, the
  notice's gaps) are rounded to whole pixels at that scale before use, so at 100 % and 200 % they are exactly the
  Mac's and at fractional scales the nearest whole-pixel lengths. Measured widths are rounded up. A scale that is
  not a positive finite number is 1; one above 64 is 64.
- **Forms** (`PillForm`). Hidden, the pill goes to its **rest**: a 40 by 12 capsule touching the work area's top
  edge, centred, which it drops from and goes back up to. `Listening { trailing, cancel }`: 12 DIP of padding, the
  wave's 88 DIP box, a 14 DIP split, the trailing content (the elapsed time, with the prompt tag before it), 12 DIP
  of padding; in toggle mode the cancel bud's 28 DIP square sits 12 DIP beyond the trailing end and never moves the
  body. `Waiting { trailing }`: the wait's row (96 wide alone, 52 before "Preparing model"), then the words.
  `Notice(size)`: a card with corners of 20, 240 to 520 wide, 16 DIP of padding each side and 14 above and below.
- **Holding still.** The same content gives the same body on every display of the same scale that is wide enough.
  While listening the body depends only on the trailing width, which the caller changes only when the time gains a
  digit. A body too wide for the work area is narrowed: the row gives way first, down to 32 DIP, then the trailing
  content is cut. A card's content is never wider than `maximum_card_content(display)`.

#### The notice's inside

`NoticeLayout` places, inside the card's content box, a symbol and one line of text on the first row (8 DIP apart,
sharing a middle line, centred), then, 12 DIP below, up to four capsule actions; a fifth and later are dropped. The
actions share one row while they fit; otherwise they take the fewest rows that hold them, choosing the split whose
rows hold most nearly the same number (the earlier rows the fuller), then the one whose widest row is narrowest, so
four too wide for one row split two and two, and three two over one. Rows and actions are 8 DIP apart and centred.
The text gives way first when the first row is too wide; an action is narrowed only if it alone is wider than the
card allows. Every rectangle is on whole pixels. Notices in v0 carry no actions (`docs/ui.md`, 2.3), so only the
first row is drawn; the layout keeps the rule for the Mac's notices that have them.

#### The pill in motion

`choreography::PillMotion<K>` is the pill over time as one value (ruling U5): the Mac's `PillView` and the overlay
code around it. `K` names content (a dictation, the wait, a notice). `show(showing, display, reduce_motion, now)`
says what the pill should show from `now` (`Hidden`, or `Shown { key, form }`), including when the elapsed time
gains a digit; `hear(level, capture, now)` gives it the voice's level once a frame; `place(…)` puts everything in
its place at once, for a picture of one moment. `frame(now)` answers one `PillFrame`, a pure function of what it
has been told and the moment asked: asking twice, out of order or not at all changes nothing. The frame holds the
outlines (the body with its drawn radii, the bud and its neck, an opacity), the ceiling every outline is cut at
(the work area's top on the pixel grid), the contents fading out and the one shown (each with its key, regions,
opacity and dots), the Stop and Cancel controls once they take clicks, the canvas the drawing window covers (it
only grows while the pill is up), and whether frames are needed (`Every(seconds)` or `Idle`). The UI draws exactly
that frame and holds no motion state of its own.

The timings are the Mac's: the body on a spring of response 0.26 s and damping 0.88 (`BODY`), the bud on 0.34 s and
0.74 (`BUD`), each in closed form as SwiftUI's `spring(response:dampingFraction:)`; what leaves fades first in 0.06
s (`HANDOVER`), what arrives then fades in over 0.12 s (`ARRIVAL`); the body fades in over 0.15 s as it drops
(`APPEAR`); what it holds and the bud wait 0.1 s (`DROP`); with Reduce Motion everything cross-fades over 0.15 s
(`CROSS_FADE`). The rules, each the Mac's:

- *Appearing*, the body starts as the rest, unseen, and drops to its place, fading in; what it holds waits `DROP`
  and fades in. *Changing form*, what it held fades out where it was drawn while the body springs to the new form;
  the same key in a new form is laid out again in place, without a fade. *Leaving*, what it holds fades out, then
  the body goes back up to the rest, fading out. *Called back* while it goes up, it turns round from where it is.
- The body's top never rises above the ceiling, even while the spring overshoots; dropping from the rest it grows
  only outward from it; its drawn radii are never more than half its width and together never more than its height.
- With Reduce Motion nothing travels: the body is at its place at once, forms cross-fade, the bud is there or gone
  at once, the wave stands still and the wait is a still row. The Mac cross-fades outlines with a Core Animation
  transition nothing can read back; here the new outline is drawn at once and the old one fades out under it.
- A change of display with the same content, or of Reduce Motion, puts everything in place at once; new content on
  another display drops afresh there.
- Stop takes clicks `DROP + ARRIVAL` (0.22 s) after the pill begins to drop, Cancel `DROP + BUD.response` (0.44 s);
  a change of form while the pill is up does not make them wait again.
- Frames come at most 60 a second, 15 with Reduce Motion once the body has settled; a settled notice, a still wait
  and a pill at rest ask for none. At most 15 contents fade out at once.

#### The cancel bud

In toggle mode the cancel button is a bud of the pill. It swells out of the pill's trailing end, joined to it by a
neck that thins to nothing as the gap opens, and pinches free; it rests on its square from the layout, 12 DIP from
the body, where no neck joins it, and its × fades in as it parts. At rest the bud is exactly its square, the region
that takes its click. Setting out, it starts hidden in the pill's end where the pill is now (a circle of radius 7,
`HOME_RADIUS`, whose centre is 3 past the end circle's, `HOME_INSET`), so it never starts detached from a body
still growing; taken back, it goes into the end where the pill is going, its × fading at once. Resting beside the
pill while the pill changes size, it follows on the body's spring and keeps its gap; setting out and going back it
moves on the bud's spring. The neck is a metaball bridge of two cubic curves and two straight sides between the
circles, the same either way round, under half a DIP thick before it lets go at 9 DIP (`REACH`), and absent once
the gap reaches that or while the bud lies wholly inside the pill's end. Whether it is home is a function of the
moment. Placed at once (Reduce Motion, a pill appearing or changing monitors) it is simply there, then simply gone.

### `sorello-ui`

Rune views: the pill, the main window and its six screens, setup, the tray menu's rows, and every control. It draws
values it is given and reports what the user did as one action enum per window. It holds views and their values and
nothing else: no thread, no I/O, no handle to the app, and no type of the session, the engine, the model or storage
(ruling U13). Every user-facing string but the pill's notices is in `sorello-ui`, worded from the values' enums, so
a translation can be added in one place. The UI's value types follow the crates as built (ruling U18).

- **Fonts** (ruling U9). Body text is Inter, which Rune embeds, on Windows as in the snapshots, so a picture made
  on the Mac shows what Windows draws. Display text is Urbanist Medium, compiled in from the repository's
  `Resources/Fonts`. No font is added to the repository.
- **Glyphs** (ruling U10) are one `Glyph` set: Rune's own outlines where it has the glyph, otherwise vector paths
  of `sorello-ui`'s own. No system icon font and no icon set is added.
- **The pill** draws exactly `PillMotion`'s frame. Levels reach it through `LevelFeed`, written from the session's
  level port, never through the session's view; a voice that stops arriving for half a second reads as silence.
- **The speech model's state** (`ModelStatus`) is ready, preparing, missing (with where its download stands),
  damaged, or failed because it could not load or because it stopped (`ModelProblem::{CouldNotLoad, Stopped}`,
  ruling E27). Every state that offers the download carries its size (rulings U15, A19). A damaged model is never
  drawn as usable: General's row and setup's test say so with the size and offer Download, and setup's model step
  offers Download or Not Now, not Continue. A model that could not load or that stopped offers Retry, on setup's
  model step with Not Now and its reason. Setup's model step offers Continue only while the model is ready, loading
  or downloading (ruling A31).
- **Open at sign-in** on General shows what Windows has. Turned off in Windows' Startup apps, its switch is off and
  disabled, and an Open Settings button beside it opens that page, the only place to turn it on again (ruling U17).
- **The state line** says what Sorello is ready for, the same in the sidebar, General, setup and the tray menu, the
  first that applies of: the speech model unavailable or stopped (Retry), damaged (Download…), downloading, not
  downloaded (Download…), microphone access needed (Fix…), shortcuts not working, shortcuts paused for a password
  prompt or an admin app, preparing the model, and ready.
- **The download's size** shown anywhere comes from the pin, never from a number in the UI (ruling U15). A size
  never breaks from its unit: the space in "106 MB" is a no-break space (ruling U20).
- **About** (ruling A14) shows the name and the version read from the build ("Version 0.0.1"; a build with a build
  number shows it in brackets, and a Windows v0 build has none), the privacy promise and each notice with a View
  that shows the notice's text in a dialog inside the main window. Nothing is opened in another program.
- **The Rules screen** is new on Windows: the text-rule switches and the macros together (ruling U2).
- **Run Log times** ("5 min ago", a date) come from a small pure formatter of the UI's, English only, given the
  current time and the UTC offset as arguments (rulings U1, A17).

`make snapshots` renders every pill state, every screen and every setup step to PNG, and the tray menu's rows as
text, on the Mac's GPU with the views the app draws. A change to anything visible is checked in those pictures.
What the pill looks like over other apps on Windows, at Windows' own DPI, has not been seen.

## 10. The composition

`sorello-app` is the composition root. It builds each object once, hands it to the one owner that uses it, and is
the only crate that knows every other one. Nothing depends on it but the executables. It holds no dictation state:
it forwards facts to the session and draws what the session says. What it does own (the settings and macros, the
dictionary's edits, the engine's readiness, the download's state, the hook's status, the microphones, the windows'
drafts) is each one value with one owner, the app thread, changed in one place.

### Entry

`sorello_app::run(identity, launch)` is `main`'s whole body after the AppUserModelID. In order:

1. One running copy per channel (`rune::single_instance`, ruling U8). A later launch hands its arguments to the
   first and exits: one by the user brings the main window forward, one at login does nothing (ruling W4).
2. The diagnostics sink (section 11), the data folder, and the Windows platform (`windows::platform`). A failure
   here says "Sorello could not start." in a message box and exits with failure.
3. The shell (`Shell::new`), which gives the app its `Surface`.
4. `Sorello::start(Config, Platform, Box<dyn Surface>)`, which returns at once. `Config` carries the data folder,
   the identity, the pin (`Pin::bundled()`), the engine's options, the version for the download's `User-Agent`, and
   the diagnostics.
5. The first window, `first_window(launch, app.setup_needed())`. `setup_needed()` is the launch's answer, read once
   in `start`: setup never finished, or the model not installed when the app started (ruling A18).
6. Rune's event loop, in whose ready hook the keyboard hook starts (section 7, "Start order") and the keyboard
   layout is read; the loop runs until the app quits.
7. `Sorello::quit`, every wait bounded, then the single-instance lock is released.

### The app thread, facts and effects

Every window's value is a pure function of `Facts` (`src/facts.rs`), a borrowed view of the app thread's state
built afresh for each event; each value goes to the `Surface` whole, and only when it changed. Every window's
action is turned, by a pure function of the same facts, into a list of `Effect`s (`src/effects.rs`, a closed enum),
which the app thread performs in order. So is every event another thread sends that asks for something (ruling
A36): the microphones listed, a keyboard layout read, the keyboard's start, the engine's readiness, the download's
state, a window coming forward, a Run Log recording read, a retry's text and a playback's report each become
effects by a pure function of the facts and the event (`src/events.rs`), and the handler only records what the
event says as a fact. Performing effects is the only code that writes a store, tells the session, the engine, the
download, the player or the hook what changed, reads launch at login, or asks the surface to open something.
Drawing is not an effect: each window's value goes to the surface after every event, and the pill's as soon as the
session's view arrives. An effect a store refuses is recorded where its screen shows it (`Drafts`) and ends the
list. After a list that changed the settings or the macros, the session's settings and text rules and the Run Log's
keeping are passed on once. The main window's sections each have a module in `src/screens/` with `value(&Facts)`
and `effects(&Facts, Action)`; setup's are in `src/setup.rs`, the tray's in `src/tray.rs`.

The ways in (`main`, `setup`, `tray`, `pill`, `window_shown`) each queue to the app thread and return at once, from
any thread. The `Surface` (`pill`, `main`, `setup`, `tray`, `open`, `close_setup`, `quit`) is called only on the
app thread and never waits for the UI.

- **Drafts are checked as typed** (ruling A21). Each time the app thread builds `Facts` it asks the dictionary
  store what it would refuse about the word draft's Add and the macro store what it would refuse about the open
  editor's Save; the answers are derived, never stored. Add and Save are enabled exactly when the check passes and
  the store can change. A failed write is known only when the change is made, and is shown until the draft changes.
- **What a store refuses is shown where the user asked** (ruling A23). A refused switch, macro Delete or change
  from a word's row has no message of its own: the row stays and the switch returns. Only the Dictionary's add card
  and the macro editor show a failed write.
- **The apps the Dictionary offers** (ruling A15) are the apps in front when a dictation's stream opened during
  this run of the app, newest first, without repeats, at most 32, plus every app an entry already names. They are
  kept in memory only. The speech port reports each app it reads to the app thread; nothing else does. There is no
  picker for another app in v0 (ruling A22): to give a word to an app, dictate into it once, then choose it.
- **Copying for the user** (ruling A6). *Copy Last Dictation* (the tray) is enabled exactly when the session's view
  says it remembers a text; performed, it asks `SessionHandle::remembered_text()` and copies what comes back,
  exactly. *The Run Log's Copy* copies an entry's text, or what was heard when the text is empty. The text is read
  when the effect is performed and goes straight to the platform's clipboard; it never appears in a window's value,
  an effect's `Debug` output or a diagnostic. `NotCopied` records a diagnostic and changes nothing else.
- **About** (ruling A14). `windows/ThirdPartyNotices.md` is compiled into the executable and cut by its own
  level-two headings (skipping any inside a fenced block), so the app and the file beside it cannot disagree. Each
  section is a row; the line under each row (what the section holds) lives in `src/screens/about.rs`, keyed by the
  file's section titles and held to them by a test (ruling A26). View puts that section's whole text in the value.
  The file is cut once, when the app starts, and the app thread lends the cut through `Facts`, so the main window's
  value, made again for every event, neither scans the file nor copies a notice.
- **The keyboard layout is a fact read on the UI thread** (ruling A12). `Keyboard::lock_key` and `key_name` answer
  for the calling thread's layout, so the composition reads the lock key and the name of every valid key code in
  one call on the UI thread (`start_keyboard`, and `read_keyboard_layout` whenever the main window or setup opens
  or comes forward) and sends it to the app thread as one fact, replaced whole. Values are built from that fact
  alone, a key just recorded has its name at once, and a recorded binding is checked against the lock key last
  read. A key the layout does not name is shown by its code. A layout changed while a window stays open is seen at
  the next opening.
- **The Run Log's times** use the local offset in effect now, read by the shell each time a window comes forward
  and given to `window_shown`, which also reads launch at login again (rulings A17, U17). One offset serves every
  entry.
- **Setup's place is fixed as setup opens.** `window_shown` names the window that came forward. Setup coming
  forward with no place yet in this run (never opened, or finished since) is given the optional steps the facts
  call for at that moment, and keeps them for that setup (`Drafts::setup`): the model's step when the model is
  missing or damaged, or when the store does not have it though the engine has not said so yet; the microphone's
  while Windows blocks it. On a first launch it opens at the welcome; when setup has been finished before and opens
  again because the model is absent, at the first of its optional steps, the model's, then the microphone's (ruling
  A37). The shell calls `window_shown` before the window shows, so nothing done in setup reaches the app thread
  first.
- **Done closes setup** and forgets its place, and then records that setup is finished: if that record cannot be
  written, setup is closed all the same and opens again at the next launch, which is the truth of what is on disk
  (ruling A38).
- **A Run Log retry** transcribes an entry's recording again with the dictionary as it is when the recording
  arrives (no app), and its words are composed with the text rules as they are when its text arrives, in plain
  style with no cursor context. Deleting the entry, or clearing the log, drops the retry's stream, which cancels
  it: nothing more is recognised for an entry that is gone (ruling A39).

### The platform

Everything Windows gives reaches the composition as one `Platform` value of small parts, each a trait with one
owner: `capture` (the core's `AudioCapture`), `microphones` (the device list and its changes), `insertion` (submit
and `wait_idle`, shared by the session's port and quitting), `front_app`, `keyboard` (the hook: start, bindings,
recording, status, `system_interrupted`, `lock_key`, `key_name`, stop), `system` (lock, disconnect, log-off,
sleep), `login`, `transport` and `free_space` (the download's), `speaker` (Run Log playback), `pages` (Windows'
Settings pages), `look` (the desktop's look, ruling A4) and `clipboard` (copies the user asks for, ruling A6).
Joins between two adapters (the shell's session facts and integrity readings feeding the hook's probe and the
inserter's `SystemFacts`, and the one injected-event tag) are made inside the Windows assembly,
`sorello_app::windows`, and never cross the seam. The Windows assembly is compiled only for Windows and is proved
only as far as it compiles.

**The simulated platform** (ruling A10) lives behind the `simulated` feature: `simulated(models) -> (Platform,
Simulation)` fakes every part on any system: a microphone that plays given samples in 10 ms pieces, an inserter
that composes with a given cursor context and records what it pasted, a keyboard whose presses reach the session as
the hook's would (holding an armed recording until a test answers it, naming keys from a table the test fills, with
a lock key the test moves; ruling A13), and a download transport that serves the pinned files from a folder.
`start_with_recogniser` starts the app as `Sorello::start` does but for the recogniser made of each loaded model,
so a test can wrap the real model to make it panic, which the pinned model never does on demand. Only
dev-dependencies and developer executables turn it on (the `simulated` rule check).

### Joins

- **Speech.** The engine's loader opens the installed model through `ModelStore::open` (missing: `ModelMissing`;
  damaged: `ModelCorrupt`; anything else: `LoadFailed`), loads it with the app's options, and gives the dictionary
  store the model's tokenizer. The session's speech port reads the app in front when a stream opens, takes the
  dictionary's snapshot for it, and opens an engine stream.
- **Readiness.** The engine's readiness goes to the app thread, which keeps it for the status and forwards it to
  the session. A download that installs the model prepares the engine at once; an engine that finds the model
  missing or damaged makes the download look again, so setup and General offer it. A damaged model nobody is
  downloading is `ModelStatus::Damaged` with the pin's size (ruling A19). A model the engine lost to a recogniser's
  panic is `Failed(Stopped)` whatever the download says (ruling E27), and Retry prepares it afresh.
- **Text rules.** `sorello_persistence::text_rules(settings, macros)` builds the rules; the composition gives the
  session a frozen copy at launch and after every change to the settings or the macros.
- **Shortcuts.** The stored bindings are validated with the UI thread's lock key; refused ones run on the fallback
  and their problems are shown in Shortcuts. Triggers go to the session through `SessionHandle::trigger`, Escape
  through `escape`. A system interruption triggers `SystemInterrupted`, then `system_interrupted` on the hook.
- **Drawing.** The session's view port queues each `SessionView` to the app thread, which maps it to the pill's
  value (a pure function, `pill_value`) and the state line. The level goes from the session's level port straight
  to the pill's `LevelFeed`.

### Threads

The UI thread (Rune's) runs the event loop, starts the hook and reads the keyboard layout. The app thread owns the
settings and macro stores and every fact the windows show, performs every store write, and is the only caller of
the `Surface`. The session, the engine, the Run Log's writer, the download and each adapter have their own. Every
callback the composition registers queues to the app thread or the session and returns; only the hook's Escape
waits, at most 50 ms. Nothing on the UI thread does file or network work.

### The shell

`sorello_app::shell` runs Rune's event loop and everything drawn on it, on the UI thread, on Windows and, over the
simulated platform, on a Mac (Rune runs on both). Rune does the windows, the overlay, the tray and single instance
(ruling U8); Rune's own global-shortcut hook is not used, because it runs on the UI thread.

- **The pill** is three overlays: one that draws and lets every click through, and Stop and Cancel, each a small
  window of its own that takes clicks without taking focus, placed from the frame `PillMotion` gives (ruling U11).
  Rune's region input, which installs a global mouse hook, is not used. Everything the two buttons do can also be
  done from the keyboard, because whether such a window takes clicks on Windows is unproven. Their windows are
  hidden within a frame of the pill changing (ruling U16).
- **Which monitor.** The pill reads the monitor of the window in front when it comes out of hiding and when a new
  dictation starts listening, and otherwise stays where it is. When no window is in front, or its monitor cannot be
  read, the pill stays on the monitor it last used (the primary, if it has used none). An overlay whose monitor is
  no longer listed goes on the primary monitor.
- **One overlay exists from the start** (ruling A34). Rune lists the monitors only through a window it has made,
  and a launch at sign-in opens none, so the Stop control's overlay is made, hidden, when the loop starts and is
  kept. Rune then knows the monitors before the first dictation, and has said whether the GPU can draw an overlay.
  It costs a hidden window and a graphics device from sign-in on, and it makes Rune start its GPU warm-up at every
  launch, which ruling A33's wait at quitting then covers too.
- **If the overlay cannot be made** on the GPU (no Direct3D 12 with DirectComposition), the three are made again on
  Rune's CPU renderer; if that fails too, dictation still works and the tray icon is the only sign of it (ruling
  U12). The shell checks at each pill value; since the Stop control was made at the start, even the first pill is
  drawn on the renderer that works. A hidden pill gives back its window and GPU surface after 60 s.
- **The tray icon** is `rune::Tray`. Left click, right click and the keyboard all open its menu (ruling W5). The
  menu's rows are made again each time it opens; no row carries a dictation's text. The icon is the mark, its dots
  dark on a light taskbar.
- **Windows.** The main window and setup. Closing a window never quits; only Quit in the tray menu does.
- **The loop returns** (ruling A30). Rune's default quit ends the process from inside the loop, without returning
  from it. The shell asks Rune for an orderly exit (`rune::orderly_exit`) before the loop runs, so that
  `Sorello::quit` runs after it (below). Rune's own quit comes first: it hides and removes the windows, the
  overlays and the tray icon, the loop returns, and Rune then waits up to 10 s for the GPU warm-up threads it
  started; if they have not finished by then, Rune ends the process itself without returning, and the quit
  sequence does not run (ruling A33: the same loss as when Windows ends the session, accepted).
- **No flags for Rune.** The shell gives Rune an empty command line, so the app takes none of Rune's flags, and
  with arguments given Rune reads none of its flags from the environment either (`RUNE_INSPECT_SOCKET` among them).
  Developer executables, and only they, reach Rune's app before its loop runs: `Shell::run_with(app, first,
  extend)`, compiled only with the `simulated` feature, hands it to `extend`, which can add a window of its own and
  Rune's flags.

### Quitting

`Sorello::quit` runs once Rune's loop has returned (the shell, above), in this order, every wait bounded (rulings
A8, W12, A24, A30):

0. Stop the keyboard hook, so a quitting app swallows no key.
1. `session.shutdown()`, then wait for the session thread at most `SESSION_AT_QUIT` (8 s): the paste under way is
   recorded if its outcome comes within `PASTE_AT_QUIT` (5 s).
2. Wait for the inserter to go idle at most `INSERTER_AT_QUIT` (4 s), so the paste's Enter is pressed and the
   clipboard is put back: after a paste's outcome the insertion adapter's worst path still holds about 3.4 s.
3. Flush the Run Log at most `RUN_LOG_AT_QUIT` (5 s), so the entry recorded in step 1 reaches the disk.
4. Cancel the download without waiting; what it fetched is kept for the next run.
5. End the app thread, at most `APP_THREAD_AT_QUIT` (1 s).

`QuitReport` says which waits ended within their bounds, and each miss is also a diagnostic. The order matters:
flushing the Run Log before step 1 has returned can miss the last entry, and waiting for the inserter before the
session has shut down lets the session go on inserting dictations that finish transcribing meanwhile.

**How long.** With nothing pasting, a few milliseconds. The bounds add up to 18 s (8 + 4 + 5 + 1). On the insertion
adapter's worst path that still finishes, about 8 s; with a paste that never answers, about 9 s. Before it, Rune's
own quit can wait up to 10 s for its GPU warm-up threads (the shell, above).

**An inserter that overruns its wait is never dropped** (ruling A24): its own teardown could wait about 9.6 s more
on a hung clipboard owner, so `quit` keeps one count on it for good and the process exits. What is lost then is
this and nothing else: the clipboard is not put back and keeps the dictated text; an Enter that follows the paste
may not be pressed; text held by delayed rendering that nothing has read yet is gone from the clipboard; and if the
paste's outcome had not come within 5 s, the paste may or may not happen and the Run Log has no entry for it.

**When Windows ends the session** (log-off, shutdown, restart; ruling A25), the app does nothing of its own in v0.
Rune answers the end-of-session messages itself and has no hook that reaches the app: inside `WM_ENDSESSION` it
runs its own quit for at most 3 s, and the loop returns and the quit sequence starts only after that message has
been answered, when Windows may end the process at any moment. So the sequence may be cut short anywhere, or not
start. Nothing is lost by that unless a paste is under way at that moment: every store is written when it changes,
a Run Log entry when it is recorded, and a download resumes from its bytes. A paste under way may lose what is
listed above. Running the quit inside `WM_ENDSESSION` from the shell adapter's hidden window is the remedy if the
first runs on Windows show a loss that matters; it is not built.

**When Quit is chosen** (ruling A32), the app thread stops the keyboard hook before it tells the windows to go, so
nothing pressed while Rune takes its windows down (up to about 10 s, the shell above) reaches the session or is
swallowed; step 0 stops it again, which is harmless. While `Sorello::quit` runs, the windows, the pill and the tray
icon are already gone and keys reach other apps as usual. A paste already under way still lands in the window it
was going to. **If Rune ends the process itself** before the loop returns (ruling A33), none of the sequence runs,
with the same loss, and the same acceptance, as when Windows ends the session.

### The developer executables

Three executables are never packaged and may print (ruling A11): `sorello-snapshots` (every pill state and screen
to PNG), `sorello-transcribe` and `sorello-sim`. The `never-packaged` rule check keeps them out of the shipped
executable's graph, and `make app` builds `-p sorello` alone.

`sorello-sim [--data <folder>] [--models <compat dir>] [--golden <dir>] [--inspect-socket <path>] [--seconds <n>]`
runs the real composition and the real shell on a Mac over the simulated platform, with a control window of its own
in the same Rune app (`Shell::run_with`). The control window stands in for the rest of a Windows desktop: keys
pressed in it are what the hook would report (Control held is Hold to Talk, Option is Tap to Toggle, Escape is
Escape, and an armed shortcut recording takes the next key or modifiers pressed there, by the scan code the same
key has on Windows); a picker chooses which golden clip (`<golden>/audio/*.wav`) the microphone plays in real time;
its text box is the window in front, whose text around the caret is the insertion context and into which what the
inserter pastes is put; switches block the microphone, make the window in front elevated, and turn animation
effects off, a contrast theme on and the taskbar light. Without `--data` the data folder is a new one under the
system's temporary folder, removed at the end, so the run starts with setup; the simulated download serves
`--models` (default `SORELLO_MODEL_DIR`) at disk speed. `--inspect-socket` opens Rune's inspector on an owner-only
Unix socket at that path, in a debug build only: a local tool reads the windows' trees and pixels and gives them
input through it, and nothing leaves the machine. Diagnostics go to standard error. It does not show Windows, the
global hook, WASAPI, the real clipboard and paste, Windows' fonts and DPI behaviour, or anything about speed, and
it says so in its own footer.

`sorello-transcribe --model <compat dir> [--tier] [--precision] [--threads] [--dictionary] [--stages]
<file.wav>...` transcribes 16 kHz mono WAV files of at most 1 GiB (32-bit float, or 16-bit PCM read as the value
over 32,768; ruling T1) through one `Engine` stream each, appended in 100 ms pieces as the
microphone delivers them, with the app's chunking, joining and dictionary casing and no text rules, and the app's
options as defaults. It opens the export against the pin the app carries. Standard output holds each file's text on
one line; standard error says how the engine runs and how fast. It is the first thing to run on a Windows machine,
to prove the engine there.

## 11. Privacy and security invariants

A reviewer checks every change against these. The rule checks (section 2) catch the obvious mistakes; they do not
prove the invariants, and review does.

1. **One connection: the model.** Sorello opens a network connection only to download its speech model, only when
   the user presses Download or Try Again, and never again once the model is installed. There is no update check,
   no telemetry and no crash reporting. The request sends nothing about the user, the PC or what was dictated: the
   server learns the address the request came from, which files of the pinned model were asked for (and from which
   byte), and the app's version in `User-Agent: Sorello/<version>`. Nothing downloaded is used before every file
   matches its pinned size and SHA-256. WinHTTP is called from one file, `sorello-win-shell`'s
   `src/win32/winhttp.rs`; no other source opens a connection or turns on a networking API, and no source names a
   host: the address is in `windows/Models/model.lock.json`. **The UI framework's variables leave the app's own
   environment before it starts** (ruling A29): Rune reads about 130 `RUNE_...` variables in any build, one of
   which opens a loopback connection and another writes a file where it points. So the first thing `run` does is
   remove, from its own process environment, every variable whose name begins `RUNE_` (in any case, as Windows
   compares names) and `OTEL_EXPORTER_OTLP_ENDPOINT`, reading the environment again until none is left, and then
   set `RUNE_PERF=0`; if any of that fails, the app does not start. The one exception is Rune's own hand-over
   between two copies of the app, `RUNE_INSTANCE_HANDED`, kept only while it holds a process id, whose whole effect
   is a bounded wait for that process. Which names go is a pure rule in `sorello-app` (`framework_variables`),
   tested on a Mac. So nothing in the user's environment can make the app open a socket or write outside its data
   folder; the model's download is its only connection.
2. **No content in logs.** Diagnostics go through `Diagnostics`, whose events are names and numbers (section 3,
   "Diagnostics"). Nothing in the shipped graph prints or logs; only the developer executables print, and the
   `sorello` executable's non-Windows `main`, which says it is a Windows program. **The packaged app's diagnostics
   go nowhere** (ruling A9): its sink drops every event, and nothing is kept on disk in any build. A debug build of
   `sorello` writes each event's `Debug` to standard error, one line in one write, so the first runs on Windows can
   be watched with `sorello.exe 2> file` (ruling A20). That sink is made in one file,
   `sorello-app/src/windows/diagnostics.rs`, the one place in the shipped graph the `print` rule allows printing,
   and only inside items under `cfg(debug_assertions)`. Every event that reaches it (the session's, the app's, the
   stores' and each adapter's) is enums, ids and numbers, so no line carries content. The keyboard adapter has no
   mode that prints or records key events, in any build (ruling W18).
3. **What is written to disk.** In the data folder: settings, macros, the dictionary, the model, and the Run Log,
   which is the only place Sorello keeps audio and transcripts, and only while "Keep a Run Log" is on (the
   default). Besides those, only the stores' temporary files and a file moved aside because it could not be read.
   In the registry: the Run value for launch at login, which holds the executable's path. Nothing else. Clearing
   the Run Log deletes its own files and makes the session forget the last dictation. What a destination app, a
   backup or a clipboard manager keeps is outside Sorello's control.
4. **Text read from other apps.** UI Automation is used to read 16 UTF-16 units on each side of the cursor in an
   eligible field (never a password field, never one belonging to Sorello), and only during an insertion. What is
   read is held in memory for that transaction and then released. The app in front is read by its executable's
   path, which is used to read its name and never logged; window titles are never read.
5. **The clipboard.** The snapshot of the user's clipboard lives in memory for about a second, and at most until
   the restore. A restored clip carries the formats that keep it out of clipboard history and cloud sync, so it is
   not listed twice (ruling W8). The dictated text written for a paste is kept out of history while it waits to be
   restored over; text left on the clipboard for the user, and the copies the user asks for, are ordinary copies
   (ruling A6).
6. **`Debug` output** (ruling P1) never shows audio samples, clipboard contents or text read from another app: a
   type that holds any of these prints how much there is. Dictated and composed text may be shown, because tests
   need it, and the app formats none of it.
7. **The microphone** is opened only for a dictation the user started. Sorello never asks Windows for access and
   never changes the privacy setting (ruling W1). Audio stays in memory until the Run Log writes it.
8. **Input Sorello posts** is only the paste (Ctrl+V), Enter after a paste, and the menu mask key, each tagged
   (ruling W17). Nothing is posted into a window that runs elevated (ruling W9), and Sorello never brings a window
   forward.
9. **Fixtures and tests** contain only synthetic audio (`say`) and invented text. No committed file holds a path of
   anyone's machine (ruling B6).

## 12. Build, identity, the model's pin and notices

Everything is built and checked on a Mac with Apple silicon; `windows/README.md` says how to set it up.

- **Targets** (ruling B1): `aarch64-pc-windows-gnullvm` and `x86_64-pc-windows-gnullvm`, linked with llvm-mingw. No
  Microsoft files and no licence to accept. Every cross-compile setting (linker, `dlltool`, the C compiler and
  archiver for build scripts, `windres`) is derived by the Makefile from one variable, `LLVM_MINGW`, the
  toolchain's folder, so no path of anyone's machine is committed (ruling B6).
- **Linking** (ruling B5): Windows executables link the C runtime's startup code and the unwinder statically
  (`+crt-static`), so nothing ships beside the `.exe` but its notices; release builds are stripped of debug
  sections. The x86-64 build is for the baseline instruction set (ruling E17).
- **`make check`** runs the rule checks, `cargo fmt --check`, clippy with warnings denied for the Mac and both
  Windows targets, every test on the Mac in a debug build, then, when both
  `SORELLO_MODEL_DIR` and `SORELLO_GOLDEN_DIR` are set, the engine and kernels' tests in release against them; then
  Rune's own pin check (ruling B4) and that `ThirdPartyNotices.md` is current. Every change passes it.
- **`make app`** builds `build/<target>/Sorello Dev.exe` (or `Sorello.exe` with `CHANNEL=release`) for both
  targets, by name alone so no test-only feature can reach it, and checks each with `scripts/check-exe.py`: the GUI
  subsystem, all four resources, the file name its version information gives, no debug sections, and no DLL that
  would have to ship beside it.
- **The executable's resources** (ruling W6) are built by `crates/sorello/build.rs` with llvm-mingw's `windres`:
  the manifest (`asInvoker`, Windows 10 and 11, per-monitor DPI awareness v2, long paths, Common Controls 6), the
  icon and the version information. A build without them is refused, because Windows would treat it as DPI-unaware.
  The icon (ruling U4) is Sorello's existing mark, made into `resources/sorello.ico` from the Mac app's
  `Resources/AppIcon.icns` by `scripts/make-icon.py`; no new artwork.
- **Rune** is pinned at one revision of its `dev` branch, with `rune-kit-core` (default features off) from the same
  revision and Rune's five patches repeated in the workspace manifest, because Cargo does not inherit a
  dependency's patches (ruling B4). A cold build of Rune takes about six minutes per target (ruling B7).
- **Identity** (ruling W3): two channels, chosen at build time, each with its own executable name, data folder and
  AppUserModelID (section 7, "The shell"). They are kept for good once published.
- **The model's pin** (ruling M1) is `windows/Models/model.lock.json` (section 5). Changing the model is the
  owner's decision.
- **Notices.** `scripts/notices.py` writes `ThirdPartyNotices.md` from what the executable is built from: every
  crate it reaches on either Windows target with the licence files the crate ships, the Rust standard library, the
  runtime llvm-mingw links in, Rune's notices and fonts, Urbanist, and the speech model's notices. The model's
  notices are the publisher's own, `NOTICE` and `LICENSE` from the root of the model's repository at the pinned
  revision, kept in `windows/Models/notices/` with the revision they were copied from (`REVISION`); the script
  refuses to write or pass the notices when that revision is not the pin's, so a pin cannot move without its
  notices (ruling M5). The Mac app's model notices describe the Mac's Core ML export and are not used. `make app`
  puts `ThirdPartyNotices.md` and the Rust toolchain's standard-library notices beside each executable; About shows
  the same file (section 10).
- **Not in v0:** an installer and code signing. `make app` builds unsigned executables; publishing one is the
  owner's decision.

## 13. Testing and verification

**The standing rule: nothing is described as working on Windows until it has run there.** No Windows machine or VM
was used to build or check v0 (ruling B2). So the Win32 code is proved only as far as it compiles for both targets
and as far as its decisions are pure and tested on the Mac, which is why the Win32 halves are kept thin.

- **Contract tests** live in `crates/<name>/tests/` and use only the public API; they assert what a caller can
  observe. Rust's own test framework, no other.
- **Shared vectors.** `Tests/Vectors/number-vectors.json`, `dictation-vectors.json`, `dictionary-vectors.json` and
  `chunking-vectors.json` hold `sorello-text`, `sorello-dictionary` and `sorello-chunk` to the Mac's behaviour; the
  tests read them where they are and never copy them. A change to them, or to the Mac contract's behaviour, is a
  change to the Windows app too.
- **The session** is tested with the core's fake ports and a manual clock; the adapters' portable halves with fakes
  of their system traits and the core's real handles; the composition over the simulated platform
  (`crates/sorello-app/tests/`), whole dictations included.
- **The engine and the kernels** are compared with the golden data bit for bit (section 5). Tests that need the
  model read `SORELLO_MODEL_DIR` (the pinned model's `compat/` folder) and tests that need golden data read
  `SORELLO_GOLDEN_DIR` (ruling M2). Without them a test says loudly that it was skipped, and with
  `SORELLO_REQUIRE_GOLDEN=1` it fails instead. Debug builds skip the engine's long clips and its
  scalar-against-NEON comparison, so the golden pass runs in release. The golden data is outside the repository;
  `docs/engine/README.md` describes it: Kea-B 0.1 only, from the reference engine at its AVX2 tier, 14 synthetic
  clips (rulings M4, E15).
- **Platform maths.** Where a crate calls the C runtime's maths (design, chunking), each use is listed with how to
  check it on Windows (ruling U7), and `sorello-design`'s `tests/platform.rs` compares 4,444 values with the Mac's.
- **The look** is checked in the snapshots (section 9).
- **The rule checks** have their own cases (`check-rules.py --self-test`).

**What only Windows can show** is in `windows/VERIFICATION.md`, check by check, under the numbers the code and this
document cite, with a first-run order for a fresh Windows 11 machine: `sorello-transcribe` first, to prove the
engine, then the app. It includes, among others: the keyboard hook and its timing, capture and the privacy denial's
HRESULT, the paste, the clipboard and its history formats, UI Automation reads, the pill over other apps, DPI, the
tray, launch at login, the model download over WinHTTP, playback, ending the session, the manifest being honoured,
and every x86-64 run (the kernels' tests with and without `+fma,+sse4.1`, the engine's whole suite, and the hash
tests of the tables built with the C runtime).

## 14. Provenance

- **From the contracts.** Sorello for Windows is written from this document and the Mac contract. The Mac app's
  Swift code is Sorello's own and was read to learn its behaviour; the Rust is written new, in Rust's idiom, not as
  a transliteration. The shared test vectors are the bridge between the two.
- **The engine.** The three engine specifications in `docs/engine/` were written by reading LocalFlow's Linux
  engine, a different application by the same author, to learn the model's file format and arithmetic, and
  describing them in our own words. The engine is written from those specifications; no LocalFlow code, structure
  or comments are copied. That engine's outputs, recorded at fixed points on synthetic clips, are test data kept
  outside the repository.
- **No other dictation app's code** is copied, including the macOS app Sorello replaced.
- **Windows behaviour** was learned from Microsoft's documentation and samples; where the documentation is silent
  (the clipboard's sequence number after synthesized formats, the hook's report of keys Windows simulates), from
  published conformance tests and what other developers observe. Each such fact is a row in `VERIFICATION.md`. No
  code is copied from any of them.
- **One outside framework:** Rune, for the UI (section 2). The other outside crates are listed in section 2.
- **Assets.** The icon is made from the Mac app's icon; Urbanist comes from `Resources/Fonts`; Inter is Rune's. The
  model's notices are its publisher's.
- **Notices** for everything the executable contains are in `ThirdPartyNotices.md` (section 12).

## 15. Known limits of v0

- **It has not run on Windows.** Every Windows behaviour in this document is designed and, where pure, tested on a
  Mac; none is known to work until `VERIFICATION.md` has been worked through. The x64 executable has run on no
  machine.
- **First run.** v0 is unsigned, so SmartScreen warns before it runs, and Windows 11's Smart App Control, where it
  is on, does not let it run at all. There is no installer.
- **Speed on x86-64.** The scalar tier at the baseline instruction set; estimated real-time factor 0.25 to 0.8,
  unmeasured. The encoder's per-step thread starts cost more on Windows than on the Mac (ruling E30).
- **The Run Log's times** use one UTC offset for every entry, the one in effect when the window came forward, so an
  entry from the other side of a daylight-saving change shows an hour off; with no offset read, times are UTC
  (ruling A17).
- **No "Other App…"** in the Dictionary: a word can be limited only to an app dictated into during this run, or one
  an entry already names (ruling A22).
- **Failed writes** are said only in the Dictionary's add card and the macro editor (ruling A23).
- **The pill waits behind the app thread.** Its values are made on the app thread, behind whatever that thread is
  doing: a store write held up by another program can delay one by up to the short patience (0.63 s). Rebuilding
  every window's value with every store at its limit takes under 2 ms, so the values themselves cannot (ruling A40;
  `VERIFICATION.md`, AP1).
- **Quitting** with a paste under way that overruns its bounds, or Windows ending the session during a paste (when
  the quit sequence does not run at all), can leave the dictated text on the clipboard instead of the user's
  earlier clip, skip a trailing Enter, or lose the Run Log entry (rulings A24, A25). If Sorello is killed between a
  paste and its restore, the earlier clip is lost.
- **The keyboard.** A key held while the hook was lost, or past 1.5 s while the hook could not see its repeats, can
  read as a fresh press and stay down in the app in front; with Filter Keys' repeat delay above 1.5 s, a held key's
  first repeat is a fresh press. A keyboard layout changed while a window stays open is seen at the next opening
  (ruling A12).
- **Microphone access** is learned only when a dictation opens the microphone; that Windows reports a privacy
  denial as `E_ACCESSDENIED` is unconfirmed.
- **The download** treats a body that ends early as a dropped connection and resumes, rather than trusting the
  transport's promise that a clean end means the whole message.
- **Launch at login** reads Windows' Startup apps value, whose meaning is undocumented.
- **Text** with Unicode scalars assigned after Unicode 16.0, and 35 private-use scalars, can be fitted or matched
  differently from the Mac.

## Appendix: Decisions

The decisions the code cites by number. Each says what was decided and why. Where a later decision changed an
earlier one, both numbers give the rule as it now stands. "Provisional" marks a choice the owner may still change.
Parts 1, 2 and 3 are the engine specifications in `docs/engine/`.

### The model (M)

- **M1. The pin.** The Windows app pins `audeolabs/kea-b-0.1` on Hugging Face at revision
  `599307ecead5df505a148934484e478197b8f9ac` and reads the files under `compat/` as they are: `export.safetensors`
  (105,299,804 bytes, SHA-256 `ec05526ed7aa7c742ee970c09724b1b8ccfaef6eb10f2ff1a11b031e9dfc4995`), `manifest.json`,
  `tokenizer/tokenizer.model`, `tokenizer/tokenizer.vocab` and `tokenizer/vocab.txt`, in the format
  `parakeet-binary-v1`. No conversion and no second copy hosted anywhere. It is the export Sorello's Core ML bundle
  for the Mac was made from, so both apps run the same weights.
- **M2. The model in tests.** Tests that need the model read `SORELLO_MODEL_DIR`, the pinned model's `compat/`
  folder, and are skipped loudly when it is unset. The model is never in Git.
- **M3. One format in v0.** The model repository's newer format (`keab-8bit-v1`, `bundle.safetensors`, an INT8
  decoder) and Kea-T are not in v0, and `sorello-model` refuses any format but `parakeet-binary-v1`. The knowledge
  of tensor names and encodings is kept in one module of the engine, so another layout can be added without
  touching the rest.
- **M4. `rajb3/kea-b` is Kea-B 0.0**, a different, older model in the same format. A specification written against
  its header describes the format correctly, but anything numerical (golden data, worked examples from real
  weights) comes from Kea-B 0.1.
- **M5. The model's notices are the publisher's own**: `NOTICE` and `LICENSE` from the root of the model's
  repository at the pinned revision, kept in `windows/Models/notices/` with the revision they were copied from.
  `scripts/notices.py` refuses to write or pass the notices file when that revision is not the pin's, so the pin
  cannot move without its notices. The Mac app's model notices describe its Core ML export and are not used.

### The engine (E)

- **E1. Arithmetic.** The engine computes what the reference engine (LocalFlow's Linux engine) computes for Kea-B
  0.1, so that engine's output is the oracle the tests compare against. Only that arithmetic exists.
- **E2. A chunk is recognised at its own length**, never padded to 15 s. 15 s is the Core ML engine's limit, not
  the model's. The front end's own minimum length (480 samples) applies.
- **E3. Text assembly follows Sorello's Swift engine**, not the reference engine's daemon, wherever the two differ
  (the daemon removes a space before punctuation; Sorello does not), so the same dictation gives the same text in
  both of Sorello's apps. The shared vectors pin it.
- **E4. `logf`.** The engine carries its own implementation, the unfused evaluation in part 1, 4.5, so the features
  do not depend on a C runtime.
- **E5. Limits.** One recognition takes at most 240,000 samples (15 s). A tensor file whose header has a duplicate
  key is refused.
- **E6. The decoder keeps the reference engine's frame-position rule in the encoder projection** (part 3), because
  the reference engine's bits depend on it.
- **E7. Cancellation is cooperative and prompt.** The engine checks a cancellation flag between chunks, between
  encoder blocks and at each decoder frame.
- **E8. Bias bonuses use a fixed table of ln(d)** and a 256-token phrase limit (part 3), so they do not depend on a
  C runtime's `log`. The table belongs to `sorello-dictionary`.
- **E9. One implementation of each transcendental function**, in `sorello-kernels`, used by encoder and decoder.
  Where parts 2 and 3 both define `exp` or `sigmoid`, they are the same function bit for bit.
- **E10. Sounds-like spellings are not in v0.** The bias graph is built from the entries' own text only.
- **E11. A cancelled recognition is an error of its own** in the engine's error enum, and discards any tokens
  already decoded for that chunk.
- **E12. The loader may be stricter than the reference engine** where that cannot reject the pinned file: manifest
  paths are checked by a portable rule (no absolute path, no `..`, no backslash, no drive letter), each 1-bit
  scale's shape is checked, and a vocabulary that is not an array is refused.
- **E13. The activation precision is a parameter with two values, `I8x1` and `I8x2`.** Kea-B 0.1 was trained with
  the one-component rounding; the reference engine's default is two. The reference engine computes both, golden
  data exists for both, and on all 14 golden clips they give the same tokens and text. The engine implements both
  from the specification and proves both against the reference. The app's default is `I8x1` (provisional): it is
  the trained rounding and half the integer work. No other precision exists.
- **E14. Tiers in v0 are scalar and NEON.** AVX2 code could not be executed where v0 was built and checked, and
  SIMD that has never run is not shipped. So there is no AVX2 code in v0, and the x86-64 build uses the scalar
  kernels. The kernels' interface and tests are built so that an AVX2 tier can be added without touching the
  engine.
- **E15. The golden data** comes from Kea-B 0.1 only, recorded from the reference engine at its AVX2 tier, built
  with rustc 1.98.1. That engine's three tiers and its thread counts give byte-identical output, so the scalar
  reference has one target. It is kept outside the repository; tests read it through `SORELLO_GOLDEN_DIR`.
- **E16. The decoder specification's values are confirmed by the reference engine**: part 3, 10.6's start-step and
  projection values, computed from the document alone, equal the reference engine's recorded values bit for bit.
- **E17. The x86-64 build is compiled for the baseline instruction set in v0**, so it runs on every x86-64 PC
  Windows 10 runs on; the kernels carry their own exact fused multiply-add and round-to-even there. It is slow (an
  estimated real-time factor of 0.25 to 0.8). Compiling for AVX2 and FMA, or adding a tier, is the first x86-64
  speed step once an x86-64 machine can run the tests.
- **E18. After a preparation that found no model**, the next attempt goes straight to its outcome without
  announcing "preparing" first, so a status that says the model is missing does not flicker.
- **E19. Changing a shared crate.** When several changes to `sorello-kernels` or `sorello-engine` are under way at
  once, each keeps the crate compiling at every step (whole functions, built before moving on) and does not edit
  another's files to make its own build pass.
- **E20. A dictation never waits behind more than one chunk of another stream's work.** One model thread; within a
  stream, arrival order; between streams, a chunk at a time in turn, so a Run Log retry of a long recording cannot
  hold a live dictation up. There is no exception (E26): every turn recognises at most one chunk, a finishing turn
  included.
- **E21. A panic in the recogniser does not kill the engine.** The stream being recognised is answered with a
  failure, the model is dropped and readiness becomes failed, waiting streams are answered as for a failed
  preparation, a diagnostic records it, and a later `prepare` loads the model afresh. A panic in a caller's
  callback is the caller's bug and is not caught.
- **E22. What the tiers promise about NaN.** Every tier gives the same bits for every result that is not a NaN, and
  a NaN wherever another tier gives one. A NaN's sign and payload are not promised: Rust leaves them unspecified,
  ARM and x86 choose differently when two NaNs meet, and nothing reads one. No test pins the order of a commutative
  operation's operands.
- **E23. A dense product over no inputs (`K = 0`) is `+0 + bias`**, so a bias of `-0` gives `+0`. Part 2 says so.
  The engine never has `K = 0`.
- **E24. A binary matrix is at most 132,104 inputs wide** (`sorello_kernels::binary::MAX_COLS`), the widest at
  which its dot products still convert to `f32` exactly; `BinaryMatrix::new` refuses a wider one. The model's
  widest is far below it.
- **E25. Audio whose features are not all finite is refused** with the error a non-finite sample gets
  (`NonFiniteAudio`: a sample that is not finite, or samples so large that the features computed from them are
  not), before the encoder runs and with nothing recorded. It takes samples near 1e19, which no capture produces.
  This is the engine's one departure from the reference engine, which let the subsampling's `RELU` turn such
  features into zeros and answered with words. Part 1, 4.7 says so. Wherever the features are finite the engine is
  bit-identical to the reference.
- **E26. E20 has no exception.** `sorello-chunk` ends a recording in steps: `Transcription::end` gives a
  `Finishing`, whose `step` calls the recogniser at most once and answers `More` or `Done`; `finish` remains as the
  loop over them, so the chunks, the seams and the text are unchanged. A recording in which no speech was heard no
  longer holds another stream's dictation for its whole length.
- **E27. A model lost to a recogniser's panic says so**: readiness fails with its own value
  (`PrepareFailure::RecogniserPanicked`, the core's `EngineFailure::RecogniserPanicked`), not as a failed load, and
  the app shows it with Retry.
- **E28. Loading the model may use every core** (the decoder's table is built on `available_parallelism` threads);
  `ModelOptions::threads` bounds a recognition only.
- **E29. The decoder's six matrices are packed once at load** (`sorello_kernels::dense::PackedMatrix`), in strips
  of columns, and on AArch64 held in binary16 where every value is exactly a binary16 value (part 3, 2.3 allows
  it). The layout is the kernel's own business and moves no bit. It is what makes the decoder fast: measured on an
  Apple M-series Mac, a 15 s window decodes in about 21 ms with NEON (51 ms before) and 67 ms scalar (139 ms
  before).
- **E30. The encoder's thread pool spawns scoped threads per step in v0.** Measured on an Apple M-series Mac: 826
  splits and about 4,100 thread starts per chunk at 6 threads, costing 30 to 45 ms of a 270 ms chunk; on Windows,
  where a thread costs more to start, perhaps far more (an estimate). A persistent pool needs `unsafe` or a
  restructuring of every stage's split, and could not be timed on Windows for v0; it is the first item of the speed
  work after v0, ahead of AVX2.
- **E31. Speed is never measured at lowered priority.** A tool that starts processes at low priority made the same
  binary run 25 times slower on a busy machine. Timing runs are short and run directly, and report the fastest and
  the median of several, with the load; a figure taken otherwise is void.
- **E32. What the engine gives for speech followed by silence is not yet compared with the reference engine.**
  Every golden clip ends with its words; a real dictation does not, and 200 ms of trailing silence changes how
  one invented name is spelt. Each stage is proved bit for bit on the inputs it is given and the chunking is
  proved against the Mac's, so no difference from the reference is expected; but it is not shown. Golden data
  for clips with silence before and after is to be made when the reference engine can next be run.

### The session (S)

- **S1. One owning thread.** The session thread owns the state, the ports and the timers. Every port call returns
  without waiting on another thread. Adapters report back only through the typed, single-use handle they were given
  (the feeds, the transcript reply, the insertion ticket).
- **S2. Two ways in for a trigger.** `SessionHandle::trigger(trigger, at)` queues and never waits; every caller
  uses it, the UI thread included. `SessionHandle::escape(at) -> bool` queues `CancelPressed` and waits for the
  answer at most 50 ms (false on a timeout or after shutdown); only the keyboard hook uses it.
- **S3. One view of the session for everything that draws.** One sink, `ViewSink`, is given a whole `SessionView`
  whenever it changes: the pill's content, whether there is a remembered text to paste again (the tray menu enables
  Paste Again from it), and what is known of the microphone (A2). A later screen that needs more gets a field
  there, not another sink.
- **S4. A handle dropped without reporting** still ends its dictation cleanly (a starting feed as failed, a
  recording feed as ended, a reply as a failed transcript, a ticket as `Failed(Abandoned)`), and also records a
  diagnostic of its own, so an adapter's mistake is not hidden behind an ordinary failure.
- **S5. Capture failures** are `AccessDenied` (the microphone privacy setting; W1), `DeviceUnavailable` and
  `Failed`. A device that goes away is `interrupted`, whatever took it. A microphone is named by an opaque string
  the capture adapter gave out.
- **S6. The binding types** (W14) are plain values in `sorello-core`, in a module of their own that the session
  does not read: a physical key (scan code and extended bit), the modifier keys with left and right told apart, a
  binding that is a key with modifiers or modifiers alone, and the set of bindings for the three actions. Whether a
  binding is allowed, and matching, belong to `sorello-win-shortcuts`' portable half.
- **S7. Preparing the engine is the composition's business**, not the session's; the session is told the engine's
  readiness. The app in front is read by the composition's speech adapter when a dictation's stream opens; the
  session never holds an app.
- **S8. The notice wording lives in `sorello-core`**, as on the Mac, since only the core knows which notices exist.
  The interface specification's string table agrees with it; where they differ, the worse wording is changed.
- **S9. When inputs and timers are both due**, queued inputs are handled first.

### Windows adapters (W)

- **W1. Microphone access.** Windows gives a desktop app no way to ask whether it may use the microphone, so the
  session has no "awaiting permission" state on Windows. Denial is learned from opening the device and reported as
  a capture failure with its own reason; the UI then shows a notice with a button that opens
  `ms-settings:privacy-microphone`. Sorello never prompts; Windows itself may.
- **W2. Capture.** Shared mode, event driven, one worker thread; our own converter and resampler (pure, tested on
  the Mac), not the audio client's conversion flag. A closed stream ends the recording.
- **W3. Identity.** Two channels, Development (the default) and Release, chosen at build time. Data lives in
  `%LOCALAPPDATA%\Sorello Dev` or `%LOCALAPPDATA%\Sorello`; the AppUserModelID is `AudeoLabs.Sorello.Dev` or
  `AudeoLabs.Sorello`. Once published, these are never renamed.
- **W4. Launching.** A launch by the user opens the main window. A launch at login (`--login`) opens nothing unless
  setup is needed. A second launch brings the first one's main window forward and exits.
- **W5. The tray icon.** Left click, right click and the keyboard all open the menu.
- **W6. The executable's resources** (manifest, icon, version) are built by a `build.rs` in the `sorello`
  executable's crate, with llvm-mingw's `windres`. A build without them is refused, because Windows would treat the
  app as DPI-unaware.
- **W7. An app is identified by its executable's file name**, folded as the dictionary contract says, for every
  app, packaged or not; v0 does not use AppUserModelIDs. A window hosted by `ApplicationFrameHost.exe` is resolved
  to the process that owns its content; if that cannot be found, the app is unknown, never the host. Sorello's own
  process is never reported.
- **W8. The clipboard keeps the Mac's rules.** A snapshot that could not be taken in full is not restored, in whole
  or in part. If nothing reads the text within 1 s of the paste, the snapshot is restored anyway, and the outcome
  is still `inserted`: that word means the paste was posted. What is restored carries the formats that keep it out
  of clipboard history and cloud sync, so the user's earlier clip is not listed twice.
- **W9. A target that runs elevated** is detected before anything is posted, and the text is left on the clipboard
  with its own reason. An integrity level that cannot be read counts as elevated.
- **W10. The modifiers that must be up** before a paste are Ctrl, Alt, Shift and Windows. "The same target" means
  the same window handle and the same process.
- **W11. Remote Desktop's client is an ordinary target.** What a UI Automation provider computes inside its own
  process is outside Sorello's bound; what crosses to Sorello is bounded.
- **W12. Insertion's port** runs one transaction on the adapter's own thread. The adapter is handed a ticket: it
  asks the ticket to compose the text once the destination is known (the text rules run then, exactly once), reads
  from it whether the clipboard is to be restored, and tells it the outcome. v0 has no correction watch, so a
  destination carries no field token. The session never cancels an insertion once it has begun (rule 6), so the
  ticket has no cancellation. On quitting, the composition waits up to 4 s for the inserter to go idle
  (`INSERTER_AT_QUIT`; the adapter can need 3.4 s after a paste's outcome), and never drops an inserter that
  overran that wait (A24).
- **W13. Hold to Talk's default is Left Ctrl and Left Windows held together**, a binding of modifiers alone. Tap to
  Toggle and Paste Again are unset. Provisional.
- **W14. A key is identified by its scan code and extended bit**, so a binding stays on the same physical key when
  the layout changes. The binding types are plain values in `sorello-core`, which does not interpret them.
- **W15. Triggers are queued to the session thread and never wait**, with one exception: Escape waits for the
  session's answer (was something discarded?) because the key is swallowed only then. That wait is at most 50 ms;
  if it runs out, Escape passes through unswallowed and the trigger is still handled. See S2.
- **W16. One reading of a window's integrity level**, in one module of `sorello-win-shell`, answering elevated, not
  elevated or unknown. Each caller applies its own rule to unknown: shortcuts treat it as not elevated (a wrong
  guess must never end a dictation), insertion treats it as elevated (a wrong guess must never lose text).
- **W17. One tag marks every event Sorello injects**, defined once in `sorello-win-shell`; the hook ignores events
  that carry it. When a binding of modifiers alone includes Alt or Windows, a mask key is posted so that releasing
  it opens no menu.
- **W18. No trace of keys.** The app has no mode that prints or records key events, in any build. A lost hook is
  noticed by counting raw-input events, never by reading which key they name. Aids for checking the adapters on
  Windows belong in a developer executable that is never packaged and reports only what was decided (which trigger,
  which outcome), never which keys or what text.
- **W19. The hook's state** is held in a `thread_local!` on the shortcut thread: a low-level hook procedure has no
  context parameter.
- **W20. A panic in one insertion or copy does not stop the inserter's line.** It is caught where the job runs; the
  job's ticket or copy is answered as abandoned (the session's rule for a dropped ticket), a diagnostic records
  it, whatever the transaction's own guards restore is restored, and the next job runs. As for the engine's
  recogniser (E21), a panic is a bug; it must not leave the app unable to paste until it is restarted.
- **W21. No panic unwinds out of a function Windows calls.** Rust ends the process when a panic leaves an
  `extern "system"` function, so a bug in a window procedure, the keyboard hook's procedure, a COM callback or a
  thread procedure would end the whole app, where W20 and E21 cannot reach it. Each such function catches at its
  top, does the least that leaves Windows consistent (the hook passes the key on; a window procedure answers as
  for a message it does not handle; the clipboard errand closes the clipboard and answers nothing, so its caller
  times out), and records a diagnostic that carries no content. A panic is still a bug; it costs one operation,
  not the app.

### The interface (U)

- **U1. Run Log times** ("5 min ago", a date) come from a small pure formatter of our own, English only, given the
  current time as an argument.
- **U2. The Rules screen** is new on Windows: the text-rule switches and the macros together.
- **U3. The pill sits 8 DIP below the top of the work area** of the monitor that holds the window in front, centred
  on that work area. Its lengths are rounded to whole physical pixels at the monitor's scale.
- **U4. The executable's icon is Sorello's existing mark**, made into an `.ico` from the artwork already in the
  repository. No new artwork.
- **U5. The pill's choreography is a pure value in `sorello-design`** (`PillMotion`): told what the pill should
  show, it answers, for any moment, one whole frame to draw. The UI crate draws that value and holds no motion
  state of its own, so every rule of the motion is tested on the Mac.
- **U6. `sorello-design` answers in the work area's own coordinates**, from the work area and the scale. The
  interface's documents follow the crate, not the reverse.
- **U7. Maths functions from the C runtime** (`exp`, `pow`, `sin`, `cos`, `acos`, `hypot`, `log10`) may differ in
  the last bit between the Mac and Windows. In the engine they are replaced by our own (E4, E9). Elsewhere (design,
  chunking) each use is listed in `VERIFICATION.md` with how to check it on Windows.
- **U8. Rune does the windows, the overlay, the tray and single instance.** The pill is a Rune overlay, which sets
  the window styles the pill needs itself. The tray is `rune::Tray`, and the second-launch rule (W4) is
  `rune::single_instance`; both are wired in `sorello-app`. Launch at login is Sorello's own, in
  `sorello-win-shell`, not Rune's. Rune's own global-shortcut hook is not used: it runs on the UI thread.
- **U9. Fonts.** Body text is Inter, which Rune embeds, on Windows as well as in snapshots, so a snapshot made on
  the Mac shows what the Windows app draws. Display text is Urbanist Medium from the repository's
  `Resources/Fonts`. No font is added to the repository.
- **U10. Icons.** Rune's own glyphs where it has one; otherwise the few glyphs v0 needs are drawn as vector paths
  of `sorello-ui`'s own. No icon set is added.
- **U11. The pill's Stop and Cancel are clickable**, each in a small overlay window of its own that takes clicks
  without taking focus, placed from the frame `PillMotion` gives. The pill's drawing window is click-through.
  Rune's region input, which installs a global mouse hook, is not used. Everything the two buttons do can also be
  done from the keyboard, because whether such a window takes clicks on Windows is unproven.
- **U12. If the overlay cannot be made** (no Direct3D 12 with DirectComposition), the pill is made again on Rune's
  CPU renderer; if that fails too, dictation still works and the tray icon is the only sign of it.
- **U13. `sorello-ui` holds views and their values and nothing else**: no thread, no I/O, no handle to the app.
  `sorello-app` holds the Rune `App`, the overlay, the tray and every handle, and is the only crate that joins the
  UI to the session, the engine, storage and the adapters. No `sorello-win-*` crate depends on Rune.
- **U14. While the shortcut recorder is armed**, the shortcuts adapter's own recorder reads the next key from the
  hook, and the UI shows what it reports. The UI's key events are not used to record.
- **U15. The download's size shown in setup** comes from the pin, never from a number in the UI.
- **U16. The pill's Stop and Cancel carry no dictation id**, as on the Mac: they act on the dictation in progress,
  and their windows are hidden within a frame of the pill changing.
- **U17. A disabled "Open at sign-in" has a button that opens Windows' Startup apps settings**, since that is where
  the user turned it off and the only place to turn it back on.
- **U18. The UI's value types follow the crates as built** (four states for launch at login, two pause reasons and
  an unavailable state for shortcuts, a full macro list, a refusal per action), not an earlier sketch of the
  interface.
- **U19. The tray icon's dots are drawn at weight 1.12**, the Mac's own menu-bar weight, not 1.5: above about 1.41
  neighbouring dots touch.
- **U20. A size never breaks from its unit**: the space in "106 MB" is a no-break space wherever the interface
  writes a size.
- **U21. Modifiers are written in the order Windows' own documentation uses**: Win, Ctrl, Alt, Shift ("Left
  Win+Left Ctrl"). The interface draws them so; every comment and check that says otherwise is corrected.

### Build (B)

- **B1. Targets.** `aarch64-pc-windows-gnullvm` and `x86_64-pc-windows-gnullvm`, linked with llvm-mingw. No
  Microsoft files, and MSVC is not used.
- **B2. No Windows machine or virtual machine** was used to build or check v0. So the Win32 code is proved only as
  far as it compiles and as far as its decisions are pure and tested on a Mac, and each rule that cannot be checked
  on a Mac has a check in `VERIFICATION.md`.
- **B3. Win32 bindings** are the `windows` crate at 0.62, the version Rune's own tree uses.
- **B4. Rune** is pinned at revision `bf4b3e4f56e55516eaee54a138329285b0b44b95` of its `dev` branch, with
  `rune-kit-core` (default features off) from the same revision and Rune's five patches repeated in the workspace
  manifest. `make check` runs Rune's own pin check.
- **B5. Windows executables are linked statically against the C runtime's startup code and the unwinder**
  (`+crt-static`), so nothing ships beside the executable, and release builds are stripped of debug sections.
- **B6. No path of anyone's machine is committed.** The cross-compile settings (linker, `dlltool`, the C compiler
  for build scripts) are passed by the Makefile from one variable, `LLVM_MINGW`, which names the toolchain's
  folder.
- **B7. Building Rune cold takes about six minutes** in a fresh build directory, and as long again per Windows
  target. Reuse a warm build directory rather than start a fresh one.
- **B8. `windows-core` 0.62** may be named by a `sorello-win-*` crate under `cfg(windows)`, where the bindings'
  `#[implement]` macro needs its path. It is the crate `windows` is built on, at the same version; nothing new is
  compiled.

### Debug output (P)

- **P1. What a `Debug` output may show.** Never audio samples, clipboard contents, or text read from another app
  (the insertion context): a type that holds any of these prints how much there is. Dictated and composed text may
  be shown, because tests need it and the app formats none of it.

### The stores (F)

- **F1. `sorello-files` is the one home of file policy**: replace whole or not at all, patience with a file another
  process holds and for which errors, bounded reads, moving an unreadable file aside, stale temporary files, never
  following a link below the root. No other crate names a Win32 file error code, a retry wait or a temporary file's
  name.
- **F2. `DictionarySnapshot::new` stays public**: a snapshot made by hand is its own source, so no cache can take
  it for a store's. Tests and developer executables use it; the app takes its snapshots from the store.
- **F3. A stored file from a later version**: names this version does not know are ignored when read and are not
  kept when the file is next written. A later version that needs more than added names raises `version`.
- **F4. Pending Run Log saves are not capped.** Each waits at most the long patience (about 5 s) before it fails
  with a diagnostic, so the queue is bounded by time; a pending save holds at most one recording.
- **F5. Hold to Talk always has keys**: a stored `null` reads as the default, and the store never writes it unset.
- **F6. The engine alone checks the manifest's `config` against the architecture.** `sorello-model` checks files
  against the pin and the vocabulary's own shape, and nothing about the architecture.
- **F7. An unreadable Run Log index is deleted, not moved aside**, as on the Mac: it holds transcripts, and a copy
  left beside the store would outlive the user's clearing of the log. It is the one exception to F1's policy.

### The composition (A)

- **A1. The engine implements `ExportSource` for `sorello_model::Export` itself**; the composition has no adapter
  of its own for it.
- **A2. `SessionView` carries what is known of the microphone**: unknown, opened or denied. The state line and
  setup read it; nothing else stores it.
- **A3. The pill's listening content carries the dictation's id**, so the composition numbers nothing itself. The
  pill's Stop and Cancel still carry no id (U16).
- **A4. `sorello-win-shell` reads the desktop's look**: the monitor of the window in front with its work area and
  scale, whether animation effects are off, whether a contrast theme is on, and whether the taskbar is light.
- **A5. `sorello-model` offers its test download server behind a `testkit` feature**, under the same rule as the
  core's: reachable through dev-dependencies and developer executables only.
- **A6. Copy Last Dictation copies the text the session remembers for Paste Again.** The session gives it through
  `SessionHandle`, to the app thread only, in a call that waits a bounded time like `escape`; it never travels in a
  view. Putting text on the clipboard for the user (this, and the Run Log's Copy) is a part of the platform seam of
  its own, implemented by `sorello-win-insertion`'s clipboard code: an ordinary copy, kept in clipboard history,
  since the user asked for it.
- **A7. One policy for a store file that cannot be read**, in `sorello-files`; the dictionary and the persistence
  stores all follow it.
- **A8. Quitting stops the keyboard hook first**, so a quitting app swallows no key, then follows the session's
  order (sections 3 and 10, "Quitting").
- **A9. Diagnostics go nowhere in a shipped build.** The sink in the packaged app drops every event; nothing is
  kept on disk in any build. Made exact by A20.
- **A10. The simulated platform** lives in `sorello-app` behind a `simulated` feature, under the same rule as
  `testkit`: only dev-dependencies and developer executables may turn it on, and the rule checks enforce it.
- **A11. Developer executables** (`sorello-sim`, `sorello-transcribe`, `sorello-snapshots`) are never packaged and
  may print. `sorello-app` and the developer executables may depend on Rune; no adapter may.
- **A12. What the keyboard layout says is a fact, read on the UI thread.** `Keyboard::lock_key` and `key_name`
  answer for the calling thread's layout, so only the UI thread asks them. The composition reads the layout whole,
  the lock key and the name of every valid key code, in one call made on the UI thread (`Sorello::start_keyboard`,
  and `Sorello::read_keyboard_layout` again whenever the main window or setup opens or comes forward), and sends it
  to the app thread as one fact, replaced whole. Values are built from that fact alone, so `value` stays pure, a
  key just recorded has its name at once, and a recorded binding is checked against the lock key last read. A
  layout changed while a window stays open is seen at the next opening (a first run on Windows says whether that is
  enough). A key the layout does not name is shown by its code.
- **A13. The simulated keyboard holds an armed recording** until a test answers it (`Simulation::recording`,
  `Simulation::answer_recording`), until `cancel_recording`, or until another `record_binding` replaces it; the
  last two answer it `Cancelled`, as the real hook does. It names keys from a table a test fills
  (`Simulation::name_key`), empty to begin with, and a test moves the simulated lock key
  (`Simulation::set_lock_key`).
- **A14. About in v0.** A Windows build has no build number yet (the version resource's fourth part is 0), so the
  version line is "Version 0.0.1"; `AboutValue::build` is optional, and a build that has one shows it in brackets
  as the Mac does. View shows a notice's text in a dialog inside the main window. The text is
  `windows/ThirdPartyNotices.md`, compiled into the executable and cut by that file's own sections, so the app and
  the file beside it cannot disagree. Nothing is opened in another program.
- **A15. The apps the Dictionary offers** are the apps in front when a dictation's stream opened during this run of
  the app, newest first, without repeats, at most 32, plus every app an entry already names. They are kept in
  memory only. The speech port reports each app it reads to the app thread; nothing else does.
- **A17. The Run Log's times use the local offset in effect now**, read by `sorello-win-shell` each time a window
  comes forward and given to `Sorello::window_shown`. One offset serves every entry, so an entry from the other
  side of a daylight-saving change shows an hour off: accepted in v0, and a known limit. With no offset read, times
  are shown in UTC.
- **A18. `Sorello::setup_needed()` is the launch's answer** (setup never finished, or the model not installed when
  the app started), read once in `start`; `run` asks it to choose the first window (W4).
- **A19. A damaged model is its own state and carries the download's size.** The UI's `ModelStatus` gains `Damaged
  { size }` (out of `ModelProblem`, which keeps `CouldNotLoad` and gains `Stopped`, for E27), so no screen can draw
  a damaged model as usable and every place that offers the download shows the pin's size (U15). Setup's model step
  is not done while the model is damaged.
- **A20. The `sorello` executable's diagnostics sink** is made in one file,
  `sorello-app/src/windows/diagnostics.rs`: built with `debug_assertions` it writes each event's `Debug` to
  standard error (an event cannot carry content), which is how the first runs on Windows are watched (`sorello.exe
  2> file`); built for release, as `make app` builds it, it drops every event. That file is the one place in the
  shipped graph the `print` rule allows `eprintln!`, and only under `cfg(debug_assertions)`. Nothing is written to
  disk by the app in any build.
- **A21. A draft is checked as it is typed, by the store that would refuse it.** `sorello-dictionary`'s store and
  `sorello-persistence`'s macro store each answer, without changing anything or touching the disk, what they would
  refuse about a prospective change (the same rules as the change itself, one implementation). The app thread asks
  each time it assembles the facts, so the problem shown is always that of the draft as it stands against the store
  as it stands; nothing stores it. Add and Save are enabled exactly when the check passes and the store can be
  edited. A failure to write is still only known when the change is made.
- **A22. "Other App…" is out of v0.** The Dictionary offers the apps A15 names and no picker: choosing an
  executable needs a system file dialog and a rule for naming an app from a file, neither of which could be tried
  without Windows. Nothing is drawn that does nothing. To give a word to an app, dictate into the app once, then
  choose it. A known limit.
- **A23. What a store refuses is shown where the user asked.** A macro's Delete or a switch that could not be saved
  leaves the screen as it was (the row stays, the switch returns); there is no message for a failed write outside
  the dictionary's add card and the macro editor. Accepted in v0.
- **A24. How long quitting takes, and what it never does.** The bounds sum to 18 s (session 8, inserter 4, Run Log
  5, app thread 1); with nothing pasting, a quit takes milliseconds; on the insertion adapter's worst path that
  finishes, about 8 s; with a paste that never answers, about 9 s. After the inserter overruns its wait, `quit`
  keeps one count on it and never drops it (its teardown could wait about 9.6 s more), and the process exits. What
  an overrunning paste loses is listed in section 10, "Quitting", and nothing else.
- **A25. When Windows ends the session** (log-off, shutdown, restart), the app does nothing of its own in v0:
  Windows ends the process, and the quit sequence does not run (Rune answers the end-of-session messages itself and
  has no hook that reaches the app). Nothing is lost by that unless a paste is under way at that moment: every
  store is written when it changes, a Run Log entry when it is recorded, and a download resumes from its bytes. A
  paste under way may lose what A24 names. Running the quit inside `WM_ENDSESSION` from the shell adapter's hidden
  window is the remedy if the first runs on Windows show a loss that matters; it is not built.
- **A26. The line under each notice's row** (what a section holds, in a few words) lives with the code that reads
  the notices file, in `sorello-app`, keyed by the file's section titles and held to them by a test. It is the
  notices' content, not the interface's words; `sorello-ui` keeps every string of the interface itself.
- **A27. The options the app computes with are the engine's recommendation**: `ModelOptions::recommended()` in
  `sorello-engine` (the fastest tier this CPU runs, the precision of E13, one thread per core up to eight). The app
  and `sorello-transcribe` both call it, so the developer tool that runs first on Windows does not depend on
  `sorello-app`, the UI or Rune.
- **A28. With no window in front, the pill stays on the monitor it last used**, or the primary monitor if it has
  used none. It never follows the pointer.
- **A29. The app's own environment decides nothing for the UI framework.** Rune reads about 130 variables named
  `RUNE_...`, in any build: one (`RUNE_PERF=1`) opens a loopback TCP connection and sends interaction timings,
  another (`RUNE_READY_DIR`) writes a file where it points, and the rest have not each been read. Before Rune
  starts, `run` removes every variable whose name begins `RUNE_` from its own process environment (and
  `OTEL_EXPORTER_OTLP_ENDPOINT`, which Rune's debug builds read), then sets `RUNE_PERF=0`. So nothing in the
  user's environment can make the app open a socket or write outside its data folder through Rune;
  the model's download stays its only connection. (`WGPU_ADAPTER_NAME`, which the graphics library reads to choose
  an adapter, is left: it opens and writes nothing.) The changes are to this process only (two small
  Win32 functions in `sorello-win-shell`, since changing a variable is `unsafe` in this edition); if one fails,
  the app does not start. Which names go is a pure rule in `sorello-app`, tested on a Mac. Rune's own hand-over
  between two copies of the app, `RUNE_INSTANCE_HANDED`, which it sets on the copy it starts for a launch that came
  while the app quit and which that copy's single-instance claim reads (W4), is kept while it holds a process id.
  Asking Rune for a way to turn its tooling off from code is the better remedy, and is proposed upstream.
- **A30. The event loop returns before the app quits.** Rune's default quit ends the process without returning from
  the event loop, which would skip the whole quit sequence (the hook's stop, the session's shutdown, the inserter's
  wait, the Run Log's flush). The shell asks Rune for an orderly exit before the loop runs, so `Sorello::quit` runs
  after it, in the order and within the bounds of A8 and A24.
- **A31. Setup's model step always offers the remedy for the state it shows**, and Not Now beside it: Download for
  a missing or damaged model, Retry for one that could not load or stopped. Continue appears only when the model is
  ready or preparing (or downloading, which goes on behind the later steps). So no state of the model is drawn as
  done unless it is.
- **A32. The keyboard hook stops when Quit is chosen**, on the app thread, before the windows are told to go: Rune
  takes up to about 10 s to take its windows down before the loop returns and `Sorello::quit` runs, and a
  shortcut must not reach a session with no pill on screen in that time. `Sorello::quit` stops it again, which
  is harmless. (A8's "the hook first" now holds for the user's Quit as well as for `quit`.)
- **A33. If Rune ends the process itself while quitting** (its GPU threads did not finish within its own 10 s),
  the quit sequence does not run, as when Windows ends the session (A25): the same loss, the same acceptance.
- **A34. One of the pill's overlays exists from the start.** Rune knows the monitors only through a window it has
  made, and a launch at sign-in opens none; so the first pill after such a launch could not be placed on a second
  monitor. The Stop control's overlay is made when the loop starts (hidden, and kept), which gives Rune the
  monitors before the first dictation and says before the first pill whether the GPU can draw one (U12). It
  costs a hidden window and a graphics device from sign-in on; that cost is not measured.
- **A35. The simulated clipboard keeps the real one's order.** A copy asked of the simulated platform runs on the
  simulated inserter's line, after any paste under way and its restore, and is answered as not copied when the
  inserter has stopped, as `sorello-win-insertion` promises. A composition test of a copy during a paste or at
  quit then proves the real order.
- **A36. One place performs, for events as for actions.** An event from another thread (the microphones, a retry's
  text, a layout read, the engine's readiness, the download's state, the keyboard's start) becomes effects by a
  pure function of the facts, and `perform_all` performs them: no handler writes a store or tells the session,
  the engine, the download or the hook itself. So each decision can be tested without threads, and the
  contract's "one place" is true.
- **A37. Where setup opens.** On the first launch, at the welcome. When setup has been finished before and opens
  again because the model is absent, at the first step the facts call for (the model, then the microphone), as
  on the Mac and as the interface's specification says.
- **A38. Setup's Done closes setup** whether or not "setup completed" could be saved; if it could not, setup opens
  again at the next launch, which is the truth of what is on disk. A user is never left on a button that does
  nothing.
- **A39. Deleting a Run Log entry stops its retry**: the stream is dropped, which cancels it; nothing is recognised
  for an entry that is gone. A retry's text is composed with the text rules as they are when it arrives.
- **A40. The pill's values are made on the app thread**, behind whatever that thread is doing; a store write held
  up by another program can delay a pill value by up to the short patience (0.63 s). Accepted in v0 and listed
  as a known limit; the first runs on Windows say whether it is ever seen. Rebuilding every window's value with
  every store at its limit takes under 2 ms, so the values themselves cannot delay it.

### The developer executables (T)

- **T1. `sorello-transcribe` reads a WAV file of at most 1 GiB**, and says so when it refuses a larger one. A
  sample of 16-bit PCM is its value over 32,768, pinned by a test.
