# Sorello for macOS: architecture contract

Sorello is a menu-bar dictation app for the Mac, on Apple silicon and on
Intel. You hold a key, speak, and release; the words appear at the cursor.
Speech recognition runs on the Mac, with a model Sorello downloads once,
during setup. Sorello makes two kinds of network connection: that download,
and the check for a newer version of itself.

This document is the contract the code is written against. It states what
each part does and where the boundaries are. When behaviour and this
document disagree, one of them is wrong: fix the code, or change the
contract here in the same pull request and say why.

Version 0.0.1 is the first version. The iPhone app is in `iOS/`, under a
contract of its own, `iOS/ARCHITECTURE.md`. It uses the modules marked
*neutral* below, which import nothing from macOS. Section 13 says what the
two apps share and what keeps them apart.

## 1. What the app does

- **Dictate.** A global shortcut starts a dictation. *Hold to Talk* records
  while the shortcut is down. Tapping it twice starts a hands-free
  dictation instead, which goes on until it is tapped once more. *Tap to
  Toggle* starts on one press and stops on the next. Audio is transcribed
  while it is recorded, in 15 second chunks, so the wait after release
  covers only the last chunk.
- **Show it.** A black pill at the top of the screen shows the voice as a
  ribbon of dots while recording and a shimmer while the last words are
  transcribed (section 8). It drops down just below the menu bar, under
  the camera island or notch on a Mac that has one.
- **Insert.** The text is pasted at the cursor. The previous clipboard is
  restored afterwards unless the user turns that off. *Paste Again* inserts
  the last dictation again.
- **Fit.** Just before pasting, up to 16 characters on each side of the
  cursor are read so that a dictation placed inside a sentence is
  lowercased and loses redundant final punctuation. Nothing read is kept.
- **Rules, not a language model.** Spoken numbers become digits. Voice
  macros replace a complete spoken phrase with saved text. A trailing
  "press enter" presses Return after the paste. Prompt style prefixes the
  text with a tag so an AI agent knows it was dictated; the double tap of
  Hold to Talk can be set to start one, in place of a hands-free dictation.
  An experiment in Labs (section 8, "Windows") writes a unit right after
  a number as Nature writes it, whether it was said as a word or the
  recognizer wrote a symbol: "5 milliliters" and "5 ml" become "5 mL",
  "twenty five microns" "25 μm", "1 mg/mL" "1 mg mL⁻¹", "minus eighty
  degrees Celsius" "−80 °C", "three kilojoules" "3 kJ". Nature's style
  decides because it has the highest impact factor of the journals
  compared (Nature, Science, JACS), with one exception the owner chose:
  the litre is a capital L, the SI's other symbol for it and the one the
  recognizer, ACS journals and NIST write. The units are the SI units labs
  use most and a few they use beside them (ångström, dalton, base pair,
  electronvolt, bar), each with the SI prefixes it is used with, so a unit
  is a row in a table and its prefixed forms follow from it.
  It runs after numbers and before spoken delimiters, and
  `SpokenUnitFormatter` says exactly what it changes. Another Labs
  experiment writes an email address said aloud as one, and a North
  American phone number in its usual form: "jane dot doe at example dot
  com" becomes "jane.doe@example.com", and "4155550123" or
  "415-555-0123" becomes "(415) 555-0123". Both are conservative, since
  the rule runs on every dictation: an address of one plain word before
  "at" needs a word that introduces it ("write to jane at example.com")
  or must be the whole dictation, so "learn more at example.com" stays,
  and digits separated by spaces or commas are a list, not a number. It
  runs after units and before spoken delimiters, and
  `SpokenContactFormatter` says exactly what it changes.
  All of these are small deterministic rules.
- **Dictionary.** Names and terms bias the recognizer, each with its own
  strength, optionally limited to chosen apps. When the user corrects a
  word right after a dictation, Sorello can offer to add it. An experiment
  in Labs (section 8, "Windows") lets a word list what it sounds like: the
  wrong spellings the recognizer writes for it, which are boosted with it
  and replaced by it.
- **Run Log.** The last 20 dictations are kept locally with their audio for
  playback and retry.
- **Transcribe a file.** An audio or video file on the Mac becomes text, on
  the Transcribe screen of Sorello's main window or with the `sorello`
  command in a terminal. Both give the same text for the same file (section 5,
  "Transcribing a file").
- **Screen notes.** When the user turns them on, a shortcut records the
  screen, the narration and marks drawn over it, and makes a folder an AI
  agent can read: keyframes, a contact sheet, a time-aligned transcript
  and a manifest (section 14). Off by default.
- **Transcribe a meeting.** A Labs experiment, off by default. While it is
  on, the main window has a Meeting section: Sorello hears the microphone
  and what the Mac plays, and writes a live transcript of a call, one line
  per turn with its time, as Me and Them. Nothing leaves the Mac and no
  audio is kept (section 15).
- **Stay current.** Once a day Sorello checks whether a newer version is
  out, and Check for Updates… in the menu checks at once. A newer version
  is installed only when the user chooses Install (section 6, "Updates").

Not in 0.0.1, and not planned: translation, cloud transcription, LLM
cleanup.

## 2. Modules

One Swift package. Swift 6 language mode everywhere; no `@unchecked
Sendable` without a comment that says which lock or queue makes it safe.

| Module | Kind | Depends on | Holds |
|---|---|---|---|
| `DictationCore` | neutral, pure | nothing | The session state machine, its runtime, the ports every adapter implements, and `Diagnostics` |
| `TextRules` | neutral, pure | nothing | Numbers, scientific units, email addresses and phone numbers, spoken delimiters, macros, prompt tag, insertion-context fitting |
| `DictionaryKit` | neutral | nothing | Entries, validation, tokenizer, bias graph, casing, correction decisions and the correction watch, the `TextFieldReading` protocol it reads text through, the dictionary file |
| `DesignCore` | neutral, pure | nothing | Palette, dot wave, level meter, pill geometry, motion constants, the mark, screen note ink geometry |
| `SpeechEngine` | neutral | `DictationCore`, `DictionaryKit` | The model's pin, download and store, feature front end, Core ML encoder, decoder, chunked streaming |
| `Persistence` | neutral | `DictationCore`, `TextRules`, `MeetingTranscription` | Settings, macros, Run Log, meeting draft |
| `SorelloUI` | macOS UI | `DesignCore` | The pill, its overlay window, every screen and control |
| `MacPlatform` | macOS | `DictationCore`, `DictionaryKit`, `DesignCore`, `ScreenNotes`, `MeetingTranscription` | Shortcuts, audio capture, text insertion, Accessibility reads, permissions, screen notes' recorder and renderer, the meeting capture |
| `SorelloApp` | macOS | all of the above, and Sparkle | Composition: builds the objects, connects them, owns windows and the menu bar item, and updates the app |
| `Sorello` | executable | `SorelloApp` | `@main` only |
| `SorelloSnapshots` | executable | `SorelloUI` | Renders every pill state and screen to PNG files |
| `FileTranscription` | neutral | `SpeechEngine`, `TextRules`, `DictationCore` | Transcribing one file: reading it, the engine, the text rules, progress. The one path the Transcribe screen and the `sorello` command both take |
| `SorelloCommand` | macOS | `FileTranscription`, `SpeechEngine`, `Persistence`, `DictionaryKit`, `TextRules`, `DictationCore` | The `sorello` command: its arguments, finding its app and that app's model and saved rules, its output and exit status |
| `sorello-command` | executable | `SorelloCommand` | `main` only. Shipped in the app as `Contents/Helpers/sorello` (section 10, "The command") |
| `ScreenNotes` | pure, Mac only | nothing | Screen notes' rules: marks, keyframes, the summary and the manifest (section 14) |
| `VoiceIsolation` | macOS | `DictationCore` | Experimental Labs "Only my voice" pipeline: speaker segmentation, voice profile and AS-Norm scoring, streaming overlap separation, speech-engine wrapper, and Core ML runtime (not linked by the iPhone app) |
| `MeetingTranscription` | pure, Mac only | `DictationCore`, `TextRules` | Meeting transcripts: speakers and lines, the meeting's state machine and its runtime, the turn detector, the ports, the transcript's text (section 15) |
| `sorello-transcribe` | executable | `SpeechEngine` | For verification only, never shipped: transcribes files with a model bundle given directly, and downloads the model as the app does |

Rules the compiler enforces through the package graph:

- Pure modules import only Foundation (and CoreGraphics types where
  geometry needs them). They never import AppKit, SwiftUI, AVFoundation,
  CoreML or ScreenCaptureKit.
- `SorelloUI` knows nothing about speech, storage or the session. It draws
  values it is given and reports actions through closures. `SorelloApp`
  maps session state to those values.
- Adapters depend on the neutral modules, never the reverse, and never on
  each other.
- There is no shared mutable singleton. `SorelloApp` creates each object
  once and passes it to what needs it.

The package also builds for iOS 26, for the iPhone app (section 13), and
has two products that only that app links, both static libraries:
`SorelloSpeech`, which is `SpeechEngine` and `TextRules` with the modules
they depend on, and `SorelloText`, which is `TextRules` and `DictionaryKit`. The Mac app
uses neither.

Sorello has one dependency outside this package: Sparkle, at one exact
version, which checks for, downloads and installs updates (section 6,
"Updates"). Only `SorelloApp` links it, and one source file imports it,
`Sources/SorelloApp/Adapters/SparkleUpdater.swift`. The rest of the app
reaches it through the `Updating` protocol, so tests use a fake and no test
starts Sparkle.

## 3. The session

A *dictation* is one recording and what becomes of it. Each has a
`DictationID`, a number that only grows. All dictation state lives in one
value, `SessionState`, changed only by one pure function:

```swift
static func reduce(_ state: inout SessionState, _ event: SessionEvent,
                   settings: SessionSettings) -> [SessionEffect]
```

`SessionRuntime` (main actor) owns the state. It feeds events to `reduce`,
performs the returned effects through ports, and turns what the ports
report back into events. Nothing else mutates dictation state, and no
callback checks whether it is stale: an event that names a dictation the
state no longer holds is dropped at the top of `reduce`.

Two things are deliberately outside `reduce`:

- **Resources.** Dropping a stale event must never leak the microphone or a
  stream. The runtime runs one task per dictation; cancelling the dictation
  cancels the task, and whatever that task holds or is about to receive (a
  capture that finished starting late, an open stream) is released by the
  task itself. Decisions are the reducer's; cleanup is the runtime's.
- **Audio.** Samples and levels never pass through the state.

`TriggerHandling.handle` runs `reduce` and returns. Effects are performed
after it returns, and nothing in it waits for Accessibility, capture,
speech or the disk, because it is called from the keyboard event tap.

### State

```
SessionState
  capture:    idle | awaitingPermission(intent?) | starting | recording
  pipeline:   [dictation]  audio stopped; each is draining, transcribing, ready or inserting; oldest first
  output:     free | inserting(DictationID) | replaying(ReplayID)
  microphone: unknown | granted | denied
  engine:     preparing | ready | failed
  notice:     Notice?      one short message for the pill, with its own id
  last:       the last inserted text, for Paste Again
  tap:        the double tap's arm, if any
```

At most one dictation uses the microphone, and at most three exist at once
(the one recording plus the pipeline). A second dictation can start while
the first is still being transcribed; text is inserted in the order it was
spoken, one insertion at a time.

### Events

- Triggers: `holdPressed`, `holdReleased(origin)`, `holdAbandoned`,
  `togglePressed`, `cancelPressed`, `pasteAgainPressed`, `pillStopClicked`,
  `pillCancelClicked`, `systemInterrupted`. Each carries the monotonic
  time it arrived. `origin` is `keyUp` or `interrupted` (the shortcut
  ended without a genuine key release). `holdAbandoned` means the hold
  turned out to be the start of a chord. `systemInterrupted` means the
  session was locked or switched away, or the Mac is going to sleep.
- Capture, each with its `DictationID`: `started`, `failed(reason)`,
  `stalled`, `interrupted(reason)`, `ended(summary)`.
- `transcript(id, result)`, `insertion(id, report)`,
  `reinsertion(replayID, outcome)`, `timer(timerID)`,
  `microphoneAccess(access)`, `engine(readiness)`.

`screenNotePressed`, `pasteScreenNotePressed` and `undoPressed` are
triggers too, but not the session's: the app takes them before the session does (section 14), and
`reduce` ignores them.

### Effects

- `requestMicrophoneAccess`
- `startCapture(id)` and `openStream(id, options)`
- `stopCapture(id)`: finish, and deliver what was heard
- `abortCapture(id)`: stop producing audio now; what was already delivered
  still counts
- `finishStream(id)`
- `discard(id)`: throw the dictation away. Its task is cancelled, its
  capture and stream are released, its audio is dropped, and nothing of
  it is transcribed or inserted.
- `insert(id)` and `reinsert(replayID, text)`
- `setTimer(timerID, after)` and `cancelTimer(timerID)`
- `record(entry)`: the Run Log

Timers are typed: `captureStart(id)`, `captureDrain(id)`,
`captureLimit(id)` and `notice(noticeID)`. A timer event is acted on only
if that exact timer is still armed, and a dictation that leaves a phase
cancels that phase's timer.

### Rules

1. **Start.** A hold or toggle press while `capture` is `idle` starts a
   dictation: allocate the id, `startCapture` (with the chosen
   microphone and the Bluetooth switch, section 6, "Audio capture"),
   `openStream`, and set `captureStart(id)` for 3 s, which includes any wait for the previous
   capture's teardown. The text options and the app in front are read
   once, now, and stay with the dictation. If three dictations already
   exist, show the busy notice and start nothing. If the microphone is
   `denied`, show the microphone notice and start nothing. If the engine
   has `failed`, show the engine notice and start nothing. An engine that
   is still `preparing` does not block recording: the transcript waits
   behind preparation.
2. **Permission.** If the microphone is `unknown`, the press requests
   access and `capture` becomes `awaitingPermission` holding the intent:
   the mode, the press time and, for a hold, that the key is down.
   Releasing or abandoning that hold, a second toggle press, Escape or
   `systemInterrupted` clears the intent; a new press replaces it. When
   access is granted, an intent that is still there starts a dictation as
   in rule 1. A granted result never revives a press that was released. A
   denied result clears the intent and shows the microphone notice.
3. **Recording.** `capture.started` moves `starting` to `recording`,
   cancels the start timer and sets `captureLimit(id)` for 15 minutes. A
   stop that was asked for during `starting` is applied now.
4. **Stop.** Releasing Hold to Talk, pressing Tap to Toggle again, tapping
   Hold to Talk during a toggle recording (rule 5), clicking the pill in
   toggle mode, the limit timer, `systemInterrupted`,
   `stalled`, `interrupted` and `capture.failed` while recording all do
   the same thing: `stopCapture`, cancel the limit timer, set
   `captureDrain(id)` for 2 s, move the dictation into the pipeline as
   `draining`, and make `capture` `idle`. The microphone can be asked for
   again at once; the capture adapter finishes one capture's teardown
   before it starts the next.

   `capture.ended` is the only thing that finishes a draining dictation.
   It cancels the drain timer and moves the dictation to `transcribing`
   with `finishStream`, unless less than 0.15 s of audio was captured, in
   which case the dictation is discarded and nothing shown. If the drain
   timer fires first it sends only `abortCapture`: the capture stops
   producing at once, the consumer still appends every chunk that was
   already delivered, and `capture.ended` then arrives as usual. A
   capture event for a dictation that is not `starting`, `recording` or
   `draining` does nothing, even though the dictation still exists.
5. **Double tap.** What a double tap of Hold to Talk does is a setting:
   a hands-free dictation (the default), a prompt, or nothing. Unless it
   is nothing, a hold released within 0.3 s of its press, by the triggers'
   own timestamps and whether it was `starting` or `recording`, is
   discarded and arms the tap. A Hold to Talk press within 0.4 s of that
   release uses the arm up and starts what the setting says at that
   moment: hands-free starts a toggle recording, prompt starts a hold in
   prompt style. The tap arms only if nothing at all was in progress when
   it was pressed and it ended with a genuine `keyUp`. Any other trigger,
   an abandoned hold, or a permission request clears the arm.

   A hands-free recording is a toggle recording like one Tap to Toggle
   started. Releasing the press that started it does nothing, and whatever
   stops or cancels a toggle recording stops or cancels it. If that press
   turns out to be the start of a chord (`holdAbandoned`), the recording
   is discarded like any abandoned hold.

   Hold to Talk stops a toggle recording, however it was started. A press
   that arrives while the recording is `starting` or `recording`, and is
   then released with a genuine `keyUp` while the recording is still
   there, stops it as in rule 4, at the release. If that press is
   abandoned as a chord or ends `interrupted`, nothing happens and the
   recording goes on. Such a press never arms the tap.
6. **Cancel.** Escape, or the pill's cancel button:
   - with a dictation `starting` or `recording`, discards that dictation
     and leaves the pipeline alone;
   - otherwise, discards every pipeline item that is not `inserting`,
     draining ones included. An item that is inserting, and a replay, are
     left alone, even while they wait for modifiers: a paste is never
     retracted;
   - while awaiting permission, clears the intent.

   `handle` reports true, and Escape is consumed, only if something was
   cancelled.
7. **Other triggers.** A toggle press during a hold recording is ignored.
   A hold press during a toggle recording starts nothing: it can only stop
   that recording (rule 5). `holdAbandoned` discards
   the hold's dictation like a cancel, with no notice. A hold release with
   no hold in progress is ignored, so a key still down after the 15 minute
   limit starts nothing until it is pressed again. `systemInterrupted`
   stops a recording in either mode as in rule 4 and discards a dictation
   that is still `starting`. Nothing resumes by itself when the session
   comes back.
8. **Order.** `transcript(id, result)` with empty text removes the item;
   if the recording lasted a second or more, the "nothing heard" notice is
   shown. Otherwise the item is `ready`. Whenever `output` is `free` and
   the oldest pipeline item is `ready`, the reducer claims `output` and
   emits `insert(id)`. Later items wait for it, even if they were ready
   first.
9. **Insertion.** Every `insertion(id, report)` frees `output`, removes the
   item, and applies rule 8 again. `inserted` and `leftOnClipboard` record
   the Run Log entry and, when the text is not empty, remember it for
   Paste Again; `leftOnClipboard` also shows a notice telling the user to
   paste. A dictation that only pressed Return leaves the remembered text
   as it was. `nothingToInsert` (a macro whose saved text is empty) does
   nothing more. `failed` records the entry and shows an error notice; a
   "press enter" that could not be posted says so. Once a paste has been
   posted for a dictation, nothing is ever posted for it again
   automatically.
10. **Failures.** The start timer firing in `starting`, or
    `capture.failed` in `starting`, discards the dictation and shows the
    microphone-unavailable notice. A failed transcript removes its item,
    records the entry with its audio so it can be retried, and shows an
    error notice. An engine that fails while a dictation records does not
    interrupt it; its transcript fails in the ordinary way.
11. **Paste Again.** When `capture` is `idle`, the pipeline is empty,
    `output` is `free` and there is a last text, the reducer claims
    `output` as `replaying` and emits `reinsert`. `reinsertion` frees it.
    A replay pastes the same text, never presses Return, is not recorded,
    and is never watched for a correction. If the text was left on the
    clipboard or could not be pasted, the same notice as in rule 9 says
    so.
12. **Notices** expire by their own timer: 1.4 s for information, 4 s for
    errors. Starting a dictation dismisses the notice.

When the runtime performs a dictation's `startCapture`, it reports the
start to the app (`onStart`): that dictation's id and the app in front it
read for it. The app learns of a start only this way, never by reading the
session's state, which may already have moved on to a later dictation by
the time the effect is performed. When a dictation leaves the session, the
runtime also reports a `DictationCompletion` to the app: its id, how it
ended, the speech result if there was one, and the processed text and
flags if composition ran. A dictation reported as started is reported as
completed after it.
Clearing the Run Log also makes the session forget the remembered text.

### What the pill shows

`PillContent` is a pure function of `SessionState`: `listening` while
starting or recording; otherwise an error `notice`; otherwise `waiting`
while the pipeline is not empty (with the reason `preparingModel` when the
engine is not ready); otherwise an information `notice`; otherwise
`hidden`. Nothing is shown while awaiting permission: the system's prompt
is on screen. The runtime hands each captured chunk, with its time and its
dictation, to a `LevelSink`, and the pill reads the level from there.

## 4. Ports

Defined in `DictationCore/Ports.swift`. Each is small enough to fake in a
test.

| Port | Implemented by | Purpose |
|---|---|---|
| `AudioCapturing`, `AudioCapture` | `MacPlatform` | Start a capture; deliver 16 kHz mono `Float` chunks to one consumer, in order and without dropping; stop or abort |
| `SpeechTranscribing`, `SpeechStreaming` | `SpeechEngine` | Prepare the model, report readiness, open a stream, append samples, report progress when asked, finish with text, cancel |
| `TranscriptProcessing` | `SorelloApp` over `TextRules` | An immutable snapshot of the user's text rules: transcript, style and insertion context in; text to insert out |
| `TextInserting` | `MacPlatform` | Run one insertion: find the destination, read the text around the cursor, ask the caller to compose the text for it, paste; report the outcome |
| `MicrophoneAuthorizing` | `MacPlatform` | Current access, and a request |
| `FrontmostAppReading` | `MacPlatform` | Bundle identifier and name of the app in front, read when a dictation starts |
| `HistoryRecording` | `Persistence` | Save a Run Log entry and its samples |
| `LevelSink` | `SorelloApp`, over `SorelloUI`'s level feed | Hear each captured chunk with its time, to show the voice |
| `SessionClock` | `DictationCore` | Monotonic now, and sleeping; a manual clock in tests |

`TextFieldReading`, the bounded Accessibility reads used by insertion and
by the correction watch, is declared in `DictionaryKit` and implemented in
`MacPlatform`. No Accessibility type enters `DictationCore`.

How the runtime uses them:

- **Capture.** `start` honours task cancellation: it either throws after
  releasing the microphone or returns one live capture. A capture returned
  to a dictation that has since been discarded is aborted by the runtime at
  once. One consumer reads `events`, appends each chunk to the speech
  stream and to the recording kept for the Run Log, and reports
  `capture.ended` exactly once, only after the stream of events has
  finished and every delivered chunk has been appended. `abort` closes the
  stream at once: chunks already delivered stay readable, anything not yet
  delivered is dropped. `events` buffers without limit and never drops
  audio; the 15 minute limit bounds it. The level sink follows the newest
  dictation only: once it has heard a chunk from a newer dictation it
  ignores everything from an older one, so a draining dictation's last
  chunks never disturb the wave. That filter is for the picture only; the
  audio still reaches speech and the Run Log.
- **Speech.** A stream is its own object with a synchronized ingress, so
  `append` and `cancel` are plain synchronous calls that never wait for the
  model. `finish` is called once; `cancel` wins over it and makes a pending
  `finish` throw `cancelled` promptly. If preparation fails, every waiting
  `finish` throws `engineUnavailable`; `prepare` called again starts a new
  attempt, and concurrent calls share one. `failed(.modelMissing)` means
  no model is on the Mac yet. A new attempt looks for it again, so the
  engine becomes ready without a relaunch once the model has arrived
  (section 5).
- **Text.** The processor is a snapshot taken when the dictation starts, so
  editing a macro while a dictation waits changes nothing for it. Insertion
  context is read only when the dictation reaches the head of the pipeline,
  after the text before it has landed.
- **Insertion.** `insert` takes a `compose` closure. The adapter waits for
  the shortcut's modifiers, finds the destination, reads the context, and
  only then calls `compose` exactly once, telling it where the text is
  going: to the cursor (with the context, and a token naming the field and
  selection that were read) or only to the clipboard (with the reason).
  `compose` runs the text rules and returns the text and whether to press
  Return. The runtime passes the token, unopened, to the app's hook, and
  the correction watch takes its anchor from it; it never looks for the
  focused field itself. A clipboard-only composition and a replay give no
  token, so they are never watched. Only a dictation reported `inserted`,
  typed rather than pasted from a macro, without Return, with a correction
  id and a token, starts a watch; every other ending releases the anchor.

## 5. Speech engine

Ported from an earlier runtime by the same author, which was measured and
tuned there:

- The model is kea-b-0.1, a 1-bit derivative of NVIDIA Parakeet v2, as a
  Core ML encoder with one 15 second function, a vDSP feature front end
  and an Accelerate TDT decoder. English only. The decoder and joint
  weights (`decoder_joint.f32bin`) are read in place from a single
  contiguous buffer rather than copied per tensor or pre-expanded into
  derived tables. For each decode or candidate search the decoder lazily
  memoizes a small bounded cache of hot token input projections (up to
  96 entries, < 1 MB) and keeps only the weight-only initial blank state
  (12.8 KB) plus ~30 KB of reusable recurrent/logit scratch buffers
  across calls. Each decode zeroes the reusable scratch on exit. The
  token cache is wiped and released then too, except when checking a
  candidate. That search shares its own cache across chunks and strengths
  and wipes it on exit, including cancellation or error. Under `.everyFile`
  (every Mac load and any directory outside the iPhone app's bundle) that
  buffer is owned bytes read once and hashed, so later edits or
  truncation on disk cannot alter or fault inference; for the iPhone
  app's read-only, code-signed carried bundle (`.signedAppBundle`,
  section 13) the file is memory-mapped read-only so its pages stay clean
  and evictable.
- Where the encoder runs is read from the hardware once, when the engine
  is made (`MLComputeDevice.allComputeDevices`), never from the
  architecture the app was built for. On a Mac with a Neural Engine it
  runs there (`cpuAndNeuralEngine`). On a Mac without one, which is every
  Intel Mac, Core ML's CPU kernels are the fallback (`cpuOnly`): the same
  model files, the same chunks, front end and decoder, only slower and
  with the weights unpacked in memory. The GPU is not used: nothing about
  it can be checked on the Macs Sorello is built on. The two paths may
  differ where two words score almost alike, as 16-bit and 32-bit
  arithmetic do. The General screen says which one this Mac uses.
  `sorello-transcribe --cpu` and `Sorello --self-test --cpu` force the
  fallback, so it can be proved on any Mac.
- `SpeechEngine` is an actor with its own serial executor. Model loading,
  warm-up and every prediction run there, one at a time. Inside a single
  decode call, `NativeMath` fans row-sharded BLAS matrix-vector
  multiplies across a private work-stealing worker pool sized to the
  machine's performance cores and bounded by the platform ceiling (up to
  4 threads on a Mac, capped at 2 on an iPhone across all fallback
  paths), created lazily on the first decode, woken for the call with a
  brief bounded spin before blocking on condition variables, parked on
  exit so idle CPU is zero, and joined when the model tears down.
  `append` on a stream never waits for model work.
- The model is loaded from the store,
  `Application Support/<bundle id>/Models/<hash>`, one directory named by
  the SHA-256 of the model's manifest, because
  Core ML's Neural Engine cache is keyed by the model file's path and
  identity: a copy that is never rewritten stays warm across app updates
  that keep the model. Each file's SHA-256 is checked against the
  manifest before loading, every time the model loads. The CPU fallback
  loads the same copy, so both paths share one store and one check.
  Every bundle the Mac loads is checked so: the store's copy, the app's
  own copy, and the bundle the `sorello` command or
  `sorello-transcribe --model` is given. Only the iPhone app skips the
  hashing, for the model in its own signed bundle (section 13). The manifest's `compute_units`
  records how the model was exported; nothing reads it. How the model
  gets into the store is under "Getting the model" below.
- Audio is cut into 15 s chunks that overlap by 2 s and are joined on a
  word both chunks heard. Long silences are compacted first. The shared
  vectors in `Tests/Vectors` pin this behaviour, as they do on Linux.
- Compaction holds all of a stream's audio until it first hears speech,
  because a recording with no speech at all reaches the model unchanged. A
  stream opened with `boundsLeadingSilence` lets that silence go as it
  grows: each time more than one chunk (15 s) of it is held, all but the
  short margin speech would keep is dropped. Whenever speech occurs the
  text is what it would be without the option; only a recording with no
  speech at all differs, and the model then hears at most the last 15 s of
  it. The Mac app never asks for it; the iPhone app asks for a voice note
  and for in-keyboard dictation, both of which may begin with a long
  silence (section 13).
- Preparation starts at launch, and again when a download has put the
  model in the store. The first preparation on a machine can take minutes
  on the Neural Engine, which compiles the model for itself; the fallback
  takes seconds every time. The menu and the General screen show its
  state and offer a retry after a failure.
- The dictionary biases decoding through a graph built per dictionary
  revision and app. `docs/dictionary/DESIGN.md` is the contract for
  entries, validation, boosting and correction suggestions.
  Where that document and this one disagree about where the dictionary is
  stored or what happens to an unreadable file, section 7 here wins.
- For correction suggestions the engine keeps what it needs to decode one
  dictation again, in memory only: the most recent one that asked for it.
  A late result from an older dictation never replaces a newer one's.
  Starting a new recording, clearing the Run Log, or the watch ending
  releases it.
- Correction checks reuse the snapshot graph and follow one decoder path
  while strengths choose the same tokens. A strength that chooses a
  different token resumes at that decision only if needed. Each strength
  must produce the same token IDs and emission frames as a separate decode,
  including at overlapping chunks. DictionaryKit owns the order, acceptance
  and three-second budget. Cancellation and expiry apply inside a decode
  and before using even a previously completed result.
- The search belongs to one candidate on the engine executor. It shares
  one bounded projection cache across attempts. Each retained chunk can
  have at most six pending splits for seven strengths. Each saved recurrent
  state takes 12.8 KB. Token storage grows from one token per frame to
  at most ten, up to about 30 KB per path for a full 15 s chunk. The
  worst case across all seven paths and 16 MiB of retained projections
  is about 7 MiB of tokens plus 2.6 MiB of saved states, before allocator
  overhead. Interrupted paths restart from the beginning on retry.
  Saved states, token buffers and the cache are wiped
  on release, including on cancellation and errors. No search survives
  the check or becomes part of the retained dictation.
- Find Strength first decodes the sentence without the word. Only if
  the word is missing does it start the same search on the retained
  projections. It keeps its own acceptance rule and has no correction
  deadline. Cancellation discards even a completed result.

### Progress

A stream opened with `reportsProgress` also tells its owner what it has
heard while the audio is still arriving, through its `progress` feed, for
one consumer. A stream opened without it has no feed and does no work
for one. The Mac app never asks for progress.

- **Settled and provisional.** Each full chunk transcribed brings one
  report: the text that has newly become *settled*, and the
  *provisional* tail, which is everything else heard so far. No later
  chunk can change settled text, and each settled word is reported once,
  in order. A word settles once it starts before the next chunk does,
  less the alignment tolerance: a seam only replaces words from there
  on. Either part of a report may be empty.
- **Casing.** Settled text has the dictionary's casing, as `finish`'s
  text has. A word that an entry of several words could still join to
  words not yet settled stays in the provisional tail until it cannot.
  The provisional tail has the casing its own words give it, and may
  change.
- **The last piece.** `finish` sends the last report before it returns:
  every word not reported as settled yet, with those of the shorter
  chunk the end of the audio leaves, and an empty provisional tail. Then
  the feed ends. The settled text of every report, empty ones left out,
  joined by single spaces, is exactly the text `finish` returns, however
  the audio was split into appends.
- **Endings.** A failed or cancelled stream ends its feed without a last
  report, and nothing is reported once `cancel` has returned. Settled
  text reported before a failure stays as it was.
- **Never waiting.** The feed keeps every report its consumer has not
  read yet, so reporting never waits for the consumer, and the model
  goes on to the next chunk at once. `append` never waits for either.

### Getting the model

The Mac app does not carry the model. (The iPhone app does, and never
downloads one: section 13.) `Models/model.lock.json`, the pin, ships in
the app as `Contents/Resources/model.lock.json`, and it is all Sorello
knows about where the model is and what it must be:

- `source`: the address the model's files are under, at one fixed revision
  of the model's repository on Hugging Face.
- `builds`: each is a directory under `source` that holds one complete
  model. A build gives the SHA-256 of its `bundle.json`, its size in
  bytes, and what it `requires`: `macos`, `ios` or both, each the lowest
  version of that system the build runs on. A build that names both runs
  on both, and each system judges only its own: a Mac reads `macos`, an
  iPhone reads `ios`. A build fits only a system it names, so one that
  names neither fits nothing.

Sorello uses the first build that fits the system it runs on. It judges a
model the app carries by the same rule: a carried build is used only if
the pin lists it and it fits. A build that requires something this
version of Sorello does not know, or gives a version it cannot read, for
either system, is passed over on both: a Mac does not take a build whose
`ios` it cannot read. So a later pin can list builds for other Macs (an
older system, a Mac without a Neural Engine) and an app that has never
heard of them takes none of them by mistake. One build is listed today,
for macOS 26 or later and for iOS 26 or later; a Mac without a Neural
Engine runs that same build on its processor until it has a build of its
own. Builds for other Macs wait on other branches of the model's
repository until they have been tested, and join the list then: nothing
else in Sorello changes when one does. When no build fits this Mac,
Sorello says so and offers no download.

Where the engine looks, in order: the store; then the app itself, when it
was built with `SORELLO_MODEL_DIR` and so carries a build the pin lists
that this Mac meets, which is copied to the store once, under the store's
file lock; otherwise the model is absent. Then the engine reports
`failed(.modelMissing)`, and it looks again each time it is asked to
prepare. Once the pinned model is complete in the store, everything else
there is removed. A stored copy whose files do not match its manifest is
removed when the engine loads it; without a copy in the app, the model is
then absent again, and the download is offered again.

The download:

- **Only when asked.** It starts when the user chooses Install Speech Model or
  retries in setup, or chooses Download on the General screen, and at no other time: not at launch, not on a
  timer, and not again by itself after it fails or the app quits.
- **What is fetched.** `bundle.json` first, which must have the SHA-256
  the pin gives. Then every file it lists, at the path it lists, each
  checked against the manifest's SHA-256 when it is complete. A path that
  is absolute or leaves the build's directory is refused. A file that
  fails its check is deleted and the download fails. Sorello never writes
  more bytes than the pin says the build has.
- **Where it goes.** Into a directory of its own inside the store, which
  outlives the app quitting. One process at a time downloads into it;
  another waits for it, and then usually finds the model there. When every file is there and checked, that
  directory becomes the stored model in one rename, under the store's
  lock, as a copy from the app does, and the engine is asked to prepare.
  Nothing is loaded from a download that has not finished, and the engine
  checks every file again when it loads.
- **Stopping and going on.** Cancel stops the download at once; letting
  go of its files can take a moment. Download pressed meanwhile starts a
  new download once it has, and never joins the cancelled one.
  A download that was cancelled, failed, or cut off by quitting goes on
  from what it has when the user starts it again: finished files are not
  fetched again, and a part of a file is continued with a range request
  when the server honours it, and fetched from its start when it does
  not.
- **What the user sees.** The bytes received out of the build's size, and
  when it fails, why, in one of four plain sentences: there is no
  connection or it dropped; the server did not provide the model; what
  arrived did not pass its check; the disk is full. None carries an
  address or a file name.
- **The connection.** HTTPS only, to `source` and to wherever its host
  redirects, at most five times and only to HTTPS. One session with no
  cookies, no cache and no stored credentials. Each request is a GET with
  `User-Agent: Sorello/<version>`, `Accept-Language: en`, and `Range` when
  it continues a file; Sorello adds nothing else. A connection that is
  silent for 30 seconds is given up as dropped.

### Transcribing a file

`FileTranscriber`, in `FileTranscription`, turns one file into text. The
main window's Transcribe screen (section 8) and the `sorello` command (section 10,
"The command") both call it, and nothing else transcribes a file, so the
same file with the same dictionary and rules gives the same text in both.

- **What it reads.** Whatever `AVAudioFile` opens, which reads a file's
  first audio track. On macOS 27 that is WAV, AIFF, CAF, FLAC, MP3, AAC
  and Apple Lossless in M4A, Ogg Vorbis and Ogg Opus, and the soundtrack
  of an MP4 or MOV video. WebM and Matroska are not, and neither is a
  video without sound. Sorello adds no decoder of its own and no
  dependency for this: a file AVFoundation cannot read is refused.
- **How it fails.** In one of these ways, none of which carries anything
  the file holds: the file cannot be opened (it is not there, it is a
  directory, or it may not be read); Sorello cannot read it (a format
  above it is not, no soundtrack, or damaged part way through); the model
  is not downloaded; there is no model for this Mac; the model could not
  be loaded; the transcription failed; or it was cancelled. A failure
  part way through gives no text at all, never the text so far. Audio
  that ends less than a quarter of a second before the length a
  compressed file states is read to where it ends: that is the end of the
  file, not damage. A read that fails sooner is.
- **The text.** The text a Run Log retry would give (section 7): the
  engine transcribes with the dictionary words that apply everywhere, and
  the transcript then goes through the user's text rules, in plain style,
  with no text around a cursor: spoken numbers, spoken quotes and
  brackets, voice macros, and the trailing "press enter" removed when that
  rule is on. Both the dictionary and the rules are taken as they are when
  the transcription starts, before any wait for the model; an edit made
  during it applies to the next file. The caller may leave out the
  dictionary, the rules or both, as the command's `--no-dictionary` and
  `--no-rules` do. Nothing is pasted and no key is pressed.
- **Memory.** The engine reads the file itself, on its executor, in
  pieces of at most 8192 samples at 16 kHz, and reads the next piece only
  when the last has gone into the chunker. So however long the file, it
  holds about one 15 second chunk, one piece and the text. Of the silence
  before the first speech it holds one chunk at most; a file with no
  speech at all is then read a second time, without its silence
  shortened, as a recording with no speech is heard. Between chunks
  it lets other work on the engine run, so a dictation made while a long
  file is transcribed waits for the chunk in progress, not for the file.
  A file is not a recording: it keeps nothing for a correction
  suggestion, and does not release or stop a dictation's.
- **Progress.** While the model prepares, it says so. Then it says how
  much of the file's audio has been read, against the file's length as
  `AVAudioFile` gives it, which for a compressed file may be an estimate:
  the amount read is never shown as more than the length.
- **Cancelling** the task stops it before the next piece or chunk, and
  gives no text.
- **What is kept.** Nothing. The file is read where it is. The text is
  held by the Transcribe screen until the main window closes or the
  screen takes another file, or written to standard output by the
  command; neither puts it in the Run Log or anywhere else on disk. The
  screen writes it to a file only when the user chooses Save and where
  they choose.

## 6. macOS adapters

### Shortcuts

- A binding is either a key with optional modifiers, or a set of modifier
  keys alone (left and right distinguished; Fn is a modifier here).
  Defaults: Hold to Talk is Fn; Tap to Toggle and Paste Again are unset.
  A binding cannot be empty, cannot be Escape, cannot be a bare typing key,
  and cannot repeat another action's.
- One active event tap at the session level, on the main run loop, reads
  key and modifier events. Its callback only normalizes the event, runs the
  matcher and calls `handle`; it never waits. It needs Accessibility.
  Without it the adapter reports `needsAccessibility` and no shortcut
  works.
- A key binding consumes its own key-down, its repeats and its key-up, and
  always consumes the key-up of a key-down it consumed. Auto-repeat never
  triggers anything; an action triggers again only after a fresh key-down.
  A modifier-only binding consumes nothing and matches only while exactly
  its keys are down, tracked per physical key.
- A modifier-only hold starts at once. If another key goes down within
  0.3 s the hold was a chord: `holdAbandoned`.
- A hold ends as `holdReleased(interrupted)` when the system disables the
  tap (the adapter enables it again), when secure input begins, or when
  the bindings change under it. While secure input is on, the adapter
  reports that shortcuts are paused. Secure input is polled while a hold
  is active, while any key or modifier is believed down (so a key-up
  swallowed by secure input still interrupts cleanly), while paused by
  secure input, while recording a binding, or while visible UI shows
  shortcut status; when idle with no keys down, polling stops so App Nap
  can engage.
- When the session is locked or switched to another user, and when the Mac
  is about to sleep, the adapter sends `systemInterrupted`, whatever the
  shortcut mode, so a toggle recording does not go on behind a lock
  screen.
- Escape is delivered as `cancelPressed` and consumed only when `handle`
  returns true.
- The Screen Note and Paste Screen Note actions (section 14) are key
  bindings like the others, given to the adapter only while screen notes
  are on. ⌘Z is delivered as
  `undoPressed`, and consumed only when `handle` returns true, which it
  does only while a note records.
- Events Sorello posts itself carry a fixed tag and are ignored by the tap.
  Only a fresh dictation pasted into Sorello itself has a distinct fixed tag,
  so setup can identify it. A dictation recovered after voice filtering
  counts as fresh. Other apps always receive the same ordinary tag.
  Neither tag carries content or an identifier for the dictation.
- The shortcut recorder in Settings reads the next key or modifier set from
  the same tap. While it records, shortcut matches deliver no triggers.
  `systemInterrupted` comes from system notifications, not from the tap,
  and is still delivered while the recorder is open, while shortcuts are
  paused, and when the tap could not be created at all.
- The Fn key also has a system action (emoji, input source or dictation).
  Setup explains how to set it to "Do Nothing"; Sorello never changes
  system settings itself.

### Audio capture

- `AVCaptureSession` with an audio data output on a private queue. The
  audio engine's input tap is not used: with some Bluetooth and aggregate
  devices it delivers no buffers.
- The input is the system default, or a microphone chosen in Settings and
  found again by its unique identifier (the default is used if it is
  gone). Samples are converted to 16 kHz mono `Float`. A format change
  mid-capture rebuilds the converter; `stop` flushes the converter's tail.
- **Bluetooth headsets.** Opening a Bluetooth headset's microphone
  switches the headset to its call profile: the microphone is poor, and
  whatever the user is listening to drops to call quality until the
  recording ends. So when a dictation would record from the system
  default and the default is a Bluetooth device, Sorello records from
  another microphone that stands in for it, if there is one. The General
  switch "Avoid Bluetooth microphones" turns this on or off. It is on by
  default, as the iPhone app's "Use iPhone microphone" is.
  - Only the default is replaced. A microphone chosen by name is used as
    chosen, Bluetooth or not. When a chosen microphone is gone, the
    default takes its place and may itself be replaced.
  - The stand-in is the built-in microphone, or failing that the first
    wired input in the system's order: USB, Thunderbolt, FireWire, PCI,
    HDMI or DisplayPort. Nothing else stands in: no other Bluetooth
    device, no virtual or aggregate device, no AirPlay or Continuity
    (iPhone) microphone, and no device whose transport is unknown. While a
    laptop's lid is closed, its built-in microphone cannot hear, so it
    does not stand in then.
  - With nothing to stand in, or with the switch off, the Bluetooth
    microphone is used. If the stand-in fails to open, the start fails
    as it would for any device, and so does a chosen or standing-in
    microphone that has gone by the time it is opened; Sorello does not
    then try the Bluetooth microphone.
  - The choice is made once per dictation, when its capture opens, from
    the devices present at that moment. A capture keeps the device it
    opened until it ends. If a headset connects or the default changes
    during a recording, that recording carries on as it was, and the next
    dictation chooses again. If the device being recorded from goes away,
    the capture reports `interrupted`, as for any device.
  - One pure function, `MicrophoneChoice.resolve`, makes the choice from
    the device list (each device's identifier, name, transport, whether
    it is the default and whether it is silenced by a closed lid), the
    chosen identifier and the switch. The capture adapter calls it to
    open a device, and the app calls it for the General screen, so General
    shows the microphone that a dictation started now would record from.
    The device list is read again whenever a device comes or goes, the
    default input changes, or the displays change (closing a lid changes
    them).
  - The session reads the switch with the chosen microphone when a
    dictation starts, and both travel in its `CaptureRequest`. Nothing
    about the choice enters `SessionState`.
- The microphone is held only from `start` until `stop` or `abort` has
  torn the session down. Starts and teardowns run one at a time, in the
  order asked. Audio stays in memory; nothing is written to disk until the
  Run Log entry is saved after insertion.
- `start` returns when the session is running and gives up after 3 s,
  which has to cover a Bluetooth headset switching profile. Opening a
  device blocks and cannot be interrupted, so when the 3 s pass during
  the open, `start` throws as soon as the open returns and the device has
  been released; the session's own timer has discarded the dictation by
  then. A capture that delivers nothing for 2 s reports `stalled` once. A
  device that goes away reports `interrupted`; any other error reports
  `failed`.

### Text insertion

One insertion is one transaction, and the adapter runs one transaction at
a time:

1. Wait, up to 1 s, until no Command, Option, Control or Shift key is
   down.
2. Decide where the text can go. If a modifier is still down
   (`modifiersStillDown`), the screen is locked or this user's session is
   not the active one or is going to sleep (`screenLocked`), or the app
   has no Accessibility (`accessibilityMissing`), it can go only to the
   clipboard: nothing will be posted, and no field is read.
   Otherwise find the focused field of the app in front (capturing it
   verifies focus and a non-secure subrole before the first selection and
   character-count read, which may be batched on the element) and read up
   to 16 UTF-16 units each side of the selection, re-checking focus and
   subrole before every subsequent read and after the last one (nothing,
   for a secure or unreadable field; the paste still goes ahead).
3. Call `compose` once, with that destination. Then classify what it
   returned, before touching the clipboard:
   - no text and no Return: `nothingToInsert`;
   - clipboard only, with text: write the text plainly and report
     `leftOnClipboard(reason)`;
   - clipboard only, with Return alone: write nothing and report
     `failed(commandNotPosted)`.
4. Check again immediately before posting the first key, because
   `compose` took time: this user's session is active, unlocked and not
   going to sleep; Accessibility is trusted; no Command, Option, Control
   or Shift key is down; the same app is in front; and, where it can be
   read, the prepared field still has focus and the same selection. If a
   check fails, no key is posted and the correction anchor is released.
   Text is left on the clipboard with the reason that applies
   (`screenLocked`, `accessibilityMissing`, `modifiersStillDown` or
   `targetChanged`); a lone Return is `failed(commandNotPosted)` and the
   clipboard is not touched. A field that cannot be read still gets a
   best-effort paste into the same app in front, without a correction
   watch. Sorello never brings another app forward to recover.
5. With text: if restoring, snapshot every item and type on the
   pasteboard. Write the text, marked transient when it will be restored
   so clipboard managers skip it, and remember the change count the write
   produced. When the snapshot will be restored, offer the text on demand
   so Sorello sees the destination app read it (reads before the paste is
   posted, such as a clipboard manager's, do not count). Post Command-V
   with the key that types "v" under Command in the current layout (the
   ANSI V key if none does). Report `inserted` now: it means the paste
   was posted, which is all the system can tell us.
6. For Return after text: 80 ms after the paste, check again that the
   session is available, Accessibility is trusted, no modifier is down,
   the same app is in front and, where it can be read, the same field has
   focus (its selection has moved, because the paste moved it). If a
   check fails, skip Return; the paste that was posted is still
   `inserted`. A dictation that is only "press enter" posts Return alone
   under step 4's checks, without the wait, and leaves the clipboard
   untouched. If no key at all was posted the outcome is never
   `inserted`. Nothing is tried again on unlock, switch-back or wake.
7. If restoring: once the destination app reads the paste, wait 150 ms
   (never past 1 s after the paste), or wait 1 s after the paste if
   nothing reads it, then put the snapshot back, but only if the
   pasteboard's change count is still the one from step 5. A snapshot
   that could not be taken in full, or is larger than 32 MB, is not
   restored. The next transaction starts only after this step.

If the caller is cancelled before any key is posted, the transaction
stops and reports `failed(cancelled)` once. If it had already written to
the clipboard, it puts the snapshot back only under step 7's conditions:
a complete snapshot within the size limit, and a change count that still
matches its own write. Otherwise it lets the clipboard be, without
another write. The next transaction waits until that is settled. After a
key is posted cancellation changes nothing: the adapter finishes the
guarded Return and the guarded restore on its own, and nothing is ever
posted twice.

Pasteboard access across apps cannot be made atomic; the change count is
what the system offers, and it is what protects something the user copies
in the meantime. Insertion sits behind `TextInserting` so another strategy
(typing, or per-app choices) can be added without touching the session.

### Accessibility reads and permissions

- `TextFieldReading` wraps the focused element: its selected range, its
  length and a substring. Every read is bounded; a whole value is never
  read. A field that is secure, or whose security cannot be determined,
  reads as nothing, and it is checked again before each read. Reads run on
  their own queue with a short per-message timeout and a total deadline of
  0.3 s for the insertion context; work that misses the deadline is
  abandoned, not waited for.
- Microphone access is requested the first time a dictation needs it.
  Accessibility is granted in System Settings; setup opens the pane with a
  card to drag in (adapted from Scrawl and AskForPermission, MIT, notices
  in `ThirdPartyNotices.md`). A card starts once and ends once. Ending
  it, from any point and in the air included, takes down its flight,
  timers and pending delays, so nothing that was under way brings it back
  or calls its finish a second time.

### Updates

Sorello updates itself with Sparkle. A build has an update feed or it has
none. `Config/identity.conf` gives each channel's feed and the public key
updates are signed against, and `scripts/build-app.sh` writes them into the
app's `Info.plist` (`SUFeedURL`, `SUPublicEDKey`). A nightly follows the
nightly feed and a release the release feed, so neither is ever offered
the other's builds. A development build has no feed.

- A build with no feed has no updater: Sparkle is never started, the menu
  has no update row, General has no update setting, and no connection is
  opened.
- With a feed, Sorello checks it once a day while it runs, and when the
  user chooses Check for Updates… in the menu, which cannot be chosen
  while a check Sorello made on its own is still fetching. General has a switch,
  "Check for updates automatically", on from the first launch; turned
  off, only the menu's command checks. Sorello never asks whether it may
  check.
- A check the user asked for shows Sparkle's own windows, in front: that
  it is checking, that Sorello is up to date, or the newer version with
  Install. They are Sparkle's to draw, as the menu is the system's. They
  are not windows in the sense of section 8: they do not put Sorello in
  the Dock.
- A check Sorello made on its own never shows a window and never takes
  the keyboard from the app the user is in: a dictation is pasted where
  the cursor is, and a window arriving in front would take the paste.
  When such a check finds a newer version, the menu's row reads "Update
  Available…" instead, until that version is installed or skipped or the
  user has seen it; choosing the row shows Sparkle's window for it.
- Nothing is installed without the user's word, given in Sparkle's
  window. Sparkle offers there to install later versions by itself; that
  is off until the user turns it on. The window shows no release notes:
  a page rendered in it, even while it is hidden, could open a browser
  by itself, and fetches from wherever it likes.
- What Sparkle downloads is used only if its signature verifies against
  the key in the app, and it is checked before it is opened. Installing
  replaces the app where it is and opens the new one. Its identity is the same, so its settings, model and
  permissions are the ones it had.
- A check sends nothing about the user or the Mac: Sparkle's system
  profile is never enabled, and no cookie outlives a check. Each request
  says `User-Agent: <name>/<version>` and `Accept-Language: en`. The
  server learns the address the request came from, and the app's name
  and version.
- The app follows only the feed in its `Info.plist`. A feed address left
  in its preferences is removed at launch, not followed.

## 7. Persistence

Everything is under `Application Support/<bundle id>/`, in a directory only
the user can read. Files are written atomically and carry a `version`. The
app never fails to launch over data: settings, the dictionary or macros
that cannot be read are moved aside and replaced with empty ones, and a Run
Log that cannot be read is deleted. A file that is there but cannot be
opened (a permission problem, not damage) is left alone: it is not deleted,
moved or written over, and its store works without it until it opens.

- **Settings**: typed keys over `UserDefaults`, exposed as one observable
  `SettingsStore`.
- **Dictionary**: `dictionary.json`. Entries with their sounds-like
  spellings, per-app limits, the ignore list for suggestions. 1000 entries
  at most. A file from 0.0.1 loads unchanged. Spellings are kept, and
  written back unchanged, whether or not their experiment is on.
- **Macros**: `macros.json`.
- **Run Log**: `history/index.json` and one 16 kHz WAV per entry. Twenty
  entries; older ones and their audio are deleted. It stores no app names.
  One writer serializes saving, deleting and clearing. An entry appears in
  the index only after its audio is on disk, and audio files with no entry
  are removed at launch. Clear removes the index and every audio and
  temporary file, and cancels any save that began before it. Retry
  transcribes an entry's audio again with today's dictionary and text
  rules and replaces the entry's words; it never pastes or presses a
  key. An entry goes on saying how it ended, so a retry never turns
  pasted words into a command alone, or a command into words: such a
  retry, like one that hears nothing or fails, leaves the entry as it
  was.

- **Screen notes**: `ScreenNotes/`, one folder per note, the newest 20
  (section 14).
- **Voice isolation (Mac Labs)**: `voice-profile.json` (`0600`, excluded
  from backup: the enrolled voice anchor, per-microphone ring buffer, and
  optional 72-hour temporary adjustment; never stores audio) and
  `VoiceIsolationModels/` (manually placed models) plus
  `VoiceIsolationModels/Pinned/` (the pin-verified downloaded bundle's
  `ModelStore`, kept outside `Models/` so speech-model garbage collection
  never touches it).

## 8. Look and motion

Sorello follows the iPhone app. Its windows and the pill are always dark.
Controls are monochrome: white ink on near-black with a hairline edge.
Colour marks only small things that show a state. The menu under the
menu-bar item is the one exception: it is the system's own (see Windows).

| Token | Value | Use |
|---|---|---|
| aurora | `#6DFFA8` | The mark's dot: ready, live, done |
| glacier | `#67E8F9` | The wait's shimmer, and preparing |
| ember | `#F5C66B` | An error's symbol, never a dot |
| coral | `#FF7D5E` | Destructive actions only |
| tangerine | `#FF9233` | Sorello Nightly's stars, on its app icon only |
| screen | `#05080A` | Window background |
| card | `#0F1A1C` | Rows and cards |
| pill | `#09090A` | The pill and primary buttons, edged `#6E6E70`. Buttons use 0.5 pt (1 pt with Increase Contrast) |
| ribbon | `#F5F8FF` to `#6DFFA8` | Cool white to aurora along the speaking ribbon |
| toggle | `#3FD17A` | A switch that is on |
| marker | `#FF3B30` | A screen note's ink and pins, over the screen and on its keyframes |

Display text (window titles, onboarding headlines, the app's name) is
Urbanist, the typeface of the Audeo Labs site, set as the site sets its
headings: Medium, tracked in by 0.015 em. Everything else is the system
font. Text meets 4.5:1 on its background and accents 3:1; `DesignCore`
tests hold the palette to that.

### The pill

The pill is drawn in a borderless, non-activating panel at the status-bar
window level, on every Space and over full-screen apps. It appears on the
screen that has keyboard focus when the dictation starts (`NSScreen.main`;
failing that the screen under the pointer) and stays there for that
dictation; if that screen goes away it moves to the main one. The panel
that draws ignores the mouse entirely. Controls (stop, cancel, a notice's
actions) sit in a second small panel exactly the size of those controls,
shown only while there are any, so the pill never swallows a click meant
for the menu bar. Neither panel ever takes keyboard focus.

The pill is the iPhone island itself, on every screen: a capsule 36 pt
tall in the pill colour. The outline around the pill and Cancel is 1 pt
wide (1.5 pt with Increase Contrast). The pill is only as wide as what it
holds (about 166 pt while listening). It hangs 8 pt below the top band,
which is the menu bar, or the camera housing's band where that is taller.
Its middle is the housing's middle on a screen with a camera island or a
notch, and the screen's middle on one without. The housing is read from
`NSScreen` (`safeAreaInsets`, `auxiliaryTopLeftArea`,
`auxiliaryTopRightArea`) and counts only if both auxiliary areas exist and
leave a gap between them at the top of the screen. Its width changes
nothing: an island and a notch get the same pill. From its leading end
the pill holds the wave, ending in the aurora dot, then the elapsed time.

The pill never draws in the top band, so it cannot cover the menu bar,
the camera housing or anything the system shows around it. It drops down
from the band: it starts as a small capsule touching the foot of the
band, under the housing, and grows down and outward to its place, fading
in as it grows. What it holds, and the cancel bud, follow once it has
nearly dropped into place. It leaves the same way, back up, after what
it holds has faded.

The geometry is one pure function in `DesignCore`: the display (frame, top
band, housing span, scale) and the content's measured sizes go in; the
body's outline, the regions for the wave, the text and each control, and
the interactive regions come out, in whole pixels. The same content gives
the same body on every screen wide enough for it, placed by that screen's
band and middle. A body too wide for the screen is narrowed to fit it:
the wave gives way first, then text is truncated. While listening the
body holds still as the seconds tick, and widens only when the time gains
a digit. `SorelloSnapshots --demo` shows the real pill on the real screen.

States:

- **Listening.** A ribbon of fine dots fades from cool white to aurora.
  The newest sound appears beside the separate aurora dot, which swells
  with the voice now. A syllable takes 0.75 s to travel left. Its level
  shapes the height and width of a folding strip. The ends keep about
  half the strip's depth even as their motion tapers. Where the dots
  crowd together at a crest, each contributes less light so the shading
  remains visible. The ribbon follows two arcs. It bows out towards the
  capsule on the left and curves around the recording dot on the right.
  The left arc has 4 pt of the end padding to draw into during speech.
  Both tips move with the sound. Silence
  returns it to round 2.8 pt dots with at least 1.7 pt of clear space
  between them. The wave has 98 pt of room on a full-width screen. Levels come from
  `LevelMeter`, which follows the speaker's own range. In toggle mode,
  hands-free included, a small cancel button buds off the pill and the
  pill itself is Stop. Prompt style shows a small tag glyph before the
  time.
- **Waiting.** The row at rest in glacier white with a brighter spot
  sweeping it every 1.1 s. With the model still preparing, the words
  "Preparing model" follow the row.
- **Notice.** The pill grows downward into a rounded card: a symbol
  (ember for errors), one line of white text, and up to four capsule
  actions. They share one row while they fit; otherwise they take the
  fewest rows that hold them, so no title is cut short unless it alone is
  wider than the card. The dictionary suggestion is a notice owned by the
  app layer, with the actions and the lifetime
  `docs/dictionary/DESIGN.md` gives it: four actions when the dictation
  had an app, three when it had none.

Motion: the body grows and shrinks on a spring (response 0.26 s, damping
0.88). At each change what leaves fades first, in 0.06 s, then what
arrives. What leaves stays where it was drawn while it fades, whatever
size the next form is and however the panel grows to hold it. One Core
Animation layer draws the ribbon. The wait keeps a layer per dot. The
display link runs only while the pill is visible and animating, at most
60 frames a second. With
Reduce Motion nothing travels: states cross-fade in 0.15 s, the wave
stands still at each level, and the wait is a still row with its middle
dot lit. VoiceOver sees the pill's controls as "Stop dictation" and
"Cancel dictation" and announces a notice once; the moving level is never
exposed to it.

### The mark

The Sorello mark is the wave coming to rest: a short row of dots rising
into the aurora dot. The app icon draws it on a near-black field. The
menu-bar icon is the same row as a template image. Setup's welcome and
About show it at rest in the island's capsule: the row's ink is centred in
the capsule both ways, and the aurora dot's glow is drawn around that dot
without moving anything.

Sorello Nightly's icon is that icon with a few small orange stars on the
field, around the mark and clear of it and of the aurora dot's glow, so a
nightly is told from a release at a glance in the Dock, the app switcher
and Finder. The stars are always in the same places. Nothing else about a
nightly looks different: its menu-bar icon, setup and About show the mark
as every build does, and a development build of the Mac app has the plain
icon. `Resources/AppIcon-Nightly.icns` holds the nightly's icon, and a
nightly build carries it as its icon. At 32 pixels and under the stars
would be only specks of brown, so there the nightly's icon is the plain
one.

The iPhone app's icon is the same picture drawn to the edges, because iOS
cuts an icon's corners itself: the field fills the whole square, with no
transparent pixel, and the mark lies across its middle as it does on the
Mac's. It has neither the Mac icon's shadow, which would fall outside the
square, nor its rim of light, which follows corners this square does not
have. The App Store build has the plain one. A development build, which
can be on one iPhone beside it, has the stars, in the same places
relative to the mark. `iOS/Resources` holds both as 1024 pixel PNG files,
which `SorelloSnapshots` writes.

### Windows

- **Menu**: the menu-bar item opens an ordinary menu. The system draws
  it, in its own material, font and light or dark appearance. Sorello
  gives it no colours, no rows drawn by hand and no window of its own.
  From the top:
  - the state line with its dot, which is not a command, and under it the
    command that mends the state when there is one (Retry for a model
    that failed to load, the General screen for a permission or for a
    model to download);
  - under the heading Shortcuts, the three shortcuts, each with its keys
    at the trailing edge of its row, or "Not set" there. Choosing one
    opens the Shortcuts screen;
  - Copy Last Dictation, which is unavailable until there is a dictation
    to copy;
  - Transcribe File…, which is always available. It brings the main
    window forward at its Transcribe screen, opening it if it is closed,
    and shows the file picker unless a file is being transcribed there;
  - Meeting Transcript…, only while meeting transcripts are on (section
    15). It brings the main window forward at its Meeting screen, opening
    it if it is closed. While a meeting is being heard its trailing text
    is "Listening";
  - Dictionary, Run Log and Settings (⌘,);
  - Check for Updates…, or Update Available… when a check Sorello made
    on its own has found one (section 6, "Updates"). A build with no
    update feed has no such row;
  - Quit (⌘Q).

  The rows are one function of the values the windows show, made again
  each time the menu opens and kept current while it is open.

  The menu never shows what was dictated. No row carries a dictation's
  text, and the menu is told only whether there is one to copy. A
  transcribed file's text appears only on the Transcribe screen. So it is
  as wide as its own rows and their keys need, like any other menu.
- **Main window**: a sidebar (General, Shortcuts, Dictionary, Macros,
  Transcribe, Run Log, Labs, About, reached with ⌘1 to ⌘8) over the screen
  colour, content in cards. While meeting transcripts are on, Meeting
  follows Transcribe, and the nine sections are reached with ⌘1 to ⌘9 in
  their order; the arrow keys go through the same list. A screen's title
  has no line under it, and a row's title is not explained: switches,
  shortcuts and granted permissions show their title alone, and no
  footnote says how a control works. A line under a row's title says
  only what the title cannot: the model's state, where it runs and its
  download, a permission that is denied or missing, the microphone a
  dictation records from when it stands in for a Bluetooth default
  ("Recording from MacBook Pro Microphone", section 6, "Audio
  capture"), the Run Log's details, what a Labs experiment does, and on
  About the privacy promise and each notice's licence.
  An empty list still says what goes in it.
- **Labs**: the main window's section for experiments, features that work
  but are not ready for everyone and may change or be withdrawn. Each
  experiment is one switch, off until the user turns it on, with a line
  under its title saying what it does, since an experiment's name cannot.
  A footnote under the switches says that experiments may change or be
  removed. Turning one off puts back exactly what Sorello did without it.
  Each switch is a setting (section 7) stored under a name of its own that
  never changes, so it survives an update; an experiment that leaves Labs,
  to General or out of the app, takes its row with it. With no
  experiments, the section says there are none. Labs is the Mac app's;
  the iPhone app has none. The experiments, in order:
  - *Scientific units as symbols* (`spokenUnits`): section 1, "Rules, not
    a language model". Like every text rule it applies to dictations, a
    Run Log retry, a transcribed file and the `sorello` command.
  - *Sounds-like spellings* (`soundsLike`): docs/dictionary/DESIGN.md,
    §3.7. On, the Dictionary screen lets each word list what it sounds
    like, and the engine boosts those spellings and writes the word in
    their place, in dictations, a Run Log retry, a transcribed file, a
    screen note's words and the `sorello` command, which reads the switch
    from the app's preferences. Off, the screen shows no spellings and no
    way to enter them, and every transcript is what it would be with no
    spellings at all. Spellings already saved stay in `dictionary.json`,
    kept by every edit but deleting their word, for when the experiment is
    on again.
  - *Email addresses and phone numbers* (`spokenContacts`): section 1,
    "Rules, not a language model". Like the units rule it applies to
    dictations, a Run Log retry, a transcribed file, a meeting's lines and
    the `sorello` command.
  - *Only my voice* (`onlyMyVoice`, with sub-setting
    `separateOverlappingVoices`, default on): Mac-only speaker isolation
    wrapping only live dictation's `SessionPorts.speech` (never file
    transcription, screen notes, Run Log retries, or crash recovery), and
    a meeting's Me turns, which learn and offer nothing (section 15).
    Models download from `voice-isolation.lock.json` only on explicit user
    action and verify per-file SHA-256 and regular-file bounds under the
    store lock before loading (same same-user TOCTOU threat model as the
    speech model); runtime load order is dev-only
    `SORELLO_VOICE_ISOLATION_DIR` override (ignored in nightly/release
    builds), verified pinned store, manual `VoiceIsolationModels/`, then
    app bundle resources. Enrollment records up to 10 s (Finish Early
    from 4 s), yields to any live dictation, screen note, Escape, system
    interruption, or main-window close, and discards audio immediately.
    A suppressed dictation with at least 0.8 s of speech is kept in RAM
    only (never on disk) for at most 90 s and replaces the session's
    "Nothing heard" with an offer on the pill (`Transcribe Anyway`,
    `That Was Me (72 h)`, `Dismiss`), ranked between dictionary
    suggestions and screen-note notices. Clearing the Run Log, starting a
    new dictation, turning the experiment off, or quitting drops held
    audio immediately. Recovered insertion runs directly through the
    unwrapped engine and inserter outside `reduce` (an intentional
    exception to the single-state-machine rule so live dictation state
    stays untouched). Profile adaptation learns from a correlated
    dictation only when that dictation is pasted, never when discarded.
  - *Meeting transcripts* (`meetingTranscripts`): section 15. Under its
    title, "Writes down a call live, as you and the other side. Nothing
    leaves this Mac, and no audio is kept." It is listed after the others.
    While on, it offers Recover interrupted meetings (`meetingRecovery`).
    Turning off Meeting transcripts turns off recovery too.
- **Setup** has four steps. Welcome offers a two-second example with the
  listening pill over a still wave, using invented levels and text. It never
  records, pastes, downloads or asks for access. If needed, Welcome shows
  the pinned size and offers Install Speech Model. That starts the download
  and opens Access. Progress remains visible through the later steps.
  Access offers the microphone and Accessibility separately. Not Now
  explains the effect of just the missing choices and asks before skipping.
  On later launches a missing downloadable model opens Welcome first,
  otherwise a denied microphone or missing Accessibility opens Access.
  Shortcut shows the current keys on a Mac keyboard. Fn and Right Option
  are presets. Custom previews clicked keys, or captures a shortcut only
  after Record Keys. A click, interruption or Escape stops capture without
  losing the draft. Use Shortcut saves it with the same validation as
  Settings. Cancel leaves the binding alone. Only the window that started a capture can cancel it.
  Setup releases the keyboard when its window loses focus. The onscreen
  keys still work if the monitor is unavailable. Try it requires a running
  monitor and names both sides of a modifier-only combination.
  Try it offers fixes for missing prerequisites and the same Keep Run Log
  switch as General. It focuses its own field for the ordinary paste. Only
  a fresh dictation pasted into that field shows Ready. The field reports
  edits synchronously and the app checks the current event’s tag. Typing, an ordinary
  paste, Paste Again and a posted key that never arrives cannot do that.
  Ready shows only the inserted words and where to change the shortcut in the menu bar.
  Try Again clears the field. Return never dismisses this step.
- **Transcribe**: the main window's screen that turns an audio or video
  file into text (section 5, "Transcribing a file"). There is no window
  of its own. It has these states, each drawn by `SorelloUI` from a
  value:
  - *empty*: a drop area that says "Drop an audio or video file", and
    Choose File…;
  - *preparing*: the file's name, an indeterminate bar, "Preparing speech
    model", and Cancel;
  - *transcribing*: the file's name, a bar, how much has been read
    against the file's length ("4:10 of 58:02"), and Cancel;
  - *done*: the file's name, the text in a scrolling field that can be
    selected but not edited, and Copy, Save… and Choose File…. With no
    words heard, "No speech heard" takes the text's place, with Choose
    File… alone;
  - *failed*: the file's name and one line for the reason. "Sorello can't
    read this file" for a format it does not read, with the formats it
    does under it; "This file can't be opened"; "Speech model not
    downloaded", with Download…, which opens the General screen; "No
    speech model for this Mac yet"; "Speech model unavailable", with
    Retry; "Couldn't transcribe this file", with Try Again. Each also has
    Choose File….

  Choose File… shows the system's file picker as a sheet on the main
  window, offering audio and video files. A file dropped on the screen,
  a file chosen, and a file opened with Sorello from the Finder are taken
  the same way, one at a time: while one is preparing or being
  transcribed, the screen takes no other, and its drop area does not
  light up. The screen takes files however the main window was opened:
  from the menu's row, Settings…, the Dock or a file opened with Sorello.
  Cancel goes back to *empty*. Going to another section leaves the screen
  as it is: a transcription goes on, and the text is there on coming
  back. Closing the main window cancels what the screen is doing and
  forgets the text. Download… goes to the General screen in the same
  window. Copy puts the text on the clipboard; Save… writes it as a plain
  text file, named after the file, where the user chooses. A dictation
  made meanwhile is unaffected, and the screen is never pasted into by
  Sorello.
  The app declares that it can view audio and video files, at the rank
  that offers it in the Finder's Open With and lets a file be dropped on
  its Dock icon, but never makes it the default app for any file. A file
  opened that way opens the main window at Transcribe with that file.
- **Meeting**: the main window's screen for a meeting transcript (section
  15), there only while meeting transcripts are on. Its title is
  "Meeting" and its glyph `bubble.left.and.bubble.right`. It has these
  stages, each drawn by `SorelloUI` from a value:
  - *empty*: a centred message, as Transcribe's drop area is: the glyph,
    "Transcribe a meeting", the sentence "Sorello writes down what you say
    and what your Mac plays, as two speakers. Nothing leaves this Mac, and
    no audio is kept.", Start, and under it the quiet line "Wear
    headphones, so the other side is not heard twice.";
  - *starting*: the same, with a small progress indicator, and Start
    become Cancel, in its place. On Resume, while there are lines, the
    transcript stays: the status line says "Starting" with that
    indicator, Resume becomes Cancel in its place, and Copy, Save… and
    Clear… stay where they were, unavailable, so nothing moves when
    listening begins or the start is blocked. Cancel stops the start, as
    Stop does, and the screen is as it was before Start or Resume;
  - *listening*: a status line, the aurora dot and "Listening", with each
    speaker's name and a small dot that is lit while that speaker has a
    line without text; the transcript; and Stop;
  - *stopped*: "Stopped"; the transcript; Resume, Copy, Save… and Clear….
    The status reads "Finishing…" while waiting for capture to end and
    every line to have text. Copy and Save… wait for both.

  A problem (section 15, "Notices") shows as one line with the ember
  symbol, above Start in *empty* and under "Stopped" in *stopped*, with a
  button where one mends it: Open Settings for a permission, which opens
  that pane of System Settings; Download… for a model not downloaded,
  which goes to the General screen; Retry for a model that failed to
  load. The transcript is a field like Transcribe's: each line is its
  time in monospaced digits in secondary ink, its speaker's name, and its
  text, which can be selected but not edited; a line without text shows a
  quiet ellipsis. It scrolls inside its field and follows the newest line
  while listening. Clear… asks first, as the Run Log's Clear All… does.
  VoiceOver reads each line as its speaker, its time and its text. Going
  to another section, or closing the main window, leaves a meeting as it
  is: it is still heard, and the transcript is there on coming back.
- **The model's state** is said the same way wherever it shows. Ready,
  preparing and failed to load are as they were. When the model is not on
  the Mac, the menu's state line says "Speech model not downloaded" and
  its command opens the General screen, where the model's row says how
  large the download is and has a Download button. While it downloads,
  the row shows how much has arrived, as a bar and in words, with a
  Cancel button, and the menu says "Downloading speech model". When it
  fails, the row says why and offers Try Again. When no build fits this
  Mac, each says there is no speech model for this Mac yet and offers
  nothing. A dictation begun without the model ends in a notice that says
  the model has not been downloaded.

The main window and setup have the sizes their chrome gives them
(`WindowChrome`), and what a window shows never changes them: a long
transcript scrolls. Each opens at its default size. The main window can
be resized, down to its minimum and no further. Setup cannot be resized: it is one size at every step and
in every state, so its buttons are always where they were. A notice's
window opens at one size and can be made no smaller than its own minimum.

Sorello lives in the menu bar. With none of its windows open it has no
Dock icon and is not in the app switcher. While setup, the main window
or a notice's window is open, it is an ordinary app: its icon is in the Dock,
it is in the app switcher, and its menus (its own, Edit and Window) are in
the menu bar while it is in front. So a window of Sorello's comes back the
way any app's does: from the Dock, with Command-Tab, and after the system
has shown a prompt of its own. A minimised window is still open. When the
last window closes, Sorello leaves the Dock and, if it was in front, asks
for the app that was in front before it to come forward, if that app is
still running. That is a request, which the system may refuse: Sorello
then stays in front, without a window, until the user goes elsewhere. It
never hides itself to give up the front. Clicking the Dock icon, or
opening Sorello again, brings forward the windows that are open, and opens
the main window only when none is. The pill, the Accessibility card and
the system's own panels are not windows in this sense: they never put
Sorello in the Dock, and a dictation never brings Sorello forward. Hiding
Sorello, from its menu or from another app's Hide Others, hides its
windows. The pill and the Accessibility card are kept out of that: one
that is showing stays where it is. When a window asks for the microphone,
that window is in front again once the system's prompt has been answered.

Every screen has VoiceOver labels on its controls, because most controls
are icons. User-facing strings go through `String(localized:)`, so a string
catalog can be added without touching a call site. The app's name and
version are read from the bundle, never written in code.

## 9. Privacy and security invariants

A reviewer checks every change against these.

1. Two connections: the models and updates. Sorello opens a network
   connection to download its speech model (section 5, "Getting the
   model"), or the optional Mac Labs voice-isolation models from
   `Models/voice-isolation.lock.json`, only when the user asks for each
   one, and to check its update feed and download an update (section 6,
   "Updates"). Neither sends anything about the user, the Mac or what was
   dictated: the server learns the address the request came from, which
   build of the model was asked for and, for an update, the app's name
   and version. Nothing downloaded is used before it is verified: each
   model bundle against its pin's SHA-256 and every file in its manifest,
   an update against the signing key in the app. `URLSession` is named in
   one source file, `Sources/SpeechEngine/ModelDownloader.swift`, which
   is compiled for the Mac only: the iPhone app opens no connection and
   holds no networking code (section 13). An update's connections are
   Sparkle's, which one source file imports,
   `Sources/SorelloApp/Adapters/SparkleUpdater.swift`. No other source
   opens a connection, and no source names a host: model addresses are in
   `Models/model.lock.json` and `Models/voice-isolation.lock.json`, and
   the feeds' are in `Config/identity.conf`. The `sorello` command opens
   none: it never downloads any model, and links no updater.
2. No content in logs. Diagnostics go through one type, `Diagnostics`,
   whose events are a compile-time name and numbers. `print`, `NSLog`,
   `os_log` and `Logger` are not used elsewhere in `Sources`, except in
   the command-line tools: `SorelloSnapshots`, `sorello-transcribe`, and
   `SorelloCommand`, which writes a file's text to the person who ran
   the command and keeps no log. The app itself writes to standard output
   only in its two verification modes, `--self-test` and `--snapshots`,
   which report on synthetic recordings to the person who ran them.
3. In storage Sorello manages, audio and transcripts exist only in the Run
   Log and in screen notes (section 14), which the user turns on and makes
   one at a time, and in the optional text-only meeting draft (section 15).
   A file transcribed on the Transcribe screen or by the
   command is read where it is, and its text is held in memory only
   (section 5, "Transcribing a file"). A meeting's transcript is held in
   memory until Clear, quitting or turning the experiment off. Only Save…
   and explicitly enabled meeting recovery write its text to disk. A meeting's
   audio is never kept: never on disk, and in memory only the turns being
   heard and transcribed (section 15). Clearing the Run Log deletes its own and makes the app forget the last
   dictation and any audio kept for a correction suggestion. Labs'
   "Only my voice" stores only speaker embeddings (never raw audio) in
   `Application Support/<bundle id>/voice-profile.json` (`0600`, excluded
   from backup); Forget My Voice deletes it. What a
   destination app, a backup or a clipboard manager keeps is outside
   Sorello's control.
4. Accessibility is used to post the paste, read the 16 units around the
   cursor, and watch the pasted span for a correction for the bounded time
   the dictionary design allows. Secure fields are never read. What is
   read is held in memory for that long and then released; only a
   suggestion the user accepts becomes a dictionary entry.
5. The clipboard snapshot lives in memory for about a second.
6. Fixtures and tests contain only synthetic audio (`say`) and invented
   text.
7. The screen is recorded only while a screen note records, which only
   the user starts, and only when screen notes are on. Sorello never asks
   for Screen Recording but when the user turns screen notes on, or
   presses Start on a meeting while meeting transcripts are on. A note
   is kept on the Mac; Sorello sends it nowhere. The window list, other
   apps' titles and the clipboard's contents are never kept or used for it:
   ScreenCaptureKit's list of what is on screen is read only to find the
   display and leave Sorello's own windows out of the recording. A
   meeting's stream carries sound only for Sorello: no frame of the
   screen is read, kept or written, and the list of what is on screen is
   read only to find a display, which ScreenCaptureKit needs even for
   sound (section 15).

`scripts/check-rules.sh` is a lint for the first two and for module
purity. It catches the obvious mistakes; it does not prove the invariants.
Review does.

## 10. Build, identity and model

- `swift build` and `swift test` build and test every module.
  `make check` runs both plus `scripts/check-rules.sh`; it needs no model,
  and no network once SwiftPM has fetched Sparkle.
- `make app` assembles `build/<name>.app` with `scripts/build-app.sh`:
  the release executable, the `sorello` command (below), `Info.plist`, fonts, icon, notices, the model's
  notices, the pin and Sparkle's framework in `Contents/Frameworks`, then
  signs it, and everything in Sparkle's framework that runs, with the
  hardened runtime, and the app with the audio-input entitlement. `CODESIGN_IDENTITY` defaults to ad hoc. A
  signature made with a certificate carries Apple's timestamp. The
  framework goes in without its XPC services, which only a sandboxed app
  uses, and without its headers. Its installer, its helper app, the
  framework and then the app are each signed with the same identity, the
  hardened runtime and the timestamp, and none but the app with an
  entitlement. The hardened runtime loads only libraries signed by the
  app's own team, which an ad hoc signature does not have, so an ad hoc
  build, and only an ad hoc build, also carries
  `com.apple.security.cs.disable-library-validation`. A channel with a
  feed gets the feed, the key, a daily check that never asks whether it
  may, checking before opening, no installing by itself and no release
  notes in its `Info.plist`; the feed must be HTTPS and the key 32 bytes.
- Identity is one file, `Config/identity.conf`. There are three channels.
  Development builds are "Sorello Dev", `com.audeolabs.sorello.dev`;
  `CHANNEL=nightly` builds are "Sorello Nightly",
  `com.audeolabs.sorello.nightly`; `CHANNEL=release` builds are "Sorello",
  `com.audeolabs.sorello`. Each channel's app has its own data, model and
  permissions, so the three can be installed on one Mac; two that are
  running both answer the shortcuts. Minimum system: macOS 26, on Apple
  silicon or Intel. The same file gives the nightly's and the release's
  update feed, `NIGHTLY_FEED` and `RELEASE_FEED`, and the public key
  their updates are signed against, `UPDATE_PUBLIC_KEY` (section 6,
  "Updates"). The private half of that key is never in the repository.
- The version is `VERSION` in that file. The build number is `BUILD`
  there unless `BUILD_NUMBER` gives another, one to three whole numbers
  separated by dots. The workflows below give the number of commits in
  the history of the commit they build, so of two builds of `main` the
  later has the higher number. About shows both.
- A development build is made for the Mac that builds it. A nightly or
  release build is universal (arm64 and x86_64). `ARCHS` chooses
  otherwise, for example `ARCHS="arm64 x86_64"` for a universal
  development build. Each architecture is built on its own and joined
  with `lipo`; the build fails unless the signed executable holds exactly
  the architectures asked for.
- Model weights are not in Git, and in no channel does a build need them:
  the app downloads the build the pin lists for the Mac it runs on
  (section 5). `SORELLO_MODEL_DIR` is for a build that should carry the
  model and never download it. It points at a local copy; the build
  checks that copy's manifest against the pin's builds and every file
  against the manifest before copying it in, and fails otherwise. The
  optional Mac Labs voice-isolation models have a separate pin
  (`Models/voice-isolation.lock.json`), separate notices
  (`Resources/VoiceIsolationNotices`), and a separate store
  (`Application Support/<bundle id>/VoiceIsolationModels`): they are
  never in the standard app bundle, the standard speech model download,
  or the iPhone app, and download only when the user asks in Labs.
- A bundled app loads its fonts, icon, pin and notices only from its own
  bundle, and its model only from the store. The repository's `Resources`
  directory and the `SORELLO_RESOURCES` override are used only by tests
  and the tools run from a build tree.
- The app is not sandboxed: the event tap and Accessibility calls do not
  work in the sandbox.

### The command

`sorello transcribe <file>` writes a file's text to standard output, with
the model the app has downloaded, whether the app is running or not.

- **Where it is.** Every app carries it at `Contents/Helpers/sorello`
  (not in `Contents/MacOS`, where `sorello` and `Sorello` would be one
  name on a disk that ignores case). `scripts/build-app.sh` builds the
  `sorello-command` product for the app's architectures, joins them, and
  signs it before the app with the app's identity, the hardened runtime
  and the timestamp, with the identifier `<bundle id>.command` and no
  entitlement. The build fails unless it holds exactly the architectures
  asked for. Notarizing the app notarizes it with everything inside it,
  and the app's signature seals it, so it is updated with the app.
- **On the PATH.** The user links it: `ln -s
  /Applications/Sorello.app/Contents/Helpers/sorello
  /usr/local/bin/sorello`, and for the nightly a link of another name,
  such as `sorello-nightly`. Neither the app nor the command makes a
  link. The link survives updates, which replace the app where it is.
- **Its app.** The command resolves the path it was started by, following
  symbolic links, and its app is the bundle that holds it at
  `Contents/Helpers/sorello`. From that bundle's `Info.plist` and
  resources it takes the bundle identifier, name and version, the pin,
  and the model the app carries, if any. So a nightly's command uses the
  nightly's model and data, and a release's the release's. A copy
  outside an app, a hard link, or the build tree's
  `.build/…/sorello-command`, finds no app and says so.
- **Its model.** The app's: the build its pin gives this Mac, in that
  app's store or carried by it, with the same checks the app's engine
  makes. It only reads the store: it never makes, installs, collects or
  removes anything there, not even a copy that will not load (the app
  deals with that when it next opens), and it waits while the app holds
  the store's lock, so the two can run at once. It holds the lock only
  while it looks, since the model can take minutes to prepare: if the app
  removes the model meanwhile, as after an update that changes it, the
  command may fail as for a model that will not load. The updated app's
  command then finds the new model. A carried model is loaded where it
  is. It never downloads. When the model is not there it says
  to open the app and download it there; when no build fits this Mac, it
  says so. Preparing the model can take minutes the first time on a Mac;
  if it has not finished within two seconds the command says, once, on
  standard error, that it is preparing the speech model.
- **Its rules.** The app's text rules and dictionary words that apply
  everywhere, read from that app's preferences, `macros.json` and
  `dictionary.json` (section 7), with the words' spellings only while the
  app's Sounds-like spellings experiment is on. They are only read: the
  command never writes, moves or repairs them. One that cannot be read
  counts as empty, and the command says so on standard error and goes on. `--no-dictionary`
  transcribes without the dictionary, and `--no-rules` gives the
  transcript without the text rules.
- **Arguments.** `sorello transcribe [--no-dictionary] [--no-rules]
  <file>`, exactly one file; `--` ends the options. `sorello --version`
  prints the app's name, version and build, such as `Sorello Nightly
  0.0.1 (269)`. `sorello --help` (or `-h`), `sorello help` and `sorello
  transcribe --help` (or `-h`) print how to use it to standard output;
  anything else, no arguments included, prints it to standard error and
  exits 64.
- **Output.** Standard output carries the text and nothing else,
  followed by one newline; when no words were heard it carries nothing.
  Everything else goes to standard error: each message is one line
  starting `sorello: `, and after wrong arguments how to use it follows.
  A successful run writes nothing there unless the model was slow to
  prepare or a rules file could not be read. A failure writes no text.
- **Exit status.** As `sysexits.h` names them:

  | Status | When |
  |---|---|
  | 0 | Transcribed, words heard or not |
  | 64 | The arguments are wrong |
  | 65 | Sorello cannot read the file |
  | 66 | The file cannot be opened |
  | 69 | No app around the command, the model is not downloaded, or no model fits this Mac |
  | 70 | The model could not be loaded, or the transcription failed |

  Interrupted, it dies of the signal, as any command does.

### Signed builds

- `scripts/notarize-app.sh <app> <dmg>` has Apple notarize an app, staples
  the ticket to it, and writes the disk image that is handed out: the app
  beside a way into Applications, signed with the same Developer ID,
  notarized and stapled as well. Before it uploads anything it refuses an
  app that is not signed with a Developer ID, the hardened runtime and
  Apple's timestamp. It writes no image unless Apple accepts the app and
  the image, both tickets are stapled, and Gatekeeper judges both
  notarized. Notarizing uploads the app to Apple. The credentials are an
  App Store Connect API key, given in the environment.
- `scripts/write-appcast.sh <app> <dmg> <url> <appcast>` writes the update
  feed for one build (section 6, "Updates"): an appcast that lists that
  build alone, at the address it will be downloaded from, with the
  image's signature made with the update key. It writes no feed unless
  the key it is given is the private half of the public key in the app,
  so a feed is never published that installed apps would refuse.
- GitHub Actions runs the workflows in `.github/workflows` on GitHub's
  runners, on macOS with Xcode 27 for everything that builds. They use
  only GitHub's own actions, each pinned to a commit. They check both
  apps, and build and publish the Mac app only: nothing in them builds
  for a device, signs or uploads the iPhone app (section 13).
- **Check** runs `make check` on every pull request and on every push to
  `main`, and beside it, as a job of its own, `make -C iOS check`. Both
  run for every change, since a change to the package can break the
  iPhone app. A push to `main` is checked to the end, whatever is pushed
  after it, and passes only when both jobs pass; so a commit that breaks
  the iPhone app's checks is not packaged.
- **Release note** checks the description when a pull request opens,
  reopens, changes its description or gets a push. It runs separately
  on Linux so editing a note costs no Mac build. Under `## Release note`,
  write `None` alone for no visible change, or one line per change, e.g.
  `Mac, iOS · Fixed: The first word keeps its capital.` Separate apps
  with commas and use `·` or `|` before New, Labs, Improved or Fixed.
  Fenced examples and HTML comments do not count.
  - A missing or malformed note fails, as does naming an app outside the
    changed paths (including both sides of a rename). Omitting an app
    those files reach only warns, including when the note says `None`.
    `iOS/`, `Windows/` and `Linux/` each reach their own app. The shared
    modules in section 13, DictationCore, Package.swift, Package.resolved,
    Models/model.lock.json, model notices and fonts reach Mac and iOS.
    Other files under Sources, Config, Resources and Models, the Mac build script and
    ThirdPartyNotices.md reach Mac. Other Markdown, Tests directories,
    CI and other top-level scripts reach none.
  - A pull request made entirely of Git reverts of whole merged pull
    requests needs no note. Each revert must reproduce the tree Git
    makes by undoing the named commit against its first parent. For a
    rebase the reverts must cover all the commits that landed together.
    A partial revert or a manual conflict resolution needs its own note.
- **Package** is what Nightly and Release share. It builds only a commit
  that is on `main` and whose push to `main` passed the check. It builds
  the channel's app signed with the Developer ID, notarizes it into its
  disk image, writes the image's update feed, and proves the app out of
  the image: `--snapshots`, then `--self-test --download` with a
  recording made by `say`, whose words must come back. Then the command
  in that app: `--version` must name the app, and `transcribe` of the
  same recording must say the model is not downloaded and exit 69, since
  the runner's own store for that app is empty. A build that fails any
  of this is not handed on.
- **Nightly** runs every night, and when it is started by hand. It builds
  the newest commit of `main` whose push passed the check, looking back
  over the last hundred commits, and fails if none did. A head whose
  check failed or has not finished leaves the nightly on the commit
  before it, so a check that never got a runner does not cost a night's
  build. If that commit is the one the last nightly was built from, it
  does nothing. Otherwise it packages "Sorello Nightly" from that commit
  and publishes it in the
  prerelease `nightly`, in place of the last one: `Sorello-Nightly.dmg`,
  the same image under a name of its own, which holds its build number
  and the start of its SHA-256, such as
  `Sorello-Nightly-240-3f8a088e0b19.dmg`, and `appcast.xml`, the feed
  installed nightlies follow. The feed gives the image's own address. An
  image published under its own name is never replaced by other bytes,
  and the images of the last thirty builds stay, so an app that was
  offered one night's build is still given that build after later ones
  are published. An app that has held an offer for longer than that is
  told the download failed, and its next check offers the newest. The `nightly` tag is moved to the commit the nightly was
  built from before anything is published, so a nightly is never
  published on a tag that is on another commit. A read-only job lists
  each pull request between the previous published build and this one
  once, including squashes and rebases. It applies the same checks to
  current descriptions, groups Mac notes by kind, prints their text
  literally and names missing or invalid notes by pull request number.
  If the rendered notes are too large to publish, list the affected
  pull requests by number instead.
  A change undone in the same interval disappears. Undoing an earlier
  change lists it under Reverted. Undoing a revert restores the note.
  No previous build marker means the range is unknown. A failed lookup
  stops publication so the next run can retry the same range.
  The notes end with the build commit and checksum and are written last.
  If publishing fails part way, the next run builds and publishes again.
- **Release** is started by hand, from `main`. It packages "Sorello" and
  leaves `Sorello.dmg` and `appcast.xml` in a draft release named for the
  version, such as `v0.0.1`. Publishing the draft, which creates the tag,
  is the owner's. Installed releases follow the feed of the latest
  published release, so publishing is also what offers the update.
  It fails, before anything is built, if that version already has a
  release, a draft or a tag.
- The Developer ID, the notarization key and the update key are
  repository secrets: `DEVELOPER_ID_P12` (the certificate and its key, a
  .p12 file in base64), `DEVELOPER_ID_P12_PASSWORD`, `NOTARY_KEY_P8` (the
  API key, a .p8 file in base64), `NOTARY_KEY_ID`, `NOTARY_ISSUER_ID` and
  `UPDATE_SIGNING_KEY` (the private half of the update key, its 32-byte
  seed in base64). Only the
  job that builds reads them, the certificate from a keychain that exists
  for that job, and that job cannot write to the repository. The job that
  publishes has none of them. Without them nothing is published: there is
  no unsigned nightly.

## 11. Testing and verification

- Tests use Swift Testing and are written against this contract before the
  code. They assert observable behaviour through public interfaces.
- The reducer is tested event by event, and through `SessionRuntime` with
  fake ports and a manual clock.
- `TextRules`, `DictionaryKit` and the chunker run the shared JSON vectors
  in `Tests/Vectors`.
- Engine tests that need the model run only when `SORELLO_MODEL_DIR` is
  set. `sorello-transcribe` checks a synthetic recording end to end.
  It stays the developer's tool, as it was before the `sorello` command:
  it takes a model bundle with `--model` or downloads one with
  `--download`, `--source` and `--pin`, and has `--word`, `--sounds-like`,
  `--realtime` and `--cpu`: `--word` and `--sounds-like` give it
  dictionary words and their spellings, so boosting can be checked with
  the real model. Neither `make check` nor a workflow runs it, and no app
  carries it. It reads files as `FileTranscriber` does.
- With the same pinned model and synthetic voice on both revisions, run
  `SORELLO_STRENGTH_BENCHMARK=1 swift test -c release --no-parallel --filter strengthBenchmark`
  with `SORELLO_MODEL_DIR` set. Copy the benchmark test alone to an older
  baseline if needed. It reports the median of five warm runs and the
  process high-water RSS in bytes. Correction times exclude encoding.
  Find Strength includes recording preparation and encoding. An
  incomplete verification fails the run.
- A file's transcription is tested with a fake model: the text is the
  one the same audio gives as a recording, read pieces never pile up
  ahead of the chunker however long the file, a dictation's stream is
  served between a long file's chunks, progress rises to the file's
  length, and cancelling stops it. Files of each kind in "Transcribing a
  file" are made from invented signals, a video with a soundtrack among
  them, and read back; WebM, Matroska, a video without sound and a text
  file are refused. The tests make the kinds the Mac can write; MP3, Ogg,
  WebM and Matroska, which it cannot, are small files of a tone made with
  ffmpeg and kept with the tests.
- `SorelloCommand` is tested through one function that takes the
  arguments, the path it was started by, the user's Application Support
  directory and preferences, and a transcriber, and returns the exit
  status with what it wrote to standard output and standard error. The
  tests build app bundles of their own in a temporary directory, with
  links to them, and fake the transcriber; every row of the exit status
  table, the output rules, the rules and dictionary flags, and that it
  writes nothing in the app's data are each a test.
- The download is tested against a transport of the tests' own, which
  serves, stalls, cuts off, redirects and sends the wrong bytes. No test
  opens a connection. Against the real server it is proved by two tools.
  `sorello-transcribe --download` fetches this Mac's build into a store
  it is given, as the app would, and transcribes with it; its `--source`
  puts another address in place of the pin's, so a failure can be staged
  against a server on the same Mac. Only that tool can be pointed
  elsewhere: the app has no such setting. `Sorello --self-test
  --download` makes the packaged app download into a temporary store
  with its own pin and then dictate, so it is proved end to end without
  touching the app's own store.
- `SorelloSnapshots` renders each pill state under a camera island, under
  a notch and on a screen with neither, and each screen of the app, to
  PNG. A change to anything visible is reviewed in those images. The
  menu is the system's to draw, so each of its states is written beside
  them as text, row by row, and reviewed there.
- `Sorello --self-test <file.wav>` runs the assembled app's own session
  with a file in place of the microphone and a recorder in place of the
  paste, and prints what would have been inserted. It needs no permission,
  so it proves the packaged app end to end from a clean location.
- `Sorello --snapshots <dir>` renders the menu-bar item, every window and
  every setup step as the app wires them to its stores, and writes the
  menu's rows as text. It also builds setup and the main window as the
  app shows them, without putting them on screen, takes them through
  every step and section, and fails, naming the window, if one does not
  keep its chrome's size and minimum. It writes the rows of the app's own
  menus as text too, since they show only while a window is open.
  `Sorello --no-setup` opens the app without its setup window, so a
  packaged build can be launched and quit without touching a permission.
- `SorelloSnapshots` renders the main window's Transcribe screen in
  every state, long transcripts and long file names included, at the
  window's default and minimum sizes, and `Sorello --snapshots` renders
  it as the app wires it and checks that the main window keeps its size
  in each state. `Sorello --self-test --transcribe <file>` runs that
  screen's own model and binding, off screen, with the app's engine: it
  prints each state the screen passes through and then the text it
  shows, so the screen's way in is checked against the command's text
  for the same file. It needs the model in the app's store, or carried.
- The updater is tested through `Updating` with a fake: the menu's row,
  the switch in General, and what each does. No test starts Sparkle or
  opens a connection, and neither `--snapshots` nor any other
  `--self-test` does. The packaged app's own updater is proved by
  `Sorello --self-test --update <feed>`, which is the one way to point
  the app at another feed, and only for that run. It starts the app's
  updater against the feed it is given, with the key in the app, and
  prints what it found. When the feed lists a newer build it downloads
  it, verifies it as any update is verified, and installs it over the
  app the command was run from as the command ends, without opening it.
  It shows no window. It exits 0 when it installs or the feed offers
  nothing newer, and 1, with the reason, otherwise. It is run on a copy
  of the app, against a feed on the same Mac that lists a build signed
  for the test.
- The Intel half of a universal build is compiled and linked on every
  release build, but it cannot run on the Apple silicon Macs Sorello is
  built on. What it does differently, the fallback, is proved there with
  `--cpu`. That the app runs on an Intel Mac is checked by hand on one.
- Screen notes: `ScreenNotes` is tested against this document with
  invented marks and words; `ScreenNoteStore` in a temporary directory;
  `transcribeWords(file:)` with the fake model, as a file is; and the
  coordinator through fakes of the recorder, the renderer, the engine,
  the clipboard and the pill. `Sorello --self-test --screen-note <dir>`
  records the display for three seconds while it draws a stroke and a pin
  of its own, makes the note in `<dir>` with the app's engine and
  renderer, and prints its summary; it needs Screen Recording, so it is
  run by hand. With `--movie <file>` it makes the note from that movie in
  place of a recording, which needs no permission. That a note's keyframes show what was on screen, with the
  marks in place, is checked by looking at them.
- Meeting transcripts: `MeetingTranscription` is tested against section
  15: the reducer event by event; `TurnDetector` with synthetic signals,
  tones and seeded noise, every rule of "Turns" among them and the same
  events however the audio is split; `MeetingText`; and `MeetingRuntime`
  through fakes of the capture, the speech and the readiness, with a
  manual clock. The capture adapter's conversion is tested with sound
  buffers made in the test; no test starts ScreenCaptureKit. The screen
  is tested through its values: each problem's words and remedy, the
  buttons of each stage, the sections and their keys with and without
  the experiment, and the menu's rows. `SorelloSnapshots` renders every
  stage, a problem with a remedy and one without, a line waiting for its
  text, a long transcript, the section at the window's minimum size,
  Labs with the switch, and the menu with the row in both states; `Sorello
  --snapshots` renders the section as the app wires it and checks that
  the main window keeps its size in every stage. `Sorello --self-test
  --meeting [--model <dir>] [--cpu] <me.wav> <them.wav>` runs the real
  runtime, engine and turn detector with the two files played at the
  pace they were spoken in place of the stream, pressing Start on the
  screen's own model once the engine has prepared, prints each line as it
  is written and the transcript at the end, and exits 0 when each speaker
  has at least one line. It needs no permission. The real capture needs
  both permissions, so it is checked by hand: Start with each permission
  not yet asked, denied and granted; a call in a browser with headphones,
  and with loudspeakers with "Only my voice" on and off; a dictation made
  during a meeting; lock and sleep during one; the main window closed
  during one; both sides on one clock, so lines are in the order they
  were said; nothing playing for a long stretch; the microphone changing
  during one, as a headset connecting; sharing stopped from the system's
  own menu-bar control; the display the stream uses going away during
  one, by undocking or by closing the lid with an external display;
  Copy, Save… and Clear…, and Copy and Save… on a meeting started while
  the model was still preparing; scrolling back through the transcript
  while listening, where what is being read is not pulled along by new
  lines; a dictation made while a long turn is being transcribed; the
  experiment turned off during one; and quitting during one.
- What tests cannot show is checked by hand on a Mac, on the installed
  build: grant, deny and revoke each permission; rebuild and relaunch;
  hold, double tap, toggle, cancel and Paste Again into a native text
  field, a browser field and a terminal; a second dictation begun while
  the first is still being transcribed; a clipboard manager running; the
  built-in microphone and a Bluetooth headset; secure input (a password
  field) during a hold;
  lock and sleep during a recording; the pill on the built-in display, an
  external display and a full-screen Space, and while the system is
  showing something in the camera island; and no network activity during
  any of it once the model is on the Mac, but for a check for updates. The download itself on a real
  connection: start it, go on through setup while it runs, quit in the
  middle and continue, cancel, and try it with the network off. The Dock
  icon: there while setup or the main window is open and gone when the
  last closes; the last window closed while Sorello is in front and the
  app that was in front before it is still running, and whether that app
  comes forward; another app brought forward and Sorello's window brought
  back from the Dock and with Command-Tab; the microphone's prompt
  answered from setup, with setup in front afterwards; Sorello hidden
  during a dictation, and a dictation begun while it is hidden, the pill
  showing in both. Updates, on a build that has a feed: Check for
  Updates… from the menu, Sparkle's window and Install, the app that
  opens afterwards with its settings, model and permissions; and, once a
  check Sorello made on its own has found a version, the menu's row and
  that no window arrived by itself. Transcribe: the menu row, the
  sidebar's row, the picker, dropping a file on the screen, on the Dock
  icon and with Open With, Copy and Save…, Cancel, going to another
  section and back, and closing the main window part way through a long
  file, and a dictation while it runs. The command from a link on
  the PATH, in a release installed from its disk image, before and after
  the app has been opened once.

## 12. Provenance

Sorello was written new. The session, shortcuts, capture, insertion, pill,
windows, storage and build were written from this document. The speech
runtime, dictionary, text rules and permission card were ported from
earlier code by the same author; the permission card keeps the MIT notices
of the projects it adapts. The model's licence and attribution ship
in the app's resources.

The iPhone app in `iOS/` was brought whole from the earlier repository by
the same author, who wrote all of it, and was then renamed and moved onto
the shared modules. The licences of the data its keyboard's typing models
were made from are in `iOS/Resources/Swipe`, and its display typeface's
licence is beside the font. Its keyboard's emoji, and the names they are
found by, are generated from Unicode's emoji data and CLDR's annotations,
whose versions, sources and licence are in `ThirdPartyNotices.md`.

## 13. The iPhone app

`iOS/` holds Sorello for iPhone: a keyboard with a dictation button, the
app that contains it and does the transcribing, and the Live Activity
that shows a session. `iOS/ARCHITECTURE.md` is its contract, as this
document is the Mac app's, and `iOS/README.md` says how to build, check
and ship it. This section holds what concerns both apps.

- **Shared modules.** The iPhone app uses `SpeechEngine`, `DictionaryKit`
  and `TextRules` as the Mac app does, and has no copy of what they hold.
  It links them as the static libraries of section 2. The app links
  `SorelloSpeech`. The keyboard, which iOS allows little memory, links
  `SorelloText`: `TextRules`, and `DictionaryKit` for the rules that
  notice a correction, so it cannot reach the model. Only an experiment
  build for internal testing links `SorelloSpeech` into the keyboard, for
  in-keyboard dictation (`iOS/ARCHITECTURE.md`, "In-keyboard dictation").
  It has no dictionary to read: the entries are the app's alone. The Live
  Activity links neither. A change to one of these modules is a change to
  both apps.
- **Its own build.** The iPhone app's own code is not part of the
  package, because SwiftPM builds neither an app bundle nor an app
  extension. `iOS/Makefile` has SwiftPM build the libraries for iOS,
  compiles the app, the keyboard and the Live Activity against them with
  `swiftc`, and assembles and signs the three bundles. That code is in
  Swift 5 mode, and its tests are an executable of their own that runs on
  the Mac, as both were written. Bringing them under the package's rules
  (Swift 6, Swift Testing, the lint) is work for another time; until
  then `iOS/ARCHITECTURE.md` states the rules that code keeps.
- **The model.** The iPhone app carries the model and never downloads
  one. Its build is given a local copy of the build the pin lists for
  iOS, and checks it against the pin and against its manifest, as
  `SORELLO_MODEL_DIR` is checked for the Mac. The engine loads it where
  it lies in the app. There is no store on an iPhone, and so no second
  copy of the model. A stable copy was tried there and did not keep the
  model warm: after an update, iOS prepared it for the Neural Engine
  again all the same. So the first dictation after an update may wait
  for that preparation, as it always has.
- **Checking the carried model.** The model is inside the app's
  code-signed bundle, which iOS keeps read-only on an iPhone and which
  the build checked before signing, so the engine does not hash its
  138 MB again each time it loads (`SpeechEngine(carriedModel:)`). It
  still reads the manifest and checks that every path it lists is inside
  the bundle and names a regular file, and it checks the native files'
  tensors against their shapes and bounds, as on the Mac. Because the
  signed bundle is read-only, `decoder_joint.f32bin` is memory-mapped
  read-only and read in place by Accelerate so its pages stay clean and
  evictable. On an iPhone (host app and keyboard dictation experiment),
  the decoder's private worker pool caps at the device's performance-core
  count (2 threads: caller plus 1 worker), stays parked between decodes,
  and joins cleanly when the engine is released. Each decode zeroes its
  scratch buffers. The token-projection cache is wiped and released
  after each decode or candidate search (section 5). A directory
  outside the app's bundle is hashed in full, and so is every bundle
  when the iPhone app runs on a Mac. The trust rests on the signed,
  read-only bundle of a device or App Store build: a simulator's app,
  which can be written to, is loaded the same way, for testing only. The
  Mac never skips the hashing (section 5): its store can be written to.
- **No connection.** The iPhone app opens no network connection of any
  kind. The model's downloader is compiled for the Mac only (section 9),
  and the iPhone app's checks fail if one of its three executables names
  a networking API. The one allowance is the keyboard of an experiment
  build for internal testing, which may use a web view to capture audio
  for in-keyboard dictation, locked to a page that reaches nothing
  (`iOS/ARCHITECTURE.md`, "In-keyboard dictation").
- **Names that stay.** The iPhone app is published under Audeo Labs
  identifiers, as a new app: it does not replace the LocalFlow app that
  TestFlight carried before, and nothing carries over from it. From its
  first upload, an update must take the installed app's place and keep
  what its user has set up. So these keep their names, in every build:
  the bundle identifiers of the app and its two extensions, the App Group, the URL
  scheme, the universal link and the domain it is associated with, the
  signing team, and the name of everything the app or the keyboard has
  stored on an iPhone (the keys of its preferences, and the directories
  and files in its containers). So do the names iOS itself keeps for
  what a user has set up: the session control's kind, and the type name
  of the App Intent behind it, which a control on the Action button, in
  Control Center or on the Lock Screen is bound to.
  `iOS/ARCHITECTURE.md`, "Identifiers", lists them all. Each is written
  in one place, with a comment that says it is kept and why. Everything
  else is Sorello: the name on the Home
  Screen, in the keyboard list and in every sentence the app shows, its
  icon (section 8), its code, and the files its build makes.
- **Look.** The iPhone app's display text (its large titles, its
  onboarding headlines and its name) is set as section 8 sets the Mac
  app's: Urbanist Medium, tracked in by 0.015 em. Everything else is the
  system font. The app carries the repository's one copy of the font,
  from `Resources/Fonts`, with its licence beside it.
  Both apps compile the same SwiftUI `SetupArtwork` source for the still
  wave and dotted microphone. The Mac pill, iPhone app and keyboard share
  `SpeakingRibbon` (geometry from the level trace) and `RibbonDrawing`
  (Core Graphics). The iPhone app does not link the Mac UI.
  The mark the app draws inside itself, on the keyboard's Start and in the
  Live Activity is the ring mark: seven white dots round a ring and a
  larger eighth, which carries the state's colour (`iOS/ARCHITECTURE.md`,
  "Keyboard look").
  On the keyboard the ring opens into the recording's row of dots when a
  dictation starts.
- **Versions.** The iPhone app has its own version and build number, in
  its `Info.plist` templates and its build. `Config/identity.conf` is the
  Mac app's alone. An App Store build's number is, unless one is given,
  the number of commits in the history of the commit it is built from,
  as the Mac app's is, and its app's `Info.plist` names that commit
  (`SorelloSourceCommit`), followed by `-dirty` when files the build
  reads had changes not committed. An upload sends only a build of a
  commit that is on GitHub, with nothing uncommitted, and once Apple has
  taken it, tags that commit `ios-v<version>-<build>`, such as
  `ios-v0.1.1-720`. So every upload names the code it holds, and the
  iPhone app's release notes start from the last one.
- **Checks.** `make check` covers the Mac app only. The iPhone app's
  checks are `make -C iOS check`, which GitHub Actions' Check runs
  beside it on every pull request and push to `main` (section 10), and
  which is run on a Mac before a change to `iOS/`, or to a module the
  iPhone app links, is pushed. Signed builds, and uploads to App Store Connect, are made by
  hand on a Mac that has the certificates, as `iOS/README.md` describes.
  An upload is the owner's decision.

## 14. Screen notes

A *screen note* shows an AI agent a problem instead of describing it. The
user presses a shortcut, talks, clicks around and draws on the screen,
then presses it again. Sorello turns what was recorded into a folder
an agent can read: numbered keyframes with the marks drawn on them, one
contact sheet of them all, the narration transcribed by Sorello's own
model and placed in time beside what was clicked and drawn, and a
manifest. The contact sheet and the summary go on the clipboard, and a
second shortcut pastes the note into a chat as its frames with plain text
between them. Screen
notes are written from this section; no code is taken from another app.

They are for the Mac only, and the iPhone app has no screen notes. The one
part in a module the iPhone app links is `SpeechEngine`'s
`transcribeWords(file:)`, which it does not call.

### Turning them on

- **Off by default.** General has a card, Screen notes, with one switch,
  "Record screen notes". While it is off, the two shortcuts (Screen Note
  and Paste Screen Note) do nothing (the shortcut adapter is not given
  their bindings), the Shortcuts screen does not show them, and no
  screen-recording API is called. The menu lists them only while they
  have keys, so only while screen notes are on.
- **The permission.** Screen notes need Screen Recording. Under the
  switch, the line "Requires Screen Recording permission" is shown while
  the switch is off or the permission is not granted, and not otherwise.
  Turning the switch on while the permission is not granted asks for it
  (`CGRequestScreenCaptureAccess`, which shows the system's prompt or
  System Settings); turning it on is the user's request. Start on a
  meeting asks for it too (section 15). Nothing else asks for it: setup
  never mentions it, and no launch, shortcut or window asks by itself. Whether it is granted is read without asking
  (`CGPreflightScreenCaptureAccess`) when the General screen is built and
  whenever the app becomes active.

### Recording

- **The shortcut.** A fourth action, Screen Note, defaults to ⌥⇧S. It is
  a key binding like the others (section 6, "Shortcuts") and is validated
  with them, whether screen notes are on or off, so turning them on never
  gives two actions one shortcut. If another action already had ⌥⇧S
  before screen notes existed, it keeps it, and turning screen notes on
  leaves Screen Note without a shortcut for the user to choose. Paste
  Screen Note (⌥⇧V, "Pasting a note" below) is treated the same way. Its press is `screenNotePressed`, which the session never
  sees: the app takes it before the session (`TriggerRelay`).
- **Start.** A press with no note recording starts one on the display
  under the pointer. If the permission is not granted, nothing is
  recorded and the pill shows "Screen notes need Screen Recording
  permission" with Open Settings, which opens that pane of System
  Settings. A press while a note is being built starts nothing.
- **What is recorded.** The whole display, at most 2560 pixels on its
  long edge, at up to 30 frames a second, with the pointer, through
  ScreenCaptureKit, into `recording.mov` in the note's folder. Sorello's
  own windows (the pill and the ink overlay) are left out of it. The
  narration is recorded into the same file from the microphone a
  dictation would use (section 6, "Audio capture"), but only when
  microphone access is granted; without it the note has no narration and
  its summary says so. The microphone is not asked for here.
- **Finish.** The shortcut pressed again, 0.4 s or more after the start,
  or Finish on the pill, finishes the note. A press sooner is ignored, so
  a double press does not make an empty note. A note that reaches 10
  minutes finishes by itself. If the display goes away or the stream
  stops with an error, the note finishes with what was recorded.
- **Cancel.** While a note records, Escape cancels it when the session
  had nothing to cancel (the session sees Escape first, section 3, rule
  6), and so do Cancel on the pill, turning screen notes off, and quitting
  Sorello, which waits for the recording to stop and the folder to go. A
  cancelled note's folder is deleted and nothing is copied. Once a note
  is finished it is made: nothing cancels a note being made, and quitting
  lets it finish if it can within the time a quit allows.
- **Dictation meanwhile.** A dictation can be made during a note; the
  two do not affect each other. The pill shows the dictation while there
  is one, and the note again after.
- **The pill.** While a note records, the pill shows the app's own
  notice "Recording screen note", with Finish and Cancel, until the note
  ends. It does not expire. Only the session's own content shows over it;
  a dictionary suggestion showing when a note starts is withdrawn.

### Marks

While a note records, Sorello reads the pointer and the modifier keys
without taking any input from the app underneath: clicks, drags and
scrolls go to it as usual. On a display that takes touch, a finger is the
one input it does take (below, "Touch").

- **Ink.** While ⇧ alone is held (not with ⌘, ⌥ or ⌃, as in ⌥⇧S), moving
  the pointer draws a red stroke
  (marker, section 8) on a transparent overlay over the display, which
  never takes the mouse (only a finger, below). Releasing ⇧ ends the stroke. A stroke under
  12 pt long is not ink. A stroke ends when ⇧ is released, at the place
  the pointer last was. On screen each stroke fades away 1.5 s after it
  ends; in the note it stays.
- **Smoothing.** Pointer and finger strokes follow the same smooth curve
  on the overlay and in the note. `DesignCore`'s `InkPath` softens small
  shakes in display points before the curve is scaled to a frame. It
  keeps the start and the latest point exact, stays inside the bounds of
  the samples and limits rounding to the area near each corner. Pausing
  at a corner keeps it rounded. Releasing without moving leaves the
  curve unchanged. The length test still uses the original samples,
  and the manifest keeps their positions and times.
- **Pins.** A click made while ⇧ is held, before that hold has drawn any
  ink, drops a numbered pin where the button went down, if the press
  moved less than 12 pt and lasted less than 1 s. ⇧ must be down when
  the button goes down, and may be let go before it comes up. The
  overlay shows a brief ring there. A click later in the same hold, or
  one during which the hold draws ink, is part of the drawing.
- **Clicks.** Any other left click on the recorded display, in another
  app, is recorded with its place and time, a ⇧-press too long or too far
  for a pin included, unless its hold drew ink. It is not drawn. Clicks
  on another display, and in Sorello's own windows (which the recording
  leaves out), are not part of the note.
- **Touch.** When the recorded display takes touch
  (`NSScreen.touchCapabilities` has multi-touch), a finger draws there
  without ⇧. A finger drag is a stroke from where it touched to where it
  lifted, under 12 pt not ink, shown and kept as ⇧ ink is; a tap that
  moves less than 12 pt and lasts less than 1 s drops a pin where it
  touched. Only one finger draws at a time; others are ignored. For
  this a second window over that display, the catcher, takes the
  fingers: it is filled with the faintest colour that catches a touch
  (alpha 1/255), which cannot be seen and, like the overlay, is not
  recorded. A circle 120 pt across around the pointer is left clear, so
  the pointer's clicks, drags, scrolls and hovering still go to the app
  underneath; a finger there goes to the app too. The pointer is not
  moved by a touch. The catcher sits just under the pill's controls, so
  a finger can press them, and under menus, which a finger opens and
  uses as usual. The ink stays in the overlay, which takes nothing and
  is over everything on the display, an open menu included, so ink
  under the pointer never takes its clicks. A finger's touch is not a
  click of the note, and on a display without touch there is no
  catcher.
- **One at a time.** One thing draws at a time: a finger is ignored
  while ⇧ is held or a ⇧-press is down, and while a finger is down ⇧
  draws nothing and a ⇧-click is a click.
- **Undo.** ⌘Z while a note records removes its last stroke or pin, which
  then appears nowhere. The shortcut adapter consumes ⌘Z only then
  (`undoPressed`, which the session never sees); otherwise ⌘Z goes on to
  a shortcut bound to it, if any, and to the app in front as usual. ⌘Z is matched by key position (the ANSI Z key).
- **Coordinates.** Marks are stored as fractions of the display, from its
  top left, so they land in the same place on a keyframe of any size.
  Times are seconds from the start of `recording.mov`.

### The note

When a note finishes, the pill shows "Making screen note…" while Sorello
builds it, in this order:

1. **Narration.** The soundtrack of `recording.mov` is transcribed by the
   speech engine with word times (section 5). For this it is not
   compacted, so each word's time is its time in the recording; the text
   may differ slightly from a dictation of the same audio. The words get
   the dictionary's casing and no text rule. If the model is not ready it
   waits for it, as a file does; if there is none, or it fails, the note
   is made without a transcript and its summary says why.
2. **Keyframes** are chosen by `KeyframePlanner`, a pure function of the
   note's length, its marks, its clicks and its words:
   - a moment just after each stroke ends and each pin drops, and 0.3 s
     after each click, so the frame shows what the click did;
   - the end of each phrase of the narration. A phrase ends after a word
     ending in `.`, `?` or `!`, at a pause (the next word starts 1 s or
     more after the one before it), before a word that would make it
     longer than 8 s, and at the last word. The model often punctuates a
     long narration as one sentence, so the pauses are what keep what was
     said beside what was on the screen as it was said;
   - the first moment and the last;
   - moments closer than 1.5 s are one, the keyframe of the highest
     priority (ink and pins, then clicks, then speech, then the rest)
     standing for them;
   - a gap of more than 10 s with nothing in it gets evenly spaced
     keyframes, so no stretch of the note goes unseen;
   - at most 16. Over that, the lowest priority go first, and among
     equals the one closest to a neighbour; the first and the last are
     always kept, so a note always shows how it began and how it ended.
   Each keyframe owns the time from halfway to the one before it to
   halfway to the one after. The marks and clicks in that span are its
   own, and so is each phrase of the narration whose last word is in it:
   a phrase is never split between keyframes.
3. **Frames.** Each keyframe is the recording's frame at its time,
   decoded at full size, with the strokes and pins of its span, and every
   stroke still in progress at its time, drawn on it in marker red, pins
   as numbered dots. It is `frames/frame-NN.png`, numbered from 01.
4. **Contact sheet.** `contact-sheet.png` puts the keyframes in a grid,
   in order, at most four across and 640 px wide each, each labelled
   with its number and time and, under that, what was said in its span,
   wrapped and cut with "…" past 10 lines. An app that pastes only the
   image still gets the narration beside each frame.
5. **Summary.** `summary.md`, for an agent: what the folder is and where,
   the note's date and length, then one section per keyframe with its
   time, its file, what was said in its span (one quoted line per phrase,
   with the time it began) and its marks and clicks, each with its time
   and its place in pixels of that keyframe.
6. **Manifest.** `note.json`: a `version`, the note's start date and
   length, the display's size in points and the frames' in pixels, the
   keyframes (number, time, file, why it was chosen), the words (time and
   text), the strokes (number, start, end and points as time, x and y),
   the pins (number, time, x, y), the clicks (time, x, y), and whether
   there was narration.

The folder also keeps `recording.mov`, the screen and the narration as
they were recorded, so an agent can take more frames from it. A movie
that did not close cleanly, because the stream or its file stopped by
itself, is still made into a note if it can be read. Keyframes are
decoded from the video's own length, which the narration may outlast.

Then the clipboard gets one item with the summary as text and the contact
sheet as a PNG, written between insertions (section 6, "Text
insertion"), never between a dictation's write and its paste or restore, so a terminal pastes the summary and an app that takes
images pastes the sheet, with the narration under its frames. The pill says "Screen note copied" with Show,
which reveals the folder in the Finder, for 4 s. If building fails, the
folder is deleted and the pill shows "Couldn't make the screen note".

### Pasting a note

A chat that takes images keeps only the image when one paste holds both
an image and text, so one ⌘V cannot give an agent the frames with the
narration between them. Paste Screen Note, a fifth action that defaults
to ⌥⇧V (`pasteScreenNotePressed`, taken by the app before the session),
pastes the newest finished note at the cursor of the app in front as a
sequence of pastes, one piece at a time:

1. **The pieces** come from the note's `note.json`, so a note made before
   Sorello was last opened pastes too. First a line of text: the note's
   length, how many keyframes it has and its folder, where `summary.md`
   has the marks and their places. Then for each keyframe, in order, its
   number and time, and what was said in its span as in the summary,
   followed by its frame (`frames/frame-NN.png`, as a PNG). When some
   keyframes have marks of their own (a stroke that ends or a pin
   dropped in their span), only those keyframes are followed by their
   frames: the others give their text alone, even one that shows a
   stroke still being drawn, and texts that end up next to each other
   are one piece. A note with no strokes or pins pastes every frame.
2. **Its turn.** The sequence takes one turn on the clipboard between
   insertions (section 6, "Text insertion") and holds it to the end, so
   no dictation's paste lands inside it. It waits for the shortcut's
   modifiers to come up, as an insertion does, and pastes nothing while
   the session is unavailable, Accessibility is missing or a modifier is
   still held after 1 s. Held keys are checked only then: after its
   first paste the system can go on reporting the Command of the
   sequence's own Command-V as held, and the keys it posts carry exactly
   Command whatever the user holds.
3. **Each piece** is written to the clipboard, marked transient, and
   pasted with Command-V into the app that was in front when the
   sequence began. Its data is given when an app asks for it rather than
   when it is written, so Sorello sees the paste being read. The next
   piece is written once this one has been read, or 1 s after its paste
   if nothing reads it, and then 0.05 s more after a text or 0.8 s more
   after an image, so the app has placed each one, in order, before the
   next: a chat can take most of a second to place an image, and a text
   pasted sooner lands before it. A read by any app after the paste counts; one before it, as a
   clipboard manager might make, does not. No field is read.
4. **Stopping.** If the app in front changes, the clipboard changes under
   it (someone else wrote to it), or the user presses Escape or Cancel on
   the pill, the sequence stops before the next piece: what was pasted
   stays, and the pill says it stopped and why: "Stopped pasting: the
   app in front changed", "…: something else was copied", "…: Sorello
   needs Accessibility", "…: the screen locked", or "Stopped pasting the
   screen note" after Escape or Cancel. A key still held before the first
   piece gives "…: a key was still held". If the clipboard refused a
   piece or a key could not be posted, it says "Couldn't paste the screen
   note".
5. **The clipboard** is put back 1 s after the last paste, under the same
   guards and the same setting ("Restore the clipboard") as an insertion.

While it pastes, the pill shows "Pasting screen note…" with Cancel. A
press while a note is recording does nothing; a press while one is being
made pastes it once it is made. With no finished note, the pill says
"No screen note to paste" for 4 s.

### Where notes are kept

Under `Application Support/<bundle id>/ScreenNotes/`, one folder per note,
named by its start time (`2026-11-19-140312`), readable by the user only.
The newest 20 are kept; when a note is finished the older ones are
deleted. At launch, a folder without `note.json`, left by a note that
never finished, is deleted. Notes are not part of the Run Log, and
clearing the Run Log does not delete them.

### Where the code is

| Module | Holds |
|---|---|
| `ScreenNotes` (pure, Mac only) | The marks' rules (`InkTracker`), `KeyframePlanner`, the spans, the summary, the manifest, the contact sheet's layout, the pieces a note is pasted as |
| `DesignCore` | `InkPath`, the curve shared by the ink overlay and the frame renderer |
| `SpeechEngine` | `transcribeWords(file:)`: a file's words with their times |
| `Persistence` | `ScreenNoteStore`: the folders, their names and how many are kept |
| `MacPlatform` | The screen recorder (ScreenCaptureKit), the pointer and modifier reader, the frame renderer, the permission; `PasteboardInserter` pastes a sequence of pieces |
| `SorelloUI` | The ink overlay, which draws the strokes and pins it is given |
| `SorelloApp` | `ScreenNoteCoordinator`: the note's states (idle, starting, recording, building, pasting), the pill's notices, the clipboard |

`ScreenNotes` imports only Foundation and CoreGraphics types, like the
pure modules of section 2, and is linked only by the Mac app.

## 15. Meeting transcripts

A *meeting transcript* is a live record of a call. Sorello hears the
microphone, which is the user, "Me", and what the Mac plays, which is the
other side, "Them", and writes one line per turn, with the time it began
and who spoke. Everything runs on the Mac, with the speech model Sorello
already has. Meeting transcripts are a Labs experiment, for the Mac only,
written from this section; no code is taken from another app.

### Turning them on

- **Off by default.** Labs has a switch, *Meeting transcripts*
  (`meetingTranscripts`, section 8, "Windows"). While it is off, the main
  window has no Meeting section, the menu has no Meeting Transcript… row,
  and nothing is captured or asked for.
- **Turning it off** stops a meeting being heard and forgets the
  transcript, at once; the microphone and the stream are released as
  after Stop.
  The section goes; if it was showing, Labs shows.
- **No shortcut and no pill.** A meeting is started and stopped only on
  its screen, and never shows on the pill.

### Starting

- **Start** is the only way a meeting starts being heard. On a stopped
  meeting it is called Resume, and carries on in the same transcript.
  Nothing starts or resumes by itself: not a launch, not a window, and
  not the Mac waking or the session coming back after a lock.
- **What it needs**, checked when Start is pressed, in this order, so
  that no permission is asked for a meeting that could not be
  transcribed anyway:
  1. the speech model. Not downloaded, no build for this Mac, or failing
     to load each blocks the meeting. A model still preparing does not:
     the lines wait for it;
  2. the microphone. Never asked for, it is asked for now; denied, it
     blocks the meeting;
  3. Screen & System Audio Recording. Not granted, it is asked for now
     (`CGRequestScreenCaptureAccess`); if it is still not granted, it
     blocks the meeting.

  Once the microphone's prompt has been answered, the main window is
  brought back in front, since the prompt may have taken it. It is not
  brought back after Screen & System Audio Recording is asked for: that
  request returns at once, and the system shows its prompt, or System
  Settings, afterwards, which the window would cover. Both permissions are needed: there is no way
  to hear only one side. Stop, or anything else that abandons the
  attempt ("The meeting's states", rule 4), cancels the check: a
  cancelled check asks for nothing more and brings nothing forward.
- **The capture** starts once all of these are there. It hears from the
  microphone a dictation started now would record from (section 6, "Audio
  capture"). That microphone and the text rules are read when the capture
  starts, and kept until it stops; a change to either applies from the
  next Start or Resume. A capture the system refuses, which
  ScreenCaptureKit tells apart from other failures by its own refusal
  error, blocks the meeting as Screen & System Audio Recording; one that
  fails otherwise says the meeting could not start.

### What is heard

- **One stream.** One ScreenCaptureKit stream gives both sides: the
  microphone, and the sound the Mac plays, without Sorello's own.
  ScreenCaptureKit needs a display even for sound, so its list of what is
  on screen is read only to find one. The stream's picture is 2 by 2
  pixels, at most once a second, without the pointer. Its frames are
  dropped unread: the stream is given somewhere to send them only so that
  it runs cleanly. No frame of it is read, kept or written.
- **One clock.** Each side's sound is converted to 16 kHz mono and
  carries the time it was heard, in seconds since the capture started,
  on one clock for both. Time zero is the first sound of either side to
  arrive, so the other side's first sound may fall a few milliseconds
  before it. This, and the one second of "Turns", rest on two things
  only a live run can confirm: that ScreenCaptureKit stamps both sides'
  sound on one clock, and that neither side arrives more than a second
  behind the other.
- **Sound that cannot be read.** A sound buffer whose data is not ready
  yet is passed over. One that is ready and still cannot be read or
  converted ends the capture, as the stream stopping by itself does, so
  a side that can no longer be heard is never left silent unnoticed.
- **Dictation meanwhile.** The meeting does not use the dictation's
  capture, so a dictation can be made during a meeting. What is said in
  it is also heard by the meeting, as anything said aloud is.
- **Loudspeakers.** Without headphones, the other side comes out of the
  speakers into the microphone, and so appears twice: as Them, and again
  as Me. With "Only my voice" on in Labs and a voice enrolled, Me's turns
  go through it before the engine, so the other side leaves no Me line.
  Sorello compares no texts and no levels to remove an echo.
- **Enrolling a voice.** An "Only my voice" enrollment waits while a
  meeting is being heard, as it yields to a dictation or a screen note
  (section 8, "Windows").

### Turns

Each side is cut into turns on its own, by `TurnDetector`:

- **Speech.** Sound is judged in frames of 10 ms (160 samples); a part of
  a frame waits for the rest. A frame's level is its mean square, in dB
  below full scale. A frame is speech when its level is more than 10 dB
  above the noise floor to start speech, and more than 6 dB above it to
  go on with speech. The floor starts at −40 dB, drops at once to any
  quieter frame, rises 3 dB a second outside speech, and stays between
  −70 and −40 dB. A frame of zeros is silence and leaves the floor alone.
- **A turn begins** once 0.2 s of speech frames (20 frames) have been
  heard since the first of them, with no 0.3 s of unbroken silence among
  them. It begins at that first frame. A sound shorter than that is
  nothing: a click, a cough, a door.
- **A turn ends** at the first of: 0.8 s of unbroken silence; once the
  turn is 20 s long, 0.3 s of unbroken silence; the turn being 30 s long.
  Its length counts from where it began. Speech that goes on past a 30 s
  cut is the start of the next turn: once 0.2 s of it has been heard, as
  for any turn, that turn begins at the cut, so no sample is lost
  between the two.
- **A turn's audio** runs from up to 0.3 s before it began to up to 0.3 s
  after its last speech frame. No sample is in two turns, so a turn that
  begins soon after another gets only what that one did not take.
- **Order.** Every turn that begins also ends, and it ends before the
  next turn of its side begins.
- **Time.** A side's audio begins at the time of its first sound, and
  nothing comes before it, so no margin reaches back past it. Later
  sound continues what was heard before it, unless it starts more than
  0.3 s after that ended: then the gap is silence. Silence longer than
  a second changes nothing more than a second of it does, so a gap of
  any length costs no more than a short one. A side whose
  sound stops arriving is taken to have been silent up to one second
  before the end of the other side's latest sound, so its turn still
  ends. This second rests on the two assumptions under "One clock".
- **The end.** When the capture stops, by Stop or by itself, a turn in
  progress ends with the audio it has, and is transcribed like any other.
  A sound not yet long enough to be a turn is nothing.
- How the sound arrives, in pieces of any size, changes none of this.

### Lines

- **A line appears** when its turn begins, at the time it began, in
  seconds since the meeting began, with no text yet. Lines are in the
  order of those times, and of the order their turns began when two are
  equal. A line's text is never empty.
- **Its text.** When the turn ends, its audio is transcribed whole by the
  engine, as a Run Log retry is (section 7): with the dictionary words
  that apply everywhere, their sounds-like spellings while that
  experiment is on, and the dictionary's casing, long silences
  compacted, nothing kept for a correction suggestion, and no
  dictation's kept audio released. Me's audio goes through "Only my
  voice" first when that is on and has a voice; that learns nothing from
  a meeting and offers nothing: no report is computed for the turn, and
  its audio is let go with its text. The text then gets spoken numbers,
  scientific units, email addresses and phone numbers as the user's rules
  say, and none of the other text
  rules: no macro, no "press enter", no spoken delimiter and no prompt
  tag. Nothing said in a meeting is a command. It is trimmed of white
  space.
- **No words.** A turn in which nothing was said, and one whose
  transcription fails, leaves no line. If the engine turns out to have
  no model, the meeting stops and says why ("Notices", below).

### The meeting's states

All of a meeting's state is one value, `MeetingState`, changed only by
`MeetingState.reduce(_:_:)`, a pure function. `MeetingRuntime` (main
actor) owns it, as `SessionRuntime` owns a dictation's (section 3).

```
MeetingState
  capture:  idle | starting(attempt) | live(attempt)
  meeting:  Meeting?   when its first capture began, and its lines
  notice:   MeetingNotice?
```

Each Start is an *attempt* with its own number, which only grows. A
meeting is made of the captures that started in it; each keeps its
offset, the time from the meeting's beginning to its own, so its lines
are placed on the meeting's time. An event that names an attempt or a
line the state no longer holds is dropped at the top of `reduce`; no
caller checks whether it is stale.

1. **Start.** Start while `idle` takes the next attempt number, makes the
   capture `starting`, clears the notice, and checks what the meeting
   needs (`checkReadiness`). Start while starting or live does nothing.
2. **Ready.** When the attempt is ready, its capture starts
   (`startCapture`). When it is blocked, the capture is `idle` and the
   notice says why.
3. **Live.** When the attempt's capture has started, it is `live`, and
   its limit is armed (`armLimit`). The first capture begins the meeting:
   the meeting began at that date, and its time counts from there. A
   capture on Resume carries on in the same meeting, and its offset is
   the time between its start and the meeting's beginning.
4. **Stop.** Stop while live makes the capture `idle` and stops it
   (`stopCapture`): turns in progress end, and are still transcribed. Stop
   while starting makes the capture `idle` and abandons the attempt, with
   the same effect: a start under way is cancelled, and a capture that
   comes back anyway is stopped. What the attempt reports later is stale.
   Stop while `idle` does nothing.
5. **Lines.** A turn that begins in one of the meeting's captures, live
   or already stopped, adds a line at that capture's offset plus the
   turn's time, with no text. Its text, trimmed, is the line's; text
   that is only white space removes the line. A nonempty result marks
   the text unsaved and asks for a checkpoint. A failed
   transcription removes the line. A transcription that fails because the engine is
   unavailable also sets the notice, `blocked(.modelMissing)` for a
   missing model and `blocked(.modelUnavailable)` for any other reason,
   and a live or starting capture stops as in rule 4.
6. **Ending.** A capture that started *ends* once its audio has
   finished and everything it heard has been reported (`captureEnded`);
   every capture ends, stopped or not. One that ends while it is still
   live stopped by itself: the capture is `idle`, with the notice that it
   was interrupted, and nothing is stopped, since it is already gone.
   A live capture that reaches
   its limit stops as in rule 4, with the notice that it reached the
   limit. The session being locked or switched away, or the Mac going to
   sleep (`systemInterrupted`, section 6, "Shortcuts"), stops a live
   capture as in rule 4, with its own notice, and abandons a starting one
   as in rule 4, without a notice. A capture that fails to start makes the capture
   `idle`, with the notice for Screen & System Audio Recording if it was
   not permitted, and that it could not start otherwise.
7. **Clear.** Clear while `idle` forgets the meeting and the notice, and
   cancels every transcription under way (`forget`), even while a
   stopped capture is still ending; what that capture reports later is
   stale. Clear while starting or live does nothing.
8. **No empty meeting.** After every event, a meeting with no line is no
   meeting once the capture is `idle` and every capture that started in
   it has ended. So words said just before Stop still make a line, and
   stopping before anything was said goes back to the empty screen; a
   notice stays.

Nothing resumes by itself.

**The limit.** One capture is heard for at most four hours
(`MeetingLimits.longest`). Resume starts a new capture, with its own
four hours.

### Notices

One line on the screen says why a meeting is not being heard. It stays
until the next Start or Clear.

| `MeetingNotice` | When | Its button |
|---|---|---|
| `blocked(.screenRecording)` | Screen & System Audio Recording is not granted, or the capture was refused it | Open Settings |
| `blocked(.microphone)` | the microphone is denied | Open Settings |
| `blocked(.modelMissing)` | the model is not downloaded, found at Start or while transcribing | Download… |
| `blocked(.noModelForThisMac)` | no build of the model fits this Mac | none |
| `blocked(.modelUnavailable)` | the model could not be loaded, found at Start or while transcribing | Retry |
| `couldNotStart` | the capture failed to start for another reason | none |
| `interrupted` | the capture stopped by itself | none |
| `systemInterrupted` | the session was locked or switched away, or the Mac went to sleep | none |
| `reachedLimit` | the capture was heard for four hours | none |

### The runtime

`MeetingRuntime` feeds events to `reduce`, performs the effects that come
back, and turns what the ports report into events. Audio never passes
through the state, and is read off the main actor. Decisions are the
reducer's; cleanup is the runtime's: no path leaves the microphone or
the stream held.

- **Readiness.** It asks the app (`MeetingPorts.readiness`), which checks
  and asks as "Starting" says, and reports the answer for that attempt.
  The check runs in a task of its own. `stopCapture` for an attempt
  that has no capture yet cancels that task, as it cancels a start, and
  a cancelled check's answer is reported to no one.
- **Starting.** It reads the capture request and the text rules once,
  when the capture is started, and keeps them for that capture. A
  capture that comes back after its attempt was abandoned is stopped at
  once and reported to no one: `stopCapture` for an attempt whose start
  is under way cancels the start and marks the attempt, and the runtime
  never reads the state to tell. Otherwise the start is reported with the
  session clock's time and the date. A start that fails is reported as
  failed.
- **Hearing.** One reader per capture takes its audio, in order, and
  gives each piece to its side's turn detector. It tells the other side's
  detector that it has been silent up to one second before that piece's
  end.
- **Turns.** A turn that begins gets the next turn id, which only grows,
  and is reported. A turn that ends is transcribed (`MeetingSpeech`),
  given the capture's text rules (`MeetingText.line`), and reported with
  its text; a transcription that throws is reported as failed. A turn's
  beginning always reaches the state before its text or its failure.
- **The end of the audio.** When a capture's audio finishes, both
  detectors finish, so the last turns are transcribed too. Then the
  capture is released, with `stop()` if the runtime had not stopped it
  already, and its end is reported (`captureEnded`), after every one of
  its turns' beginnings. The runtime reports the end of every capture
  that started, and the reducer decides whether it stopped by itself.
- **Effects.** `stopCapture` stops the capture. `armLimit` waits four
  hours on the session clock and reports the limit; stopping cancels the
  wait. `forget` cancels every transcription under way; a result that
  arrives anyway names a line the state no longer holds.
- **Shutting down.** `shutdown()` stops hearing and returns once the
  microphone and the stream of every capture there was when it was
  called are released, a capture still starting included. A capture
  started after that is not waited for. Quitting Sorello calls it.

### Copy, Save… and Clear…

- **Copy** puts the transcript on the clipboard as plain text, and
  **Save…** writes it as a plain text file where the user chooses, named
  for the meeting's beginning, such as "Meeting 2026-12-09 14.03.txt".
  Both wait until capture has ended and every line has text.
- **The text** is a heading, "Meeting transcript, " and the date and time
  the meeting began in the user's time zone, such as "Meeting transcript,
  2026-12-09 14:03"; a blank line; then, in order, one line for each
  turn with text: its time in brackets, its speaker's name, a colon and
  its text, such as "[0:07] Me: Shall we begin?". Each line ends in a
  newline. A time is whole seconds since the meeting began, rounded down:
  "0:07", "12:40", and from an hour "1:02:05".
- **Clear…** asks first, then forgets the transcript and cancels every
  transcription under way. It is there only while the meeting is
  stopped.

### What is kept

- **Audio.** Never on disk. In memory, only each side's turn in progress
  and the turns being transcribed, each let go when its text arrives.
- **The transcript.** In memory by default, until Clear…, quitting Sorello
  or turning the experiment off. Closing the main window changes nothing.
  No Run Log entry and no meeting history.

### Quitting and recovery

- Quit, including logout or an update quit, asks before shutting down if
  a meeting is live, finishing or has unexported text. Use a sheet on
  the main window when open and a separate alert otherwise. Cancel leaves it
  alone. Discard forgets it. Save… stops listening and waits for the
  capture and pending lines to finish for up to ten seconds. A timeout
  or a failed or cancelled export keeps the app open. Only a successful file write of the current
  transcript marks it saved. Copy does not. Further words after Resume
  make it unsaved again. A noninteractive SIGTERM uses the bounded
  shutdown without asking. It leaves the last recovery draft in place
  and waits for queued writes within the existing shutdown limit.
- Labs offers *Recover interrupted meetings* under Meeting transcripts,
  off by default. When enabled, keep one local draft of unsaved text.
  Each completed nonempty turn requests a replacement in transcript
  order, including when another turn is still pending. Enabling it also
  covers existing unsaved lines. Only the start date, completed lines
  (speaker, offset and text) and format version go to disk. Never audio.
- Persistence writes serially and atomically in a private, backup-excluded
  folder under the app's directory (section 7), at
  `MeetingRecovery.noindex/draft.json`. Clear, Discard, a
  successful save of the current text and disabling either switch remove
  the draft and leftovers after earlier writes. Report storage failures.
  Retry a failed write on the next completed line. A draft unreadable
  at launch stays untouched until recovery or the experiment is turned
  off, even when another meeting is saved or cleared.
- At launch offer Recover, Save As… or Discard for a valid draft. Recover
  opens it stopped. No recording or permission request. A resumed meeting
  keeps its original time, allowing for the elapsed wall time. Unfinished
  speech and text not yet written can be lost. A cancelled or failed Save
  As… leaves the stopped transcript available.

### Where the code is

| Module | Holds |
|---|---|
| `MeetingTranscription` (pure, Mac only) | Speakers and lines, `MeetingState` and `reduce`, `TurnDetector`, the ports (`MeetingAudioCapturing`, `MeetingSpeech`), `MeetingRuntime`, `MeetingText` |
| `MacPlatform` | `MeetingCapture`: the ScreenCaptureKit stream and its conversion to 16 kHz mono |
| `SorelloUI` | The Meeting screen and its values, the section, the menu row |
| `Persistence` | The two settings and `MeetingDraftStore` |
| `SorelloApp` | `MeetingBinding`, which maps the state to the screen and gives its actions their meaning; the readiness; the speech, through "Only my voice" for Me; the Lab's row; the menu; `--self-test --meeting` |

`MeetingTranscription` imports only Foundation, Observation,
Synchronization, `DictationCore` and `TextRules`, like the pure modules
of section 2, and is linked only by the Mac app.
