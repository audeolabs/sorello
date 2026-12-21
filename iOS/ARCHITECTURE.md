# Sorello for iPhone: architecture contract

Status: prototype. This document is the contract between the iOS components.
Every statement in it describes the code as it is on `main`.

## Changing this document

- A pull request that changes a rule edits the section that states it, in the
  same pull request. It does not append a dated note that supersedes an
  earlier statement.
- A rule is stated once. Other sections refer to it by name.
- Reasons, measurements and residual risks go in the pull request.
- Code comments cite sections by name, as `ARCHITECTURE.md, "Section"`,
  followed by a bold label inside the section where one helps
  (`"Word autocorrect", Never correct`). A pull request that renames a
  section or a label updates the comments that cite it.

## Goal

A Wispr Flow–style iPhone experience that is fully local: a custom keyboard
with a dictation button, backed by the same speech model and the same speech
engine the macOS app uses, which the app carries. Audio, transcripts and model
inference stay on the device. The app keeps one history, notes, sealed in a
vault that only the user's authentication opens ([Notes](#notes-notescore)).
There is no network code, telemetry, analytics or logging.

Custom keyboards do not appear everywhere. iOS substitutes the system keyboard
in secure text fields and phone-pad fields, and apps can reject custom
keyboards entirely. Those fields are out of scope.

## Platform constraints

1. **Keyboard extensions cannot record through AVFoundation** (iOS refuses
   an extension without the record-audio entitlement) and have a small memory
   limit. The model (about 138 MB) and audio capture live in the containing
   app. A web view's media capture is the one way left: WebKit records in
   its own process, under the containing app's microphone permission. The
   experiment [In-keyboard dictation](#in-keyboard-dictation-experiment)
   uses it, and measures whether the model fits in the keyboard's memory
   limit, which no one has measured for Sorello yet (another dictation
   keyboard reported about 176 MB on an iPhone 17 Pro with iOS 27.2).
2. **An app cannot start recording from the background**, except while
   iOS runs one of its `AudioRecordingIntent`s, which must show a Live
   Activity as recording starts or iOS stops the recording
   ([Session control](#session-control-activity-hostcore)). It can keep
   recording in the background if the audio session was activated in the
   foreground and the `audio` background mode is declared.
3. **Extensions have no supported API to open their containing app.** The
   keyboard "bounces" to the app by walking the responder chain
   (`HostAppLauncher`). This is experimental; the supported baseline is the
   user starting a session in the app. Any app can register a custom URL
   scheme and iOS does not define which one wins, so App Store builds bounce
   with a universal link instead, which iOS opens only in the app verified
   for its domain ([Identifiers](#identifiers)).
4. **iOS gives apps no API to switch back to the previous app.** The user
   returns with the system "◀ App" control or the home-indicator swipe.
5. **The GPU is unavailable in the background.** On iOS 27, background Neural
   Engine access requires the
   `com.apple.developer.background-tasks.continued-processing.inference`
   entitlement, which Sorello does not have.
6. The encoder targets the `ios19` Core ML opset, so the deployment target is
   **iOS 26.0**.
7. **A Live Activity starts only from the foreground**, or while iOS runs
   one of the app's `LiveActivityIntent`s, and its views run in
   a separate WidgetKit extension that cannot animate on its own: only content
   updates (with transitions of at most two seconds) and live timers move it.
   iOS leaves the Dynamic Island out of screenshots and screen recordings.

These lead to the "dictation session" design:

- A session starts **only at the user's request and unlocked**, in one of
  three ways: the user taps "Start session" in the app; the app arrives in
  the foreground (by the bounce or by the user) while a fresh `record` intent
  from the keyboard is waiting, and the host admits that request and starts
  recording at once, and the user swipes back; or the user presses the
  session control (the Action button, Control Center or the Lock Screen),
  which starts it without opening the app
  ([Session control](#session-control-activity-hostcore)).
- While the session is active, the app keeps one `AVAudioEngine` input
  running, in the background too, so later dictations start with no app
  switch. **Between dictations, captured buffers are dropped in the tap
  callback, unconverted, and never retained.**
- iOS shows its microphone indicator for the whole session, and the app
  explains this on Home.
- The session ends on idle expiry, an audio interruption (for example a
  call), a media-services reset, a capture failure it cannot recover from, or
  the user tapping "End session". The engine stops and the audio session
  deactivates. A device lock does not end it ([Device lock](#device-lock)).

While no session runs, the experiment
[In-keyboard dictation](#in-keyboard-dictation-experiment) lets the keyboard
record and transcribe one dictation by itself instead of bouncing to the app.

## Components

```
iOS/
  ARCHITECTURE.md          this contract
  README.md                build, run, simulator, device and manual-test instructions
  Makefile                 swiftc + make build (no Xcode project); SwiftPM builds the shared modules
  Shared/                  protocol, store and settings: app, keyboard and tests
  HostCore/                host logic: app and tests
  KeyboardCore/            keyboard logic: keyboard and tests
  NotesCore/               notes: the vault, sealing, storage, merging, library and search: app and tests
  App/                     containing app (SwiftUI, AVFoundation, Core ML, UIKit lifecycle)
  Keyboard/                keyboard extension (UIKit key area, SwiftUI top row, Core ML swipe encoder)
  ActivityCore/            the Live Activity's content state and the voice note intents' outcomes: app, Live
                           Activity extension and tests
  Activity/                widget extension (WidgetKit, SwiftUI): the Live Activity, its ActivityKit
                           attributes, the session control, the "Voice Note" control, and their App Intents
  Tests/                   dependency-free executable tests run on the macOS host
  Config/                  Info.plist, entitlements and privacy manifest templates
  scripts/                 build helpers and the App Store bundle checker
```

- `Shared/`, `HostCore/`, `ActivityCore/`, `KeyboardCore/` and `NotesCore/` import only Foundation, plus
  CoreFoundation for Darwin notifications, Synchronization for the
  shared-memory level slot in `Shared/` and the capture atomics and the
  custom dictionary's load in `HostCore/`, Accelerate for the level meter in `Shared/` and the
  tap and word models and the in-keyboard dictation's audio in `KeyboardCore/`, CryptoKit in `KeyboardCore/` (a
  digest) and `NotesCore/` (sealing), and two of Sorello's shared modules,
  which are Foundation-only too: `TextRules` in `Shared/` and `HostCore/`, and
  `DictionaryKit` in `HostCore/` and `KeyboardCore/`. So they compile for the
  macOS test runner.
  `HostCore/` also uses `NotesCore/`, to write voice notes. UIKit, SwiftUI,
  AVFoundation and Core ML belong in `App/` and `Keyboard/`.
- The shared modules are the package's at the repository root
  ([../ARCHITECTURE.md](../ARCHITECTURE.md), sections 2 and 13), linked as
  static libraries that SwiftPM builds. This app has no copy of what they
  hold.
- The app and keyboard also compile the Mac's `SpeakingRibbon.swift`
  (Foundation geometry, also in the host tests) and `RibbonDrawing.swift`
  (the Core Graphics renderer). The recording mark keeps each surface's
  own status colour independently of the ribbon's white-to-aurora gradient.
- The app is compiled from `App/`, `Shared/`, `HostCore/`, `NotesCore/`, `ActivityCore/`,
  `Activity/SessionActivityAttributes.swift`,
  `Activity/SessionControlIntent.swift` and `Activity/VoiceNoteIntents.swift`,
  and links `SorelloSpeech`:
  - `SpeechEngine`: the model runtime ([Transcription](#transcription)).
  - `DictionaryKit`: the custom dictionary's entries, validation, tokenizer,
    bias and casing ([Custom dictionary](#custom-dictionary)).
  - `TextRules`: "press enter", spoken delimiters and spoken numbers, and
    fitting a dictation to the text around the cursor.
  - `DictationCore`: the speech port's types the engine speaks in.
- The keyboard is compiled from `Keyboard/`, `Shared/` and `KeyboardCore/`
  and links `SorelloText`: `TextRules`, and `DictionaryKit` for its
  correction rules ([Dictation corrections](#dictation-corrections)). An
  experiment build links `SorelloSpeech` instead, which adds `SpeechEngine`
  and `DictationCore` for
  [In-keyboard dictation](#in-keyboard-dictation-experiment), the only
  time the keyboard loads the model or captures audio. It has no
  dictionary: the entries are the app's
  ([Custom dictionary](#custom-dictionary)). It never links `HostCore` or
  `NotesCore`.
- The Live Activity extension is compiled from `Activity/`, `ActivityCore/`
  and `KeyboardCore/RingMark.swift` with `KeyboardCore/KeyboardLayout.swift`
  (the ring mark and its box) and `KeyboardCore/DotWave.swift` (the strip's
  swell, the keyboard wave's) only. It reads no files, settings or App Group
  ([Live Activity](#live-activity-activity-activitycore)).

## Identifiers

The Makefile injects these into the Info.plists:

| Variable | Default (`CHANNEL=dev`) | `CHANNEL=appstore` |
| --- | --- | --- |
| `BUNDLE_ID` | `com.audeolabs.sorello.ios.dev` | `com.audeolabs.sorello.ios` |
| keyboard bundle ID | `$(BUNDLE_ID).keyboard` | `$(BUNDLE_ID).keyboard` |
| Live Activity bundle ID | `$(BUNDLE_ID).activity` | `$(BUNDLE_ID).activity` |
| `APP_GROUP` | `group.$(BUNDLE_ID)` | `group.$(BUNDLE_ID)` |
| `URL_SCHEME` | `sorello-dev` | `sorello` |
| `UNIVERSAL_LINK` | empty | `https://audeolabs.com/sorello/dictate` |
| `DISPLAY_NAME` | `Sorello Dev` | `Sorello` |

The app's and the keyboard's Info.plists carry `SorelloAppGroupIdentifier`
and `SorelloURLScheme`, and `SorelloUniversalLink` when `UNIVERSAL_LINK`
is set. The Live Activity extension's carries none of them.
`SorelloConfiguration.main` (Shared) reads them and rejects an empty value,
an unexpanded `$(VARIABLE)` and an invalid URL scheme, so no Swift file
hardcodes an identifier.

- **Universal link.** Valid only as https with a host of letters, digits,
  `-` and `.`, a path other than the root, and no user, password, port,
  query, fragment, whitespace or `$(`. A present but invalid value fails the
  whole configuration closed, as a bad scheme does; it never falls back to
  the scheme. `dictateURL`, what the keyboard opens, is the universal link
  when one is set, else `<scheme>://dictate`.
- **Signing.** With `UNIVERSAL_LINK` set, only the app is signed with
  `com.apple.developer.associated-domains` = `["applinks:<host>"]`; the
  keyboard and the Live Activity get nothing new. Device builds stop unless the app's profile
  grants Associated Domains (`*` or that entry). Empty, the bundles have no
  key and no entitlement.
- **Channels.** `CHANNEL=appstore` refuses an empty or non-https value. Dev,
  simulator, self-test and e2e builds leave it empty and bounce with the
  scheme; `https://audeolabs.com/sorello-dev/dictate` is the dev device
  opt-in. The scheme stays in `CFBundleURLTypes` in every build.
- **Association file.** iOS fetches
  `https://audeolabs.com/.well-known/apple-app-site-association`, deployed
  from the separate `audeolabs-site` repository, itself; the app has no
  network code for it.
- **Stored names.** The app is published under Audeo Labs with these
  identifiers. It does not replace the LocalFlow app TestFlight carried
  before, which keeps its own identifiers and its association file on
  wildernesslabs.ai; nothing is carried over from it. From the first upload a
  name that an installed copy, or iOS on its behalf, has stored keeps its
  value in every build, and is written in one place with a comment that says
  it is kept, so that an update replaces the app people have and keeps what
  they set up. Besides every identifier in the table but the display name,
  these keep their names:
  - `Library/Caches/SorelloDictation/` in the App Group container, the
    shared files ([Files](#files); `SharedDictationStore`, and the
    Makefile's `E2E_SHARED_DIR`);
  - `Library/Application Support/SorelloAutocorrect/` in the App Group
    container, the never-correct words ([Word autocorrect](#word-autocorrect);
    `NeverCorrectStore`);
  - `Library/Application Support/SorelloNotes/` in the app's own container,
    the notes, with the names of the files and directories in it, and the
    Keychain item of the vault secret, service `SorelloNotes` and account
    `vault-secret`, all in `NoteStoredNames`; and the notes' record format:
    its magic, version, kinds and the labels its keys are derived with
    (`NoteSealing`, `NoteVaultKeys`, `NoteRecoveryCode`)
    ([Notes](#notes-notescore));
  - `emojiRecents` in the keyboard's own `UserDefaults`, the emoji
    recents (`EmojiRecentsStore`);
  - the session control's kind `SessionControl` (`SessionControlWidget`),
    the type name of its App Intent `ToggleFlowSessionIntent`, the "Voice
    Note" control's kind `VoiceNoteControl` (`VoiceNoteControlWidget`), the
    type names of the voice note's App Intents `ToggleVoiceNoteIntent`,
    `StartVoiceNoteIntent` and `StopVoiceNoteIntent` (`VoiceNoteIntents`),
    and the Live Activity's attributes type `SessionActivityAttributes`, which
    iOS binds a placed control, a running activity and its buttons to;
  - the `LF` binary formats and their magic numbers (`LFBinaryFile`), made
    outside this repository ([Swipe typing](#swipe-typing)).

  The other `UserDefaults` keys ([Shared settings](#shared-settings-sharedsorellosettingsswift),
  `AppPreferences`, the dictionary's) and the files inside the first two
  directories carry no product name, and keep theirs too. The privacy
  policy's URL and the bug report's address are not stored, so they follow
  the publisher instead (`SupportContact`, [Bug report](#bug-report-hostcorebugreportemailswift)).

## Shared store and protocol (Shared/)

### Principles

- The keyboard and host communicate only through files in the App Group
  container plus Darwin notifications.
- **Notifications and URLs are wake-up hints only.** They carry no data and no
  authority: any process can post a Darwin notification or open the URL. All
  authority comes from files that only the app and the keyboard can write.
  Every reader also polls, so a dropped notification only adds latency. The
  keyboard reads result files on `.result`, and also when the polled status
  reports a completion it has not read for.
- The design is level-triggered: the keyboard writes the state it wants, and
  the host reconciles toward it and publishes the actual state.
- Each file has exactly one writer process.
- On iPhone only one keyboard instance is visible at a time. There are no
  per-request mailboxes; the stale-writer guard
  ([Keyboard presentation](#keyboard-presentation-sharedkeyboardpresenterswift-pure-tested))
  protects `finish` and `cancel`.

### Files

Directory: `<App Group container>/Library/Caches/SorelloDictation/`,
created on first write and marked `isExcludedFromBackup` (best effort).
Records are JSON (`JSONEncoder`, `.secondsSince1970` dates, sorted keys), and
each carries `schema: Int` (currently `1`).

| File | Writer | Reader | Content | Protection (device) |
| --- | --- | --- | --- | --- |
| `intent.json` | keyboard | host | `KeyboardIntent`: the latest dictation request | class A, `.complete` |
| `presence.json` | keyboard | host | `KeyboardPresence`: a visible keyboard with Full Access | class C, `.completeUntilFirstUserAuthentication` |
| `status.json` | host | keyboard | `HostStatus`: run, session, capture, model, dictation and voice note state | class C |
| `level.shm` | host | keyboard | 64-byte `mmap` seqlock (`SharedLevelSlot`): live 10 Hz recording level, run/request IDs and timestamp (content-free) | class C |
| `result-<UUID>.json` | host | keyboard | `DictationResult`: one finished transcript | class A |
| `added-word.json` | keyboard | host | `AddedWord`: a word the user tapped "Add to dictionary" for | class A |
| `keyboard-dictation.json` | keyboard (experiment builds) | host, keyboard | `KeyboardDictationRecord`: the last in-keyboard dictation's steps, content-free ([In-keyboard dictation](#in-keyboard-dictation-experiment)) | class C |

- Class A applies on devices only. The simulator does not enforce data
  protection and macOS refuses class A to unentitled processes, so both use
  class C.
- **Staged writes.** Every write goes to a uniquely named
  `.staging-<UUID>.tmp` file in the same directory, written with the
  destination's protection class, then renamed over the destination. A reader
  sees the old or the new record, never part of one. The keyboard's
  `keyboard-dictation.json` is staged as `.staging-kd-<UUID>.tmp` instead
  (Staging sweeps). Foundation's `.atomic`
  option is not used, because its temporary file escapes the staging sweeps.
- **Claim by rename.** Every result removal (the keyboard's claim, and every
  purge) first renames the file to a private staging name and deletes it from
  there. Only the host takes `added-word.json` that way; the keyboard's
  removal of an expired one follows "One added word" below. Only one rename of a name can succeed, so exactly one caller sees
  `.removed`. Concurrent `unlink` calls on APFS can all report success, so
  they are not used to decide a claim.
- **One added word.** `added-word.json` has one fixed name: a new word is
  written over an unclaimed one, which is then lost (one word is offered per
  dictation, so two taps that close together cannot happen in practice). The
  host claims it and deletes it at once
  ([Custom dictionary](#custom-dictionary), Words from corrections). Either
  process deletes it once it is not fresh within `addedWordTTL` (judged by
  `issuedAt`, or by the file's modification date when the record cannot be
  read): the keyboard when it appears, on every result read, and, while it
  is visible with Full Access after writing one, at that file's deadline and
  every `cleanupRetryInterval` after a failed removal until it is gone; the
  host at launch, on every heartbeat while live, and at session end. The
  host's purge is its claim: it takes the file (rename, then judge the
  private copy), deletes a copy that is stale or malformed and decides a
  fresh one, so it never sets a fresh word aside. The keyboard, the file's
  only writer, writes and purges on its main thread, so its purge never
  meets its own write: it judges the file where it lies and removes it by
  name only when that reading is past `addedWordTTL`. A removal that finds
  the name gone (the host took it meanwhile) has nothing left to do. The file can
  outlive `addedWordTTL` only while neither process runs, as a result file
  can.
- **Staging sweeps.** `purgeExpiredResults` also deletes staging files older
  than `resultTTL`. At launch, before writing anything, the host deletes
  staging files of any age (`purgeStagingFiles(olderThan: 0, now:)`): a
  writer that died before renaming may have left a transcript in one. It
  leaves the keyboard's `.staging-kd-` files, which hold no content and may
  belong to a keyboard writing at that moment; the age sweep removes them.
- **Live level slot (`level.shm`).** While recording a keyboard dictation,
  the host publishes 10 Hz audio levels into `level.shm` (`SharedLevelWriter`)
  rather than rewriting `status.json` or posting `.status`. The file is
  64 bytes (8 × `Atomic<UInt64>`): magic `"SRLV"` + version 1, an atomic
  seqlock sequence (odd while writing, even when stable), `hostRunID`,
  `requestID`, timestamp (`timeIntervalSinceReferenceDate` bits), and clamped
  `Float` level with an active flag. On first write, the host stages 64 zero
  bytes with class C protection via `AtomicRecordFiles`, excludes it from
  backup, and maps it `PROT_READ | PROT_WRITE, MAP_SHARED` (`O_NOFOLLOW`).
  The keyboard (`SharedLevelReader`) opens it `O_RDONLY | O_NOFOLLOW` and maps
  `PROT_READ, MAP_SHARED` without ever creating files or directories, reads
  lock-free seqlock snapshots with zero syscalls in steady state, and remaps
  if the inode changes and `hostRunID` differs. Clearing writes an inactive
  sample without creating a missing file. The slot carries no audio or text;
  `status.json` keeps `level` and `schema` 1 unchanged for transitions,
  heartbeats and fallback.
- Darwin notification names are `"\(appGroupID).intent"`, `.presence` (never
  posted), `.status`, `.result` and `.addedWord`, each posted after the
  matching write.

### Reading records

`SharedDictationStore` returns `StoreRead<Value>`: `value`, `absent`,
`incompatible` or `unreadable`.

- `absent`: the file does not exist.
- `incompatible`: the record has an unknown `schema`. `read` decodes the
  record in one pass and checks `schema == DictationProtocol.schema`, probing
  `schema` separately only when decoding fails so unknown schemas still
  report `incompatible` without double decoding on the normal path. The
  keyboard shows "Update Sorello"; the host ignores the record.
- `unreadable`: corrupt JSON, a file protected because the device is locked,
  an I/O error, or a result file whose `requestID` differs from its name.
  Callers treat it as absent, never crash and never log content.

### Time

Every freshness check is `DictationProtocol.isFresh`: with
`age = now - timestamp`, it requires `-clockSkewTolerance <= age <= ttl`, with
`clockSkewTolerance = 2 s`. A backward clock jump makes a record stale (fail
closed), never fresh. Every rule takes `now` as a parameter, so tests are
deterministic.

### Types (normative; Shared/DictationProtocol.swift)

```swift
enum DictationProtocol {
    static let schema = 1
    static let heartbeatInterval: TimeInterval = 1          // host rewrites status at least this often while running a session
    static let livenessTimeout: TimeInterval = 3            // keyboard treats an older heartbeat as "host not running"
    static let clockSkewTolerance: TimeInterval = 2
    static let pendingRecordTTL: TimeInterval = 20          // admission window for a record intent (covers launch/bounce)
    static let startupTimeout: TimeInterval = 10            // admission -> first audio buffer, else failed(.startupTimeout)
    static let captureFreshness: TimeInterval = 1           // captureReady requires an input buffer this recent
    static let keyboardPresenceInterval: TimeInterval = 1   // keyboard rewrites presence this often while visible
    static let keyboardPresenceTimeout: TimeInterval = 15   // see "Keyboard presence"
    static let maxDictationDuration: TimeInterval = 300     // host auto-finishes a recording after this
    static let resultTTL: TimeInterval = 60                 // insertion window; expired results are deleted by either process
    static let addedWordTTL: TimeInterval = 60              // an unclaimed added-word.json is deleted by either process after this
}

struct KeyboardIntent: Codable, Equatable, Sendable {
    enum Action: String, Codable, Sendable { case record, finish, cancel, stopNote }
    var schema: Int = DictationProtocol.schema
    var requestID: UUID
    var action: Action
    var keyboardInstanceID: UUID   // the UIInputViewController instance that wrote this action
    var issuedAt: Date
}

struct KeyboardPresence: Codable, Equatable, Sendable {
    var schema: Int = DictationProtocol.schema
    var keyboardInstanceID: UUID
    var seenAt: Date
    var insertion: KeyboardInsertion?  // optional, see Keyboard presence
}

struct KeyboardInsertion: Codable, Equatable, Sendable {
    var hostRequestID: UUID?  // nil for in-keyboard dictation
    var createdAt: Date
    var sentAt: Date
}

struct HostStatus: Codable, Equatable, Sendable {
    enum Session: String, Codable, Sendable { case inactive, starting, active }
    enum Model: String, Codable, Sendable { case unavailable, notPrepared, preparing, ready, failed }
    var schema: Int = DictationProtocol.schema
    var hostRunID: UUID            // new for every host process launch
    var sessionID: UUID?
    var session: Session
    var captureReady: Bool         // engine running and an input buffer within captureFreshness
    var heartbeatAt: Date
    var sessionExpiresAt: Date?    // idle expiry; nil while a dictation is in progress
    var model: Model
    var dictation: DictationStatus?
    var level: Float = 0           // 0...1, meaningful only while recording
    var error: HostErrorCode?      // content-free, most recent session-level error
    var voiceNote: VoiceNoteStatus?  // the voice note preparing, recording or saving; absent when none
    var addedWord: AddedWordStatus?  // the last added word's outcome, for addedWordTTL; absent when none
}

struct VoiceNoteStatus: Codable, Equatable, Sendable {
    enum Phase: String, Codable, Sendable { case preparing, recording, saving }
    var phase: Phase
    var startedAt: Date            // when the note started (its start, not its first audio)
    var endsAt: Date?              // when the cap ends it, on battery; nil with power connected
    var onPower: Bool              // power is connected
}

struct DictationStatus: Codable, Equatable, Sendable {
    enum Phase: String, Codable, Sendable { case starting, recording, transcribing, completed, failed, cancelled }
    var requestID: UUID
    var hostRunID: UUID            // the run that admitted this request
    var phase: Phase
    var error: HostErrorCode?      // set when phase == .failed (or .cancelled by the host)
    var startedAt: Date
    var updatedAt: Date
}

enum HostErrorCode: String, Codable, Sendable {
    case microphonePermissionDenied, audioSessionFailed, startupTimeout, interrupted, deviceLocked,
         keyboardDismissed, sessionInactive, modelUnavailable, modelFailed, transcriptionFailed,
         backgroundTimeExpired, notRecording, tooLong, superseded, noteRecording
}

struct DictationResult: Codable, Equatable, Sendable {
    var schema: Int = DictationProtocol.schema
    var requestID: UUID
    var hostRunID: UUID
    var text: String               // already post-processed by the text rules (DictationRules)
    var pressEnter: Bool
    var createdAt: Date
}

struct AddedWord: Codable, Equatable, Sendable {
    var schema: Int = DictationProtocol.schema
    var id: UUID                   // this tap's; the host's outcome names it
    var requestID: UUID            // the dictation the word corrects
    var word: String               // the word or phrase to add, as the offer showed it
    var replacedStart: Int         // the dictation's words it replaces: whitespace-split indices of
    var replacedEnd: Int           //   DictationResult.text, half open (DictionaryKit `CorrectionOffer.replacedWords`)
    var issuedAt: Date
}

struct AddedWordStatus: Codable, Equatable, Sendable {
    enum Outcome: String, Codable, Sendable { case added, alreadyInDictionary, notHeard, notAdded }
    var id: UUID                   // the AddedWord's
    var outcome: Outcome
    var strength: Float?           // the strength saved, with .added only
    var decidedAt: Date
}
```

`addedWord` is the outcome of the last word the host claimed, kept until
`addedWordTTL` after `decidedAt`
([Custom dictionary](#custom-dictionary), Words from corrections). It holds no
word: the keyboard still has the word it sent.

`writeStatus` clamps `level` to 0...1 and writes 0 for a non-finite level, so
a heartbeat never fails to encode.

`voiceNote` is what the keyboard's bar and the Live Activity need of a voice
note, and nothing else: its phase, its dates and the power flag, never its text
or its note ([Voice notes](#voice-notes)). `stopNote` asks the host to stop the
voice note; its `requestID` names that one request, as a `record`'s does.
`noteRecording` is the code of a `record` refused while a voice note prepares
or records.

**Schema.** These records are still `schema` 1. Each addition is optional or a
new value, so a reader of this version decodes every older record unchanged
(an absent `voiceNote` or `addedWord` is nil). A record that holds a new value exists only
while the app and the keyboard of this version are installed, and they ship in
one bundle and update together; an older reader sees one only after a
downgrade, where it cannot decode it, reads it as `unreadable` and treats it as
absent, which fails closed. A new `schema` would instead make every record of
the version before read as `incompatible`, and show "Update Sorello" for
records an update itself left behind.

### Host reconciliation (Shared/HostReconciler.swift; pure, tested)

`HostReconciler.action(intent:current:knownRequestIDs:isForeground:sessionActive:now:)`
returns `none`, `start(R)`, `finish(R)`, `cancel(R)`, `reject(R, code)` or
`stopNote(R)`.

- An intent that is not a `.value` of the current schema: `none`.
- `record(R)`:
  - R is in `knownRequestIDs` or is `current` in any phase: `none`. A request
    is never restarted, even after host death.
  - The intent is not fresh within `pendingRecordTTL`: `none`.
  - Neither `sessionActive` nor `isForeground`: `reject(R, .sessionInactive)`.
  - Otherwise: `start(R)`.
- `finish(R)`:
  - `current` is R and recording: `finish(R)`.
  - `current` is R and starting: `cancel(R)`. Nothing was captured, so the
    host reports it failed with `.notRecording`.
  - `current` is R in any other phase: `none`.
  - Otherwise `reject(R, .notRecording)`, or `none` if R is known.
- `cancel(R)`: `cancel(R)` if `current` is R and starting, recording or
  transcribing; otherwise `none`. A keyboard `cancel` is reported as a plain
  cancellation.
- `stopNote(R)`: `none` if R is known or the intent is not fresh within
  `pendingRecordTTL`; otherwise `stopNote(R)`, whatever the dictation does.

How the host applies the actions is in [Admission](#admission).

### Keyboard presence

While visible, and only with Full Access, the keyboard rewrites
`presence.json` every `keyboardPresenceInterval`. The host's watchdog uses it
([Recording](#recording)). Automatic insertion of a nonempty dictation also
requests a presence write. For up to two seconds while still shown it carries
the request ID, result creation time and time of the proxy call. Never text,
length, document identity or a digest. A manual chip, typing, paste and
empty results issue no receipt. This optional field is for the onboarding
practice field only. It cannot authorize capture, claim a result or prove
the proxy delivered anything on its own.

### Keyboard presentation (Shared/KeyboardPresenter.swift; pure, tested)

`KeyboardPresenter.mode(access:status:intent:liveLevel:now:)`, with `KeyboardAccess` one
of `fullAccess`, `noFullAccess` or `containerUnavailable`. The modes, in order:

1. `needsFullAccess`: access is `noFullAccess`. The keys keep working;
   dictation does not.
2. `configurationError`: access is `containerUnavailable` (a missing
   entitlement or App Group).
3. `incompatible`: the status or the intent is `.incompatible`.
4. The host is **alive** when the status is a `.value`, `session == .active`,
   and the heartbeat is fresh within `livenessTimeout`.
5. If the host is alive and `status.dictation` is the latest intent's request
   R: starting → `starting`; recording → `recording(level:startedAt:)` (using
   `liveLevel.level` when `liveLevel` matches `status.hostRunID` and R and is
   fresh within `livenessTimeout`, else `status.level`);
   transcribing → `waitingForModel` while `status.model` is `preparing` or
   `notPrepared` (the recording waits for the model), otherwise
   `transcribing`. The intent, not the keyboard instance, names the request,
   so a new keyboard instance adopts a request another instance started (as
   after the bounce).
6. `voiceNote(recording:startedAt:)`: the status is a `.value` of the
   current schema, its heartbeat fresh within `livenessTimeout` (the session
   may still be starting), and its `voiceNote` preparing (`recording` false)
   or recording. A saving note shows nothing: the keyboard is free again. A
   `record` refused with `noteRecording` therefore shows as the note while it
   goes on, and as that error ("A voice note is recording") only once it has
   stopped.
7. `error(code)`: `status.dictation` is R and failed, or cancelled with an
   error, and its `updatedAt` is fresh within 5 s. A missing code reads as
   `.transcriptionFailed`.
8. `starting`: the latest intent is a fresh `record(R)` and
   `status.dictation` is not R (launch during the bounce).
9. `preparingModel`: the host is alive, `captureReady`, and `status.model`
   is `preparing`. A mic tap starts a dictation exactly as from `ready`: it
   records while the model prepares, and the transcript waits for it.
10. `ready`: the host is alive and `captureReady`, with any other model
   state. A model that is `notPrepared` (released after a memory warning)
   starts preparing when the tap is admitted ([Admission](#admission)), so
   the recording already shows it; until then Start's value tells VoiceOver
   "Model loads when you dictate" (`KeyboardMessages.spokenStatus`, with a live
   session). `failed` and `unavailable` are reported by the hint and, on a
   tap, by the request's error.
11. `hostUnavailable`: everything else. A mic tap bounces.

`KeyboardPresenter.isModelPreparing(status:now:)` is true when the status is
a `.value` of the current schema, the host is alive (as in 4) and
`status.model` is `preparing`. While recording, the keyboard then reads
"Model loading" to VoiceOver after the recording's time (the bar shows no
caption). A dead host's last status never shows preparation.

**Stale-writer guard.** Right before writing `finish` or `cancel`, the
keyboard re-reads `intent.json` and writes only if it still names the request
the keyboard is showing (`KeyboardPresenter.mayWrite`). `record` and
`stopNote` start a new request and are always written.

### Results (Shared/KeyboardResults.swift, TextInsertionFormatter.swift; pure, tested)

Delivery is **at most once**, and automatic insertion is bound to the field
the request belongs to. `KeyboardResultLedger` holds, per keyboard instance
and in memory only, the bindings (request → `documentIdentifier`), the
invalidated requests and the consumed requests.

- **Binding.** Only an intent this instance writes in the current field
  binds a request:
  - Writing `record(R)` binds R to the current field once the write has
    succeeded (`bindRecord`).
  - Writing `finish(R)` binds R to the current field, even if a focus change
    had invalidated an earlier binding (`bindFinish`).
  - Displaying a request never binds it, whatever the mode (recording,
    transcribing, waiting for the model or completed). There is no binding at
    completion.
  - A nil `documentIdentifier` never binds and never matches.

  So a host auto-finish at the maximum duration still lands in the field
  where recording started, if the keyboard stayed visible there. A request
  not bound to the current field when its result arrives is offered only as
  "Insert last dictation": one stopped on Sorello's own screen or by
  another keyboard instance, one whose binding hiding invalidated (a bounce,
  or an auto-finish after the keyboard hid), and every request a new keyboard
  instance (iOS creates one per app) neither started nor finished.
- **Invalidation.** A different `documentIdentifier` (seen on
  `viewWillAppear`, `textDidChange` or any pass) invalidates every binding to
  another field. Hiding the keyboard invalidates every binding. Only an
  explicit `finish` rebinds an invalidated request.
- **Auto-insert.** A result is inserted automatically only when its schema is
  current, R is not consumed, the result is fresh within `resultTTL`, and R is
  bound to the current field. At most one result is inserted per pass, oldest
  first, and none while a trackpad gesture runs or settles: results stay in
  the shared files until then.
- **Claim before insert.** The keyboard inserts a result only if its own
  removal of `result-R.json` returned `.removed`. R is then consumed whoever
  removed the file. A failed removal leaves everything as it was for a later
  pass. A crash between the removal and the insertion loses that one
  transcript; this is accepted.
- **Manual insert.** The newest fresh, unconsumed result that cannot be
  auto-inserted (no binding, or another field) is offered as "Insert last
  dictation", unless it would insert nothing. Tapping it claims the result and
  inserts it into the current field.
- **Ordering.** The host writes `result-R.json` before it publishes R as
  `completed`. The keyboard checks for results on appearance and whenever a
  result may have arrived, whether or not a session is live.
- **Reads** (`KeyboardResultInbox`, Shared/KeyboardResultInbox.swift; pure,
  tested). Reading sweeps expired staging files, purges expired results and
  `added-word.json`, and decodes every surviving result file in a single
  directory scan (`SharedDictationStore.readAndPurgeResults`). The keyboard
  reads only when a read is due, and otherwise decides from the results it
  read last, so status passes and 10 Hz `level.shm` reads never touch the
  result files. A read is due:
  - on the first pass after appearing (no notification is observed while
    hidden);
  - after a `.result` notification (deliveries coalesce, so a read lists every
    file);
  - when the status reports a completed request the last read did not list,
    once per request (by the ordering above, its result is on disk, so a
    missed `.result` only adds a poll's latency);
  - when the status names a host run other than the last read's (a new run
    deletes other runs' results at launch);
  - once a file the last read listed, and not yet consumed, can be purged: a
    decoded result past `resultTTL`, or `resultTTL` after the first read that
    found a file it could not decode. A file still there after the read that
    should have purged it (a failed removal) is purged again after
    `cleanupRetryInterval` (5 s);
  - every `retryInterval` (1 s) while the last read found an unreadable file;
  - when the clock is more than `clockSkewTolerance` before the last read.

  A read whose directory listing fails acknowledges nothing and keeps what was
  read before. It is retried every `retryInterval` until a listing succeeds,
  even if what triggered it no longer shows. Only a directory that does not
  exist (`stat` fails with `ENOENT`) counts as a successful listing of no
  results; any other failure, such as a parent that cannot be searched, is a
  failed listing.

  A result that is not inserted on the pass that read it (a trackpad gesture,
  one result per pass, or one offered as "Insert last dictation") stays in
  memory for later passes. A result leaves memory once it is no longer fresh
  within `resultTTL`, whether or not its file could be purged, and when its
  file is gone: its request was consumed, or tapping "Insert last dictation"
  found the file absent, so an older result can be offered instead. Hiding
  drops everything, so no transcript stays in memory while hidden.
- **Cleanup.** Either process deletes results that are not fresh within
  `resultTTL` (judged by `createdAt`, or by the file's modification date when
  the record cannot be read): the keyboard on every read with Full Access; the
  host at launch, on every heartbeat while live, and at session end.
- **Bounded bookkeeping.** `prune` retires a binding or invalidation after
  `maxDictationDuration + 120 s + resultTTL + 2 × clockSkewTolerance`, and a
  consumed request after `resultTTL + 2 × clockSkewTolerance + 10 s`, never
  for the current intent's request.
- **Formatting** (`TextInsertionFormatter.text(for:contextBefore:)`):
  - The transcript is trimmed of whitespace and line breaks.
  - With `pressEnter`, `"\n"` follows it; an empty transcript with
    `pressEnter` inserts just `"\n"`, and without it inserts `""` (the
    keyboard then shows a "no speech" notice).
  - One leading space is added when the context before the caret ends in a
    non-whitespace character, unless the transcript starts with closing
    punctuation (`.,;:!?)]}`) or the context ends with an opening bracket or
    quote (`( [ { “ ‘ «`). A straight quote (`"` or `'`) gets a space only
    when it closes a word: a character other than whitespace or an opener
    precedes it.
  - The context only chooses spacing and is never stored.

### Shared settings (Shared/SorelloSettings.swift)

The keyboard reads these, so they live in the App Group's `UserDefaults`
suite. Every boolean but `leftHanded` defaults to on.

| Setting | Values | Use |
| --- | --- | --- |
| `sessionMinutes` | 5, 15 or 60; default 5 | idle expiry |
| `spokenDelimitersEnabled` | Bool | post-processing |
| `spokenNumbersEnabled` | Bool | post-processing |
| `pressEnterEnabled` | Bool | post-processing |
| `hapticsEnabled` | Bool | dictation haptics and the trackpad-mode tap |
| `keyHapticsEnabled` | Bool | a light haptic on each key touch-down ("Typing haptics") |
| `cursorSensitivity`, `cursorAcceleration` | 0.25...4; default 1 | trackpad tuning (Diagnostics) |
| `cursorTouchRate`, `cursorEventStepScale` | 1...1000 and 0.5...2.5 | the keyboard's measured touch rate, for Diagnostics |
| `fieldLayoutOverrides` | at most 64 fingerprint keys → `messages` or `fullWidth` | [Field profiles](#field-profiles) |
| `softKeyEdgesEnabled` | Bool | [Soft key edges](#soft-key-edges) ("Soft key edges" on Home) |
| `autocorrectEnabled` | Bool | [Word autocorrect](#word-autocorrect) ("Autocorrect" on Home) |
| `leftHanded` | Bool; default off | the dictation controls mirrored to the bar's left ("Left-handed" on Home, [Top row](#top-row)) |
| `keyboardDictationEnabled` | Bool | [In-keyboard dictation](#in-keyboard-dictation-experiment) ("Dictate in the keyboard" in Diagnostics) |
| `useBuiltInMicrophone` | Bool | the app's copy of "Use iPhone microphone" ([Capture](#capture), Microphone choice), for [In-keyboard dictation](#in-keyboard-dictation-experiment) |

Out-of-range or malformed values read as the default and are not written. No
dictation history is stored; notes are the app's alone
([Notes](#notes-notescore)). The words autocorrect must never correct are a
file in the App Group, not a setting ("Never correct",
[Word autocorrect](#word-autocorrect)).

### DarwinNotifier (Shared/DarwinNotifier.swift)

A thin wrapper over `CFNotificationCenterGetDarwinNotifyCenter()`.
`post(_:)` posts a signal; `observe(_:handler:)` returns an `Observation` that
unregisters on `cancel()` or deallocation. Handlers run on the main queue, and
none runs after `cancel()` returns on main.

## Host core (HostCore/)

`HostSessionCore` (`@MainActor`) is the host side of the protocol: session
lifecycle, idle expiry, reconciliation, run recovery, the watchdog, capture
supervision, transcription, voice notes and status publishing. It is
Foundation-only and tested on the Mac. Platform hooks (`HostEnvironment`: the
clock, foreground state, protected-data availability, UIKit background tasks,
the text rules' formatting and the power state) and the notes' `NoteRecorder`
are injected. `HostSessionController` (App)
drives it ([Host app](#host-app-app)).

### Session

- **Start.** `userStartSession` (foreground and unlocked only), the
  admission of a request without a session, the session control
  (`controlToggleSession`, [Session control](#session-control-activity-hostcore))
  and a voice note's start ([Voice notes](#voice-notes)) start one. Capture
  starts only in the foreground and unlocked, or in the background start of
  the session control or the "Voice Note" control; otherwise the start waits (`pendingStart`)
  while a request is in progress, and with none in progress it ends as a
  failed start (`.audioSessionFailed`). The session is `starting` until
  capture is running, then `active`. `userStartSession` and every admission
  start preparing the model, in parallel with audio startup
  ([Admission](#admission), [Transcription](#transcription)).
- **Microphone permission.** Granted: capture starts. Denied: the session
  ends with `.microphonePermissionDenied`. Undetermined: the system prompt is
  shown, and capture starts if it is granted while the app is still in front
  and unlocked.
- **Idle expiry.** `idleSince` is the session start, the end of the last
  dictation or the stop of the last voice note, and is nil while a dictation
  is starting, recording or transcribing or a voice note prepares or records,
  so expiry never interrupts either. The session ends when
  `idleSince` is no longer fresh within `sessionMinutes` (fail closed: a
  backward clock jump expires it). `sessionExpiresAt` is published. Expiry is
  checked on every tick and before every reconciliation pass, so a request
  read after the deadline (as after a resume) never joins the expired
  session.
- **End.** Reasons: the user, idle expiry, an interruption, a media-services
  reset, an engine failure, or a failed start. A request in progress ends as
  follows:

  | Reason | Starting or recording | Transcribing |
  | --- | --- | --- |
  | user, idle expiry | cancelled `.sessionInactive` | continues |
  | interruption | failed `.interrupted` | continues |
  | engine failure, media-services reset | failed `.audioSessionFailed` | continues |
  | failed start | failed with the start's code | continues |

  The session-level `HostStatus.error` becomes `.interrupted`,
  `.audioSessionFailed` or the start's code for those reasons, and nil for the
  user and idle expiry. A finished recording still waiting for its tail is
  transcribed with what arrived, and a voice note is saved with what arrived
  ([Voice notes](#voice-notes), Ending). Capture stops, the sample buffer is
  emptied, and expired results are purged.
- **Status cadence.** The core writes `status.json` after every state or phase
  change, and while a session is live or a dictation is in progress it rewrites
  it every `heartbeatInterval` (1 s). High-frequency (10 Hz) recording levels
  go to `level.shm` instead of rewriting `status.json` or posting `.status`.
  When `session == .inactive` and no dictation or voice note is in progress,
  the foreground app does not rewrite `status.json` or poll every second; it
  purges expired results at launch, on foreground arrival, on live heartbeats,
  at session end, and at 1 Hz until `resultTTL` passes after the last written
  result (so every unclaimed result written before or after session end is
  purged within one tick of its own `resultTTL`), and claims `added-word.json`
  at launch, on foreground arrival, on live heartbeats, on `.addedWord`, and
  at session end. A failed status write is retried by the next heartbeat. Each
  successful status write posts `.status`.
- **Timer.** The controller adjusts its main loop timer dynamically
  (`HostSessionPolicy.tickSchedule`): stopped when the session is inactive and
  no dictation, voice note, pending session-control start
  (`controlForegroundWindow`, 30 s), held or kept added-word state, pending
  model release, recent result awaiting `resultTTL` purge, or Live Activity
  timer is active; 1 Hz (with 0.1 s tolerance) during an idle active session,
  a voice note recording or saving, a transcribing dictation, a pending
  session-control start, a held/kept added word (up to 90 s), a pending
  memory-warning model release, a recent result awaiting `resultTTL` (up to
  60 s), or a Live Activity `noteSaved` / stale refresh timer; and 10 Hz
  (`HostSessionPolicy.tickInterval`, 0.01 s tolerance) only while a session is
  starting, capture is recovering, a dictation is starting/recording/closing, a
  voice note is preparing or closing, or the Live Activity is holding
  `minimumWaitDisplay`. Watchdog, idle expiry, polling and status cadence are
  evaluated on the tick. On the 10 Hz fast tick, half a tick (0.05 s) of slack
  absorbs jitter; on the 1 Hz slow tick, any elapsed time past 0.05 s publishes
  on the tick (`HostSessionPolicy.tickSlack`), and stepping down from a fast
  tick to a slow tick (`HostSessionCore.tickScheduleChanged`) flushes a
  heartbeat whenever waiting a full slow interval would exceed
  `heartbeatInterval`, so neither timer jitter, a between-ticks status write,
  nor a fast-to-slow timer transition (such as a Live Activity wait hold
  ending) stretches a 1 s heartbeat, and a backward clock jump makes it due at
  once.

### Device lock

- **At lock** (`protectedDataWillBecomeUnavailable`): the core latches a
  locked state. A dictation that is starting, recording or transcribing is
  cancelled with `.deviceLocked`, because intents and results are class A and
  could not be read or written. The session, the audio session and the engine
  keep running; buffers are dropped in the tap as between dictations, and
  `status.error` stays nil. A voice note goes on recording and writing
  ([Voice notes](#voice-notes)).
- **While locked, no dictation.** No intent is admitted and no session,
  pending start, dictation or voice note starts, even if the intent file is still
  readable (iOS posts the notification before files become inaccessible). A
  record intent read while locked is refused with `.deviceLocked` and is never
  admitted later. An intent the host could not read while locked gets only the
  normal freshness check after unlock.
- **Locked at launch.** The controller checks `isProtectedDataAvailable` at
  launch, so an app launched while locked starts latched.
- **Unlatching.** The latch clears on `protectedDataDidBecomeAvailable`, and
  on the `willEnterForeground` and `didBecomeActive` events themselves when
  protected data is available then, before anything reconciles (a suspended
  app can miss the unlock notification). It is never cleared by polling.
- **A late intent proves the unlock.** A record intent issued more than
  `lockWriteWindow` (20 s) after the latch was set clears the latch and is
  admitted normally: no keyboard runs on the lock screen, and the class A
  intent cannot be written once that window has passed.
- **Idle expiry still applies** while locked, counted as usual.
- **Capture recovery while locked** rebuilds the engine inside the running
  audio session (`restart()`) and never reactivates the audio session.
- **Status heartbeat** continues while locked: `status.json` is class C.
- The orange microphone indicator stays on, the lock screen included, until
  the session ends. The battery cost of an open microphone at the lock screen
  is accepted.

### Admission

The core reconciles:

- on every `.intent` notification;
- while a session is not inactive, on the active tick (every 0.5 s on the 10 Hz
  fast tick, every 1 s on the 1 Hz slow tick);
- at launch, on a URL open, and when the app arrives in the foreground or
  becomes active.

"Foreground" means the application state is not `.background`, so
`.inactive` counts. A URL open is only a hint: before the app actually arrives
in the foreground it does nothing, and the arrival reconciles with freshness
judged at that moment. A process that has never been in the foreground (a
prewarmed launch) skips reconciliation while no session is starting or
active; a session the control started in the background reconciles as usual,
so the keyboard dictates into it without a bounce.

Applying the reconciler's actions:

- `start(R)`: while a voice note prepares or records, R is refused as
  `reject(R, .noteRecording)` is, and nothing else happens. Otherwise a
  stopped voice note still waiting for its tail first saves what arrived
  ([Voice notes](#voice-notes)), the request in progress, if any, is
  cancelled with `.superseded` and its outcome discarded, and R is admitted
  as `starting`, and
  the model starts preparing unless it is ready, already preparing, or a
  failed preparation is backing off ([Transcription](#transcription)); with
  no session, one starts. R fails at once, and no session starts for it,
  with `.modelUnavailable` when the build has no model bundle, and with
  `.modelFailed` while a failed preparation backs off
  (`HostSessionPolicy.admissionFailure`). An active session goes on.
- `finish(R)`: [Recording](#recording).
- `cancel(R)`: R ends cancelled, or failed `.notRecording` when the intent's
  action was `finish`.
- `reject(R, code)`: R becomes known. It is published as failed in the single
  `dictation` slot only when nothing is in progress, so a rejection never
  hides a request that is starting, recording or transcribing; the keyboard
  then falls back to `ready`.
- `stopNote(R)`: R becomes known, and the voice note in progress stops
  (`stopNote`, [Voice notes](#voice-notes)) if it started at or before the
  intent's `issuedAt`, so a stop never reaches a later note. A dictation is
  untouched.
- **Known requests.** Every admitted or rejected request joins
  `knownRequestIDs`, which keeps the 32 most recent (`RecentRequestIDs`).
- **Run recovery.** At launch the core reads the previous `status.json`. Its
  dictation becomes known whatever its phase. If that dictation is not
  terminal and belongs to another `hostRunID`, it is published as failed with
  `.interrupted` before anything is reconciled. The core also deletes every
  result whose `hostRunID` is not its own or cannot be read, and every
  staging file but the keyboard's `.staging-kd-` ones (Staging sweeps).
- **Generation fences.** Every asynchronous completion (startup, first
  buffer, transcription, background-task expiry) carries a `DictationTicket`,
  a session generation, an engine generation or a voice note's generation, and
  is dropped unless it is still current.

### Recording

- `DictationSampleBuffer` collects 16 kHz mono `Float32` samples for the one
  request that is recording. One lock owns all sample mutation. Appends while
  no request is recording are dropped on the spot. It enforces the
  `maxDictationDuration` cap by sample count and computes the level. A voice
  note's recording keeps no samples and has no cap: the buffer feeds its
  stream every sample, counts them and computes the level, and hands back only
  the stream ([Voice notes](#voice-notes)).
- `CapturePipeline` (the capture thread's side, shared by the microphone and
  the synthetic input) records each buffer's arrival time, drops buffers
  unconverted while idle, and trims frames captured before the recording's
  begin or after its end boundary, by the buffer's host time, before
  converting. Each recording gets a new converter, made on the capture
  thread for its first buffer and released at its begin, finish or cancel,
  so no audio-derived state crosses a dictation boundary. While idle, the
  tap callback takes no lock: whether a request records, and the arrival
  time, are atomics. No converter is made or released under the
  pipeline's lock.
- The first buffer moves the request from `starting` to `recording`.
- **Finish.** The recording stops at the current capture time and is
  published as `transcribing`. The samples are drained when the capture
  reports the tail (frames captured before the finish, still in flight)
  complete, after `tailTimeout` (1 s), at once if the cap was reached or the
  engine is not running.
- **Watchdog** (`HostWatchdog`, checked every tick while a dictation is
  starting or recording; a voice note has none):
  - starting with no audio within `startupTimeout`: failed `.startupTimeout`;
  - in the background with neither a keyboard presence nor the app's last
    foreground moment fresh within `keyboardPresenceTimeout`: cancelled
    `.keyboardDismissed`. Counting the last foreground moment means a long
    bounce is not cancelled before the keyboard rewrites its presence after
    the swipe back. To avoid redundant disk reads at 10 Hz, `presence.json` is
    read only while in the background at most once per
    `keyboardPresenceInterval` (1 s), with a fresh re-read immediately before
    cancelling `.keyboardDismissed`.
- **Maximum duration.** A recording is finished when the buffer reaches the
  cap or when `maxDictationDuration` has passed since it started (fail
  closed on a backward clock jump).
- **Starvation.** A recording whose sample count has not grown for 2 s
  (`captureStarvationTimeout`), or whose buffers keep failing to convert (5
  in a row), fails with `.audioSessionFailed` and counts as a capture failure.
- The bounce screen's Stop finishes a recording and cancels a request that is
  still starting.

### Capture

`HostCapture` is the session's input: `MicrophoneCapture` in the app, a
synthetic source in self-test builds, a fake in tests.

- `start()` configures and activates the audio session and starts the
  engine; it is foreground-only, except in the background start of the
  session control or the "Voice Note" control, and is what starts a session.
- `restart()` rebuilds the engine inside the audio session that is already
  active, without activating anything, so it is allowed in the background and
  while locked. It fails when that audio session is gone.
- **Off the main thread.** `start()`, `restart()` and `reconfigure()` return
  at once and report on main whether the engine runs; `stop()` returns at
  once. The microphone does the audio session and engine work, which can
  block for hundreds of milliseconds, on one serial audio queue, so requests
  run in the order made and a stop waits for any start before it. A report
  for a request that a stop or a later request replaced says it failed and
  changes nothing. The core waits for one request at a time: the session
  stays `starting` until its start reports, supervision does not recover
  while a request is out, and a report that arrives after the session ended
  is ignored. The session and "Voice Note" controls return only once the
  start they made has reported, so their intent ends with the session
  running, or ended.
- **Supervision.** A stopped engine, no input for
  `captureStarvationTimeout`, a reported engine failure or configuration
  change, or a recording's conversion failure, waits out
  `captureStallGrace` (0.5 s), so an interruption arriving meanwhile wins and
  is reported as `.interrupted`. Then the engine is recovered: in the
  foreground and unlocked by a full stop and `start()`, otherwise by
  `restart()`. After `maxRecoveriesWithoutInput` (2) recoveries in a row that
  produce no input, or when a recovery fails, the session ends as an engine
  failure. Failure reports carry the engine generation, and one for a
  replaced engine is ignored. A voice note's conversion failures only start
  this supervision; its recording outlives the engine.
- **Interruption** (for example a call) ends the session.
- **Media services reset ends the session.** Every audio object is invalid,
  so nothing is restarted; capturing again needs a new foreground start. A
  recording fails with `.audioSessionFailed`; a finished recording is still
  transcribed.
- **Microphone choice** (`MicrophoneRoute`, pure, tested). "Use iPhone
  microphone" is on by default and stored in the app's own `UserDefaults`.
  The app copies it to the shared setting `useBuiltInMicrophone` as it
  starts and at every change, for the keyboard's own capture
  ([In-keyboard dictation](#in-keyboard-dictation-experiment), Capture);
  its own capture reads only its own copy.
  - The session is `.playAndRecord` in mode `.default`. On: options
    `[.mixWithOthers, .defaultToSpeaker, .allowBluetoothA2DP]`, with no
    hands-free profile, and the built-in microphone is the preferred input
    (re-requested on every route change, which also overrides a wired or USB
    headset microphone). Off: `[.mixWithOthers, .defaultToSpeaker,
    .allowBluetoothHFP, .bluetoothHighQualityRecording]`, with the system
    choosing the input. Headphones that support high-quality recording (some
    AirPods) then record full-bandwidth audio instead of the hands-free
    profile's call audio; others fall back to the hands-free profile. The
    option works only in mode `.default`. If iOS refuses the category with
    it, the category is set once more without it, so the option alone never
    stops dictation.
  - A change applies at the next session start, at once when made in the
    foreground during a session (new category, input and engine, without
    deactivating the audio session), or when the app next arrives in the
    foreground. It is never applied in the background.
  - When the built-in microphone cannot be selected, dictation continues with
    the other input and Home shows a content-free note. Home shows the input
    kind in use (iPhone microphone, Bluetooth, headset, USB, other).
  - With Bluetooth headphones connected (a Bluetooth output in the route),
    the bounce's Listening screen says which microphone records
    (`HeadphonesNotice`, pure, tested): "Recording from your iPhone, not your
    headphones" on the built-in microphone, and "Recording through your
    headphones" on a Bluetooth input (the choice off, or not honored). It
    follows the route in use, not the choice, and says nothing without
    Bluetooth headphones or for a wired headset or USB microphone.

### Transcription

- **No compute-policy picker.** The live app always loads the model with
  `.cpuAndNeuralEngine` (`ComputePolicy.units`). There is no CPU fallback and
  no retry on another runtime: the CPU runtime peaks at about 3.2 GB and
  would be terminated in the background. CPU-only runs exist only in the
  self-test (`SORELLO_SELFTEST_COMPUTE=cpuOnly`).
- A model or transcription failure in the background on iOS 27 or later fails
  the request and records the content-free hint
  `backgroundNeuralEngineNeedsEntitlement`, which the model status row on
  Home shows until the next successful dictation.
- `TranscriptionEngine` owns preparation, readiness and transcription. At
  most one runtime is alive: it is released only while nothing prepares,
  transcribes, runs a "Find strength" check or drains a stream, and a new one
  is created only after that.
- **The runtime** is the shared `SpeechEngine` over the model the app carries
  in `Model/` (the build the pin lists for iOS, which the build checked),
  loaded where it lies: no store, no copy and no download
  ([../ARCHITECTURE.md](../ARCHITECTURE.md), section 13). Each time it loads,
  the engine checks the manifest, that every path it lists is in `Model/`
  and names a regular file, and the native files' tensors, but does not
  hash the files: the app's bundle is code-signed and read-only, and the
  build checked their SHA-256 before signing it
  (`SpeechEngine(carriedModel:)`, [../ARCHITECTURE.md](../ARCHITECTURE.md),
  section 13). A directory outside the app's bundle would be hashed in
  full. The self-test makes its engine the same way, so its preparation
  time is the app's. The app can transcribe
  only when it carries the model and runs on arm64; otherwise the model is
  unavailable. The engine's failures become the app's own: a cancellation is
  a `CancellationError`, a failed preparation `.modelFailed`, and any other
  failure `.transcriptionFailed`. A stream counts as drained, and a batch
  transcription that ends early returns, only once the engine's model work
  for it has ended (`SpeechEngine.waitUntilModelWorkEnds`), so a runtime is
  never released or replaced under that work. The engine records no
  diagnostics on iOS.
- **Preparation backoff** (`ModelPreparationBackoff`, pure, tested). After
  the n-th failed preparation in a row, the next automatic attempt (an
  admission, the user's session start, or a transcription waiting for
  readiness) is allowed only `delay(afterFailures: n)` after that failure:
  5 s, doubling, at most 60 s. A backward clock jump allows it at once; a success resets it. Until
  then the model stays `failed` and a transcription waiting for readiness
  fails at once with `.modelFailed`, without preparing. The user's Prepare,
  Retry and "Try again" in the app, and "Find strength" (which prepares as
  its recording starts), start preparing at once
  (`TranscriptionEngine.retryPreparation`).
- **Transcription while recording.** When the model is ready as a request is
  admitted, the sample buffer feeds a streaming session exactly the samples it
  collects, so each complete chunk is encoded and decoded during the recording
  and only the last partial chunk remains at the end. The result equals the
  batch transcription of the same samples. If the stream fails (other than by
  cancellation), the drained samples are transcribed in one batch.
  Cancellation, supersession, lock, session end and background-time expiry
  cancel the stream. A dictation's stream is opened with
  `retainForCorrection`, so the engine keeps what it needs to decode it again
  for a correction ([Custom dictionary](#custom-dictionary), Words from
  corrections); a dictation transcribed in one batch keeps nothing.
- **A voice note's stream** (`beginStream(.note)`, only from a ready model) is
  opened with progress and with bounded leading silence
  ([../ARCHITECTURE.md](../ARCHITECTURE.md), section 5), so a note that begins
  with a long silence holds at most 16 s of it. It keeps the dictionary
  snapshot of its start to the end, whatever is edited meanwhile, because it
  has no recording to fall back to; its `progress` feed is the engine's, in
  the app's terms. Its owner, not `transcribe`, finishes it
  ([Voice notes](#voice-notes)), so it is not a dictation's measurement.
- Waiting for readiness is cancellation-aware, and a cancelled request never
  starts model work.
- Each transcription runs inside a UIKit background task; expiry fails the
  request with `.backgroundTimeExpired`.
- After transcription, the core formats the text with the shared
  `DictationRules.process(text, options:, promptStyle: false)`, with no
  macros, no prompt tag and no context (`TextRuleOptions(pressEnterCommand:,
  spokenNumbers:, spokenDelimiters:, promptTag: "")`), writes `result-R.json`,
  posts `.result`, then publishes `completed`. A failed result write fails the
  request with `.transcriptionFailed`.
- **Memory.** On a memory warning the model runtime is released as soon as
  nothing uses it (no dictation and no voice note); a warning during
  preparation or transcription is remembered until then. Nothing prepares
  the model again while idle: the
  next admission or session start does.

### Voice notes

A voice note is a second destination for the session's capture and
transcription: its words go into a note ([Notes](#notes-notescore)), never into
a `DictationStatus` or a `result-R.json`. `HostSessionCore` holds at most one
note. It *prepares*, then *records*, then *saves*, and then has ended, with a
content-free `NoteEndReason`. A note *in progress* prepares or records: it holds
the microphone.

- **Starting.** Each start takes a `NoteRunTarget` (a new note, or a place in
  an existing one) and returns a `NoteStartOutcome`. It begins the run first
  (`NoteRecorder.beginRun`), so nothing starts for a note that cannot be
  written: without a vault it needs the app (`needsApp(.noVault)`); a note that
  is gone fails `noteGone`, and any other storage failure `storageFailed`. Then
  the model starts preparing, and a missing model or a failed one still backing
  off fails the note at once (`modelUnavailable`, `modelFailed`), as admission
  fails a request. A start while a note prepares, records or saves changes
  nothing (`busy`). A dictation waiting for its tail is transcribed with what
  arrived, one starting or recording is cancelled `.superseded`, and one
  transcribing goes on. A start whose session fails during the call returns
  `failed` with the note's reason.
  - `userStartNote`, the app's own Record: the app in front and the lock latch
    clear, else `needsApp(.foreground)` or `needsApp(.locked)`. With no
    session, one starts as `userStartSession` starts one, permission prompt
    included.
  - `activityStartNote`, the Live Activity's button, whose intent iOS runs after
    authenticating the user: the latch is lifted as the session control lifts
    it ([Session control](#session-control-activity-hostcore), Toggle), and is
    otherwise `needsApp(.locked)`. In front it starts as `userStartNote`. In the
    background it needs an active session (`needsApp(.foreground)`), since it
    may not start capture.
  - `controlToggleNote`, the "Voice Note" control: a note in progress stops
    (`stopped`). Otherwise it starts as `controlToggleSession` starts a
    session: the same latch rule; in front as `userStartNote`; with a session
    starting or active the note joins it (`started`); in the background without
    microphone permission it needs the app (`needsApp(.microphone)`); otherwise
    capture starts in the background (`startedInBackground`), and a capture
    start that fails ends the session and the note (`needsApp(.foreground)`).
    That press answers for its own start, as the session control's does: when
    the user's End or a later start ended or replaced its session before the
    capture reported, it returns `stopped`; when a stop (a later press, the
    keyboard's) stopped its note, the session it started goes on and it
    returns `startedInBackground`, so the session still gets its activity; a
    note that ended on its own meanwhile returns `failed` with why.
    After `startedInBackground` the caller shows the session's Live Activity,
    or calls `noteNeedsForeground`, which ends the session as the user's End,
    and the note with it (`needsApp(.liveActivity)`). A start that needs the
    app is not remembered for the app's arrival, as the session control's is:
    the user records from the app.
  - `stopNote` stops the note in progress and needs nothing: not the app, not
    an unlock. So does a `stopNote` intent from the keyboard
    ([Admission](#admission)).
- **Preparing.** The note prepares until the session is active and the model
  ready, checked whenever either changes and on every tick; no audio is kept.
  A model that is not prepared is asked to prepare. One that is `failed` (its
  backoff included) or `unavailable` ends the note (`modelFailed`,
  `modelUnavailable`). A session start that has to wait for the foreground
  (`pendingStart`, [Session](#session)) does not wait for a note, which has
  no startup timeout and would prepare out of sight: it ends as a failed
  start, and the note with it (`captureFailed`).
- **Recording.** The capture feeds a stream opened with progress and bounded
  leading silence ([Transcription](#transcription)), through the sample buffer
  in a mode that keeps no samples and has no cap ([Recording](#recording)), so
  memory is bounded by the chunk in progress and `maxDictationDuration` does
  not apply. Each report's settled text goes to the run's `NoteRunWriter` the
  moment it arrives and is dropped once written; its provisional tail goes to
  `onNoteProvisional` when the app has set it (the note screen) and is
  otherwise dropped. The core keeps no note text. `onNoteChange` hears, after
  the status write, that a note started, that a piece was written into it, and
  that it ended, with the note's ID and never its text.
- **Stopping and saving.** A stop ends a preparing note at once. A recording
  note stops at the current capture time and drains its tail as a finished
  dictation does ([Recording](#recording), Finish); then it *saves*: the stream
  finishes inside a UIKit background task, its last report is written, and the
  run ends. The note ends once the stream has finished and its feed has ended.
  The microphone is free from the stop: the idle countdown starts then, and a
  keyboard request is admitted, which first drains a tail still due.
- **Ending.** What was written stays, whatever ends the note.

  | What happens | The note | Reason |
  | --- | --- | --- |
  | `stopNote`, the control, the keyboard's stop | saves | `stopped` |
  | the cap | saves | `reachedLimit` |
  | the session ends: the user's End | saves what arrived | `sessionEnded` |
  | an interruption | saves what arrived | `interrupted` |
  | an engine failure, a media-services reset, a failed start, input that never converts | saves what arrived | `captureFailed` |
  | a session start refused for microphone permission | ends | `microphonePermissionDenied` |
  | a preparation that fails | ends | `modelFailed`, `modelUnavailable` |
  | the stream fails (its feed ends while it is fed, or its finish throws) | ends | `transcriptionFailed` |
  | a piece cannot be written | ends; its stream is cancelled | `storageFailed` |
  | the save's background time expires | ends; its stream is cancelled | `backgroundTimeExpired` |

  A note preparing when its session ends has nothing to save and ends with the
  session's reason.
- **What does not end a note.** The device lock: the note goes on recording
  and writing, as segments can be written while the iPhone is locked
  ([Storage](#storage-notestorage)); dictation's lock rules are unchanged
  ([Device lock](#device-lock)). A capture recovery or a live reconfiguration,
  as when the audio route changes in a car: the buffer's recording outlives the
  engine, so the same run and stream go on once input flows again; a note's
  conversion failures ask for a recovery ([Capture](#capture), Supervision),
  and a recovery that fails ends the session. Input that keeps failing to
  convert, with no sample converted between two reports, stops the note
  (`captureFailed`, saving what arrived) at the report after
  `maxRecoveriesWithoutInput` such recoveries. Idle expiry, which
  waits while a note is in progress ([Session](#session)). The keyboard's
  presence and the startup timeout, which watch only dictations
  ([Recording](#recording), Watchdog).
- **Cap** (`VoiceNotePolicy`; pure, tested). The power state comes from
  `HostEnvironment.powerState` (UIKit's battery monitoring), read at the start
  and on every tick; an unknown state counts as battery, and a change from
  connected to anything else is an unplug. On battery the note stops
  `batteryDuration` (60 minutes) after its start or after the last unplug,
  whichever is later. The session's Live Activity bounds every note, on
  battery or not, so nothing records without a visible state: ActivityKit ends
  an activity eight hours after it starts ("A Live Activity can be active for
  up to eight hours", Apple's ActivityKit documentation, "Displaying live data
  with Live Activities"), so the note stops `activityMargin` (5 minutes)
  before that, `activityBound` after the activity started
  (`sessionActivityStartedAt`, which the controller sets from the driver), or
  after the note's start when no activity shows. The margin leaves the
  activity there to show the note was saved and to carry the cap's alert
  ([Live Activity](#live-activity-activity-activitycore), Alert). A clock
  that jumps back past `clockSkewTolerance` stops it (fail closed).
- **Status.** While a note prepares, records or saves, `status.json` carries
  `voiceNote` ([Types](#types-normative-shareddictationprotocolswift)): the
  phase, the note's start, `endsAt` on battery while it prepares or records (when
  the cap stops it; nil with power connected, where nothing counts down), and
  whether power is connected. A note is published on every change and with the
  heartbeat; `level` stays a dictation's.
- **Diagnostics.** `lastNote` holds content-free measurements of the current
  or last note, in memory only: the reports transcribed, how many arrived while
  iOS reported protected data unavailable (the iPhone locked: in the lock's
  first seconds, while it still reads available, a report does not count) and
  how many with the app in the background, how the note ended, and the
  background hint of [Transcription](#transcription) when a stream or a
  preparation failed in the background. They answer whether the Neural Engine
  goes on transcribing on a locked iPhone.
- **Formatting** (`NoteRunText`, HostCore; pure, tested). The app gives
  `NoteVault` `NoteRunText.formatter(settings:)` as its `NoteRunFormatter`: a
  run's pieces joined by single spaces, the shared text rules applied to them
  as a whole, as to a dictation (spoken numbers and spoken delimiters per the
  settings when it runs; never "press enter"; no macros, no prompt tag), and
  the result fitted to the note's text before and after the run's place with
  the shared rule that fits a dictation to the text around the cursor. Being
  one function, the text shown while a run records is the text merged.
- **Fences.** Every asynchronous completion of a note (a report, the feed's
  end, the stream's finish, the background task's expiry) carries the note's
  generation and is dropped unless that note is still the current one.

### URL route (HostCore/HostURLRoute.swift; pure, tested)

The host accepts exactly `<scheme>://dictate`: no user, password, port, path
or fragment; any query is ignored. When the build sets a universal link, it
also accepts that link: https, the host in any case, exactly its path (a
trailing slash, a changed case or an escape is another path), no user,
password, port or fragment, and any query ignored. The scheme stays accepted.
SwiftUI delivers universal links to `.onOpenURL` as URLs, so both reach
`HostSessionController.open`. Opening either brings the app forward and runs
one reconciliation pass. **It never starts a session or the microphone by
itself.** Only a fresh `record` intent admitted in the foreground, or the
user's own "Start session" tap, does.

### Custom dictionary

The shared custom dictionary (`DictionaryKit`: a fixed bonus per entry with a
strength) decodes iPhone dictations as it decodes the Mac's. Entries are
added by hand, or from a correction: the keyboard notices that the user fixed a
word it dictated and offers to add it
([Dictation corrections](#dictation-corrections)), and the app measures the
word's strength from that dictation's audio before it saves it.

- **Storage.** The host app's own `UserDefaults.standard`, never the App
  Group, under the keys and in the payloads the earlier build of this app
  wrote (`custom_dictionary`, `custom_dictionary_ignore`, `DictionaryStorage`
  JSON version 1: `{"entries":[{"strength":…,"text":…}],"version":1}` and
  `{"ignore":[…],"version":1}`, sorted keys). The dictionary's value and its
  editor are `DictionaryKit`'s (`CustomDictionary`, `DictionaryEditor`), which
  validate every entry and refuse what could not have been saved. Only this
  storage is the app's own (`HostCore/DictionaryStorage.swift`, ported from
  the earlier build), because the Mac app keeps its dictionary in a file of
  another shape. The iOS UI shows no ignore list but keeps what is stored.
  Entries on iPhone have no sounds-like spellings (DESIGN §3.7): the payload
  has no place for them and the iOS UI offers none.
- **`DictionaryLibrary`** (HostCore, `@MainActor`, tested) owns loading,
  edits and persistence. Every edit is validated, persisted, then published,
  and raises `revision`. Without a vocabulary nothing can be edited. Saved
  data that fails validation makes the dictionary empty for decoding and
  refuses edits; it is never overwritten, and only an explicit reset removes
  it.
  - **Loading.** The model's vocabulary and the saved dictionary load once,
    on a background thread started by `init`, so a launch (one in the
    background for a control included) never waits for them on the main
    thread. Every member reads the loaded dictionary: one used before the
    load has finished waits for it, so nothing is decided against a
    dictionary that is not there yet and no entry or edit is lost. `load()`
    waits without blocking the main actor; `AddedWordInbox` awaits it before
    it decides a word. The Dictionary screen shows a progress indicator until
    the load is published to it.
- **Strength arrows.** ▲ and ▼ step through `DictionaryValidation.presets`
  (×0.5 to ×8) and save at once. From a value between presets they move to
  the next preset in that direction; at either end the arrow is disabled.
- **Decoding.** Each transcription decodes with one immutable
  `DictionarySnapshot` taken when its decoding starts (a streaming session:
  at admission). An edit made after that applies from the next dictation; a
  stream whose snapshot is outdated at the end falls back to the batch path.
  An empty dictionary takes the unbiased path. Until the app hands the
  transcriber its first snapshot, a transcription that starts waits for the
  library's load and decodes with the dictionary as loaded
  (`DictionaryLibrary.Loading.snapshot()`, at the first revision), never
  with none (`DictionarySnapshotBox`, HostCore, tested). It waits without
  holding the box, so a snapshot set meanwhile is neither delayed nor
  overwritten.
- **Find strength.** The app records one sentence of at most 15 s, in the
  foreground only and in memory only, with its own `MicrophoneCapture` and
  `DictationSampleBuffer` (`VoiceSampleRecorder`, HostCore, tested with a fake
  capture). Done waits for the audio captured before it until the capture
  reports that recording's tail complete or `tailTimeout` (0.5 s) passes.
  Nothing left from an earlier recording (its timeout, its capture's reports,
  an engine restart it asked for) ends a later recording's wait or interrupts
  it. A running dictation session is ended first and started again when the
  sheet closes, if the app is still in front; it is not offered while a
  dictation is in progress. `SpeechEngine.probeStrength`
  transcribes the samples with the dictionary minus the word, then re-decodes
  the same encoder output with the word at each of `VerifyDecision.strengths`
  (×1 to ×8). `StrengthProbe` (pure, `DictionaryKit`) decides "already
  recognized", "recognized at ×n" (the decode contains the word, and every
  difference from the unboosted transcript is a block whose new side is
  exactly the word and whose old side has at most two words more), or "not
  recognized". The samples and the encoder output are released when the check
  finishes (`probeStrength` returns); the sheet keeps only the result (the
  outcome and the unboosted and boosted texts) until it closes. Leaving the
  foreground discards a recording in progress, and closing the sheet cancels
  any work still running. Nothing changes until the user taps "Use ×n". A
  check that has started may finish in the background. It runs through
  `TranscriptionEngine.withReadyRuntime` and is not reported as a dictation.
- **Words from corrections** (`AddedWordInbox`, HostCore, tested). A word the
  user taps "Add to dictionary" for reaches the app as `added-word.json`
  ([Files](#files)).
  - **What is kept for it.** The engine keeps the newest streamed dictation's
    encoder output, its dictionary snapshot and its unprocessed text, in
    memory only ([../docs/dictionary/DESIGN.md](../docs/dictionary/DESIGN.md),
    §3.4: at most 16 MiB, at most 90 s, the newest recording only). The host
    keeps, beside it, that dictation's request id, the engine's correction id
    and the text it wrote to `result-R.json`, for at most 90 s on the
    monotonic clock (`AddedWordInbox.keptLifetime`), as long as the engine
    keeps the audio. All of it goes when the engine lets it go. The host releases everything kept
    (`SpeechEngine.discardCorrection`) when a new recording starts, the
    session ends, the device locks, the dictionary is edited (a word saved
    from a correction included) or the runtime is released. Deciding a word
    releases only its own dictation's
    (`SpeechEngine.releaseCorrection(correctionID)`), never a newer one's.
  - **Claim.** The host takes `added-word.json` on `.addedWord`, on every
    heartbeat while a session or dictation is live (or a claimed copy is held
    waiting for unlock), at launch and when it comes to the foreground.
    Taking it is one step: rename the file to a private staging name (only
    one rename of a name succeeds), then read and judge that private copy,
    so what is decided, purged or kept is always the version that was
    claimed, never one the keyboard wrote over it meanwhile. A copy that is
    not fresh within `addedWordTTL`, of another schema, or malformed (a word
    that is empty, or a range that is not 0 ≤ start < end) is deleted and
    ignored. How many of the dictation's words the range holds (one to three
    that are not punctuation alone, DESIGN §1.5.2) is checked against the
    kept text in 3 only, since indices count punctuation-only pieces too. A copy that cannot be read yet (the device
    is locked) stays under its private name and is read again at the next
    take, until `addedWordTTL` after its modification date, when it is
    deleted unread. A copy that was read is deleted before the word is
    decided, so a word is acted on at most once. One word is decided at a
    time; a word taken while another is decided waits for it.
  - **Decision.** In this order, with the outcome published as
    `HostStatus.addedWord`:
    1. The dictionary cannot be edited (no vocabulary, saved data that failed
       validation), is full, or the word fails validation with the
       vocabulary: `notAdded`.
    2. Its key is already in the dictionary: `alreadyInDictionary`. Nothing
       changes.
    3. The request id is the dictation whose audio and text are kept, and the
       range lies within that text's words and holds one to three of them:
       the edited text is rebuilt from
       the text the host wrote, with the words in the range replaced by the
       word, and the engine checks it as the Mac checks a correction
       (`SpeechEngine.verifyCorrection`; DESIGN §1.5, §1.6 and §4.2), with
       the dictionary of the dictation's snapshot and no ignore list (the
       user asked for this word). Verified: saved at the strength the check
       found (×1 for a casing fix), `added`. Every strength tried and none
       recognized the word: not saved, `notHeard`.
    4. Otherwise (the audio and text are gone or belong to another dictation,
       the range does not fit the kept text, or the check could not run or
       finish: no candidate could be attempted, its budget ran out, or a new
       recording, the session's end, a lock or a dictionary edit stopped it):
       saved at ×1 (`DictionaryValidation.defaultStrength`), `added`.

    The save is decided again against the library as it is at that moment,
    on the main actor in the same turn as the save, because the check in 3
    takes time: if the dictionary can no longer be edited or is full, the
    outcome is `notAdded`; if the key is there now (the user added it
    meanwhile), `alreadyInDictionary`, and the entry the user made is never
    changed. Saving goes through `DictionaryLibrary` as any edit does. The
    outcome stays in the status until `addedWordTTL` after it was decided.
- **Privacy.** Entries are user content: never logged, never in a bug report
  and never in the App Group; a word on its way in waits in
  `added-word.json` for at most `addedWordTTL` (invariants 7 and 9). Test
  recordings follow invariant 1, and the transcripts shown in the sheet are
  never stored.

### Bug report (HostCore/BugReportEmail.swift)

"Report a bug" builds a `mailto:` draft to `support@audeolabs.com` that
the user reviews in their email app. It contains only the app version and
build, the iOS version and the generic device type, with no logs, audio,
transcripts or other user data.

`SupportContact` (`HostCore/AppScreens.swift`) holds the two addresses the
app shows: `email`, `support@audeolabs.com`, the bug report's recipient, and
`privacyPolicy`, `https://audeolabs.github.io/sorello/privacy.html`, which
Home's privacy policy link opens. Both pages are published from this
repository's `gh-pages` branch, not from `main`; the support page is
`https://audeolabs.github.io/sorello/`.

## Notes (NotesCore/)

Notes are transcripts the app keeps: the one history on the iPhone. The text
of a note is sealed to a vault's public key, so a note being recorded goes on
being written while the vault and the iPhone are locked, and is read only
with the vault's secret, which only the user's authentication releases. Audio is never part of a note.

`NotesCore/` holds the vault, sealing, storage, merging a recording run into a
note, the library and search. It imports only Foundation and CryptoKit, so it
compiles for the macOS test runner, and it is compiled into the app and the
host tests only: the keyboard and the Live Activity hold nothing of it
([Build and targets](#build-and-targets-iosmakefile)). Its one port,
`NoteKeyStore`, is the Keychain in the app and a fake in the tests. Every type
in it is named `Note…`, which the binary checks rely on. The host records a
note through these interfaces ([Voice notes](#voice-notes)); the app's Notes
screens read, search and edit notes through them ([Host app](#host-app-app),
Notes).

### Vault (NoteVault)

- **Secret and keys.** The vault secret is 32 random bytes. HKDF-SHA256
  derives an X25519 key pair from it (`NoteVaultKeys`). The public key is
  stored in the clear in the notes directory. At every unlock the stored
  public key is checked against the secret's and rewritten if it differs or
  is missing.
- **Key store.** `NoteKeyStore` holds the secret, says whether one exists
  without authenticating, and says whether the iPhone has a passcode.
  `KeychainNoteKeyStore` (App/) keeps it in one generic-password Keychain
  item ([Identifiers](#identifiers)), accessible
  `WhenPasscodeSetThisDeviceOnly` behind a `SecAccessControl` with
  `.userPresence`: this iPhone only, in no backup and no iCloud Keychain,
  removed by iOS if the passcode is turned off, and released only after Face
  ID, Touch ID or the passcode. Reading it is the authentication. The
  simulator has no passcode and enforces no protection, so there the adapter
  reports a passcode and stores the secret `WhenUnlockedThisDeviceOnly`
  without an access control, as the shared store's files fall back to
  class C.
- **States** (`NoteVaultState`):
  - `noVault`: no secret, and nothing in the notes directory.
  - `locked`: the key store holds a secret.
  - `unlocked`: the secret, the private key and every note are in memory.
  - `secretMissing`: the notes directory holds a vault (its public key, a
    note or a recovery code) but the key store has no secret, as after a
    restore onto another iPhone or once the passcode was turned off. The
    recovery code or erasing are the ways out. A notes directory that is
    there but cannot be listed counts as holding a vault, so no vault is
    made over notes that are only out of reach.
- **Making one** needs a device passcode (`canMakeVault`); without one a
  vault cannot be made. It stores a new secret, writes the public key and
  leaves the vault unlocked with no notes. `status()` reads the state and
  `canMakeVault` together: it asks the key store once whether it holds a
  secret, and whether the iPhone has a passcode only when there is no vault,
  since each is a Keychain or LocalAuthentication round trip.
- **Unlock** reads the secret through the port, so the user authenticates. It
  blocks while they do, so callers run it off the main thread. It checks the
  public key, removes leftover staging files, opens every note's body into
  memory and merges the pending runs ([Runs](#runs-noterecorder-notemerge)).
  A cancelled authentication leaves it locked. A lock or an erase while the
  user authenticates wins: the unlock ends locked and writes nothing.
  Making, unlocking, restoring and erasing never interleave.
- **Lock** drops the secret, the private key and every opened note from
  memory. Every unlocked-side call on a locked vault throws `locked`.
- **Recovery code** (`NoteRecoveryCode`): 160 random bits, shown as 32
  Crockford base32 symbols in eight groups of four. Making one (unlocked)
  wraps the secret under a key HKDF-SHA256 derives from the code and a
  random salt, ChaChaPoly-sealed, in one file, and replaces any earlier
  code, which stops working. `hasRecoveryCode` checks for that file's
  presence via metadata (`stat`) without reading its bytes. Entering it reads
  letters in either case and ignores spaces and dashes, and reads O as 0 and
  I and L as 1. In
  `secretMissing`, a code that opens the file, and whose secret matches the
  stored public key, puts the secret back in the key store and leaves the
  vault unlocked. A wrong or malformed code changes nothing.
- **Erase all notes** deletes the Keychain item and then the notes
  directory. It is refused while a run records, and no run begins until it
  is done. An erase cut short leaves
  `secretMissing` or `noVault`, never a vault that opens.

### Sealing (NoteSealing)

- A record is a header (the magic `SRNT`, version 1 and the record's kind),
  key material and a ChaChaPoly box. The kinds are a note's body, a run's
  start, a segment and the recovery wrap.
- The key material of a body, a run's start and a segment is an HPKE
  encapsulated key (CryptoKit `HPKE`, base mode, X25519, HKDF-SHA256,
  ChaChaPoly) to the vault's public key, and the box is sealed under the
  content key the HPKE context exports. A body gets a new encapsulation at
  every write. A run gets one at its start: its writer holds that content
  key in memory for its start and its segments, which all carry the same
  encapsulated key, and drops it when the run ends.
- The associated data is the header with the note's ID, the run's ID (zero
  for a body) and the sequence number. None of them is stored in the record:
  the reader takes them from where the record lies in the notes directory,
  so a record moved to another note, run or sequence, or read as another
  kind, does not open.
- Sealing needs only the public key. Opening needs the private key. Opening
  parses records via zero-copy `Data` subrange slices and caches the
  HPKE-derived content key by `encapsulatedKey` within an unlocked vault so
  each recording run requires one X25519 decapsulation rather than one per
  segment. A start or a segment that does not open is skipped as if absent; a
  body that does not open leaves its note unreadable
  ([Runs](#runs-noterecorder-notemerge)).

### Storage (NoteStorage)

- The notes directory is `Library/Application Support/SorelloNotes/` in the
  app's own container, not the App Group, so the keyboard cannot reach it.
  It and everything in it are included in backups. It holds:
  - `vault-public-key`, the raw public key;
  - `recovery-wrap`, the sealed secret, when a recovery code was made;
  - `note-<UUID>/` per note: `body`, its sealed body (the text, its created
    and modified dates, the runs merged into it whose files remain, and
    whether it is pinned), and
    `run-<order>-<UUID>/` per run not yet merged, with `start` (the run's
    place in the body and its start date) and `segment-<n>`, one per settled
    piece, numbered from 1.
- **Body.** A body is JSON (`NoteBody`), schema 1. `pinned` is written only
  for a pinned note, and a body without it is not pinned, so a body written
  before pins existed opens unpinned and an earlier build opens a body
  written with one, ignoring the pin. A body with another schema does not
  open. A new field keeps the schema when its absence means what bodies
  without it meant.
- Every file is written through `AtomicRecordFiles` (staged and renamed,
  [Files](#files)), with its staging files in its own directory. Bodies and
  the recovery wrap are class A. Starts and segments are class B
  (`.completeUnlessOpen`) on devices, so a run can create them while the
  iPhone is locked. The public key, which a run reads as it begins and which
  is no secret, is class C, so a run can begin then too. The simulator and
  macOS use class C throughout, as the shared store does.
- A note is deleted by renaming its directory to `.deleted-<UUID>`, then
  removing it; leftovers of a delete or a staged write are removed at the
  next unlock. Directories of runs that record are never touched then.

### Runs (NoteRecorder, NoteMerge)

- **Recording side.** `NoteRecorder` needs only the storage. `beginRun`
  starts a run for a new note or for an existing one at a place: it reads the
  public key, makes the run's directory and writes its start, and fails with
  `noVault` without a public key or during an erase, `unavailable` if the
  public key cannot be read, and `noSuchNote` for a note that is gone.
  `hasVault` says whether the public key can be read, so a run could begin,
  without beginning one.
  The `NoteRunWriter` it returns seals each settled piece as the next
  segment the moment it is given (an empty piece writes nothing; a write
  that fails throws and uses no number), and `end` drops the run's key. The
  storage knows which runs record in this process.
- **Place.** A run goes at the end of the note or at a UTF-16 offset into the
  note's text as it was shown when the run began (the body with any earlier
  pending runs merged in), clamped to that text and moved back to a
  character boundary.
- **Formatting** is injected: a `NoteRunFormatter` turns a run's pieces, with
  the text before and after its place, into the text that goes in. NotesCore
  holds no text rules.
- **Reading** a note gives its body, its pending runs in order with their
  pieces in sequence, and its text: the body with the runs merged in
  (`NoteMerge`). A note being recorded shows the pieces written so far.
- **Merging** writes the runs that have ended, up to the first that records
  or has a file that cannot be read now (as while the iPhone is locked),
  into the body, in order, and then removes their files. It needs the vault unlocked: it runs
  at every unlock and on `mergePendingRuns()`, so after a crash at the next
  unlock. The body names the runs merged into it until their files are gone,
  so a crash between any two steps never merges a run twice or loses one. A
  run with no start goes at the end. A new note whose runs hold no text is
  removed. A note whose body does not open is left as it is: not merged,
  not listed, never overwritten (`unreadableNoteCount`).

### Library and search (NoteVault, NoteSearch)

- Unlocked, the vault holds every note's body in memory, tracks which notes
  have pending or recording runs so clean notes skip run-directory scans, and
  caches immutable decrypted run starts and segments by `(runID, sequence)`
  until the run is merged or deleted (and drops all caches on lock).
  `notes()` lists them newest first: by modified date, then created date (a
  note's modified date includes its pending runs' starts). `note(_:)` reads one.
  `replaceText(of:with:)` replaces a note's text (its pending runs count as
  replaced) and sets its modified date; it is refused while the note
  records. `deleteNote(_:)` deletes a note, also refused while it records.
- **Pin.** A note is pinned or not (`Note.isPinned`, from its body).
  `setPinned(_:of:)` first merges the note's ended runs, as
  `mergePendingRuns()` does, then rewrites only the pin: never the text or a
  date, so a pin does not move a note among the others by date. It is
  refused while the note records (`noteIsRecording`) and while it has a run
  that cannot be merged now (`unavailable`). An edit, a merge, a lock and an
  unlock keep the pin.
- Search is a linear scan over the notes' texts (`NoteSearch`, pure).
  `searchIndex()` lists the notes once and folds each text once
  (`NoteSearch.Index`); a search field then searches that index at every
  keystroke, which only compares, and updates the index incrementally via
  `upsert(_:)` (reusing folded word tables when a note's text is unchanged)
  and `remove(_:)` when individual notes change. The query is split at whitespace into terms; every term must match
  the start of a word, folded for case, diacritics and width (so "strasse"
  matches "Straße"). A word starts at a character after whitespace or at
  the text's start, and at a letter or digit after a character that is
  neither. Results are newest first and carry the matched ranges of the
  text, sorted and joined where they overlap or touch, for a highlighted
  snippet; a hit finds its ranges when it is asked for them, so a list reads
  them for the rows it shows. A query with no terms matches every note with
  no ranges. Search ignores pins. The index's `listing` is every note as a
  list shows it without a query: the pinned notes first, then the rest, each
  newest first.

## Host app (App/)

- **`HostSessionController`** (`@MainActor`, `ObservableObject`) is the UIKit
  adapter around `HostSessionCore`. It builds the store, settings, capture,
  transcriber, and the voice notes' `NoteRecorder` and the Notes screens'
  `NoteVault` (with `KeychainNoteKeyStore`) over one `NoteStorage`, which
  knows which runs record in this process (neither when the notes directory
  is out of reach); runs the adaptive main-loop timer
  ([Session](#session), Timer); observes `.intent`; forwards URL opens,
  `willEnterForeground`, `didBecomeActive`, `didEnterBackground`, the
  protected-data notifications and memory warnings; turns on UIKit's battery
  monitoring at launch and gives the core the power state from it (charging or
  full is connected, unplugged is battery, anything else unknown); tells the
  core when the session's Live Activity started after every sync; holds
  `noteRunFormatter`, the `NoteRunFormatter` for `NoteVault`
  ([Voice notes](#voice-notes), Formatting); and mirrors the core's state,
  the voice note's included, into SwiftUI. Live audio `level` is read on
  demand by `IslandWave`'s `Canvas` rather than `@Published`, so 10 Hz level
  changes do not invalidate parent SwiftUI views. It decides when the bounce
  screen shows and plays the bounce screen's recording haptic, and it drives
  the session's Live Activity ([Live Activity](#live-activity-activity-activitycore)),
  with whether a vault exists (`noteVaultExists`, which `refreshNoteVault`
  reads again). It performs the session control's intent and, through
  `VoiceNoteIntentFlow`, the voice note's three ([Voice Note control](#voice-note-control-activity-hostcore)).
- **`NotesLibrary`** (HostCore, `@MainActor`, tested) holds what the Notes
  screens show, between the vault and the session core, which it reaches
  through `NoteRecordingHost` (`HostSessionCore`'s Record, Stop, its note's
  ID and its two note observers).
  - It holds note text only while the vault is unlocked: the listing, the
    open note, the draft being edited and the provisional tail of the note
    being recorded. A lock (the app entering the background, the iPhone
    locking, Lock now) saves the draft, locks the vault and drops all of
    them, the search query and a recovery code on screen with them, and
    keeps only which note is open, so an unlock shows it again with what was
    recorded meanwhile; with no secret or no vault the note closes. A
    recording goes on through all of it. Unlock, initial search-index
    building, recovery-code restore and erase run off the main thread; a lock
    after unlock or restore is asked for wins, even one before authentication
    begins. A recovery code typed and not used is cleared when the app leaves
    the screen. A new library reads the vault's `status()` once, one
    Keychain query. The state is read again when the app becomes active, so
    a passcode set meanwhile counts; while the vault stays unlocked,
    `refreshState()` updates metadata without rebuilding the search index.
    While an unlock, restore or erase runs, `refreshState()` reads nothing:
    each reads the state when it ends, so becoming active never makes the
    main thread wait for the vault an erase holds.
  - It builds a full `searchIndex()` at unlock and restore, then updates it
    incrementally via `upsert(_:)` and `remove(_:)` when individual notes
    change (a note starts, a piece is written, a note ends, an edit is saved,
    a note is pinned or deleted), never per keystroke and never on `open`,
    `close`, or an already-unlocked `refreshState()`. The query searches that
    index at every keystroke; with no query it lists the index's `listing`,
    pinned notes first.
  - The open note records while it is the core's note. Only then, with the
    vault unlocked, is the core's `onNoteProvisional` set, and the tail kept
    until the next report; each piece written re-reads that one note once
    from the vault, and `NoteLiveText.Split` caches the formatted
    `(before, after)` across provisional tail updates until `openNote`
    changes. When a note ends with the vault unlocked, `mergePendingRuns()`
    runs off the main thread and updates that note on completion. An open note
    that is gone (deleted, erased, or a new one that ended without words)
    closes. A note that ends other than by the user's stop says why on its
    screen when it is open, and on Notes otherwise, or once its screen closes
    because the note is gone.
  - The draft is saved (`replaceText`) off the main thread at most
    `draftSaveDelay` (0.75 s) after an edit (serialized against synchronous
    saves, pins, deletes and locks via a write gate so stale autosaves never
    overwrite newer edits or deleted/locked notes), and synchronously on
    leaving the note, before Resume and before a lock. Leaving the note or
    opening another waits for that save: a draft that cannot be saved stays
    open, with its sentence. Resume saves it, then starts a run at the
    cursor's UTF-16 offset (the end of a selection, and the note's end with
    no cursor). Record starts a new note and, unlocked, opens it. Delete, of
    the open note or of a row, is refused while the note records or is the
    core's note, as is a pin
    ([Library and search](#library-and-search-notevault-notesearch), Pin);
    deleting the open note closes it.
  - **Unlock on entry.** Each time the Notes screen is entered from Home it
    shows itself with a new entry token, and with the same token every time
    it shows again until the user goes back to Home (back from a note or
    from Notes settings, after Lock now, after a cover such as the bounce
    screen, or with the app back from the background).
    `appeared(entry:)` asks for the unlock, as Unlock does, only for an
    entry's first showing and only with the vault locked; any later showing
    of that entry asks for nothing, whatever the state, so a cancelled or
    failed prompt, or a lock, leaves the Unlock pill as the way in. No vault,
    no passcode and a missing secret are left as they are.
  - Making a vault leaves the recovery code offered until it is made or
    skipped, in memory only. A code made is shown until the user is done
    with it.
- **`MicrophoneCapture`** implements `HostCapture` with one `AVAudioEngine`
  input tap for the whole session ([Capture](#capture)).
  - Category, preferred input, activation and the engine's start and stop
    run on one serial audio queue that every `MicrophoneCapture` in the
    process shares, as the process has one audio session. So does the
    microphone choice's router. Main keeps the running engine, its pipeline
    and whether the object holds the audio session, and takes reports by
    request number and session.
  - It requests a 0.2 s (else 0.1 s) I/O buffer, a 16 kHz sample rate, mono
    input where the route allows, and a 0.2 s tap buffer, so an idle session
    wakes the app rarely. What iOS granted is read back and shown in
    Diagnostics.
  - It calls `setAllowHapticsAndSystemSoundsDuringRecording(true)`, because
    iOS otherwise mutes the keyboard's haptics for the whole session.
  - Audio is never written to disk or logged.
- **`ParakeetTranscriber`** wraps `TranscriptionEngine` with the shared
  `SpeechEngine`, whose encoder holds one 15 s function, as on macOS, which
  bounds memory. The model loads where it lies in the app bundle
  (`Sorello.app/Model/`), with no store and no copy
  ([Transcription](#transcription)). It keeps the last 10 dictation
  measurements in memory for Diagnostics.
- **App-only preferences** (`AppPreferences`, the app's own `UserDefaults`):
  onboarding completion, "Use iPhone microphone", and the last model
  preparation's duration (for a progress estimate). None holds user content.
- **UI (SwiftUI):**
  - Look: the keyboard island's language ([Keyboard look](#keyboard-look)).
    Actions are near-black pills (#09090A) with a grey hairline and white
    ink; row glyphs are plain; a switch that is on is aurora green; the brand
    colours mark state only, on small dots and glyphs (aurora ready, coral
    recording, glacier waiting, ember warning). The ring mark (`RingMark`)
    and the recording wave (`DotWave`) are compiled into the app. The
    display face is the Mac app's: Urbanist Medium, tracked in by 0.015 em
    (the repository's one copy, in `Resources/Fonts` at its root, SIL OFL
    1.1, its license beside it in the app), for Home's and Dictionary's
    large titles, the onboarding headlines and the bounce screen's phase
    word, at SF's own sizes for their text styles and scaled with Dynamic
    Type. SwiftUI sets it only through `displayType(_:)`, which sets the
    face and its tracking together. Everything else is the system font,
    and without the font the display text falls back to it. Descriptions
    give way to glyphs: toggles have titles only. Decorative glyphs stop
    growing at the largest text sizes, and give the words their width where
    a word would break; pills wrap to a second line rather than truncate. What
    each screen shows for a state is in `HostCore/AppScreens.swift` (pure,
    tested).
  - Onboarding has four steps. Welcome shows the keyboard island on a still
    dotted wave. Play example uses invented levels and words for two seconds,
    without opening the microphone. Set Up Dictation starts preparation of
    the bundled model and advances immediately. Show progress across setup,
    an estimate when known and a retry on failure. Set Up Later and Finish
    Later go to Home, where Keyboard setup can reopen the walkthrough.
  - Microphone explains session capture and disposal of audio. Experiment
    builds also disclose early microphone readiness with Bluetooth headphones
    before Start. While permission is undetermined the only action on this
    screen is Continue, which requests access. A denial offers Settings or
    continuing without dictation. Permission alone never starts a session.
  - Keyboard shows Start where it lives, explains both switches and that
    typing works without Full Access. Returning from Settings or tapping
    Try It Now opens practice. Back from Keyboard Help returns to practice.
    A transient inactive phase keeps focus. Backgrounding or handing off to
    an external dictation releases it. Track new in-field requests after
    the bounce decision, including a request that failed at admission.
    Only a recent presence since the field gained focus confirms a connection.
    The field accepts regular edits. Ready requires the first nonblank
    insertion after a fresh automatic keyboard receipt in that focus, with
    both result and delivery in that focus. Allow two seconds for the proxy
    and presence write to arrive in either order. Keep the first replacement
    after the proxy call eligible even if another edit beats the receipt.
    Consume it once. A host result must also match the completed
    dictation started during practice. The optional
    in-keyboard path has no host request. Show only the inserted words.
    Try Again clears and refocuses. End a session started by practice on
    exit, never an existing session or someone else's later session.
    The field tracks the requests it sees start while focused. On exit
    `HostSessionCore.endPractice(requests:)` cancels only a matching current
    dictation and ends only a session opened by a matching request. A
    newer unrelated request takes precedence. A voice note still capturing
    protects its session. A note already saving does not block cancelling
    the practice recording. Keep practice text in memory only and clear
    on exit. Ready is part of step
    four. The main pill stays pinned, small screens and accessibility sizes
    give space to text before artwork. Finishing cross-fades to Home.
  - Home: the session card as the Live Activity's Lock Screen shows a
    session (with no session, the Start pill with the mark on the
    background; during one, a card with the state, the idle time left beside
    a timer glyph (spoken as one sentence, `SessionCountdown`), the input's
    glyph, and End; with the microphone denied, "Microphone off" and Open
    Settings only; at accessibility sizes the glyphs share a line and the
    words get the full width, and a pill's glyph gives way where its words
    would not fit on one line), the speech model
    with a state dot or a check once ready and its preparation progress
    inside the row, links to keyboard setup,
    Dictionary and Notes, session length, the dictation settings, "Use iPhone
    microphone", a "Keyboard" section with "Autocorrect", "Soft key edges"
    and "Typing haptics" (a lock marks those that need Full Access, at the
    end of the title's text so it wraps with the words, and in the section's
    footer) and
    "Left-handed", and links to Diagnostics, Report a bug and the public
    privacy policy (`SupportContact.privacyPolicy`, opened in the browser
    only on a tap).
  - Bounce screen: the keyboard's island, large, with the phase in one word
    (`BouncePhase`): "Starting" until the dictation is `recording` (input is
    flowing), then "Listening" with the voice's wave, the coral recording dot
    and the time, with Stop and Cancel (Stop stays, dimmed, while
    transcribing); with Bluetooth headphones connected, which microphone
    records (see "Microphone choice"); under it, while the model prepares, a
    glacier progress line with the time so far. Each phase fades out before
    the next fades in, so two words never overlap; a cancelled dictation's
    mark has a neutral dot. One cue shows the way
    back (`SwipeBackCue`): the swipe along the bottom edge, or the status
    bar's back link on an iPhone with a Home button; it shows its motion
    once, never with Reduce Motion. It appears without sliding up over Home,
    opaque from its first frame. While the app is in the background, its
    empty surface with the mark where the island sits covers the app
    (`BackgroundCover`), so the snapshot iOS zooms after the keyboard's Start
    (and the app switcher's card) never shows Home or Notes; only the background
    raises it, not the inactive state of iOS's own prompts. A sheet left
    open (Add word, Edit word, Find strength, Replay Setup) shows the same surface, without
    the mark, and closes at once, without animation, when the screen is
    requested (`StartSessionSheets`), so the screen is never hidden behind it;
    Find strength's recording has already stopped when the app left the
    screen, and the word's field has put the keyboard away.
    Anchored at the top, so nothing moves as the preparing line or the route
    arrives; it scrolls when it does not fit (large text on a small iPhone)
    while the buttons and the cue stay on screen. It stays up after the swipe back only while its dictation is in
    progress, so a later return to Sorello shows Home, not an old outcome.
    It is not shown for a Start tapped in the app's own fields (the
    Dictionary editor, a note, setup practice), where it would cover the editor;
    a Start in another app shows it even with the editor left on screen:
    a request issued before the app was last active came from another
    app, and one whose issue time is unknown shows it
    (`HostSessionPolicy.showsBounce`).
  - Notes (`NotesScreen`, `NoteScreenMode`, `NoteRecordButton`): with no
    vault, a few words on what it is and Make vault, or, without a device
    passcode, that one is needed, and nothing to make; then the offer of a
    recovery code, which Not now skips. Locked, the Unlock pill and Record,
    and no note text, title, count or date; entering from Home asks for the
    unlock by itself (`NotesLibrary`, Unlock on entry). Unlocked, a search field and the
    list, each row the start of the note and its date, or while searching a
    snippet around the first match with the matches highlighted
    (`NoteSnippet`), with a small pin glyph on a pinned note's row, a
    sentence when some notes could not be opened, and a
    link to Notes settings. A row's swipe actions (`NoteRowActions`), which
    VoiceOver offers as the row's actions, are placed as the system's Notes
    places them: Pin, or Unpin for a pinned note, on the leading edge, and
    Delete on the trailing edge, which asks for the note screen's Delete
    confirmation first. A note that records, or is the core's note, offers
    neither; one with a run not yet merged offers Delete only. With notes but no secret (`secretMissing`),
    entering the recovery code, or Erase all notes. Wherever a note is in
    progress, however it started, Record is Stop, and Saving while it saves.
    Recording never needs an unlock: Record on a locked vault starts a new
    note.
  - The note screen is in one of two modes. Recording: the text read-only and
    live, the vault's text with the provisional tail dimmed at the run's
    place (`NoteLiveText`), under a line that says it records, with the
    coral dot and the time, and Stop; while the model prepares that line
    says nothing is recorded yet, and while the note saves, Saving, and Stop
    is gone.
    Editing: an ordinary text field, with Resume and Delete (after a
    confirmation). Locked, it shows Unlock, and Stop while it records.
    Notes settings: make or replace the recovery code (shown once, with the
    sentence that it is the only way back on a new iPhone and that Sorello
    cannot recover it), Lock now, and Erase all notes after a confirmation.
    Every refusal of the vault or of a start, and every way a note ends but
    the user's stop, has a short content-free sentence.
  - Motion is quick (short springs); with Reduce Motion every change is a
    cross-fade or instant, and nothing loops.
  - Diagnostics: the trackpad sensitivity and acceleration sliders, the
    keyboard's measured touch rate, the compute units in use (read-only;
    `MLModel.availableComputeDevices` is cached once),
    "Release model now", the last preparation, the last voice note's
    content-free measurements ([Voice notes](#voice-notes), Diagnostics), and
    the last dictations' content-free measurements (audio seconds, wait and
    transcription time, compute units, foreground or background, memory
    footprint), all held in memory only. Its "Autocorrect" section has only "Forget never-correct
    words (N)" ("Never correct", [Word autocorrect](#word-autocorrect)).
    In an experiment build, its "Keyboard dictation" section has the
    "Dictate in the keyboard" switch and the last `keyboard-dictation.json`,
    read when the screen appears: cold or warm, each step with its time,
    footprint and memory left, then the peak footprint, the least memory
    left, the audio seconds, the microphone ("iPhone" or "Other"), the
    input's loudest and typical level, the
    preparation, stop-to-text and stop-to-insertion times, stream or batch,
    the memory warnings and the outcome
    ([In-keyboard dictation](#in-keyboard-dictation-experiment)).
- **Self-test build** (`-D SORELLO_SELFTEST`, never in normal or App Store
  builds). Environment variables: `SORELLO_SELFTEST_AUDIO`,
  `SORELLO_SELFTEST_EXPECTED`, `SORELLO_SELFTEST_COMPUTE`,
  `SORELLO_SYNTHETIC_MIC`, `SORELLO_SELFTEST_SKIP_ONBOARDING`,
  `SORELLO_SELFTEST_SCREEN` and `SORELLO_SELFTEST_START_SESSION`.
  - It prints only content-free `Sorello self-test:` lines (pass or fail,
    timings, App Group state, compute units, footprint), never a transcript.
  - `SORELLO_SYNTHETIC_MIC` replaces the microphone with a real-time-paced
    synthetic source. A requested but unusable synthetic source fails closed
    and never constructs real capture. It does not prove background audio
    behavior; only a device test can.

## Live Activity (Activity/, ActivityCore/)

The dictation session shows as a Live Activity: in the Dynamic Island
(compact, minimal and expanded) and on the Lock Screen. Tapping it opens the
app. Its only buttons start and stop a voice note (Buttons, below).

- **Content.** `SessionActivityAttributes` (`Activity/`, compiled into the app
  and the extension) has no fixed attributes. Its content state,
  `SessionActivityState` (`ActivityCore/`), holds only the phase, the dates
  its timers need and four flags, never text, audio or levels:

  | Phase | Host state | Dates and flags |
  | --- | --- | --- |
  | `ready` | session `active`, nothing below | `endsAt`: `sessionExpiresAt`; `offersNote`: a vault exists |
  | `recording` | dictation `starting` or `recording` | `since`: the dictation's `startedAt` (admission) |
  | `transcribing` | dictation `transcribing`, model not preparing | none |
  | `preparing` | dictation `transcribing` while the model prepares | none |
  | `notePreparing` | voice note `preparing` | `endsAt`, `onPower`, `lastMinutes` |
  | `noteRecording` | voice note `recording` | `since`: the note's `startedAt`; `endsAt`, `onPower`, `lastMinutes` |
  | `noteSaving` | voice note `saving` | `onPower` |
  | `noteSaved` | the beat after a note ended `stopped` or `reachedLimit` | `atLimit`: it ended `reachedLimit` |

  A note's `endsAt` is the status's `endsAt` (the cap's deadline on battery;
  nil with power connected), `onPower` the status's flag, and `lastMinutes`
  says the deadline is `noteWarning` (5 minutes) away or less. The phases are
  chosen in this order: a note preparing or recording; a dictation starting or
  recording; a note saving; a dictation's wait; the beat; ready. So a note is
  never shown as a dictation or as an idle session, and a dictation started
  while a note saves shows at once. A new state's flags are absent when false,
  so the content of an earlier build decodes unchanged.
  A `starting` or `inactive` session shows nothing. A transcription that
  outlives its session is not shown.
- **Decisions** (`HostCore/SessionActivity.swift`; pure, tested with a fake
  backend). `SessionActivityPolicy` maps the host state to a phase and a stale
  date; `SessionActivityDriver` starts, updates and ends the activity through
  `SessionActivityBackend`. `QueuedActivityBackend`
  (`HostCore/SessionActivityQueue.swift`, tested with a fake ActivityKit)
  implements it: it runs ActivityKit's asynchronous calls one after another,
  in the order the driver made them, through `SessionActivitySystem`, which
  `LiveActivitySystem` (App) implements with ActivityKit and nothing else.
  `LiveActivitySystem` caches
  `ActivityAuthorizationInfo().areActivitiesEnabled`, observes
  `activityEnablementUpdates` asynchronously, and refreshes the cached flag
  once on foreground activation rather than making synchronous ActivityKit XPC
  queries on every tick, notifying the controller when enablement changes. The
  controller calls `sync` after every status change and on every tick, with the
  voice note's status, the reason the last note ended (`NoteMeasurement.ending`)
  and whether a vault exists; the driver reports `needsFastTick` (during
  `minimumWaitDisplay`) and `needsSlowTick` (during `noteSaved` or note stale
  refreshes) so the controller's adaptive timer stays awake only when needed.
  - **Launch.** Every activity an earlier run left is ended at once, before a
    session can start.
  - **Start.** Only with the app active (ActivityKit's rule) or while the
    session control's or the "Voice Note" control's intent runs (`mayStart`),
    the user's Live Activities switch on, and a session `active`. A start the
    system refuses
    is not asked again for that session. A start made while an end is still in
    flight (a leftover's at launch, the previous session's) waits its turn; it
    is requested then only if the driver has asked for no end or start since,
    and a refusal then counts as one made at once, whether or not anything
    settles. The app never prompts or explains
    when Live Activities are off; iOS asks the user itself on the first
    activity.
  - **Update.** Only when the phase, a date or a flag changes: never for
    levels, heartbeats or the model state while recording. Updates carry no
    alert, so they never sound or wake the screen, but one (Alert, below). A wait (`transcribing`,
    `preparing`) shows at least `minimumWaitDisplay` (0.5 s) before giving
    way to anything but `recording` or a note in progress, so a fast
    transcription reads as a beat rather than a flicker; a new recording, a
    new note and a session's end are never held.
  - **The beat.** When the driver sees a voice note's status go while the last
    note's ending is `stopped` or `reachedLimit`, it shows `noteSaved` for
    `noteSavedDisplay` (3 s) after a stop and `limitSavedDisplay` (30 s) after
    the cap, then the state below it. A dictation's recording or a new note
    takes its place at once, as a recording ends a wait's hold. Any other
    ending shows no beat.
  - **Alert.** Exactly one update alerts: the first that shows `noteSaved` with
    `atLimit`, titled "Note saved" with the body "It reached its time limit."
    and the default sound. No other update, and no start, ever alerts.
  - **Settle.** `settle()` waits until ActivityKit has answered every call
    made so far and reports whether the activity the driver shows exists. A
    request ActivityKit refused once queued counts as refused: the driver
    forgets it and does not ask again for that session.
  - **End.** The moment the session ends for any reason, or a different
    session is current, with the immediate dismissal policy.
  - **Removed.** The backend reports an activity that ends or is dismissed
    other than by the driver's own end: the user removed it from the Lock
    Screen, or the system ended it. The driver then shows none and says so
    (`onRemoved`); the controller stops a voice note in progress, which is
    saved as the user's stop saves it, so a note does not go on recording
    once the activity that showed it is gone. The session and a dictation go
    on, as they do with Live Activities off, and the next sync that may start
    an activity (Start) shows the session again.
  - **Stale date.** `ready`: `endsAt` plus `staleGrace` (30 s); `recording`:
    `since` plus `maxDictationDuration` plus `staleGrace`; waits and a ready
    state without an expiry: 5 minutes from the update. A voice note has no
    such bound (with power connected it records for hours), so every note
    phase goes stale `noteStaleInterval` (4 minutes) after the update, or at
    `endsAt` plus `staleGrace` if that is sooner, and while a note prepares,
    records or saves the driver sends the same state again with a new stale
    date every `noteStaleRefresh` (2 minutes). A killed app's activity
    therefore turns stale soon after its session would have ended, or within
    4 minutes of a note's last refresh, and then reads "Session ended" with no
    timers or buttons; the next launch ends it.
- **Buttons.** `Button(intent:)` on the Lock Screen and in the expanded island,
  never in the compact or minimal island, and none on a stale activity: Stop
  while a note prepares or records, and Note in `ready` with `offersNote`. Their
  intents (`Activity/VoiceNoteIntents.swift`, compiled into the app and the
  extension) are `LiveActivityIntent`s, so iOS runs them in the app's process,
  launching it in the background when it is not running; `supportedModes` is
  `[.background]` and neither opens the app. They reach the host through
  `VoiceNoteIntentHost.handler`, which the app sets as it launches; in the
  extension `perform` throws. The extension still reads no files, settings or
  App Group: whether a vault exists reaches it as `offersNote`.
  - **Note** (`StartVoiceNoteIntent`), `authenticationPolicy`
    `.requiresLocalDeviceAuthentication`: on a locked iPhone iOS asks for Face
    ID or the passcode first. It always makes a new note
    (`activityStartNote(.newNote)`, [Voice notes](#voice-notes)). A start that
    needs the app fails with the sentence of
    [Voice Note control](#voice-note-control-activity-hostcore).
  - **Stop** (`StopVoiceNoteIntent`), `.alwaysAllowed`: it stops the note in
    progress (`stopNote`), on a locked iPhone too, and never fails.
  - **Whether a vault exists** (`NoteRecorder.hasVault`: the vault's public key
    can be read, so a run could begin) is read by the controller at launch,
    when the app arrives in the foreground, after every start through an
    intent, and when the Notes screens make or erase a vault
    (`refreshNoteVault`); never on the tick.
- **Look.** Monochrome, as the keyboard's island: white ink on a near-black
  pill, the ring mark (`RingMark`) with its state dot in the phase's accent
  (aurora ready, coral recording, glacier waiting), a coral recording dot
  beside the timer, and a strip of dots in the keyboard wave's form (one row,
  `DotWave.stillLift`, `DotWave.glow`): a calm row of equal dots when
  ready, the voice's swell while recording, and a glacier glint where the
  wait's shimmer is, in the middle while transcribing (on the left third
  while the model prepares); while recording the strip is one still moment
  of the keyboard's voice row, three words of different loudness
  (`DotWave.stillLift`). `DotWave` is compiled into the extension.
  When the activity is stale the mark's seven dots are white at 45% and its
  state dot white at 35%, whatever the phase, and the dot does not swell.
  - Compact: the mark leading; trailing, a small strip, or the coral dot and
    the elapsed time while recording, so the island grows as recording starts
    and narrows as it stops. Minimal: the mark, or the coral dot while
    recording. Expanded: the mark and "Sorello", the countdown beside a
    timer glyph or the recording time, the strip and the phase's name. Lock Screen: the
    mark, the phase's name, one line of guidance or the countdown, the
    recording time, and the strip on its own dark background, in either
    appearance.
  - **A voice note** reads as its own state, never as a dictation or an idle
    session (the microphone indicator is on for the whole session, so this is
    the only sign that speech is being kept): "Starting note" (glacier, the
    preparing glint, nothing recorded yet), "Recording note" (coral, the
    still voice, the elapsed time with hours), "Saving note" (glacier, the
    middle glint) and "Note saved" (aurora, a calm row; "Stopped at its time
    limit" under it after the cap). Where a dictation shows the coral dot
    before its time, a note shows the note glyph (SF Symbol `note.text`): in
    the compact island before the elapsed time, and coral as the minimal
    view. On battery the time left stands beside the timer glyph ("52:10
    left" on the Lock Screen, read by VoiceOver as "Note stops in", then the
    time), ember (#F5C66B) with its glyph for the last five minutes
    (`lastMinutes`); with power connected a bolt (SF Symbol `bolt.fill`) and
    "Charging", read as "Charging, no time limit", and no countdown.
  - **Buttons** are small pills: white at 14% with white ink, a glyph and one
    word ("Stop" with `stop.fill`, "Note" with `plus`), read by VoiceOver as
    "Stop voice note" and "Start a voice note". On the Lock Screen a button
    stands beside a shorter strip; in the expanded island beside the phase's
    name under the strip.
- **Motion.** Every phase change animates with one quick spring
  (`snappy`, 0.28 s, no overshoot): each dot of the strip moves its size,
  brightness and colour, so the row swells and settles back; changed words
  push up and blur in; the trailing side swaps between the strip and the
  timer, growing out of the island's edge; the minimal view's recording dot
  pops in; the mark's state dot swells a little while recording, a dictation
  or a note. With Reduce
  Motion every change is opacity only: nothing grows, shrinks or slides,
  the dots keep one size and the strip's shape shows in brightness
  (`SessionActivityMotion`, pure, tested). Timers are live
  (`Text(timerInterval:)`). A ready session's countdown is a small timer
  glyph (SF Symbol `timer`) with the time, "4:58" in the expanded island and
  "4:58 left" on the Lock Screen under "Ready to dictate"; VoiceOver reads
  the glyph as "Session ends if idle in", then the time
  (`SessionActivityState.countdownSymbol`, `countdownSpokenLead`). Nothing
  animates in Always On.
- **Build.** `SorelloActivity.appex` (`$(BUNDLE_ID).activity`), a
  `com.apple.widgetkit-extension` linked with the `_NSExtensionMain` entry
  point as Xcode links every extension; no entitlements beyond the signing
  identity's, no App Group, no push, no resources other than its App Intents
  metadata. Its widget bundle also holds the session control
  ([Session control](#session-control-activity-hostcore)) and the "Voice
  Note" control ([Voice Note control](#voice-note-control-activity-hostcore)).
  The app's
  Info.plist sets `NSSupportsLiveActivities`.

## Session control (Activity/, HostCore/)

The "Dictation Session" control starts a dictation session, or ends the one
running, without opening the app. The user puts it on the Action button, in
Control Center or on the Lock Screen.

- **Control.** `SessionControl` (`Activity/SessionControlWidget.swift`, in
  the extension's widget bundle) is a `ControlWidgetButton` showing the SF
  Symbol `waveform` and named "Dictation Session". It is a button, not a
  toggle: a toggle's state is read in the extension, which reads no files,
  settings or App Group. The session's Live Activity and the microphone indicator
  show whether a session runs.
- **Intent.** `ToggleFlowSessionIntent` (`Activity/SessionControlIntent.swift`,
  compiled into the app and the extension) is an `AudioRecordingIntent` and a
  `LiveActivityIntent`, so iOS runs it in the app's process, launching the
  app in the background when it is not running. It has no parameters, no
  dialog and no result value; when the start needs the app it fails with
  "Open Sorello to start the session." (see Foreground).
  - `authenticationPolicy` is `.requiresLocalDeviceAuthentication`: on a
    locked iPhone iOS asks for Face ID or the passcode on the iPhone itself
    (an unlocked Apple Watch does not count) before it runs, so the control
    never starts a session while locked.
  - `supportedModes` is `[.background]` only, so iOS treats the control as
    an action, never as a launcher that opens the app; the App Store bundle
    check requires it.
  - It reaches the host through `ToggleFlowSessionIntent.handler`, which the app
    sets as it launches (`HostSessionController`). The extension never sets
    it; `perform` there throws.
- **Toggle** (`HostSessionCore.controlToggleSession`, tested):
  - A session `starting` or `active` ends, as the user's End
    ([Session](#session)).
  - With no session and the app in the foreground, it starts as
    `userStartSession` does, and the controller lets the Live Activity driver
    start the activity during the intent (`mayStart`), even with the app only
    inactive (Control Center over it). A refusal leaves the session without
    an activity, as any foreground start.
  - With no session and the app in the background, the call lifts a lock
    latch the suspended app never saw lifted
    ([Device lock](#device-lock)) only with protected data available more
    than `lockWriteWindow` after the latch was set, since a locking iPhone
    still reads it available inside that window
    (`HostSessionPolicy.controlProvesUnlock`). With the latch still set, or microphone
    permission not granted (the prompt and "Microphone off" need the app),
    the start needs the foreground. Otherwise the model starts preparing and
    capture starts in the background; a capture start that fails ends the
    session as a failed start, and the start needs the foreground.
  - A background start's press returns once its capture start has reported,
    and answers for that start only: `startedInBackground` while the session
    it started is the current one; the start needs the foreground only when
    that session ended for a reason other than the user's End and no session
    started since. When the user's End (another press included) ended it, or
    a later start replaced it, the press returns `ended`, and nothing is
    remembered for the app's arrival.
- **Its Live Activity is required.** After a background start, the controller
  lets the Live Activity driver start the activity (`mayStart`) and waits for
  ActivityKit's answer (`settle()`) before the intent returns. With Live
  Activities off, or the request refused, the session ends at once, as the
  user's End (`controlNeedsForeground`), and the start needs the foreground;
  when the app arrived in front during the wait, it starts again there at
  once, as `userStartSession` does.
- **Foreground.** When the start needs the foreground, the intent fails
  (`SessionControlNeedsApp`) and the core remembers the start for
  `controlForegroundWindow` (30 s): the app's next arrival in the foreground
  within it, opened by the user, starts the session as `userStartSession`
  does, where the permission prompt or "Microphone off" can show. Any session
  start or end, and the window passing, forget it.
- **Metadata.** iOS learns the intent from `Metadata.appintents` in the app
  and in the extension ([Build and targets](#build-and-targets-iosmakefile)).
  The App Store bundle check requires both.

## Voice Note control (Activity/, HostCore/)

The "Voice Note" control starts a voice note in a new note, starting a session
if none runs, or stops the note recording, without opening the app. It sits
beside "Dictation Session" on the Action button, in Control Center and on the
Lock Screen.

- **Control.** `VoiceNoteControl` (`Activity/VoiceNoteControlWidget.swift`, in
  the extension's widget bundle) is a `ControlWidgetButton` showing the SF
  Symbol `note.text` and named "Voice Note". It is a button, not a toggle, for
  the session control's reason; the Live Activity shows whether a note
  records.
- **Intent.** `ToggleVoiceNoteIntent` (`Activity/VoiceNoteIntents.swift`) is an
  `AudioRecordingIntent` and a `LiveActivityIntent` with the session control's
  policies: `authenticationPolicy` `.requiresLocalDeviceAuthentication`,
  `supportedModes` `[.background]`, no parameters, no dialog and no result
  value. It reaches the host through `VoiceNoteIntentHost.handler`, as the Live
  Activity's buttons do ([Live Activity](#live-activity-activity-activitycore),
  Buttons).
- **Toggle** (`VoiceNoteIntentFlow`, HostCore; tested through the core's fakes
  and a fake ActivityKit backend). It calls `controlToggleNote(.newNote)`
  ([Voice notes](#voice-notes), Starting) and handles each outcome as the
  session control handles its own:
  - `started` (the app in front, or a session already running): the
    controller lets the Live Activity driver start the activity
    (`mayStart`) and waits for ActivityKit's answer, as the session control's
    foreground start does. In front, where the app's own screen shows the
    note, a refusal leaves it recording. Joining a session from the
    background, the note needs the activity as a background start does:
    without it the note stops, the session goes on, and the start needs the
    app.
  - `startedInBackground`: the same, and with the activity refused or Live
    Activities off the note's session ends (`noteNeedsForeground`) unless it
    already ended meanwhile, and the start needs the app.
  - `stopped` and `busy` (a note still saving) are done.
- **Needing the app.** A start that needs the app fails with one sentence
  that says why (`VoiceNoteIntentStep`, ActivityCore; pure, tested). Unlike the
  session control's, nothing is remembered for the app's arrival: the user
  records from the app.

  | Outcome | The sentence |
  | --- | --- |
  | `needsApp(.noVault)` | "Open Sorello to set up notes first." |
  | `needsApp(.microphone)`, `failed(.microphonePermissionDenied)` | "Open Sorello to allow the microphone." |
  | `needsApp(.locked)` | "Unlock iPhone to start a note." |
  | `needsApp(.liveActivity)` | "Turn on Live Activities for Sorello, or open it to record." |
  | `needsApp(.foreground)`, a capture that failed, was interrupted or ended | "Open Sorello to start the note." |
  | `failed(.modelUnavailable)`, `failed(.modelFailed)` | "The speech model could not load." |
  | `failed(.storageFailed)`, `failed(.noteGone)` | "The note could not be saved." |
  | any other failure | "The note could not start." |
  | no handler (the extension, a misconfigured build) | "Open Sorello to start a note." |

- **Metadata.** iOS learns the control's intent and the Live Activity's two from
  `Metadata.appintents` in the app and in the extension
  ([Build and targets](#build-and-targets-iosmakefile)). The App Store bundle
  check requires all three.

## Keyboard extension (Keyboard/)

- **`KeyboardViewController`** (`UIInputViewController`, principal class
  `SorelloKeyboard.KeyboardViewController`) hosts a SwiftUI
  `DictationBarView` (the top row) in a `UIHostingController`, above the UIKit
  `KeyAreaView`, plus a SwiftUI `MenuPanelView` over the key area when the
  menu is open.
  - Heights (`KeyboardMetrics`, `KeyboardEnvironment`): the top row is 56 pt in
    regular height and 40 pt in compact height, with its controls 38 pt and
    32 pt tall, centred in it. The key area's height, margins, row height, row
    gap and bottom padding follow Apple's system keyboard for the current
    screen, device idiom, orientation, display scale ratio and iOS major
    version (`KeyboardMetrics.keyAreaHeight(width:environment:)`, measured on
    iOS 26.5 and iOS 27.2 across iPhone SE, mini, standard, Plus/Air/Pro Max
    and iPhone Duo folded and unfolded). The top row's hosting view also
    reaches `KeyboardMetrics.stopReachIntoKeys(metrics:)` down behind the key
    area, for Stop's tap area ([Reach and touch regions](#reach-and-touch-regions));
    it draws only the top row.
  - **The band above the keyboard.** In most hosts (Messages, Safari,
    Contacts, Reminders, and Sorello itself once the keyboard has been
    restored after an app switch), iOS 26 draws the host's keyboard backdrop
    17 pt above the top row: the gap it leaves between the host's input
    accessory slot and the keyboard, laid out in the host's process. The
    extension's view, window and safe area are the same with or without it,
    and a taller view moves the backdrop up by the same amount, so the
    keyboard can neither detect nor remove the band. Only a first show in a
    freshly launched Sorello lacks it. Measured on iOS 26.4, October 2026.
  - Its input view adopts `UIInputViewAudioFeedback`, so key presses play the
    system click, which follows the user's Keyboard Clicks setting.
  - It sets `hasDictationKey = true` in `viewDidAppear`, so iOS drops its own
    dictation microphone from the bar below the keyboard on Face ID iPhones.
  - **Touchable backgrounds.** The key area, the top row's hosting view and
    the menu panel's hosting view use `KeyAreaView.touchableBackground`, grey
    at 1/255 alpha, because in a keyboard extension iOS ignores touches on
    fully transparent points. It is the least alpha an 8-bit colour keeps: at
    2% the keyboard's area is a shade off the system backdrop, a faint seam
    under the band iOS 26 draws above it in most hosts. A tap in a gap reaches the key area, whose nearest-key
    hit testing covers every point, and a tap in the bar outside its controls
    goes to the keys ([Reach and touch regions](#reach-and-touch-regions)).
- **`KeyboardDictationClient`** runs the keyboard's side of the protocol while
  visible:
  - With Full Access it observes `.status` and `.result`, polls as a fallback
    every `KeyboardDictationClient.activePollInterval` (0.2 s) while a
    dictation is starting, recording, transcribing or waiting for the model
    (the host's, or one in the keyboard) or a result bound to the field
    waits to be inserted, and every `idlePollInterval` (1 s) otherwise, writes presence every `keyboardPresenceInterval`,
    and while displaying a host recording runs a 0.1 s level timer that reads
    only `level.shm` via `SharedLevelReader` (unmapped when the keyboard
    hides) without touching `status.json`. It reads the result files only when
    `KeyboardResultInbox` says a read is due
    ([Results](#results-sharedkeyboardresultsswift-textinsertionformatterswift-pure-tested)).
    Without Full Access it neither polls nor writes.
  - **Reads off the main thread.** The poll's and the notifications' reads of
    `status.json`, `intent.json` and (in an experiment build)
    `keyboard-dictation.json` run on one serial I/O queue
    (`KeyboardStoreReader`, `CoalescedReads`, Shared; tested), and the
    presence writes and audio route reads on another, which the main thread
    never waits for. A
    file is `stat`ed first and read and decoded again only when its device,
    inode, size or modification time changed (every store write renames a
    new file into place); an unreadable read is never kept. One read runs at
    a time, and requests made meanwhile become one more read after it. The
    pass runs on the main thread from the records as last read. The
    keyboard appearing and every tap read on the main thread instead, so
    the tap's pass shows what it just wrote; a background read in flight
    then is dropped, so an older read never replaces a newer one. The
    checks that must be fresh (the stale-writer guard, the dictation route
    at a tap (`routeTap`),
    whether the host owns the microphone before in-keyboard text is
    delivered or WebKit grants the microphone) still read the files where
    they decide. A pass the in-keyboard dictation asks for (its phase
    changed, a chunk's level) reads nothing, except after it hands a tap
    to the host, which reads to show the record it wrote.
  - It holds the `KeyboardResultLedger` per instance, in memory, and binds
    every request it writes `record` or `finish` for to the current field
    ([Results](#results-sharedkeyboardresultsswift-textinsertionformatterswift-pure-tested)).
  - **Mic tap.** `ready` or `preparingModel`: write `record(R)` with a new
    ID, then post `.intent`. `hostUnavailable` while
    [In-keyboard dictation](#in-keyboard-dictation-experiment) is available:
    start one (its "Route"); a tap while one runs goes to it. Otherwise
    `hostUnavailable`: write `record(R)` and open
    `dictateURL` with `HostAppLauncher`, without posting `.intent` (a
    background host without a session would reject it before the app reaches
    the foreground); if the launcher fails, show "Open Sorello". After an
    error the tap starts the way the host's current state allows.
    `starting` or `recording`: write `finish(R)` under the stale-writer guard,
    bind R to the current field, then post `.intent`.
  - **Cancel** writes `cancel(R)` under the same guard while starting,
    recording, transcribing or waiting for the model.
  - **Stop note** (the island in `voiceNote`) writes `stopNote(R)` with a new
    ID, then posts `.intent`. It needs no authentication and binds nothing.
  - "Open Sorello" in the menu uses the same launcher without a request.
  - **Appearance** (`KeyboardVisibility`, KeyboardCore; pure, tested). One
    value, never separate flags: `hidden` → `appearing` (`viewWillAppear`)
    → `visible` (`viewDidAppear`) → `hiding` (`viewWillDisappear`) →
    `hidden` (`viewDidDisappear`). The client runs from `appearing` until
    `hidden`. A `viewWillAppear` after a hide, finished or cancelled (no
    `viewDidDisappear` between them), leaves it `appearing`, with or
    without Full Access, so nothing a hide set outlives the next
    appearance; after a cancelled hide the observation that still runs is
    kept. A repeated `viewWillAppear` changes nothing. Only an `appearing`
    keyboard becomes `visible`, and a `hidden` one stays `hidden` at
    `viewWillDisappear`. Without the experiment compiled in, the controller
    reports only `viewWillAppear` and `viewDidDisappear`, so a shown
    keyboard stays `appearing`.
  - **The chip** ("Insert last dictation", `OfferedChip`, KeyboardCore;
    pure, tested) offers one result by id, a host request's or, in an
    experiment build, an in-keyboard attempt's, never both. Every pass that
    delivers results decides it afresh from what is offered then, including
    a pass that inserts an in-keyboard text; nothing is offered while an
    in-keyboard dictation runs, and hiding withdraws the in-keyboard one.
  - **Notices** (a failed write, no speech, open Sorello, the dictionary's
    outcomes) are one value: their text, when they end, and whether they
    name a word sent to the dictionary. Clearing a notice clears all three.
    Hiding takes off the bar a notice that names a word, and one already
    cleared that the bar may still show.
- **`HostAppLauncher`** walks the responder chain to the `UIApplication` object
  and calls `open(_:options:completionHandler:)` through the Objective-C
  runtime. It is experimental and an App Review gray area: validate it on
  iOS 26 and 27 devices and call it out in any pull request that touches it.
  An https URL (the universal link) is opened with
  `UIApplication.OpenExternalURLOptionsKey.universalLinksOnly` set to true, so
  iOS opens only the app verified for the domain, never Safari or another
  app; when iOS reports it did not open, the keyboard shows "Open Sorello".
  With a universal link configured the keyboard never opens the scheme.
- **`KeyboardInput`** adapts `KeyboardEditor` (KeyboardCore) to the key area,
  the text proxy and timers. **`TrackpadDriver`** runs `TrackpadController`
  on a `CADisplayLink` (60–120 Hz) while a gesture is active and builds the
  TextKit layout of the field's profile (`TextKitAdapters`). **`SwipeEngine`**
  loads the swipe bundle and runs the Core ML encoder
  ([Swipe typing](#swipe-typing)). `KeyboardInput` also loads the soft key
  edges model and, through **`AutocorrectLoader`**, the corrector from the
  same bundle ([Soft key edges](#soft-key-edges),
  [Word autocorrect](#word-autocorrect)).
- **Feedback.** Haptics play only with Full Access and the matching setting:
  `keyHapticsEnabled` for a light impact on every key touch-down,
  `hapticsEnabled` for dictation (the mic, cancel and Undo taps, recording
  start, insertion, failures) and the trackpad-mode activation tap. A keyboard extension
  cannot read the iOS keyboard-feedback setting, so Sorello has its own.
- The keyboard has no network access. In an experiment build its one
  record is the content-free `keyboard-dictation.json`
  ([In-keyboard dictation](#in-keyboard-dictation-experiment)).

### In-keyboard dictation (experiment)

While no session runs, a mic tap records and transcribes in the keyboard
itself, with the model the app carries, instead of bouncing to the app. It
is an experiment for TestFlight: it exists to learn whether a keyboard
extension can hold the model, and how fast it is there. The host's path is
unchanged and always wins.

- **Experiment builds only.** The experiment is compiled in only when the
  build sets `KEYBOARD_DICTATION=1` (Swift flag
  `SORELLO_KEYBOARD_DICTATION`), which is off by default. Without it the
  keyboard links `SorelloText` as before, holds no WebKit and nothing of
  `SpeechEngine` or `DictationCore`, never reads `keyboardDictationEnabled`,
  and Diagnostics has no "Keyboard dictation" section; the checkers hold
  the keyboard to those rules ([Build and targets](#build-and-targets-iosmakefile)).
  A build with the flag is uploaded for internal testing only and is never
  submitted for release: `make appstore-check` fails on an experiment build
  unless the same invocation sets `KEYBOARD_DICTATION=1`, so packaging one
  is always deliberate, and prints which variant it checked.
  `appstore-validate` and `appstore-upload` run that check on the exact
  `.ipa` they hand to `altool`, with the invocation's own flag, and stop if
  it fails. The person who uploads one gives it to internal tester groups
  only, and marks it for internal testing only where App Store Connect
  offers that; external testing and release use a build without the flag.
- **Host owns the microphone** (`KeyboardDictationRoute.hostOwnsMicrophone`,
  pure, tested): one predicate, used both to refuse a start and to revoke a
  dictation that runs. It holds when the status is fresh and readable (the
  existing access and schema guards apply) and shows a session that is
  active or starting, a voice note whose phase is `preparing` or
  `recording` (one that is `saving` holds no microphone), or a dictation
  recording; or when this
  instance wrote a `record` that is still fresh within `pendingRecordTTL`
  and that the host has not answered (a bounce in flight).
- **Route** (`KeyboardDictationRoute`, KeyboardCore; pure, tested). Start
  is decided at the tap from the freshly read status and intent, not from
  the mode on screen. A mic tap that would start starts an in-keyboard
  dictation when all of these hold, and otherwise does what "Mic tap" says:
  - the host does not own the microphone (above), and the presenter's mode
    for the fresh state is `hostUnavailable`;
  - the keyboard has Full Access, and `keyboardDictationEnabled` is on;
  - the app's microphone permission (`AVAudioApplication.recordPermission`)
    is granted: undetermined or denied goes to the host, which asks or
    explains;
  - the app carries the model: its `Model/bundle.json` is readable from the
    keyboard, at `Sorello.app/PlugIns/SorelloKeyboard.appex/../../Model/`;
  - this instance's last in-keyboard dictation did not end with
    `captureUnavailable`;
  - `keyboard-dictation.json` does not hold an unfinished record (one with
    no outcome) whose `processID` is known and is not this keyboard
    process's (a random
    id each process makes once, in memory): a keyboard process left it
    unfinished, and the record cannot say why (it went away, perhaps for
    iOS's memory limit, or it was suspended before it could write). That
    one tap goes to the host. Before it, the keyboard rewrites the record
    with the outcome `abandoned`, keeping its steps, so later taps try in
    the keyboard again; if the rewrite fails, this keyboard process still
    treats that record as handled.

  While an in-keyboard dictation runs, Stop and Cancel act only on its
  attempt id, the one the bar showed; once it has ended they do nothing.
  The keyboard revokes its dictation on the first status it reads, by
  notification or by its poll every `KeyboardDictationClient.activePollInterval`
  (0.2 s) while iOS runs it, in which the host owns the microphone. So both
  may capture from the host's start until that status is published (a
  write the host must retry waits for its next heartbeat), until the
  keyboard gets to read it, and until its capture is torn down. No bound
  is promised. The keyboard checks the
  predicate again just before WebKit's microphone grant and before
  delivering text.
- **Phases** (`KeyboardDictationMachine`, KeyboardCore; pure, tested, one
  state machine fed events, with a monotonic clock passed in). Each attempt
  has an in-memory id; every event carries the id it belongs to, and one for
  an attempt that has ended has no effect. `idle` →
  `starting` (the tap) → `recording` (the first audio arrived) →
  `transcribing` (stopped) → `idle` with the text, or with a failure. The top
  row shows them as the host's `starting`, `recording(level:startedAt:)`,
  `transcribing` and `error(code)`, so they look the same; levels come from
  the keyboard's own samples, through the host's meter with its window 15 dB
  lower (`LevelMeter.keyboardCapture`: gate -60 dBFS, the peak's floor
  -45 dBFS), because WebKit's capture, with automatic gain off, is that much
  quieter than the app's: on an iPhone 15 Pro a voice at arm's length stayed
  under the host's -45 dBFS gate and the wave stayed flat. While one runs,
  the host's status does not change the mode.
  - Capture is open only in `starting` and `recording`. Stop in `starting`
    cancels: nothing was heard. Stop in `recording` closes capture at once
    and seals the recording: the samples Swift had accepted before the stop
    are converted, once, and nothing that arrives later is kept. Mic taps in
    `transcribing` do nothing; Cancel still cancels.
  - At `DictationProtocol.maxDictationDuration` it stops as if tapped.
  - No audio within `KeyboardDictationTiming.startupTimeout` (5 s) of the
    tap (a timer that counts only in `starting`), and the web view unable to capture (`captureUnavailable`), end the
    attempt and tear capture down, and then, only if the keyboard is still
    visible and the attempt's field binding still holds, go on as a host tap
    would ("Mic tap"), so the user is never stuck: nothing had been heard.
    If the attempt took a held or standby web view and that capture fails or
    ends in `starting` while the host does not own the microphone, the
    machine retries once (`reopenCapture`) with a fresh web view under the
    same attempt and startup deadline before failing with
    `captureUnavailable`.
  - After the first audio, no well-formed chunk for
    `KeyboardDictationTiming.audioGap` (2 s), a malformed chunk, or a track
    that ends by itself is `captureLost`. These apply only while capture is
    open: the stop that seals the recording cancels the gap timer, and
    later chunks or track events are ignored.
  - No result within `KeyboardDictationTiming.finishTimeout` (120 s) of the
    stop fails it with `transcriptionFailed`.
  - Ends that revoke it at once, in any phase: Cancel; the keyboard hiding
    (`viewWillDisappear`); the host owning the microphone (above).
  - **Every end** (these, a timeout, a failure, a delivered text) first
    marks the attempt ended, so that nothing it started has any effect
    afterwards: a late permission decision is denied, a late media stream
    has its tracks stopped at once, a late audio message is dropped, a late
    timer does nothing, and a late model or transcription result inserts
    nothing and writes nothing to the record. Only then does a fallback or a
    delivery happen. The next attempt uses the engine only after the last
    one's model work has ended.
  - Failures are `KeyboardDictationFailure`: `captureUnavailable`,
    `startupTimeout`, `captureLost` (capture stopped by itself, or the audio
    queue overflowed, after audio arrived), `modelFailed`,
    `transcriptionFailed`, `keyboardDismissed` and `hostTookOver`. The first
    two go to the host as above. A transcript that is empty after
    formatting ends with the outcome `noSpeech` and the keyboard's "No
    speech detected" notice. `captureLost`, `modelFailed` and
    `transcriptionFailed` show the host's words for `interrupted`,
    `modelFailed` and `transcriptionFailed`; the next tap routes afresh. The
    last two show nothing.
- **Capture** (`Keyboard/WebAudioCapture.swift`). A hidden `WKWebView`,
  1×1 pt and fully transparent, made for one dictation (or for the held
  microphone or warm standby below, which a dictation then takes), added to
  the keyboard's view, and removed with its message handler when the
  dictation ends.
  - Its page is one fixed string compiled into the keyboard, loaded with
    `loadHTMLString` under the base URL `https://capture.sorello.invalid/`:
    an `https` origin, so the page is a secure context that may call
    `getUserMedia`, under a reserved top-level domain that never resolves.
    Nothing is interpolated into it, and nothing of the field, the text or
    the settings is ever sent into the web view, beyond which of the four
    fixed pages it is (`CapturePage.html`, where iOS chooses the input;
    `CapturePage.builtInMicrophoneHTML`, chosen at the tap while the shared
    `useBuiltInMicrophone` reads on; `CapturePage.heldMicrophoneHTML`; or
    `CapturePage.standbyHTML`) and, for standby, which fixed start script
    runs (`CapturePage.startBuiltInScript` or
    `CapturePage.startSystemScript`). The only scripts Swift runs in it are
    the fixed `CapturePage.stopScript`, `CapturePage.recordScript`,
    `CapturePage.holdScript`, `CapturePage.startBuiltInScript`,
    `CapturePage.startSystemScript` and `CapturePage.holdBuiltInScript`.
  - **Warm standby.** Spawning a `WKWebView` and its web-content process at
    the tap adds several tenths of a second before capture even begins. So
    once the keyboard has appeared (`viewDidAppear`, so `viewWillAppear`
    never allocates a web view synchronously) and is not hiding, a tap would
    dictate in the keyboard, no in-keyboard dictation is running (so standby
    never competes with transcription at the seal), no held microphone is
    open, and standby has not failed or been released by a memory warning
    since the keyboard appeared (`KeyboardMicrophoneHold.shouldWarmStandby`,
    KeyboardCore; pure, tested), the keyboard loads `CapturePage.standbyHTML`
    ahead of time. Standby never calls `getUserMedia`, creates no audio
    context, touches no microphone and shows no microphone indicator; its
    `mayGrantMicrophone` returns false while idle. At a tap without a held
    capture, the dictation takes the standby web view and runs
    `CapturePage.startBuiltInScript` or `CapturePage.startSystemScript` (at
    once, or as soon as the page finishes loading). If Bluetooth headphones
    appear and a hold opens while standby is open, the hold takes the
    standby web view and runs `CapturePage.holdBuiltInScript` instead of
    making a second web view. A standby web view that fails or terminates
    while idle is closed and not reopened until the keyboard next appears;
    any memory warning (whether or not a dictation runs) also releases an
    idle standby web view until the keyboard next appears. If a dictation
    took a held or standby web view and that capture fails or ends before
    any audio arrives (still in `starting`) while the host does not own the
    microphone, the keyboard closes it, marks that warm path off until the
    keyboard next appears, and the machine retries once (`reopenCapture`)
    with a fresh web view for the same attempt before failing the attempt.
  - **Held microphone.** With Bluetooth headphones connected, iOS records
    from the headphones first and the switch to the iPhone takes most of a
    second (0.74–1.03 s from the tap on an iPhone 15 Pro with AirPods
    Max), so the first words were lost. So while all of these hold, the
    keyboard holds the microphone (`KeyboardMicrophoneHold.shouldHold`,
    KeyboardCore; pure, tested): the keyboard is visible and not hiding, a
    tap would dictate in the keyboard (`KeyboardDictationRoute.decide`,
    read as each pass reads it, from the host's state whenever no
    dictation's capture is open, so also while a dictation transcribes or
    shows its failure), the shared `useBuiltInMicrophone` read on
    when the keyboard appeared (it changes only in the app, while the
    keyboard is hidden), Bluetooth headphones are in the route (the audio session's current
    route has a Bluetooth A2DP, LE or hands-free output; read only, off the
    main thread, when the keyboard appears, at every
    `AVAudioSession.routeChangeNotification`, and at the fallback poll
    while everything else here holds) or left it
    within the last `KeyboardMicrophoneHold.headphonesGrace` (1 s, counted
    from the route change, with a pass when it is over), no
    dictation's capture is open or closed less than
    `KeyboardMicrophoneHold.reopenDelay` (1 s) ago, and, for a hold about
    to open, no other
    app is playing audio (`AVAudioSession.isOtherAudioPlaying`; read
    only, with the route, while headphones are in it), because holding puts the headphones in hands-free mode: music
    or a podcast would pause or drop to call quality as the keyboard
    appears, just for typing. That tap switches at the tap instead. A hold
    already open does not let go when other audio starts, because the held
    page's own WebKit audio may count as another app's, and letting go on
    it could open and close the hold over and over. A dictation that has stopped recording
    and transcribes does not keep the hold off, so the next hold is
    choosing its input while the text is made, and a second dictation
    soon after the first finds it ready. The reopen delay is there because
    WebKit is still tearing the closed capture down, and an app whose
    audio the dictation interrupted may be resuming: a hold opened at once
    could fail on the closing capture, ending holding until the keyboard
    next appears, or keep that music from resuming. The grace is there because each switch to the iPhone's
    microphone sends the output through the iPhone's receiver for about a
    tenth of a second (seen on an iPhone 15 Pro with AirPods Max): a hold
    that let go then opened again and switched again, about once a second.
    Holding opens a capture with
    `CapturePage.heldMicrophoneHTML`, which chooses the input exactly as
    the built-in microphone page does and starts its audio context, but
    makes no audio processing, so holds no samples, until Swift runs
    `CapturePage.recordScript`. Meanwhile iOS shows its microphone
    indicator and the headphones are in hands-free mode. The tap's
    dictation takes the held capture and runs the record script, at once
    or, if the page has not loaded yet, as soon as it has. It records from
    the tap: no audio from before the tap is ever posted. If the record
    script fails, the capture reports `failed`. At the record script, the
    page resumes its audio context if it is not running, and if the page was
    still waiting for a built-in track's label to settle, starts recording
    on it at once while continuing to watch for a rename in the background.
    While held, a
    track WebKit mutes or an audio context iOS interrupts (another app's
    audio, a call, Siri) is reported as `ended`, and so is an ended or muted
    track or an interrupted audio context found at the record script
    (reported directly as `ended`, even while switching): WebKit does not
    bring it back, so the held
    capture would record nothing (seen in TestFlight build 14: music
    started while held, and no tap recorded until the keyboard was
    reopened). Our own in-place switch from headphones to the iPhone never
    reports that loss while held. A muted track while recording is left to
    the audio gap. The hold ends as soon as a condition stops holding, and when
    the held capture reports anything other than audio (`failed`, `ended`,
    or a malformed message), and on any memory warning (whether or not a
    dictation runs), after which the keyboard does not hold again until it
    next appears (so a dictation that took the held capture closes it at
    Stop instead of giving it back). A dictation that took the held capture gives it
    back to the hold when it stops recording (the seal): Swift runs
    `CapturePage.holdScript`, and the page removes its audio processing
    but keeps its track and audio context, so it posts nothing until the
    next record script. The capture is the held one again, and the
    conditions judge it as an open hold. No capture closed, so the reopen
    delay does not apply, and the next tap records from the iPhone at
    once: a hold that closed at the stop and reopened a second later lost
    the first words of a tap made in that second (seen in TestFlight build
    14). Audio the page posted before the hold script ran is dropped while
    held. Each dictation's chunks are numbered from 0: the capture reads
    its messages afresh from each hand-over to a dictation. A tap before
    the hold script has finished takes the capture once it has (WebKit
    delivers the page's messages and the script's completion in order), so
    the last dictation's audio never reaches the next; anything else the
    page reports meanwhile is the waiting dictation's. Every other
    dictation's capture, and every end other than the seal (Cancel, a
    failure, the keyboard hiding), closes, and the hold then opens a new
    one once the conditions hold. The microphone grant to a held capture also
    asks that the host does not own the microphone.
  - The page's Content-Security-Policy is `default-src 'none'` plus only
    what its inline script needs (`'unsafe-inline'`, and `blob:` for a
    worklet if it uses one). Its script uses only `getUserMedia`, Web Audio
    and the one message handler: no `fetch`, XHR, WebSocket, `RTCPeerConnection`,
    `EventSource`, beacon, storage API, frame or window. A host test reads
    the page's source and fails if it names any of those.
  - The navigation delegate allows the initial load only and cancels every
    other navigation, new window and download. The data store is
    `WKWebsiteDataStore.nonPersistent()`.
  - The page calls `getUserMedia` for audio only (mono, echo cancellation,
    noise suppression and automatic gain off). WebKit's capture lets iOS
    choose the input, Bluetooth hands-free included, so headphones would
    otherwise record. The built-in microphone page, once that first request
    is granted, lists the audio inputs (`enumerateDevices`); when the track
    is not the built-in microphone and exactly one input's label names the
    iPhone or the iPad as a word (iOS labels it "iPhone Microphone"), it
    stops that track and asks for that input by its `deviceId`, which makes
    WebKit request it as the preferred input. A track named for the iPhone
    is not yet proof: WebKit names the first track from its list of inputs
    before iOS has settled the route, and renames it a few tenths of a
    second later (seen on an iPhone with Bluetooth headphones: "iPhone
    Microphone" became the headphones about 0.3 s after the grant). While
    recording (`!sorelloHeld`), waiting out that settle window before
    creating audio processing cuts off the start of speech (up to 1.5 s when
    the route is already the iPhone): so when the track already names the
    iPhone, recording starts at once while `enumerateDevices` runs and the
    track's label is watched every `sorelloSettleStep` (100 ms) for up to
    `sorelloSettleLimit` (1.5 s) whenever another input is listed. If the
    label renames to something else during that window, the page switches to
    the iPhone by its `deviceId` and hot-swaps the new stream onto the
    existing audio context and processor, keeping the chunk sequence and
    sample rate continuous; the first few tenths of a second before the
    rename may therefore come from the headset, and nothing is posted while
    the switch itself runs so `audioGap` still bounds a stuck switch. When
    held (`sorelloHeld`), or when the first
    track already names another input, it switches before starting audio
    processing.
    A track that ended before recording starts, in that wait or any other,
    is reported as `ended`, the same as one that ends while recording, and
    nothing is recorded.
    With only the iPhone listed it records at once. With no input matching it
    records with the first track; if the second request fails, it asks
    once more as the first time and records with what that gives. Labels are read only
    inside the page and never posted. The UI delegate grants
    microphone capture only to the main frame of that origin in the web
    view of the dictation currently running (or an active Bluetooth hold),
    and denies the camera and every other request.
  - The page posts the samples in chunks of at most 0.25 s through the one
    message handler. Swift accepts only well-formed chunks of at most that
    size from that web view's main frame, in order, and converts them
    continuously to 16 kHz mono (the engine's rate). At most
    `KeyboardDictationTiming.maxQueuedAudio` (2 s) of accepted audio may
    wait in Swift unconverted; more is `captureLost`. Messages WebKit has
    not yet delivered are WebKit's, and are dropped once the attempt ends.
  - The main thread judges each message on what its text shows
    (`CaptureMessageReader`), and the machine takes it there on its
    arrival: a chunk as its `audio` event, a failure or ended track at
    once. Decoding a chunk's samples, the wave's level and the record's
    input levels, and the conversion run on the pipeline's own queue
    (`KeyboardAudioPipeline`, `KeyboardCaptureAudio`); the main thread hears
    back, in order, each chunk's level (the machine's `level` event, which
    changes only the level shown) and the seal. A chunk whose text proves
    not to be base64 once decoded is malformed then, if capture is still
    open.
  - The recording is kept in memory only, at most `maxDictationDuration` of
    it, and dropped when its dictation ends. Nothing is written to disk. It
    is kept as 16-bit samples (`PCM16`, the page's own precision), half the
    memory of Float, room for all of it set aside at the first chunk so it
    is never copied to grow; the stream is fed it as Float, and a batch
    after a failed stream converts it whole only then, letting the 16-bit
    copy go as it does.
  - Stop and every end stop every track and the audio context, and the web
    view is torn down; iOS's microphone indicator goes with it.
  - The keyboard does not touch the audio session; it only reads the
    current route's outputs for the held microphone.
- **Transcription.** The keyboard's `SpeechEngine` over the app's
  `Model/`, loaded where it lies with no store and checked as the app checks
  it, without hashing ([Transcription](#transcription)), on `.neuralEngine`,
  with an empty dictionary (the entries never leave the app, invariant 7).
  - Loading starts at the tap, beside capture, so preparation overlaps the
    speech. Once the model is ready, a stream (`openStream` with
    `reportsProgress` — so the record can mark `firstChunkDecoded`, with the
    reports' text discarded unread — and `boundsLeadingSilence`, so a long
    silent start does not grow the silence compactor's buffer without bound;
    nothing is retained for a correction) takes the samples heard so far,
    once, and then each converted chunk up to the seal; a stop before the
    model is ready waits for it and finishes against the sealed recording.
    If the stream fails other than by cancellation, the same sealed
    recording is transcribed in one batch, once, after the stream's model
    work has ended (`waitUntilModelWorkEnds`).
  - The text goes through `DictationRules.process` with the options the
    host uses, read from the shared settings, and is inserted like a host
    result, through `TextInsertionFormatter`, with no correction watch (it
    never offers "Add to dictionary": only host results start a watch; a
    tap ends the last dictation's watch, as "Dictation corrections" says).
    Undo last dictation covers it.
  - **Binding.** The tap binds the dictation, by an in-memory id of its
    own, to the field it was made in, only when that field's
    `documentIdentifier` is not nil. A focus change seen at any time
    afterwards ends the binding for good, as for host requests
    ([Results](#results-sharedkeyboardresultsswift-textinsertionformatterswift-pure-tested)).
    A bound text is inserted when the editing side is not busy; an unbound
    one is offered as "Insert last dictation" (the step `offered`). It is
    inserted at most once, and is dropped `resultTTL` after the text was
    made, or when the keyboard hides (the step `dropped`).
  - The record's outcome is written when the text is ready (`text`, or
    `noSpeech`), so a text that waits for the editing side or the chip is
    already a finished record. Its later insertion, offer or drop adds a
    step, and only while the record still has that attempt's id.
  - While one runs, the keyboard still reads host results as before but
    claims and inserts none until it ends; then, once the editing side is
    not busy, results are taken oldest first, and the chip offers the
    newest of either kind (`OfferedChip.newest`; a tie goes to the
    in-keyboard text). The chip acts on the result it showed, by id, and
    does nothing if that one has expired or been taken meanwhile.
  - One `KeyboardSpeech` (and so one `SpeechEngine` and `KeyboardWorkLine`)
    is shared process-wide across `KeyboardViewController` instances for the
    same model directory, coordinated by `KeyboardSpeechCoordinator` and
    `KeyboardSpeechOwnership` (KeyboardCore; pure, tested). App switches
    therefore never prepare two engines at once: once an outgoing controller
    ends or hides, a new controller's tap waits behind that draining work and
    release on the shared work line. The engine stays loaded while a holding
    keyboard instance is visible, so the next dictation starts warm; it is
    released once when the last holding controller hides (a late or repeated
    `hide()` from an outgoing controller never releases an engine another
    controller holds) and on a memory warning while no controller is running
    a dictation (deduplicated across controllers), after any preparation or
    model work has ended; a new one is made only after that. A memory warning
    during a dictation is counted in the record and does not end it: the
    experiment is to see what iOS allows.
- **Record** (`KeyboardDictationRecord`, Shared; pure, tested). The
  keyboard writes `keyboard-dictation.json` (a staged write) at the tap and
  again at every step, so a keyboard that iOS terminates leaves the last step
  it reached. A failed write does not affect the dictation. It holds only
  numbers and fixed names:
  - the attempt's id and the writer's `processID` (random, in memory
    only, naming nothing), the tap's date, the iOS version and whether the
    engine was already loaded (warm) or not (cold);
  - the steps reached (`tapped`, `captureRequested`, `firstAudio`,
    `modelLoading`, `modelReady`, `firstChunkDecoded`, `stopped`,
    `transcribed`, `inserted`, `offered`, `dropped`, `ended`), each with
    milliseconds since the tap (monotonic), the footprint
    (`phys_footprint`) and the memory iOS still allows
    (`os_proc_available_memory`), in MB. `firstChunkDecoded` is the
    stream's first progress report: during recording it marks the first
    chunk the model decoded, a dictation shorter than one chunk may end
    without it (its stop-to-text time measures the elapsed time from Stop
    until the processed result is ready), and a silent recording may
    report it without decoding anything;
  - the keyboard process's peak footprint (the task's
    `ledger_phys_footprint_peak`: the high-water mark of the process's
    lifetime, so a warm attempt may show an earlier attempt's peak, and
    WebKit's capture, which runs in its own process, is not in it) and the
    least memory left seen, sampled at every step and every converted chunk;
  - the audio's seconds and the capture's sample rate; the microphone
    (`captureInput`: `builtIn` or `other`), which the page decides from
    the recorded track's label as it stands at each chunk (whether it
    names the iPhone or the iPad as a word; WebKit may rename the track
    after recording began) and posts with each chunk as one of those two
    fixed words, the record keeping the last, so
    the label never leaves the page: what the page believed it recorded
    from, not iOS's route; the input's loudest
    and typical (median) level, each the RMS of one captured chunk in whole
    dBFS, over the sealed recording; the model's
    preparation milliseconds; stop to text and stop to insertion in
    milliseconds; whether the text came from the stream or the batch;
  - memory warnings seen; the outcome: `text`, `noSpeech`, a failure,
    `cancelled` or `abandoned`, and none while it runs. A record with no
    outcome is unfinished.

  The record is written at each step and, while recording, at most once a
  second when the least memory left or the warnings changed. Only a tap
  starts a record with a new attempt id. Every other write (a step, an
  outcome, a later insertion, offer or drop) first reads the record and
  replaces it only if it still holds that attempt's id and is not
  `abandoned` (once marked, no write for that attempt replaces it), and an
  `abandoned` rewrite only if it is still unfinished. The read and the rename are not
  locked against another keyboard process: only one keyboard is visible
  at a time, so losing a write needs a suspended keyboard to wake and
  write in that instant, and the cost is one record. The steps and figures
  of an `abandoned` record are those of the last write that succeeded, so
  a step whose write failed does not show. Decoding takes a missing
  field as unknown. Never audio, text, or anything about the field or the
  app. Each
  in-keyboard dictation overwrites it; nothing else removes it. Its staging
  files are named `.staging-kd-<UUID>.tmp`; the host's launch sweep leaves
  them, and the age sweep removes them after `resultTTL`. The app shows it
  in Diagnostics. An `abandoned` record says only that its keyboard process
  stopped writing during that step; whether iOS ended it for its memory is
  for iOS's own logs (Settings → Privacy & Security → Analytics & Improvements → Analytics Data) to say.
- **Switch.** `keyboardDictationEnabled`, on by default, is "Dictate in the
  keyboard" in Diagnostics; the keyboard reads it when it appears.

### Top row

`DictationBarView` (SwiftUI) renders `KeyboardDictationClient.state`, the
candidate strip, punctuation actions and correction offers. The bar sees
which punctuation actions are available, never the selection itself. It reports its controls' frames to the key area, which takes
every other point of the bar
([Reach and touch regions](#reach-and-touch-regions)).

- **Right: the island** (`sorello.mic`), the dictation control: a dark pill in
  the spirit of the Dynamic Island, whose parts go where `IslandLayout`
  puts them (pure, tested), its right end always at the bar's trailing
  padding.
  - **Start** (idle, errors, and where dictation cannot run): the compact
    island, the ring mark beside "Start", as wide as its label needs and
    never narrower than 2.4 times its height. The mark is always the
    brand's, its state dot aurora; the session shows in that dot's motion
    (`SessionDot`, `SessionMark`; an amber dot for "no session" makes the
    logo look worse, and iOS's own orange microphone dot means a session is
    on). It is a quiet cue, not the primary signal
    (iOS's microphone indicator and the Live Activity say a session is on),
    so it errs towards subtle:
    - **A session ready: a heartbeat.** A soft aurora ring ripples out from
      the dot's edge, 3.5 pt beyond it over 1 s, ease-out, fading from 0.6
      opacity, then rests; every 3 s, the first 0.4 s after the mark
      appears (`SessionDot.Heartbeat`, every constant in one place). It is
      drawn beneath the mark's white dots, so it passes behind the one
      nearest the state dot, and it stays inside Start's pill.
      `HeartbeatRingView` runs each ripple as a Core Animation group at
      most 30 frames a second, started by a main-thread timer once per
      period, only while it is in a window, so between ripples nothing
      animates (a repeating group spanning the rest keeps the render server
      compositing: about 9% of a core on the simulator, against about 4%
      this way; the keyboard process itself idles at about 1%, measured over
      10 s).
    - **Its model preparing:** breathing (its opacity down to 35% and back
      every 1.2 s), no heartbeat.
    - **No session, or dictation cannot run here:** the same dot, still.
    - **Reduce Motion:** nothing moves, so the dot is lit while a session
      is on (ready or preparing) and unlit while none is: a dim grey dot
      of the same size and place (`BrandPalette.unlitDot`, like an LED that
      is off). It is not a hollow grey ring: at phone size a ring's hole
      nearly closes and it reads as a degree sign.
    - **The menu open:** Start's dot, dimmed behind the card, holds still,
      lit or unlit as it is, so only the menu's mark moves; two rings, each
      timed from its own arrival, beat out of step.
    - Colour does not carry the state, so Differentiate Without Colour
      needs no case of its own. The unlit dot reads at 3:1 on the island.
      The dot changes with a 0.2 s cross-fade.
    No dot leads the middle: beside Start's own dot it would make two.
  - **Start without a session** (`hostUnavailable`) stays Start: the tap
    pops the dot once, plays the press haptic and asks iOS to open
    Sorello. While the request it bounced has not reached the host, the
    keyboard shows Start (`KeyboardPresenter.shownMode`), so a decline
    leaves Start at once (rather than the dimmed recording form for about
    15 s) and a second tap bounces again; when the user accepts, the host
    admits the request and the recording shows as usual.
  - **Recording.** A tap on Start grows the island towards the bar's middle
    with a spring, and the whole island is Stop: the wave ([Keyboard look](#keyboard-look)),
    the elapsed time and a stop glyph. It stays under half the bar: as wide as
    leaves Cancel, beside it, in the bar's right half, and no wider than
    200 pt (`IslandLayout.expandedWidth`: 147 pt on a 375 pt phone, 161 pt
    on the 402 pt Pro, 200 pt in landscape). Starting and recording are one
    view: while starting the wave's row is dimmed and the time's place is
    kept, so nothing in the island moves when the recording begins.
    VoiceOver hears the mode and the time in the island's value, and "Model
    loading" after them while the host still prepares the model
    (`KeyboardMessages.islandAccessibilityValue`).
  - **The wait** (transcribing, waiting for the model): Stop contracts it
    into a pill exactly Start's width, 10 to 12 dots on a phone, holding
    only a cool shimmer, which takes no taps; the landing changes only what
    it holds, never its width. No words name the wait; the shimmer says it
    is busy, and VoiceOver hears "Transcribing" or "Preparing model" from
    the island's label (`KeyboardMessages.capsuleAccessibilityLabel`). When
    the transcript lands it opens back into Start, and Undo arrives in the
    middle.
  - **Cancel** (`sorello.cancel`), a small circle (32 pt; 26 pt in landscape),
    shows from starting until the transcript arrives, beside the island in
    the bar's right half, in reach of a right thumb (the left half
    left-handed), a 12 pt gap from it: Cancel discards the dictation, so a
    near miss for Stop must not reach it. Starting and recording are one
    form, so it never moves while a thumb may be aiming at it. At Stop it
    slides in with the contracting island, in the same spring, to the same
    12 pt gap beside the wait's pill, and stays there through the wait. It
    slides into what was Stop a moment before, so for 0.45 s after the
    recording ends (a tap on Stop, or the host's five-minute cap) it
    ignores taps and the island's former area takes none
    ([Reach and touch regions](#reach-and-touch-regions)). Its tap area is
    44 pt wide and never reaches into the keys.
  - **Cancel buds off the island.** The × is drawn as a bud of the island,
    in its fill, edge and ink (`IslandBud`, `IslandBodyView`): the island,
    the bud and the neck
    joining them are one body with one outline. At Start the bud swells out
    of the island's end that faces the middle (the left; the right
    left-handed), joined by a metaball neck that thins to nothing as the gap
    opens to 9 pt, under Cancel's 12 pt gap, so it pinches free (within
    0.3 s) and never rests joined; its × fades in as it parts. It lags the
    island a touch (spring 0.34 s, damping 0.74) and overshoots by a few
    points, never into the middle. At Stop it slides with the island in
    the island's spring, keeping its gap. When the text lands and Undo
    arrives for it (only when this keyboard put in the very dictation the
    island showed, by its request, `KeyboardViewState.lastInsertedRequestID`
    against `IslandBud.Shown`, which the bar feeds from its first appearance,
    so also for a dictation it first saw midway, back from Sorello: an
    earlier dictation's Undo keeps its chip; `IslandBud.target`) it
    travels to Undo's place, its leading edge first (0.28 s,
    0.76) and the trailing edge 0.02 s later and softer (0.34 s, 0.82), so
    it stretches on the way and gathers into the chip; the × fades in
    0.08 s and Undo's symbol and words fade in from 0.2 s; within under a
    pixel of the chip it hands over to the real chip. Both draw the outline
    outside the fill so the edge stays put. The real chip stays hidden
    until then, and fades over it in 0.1 s. With no text (nothing heard,
    an error), on Cancel, or with the menu open, the island takes it back:
    its × fades in 0.06 s and it slips into the island's end. A change the
    bar does not animate (a turn, the hand) places it, on Undo's new place
    if it was on its way there; a press dims its × and, without Reduce
    Motion, shrinks it a little. Reduce Motion turned on midway settles
    everything at once (`IslandBud.Model.settle`). Reduce Motion
    places everything and cross-fades it in 0.15 s, as the island's
    content. Every timing is in `IslandBud.Motion`; the island's drawn pill
    and SwiftUI's island content share its spring
    (`DictationBarView.islandSpring`), so they keep step. It is drawn with
    Core Animation from a display link that runs only while something
    moves; what takes taps is unchanged (`IslandLayout`), Cancel's button
    drawing nothing itself.
  - **A voice note** (`voiceNote`): the island is Stop note in Start's place,
    compact and as wide as its label needs: a stop glyph towards the bar's
    middle and "Stop note" (mirrored left-handed, as Start). The middle says
    "Voice note recording", or "Voice note starting" while it prepares, in the
    status line's plain ink; Undo and "Insert last" may still show, in its place.
    A tap stops the note ([Keyboard extension](#keyboard-extension-keyboard),
    Stop note) and the bar returns to Start once the host reports the note
    saving, so a dictation can start. VoiceOver hears "Stop voice note", with
    "Recording note, 5 minutes" or "Note starting" as its value.
  - What it holds for a mode is `CapsuleContent`, its form `IslandForm`
    (from `CapsuleStyle`). It is never replaced by the candidate strip, the
    chips or a notice. When dictation cannot run here (no Full Access,
    configuration, versions), Start is dimmed and explains why.
- **Left-handed** (`SorelloSettings.leftHanded`, "Left-handed" on Home,
  off by default; for accessibility): every part of the bar is reflected
  across its middle (`IslandLayout(leftHanded:)`): Start and the island at
  the bar's left end, growing rightwards; Cancel on the island's right, in a
  left thumb's reach; the menu button at the right end; the middle between,
  its content starting beside the menu button (`IslandLayout.middleStart`,
  `leftToRight(fromMenu:)`): Undo, then "Insert last", then the status
  line, from the right, a true mirror. Inside, the recording's order is
  mirrored too (the stop glyph, the time, then the wave, which settles into
  the mark's dot beside the time and moves away from it), so the stop glyph
  stays at the bar's edge, under the thumb and away from Cancel; kept in
  order it would sit beside Cancel. Start is mirrored too: the word "Start",
  then its ring, itself a mirror image, which opens the mirrored way
  ([Keyboard look](#keyboard-look), "The opening"); the menu's mark is not.
  The keys, suggestions, menu card and everything else stay as they are.
  Every rule of the bar holds mirrored, and off the layout is exactly the
  right-handed one (`DictationIslandTests`). The keyboard reads it when it
  appears.
- **Left** (right, left-handed): a menu button (`sorello.menu`) that opens a panel over the key area
  with the session status, "Open Sorello", the trackpad
  tip with the field's text width ("Full width" or "Chat bubble",
  [Field profiles](#field-profiles)), and details of anything that keeps
  dictation from working. The open menu is one calm layer (`MenuCover`): the
  keys and the bar's controls other than the menu button fade alike to 35%,
  the bar's middle goes (the card says the same), and the system backdrop is
  never tinted (a tint over the keyboard's area shows a seam under the band
  iOS draws above it). The card lies over the keys with none peeking out: it
  reaches up to 2 pt past their outer edges (clamped to the key area when
  `sideMargin` or `bottomPadding` is smaller, as on iPhone Duo folded portrait
  and iOS 27 regular Face ID portrait), its corners rounded to the keys' own
  radius plus that, over the three rows above the bottom row when its
  content fits there, otherwise over all four. Content shorter than the card
  spreads to fill it (`MenuCover.dividerSpace`; otherwise about 45 pt of
  empty card sits under the width choice at the default size): the space
  left over goes half above and half below the divider, so the session part
  sits at the card's top and the tip with its choice at its bottom. The tip
  reads "Hold space to move the cursor. If it lands on the wrong line,
  switch this field to:" (a bare "Wrong line?" does not say what lands
  there). Its text follows Dynamic Type,
  the text-width choice included (two segments, stacked when they do not fit
  side by side), and reads at WCAG AA (4.5:1 or
  better) in light and dark mode (`MenuPalette`: a white card in light
  mode, a dark grey one in dark mode, "Open Sorello" and the session line's
  state dot in the brand's accent, `BrandPalette.link`). When it does not fit (landscape, the largest sizes) it
  scrolls inside its rounded corners. At the accessibility sizes the actions
  come first ("Open Sorello", then the text-width choice), then the
  session status and the tip, which points above
  (`KeyboardMessages.menuItems`), so the first screen is never all status.
  The session line keeps the time left ("Session ends in 5 min if idle",
  which the bar shows only as Start's dot); its ring mark is ink with the
  accent's state dot, like every other mark (`MenuPalette.markLine`, `markDot`),
  and shows the session as Start's does: the same `SessionMark` from the
  same state, heartbeat, breathing, still or (with Reduce Motion) unlit in
  the card's grey (`MenuPalette.unlitDot`). A tap outside the panel's card,
  or on the button, closes it.
- **Middle:** chips for Undo (`sorello.undo`) and "Insert last dictation"
  (`sorello.insertLast`) when there is something to act on (neither while a
  dictation is in progress), otherwise a one-line status (`BarStatus`).
  Words only where they earn their space.
  - **Words:** what the user must act on (Full Access, a broken install,
    versions, "Open Sorello to start a session" after the launcher
    failed or the user declined iOS's prompt), a voice note holding the
    microphone, an error (why a dictation
    was lost; the microphone permission), a model that cannot load
    ("Model failed to load", "Model missing"), and a notice. An error or a
    state that keeps dictation from working leads its line with an ember
    warning symbol.
  - **Nothing:** what the island's motion or Start's dot already says:
    the session line ("Session ends in 5 min if idle", "Session on"),
    "Model loads when you dictate", "Preparing model…" idle and in the
    wait, "Transcribing…", the cold start's "Model loading" while
    recording, and "Start opens Sorello" (or nothing about opening, when
    Start would dictate in the keyboard).
  - **VoiceOver** still hears every state in words: what the bar no longer
    shows is the island's value (`KeyboardMessages.spokenStatus`), on Start
    "Session ends in 5 min if idle" (". Model loads when you dictate"),
    "Preparing model. Session ends in 5 min if idle", "No session. Start
    opens Sorello" (just "No session" when Start would dictate in the
    keyboard, [In-keyboard dictation](#in-keyboard-dictation-experiment));
    while recording "Recording, 5 seconds. Model
    loading"; the wait from the label.

  | State | The bar shows | VoiceOver |
  | --- | --- | --- |
  | Ready, session on | Start, heartbeat (lit with Reduce Motion) | "Start dictation, Session ends in N min if idle" |
  | Ready, model released | Start, heartbeat (lit) | "…if idle. Model loads when you dictate" |
  | Model preparing (idle) | Start, dot breathing (lit) | "Start dictation, Preparing model. Session ends in N min if idle" |
  | No session | Start, dot still (unlit) | "Start dictation, No session. Start opens Sorello" ("Start dictation, No session" when Start dictates in the keyboard) |
  | No session, launcher failed or declined | Start, dot still (unlit); "Open Sorello to start a session" | the middle's words |
  | Starting | dimmed recording row | "Stop dictation, Starting" |
  | Recording | the wave and time | "Stop dictation, Recording, 5 seconds" (". Model loading") |
  | Transcribing, waiting for the model | the shimmer pill | "Transcribing", "Preparing model" |
  | Voice note preparing or recording | Stop note; "Voice note starting" or "Voice note recording" | "Stop voice note, Recording note, 5 minutes" |
  | Error | ember triangle and its words | the middle's words |
  | Model failed or missing | Start's dot as above; triangle and words | the middle's words |
  | No Full Access, configuration, versions | Start dimmed, dot still (unlit); triangle and words | the middle's words |

  Where it is depends on the island's form (`IslandLayout`): beside Start;
  while a dictation runs (starting, recording, the wait) between the menu
  and Cancel. Its content starts beside the menu button, in either hand. While a dictation runs it holds only plain
  text that invites no tap (a notice, "Open Sorello to start a
  session"); beside Cancel such text may take two lines. The candidate
  strip, after a swipe ([Swipe typing](#swipe-typing)) or a commit key,
  while a word is typed, or with the next words after a space
  ([Word autocorrect](#word-autocorrect)), or with the emoji an emoji
  search finds ([Emoji search](#emoji-search)), replaces the chips while it
  shows. The "Never correct" chip after an autocorrect revert replaces both
  while it shows ([Word autocorrect](#word-autocorrect)), and so, below it,
  does the "Add to dictionary" chip after a fix to a dictated word
  ([Dictation corrections](#dictation-corrections)). None covers
  dictation's own UI (`BarMiddleContent`): while a dictation is starting,
  recording, transcribing or waiting for the model, while a notice is up,
  or while its Undo chip shows, the middle stays dictation's. See also
  [Punctuation in the top row](#punctuation-in-the-top-row).
- The status line describes and never instructs (a tap on it types the
  top-row key under it). Its ink is the system's secondary text in dark
  mode (about 6:1); on the light keyboard, where that measures 3.1:1
  (#7E7F85 on #E1E3E7), it is the menu's
  secondary grey (`BrandPalette.statusInk`), 4.6:1 or better on the
  backdrop, deeper with Increase Contrast, and well short of the
  candidates' black. The menu names the session's end in the Live
  Activity's spoken words: "Session ends in N min if idle", to the nearest
  minute (never under one), so it agrees with the activity's countdown
  ("4:58" is 5 min). Bar text grows with Dynamic Type up to
  what one line of the fixed-height bar holds, and shrinks at most to 85%.
- The space bar is blank.
- While the trackpad runs, the top row fades to 30% opacity and the key caps
  go blank.
- **Appearance and accessibility.** The keyboard follows its window's
  traits, which iOS keeps with the host's keyboard backdrop: dark in an app
  that is always dark (Sorello) under a light system, and live switches
  included. `keyboardAppearance` is never pinned. The proxy reports the
  host's appearance as of its last traits, so a host that missed a switch in
  the background (Sorello in front with the keyboard up, dark to light,
  back to Messages) still reports `.dark` while its backdrop is light; dark
  keys pinned from it sit on light glass (simulator, iOS 26.4). Bold Text
  makes key captions and bar text bold; Increase Contrast gives the keys a
  lighter fill in dark mode and a visible edge, a full-point edge on the
  dark island, and deepens the light keyboard's accents further; Reduce
  Motion drops the bar's press shrink, the island's spring (it takes each
  form at once, cross-faded in 0.15 s), the ring's opening (Start hands
  over to the recording, cross-faded), Cancel's budding and travel to Undo
  (it is simply there, cross-faded), the chips' spring, the pill's glide,
  the wave's motion and smoothing (the row stands still at each level),
  the shimmer's sweep and the dot's breathing; key-press highlights stay.

### Keyboard look

The keys stay as calm as Apple's: one neutral fill, no colour on letters.
Every control is monochrome (aurora buttons are very bright and jarring; the
brand colours are for accents). Sorello's colours
(`BrandPalette`, the app's `Theme`: aurora #6DFFA8, glacier #67E8F9, ember
#F5C66B) mark only small things that show a state: aurora for the mark's
dot (always on Start, with the session's heartbeat, and the dot the wave
settles into) and the menu's link, glacier for the wait's shimmer alone,
ember for an error's symbol (never a dot; with Reduce Motion no session is
the dot unlit, a neutral grey). On the light keyboard aurora and ember are
too pale on the backdrop,
so there they take deeper variants of the same hues; on the island, dark in
both modes, they stay bright. The contract (`KeyboardLookTests`), in light
and dark mode, with and without Increase Contrast, against the backdrop
measured on iOS 26.4: ink on every fill 4.5:1 or better; every fill 3:1
against the backdrop, or an edge that is. Key edges are 0.5 pt, a full point
with Increase Contrast. Fills, inks, edges, the candidate pill and the
swipe trace are grey. Accents on the backdrop and on the island (Start's
aurora dot included) reach 3:1 or better. The unlit dot is a dimmer grey.
The highlighted candidate's text reaches 4.5:1 on its pill.

- **The island** (Start, the recording, the wait) is near-black (#09090A)
  with white text on the dark keyboard, darker than the backdrop like the
  Dynamic Island on a dark screen. On the light keyboard it is graphite
  (#2B2B2E) with a darker outline (#141417, black with Increase Contrast).
  The outline around the island and Cancel is 1 pt, or 1.5 pt
  with Increase Contrast. The app's dictation pills and the keyboard's
  Undo and Insert last dictation chips use the same weight. Start carries
  the ring mark (`RingMark`, below), 19 pt across, its seven dots white and its state
  dot aurora, with the session in that dot's motion
  ([Top row](#top-row)). Start is dimmed to 45% where dictation cannot
  run here.
- **The ring mark** (`RingMark`, pure, tested): eight dots on a ring, drawn
  as a vector. It is the one mark the app draws inside itself: on Home and
  in onboarding, on the keyboard's Start and in its menu, and in the Live
  Activity. It is not the app icon's mark, which is Sorello's row of dots.
  - On a square 27 units across, the ring is centred and 9.3 units in
    radius. Angles run round it from its bottom, up its right side.
  - The **state dot**, 3.1 units in radius, is at 327°, so a little left of
    the bottom. It carries the state's colour and is always the largest.
    It is the dot the session shows in: the heartbeat's ring grows out of
    it, it breathes, and it is the dot that is unlit.
  - Seven **white dots**, each 2.05 units in radius, follow it 42° apart, at
    285°, 243°, 201°, 159°, 117°, 75° and 33°. They are the surface's ink
    at 80%. The ring is open at the bottom: 66° lie between the last white
    dot and the state dot.
  - It is fitted to a box by scaling the square to the box's shorter side
    and centring it. It has one weight at every size and is never
    distorted. No two dots touch, at rest or in motion: the state dot's pop
    on Start and its swell in the Live Activity both stay clear of the
    white dot beside it.
  - Blended with the surface, the white dots keep 3:1 against the island
    and against the menu's card, in every mode (`KeyboardLookTests`).
  - The state dot is drawn above the white dots, and the heartbeat's ring
    beneath them.
- **The opening** (its geometry in `RingOpening`, pure and tested; its
  drawing checked in the keyboard): when a dictation starts, Start's ring
  opens into the recording's row. The ring's dots are not
  swapped for the row's: they become them. The eight dots are beads on one
  string with the state dot at its head, and for 0.65 s, eased in and out,
  the string goes from the ring to the wave's calm row:
  - At its first moment the string is the ring, dot for dot as Start draws
    it. The state dot becomes the wave's mark. The seven white dots
    become the nearest seven dots of the resting ribbon. The others
    join in sequence as the ring opens, with the same size, colour and
    spacing as the resting ribbon by the last frame. In an
    island too narrow for seven dots, Start hands over to the recording
    as it does with Reduce Motion.
  - The string is a row, a run-out and a dip. The row lies along a level
    that lifts from the ring's bottom to the island's middle line in the
    first third (by 0.35 of the eased progress). At first the ring turns
    in place, so its dots run out of its bottom and away along the row
    towards the island's growing end; what is left of it becomes a dip
    below the lifted row.
  - The state dot comes over the top of the ring and down to the row's end,
    where the wave will have it, and stays there. What is left of the ring
    hangs beside it as a dip: an arc whose radius grows to 2.6 times the
    ring's, so the dip widens, grows shallow and is pulled flat.
  - The run-out joins the dip's bottom to the row without a kink: it leaves
    the bottom bending as the dip bends, eases through straight into a
    gentle opposite bend, and meets the row level and straight.
  - The white dots stay close to the ring's spacing while the ring first
    turns and take the row's by the end (with the square of the eased
    progress), so the last of them is never pushed across the ring's opening
    into the state dot. Their size and strength go from the mark's to the
    row's at rest. The other dots join behind the seventh at the resting
    row's spacing and brighten over the second half.
  - Every bead stays inside the island and clear of its neighbours.
    The state dot moves without a jump.
  - "Start" leaves by its quick fade as the opening begins, and the stop
    glyph arrives as it did. The time arrives when the recording begins, but
    not before the state dot is over the top of the ring (an eased progress
    of 0.45): until then the ring stands where the time will be. The island
    grows by its own spring and clips what it has not yet grown over.
  - If the recording begins before the opening ends, the opening finishes on
    the calm row, and the row shows the voice from that moment on. It begins
    calm: what was said during the opening is not drawn, so the row never
    jumps into a shape. Any other change (Stop, Cancel, an error) ends the
    opening at once.
  - Left-handed, the opening is the mirror image, as the wave is, and so is
    Start's ring on that keyboard. The mark is mirrored nowhere else.
  - With Reduce Motion there is no opening: Start hands over to the
    recording as before.
  - Returning to Start is unchanged: the ring arrives with Start's
    contents.
  - One `DotFieldView` draws the opening through the live ribbon, so
    no dot blinks. Its display link runs for the opening and stops unless
    the wave is live.
- **The recording wave** shares `SpeakingRibbon` with the Mac pill and
  the app's `IslandWave`. At rest the dots are 2.8 pt across with gaps of at least
  1.7 pt. The row shades from cool white to aurora. Speech folds it into a ribbon. The
  newest sound appears beside the separate state dot, which swells with
  the current level. Each fold and its highlight travel left in 0.75 s
  (`DotWave.span`), mirrored left-handed. Both tips move with the strip
  and keep about half its depth. The dots dim where they overlap at a
  crest to preserve the shading. One end bows out along the capsule,
  using 4 pt of the padding. The other curves around the state dot.
  Both curves mirror left-handed. The opening lands on the same row of circles
  as silence (`SpeakingRibbon.rest`).
  - The host's meter (`LevelMeter`, `DictationSampleBuffer`) falls in about
    0.2 s (release 0.55 a 100 ms buffer). The window follows the speaker: a
    fixed window (-55 to -12 dBFS, tuned on `say`'s loud voice) leaves a
    quiet phrase at -32 dBFS flat, and a real voice at arm's length often
    sits at -35 to -25. Its
    top is the recording's recent loudest 100 ms (a peak that holds 1.2 s,
    then sinks 6 dB a second, never below -30 dBFS); its bottom is 27 dB
    under that, never below an absolute noise gate at -45 dBFS. Soft,
    normal and loud speakers (-32, -22, -12 dBFS) all reach the top on
    their syllables and dip between them; a quiet room (-55 to -50 dBFS)
    stays at 0; one loud moment shrinks the next words for a moment, as a
    louder word should, and they look active again within 3 s. Measured on
    the simulator with one invented sentence scaled to the three levels,
    room noise between phrases. The app's level bars use it too and follow
    a soft voice the same way.
  - The keyboard follows it quickly both ways (`DotWave.LevelFollower`:
    25 ms up, 90 ms down) and records it every frame
    into a trace (`DotWave.Trace`), read back softened by a 60 ms
    Gaussian, so levels that arrive ten times a second draw a smooth row
    and no dot jumps between frames. The row reads the trace 45 ms ago at
    its newest end (`DotWave.readDelay`), so the softening has samples on
    both sides there too (read at the newest moment, the dot beside the
    mark's jumps as each level arrives).
  - `DotWave.voice` gives zero through 0.15 and raises the remaining
    normalized range to the power 1.5. The state dot follows that curve.
    The ribbon opens each fold using the smoothed level at that point.
    Older samples shape the fold without keeping it open. The circles
    rest through 0.42 and open smoothly between 0.42 and 0.56. At steady
    levels of 0.56 and above the ribbon has the same full shape as the
    Mac's. After 0.12 s of quiet the preceding sound starts to fade.
    After 0.5 s of quiet in the smoothed trace, that sound stays gone
    even if another word starts.
  - Measured on the simulator: a new level reaches the wave every 100 ms
    (9.9 Hz, p90 101 ms, worst 168 ms), from the host's status
    notifications; the host's 100 ms capture buffers set that rate, so a
    faster status rate would add nothing and the host's rate is unchanged.
    The synthetic voice is evenly loud. A real voice has a wider spread
    within a phrase than the scaled `say` sentence. At the meter's lowest
    peak, steady sounds below about -39 dBFS in the host or -54 dBFS in
    keyboard capture leave the ribbon at rest. A louder room can still move it.
  With Reduce Motion the row stands still at each level. The Live
  Activity's strip keeps its coarse, still row (`DotWave.stillLift`).
- **The wait's shimmer** (`DotWave.shimmer`): the coarse row at rest, in a
  cool glacier white, with a brighter, larger spot sweeping along it every
  1.1 s (`DotWave.shimmerPeriod`).
- **Drawing** (`DotFieldView`): the opening and ribbon share a single
  Core Animation layer drawn by `RibbonDrawing` in Core Graphics. The
  state dot and shimmer keep their individual layers. Every change of
  size, level or colour draws a frame at once, and a `CADisplayLink` moves
  the dots only while the view is in a window, shown and animating (the
  live wave, the shimmer), at most 60 frames a second; it stops when the
  view leaves its window. Neither is drawn in a SwiftUI `Canvas` inside
  `TimelineView(.animation)`: in some keyboard processes that draws nothing
  for the rest of the process (not reliably reproduced, cause not pinned
  down). Left-handed, the wave's dots are drawn mirrored. The layer
  keeps its bitmap while the dots, bounds and scale stay the same.
  On an iPhone 17 simulator running iOS 26.5, an optimized host showing
  the keyboard and feeding synthetic levels at 10 Hz used a median 16%
  of one core during recording (18 one-second windows across three runs,
  5–27%). This includes the host and keys. Extension cost on a phone
  remains unmeasured.
- **Action return keys** (send, go, search, and the others Apple tints) and
  **caps lock** take the accent: the label colour's side, a light grey key
  (#E6E6E8) with a dark caption on the dark keyboard and the island's
  graphite with a white caption on the light one, as Apple marks a locked
  shift; a plain or disabled Return stays neutral, and shift once shows only
  the filled arrow. The press-and-hold alternates highlight their pick in
  the accent.
- **The highlighted candidate** (the one Space puts in) sits on a neutral
  pill: a soft white veil (14%) with a faint white edge on the dark
  keyboard, the keys' white with a thin grey edge on the light one. When
  the pick moves within the same strip the pill glides to it (0.18 s); the
  words never animate.
- **Chips**: Undo and "Insert last" are capsules in the island's fill,
  edge and ink (Cancel's × becomes Undo, so it looks like the island;
  "Insert last" matches Undo beside it), their symbol a little
  heavier. "Never correct" is a key-coloured capsule with a faint
  shadow, its symbol in the label colour. The emoji jump bar's shown category is the label colour, the
  others secondary.
- **The swipe trace** is the label colour's grey, fading towards its tail
  ([Swipe typing](#swipe-typing)), 3:1 at the finger against the keys it
  crosses as well as the backdrop (white at 72%, 80% with Increase
  Contrast, on the dark keyboard; a fainter trace is nearly invisible on
  the grey keys).
- **Motion** is quick and never delays a tap: the island grows and shrinks
  with a spring (response 0.26 s, damping 0.88; the grow is about 0.2 s).
  At every change of form what leaves goes first, in 0.06 s, and what
  arrives follows after it (`DictationBarView.handover`): the idle line
  before the island grows and Cancel buds out, and the wait's shimmer before
  Undo and Start. One change is not a handover: when a dictation starts,
  Start's ring opens into the recording's row ("The opening", above), while
  "Start" leaves and the time and the stop glyph arrive as said. A press
  dims what the island holds;
  a tap on Start without a session also pops its dot once (a quick spring to
  1.4 times and back). The chips arrive with a short spring from a little
  smaller; Undo, after a dictation, arrives as Cancel's bud.
  The middle cross-fades when what it holds changes (the strip coming or
  going), never as its words change. Nothing animates while idle but
  Start's dot breathing while the model prepares. Nothing slow runs on Start's first frames: the
  intent's Darwin notification is posted after the frame that starts the
  grow, and a process's first live timer text (about 55 ms to resolve,
  profiled on the simulator) is resolved hidden while Start is idle.
  Reduce Motion: [Top row](#top-row), appearance and accessibility.
- The keyboard draws no backdrop of its own and no glass
  ([Touchable backgrounds](#keyboard-extension-keyboard)).

## Keyboard core (KeyboardCore/)

Everything here is Foundation-only (plus Accelerate for the tap and word
models and the in-keyboard dictation's audio), pure where possible, and tested on the Mac through the same entry points the UIKit layer calls. Context read from the
proxy (`documentContextBeforeInput`, `documentContextAfterInput`,
`documentIdentifier`, selection for punctuation) is held in memory only, never
stored, logged or transmitted, and dropped when the operation ends or the
keyboard hides.

### Layout and keys (KeyboardLayout, KeyTouchModel)

- **Key caps and geometry** (`KeyboardMetrics`, `KeyboardLayout`, `KeyCapView`):
  every key matches Apple's iOS 26/27 system keyboard in size, shape and screen
  position across portrait and landscape, iOS 26 and iOS 27, Home-button, Face
  ID (including downsampled mini and large-format phones), and iPhone Duo
  (folded and unfolded):
  - **Shape:** flat key caps with no drop shadow (matching iOS 26/27 Liquid
    Glass keys in light and dark mode) and `KeyboardMetrics.keyCornerRadius`
    (8.0 pt) continuous corners. Callouts and press-and-hold alternate bubbles
    keep their floating shadows.
  - **Horizontal 10-pitch grid:** all ten top-row keys span
    `width - 2 * sideMargin` with `keyGap` between them (6 pt on standard
    iPhones and iPhone Duo folded portrait; 7, 9 and 10 pt on iPhone Duo
    folded landscape, unfolded portrait and unfolded landscape). `pitch =
    letterWidth + keyGap`, so `10 * pitch = bandWidth + keyGap`. Row 1 letters
    (`a–l`) sit half a pitch in; row 2 letters (`z–m`) sit 1.5 pitches in, and
    the five punctuation keys on `123` / `#+=` share that exact `z–m` span.
    Shift, `#+=` and Delete are `1.25 * pitch - 4` in standard portrait and
    `1.30 * pitch - keyGap` in standard landscape and on iPhone Duo. Standard
    phone portrait and iPad (full-width or floating) use `sideMargin = 6.5` pt
    with no host-inset subtraction; where iOS horizontally insets the
    extension's view (Face ID landscape targeting 79 pt screen margins for
    `< 414` pt phones and 121 pt for `>= 414` pt phones with a 4 pt floor, and
    iPhone Duo), `sideMargin` subtracts the host inset so keys land at Apple's
    exact screen X coordinates; `KeyAreaView` snaps key edges to the display
    pixel grid.
  - **Vertical metrics and OS differences:** iOS 27 rules apply to
    `osMajorVersion >= 27`. Home-button iPhones (`<= 375 × 667`, detected from
    screen size rather than `needsInputModeSwitchKey`) use 42 pt keys with
    12 pt gaps in portrait (216 pt key area, 8 pt top / 4 pt bottom padding)
    and 32 pt keys with 8 pt gaps and 72 pt screen margins in landscape (161 pt
    key area, 5 pt top / 4 pt bottom padding) on both iOS 26 and iOS 27.
    Regular Face ID iPhones (`< 414` pt portrait width) use 43 pt keys with
    11 pt gaps (8 pt top padding; 216 pt with 3 pt bottom padding on iOS 26,
    matching Apple's 78 pt from screen bottom; 213 pt with 0 pt bottom padding
    on iOS 27, the lowest unclipped position above iOS 27's 75 pt
    custom-keyboard bottom dock, 4 pt above Apple's 71 pt system dock);
    downsampled mini displays (`nativeScale / scale < 0.99`, iPhone 12/13
    mini) use 45.5 pt keys with 10.75 pt gaps (8 pt top, 3 / 0 pt bottom);
    large Face ID iPhones (`>= 414` pt portrait width) use 45 pt keys with
    11 pt gaps (8 pt top; 226 pt with 5 pt bottom padding on iOS 26, 228 pt
    with 7 pt bottom padding on iOS 27). Face ID landscape uses 5 pt top
    padding, 27.33 pt keys with 8 pt gaps and 4 pt bottom padding on iOS 26
    (142.33 pt key area, 25 pt from screen bottom) and 32 pt keys with 8 pt
    gaps and 2 pt bottom padding on iOS 27 (159 pt key area, 22 pt from screen
    bottom), scaled up on downsampled mini displays (28.8 pt keys, 8.0 pt gaps,
    4.2 pt bottom padding on iOS 26; 33.8 pt keys, 7.8 pt gaps, 2.1 pt bottom
    padding on iOS 27). iPhone Duo uses its four measured postures (detected
    only on the phone idiom): folded portrait (45 pt keys, 11 pt gaps, 8 pt
    top / 7 pt bottom, 6.5 pt screen margin), folded landscape (33.33 pt keys,
    9 pt gaps, 5 pt top / 4 pt bottom, 80 pt screen margin), unfolded portrait
    (45.67 pt keys, 14 pt gaps, 8 pt top / 3 pt bottom, 18 pt screen margin)
    and unfolded landscape (38.67 pt keys, 13 pt gaps, 8 pt top / 4 pt bottom,
    85 pt screen margin). iPad (`!isPhone`) skips phone-only Duo, mini and
    host-inset rules and keeps symmetric 6.5 pt margins (42 pt keys / 12 pt
    gaps in regular height, 32 pt / 8 pt in compact height).
  - **Bottom row:** every bottom-row key follows Apple's pitch-slot widths
    (2.5 / 5.0 / 2.5 pitches in standard portrait; 2.0 / 6.0 / 2.0 in standard
    landscape; 1.5 / 1.0 / 5.0 / 1.0 / 1.5 on iPhone Duo folded; 1.4 / 0.933 /
    5.333 / 0.933 / 1.4 on iPhone Duo unfolded). On Face ID iPhones where
    `showsEmojiKey` is true, `123` and Emoji split Apple's left block equally
    so Space and Return keep Apple's exact frames; on Home-button iPhones
    (`showsGlobe`), `123` and Globe split the left block and Emoji takes
    Apple's dictation-mic slot (1.0 pitch in portrait, 0.8 in landscape),
    keeping Space and Return identical to Apple. On iPhone Duo, Sorello places
    Emoji left of Space (`123`, Globe, Emoji, Space, Return) rather than in
    Apple's right-hand dictation-mic slot (`123`, Globe, Space, Mic, Return),
    so `123`, Globe, Return and Space's width match Apple while Space starts
    one slot right of Apple's.
- Three layers: letters (QWERTY with shift and delete), `123` and `#+=`, and
  the emoji panel ([Emoji panel](#emoji-panel)). The bottom row has the layer
  key, the globe (only when `needsInputModeSwitchKey`, which also handles the
  input-mode list), the emoji key (`.layer(.emoji)`), space and return. The
  return key's label follows `returnKeyType`.
- **Field keys** (`KeyboardField`, from `keyboardType`; matching Apple's bottom
  row). Email fields: "@" and "." between a narrower space bar and return
  (1.25 pitches each in standard portrait, 1.0 pitch in standard landscape and
  Duo folded, 0.933 pitch on Duo unfolded). URL fields: ".", "/" and ".com"
  sharing the space bar's room equally (no space bar, as on Apple's URL
  keyboard; holding ".com" offers .org, .net, .edu and .us). Web search fields
  (a browser's address bar): "." beside the space bar, with Apple's narrower
  Go/Search Return key (1.75 pitches in standard portrait, 1.4 in standard
  landscape). Only the letters layer's bottom row differs; email and URL fields
  have no emoji key, on any layer. Every other row, the height and the key
  shapes are the same in every field. "@" and "." there are not letters: they
  never swipe and are never soft taps.
- **Return key** (`ReturnKeyRule`): in a field with
  `enablesReturnKeyAutomatically`, Return is drawn dimmed (and without the
  accent, [Keyboard look](#keyboard-look)) and
  types nothing while the field has no text: neither the proxy's `hasText`
  nor text the keyboard typed that the proxy does not show yet.
- `KeyTouchModel` tracks every touch: one view, nearest-key hit testing, no
  dead gaps. Keys are tracked by action, never by index; a rebuild (layer,
  shift or size change) remaps held function-key and slide fingers onto the
  new keys or drops them, and a held character keeps the key it touched down
  on.
- Key callouts show a character from its touch-down while the finger is down;
  a swipe shows none.
- `IsASCIICapable` is true: the letters layer types ASCII, which is all the
  flag declares (iOS may then offer the keyboard in fields that ask for an
  ASCII-capable one). Dictation, alternates and emoji may still insert other
  text; the flag does not restrict that.

### Press-and-hold alternates (KeyAlternates)

- Holding a key that has alternates for `KeyAlternates.holdDelay` (0.4 s),
  uncommitted and not a swipe, opens a row above it: the key's own character
  first, centred over the key, then its alternates (accented letters for a e i
  o u c n s y z l; dashes, ellipsis, curly quotes, currencies, inverted marks
  and similar for punctuation; other domains for ".com"), running towards the
  keyboard's middle and kept inside its sides. In a web search field
  (Safari's address bar) the letters layer's "." offers the domains (".com",
  ".org", ".net", ".edu", ".us") instead of the ellipsis; a tap still types
  ".". A row with a domain has cells `KeyAlternates.domainCellWidth` (44 pt)
  wide, so it starts over its key on a 375-point phone rather than being
  pushed off it by cells as wide as the ".com" key.
- Its callout gives way to the row. Sliding sideways picks the cell under the
  finger once it has moved `KeyAlternates.moveSlop` (6 pt), the lift's own
  position included; the lift (or a rollover) types the pick. A finger that never moved that far types what a
  tap would, soft-tap decision included. A cancelled touch types nothing; a
  rebuild under an open row closes it.
- VoiceOver reaches them as the key's custom actions
  (`KeyAlternates.accessibilityActions`): one per alternate, in the row's
  order, named as the key shows it, each typing it as the row would.
- Fast typing never sees a row: a key released or committed by the next
  finger before the timer fires types at once. A drag that becomes a swipe
  first stays a swipe, and an open row never becomes one. Space (the
  trackpad), delete repeat and function keys are unchanged.

### Emoji panel

- The emoji key switches the key area to the emoji layer, at the same height:
  a horizontally scrolling grid above the bottom row (`emojiGridFrame`) and a
  jump bar between the bottom row's
  "ABC" key (and the globe) and delete (`emojiJumpBarFrame`). The bottom
  keys act as on the letters layer; a high tap in the bar does not reach the
  panel.
- Recents ("Frequently Used") come first when there are any, then Unicode's
  categories (`EmojiCatalog`, generated by `scripts/generate-emoji-catalog.py`
  from emoji-test.txt: fully-qualified emoji without skin-tone variants). There
  is no skin-tone picker yet, and no search field in the panel: emoji are
  found by name from the letters ([Emoji search](#emoji-search)). No category
  name is shown: the
  gap between sections and the jump bar's symbol in the accent mark them, and
  the grid takes the height, four rows of 41 pt cells in portrait and three
  of 40 pt in landscape. An emoji is drawn at 0.74 of its cell; text wider
  than the cell (a sequence the system font draws as two glyphs) shrinks to
  fit it, to 70% at the least, rather than being clipped. The half-drawn 🫡
  is the iOS 26.4 simulator's emoji font: Messages' own text field draws it
  cut at the same place, so no cell layout fixes it.
- An emoji's press binds to its field like a held key's: adopted when the
  field is identified, dropped when another identified field becomes current,
  the menu opens or the keyboard hides, over when the grid scrolls, and typed
  first when a key touches down while it is held (rollover).
- Each press has its own identity (`EmojiPressTracker`, pure): held, then
  dropped, typed by rollover, or over. The panel ends a press a turn of the
  run loop after its finger leaves, so that the selection UIKit sends in that
  turn still finds it, and the end names its press: a late end never ends a
  newer press. A selection types the held press's emoji in its field, or
  nothing when that press was dropped, typed by rollover or is of another
  emoji; with no press (VoiceOver activates without a touch) it types in the
  field served now.
- A tap types the emoji like a key and moves it to the front of the recents
  (`EmojiRecents`: newest first, each once, at most 30, only catalog emoji),
  as an emoji chosen by search does. The recents live in the keyboard's own
  `UserDefaults` (`EmojiRecentsStore`, one per keyboard instance, which the
  panel and search share), which needs no Full Access; nothing else about
  typing is stored. The grid keeps its order until the panel is shown again.

### Emoji search

Typing `:` and the start of an emoji's name offers the emoji that match in the
candidate strip, as chat apps do: `:heart` offers ❤️, and a tap puts it in
place of `:heart`. It all runs in the keyboard, from data built into it, and
needs neither Full Access nor autocorrect's model.

- **The query** (`EmojiSearch.query`, pure): the keyboard's own word ("Owned
  words", [Word autocorrect](#word-autocorrect)) when it began right after a
  `:` the keyboard typed, holds nothing but letters and at least two of them
  (`EmojiSearch.minimumLetters`; `:p`, `:D` and `:o` are faces), and the `:`
  stands at the field's start or right after whitespace or one of
  `( [ { " ' “ ‘`. So a time (`10:30`), a URL (`http:`), a label with no space
  (`Re:hello`) and a face (`:)`) never search. The query is its letters,
  lowercased, accents removed. It is the owned word, so whatever ends that ends
  the search (a caret move, an outside edit, a swipe, dictation, the trackpad,
  another field), a Delete within the letters narrows it, and the word's other
  rules hold (deleting back into it, keeping it across hiding).
- **Where:** in every field the keyboard types in, autocorrect off, without
  Full Access and in fields that turn autocorrection off included, since the
  strip changes nothing until a tap; not in URL and email fields (which have
  no emoji key) or secure fields (`KeyboardInput` gives no
  `EmojiSearchSetup` there).
- **Matches** (`EmojiSearch.matches`, pure): the catalog's emoji with a word
  in their name or keywords that is the query (a whole-word match) or starts
  with it (a prefix match), at most five (`EmojiSearch.limit`). None: no
  strip, and the status line shows.
  - Whole-word matches come first, in this order: those in the recents
    (newest first); the query's preferred emoji (below); an emoji whose name,
    without its spaces and punctuation, is the query (`:thumbsup` → 👍); a
    word of the name; a word of a keyword.
  - Then prefix matches: those in the recents (newest first); the preferred
    emoji of the queries that start with it (the shortest query first, then
    alphabetical: `:hea` offers ❤️ first); a word of the name, or the name
    without its spaces and punctuation (`:thumbsu` offers 👍); a word of a
    keyword.
  - Ties go to the emoji with fewer words in its name, then to the catalog's
    order.
  - **Preferred** (`EmojiSearch.preferred`): a short table of everyday
    queries whose expected emoji Unicode's data does not put first (`:heart`
    would offer 💖 "sparkling heart" before ❤️, `:car` a railway car before
    🚗, `:moon` a moon cake). Each entry is a catalog emoji, and matches its
    query whatever its names say (`:lol` → 😂).
  - **Evaluation** (`Tests/EmojiSearchEvaluation.swift`): 118 invented
    everyday queries, each with the emoji that would be a right first answer.
    The first match is one of them for 117 queries and one of the first three
    for 117 (`:no` offers ⛔ 🚳 🚭); the test guards those counts. The
    preferred table was made from an earlier run's misses; without it: 89 and
    110.
- **The strip** shows the matches while the query lasts, in place of
  autocorrect's suggestions (`BarMiddleContent`'s precedence is unchanged:
  dictation, notices and Undo win). No match is emphasized: Space, Return and
  punctuation type as usual and keep `:heart` as typed. The emoji are drawn
  larger than words, at 0.72 of the strip's height (22 pt in portrait, 17 pt
  in landscape) whatever the text size, and read by VoiceOver as their names,
  with "Replaces the colon and the letters" as the hint.
- **Autocorrect** leaves the query alone, and a single letter after such a
  `:` too (`EmojiSearch.startsSearch`): those letters are never corrected at a
  commit key and get no suggestions while typed (`WordAutocorrect.review`,
  `typingStrip`).
- **A tap** replaces the `:` and the letters with the emoji and one space,
  the caret after it, under a tapped suggestion's rules
  ([Word autocorrect](#word-autocorrect), Suggestions while typing): only
  while the query is still the keyboard's own and the proxy shows the `:` and
  the letters before the caret, still starting a search (the host may have
  typed before the `:`), in the field it was typed in, with the text
  after the caret unchanged since the strip first showed; otherwise the strip
  closes and nothing is typed. After the space it added, punctuation typed
  next goes before that space, Delete removes the space and then the emoji,
  and the strip predicts the next words as after a tapped word. Before a
  space already after the caret it adds none and the caret stays before that
  space, as a tapped suggestion's does: a letter typed next gets a space of
  its own first, and Delete removes the emoji. The emoji moves to the front of
  the recents.
- **Data** (`EmojiNames`, generated with the catalog by
  `scripts/generate-emoji-catalog.py`): for each catalog emoji, the words of
  its English name and of its keywords from CLDR 49's annotations
  (`common/annotations/en.xml`, and `common/annotationsDerived/en.xml` for
  sequences), folded to lowercase a–z and digits. The generator stops if a
  catalog emoji has no name. Unicode License v3: its notice is in
  `ThirdPartyNotices.md` and ships in the keyboard as
  `Emoji/LICENSE-unicode.txt` (from `Resources/Emoji`), which the App Store
  checker requires. It is parsed on the first query and a search
  scans every emoji (1,870); measured in an optimized build on an M-series
  Mac: the parse 3 to 7 ms and 0.8 MB, a search about 0.16 ms.
- **Privacy:** the query and its matches are the word being typed and stay in
  memory under its rules ("Privacy", [Word autocorrect](#word-autocorrect)).
  Only a tapped emoji is stored, in the recents.

### Reach and touch regions

Every point of the keyboard is a key's or a top-row control's; none is dead.
The views are touchable ("Touchable backgrounds",
[Keyboard extension](#keyboard-extension-keyboard)).

- **Reach above the keys.** The key area also takes touches up to
  `KeyboardMetrics.reachAboveKeys(compact:)` above it: the strip of the bar
  below its controls, (bar height − control height) / 2, 9 pt in portrait and
  4 pt in compact height. Such a touch is an ordinary key touch, and its
  nearest key is in the top row. Under the candidate strip the strip takes
  it instead, and the gap above the top row too (below). While the menu
  panel is open the reach is 0.
- **The bar outside its controls.** The key area also takes any touch in the
  bar outside every control's frame
  (`KeyboardMetrics.barPointGoesToKeys(x:y:barHeight:compact:controls:)`, in
  the bar's own coordinates; a point on a frame's edge is the control's). It
  types the top-row key nearest it.
  - **Cancel's tap area** is `KeyboardMetrics.cancelTapArea`: 44 pt wide
    about its circle (`cancelHitSize`, so a tap 2 pt beside its 32 pt
    circle does not type a letter), from the bottom of the bar's controls up
    44 pt (to the bar's top in landscape), so it never reaches the strip
    below the controls or the keys. Between it and Stop's tap area the keys
    keep at least 8 pt (12 pt in portrait), in either hand.
  - The controls are the menu button, the Cancel button, the island,
    the Undo and "Insert last" chips, the candidate strip, the "Never
    correct" chip and the "Add to dictionary" chip. The bar reports their
    frames as they lay out, restores their last frame when they reappear at
    the same geometry (after the keyboard hides and returns), and forgets
    each instance only when that instance goes (`BarControlFrames`,
    `BarControlRegions.Owner`), so an outgoing view finishing a transition
    never clears an incoming view's frame.
  - Each control's tap area is exactly the rectangle it reports
    (`contentShape(Rectangle())`), so every point of the bar is a control's
    or the keys'.
  - **The candidate strip's tap area** is
    `KeyboardMetrics.candidateTapArea(strip:barHeight:compact:)`: the strip's
    width, from the bar's top through the bar and on down through the gap
    above the top row of keys (`KeyboardMetrics.candidateReachIntoKeys`, the
    key area's top padding: 8 pt in portrait, 5 pt in compact height), so a
    tap just above or below a suggestion picks it rather than typing a
    top-row key (AJ, 2026-11-04; the keys took the bar above and below the
    strip's words, 30 pt tall in portrait). Under the strip the top-row keys
    take only their own frames (AJ, 2026-11-16: a tap in that gap typed a
    letter). The key area leaves a touch in the gap to the bar
    (`KeyboardMetrics.keyPointGoesToCandidates`), judged against the strip's
    frame now, never a lingering one. The emoji panel has no top row, and
    its grid keeps the gap. The 1 pt dividers stay dead. Beside the strip the
    keys still take the bar and the gap.
  - The island's tap area, and the frame it reports, is
    `KeyboardMetrics.startTapArea(capsule:barHeight:compact:capturing:)`: its
    frame inset by `KeyboardMetrics.startHitInset` (6 pt) at the sides and
    bottom, reaching up to the bar's top. It looks the same, and the keys take
    the ring beside and below it.
  - **Stop reaches into the top row.** While dictation is starting or
    recording, the island's tap area instead reaches down through the top
    row of keys, to half the row gap below it
    (`KeyboardMetrics.stopReachIntoKeys(metrics:)`, e.g. 56.5 pt into the key
    area in regular Face ID portrait), at the same width: under the recording island, which is
    under half the bar, so only the top-row keys under it; left-handed, the
    keys under the mirrored island at the bar's left (q and w and their
    neighbours), and the top row's right-hand keys type. The key area
    leaves a touch there to the bar (`KeyboardMetrics.keyPointGoesToStart`),
    judged against the island's frame now, never a lingering one; every
    other row, and the top row beside the island, types as before. While
    the menu panel is open the key area leaves it nothing.
  - **Just after Stop.** Cancel slides into what was Stop a moment before,
    so for `BarControlRegions.stopGuard` (0.45 s) after the recording ends
    (from the tap on Stop, before the bar moves, or as the bar learns the
    host ended it) the island's former area, Stop's tap area as it was
    widened to the island's frame and with its reach into the top row,
    takes no tap: the bar keeps it from the keys, the key area leaves a
    touch there to the bar, where nothing acts on it, and Cancel ignores
    taps. A double tap on Stop, or a second tap the user thought did not
    register, neither cancels nor types (`DictationIslandTests`, both
    hands, portrait and landscape). After the guard Cancel, settled, takes
    taps as usual.
  - Two places inside a control's frame take no tap: the 1 pt dividers
    between candidates, and the island while it shows the wait's shimmer.
  - Until the bar has reported any frame, only the reach above the keys goes
    to them.
  - **Linger.** A control that moves or goes also keeps its previous frame
    for `BarControlRegions.linger` (0.6 s) (`BarControlRegions`, pure),
    because the bar animates its controls and reports their destination
    frames.
- **Callouts.** A top-row key's callout bubble stays below the keyboard's
  top, where iOS clips an extension's drawing: its gap above the key is 4 pt
  in portrait and 6 pt in compact height.
- **A stricter space bar.** `KeyboardLayout.nearestKey` counts a point outside
  the space bar's frame as `KeyboardLayout.spaceMissPenalty` (8 pt) farther
  from it than it is. Inside its frame the space bar is unchanged, and so is
  every other key. Across vertical row gaps (`rowGap`), the space bar gets
  `max(0, (rowGap - 8) / 2)` of the gap above it (2 pt of the 12 pt gap on
  Home-button iPhones, 1.5 pt of the 11 pt gap on Face ID iPhones, 1.375 pt on
  mini, 0.5–3 pt on iPhone Duo, and none of the 8 pt gap in standard landscape)
  and the bottom letter row gets the rest. It gets none of the gap to `123`,
  the globe or Return, and still takes the bottom padding.
- **A wider delete key.** For the nearest key, the delete key's frame reaches
  `KeyboardLayout.deleteReachLeft` (8 pt) further left, towards M; it looks
  the same. A point inside M's frame is never within 8 pt of delete, so M
  keeps its whole frame. Ties among keys at distance 0 go to the nearer
  centre, then the earlier key.
- **The globe** is a system button. It takes every touch whose nearest key is
  the globe, including points outside its frame; the key area ignores those
  touches.
- Every user of the nearest key follows these rules: taps, the space bar's
  hold, slides and soft key edges ([Soft key edges](#soft-key-edges)). So
  does the reference: localflow-swipe `tap/geometry.py` `nearest_key` and
  `tap/decide.py` `nearest_keys`, pinned by its Swift-generated layout
  fixture.

### Typing model

- **Touch-down.** Every key's touch-down except the globe emits `.keyDown`
  first (click, haptic, a character's callout), which ends any trackpad
  settlement on the spot ([Trackpad and keys](#trackpad-and-keys)). Shift and
  layer keys act on touch-down. Delete starts its deletion schedule on
  touch-down ([Delete key](#delete-key)).
- **Characters** type at release, or at rollover. The key is the one nearest
  the touch-down point, or the one soft key edges decided at touch-down
  ([Soft key edges](#soft-key-edges)), and is never hit-tested again, so a tap that rolls onto
  space, delete or Shift still types its own key. A system-cancelled touch
  types nothing.
- **Space and Return** type at release or rollover, so a held space can
  become the trackpad without typing, and Return types only if the finger
  lifts over it. A slide from a layer key types the character under the
  finger at release, then returns to letters.
- **Rollover.** A new finger first commits every key still held by earlier
  fingers, in press order: characters, space, return and slides alike. A
  committed space no longer becomes the trackpad.
- **Immediate execution.** A key edits through the proxy the moment it acts.
  Keys are never queued, delayed or batched; the proxy applies edits in the
  order they are issued, so hiding loses nothing that was typed.
- **Field binding.** Each finger keeps the field the keyboard served at its
  touch-down (or, before any identity, the first identified after). What it
  types carries that field and is refused only when that field and the
  current one are both identified and differ; a nil identity never blocks a
  key. A change to another identified field drops held, uncommitted keys and a
  running swipe.
- Keys are ignored while the trackpad runs or a swipe that is not a skid is
  in progress ([Swipe typing](#swipe-typing)).
- The only predictions are soft key edges' and autocorrect's (its
  suggestions while typing included), from fixed models
  ([Soft key edges](#soft-key-edges), [Word autocorrect](#word-autocorrect)).
  Nothing is learned from typing. Emoji search ranks its matches by fixed data
  and the emoji panel's recents ([Emoji search](#emoji-search)).

### Shift, caps lock and spacing (TypingRules)

- One Shift tap shifts the next letter; two taps within 0.35 s turn on caps
  lock.
- Auto-capitalization follows the field's `autocapitalizationType` (none,
  words, sentences, all characters) from the text before the caret, reading
  the visible context as starting a sentence or line.
- Two spaces within 3 s insert ". ", as on Apple's keyboard.
- Every host callback that is not a recognized echo of the keyboard's own
  edits, or of a trackpad adjustment, restarts the space timing and derives
  the shift from the text again. While an asynchronous proxy confirmation is
  still pending after an own edit (for example an unacknowledged typing tail,
  an unshown swipe edit, or deferred suggestions/next-words), the shift
  follows the proxy every frame for up to `contextWatch` (0.5 s), stopping as
  soon as the proxy confirms the edit. Synchronous hosts that show edits
  immediately do not poll.
- While the proxy has not shown the keyboard's own edits yet, the text before
  the caret is read from the typing tail (`ContextTail`), which is dropped on
  hiding.

### Delete key

Immediately after inserting a dictation, Delete (including VoiceOver)
removes the original trailing run of sentence punctuation (`.,;:!?…`) in
one step, preserving the last word and any fitted space before following
text. The key shows the ordinary outline and says “Delete punctuation”.
Without that ending, or on subsequent taps and repeats, Delete removes
one word at a time, including its attached punctuation and the spaces
before it (`WordBoundaries`). A filled key says “Delete word”. Use only
the inserted text. Keep a fitted space separating the remaining words
from following text until the last dictated word goes.
The ending shortcuts keep this behavior. The first deletion ends Undo,
but its anchors and original 30 s deadline still protect the remaining
prefix. Recheck the field, generation and visible suffix before each step.
Require proof of the entire suffix being edited. No dictation deletion
for selections, secure fields, Return-ending insertions or unverified
text. Typing, moving the caret, hiding or losing ownership ends this behavior.

A press bound to a dictation deletes once at lift or after 0.12 s, then
after 0.50 s and every 0.354 s thereafter. Stop that press on losing
proof or exhausting the insertion, even while held. A new press then
uses the ordinary schedule.

Ordinary values measured on Apple's keyboard (`DeleteRepeatParameters`):

- The first deletion happens 0.12 s after touch-down, or at lift if that is
  sooner. A system-cancelled touch deletes nothing.
- The first repeat follows 0.50 s later; after that a character every 0.10 s.
- After 21 character deletions (about 2.5 s after touch-down) it switches to
  word mode: 2 words every 0.354 s, each word with the space before it. Word
  boundaries follow `WordBoundaries`.
- Each deletion is bound to the press and its field.

### Editing core (EditingCore)

- **Field identity.** A nil `documentIdentifier` never matches anything; a
  different one ends everything that belonged to the old field.
- **Edit generation.** It advances on every edit the current owner did not
  make: typing, each delete, a dictated insertion, a focus change, hiding, and
  any host callback nothing of the keyboard's explains. Owners (a trackpad
  gesture, a dictated insertion) remember the generation they started at.
- **Attribution.** A callback is the trackpad's only if it matches the
  expected outcome of an adjustment still owed one, consumed once
  ([Trackpad: units, probes and attribution](#trackpad-units-probes-and-attribution)).
  A callback that shows the context one of the keyboard's own recent inserts
  or deletes left is a report of that edit (`ownEdit`: at most one per edit,
  at most 32 edits, within 1 s). It is never an outside change, so it never
  ends a gesture or anything typed. Anything else is an outside change.
- **Late gesture reports are never echoes.** While a finished gesture still
  owes reports, no callback is taken as the echo of a later edit; while a
  gesture runs, only edits made before its first adjustment can be echoed.
  `ReportDebt` counts the reports owed ([Trackpad: units, probes and
  attribution](#trackpad-units-probes-and-attribution)).
- Measured: neither UIKit nor WKWebView reports the keyboard's own inserts
  and deletes, so in practice every callback resets the shift and spacing
  timing.

### Punctuation in the top row

- In an idle keyboard, a selection can replace the suggestions in the
  middle with monochrome actions. A comma in a delete key removes commas,
  two inward arrows pointing at a dot join sentences,
  and plain marks replace the selected ending. AA uppercases the whole
  selection and aa lowercases it, using Unicode casing. Omit no-ops. When
  both would leave less than 36 pt per action, Aa opens those two choices
  and a back button in the same row. Menu,
  Start, notices and a running dictation keep their places.
- Preserve spacing, numeric commas, decimal points, ellipses, common
  abbreviations and the final mark when joining. Join only at a single
  sentence period before a space and another word. Lowercase the first
  letter of that word if plainly capitalized, preserving I, its contractions
  and words with other capitals. Names with a single leading capital can
  change too. Skip joins where the selection cuts through either
  adjacent word. Leave the first sentence alone. Never edit a mark
  outside the highlight. Replacing a selection inserts plain text once,
  so mixed formatting may be lost.
- The proxy can silently splice the first and last sentences of a selection
  together. Length alone cannot rule that out. Reject line breaks, attachment
  placeholders, incomplete characters and selections over 4096 UTF-8 bytes.
  Treat internal sentence boundaries, double spaces (a blank-line splice
  can look like this), and selections longer than 64 UTF-16 units as
  needing evidence. There are two ways to check completeness.
  First, for selections up to 64 UTF-16 units, the entire visible text
  (before + selection + after) can match a previous view of that field with
  a caret or one word selected. Keep only a process-local fingerprint of
  at most 512 UTF-16 units, never the text. A longer selection cannot
  supply its own evidence. A field change, hiding, a keyboard edit or a
  secure field clears the fingerprint. In the iOS 26.5 simulator a
  three-sentence selection of 65 units returned the same 10 units as a
  complete short selection. The length cap alone proves nothing.
  Second, the entire visible text can match a fingerprint taken at
  insertion, including spaces at either end of the dictation and the
  surrounding text. This check lasts up to 60 s for host dictations and
  30 s for local ones. A partial match at either end is insufficient.
  A keyboard edit or an outside text change invalidates both checks,
  even while the dictionary correction watch continues. UIKit also sends
  text callbacks for selection alone. With a new highlight keep the prior
  evidence unless a double space makes that callback ambiguous. Never reconstruct missing words
  or extend either deadline.
  The proxy gives no independent guarantee of completeness.
- After dictation, while Undo is available, offer ? and ! beside it for a
  single final period, including before one trailing space. Replace only
  that suffix and update what Undo owns, keeping the original expiry.
  Typing a period alone never offers these actions.
- Recheck the field, edit generation, context, selection and action on tap.
  A stale control, secure field, active trackpad or running Undo edits nothing.
  The bar receives actions and an in-memory fingerprint only. Selected
  text lives only during computation or application of an edit.

### Undo last dictation

After a dictation is inserted, automatically or by the chip, the top row
offers **Undo**, which removes exactly what was inserted, a trailing `"\n"`
from "press enter" included (`UndoTracker`, owned by `EditingCore`).

- **Anchors.** At insertion the keyboard records up to 24 characters of the
  context before the caret (read before inserting) and up to 24 after it.
- **Proof of ownership**, never timing:
  - The current after-context must start with the after-anchor, as far as
    both are visible.
  - The current before-context must end with before-anchor + insertion. If
    the context is truncated, its visible part may instead be a suffix of the
    insertion at least 16 characters long, and deletion then proceeds
    progressively.
  - Shorter insertions, such as a lone `"\n"`, need both anchors in full;
    with an empty document, the exact whole context.
  - Both ends of what is deleted must be character boundaries in the current
    context (CRLF, combining marks).
  - No proof, no Undo.
- **Execution.** Undo deletes with `deleteBackward()` only the part of the
  insertion the current context proves, waits for the context to update
  (at most 0.5 s per step), re-verifies that the remaining inserted prefix is
  the context's suffix, and repeats. It stops at the first mismatch or
  timeout.
- **Invalidation.** Undo is gone for good after any typing, delete (each
  repeat included), trackpad movement or other insertion, a focus change,
  hiding the keyboard, 30 s, or any callback that is not a pending trackpad
  adjustment's own (the keyboard's own edits' reports included). It is never
  offered while text is selected.
- **Lifetime.** The inserted text and anchors are held in memory only, for at
  most 30 s.
- A host that edits text without sending callbacks is a residual risk the
  anchors mitigate.

### Dictation corrections

When the user fixes a word of a dictation the keyboard just inserted, the top
row offers to add the fixed word to the custom dictionary, so the next
dictation hears it (`DictationCorrectionWatch`, pure, tested; owned by
`EditingCore`). The app decides what is saved
([Custom dictionary](#custom-dictionary), Words from corrections).

- **The watch.** Inserting a host's dictation (automatically or by the chip) starts
  a watch on it, replacing any earlier one, when the keyboard has Full
  Access, the result does not press Return, and its trimmed text is not empty
  and within DictionaryKit's bounds (4096 bytes and 200 words; DESIGN §1.5.1).
  The watch holds, in memory only, the dictation's request id, its text as
  inserted (the result's text, trimmed, without the leading space or a
  `"\n"`), up to 24 characters of the context before it and up to 24 after
  it (read as Undo reads them), the field's `documentIdentifier` and the
  time.
- **Where the dictation is now.** Read from the proxy, never kept. The
  dictation as edited lies between the before-anchor, in the text before the
  caret, and the after-anchor, in the text after it, so the caret is in it
  or at one of its ends. Each anchor must place that end without doubt:
  - A full anchor (24 characters) must occur exactly once in the text the
    proxy shows on its side. Two or more occurrences (the same words written
    again, as in a repeated line) place nothing.
  - A shorter anchor means the dictation was that close to the field's start
    (before) or end (after), so it must be at the very start of the text
    before the caret, or at the very end of the text after it, and occur
    nowhere else on that side. An empty anchor puts that end at the start of
    the text before the caret, or at the end of the text after it.
  - The proxy may show less than the whole field. A full anchor it has cut
    off places nothing. A context cut short on the side of a short or empty
    anchor cannot be told from the field's edge; the words it hides then look
    deleted from the dictation, which can put the offer's range in the wrong
    place but never its word, which is always text the user has there. The
    app's check then looks for the word in the wrong place: it may find it
    anyway, save it at ×1 because no candidate can be attempted, or answer
    `notHeard` and save nothing
    ([Custom dictionary](#custom-dictionary), Words from corrections). So
    the cost is at worst a missed save, never a wrong word saved.

  Text must not be selected, and the field must be the watch's. Otherwise
  there is no offer, and the watch goes on. **A context the keyboard cannot
  place means a missed offer, never a wrong one.**
- **What counts as a correction** (`CorrectionOffer.find(typed:edited:)`,
  DictionaryKit; DESIGN §4.1): the Mac's rules for a correction
  (DESIGN §1.5), with no dictionary, ignore list or vocabulary to consult
  (the keyboard has none), after dropping the words typed before the
  dictation's first word or after its last (text added around it, not
  within it): not a rewrite, and a block of one to three of the dictation's
  words replaced by one to three words that make a valid entry. The first
  such block in text order is the offer: its word and the range of the
  dictation's words it replaces. A casing fix ("iphone" to "iPhone") counts;
  a change of a sentence's first capital does not.
- **When.** The edit is checked once the text has been quiet for 0.75 s
  (`DictationCorrectionWatch.quietPeriod`, half the Mac's: the keyboard sees
  each key as it is typed, so the offer can follow the fix sooner): every
  key, strip choice, swipe, trackpad movement and text or selection callback
  restarts the wait. Nothing is checked while the dictation is unchanged, or
  while the dictation as edited holds more than 1000 words as DictionaryKit
  counts them (`DictationCorrectionWatch.maxEditedWords`,
  `CorrectionOffer.wordCount`), which bounds the alignment's memory in the
  keyboard.
- **The offer** shows only while a session is on (the host alive, as in
  [Keyboard presentation](#keyboard-presentation-sharedkeyboardpresenterswift-pure-tested))
  and the middle of the top row may show it: a chip, `Add “Xylo” to
  dictionary`, the word as the offer has it. It takes the place the "Never
  correct" offer takes, over the chips, the status line and the candidate
  strip, and gives way to dictation's own UI and to a "Never correct" offer
  ([Top row](#top-row)). Any key action, strip choice, swipe, trackpad
  movement, caret move or outside edit ends it; the next quiet check may
  offer again, the same word or another, while the watch lasts.
- **Accepting** writes `AddedWord` (the request id, the word and its range)
  to `added-word.json`, posts `.addedWord`, ends the watch, and shows the
  notice `Adding “Xylo”…`. The keyboard keeps the word and the record's id in
  memory until the host's outcome for that id arrives in the status, then
  shows it as a notice: `Added “Xylo” · ×2` (the strength as
  `DictionaryValidation.label` writes it), `Already in your dictionary`,
  `“Xylo” wasn't heard in that recording` or `Couldn't add “Xylo”`. A
  failed write shows `Couldn't add “Xylo”`. Hiding forgets the word, and an
  outcome that arrives after that shows nothing.
- **The watch ends** at accepting, 60 s after the insertion
  (`DictationCorrectionWatch.lifetime`), at another dictation's start or
  insertion, its own Undo, a change of field, hiding the keyboard, and losing
  Full Access. Its text and anchors go with it.

### Trackpad: activation and motion

Values measured on Apple's keyboard, device values first
(`TrackpadParameters`):

- **Activation.** Touch and hold space: trackpad mode begins 0.40 s after
  touch-down if the finger is then within 16 pt (straight line) of its
  touch-down point. Only the timer activates it; movement before activation
  is discarded. With Full Access and `hapticsEnabled` a light haptic plays.
  The whole key area then moves the cursor until the finger lifts.
- **Gain.** Per delivered touch event, with s the finger's 2D step in points
  scaled to a 60 Hz event (`eventStepScale`), one gain applies to both axes
  and both directions:

  ```
  g(s) = 1 + 0.04·s²                 for s ≤ 2
       = 1.16 + 0.16·(s − 2)         for 2 < s ≤ 5.92
       = 1.787·(s / 5.92)^0.389      for s > 5.92
  ```

  The point moves `sensitivity · (1 + (g(s) − 1) · acceleration) · Δ` per
  event. `sensitivity` and `acceleration` are the user's multipliers (default
  1, clamped to 0.25...4), read when a gesture starts.
- **Touch rate.** `TouchRateEstimator` measures the extension's own touch
  interval and sets `eventStepScale = (1/60 s) / median interval`, within
  0.5...2.5 (2 at 120 Hz). The keyboard records the measurement for
  Diagnostics at most once per gesture.
- **Point model.** A 2D floating point starts exactly at the caret, in an
  emulated layout of the visible text ([Field profiles](#field-profiles)).
  The caret is the character boundary nearest the point on the line whose
  center is nearest the point's y.
  - Line ends do not wrap; only vertical motion changes lines. The column
    is kept in points across lines.
  - The point is clamped to [1.0, width − 1.5] horizontally and to
    [first line center − 7, last line center + 8] vertically, and overshoot
    is not remembered.
  - There is no dead zone, hysteresis, momentum or axis lock.
  - After the lift, the target stays where the point is and settling
    continues until the caret is there (`settleTimeout`, 0.5 s after the lift
    or the last adjustment).

### Trackpad: proxy and snapshots

- A keyboard can move the caret only with
  `adjustTextPosition(byCharacterOffset:)`. It cannot select text or read the
  field's layout, font or width, and it sees only the context the proxy
  exposes, which updates asynchronously after each adjustment.
- Measured in UIKit: the before-context reaches a sentence or two back across
  line breaks and often starts mid-line; the after-context stops at the end of
  the sentence or line. Right after an adjustment the proxy first answers
  provisionally (its last-reported text with the caret moved and clamped),
  and the host's own context arrives with `textDidChange` about 10 ms later.
- `TrackpadSession` takes a snapshot of the context, moves the caret
  virtually inside it, and issues at most one adjustment per display frame.
- It re-snapshots when the caret comes within 6 characters of the snapshot's
  edge and the host shows more, re-anchoring the point to the caret's line. It
  never re-snapshots from a context that does not show the caret where the
  session put it (an adjustment has not landed yet).
- A line beyond the snapshot is reached by one jump just past the snapshot's
  edge (an edge probe). At the document's edge the host ignores the offset
  and the caret stays. A context that shows the caret exactly at the
  snapshot's edge is never read as a crossing, and an unchanged context after
  an edge probe is ambiguous (an ignored step and a move between blank lines
  look alike), never a boundary. After 8 ambiguous probes at an edge the edge
  holds like Apple's last line; each half line of new finger travel past it
  allows one more.
- Columns are real only on lines whose start the snapshot shows.
- Hard line breaks are exact; soft wraps are an estimate, so fields with a
  custom font or width drift by a few characters.

### Trackpad: units, probes and attribution

- **Offset units.** UIKit counts offsets in UTF-16 code units, WebKit in
  grapheme clusters. Moves across single-code-unit characters need no probe,
  because both units count them alike. Only crossing a multi-unit cluster with
  the unit unknown probes, by the cluster's UTF-16 length (or by the
  crossing-side scalar when the snapshot has too few clusters, never into a
  surrogate pair's middle).
- **Learning.** A probe is read only once its callback matched, or after
  `syncTimeout` (0.3 s): the proxy's immediate answer is provisional. Its
  outcome is placed through overlapping local anchors, and the unit is learned
  only when exactly one unit explains it. A caret shown inside a cluster means
  UTF-16.
- **Completion and rollback.** An outcome inside a cluster is completed to the
  cluster's edge in the direction of travel; one that cannot be placed is
  rolled back to where the probe started. Probes whose outcome could not be
  placed are retried at most twice without new finger travel. A probe the
  host verifiably ignored is retried with the smallest step.
- **Repairs.** A caret the context shows inside a cluster is repaired to the
  cluster's edge in the direction of travel, at most 4 times in a row. Between
  the halves of a surrogate pair (two U+FFFD in the context) the repair moves
  one unit, which may stop inside the cluster and is then repaired again.
- **Expectations.** Each adjustment carries consumable expectations
  (`CaretExpectation`): the contexts it may leave. A host callback counts as
  the gesture's own only if it matches one; anything else is an outside
  change. Reports are attributed oldest first. An expectation not reported
  within `syncTimeout` is retired, so a later change that looks like it is an
  outside change. Time retires an expectation; it never makes a callback the
  gesture's own. Outcomes with unknowns (a jump past the edge) need
  affirmative evidence: an emptied field matches nothing. A
  `selectionDidChange` fits only an adjustment still owed a callback.
- **Double reports.** WebKit reports every adjustment twice: first with the
  context it was issued in, then where it landed. The first report is
  accepted once per adjustment and confirms nothing; no adjustment is issued
  until the second arrives. If it never does, the session is ambiguous and
  ends without another adjustment. Whether a field reports twice is learned
  per field, like the unit.
- **Report debt.** `ReportDebt` (held by `TrackpadController`, current field
  only, at most 64 entries) counts every report the field still owes for any
  adjustment issued there: one each, or two where the field reports twice or
  is not yet known to report once. Rollbacks and repairs count. Every non-echo
  `textDidChange` pays the oldest. A report stays owed however late it is. A
  new gesture inherits the debt it is sure of and moves nothing until those
  reports have shown where the caret is (or their time is up).
- **Validation.** Before every adjustment `TrackpadController` re-validates
  the field identity and the edit generation; anything else ends the session
  without another adjustment.
- **Learned state.** The unit and whether the field reports twice are cached
  for the current field only and forgotten on hiding.

### Trackpad and keys

- **A key ends the gesture on the spot.** Any key's touch-down
  (`TrackpadController.interrupt`) ends any gesture or settlement: nothing
  more is issued, and a probe's outcome is abandoned. The caret is wherever
  the host has it once what was already issued lands. The trackpad never
  delays, queues or reorders a key.
- **Accepted residual.** A key typed in the same instant as a probe crosses a
  multi-unit cluster, or while a repair is out, may land inside that cluster.
  One delete restores the cluster (tested for surrogate pairs and skin-tone
  modifiers; combining marks are unmeasured).
- **Outside change.** An outside change (or an ambiguous report) ends the
  gesture without another step toward the target. If the caret may be inside
  a cluster, the session first guards the field for at most twice
  `syncTimeout`, repairing a split it shows to a whole-cluster boundary, only
  from a context that shows everything issued so far, and at most once per
  context (`abortGuarding`). A key ends the guard at once.
- **Cancel and hide.** A system cancellation, and the keyboard hiding, drop
  the snapshot, its laid-out TextKit copy and every expected context at once,
  and roll an outstanding unit probe back (the same count back returns to
  where it started, in either unit). A jump past the snapshot's edge that is
  still out is watched until `syncTimeout` after it was issued: a caret it
  left inside a hidden cluster is moved back to the cluster's edge on the side
  the jump came from, only from a context that shows everything issued, at
  most 4 times. Hiding keeps the text-free session (and the field identity)
  until that watch ends, even if the keyboard reappears in the same field.
- **Cancel during a surrogate-pair repair.** A repair out of a surrogate
  pair's middle that is still out when the gesture is cancelled or the
  keyboard hides is watched the same way, and a caret it leaves inside the
  cluster goes on to the cluster's edge in the repair's direction.
- **Known limits.** Hosts whose reports arrive later than `syncTimeout` are
  outside these guarantees: a probe resolved by timeout may learn the wrong
  unit, and a jump on such a host can stop inside a hidden cluster.

### Field profiles

The trackpad lays out the snapshot with TextKit 1, the body font at the
current Dynamic Type size and line-fragment padding 0, at one of two emulated
widths (`FieldLayoutParameters`):

- **Messages:** keyboard width − (2·m + 117.33), with m = 16 pt below a
  414 pt keyboard and 20 pt otherwise (243.7 pt on a 393 pt iPhone 15 Pro).
- **Full width** (Notes, Mail and similar fields): keyboard width − 40 on
  16 pt-margin phones and − 48 on 20 pt-margin phones.
- The line pitch in both is the layout's real line advance, lineHeight +
  leading (24 pt at the default size).
- **Choosing a profile.** A field's content-free fingerprint is its
  `UITextInputTraits` raw values (keyboard appearance excluded; a content
  type other than Apple's constants reads as "custom") plus the unit the
  trackpad learned, hashed with 64-bit FNV-1a. The user's remembered choice
  for the fingerprint (with the unit, then without) wins. Otherwise a field
  with Messages' measured trait signature, in a field not learned as grapheme
  (WebKit), gets Messages, but only in portrait at the measured widths 390,
  393, 402, 420 and 440 pt (±1). Everything else gets full width.
- **Manual choice.** The menu offers the two as "Full width" and "Chat
  bubble", after "Hold space to move the cursor. If it lands on the wrong
  line, switch this field to:" (at the accessibility text sizes the choice
  comes first, then "... switch this field above."). With Full Access
  the choice is remembered per fingerprint in `fieldLayoutOverrides` (at most
  64 entries); without it, it holds for the keyboard instance only. Only the
  keyboard writes `fieldLayoutOverrides`; it reads them from the App Group
  once each time it appears and again after its own Switch, not at every
  host callback.
- Traits are read at every host callback, on appearance and at each
  gesture's start; a gesture's layout is fixed until it ends. A reading
  without a field identity (the proxy's placeholder at first appearance) is
  ignored.

### Swipe typing

**Gesture** (`KeyTouchModel`):

- A touch becomes a swipe when all of these hold: swipe typing is enabled
  (`swipeEnabled`: the swipe engine has loaded and the field is not secure
  text entry), the layer is letters, the touch started on a character key,
  it is not committed, no other finger is held, and a move (not the lift)
  has taken the finger at least `swipeThreshold` (half a letter-key pitch,
  `(letterWidth + keyGap) / 2`, about 20 pt in portrait) from its touch-down
  point. A touch that first reaches the threshold at its lift is a tap of its
  touch-down key.
- Once a swipe, the touch types nothing, its callout ends, and other touches
  are ignored until it ends, unless it is a skid.
- **Skids.** A swipe is a skid while it is younger than
  `KeyTouchModel.skidDuration` (0.15 s from its touch-down timestamp) and none
  of its samples so far, the lift included, is a full letter pitch
  (2 × `swipeThreshold`) or more from its touch-down point.
  - A released skid types its touch-down key as a tap would (a soft tap when
    soft taps are on, [Soft key edges](#soft-key-edges)), with the swipe's
    field, instead of emitting `.swipe`.
  - A new finger touching down during a skid first commits it as that tap, in
    press order (rollover), and is then handled as usual. The skid's finger
    stays as a committed character, so its moves and lift do nothing.
  - A cancelled skid types nothing, as a cancelled swipe does.
  - Timing uses the touch timestamps (the `t` of samples and events).
- Samples are `SwipeSample(x:y:t:)`: key-area points and touch timestamps in
  seconds, from the touch-down point and every coalesced move, through the
  lift. At release the model emits `.swipe([SwipeSample], field:)`; a
  system-cancelled swipe emits nothing.

**Decoding pipeline.** The reference implementation, and the authority for
every detail, is the private repository `ajbarryiii/localflow-swipe`; its
module docstrings are the contract, and `iOS/Tests/SwipeFixtures.swift` is
generated from it.

1. **Frame** (`SwipeFrame`). From the letters layer's key centers: `W` =
   (largest minus smallest top-row center x) / 0.9; `ox` = smallest top-row
   center x − 0.05 W; `R` = (bottom-row center y − top-row center y) / 2;
   `oy` = top-row center y − R / 2. A point maps to ((x − ox) / W,
   (y − oy) / W).
2. **Resample** (`SwipeResampler`, `swipe/features.py`): timestamps in
   milliseconds, made non-decreasing and shifted to start at 0. If the
   duration exceeds 1 ms, keep the last sample per timestamp and interpolate
   at `max(2, floor(duration × 60 / 1000 + 0.5) + 1)` evenly spaced times;
   then interpolate by index to 64 points. Float64 arithmetic, Float32
   output.
3. **Encoder** (Core ML `SwipeEncoder.mlmodelc`, CPU only): input `traj`
   Float32 [1, 64, 2] and `keys` Float32 [1, 26, 2] (a–z centers in the same
   frame); output `log_probs` Float32 [1, 32, 27]. Column 0 is the blank;
   column 1 + i is letter i.
4. **Lexicon** (`SwipeLexicon`, `swipe/lexicon_bin.py`): the binary "LFLX"
   version 1 trie, read in place from a memory-mapped `Data`. Keys are words
   lowercased, apostrophes removed and repeated letters collapsed.
5. **Decoder** (`SwipeDecoder`, `swipe/decode.py`): CTC prefix beam search
   over the trie in Float64, with `logaddexp(a, b) = max + log1p(exp(−|a −
   b|))`. Each frame keeps the `beam` best prefixes (ties: the smaller key in
   byte order, a key before its extensions). The beam's keys are carried as
   bytes beside it, so the decoder needs no table of the lexicon and works for
   any numbering of a valid trie.
   Final score = ctc / len(key)^length_power + freq_weight × freq +
   length_bonus × len(key). Words are unique ignoring case, best first, and
   ties order by Unicode scalar values.

**Bundle.** `SWIPE_BUNDLE_DIR` holds `SwipeEncoder.mlmodelc/`, `lexicon.bin`
and `bundle.json` (`format` 1; `decode`: `beam`, `top_k`, `length_power`,
`freq_weight`, `length_bonus`; a SHA-256 for every other file; optional `tap`
and `autocorrect` sections, [Soft key edges](#soft-key-edges) and
[Word autocorrect](#word-autocorrect)). The build
copies exactly the listed files into `SorelloKeyboard.appex/Swipe/`, checks
each hash, and adds `bundle.json` and the licenses in `Resources/Swipe/`.
Without `SWIPE_BUNDLE_DIR` the keyboard has no swipe typing and long drags
across the letters are taps. The keyboard loads the bundle off the main
thread when it starts; any missing or invalid file (as far as the checks below
reach), or decode settings out of range, leaves swipe typing off. `bundle.json` is read once per process and
each section decoded on its own (`SwipeBundle`), so an invalid section turns
off only its own feature; swipe typing, soft key edges and autocorrect each
load through their own process-wide `BundleModelLoader`, in parallel, and
cached models are reused across `KeyboardViewController` instances without
reloading or duplicating their memory. On `didReceiveMemoryWarning()`,
`TypingModelMemoryPolicy` (KeyboardCore; pure, tested) decides how typing
models respond: when no keyboard controller is visible, or while an
in-keyboard dictation is running, all three loaders evict their cached models
across every controller (an in-flight load is not installed when it finishes
unless the same source is requested again before then, in which case that
single load is kept rather than starting a second one), and each model reloads
off the main thread when the keyboard next appears (`viewWillAppear`); when a
controller is visible and no dictation is running (active typing), only
transient context caches (`Autocorrector.forgetContext()`, `TapPrior.clear()`)
are cleared so swipe, soft key edges and autocorrect never silently turn off
mid-sentence on a system-wide memory warning. When an in-keyboard dictation
starts, the same caches are cleared and the corrector's reused buffers
released, while the models stay loaded. When the dictation during which a
warning evicted the models ends with the keyboard still shown, they are
requested again at once, as on `viewWillAppear`, rather than staying off until
the keyboard is hidden and shown.

What the typing models hold is mostly mapped files, whose pages stay clean:
the swipe lexicon keeps no table of its own, the tap model computes only its
input projections into memory, and a word model's read-out of a context holds
what the model computes (the LSTM's V + 2 class values, not one per form). The
corrector's search buffers and the read-out's storage are reused from key to
key rather than allocated anew, because the allocator keeps the high-water
mark of freed memory dirty: the process footprint follows the peak of
allocations, not what is live.

**Checking the bundle's files** (`LFBinaryFile.Validation`). A file read in
place (the swipe lexicon, the autocorrect lexicon and its word model) is
validated in full by default: every entry, so a corrupt or hostile file
throws and never traps. The keyboard extension's own bundle
(`SwipeEngine.bundledDirectory`) is the one exception: the build checked
each file's SHA-256 before the extension was signed, so its files are loaded
`trustedBundle`, which checks the header (magic, version, sizes, header
values, the lexicon a model was made for), the data's length and the end
points of a lexicon's offset tables but reads no entry, except the swipe
lexicon's edges, which it checks form a tree under the root.
The mapped pages of a word list or model are then read only when used, and
stay clean and evictable. Any other directory, and every caller that names no level,
gets full validation. The encoder's output shape is checked from the model's
description; only a model that does not fix it there is run once, on zeros,
when it loads. `CoreMLSwipeEncoder` makes its input arrays once and refills
them on each swipe (the keys only when they change).

**Inserting a swiped word** (`KeyboardEditor.insertSwipe`):

- The best candidate is inserted; with no candidate nothing happens.
- A space goes before the word unless the text before the caret is empty or
  ends with whitespace or one of `( [ { " ' “ ‘ / - @ #`. No space goes after
  it.
- **Space before a tapped word.** After a swiped word, the next tapped
  character that is a letter or digit gets a space inserted before it in the
  same edit; punctuation and symbols attach directly. This pending space
  survives Shift and layer keys and a candidate replacement. It ends on any
  other key action, a dictation insert, a field change, the trackpad, an
  outside text change, or when the text before the caret no longer ends with
  the swiped word. The tapped letter's case is decided as if the space had
  been typed.
- Case: caps lock uppercases the word; a one-shot or automatic shift
  uppercases its first letter and is consumed. Case only rises, so "I" and
  proper nouns keep their capitals.
- The word is refused in another identified field, as typed keys are.

**Candidate strip.** After a swipe, the middle of the top row shows up to
three candidates, cased the same way, the inserted word emphasized.
Autocorrect shows its choices in the same strip after a commit key, and its
suggestions while a word is typed ([Word autocorrect](#word-autocorrect)).

- **Layout** (`CandidateStripLayout`): equal slots, each word on one line,
  all at one text size: the largest at which every shown word fits its
  slot, never above full size and no less than 0.8 of it (with each word
  shrunk on its own, "yesterday's" shows smaller than "yesterday"). When
  the words do not all fit at 0.8, the least useful go (the last that is
  neither the emphasized nor the quoted word) until the rest fit; only
  those two may shrink further (to 0.6). The 1 pt dividers sit between
  shown candidates, but none beside the emphasized candidate's pill
  ([Keyboard look](#keyboard-look)).

- Tapping another candidate replaces the inserted word, but only while the
  text before the caret still ends with it and nothing else has edited the
  field (the edit generation). Otherwise the tap does nothing and the strip
  closes.
- **A tapped word ends with one space**, the caret after it:
  a choice after a swipe puts the word in followed by a space, and tapping
  the swiped word itself adds the space. None is added where a space already
  follows the caret, so it is never doubled; the caret then stays before that
  space, and a letter typed next gets a space of its own first, as after a
  swiped word, so it never joins the chosen word. Punctuation (`. , ! ? ; :`)
  typed right after a choice's own space goes before it ("word, "), as on
  Apple's keyboard; Shift and layer keys keep that, any other key ends it.
  A space a choice adds is a space: the numbers layer goes back to letters,
  as after the space key.
  After a choice, Delete deletes the space, then characters, as usual.
- The strip closes on any other key action, a dictation insert, a field
  change, the trackpad, an outside text change, or hiding.
- While the strip shows after a swipe, the first deletion (a tap, or a held
  delete's first deletion) removes the whole swiped word, leaving the space
  before it. Repeats continue as usual. When what is left before the caret is
  a word and a space, the next words show as after that space ("Next
  words" in [Word autocorrect](#word-autocorrect)). The word
  typed next is not the keyboard's own until its next separator, as before.

**Swipe anchors** (`KeyboardEditor`, `ExpectedDocument`). The edit that put
the swiped word in (an insertion, or a candidate's replacement) is recorded
in the editor's `ExpectedDocument`: window rule, the word as its witness, no
time limit. The strip and the pending space refer to that one record, and the
editor holds at most one between calls. "Still ends with it and nothing else
has edited the field", above, means the record holds:

- the same field, the edit generation unchanged, and nothing selected;
- the editor's text before the caret ends with the word;
- the proxy shows the text after the caret the edit left and, before the
  caret, either the text the edit left (confirmed) or, until the proxy has
  been seen showing the edit, exactly its reading before the edit (pending).
  Anything else contradicts it.

Autocorrect's commits use the same record ("Commit record",
[Word autocorrect](#word-autocorrect)).

**Swipe trace** (`SwipeTrail`). While a touch is a swipe, the key area draws
a trail of the last 0.15 s of samples (at least the last two), above the keys
and taking no touches: a round-capped stroke that tapers from 8 pt at the
finger to nothing, fades from the palette's opacity (50%,
`BrandPalette.trailAlpha`) to transparent, in the label colour's grey
(`BrandPalette.trail`: white on the dark keyboard, black on the light one). The finger's round end replaces the last segment under
it rather than doubling it. Each segment is drawn at the mean of its ends'
opacities, rounded to the nearest of 16 equal steps of the finger's
(`SwipeTrail.outline`); one fainter than half a step is not drawn. The key area draws no bitmap for it: a fixed set of
shape layers, one per step and one for the finger's end, holds the outline,
and the GPU composites them.
It follows every move, and fades out over about 0.15 s when the swipe ends or
is cancelled (at once with Reduce Motion). It is drawn from the samples in
memory only.

**Privacy.** Swipe samples, candidates and decoder state stay in memory. They
are never logged, stored or sent, and nothing is learned from them.

### Soft key edges

A tap near a key's edge may type the likelier neighbour, which a small
character model predicts from the text before the caret. A tap near a key's
centre always types that key.

- **When.** On while `softKeyEdgesEnabled` is on (default on;
  [Shared settings](#shared-settings-sharedsorellosettingsswift)) and the
  bundle has a valid `tap` section whose default model has loaded. The
  keyboard reads the switch when it appears. Without Full Access the keyboard
  does not read the settings (iOS would let it read the App Group, though
  not write it; these typing features stay with Full Access by decision), and
  soft key edges are off. They are also off in secure
  text entry. While they are off, a tap types its nearest key.
- **Which taps.** Only a character tap on the letters layer by a finger that
  touched down on a letter key (`Role.character`, not a slide). A skid is a
  tap here ([Swipe typing](#swipe-typing)); swipes are not affected. Space,
  delete, Return, Shift, the layer keys and the globe are never re-decided,
  and taps on them never become letters. A re-decided tap types a letter or
  a space.
- **Soft taps.** `KeyTouchModel.softTapsEnabled` is true while soft key edges
  or autocorrect has its model loaded, outside secure text entry. Such a
  tap carries its touch-down point. With soft key edges off it types its
  nearest key; autocorrect still records the point
  ([Word autocorrect](#word-autocorrect)). A space bar tap that touched down
  on the letters layer carries its touch-down point too
  (`.typeDecided(.space, x:, y:, field:)`), at release or rollover, unless the
  letters layer's geometry changed while it was held; it is never re-decided
  and always types a space. Autocorrect uses the point for accidental spaces
  ("Accidental spaces", [Word autocorrect](#word-autocorrect)).
- **Decided at touch-down.** The key is decided right after the touch-down's
  effects, once earlier fingers have committed (rollover). The key area asks
  `KeyAreaViewDelegate.keyArea(_:decideTap:x:y:field:)` and records the
  answer with `KeyTouchModel.decideTap(_:as:)`.
  - The callout shows the decided key, over that key. A space has no
    callout.
  - At release or rollover the tap emits `.typeDecided(key, x:, y:, field:)`.
  - A tap with no decision emits `.tap(KeyAction, x:, y:, field:)` with its
    nearest key and touch-down point, and is decided when it types. If soft
    taps are off by then (a secure field), the nearest key types.
  - If the keys move under the touch-down point before the tap types (a
    resize or a rebuild of the letters layer), so that its nearest key is no
    longer the one recorded at touch-down, the recorded key types. A decision
    goes back to the recorded key, which the callout then shows too.
  - A finger held through a change of the letters layer's geometry keeps its
    key (or decision) but types with no point (`.type`), and is not
    re-decided.
- A tap bound to another identified field is not predicted (the editor
  refuses it).

**Decision** (`TapDecoder`, pure; reference: localflow-swipe `tap/decide.py`,
rule "strict", and `tap/touch.py`). Lengths are in letter pitches: the
distance between neighbouring top-row letter centres. The touch model and the
rule are the bundle's `tap` section's.

- **Centre box.** If the touch-down point is inside the nearest key's frame
  shrunk about its centre to `centre` of its width and height, the nearest
  key types. The nearest key and its frame follow
  [Reach and touch regions](#reach-and-touch-regions).
- **Otherwise** score = log prior + log touch likelihood for every letter and
  the space bar, and the best replaces the nearest key only if:
  - its score beats the nearest key's by at least log(`margin`) (posterior
    odds of `margin`:1)
  - the recent surprise is at most `max_surprise`
- **Touch likelihood.** A tap aimed at a key lands at its centre plus
  (0, `offset_y`) plus noise. The noise is a mixture: weight
  1 − `tail_weight` of a Gaussian with sd (σ, σ·`ratio`), and `tail_weight`
  of the same scaled by `tail_scale`. For the space bar the target is uniform
  along the middle `space_spread` of its width. The likelihood ignores the
  nearest-key penalties, so a tap in the gap above the space bar may still
  type a space when the text strongly predicts one.

**Prior** (`TapPrior`, pure; reference: localflow-swipe `tap/neural.py` and
`tap/export_ios.py`):

- **Context.** The text the character would follow
  (`KeyboardEditor.tapPriorContext`): the text before the caret as the editor
  knows it, plus the space the editor would insert first after a swiped word
  ("Space before a tapped word", [Swipe typing](#swipe-typing)). That text is
  the proxy's `documentContextBeforeInput`, or the typing tail while the
  proxy has not yet shown the keyboard's own edits, so a tap decided right
  after a rollover follows the letter just typed.
  - The typing tail counts only in the field it was typed in: if the proxy
    already serves another field, before any callback reports it, the
    proxy's text is the context. Fields without an identity cannot be told
    apart, as everywhere in the keyboard: while neither has one, the tail
    counts.
  - It is normalized as `normalize_context`: only the current line counts
    (after the last line break); accents are dropped (NFKD, combining marks
    removed), the text is lowercased, and curly apostrophes and backticks
    become "'"; a–z, space and "'" stay, any digit becomes "0", `. ! ?`
    become "." and anything else becomes "#"; whitespace runs become one
    space, leading whitespace is dropped, and trailing whitespace stays as
    one space.
- **Model.** A one-layer character GRU in the "LFTP" version 1 file format
  (`tap/export_ios.py`). A context shorter than its `context_length` is read
  as BOS then the context; a longer one as its last `context_length` symbols
  from a zero state (`TapPrior.Reading.windowed`, the reference's). The
  prior is log_softmax(logits / temperature) over a–z and space. The file is
  mapped and its weights read in place; only the input projections
  (W_ih · E + b_ih per input symbol) are computed into memory.
- **Rolling reading** (`TapPrior.Reading.rolling`, the keyboard's). A window
  is a new run of `context_length` (n) GRU steps for every character, and the
  recent surprise reads up to `surprise_window` more: past n characters on a
  line an off-centre tap cost 128 to 1,152 steps (2.4 ms on an M5 Pro Mac at
  one off-centre tap every nine characters). The keyboard reads a context of
  at least n symbols from a zero state at the last multiple of h = n / 2 that
  leaves at least h symbols: its last h to 2h − 1 symbols, a run each new
  character continues by one step, which starts again from a zero state h
  symbols on every h characters. Within the length the model was trained on,
  as a window is; shorter contexts read exactly as the reference. Measured
  the same way: 17 steps, 0.13 ms median, 0.57 ms at most. The benchmark's
  dev split has no line that long, so its accuracy is unchanged there.
- **Recent surprise.** The mean, over the context's last `surprise_window`
  letters and spaces, of −log2 P(that character | the context before it),
  each computed the same way; 0 when there are none.
- **Running.** The prior runs on the main thread when a tap is decided. Taps
  inside the nearest letter key's centre box short-circuit before reading
  context or running the prior; off-centre taps evaluate recent surprise
  lazily only when a rival key beats the nearest key by the margin. The prior
  caches log probabilities by normalized prefix in memory (at most
  `TapPrior.cacheLimit`, 16 entries), bound to the field they came from, so an
  off-centre tap typically costs one GRU step, past n characters too (the
  rolling reading). Matrix products use Accelerate.
- **Parity.** `iOS/Tests/TapFixtures.swift` is generated by
  `python -m tap.export_ios fixtures` from synthetic weights, contexts and
  taps. The windowed reading and `TapDecoder` without `Predictive` are what
  they pin.

**Word-aware prior** (`SoftTap`, `WordCorrecting.nextLetterLogProbs`). Where
autocorrect's word model is loaded and would correct the field, the prior an
off-centre tap is decided with mixes in the next letters of the lexicon forms
that continue the word being typed: for each letter, the summed word-model
probabilities (the completions' read-out of the sentence before the word) of
the forms starting with the word so far and that letter (a range of form ids);
for the space, the word so far as a form; normalized. The decision's prior is
log(w · P_word + (1 − w) · P_character) for each of a–z and space, w =
`SoftTap.wordWeight` (0.1); the recent surprise is the character model's
alone. Without a word model, or where no form continues the word (a name, a
word outside the lexicon), the character prior decides alone. No new model:
one read-out per sentence context, which the strip already makes, and one
pass over the forms that continue the word (every form at a word's start),
read in place from that read-out (cached per word so far). On the benchmark's dev split, weights 0.1 to 0.7
all raised the letters typed right under autocorrect (92.98% to 93.14 to
93.50% at high noise), but only 0.1 also kept every word: noisy sentences
5,237 → 5,242 of 5,328 words right, 587 → 591 of 666 sentences exact, nothing
else changed.

**A capital inside a word** (`SoftTap.typesCapitalInsideWord`). A letter
tapped with a one-time shift (not Caps Lock) after a letter of the word
before the caret ("MyS", "AP" + "I") types its nearest key: no prior is read.
Both priors know lowercase text only, and a capital typed by hand mid-word is
deliberate (as autocorrect's acronym and inner-capital holds read it). A
capital at a word's start, and every letter under Caps Lock, is decided as
any other.

**Predictive keypress** (`TapDecoder.Predictive`; off). An opt-in rule on top
of the reference's: the centre box centred where a finger aiming at the key
lands (`isInAimedBox`), only a letter within `reach` (1.65) pitches or the
space bar right below a letter replacing the nearest key (`isPlausible`), and
the best beating the runner-up by `runnerUp` (2) as well. Measured on the
benchmark's dev split it gained nothing: the aimed box lost 16 dropped-space
fixes (a letter's tap low on its key meant as the space bar), and without it
the rest was within a word of the reference either way. The keyboard does not
turn it on.

**Bundle** (`SoftKeyEdgesManifest`). The models ride in the swipe bundle as
`tap/gru-*.bin`, listed with their SHA-256 in `bundle.json` like every other
file, with an optional `tap` section:

- `format` 1
- `models`: size name to path, e.g. `"67k": "tap/gru-e32-h128.bin"`; at least
  one, each path inside the bundle
- `default_model`: one of `models`
- `touch`: `sigma`, `ratio`, `offset_y`, `tail_weight`, `tail_scale` and
  `space_spread`; all finite, `sigma`, `ratio` and `tail_scale` above 0,
  `tail_weight` in [0, 1), `space_spread` in (0, 1]
- `rule`: `centre` (0.3–0.9), `margin` (1–10), `max_surprise` (2–8 bits) and
  `surprise_window` (1–64)

The keyboard runs `default_model` with the touch model and rule as given;
there are no settings for them. A bundle without the section has no soft key
edges, and an invalid section, or a model file that is missing or invalid,
turns off soft key edges only, never the swipe bundle. The default model
loads off the main thread when the keyboard appears with the switch on; until
it has loaded, taps type the nearest key. The load is bookkept by
`ModelLoadSlot` (KeyboardCore), through the keyboard's process-wide
`BundleModelLoader`: appearing again while it is in flight, as when switching
to the emoji keyboard and back, or creating another `KeyboardViewController`
on an app switch, starts no second load; once loaded, a new controller gets
the cached `TapModel` synchronously (keeping its own per-field `TapPrior`
cache). Turning the switch off drops the cached model across every controller
and discards a load that ends while it is off; a load still in flight when
the switch comes back on is kept and installed. A load
that failed or was discarded is tried again the next time the keyboard
appears with the switch on.

**Privacy.** The context, its normalized form, the cache and every prediction
stay in the instance's memory. They are dropped when the keyboard hides or the
field changes, and are never logged, stored, sent or learned from. The models
are fixed; nothing on the device trains them.

### Word autocorrect

When a commit key types right after a word the keyboard typed, the word may
first be replaced by a lexicon word. A Delete right after puts the typed word
back.

- **When.** On while `autocorrectEnabled` is on (default on;
  [Shared settings](#shared-settings-sharedsorellosettingsswift)) and the
  bundle has a valid `autocorrect` section whose default model has loaded.
  The keyboard reads the switch when it appears. Without Full Access the
  keyboard does not read the settings (by decision, as for soft key edges),
  and autocorrect is off. Until the model has loaded,
  words commit as typed.
- **Commit keys.** Space, Return, or one of `. , ! ? ; :` (from any layer).
- **The word** is the keyboard's own ("Owned words" below): the run of letters
  and apostrophes it typed, without leading or trailing apostrophes
  (`tap/words.py` `tokens`).
- **Not corrected** when:
  - the keyboard does not own it: text it did not type, a swipe, or anything
    in between that could have moved the caret;
  - it holds a character other than a–z, A–Z and apostrophes;
  - it was reverted earlier in this keyboard instance ("Revert" below), or it
    is a never-correct word ("Never correct" below);
  - it is a common chat abbreviation or slang word
    (`WordAutocorrect.chatWords`: "lol", "omg", "idk", "ok", "gonna", "yeah",
    "ur", "shoulda", "outta", "lemme", "dunno", "hehe", ...), which the
    lexicon would otherwise turn into words ("lol" → "lil", "ur" → "our") or
    a missed space would split ("shoulda" → "should a", "hehe" → "he he");
  - it is letters right after a `:` that starts an emoji search
    ([Emoji search](#emoji-search));
  - text is selected (the commit key replaces the selection);
  - the field is secure text entry, or turns autocorrection off
    (`autocorrectionType == .no`, as SwiftUI's `.autocorrectionDisabled()`
    does). `.default` and `.yes` are corrected.

**Owned words** (`WordTapRecord`). A word is corrected only if this keyboard
typed every character of it, in this keyboard appearance and this field,
right after a space or commit key (any character other than a letter or
apostrophe) it also typed. Nothing may come in between: no caret move,
trackpad gesture, selection change, host-reported text change it did not
make, swipe, dictation, undo, or hiding and showing (except as below).

- **Field start.** The start of a field counts as such a boundary only where
  the keyboard sees the field empty (nothing before or after the caret,
  nothing selected): when it appears, when another field becomes current, and
  after a host-reported change (a field the host emptied).
- **The record is the word.** The record holds the word's characters as
  typed, outer apostrophes included, each with the touch-down point of the
  tap that typed it (key-area points), or none (another layer). It is the
  source of truth: the word is never read from the proxy. Only the text
  before it, for the word model's context, comes from the editor's text
  before the caret.
- **Points.** A tap is recorded with the key it typed, after soft key edges
  decided it. With autocorrect on, letter taps are soft taps and carry their
  point ([Soft key edges](#soft-key-edges)). When the letters layer's
  geometry changes between the taps and the commit key (a resize, a
  rotation, a display-environment change such as fold posture or OS scale, or
  the globe key shown or hidden), the record keeps its characters
  and every recorded point becomes none, as do the points a pending revert
  would restore. Points are never rebased.
- **The space tap.** A space the space bar typed with a point (above), right
  after an owned word, keeps that point with the word it finished
  (`WordTapRecord.Finished.space`, `noteSpace`). When that space's commit
  corrected the word, the finished word also keeps the word as typed, its
  points and separator, and the text the correction put in
  (`Finished.corrected`, `noteCorrectedSpace`; a split's words, "even I", end
  with the finished word), for a merge of the word as typed ("Accidental
  spaces"). It goes wherever the finished word goes (anything that clears,
  restarts or reopens the record: a Delete of the space reopens the word the
  correction put in, without it), and with the points when the keys move. A
  space typed any other way (another layer, VoiceOver, a strip choice) has
  none, and neither has a space typed again after a Delete of the word's space
  took it back (`WordTapRecord.respaced`): that space was meant. Nor has the
  space of a commit that corrected across a space (a merge, a moved space or a
  retroactive repair): it keeps no word as typed, as its record owns only the
  second word ("one if them" repaired to "one of them" never merges "them" on
  across "of"), and after a merge no word is finished
  (`WordTapRecord.forgetFinished`).
- **Deletion.** Delete within the word removes its last characters. Deleting
  past the word's start, or any other edit, leaves no word owned until the
  keyboard's next own separator, with one exception:
- **Deleting back into the word just finished** (Apple's keyboard brings
  the suggestions back as soon as the caret is in the word; otherwise "ok
  see you at the " then Delete falls back to the status line, and "them"
  typed on shows nothing). A space the keyboard typed right after
  an owned word holding a letter (the space key, or the space a tapped
  suggestion, next word or strip choice brings) finishes it, and the record
  keeps that word (`WordTapRecord.finished`). A Delete of exactly that space,
  with nothing before it but the keyboard's own letters typed after the space
  and deleted again, makes the word the record again, with its points and the
  separator it began after, but only where the proxy then shows exactly that
  word before the caret (`isShown`) and the same text after the caret as when
  its space was typed (kept as an in-process digest, never the text, and
  dropped with the word; own typing never changes it; a caret the host moved
  after an earlier copy of the word, not reported yet, has other text after
  it); otherwise nothing is owned. A strip choice that replaces the word
  and its space at once (another word chosen after a commit key) goes on
  within it the same way, so the word it puts in is finished by its space
  in turn. Its strip shows; further Deletes and letters continue it as if
  it had never been finished, and a commit key corrects it as usual, with
  every tap's point
  (the keys have not moved: a layout change forgets the finished word's
  points too, and hiding forgets the word). Once only: deleting past that
  word's start leaves nothing owned. Not after another separator (a
  punctuation mark, Return, a double space's period), a swiped word, or a
  word the keyboard did not type, and anything that clears the record in
  between (a caret move, a host edit, dictation, the trackpad, another field,
  hiding) ends it. Right after an autocorrection a Delete still reverts it,
  and right after a swiped word it still removes the whole word; a held
  Delete deletes as before (the strip follows each of its character
  deletions, as within any owned word).
- **Hiding** (without it, after "Accom" and an app switch the strip never
  comes back). When the keyboard hides while it owns a word being typed
  in an identified field, the proxy showing it before the caret and nothing
  selected, the editor keeps that word's record, without its points (the keys
  may move before it is typed on) and a digest of the proxy's text before and
  after the caret (an in-process hash; the text itself is not kept). Its own
  again, with its strip, only when the keyboard appears (or the host reports
  something before any key) and the proxy serves an identified field the editor
  has adopted, nothing is selected, and the text before and after the caret
  hashes the same, so it still ends with exactly that word. The identifier
  itself is not compared (measured below). Hosts report the field unchanged
  just after the keyboard appears, a callback the editor cannot tell from an
  outside edit, which forgets the word; the kept word is taken back after it,
  as the text is unchanged. Dropped, never to come back, on
  other text or a selection, and at the first key, swipe, dictation, undo,
  gesture or strip tap after appearing; a proxy without an identity yet decides
  nothing, and a callback reaching a hidden keyboard never takes it. iOS makes a new view controller (and editor) when the keyboard
  comes back after an app switch, in the same process, so the word is kept in
  a slot the process's editors share (`ParkedWordSlot`). Kept in memory only,
  gone with the extension's process, never stored, logged or sent, and never a
  word the keyboard did not type.
  - **Measured** (iPhone 17 Pro simulator, iOS 26.4): after
    switching to Safari and back, Messages and Reminders gave the field a new
    `documentIdentifier` while the text around the caret was unchanged (the
    digest matched). So the unchanged text is what identifies the place: a
    different field holding exactly the same text before and after the caret
    would take the word too, which only offers suggestions for the word that is
    there.
- **Owned and shown by the host.** A correction also needs the proxy's current
  `documentContextBeforeInput` to end with exactly the owned word, because a
  host may reject typed characters (HTML `maxlength`, a native length limit).
  If the word did not start at the field's start, the character before it
  must be the separator the keyboard typed; at a field's start, the reading
  must be exactly the word. A missing, lagging or different reading vetoes
  the correction: the commit key types as usual and the word is disowned.
  This check only ever blocks a correction. **A lagging proxy means a missed
  correction, never a wrong one.**
- **Replacement.** The correction deletes exactly the word's characters the
  keyboard typed (and any apostrophes after them), counted from the record,
  so it never touches text the keyboard did not type, wherever the host has
  the caret. Trailing apostrophes stay after the replacement. The correction
  is inserted first, then the commit key's text as its own `insertText`, so a
  host that acts on `text == "\n"` (Send, Next) still sees Return alone.

**Correction** (`Autocorrector`, pure; reference: localflow-swipe
`tap/autocorrect.py`, the contract there, which this port matches on the
generated fixtures). Inputs: the normalized context before the word
(`TapPrior.normalizeContext`), the word lowercased (a curly apostrophe as
"'"), its points (none for characters without one), the letters layout
(`[PlacedKey]`), the touch model (`TapDecoder.TouchModel`) and
`AutocorrectParams`. Output: the word to commit, the typed word itself (keep)
or a lexicon form.

- **Candidates:** lexicon keys within optimal-string-alignment distance
  `maxEdits` (`maxEditsShort` for words of at most `shortLength` letters).
- **Score:** channel (touch likelihood of each tap at the aligned letter, plus
  omission, insertion and transposition costs; insertions expect a repeat of
  the previous letter or a slip onto its neighbours; with `wSpelling` > 0
  each edit may also be a spelling error, "Spelling channel" below) +
  `lmWeight` × word-model log probability given the sentence's previous
  words.
- **Margin:** the best replaces the word only if it beats keeping the word by
  log(margin): `marginOOV` for a word outside the lexicon, `marginKnown` for a
  lexicon word, `marginApostrophe` when the best is the same word with
  apostrophes ("cant" → "can't"). An infinite margin never replaces.
- **Re-decided taps** (`WordAutocorrect.params(for:setup:)`). A word with a
  tap soft key edges re-decided (its point's nearest letter key is not the
  letter typed, `isRedecided`) is the tap prior's guess, not the finger's: a
  lexicon word it made needs only `softKeyMargin` (2, the bundle's margin for a
  word outside the lexicon) instead of `marginKnown`, at the commit and in the
  strip while it is typed, so the full touch evidence can undo the guess. On
  the benchmark's dev split: 5 more motor slips fixed, none made wrong; a
  margin of about 1 broke a word.
- **Keep.** A result equal to the typed word ignoring case keeps the word,
  except the pronoun I and the names below.
- **Fixed corrections.** "cant" → "can't", "wont" → "won't", "whats" →
  "what's" and "hows" → "how's" (`WordAutocorrect.fixedCorrections`)
  whatever the corrector says: all are lexicon words the margin keeps, but
  are almost always typed for the contraction, as "dont" is. On bundle b34
  every other apostrophe-less form checked ("dont", "im",
  "youre", "didnt", "isnt", "thats", "theyre", "ive", "youll", "theres",
  "hes", "shes", "wouldve", "arent", "itll", "whos", "heres", ...) is
  outside the lexicon and corrected by the corrector. At a sentence's start
  only (the context holds no word of the sentence yet: the field's start, a
  new line, or after ".", "!" or "?"), "lets" → "let's"
  (`WordAutocorrect.sentenceStartCorrections`; otherwise "Lets go" stays
  "Lets"): with no subject before it "lets" can't be the verb. Within a
  sentence it is left to the corrector and the apostrophe twins below ("she
  lets me" keeps "lets", "let's" offered). No other word is as unambiguous
  there: "its" is not ("Its battery is low"). Two words typed run together
  (`WordAutocorrect.runTogetherWords`; otherwise "abit" becomes "habit")
  become the two words, as on Apple's keyboard: "abit" → "a bit", "alot" →
  "a lot", "aswell" → "as well", "atleast" → "at least". The replacement is
  one correction like any other (the strip, the revert, the case below). So
  are 58 very common misspellings known for certain
  (`WordAutocorrect.commonMisspellings`: "definately" → "definitely",
  "recieve" → "receive", "thier" → "their", ...), which the touch model
  never reaches because the letter typed is far from the one meant. Every
  target is a lexicon word and no source is one.
- **Archaic forms** (`Autocorrector.archaicForms`; otherwise "neer" offers
  "ne'er"): twelve poetic contractions ("ne'er", "e'er",
  "o'er", "e'en", "howe'er", "where'er", "whate'er", "whene'er", "whoe'er",
  "tis", "twas", "twere"; the lexicon drops a leading apostrophe) are never a
  candidate, a suggestion, a completion, a spelling match or a next word,
  however likely the model finds them. A word typed as one is kept as typed.
  The reference has no such list; the generated fixtures hold none of them.
- **Vowel rivals** (`WordCorrecting.vowelRival`: "best pizza neer" must not
  become "never" with "near" not even offered). The touch model scores a
  vowel typed for one far from its key as a far miss, yet people misspell
  vowels, so "near" loses to "never" (an omitted "v") on touch alone. For a
  word outside the lexicon of at least four letters
  (`vowelRivalLength`) that the corrector would replace, a vowel rival is a
  lexicon form, of another key than the correction's and not archaic, that
  differs from the word by one vowel (a, e, i, o, u) typed for another vowel
  on a key not beside it in the letters layout (so "i" for "o" or "u" is a
  slip the touch model already weighs), and that the word model finds at
  least 1 in 8 as likely as the correction given the sentence's words
  (`vowelRivalRatio`); the likeliest. With one, the commit keeps the word as
  typed and offers the correction and the rival after it ("neer" →
  `neer / never / near`); while it is typed no correction is pending and the
  strip shows the same three. Fixed corrections never ask. On bundle b34 the
  ratios that set it: "best pizza neer" "near" against "never" 1 in 3.5
  (1 in 7 after "thx so much ill best pizza", 1 in 5 after "best coffee",
  both missed at 1 in 4 on the simulator), "Let's get lanch" "lunch" against "launch" 173 to 1, "Can you sind" "send"
  against "find" 1 in 1.5, while "I'm at the stor" leaves "star" (1 in 28
  against "store") out. The cost, measured on generated typos below: some
  right corrections become a one-tap choice.
- **Evaluation of corrections** (`Tests/CorrectionEvaluation.swift`):
  36 invented messages ending in a vowel slip, a near miss or a word with an
  apostrophe twin, each with what should happen (corrected to the word meant,
  or kept with it offered), run through the whole commit
  (`WordAutocorrect.review`) with taps at the key centres. On bundle b34: 36
  as expected and none changed to a wrong word; the test runs with
  `SORELLO_AUTOCORRECT_BUNDLE=<bundle>` and guards those counts. The completion
  evaluation (57 and 70) and the 58 common misspellings are unchanged. A
  sweep of generated typos of the lexicon's 317 commonest words of four
  letters or more (every seventh, four invented contexts, centre taps):
  neighbour-key slips 440 of 1,056 corrected right before, 429 after (11
  kept with the right word offered first), wrong corrections 54 → 49;
  omitted letters 156 of 212 → 145 (11 kept), wrong 28 → 27; far vowels
  wrong 37 of 370 → 17 (20 now kept with the word meant offered), right 39
  → 37. Of the 50 words kept, the correction was meant in 24, the rival in
  20, neither in 6, about evenly at every ratio tried (1 in 8 to 1 to 1): the
  rule trades silent meaning changes for one-tap choices, not accuracy.
- **Case.** The result is lowercased, then takes the typed word's case: all
  capitals (two letters or more) → all capitals; a capital first letter →
  capital first letter; otherwise lowercase. Capitals typed by hand (an
  acronym, a capital inside the word, a name's capital within a sentence)
  hold the word as typed instead ("Intent guards" below).
- **The pronoun I.** A result that is "i", "i'm", "i'll", "i've" or "i'd"
  (`WordAutocorrect.pronounForms`) takes a capital first letter even when
  typed lowercase. Kept as typed (one letter is below `minLength`, so the
  corrector always keeps "i"), a pronoun typed with a lowercase i is a
  correction too: the capital I, the rest of the word as typed (a curly
  apostrophe stays curly). It is autocorrect like any other correction: off
  with the switch and in the same fields, revertible, and offered in the
  strip ("i", "I").
- **Day and month names** (`WordAutocorrect.capitalizedNames`, also with
  "'s") take a capital first letter the same way, kept or corrected
  ("friday" → "Friday"). "may" and "march" are left out: they are as often
  ordinary words.
- **Two words** (a missed space split, a run-together word): the first takes
  the typed word's case as above, each later one its own capital if it
  always takes one ("iam" → "I am", "Seehow" → "See how", "SEEHOW" → "SEE
  HOW", where the field put the capitals).

**Intent guards** (`CorrectionHold`, `WordAutocorrect.review` and
`typingStrip`; Sorello's own). Signs in the word as typed, and in the field's
text before it, that the word was meant. The commit still asks the corrector;
a held word stays as typed and its correction is offered right after it on
the strip, as for a vowel rival; while the word is typed no correction is
pending. Read in memory from the record and the editor's text before the
caret, never stored, logged or sent. Fixed corrections are made regardless,
and no hold stops an apostrophe being put back ("DONT" → "DON'T").

- **Acronym:** all capitals, two letters or more ("API", "SQL", "JSON"), unless
  Caps Lock is on or the field capitalizes every character.
- **A capital inside the word** ("iPhone", "macOS", "SwiftUI", "GitHub"), with
  the same exception.
- **A name's capital:** a capital first letter within a sentence (where
  `AutoCapitalization` would not capitalize in a `.sentences` field: not at
  the field's start, a new line, or after ".", "!" or "?"), in a field that does
  not capitalize every word: Shift was pressed for a name ("i met Kieran").
  A correction to a day or month name is made ("Firday" → "Friday").
- **A stretched word:** three or more of one letter at the end, or four or
  more anywhere, where the word with the stretch cut to one or two letters is
  a lexicon word (`WordCorrecting.isWord`) or a chat word ("sooo", "yesss",
  "heyyy", "lmaooo", "loooove"). A correction that only takes one letter out
  of the stretch is made: a double tap ("threee" → "three"). Three of a letter
  inside a word ("sunnny") is no stretch.
- **Primed:** the same word, of four letters or more, ignoring case and outer
  apostrophes, is already a word of its own in the field's text before it: a
  name or term used in this message ("Sonder ... the sonder"). Shorter words
  are not: a short typo is typed the same way again ("teh ... teh").
- **Profanity** (`WordAutocorrect.profanity`): a commit never puts a profane
  word in for a word that is not one ("i was ducking" stays), as a
  correction, a split, a merge or a retroactive repair, and the strip never
  offers one for it (a suggestion, a spelling match or a vowel rival; a
  profane vowel rival is no rival, so it does not keep the word either). A
  merge is judged against the words as typed ("di ck" never merges). A
  profane word typed is corrected as any other ("fuckin"
  → "fucking"). A profane word that soft key edges made
  (`WordAutocorrect.softKeyRestoration`): when a tap of it was re-decided
  (its point's nearest letter key is not the letter typed) and the nearest
  keys' letters spell a lexicon word that is not profane ("duck" aimed, the
  u's edge typed "i"), the commit puts that word in, cased as typed, as a
  fixed correction (revertible; no hold, merge or repair applies to it), and
  the strip while typing shows it pending as any fixed correction.
- **Merges** need both words free of a hold other than "primed", and never
  merge into profanity.

**False-positive guards** (`AutocorrectGuards`; Sorello's own). Checks on the
corrector's choice that only ever keep a word the reference would change.
`AutocorrectGuards.reference` turns every one off and is the reference's
choice bit for bit: `Autocorrector` defaults to it, and the generated
fixtures and the brute-force transcription of the contract run against it.
The keyboard's corrector (`AutocorrectLoader`) uses
`AutocorrectGuards.standard`. A guard never applies to a form of the typed
word's own letters (an apostrophe put back).

- **Monotone keep** (`monotoneKeep`). Keeping a lexicon word scores at least
  what keeping a word outside the lexicon would: its weighted model log
  probability is floored at `lmWeight` × log P("<unk>") + `logOOV`. The LSTM
  gives a rare form "<unk>"'s class times its frequency's share, which for
  bundle b34's lexicon (u = 0.809, log Z_rare = 16.98, beta = 0.0722) is below
  log P("<unk>") + `logOOV` (−16.12) for every rare form of frequency 31 or
  less (55,326 of its 141,373 rare forms): a valid rare word was easier to
  replace than gibberish.
- **Crisp taps** (`crispReach`, `crispMargin`). When every tap of the word is
  within `crispReach` letter pitches of its key's centre, a correction that
  reads one of them as a slip needs `crispMargin` more: a letter typed for a
  neighbour's of the same position ("sonder" → "wonder", "tine" → "time") or a
  typed letter left out that repeats neither letter beside it ("xcode" →
  "code"). Spelling's edits are left alone: two letters swapped, a letter
  left out or doubled, a vowel far from the one meant. A tap at its key's
  centre is rarely a slip onto the next key; the suggestion is still
  offered.
- **Runner-up gate** (`rivalMargin`, `unknownRivalMargin`,
  `rivalModelLead`), the one check between corrections. The best correction
  needs these odds over the best other form a commit may put in (none below
  the tail tier's target floor, Refinements), each worth `crispMargin` less
  where it reads a crisp tap as a slip; else the word stays as typed with
  both offered. Forms of the best's key and of the typed word's own key
  ("its", "it's") are no rivals. A lexicon word needs `rivalMargin`; a word
  outside the lexicon, or a tail word (Refinements), the larger of
  `rivalMargin` and `unknownRivalMargin`: no word typed as meant stands
  against the corrections, so they must be further apart. Unless the word
  model alone favours the best over that rival by `rivalModelLead`: the
  sentence has decided ("Thanks for the halp" is "help", though the touch
  model favours "halo").
- **A run of words outside the lexicon** (`oovRunMargin`): a correction of a
  word outside the lexicon right after another (not a chat word) needs these
  odds more: foreign phrases, names and terms come in runs.
- **Values** (`standard`): `monotoneKeep` on, `crispReach` 0.25,
  `crispMargin` 3, `rivalMargin` 4, `unknownRivalMargin` 6,
  `rivalModelLead` 300, `oovRunMargin` 3, chosen with the refinements'
  `standard` on the development halves of two autocorrect benchmarks
  (generated typing, and real phone taps replayed; bundle b34, iPhone
  402-point letters layer; the held-out halves never tuned on).
  `rivalMargin` 4 is the largest that keeps the correction evaluation's 36
  cases (5 keeps "halp"). `unknownRivalMargin` keeps the 36 up to 9 (at 10
  "sind" is kept with no correction for a vowel rival to stand beside, so
  "send" is not offered); 6 corrected the most words less wrong ones, and
  above it more real motor slips ("seminara") were kept. `rivalModelLead`
  300 keeps "Thanks for the halp" (at 1,000 it is kept as typed).
  `crispMargin` 3 is the least that keeps "try xcode" and "the sonder"; the
  benchmark taps most typos at key centres, which a person rarely does, so
  it overstates the cost. Monotone keep and `oovRunMargin` change little on
  the benchmarks (few rare lexicon words typed as meant, no runs of foreign
  words); both are kept for the contract above.
- **One numeric path.** A commit's review scores every form from the
  context's read-out (`WordModel.readOut`), as `predictions` does,
  computing it when it is not cached, so what is cached never changes a
  decision: the read-out's Float32 logits and a single word's Float64 dot
  product differ in the last bits.

**Missed spaces** (`Autocorrector.split`, reported with the review as
`WordReview.split` and while typing as `WordPredictions.split`; Sorello's own,
the reference has none). Words typed with the space left out ("seehow",
"ontheway"), or with the space bar aimed at and a bottom-row letter typed
instead ("ofbthe"), become the words:

- **Which runs:** a word outside the lexicon (a lexicon word is never split:
  "therapist"), of at least `splitLength` (4) letters, letters and
  apostrophes. The commit's other rules hold as for any word (owned, shown,
  not reverted, never-correct or a chat word, not secure, ...).
- **Splits:** every position, the space either omitted between the two
  parts, or taken as the letter's tap (a letter strictly inside the run).
  Both parts are lexicon forms typed exactly, of two letters or more or "a"
  or "i", not archaic, and not the same word twice ("hehe" stays). A part
  typed with an apostrophe is that form exactly ("i'mgoing" → "i'm going");
  one typed without may be any form of its letters ("dontknow" → "don't
  know").
- **Score:** the same channel and word model as a correction. The channel is
  keeping's (every typed letter matched at its tap), with log `pOmit` for an
  omitted space, or, for a letter typed for the space, match + that tap's
  log likelihood as the space bar in place of the letter's (a letter
  without a point is never the space bar); plus `lmWeight` × (log P(first |
  the sentence's words) + log P(second | those and first)). A tap's
  likelihood as the space bar is the touch model's at the space bar, and for
  a letter on a key of the bottom row over the space bar (its centre within
  the space bar's width) mixed with a slip up onto it (`slipSpace`, 0.3 × the
  touch model's main Gaussian, without its tail, about the point where the
  key's centre line meets the space bar's top edge). The touch model alone
  makes a tap in the middle of "b" about e^-9 as likely the space bar as the
  letter, and "thanksbagain" stayed.
- **Margins:** a split is one more candidate for a word outside the
  lexicon: the best replaces the word only if it beats keeping it by the
  same margin a single-word correction needs (`marginOOV`; an infinite one
  never splits), and beats the best single-word candidate outright
  (`splitOverCorrection`, 1): a likelier single-word correction wins. A split
  with a letter taken for the space bar must also beat the best split keeping
  every letter by `slipOverLetters` (20) when that one comes within 20 of
  the margin: the touch model cannot tell a letter tapped in its middle
  from a slip onto it, so "dead socall" stays "so call" although the model
  finds "so all" 35 times likelier. Fixed corrections ("alot" → "a lot")
  come first; no vowel rival or apostrophe twin is asked for a split.
- **Three words** (`threeWordLength`, 6 letters or more): both spaces left
  out (log `pOmit` + log `secondOmit`, 0.1: spaces left out come in runs),
  each word common (lexicon frequency at least `commonFrequency`, 80: about
  the 30,000 commonest forms of bundle b34's 157,373), by `threeWordRatio`
  (20) against keeping the run and against the best single-word candidate,
  and above the best two-word split ("ontheway" → "on the way", "wanttogo"
  → "want to go"). With log `pOmit` twice "ontheway" after "i am" beat
  keeping it by 5 to 1 and "letmeknow" by 3 to 1.
- **Long runs and a typo in one word.** Keeping a word outside the lexicon
  pays one flat `logOOV`, whatever its length, while a two-word split pays two
  word probabilities and its channel penalty, so longer out-of-lexicon runs
  with content words or a typo fall short of keeping them. When no flat-bar
  split wins:
  - **Long exact runs:** above `longSplitLength` (11 letters, so 12 letters or
    more, leaving 8–11 letter brand and tech compounds untouched), an omitted-space
    split of two lexicon words lowers its keep bar by `longSplitCredit` (1.5 nats
    per letter above `longSplitLength`, capped at `longSplitMaxCredit`, 8.0),
    competing against the full single-word candidate score (including the
    built-in spelling channel and grapheme rewrites) as well as the motor-only
    single-word score ("biggerapartment" → "bigger apartment", "batterycharge"
    → "battery charge").
  - **Slipped-space runs without an exact compound:** when the run has no
    omitted-space split into two common words (so it is not a compound like
    "cloudflare" or "smartwatch"), an exact split taking a bottom-row letter
    over the space bar for the space between two common words lowers its keep
    bar by `typoSplitCredit` (2.0 nats per letter of the remaining letters above
    `typoSplitLength`, capped at `typoSplitMaxCredit`, 14.0), competing against
    the full single-word score by `typoSplitRatio` (10) and against any
    letter-preserving split by `slipOverLetters` (20): "withdrawalnslip" →
    "withdrawal slip", "theyvfinally" → "they finally". Giving exact slipped
    splits the same length budget as typo splits ensures a zero-typo slipped
    reading always wins over inventing a typo on top of it.
  - **A typo in one word** (`typoSplitLength`, 6 letters or more), only when no
    exact split wins and the run has no omitted-space split into two common
    words: two common words, with either the space left out or a bottom-row
    letter over the space bar tapped for the space (still beating any
    letter-preserving typo split by `slipOverLetters`, 20), one typed exactly
    (keeping any apostrophe typed in that half: "i'mgoign" → "i'm going",
    "don'tknwo" → "don't know") and the other (`typoPartLength`, 3 letters or
    more, without apostrophes) one edit from what was typed, scored with that
    word's motor correction channel. It lowers its keep bar by `typoSplitCredit`
    (2.0 nats per letter above `typoSplitLength`, excluding any slipped space
    letter, capped at `typoSplitMaxCredit`, 14.0), and must beat that keep bar
    by `max(marginOOV, typoSplitRatio)` and beat the full single-word candidate
    score by `typoSplitRatio` (10): "seehwo" → "see how", "keyboardtodat" →
    "keyboard today", "keyboardntodat" → "keyboard today", "thekeybaord" →
    "the keyboard", while a misspelled single word ("independant", "restaraunt")
    still corrects as one word.
- **Three letters** split only into "a" or "i" and a short function word
  (`shortSplitWords`: "am", "in", "of", "to", ...), the space left out, by
  `shortSplitRatio` (25) against keeping the run ("iam" → "I am", "ofa" →
  "of a"), and never typed with a capital (`WordAutocorrect.allowedSplit`):
  "Ina" and "Isa" are names.
- **Commit:** a split is a correction like any other: one edit deleting the
  run's characters the keyboard typed, then the two words and the commit
  key's text; the strip offers the run as typed first; a Delete right after
  reverts it to the run, remembers the run as reverted and offers to never
  correct it.
- **While typing:** the strip marks the split as the pending correction, the
  run quoted ("Suggestions while typing").
- **Cost:** for a run with no single-word candidate (the usual one), only
  the taps' touch table is built, never the channel's buffers. One lexicon
  lookup per part, the first word's probability from the context's read-out, and a word-model call for the second only for a
  first word likely enough to reach the margin; the commit reuses the
  keystroke's analysis. On bundle b33 (optimized build, M-series Mac), typing
  the evaluation's messages with every other space left out (1,716 keys), a
  key took median 0.31 ms and p95 1.55 ms, as before splits (0.31 and 1.54);
  the commit key median 0.013 ms, p95 0.021 ms (before, p95 0.29 ms: a run
  with no candidate was analyzed again at the commit).

**Accidental spaces** (`Autocorrector.merge`, `WordAutocorrect.review`'s
`merges`). Two words typed with a space where none was meant become one: a
bottom-row letter's tap landing on the space bar ("deli ate", "a out" →
"delicate", "about"), or a space tapped for nothing ("to morrow", "addre ss"
→ "tomorrow", "address"). A space typed one letter early or late ("th ecar",
"thec ar") moves:

- **Which words:** at a commit key after an owned word, the word before its
  space and that space's point ("The space tap", Owned words) still owned
  with it, both words letters only, neither reverted, never-correct nor a
  chat word, the pair not reverted, and no fixed correction of the second
  word. When the space's commit corrected the word before it, the word as
  typed is the first word ("di ner", "do" shown, → "dinner"), and what the
  correction put in is what the merge replaces.
- **Merged words:** the lexicon forms (not archaic; none with an apostrophe
  when the letters have a form without: "la ds" → "lands", not "land's") of
  the first word, a letter and the second word, for each letter whose key the
  space tap is near: its touch likelihood at least `mergeTouchFloor` (1 in
  30) of the space bar's. The touch model's tails flatten out across the
  space bar (at its bottom a tap is only about e^8 likelier the space bar than
  the letter above), so without the floor a sure enough word model would
  merge wherever the space was tapped; with it, only a tap within about the
  space bar's top quarter (10 of 43 points on a 402-point iPhone). And the
  same of the first and second words alone, the space typed for nothing:
  never a pair of lexicon words in `keptPairs` ("every day", "may be", "in
  to", "a lot", "set up", "log in", ...) or after "a" or "i"; a second word
  of one letter only after a word outside the lexicon ("agai n", not "than
  k": the "k" was more likely an "i"). Merged words have at least
  `mergeLength` (4) letters, or three when either word is outside the
  lexicon or a single letter other than "a" and "i" ("a n d" → "and").
- **Moved spaces:** both words typed of two letters or more, the space one
  letter earlier or later, both sides lexicon forms of two letters or more
  or "a" or "i".
- **Score:** the typed letters score the same either way and cancel. A
  merge scores the space tap's touch log likelihood at the letter plus
  `lmWeight` × log P(merged | the sentence's words); a space typed for
  nothing the space bar's plus log `pInsert`, a moved space the space bar's
  plus log `pTranspose` and the two words in turn. Keeping scores the tap at
  the space bar plus `lmWeight` × (log P(first | the words) + log P(second |
  those and first)), with log P("<unk>") + `logOOV` for a word outside the
  lexicon. The first word as the correction at its space put it in, and the
  second as a commit would otherwise correct or split it, are readings to
  beat too, each with its channel from its taps against keeping it, as a
  correction is scored (a split's words with their spaces left out).
- **Margin:** the best (ties: one word before two, higher frequency, then
  the first form) replaces the words only if it beats the likelier reading
  by `mergeRatio` (20), or `knownPairRatio` (100) for a space typed for
  nothing or moved between two lexicon words (or a first word of one letter
  before a lexicon word, "d inner"), or `commonPairRatio` (10,000) for a
  space typed for nothing between two common words: lexicon words of
  `commonPairLength` (4) letters or more and AOSP frequency
  `commonPairFrequency` (60) or more each ("earth quakes", "break fast"),
  most likely typed as two however much likelier the word model finds the
  compound (real taps of "earth quakes" merged at 100 and 1,000). Otherwise
  the commit goes on as for the second word alone.
- **Owned and shown.** A merge deletes across the space, so besides the
  second word being shown (above) the proxy's text before the caret must end
  with exactly the separator the first word began after, the first word, the
  space and the second word (or be exactly them at a field's start;
  `WordTapRecord.finishedIsShown`), and the text after the caret must hash
  the same as when the space was typed (the digest "Deletion" keeps; a caret
  the host moved after an earlier copy of both words, not reported yet, has
  other text after it). Anything else vetoes the merge and the second word
  commits as usual: **a lagging proxy means a missed merge, never a wrong
  one.** The deletion counts the characters from the record, so it never
  touches text the keyboard did not type.
- **Commit:** one edit deleting both words (the first as shown) and the
  space and inserting the merged word (or the two words with the space
  moved), cased as the two words typed together, then the commit key's
  text. The strip offers the two words as typed, then the merged word. A
  Delete right after (in the same field, while the commit record holds, not
  after Return) puts both words and the space back, the caret after them,
  owned as before, and remembers the pair as reverted; so does choosing the
  two words on the strip, and choosing the merged word back undoes that.
  There is no "Never correct" offer for a pair. After a merge no word is
  finished: a Delete of the space after it does not take the merged word
  back.
- **Cost:** one touch read-out of the space tap and up to 31 lexicon
  lookups at a commit key after a space tap with a point; word-model calls
  only when a merged word or moved space exists.
- **Double space.** A second space tapped where a bottom-row letter's tap
  lands (a letter's touch likelihood there at least `mergeTouchFloor` of the
  space bar's, `WordCorrecting.spaceTapMayBeLetter`) types a space, not the
  double space's period, where autocorrect runs: "to buy" with the b on the
  space bar went out as "to. uy". On the benchmark's dev split 14 of 8,991
  messages got such a period; the rule took 2 words and 2 sentences back.
  Not when it lands within half a letter pitch of the first space's tap
  (`KeyboardEditor.isSameSpaceTap`): a double tap of the space bar's top edge
  in one place is meant, and types the period. A first space without a point
  (another key) decides nothing.

**Retroactive repair** (`WordCorrecting.retroactiveRivals`, `retroactive`;
`WordAutocorrect.review`'s `retroactive`). Before the next word is typed
nothing tells "Were you" from "We're going"; the next word does. One word
back, never further:

- **Rivals.** A lexicon word kept as typed at a space (not corrected, split,
  fixed, held as typed by an intent guard, reverted, never-correct or a chat
  word) keeps up to three rivals with
  it after its space (`WordTapRecord.Finished.rivals`, in memory): its
  apostrophe twin, if any ("were" and "we're", "its" and "it's"), then the
  likeliest other forms at least `retroactiveFloor` (1 in 1000) against
  keeping it, each with its posterior log odds as the commit scored it
  (channel plus `lmWeight` × model). From the keystroke's analysis: no model
  call.
- **The next word.** At the commit key after the next word, when that word is
  a lexicon word kept as typed, the word before still has its rivals and the proxy shows
  both words exactly as a merge needs (`finishedIsShown`, the same text after
  the caret), each rival scores its odds + `lmWeight` × (log P(next | the
  words, rival) − log P(next | the words, word)). The likeliest that beats
  keeping the word by `retroactiveTwinRatio` (6, what a commit asks of a twin)
  for the twin, `retroactiveRatio` (15) for another form, replaces it. A merge
  wins over it. Never for a word before with any hold (`CorrectionHold`,
  judged on its own text before it: an acronym, inner capital, name, stretch
  or primed word is typed as meant), nor to a rival that brings in profanity
  (`introducesProfanity`: such rivals are dropped before scoring). A rival
  that could not reach its margin even if the next word were certain after
  it is not read: in ordinary text most cost no model call, and at most three
  LSTM steps otherwise.
- **Commit:** one edit deleting both words and the space the keyboard typed
  and inserting the rival, cased as the word was, a space and the next word as
  typed, then the commit key's text. The strip offers both readings. A Delete
  right after (as for any correction) puts both words back as typed, the caret
  after them, and remembers the first as reverted; so does choosing the typed
  words on the strip. No "Never correct" offer. The next word stays the
  keyboard's own, as after a split, with no rivals.
- **Chosen on the benchmark's dev split**, with right context: every word
  meant as typed scored at most 1 to 2.6 against its rival ("Were you" 1 to
  27, "the dog wants its own" 1 to 10, "sign the form please" "forum" 1 to
  20), the repairs 1.8 to 20 ("Were going" 20, "Well be" 13, "one if them"
  17, "a gift form my" 17, "I think its fine" 2.4, "Its raining" 1.8). At 6
  and 15 the right-context cases went 0 → 4 of 6 and one left-context case
  more, with no word typed as meant changed anywhere in the split.

**Evaluation of spaces** (`Tests/SpaceEvaluation.swift`): 60 invented
messages run through the whole commit with taps at the key centres. Each
boundary typed with its space left out (388) and with the space bar tapped
low as the bottom-row letter above it (388, the letter's key 2 points above
its bottom edge); each word with a bottom-row letter above the space bar
typed with the space bar tapped 2 points below its top under that letter
(123); against every word as meant (448), a neighbour-key slip of every word
of four letters or more (223), 80 names, 56 brand and place names made of
words, 64 chat spellings and stretched words, and every pair of words typed
with the space tapped high under each bottom-row letter (1,940). On bundle
b33 (`marginOOV` 2): spaces left out 359 split right, 4 changed to another
word (a likelier single word: "wasa" → "was", "avery" → "very"), 25 kept;
letters for the space 327 right, none wrong; merges 119 right, none wrong
(the 4 missed would merge into three-letter words: "and", "one"); no word
as meant, slip, name or chat spelling split, 2 brand names split into their
words ("taco bell", "trader joe's"), no pair merged. Without splits the
spaces left out gave 23 wrong single words and none right. The test runs
with `SORELLO_AUTOCORRECT_BUNDLE=<bundle>` and guards those counts; the
correction (36 of 36) and completion (57 and 70) evaluations are unchanged.
Chosen on the same cases: a split margin of 5 split 14 fewer spaces left out
and 26 fewer letters (and missed "seehow" at a message's start, 4 to 1
against keeping it), 20 another 34 and 46; a margin against the single-word
correction as large as against keeping let it win 6 more ("lunchon" →
"luncheon"); before "outta", "hehe", "shoulda" and "coulda" were chat words
and parts could repeat, a margin of 1 split all four; three-letter runs
gained 2 and split names like "isa"; letting lexicon words split gained 4.
Merges were the same at every margin from 1 to 20 (119), 117 at 1000, and
no pair merged at any of them.

Since then the evaluation also types each word of four letters or more with
a space at the space bar's centre at each position inside it (939), and
every pair of words with the space at the space bar's centre (388), which
must neither merge nor have its space moved (a moved space counts as a merge
for the pairs too). On bundle b34, with the slip onto the letters over the
space bar, three-word and typo splits, spaces typed for nothing, moved
spaces and three-letter merges: spaces left out 365 right, 2 wrong;
letters for the space 387 right, none wrong; merges 123 right, none wrong;
spaces typed inside a word 829 merged right, none wrong; no pair merged or
moved, high or centred; clean words, slips, names and chat spellings
unchanged. Chosen on these and on development cases typed through the whole
keyboard: `slipSpace` 0.3 against 0.15 split 9 more letters tapped in their
middle for the space; without `slipOverLetters` two runs typed as meant lost
a letter ("socall" → "so all", "oncan" → "on an"); `knownPairRatio` 20
merged 8 more spaces inside words and no pair, 100 is kept for room.

**Word models** (`WordModel`; reference: `tap/wordlm.py`, `tap/wordlstm.py`).
All give log P(word | the sentence's previous words) over the lexicon's forms
plus "<unk>" and "</s>", and cache by sentence context. The sentence's words
(`Autocorrector.sentenceWords`) are the word tokens of the normalized context
after its last "." that ends a sentence. Unlike the reference's, with
`AutocorrectGuards.standard` (`abbreviationPeriods`) a "." between
two digits ("3.5", "v2.0") or right after an abbreviation
(`Autocorrector.abbreviations`: "dr.", "mr.", "mrs.", "ms.", "st.", "vs.",
"etc.", "e.g.", "i.e.", "jr.", "sr.", "prof.") does not end one, so the word
after "Dr." is no sentence's first word. `AutocorrectGuards.reference` ends
one at every ".", as the reference does, bit for bit.

- `unigram` (W0): the lexicon's AOSP frequencies; no file.
- `ngram` (W1): an interpolated Kneser-Ney word trigram, pruned to a size
  budget; "LFWN" file.
- `lstm` (W2): a small word LSTM with tied embeddings; "LFWR" file. Matrix
  products use Accelerate. States are cached by context, at most
  `LSTMWordModel.cacheLimit` (16), least recently used out first.

The binary formats ("LFWL" lexicon, "LFWN", "LFWR", "LFWE" spelling tables)
are defined in localflow-swipe `tap/export_word_ios.py`, little-endian, and
read by mapping the file (the tables are not copied into memory; the small
LFWE tables are widened to Double once). Parity:
`iOS/Tests/AutocorrectFixtures.swift` is generated by
`python -m tap.export_word_ios fixtures` from synthetic lexicons and models.

**Spelling channel.** The channel above models the finger: a tap far from the
intended key, a doubled or slipped letter. The spelling channel adds a second
explanation of each edit: the writer misspelled the word and the finger typed
it as aimed. Reference: localflow-swipe `tap/autocorrect.py` ("Spelling
channel") and `tap/spelling.py` (`SpellingTables`); this port matches it on
the fixtures and on a brute-force transcription in the tests.

- **Tables** (`SpellingTables`): natural-log edit probabilities, letters a–z
  0–25 and 26 for the start of a word (START): `sub[c, x]` (x typed for
  intended c), `dele[p, c]` (c left out after p), `ins[p, x]` (x typed extra
  after p), `trans[c, d]` ("dc" typed for "cd"). The `sub` and `trans`
  diagonals are −∞; every other entry is finite and at most 0.
- **Score.** With `wSpelling` > 0 and tables, each step of an alignment that
  is an edit scores logaddexp(motor, log `wSpelling` + spelling), motor its
  score above and, with m = log(1 − pOmit − pInsert − pTranspose) and t(x)
  the step's tap's touch log likelihood at key x (0 for a letter without a
  tap typed as x):
  - typed x at candidate letter c ≠ x: m + `sub[c, x]` + t(x) (a letter
    without a tap can be a substitution through this term only);
  - candidate letter c omitted after candidate letter p (START for the
    first): `dele[p, c]`;
  - typed x inserted after candidate letter c (START before the first; the
    motor term still judges it against the first): m + `ins[c, x]` + t(x);
  - candidate letters p, c typed as c, p: 2m + `trans[p, c]` + the motor
    term's two touch log likelihoods.

  A match has no spelling alternative, so keep's score is unchanged. Edits
  count against the limit as before. Suggestions rank the same scores.
- **Off is exact.** `wSpelling` 0 (the default) ignores the tables: the
  scores are the motor channel's, bit for bit.
- **Invalid weights.** A negative, NaN or infinite `wSpelling` keeps every
  word. A corrector without tables ignores `wSpelling` and scores motor-only;
  the bundle checks keep a preset from reaching that.
- **Data.** The tables are aggregated edit probabilities learned in
  localflow-swipe from Wikipedia's "Lists of common misspellings/For
  machines" (CC BY-SA 4.0) and the Aalto typing37k dataset (Palin et al.
  2019). No word or sentence of either ships.
  `Resources/Swipe/LICENSE-spelling-data.txt` credits both and rides in the
  bundle with the other licences.
- **Cost.** The omission and transposition terms mixed with the motor costs
  are computed once per parameters and cached, and three rows of 26 per typed
  letter once per word, before the candidates are scored. The alignment's
  inner loops only read them, with no allocation.

**Refinements** (`AutocorrectRefinements`; Sorello's own, the reference has
none). The bundle's corrector models the finger; these add what it misses
about the writer: what is scored, and what a commit may put in. Whether it
does is the false-positive guards' (above), whose runner-up gate is the one
check between corrections. The keyboard's corrector (`AutocorrectLoader`) has
`AutocorrectRefinements.standard`; a corrector made with `.none` is the
reference, bit for bit, and is what the fixtures hold. Everything else in
this section ("Spelling channel" included) is unchanged by them.

- **Built-in spelling channel.** For a bundle without its own spelling tables
  (bundle b34 has none), a word outside the lexicon of at least
  `spellingLength` (7) letters is scored with the spelling channel above,
  with `SpellingTables.builtIn` at weight `spellingWeight` (6). A bundle
  with tables decides with them alone (`wSpelling` 0 is the motor channel).
  A lexicon word, a shorter word (one vowel away from a short word is
  another word, and names and terms of six letters, "mateus", "pytest",
  read as misspellings of common ones) and a stretched word (three letters
  alike in a row, "sooo", "yesss", spelt so on purpose) are scored by the
  motor channel. The built-in tables are a writer's errors by class of
  English spelling, not by word (`SpellingClasses`, natural logs): a vowel
  (a, e, i, o, u, y) for another −3.5; a consonant for one that sounds alike
  (c/k, c/s, s/z, g/j, f/v, b/p, d/t, m/n, k/q, c/q) −4.5; any other
  substitution −14; a doubled letter written once −2, a single one twice
  −2.5; a vowel left out −4, written extra −4.5; a letter often silent (b,
  c, d, g, h, k, l, n, p, s, t, w) left out −5; any other left out −12,
  written extra −13; two vowels swapped −2.5, any other two −4.5. No word
  list, and no data of any corpus, ships.
- **Missed spaces against spelling.** A split ("Missed spaces") is weighed
  against the best single word scored by the motor channel alone: "thani" is
  "than i", not a misspelt "than". That single word is read only when there
  is a split to weigh.
- **Tail tier**, by AOSP frequency (0–255). A form of frequency below
  `targetFloor` (1), or of a key of one or two letters below
  `shortTargetFloor` (100), is never put in by a commit key, only offered
  (not "amd", "os", "yo", "ta"), nor a runner-up. A lexicon word typed with
  a frequency below `tailFrequency` (1), or of at most three letters below
  `shortTailFrequency` (100), is replaced at `tailMargin` (3) instead of
  `marginKnown` by a form at least `tailLead` (60) more frequent ("amd",
  "ta" after "lands" → "at", "fro" after "pasta" → "for"), under the
  runner-up gate of a word outside the lexicon.
- **Two-slip short words.** A word outside the lexicon of `shortSlipLength`
  (3) letters, which `maxEditsShort` 1 leaves without the word meant: the
  lexicon keys (keys with forms, not only the start of longer keys) of the
  same length with two of its letters slipped onto neighbouring keys
  (`neighbourReach`), scored by the motor channel with two edits and the
  word model, replacing it only at `shortSlipMargin` (e⁸, about 3,000)
  against keeping it ("upu" → "you", "yhw" → "the").
- **Grapheme rewrites**, part of the built-in spelling model (none for a
  bundle with its own tables). A word outside the lexicon of at least
  `graphemeLength` (4) letters: the lexicon keys one rewrite of an English
  spelling of one sound for another away (`GraphemeRewrites`, both ways: ph
  and f, ck and k or c, gh and f or nothing, tion and sion, ance and ence,
  able and ible, ough and uff, ow or o, wh and w, ...; the first
  `graphemeVariants`, 8, found, generated only until then and none longer
  than the lexicon's longest key), scored keeping's channel plus log
  `graphemeCost` (0.05) and the word model: beyond the edit limit an extra
  candidate, within it the higher of the two scores (an extra candidate too
  when the taps did not reach it, a letter typed without a point). A split's
  single-word rival ("Missed spaces") counts them by the taps alone: a
  rewrite reached only by the rewrite is no rival.
- **British spellings** (`BritishSpellings`). A word outside the lexicon
  that one British spelling rule turns into a lexicon key with a common form
  (AOSP frequency at least 64, `BritishSpellings.commonFrequency`; "our" for
  "or", "ise" for "ize", "ence" for "ense" on the British stems "defence",
  "offence", "licence" and "pretence", a final "tre" or "bre" for "ter"
  or "ber", "ll" for "l" before a suffix "ed", "er" or "ing", "ogue", "mme",
  "dgement"; "whille" and "expence" are typos, not British) is kept as
  typed: "colour", "realise", "centre" stay, with the American spelling
  offered (and not "cooler" put in for "colour"). The rules, not a word
  list.
- **One decision.** `correct`, the review and the predictions while typing
  decide the same way: `correct` is the review's correction.
- **Chosen on** the development halves of the autocorrect benchmarks (the
  guards' Values), every value above: against the reference they correct
  many more misspellings within two edits, and fewer motor slips wrongly.
  `spellingLength` 7 and `spellingWeight` 6 over 6 and 4: fewer names, terms
  and real typing slips read as misspellings, as many corrected. Misspellings
  three or more edits away, which no correction reaches, are changed to a
  nearby word more often than by the reference, many of them the word meant
  in another form ("garenteed" → "guaranteed" for "guarantee").
- **Cost.** The built-in terms as the bundle's (above). The two-slip and
  grapheme candidates are at most a few dozen lexicon lookups, added into the
  corrector's scored forms, which like its search buffers are kept from word
  to word and released by `forgetContext`; a split's motor-only rival is one
  more channel pass, only when there is a split to weigh.

**Commit record.** A commit that shows the strip or arms a revert (below)
records its edit in the editor's `ExpectedDocument`, the same record as a
swiped word's ("Swipe anchors", [Swipe typing](#swipe-typing)): the deleted
word and the inserted correction (or nothing), then the commit key's text,
witnessed by the strip's word (the correction when one was made) followed by
the commit key's text. The strip and the pending revert share that one
record, so the editor holds at most one between calls, the swipe anchors'
included. "The record holds" below means the swipe anchors' rule for it.

**Revert.** Delete pressed right after an autocorrection, with nothing typed
or moved in between, replaces the correction and its commit key's text with
the typed word, the caret right after it. It deletes only what the keyboard
inserted.

- It applies only in an identified field with the identity the correction
  was made in, while the commit record holds. Return never arms a revert, as
  it can move focus before the proxy reports the next field. Otherwise Delete
  is a plain Delete.
- A revert restores the word's record, owned, and remembers the typed word,
  lowercased, as reverted for the life of the keyboard instance (in memory,
  across hiding). Reverted words are checked before the corrector is asked.
- Any other key action (Shift and layer keys included), a swipe, dictation, a
  caret move, the trackpad, a field change and hiding end the pending revert.
- A revert never stores the word; it makes the "Never correct" offer (below).
  A merge's revert puts both words back and remembers the pair ("deli ate")
  as reverted, with no offer ("Accidental spaces").

**Suggestion strip.** After a commit key other than Return (which may move
focus), the candidate strip ([Swipe typing](#swipe-typing)) shows what
autocorrect considered:

- **Its words:** the typed word first, then the correction (if any), then the
  corrector's suggestions, up to three, each in the typed word's case with
  its trailing apostrophes. The word in the field is emphasized.
- **Accented forms** (`WordAutocorrect.accentedForms`): 36 English
  words that keep their accents ("café", "résumé", "naïve", "fiancé",
  "cliché", "jalapeño", ...), by their plain lexicon form. Typed as the plain
  word, the accented form is offered beside it, after a commit key and while
  it is typed, in the typed word's case, as a spelling match is (it always has
  a slot). Never a correction: Space keeps the word as typed.
- **Apostrophe forms** (`WordAutocorrect.apostropheForms`; otherwise "ill
  be back" keeps "ill" with no "I'll"): ten real words
  commonly typed for a contraction ("ill" → "I'll", "id" → "I'd", "well" →
  "we'll", "were" → "we're", "wed" → "we'd", "hell" → "he'll", "shell" →
  "she'll", "shed" → "she'd", "its" → "it's", "lets" → "let's") offer the
  contraction beside the word as the accented forms do, whatever the
  context. Never a correction from this table (the corrector's own
  apostrophe margin still applies, as below; "lets" at a sentence's start is
  a fixed correction, above).
- **Apostrophe twins** (`WordCorrecting.keepsWordOverTwin`; otherwise at a
  sentence's start "Were you there?" goes out as "We're you there?"). A
  lexicon word and its twin, the same letters with an apostrophe,
  share a key, so the corrector picks between them by the word model alone,
  and before the next word is typed a sentence's start can't tell them apart.
  The commit replaces a lexicon word with its twin only when the twin is at
  least six times as likely given the sentence's words
  (`Autocorrector.twinRatio`); otherwise it keeps the word and offers the twin
  after it, and while the word is typed no correction is pending. On bundle
  b34, at a sentence's start, "we're" is 4.7 times "were" (kept), "I'll" 7
  times "ill", "I'd" 10 times "id" and "she'll" 12 times "shell" (corrected);
  after "Yes", "I hope" or "I think" "we're" is 22 to 58 times "were"
  (corrected), and after "Where" 1 in 25 (kept, as before). "its", "lets",
  "well" and "hell" were already kept there (under 2.5 times). Fixed
  corrections never ask.
- **When:** only when there is a choice: a correction was made, or the
  corrector has plausible suggestions for the word kept (below the margin
  that would replace it, above the floor). A word typed as meant has none, so
  ordinary typing keeps the status line.
- **Suggestions** (`WordCorrecting.suggestions`): the lexicon forms other than
  the word, ranked exactly as the correction ranks its candidates (channel +
  `lmWeight` × model log probability; ties to the higher frequency, then the
  first form), with no margin but a floor: posterior odds of at least 1 in 10
  against keeping the word (`Autocorrector.suggestionFloor`, the mirror of
  the bundle's known-word margin of 10), lexicon words included. None where
  the corrector keeps the word without looking. The best suggestion is the
  correction whenever there is one. Chosen on the bundle's model with
  invented sentences and centre taps: about 310 words of ordinary text showed
  two strips ("our" → "your" 0.12, "we're" → "were" 1.9); near misses pass
  ("too" → "to" 0.16, "its" → "it's" 1.9, "were" → "we're" 0.9).
- **A choice** replaces the word and puts the commit key's text back after
  it, then one space if the key's text does not end with one ("the," → "teh,
  "), while the commit record holds; otherwise the tap does nothing and the
  strip closes. Choosing the typed word over a correction is a revert (it is
  remembered as one); choosing the correction back undoes that. A choice ends
  the pending revert. The next word is still the keyboard's own.
- **Closing:** any key closes it, as after a swipe. Delete deletes one
  character (or reverts a correction), never the whole word.

**Suggestions while typing** (as on Apple's prediction bar, from the models
already shipped). From a word's first letter until it is
finished, the strip shows up to three words for it
(`WordAutocorrect.typingStrip`, `WordCorrecting.predictions`):

- **Sources:** completions of the word so far (the forms that start with it,
  a range of form ids since ids follow code point order:
  `WordLexicon.formRange`), ranked by the word model in the sentence's
  context; and the corrector's typo-tolerant matches at the suggestion floor
  (from `minLength` letters). Both are scored as odds against keeping the
  word, so they merge on one scale: a completion's channel is the typed
  letters matched exactly, the same as keeping, so its odds are its weighted
  model probability against keep's.
- **Layout:** when a commit key would correct the word (`review`'s rules,
  "cant" → "can't" and day names' capitals included), the word as typed in
  quotes (a tap keeps it), the correction emphasized, then the best other.
  Otherwise the word as typed when it is a lexicon word (or a word kept: a
  reverted, never-correct or chat word, which never gets a pending
  correction), then the best others; a typed word that is not a word is left
  out when something else is offered. Nothing but the typed word: no strip,
  and the status line shows. Apostrophes after the word so far ("don'") are
  the middle of a contraction: the completions start with them ("don't"),
  and no correction is marked. Caps lock (or a field that capitalizes every
  character) makes one capital letter all capitals.
- **A tap** replaces the word from its start and ends with one space ("A
  tapped word ends with one space", [Swipe typing](#swipe-typing)), only
  while the word is still the keyboard's own and the proxy shows it, as at a
  commit key, and only in the field it was typed in, with the text after
  the caret unchanged since the strip first showed for the word (a proxy that
  switched fields,
  or a caret moved after another copy of the word, before either was
  reported, changes nothing); otherwise the strip closes. A strip hidden
  because the proxy showed something else (our own edit, late) comes back
  when it shows the word, without another key. The
  quoted word kept over a pending
  correction is remembered as a revert would be (and offered to never
  correct). A tap commits nothing else: no correction runs.
- **Where:** where autocorrect runs (its switch, Full Access, a loaded model,
  not secure, not `autocorrectionType == .no`), never in URL or email
  fields, and only for the keyboard's own word. The bar's precedence is
  unchanged: dictation, notices and Undo win (`BarMiddleContent`).
- **When it updates:** after every key, from the word's record; a commit key
  ends the word (its own strip, if any, follows), as do a caret move, an
  outside edit, a swipe, dictation, a field change and hiding. A Delete of
  the space that finished it brings the word and its strip back ("Deleting
  back into the word just finished", Owned words).
- **Fewer, likelier words:** a form whose odds are less than 1 in 1000
  (`Autocorrector.suggestionRatio`) of the strip's first word (the typed
  word when it is a lexicon word, else the best form) is not offered: "hey"
  does not offer "heyday" (1 in 3,300) nor "meeti" "meetinghouse" (1 in
  1,200), while "defi" keeps "defiantly" (1 in 220). On 636 keystrokes of
  invented messages the strip showed on 565 instead of 601; the ones lost
  are mostly a finished common word whose completions were all unlikely
  ("and" → "andy", "bread" → "breadth").
- **Spelling matches** (`WordCorrecting.spellingMatches`): the touch model
  makes a letter typed for one three keys away almost impossible, so on its
  own "egss" offers "eggs" only in some contexts and "definately" nothing. For
  a word outside the lexicon, the corrector also lists the lexicon forms
  within its edit limit (`maxEditsShort` up to `shortLength` letters, else
  `maxEdits`; an insertion, deletion, substitution or swap of neighbours
  each), whatever the keys' distance: fewest edits first, then the word
  model in the context, then frequency. They are suggestions only, never a
  correction. While typing they join for a word that is no word, not kept,
  not a contraction's middle, and that nothing offered completes, after the
  word as typed when nothing else is offered; after a commit key they join
  any word outside the lexicon. The best always has a slot (the last when
  the strip is full), never over the typed word or the correction. The
  search is the corrector's bounded trie walk, and the model probabilities
  come from the context's completion read-out when it has one: about 0.3 ms
  a word on an M-series Mac (optimized build, bundle b34).
- **Cost:** the word model reads out every form once per sentence context
  (`WordModel.readOut`: the LSTM's one read-out, kept by the corrector for the
  last context only and dropped with `forgetContext`), not per key. The
  read-out holds what the model computes and reads any form from it: the
  unigram's value per frequency, the LSTM's value per output class (V + 2), the
  n-gram's value per form; every form reads as
  `WordModel.logProbs(context:allFormsOf:)` gives it, bit for bit. Its storage,
  and the corrector's search buffers (the candidate keys' letters, the
  channel's columns), are kept for the next key and released by
  `forgetContext`. Each key then scans the prefix's id range for the best few and
  runs the corrector's search, ranking edit candidates from the cached
  read-out when present. The corrector also caches the last typed word's
  analysis in memory (dropped with `forgetContext`) so a following commit-key
  `review` reuses it directly. Measured in the iPhone
  17 Pro simulator (iOS 26.4, Messages, 157,373 forms), a whole key press:
  first letter of a word median 2.5 ms, other keys median 0.5 ms, p95 1.4 ms.
  Memory: the read-out's values (for the LSTM one per output class, not one
  per form), the search buffers and the scored forms, all kept from key to
  key and released by `forgetContext`.
- **Evaluation.** 90 invented messages about shopping, plans, work and
  family, each cut after one to three letters of a word
  (`Tests/CompletionEvaluation.swift`). On
  bundle b34 the word meant is the first completion in 57 and among the three
  in 70; the test runs with `SORELLO_AUTOCORRECT_BUNDLE=<bundle>` and guards those
  counts. Reweighing context against frequency did not do better on it: the
  lexicon's frequencies added to the model's log probability (weights −0.75
  to 2) at best matched it and fell to 22 and 35 at 2; context specificity
  against the model's sentence-start read-out (0.1 to 0.7), a correction of
  the model's register by the frequencies, and a linear mixture with the
  frequency prior all stayed within ±2. The misses are mostly the model's own
  ("pics", "follow" and "followers" from its social-media training text),
  which only retraining changes, so the ranking is unchanged.

**Next words** (Apple's users see these every day).
After a finished word and a space, when no other strip shows, the strip
offers up to three likely next words (`WordCorrecting.nextWords`):

- **When:** the keyboard's own space was the last thing it typed (Space, a
  punctuation mark typed over a tapped word's space, or the space a tapped
  word brings), with only Shift and layer keys since, and the text before the
  caret ends with that one space after something other than whitespace. Not
  in an empty field, so the idle bar's status line still shows when the
  keyboard comes up; after a sentence's end it predicts the sentence's first
  word. Also:
  - after a Return the keyboard typed right after text (not whitespace),
    once the proxy itself shows that line break before the caret (perhaps
    alone, in a window of the line; shown late, with no callback, the strip
    comes when it is): the host took it as one (a field whose Return sends,
    goes or moves on takes none) and the field is still the one it went to. The line's first words
    show, as after a sentence's end. Not after a Return that follows a line
    break or a space, and not in an empty field. Unlike a commit key's strip,
    which Return never shows because its choices delete text, a tapped next
    word only inserts, as a key typed then would;
  - after Delete removed a swiped word whole, when a word and a space are
    left before the caret. The bar's
  precedence is unchanged (`BarMiddleContent`): a commit key's strip with a
  choice, a swipe's strip and the strip of a word being typed come first,
  and dictation (starting, recording, transcribing, waiting for the model),
  notices and its Undo chip win over all of them.
- **Where:** where suggestions show while typing (autocorrect on, Full
  Access, a loaded model, not secure, not `autocorrectionType == .no`, not
  URL or email fields), and not in number fields
  (`AutocorrectSetup.predictsNextWords`).
- **Words:** the forms the word model finds likeliest given the sentence so
  far, from the same read-out the next word's completions use: each at least
  1 in 40 likely (`Autocorrector.nextWordFloor`; 1 in 100 at a sentence's
  start, `sentenceStartFloor`) and within 20 times the best
  (`nextWordRatio`), no single letter but "a" and "I", no archaic form, never
  the sentence's last word again, one form per spelling (the likelier;
  "cant" offered as "can't"). Fewer, or none, rather than noise.
- **A sentence's start** (with the usual floor, after "...before the
  weekend. " the strip shows only a centred "I", which in SF Pro reads as a
  stray bar or a second caret, and makes the whole middle an "I" button).
  There the model spreads its probability over many first words, so the
  floor is lower: on bundle b34 the read-out after any sentence's end (".",
  "!" and "?" all end one) is "i" 0.114, "i'm" 0.022, "my" 0.015, "the"
  0.015, "just" 0.014, ..., "so" 0.010, and the strip offers "I", "I'm",
  "My". A strip whose only word is a single letter never shows
  (`KeyboardEditor.refreshNextWords`): after an unknown word ("aloalot ")
  only "I" (0.049) passes, so the status line stays. Cased as a letter typed there
  would be (`swipeShift`: the sentence's start, Shift, caps lock), the
  pronoun I and day names with their capital; Shift or a layer key recases
  them.
- **A tap** puts the word in with one space (none before a space already
  after the caret), as a tapped suggestion does, so punctuation typed next
  goes before that space; the strip then predicts the word after it. Only in
  the field the words were made for, with nothing edited since, the proxy
  itself showing the space and the same text before the caret (its window and
  the editor's bounded copy may each be the longer) and after it, and nothing
  selected; otherwise the strip closes and nothing is typed (a proxy that lags
  misses the tap).
- **Model loading:** the strip follows when autocorrect's model finishes
  loading (`KeyboardEditor.autocorrectChanged`), so a word taken back as the
  keyboard appears gets its strip without another key.
- **Closing:** any other key, a swipe, dictation, a caret move or outside
  edit, the trackpad, another field and hiding.
- **Cost:** at the space, the model's step, its read-out (`WordModel.readOut`:
  for the LSTM its output classes, not every form) and the scan; the scan
  reads only the LSTM's model words when no rare form can reach the floor
  ("<unk>"'s probability times the largest rare form's share below it); the
  read-out is cached for the context (`WordCorrecting.forgetContext` drops
  it on hiding), so the next word's first letter reads it instead of
  computing it again. The space adds no memory.

**Never correct.** A revert offers to keep the word uncorrected for good, and
nothing is stored unless the user accepts:

- **The offer** (`KeyboardEditor.neverCorrectOffer`): right after a revert (a
  Delete right after a correction, or the typed word chosen on the strip),
  the top row shows a chip, `Never correct “Kanye”`: the word as typed,
  without trailing apostrophes. Only with a store bound (below) and a word
  the store can keep.
- **Where:** in the middle of the top row, over the chips, the status line
  and the candidate strip, which after a strip revert stays open underneath
  and shows again only if the offer goes without anything else closing it.
  Dictation's own UI wins (`BarMiddleContent`): while a dictation is
  starting, recording, transcribing or waiting for the model, while a notice
  is up, or while its Undo chip shows, the offer is not shown, and it still
  ends as below.
- **Accepting** (`acceptNeverCorrect`) adds the word to the store, makes the
  words in memory what the store now holds, ends the offer and closes the
  strip. The word is then never corrected or offered, in this instance and
  every later one, in any case, and the corrector is not asked. Where the
  next words follow ("Next words": after a strip revert that ends with the
  keyboard's own space), they show at once, as a Shift would bring them; after a
  Delete's revert the caret is after the word, and none follow.
- **Ending without storing:** any key action (a Delete after the revert,
  Shift and layer keys included), another strip choice (the correction chosen
  back), a swipe, dictation or its undo, the trackpad, a caret move or outside
  edit, another field, and hiding. A rotation and the host's echoes of the
  revert do not end it. It has no timeout.
- **The store** (`NeverCorrectStore`, Shared): one JSON file,
  `{"schema": 1, "words": [...]}`, least recently added first, at
  `<App Group container>/Library/Application Support/SorelloAutocorrect/never-correct-words.json`.
  The directory is created excluded from backup (best effort, as for the
  dictation store), so the words stay on this iPhone. Data protection class A
  on devices: while locked a read gives no words and a write fails, leaving
  the file as it was.
- **Bounds:** at most 1,000 words (`NeverCorrectWords.limit`); adding one past
  that drops the least recently added, and adding a stored word again makes
  it the most recent. Only words as the corrector sees them: 1–48 characters
  of lowercase a–z and `'`, starting and ending with a letter. A longer word
  is reverted for the instance, without an offer.
- **Robust:** writes go to a staging file renamed over the file, so a reader
  sees the old or the new list; a failed write leaves the file as it was, and
  the words in memory still hold the accepted word. A missing, unreadable,
  corrupt or oversized (over 256 KB) file, or another schema, reads as no
  words, and the next accepted word replaces it; invalid or repeated entries
  in a valid file are dropped. A write first reads the file, so a clear made
  since is kept. Staging files a crashed write left (older than a minute) go
  at the next write.
- **Serialized:** an add (its read, change and write) and a clear each hold
  an exclusive advisory `flock` on
  `Library/Application Support/.never-correct.lock`, beside the store's
  directory, so a clear (which removes the directory) keeps it. The app and
  the keyboard open the same file in the App Group, so a clear never lands
  between an add's read and its write, and a cleared word comes back only
  with a new tap. The lock is held for one small read and write, never across
  a suspension; if the lock file cannot be opened the operation runs
  unlocked. Reads take no lock.
- **Loading:** the keyboard binds the store (`useNeverCorrectStore`) each time
  it appears with autocorrect on, which loads the words and replaces those in
  memory. With autocorrect off or without Full Access it binds none and holds
  none of them.
- **Clearing:** Diagnostics' "Autocorrect" section has "Forget never-correct
  words (N)", with N the stored count. The app reads only the count, never
  the words, when the section appears and each time the app becomes active.
  The button is enabled even at a count of 0 (whenever the App Group is
  available), since the count can be stale and a clear also removes a corrupt
  or staging file that reads as no words. It removes the
  store's directory. The keyboard is the file's only writer and the app only
  removes it. A keyboard instance still in memory picks the clear up the next
  time it appears; its own reverted words hold until the instance ends.

**Bundle** (`AutocorrectManifest`, `AutocorrectLoader`). The files ride in the
swipe bundle like the tap models, listed with their SHA-256 in `bundle.json`,
with an optional `autocorrect` section:

- `format` 1
- `lexicon`: path of the LFWL file
- `models`: name to `{"kind": "unigram" | "ngram" | "lstm", "path": ...}`;
  `default_model`, one of them
- `presets`: model name to preset name to a params object (`p_omit`,
  `p_insert`, `p_transpose`, `max_edits`, `max_edits_short`, `short_length`,
  `min_length`, `lm_weight`, `log_oov`, `margin_oov`, `margin_known`,
  `margin_apostrophe`, `w_repeat`, `w_slip`, optionally `w_spelling`;
  `null` margins are infinite, and a missing `w_spelling` is 0);
  `default_preset`
- `touch`: optional; the touch model the corrector assumes, else the `tap`
  section's, else `TapDecoder.TouchModel.standard`
- `spelling`: optional; path of the LFWE spelling tables

The keyboard runs `default_model` with its `default_preset` preset as given;
there are no settings for the model, the preset or the parameters. The
section's checks:

- Every path stays inside the bundle. A `unigram` model has no path; the
  others must have one.
- Every model has presets, which include `default_preset`, and no preset
  names a model the section lacks.
- Each preset's values are in their domains: probabilities in (0, 1),
  margins ≥ 1 or null, edits 0–3, lengths 1–32, `log_oov` < 0, `w_repeat` +
  `w_slip` at most 1, `w_spelling` finite and ≥ 0.
- A preset with `w_spelling` > 0 needs a `spelling` file.
- The loader reads the LFWE file strictly (magic, version, exact length,
  every value in the tables' domain).

An invalid section, or a named file that is missing or invalid, means no
corrector. It never turns off the swipe bundle or soft key edges. The default
model loads off the main thread when the keyboard appears with the switch on,
at most one load at a time per process, like the soft key edges model
(`ModelLoadSlot` and the shared `BundleModelLoader`,
[Soft key edges](#soft-key-edges)). The loaded typing models stay cached in
the extension process across controller lifetimes until their setting turns
off or `didReceiveMemoryWarning()` evicts them while hidden or during an
in-keyboard dictation (`TypingModelMemoryPolicy`, reloading on the next
`viewWillAppear`, or when that dictation ends with the keyboard shown). The
shared corrector's context caches (`forgetContext()`) are dropped whenever a
keyboard appears, hides, receives a memory warning, starts an in-keyboard
dictation, moves to another field, or deallocates.
A correction runs on the main thread at the commit key.

**Privacy.** The context (with the shared corrector's read-out of the word
model for the last one, the values the model computes for it: for the LSTM
one per output class), the word, its points (the space tap's included), the strip's words (the next words
included), the reverted words and a "Never correct" offer stay in memory only
(never on disk). The shared corrector's context caches are dropped whenever a
keyboard appears, hides, receives a memory warning, starts an in-keyboard dictation, moves to another field, or
deallocates, and the per-controller state is
dropped when the keyboard hides (the reverted words when the instance ends;
the word being typed, without its points, and a digest of the text around it
until the keyboard appears again, "Hiding" above). None of it is ever logged,
stored, sent or learned from, with one
exception: a word the user taps "Never correct" for is stored on this iPhone
only, in the never-correct store, until the user clears it in Diagnostics. The
app reads only the count. The models are fixed.

## Build and targets (iOS/Makefile)

- `make -C iOS` builds `iOS/build/<platform>/Sorello.app` with
  `PlugIns/SorelloKeyboard.appex` and `PlugIns/SorelloActivity.appex`.
  The default platform is the arm64 simulator; `PLATFORM=device` builds for
  arm64 devices.
  - All three are compiled for `arm64-apple-ios26.0[-simulator]` with
    `-Xcc -DACCELERATE_NEW_LAPACK` (for `cblas_sgemv` in `LSTMWordModel` under
    `-warnings-as-errors`).
  - A build with `SORELLO_MODEL_DIR`, so every App Store build, is optimized
    (`-O`) and compiles each executable as one module
    (`-whole-module-optimization`, with code generation on `SWIFT_JOBS`
    threads), so code is inlined and specialized across its files. A build
    without the model is `-Onone` and compiles file by file, as the
    type-check and the host tests do.
  - The shared modules come from the package: SwiftPM builds its two static
    libraries for each target triple in `build/package/<triple>/`
    (`swift build -c release --product … --triple … --sdk …`), again whenever
    the package's manifest or a source of those modules changes, and says
    where it put them (`--show-bin-path`). The app links `SorelloSpeech`,
    the keyboard `SorelloText` (`SorelloSpeech` in an experiment build,
    `KEYBOARD_DICTATION=1`), the Live Activity neither, and the host tests the
    Mac's `SorelloSpeech`. The first build of a checkout fetches the package's
    one dependency, Sparkle, which only the Mac app links.
  - The keyboard is compiled with `-application-extension`, the
    `_NSExtensionMain` entry point and module `SorelloKeyboard`; the Live
    Activity likewise, as module `SorelloActivity`.
  - Simulator builds embed the entitlements in each executable's
    `__TEXT,__entitlements` and `__TEXT,__ents_der` sections. The extensions
    are signed before the app.
  - The app and the Live Activity also emit the Swift const values of the
    intents' sources, `Activity/SessionControlIntent.swift` and
    `Activity/VoiceNoteIntents.swift` (`-emit-const-values` through an
    output file map, with Xcode's protocol list in
    `Config/AppIntentsConstProtocols.json`; one file for each of those
    sources, or in an optimized build one for the whole module, which
    would also carry a conformance written outside them), and
    `appintentsmetadataprocessor` turns them into each bundle's
    `Metadata.appintents`, as Xcode does. The build stops when a bundle's
    metadata lacks one of the four intents.
  - Every build compiles the app icon into `Assets.car` with `actool`,
    records Xcode's build metadata (`DTXcode`, `DTSDKBuild` and the rest) in
    every Info.plist, copies each target's privacy manifest, and copies the
    display face and its license, the repository's one copy in
    `../Resources/Fonts`, into the app's `Fonts/` (`UIAppFonts`).
- `SORELLO_MODEL_DIR` is a local copy of the model's build that
  `../Models/model.lock.json` lists for iOS, as it is for the Mac app.
  `scripts/copy-model.py` takes the first build in the pin that an iPhone on
  `DEPLOYMENT_TARGET` meets, refuses a copy whose `bundle.json` is not that
  build's or in which a file does not match the manifest, and copies exactly
  the manifest's files into `Sorello.app/Model/`, each checked as it is
  written, with the pin as `model.lock.json` and the model's notices
  (`../Resources/ModelNotices`, its licence and attribution) in
  `ModelNotices/`. On a failure nothing of the model is left. Repeat builds
  keep an unchanged copy. `SWIPE_BUNDLE_DIR` adds swipe typing
  ([Swipe typing](#swipe-typing)).
- `make -C iOS check` runs:
  1. a simulator type-check, with `-warnings-as-errors`, of the app, the app's
     self-test variant, the keyboard and the Live Activity;
  2. the host tests ([Testing and verification](#testing-and-verification));
  3. lint: `plutil -lint` of the plists, entitlements and privacy manifests,
     and `sh -n` of `scripts/*.sh`;
  4. a simulator build of the three executables, and
     `scripts/check-binaries.sh` on them: none names a networking API, as an
     undefined symbol or a linked library; the keyboard holds nothing of
     `SpeechEngine` or `DictationCore`; the Live Activity nothing of any
     shared module; and neither extension anything of `NotesCore` (no
     `Note…` type and no HPKE). In an experiment build
     (`KEYBOARD_DICTATION=1`) the keyboard may hold `SpeechEngine` and
     `DictationCore`, link WebKit and name `WKWebView` and its
     configuration, delegate, message and data store types, and nothing
     else is loosened ([In-keyboard dictation](#in-keyboard-dictation-experiment)).
     `make -C iOS check` type-checks, builds and checks the keyboard both
     ways. The App Store checker applies the same rules to the variant it
     finds and says which it was.
- `make PLATFORM=device binaries` compiles and links without signing. Device
  builds need `CODESIGN_IDENTITY`, `TEAM_ID` and three provisioning profiles:
  `APP_PROFILE` and `KEYBOARD_PROFILE` with the App Group, and
  `ACTIVITY_PROFILE` for `$(BUNDLE_ID).activity`, which needs no capability.
  The build checks each profile's App ID, the app's and the keyboard's App
  Group, and with `UNIVERSAL_LINK` set the app profile's Associated Domains
  ([Identifiers](#identifiers), README).
- The app declares the `audio` background mode, is iPhone-only
  (`UIDeviceFamily` 1) and arm64-only. The keyboard is universal (1 and 2),
  because App Review requires every extension to be universal, and requests
  Full Access (`RequestsOpenAccess`). An experiment build's keyboard also
  states `NSMicrophoneUsageDescription` in its Info.plist, with the app's
  sentence. The Live Activity is universal
  too.
- The repository's CI (`.github/workflows/check.yml`) runs `make -C iOS
  check` on every pull request and push to `main`, beside the macOS
  `make check`. Nothing else here runs in CI: device builds, signing, the
  simulator smoke and end-to-end runs, and the App Store targets run
  locally.

### App Store packaging

`CHANNEL=appstore` builds the production app, still with `swiftc` and Make.

- **Identity.** The production identifiers ([Identifiers](#identifiers)), the
  production icon and a device build into `build/appstore/`. It refuses the
  self-test variant and a build without the model, and accepts only App Store
  distribution profiles (no devices, no `get-task-allow`). The bundle ID is
  permanent from the first upload.
- **Signing.** Entitlements come from the profile, plus
  `beta-reports-active` when the profile grants it (TestFlight needs it),
  and, for the app only, `com.apple.developer.associated-domains` =
  `["applinks:audeolabs.com"]` for the universal link
  ([Identifiers](#identifiers)), signed with an Apple Distribution identity.
- **Versions.** `CFBundleShortVersionString` stays in the Info.plist
  templates, the same for every bundle. `BUILD_NUMBER` sets
  `CFBundleVersion` for all three and must grow with each upload; an App
  Store build takes, unless it is given, the number of commits in the
  history of `HEAD`. The app's Info.plist names the commit the build is
  made from (`SorelloSourceCommit`), followed by `-dirty` when files the
  build reads had changes not committed. Every Swift source in the app,
  extensions and shared package must be tracked for a clean build, even
  when Git ignores its path. The build checks the commit and clean or
  dirty state again before signing (`../ARCHITECTURE.md`,
  section 13, "Versions").
- **Metadata.** `ITSAppUsesNonExemptEncryption` is false: the only
  cryptography is Apple's own, SHA-256 for model verification and CryptoKit
  and the Keychain for sealing notes on the iPhone. Every executable requires
  `arm64` in `UIRequiredDeviceCapabilities`.
- **Icon.** The build flattens the production icon source, a full-bleed
  square in `Resources/` ([Resources/ICON.md](Resources/ICON.md)), and scales
  it to one opaque 1024-pixel image.
- **Privacy manifests** (`Config/*-PrivacyInfo.xcprivacy`, one per target):
  no tracking, no tracking domains, no collected data. Required-reason APIs:
  UserDefaults (`CA92.1` for each target's own preferences, the keyboard's
  being its emoji recents; `1C8F.1` for the App Group settings), system boot time
  (`35F9.1`, elapsed-time measurement) and file timestamps (`C617.1`,
  expiring the App Group's dictation files and the never-correct store's
  leftover staging files). The Live Activity's manifest declares no
  required-reason API, because it calls none. A new use of a required-reason
  API must be added to the manifest and to the checker's required reasons.
- **Packaging.** `make ipa` zips exactly the signed app under `Payload/`.
  `make appstore-check` runs `scripts/check-appstore-bundle.sh` on the app
  inside the `.ipa`; that script is the packaging contract. It reads only the
  build and lists every failure (README lists what it checks).
  `appstore-validate` and `appstore-upload` run `xcrun altool` with an App
  Store Connect API key that is never stored in the repository. They are the
  only targets that contact Apple, and no other target runs them.
  `appstore-upload` sends only a build of a commit on GitHub with nothing
  uncommitted, and once Apple has taken it, tags that commit
  `ios-v<version>-<build>` (`scripts/upload-provenance.sh`). The check
  leaves local tags alone and rejects a conflicting tag locally or on
  origin. The push publishes only the upload tag, regardless of Git's
  tag pruning and following settings.
- **Not covered here:** the App Store listing, the privacy label, review
  notes on the keyboard opening the app and on the background microphone, and
  the account steps (App IDs with Associated Domains, distribution
  certificate, profiles, app record), and the association file on
  audeolabs.com.

## Privacy and security invariants (review checklist)

1. Audio is never written to disk. Between dictations, capture buffers are
   dropped in the tap callback. "Find strength" recordings stay in memory. So
   does what the engine keeps of the newest streamed dictation to measure a
   corrected word's strength (its encoder output, at most 16 MiB), with that
   dictation's text, for at most 90 s and released sooner on a new recording,
   the session's end, a lock or a dictionary edit
   ([Custom dictionary](#custom-dictionary), Words from corrections). A
   voice note's audio is not even kept in memory: the capture feeds its stream,
   which holds at most the chunk in progress and a bounded leading silence.
2. A dictation's transcript exists on disk only as one `result-R.json` (or,
   for the moment between write and rename, its staging file) in the App
   Group's `Library/Caches`, excluded from backup, and is deleted on claim,
   on expiry by either process, or on a run change. `level.shm` in the same
   directory is excluded from backup and content-free (sequence, run/request
   IDs, timestamp and clamped level only; never audio or text). Notes are the one
   history: their text is on disk only sealed, in the app's own container,
   and opens only with the vault secret, which lives in a this-device-only
   Keychain item that only the user's authentication or the recovery code
   releases. Locking drops every opened note from memory, the Notes
   screens' text and the provisional tail included
   ([Notes](#notes-notescore); [Host app](#host-app-app), `NotesLibrary`). `HostSessionCore` keeps no note text: each
   settled piece is sealed the moment it is reported, and the provisional tail
   goes only to the app's observer. The engine holds a recording note's words
   in memory until its stream ends, as it holds any stream's
   ([../ARCHITECTURE.md](../ARCHITECTURE.md), section 5, Progress). What it reports and publishes of a note (`NoteChange`,
   `voiceNote`, Diagnostics) is content-free.
3. There are no network APIs, no telemetry and no logging in any iOS target.
   The only output is the self-test build's content-free `Sorello
   self-test:` lines, and, in an experiment build, the keyboard's
   content-free `keyboard-dictation.json`, which stays on the iPhone. The
   one exception to "no network APIs" is that build's keyboard web view: it
   loads only its fixed inline capture page, whose policy and script reach
   nothing outside it, and allows no other navigation; nothing of the
   user's text or fields enters it
   ([In-keyboard dictation](#in-keyboard-dictation-experiment)). No one has
   yet watched a device's traffic to confirm it sends nothing. The shared modules hold no networking code on iOS (the
   model's downloader is the Mac's alone) and record no diagnostics there;
   `make -C iOS check` and the App Store checker fail if an executable names a
   networking API.
4. URLs and Darwin notifications carry no authority. A URL, the custom scheme
   or the universal link, can never start capture. The keyboard opens the
   universal link universal-links-only when the build sets one, so no other
   app that registers the scheme can receive the bounce.
5. The keyboard reads `documentContextBeforeInput`,
   `documentContextAfterInput`, `documentIdentifier` and whether text is
   selected, plus the selection itself for punctuation and case actions
   and a temporary fingerprint for checking short selections (see
   [Punctuation in the top row](#punctuation-in-the-top-row)), in memory
   only, for spacing, result binding, shift, cursor
   movement, word deletion, Undo, swipe insertion, predicting the next letter
   (soft key edges), correcting the word before the caret, predicting the
   next word (autocorrect), finding emoji (emoji search) and noticing a fix to
   a dictation it inserted ([Dictation corrections](#dictation-corrections)).
   It never stores, logs or transmits them, and drops them when the operation
   ends or the keyboard hides, except the word it was typing, kept in memory
   across hiding with a digest of the text around it until it appears again
   ("Word autocorrect", Owned words), and a word the user taps "Add to
   dictionary" for, which it hands to the app (invariant 9). What it persists
   about fields is content-free: trait fingerprints and layout choices.
6. In the app, capture requires a session the user started: in the foreground, or with
   the session control or the "Voice Note" control after iOS authenticated
   the user; a background start
   whose Live Activity does not show ends at once. Recording requires a
   fresh keyboard intent that the host admits, or a voice note the user
   started: in the app, or with the Live Activity's button or the "Voice Note"
   control after iOS authenticated them. Recording ends at the maximum
   duration or when the keyboard has been gone too long; a voice note ends at
   its cap, and never outlives the session's Live Activity. Device lock
   cancels a dictation in progress and admits none until unlock, and lets a
   voice note go on; the session ends at idle expiry. In the visible keyboard,
   a Bluetooth microphone hold can open an input before Start under the
   conditions in [In-keyboard dictation](#in-keyboard-dictation-experiment).
   The hold posts no samples. Recording runs only from the user's mic tap to Stop, Cancel, the maximum
   duration, the keyboard hiding or the first status it reads in which the
   host owns the microphone,
   whichever comes first, only while the keyboard is visible, and never
   after the dictation it belongs to has ended ([In-keyboard dictation](#in-keyboard-dictation-experiment)).
7. Custom dictionary entries live only in the host app's own `UserDefaults`,
   never in the App Group, a log or a bug report. The one exception is a word
   on its way in from a correction, which waits in `added-word.json` for at
   most `addedWordTTL` (invariant 9).
8. A bug report is a draft the user reviews and sends; it carries only version
   and generic device metadata.
9. The only words the keyboard stores are those the user taps "Never correct"
   for, in the never-correct store on this iPhone until the user clears it;
   the app reads only their count ("Never correct",
   [Word autocorrect](#word-autocorrect)). And a word the user taps "Add to
   dictionary" for: one word, its dictation's request id and the range of
   that dictation's words it replaces, in `added-word.json` in the App
   Group's `Library/Caches`, excluded from backup and protected while the
   device is locked, until the app claims and deletes it, or for at most
   `addedWordTTL` (60 s) while either process runs ("One added word"); the
   app's outcome in the status names no word
   ([Dictation corrections](#dictation-corrections)).
10. The Live Activity shows on the Lock Screen and in the Dynamic Island, so
    it carries only the session's phase, its timer dates and four flags (a
    voice note's power, its last minutes, its end at the cap, and whether a
    vault exists): never a transcript, audio, a level, a note or anything
    about the app being dictated into
    ([Live Activity](#live-activity-activity-activitycore)). Its buttons start
    a voice note only after iOS authenticated the user, and stop one without.

## Testing and verification

### Host tests (`make -C iOS test`)

- The host test binary is compiled for macOS 26 from `Shared/`, `HostCore/`,
  `NotesCore/`, `ActivityCore/`, `KeyboardCore/`, `Keyboard/SwipeEngine.swift`
  (with a fake encoder and small synthetic Core ML models),
  `Keyboard/AutocorrectLoader.swift`, `Keyboard/KeyboardMessages.swift`,
  `Keyboard/BundleModelLoader.swift` and `Tests/`, and links the Mac's build of
  `SorelloSpeech`. Every pure rule in this contract has tests there; the shared
  modules have their own in the package. They use synthetic fixtures only.
- `FakeTextHost` models the measured proxy: UTF-16 or grapheme offsets,
  offsets past either end ignored, context windows (whole, UIKit's sentences,
  line-break-only, or a fixed grapheme window), lagging adjustments,
  provisional contexts, WebKit's double reports, and a lone surrogate half
  shown as U+FFFD.
- **Typing torture** (`TypingTorture`, in the KeyboardEditor suite) runs
  seeded scripts of taps, holds, rollover, Shift, layers, delete, trackpad
  gestures (with keys, outside changes and hiding while they settle), focus
  changes, hiding and the host app's own edits, against hosts with lagging
  adjustments, late or missing callbacks, WebKit's double reports and lagging
  contexts, checked by an independent oracle. The document must equal the keys applied in
  the order they act (characters, space and Return at release or rollover),
  each edit is asserted right after the event that typed it, and every
  gesture no key interrupted must end on a character boundary. `make check`
  runs seeds 1–60 plus the seeds earlier stress runs found failing;
  `TORTURE_SEEDS=first-last` runs another range.

### Simulator

- `make -C iOS smoke-sim` builds the self-test variant, installs it on a
  dedicated simulator and transcribes `say`-generated synthetic speech
  (README).
- `make -C iOS e2e-sim`, `e2e-sim-probe` and `e2e-sim-scenarios` drive the
  protocol end to end with the synthetic microphone: the keyboard's side is
  played through the App Group files, and the scenarios cover cancel,
  kill-and-relaunch (the request is reported interrupted and never restarts),
  and fresh and stale URL hints. The Mac microphone is never used.
- With the synthetic microphone, an agent with computer use or a person at
  the simulator covers: enabling the keyboard and Full Access, first-run
  onboarding, the bounce and adoption, field binding (Reminders' title, then
  its notes mid-request; another app opened mid-request), cancel, the host
  terminated during recording, and idle expiry.
- The simulator has no Neural Engine; it runs the encoder on the CPU (with
  kea-b-0.1 on an M5 Pro: about 4.5 s to prepare at first launch, 1.2 s to
  transcribe 2.4 s of speech, 120 MB at peak), so simulator timings say
  nothing about devices.

### Manual verification

These need a person at a device. The checklist with results is in the
README's "Manual tests"; changes touching these areas must record them before
merge (AGENTS.md).

- **Session and protocol:** onboarding; the bounce on iOS 26 and 27
  ("Listening" only once audio flows, swipe back, the dictation inserts),
  through the universal link in an App Store or opted-in dev build (it opens
  Sorello, never Safari, and with the association missing the keyboard
  shows "Open Sorello");
  session keep-alive and idle expiry; field binding (dictate into Reminders'
  title, switch to its notes mid-request: no auto-insert into the notes, and
  the chip appears; start in one app, open another before the transcript is ready: no
  auto-insert there, only the chip; let a dictation reach the maximum
  duration in one field: it lands there); kill during recording; a
  phone-call interruption; a Bluetooth
  route change; device lock (indicator on the lock screen, a dictation
  cancelled at lock, dictation from another app after unlock without opening
  Sorello, a session that idles out while locked, then the first bounce
  after unlock starting a new session).
- **Session control:** the control on the Action button, in Control Center
  and on the Lock Screen; with the app not running, suspended and in front:
  a press starts a session (Live Activity, microphone indicator) without
  opening the app, the keyboard then dictates without a bounce, and the next
  press ends it; on a locked iPhone it asks for Face ID first; it shows as an
  action, not as opening the app; with the microphone not yet allowed, or
  Live Activities off, it says to open Sorello, and opening it within 30 s
  starts the session there.
- **Live Activity:** the compact, minimal and expanded island and the Lock
  Screen while ready, recording, transcribing and preparing, and for a voice
  note starting, recording (on battery, in its last five minutes, and on
  power), saving and saved, in dark and light; Note and Stop on the Lock
  Screen and in the expanded island (Note asks for Face ID on a locked
  iPhone, Stop does not); the one alert when the cap ends a note; the morph as recording starts and stops; the activity going at End
  session, idle expiry and an interruption; none left after a relaunch; a
  killed app's activity turning "Session ended"; nothing shown with Live
  Activities off, and no prompt from the app.
- **Voice Note control:** on the Action button, in Control Center and on the
  Lock Screen, with the app not running, suspended and in front: a press
  starts a note (the island reads "Recording note") without opening the app,
  and the next press stops it; on a locked iPhone it asks for Face ID first;
  with no vault, the microphone not yet allowed or Live Activities off it
  says why in one sentence. The keyboard's Stop note in another app, in both
  hands.
- **Resources:** background transcription latency and peak memory, Neural
  Engine against CPU (CPU through the self-test); no jetsam in the
  background; battery over 30 minutes, idle session against no session
  (and against Wispr Flow if installed); result cleanup after a forced kill.
- **Keyboard** (side by side with Apple's keyboard in Notes, in a note with
  soft-wrapped, short and blank lines): hold-to-trackpad delay; slow drags landing between each pair of
  letters and fast swipes travelling similar distances; vertical moves across
  soft-wrapped, short and blank lines keeping the column; held delete
  switching to words; shift, caps lock, auto-capitalization, the double-space
  period, `123`/`#+=`, emoji and accent deletion; two-thumb rollover; Notes,
  Messages, Mail and Safari fields (trackpad units, context windows, Undo);
  trackpad cancel and hide over emoji and combining marks; haptics only with
  Full Access; VoiceOver labels; dark mode; landscape; SE-size layout; iPad
  (the keyboard is universal, the app runs in iPhone compatibility mode).
- **Swipe typing:** recognition, the candidate strip, the trace, and spacing
  around tapped words.
- **Emoji search:** `:heart` offers ❤️ first and a tap puts it in with a
  space; times, URLs and `:)` show nothing; Space keeps `:heart` as typed;
  without Full Access too; a chosen emoji leads the panel's recents.
- **Touch regions:** fast taps on the top and bottom rows, and taps in the bar
  outside its controls, type without dropped letters; the island and
  the chips still take their taps, Start also from the bar above it, and
  while dictating Stop also from the top-row keys under it (other keys
  still type); a quick skid types its key; a low tap
  above the space bar types the bottom row; delete takes taps just right
  of M.
- **Soft key edges and autocorrect:** the Home switches (applied when the
  keyboard next appears; off without Full Access); edge taps typing the
  likelier neighbour and centre taps never re-decided; corrections at each
  commit key and their case; revert, the strip after a commit key, the
  "Never correct" offer, a kept word surviving a keyboard restart, and the
  Diagnostics forget button; swiped words and password fields left alone;
  Notes, Messages, Safari and a WebKit field with a lagging proxy.
- **App:** privacy policy link; Report a bug draft and its no-email-app
  fallback; dictionary edits and "Find strength".
- **In-keyboard dictation:** with Sorello quit (no session), dictate in
  Notes, Messages and Mail. Each dictation overwrites the record, and
  opening Diagnostics hides the keyboard, which releases the model, so:
  cold: the first dictation after an install, and one after switching
  apps, each read in Diagnostics right after; warm: after the first dictation inserts its text, dictate again
  without hiding the keyboard, and read Diagnostics after the second; its
  times are a warm sample only if it says warm (a memory warning may have
  released the model, and then it says cold, which is worth noting). Also Stop, Cancel, hiding the keyboard
  mid-recording and a dictation over a minute, each read after; the
  microphone indicator only while recording. Call an `abandoned` record a
  memory termination only when iOS's own logs show one. Starting a
  session from the session control while one records (the host takes
  over). With the switch off, and with the microphone not yet allowed, the
  bounce as before. With wired and with Bluetooth headphones connected:
  "Use iPhone microphone" on records from the iPhone (speak into it with
  the headphones' microphone covered), off records from the headphones.
  With Bluetooth headphones and the choice on, iOS's microphone indicator
  shows from the keyboard's appearance until it hides, a word spoken right
  after the tap is transcribed, nothing said before the tap is, a second
  dictation tapped as soon as the first stops records its first word with
  the indicator staying on between them, and the
  indicator goes when the headphones disconnect or the choice is turned
  off. Without Bluetooth headphones (or with music playing over Bluetooth
  headphones, so standby runs without a hold), the keyboard shows no
  microphone indicator and music keeps playing while typing; a tap starts
  recording without waiting out the 1.5 s settle window, and with Bluetooth
  music playing Diagnostics still reports the iPhone microphone after the
  hot-swap. Ideally on iOS 26 and 27 and on iPhones with less
  memory as well; until then, say which were tried.
- **Voice notes:** making the vault (Face ID or the passcode as the
  fallback; without a passcode, nothing is made); the recovery code, and
  restoring with it on another iPhone or after the passcode was turned off;
  a note's live text and its provisional tail; Stop, Resume at the cursor,
  search, Delete and Erase all notes; swiping a row to pin, unpin and delete
  it, with VoiceOver too; Face ID asked for at once on entering Notes from
  Home, and not back from a note, after Lock now or back from the
  background; the vault locking in the background,
  at device lock and on Lock now, with nothing of a note left on screen;
  and the owner's experiment: record a note, lock the iPhone, speak for a
  minute, unlock, and read Diagnostics → Last voice note (pieces while
  locked), then the note.

### Reference measurements

iPhone 15 Pro, iOS 26.6.2, 2.42 s of invented synthetic speech, with the
runtime and model the app used before it moved onto the shared `SpeechEngine`
and kea-b-0.1, which have not been measured on a device yet:

| Compute | Preparation | Transcription | Peak footprint |
| --- | --- | --- | --- |
| Neural Engine, first launch after install | 67.2 s | 0.049 s | 165 MB |
| Neural Engine, later launch | 0.69 s | 0.040 s | 166 MB |
| CPU only (self-test only) | 60.7 s | 0.519 s | 3229 MB |

Neural Engine specialization is cached across launches, so the cold cost is
usually paid once per install, and onboarding shows it. iOS may discard that
cache (on a nearly full iPhone this has been seen about once a day), and the
next preparation is cold again.
