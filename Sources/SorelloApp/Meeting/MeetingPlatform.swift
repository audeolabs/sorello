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
    /// a meeting that could not be transcribed anyway. A permission never decided is asked for now; once anything was
    /// asked, `bringBack` brings the main window in front again, since the system's prompt may have taken it.
    static func check(engine: EngineReadiness, modelFitsThisMac: Bool, microphone: any MicrophoneAuthorizing,
                      screenRecording: any ScreenPermissionChecking,
                      bringBack: @MainActor () -> Void) async -> MeetingReadiness {
        switch engine {
        case .failed(.modelMissing): return .blocked(modelFitsThisMac ? .modelMissing : .noModelForThisMac)
        case .failed: return .blocked(.modelUnavailable)
        case .preparing, .ready: break  // A model still preparing does not block: the lines wait for it.
        }
        var asked = false
        defer { if asked { bringBack() } }
        var access = microphone.current()
        if access == .unknown {
            asked = true
            access = await microphone.request()
        }
        guard access == .granted else { return .blocked(.microphone) }
        guard screenRecording.isGranted else {
            asked = true
            return screenRecording.request() ? .ready : .blocked(.screenRecording)
        }
        return .ready
    }
}
