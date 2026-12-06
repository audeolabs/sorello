import Foundation
import JavaScriptCore

/// Which input the keyboard's capture pages ask WebKit for (ARCHITECTURE.md, "In-keyboard dictation (experiment)",
/// Capture). Each page's own script runs in JavaScriptCore against a stand-in for `getUserMedia`, `enumerateDevices`,
/// Web Audio and the message handler, so the tests see the requests the page makes and the track it records from.
enum CapturePageMicrophoneTests {
    static var tests: [TestCase] {
        [
            ("pageFollowsTheChoice", testPageFollowsTheChoice),
            ("systemPageTakesTheInputIOSChooses", testSystemPageTakesTheInputIOSChooses),
            ("builtInPageSwitchesFromHeadphonesToTheIPhone", testBuiltInPageSwitchesFromHeadphonesToTheIPhone),
            ("builtInPageKeepsTheIPhoneWhenIOSChoseIt", testBuiltInPageKeepsTheIPhoneWhenIOSChoseIt),
            ("builtInPageRecordsAtOnceAndHotSwapsOnLateRename", testBuiltInPageRecordsAtOnceAndHotSwapsOnLateRename),
            ("builtInPageRecordsWhatItHasWithoutOneIPhoneInput", testBuiltInPageRecordsWhatItHasWithoutOneIPhoneInput),
            ("builtInPageAsksAgainWhenTheIPhoneIsRefused", testBuiltInPageAsksAgainWhenTheIPhoneIsRefused),
            ("builtInPageFailsWhenEveryRequestIsRefused", testBuiltInPageFailsWhenEveryRequestIsRefused),
            ("stopWhileChoosingRecordsNothing", testStopWhileChoosingRecordsNothing),
            ("stopWhileSettlingStopsWithoutSwitching", testStopWhileSettlingStopsWithoutSwitching),
            ("trackEndingWhileTheNameSettlesIsReported", testTrackEndingWhileTheNameSettlesIsReported),
            ("builtInPageReachesNothingOutsideIt", testBuiltInPageReachesNothingOutsideIt),
            ("heldPageSwitchesWithoutPosting", testHeldPageSwitchesWithoutPosting),
            ("heldPagePostsFromTheRecordScript", testHeldPagePostsFromTheRecordScript),
            ("heldPageStoppedBeforeTheTapPostsNothing", testHeldPageStoppedBeforeTheTapPostsNothing),
            ("heldPageResumesSuspendedAudioAtTheTap", testHeldPageResumesSuspendedAudioAtTheTap),
            ("heldPageReportsALostTrackAsEnded", testHeldPageReportsALostTrackAsEnded),
            ("holdScriptHoldsTheMicrophoneForTheNextTap", testHoldScriptHoldsTheMicrophoneForTheNextTap),
            ("holdScriptWhileSettlingHotSwapsWhileHeld", testHoldScriptWhileSettlingHotSwapsWhileHeld),
            ("standbyPageStartsNothingUntilScript", testStandbyPageStartsNothingUntilScript),
            ("heldPageReportsInterruptedOrMutedStateAtRecordScript", testHeldPageReportsInterruptedOrMutedStateAtRecordScript),
        ]
    }

    private static let iPhone = Device(id: "built-in", label: "iPhone Microphone")
    private static let headset = Device(id: "headset", label: "Headset Microphone")
    private static let usb = Device(id: "usb", label: "USB-C Headphones")
    private static let airPods = Device(id: "bluetooth", label: "Example AirPods")

    private static func testPageFollowsTheChoice() {
        TestSupport.expectEqual(CapturePage.page(useBuiltInMicrophone: true), CapturePage.builtInMicrophoneHTML)
        TestSupport.expectEqual(CapturePage.page(useBuiltInMicrophone: false), CapturePage.html)
        let pages = [CapturePage.html, CapturePage.builtInMicrophoneHTML, CapturePage.heldMicrophoneHTML, CapturePage.standbyHTML]
        TestSupport.expectEqual(Set(pages).count, 4)
    }

    private static func testSystemPageTakesTheInputIOSChooses() {
        let run = Run(page: CapturePage.html, devices: [iPhone, headset], systemChoice: headset)
        TestSupport.expectEqual(run.requestedDevices, [nil])
        TestSupport.expectEqual(run.recordingFrom, headset.label)
        TestSupport.expect(run.audioPosted, "the page posts no audio")
        // Each chunk says which microphone the page believes it records from, as a fixed word.
        TestSupport.expectEqual(run.audioMics, ["other"])
        TestSupport.expectEqual(Run(page: CapturePage.html, devices: [iPhone, headset], systemChoice: iPhone).audioMics,
                                ["builtIn"])
        // WebKit renames the track after recording began: the chunks follow the name, so the record keeps the corrected one.
        let renamed = Run(page: CapturePage.html, devices: [iPhone, airPods], systemChoice: iPhone,
                          renamed: (to: airPods.label, atMilliseconds: 300))
        TestSupport.expectEqual(renamed.audioMics, ["builtIn", "other"])
    }

    private static func testBuiltInPageSwitchesFromHeadphonesToTheIPhone() {
        for headphones in [headset, usb, airPods] {
            let run = Run(page: CapturePage.builtInMicrophoneHTML, devices: [headphones, iPhone], systemChoice: headphones)
            TestSupport.expectEqual(run.requestedDevices, [nil, iPhone.id])
            TestSupport.expectEqual(run.recordingFrom, iPhone.label)
            TestSupport.expectEqual(run.liveTracks, [iPhone.label])
            TestSupport.expect(run.audioPosted, "the page posts no audio after switching")
            TestSupport.expect(!run.postedText.contains(headphones.label) && !run.postedText.contains(iPhone.label),
                               "the page posted a device's label")
            TestSupport.expectEqual(run.audioMics, ["builtIn"])
        }
        // Another language's label still names the iPhone as a word.
        let french = Device(id: "built-in", label: "Micro de l’iPhone")
        let run = Run(page: CapturePage.builtInMicrophoneHTML, devices: [headset, french], systemChoice: headset)
        TestSupport.expectEqual(run.recordingFrom, french.label)
        let iPad = Device(id: "built-in", label: "iPad Microphone")
        TestSupport.expectEqual(Run(page: CapturePage.builtInMicrophoneHTML, devices: [usb, iPad], systemChoice: usb).recordingFrom,
                                iPad.label)
    }

    private static func testBuiltInPageKeepsTheIPhoneWhenIOSChoseIt() {
        // Only the iPhone listed: nothing else could be recording, so it records at once.
        let alone = Run(page: CapturePage.builtInMicrophoneHTML, devices: [iPhone], systemChoice: iPhone)
        TestSupport.expectEqual(alone.requestedDevices, [nil])
        TestSupport.expectEqual(alone.recordingFrom, iPhone.label)
        TestSupport.expectEqual(alone.recordingStartedAt, 0)
        // Headphones listed too: recording starts at once (no 1.5 s stall), while the label is still watched.
        let run = Run(page: CapturePage.builtInMicrophoneHTML, devices: [iPhone, headset], systemChoice: iPhone)
        TestSupport.expectEqual(run.requestedDevices, [nil])
        TestSupport.expectEqual(run.recordingFrom, iPhone.label)
        TestSupport.expectEqual(run.recordingStartedAt, 0)
        TestSupport.expect(run.audioPosted, "the page posts no audio")
        // Held (not recording yet): still waits out the 1.5 s settle window before making its audio context.
        let held = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, headset], systemChoice: iPhone)
        TestSupport.expectEqual(held.requestedDevices, [nil])
        TestSupport.expect((1500 ... 1600).contains(held.recordingStartedAt ?? -1),
                           "held context started at \(held.recordingStartedAt.map(String.init) ?? "never") ms, not at the 1.5 s limit")
        TestSupport.expect(!held.audioPosted, "the held page posted audio before the tap")
    }

    /// Seen on an iPhone with Bluetooth headphones: WebKit named the first track "iPhone Microphone" while iOS routed
    /// the headphones' microphone, and renamed it about 0.3 s after the grant. Active recording starts at once and
    /// hot-swaps onto the iPhone on the same audio context and processor once WebKit renames it, posting nothing while
    /// the switch itself runs so `audioGap` still bounds a stuck switch.
    private static func testBuiltInPageRecordsAtOnceAndHotSwapsOnLateRename() {
        for headphones in [airPods, headset] {
            let run = Run(page: CapturePage.builtInMicrophoneHTML, devices: [iPhone, headphones], systemChoice: iPhone,
                          renamed: (to: headphones.label, atMilliseconds: 300), switchDelayMilliseconds: 500)
            TestSupport.expectEqual(run.requestedDevices, [nil, iPhone.id])
            TestSupport.expectEqual(run.recordingFrom, iPhone.label)
            TestSupport.expectEqual(run.liveTracks, [iPhone.label])
            TestSupport.expectEqual(run.recordingStartedAt, 0)
            TestSupport.expect((run.firstAudioPostAt ?? .max) < 300,
                               "recording waited until \(run.firstAudioPostAt.map(String.init) ?? "never") ms instead of starting at once")
            TestSupport.expectEqual(run.processorsMade, 1)
            TestSupport.expectEqual(run.endedPosts, 0)
            // Nothing is posted during the switch (300...790 ms), and chunk sequence numbers stay continuous across it.
            let duringSwitch = run.audioPosts.filter { $0.at >= 300 && $0.at < 800 }
            TestSupport.expect(duringSwitch.isEmpty, "the page posted silence during hot-swap at \(duringSwitch.map(\.at)) ms")
            let afterSwitch = run.audioPosts.filter { $0.at >= 800 }
            TestSupport.expect(!afterSwitch.isEmpty, "the page posted no audio after hot-swap")
            TestSupport.expectEqual(run.audioPosts.map(\.seq), Array(0 ..< run.audioPosts.count))
            TestSupport.expectEqual(run.lastAudioMic, "builtIn")
            TestSupport.expect(!run.postedText.contains(headphones.label), "the page posted a device's label")
        }
        // A rename after the limit is not waited for.
        let late = Run(page: CapturePage.builtInMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                       renamed: (to: airPods.label, atMilliseconds: 2500))
        TestSupport.expectEqual(late.requestedDevices, [nil])
    }

    private static func testBuiltInPageRecordsWhatItHasWithoutOneIPhoneInput() {
        let none = Run(page: CapturePage.builtInMicrophoneHTML, devices: [usb], systemChoice: usb)
        TestSupport.expectEqual(none.requestedDevices, [nil])
        TestSupport.expectEqual(none.recordingFrom, usb.label)
        // Two inputs that name the iPhone: not knowing which, the page does not guess.
        let other = Device(id: "other", label: "iPhone Lavalier")
        let two = Run(page: CapturePage.builtInMicrophoneHTML, devices: [usb, iPhone, other], systemChoice: usb)
        TestSupport.expectEqual(two.requestedDevices, [nil])
        TestSupport.expectEqual(two.recordingFrom, usb.label)
        // A label that only contains the word does not name it.
        let lookalike = Device(id: "lookalike", label: "iPhoneDock Mic")
        TestSupport.expectEqual(Run(page: CapturePage.builtInMicrophoneHTML, devices: [usb, lookalike], systemChoice: usb)
            .requestedDevices, [nil])
    }

    private static func testBuiltInPageAsksAgainWhenTheIPhoneIsRefused() {
        let run = Run(page: CapturePage.builtInMicrophoneHTML, devices: [headset, iPhone], systemChoice: headset,
                      refused: [iPhone.id])
        TestSupport.expectEqual(run.requestedDevices, [nil, iPhone.id, nil])
        TestSupport.expectEqual(run.recordingFrom, headset.label)
        TestSupport.expectEqual(run.liveTracks, [headset.label])
        TestSupport.expect(!run.failed, "the page failed though the last request was granted")
    }

    private static func testBuiltInPageFailsWhenEveryRequestIsRefused() {
        let run = Run(page: CapturePage.builtInMicrophoneHTML, devices: [headset, iPhone], systemChoice: headset,
                      refused: [iPhone.id], refuseSystemAfterFirst: true)
        TestSupport.expectEqual(run.requestedDevices, [nil, iPhone.id, nil])
        TestSupport.expect(run.failed, "the page did not report the failure")
        TestSupport.expectEqual(run.liveTracks, [])
        TestSupport.expectEqual(run.recordingFrom, nil)
    }

    private static func testStopWhileChoosingRecordsNothing() {
        // Stopped while the inputs are listed: the first track stops and nothing more is asked for.
        let listing = Run(page: CapturePage.builtInMicrophoneHTML, devices: [headset, iPhone], systemChoice: headset,
                          stopAfterFirstGrant: true)
        TestSupport.expectEqual(listing.requestedDevices, [nil])
        TestSupport.expectEqual(listing.liveTracks, [])
        TestSupport.expectEqual(listing.recordingFrom, nil)
        TestSupport.expect(!listing.failed && !listing.audioPosted, "a stopped page posted")
    }

    private static func testStopWhileSettlingStopsWithoutSwitching() {
        // Held: stopping while settling posts nothing and never switches.
        let held = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                       renamed: (to: airPods.label, atMilliseconds: 600), stopAtMilliseconds: 300)
        TestSupport.expectEqual(held.requestedDevices, [nil])
        TestSupport.expectEqual(held.liveTracks, [])
        TestSupport.expectEqual(held.recordingFrom, nil)
        TestSupport.expect(!held.failed && !held.audioPosted, "a stopped held page posted")
        // Built-in: stopping at 300 ms tears down and never switches at 600 ms nor posts after the stop.
        let active = Run(page: CapturePage.builtInMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                         renamed: (to: airPods.label, atMilliseconds: 600), stopAtMilliseconds: 300)
        TestSupport.expectEqual(active.requestedDevices, [nil])
        TestSupport.expectEqual(active.liveTracks, [])
        TestSupport.expectEqual(active.recordingFrom, nil)
        TestSupport.expect(!active.audioPosts.contains { $0.at >= 300 }, "a stopped page posted after stop")
    }

    /// The same checks as `CapturePage.html`'s (`KeyboardDictationAudioTests`), and its posts carry only fixed kinds.
    private static func testBuiltInPageReachesNothingOutsideIt() {
        for page in [CapturePage.builtInMicrophoneHTML, CapturePage.heldMicrophoneHTML, CapturePage.standbyHTML] {
            checkReachesNothingOutside(page)
        }
        let standby = CapturePage.standbyHTML.lowercased()
        for script in [CapturePage.recordScript, CapturePage.holdScript, CapturePage.stopScript,
                       CapturePage.startBuiltInScript, CapturePage.startSystemScript, CapturePage.holdBuiltInScript] {
            let name = String(script.lowercased().prefix { $0 != "(" }) + "("
            TestSupport.expect(standby.contains("function " + name), "the page has no function for \(script)")
        }
    }

    private static func checkReachesNothingOutside(_ source: String) {
        let page = source.lowercased()
        let forbidden = [
            "fetch", "xmlhttprequest", "xhr", "websocket", "rtcpeerconnection", "rtcdatachannel", "eventsource", "beacon",
            "localstorage", "sessionstorage", "indexeddb", "caches", "cookie", "storage", "frame", "window", "open(",
            "worker", "import", "eval", "function(\"", "settimeout(\"", "://", "src=", "href", "url(", "<link", "<img",
            "<iframe", "<object", "<embed", "<form", "location", "history", "document.write", "navigator.sendbeacon",
            "postmessage(message, ", "parent", "opener", "srcdoc", "blob:", "data:",
        ]
        for name in forbidden {
            TestSupport.expect(!page.contains(name), "the built-in microphone page names \(name)")
        }
        TestSupport.expect(page.contains(#"content="default-src 'none'; script-src 'unsafe-inline'""#),
                           "the built-in microphone page's policy is not default-src 'none' with an inline script")
        TestSupport.expectEqual(page.components(separatedBy: "messagehandlers.").count, 2)
        TestSupport.expectEqual(page.components(separatedBy: "<script").count, 2)
        for constraint in ["echocancellation: false", "noisesuppression: false", "autogaincontrol: false", "channelcount: 1",
                           "video: false"] {
            TestSupport.expect(page.contains(constraint), "the built-in microphone page does not ask for \(constraint)")
        }
        // Every post is an object literal of a fixed kind: nothing read from a device can be posted.
        let posts = page.components(separatedBy: "sorellopost(").dropFirst()
        for post in posts where !post.hasPrefix("message)") {
            TestSupport.expect(post.hasPrefix("{ kind: \"audio\"") || post.hasPrefix("{ kind: \"ended\" }")
                || post.hasPrefix("{ kind: \"failed\" }"), "the page posts something other than its fixed kinds")
        }
    }

    /// Headphones disconnecting, or a call taking the microphone, while the page waits: Swift hears `ended`, once,
    /// and never switches afterwards.
    private static func testTrackEndingWhileTheNameSettlesIsReported() {
        let held = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                       endedAtMilliseconds: 300)
        TestSupport.expectEqual(held.requestedDevices, [nil])
        TestSupport.expectEqual(held.endedPosts, 1)
        TestSupport.expectEqual(held.recordingFrom, nil)
        TestSupport.expect(!held.audioPosted, "the held page recorded an ended track")
        let active = Run(page: CapturePage.builtInMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                         endedAtMilliseconds: 300)
        TestSupport.expectEqual(active.requestedDevices, [nil])
        TestSupport.expectEqual(active.endedPosts, 1)
        TestSupport.expectEqual(active.recordingFrom, nil)
    }

    /// The held page chooses the iPhone while the keyboard is up, and posts nothing until the tap.
    private static func testHeldPageSwitchesWithoutPosting() {
        for headphones in [airPods, headset] {
            let run = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, headphones], systemChoice: headphones)
            TestSupport.expectEqual(run.requestedDevices, [nil, iPhone.id])
            TestSupport.expectEqual(run.liveTracks, [iPhone.label])
            // Held, nothing processes the iPhone's track: no samples wait to be posted.
            TestSupport.expectEqual(run.recordingFrom, nil)
            TestSupport.expectEqual(run.processorsMade, 0)
            TestSupport.expect(!run.audioPosted, "the held page posted audio before the tap")
            TestSupport.expect(run.postedText == "[]", "the held page posted before the tap")
        }
        // A name WebKit corrects later is waited for, as on the built-in page.
        let renamed = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                          renamed: (to: airPods.label, atMilliseconds: 300))
        TestSupport.expectEqual(renamed.requestedDevices, [nil, iPhone.id])
        TestSupport.expect(!renamed.audioPosted, "the held page posted audio before the tap")
    }

    /// From the record script on, the page posts as a page that recorded from the tap: its first chunk is the first of
    /// the sequence, and none came from before.
    private static func testHeldPagePostsFromTheRecordScript() {
        let run = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                      recordAtMilliseconds: 2000)
        TestSupport.expectEqual(run.requestedDevices, [nil, iPhone.id])
        TestSupport.expectEqual(run.recordingFrom, iPhone.label)
        TestSupport.expect(run.audioPosted, "the held page posted no audio after the record script")
        TestSupport.expect((run.firstAudioPostAt ?? -1) >= 2000,
                           "the held page posted audio at \(run.firstAudioPostAt.map(String.init) ?? "never") ms, before the tap")
        TestSupport.expectEqual(run.firstAudioSequence, 0)
        // Its audio processing is made at the record script, so no buffer holds samples from before the tap.
        TestSupport.expectEqual(run.processorsMadeAt, [2000])
        // A record script while the held page is still settling "iPhone Microphone": starts recording at the tap (100 ms),
        // then hot-swaps to the iPhone at 300 ms without restarting the processor or breaking chunk sequence.
        let early = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                        renamed: (to: airPods.label, atMilliseconds: 300), recordAtMilliseconds: 100)
        TestSupport.expectEqual(early.requestedDevices, [nil, iPhone.id])
        TestSupport.expectEqual(early.recordingFrom, iPhone.label)
        TestSupport.expectEqual(early.processorsMadeAt, [100])
        TestSupport.expectEqual(early.firstAudioPostAt, 100)
        TestSupport.expectEqual(early.firstAudioSequence, 0)
        TestSupport.expectEqual(early.audioPosts.map(\.seq), Array(0 ..< early.audioPosts.count))
        TestSupport.expectEqual(early.endedPosts, 0)
        // Same when WebKit never renames the track: records at 100 ms instead of stalling until 1500 ms.
        let earlyStaysIPhone = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                                   recordAtMilliseconds: 100)
        TestSupport.expectEqual(earlyStaysIPhone.requestedDevices, [nil])
        TestSupport.expectEqual(earlyStaysIPhone.processorsMadeAt, [100])
        TestSupport.expectEqual(earlyStaysIPhone.firstAudioPostAt, 100)
        TestSupport.expectEqual(earlyStaysIPhone.firstAudioSequence, 0)
        // The other pages post from the start.
        let cold = Run(page: CapturePage.builtInMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods)
        TestSupport.expect((cold.firstAudioPostAt ?? .max) < 1000, "the built-in page waited for a record script")
    }

    private static func testHeldPageStoppedBeforeTheTapPostsNothing() {
        let run = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                      stopAtMilliseconds: 1500, recordAtMilliseconds: 2000)
        TestSupport.expectEqual(run.liveTracks, [])
        TestSupport.expectEqual(run.recordingFrom, nil)
        TestSupport.expect(!run.audioPosted && !run.failed, "a held page stopped before the tap posted")
    }

    /// An audio context that is not running at the tap is resumed, so the dictation hears the voice instead of waiting
    /// out the startup timeout.
    private static func testHeldPageResumesSuspendedAudioAtTheTap() {
        let run = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                      recordAtMilliseconds: 2000, contextStateChange: (to: "suspended", atMilliseconds: 1500))
        TestSupport.expectEqual(run.recordingFrom, iPhone.label)
        TestSupport.expect(run.audioPosted, "the held page posted no audio after its context was suspended")
        TestSupport.expect((run.firstAudioPostAt ?? -1) >= 2000, "the held page posted before the tap")
        TestSupport.expectEqual(run.endedPosts, 0)
    }

    /// Another app's audio, a call or Siri mutes the held track or interrupts its audio context, and WebKit does not
    /// bring it back: held, the page reports `ended` (so the keyboard lets go and the tap opens a new capture), and
    /// never records from it. A muted track found at the record script is reported too. While recording, a mute is
    /// left to the audio gap.
    private static func testHeldPageReportsALostTrackAsEnded() {
        let interrupted = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                              recordAtMilliseconds: 2000, contextStateChange: (to: "interrupted", atMilliseconds: 1500))
        let muted = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                        recordAtMilliseconds: 2000, muted: (announced: true, atMilliseconds: 1500))
        let mutedUnannounced = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                                   recordAtMilliseconds: 2000, muted: (announced: false, atMilliseconds: 1500))
        for (name, run) in [("interrupted", interrupted), ("muted", muted), ("muted unannounced", mutedUnannounced)] {
            TestSupport.expect(run.endedPosts >= 1, "a held page whose track was \(name) did not report it")
            TestSupport.expect(!run.audioPosted, "a held page whose track was \(name) recorded")
        }
        TestSupport.expect(interrupted.firstEndedAt.map { $0 < 2000 } == true, "the interruption was reported only at the tap")
        TestSupport.expect(muted.firstEndedAt.map { $0 < 2000 } == true, "the mute was reported only at the tap")
        // Given back to the hold after a dictation, the same.
        let givenBack = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                            recordAtMilliseconds: 1000, muted: (announced: true, atMilliseconds: 1600),
                            holdAtMilliseconds: 1450)
        TestSupport.expectEqual(givenBack.endedPosts, 1)
        // Recording, a mute is not reported.
        let recording = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                            recordAtMilliseconds: 1000, muted: (announced: true, atMilliseconds: 1500))
        TestSupport.expectEqual(recording.endedPosts, 0)
        let cold = Run(page: CapturePage.builtInMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                       muted: (announced: true, atMilliseconds: 1500))
        TestSupport.expectEqual(cold.endedPosts, 0)
    }

    /// The dictation that took the held page gives it back at its stop: the page posts nothing from the hold script on,
    /// not even from the audio processing it had, keeps the iPhone's track without asking again, and records afresh
    /// from the next record script, its chunks numbered from 0 with audio processing made then.
    private static func testHoldScriptHoldsTheMicrophoneForTheNextTap() {
        let run = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                      recordAtMilliseconds: 1000, holdAtMilliseconds: 1450, recordAgainAtMilliseconds: 2000)
        TestSupport.expectEqual(run.requestedDevices, [nil, iPhone.id])
        TestSupport.expectEqual(run.liveTracks, [iPhone.label])
        TestSupport.expectEqual(run.recordingFrom, iPhone.label)
        TestSupport.expectEqual(run.processorsMadeAt, [1000, 2000])
        let held = run.audioPosts.filter { $0.at >= 1450 && $0.at < 2000 }
        TestSupport.expect(held.isEmpty, "the page posted audio at \(held.map(\.at)) ms, between the hold script and the tap")
        let first = run.audioPosts.filter { $0.at < 1450 }
        let second = run.audioPosts.filter { $0.at >= 2000 }
        TestSupport.expect(!first.isEmpty && !second.isEmpty, "the page did not record for both dictations")
        TestSupport.expectEqual(first.map(\.seq), Array(0 ..< first.count))
        TestSupport.expectEqual(second.map(\.seq), Array(0 ..< second.count))
        TestSupport.expect(!run.failed && run.endedPosts == 0, "the page reported while held")
        // Without a hold script, the first dictation's processing keeps posting: the check above sees it.
        let unheld = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                         recordAtMilliseconds: 1000)
        TestSupport.expect(unheld.audioPosts.contains { $0.at >= 1450 && $0.at < 2000 }, "the harness delivers no audio")
        // A stopped page stays stopped.
        let stopped = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: airPods,
                          stopAtMilliseconds: 1200, recordAtMilliseconds: 1000, holdAtMilliseconds: 1450,
                          recordAgainAtMilliseconds: 2000)
        TestSupport.expectEqual(stopped.liveTracks, [])
        TestSupport.expect(!stopped.audioPosts.contains { $0.at >= 1200 }, "a stopped page posted")
    }

    /// A dictation started and stopped while the held page still watches its label: stopping disconnects processing,
    /// the late rename hot-swaps while held without posting, and the next tap records from the iPhone from seq 0.
    private static func testHoldScriptWhileSettlingHotSwapsWhileHeld() {
        let run = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                      renamed: (to: airPods.label, atMilliseconds: 300), recordAtMilliseconds: 100,
                      holdAtMilliseconds: 200, recordAgainAtMilliseconds: 2000)
        TestSupport.expectEqual(run.requestedDevices, [nil, iPhone.id])
        TestSupport.expectEqual(run.processorsMadeAt, [100, 2000])
        let between = run.audioPosts.filter { $0.at >= 200 && $0.at < 2000 }
        TestSupport.expect(between.isEmpty, "the page posted while held at \(between.map(\.at)) ms")
        let second = run.audioPosts.filter { $0.at >= 2000 }
        TestSupport.expect(!second.isEmpty, "the second dictation posted no audio")
        TestSupport.expectEqual(second.map(\.seq), Array(0 ..< second.count))
        TestSupport.expectEqual(run.recordingFrom, iPhone.label)
    }

    /// Standby loads the page without opening the microphone or creating an audio context, then starts built-in,
    /// system, or held capture on the fixed script.
    private static func testStandbyPageStartsNothingUntilScript() {
        let idle = Run(page: CapturePage.standbyHTML, devices: [iPhone, airPods], systemChoice: airPods)
        TestSupport.expectEqual(idle.requestedDevices, [])
        TestSupport.expectEqual(idle.liveTracks, [])
        TestSupport.expectEqual(idle.recordingStartedAt, nil)
        TestSupport.expect(!idle.audioPosted && !idle.failed && idle.endedPosts == 0, "standby touched capture while idle")

        let builtIn = Run(page: CapturePage.standbyHTML, devices: [iPhone, airPods], systemChoice: airPods,
                          scripts: [(CapturePage.startBuiltInScript, 500)])
        TestSupport.expectEqual(builtIn.requestedDevices, [nil, iPhone.id])
        TestSupport.expectEqual(builtIn.recordingFrom, iPhone.label)
        TestSupport.expect((builtIn.firstAudioPostAt ?? -1) >= 500, "standby posted before startBuiltInScript")
        TestSupport.expectEqual(builtIn.firstAudioSequence, 0)

        let system = Run(page: CapturePage.standbyHTML, devices: [iPhone, airPods], systemChoice: airPods,
                         scripts: [(CapturePage.startSystemScript, 500)])
        TestSupport.expectEqual(system.requestedDevices, [nil])
        TestSupport.expectEqual(system.recordingFrom, airPods.label)
        TestSupport.expect((system.firstAudioPostAt ?? -1) >= 500, "standby posted before startSystemScript")

        let promoted = Run(page: CapturePage.standbyHTML, devices: [iPhone, airPods], systemChoice: airPods,
                           scripts: [(CapturePage.holdBuiltInScript, 200), (CapturePage.recordScript, 1500)])
        TestSupport.expectEqual(promoted.requestedDevices, [nil, iPhone.id])
        TestSupport.expectEqual(promoted.recordingFrom, iPhone.label)
        TestSupport.expect((promoted.firstAudioPostAt ?? -1) >= 1500, "promoted hold posted before recordScript")
        TestSupport.expectEqual(promoted.firstAudioSequence, 0)
    }

    /// An interrupted context, a muted track (even before `AudioContext` exists), or an interrupted context while
    /// switching is reported directly as `ended` at `sorelloRecord`, never swallowed or recorded as silence.
    private static func testHeldPageReportsInterruptedOrMutedStateAtRecordScript() {
        let interruptedDuringRecording = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods],
                                             systemChoice: airPods, recordAtMilliseconds: 500,
                                             contextStateChange: (to: "interrupted", atMilliseconds: 800),
                                             holdAtMilliseconds: 1000, recordAgainAtMilliseconds: 1500)
        TestSupport.expect(interruptedDuringRecording.endedPosts >= 1,
                           "an interrupted context carried into hold was not reported at the next tap")
        TestSupport.expect(!interruptedDuringRecording.audioPosts.contains { $0.at >= 1500 },
                           "recording started on an interrupted context")

        // A muted track before AudioContext exists is still reported as ended (so Swift retries fresh).
        let mutedWhileSettling = Run(page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
                                     recordAtMilliseconds: 200, muted: (announced: false, atMilliseconds: 100))
        TestSupport.expect(mutedWhileSettling.endedPosts >= 1, "a muted track while settling was not reported")
        TestSupport.expect(!mutedWhileSettling.audioPosted, "a muted track while settling recorded silence")

        // Interrupted context while a hot-swap is in flight: a tap must still report `ended`, never hang until timeout.
        let tappedWhileSwitchingInterrupted = Run(
            page: CapturePage.heldMicrophoneHTML, devices: [iPhone, airPods], systemChoice: iPhone,
            renamed: (to: airPods.label, atMilliseconds: 300), recordAtMilliseconds: 100,
            contextStateChange: (to: "interrupted", atMilliseconds: 400), holdAtMilliseconds: 200,
            recordAgainAtMilliseconds: 500, switchDelayMilliseconds: 500)
        TestSupport.expect(tappedWhileSwitchingInterrupted.endedPosts >= 1,
                           "a tap on an interrupted context while switching was swallowed")
        TestSupport.expect(!tappedWhileSwitchingInterrupted.audioPosts.contains { $0.at >= 500 },
                           "recording started after interrupted tap while switching")
    }

    // MARK: Running a page

    struct Device {
        var id: String
        var label: String
    }

    /// One page's script, run to rest against the stand-ins, with one audio callback delivered to what it records.
    private struct Run {
        var requestedDevices: [String?] = []
        var recordingFrom: String?
        var liveTracks: [String] = []
        var audioPosted = false
        var failed = false
        var postedText = ""
        /// Milliseconds of the harness's clock when the page made its audio context, nil if it never did.
        var recordingStartedAt: Int?
        var endedPosts = 0
        /// Milliseconds of the harness's clock at the first audio post, and that post's sequence number.
        var firstAudioPostAt: Int?
        var firstAudioSequence: Int?
        /// Milliseconds of the harness's clock at which the page made each audio processor.
        var processorsMadeAt: [Int] = []
        var processorsMade: Int { processorsMadeAt.count }
        /// The distinct `mic` words of the audio posts.
        var audioMics: [String] = []
        /// The last `mic` word posted.
        var lastAudioMic: String?
        /// Buffer sizes passed to `createScriptProcessor`.
        var processorSizes: [Int] = []
        /// Milliseconds of the harness's clock at the first `ended` post.
        var firstEndedAt: Int?
        /// Each audio post: the harness's clock then, in milliseconds, and its sequence number.
        var audioPosts: [(at: Int, seq: Int)] = []

        /// `renamed`: WebKit renames the first track that long after the page starts. `stopAtMilliseconds`: Swift
        /// stops the page then.
        init(page: String, devices: [Device], systemChoice: Device, refused: Set<String> = [],
             refuseSystemAfterFirst: Bool = false, stopAfterFirstGrant: Bool = false,
             renamed: (to: String, atMilliseconds: Int)? = nil, stopAtMilliseconds: Int? = nil,
             endedAtMilliseconds: Int? = nil, recordAtMilliseconds: Int? = nil,
             contextStateChange: (to: String, atMilliseconds: Int)? = nil,
             muted: (announced: Bool, atMilliseconds: Int)? = nil, holdAtMilliseconds: Int? = nil,
             recordAgainAtMilliseconds: Int? = nil, scripts: [(String, Int)] = [], sampleRate: Int = 48_000,
             switchDelayMilliseconds: Int = 0) {
            guard let context = JSContext() else {
                TestSupport.expect(false, "JavaScriptCore made no context")
                return
            }
            var exception: String?
            context.exceptionHandler = { _, value in exception = value?.toString() }
            let config: [String: Any] = [
                "devices": devices.map { ["kind": "audioinput", "deviceId": $0.id, "label": $0.label] },
                "systemLabel": systemChoice.label,
                "refused": Array(refused),
                "refuseSystemAfterFirst": refuseSystemAfterFirst,
                "stopAfterFirstGrant": stopAfterFirstGrant,
                "renameTo": renamed?.to ?? NSNull(),
                "renameAt": renamed?.atMilliseconds ?? NSNull(),
                "stopAt": stopAtMilliseconds ?? NSNull(),
                "endAt": endedAtMilliseconds ?? NSNull(),
                "recordAt": [recordAtMilliseconds, recordAgainAtMilliseconds].compactMap { $0 },
                "holdAt": holdAtMilliseconds ?? NSNull(),
                "contextStateTo": contextStateChange?.to ?? NSNull(),
                "contextStateAt": contextStateChange?.atMilliseconds ?? NSNull(),
                "muteAnnounced": muted?.announced ?? false,
                "muteAt": muted?.atMilliseconds ?? NSNull(),
                "sampleRate": sampleRate,
                "switchDelay": switchDelayMilliseconds,
            ]
            context.setObject(config, forKeyedSubscript: "harnessConfig" as NSString)
            context.evaluateScript(Self.standIns)
            context.evaluateScript(Self.script(of: page))
            // Promise jobs run as each evaluation ends. Each tick moves the clock 10 ms; 3 s settles every chain.
            for step in 1 ... 300 {
                let now = step * 10
                for (source, at) in scripts where at == now { context.evaluateScript(source) }
                context.evaluateScript("harnessTick();")
            }
            context.evaluateScript("harnessDeliverAudio();")
            if let exception { TestSupport.expect(false, "the page threw: \(exception)") }
            let result = context.evaluateScript("JSON.stringify(harnessResult())")?.toString() ?? "{}"
            guard let data = result.data(using: .utf8),
                  let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                TestSupport.expect(false, "the harness gave no result")
                return
            }
            requestedDevices = (object["requests"] as? [Any] ?? []).map { $0 as? String }
            recordingFrom = object["recordingFrom"] as? String
            liveTracks = object["liveTracks"] as? [String] ?? []
            let posts = object["posts"] as? [[String: Any]] ?? []
            audioPosted = posts.contains { $0["kind"] as? String == "audio" }
            failed = posts.contains { $0["kind"] as? String == "failed" }
            postedText = object["postedText"] as? String ?? ""
            recordingStartedAt = object["startedAt"] as? Int
            endedPosts = posts.filter { $0["kind"] as? String == "ended" }.count
            firstAudioPostAt = object["firstAudioAt"] as? Int
            firstAudioSequence = object["firstAudioSeq"] as? Int
            processorsMadeAt = object["processorsMadeAt"] as? [Int] ?? []
            processorSizes = object["processorSizes"] as? [Int] ?? []
            audioMics = object["audioMics"] as? [String] ?? []
            lastAudioMic = object["lastAudioMic"] as? String
            firstEndedAt = object["firstEndedAt"] as? Int
            audioPosts = (object["audioPosts"] as? [[String: Int]] ?? []).map { (at: $0["at"] ?? -1, seq: $0["seq"] ?? -1) }
        }

        private static func script(of page: String) -> String {
            guard let start = page.range(of: "<script>"), let end = page.range(of: "</script>") else {
                TestSupport.expect(false, "the page has no script")
                return ""
            }
            return String(page[start.upperBound ..< end.lowerBound])
        }

        private static let standIns = #"""
        var harnessRequests = [];
        var harnessTracks = [];
        var harnessPosts = [];
        var harnessContexts = [];
        var harnessNow = 0;
        var harnessTimers = [];
        var harnessStartedAt = null;

        function setTimeout(callback, delay) {
          harnessTimers.push({ at: harnessNow + delay, callback: callback });
        }

        function harnessStream(label) {
          var track = { label: label, readyState: "live", stopped: false, onended: null, muted: false, onmute: null,
                        stop: function () { this.stopped = true; this.readyState = "ended"; } };
          harnessTracks.push(track);
          var stream = { getTracks: function () { return [track]; }, getAudioTracks: function () { return [track]; } };
          return stream;
        }

        var navigator = { mediaDevices: {
          getUserMedia: function (constraints) {
            var audio = constraints.audio || {};
            var exact = audio.deviceId && audio.deviceId.exact;
            harnessRequests.push(exact || null);
            if (exact) {
              if (harnessConfig.refused.indexOf(exact) >= 0) { return Promise.reject(new Error("refused")); }
              var device = harnessConfig.devices.filter(function (d) { return d.deviceId === exact; })[0];
              if (!device) { return Promise.reject(new Error("no such device")); }
              if (harnessConfig.switchDelay > 0) {
                return new Promise(function (resolve) {
                  setTimeout(function () { resolve(harnessStream(device.label)); }, harnessConfig.switchDelay);
                });
              }
              return Promise.resolve(harnessStream(device.label));
            }
            if (harnessConfig.refuseSystemAfterFirst && harnessRequests.length > 1) {
              return Promise.reject(new Error("refused"));
            }
            return Promise.resolve(harnessStream(harnessConfig.systemLabel));
          },
          enumerateDevices: function () {
            if (harnessConfig.stopAfterFirstGrant) { sorelloStop(); }
            return Promise.resolve(harnessConfig.devices.slice());
          }
        } };

        var harnessFirstAudioAt = null;
        var harnessFirstAudioSeq = null;
        var harnessAudioPosts = [];
        var harnessFirstEndedAt = null;
        var webkit = { messageHandlers: { sorelloCapture: { postMessage: function (message) {
          if (message.kind === "ended" && harnessFirstEndedAt === null) { harnessFirstEndedAt = harnessNow; }
          if (message.kind === "audio") { harnessAudioPosts.push({ at: harnessNow, seq: message.seq }); }
          if (message.kind === "audio" && harnessFirstAudioAt === null) {
            harnessFirstAudioAt = harnessNow;
            harnessFirstAudioSeq = message.seq;
          }
          harnessPosts.push(message);
        } } } };

        function AudioContext() {
          this.sampleRate = harnessConfig.sampleRate || 48000;
          this.state = "running";
          this.destination = {};
          this.source = null;
          this.processor = null;
          this.closed = false;
          this.onstatechange = null;
          harnessContexts.push(this);
          if (harnessStartedAt === null) { harnessStartedAt = harnessNow; }
        }
        AudioContext.prototype.createMediaStreamSource = function (media) {
          this.source = { media: media, connect: function () {}, disconnect: function () {} };
          return this.source;
        };
        var harnessProcessorsMadeAt = [];
        var harnessProcessorSizes = [];
        // Every processor a context made, connected or not: a disconnected one may still be called once.
        AudioContext.prototype.createScriptProcessor = function (size) {
          harnessProcessorsMadeAt.push(harnessNow);
          harnessProcessorSizes.push(size);
          this.processor = { onaudioprocess: null, connect: function () {}, disconnect: function () {} };
          this.processors = (this.processors || []).concat([this.processor]);
          return this.processor;
        };
        AudioContext.prototype.resume = function () { this.state = "running"; };
        AudioContext.prototype.close = function () { this.closed = true; };

        // A browser's; JavaScriptCore has none. The encoding is `KeyboardDictationAudioTests`' concern.
        function btoa(text) { return "AAAA"; }

        function harnessTick() {
          harnessNow += 10;
          if (harnessConfig.renameAt !== null && harnessNow === harnessConfig.renameAt && harnessTracks.length > 0) {
            harnessTracks[0].label = harnessConfig.renameTo;
          }
          if (harnessConfig.stopAt !== null && harnessNow === harnessConfig.stopAt) { sorelloStop(); }
          if (harnessConfig.contextStateAt !== null && harnessNow === harnessConfig.contextStateAt) {
            harnessContexts.forEach(function (c) {
              c.state = harnessConfig.contextStateTo;
              if (c.onstatechange) { c.onstatechange(); }
            });
          }
          // The live track: WebKit mutes it, announcing it with a mute event or not.
          if (harnessConfig.muteAt !== null && harnessNow === harnessConfig.muteAt) {
            harnessTracks.filter(function (t) { return !t.stopped; }).forEach(function (t) {
              t.muted = true;
              if (harnessConfig.muteAnnounced && t.onmute) { t.onmute(); }
            });
          }
          if (harnessConfig.recordAt.indexOf(harnessNow) >= 0) { sorelloRecord(); }
          if (harnessConfig.holdAt !== null && harnessNow === harnessConfig.holdAt) { sorelloHold(); }
          if (harnessConfig.endAt !== null && harnessNow === harnessConfig.endAt && harnessTracks.length > 0) {
            var ending = harnessTracks[0];
            ending.readyState = "ended";
            ending.stopped = true;
            if (ending.onended) { ending.onended(); }
          }
          var due = harnessTimers.filter(function (t) { return t.at <= harnessNow; });
          harnessTimers = harnessTimers.filter(function (t) { return t.at > harnessNow; });
          due.forEach(function (t) { t.callback(); });
          // A buffer of audio every 100 ms to whatever records.
          if (harnessNow % 100 === 0) { harnessDeliverAudio(); }
        }

        function harnessLive() {
          return harnessContexts.filter(function (c) { return !c.closed && c.source; });
        }

        function harnessDeliverAudio() {
          harnessLive().forEach(function (c) {
            // Only a running context renders.
            if (c.state !== "running") { return; }
            (c.processors || []).forEach(function (processor) {
              if (!processor.onaudioprocess) { return; }
              var samples = new Float32Array(256);
              processor.onaudioprocess({ inputBuffer: { getChannelData: function () { return samples; } } });
            });
          });
        }

        function harnessResult() {
          var live = harnessLive();
          var recordingFrom = null;
          if (live.length === 1) {
            var track = live[0].source.media.getAudioTracks()[0];
            if (!track.stopped) { recordingFrom = track.label; }
          }
          return {
            requests: harnessRequests,
            recordingFrom: recordingFrom,
            liveTracks: harnessTracks.filter(function (t) { return !t.stopped; }).map(function (t) { return t.label; }),
            posts: harnessPosts.map(function (p) { return { kind: p.kind }; }),
            postedText: JSON.stringify(harnessPosts),
            startedAt: harnessStartedAt,
            firstAudioAt: harnessFirstAudioAt,
            firstAudioSeq: harnessFirstAudioSeq,
            processorsMadeAt: harnessProcessorsMadeAt,
            processorSizes: harnessProcessorSizes,
            audioPosts: harnessAudioPosts,
            firstEndedAt: harnessFirstEndedAt,
            audioMics: harnessPosts.filter(function (p) { return p.kind === "audio"; })
              .map(function (p) { return p.mic; })
              .filter(function (m, i, all) { return all.indexOf(m) === i; }),
            lastAudioMic: (function () {
              var all = harnessPosts.filter(function (p) { return p.kind === "audio"; });
              return all.length > 0 ? all[all.length - 1].mic : null;
            })()
          };
        }
        """#
    }
}
