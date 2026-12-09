import AVFoundation
import Foundation

/// The session's microphone: one `AVAudioEngine` input tap for the whole session, feeding a
/// `CapturePipeline` (HostCore) with each buffer's capture time. The pipeline trims frames captured
/// outside the recording before converting the rest to 16 kHz mono, with a new converter for every
/// recording; every other buffer is dropped in the callback unconverted. Large I/O and tap
/// buffers keep an idle session from waking the app often (`AudioSessionTuning`). The input follows the
/// "Use iPhone microphone" choice (`MicrophoneRoute`). Audio is never written to disk or logged.
///
/// Every call into the audio session or the engine (category, preferred input, activation, engine start and stop)
/// blocks, for hundreds of milliseconds over Bluetooth, so it runs on `audioQueue` (`AudioControl`), never on main.
/// Main keeps what it reads (the running engine and its pipeline, whether this object holds the audio session) and
/// learns the outcome through completions numbered by request, so a report for a request that a later one or a stop
/// replaced changes nothing.
@MainActor
final class MicrophoneCapture: HostCapture {
    /// The audio session was interrupted: the session must end.
    var onInterruption: (@MainActor () -> Void)?
    /// Engine `generation` stopped or its configuration changed, within a surviving audio session.
    var onFailure: (@MainActor (_ generation: UInt64) -> Void)?
    /// Media services were reset: this object no longer owns an audio session, and the session must end.
    var onMediaServicesReset: (@MainActor () -> Void)?
    /// Every engine start reports what was requested and what iOS granted.
    var onConfigured: (@MainActor (CaptureConfiguration) -> Void)?
    /// The route in use (input, and whether Bluetooth headphones are in it) changed or became known; nil
    /// once capture stops. Content-free.
    var onCaptureRouteChanged: (@MainActor (CaptureRoute?) -> Void)?
    /// Whether the built-in microphone choice is in effect changed. Content-free.
    var onRoutingChanged: (@MainActor (MicrophoneRouting) -> Void)?

    /// One queue for every `MicrophoneCapture`, as the process has one audio session: the session's capture and the
    /// voice sample recorder hand the microphone over in the order they asked for it.
    nonisolated static let audioQueue = DispatchQueue(label: "sorello.audio-control", qos: .userInitiated)

    private(set) var engineGeneration: UInt64 = 0
    private let audio: AudioControl
    /// "Use iPhone microphone" as last set. Each start and reconfiguration hands it to the audio queue's router, so
    /// the choice is kept apart from the one the session was configured with (`MicrophoneRouter`).
    private var useBuiltInMicrophone = MicrophoneRoute.defaultUseBuiltInMicrophone
    /// The choice the audio session was configured with; nil while this object holds none.
    private var appliedChoice: Bool?
    /// This object asked for the audio session and has not given it up; a start under way counts.
    private var holdsSession = false
    /// Increases with every start, restart, reconfiguration, stop and media reset.
    private var request: UInt64 = 0
    /// Increases whenever the audio session is started, stopped or lost: route reports from an earlier one are dropped.
    private var sessionEpoch: UInt64 = 0
    /// The running engine and its pipeline, once a start, restart or reconfiguration reported them.
    private var engine: AVAudioEngine?
    private var pipeline: CapturePipeline<InputConverter>?
    private let sessionObservers = NotificationObservers()

    init(buffer: DictationSampleBuffer, deliver: @escaping @Sendable (CaptureEvent) -> Void) {
        audio = AudioControl(buffer: buffer, deliver: deliver)
        audio.report = { [weak self] report in
            DispatchQueue.main.async { MainActor.assumeIsolated { self?.received(report) } }
        }
        let session = AVAudioSession.sharedInstance()
        sessionObservers.observe(AVAudioSession.interruptionNotification, object: session, queue: .main) { [weak self] note in
            let type = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init)
            guard type == .began else { return }
            MainActor.assumeIsolated {
                guard let self, self.holdsSession else { return }
                self.onInterruption?()
            }
        }
        sessionObservers.observe(AVAudioSession.mediaServicesWereResetNotification, object: session, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.mediaServicesWereReset() }
        }
        sessionObservers.observe(AVAudioSession.routeChangeNotification, object: session, queue: .main) { [weak self] note in
            let change = RouteChange(note)
            MainActor.assumeIsolated { self?.routeChanged(change) }
        }
    }

    var permission: CapturePermission { Self.currentPermission }

    func requestPermission() async -> Bool {
        await Self.requestRecordPermission()
    }

    static var currentPermission: CapturePermission {
        switch AVAudioApplication.shared.recordPermission {
        case .granted: return .granted
        case .denied: return .denied
        default: return .undetermined
        }
    }

    static func requestRecordPermission() async -> Bool {
        await AVAudioApplication.requestRecordPermission()
    }

    var isRunning: Bool { engine?.isRunning ?? false }

    var lastBufferAt: Date? { pipeline?.clock.lastBufferAt }

    /// Records the choice only; it applies at the next start or reconfiguration.
    func setUseBuiltInMicrophone(_ value: Bool) {
        useBuiltInMicrophone = value
    }

    func start(completion: @escaping CaptureCompletion) {
        stop()
        holdsSession = true
        sessionEpoch &+= 1
        appliedChoice = useBuiltInMicrophone
        let choice = useBuiltInMicrophone
        let epoch = sessionEpoch
        perform(completion) { audio, generation in
            try audio.start(useBuiltInMicrophone: choice, generation: generation, epoch: epoch)
        }
    }

    /// A new engine inside the audio session this object already activated. Nothing is activated, so a
    /// session that iOS ended (an interruption) makes the engine start fail instead of reviving it from
    /// the background.
    func restart(completion: @escaping CaptureCompletion) {
        guard holdsSession else { return completion(false) }
        perform(completion) { audio, generation in try audio.restart(generation: generation) }
    }

    /// The microphone choice changed during a session in the foreground: the new category and input, then
    /// a new engine for the new input format, without deactivating the session.
    func reconfigure(completion: @escaping CaptureCompletion) {
        guard holdsSession else { return completion(false) }
        appliedChoice = useBuiltInMicrophone
        let choice = useBuiltInMicrophone
        perform(completion) { audio, generation in try audio.reconfigure(useBuiltInMicrophone: choice, generation: generation) }
    }

    func stop() {
        request &+= 1
        sessionEpoch &+= 1
        engine = nil
        pipeline = nil
        holdsSession = false
        appliedChoice = nil
        onCaptureRouteChanged?(nil)
        onRoutingChanged?(.systemChoice)
        // Queued even with nothing held here: a start this object asked for may not have run yet.
        let audio = self.audio
        Self.audioQueue.async { audio.stop() }
    }

    func recordingBoundary() {
        pipeline?.boundaryPassed()
    }

    var needsReconfiguration: Bool { holdsSession && appliedChoice.map { $0 != useBuiltInMicrophone } ?? false }

    /// Hands `work` a new engine generation on the audio queue, and its outcome to `completion` on main.
    private func perform(_ completion: @escaping CaptureCompletion,
                         _ work: @escaping @Sendable (AudioControl, _ generation: UInt64) throws -> AudioControl.Running) {
        request &+= 1
        // Numbered when requested, so the old engine's reports are ignored from now on.
        engineGeneration &+= 1
        // The old pipeline stays until the outcome: its tap runs until the audio queue tears it down, so a boundary
        // meanwhile still releases its converter.
        engine = nil
        let request = self.request
        let generation = engineGeneration
        let audio = self.audio
        let done = Completion(completion)
        Self.audioQueue.async { [weak self] in
            let outcome: Outcome
            do {
                outcome = .running(try work(audio, generation))
            } catch {
                outcome = .failed(holdsSession: audio.holdsSession)
            }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self else { return done.call(false) }
                    self.finish(request, outcome, done)
                }
            }
        }
    }

    private func finish(_ request: UInt64, _ outcome: Outcome, _ completion: Completion) {
        // A stop or a later request replaced this one; whatever it built is that one's to tear down.
        guard request == self.request else { return completion.call(false) }
        switch outcome {
        case .running(let running):
            engine = running.engine
            pipeline = running.pipeline
            onConfigured?(running.configuration)
            onCaptureRouteChanged?(running.route)
            onRoutingChanged?(running.routing)
            completion.call(true)
        case .failed(let stillHoldsSession):
            pipeline = nil
            if !stillHoldsSession {
                // A failed start has already given the audio session up.
                holdsSession = false
                appliedChoice = nil
                onCaptureRouteChanged?(nil)
                onRoutingChanged?(.systemChoice)
            }
            completion.call(false)
        }
    }

    private func received(_ report: AudioControl.Report) {
        switch report {
        case .route(let route, let routing, let epoch):
            guard epoch == sessionEpoch, holdsSession else { return }
            onCaptureRouteChanged?(route)
            onRoutingChanged?(routing)
        case .routing(let routing, let epoch):
            guard epoch == sessionEpoch, holdsSession else { return }
            onRoutingChanged?(routing)
        case .engineConfigurationChanged(let generation):
            // The session core ignores a generation that has since been replaced.
            onFailure?(generation)
        case .engineRouteChanged(let generation):
            // A route change usually brings a configuration change; this catches an engine that stopped without one.
            guard engineGeneration == generation, engine?.isRunning == false else { return }
            onFailure?(generation)
        }
    }

    /// Headphones plugged in or out, AirPods connecting, or iOS answering a request: the router reads the
    /// route and, if the system moved the input off the built-in microphone, asks again, on the audio queue. The
    /// engine's configuration-change report then rebuilds it for the new input (in the background too, within this
    /// session), through the usual grace period.
    private func routeChanged(_ change: RouteChange) {
        guard holdsSession else { return }
        let audio = self.audio
        Self.audioQueue.async { audio.routeChanged(change) }
    }

    /// Every audio object is invalid, including the session this object activated, so there is nothing to
    /// deactivate and nothing to restart: ownership is dropped and only a new foreground `start()` can
    /// capture again (ARCHITECTURE.md, "Capture", Media services reset ends the session).
    private func mediaServicesWereReset() {
        guard holdsSession else { return }
        request &+= 1
        sessionEpoch &+= 1
        holdsSession = false
        appliedChoice = nil
        engine = nil
        pipeline = nil
        onRoutingChanged?(.systemChoice)
        let audio = self.audio
        Self.audioQueue.async { audio.mediaServicesWereReset() }
        onMediaServicesReset?()
    }

    private enum Outcome: @unchecked Sendable {
        /// The engine and pipeline the audio queue started. Main reads them (`isRunning`, the pipeline's clock and
        /// boundary); only the audio queue starts or stops the engine.
        case running(AudioControl.Running)
        case failed(holdsSession: Bool)
    }

    /// A completion carried through the audio queue and called back on main.
    private struct Completion: @unchecked Sendable {
        private let body: CaptureCompletion
        init(_ body: @escaping CaptureCompletion) { self.body = body }
        @MainActor func call(_ running: Bool) { body(running) }
    }
}

/// Everything `MicrophoneCapture` does to the audio session and the engine. Every method runs on
/// `MicrophoneCapture.audioQueue`, which confines all of its state; it reports to main through `report`.
private final class AudioControl: @unchecked Sendable {
    struct Running {
        var engine: AVAudioEngine
        var pipeline: CapturePipeline<InputConverter>
        var configuration: CaptureConfiguration
        var route: CaptureRoute
        var routing: MicrophoneRouting
    }

    enum Report: Sendable {
        case route(CaptureRoute, MicrophoneRouting, epoch: UInt64)
        case routing(MicrophoneRouting, epoch: UInt64)
        case engineConfigurationChanged(generation: UInt64)
        case engineRouteChanged(generation: UInt64)
    }

    /// Set once, before the first job, and called from any thread.
    var report: (@Sendable (Report) -> Void)?
    private let buffer: DictationSampleBuffer
    private let deliver: @Sendable (CaptureEvent) -> Void
    private let router = MicrophoneRouter()
    private let routeSession = SystemAudioRouteSession()
    /// This object activated the audio session and must deactivate it.
    private(set) var holdsSession = false
    /// The audio session's start, for its route reports.
    private var epoch: UInt64 = 0
    private var requested = AudioSessionTuning.Requested()
    private var engine: AVAudioEngine?
    /// Removed when the engine is torn down.
    private let engineObservers = NotificationObservers()

    init(buffer: DictationSampleBuffer, deliver: @escaping @Sendable (CaptureEvent) -> Void) {
        self.buffer = buffer
        self.deliver = deliver
    }

    func start(useBuiltInMicrophone: Bool, generation: UInt64, epoch: UInt64) throws -> Running {
        stop()
        self.epoch = epoch
        router.setDesired(useBuiltInMicrophone)
        let session = AVAudioSession.sharedInstance()
        do {
            try router.configureCategory(routeSession)
            requested = AudioSessionTuning.requestPreferences(on: session)
            // iOS mutes haptics while an app records, which would silence the keyboard's haptics for the whole
            // session. Failing only leaves them muted, so it doesn't stop capture.
            try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
            try session.setActive(true)
            holdsSession = true
            applyInputChoice()
            return try startEngine(generation: generation)
        } catch {
            stop()
            throw error
        }
    }

    func restart(generation: UInt64) throws -> Running {
        guard holdsSession else { throw CaptureError.noSession }
        tearDownEngine()
        return try startEngine(generation: generation)
    }

    func reconfigure(useBuiltInMicrophone: Bool, generation: UInt64) throws -> Running {
        guard holdsSession else { throw CaptureError.noSession }
        tearDownEngine()
        router.setDesired(useBuiltInMicrophone)
        try router.configureCategory(routeSession)
        applyInputChoice()
        return try startEngine(generation: generation)
    }

    func stop() {
        tearDownEngine()
        router.sessionEnded()
        guard holdsSession else { return }
        holdsSession = false
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    func mediaServicesWereReset() {
        guard holdsSession else { return }
        holdsSession = false
        router.sessionEnded()
        tearDownEngine()
    }

    /// Only the applied choice: one deferred from the background must not move the input while the
    /// category options still belong to the old one.
    func routeChanged(_ change: RouteChange) {
        guard holdsSession else { return }
        if router.routeChanged(routeSession, change: change) { scheduleRoutingCheck() }
        AudioSessionTuning.preferMonoInput(on: AVAudioSession.sharedInstance())
        report?(.route(routeSession.captureRoute, router.routing, epoch: epoch))
    }

    /// The applied choice's input, then mono input for the port now in use (the channel preference
    /// belongs to the port).
    private func applyInputChoice() {
        if router.applyInput(routeSession) { scheduleRoutingCheck() }
        AudioSessionTuning.preferMonoInput(on: AVAudioSession.sharedInstance())
    }

    /// A request iOS answers with no route change at all is judged after `requestSettleTime`.
    private func scheduleRoutingCheck() {
        let requestID = router.requestID
        let epoch = self.epoch
        MicrophoneCapture.audioQueue.asyncAfter(deadline: .now() + MicrophoneRouter.requestSettleTime) { [weak self] in
            guard let self, self.holdsSession, self.epoch == epoch else { return }
            self.router.verify(self.routeSession, requestID: requestID)
            self.report?(.routing(self.router.routing, epoch: epoch))
        }
    }

    private func startEngine(generation: UInt64) throws -> Running {
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw CaptureError.noInput }
        guard let output = InputConverter.outputFormat, InputConverter(input: format, output: output) != nil else {
            throw CaptureError.unsupportedFormat
        }
        let pipeline = CapturePipeline(buffer: buffer, makeConverter: { InputConverter(input: format, output: output) },
                                       engineGeneration: generation, deliver: deliver)
        let tapFrames = AudioSessionTuning.tapBufferFrames(sampleRate: format.sampleRate)
        input.installTap(onBus: 0, bufferSize: tapFrames, format: format) { buffer, time in
            pipeline.process(TapBuffer(pcm: buffer, time: time))
        }
        // Before the start, so a change during it is not missed.
        observe(engine, generation: generation)
        engine.prepare()
        do {
            try engine.start()
        } catch {
            engineObservers.removeAll()
            input.removeTap(onBus: 0)
            throw error
        }
        self.engine = engine
        let session = AVAudioSession.sharedInstance()
        let configuration = CaptureConfiguration(
            source: "microphone", requestedIOBufferDuration: requested.ioBufferDuration,
            actualIOBufferDuration: session.ioBufferDuration, requestedSampleRate: requested.sampleRate,
            actualSampleRate: session.sampleRate, inputSampleRate: format.sampleRate, inputChannels: Int(format.channelCount),
            tapBufferFrames: Int(tapFrames), inputPort: routeSession.currentInput)
        return Running(engine: engine, pipeline: pipeline, configuration: configuration, route: routeSession.captureRoute,
                       routing: router.routing)
    }

    private func tearDownEngine() {
        engineObservers.removeAll()
        if let engine {
            engine.inputNode.removeTap(onBus: 0)
            engine.stop()
        }
        engine = nil   // the tap's pipeline, with any converter it holds, goes with it
    }

    /// Every report carries the generation of the engine it was registered for, so one queued before a
    /// restart is ignored afterwards. The session core applies the grace period. Reports pass through the audio
    /// queue, so one posted while the engine starts reaches main after that start's outcome.
    private func observe(_ engine: AVAudioEngine, generation: UInt64) {
        let session = AVAudioSession.sharedInstance()
        engineObservers.observe(.AVAudioEngineConfigurationChange, object: engine) { [weak self] _ in
            MicrophoneCapture.audioQueue.async { self?.report?(.engineConfigurationChanged(generation: generation)) }
        }
        engineObservers.observe(AVAudioSession.routeChangeNotification, object: session) { [weak self] _ in
            MicrophoneCapture.audioQueue.async { self?.report?(.engineRouteChanged(generation: generation)) }
        }
    }

    private enum CaptureError: Error { case noInput, noSession, unsupportedFormat }
}

/// One tap buffer with its capture time. Slicing copies frames, so it allocates only while recording.
private struct TapBuffer: CaptureInput {
    let pcm: AVAudioPCMBuffer
    let hostTime: UInt64?
    let sampleTime: Int64?

    init(pcm: AVAudioPCMBuffer, time: AVAudioTime) {
        self.pcm = pcm
        hostTime = time.isHostTimeValid ? time.hostTime : nil
        sampleTime = time.isSampleTimeValid ? time.sampleTime : nil
    }

    private init(pcm: AVAudioPCMBuffer) {
        self.pcm = pcm
        hostTime = nil
        sampleTime = nil
    }

    var frameCount: Int { Int(pcm.frameLength) }
    var sampleRate: Double { pcm.format.sampleRate }

    func slice(_ frames: Range<Int>) -> TapBuffer? {
        if frames == 0..<frameCount { return self }
        guard !frames.isEmpty, frames.upperBound <= frameCount,
              let copy = AVAudioPCMBuffer(pcmFormat: pcm.format, frameCapacity: AVAudioFrameCount(frames.count)) else { return nil }
        copy.frameLength = AVAudioFrameCount(frames.count)
        // Per channel buffer when deinterleaved, one buffer when interleaved: either way frames are
        // `mBytesPerFrame` apart within each buffer.
        let bytesPerFrame = Int(pcm.format.streamDescription.pointee.mBytesPerFrame)
        let source = UnsafeMutableAudioBufferListPointer(pcm.mutableAudioBufferList)
        let destination = UnsafeMutableAudioBufferListPointer(copy.mutableAudioBufferList)
        for (from, to) in zip(source, destination) {
            guard let from = from.mData, let to = to.mData else { return nil }
            memcpy(to, from + frames.lowerBound * bytesPerFrame, frames.count * bytesPerFrame)
        }
        return TapBuffer(pcm: copy)
    }
}

/// Hardware format to 16 kHz mono `Float32`, for one recording: the pipeline makes a new one for every recording, so
/// no filter history from earlier audio survives a boundary. Used on the tap thread only.
private final class InputConverter: SampleConverter {
    static let outputFormat = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: DictationSampleBuffer.sampleRate,
                                            channels: 1, interleaved: false)
    private let converter: AVAudioConverter
    private let outputFormat: AVAudioFormat
    /// Reused for every buffer, grown only when one needs more room.
    private var scratch: AVAudioPCMBuffer?

    init?(input: AVAudioFormat, output: AVAudioFormat) {
        guard let converter = AVAudioConverter(from: input, to: output) else { return nil }
        converter.downmix = true
        self.converter = converter
        outputFormat = output
    }

    func convert(_ tapBuffer: TapBuffer) -> [Float]? {
        let input = tapBuffer.pcm
        guard input.frameLength > 0, let output = scratchBuffer(for: input) else { return nil }
        output.frameLength = 0
        var supplied = false
        var error: NSError?
        let status = converter.convert(to: output, error: &error) { _, inputStatus in
            if supplied {
                inputStatus.pointee = .noDataNow
                return nil
            }
            supplied = true
            inputStatus.pointee = .haveData
            return input
        }
        guard status != .error, let channel = output.floatChannelData?[0] else { return nil }
        return Array(UnsafeBufferPointer(start: channel, count: Int(output.frameLength)))
    }

    private func scratchBuffer(for input: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
        let ratio = outputFormat.sampleRate / input.format.sampleRate
        let capacity = AVAudioFrameCount((Double(input.frameLength) * ratio).rounded(.up)) + 32
        if let scratch, scratch.frameCapacity >= capacity { return scratch }
        scratch = AVAudioPCMBuffer(pcmFormat: outputFormat, frameCapacity: capacity)
        return scratch
    }
}

extension InputPortKind {
    init(_ port: AVAudioSession.Port) {
        switch port {
        case .builtInMic: self = .builtInMic
        case .bluetoothHFP, .bluetoothLE: self = .bluetooth
        case .headsetMic: self = .headset
        case .usbAudio: self = .usb
        default: self = .other
        }
    }
}

extension AVAudioSession.CategoryOptions {
    init(_ options: Set<MicrophoneRoute.CategoryOption>) {
        self = []
        for option in options {
            switch option {
            case .mixWithOthers: insert(.mixWithOthers)
            case .defaultToSpeaker: insert(.defaultToSpeaker)
            case .allowBluetoothA2DP: insert(.allowBluetoothA2DP)
            case .allowBluetoothHFP: insert(.allowBluetoothHFP)
            case .bluetoothHighQualityRecording: insert(.bluetoothHighQualityRecording)
            }
        }
    }
}

/// `AVAudioSession` as the router sees it, on the audio queue.
private final class SystemAudioRouteSession: AudioRouteSession {
    private var session: AVAudioSession { AVAudioSession.sharedInstance() }

    var availableInputs: [InputPortKind] { (session.availableInputs ?? []).map { InputPortKind($0.portType) } }

    var currentInput: InputPortKind? { session.currentRoute.inputs.first.map { InputPortKind($0.portType) } }

    /// Any Bluetooth output counts as headphones: A2DP with the iPhone microphone, hands-free or LE with theirs.
    var captureRoute: CaptureRoute {
        let bluetooth: Set<AVAudioSession.Port> = [.bluetoothA2DP, .bluetoothLE, .bluetoothHFP]
        return CaptureRoute(input: currentInput,
                            bluetoothOutput: session.currentRoute.outputs.contains { bluetooth.contains($0.portType) })
    }

    func setCategoryOptions(_ options: Set<MicrophoneRoute.CategoryOption>) throws {
        try session.setCategory(.playAndRecord, mode: .default, options: AVAudioSession.CategoryOptions(options))
    }

    func setPreferredInput(_ kind: InputPortKind?) throws {
        var port: AVAudioSessionPortDescription?
        if let kind {
            port = session.availableInputs?.first { InputPortKind($0.portType) == kind }
            guard port != nil else { throw RouteError.inputUnavailable }
        }
        try session.setPreferredInput(port)
    }

    private enum RouteError: Error { case inputUnavailable }
}

extension RouteChange {
    /// The notification's reason and previous route, reduced to content-free values.
    init(_ note: Notification) {
        let raw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
        switch raw.flatMap(AVAudioSession.RouteChangeReason.init) {
        case .newDeviceAvailable?: reason = .newDeviceAvailable
        case .oldDeviceUnavailable?: reason = .oldDeviceUnavailable
        case .categoryChange?: reason = .categoryChange
        case .override?: reason = .override
        case .wakeFromSleep?: reason = .wakeFromSleep
        case .noSuitableRouteForCategory?: reason = .noSuitableRouteForCategory
        case .routeConfigurationChange?: reason = .routeConfigurationChange
        default: reason = .unknown
        }
        let previous = note.userInfo?[AVAudioSessionRouteChangePreviousRouteKey] as? AVAudioSessionRouteDescription
        previousInputs = previous?.inputs.map { InputPortKind($0.portType) } ?? []
    }
}
