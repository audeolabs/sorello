import DictationCore
import MacPlatform
import MeetingTranscription

/// What a meeting needs from the Mac (ARCHITECTURE.md, section 15), behind protocols, so the app's part is tested with
/// fakes: no test hears a meeting or asks for a permission. `MeetingPlatform.system()` gives the real adapters.
struct MeetingPlatform {
    /// Hears the microphone and what the Mac plays.
    var capture: any MeetingAudioCapturing
    /// Screen & System Audio Recording.
    var permission: any ScreenPermissionChecking

    static func system() -> MeetingPlatform {
        MeetingPlatform(capture: MeetingCapture(), permission: ScreenRecordingPermission())
    }
}

/// What Start checks, and asks for, before a meeting is heard (ARCHITECTURE.md, section 15, "Starting").
enum MeetingNeeds {
    /// The speech model, then the microphone, then Screen & System Audio Recording, so that no permission is asked for
    /// a meeting that could not be transcribed anyway. A permission never decided is asked for now. Once the
    /// microphone's prompt is answered, `microphoneAnswered` runs, to read the access again and bring the main window
    /// back; not after Screen Recording's request, which returns before the system shows its prompt. A check whose task
    /// is cancelled while the prompt waits stops there: it asks for nothing more and brings nothing forward, and its
    /// answer is reported to no one.
    static func check(engine: EngineReadiness, modelFitsThisMac: Bool, microphone: any MicrophoneAuthorizing,
                      screenRecording: any ScreenPermissionChecking,
                      microphoneAnswered: @MainActor () -> Void) async -> MeetingReadiness {
        switch engine {
        case .failed(.modelMissing): return .blocked(modelFitsThisMac ? .modelMissing : .noModelForThisMac)
        case .failed: return .blocked(.modelUnavailable)
        case .preparing, .ready: break  // A model still preparing does not block: the lines wait for it.
        }
        var access = microphone.current()
        if access == .unknown {
            access = await microphone.request()
            guard !Task.isCancelled else { return .blocked(.microphone) }
            microphoneAnswered()
        }
        guard access == .granted else { return .blocked(.microphone) }
        guard screenRecording.isGranted else {
            return screenRecording.request() ? .ready : .blocked(.screenRecording)
        }
        return .ready
    }
}
