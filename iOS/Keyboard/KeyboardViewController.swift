import SwiftUI
import UIKit

/// The primary view. Conforming to `UIInputViewAudioFeedback` lets key presses play the system
/// keyboard click, which follows the user's Keyboard Clicks setting.
final class KeyboardInputView: UIInputView, UIInputViewAudioFeedback {
    var enableInputClicksWhenVisible: Bool { true }
}

/// The extension's principal class (`SorelloKeyboard.KeyboardViewController`): the SwiftUI top row
/// above the UIKit key area, the menu panel, the text proxy, and field changes.
final class KeyboardViewController: UIInputViewController, KeyboardTextTarget {
    private lazy var client = KeyboardDictationClient()
    private let keyArea = KeyAreaView()
    private lazy var input = KeyboardInput(controller: self, keyArea: keyArea)
    private let chrome = KeyboardChrome()
    private let swipeStrip = SwipeStripModel()
    private let neverCorrect = NeverCorrectPromptModel()
    private let dictionaryOffer = DictionaryOfferModel()
    private let barControls = BarControlFrames()
    private var bar: UIHostingController<DictationBarView>?
    private var menuPanel: UIHostingController<MenuPanelView>?
    private var barHeight: NSLayoutConstraint?
    private var keyAreaTop: NSLayoutConstraint?
    private var totalHeight: NSLayoutConstraint?
    private var trackpadHaptics: UIImpactFeedbackGenerator?
    private var appliedGeometry: (width: Double, environment: KeyboardEnvironment)?

    /// Current display environment for Apple-matched keyboard geometry (`KeyboardMetrics`).
    private var currentEnvironment: KeyboardEnvironment {
        let screen = viewIfLoaded?.window?.windowScene?.screen
        let screenSize = screen?.bounds.size ?? .zero
        let scaleRatio: Double = if let screen, screen.scale > 0 { Double(screen.nativeScale / screen.scale) } else { 1.0 }
        return KeyboardEnvironment(
            screenWidth: Double(screenSize.width),
            screenHeight: Double(screenSize.height),
            isCompact: traitCollection.verticalSizeClass == .compact,
            showsGlobe: needsInputModeSwitchKey,
            displayScaleRatio: scaleRatio,
            osMajorVersion: ProcessInfo.processInfo.operatingSystemVersion.majorVersion,
            isPhone: traitCollection.userInterfaceIdiom == .phone)
    }

    /// Key-area and top-row heights for the current display environment, matching Apple's system keyboard.
    /// The bar's hosting view also reaches `stopReach` down behind the top row, for Stop's tap area and the
    /// candidate strip's.
    private func heights(for width: Double, environment env: KeyboardEnvironment) -> (bar: CGFloat, keys: CGFloat, stopReach: CGFloat) {
        let effectiveWidth = width > 0 ? width : (env.screenWidth > 0 ? env.screenWidth : (env.isCompact ? 874 : 402))
        let keyH = KeyboardMetrics.keyAreaHeight(width: effectiveWidth, environment: env)
        let metrics = KeyboardMetrics(width: effectiveWidth, height: keyH, environment: env)
        let bar = env.isCompact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight
        return (CGFloat(bar), CGFloat(keyH), CGFloat(KeyboardMetrics.stopReachIntoKeys(metrics: metrics)))
    }

    /// Synchronizes the key area, bar and height constraints with the live display environment and view width.
    private func syncKeyboardGeometry() {
        let env = currentEnvironment
        let width = Double(view.bounds.width)
        keyArea.showsGlobe = env.showsGlobe
        if appliedGeometry?.width == width, appliedGeometry?.environment == env { return }
        appliedGeometry = (width, env)
        keyArea.keyboardEnvironment = env
        if chrome.keyboardEnvironment != env { chrome.keyboardEnvironment = env }
        let h = heights(for: width, environment: env)
        barHeight?.constant = h.bar + h.stopReach
        keyAreaTop?.constant = h.bar
        totalHeight?.constant = h.bar + h.keys
    }

    /// Whether a touch above the key area (in its coordinates) goes to the keys: one in the bar away from its
    /// controls (ARCHITECTURE.md, "Reach and touch regions", The bar outside its controls), never while the menu
    /// panel is open.
    private func keysTakeTouch(above point: CGPoint) -> Bool {
        guard !chrome.isMenuOpen, let barView = bar?.view else { return false }
        let inBar = keyArea.convert(point, to: barView)
        return KeyboardMetrics.barPointGoesToKeys(x: Double(inBar.x), y: Double(inBar.y), barHeight: shownBarHeight(barView),
                                                  compact: traitCollection.verticalSizeClass == .compact,
                                                  controls: barControls.rects)
    }

    /// Whether a touch in the key area (in its coordinates) is the bar's, through its hosting view behind the keys
    /// (ARCHITECTURE.md, "Reach and touch regions"): one in the Stop capsule's reach into the top row while dictation is
    /// starting or recording, or in the gap above the top row under the candidate strip (not on the emoji panel). Only
    /// frames now count, never ones a control left, and for a moment after a recording ends Stop's former area.
    private func barTakesTouch(in point: CGPoint) -> Bool {
        guard !chrome.isMenuOpen, let barView = bar?.view else { return false }
        let inBar = keyArea.convert(point, to: barView)
        let barHeight = shownBarHeight(barView)
        // The emoji panel has no top row: its grid keeps the gap.
        if keyArea.keyLayer != .emoji,
           KeyboardMetrics.keyPointGoesToCandidates(x: Double(inBar.x), y: Double(point.y), barHeight: barHeight,
                                                    strip: barControls.frame(of: "strip")) {
            return true
        }
        // Just after a recording ends Stop's former reach still takes the touch, and nothing there acts on it: a quick
        // second tap on Stop never types (`BarControlRegions.stopGuard`).
        return [barControls.frame(of: "start"), barControls.stopGuard].contains { start in
            KeyboardMetrics.keyPointGoesToStart(x: Double(inBar.x), y: Double(point.y), barHeight: barHeight, start: start)
        }
    }

    /// The bar's drawn height: from its top to the key area's.
    private func shownBarHeight(_ barView: UIView) -> Double {
        Double(keyArea.convert(CGPoint.zero, to: barView).y)
    }

    override func loadView() {
        let keyboardView = KeyboardInputView(frame: .zero, inputViewStyle: .keyboard)
        inputView = keyboardView
        if viewIfLoaded !== keyboardView { view = keyboardView }
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        client.target = self
        keyArea.delegate = input
        keyArea.inputModeController = self
        keyArea.keyHapticsAllowed = { [weak self] in self?.client.keyHapticsAllowed ?? false }
        input.onTrackpadChange = { [weak self] active in self?.trackpadChanged(active) }
        input.onUndoAvailabilityChanged = { [weak self] in
            self?.client.publishUndoState()
            self?.refreshPunctuation()
        }
        input.trackpadMultipliers = { [weak self] in self?.cursorMultipliers ?? (1, 1) }
        input.onTouchRateMeasured = { [weak self] rate, scale in self?.recordTouchRate(rate, scale: scale) }
        input.fieldLayout = { [weak self] in self?.layoutForGesture() ?? FieldLayoutParameters.standard.defaultLayout }
        // Read at each commit key: autocorrect needs the App Group (Full Access).
        input.sharedSettings = { [weak self] in self?.fieldSettings }
        input.onSwipeStripChanged = { [weak self] in
            guard let self else { return }
            swipeStrip.show(input.swipeStrip)
        }
        input.onNeverCorrectOfferChanged = { [weak self] in
            guard let self else { return }
            neverCorrect.show(input.neverCorrectOffer)
        }
        input.onCorrectionOfferChanged = { [weak self] in
            guard let self else { return }
            // Only with Full Access, which the watch needed to start (ARCHITECTURE.md, "Dictation corrections").
            dictionaryOffer.show(hasFullAccess ? input.correctionOffer : nil)
        }
        input.onTextMayHaveChanged = { [weak self] in
            guard let self else { return }
            updateReturnKey()
            if chrome.punctuation != nil { refreshPunctuation() }
        }
        // Swipe typing comes on once its bundle has loaded off the main thread.
        input.loadSwipeEngine()

        let bar = UIHostingController(rootView: DictationBarView(
            client: client, chrome: chrome, swipe: swipeStrip, neverCorrect: neverCorrect, dictionaryOffer: dictionaryOffer,
            controls: barControls,
            onMenu: { [weak self] in self?.setMenu(visible: self?.chrome.isMenuOpen != true) },
            onAction: { [weak self] in self?.setMenu(visible: false) },
            onPunctuation: { [weak self] action, shown in
                self?.input.applyPunctuation(action, shown: shown)
            },
            onCandidate: { [weak self] index in self?.input.chooseSwipeCandidate(at: index) },
            onNeverCorrect: { [weak self] in self?.input.acceptNeverCorrect() },
            onAddToDictionary: { [weak self] in
                guard let self, let offer = input.acceptCorrectionOffer() else { return }
                client.addToDictionary(offer)
            }))
        // The bar draws its own touchable background (`DictationBarView`): its hosting view reaches behind the keys.
        bar.view.backgroundColor = .clear
        bar.safeAreaRegions = []
        bar.view.translatesAutoresizingMaskIntoConstraints = false
        addChild(bar)
        view.addSubview(bar.view)
        bar.didMove(toParent: self)
        self.bar = bar

        // Added after the bar, so key callouts on the top row draw over it.
        keyArea.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(keyArea)

        let initialEnv = currentEnvironment
        let heights = self.heights(for: Double(view.bounds.width), environment: initialEnv)
        let barHeight = bar.view.heightAnchor.constraint(equalToConstant: heights.bar + heights.stopReach)
        let keyAreaTop = keyArea.topAnchor.constraint(equalTo: view.topAnchor, constant: heights.bar)
        // Just below required, so the system's own height wins while it animates a rotation.
        let totalHeight = view.heightAnchor.constraint(equalToConstant: heights.bar + heights.keys)
        totalHeight.priority = UILayoutPriority(999)
        NSLayoutConstraint.activate([
            bar.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            bar.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            bar.view.topAnchor.constraint(equalTo: view.topAnchor),
            barHeight,
            keyArea.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            keyArea.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            keyAreaTop,
            keyArea.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            totalHeight,
        ])
        self.barHeight = barHeight
        self.keyAreaTop = keyAreaTop
        self.totalHeight = totalHeight
        keyArea.takesTouchAbove = { [weak self] point in self?.keysTakeTouch(above: point) ?? false }
        keyArea.yieldsTouch = { [weak self] point in self?.barTakesTouch(in: point) ?? false }
        registerForTraitChanges([UITraitVerticalSizeClass.self, UITraitHorizontalSizeClass.self]) { (controller: KeyboardViewController, _: UITraitCollection) in
            controller.syncKeyboardGeometry()
        }
    }

    override func viewWillLayoutSubviews() {
        syncKeyboardGeometry()
        super.viewWillLayoutSubviews()
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        syncKeyboardGeometry()
        // Settings changed in the app while the keyboard was hidden apply from here.
        refreshSharedSettings()
        documentDidChange()
        input.reset()
        let settings = fieldSettings
        requestTypingModels(settings: settings)
        // Left-handed mirrors the dictation controls (ARCHITECTURE.md, "Top row"); like the others, read on appearing.
        let leftHanded = settings?.leftHanded ?? false
        if chrome.leftHanded != leftHanded { chrome.leftHanded = leftHanded }
        // The words never to correct, from the App Group (read, like `fieldSettings`, only with Full Access).
        input.configureNeverCorrect(store: settings?.autocorrectEnabled == true
                                    ? SorelloConfiguration.main.flatMap(NeverCorrectStore.init(configuration:)) : nil)
        client.start()
    }

    /// Typing models (ARCHITECTURE.md, "Swipe typing", "Soft key edges", "Word autocorrect") are shared process-wide and
    /// requested on each appearance, and after an in-keyboard dictation during which a memory warning evicted them, so
    /// they reload cleanly (no-op while already cached). Soft key edges and autocorrect stay off without Full Access.
    private func requestTypingModels(settings: SorelloSettings?) {
        input.loadSwipeEngine()
        input.configureSoftKeyEdges(enabled: settings?.softKeyEdgesEnabled ?? false)
        input.configureAutocorrect(enabled: settings?.autocorrectEnabled ?? false)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        // Our Start button is the dictation key, so iOS drops its own microphone from
        // the bar under the keyboard on Face ID iPhones. iOS ignores this until the
        // keyboard is connected to the text field, so it is set here, not in viewDidLoad.
        hasDictationKey = true
        #if SORELLO_KEYBOARD_DICTATION
        client.didAppear()
        #endif
    }

    #if SORELLO_KEYBOARD_DICTATION
    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        // Hiding ends an in-keyboard dictation at once (ARCHITECTURE.md, "In-keyboard dictation (experiment)").
        client.willHide()
    }
    #endif

    override func didReceiveMemoryWarning() {
        super.didReceiveMemoryWarning()
        #if SORELLO_KEYBOARD_DICTATION
        let dictationRunning = client.isLocalDictationRunning || KeyboardSpeech.hasRunningAttempt
        input.memoryWarning(dictationRunning: dictationRunning)
        client.memoryWarning()
        #else
        input.memoryWarning(dictationRunning: false)
        #endif
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        client.stop()
        input.stop()
        fieldProfile.forget()
        setMenu(visible: false)
    }

    override func textDidChange(_ textInput: UITextInput?) {
        super.textDidChange(textInput)
        documentDidChange()
        input.hostChanged(textChanged: true)
        updateReturnKey()
    }

    override func selectionDidChange(_ textInput: UITextInput?) {
        super.selectionDidChange(textInput)
        readField()
        input.hostChanged(textChanged: false)
        updateReturnKey()
    }

    override func textWillChange(_ textInput: UITextInput?) {
        super.textWillChange(textInput)
        readField()
    }

    private func refreshPunctuation() {
        let next = input.punctuation
        if chrome.punctuation != next { chrome.punctuation = next }
    }

    private func documentDidChange() {
        let proxy = textDocumentProxy
        client.documentChanged(to: proxy.documentIdentifierIfAvailable)
        keyArea.returnKeyType = proxy.returnKeyType ?? .default
        keyArea.field = Self.field(for: proxy.keyboardType ?? .default)
        // The appearance is never pinned from `proxy.keyboardAppearance`: the keyboard's window traits follow the
        // host's keyboard backdrop, live switches included. The proxy's value is the host's appearance when it last
        // sent its traits, so a host that missed a switch in the background reports the old one (ARCHITECTURE.md,
        // "Top row", Appearance and accessibility).
        updateReturnKey()
        readField()
    }

    /// The field's own keys (`KeyboardField`): email, URL and web search fields; everything else is standard.
    private static func field(for type: UIKeyboardType) -> KeyboardField {
        switch type {
        case .emailAddress: return .email
        case .URL: return .url
        case .webSearch: return .webSearch
        default: return .standard
        }
    }

    /// `enablesReturnKeyAutomatically` (`ReturnKeyRule`): Return is disabled while the field has no text.
    private func updateReturnKey() {
        let enabled = ReturnKeyRule.isEnabled(enablesAutomatically: textDocumentProxy.enablesReturnKeyAutomatically ?? false,
                                              hasText: input.fieldHasText)
        if keyArea.returnKeyEnabled != enabled { keyArea.returnKeyEnabled = enabled }
    }

    // MARK: Field layout

    /// Layout choices made in this keyboard instance; they also apply when the App Group cannot be
    /// written (no Full Access).
    private var layoutChoices: [String: FieldLayout] = [:]

    /// Remembered choices, the soft-key-edge and autocorrect switches and the trackpad multipliers live in the
    /// App Group. iOS lets a keyboard without Full Access read it but not write it; Sorello reads it only with Full
    /// Access, so these typing features stay off without it. One handle is kept, renewed each time the keyboard
    /// appears; its values are read from the suite at each use.
    private var fieldSettings: SorelloSettings? {
        guard hasFullAccess else { return nil }
        if appGroupSettings == nil, let configuration = SorelloConfiguration.main {
            appGroupSettings = SorelloSettings(configuration: configuration)
        }
        return appGroupSettings
    }

    private var appGroupSettings: SorelloSettings?

    /// The remembered choices, read once per appearance: the field is read at every cursor move and keystroke.
    private var storedLayouts = FieldLayoutOverrideCache()

    /// The keyboard appears: the next uses read the App Group again.
    private func refreshSharedSettings() {
        appGroupSettings = nil
        storedLayouts.invalidate()
    }

    /// The field's fingerprint as last read with a field identity, and the layout of the gesture
    /// running (`FieldProfileTracker`). In memory; forgotten on hiding.
    private var fieldProfile = FieldProfileTracker()

    /// Reads the field's content-free fingerprint (its input traits as raw values, and the unit the
    /// trackpad learned here) and updates the menu's text width. A reading without a field identity is
    /// the proxy's placeholder and is ignored.
    private func readField() {
        let proxy = textDocumentProxy
        let documentID = proxy.documentIdentifierIfAvailable
        fieldProfile.read(FieldFingerprint(traits: FieldTraits(proxy: proxy), unit: input.trackpad.learnedUnit(for: documentID)),
                          documentID: documentID)
        updateLayoutReadout()
    }

    private var layoutOverrides: [String: FieldLayout] {
        let stored = storedLayouts.overrides { fieldSettings?.fieldLayoutOverrides }
        return stored.merging(layoutChoices) { _, chosenHere in chosenHere }
    }

    private func updateLayoutReadout() {
        let layout = fieldProfile.displayedLayout(overrides: layoutOverrides, geometry: fieldGeometry)
        if chrome.layout != layout { chrome.layout = layout }
    }

    /// A trackpad gesture starts: the field is read again, and its layout holds until the finger lifts.
    private func layoutForGesture() -> FieldLayout {
        readField()
        let layout = fieldProfile.gestureBegan(overrides: layoutOverrides, geometry: fieldGeometry)
        updateLayoutReadout()
        return layout
    }

    /// The keyboard's width and orientation: the Messages geometry applies on its own only where it was
    /// measured (portrait iPhones at validated widths).
    private var fieldGeometry: FieldGeometry {
        let width = view.bounds.width > 0 ? view.bounds.width : (view.window?.windowScene?.screen.bounds.width ?? 0)
        let isPortrait = traitCollection.verticalSizeClass == .regular && traitCollection.horizontalSizeClass == .compact
        return FieldGeometry(keyboardWidth: Double(width), isPortrait: isPortrait)
    }

    /// The menu's one-tap switch: the other layout, remembered for this fingerprint with each unit and
    /// with none, so it holds after hiding forgets the learned unit.
    /// Nothing is remembered before the field has been read with its identity.
    private func toggleFieldLayout() {
        readField()
        let layout = fieldProfile.layout(overrides: layoutOverrides, geometry: fieldGeometry).other
        for (key, chosen) in fieldProfile.choiceEntries(layout) {
            layoutChoices[key] = chosen
            fieldSettings?.setFieldLayout(chosen.rawValue, forKey: key)
        }
        // The suite now holds the choice (and may have dropped others past the limit).
        storedLayouts.invalidate()
        updateLayoutReadout()
    }

    // MARK: Trackpad and menu

    private func trackpadChanged(_ active: Bool) {
        if !active {
            // The finger lifted: a fingerprint read meanwhile applies from the next gesture.
            fieldProfile.gestureEnded()
            updateLayoutReadout()
        }
        if active {
            setMenu(visible: false)
            chrome.punctuation = nil
        }
        UIView.animate(withDuration: 0.15) { self.bar?.view.alpha = active ? 0.3 : 1 }
        guard active, client.hapticsAllowed else { return }
        let haptics = trackpadHaptics ?? UIImpactFeedbackGenerator(style: .light, view: view)
        trackpadHaptics = haptics
        haptics.impactOccurred()
    }

    /// The App Group settings are read only with Full Access (`fieldSettings`); without it the defaults apply.
    private var cursorMultipliers: (sensitivity: Double, acceleration: Double) {
        guard let settings = fieldSettings else { return (1, 1) }
        return (settings.cursorSensitivity, settings.cursorAcceleration)
    }

    /// Diagnostics: the measured touch rate and step scale, numbers only, at most once per gesture.
    /// Written only with Full Access, when the App Group is reachable.
    private func recordTouchRate(_ rate: Double, scale: Double) {
        guard let settings = fieldSettings else { return }
        settings.recordCursorTouchRate(rate, eventStepScale: scale)
    }

    /// The menu panel covers the key area, its keys faded as the bar's controls are (`MenuCover`) so they do not look
    /// live, over the untinted backdrop; a tap outside its card, or on the menu button, closes it.
    private func setMenu(visible: Bool) {
        if chrome.isMenuOpen != visible { chrome.isMenuOpen = visible }
        let keysAlpha = CGFloat(visible ? MenuCover.dimmedAlpha : 1)
        if keyArea.alpha != keysAlpha {
            UIView.animate(withDuration: UIAccessibility.isReduceMotionEnabled ? 0 : 0.15) { self.keyArea.alpha = keysAlpha }
        }
        if visible, menuPanel == nil {
            keyArea.cancelAllTouches()
            readField()
            let panel = UIHostingController(rootView: MenuPanelView(
                client: client, chrome: chrome,
                onClose: { [weak self] in self?.setMenu(visible: false) },
                onToggleLayout: { [weak self] in self?.toggleFieldLayout() }))
            // Touchable, never a tint: a tint over the keyboard shows a seam under the band iOS draws above it.
            panel.view.backgroundColor = KeyAreaView.touchableBackground
            panel.safeAreaRegions = []
            panel.view.translatesAutoresizingMaskIntoConstraints = false
            addChild(panel)
            view.addSubview(panel.view)
            NSLayoutConstraint.activate([
                panel.view.leadingAnchor.constraint(equalTo: keyArea.leadingAnchor),
                panel.view.trailingAnchor.constraint(equalTo: keyArea.trailingAnchor),
                panel.view.topAnchor.constraint(equalTo: keyArea.topAnchor),
                panel.view.bottomAnchor.constraint(equalTo: keyArea.bottomAnchor),
            ])
            panel.didMove(toParent: self)
            menuPanel = panel
        } else if !visible, let panel = menuPanel {
            panel.willMove(toParent: nil)
            panel.view.removeFromSuperview()
            panel.removeFromParent()
            menuPanel = nil
        }
    }

    // MARK: KeyboardTextTarget

    var documentID: UUID? { textDocumentProxy.documentIdentifierIfAvailable }

    var contextBeforeInput: String? { textDocumentProxy.documentContextBeforeInput }

    var contextAfterInput: String? { textDocumentProxy.documentContextAfterInput }

    var feedbackView: UIView? { viewIfLoaded }

    func insert(_ text: String, watching requestID: UUID?) {
        input.insertDictation(text, watching: hasFullAccess ? requestID : nil)
    }

    func dictationStarting() {
        input.endCorrectionWatch()
        refreshPunctuation()
    }

    func localDictationStarted() {
        input.prepareForDictation()
    }

    func localDictationEnded(keyboardShown: Bool) {
        if input.dictationEnded(keyboardShown: keyboardShown) { requestTypingModels(settings: fieldSettings) }
    }

    var isEditingBusy: Bool { input.isBusy }

    var canUndoLastDictation: Bool { input.canUndoLastDictation }

    func undoLastDictation() {
        input.undoLastDictation()
    }

    func openContainingApp(_ url: URL, completion: @escaping @MainActor @Sendable (Bool) -> Void) -> Bool {
        HostAppLauncher.open(url, from: self, completion: completion)
    }
}

extension UITextDocumentProxy {
    /// `documentIdentifier` is imported as a non-optional `UUID`, but the proxy returns nil while a
    /// field connects or goes away, and bridging that nil traps (seen in the simulator). Reading it
    /// through Objective-C yields an optional instead; nil never matches a binding or an undo.
    var documentIdentifierIfAvailable: UUID? {
        guard let object = self as? NSObject, object.responds(to: NSSelectorFromString("documentIdentifier")) else {
            return nil
        }
        return object.value(forKey: "documentIdentifier") as? UUID
    }
}
