# Working on Sorello

Sorello is a local dictation app for macOS. Read [ARCHITECTURE.md](ARCHITECTURE.md) before changing anything: it
is the contract the code is written against, and it says where each kind of code belongs.

## Commands

```sh
make check        # rule checks, build, tests. Every commit passes this. Needs no model.
make snapshots    # every pill state and screen as PNG files in build/snapshots
make app          # build/Sorello Dev.app, which downloads its model; SORELLO_MODEL_DIR=<copy> puts it inside
make -C iOS check # the iPhone app's own checks. CI runs them too (see "The iPhone app" below)
make -C windows check # the Windows app's own checks, run on a Mac (see "The Windows app" below)
```

The package builds only on macOS 26 or later with Xcode 27 (Swift 6.4). There is no Xcode project.

GitHub Actions runs `make check` and `make -C iOS check` on every pull request and on every push to `main`. It
also builds the nightly and release apps, signed and notarized (ARCHITECTURE.md, section 10); those are the Mac
app's. Their credentials are repository secrets: they are never in the repository or in a log.

## How changes are made

- **Contract first.** Decide the behaviour and the interface, write it in ARCHITECTURE.md if it is new, write
  tests against it, then write the code. Tests assert what a caller can observe. Do not weaken a test to fit an
  implementation; change an expectation only when the contract changes, and say so.
- **Keep the boundaries.** Pure modules import only Foundation. `SorelloUI` draws values and reports actions; it
  never reaches into the session, the engine or storage. Adapters depend on `DictationCore`, not on each other.
  There are no shared singletons. `scripts/check-rules.sh` enforces what the compiler cannot.
- **One state machine.** In the Mac app, all dictation state changes in `reduce`. Do not add flags, generation
  counters or staleness checks beside it; add an event. The iPhone app has state machines of its own, which
  `iOS/ARCHITECTURE.md` describes; this rule does not ask for them to be replaced.
- **Look at it.** A change to anything visible is checked in the snapshot images, and anything the tests cannot
  show (shortcuts, the paste, the microphone, the pill on real hardware) is checked by running the app.
- **Small commits.** Each commit builds, passes `make check` and says why it exists, so `git bisect` works.
  Commit messages carry no AI attribution lines.
- **No plans in the repository.** Design notes, roadmaps and review rounds live outside it. Markdown here is for
  users (README) or maintainers (this file, ARCHITECTURE.md, the dictionary design).
- **Dependencies.** Sorello has one, Sparkle, which updates the app. SwiftPM fetches it on the first build. Add
  another only when it clearly earns its place, and say why in the pull request.

## The iPhone app

`iOS/` holds Sorello for iPhone, with its own contract ([iOS/ARCHITECTURE.md](iOS/ARCHITECTURE.md)) and its own
build ([iOS/README.md](iOS/README.md)). ARCHITECTURE.md, section 13, says how it fits with the Mac app.

- It links the package's `SpeechEngine`, `DictionaryKit` and `TextRules`. A change to one of them is a change to
  both apps: run `make -C iOS check` on a Mac as well as `make check`.
- `make check` does not build or test it; `make -C iOS check` does. GitHub Actions runs both on every pull
  request, so a change to `iOS/` or to a shared module cannot merge with the iPhone app broken unnoticed. Run
  `make -C iOS check` yourself before pushing such a change: CI is the backstop, not the first look.
- It keeps the bundle identifiers, App Group, URL scheme, universal link and stored names it was first published
  with, so that an update replaces the app people already have and keeps their settings. Never rename one.

## The Windows app

`windows/` holds Sorello for Windows, a Rust workspace with its own contract
([windows/ARCHITECTURE.md](windows/ARCHITECTURE.md)), its own build ([windows/README.md](windows/README.md)) and a
list of everything that only a Windows machine can check ([windows/VERIFICATION.md](windows/VERIFICATION.md)).
ARCHITECTURE.md, section 16, says how it fits with the Mac app.

- It shares no code with the Mac app. It shares the behaviour (ARCHITECTURE.md), the test vectors in
  `Tests/Vectors` (read where they are, never copied), the speech model's weights and the look. A change to
  `Tests/Vectors`, or to behaviour ARCHITECTURE.md states for both apps, is a change to the Windows app too.
- Everything is built and checked on a Mac. The Windows executables are cross-compiled for ARM64 and x64 with
  llvm-mingw; `LLVM_MINGW` names its folder and is the only machine path the build reads.
- `make check` does not build or test it, and GitHub Actions does not run its checks yet. `make -C windows check`
  does: the rule checks (`windows/scripts/check-rules.py`), formatting, clippy for the Mac and both Windows
  targets, every test, Rune's pins and the notices. Run it before pushing any change under `windows/`. With
  `SORELLO_MODEL_DIR` and `SORELLO_GOLDEN_DIR` set it also proves the speech engine bit for bit against the
  golden data, which is kept outside the repository (`windows/docs/engine/README.md`).
- `make -C windows snapshots` draws every pill state and screen, and `make -C windows sim` runs the real app on
  the Mac over a simulated platform; a visible change is checked in both. Neither shows Windows.
- **Nothing is described as working on Windows until it has run there.** What a Mac cannot show (the keyboard
  hook, the paste, capture, the pill over other apps, the tray) is in `windows/VERIFICATION.md`, with the order
  to check it in on a fresh machine. When a check is run on Windows, record its result there.
- The rules of the Swift code have Windows counterparts, stated in windows/ARCHITECTURE.md: pure crates hold the
  decisions and do no I/O; Win32 calls live only in the `sorello-win-*` crates' Win32 halves, the only Rust code
  besides the SIMD kernels allowed `unsafe`; adapters depend on `sorello-core`, never on each other; one file
  holds the network code. The rule checks enforce what the compiler cannot.
- Its dependencies are listed in windows/ARCHITECTURE.md, section 2. Adding one needs the owner, as for the Mac
  app. `windows/ThirdPartyNotices.md` is generated (`make -C windows notices`) and must be current.
- It keeps the identities it is first published with (the AppUserModelIDs, data folders and executable names in
  `sorello-win-shell`), so that an update replaces the app people already have and keeps their settings. Never
  rename one.
- `make -C windows app` builds unsigned executables. Publishing one is the owner's decision, as for any release.

## Privacy rules

These hold for code, tests, fixtures, logs, commit messages and pull requests.

- Never commit, print, upload or place in a fixture: signing credentials, API keys, `.env` contents, real audio
  or transcripts, selected text or clipboard contents, window titles or other app context, screenshots of
  someone's screen, or identifying filesystem paths. Do not read `.env` files.
- Test audio is synthetic (`say`) and test text is invented.
- No telemetry, crash reporting, persistent logging or network access without the owner's explicit approval.
  The owner has approved two connections: the download of the speech model, which the user starts, and the
  check for an update. Neither sends anything about them (ARCHITECTURE.md, section 9). Diagnostics go through `Diagnostics`, whose events
  cannot carry content.
- Do not trigger permission prompts or change system permissions on someone's Mac without their approval.
- Model weights stay out of Git. `Models/model.lock.json` pins the model and says where the app downloads it.

## Provenance

Sorello's code is written from ARCHITECTURE.md. Do not copy code into it from other dictation apps, including
the macOS app it replaces. The exceptions are recorded in ARCHITECTURE.md, section 12, and their notices are in
ThirdPartyNotices.md.

## What needs the owner

Pushing to `main`, merging, tagging, publishing a release, uploading an iPhone build to App Store Connect, adding
a dependency, changing the model, and anything that sends data off the Mac.
