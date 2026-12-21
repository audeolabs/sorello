# Sorello for iPhone (prototype)

A custom keyboard with a dictation button, backed by Sorello's speech model
running in the containing app. [ARCHITECTURE.md](ARCHITECTURE.md) is the
contract between the components, stated as the code is now. It builds with
`swiftc` and `make`, with no Xcode project, against Sorello's shared modules
(`SpeechEngine`, `DictionaryKit` and `TextRules`), which SwiftPM builds from
the package at the repository root as two static libraries
([../ARCHITECTURE.md](../ARCHITECTURE.md), section 13).

## Requirements

- A Mac with macOS 26 or later and Xcode 27 (Swift 6.4), as the package needs,
  and an iOS 26 or later simulator runtime.
- `python3` (Xcode provides `/usr/bin/python3`), used to check and copy the
  model.
- To transcribe, a copy of the speech model (`SORELLO_MODEL_DIR`): the build
  [`../Models/model.lock.json`](../Models/model.lock.json) lists for iOS, the
  directory holding its `bundle.json`. Weights stay outside Git and are copied
  only into the local build.
- The first build of a checkout fetches the package's one dependency, Sparkle,
  which only the Mac app links.
- Optionally, a swipe typing bundle (`SWIPE_BUNDLE_DIR`). Without it the
  keyboard has no swipe typing and long drags across the letters are taps.

## Build and check

Run from the repository root (or `make <target>` inside `iOS/`):

```bash
make -C iOS                      # build/simulator/Sorello.app, no model
make -C iOS SORELLO_MODEL_DIR=/path/to/model     # with the model in Sorello.app/Model/
make -C iOS SWIPE_BUNDLE_DIR=/path/to/swipe-bundle  # with swipe typing in SorelloKeyboard.appex/Swipe/
make -C iOS KEYBOARD_DICTATION=1 # the keyboard dictation experiment, for internal testing only
make -C iOS check                # simulator type-check, host tests, lint, the executables' check
```

GitHub Actions runs `make -C iOS check` on every pull request and every push to `main`, beside the Mac app's
`make check` (`.github/workflows/check.yml`). Nothing else in this file runs in CI.

The app contains `PlugIns/SorelloKeyboard.appex` and
`PlugIns/SorelloActivity.appex` (the session's Live Activity). The app links
`SorelloSpeech` (`SpeechEngine`, `DictionaryKit`, `TextRules` and
`DictationCore`), the keyboard `SorelloText` (`TextRules` and `DictionaryKit`) and the Live
Activity neither. With `KEYBOARD_DICTATION=1` the keyboard links `SorelloSpeech`
and WebKit instead and dictates by itself while no session runs
([ARCHITECTURE.md](ARCHITECTURE.md), "In-keyboard dictation (experiment)"),
and Diagnostics shows its last record. Such a build goes to internal testers
only, never to release: `appstore-check` refuses it unless the same command
sets `KEYBOARD_DICTATION=1`. `make -C iOS check` checks the keyboard both ways. SwiftPM builds both libraries for each target triple in
`build/package/<triple>/`, and again when the package's manifest or a source
of those modules changes; the host tests link the Mac's build.

With `SORELLO_MODEL_DIR`, the build takes the first build in the pin that an
iPhone on `DEPLOYMENT_TARGET` meets, refuses a copy whose `bundle.json` is not
that build's or in which a file does not match the manifest, and copies
exactly the manifest's files into `Sorello.app/Model/`, each checked as it is
written (`scripts/copy-model.py`), with the pin as `model.lock.json` and the
model's notices in `ModelNotices/` (its licence, CC BY 4.0, asks for its
attribution beside it). The app loads the model where it lies and never
downloads one. Repeat builds keep an unchanged copy of the 138 MB model
instead of copying it again.

| Variable | Default | Purpose |
| --- | --- | --- |
| `CHANNEL` | `dev` | `appstore` presets the production identifiers, icon and a device build (see [App Store build](#app-store-build)) |
| `PLATFORM` | `simulator` | `simulator` or `device` (arm64 only) |
| `BUNDLE_ID` | `com.audeolabs.sorello.ios.dev` | app ID; the keyboard is `$(BUNDLE_ID).keyboard`, the Live Activity `$(BUNDLE_ID).activity` |
| `APP_GROUP` | `group.$(BUNDLE_ID)` | shared container for app and keyboard |
| `URL_SCHEME` | `sorello-dev` | `<scheme>://dictate` |
| `UNIVERSAL_LINK` | empty | https URL the keyboard opens instead of the scheme (see [Universal link](#universal-link)) |
| `DISPLAY_NAME` | `Sorello Dev` | home screen and keyboard list name |
| `DEPLOYMENT_TARGET` | `26.0` | the encoder uses the `ios19` Core ML opset |
| `SORELLO_MODEL_DIR` | empty | a copy of the model build the pin lists for iOS, to carry in the app |
| `SWIPE_BUNDLE_DIR` | empty | swipe typing bundle to embed in the keyboard (see [Swipe typing bundle](#swipe-typing-bundle)) |
| `BUILD_DIR` | `build/$(PLATFORM)` | output directory |
| `SWIFT_FLAGS` | empty | extra compiler flags, e.g. `-D SORELLO_SELFTEST` |
| `SWIFT_JOBS` | the Mac's active cores | parallel compiler jobs for `-Onone` builds, the type-check and the test compile; code generation threads for optimized (whole-module) builds |
| `BUILD_NUMBER` | empty | `CFBundleVersion` for all three bundles; empty keeps the template's `1`, and `CHANNEL=appstore` makes it the number of commits in `HEAD`'s history |
| `CODESIGN_IDENTITY`, `TEAM_ID`, `APP_PROFILE`, `KEYBOARD_PROFILE`, `ACTIVITY_PROFILE` | `-` on the simulator | device signing |

Source lists (`APP_SWIFT_SOURCES`, `KEYBOARD_SWIFT_SOURCES`, `SHARED_SOURCES`, `KEYBOARDCORE_SOURCES`,
`HOSTCORE_SOURCES`, `TEST_SOURCES`, `KEYBOARD_TEST_SOURCES`) can be overridden, for example
`make -C iOS check SHARED_SOURCES= HOSTCORE_SOURCES=`. The shared modules are not among them: they always come from
the package.

## Swipe typing bundle

`SWIPE_BUNDLE_DIR` holds the keyboard's swipe model, built outside this
repository: `SwipeEncoder.mlmodelc/` (the compiled Core ML encoder),
`lexicon.bin` (the word list) and `bundle.json`, which has `"format": 1`, the
decoder settings under `"decode"` (`beam`, `top_k`, `length_power`,
`freq_weight`, `length_bonus`) and a SHA-256 for every other file under
`"files"` (relative paths, the model directory's files listed one by one). The
build copies exactly the listed files into `SorelloKeyboard.appex/Swipe/`,
checks each copy against its hash and stops on any mismatch, missing file or
invalid path, then adds `bundle.json` and the licenses in
`Resources/Swipe/`. A changed `bundle.json` or `SWIPE_BUNDLE_DIR` rebuilds
the app. The keyboard loads the bundle off the main thread when it starts (the
encoder on the CPU only); a missing or invalid bundle leaves swipe typing off.
Swipes, candidates and decoder state stay in memory and are never logged,
stored or sent.

The same bundle may carry the typing models, listed in `"files"` like the
rest: an optional `"tap"` section (soft key edges) and an optional
`"autocorrect"` section (the word lexicon, word models and their tuned
presets; see ARCHITECTURE.md, "Soft key edges" and "Word autocorrect"). The
keyboard uses each section's default model and settings. An invalid section
turns off only its own feature.

## Simulator

```bash
make -C iOS install-sim          # builds, creates/boots Sorello-Smoke, installs
make -C iOS run-sim              # also opens Simulator and launches the app
```

`SIM_DEVICE` (default `Sorello-Smoke`) is created on first use with
`SIM_DEVICE_TYPE` (default `iPhone 17 Pro`) and `SIM_RUNTIME` (default: the
newest installed iOS runtime). To enable the keyboard in the simulator, open
Settings → General → Keyboard → Keyboards → Add New Keyboard → Sorello Dev,
then turn on Allow Full Access.

Simulator builds are ad-hoc signed. As in Xcode simulator builds, the App
Group entitlement is embedded in each executable's `__TEXT,__entitlements` and
`__TEXT,__ents_der` sections.

### Smoke test

```bash
make -C iOS smoke-sim SORELLO_MODEL_DIR=/path/to/model
```

This builds the self-test variant (`-D SORELLO_SELFTEST`) into
`build/smoke-simulator`, installs it on `SIM_DEVICE`, and synthesizes an
invented phrase with `say`. It copies the WAV into the app's data container and
launches the app. The app checks that the App Group container is writable,
prepares the model, transcribes the samples, and prints one line:

```
Sorello self-test: result=pass stage=done transcript_match=true app_group=usable compute=cpuAndNeuralEngine preparation_s=… transcription_s=… audio_s=… peak_footprint_mb=… available_devices=… error=none
```

The transcript is never printed. The audio file is deleted afterwards. The log
is kept in `build/smoke-simulator/obj/selftest.log` only on failure. If
`smoke-sim` booted the simulator, it shuts it down again. Options:
`SMOKE_COMPUTE=cpuOnly`, `SMOKE_PHRASE`, `SMOKE_TIMEOUT` (seconds, default
900). Remove the device with `xcrun simctl delete Sorello-Smoke`.

The simulator has no Neural Engine. Core ML runs a `.cpuAndNeuralEngine` model
on the CPU there, so simulator timings say nothing about device performance.

### Enabling the keyboard without taps

The simulator reads the keyboard list from preferences, so the keyboard can be
made current without touching Settings. Run these while the simulator is
booted, then relaunch the app:

```bash
dev=Sorello-Keyboard; kb=com.audeolabs.sorello.ios.dev.keyboard
xcrun simctl spawn $dev defaults write -g AppleKeyboards -array $kb "en_US@sw=QWERTY;hw=Automatic" "emoji@sw=Emoji"
xcrun simctl spawn $dev defaults write com.apple.keyboard.preferences KeyboardsCurrentAndNext -array $kb "en_US@sw=QWERTY;hw=Automatic"
```

Full Access is a `kTCCServiceKeyboardNetwork` row, with `auth_value` 2 for the
keyboard's bundle ID, in the simulator's `data/Library/TCC/TCC.db`. Insert it
while the simulator is shut down. Reinstalling the app can reset the current
keyboard and the Full Access row.

### End-to-end without a microphone

```bash
make -C iOS e2e-sim SORELLO_MODEL_DIR=/path/to/model [E2E_SKIP_ONBOARDING=1] [E2E_SCREEN=home] [E2E_START_SESSION=1] [E2E_HEADPHONES=bluetooth|none]
make -C iOS e2e-sim-probe [E2E_BACKGROUND=1 | E2E_FROM_BACKGROUND=1]
make -C iOS e2e-sim-scenarios
make -C iOS e2e-sim-added-word E2E_PHRASE="…" E2E_ADDED_WORD=<a word of it the model mishears>
```

`e2e-sim` builds the self-test variant into `build/e2e-simulator` and installs
it on `Sorello-E2E` (`E2E_SIM_DEVICE`). It generates the invented
`E2E_PHRASE` with `say` and launches with `SORELLO_SYNTHETIC_MIC`, a
real-time-paced synthetic source. The Mac microphone is never used, and a
requested but unusable synthetic source fails closed rather than falling back
to the real microphone. `E2E_SCREEN` accepts `onboarding`,
`onboarding-microphone|keyboard|practice`, `home`, `keyboard-setup` and
`diagnostics`. `E2E_HEADPHONES` sets the route the synthetic microphone
reports: `bluetooth` stands in for AirPods, with the input following "Use
iPhone microphone" as iOS routes them, and `none` for the iPhone microphone
alone. The app's content-free `Sorello self-test:` lines go to
`build/e2e-simulator/obj/e2e-app.log`.

`e2e-sim-probe` plays the keyboard's side through the App Group files:

1. record intent
2. synthetic speech
3. finish intent
4. result

It prints only phases and pass/fail, then deletes the result file.

`e2e-sim-added-word` plays the keyboard's side of a word added from a
correction, on a fresh install: after a warm-up dictation it hands the app
`E2E_ADDED_WORD` for the word the model misheard, then the same word again,
a word the recording does not hold, and a word for a dictation a later one
released. It prints one pass/fail line each, with the outcome, the strength
and the entry the app saved.

`e2e-sim-scenarios` runs four cases with one pass/fail line each:
- `cancel`
- `kill-relaunch`: the request is reported interrupted and never restarts
- `url-hint-fresh`
- `url-hint-stale`

In the simulator (26.4 and 27.0), `simctl openurl` with a custom scheme leaves
an "Open in Sorello Dev?" alert that cannot be tapped headlessly, and the app
stays behind it, so the probes bring the app forward with `simctl launch`. The
next simulator reboot clears the alert. The scenarios open Settings once
before their first case: they send the app to the background by launching
Settings, and its first launch in a simulator is slow.

Simulator timings: the simulator has no Neural Engine, so the encoder runs on
the CPU. With kea-b-0.1 on an M5 Pro, the self-test prepared the model in
about 4.5 s at its first launch and 1.4 s at the next, transcribed 2.4 s of
speech in about 1.2 s, and peaked at about 120 MB. Simulator timings say
nothing about devices.

## Device

Device builds need the App Group capability, so they need explicit App IDs
and development provisioning profiles on a paid team: one for the app, one for
the keyboard and one for the Live Activity extension (`$(BUNDLE_ID).activity`,
which needs no capability).

### Getting profiles

Make a throwaway Xcode project outside the repository; it must never be
committed. Give it automatic signing on the team: an app target, a
`com.apple.keyboard-service` extension target, each with the App Group in its
entitlements, and a Widget Extension target with the Live Activity bundle ID
and no capabilities. Build it once:

```bash
xcodebuild -project SigningHelper.xcodeproj -scheme SigningHelper -allowProvisioningUpdates \
  -destination 'generic/platform=iOS' build   # or -destination id=<UDID> -allowProvisioningDeviceRegistration for a new phone
```

This registers the App IDs and the group, then downloads team profiles to
`~/Library/Developer/Xcode/UserData/Provisioning Profiles/<UUID>.mobileprovision`.
The profiles expire after a year; rerun the helper to renew them or to add
devices. Find a profile's App ID with
`security cms -D -i <file> | plutil -extract Entitlements.application-identifier raw -o - -`.

### Building, signing and installing

`codesign` fails over SSH (`errSecInternalComponent`) because the login
keychain is locked in SSH sessions. Run signing builds in Terminal.app on the
Mac. Later `make` calls over SSH find the signed build up to date. Keep the
signing variables in a shell array, because the profile directory contains a
space.

```bash
P="$HOME/Library/Developer/Xcode/UserData/Provisioning Profiles"
SIGN=(PLATFORM=device CODESIGN_IDENTITY="Apple Development: Name (XXXXXXXXXX)" TEAM_ID=XXXXXXXXXX
      APP_PROFILE="$P/<app-uuid>.mobileprovision" KEYBOARD_PROFILE="$P/<keyboard-uuid>.mobileprovision"
      ACTIVITY_PROFILE="$P/<activity-uuid>.mobileprovision" SORELLO_MODEL_DIR=/path/to/model)
make -C iOS all "${SIGN[@]}"                              # Terminal.app: builds and signs
make -C iOS install-device "${SIGN[@]}" DEVICE=<name or id> # installs, does not launch
make -C iOS smoke-device "${SIGN[@]}" DEVICE=<name or id> [SMOKE_DEVICE_INSTALL=0] [SMOKE_COMPUTE=cpuOnly]
```

- The build checks that each profile matches its App ID, and that the app's
  and the keyboard's grant the App Group. It embeds the profiles, adds
  `application-identifier`, the team identifier and `get-task-allow`, and
  signs the extensions before the app.
- The phone needs Developer Mode, a pairing with the Mac, and to stay
  unlocked during `smoke-device`. `install-device` and `smoke-device` stop with
  a clear message when the phone is locked.
- `smoke-device` installs the self-test variant, which shares the bundle ID,
  so reinstall the normal build afterwards. `SMOKE_DEVICE_INSTALL=0` reruns
  the installed build, which gives a true warm run.
- The synthetic recording is overwritten with an empty file when the run ends.
- `make -C iOS PLATFORM=device binaries` compiles and links without signing.

Measured on an iPhone 15 Pro running iOS 26.6.2, with 2.4 s of synthetic speech, with the runtime and model the app
used before it moved onto the shared `SpeechEngine` and kea-b-0.1, which have not been measured on a device yet:

| Compute | Preparation | Transcription | Peak |
| --- | --- | --- | --- |
| Neural Engine, first launch after install | 67 s | 0.049 s | 165 MB |
| Neural Engine, later launches | 0.69 s | 0.040 s | 166 MB |
| CPU only (self-test only) | 61 s | 0.52 s | 3.2 GB |

The Neural Engine preparation is cached across launches. iOS may discard that
cache (on a nearly full iPhone this has been seen about once a day), and the
next launch prepares cold again.

## App Store build

`CHANNEL=appstore` builds the production app: `com.audeolabs.sorello.ios`
(keyboard `.keyboard`, Live Activity `.activity`), App Group `group.com.audeolabs.sorello.ios`, URL
scheme `sorello`, universal link
`https://audeolabs.com/sorello/dictate`, display name "Sorello" and
the production icon, into `build/appstore/`. It always builds for the device,
refuses the self-test variant, an empty or non-https `UNIVERSAL_LINK`, needs
the model, and accepts only App Store distribution profiles.

One-time setup in the Apple Developer account, on the Mac:

1. Register the production App IDs (app, keyboard and
   `com.audeolabs.sorello.ios.activity`) and App Group, for example with the
   signing helper above set to the production identifiers, and enable the
   **Associated Domains** capability on the app's App ID
   `com.audeolabs.sorello.ios` (not the keyboard's).
2. Create an **Apple Distribution** certificate (Xcode → Settings → Accounts →
   Manage Certificates) and an **App Store** provisioning profile for the app
   and for the keyboard, each with the App Group, and one for the Live
   Activity, with no capability. The app's profile must
   include Associated Domains (`applinks:audeolabs.com`); regenerate it
   after enabling the capability, or the build stops naming it.
3. Create the app record in App Store Connect, and an App Store Connect API key
   (Users and Access → Integrations) saved as
   `~/.appstoreconnect/private_keys/AuthKey_<key id>.p8`. The key is a secret:
   never copy it into the repository.

Then, in Terminal.app (signing needs the unlocked keychain):

```bash
P="$HOME/Library/Developer/Xcode/UserData/Provisioning Profiles"
STORE=(CHANNEL=appstore CODESIGN_IDENTITY="Apple Distribution: Name (XXXXXXXXXX)" TEAM_ID=XXXXXXXXXX
       APP_PROFILE="$P/<app-store-app-uuid>.mobileprovision" KEYBOARD_PROFILE="$P/<app-store-keyboard-uuid>.mobileprovision"
       ACTIVITY_PROFILE="$P/<app-store-activity-uuid>.mobileprovision" SORELLO_MODEL_DIR=/path/to/model)
make -C iOS ipa appstore-check "${STORE[@]}"          # build/appstore/Sorello.ipa, checked locally
make -C iOS appstore-validate "${STORE[@]}" ASC_KEY_ID=<key id> ASC_ISSUER_ID=<issuer id>   # Apple's checks
make -C iOS appstore-upload "${STORE[@]}" ASC_KEY_ID=<key id> ASC_ISSUER_ID=<issuer id>     # to App Store Connect
```

- `BUILD_NUMBER` must grow with every upload of the same version
  (`CFBundleShortVersionString`, in `Config/*-Info.plist`). An App Store
  build takes the number of commits in `HEAD`'s history unless it is
  given, which grows along a branch's history. Another build with the same
  number, such as a second build of the same commit (the keyboard dictation
  experiment's) or a commit on another branch with as long a history, gives
  one such as `720.1`.
- An App Store build's app names its commit in its `Info.plist`
  (`SorelloSourceCommit`), followed by `-dirty` when the app's files, the
  package's or the shared resources had changes not committed.
  `appstore-upload` sends only a build of a commit that is on GitHub, with
  nothing uncommitted, and once Apple has taken it, tags that commit
  `ios-v<version>-<build>` and pushes the tag
  (`scripts/upload-provenance.sh`). The iPhone app's release notes start
  from the last such tag.
- `appstore-check` (`scripts/check-appstore-bundle.sh`) reads only the build,
  and checks the app inside the `.ipa`. It checks:
  - the identifiers and matching versions of all three bundles, a universal
    keyboard and Live Activity, exactly those two extensions, the
    WidgetKit extension point and `NSSupportsLiveActivities`
  - the compiled, opaque 1024-pixel icon
  - the Unicode licence of the emoji data in the keyboard
  - the three privacy manifests, with only reasons Apple defines
  - the Xcode build metadata and export compliance
  - the model: the build the pin lists for the app's `MinimumOSVersion`,
    chosen as the build chooses it, exactly the files its manifest lists, each
    matching its SHA-256, with the pin and the model's notices beside it
  - that no self-test code is present
  - which keyboard it is, and says so: the standard one, or the keyboard
    dictation experiment's, which fails unless the same command sets
    `KEYBOARD_DICTATION=1` (and then states the app's microphone sentence);
    `appstore-validate` and `appstore-upload` run this check on the `.ipa`
    they send, with their own `KEYBOARD_DICTATION`, and stop if it fails. An
    experiment build goes to internal tester groups only
  - that no executable names a networking API, and that the keyboard and the
    Live Activity hold nothing of the shared modules they must not reach
    (`scripts/check-binaries.sh`, which `make -C iOS check` also runs on the
    simulator build)
  - the distribution signature, and unexpired App Store profiles that
    authorize the signing certificate
  - the entitlements: no `get-task-allow`, `beta-reports-active` for
    TestFlight, the App Group (none on the Live Activity), and Associated
    Domains `applinks:audeolabs.com` on the app only, granted by its
    profile
  - `SorelloUniversalLink` in the app's and the keyboard's Info.plists
  - the App Intents metadata of the app and the Live Activity: the two
    controls' audio recording intents and the Live Activity's Note asking for
    authentication, its Stop never, and every one running in the background
    only
  - the `.ipa` layout
- `appstore-validate` and `appstore-upload` send the `.ipa` to Apple. They run
  `appstore-check` first, and nothing else ever runs them.

### Universal link

Any app can register the `sorello` scheme, and iOS does not define which app
opens it, so another app could receive the keyboard's bounce and show a fake
Sorello screen. With `UNIVERSAL_LINK` set, the keyboard opens that https URL
instead, universal-links-only: iOS opens it only in the app verified for the
domain, never in Safari or another app, and if it cannot, the keyboard shows
"Open Sorello". The app is signed with
`com.apple.developer.associated-domains` = `["applinks:<host>"]`, and device
builds check that its profile grants Associated Domains. The keyboard gets no
new entitlement, and the scheme stays registered for the simulator, e2e and
dev builds.

- App Store builds always use `https://audeolabs.com/sorello/dictate`.
- Dev builds leave it empty and bounce with the scheme. To try the universal
  link on a device, enable Associated Domains on
  `com.audeolabs.sorello.ios.dev`, regenerate its development profile, and
  build with `UNIVERSAL_LINK=https://audeolabs.com/sorello-dev/dictate`.
- The association file is
  `https://audeolabs.com/.well-known/apple-app-site-association`, deployed
  from the separate `audeolabs-site` repository. It maps
  `/sorello/dictate` to `5X346GR227.com.audeolabs.sorello.ios` and
  `/sorello-dev/dictate` to `5X346GR227.com.audeolabs.sorello.ios.dev`.
  iOS fetches it (through Apple's CDN) when the app is installed; the app has
  no network code for it. Without it the bounce never opens Sorello.
- Keep the file served for as long as any installed build names its domain,
  and keep it there while the site moves. An iPhone that fails to fetch it
  when Sorello is installed or updated can go on showing "Open Sorello" for
  days, until iOS checks again; deleting and reinstalling the app makes it
  check at once. Settings → Developer → Universal Links → Diagnostics shows
  whether the link is verified.

## Using the keyboard

- **Dictation:** the top bar has Start, which grows into Stop with a wave
  that follows your voice while recording, Cancel, "Insert last dictation",
  and **Undo** for the last insertion.
  - Undo is offered only until you type, move the cursor, change fields or
    hide the keyboard, or 30 s pass.
  - It removes text only as far as the visible context proves it was the
    dictation.
  - Start's dot shows the session: a heartbeat ring while one is ready,
    breathing while its model prepares, and still while there is none (Start
    then opens Sorello).
  - **Left-handed** (Home → Keyboard, off by default; applies the next time
    the keyboard appears) puts Start, the recording and Cancel at the bar's
    left and the menu at its right.
- **Typing:** QWERTY with `123`, `#+=`, an emoji panel and press-and-hold
  accents, and swipe typing with a swipe bundle. It has Apple-style
  shift (double-tap for caps lock), auto-capitalization and the double-space
  period. Keys play a light haptic (Typing haptics, on by default; needs Full
  Access).
- **Emoji search:** type `:` and the start of a name, after a space or at the
  start of a field, and the bar offers matching emoji: `:heart` offers ❤️, and
  a tap puts it in place of `:heart`. Space keeps what you typed. It needs no
  Full Access, and the emoji you choose lead the panel's recents.
- **Autocorrect and soft key edges** (Home → Keyboard, on by default, need
  Full Access; each switch applies the next time the keyboard appears):
  - Soft key edges: a tap near a key's edge may type the likelier neighbour.
  - Autocorrect: at space, Return or `. , ! ? ; :` the word before it may be
    replaced, and the bar shows the typed word, the correction and
    suggestions to choose from. Delete right after a correction puts your
    word back, and that word is left alone until the keyboard restarts; the
    bar then offers "Never correct" to keep it uncorrected for good.
    Diagnostics → "Forget never-correct words" clears those. Only words the
    keyboard typed whole, after a space or punctuation it typed, are
    corrected; swiped words, text already in the field, words edited after
    moving the cursor, and secure fields are left alone.
- **Trackpad:** touch and hold space (about 0.4 s) and the keys blank out.
  - Drag to move the cursor horizontally, by character, or vertically, by
    line, keeping the column.
  - Faster swipes travel further.
  - Diagnostics → Cursor has sensitivity and acceleration sliders for tuning
    against Apple's keyboard.
- **Delete:** after dictation, tap once to remove ending punctuation
  while keeping the last word. When the key is filled, each tap removes
  a word. Holding follows the same steps and stops at the start of the
  dictation. Typing, moving the cursor or waiting 30 seconds restores
  normal Delete. With the ordinary key, hold to repeat and after about
  2.5 seconds it deletes whole words.
- Apple's own globe and dictation microphone below the keyboard belong to iOS
  and cannot be replaced. Turning off Settings → General → Keyboard → Enable
  Dictation hides Apple's microphone system-wide.

## Notes

Home → Notes keeps voice notes: Record transcribes as you speak, into a note
sealed on the iPhone. Recording never asks for Face ID; reading, searching and
editing do (the passcode is the fallback), so Notes needs a device passcode.

- **First use** sets up the vault and offers a recovery code. The code is the
  only way into your notes on another iPhone; Sorello cannot recover it. Make
  or replace it later in Notes settings (the gear).
- **A note** shows its words as they settle, the last few dimmed until they
  do. Stop ends it; the note is then an ordinary text field, and Resume
  records again at the cursor. The trash deletes it.
- **The list:** swipe a note right to pin it to the top (or unpin it), or
  left to delete it.
- **Locking:** Notes locks when Sorello leaves the screen, when the iPhone
  locks, and on Lock now in Notes settings. A recording goes on; Unlock shows
  what it wrote meanwhile. Opening Notes from Home asks for Face ID at once.
- **Erase all notes** (Notes settings) deletes every note and the recovery
  code.

## The session in the Dynamic Island

While a session is on, it shows as a Live Activity in the Dynamic Island and
on the Lock Screen: ready with the time left, recording with its elapsed time,
then transcribing (or preparing the model), and gone the moment the session
ends. Tapping it opens Sorello. It carries only the session's phase and its
timer dates, never a transcript, audio or anything about the app you dictate
into, and the app sends it nothing over the network. iOS asks once whether to
allow Live Activities from Sorello; with them off (Settings → Sorello →
Live Activities) the session works the same and the app never asks again.
ARCHITECTURE.md, "Live Activity", has the rules.

## The Dictation Session control

"Dictation Session" starts a session without opening Sorello, and ends the
one running. Put it on the Action button (Settings → Action Button → Controls
→ Sorello), in Control Center or on the Lock Screen. On a locked iPhone it
asks for Face ID first. A session it starts needs its Live Activity: with Live
Activities off, or before the microphone is allowed, it says to open Sorello,
and opening the app within 30 seconds starts the session there.
ARCHITECTURE.md, "Session control", has the rules.

## The Voice Note control

"Voice Note" starts a voice note in a new note without opening Sorello,
starting a session if none runs, and the next press stops it. It goes where
"Dictation Session" goes. On a locked iPhone it asks for Face ID first. While a
note records, the Live Activity reads "Recording note" and has a Stop button,
which works on a locked iPhone without Face ID; while the session is ready, it
has a Note button once notes are set up. When a start needs the app (no notes
yet, the microphone, Live Activities off) it says why in one sentence.
ARCHITECTURE.md, "Voice Note control", has the rules.

## Reporting a bug

Open **Report a bug** on the app's home screen, then **Write email** to open a
draft addressed to `support@audeolabs.com`. Review and edit it in your
email app before sending, or cancel without sending. The draft asks for steps
to reproduce, expected behavior, and what happened; it includes only the app
version/build, iOS version, and generic device type (iPhone or iPad). It attaches
no audio, transcripts, logs, or other user data. If no email app handles the
draft, the address and draft remain selectable for use in an email app.

## Manual tests

These need a person at a device, or an agent with computer use at the
simulator. Record results before merge. The device rows are required by
AGENTS.md.

Setup and session:
- [x] Privacy policy: the home-screen link opens the public policy in the browser only after a tap; the link sends no dictation, recordings, or app metadata. Simulator verification passed on 2026-10-14 with build 9: the link opened the published policy in Safari, and its mobile layout was readable. The user also confirmed the privacy-policy link opens correctly on the physical iPhone in TestFlight 0.1.0 (9) on 2026-10-14.
- [ ] Report a bug: the home-screen row opens the draft preview; Write email opens the configured email app with the correct recipient, subject, prompts, and version/device metadata; cancel sends nothing. With no email handler, the app shows the fallback and the address/draft remain readable and selectable. Check the layout on iPhone and iPad.
- [x] Device-signed build installs; signatures and entitlements verified (2026-10-09).
- [ ] Model preparation and transcription on a device: Neural Engine cold and warm, and CPU only (self-test). Passed on 2026-10-09 with the runtime and model the app used before; not yet checked with the shared `SpeechEngine` and kea-b-0.1.
- [x] Dictation from the keyboard in another app through the bounce, on a device (the user, informally, 2026-10-09).
- [ ] Onboarding. Play the silent example and start setup. Check model progress while setting up. Only Continue precedes the system microphone prompt. Deny access and check Open Settings and Continue Without Dictation. Follow the keyboard and Full Access steps. Return from Settings or choose Try It Now. Typing alone stays in practice. Dictate a sentence, check Ready shows the inserted words, then Try Again and Done. Check Set Up Later, Finish Later, and Replay Setup from Home → Keyboard setup.
- [ ] Dark theme: every screen and sheet (Onboarding, Home, Keyboard setup, Dictionary and its sheets, Diagnostics, Report a bug, the bounce) is dark with readable text on its pills and rows, even with the system in light mode; the Home Screen, Settings and Spotlight icons show Sorello's mark, a row of dots rising into a green one.
- [ ] Bounce on iOS 26: the keyboard opens Sorello, "Listening" appears only once audio flows, swipe back, dictation inserts.
- [ ] Universal-link bounce (TestFlight, or a dev build with `UNIVERSAL_LINK=https://audeolabs.com/sorello-dev/dictate`): Start in another app opens Sorello, never Safari, from a cold launch and from the background; the menu's "Open Sorello" does too. With the association file unreachable or the app not associated (for example a fresh install before iOS fetches it), the keyboard shows "Open Sorello" and nothing else opens. Tapping the link in Notes opens Sorello without recording.
- [ ] Live Activity (iPhone with a Dynamic Island, and one without, for the Lock Screen and the banner): starting a session shows the mark in the island; Start on the keyboard in another app grows the coral dot and the elapsed time, Stop gives way to the transcribing glyph (preparing first after a restart) and then back to ready, each change quick and calm; long-press shows the expanded view with the timer glyph and the time left, or the recording time; with another app's Live Activity running, the minimal view; the Lock Screen view in dark and light; it goes at End session, idle expiry and a phone call; after force-quitting Sorello the activity reads "Session ended" once its time is past, and the next launch removes it; with Live Activities off, nothing shows and Sorello never asks. No sound or screen wake on any change. Simulator verification (iPhone 17 Pro, iOS 26.4, synthetic microphone, recorded with `simctl io recordVideo`, since screenshots leave out the island) passed on 2026-11-01 for the compact and expanded island, the Lock Screen in dark and light, End session, idle expiry, a killed app's "Session ended" and its removal at the next launch. Not yet checked: the minimal view (no other Live Activity source in the simulator), a phone call, Live Activities turned off, and a device.
- [ ] Voice notes outside the app (device): the Live Activity while a note starts, records (on battery, in its last five minutes in ember, and on power with the bolt), saves and is saved, on the Lock Screen and in the compact, minimal and expanded island; Note asks for Face ID on a locked iPhone and makes a new note, Stop does not ask; the one alert when the cap ends a note; after force-quitting Sorello during a note, the activity reads "Session ended" within four minutes. The "Voice Note" control on the Action button, in Control Center and on the Lock Screen, with Sorello not running, suspended and in front; its sentence with no notes yet, the microphone not allowed and Live Activities off. The keyboard's Stop note in another app, right- and left-handed. Not yet checked.
- [ ] Dictation Session control (device; Action button, Control Center and Lock Screen): with Sorello not running, suspended, and in front, a press starts a session without opening the app (the island and the microphone indicator appear), Start on the keyboard in another app then dictates without a bounce, and the next press ends the session. iOS shows it as an action, not as opening Sorello. On a locked iPhone it asks for Face ID first; a press within 20 s of locking never starts the microphone on its own. With Live Activities off, or the microphone not yet allowed, it says to open Sorello, and opening it within 30 s starts the session there. Simulator verification (iPhone 17 Pro, iOS 26.4) passed on 2026-11-05 for the registration only: linkd indexed the intent from the app and the extension, and chronod listed the control (then named "Flow Session") with `isLauncher: NO`. The press itself is not yet checked.
- [ ] Session keep-alive: second dictation without an app switch; the idle countdown resets; the session ends at idle expiry, a call and End session; a lock cancels a dictation in progress but keeps the session.
- [ ] Model readiness: start a session, then Diagnostics → Release model now; the model stays "Not prepared yet" while idle, and the keyboard's Start keeps its aurora dot (VoiceOver: "Model loads when you dictate"). Swipe to another app and tap Start: the recording island records while preparation runs (VoiceOver: "Model loading"), and after Stop the wait's shimmer pill shows (also with a swipe candidate strip or the Insert last chip showing) until the transcript inserts (brief on a warm model; long after a cold preparation). While the model prepares with the keyboard idle, Start's dot breathes. Release the model again during a dictation: it is released only after the dictation ends.
- [ ] Status glyphs: with a session, Start's aurora dot sends out a heartbeat ring and the bar's middle is empty; with none the dot is still, and Start stays Start while iOS asks to open Sorello (declining leaves it as it was, with "Open Sorello to start a session"); VoiceOver reads the session's time left from Start.
- [ ] Left-handed (Home → Keyboard, off by default; applies the next time the keyboard appears): Start and the recording island at the bar's left, Cancel on the island's right in reach of the left thumb, the menu, Undo and "Insert last dictation" at the right; Stop's reach takes q and w while recording and p still types; Cancel and Undo work; off, the bar is as before.
- [ ] Background capture survives a Bluetooth route change, or the session ends with a clear error.
- [ ] Headphones notice: with AirPods connected and Use iPhone microphone on, the bounce's Listening screen reads "Recording from your iPhone, not your headphones"; with it off, "Recording through your headphones"; with no headphones, no notice. Connecting or disconnecting them while Listening updates it. On an SE-size iPhone while the model prepares, Stop and Cancel stay on screen and the rest scrolls. Simulator verification (synthetic route, `E2E_HEADPHONES`, iPhone 17 Pro and iPhone SE) passed on 2026-10-29; device check pending.
- [ ] Bluetooth high-quality recording: with Use iPhone microphone off and AirPods that support it, during a session the route's input reads `bluetoothMicrophoneExtension?.highQualityRecording.isEnabled == true` in the debugger (nothing in the app shows it), Home shows Bluetooth, the Listening screen reads "Recording through your headphones", and a dictation transcribes. With headphones that don't support it, the hands-free profile records and dictation works without an error. Simulator verification (no Bluetooth: the live session's category options include `.bluetoothHighQualityRecording` with the choice off and not with it on, mode `.default`) passed on 2026-12-08; device check pending.
- [ ] Field binding: dictate into Reminders' title, switch to its notes mid-request; no auto-insert into the notes, and the chip appears.
- [ ] Undo: removes exactly the dictation; disappears after typing, cursor moves, 30 s, or hiding the keyboard.
- [ ] Kill Sorello during recording: the request reports interrupted and never restarts; no result file remains.
- [ ] Battery: 30 min idle session vs no session (and vs Wispr Flow if installed).
- [ ] Device lock: with a session open, lock; the orange indicator stays on the lock screen. Unlock and dictate from another app without opening Sorello. Lock during a dictation: it is cancelled and the keyboard shows "Dictation stopped when iPhone locked". Leave it locked past the session length: the session ends and the indicator disappears. Then unlock and tap Start on the keyboard in another app: the first bounce starts a new session, with no "iPhone was locked" screen. Swipe back during a dictation, let it finish, then open Sorello from the Home Screen: it shows Home, not the old bounce screen.
- [ ] Peak memory during a 5-minute dictation; no jetsam in the background.
- [ ] Voice notes (device; ARCHITECTURE.md, "Manual verification"): making the vault asks for nothing and needs a passcode (none set: Notes says so and makes nothing); Unlock asks for Face ID, with the passcode after a failed match; the recovery code restores the notes after the passcode is turned off and on again; record a note, lock the iPhone, speak for a minute, unlock, and read Diagnostics → Last voice note (pieces while locked), then the note; nothing of a note shows after Sorello leaves the screen or the iPhone locks, nor in the app switcher; opening Notes from Home asks for Face ID at once, but coming back from a note, after Lock now or from the background does not, and swiping a row pins, unpins and (after its confirmation) deletes it, with VoiceOver too. Simulator verification (iPhone 17 Pro and iPhone SE at the largest text size, iOS 27.0, synthetic microphone) passed on 2026-11-17 for making the vault, the recovery code, the live text and its tail, Stop, editing, Resume at the cursor, search, locking in the background and with Lock now, recording on a locked vault, restoring with the code after the keychain was reset, Delete and Erase all notes. Not yet checked: everything on a device, and the keyboard's Start in a note (Full Access could not be granted headlessly).

Keyboard (compare side by side with Apple's keyboard in a note with soft-wrapped, short and blank lines):
- [ ] Hold-to-trackpad delay feels the same as Apple's.
- [ ] Slow drags land between each pair of letters; fast swipes travel similar distances.
- [ ] Vertical moves across soft-wrapped lines, short lines and blank lines keep the column.
- [ ] Held delete switches to words at a similar time and pace.
- [ ] Shift, caps lock, auto-capitalization, double-space period, `123`/`#+=`, emoji and accent deletion.
- [ ] Two-thumb rollover, including space, keeps typing order.
- [ ] Punctuation (Notes, Messages and Safari). Highlight “Yes, we have 1,500, really.” including the period. The comma key removes both pauses and keeps the number. Select a short two-sentence passage just dictated and tap Join. The last mark stays, and the next sentence’s first word becomes lowercase except for I, its contractions and words like NASA. Try AA and aa (behind Aa when the bar is crowded). In an existing field place the caret at the start of the second sentence, then select both. Check that a short selection matching that visible context offers Join and a selection missing its middle never does. After dictating a sentence ending in a period, try ? and ! beside Undo on separate runs, then undo the entire dictation. Check VoiceOver labels, light and dark appearance, and the smallest phone width.
- [ ] Autocorrect (Home → Keyboard, on by default, with a bundle that has the `autocorrect` section): with it off, typing is unchanged, and without Full Access it is off. On, a mistyped word ("teh") is corrected at space, Return and `. , ! ? ; :`, in its case ("Teh" → "The", "TEH" → "THE"). Delete right after puts the typed word back without the space, and it is not corrected again until the keyboard restarts. After space or punctuation the bar shows the typed word, the correction and suggestions, and a choice replaces the word. Swiped words, password fields and words typed with accents are left alone. Check Notes, Messages, Safari and a WebKit field for a lagging proxy.
- [ ] Soft key edges (Home → Keyboard, on by default, with a bundle that has the `tap` section): a tap near a key's edge may type the likelier neighbour, and its callout shows the key that types; a tap at a key's centre always types that key. Off, or without Full Access or in a password field, every tap types its nearest key.
- [ ] Touch regions: fast taps on the top and bottom rows, and taps in the bar outside its controls, type without dropped letters; the Start capsule and chips still take their taps, Start also from the bar above it, and while dictating Stop also from the top-row keys under it (other keys still type); a quick skid types its key; a low tap above the space bar types the bottom row; delete takes taps just right of M.
- [ ] Never correct (autocorrect on, Full Access): after a revert (Delete right after a correction, or the typed word chosen on the strip) the top row shows "Never correct “word”" in the Undo chip's slot, not over a dictation in progress or its Undo chip. Typing on, switching fields or hiding the keyboard dismisses it and nothing is stored: after switching keyboards away and back, the word is corrected again. Tapping it keeps the word uncorrected after the keyboard restarts, in any case. Diagnostics shows "Forget never-correct words (N)"; forgetting them makes the word corrected again from the keyboard's next appearance. Check it in a password field (no correction, no offer).
- [ ] Notes, Messages, Mail and Safari fields: trackpad units, context windows, undo.
- [ ] Haptics only with Full Access; Typing haptics on key-down, off when the setting is off; VoiceOver labels; dark mode; landscape; SE-size layout.
- [ ] iPad (the keyboard is universal; the app runs in iPhone compatibility mode): the keyboard lays out and types in portrait and landscape, and dictation works through the bounce.
- [ ] Same height everywhere: the keyboard's top edge sits at the same height in Notes (fresh, and after visiting other apps), Messages, Safari (address bar and a page field) and Contacts, in portrait and landscape, with no band above the top row.
- [ ] Field keys: "@" and "." beside a narrower space bar in an email field (Contacts → new contact → email); ".", "/" and ".com" in a URL field (Contacts → URL), holding ".com" offers .org/.net/.edu/.us; "." beside space in Safari's address bar. No emoji key in email and URL fields.
- [ ] Press-and-hold: holding e, a, o, n, s, c, - . ' " $ ? ! shows the choices; sliding picks, lifting types; lifting without moving types the key itself. Fast typing, swipes, the callout, held delete and the space-bar trackpad are unchanged.
- [ ] Emoji: the face key opens the panel at the same height; recents first after use, the jump bar scrolls to a category, a tap inserts, delete and ABC work, recents survive a keyboard restart without Full Access.
- [ ] Emoji search: `:heart` after a space offers ❤️ first, a tap gives "❤️ " and ❤️ leads the panel's recents; `:hea` already offers it; `10:30`, `http://`, `Re:hi` and `:)` offer nothing; Space after `:heart` keeps it uncorrected; `:heart`, Space, Delete brings the emoji back; it works without Full Access, and is off in a URL field (Contacts → URL) and an email field; the emoji read as their names with VoiceOver.
- [ ] Return key: in a field with `enablesReturnKeyAutomatically` (Messages, Safari's address bar) Return looks disabled and does nothing while empty, and enables with the first character, typed or dictated.
- [ ] Menu: the keys dim under it, a tap outside the card closes it; it fits or scrolls in landscape and at the largest accessibility text sizes; "Full width" / "Chat bubble" switches the cursor's text width for this kind of field.
- [ ] Appearance and accessibility: a field asking for a dark keyboard gets one, others follow the system (Safari's address bar stays dark in dark mode); Bold Text, Increase Contrast and Reduce Motion as in ARCHITECTURE.md ("Top row").
