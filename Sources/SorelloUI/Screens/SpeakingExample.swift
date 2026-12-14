import DesignCore
import SwiftUI

/// Drive the real speaking surface with a short synthetic level envelope. No capture session or microphone.
struct SpeakingExample: NSViewRepresentable {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @Environment(\.displayScale) private var scale
    @Environment(\.colorSchemeContrast) private var contrast

    final class Coordinator {
        var playback: Task<Void, Never>?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> PillView {
        let levels = LevelFeed()
        let view = PillView(levels: levels, clock: { CACurrentMediaTime() })
        let screen = ScreenTopology(frame: CGRect(x: 0, y: 0, width: 600, height: 500), safeAreaTop: 0,
                                    housing: nil, menuBarHeight: 24, scale: scale)
        let scene = PillScene(display: .listening(.init(trigger: .hold, started: CACurrentMediaTime())), screen: screen)
        let box = scene.layout.body.frame
        view.origin = CGPoint(x: box.midX - 100, y: box.midY - 24)
        let appearance = PillAppearance(reduceMotion: reduceMotion, increaseContrast: contrast == .increased)
        view.update(scene, appearance: appearance, animated: false)
        context.coordinator.playback = Task { [weak view] in
            let envelope: [Float] = [1, 8, 4, 1, 3, 11, 8, 4, 1, 6, 3, 1, 9, 15, 9, 4, 7, 4, 1, 0]
            for amplitude in envelope {
                levels.heard(Array(repeating: amplitude / 100, count: LevelMeter.blockSize),
                             at: CACurrentMediaTime(), capture: 1)
                // Keep sampling even when AppKit throttles the window’s display link.
                view?.needsLayout = true
                do { try await Task.sleep(for: .milliseconds(100)) } catch { return }
            }
        }
        return view
    }

    func updateNSView(_ view: PillView, context: Context) {}

    static func dismantleNSView(_ view: PillView, coordinator: Coordinator) {
        coordinator.playback?.cancel()
        view.reset()
    }
}
