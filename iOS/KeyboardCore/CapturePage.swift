#if SORELLO_KEYBOARD_DICTATION
import Foundation

/// The keyboard's capture pages (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Capture): four fixed strings,
/// with nothing interpolated into them, loaded under an `https` origin of a reserved domain that never resolves. Their
/// policy lets nothing load; their script uses only `getUserMedia`, Web Audio and the one message handler, posting mono
/// 16-bit chunks of at most 0.25 s as base64. `html` records from the input iOS chooses;
/// `builtInMicrophoneHTML` switches to the iPhone's own microphone when iOS chose another ("Use iPhone microphone"),
/// recording at once while watching for a late WebKit rename; `heldMicrophoneHTML` holds the iPhone's microphone while
/// the keyboard is up, recording only between `recordScript` and `holdScript`; `standbyHTML` warms the web view without
/// opening the microphone until a fixed start or hold script runs. Host tests read this source for anything that could
/// reach outside it, and run its script.
enum CapturePage {
    /// A secure context, so the page may call `getUserMedia`; `.invalid` never resolves.
    static let baseURL = URL(string: "https://capture.sorello.invalid/")!
    static let host = "capture.sorello.invalid"
    /// The one message handler.
    static let handlerName = "sorelloCapture"
    /// What Swift runs to stop it: every track and the audio context.
    static let stopScript = "sorelloStop();"
    /// What Swift runs at the tap in a held page: it posts audio from then on.
    static let recordScript = "sorelloRecord();"
    /// What Swift runs when the dictation that took a held page stops recording: it is held again, posting nothing until
    /// the next `recordScript`.
    static let holdScript = "sorelloHold();"
    /// What Swift runs at the tap in a standby page when "Use iPhone microphone" is on.
    static let startBuiltInScript = "sorelloBegin(true);"
    /// What Swift runs at the tap in a standby page when "Use iPhone microphone" is off.
    static let startSystemScript = "sorelloBegin(false);"
    /// What Swift runs to promote a warm standby page into a Bluetooth microphone hold.
    static let holdBuiltInScript = "sorelloBeginHold();"

    /// The page for the shared `useBuiltInMicrophone`, read at the tap.
    static func page(useBuiltInMicrophone: Bool) -> String {
        useBuiltInMicrophone ? builtInMicrophoneHTML : html
    }

    /// The fixed start script for a standby page, matching `useBuiltInMicrophone`.
    static func startScript(useBuiltInMicrophone: Bool) -> String {
        useBuiltInMicrophone ? startBuiltInScript : startSystemScript
    }

    /// Records from the input iOS chooses, Bluetooth hands-free included.
    static let html = opening
        + "var sorelloPreferBuiltIn = false;\nvar sorelloHeld = false;\nvar sorelloAutoStart = true;\n" + script

    /// Records from the iPhone's microphone when iOS chose another input and exactly one input's label names the iPhone
    /// or iPad as a word; otherwise as `html`. When the first track already names the iPhone, recording starts at once
    /// while the label is watched for up to 1.5 s for WebKit to rename it once the route settles, hot-swapping in place
    /// if it does. Labels are read only here and never posted.
    static let builtInMicrophoneHTML = opening
        + "var sorelloPreferBuiltIn = true;\nvar sorelloHeld = false;\nvar sorelloAutoStart = true;\n" + script

    /// The held microphone's page (Held microphone): chooses the input as `builtInMicrophoneHTML` does and runs Web Audio
    /// while the keyboard is up, but posts no audio until `recordScript`, nor after `holdScript`.
    static let heldMicrophoneHTML = opening
        + "var sorelloPreferBuiltIn = true;\nvar sorelloHeld = true;\nvar sorelloAutoStart = true;\n" + script

    /// Warm standby: loads the page and its script without calling `getUserMedia` or making an audio context until
    /// `startBuiltInScript`, `startSystemScript` or `holdBuiltInScript` runs.
    static let standbyHTML = opening
        + "var sorelloPreferBuiltIn = false;\nvar sorelloHeld = false;\nvar sorelloAutoStart = false;\n" + script

    private static let opening = #"""
    <!doctype html>
    <html>
    <head>
    <meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'">
    </head>
    <body>
    <script>
    "use strict";

    """#

    private static let script = #"""
    var sorelloStopped = false;
    var sorelloStarted = false;
    var sorelloMedia = null;
    var sorelloContext = null;
    var sorelloSource = null;
    var sorelloProcessor = null;
    // Held, its track was muted or its audio context interrupted, and reported: it never records.
    var sorelloLost = false;
    // Switching tracks in place from headphones to the iPhone: pause chunk posts and ignore our own route blip.
    var sorelloSwitching = false;

    function sorelloPost(message) {
      webkit.messageHandlers.sorelloCapture.postMessage(message);
    }

    function sorelloStopTracks(media) {
      media.getTracks().forEach(function (track) {
        track.onended = null;
        track.onmute = null;
        track.stop();
      });
    }

    function sorelloDisconnect() {
      if (sorelloSource) { sorelloSource.disconnect(); sorelloSource = null; }
      if (sorelloProcessor) {
        sorelloProcessor.onaudioprocess = null;
        sorelloProcessor.disconnect();
        sorelloProcessor = null;
      }
    }

    // Starts capture in a standby page at the tap (nothing runs before this).
    function sorelloBegin(preferBuiltIn) {
      if (sorelloStopped || sorelloStarted) { return; }
      sorelloStarted = true;
      sorelloPreferBuiltIn = preferBuiltIn;
      sorelloHeld = false;
      sorelloAsk(null).then(sorelloChoose, sorelloFailed);
    }

    // Promotes a standby page into a held microphone when Bluetooth headphones appear.
    function sorelloBeginHold() {
      if (sorelloStopped || sorelloStarted) { return; }
      sorelloStarted = true;
      sorelloPreferBuiltIn = true;
      sorelloHeld = true;
      sorelloAsk(null).then(sorelloChoose, sorelloFailed);
    }

    // The tap, in a held page: its audio processing is made now, so it holds nothing from before; or, while the page
    // still settles a track named for the iPhone, recording starts at once while the watch continues in the background.
    function sorelloRecord() {
      if (!sorelloHeld || sorelloStopped) { return; }
      var track = sorelloMedia && sorelloMedia.getAudioTracks()[0];
      if (sorelloLost || (track && (track.muted || track.readyState === "ended"))
          || (sorelloContext && sorelloContext.state === "interrupted")) {
        sorelloLost = true;
        sorelloPost({ kind: "ended" });
        return;
      }
      sorelloHeld = false;
      if (sorelloContext && sorelloMedia) {
        sorelloConnect(sorelloContext, sorelloMedia);
      } else if (sorelloMedia && (!sorelloPreferBuiltIn || (track && sorelloBuiltInLabel.test(track.label)))) {
        sorelloStart(sorelloMedia);
      }
    }

    // Another app's audio, a call or Siri took the held track, and WebKit does not bring it back.
    function sorelloLose() {
      if (sorelloStopped || !sorelloHeld || sorelloSwitching) { return; }
      sorelloLost = true;
      sorelloPost({ kind: "ended" });
    }

    // The dictation that took the page stopped recording: held again, keeping its track and audio context, with no
    // audio processing until the next record script.
    function sorelloHold() {
      if (sorelloStopped) { return; }
      sorelloHeld = true;
      sorelloDisconnect();
    }

    function sorelloStop() {
      sorelloStopped = true;
      if (sorelloMedia) { sorelloStopTracks(sorelloMedia); sorelloMedia = null; }
      sorelloDisconnect();
      if (sorelloContext) { sorelloContext.close(); sorelloContext = null; }
    }

    function sorelloEncode(samples) {
      var pcm = new Int16Array(samples.length);
      for (var i = 0; i < samples.length; i++) {
        var s = Math.max(-1, Math.min(1, samples[i]));
        pcm[i] = s < 0 ? Math.round(s * 32768) : Math.round(s * 32767);
      }
      var bytes = new Uint8Array(pcm.buffer);
      var text = "";
      for (var j = 0; j < bytes.length; j += 4096) {
        text += String.fromCharCode.apply(null, bytes.subarray(j, j + 4096));
      }
      return btoa(text);
    }

    function sorelloBindTracks(media) {
      media.getAudioTracks().forEach(function (track) {
        track.onended = function () { if (!sorelloStopped) { sorelloPost({ kind: "ended" }); } };
        track.onmute = sorelloLose;
      });
    }

    function sorelloStart(media) {
      if (sorelloStopped) { sorelloStopTracks(media); return; }
      // A track can end before recording starts, while the page waits for its name to settle.
      var ended = media.getAudioTracks().some(function (track) { return track.readyState === "ended"; });
      if (ended) { sorelloStopTracks(media); sorelloMedia = null; sorelloPost({ kind: "ended" }); return; }
      sorelloMedia = media;
      sorelloBindTracks(media);
      if (sorelloContext) {
        if (!sorelloHeld) {
          if (sorelloProcessor) {
            if (sorelloSource) { sorelloSource.disconnect(); }
            sorelloSource = sorelloContext.createMediaStreamSource(media);
            sorelloSource.connect(sorelloProcessor);
            if (sorelloContext.state !== "running") { sorelloContext.resume(); }
          } else {
            sorelloConnect(sorelloContext, media);
          }
        } else if (sorelloContext.state === "suspended") {
          sorelloContext.resume();
        }
        return;
      }
      var context = new AudioContext();
      sorelloContext = context;
      context.onstatechange = function () {
        if (context.state === "interrupted") { sorelloLose(); }
        else if (!sorelloStopped && !sorelloHeld && context.state === "suspended") { context.resume(); }
      };
      if (context.state === "suspended") { context.resume(); }
      if (!sorelloHeld) { sorelloConnect(context, media); }
    }

    // Each chunk is posted, its sequence starting at 0, with whether the track's label names the iPhone as it stands
    // then (WebKit may rename it), as one of two fixed words; only by the current audio processing, so none after a hold
    // script, and none while an in-place switch is in flight so `audioGap` still bounds a stuck switch.
    function sorelloConnect(context, media) {
      if (context.state !== "running") { context.resume(); }
      sorelloDisconnect();
      var size = 4096;
      while (size / context.sampleRate > 0.25 && size > 256) { size = size / 2; }
      var source = context.createMediaStreamSource(media);
      var processor = context.createScriptProcessor(size, 1, 1);
      var sequence = 0;
      processor.onaudioprocess = function (event) {
        if (sorelloStopped || sorelloSwitching || sorelloProcessor !== processor) { return; }
        var active = sorelloMedia && sorelloMedia.getAudioTracks()[0];
        var mic = active && sorelloBuiltInLabel.test(active.label) ? "builtIn" : "other";
        sorelloPost({ kind: "audio", seq: sequence, rate: context.sampleRate, mic: mic,
                      pcm: sorelloEncode(event.inputBuffer.getChannelData(0)) });
        sequence += 1;
      };
      source.connect(processor);
      processor.connect(context.destination);
      sorelloSource = source;
      sorelloProcessor = processor;
    }

    function sorelloFailed() {
      if (!sorelloStopped) { sorelloPost({ kind: "failed" }); }
    }

    function sorelloAsk(deviceId) {
      var audio = { channelCount: 1, echoCancellation: false, noiseSuppression: false, autoGainControl: false };
      if (deviceId) { audio.deviceId = { exact: deviceId }; }
      return navigator.mediaDevices.getUserMedia({ audio: audio, video: false });
    }

    // iOS labels its own microphone "iPhone Microphone" (in English), naming the device as a word.
    var sorelloBuiltInLabel = /(^|[^A-Za-z])(iPhone|iPad)([^A-Za-z]|$)/;

    // WebKit names the first track from its list of inputs before iOS settles the route, then renames it.
    var sorelloSettleStep = 100;
    var sorelloSettleLimit = 1500;

    // Asking for the iPhone's microphone by its id makes WebKit request it as the preferred input.
    function sorelloSwitch(media, deviceId) {
      sorelloSwitching = true;
      if (sorelloSource) { sorelloSource.disconnect(); sorelloSource = null; }
      sorelloStopTracks(media);
      sorelloMedia = null;
      sorelloAsk(deviceId).then(function (next) {
        sorelloSwitching = false;
        sorelloStart(next);
      }, function () {
        if (sorelloStopped) { sorelloSwitching = false; return; }
        sorelloAsk(null).then(function (next) {
          sorelloSwitching = false;
          sorelloStart(next);
        }, function () {
          sorelloSwitching = false;
          sorelloFailed();
        });
      });
    }

    function sorelloSettle(media, track, deviceId, waited) {
      if (sorelloStopped || sorelloMedia !== media) { return; }
      if (track.readyState === "ended") {
        if (!sorelloContext) { sorelloStart(media); }
        return;
      }
      if (!sorelloBuiltInLabel.test(track.label)) { sorelloSwitch(media, deviceId); return; }
      if (waited >= sorelloSettleLimit) {
        if (!sorelloContext) { sorelloStart(media); }
        return;
      }
      setTimeout(function () {
        sorelloSettle(media, track, deviceId, waited + sorelloSettleStep);
      }, sorelloSettleStep);
    }

    // When recording now (`!sorelloHeld`) and the track already names the iPhone, recording starts at once while the
    // inputs are listed and the label is watched for a late rename, hot-swapping in place if WebKit renames it.
    function sorelloChoose(media) {
      if (sorelloStopped) { sorelloStopTracks(media); return; }
      var track = media.getAudioTracks()[0];
      if (!sorelloPreferBuiltIn || !track) { sorelloStart(media); return; }
      sorelloMedia = media;
      if (!sorelloHeld && sorelloBuiltInLabel.test(track.label)) { sorelloStart(media); }
      navigator.mediaDevices.enumerateDevices().then(function (devices) {
        if (sorelloStopped || sorelloMedia !== media) { return; }
        var inputs = devices.filter(function (device) { return device.kind === "audioinput" && device.deviceId; });
        var builtIn = inputs.filter(function (device) { return sorelloBuiltInLabel.test(device.label); });
        if (builtIn.length !== 1 || (inputs.length === 1 && sorelloBuiltInLabel.test(track.label))) {
          if (!sorelloContext) { sorelloStart(media); }
          return;
        }
        sorelloSettle(media, track, builtIn[0].deviceId, 0);
      }, function () {
        if (!sorelloStopped && !sorelloContext && sorelloMedia === media) { sorelloStart(media); }
      });
    }

    if (sorelloAutoStart) {
      sorelloStarted = true;
      sorelloAsk(null).then(sorelloChoose, sorelloFailed);
    }
    </script>
    </body>
    </html>
    """#
}
#endif
