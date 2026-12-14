import SwiftUI

/// Play the keyboard island over the Mac's still wave. The envelope never touches a capture session.
struct WaveWelcome: View {
    var compact: Bool
    var height: CGFloat
    @State private var playback: Date?
    @State private var played = false

    var body: some View {
        VStack(spacing: 14) {
            Spacer(minLength: 0)
            ZStack {
                Color.clear.overlay {
                    SetupArtwork.wave.resizable().scaledToFill()
                }
                .clipped()
                .mask(LinearGradient(stops: [.init(color: .clear, location: 0), .init(color: .white, location: 0.12),
                                             .init(color: .white, location: 0.88), .init(color: .clear, location: 1)],
                                     startPoint: .top, endPoint: .bottom))
                .accessibilityHidden(true).allowsHitTesting(false)
                Button(action: toggle) {
                    if let playback {
                        HStack(spacing: 12) {
                            IslandWave(level: { Self.level(since: playback) }, live: true, accent: Theme.aurora)
                                .frame(width: 86, height: 26)
                            Text(timerInterval: playback ... Date.distantFuture, countsDown: false)
                                .monospacedDigit().fixedSize()
                            Image(systemName: "stop.fill").font(.caption)
                        }
                        .padding(.horizontal, 18).frame(height: 56).islandSurface()
                    } else {
                        SetupStart(large: true)
                    }
                }
                .buttonStyle(.plain).accessibilityHidden(true)
                .dynamicTypeSize(...DynamicTypeSize.xxLarge)
            }
            .frame(height: compact ? min(195, height * 0.4) : min(312, height * 0.5))
            Text("Sorello").displayType(.largeTitle, size: compact ? 40 : 58)
                .lineLimit(1).minimumScaleFactor(0.65).accessibilityAddTraits(.isHeader)
            Group {
                if playback != nil {
                    Text("“I’ll bring the coffee.”")
                } else if played {
                    Text("I’ll bring the coffee.").displayType(.title2)
                } else {
                    Text("Tap **Start** to speak. Tap \(Image(systemName: "stop.fill")) to finish.")
                        .accessibilityLabel("Tap Start to speak. Tap the square to finish.")
                }
            }
            .padding(.horizontal, 18).frame(minHeight: 28)
            Button(action: toggle) {
                if playback != nil { Label("Stop example", systemImage: "stop.circle") }
                else if played { Label("Play again", systemImage: "arrow.counterclockwise") }
                else { Label("Play example", systemImage: "play.circle") }
            }
            .buttonStyle(SecondaryButtonStyle()).accessibilityIdentifier("onboarding.example")
            Spacer(minLength: 12)
            Label("Dictation stays on this iPhone.", systemImage: "lock")
                .font(.subheadline).foregroundStyle(Theme.secondaryInk).padding(.bottom, 20)
        }
        .task(id: playback) {
            guard playback != nil else { return }
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            playback = nil
            played = true
            AccessibilityNotification.Announcement(String(localized: "I’ll bring the coffee.")).post()
        }
    }

    private func toggle() {
        if playback == nil { playback = Date() }
        else { playback = nil; played = true }
    }

    private static func level(since start: Date) -> Float {
        let levels: [Float] = [0.1, 0.8, 0.5, 0.1, 0.3, 1, 0.8, 0.4, 0.1, 0.6, 0.3, 0.1, 0.9, 1, 0.9, 0.4, 0.7, 0.4, 0.1, 0]
        return levels[min(levels.count - 1, max(0, Int(-start.timeIntervalSinceNow * 10)))]
    }
}

private struct SetupStart: View {
    var large = false

    var body: some View {
        HStack(spacing: 7) {
            RingMarkView(side: large ? 28 : 19)
            Text("Start").font(large ? .title3.weight(.semibold) : .body.weight(.medium))
        }
        .frame(minHeight: large ? 56 : 38)
        .padding(.horizontal, large ? 20 : 16)
        .islandSurface()
        .overlay(Capsule().stroke(Theme.aurora.opacity(large ? 0 : 0.7), lineWidth: 1))
        .shadow(color: Theme.aurora.opacity(large ? 0 : 0.2), radius: 9)
    }
}

struct SetupStartBar: View {
    var leftHanded: Bool

    var body: some View {
        HStack {
            if leftHanded { SetupStart() }
            if leftHanded { Spacer() }
            Image(systemName: "ellipsis").foregroundStyle(Theme.secondaryInk)
            if !leftHanded { Spacer(); SetupStart() }
        }
        .padding(.horizontal, 22).padding(.vertical, 8)
        .background(LinearGradient(colors: [.clear, Theme.cardBackground, Theme.cardBackground, .clear],
                                   startPoint: .leading, endPoint: .trailing))
        .dynamicTypeSize(.large)
        .accessibilityHidden(true)
    }
}

struct SetupKeyboardArt: View {
    var leftHanded: Bool

    var body: some View {
        VStack(spacing: 5) {
            SetupStartBar(leftHanded: leftHanded)
            ForEach(["QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"], id: \.self) { row in
                HStack(spacing: 5) {
                    ForEach(Array(row), id: \.self) { key in
                        Text(String(key)).frame(maxWidth: .infinity, minHeight: 36)
                            .background(LinearGradient(colors: [.white.opacity(0.16), .white.opacity(0.06)],
                                                       startPoint: .top, endPoint: .bottom), in: RoundedRectangle(cornerRadius: 7))
                    }
                }
                .padding(.horizontal, CGFloat(10 - row.count) * 18)
            }
        }
        .font(.callout).dynamicTypeSize(.large).accessibilityHidden(true)
        .mask(LinearGradient(stops: [.init(color: .white, location: 0.52), .init(color: .clear, location: 1)],
                             startPoint: .top, endPoint: .bottom))
    }
}
