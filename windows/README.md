# Sorello for Windows (v0)

A new Windows version of Sorello, written in Rust: hold a key, speak, release, and the words appear at the cursor,
recognised on the machine. It shares no code with the Mac app. It shares the behaviour
([../ARCHITECTURE.md](../ARCHITECTURE.md)), the test vectors in [../Tests/Vectors](../Tests/Vectors), the speech
model's weights and the look. `ARCHITECTURE.md` in this folder is the Windows app's contract: what each crate holds
and may depend on.

Everything is built and checked on a Mac. The Windows executables are cross-compiled for ARM64 and x64 with
llvm-mingw, which needs no Microsoft files and no licence to accept. **v0 has not run on Windows yet**: see
[What a Mac cannot check](#what-a-mac-cannot-check).

- [Requirements](#requirements)
- [Setting up](#setting-up)
- [Commands](#commands)
- [The executable](#the-executable)
- [Rule checks](#rule-checks)
- [Notices](#notices)
- [What a Mac cannot check](#what-a-mac-cannot-check)

## Requirements

- A Mac with Apple silicon. Every crate but the Win32 code builds and is tested natively here.
- `rustup`. The toolchain is pinned in [rust-toolchain.toml](rust-toolchain.toml) (Rust 1.99.1 with clippy and
  rustfmt); rustup installs it on first use. `make` adds the two Windows targets (`aarch64-pc-windows-gnullvm`,
  `x86_64-pc-windows-gnullvm`) the first time it needs them, which downloads them once.
- llvm-mingw, the cross toolchain (below). `make check` and `make app` need it.
- Python 3.11 or later (the scripts read `Cargo.toml` files with `tomllib`), and `make`. The icon script also uses
  `sips` and `iconutil`, which macOS has.
- The first build fetches the crates in [Cargo.lock](Cargo.lock), Rune from its git repository among them. After
  that nothing needs the network.

## Setting up

llvm-mingw is a single archive. Use release 20261117 for macOS (universal) and check it before extracting it into
a folder of its own:

```sh
mkdir -p ~/toolchains/llvm-mingw && cd ~/toolchains/llvm-mingw
curl -sSfL -o llvm-mingw.tar.xz \
  https://github.com/mstorsjo/llvm-mingw/releases/download/20261117/llvm-mingw-20261117-ucrt-macos-universal.tar.xz
echo "98d340bbb8d46b09ad6886ffba88bd9d5415e131c316de48e6bd7647377446aa  llvm-mingw.tar.xz" | shasum -a 256 -c
tar -xJf llvm-mingw.tar.xz
export LLVM_MINGW=~/toolchains/llvm-mingw/llvm-mingw-20261117-ucrt-macos-universal
```

`LLVM_MINGW` names the extracted folder, the one holding `bin/`. It is the only setting the Windows build reads:
the Makefile derives the linker, `dlltool`, the C compiler and archiver for build scripts, and `windres` from it,
so no path of anyone's machine is in the repository. Its path must not contain a space, because Cargo splits the
flags built from it on spaces. Set it in your shell or pass it to `make` (`make check LLVM_MINGW=...`).

## Commands

Run from the repository root with `make -C windows <target>`, or `make <target>` in this folder.

```sh
make -C windows check      # everything provable on a Mac; every change passes it
make -C windows snapshots  # every pill state and screen as PNG files in build/snapshots
make -C windows sim        # the app on the Mac over the simulated platform (sorello-sim, below)
make -C windows app        # build/<target>/Sorello Dev.exe for ARM64 and x64, with its notices
make -C windows notices    # regenerate ThirdPartyNotices.md after a dependency changes
make -C windows help
```

`check` runs, in order:

1. `rules`: [scripts/check-rules.sh](scripts/check-rules.sh), the rules the compiler cannot check (below).
2. `fmt`: `cargo fmt --check`.
3. `clippy`: clippy with warnings denied for every crate and target, on the Mac and for both Windows targets.
4. `test`: every test on the Mac, in a debug build. Without the model and the golden data it takes minutes, and
   each test that needs one says loudly that it was skipped. Then, only when both `SORELLO_MODEL_DIR` and
   `SORELLO_GOLDEN_DIR` are set, the golden pass: the kernels' and the engine's tests again in release, where
   nothing is skipped and a test that cannot find its data fails (`SORELLO_REQUIRE_GOLDEN=1`). Otherwise `check`
   prints a `SKIPPED:` line saying which folder is missing. With the folders set, the first pass also runs the
   app's and the model store's tests that use the real model.
5. `pins`: Rune's own pin check: every Rune line names one URL and revision, and the workspace repeats Rune's
   patches.
6. `notices-check`: [ThirdPartyNotices.md](ThirdPartyNotices.md) is what the dependencies say it should be.

`make -k check` runs every step even when an earlier one fails.

`check` covers every workspace member, the developer executables (`sorello-snapshots`, `sorello-sim`,
`sorello-transcribe`) included. `app` builds only the `sorello` executable; the developer
executables are never packaged.

| Variable | Default | Purpose |
|---|---|---|
| `LLVM_MINGW` | none | the llvm-mingw folder; needed by `check` and `app` |
| `CHANNEL` | `dev` | `release` builds `Sorello.exe`, the release identity; `dev` builds `Sorello Dev.exe` |
| `SORELLO_MODEL_DIR` | none | the pinned model's `compat/` folder; with `SORELLO_GOLDEN_DIR`, runs the full suite |
| `SORELLO_GOLDEN_DIR` | none | the engine's golden data; with `SORELLO_MODEL_DIR`, runs the full suite |
| `CARGO_TARGET_DIR` | `target` | Cargo's build folder |

**Build times.** A cold build compiles Rune and its dependencies: about six minutes on an Apple-silicon Mac, and
each Windows target again; a release build of the app with thin LTO takes 12 to 19 minutes per target there. Run
long builds in something that survives your terminal; the Makefile does not do that for you.

## The executable

[crates/sorello](crates/sorello) holds `main` and nothing else; `sorello-app` builds the objects and connects them.
On Windows, `main` sets the process's AppUserModelID before anything else, as Windows requires before any window
exists, then calls `sorello_app::run`. Built for any other system, it prints one line saying it is a Windows
program and exits with status 1.

Its [build.rs](crates/sorello/build.rs) compiles the executable's resources with llvm-mingw's `windres` and links
them in. A Windows build that cannot make them fails: without its manifest Windows would run the app without
per-monitor DPI awareness, in the compatibility mode of an older Windows.

- **The manifest**, from [resources/sorello.exe.manifest](resources/sorello.exe.manifest): runs as the user who
  started it (`asInvoker`), declares Windows 10 and 11, per-monitor DPI awareness (v2), long paths and Common
  Controls 6.
- **The icon**, [resources/sorello.ico](resources/sorello.ico): 16, 20, 24, 32, 40, 48, 64 and 256 pixels, made
  from the Mac app's icon ([../Resources/AppIcon.icns](../Resources/AppIcon.icns)) by
  [scripts/make-icon.py](scripts/make-icon.py), which crops away the margin macOS keeps around an icon. Run it
  again if the Mac's icon changes. The tray icon is the same image.
- **The version information**: the workspace version, "Audeo Labs", and the identity's name.

There are two identities, chosen when the executable is built: development, "Sorello Dev" (the default), and
release, "Sorello" (`CHANNEL=release`, which sets `SORELLO_CHANNEL=release` for the build). Each has its own data
folder, AppUserModelID and names, so both can be installed side by side.

Windows executables link the C runtime's startup code and the unwinder statically, so nothing ships beside the
`.exe` but its notices. Release builds keep no debug sections. The x64 build is for the baseline x86-64 instruction
set, so it runs on every PC Windows 10 runs on; that makes its speech engine slow until it gains a faster tier.

`make app` checks each executable it builds with [scripts/check-exe.py](scripts/check-exe.py): the GUI subsystem,
all four resources, the file name its version information gives, no debug sections, and no DLL that would have to
ship beside it. It prints the machine type, size and every imported DLL. Beside each executable it puts
`ThirdPartyNotices.md` and `RustStandardLibraryNotices.html` (the Rust toolchain's notices for its standard
library).

## sorello-sim: the app on the Mac

`make -C windows sim` runs the real composition and the real shell (the main window, setup, the pill and the tray)
over the simulated platform, with a control window of its own beside them. `SIM_ARGS` go to it:

```sh
SORELLO_MODEL_DIR=<compat folder> SORELLO_GOLDEN_DIR=<golden folder> make -C windows sim
make -C windows sim SIM_ARGS="--data <folder> --seconds 300"
```

Without `--data` it starts with a new data folder under the system's temporary folder and removes it at the end, so
every such run begins with setup; setup's download serves the files in `SORELLO_MODEL_DIR` (or `--models`) at disk
speed. With `--data <folder>` the folder is kept, and a later run opens the main window instead. `--seconds <n>`
quits after that long; `--inspect-socket <path>` opens Rune's inspector on an owner-only socket at that path, for a
tool on the Mac to read the windows and give them input.

The control window stands in for the rest of a Windows desktop:

- **Keys.** Click its keys area, then hold Control for Hold to Talk, tap Option for Tap to Toggle, press Escape for
  Escape: these are what the keyboard hook would report. Buttons do the same (Hold to Talk is pressed by one click
  and released by the next), plus Paste Again and locking the session. While Shortcuts or setup is recording a
  shortcut, the next key or modifiers pressed in the keys area are recorded, as the same physical key on Windows
  (Command stands for the Windows key).
- **The microphone** plays the clip chosen from the golden data's `audio/*.wav` (`SORELLO_GOLDEN_DIR` or
  `--golden`) at the pace a microphone delivers it, then silence until the key is released. The window says when it
  has played the whole clip: release after that, or the dictation is cut.
- **The window in front** is its text box: the text around the caret is what the paste is fitted to, and what is
  pasted lands at the caret.
- **The system**: switches block the microphone, make the window in front run as administrator, turn animation
  effects off, a contrast theme on, and the taskbar light.
- **What the app did**: the pill's state, and the last text copied for the user.

Diagnostics (which never hold content) and a line for each thing the simulator does go to standard error.

What it does not show: Windows itself, the global keyboard hook (keys reach the app only from the control window),
WASAPI capture, the real clipboard and paste, Windows' fonts, DPI behaviour and speed. The pill's overlays and the
tray icon are drawn by Rune's macOS code, not its Windows code, so where and how they appear says nothing about
Windows.

## Rule checks

[scripts/check-rules.py](scripts/check-rules.py) checks what the compiler cannot: which crates may depend on what,
where `unsafe` may appear, that only one file talks to the network, which crates may touch files, that only the
developer executables print, what a diagnostic event may hold, that the shipped executable's graph keeps no
diagnostics on disk and holds no developer executable, that the test kits and the simulated platform never reach a
shipped build, the engine's arithmetic rules, that no source names the model's host or a path on someone's machine,
and a few more. The developer executables are listed once, at the top of the script. Each rule says in the script
why it exists and which part of the contract it guards. `--self-test` runs its own cases, one or more breaking each
rule; `check-rules.sh` runs those first.

## Notices

[scripts/notices.py](scripts/notices.py) writes [ThirdPartyNotices.md](ThirdPartyNotices.md) from what the
executable is built from: every crate it reaches on either Windows target with the licence files the crate ships,
the Rust standard library, the runtime llvm-mingw links in (the mingw-w64 runtime and LLVM's libunwind), Rune's own
notices and its fonts, Urbanist, and the speech model's notices. It reads
only what is on the machine. `make check` fails when the file is out of date; `make notices` rewrites it.

## What a Mac cannot check

Nothing in this folder has run on Windows. What is proved here: every crate builds for both Windows targets; the
decisions in the Win32 adapters are pure code tested on the Mac; and the executables carry their resources and
import only system DLLs. What is not:

- Anything at run time on Windows: the keyboard hook, capture, the paste and the clipboard, the pill over other
  apps, the tray, DPI, launch at login, the model download, playback.
- That Windows honours the manifest (Task Manager's "DPI awareness" column should read "Per-monitor (v2)") and
  shows the version information and icon where it lists the app.
- The x64 executable has never run on any machine, and the speech engine's x64 arithmetic is proved only through
  the portable code paths it shares with the Mac.
- What a first run meets: v0 is unsigned, so SmartScreen warns before it runs, and Windows 11's Smart App Control,
  where it is on, does not let it run at all.

Each of these has a check in [VERIFICATION.md](VERIFICATION.md), for the first Windows machine.
