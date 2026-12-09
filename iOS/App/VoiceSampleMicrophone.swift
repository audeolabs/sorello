import Foundation

extension VoiceSampleRecorder {
    /// The recorder on the microphone, with its tail timeout on a main-run-loop timer.
    convenience init() {
        self.init(
            makeCapture: { buffer, useBuiltInMicrophone, report in
                let capture = MicrophoneCapture(buffer: buffer) { event in
                    DispatchQueue.main.async { MainActor.assumeIsolated { report(.event(event)) } }
                }
                capture.setUseBuiltInMicrophone(useBuiltInMicrophone)
                capture.onInterruption = { report(.inputLost) }
                capture.onMediaServicesReset = { report(.inputLost) }
                capture.onFailure = { generation in report(.engineFailed(generation: generation)) }
                return capture
            },
            scheduleTimeout: { interval, body in
                let timer = Timer.mainLoop(after: interval) { _ in body() }
                return { timer.invalidate() }
            })
    }

    var permission: CapturePermission { MicrophoneCapture.currentPermission }

    func requestPermission() async -> Bool { await MicrophoneCapture.requestRecordPermission() }
}
