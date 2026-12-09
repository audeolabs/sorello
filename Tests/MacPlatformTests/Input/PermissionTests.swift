@preconcurrency import AVFoundation
import AppKit
import CoreGraphics
import DictationCore
import Foundation
@testable import MacPlatform
import Synchronization
import Testing

@Suite("Privacy permission words and links")
struct PrivacyPermissionTests {
    @Test("Accessibility's pane is renamed on macOS 27")
    func titles() {
        #expect(PrivacyPermission.accessibility.settingsTitle(macOSMajorVersion: 26) == "Accessibility")
        #expect(PrivacyPermission.accessibility.settingsTitle(macOSMajorVersion: 27) == "Device Control and Data Access")
        #expect(PrivacyPermission.microphone.settingsTitle(macOSMajorVersion: 27) == "Microphone")
    }

    @Test("Instructions name the pane for the version")
    func instructions() {
        #expect(PrivacyPermission.accessibility.enableInstructions(appName: "Synthetic Dictation", macOSMajorVersion: 27)
                == "Go to System Settings > Privacy & Security > Device Control and Data Access and enable Synthetic Dictation.")
        #expect(PrivacyPermission.accessibility.enableInstructions(appName: "Synthetic Dictation", macOSMajorVersion: 26)
                == "Go to System Settings > Privacy & Security > Accessibility and enable Synthetic Dictation.")
    }

    @Test("Each permission opens its own pane")
    func urls() {
        for (permission, anchor) in [(PrivacyPermission.microphone, "Privacy_Microphone"),
                                     (.accessibility, "Privacy_Accessibility")] {
            #expect(permission.settingsURL.scheme == "x-apple.systempreferences")
            // Foundation versions differ in whether an opaque custom-scheme URL exposes a query; Settings
            // receives the whole serialized URL.
            #expect(permission.settingsURL.absoluteString
                    == "x-apple.systempreferences:com.apple.preference.security?\(anchor)")
        }
    }

    @Test("Only Accessibility's list takes a dragged app")
    func draggable() {
        #expect(PrivacyPermission.accessibility.acceptsDraggedApp)
        #expect(!PrivacyPermission.microphone.acceptsDraggedApp)
    }

    @Test("Alerts explain what is missing and how to grant it")
    func alerts() {
        #expect(PrivacyPermission.microphone.alertText(appName: "Synthetic Dictation", macOSMajorVersion: 27)
                == PermissionAlertText(
                    title: "Microphone Permission Required",
                    message: "Synthetic Dictation cannot record audio without Microphone access.\n\nGo to System Settings > Privacy & Security > Microphone and enable Synthetic Dictation.",
                    symbolName: "mic.fill"))
        for (version, pane) in [(26, "Accessibility"), (27, "Device Control and Data Access")] {
            #expect(PrivacyPermission.accessibility.alertText(appName: "Synthetic Dictation", macOSMajorVersion: version)
                    == PermissionAlertText(
                        title: "\(pane) Permission Required",
                        message: "Synthetic Dictation needs this access for global shortcuts and pasting transcribed text.\n\nGo to System Settings > Privacy & Security > \(pane) and enable Synthetic Dictation.\n\nIf the app is already enabled but access is still missing, remove its entry with −, add this copy with +, and enable it again.",
                        symbolName: "exclamationmark.triangle.fill"))
        }
    }
}

@Suite("Microphone permission")
struct MicrophonePermissionTests {
    private final class Asked: Sendable {
        let count = Mutex(0)
    }

    @Test("The system's status maps to the session's access", arguments: [
        (AVAuthorizationStatus.authorized, MicrophoneAccess.granted), (.notDetermined, .unknown), (.denied, .denied),
        (.restricted, .denied),
    ])
    func mapping(status: AVAuthorizationStatus, access: MicrophoneAccess) {
        #expect(MicrophonePermission(status: { status }, ask: { true }).current() == access)
    }

    @Test("request asks only while access is undecided")
    func requestOnlyWhenUnknown() async {
        let asked = Asked()
        for (status, answer, expected) in [(AVAuthorizationStatus.notDetermined, true, MicrophoneAccess.granted),
                                           (.notDetermined, false, .denied), (.denied, true, .denied),
                                           (.authorized, false, .granted)] {
            let permission = MicrophonePermission(status: { status }, ask: {
                asked.count.withLock { $0 += 1 }
                return answer
            })
            #expect(await permission.request() == expected)
        }
        #expect(asked.count.withLock { $0 } == 2)
    }

    @Test("Reading the real status never prompts")
    func realStatus() {
        _ = MicrophonePermission().current()
    }
}

@Suite("Accessibility permission")
struct AccessibilityPermissionTests {
    private final class Trust: Sendable {
        let value = Mutex(false)
        let reads = Mutex(0)
        func read() -> Bool {
            reads.withLock { $0 += 1 }
            return value.withLock { $0 }
        }
    }

    @Test("changes reports the trust now, then only changes, polled while someone listens")
    func changes() async {
        let clock = TestClock()
        let trust = Trust()
        let permission = AccessibilityPermission(clock: clock, isTrusted: { trust.read() },
                                                 observeWakeups: { _ in {} })
        #expect(permission.isTrusted == false)
        var iterator: AsyncStream<Bool>.Iterator? = permission.changes().makeAsyncIterator()
        #expect(await iterator?.next() == false)
        await clock.waitForSleepers()
        clock.advance(by: AccessibilityPermission.pollInterval)
        await clock.waitForSleepers()
        trust.value.withLock { $0 = true }
        clock.advance(by: AccessibilityPermission.pollInterval)
        #expect(await iterator?.next() == true)
        // Once granted, polling stops completely so App Nap can engage even while the stream stays open.
        for _ in 0..<1_000 where clock.sleeperCount > 0 { try? await Task.sleep(for: .milliseconds(1)) }
        #expect(clock.sleeperCount == 0, "polling stops once Accessibility is granted")
        iterator = nil
        for _ in 0..<1_000 where clock.sleeperCount > 0 { try? await Task.sleep(for: .milliseconds(1)) }
        #expect(clock.sleeperCount == 0, "polling stops when nobody listens")
    }

    @Test("Trusted at launch schedules no timer, and notification wakes detect revocation and resume polling")
    func stopsPollingWhenTrustedAndWakesOnNotifications() async {
        let clock = TestClock()
        let trust = Trust()
        trust.value.withLock { $0 = true }
        let notifier = Mutex<(@Sendable (AccessibilityPermission.WakeReason) -> Void)?>(nil)
        let stopped = Mutex(0)
        let permission = AccessibilityPermission(clock: clock, isTrusted: { trust.read() }, observeWakeups: { notify in
            notifier.withLock { $0 = notify }
            return { stopped.withLock { $0 += 1 } }
        })
        var iterator: AsyncStream<Bool>.Iterator? = permission.changes().makeAsyncIterator()
        #expect(await iterator?.next() == true)
        for _ in 0..<50 { await Task.yield() }
        #expect(clock.sleeperCount == 0, "no periodic timer when already trusted")

        // Distributed notification arrives slightly before AXIsProcessTrusted() flips to false.
        let notify = notifier.withLock { $0 }
        notify?(.distributed)
        await clock.waitForSleepers()
        trust.value.withLock { $0 = false }
        clock.advance(by: AccessibilityPermission.notificationSettleDelay)
        #expect(await iterator?.next() == false)
        // Back to untrusted: polling resumes until granted again.
        await clock.waitForSleepers()
        #expect(clock.sleeperCount == 1)

        // App activation wakes immediately while untrusted.
        trust.value.withLock { $0 = true }
        notify?(.active)
        #expect(await iterator?.next() == true)
        for _ in 0..<1_000 where clock.sleeperCount > 0 { try? await Task.sleep(for: .milliseconds(1)) }
        #expect(clock.sleeperCount == 0)

        iterator = nil
        for _ in 0..<1_000 where stopped.withLock({ $0 }) == 0 { try? await Task.sleep(for: .milliseconds(1)) }
        #expect(stopped.withLock { $0 } >= 1)
    }

    @Test("Real distributed notification delivery wakes changes() with deliverImmediately")
    func realDistributedNotificationWakesChanges() async {
        let clock = TestClock()
        let trust = Trust()
        trust.value.withLock { $0 = true }
        let name = Notification.Name("com.audeolabs.sorello.test.accessibility.\(UUID().uuidString)")
        let permission = AccessibilityPermission(
            clock: clock,
            isTrusted: { trust.read() },
            observeWakeups: AccessibilityPermission.systemWakeups(notificationName: name))
        let stream = permission.changes()
        let received = Mutex<[Bool]>([])
        let consumer = Task {
            for await value in stream {
                let count = received.withLock { list -> Int in
                    list.append(value)
                    return list.count
                }
                if count >= 2 { break }
            }
        }
        defer { consumer.cancel() }

        for _ in 0..<2_000 where received.withLock({ $0.count }) < 1 {
            try? await Task.sleep(for: .milliseconds(1))
        }
        #expect(received.withLock { $0 } == [true])
        for _ in 0..<50 { await Task.yield() }
        #expect(clock.sleeperCount == 0)

        trust.value.withLock { $0 = false }
        DistributedNotificationCenter.default().postNotificationName(name, object: nil, userInfo: nil,
                                                                     deliverImmediately: true)
        for _ in 0..<2_000 where received.withLock({ $0.count }) < 2 {
            try? await Task.sleep(for: .milliseconds(1))
        }
        #expect(received.withLock { $0 } == [true, false])
    }

    @Test("recheck() wakes a trusted stream so a missed revocation resumes untrusted polling")
    func recheckWakesTrustedStreamAndResumesPolling() async {
        let clock = TestClock()
        let trust = Trust()
        trust.value.withLock { $0 = true }
        let permission = AccessibilityPermission(clock: clock, isTrusted: { trust.read() },
                                                 observeWakeups: { _ in {} })
        var iterator: AsyncStream<Bool>.Iterator? = permission.changes().makeAsyncIterator()
        #expect(await iterator?.next() == true)
        for _ in 0..<50 { await Task.yield() }
        #expect(clock.sleeperCount == 0)

        // Trust revoked without a notification; on-demand recheck() wakes the stream and resumes polling.
        trust.value.withLock { $0 = false }
        permission.recheck()
        #expect(await iterator?.next() == false)
        await clock.waitForSleepers()
        #expect(clock.sleeperCount == 1)

        // Subsequent grant is then picked up by the resumed poll.
        trust.value.withLock { $0 = true }
        clock.advance(by: AccessibilityPermission.pollInterval)
        #expect(await iterator?.next() == true)
        iterator = nil
    }

    @Test("Reading the real trust never prompts")
    func realTrust() {
        _ = AccessibilityPermission().isTrusted
    }
}

/// The card's panels as `PermissionPanel` makes them, built and never put on screen.
@MainActor
@Suite("Drag card panels")
struct PermissionPanelWindowTests {
    @Test("Hiding Sorello leaves the card and its flight where they are")
    func hidingLeavesTheCardUp() {
        _ = NSApplication.shared
        for level in [NSWindow.Level.floating, NSWindow.Level(rawValue: NSWindow.Level.floating.rawValue + 1)] {
            let panel = PermissionPanel.OverlayPanel(frame: CGRect(x: 0, y: 0, width: 40, height: 40), level: level)
            #expect(!panel.canHide)
            #expect(!panel.isVisible)
        }
    }

    @Test("A card cancelled before it starts finishes once, without a grant, with nothing on screen")
    func cancelBeforeStart() {
        _ = NSApplication.shared
        let style = PermissionCardStyle(ink: .init(red: 1, green: 1, blue: 1), secondaryInkAlpha: 0.6,
                                        surface: .init(red: 0, green: 0, blue: 0), row: .init(red: 0, green: 0, blue: 0),
                                        edge: .init(red: 0, green: 0, blue: 0), done: .init(red: 0, green: 1, blue: 0))
        let controller = PermissionPanel.Controller(source: nil, style: style, appName: "Synthetic Dictation")
        var finishes: [Bool] = []
        controller.onFinish = { finishes.append($0) }
        controller.cancel()
        controller.cancel()
        #expect(finishes == [false])
        #expect(!NSApp.windows.contains { $0 is PermissionPanel.OverlayPanel && $0.isVisible })
    }
}

@Suite("Drag card geometry")
struct PermissionPanelTests {
    @Test("The app row matches the Privacy list's column, within 320 to 640 pt")
    func layout() {
        #expect(PermissionPanel.Layout(settingsWidth: 740).rowWidth == 468)
        #expect(PermissionPanel.Layout(settingsWidth: 500).rowWidth == 320)
        #expect(PermissionPanel.Layout(settingsWidth: 1200).rowWidth == 640)
        #expect(PermissionPanel.Layout(settingsWidth: 740).cardSize == CGSize(width: 532, height: 95))
    }

    /// AppKit coordinates (origin bottom-left) on a 2560 x 1440 screen with a 30 pt menu bar.
    @Test("The card docks below, inside, beside or clamped, in that order")
    func dockPlacement() {
        let screen = CGRect(x: 0, y: 0, width: 2560, height: 1410)
        let cases: [(String, CGRect, CGRect, PermissionPanel.Dock)] = [
            ("room below", CGRect(x: 1640, y: 320, width: 740, height: 820), screen, .below),
            ("no room below", CGRect(x: 1640, y: 100, width: 740, height: 820), screen, .inside),
            ("short window, no room", CGRect(x: 1000, y: 60, width: 740, height: 300), screen, .right),
            ("short, at the right edge", CGRect(x: 1820, y: 60, width: 740, height: 300), screen, .left),
            ("lower 30% off the screen", CGRect(x: 1640, y: -200, width: 740, height: 820), screen, .left),
            ("small screen", CGRect(x: 0, y: 0, width: 740, height: 600), CGRect(x: 0, y: 0, width: 740, height: 600),
             .inside),
            ("window fills a tiny screen", CGRect(x: 0, y: 0, width: 740, height: 300),
             CGRect(x: 0, y: 0, width: 740, height: 300), .clamped),
        ]
        for (name, settings, visible, expected) in cases {
            let layout = PermissionPanel.Layout(settingsWidth: settings.width)
            let plan = PermissionPanel.dock(settings: settings, visible: visible, layout: layout)
            #expect(plan.dock == expected, "\(name)")
            #expect(plan.frame.size == layout.cardSize)
        }
        let layout = PermissionPanel.Layout(settingsWidth: 740)
        let below = PermissionPanel.dock(settings: CGRect(x: 1640, y: 320, width: 740, height: 820), visible: screen,
                                         layout: layout)
        #expect(below.frame == CGRect(x: 1840, y: 215, width: 532, height: 95), "10 pt under, on the list's column")
        let inside = PermissionPanel.dock(settings: CGRect(x: 1640, y: 100, width: 740, height: 820), visible: screen,
                                          layout: layout)
        #expect(inside.frame == CGRect(x: 1840, y: 120, width: 532, height: 95), "20 pt above the bottom edge")
    }

    @Test("Window-server and AppKit coordinates convert both ways")
    func coordinates() {
        let quartz = CGRect(x: 10, y: 20, width: 100, height: 50)
        let appKit = PermissionPanel.appKit(fromQuartz: quartz, primaryHeight: 1000)
        #expect(appKit == CGRect(x: 10, y: 930, width: 100, height: 50))
        #expect(PermissionPanel.quartz(fromAppKit: appKit, primaryHeight: 1000) == quartz)
    }

    @Test("The flight's spring settles without overshoot; a bouncy one overshoots")
    func spring() {
        let spring = PermissionPanel.Spring(duration: 0.85, bounce: 0)
        #expect(spring.value(0) == 0)
        #expect(spring.value(-1) == 0)
        #expect(abs(spring.value(spring.settleTime) - 1) < 0.001)
        var previous = 0.0
        for step in 1...100 {
            let value = spring.value(spring.settleTime * Double(step) / 100)
            #expect(value >= previous && value <= 1)
            previous = value
        }
        let bouncy = PermissionPanel.Spring(duration: 0.5, bounce: 0.3)
        #expect((1...100).contains { bouncy.value(bouncy.settleTime * Double($0) / 100) > 1 })
    }

    @Test("The flight arcs above the higher end, less on short hops, never past the ceiling")
    func flightArc() {
        let source = CGRect(x: 100, y: 500, width: 120, height: 30)
        let farTarget = CGRect(x: 1500, y: 200, width: 532, height: 95)
        let far = PermissionPanel.flightControl(source: source, target: farTarget, ceiling: 10_000)
        #expect(far.x == (source.midX + farTarget.midX) / 2)
        #expect(far.y == source.midY + 160)
        let nearTarget = CGRect(x: 160, y: 500, width: 120, height: 30)
        let near = PermissionPanel.flightControl(source: source, target: nearTarget, ceiling: 10_000)
        #expect(abs(Double(near.y) - Double(source.midY + 60 * 0.35)) < 0.0001)
        #expect(PermissionPanel.flightControl(source: source, target: farTarget, ceiling: 550).y == 550)
        #expect(PermissionPanel.flightControl(source: source, target: farTarget, ceiling: 0).y == source.midY)
    }

    @Test("After a drop the card waits for Settings' authentication sheet to close, or 10 s")
    func dropRace() {
        let start = Date(timeIntervalSinceReferenceDate: 1_000)
        func run(from count: Int, _ steps: [(windows: Int, after: TimeInterval)]) -> [Bool] {
            var race = PermissionPanel.DropRace(droppedAt: start, settingsWindowCount: count)
            return steps.map { race.observe(settingsWindowCount: $0.windows, at: start.addingTimeInterval($0.after)) }
        }
        // Nothing yet, a sheet opens, it is still open, it is dismissed.
        #expect(run(from: 1, [(1, 1), (2, 2), (2, 5), (1, 6)]) == [false, false, false, true])
        // No sheet: the race ends at the deadline.
        #expect(run(from: 1, [(1, 9.9), (1, 10.1)]) == [false, true])
        // A Settings window closing also ends it.
        #expect(run(from: 2, [(1, 1)]) == [true])
    }
}

@Suite("Drag card lifecycle")
struct PermissionPanelLifecycleTests {
    typealias Lifecycle = PermissionPanel.Lifecycle

    /// Takes `steps` from a new card; the phase after each, or nil where the step was refused.
    private func run(_ steps: [Lifecycle.Step]) -> (Lifecycle.Phase, [Lifecycle.Phase?]) {
        var lifecycle = Lifecycle()
        let phases = steps.map { lifecycle.take($0) ? lifecycle.phase : nil }
        return (lifecycle.phase, phases)
    }

    @Test("A card opens Settings, arrives, docks, leaves and closes, in that order")
    func order() {
        #expect(Lifecycle().phase == .idle)
        let (end, phases) = run([.start, .settle, .land, .leave, .close])
        #expect(phases == [.opening, .arriving, .docked, .leaving, .done])
        #expect(end == .done)
    }

    @Test("A card ends from any phase before it closes, and only once")
    func endsOnce() {
        for prefix: [Lifecycle.Step] in [[], [.start], [.start, .settle], [.start, .settle, .land]] {
            let (end, phases) = run(prefix + [.leave, .leave, .close, .close, .leave])
            #expect(Array(phases.suffix(5)) == [.leaving, nil, .done, nil, nil], "\(prefix)")
            #expect(end == .done)
        }
    }

    @Test("A flight that lands after the card was cancelled does nothing")
    func lateLanding() {
        let (end, phases) = run([.start, .settle, .leave, .land])
        #expect(phases == [.opening, .arriving, .leaving, nil])
        #expect(end == .leaving)
        #expect(run([.start, .settle, .leave, .close, .land]).0 == .done)
    }

    @Test("A second start, or a start after the card ended, does nothing")
    func startsOnce() {
        #expect(run([.start, .start]).1 == [.opening, nil])
        #expect(run([.start, .settle, .land, .start]).0 == .docked)
        #expect(run([.leave, .close, .start]).1 == [.leaving, .done, nil])
    }

    @Test("Every step out of turn is refused and leaves the phase as it was")
    func outOfTurn() {
        let reach: [Lifecycle.Phase: [Lifecycle.Step]] = [
            .idle: [], .opening: [.start], .arriving: [.start, .settle], .docked: [.start, .settle, .land],
            .leaving: [.leave], .done: [.leave, .close],
        ]
        let allowed: [Lifecycle.Phase: Set<Lifecycle.Step>] = [
            .idle: [.start, .leave], .opening: [.settle, .leave], .arriving: [.land, .leave], .docked: [.leave],
            .leaving: [.close], .done: [],
        ]
        #expect(Set(reach.keys) == Set(Lifecycle.Phase.allCases))
        for (phase, path) in reach {
            for step in Lifecycle.Step.allCases {
                var lifecycle = Lifecycle()
                for earlier in path { _ = lifecycle.take(earlier) }
                #expect(lifecycle.phase == phase)
                let taken = lifecycle.take(step)
                #expect(taken == allowed[phase]!.contains(step), "\(step) from \(phase)")
                if !taken { #expect(lifecycle.phase == phase, "\(step) from \(phase)") }
            }
        }
    }
}
