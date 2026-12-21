import Foundation

/// The text document as the editing side sees it: `UITextDocumentProxy` in the keyboard, a fake in
/// tests. Context is read in memory only and never stored beyond the rules below.
protocol TextDocument: AnyObject {
    /// The field's identity (`documentIdentifier`); nil while a field connects or goes away.
    var documentID: UUID? { get }
    var contextBefore: String? { get }
    var contextAfter: String? { get }
    var isSecure: Bool { get }
    /// Only for a punctuation edit. UIKit may omit the middle of a selection.
    var selectedText: String? { get }
    var hasSelection: Bool { get }
    func insertText(_ text: String)
    func deleteBackward()
}

/// Whatever issues its own adjustments and can tell its own callbacks apart: the trackpad.
protocol AdjustmentOwner: AnyObject {
    /// A gesture is running or settling.
    var isActive: Bool { get }
    /// `textDidChange`: consumes the expectation it matches; false for an outside change.
    func acknowledge(before: String?, after: String?) -> Bool
    /// `textDidChange`, asked before anything else: only a report of an adjustment as it was issued
    /// (WebKit reports each adjustment so first), which may look like the report of our last edit.
    func acknowledgeAsIssued(before: String?, after: String?) -> Bool
    /// `selectionDidChange`: whether it matches an adjustment still owed a callback; consumes nothing.
    func fits(before: String?, after: String?) -> Bool
    /// Only edits made before this may be echoed now (nil: any), while adjustments still owe reports.
    var echoCutoff: TimeInterval? { get }
    /// A `textDidChange` that is not an echo of our edits: it pays the oldest report owed.
    func reportArrived()
}

extension AdjustmentOwner {
    func acknowledgeAsIssued(before: String?, after: String?) -> Bool { false }
    var echoCutoff: TimeInterval? { nil }
    func reportArrived() {}
}

/// The editing side's bookkeeping, independent of UIKit (ARCHITECTURE.md, "Editing core" and "Undo last
/// dictation"):
/// - **Field identity.** A nil `documentIdentifier` never matches anything; a different one ends
///   everything that belonged to the old field.
/// - **Edit generation.** Advances on every edit the current owner did not make: typing, each delete,
///   a dictated insertion, a focus change, hiding, and any host callback nothing of ours explains.
///   Owners (a trackpad gesture, a dictated insertion) remember the generation they started at.
/// - **Attribution.** A callback is the trackpad's only if it matches the expected outcome of an
///   adjustment still owed one (consumed once). A callback that shows the context one of our own
///   recent inserts or deletes left is a report of our edits (`ownEdit`, at most one per edit, within
///   `ownEditLifetime`): never an outside change, so it never ends a gesture or anything typed. A
///   report a gesture still owes is never taken for the echo of an edit made after its adjustment.
///   Anything else is an outside change.
/// - **Dictation undo**, through `UndoTracker`, never while text is selected, and failing closed:
///   every callback that is not a pending trackpad adjustment's own ends it for good, our own edits'
///   reports included (UIKit sends none for them, so no allowance is made; a host that reports them
///   loses Undo). No time windows.
/// - **Dictation corrections**, through `DictationCorrectionWatch` (ARCHITECTURE.md, "Dictation corrections"): a
///   dictation inserted with its request is watched in its field. Edits never end the watch; they restart its wait.
///   Another field, hiding, another dictation and its own Undo end it.
final class EditingCore {
    enum CallbackOutcome: Equatable {
        /// An outcome of a pending trackpad adjustment.
        case own
        /// The report of one of our own inserts or deletes. The undo is gone; nothing else changes.
        case ownEdit
        /// Anything else: the generation advanced, and the undo is gone.
        case outside
        /// Another field (or none): everything bound to the old one is gone.
        case newField
    }

    /// Our own recent edits whose reports may still arrive, at most this many, for at most this long.
    static let ownEditLimit = 32
    static let ownEditLifetime: TimeInterval = 1

    let document: TextDocument
    weak var adjustments: AdjustmentOwner?
    private(set) var documentID: UUID?
    private(set) var generation = 0
    private(set) var undo = UndoTracker()
    private(set) var correction = DictationCorrectionWatch()
    private var selectionContext: SelectionContext?
    private var dictatedContext: (view: SelectionContext, insertedAt: TimeInterval, lifetime: TimeInterval)?

    /// The one-shot Undo expiry also retires a local dictation's fingerprint after selecting text.
    var hasDictatedContext: Bool { dictatedContext != nil }

    private func forgetSelectionEvidence() {
        selectionContext = nil
        dictatedContext = nil
    }
    /// The contexts our own recent edits left, as hashes (no text is kept), oldest first.
    private var ownEdits: [(state: String, at: TimeInterval)] = []

    init(document: TextDocument) {
        self.document = document
    }

    // MARK: Fields

    /// The keyboard appeared: start fresh in whatever field it serves.
    func reset() {
        documentID = document.documentID
        invalidate()
        observeSelectionContext()
    }

    /// The keyboard is hiding: forget the field and everything bound to it, at once.
    func hide() {
        documentID = nil
        invalidate()
    }

    /// The proxy already serves a field other than the one the last callback showed (a key typed before
    /// the new field's first callback): adopt it now, as that callback would. True if it changed.
    func adoptCurrentField() -> Bool {
        guard document.documentID != documentID else { return false }
        documentID = document.documentID
        invalidate()
        return true
    }

    /// An edit the current owner did not make: typing, a delete, a caret move by the trackpad.
    func userEdit() {
        forgetSelectionEvidence()
        generation &+= 1
        undo.invalidate()
    }

    private func invalidate() {
        forgetSelectionEvidence()
        generation &+= 1
        undo.invalidate()
        correction.end()
        ownEdits = []
    }

    // MARK: Callbacks

    /// A `textDidChange` (`textChanged`) or `selectionDidChange` callback, arriving at `now`.
    func hostChanged(textChanged: Bool, now: TimeInterval) -> CallbackOutcome {
        let current = document.documentID
        // UIKit sends textDidChange for a highlight alone. A caret report is an edit
        // boundary. Two spaces can also be a missing paragraph in an apparent selection.
        if textChanged, !document.hasSelection || document.selectedText?.contains("  ") == true {
            forgetSelectionEvidence()
        }
        defer { observeSelectionContext() }
        guard let current, current == documentID else {
            documentID = current
            invalidate()
            return .newField
        }
        // Any callback in the field restarts the correction's wait and ends its offer.
        correction.activity(at: now)
        let before = document.contextBefore
        let after = document.contextAfter
        // A gesture's report of its oldest adjustment as issued (WebKit) shows the context it was issued in,
        // often the one our last key left: the gesture must hear it, or it reads that stale caret as current.
        // A host that also reported our edits would report that key first; then its own report comes
        // next and is taken below.
        if textChanged, let adjustments, adjustments.isActive, adjustments.acknowledgeAsIssued(before: before, after: after) {
            adjustments.reportArrived()
            return .own
        }
        // Reports arrive in order: those of our own edits come before those of a gesture begun after
        // them, and one of them can look like a gesture's outcome (a probe not yet landed). A report still
        // owed for an adjustment comes before the echo of any edit made after it (ARCHITECTURE.md, "Editing
        // core", Late gesture reports are never echoes), so while one is owed only edits made before
        // `echoCutoff` may be echoed now: none while a finished gesture owes reports (an edit made since ends
        // a gesture, and deleting what was typed can bring back the very state an earlier edit left, so an
        // owed report showing it is no echo).
        if consumeOwnEdit(Self.state(before: before, after: after), madeBefore: adjustments?.echoCutoff, now: now) {
            undo.invalidate()
            return .ownEdit
        }
        if textChanged { adjustments?.reportArrived() }
        if let adjustments, adjustments.isActive,
           textChanged ? adjustments.acknowledge(before: before, after: after) : adjustments.fits(before: before, after: after) {
            return .own
        }
        // Nothing of ours explains it: the undo is gone, and so is anything bound to the document as it
        // was. A report a finished gesture still owed is no different (it has been counted above).
        undo.invalidate()
        generation &+= 1
        return .outside
    }

    /// Call right after one of our own inserts or deletes: the context it left (read from the proxy,
    /// which shows our edits at once), so the host's report of it is never taken for an outside change.
    func recordOwnEdit(now: TimeInterval) {
        forgetSelectionEvidence()
        ownEdits.removeAll { now - $0.at > Self.ownEditLifetime || now < $0.at }
        ownEdits.append((Self.state(before: document.contextBefore, after: document.contextAfter), now))
        if ownEdits.count > Self.ownEditLimit { ownEdits.removeFirst(ownEdits.count - Self.ownEditLimit) }
    }

    /// A report showing what one of our recent edits left. Each edit owes at most one report, and a
    /// report shows the field as it is when it arrives (after later edits, too), so it may show any of
    /// the states still owed; it settles the oldest. Only edits made before `madeBefore` (a gesture's
    /// report still owed) can be reported yet.
    private func consumeOwnEdit(_ state: String, madeBefore owedSince: TimeInterval?, now: TimeInterval) -> Bool {
        ownEdits.removeAll { now - $0.at > Self.ownEditLifetime || now < $0.at }
        let reportable = ownEdits.filter { edit in owedSince.map { edit.at < $0 } ?? true }
        guard reportable.contains(where: { $0.state == state }) else { return false }
        ownEdits.removeFirst()
        return true
    }

    private static func state(before: String?, after: String?) -> String {
        FieldFingerprint.hash((before ?? "") + "\u{0}" + (after ?? ""))
    }

    // MARK: Dictation and undo

    /// Inserts dictated text and records it, with its anchors, for undo. With `watching`, its request, the
    /// dictation is watched for a correction (the caller passes it only with Full Access, for a result that does not
    /// press Return); without, any earlier watch ends.
    func insertDictation(_ text: String, now: TimeInterval, watching requestID: UUID? = nil) {
        guard !text.isEmpty else { return }
        let before = document.contextBefore
        let after = document.contextAfter
        let replacesSelection = document.hasSelection
        generation &+= 1
        document.insertText(text)
        recordOwnEdit(now: now)
        correction.end()
        // Text that replaced a selection is not undone by deleting it alone, nor placed by its anchors.
        guard !replacesSelection else { return undo.invalidate() }
        undo.recordInsertion(text, contextBefore: before, contextAfter: after, documentID: documentID,
                             generation: generation, at: now)
        if let requestID {
            correction.start(requestID: requestID, inserted: text, contextBefore: before, contextAfter: after,
                             documentID: documentID, at: now)
        }
        // Keep the exact insertion including fitted spaces. A prefix or suffix of a repeated
        // sentence cannot establish completeness. The correction watch can outlive this evidence.
        if !document.isSecure, documentID != nil, !text.hasSuffix("\n"),
           let view = SelectionContext(before: before ?? "", selection: text, after: after ?? "", dictation: true) {
            dictatedContext = (view, now, correction.isWatching ? DictationCorrectionWatch.lifetime : UndoTracker.window)
        }
    }

    // MARK: Punctuation

    private func observeSelectionContext() {
        guard currentDocumentID != nil, !document.isSecure, adjustments?.isActive != true, !undo.isUndoing else {
            forgetSelectionEvidence()
            return
        }
        let selected = document.selectedText ?? ""
        // Keep the last independent observation as the handles move. A selection containing
        // punctuation must never become evidence for itself, even on repeated callbacks.
        guard selected.utf16.count <= SelectionContext.limit,
              selected.allSatisfy({ $0.isLetter || $0.isNumber || $0 == "'" || $0 == "’" }) else { return }
        selectionContext = SelectionContext(before: document.contextBefore ?? "", selection: selected,
                                            after: document.contextAfter ?? "")
    }

    private func punctuationEdit(now: TimeInterval) -> PunctuationEdit? {
        guard currentDocumentID != nil, !document.isSecure, adjustments?.isActive != true,
              !undo.isUndoing else { return nil }
        if let selected = document.selectedText, !selected.isEmpty {
            let before = document.contextBefore ?? "", after = document.contextAfter ?? ""
            return PunctuationEdit(selected, besideUndo: false, before: before, after: after, generation: generation) {
                guard let view = SelectionContext(before: before, selection: selected, after: after, dictation: true)
                else { return false }
                if selected.utf16.count <= SelectionContext.limit, view == selectionContext { return true }
                guard let saved = dictatedContext, (0..<saved.lifetime).contains(now - saved.insertedAt) else { return false }
                return saved.view == view
            }
        }
        guard let text = undo.insertion?.text, text.hasSuffix(".") || text.hasSuffix(". "),
              canUndo(now: now), let before = document.contextBefore else { return nil }
        let suffix = text.hasSuffix(". ") ? ". " : "."
        guard before.hasSuffix(suffix), !text.dropLast(suffix.count).hasSuffix(".") else { return nil }
        return PunctuationEdit(suffix, besideUndo: true, before: String(before.dropLast(suffix.count)),
                               after: document.contextAfter ?? "", generation: generation)
    }

    func punctuation(now: TimeInterval) -> PunctuationOffer? { punctuationEdit(now: now)?.offer }

    func applyPunctuation(_ action: PunctuationOffer.Action, shown: PunctuationOffer, now: TimeInterval) -> Bool {
        guard let edit = punctuationEdit(now: now), edit.offer == shown,
              let replacement = edit.replacement(for: action) else { return false }
        if shown.besideUndo {
            guard let mark = action.mark, !document.hasSelection else { return false }
            generation &+= 1
            for _ in replacement { document.deleteBackward() }
            document.insertText(replacement)
            undo.changeEnding(to: mark, generation: generation)
        } else {
            userEdit()
            document.insertText(replacement)
        }
        recordOwnEdit(now: now)
        correction.activity(at: now)
        return true
    }

    // MARK: Dictation corrections

    /// A key, strip choice, swipe or trackpad movement: the correction's wait starts over and its offer ends.
    func correctionActivity(now: TimeInterval) {
        correction.activity(at: now)
    }

    /// Another dictation starts, or the offer was accepted: the watch ends.
    func endCorrectionWatch() {
        dictatedContext = nil
        correction.end()
    }

    /// Ends the watch at its lifetime, and checks the edit once the text has been quiet (never while a trackpad
    /// gesture runs: that is activity).
    func serviceCorrection(now: TimeInterval) {
        correction.expire(now: now)
        expireSelectionEvidence(now: now)
        guard let due = correction.checkDue, now >= due else { return }
        guard adjustments?.isActive != true else { return correction.activity(at: now) }
        correction.check(documentID: currentDocumentID, before: document.contextBefore, after: document.contextAfter,
                         hasSelection: document.hasSelection, now: now)
    }

    func dictationDeletion(now: TimeInterval) -> UndoTracker.Deletion? {
        guard undo.insertion != nil, adjustments?.isActive != true, !document.isSecure,
              !document.hasSelection else { return nil }
        return undo.nextDeletion(documentID: currentDocumentID, generation: generation,
                                 before: document.contextBefore, after: document.contextAfter, now: now)
    }

    /// Recheck even on the first tick. Stop the press if its dictation can no longer be verified.
    func deleteDictationStep(id: Int, now: TimeInterval) -> Bool {
        guard let deletion = dictationDeletion(now: now), deletion.id == id else { return false }
        forgetSelectionEvidence()
        generation &+= 1
        undo.trim(deletion, generation: generation)
        for _ in 0 ..< deletion.count { document.deleteBackward() }
        if deletion.restoreSpace { document.insertText(" ") }
        recordOwnEdit(now: now)
        return true
    }

    func canUndo(now: TimeInterval) -> Bool {
        guard adjustments?.isActive != true, !document.hasSelection else { return false }
        return undo.isOffered(documentID: currentDocumentID, generation: generation, before: document.contextBefore,
                              after: document.contextAfter, now: now)
    }

    /// Starts undoing and deletes what the context proves. Returns `.wait` while the context has not
    /// shown the last deletion yet (call `continueUndo` later), else how it ended.
    func beginUndo(now: TimeInterval) -> UndoTracker.Step {
        guard adjustments?.isActive != true, !undo.isUndoing, !document.hasSelection else { return .stopped }
        // Its own Undo ends the dictation's watch.
        if undo.isOffered(documentID: currentDocumentID, generation: generation, before: document.contextBefore,
                          after: document.contextAfter, now: now) {
            correction.end()
        }
        return run(undo.begin(documentID: currentDocumentID, generation: generation, before: document.contextBefore,
                              after: document.contextAfter, now: now), now: now)
    }

    func continueUndo(now: TimeInterval) -> UndoTracker.Step {
        guard undo.isUndoing else { return .stopped }
        return run(nextUndoStep(now: now), now: now)
    }

    private func expireSelectionEvidence(now: TimeInterval) {
        if let saved = dictatedContext, !(0..<saved.lifetime).contains(now - saved.insertedAt) {
            dictatedContext = nil
        }
    }

    func expireUndo(now: TimeInterval) {
        expireSelectionEvidence(now: now)
        undo.expire(now: now)
    }

    private var currentDocumentID: UUID? {
        guard let current = document.documentID, current == documentID else { return nil }
        return current
    }

    private func nextUndoStep(now: TimeInterval) -> UndoTracker.Step {
        undo.step(documentID: currentDocumentID, generation: generation, before: document.contextBefore,
                  after: document.contextAfter, now: now)
    }

    private func run(_ first: UndoTracker.Step, now: TimeInterval) -> UndoTracker.Step {
        var step = first
        while case .delete(let count) = step {
            // Deleting with text selected would delete the selection instead.
            guard !document.hasSelection else {
                undo.invalidate()
                return .stopped
            }
            for _ in 0 ..< count { document.deleteBackward() }
            recordOwnEdit(now: now)
            step = nextUndoStep(now: now)
        }
        return step
    }
}
