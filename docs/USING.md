# Using Sorello

## Install

Open the DMG, drag Sorello to Applications, and open it from there.

Sorello Nightly installs beside Sorello, with its own settings, speech model and permissions. Its icon has small
orange stars on it, so you can tell the two apart. Quit one before you open the other: both answer the same
shortcuts.

Sorello lives in the menu bar. It shows in the Dock only while one of its windows is open.

## First run

1. **Welcome.** Play the example without using your microphone. Choose **Install Speech Model** to download
   the 138 MB model once from Hugging Face. Setup continues while it downloads.
2. **Access.** Allow the microphone to dictate. For Accessibility, open System Settings, drag Sorello from
   the card into the list and turn it on. This lets Sorello use your shortcut and paste across apps.
3. **Shortcut.** Choose **fn**, **Right ⌥** or **Custom**. For a custom shortcut, select keys onscreen
   or choose **Record Keys** and press your shortcut. Then choose **Use Shortcut**.
4. **Try it.** Choose whether to keep your last 20 dictations and their audio on this Mac. Hold your
   shortcut, speak and release. When your words appear, choose **Try Again** or **Done**.

**Not Now** explains what you’ll miss before you skip a step. Setup opens again until you finish it.
After that, a missing speech model takes you back to Welcome. If Accessibility is off or the microphone
was refused, setup opens at Access.

On an Apple silicon Mac, the first time the model loads it is prepared for the Neural Engine, which can take a few
minutes. You can dictate meanwhile: your words are pasted once it is ready.

## Dictating

These use Hold to Talk's shortcut, `fn` unless you chose another.

- **Hold to Talk.** Hold `fn`, speak, and let go. The words are pasted at the cursor.
- **Hands-free.** Tap `fn` twice quickly and speak with nothing held. Tap it once more to stop and paste.
- **Tap to Toggle.** Press once to start and again to stop. It has no shortcut until you give it one.
- **Cancel.** Press Escape to throw away the dictation you are recording. When nothing is recording, Escape
  throws away every dictation that has not been pasted yet, transcribed or not. A paste already under way is
  left alone.
- **Paste Again.** Pastes your last dictation again. It has no shortcut until you give it one.
- **Copy Last Dictation,** in the menu, puts your last dictation on the clipboard.

A recording stops by itself after 15 minutes, and what it heard is pasted. You can start a new dictation while the
last one is still being transcribed. Each is pasted in the order you spoke.

Change the shortcuts in Settings, on the Shortcuts screen. A shortcut is a key with modifiers, such as `⌃⌥Space`,
or modifier keys alone, such as `fn` or the right `⌥`. It can't be Escape, or a key that types on its own. The
same screen says what a double tap of Hold to Talk does: dictate hands-free (the default), start a prompt, or
nothing. To start a prompt, tap Hold to Talk, then hold it as you speak: the text starts with `[dictated]`, so an AI
agent reading it knows it was dictated.

If `fn` opens the emoji picker or changes the input source, open System Settings, Keyboard, and set what the fn
or Globe key does to "Do Nothing". The Shortcuts screen has a button that opens that pane.

### The pill

While you dictate, a small black pill drops down from the top of the screen, below the menu bar or the camera
notch.

- **Listening:** a row of dots that moves with your voice, and the time. In a hands-free or Tap to Toggle
  dictation, click the pill to stop, or its small cancel button to throw the dictation away.
- **Waiting:** a shimmer while the last words are transcribed. "Preparing model" means the model is still
  loading.
- **A message:** for example "Nothing heard", or "Copied. Press ⌘V to paste." when Sorello couldn't paste and left
  the text on the clipboard instead.

### The menu

Click Sorello's icon in the menu bar. The menu shows whether Sorello is ready, with a command that fixes it when it
is not. Below that are your three shortcuts (choose one to change it), Copy Last Dictation, Transcribe File…,
Dictionary, Run Log, Settings…, Check for Updates… and Quit. The menu never shows what you dictated.

## What happens to the words

Sorello uses a few fixed rules, not a language model. Turn each on or off in Settings, on the General screen.

- **Numbers as digits,** on at first. "It costs five dollars." becomes "It costs $5.", and "Meet at three thirty
  pm." becomes "Meet at 3:30 PM." Small numbers on their own, such as "two", stay as words.
- **Spoken quotes and brackets,** off at first. "He said quote go for it unquote" becomes `He said "go for it"`.
  Open and close paren, bracket, brace and backtick work the same way, and "all caps on … all caps off" writes the
  words between them in capitals.
- **Say "press enter" to send,** off at first. A dictation that ends with "press enter" presses Return after the
  paste: "Send it, press enter" pastes "Send it" and presses Return.
- **Restore the clipboard,** on at first. Sorello pastes through the clipboard and puts back what you had copied a
  second later.

When you dictate into the middle of a sentence, Sorello reads a few characters either side of the cursor so the
words fit: the first word is not capitalised, and a full stop the sentence doesn't need is left out.

### Macros

A macro pastes saved text when you say its phrase. Add one in Settings, on the Macros screen: what you say, and
what to paste. Say the phrase on its own and the saved text is pasted as you saved it, untouched by the rules
above, except that spaces, tabs and line breaks at its ends are left off. Case and punctuation in what you say don't
matter; said inside a longer dictation, the phrase is just words.

### Dictionary

Add names and terms that get misheard in Settings, on the Dictionary screen. Each has a strength: the higher it is,
the harder Sorello pulls toward that spelling. A word can be used everywhere or only in apps you choose. The
dictionary holds up to 1000 words, and can be changed only once the speech model is downloaded.

When you fix a word right after dictating it, Sorello may offer to add it: the pill asks "Add … to your
dictionary?", with Add (or Add to the app and Add Everywhere), Not Now and Don't Suggest. The offer goes away by
itself after 12 seconds. It needs Accessibility, and "Suggest dictionary words" on the General screen turns it
off.

### Run Log

The Run Log keeps your last 20 dictations, with their audio, on this Mac. Open it from the menu. You can play a
dictation, copy it, transcribe it again with today's rules and the dictionary words that apply everywhere
(nothing is pasted), or delete it. If a transcription fails, retry it here. Clear All deletes every dictation and
its audio, and makes Sorello forget the last dictation, so Paste Again and Copy Last Dictation have nothing to
paste. Turning off "Keep a Run Log" on the General screen stops new dictations from being kept; it does not delete
the ones already there, so use Clear All for that.

### Labs

Labs, in Settings, holds experiments: features that work but aren't ready for everyone, and may change or be removed
in a later version. Each is off until you turn it on, and turning it off puts things back as they were.

- **Scientific units as symbols.** A unit right after a number is written as journals write it, whether you said
  the word or Sorello heard a symbol: "Add five milliliters" and "Add 5 ml" become "Add 5 mL", "twenty five
  microns" becomes "25 μm", "two milligrams per milliliter" and "2 mg/mL" become "2 mg mL⁻¹", "spin for ten
  minutes" becomes "spin for 10 min", "three kilojoules per mole" becomes "3 kJ mol⁻¹", and "store at minus eighty
  degrees Celsius" becomes "store at −80 °C". The style is Nature's, with a capital L for the litre. It knows the
  SI units labs use most, with their prefixes (kHz, mV, μA, kPa, MBq), and others they use beside them:
  ångströms, molar, degrees Celsius and Fahrenheit, hours and minutes, electronvolts, daltons, base pairs and
  bar. It also knows "squared" and "cubed" ("9.8 m s⁻²"). A number said in words before a unit is written in digits, and so are both ends of a
  range ("between 2 and 5 mL", "−20 to −80 °C"). A unit with no number before it, as in "the meter reading", stays
  a word, as does "degrees" on its own. "Moles", "molar", "hours", "minutes" and "seconds" after a number said as a
  word also stay, because they are everyday words too ("give me one minute"); after digits ("2 hours") they become
  symbols. "Amps", "Teslas", "grays", "Siemens", "daltons" and "bars" stay unless they have a prefix
  ("milliamps" becomes "mA"). With "Numbers as digits" off, only numbers already in digits count.
- **Sounds-like spellings.** If Sorello keeps writing a dictionary word wrong in the same way, the Dictionary
  screen lets you add what it writes under "Sounds like", separated by commas: "Sarello, so rello" for Sorello.
  Sorello then listens for those too and writes the word in their place, up to four per word. Don't list an
  ordinary word there, since it would be replaced wherever you say it. Turning the experiment off hides the
  spellings and stops using them, but keeps them, so they are back when you turn it on again.
- **Email addresses and phone numbers.** An email address you spell out is written as one: "jane dot doe at
  example dot com" becomes "jane.doe@example.com", and "underscore", "dash" and "hyphen" work as you'd expect. The
  address has to end in a common ending such as .com, .org, .io or .co.uk. So that ordinary sentences like "learn
  more at example.com" are left alone, a one-word name before "at" counts only after a word such as "to", "is",
  "email", "contact" or "cc" ("write to jane at example dot com"), or when the address is all you dictated. A North
  American phone number in digits is written in its usual form: "415-555-0123" and "4155550123" both become
  "(415) 555-0123", and a leading 1 becomes "+1". Numbers separated by spaces or commas are left as a list. Say the
  digits one at a time; with "Numbers as digits" off, only numbers Sorello already wrote in digits count.
- **Meeting transcripts.** Sorello writes down a call as you and the other side; see
  [Meeting transcripts](#meeting-transcripts).

### Other settings

On the General screen: which microphone to use (the system default unless you choose one), and whether Sorello
opens at login.

## Transcribing a file

Sorello can turn an audio or video file into text: WAV, AIFF, CAF, FLAC, MP3, M4A, Ogg and the sound of an MP4 or
MOV video. It can't read WebM or MKV files. The text is what a Run Log retry gives: the dictionary words that
apply everywhere, then your rules (numbers, spoken quotes and brackets, macros, "press enter"). Nothing is pasted,
and neither the file nor its text is kept.

**In Sorello.** Open the Transcribe screen in Settings, or choose Transcribe File… in the menu, and drop a file
there or pick one with Choose File…. You can also drop a file on Sorello's Dock icon, or open it with Sorello from
the Finder's Open With. A long file shows how far it has got; you can keep dictating, or look at other screens,
meanwhile. When it is done, Copy puts the text on the clipboard and Save… writes it to a text file. Closing
Settings forgets the text.

**In Terminal.** Sorello carries a command, `sorello`. Link it onto your PATH once:

```sh
sudo mkdir -p /usr/local/bin
sudo ln -sf /Applications/Sorello.app/Contents/Helpers/sorello /usr/local/bin/sorello
```

For Sorello Nightly, link `/Applications/Sorello Nightly.app/Contents/Helpers/sorello` under another name, such
as `sorello-nightly`. Each uses its own app's speech model and rules. The link keeps working after updates.

```sh
sorello transcribe talk.m4a > talk.txt
```

The text goes to standard output, and messages to standard error. `--no-rules` gives the words as heard, without
your rules; `--no-dictionary` leaves out the dictionary. The command uses the model Sorello has downloaded, whether
Sorello is running or not, and never downloads anything: if the model isn't there, open Sorello and download it.
The first time, preparing the model can take a few minutes. It exits with 0 when it worked; 64 for wrong
arguments; 65 for a file it can't read; 66 for a file that can't be opened; 69 when the model isn't downloaded;
and 70 when the model couldn't be loaded or the transcription failed.

## Screen notes

A screen note shows an AI agent a problem instead of describing it. Turn on **Record screen notes** on the General
screen; Sorello then asks for Screen Recording, which it needs for nothing else.

Press ⌥⇧S (change it on the Shortcuts screen) and Sorello records the screen you're pointing at, with your voice if
it may use the microphone. Talk, click around, and:

- hold ⇧ (on its own) and move the pointer to draw in red; let go of ⇧ to end the stroke;
- ⇧-click to drop a numbered pin;
- on a Mac with a touch screen, draw with a finger and tap to drop a pin, no ⇧ needed. The pointer still clicks
  through to your apps, and a finger right next to the pointer goes to the app too;
- press ⌘Z to take back the last stroke or pin.

Press ⌥⇧S again, or Finish on the pill, and Sorello makes the note: a few keyframes with your marks drawn on them, a
contact sheet of them all with what you said written under each, `summary.md` with what you said beside each
keyframe, and `note.json`. The summary and the contact sheet go on the clipboard: paste into a terminal for the
summary, or into an app that takes images for the sheet. Show on the pill opens the note's folder. Escape, or Cancel on the pill, throws a note away.

To give a chat the frames with what you said between them, click where you'd type and press ⌥⇧V (Paste Screen
Note). Sorello pastes the newest note there one piece at a time: a line about the note, then each keyframe's time
and words followed by its image. If you drew on the screen, only the frames you drew on are pasted, with the
other keyframes' words still in place. Chats that take images keep only the image when one paste holds both, which
is why it is pasted in pieces. Keep that app in front until the pill's "Pasting screen note…" goes away; Escape stops
it. Both shortcuts can be changed on the Shortcuts screen.

Each note's folder also keeps the recording itself, `recording.mov`, so notes can take some room. They are kept on
this Mac, in Sorello's folder in Application Support, and only the newest 20. Sorello sends them nowhere.

## Meeting transcripts

A Labs experiment. Sorello writes down a call as it happens, as two speakers: what you say into the microphone is
"Me", and everything your Mac plays is "Them". It uses the same speech model, on this Mac; nothing leaves it, and no
audio is kept.

Turn on **Meeting transcripts** in Labs. Settings then has a Meeting screen, and the menu has Meeting Transcript…,
which opens it. Press Start there; a meeting never starts by itself. Start needs the speech model and two
permissions, and asks for each permission the first time: the microphone, and Screen & System Audio Recording, which
is how macOS lets an app hear what the Mac plays. Sorello reads no picture of your screen. If something is missing,
the screen says what, and Open Settings or Download… leads to the fix. Without the model, nothing is asked for.

Wear headphones. Without them, the other side comes out of the speakers into your microphone and is written twice,
as Them and again as Me. With "Only my voice" on and your voice enrolled, Me keeps only your voice, so the other
side isn't written as you; a meeting never teaches your voice profile anything.

A line appears, with its time and speaker, when someone starts talking, and its words follow when they pause. Stop
ends listening, and finishes the lines still being written; Resume carries on in the same transcript. Copy puts the
transcript on the clipboard, and Save… writes it to a text file named for when the meeting began. Clear… forgets it.
You can look at other screens, close Settings, or dictate meanwhile, and the meeting is still heard; what you
dictate is said aloud, so it is in the meeting too. Locking the Mac or letting it sleep stops listening, and so do
four hours of it; Resume goes on.

Everything your Mac plays is Them, a video in another tab as much as the call; only Sorello's own sounds are left
out. By default, the transcript stays in memory. Quit asks you to save or discard unsaved words. Cancel keeps
Sorello open. If you choose Save… while listening, Sorello stops and finishes the last lines before saving.

For protection against a crash, turn on **Recover interrupted meetings** under Meeting transcripts in Labs.
Sorello keeps one temporary draft of finished lines on this Mac, even when the Meeting window is closed.
On the next launch you can recover it, save it as a text file or discard it. Listening stays stopped until
you press Resume. The last words may be missing if they were still being transcribed or written.

Saving the transcript, clearing it, discarding it or turning off either switch removes the draft. Copy leaves
it in place. Turning off recovery alone leaves the current meeting in memory. Meeting audio is never saved.

## When something is wrong

The menu's first line says what is wrong, and the command under it leads to the fix.

- **Accessibility access needed.** No shortcut works, and nothing can be pasted. Choose Fix…, then
  Open System Settings, and turn Sorello on under Accessibility. This also happens if the permission is turned off
  later.
- **Microphone access needed.** Choose Fix…, then Open System Settings, and turn Sorello on under Microphone.
- **Speech model not downloaded.** Choose Download…, then Download on the General screen. If the download stops,
  the screen says why, and Try Again goes on from where it stopped.
- **Speech model unavailable.** Choose Retry.
- **No speech model for this Mac yet.** There is nothing to download for this Mac at the moment.
- **Shortcuts paused for a password field.** While a password field has the keyboard, the Mac keeps its keys from
  other apps. The shortcuts come back when you leave it.

## Updates

Sorello checks for a newer version once a day while it runs. Choose Check for Updates… in the menu to check now.
When a check Sorello made by itself finds a version, it never interrupts you: the menu's row reads Update
Available… instead, and choosing it shows the new version. Nothing is installed until you choose Install. The same
window offers to install later versions by itself; that is off unless you turn it on there. The new version
replaces the old one and keeps its settings, speech model and permissions. "Check for updates automatically" on
the General screen turns the daily check off. A release follows releases and a nightly follows nightlies.

## Privacy

Speech is recognised on your Mac. Sorello sends nothing about you, your Mac or what you say, and it has no
analytics or crash reporting. It makes two kinds of network connection:

- **The speech model's download,** from Hugging Face, only when you press Download. The server learns your address
  and which build of the model was asked for. Every file is checked before it is used.
- **The update check, and an update's download,** from GitHub. The server learns your address and Sorello's name
  and version. An update is installed only if its signature matches the key in the app.

The Run Log and screen notes you make keep audio and transcripts on this Mac. A file you transcribe is read where it is,
and its text stays in memory until you close Settings, unless you save it. Only Save… and optional
[meeting recovery](#meeting-transcripts) write meeting text to disk. To fit the words, Sorello reads up to
16 characters either side of the cursor, and to offer a dictionary word it watches what it pasted for up to a
minute. It never reads a password field, and what it reads stays in memory only while it is needed. What you had
copied is held in memory for about a second while Sorello pastes.
