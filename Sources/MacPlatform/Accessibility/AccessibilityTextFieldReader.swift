import ApplicationServices
import DictionaryKit
import Foundation

/// The Accessibility reference inside a `TextFieldTarget` made by `AccessibilityTextFieldReader`. Only that reader
/// makes these and reads them back.
struct AXElementHandle: @unchecked Sendable {
    // Safe: an AXUIElement is an immutable reference to an element in another process, and the Accessibility API
    // may be called with it from any thread. Nothing here mutates it; every call goes through the system's own
    // messaging, which the reader bounds with a timeout.
    let element: AXUIElement

    init(element: AXUIElement, timeout: Float) {
        AXUIElementSetMessagingTimeout(element, timeout)
        self.element = element
    }
}

/// Optional batched reads for `AccessibilityTextFieldReader`, reducing Mach IPCs while preserving every
/// `TextFieldReading` invariant.
protocol BatchTextFieldReading: TextFieldReading {
    /// Reads the selected range and character count of `target` in one Accessibility message.
    func selectionAndCharacterCount(_ target: TextFieldTarget) -> (selection: TextFieldRange, count: Int)?
}

/// Result of reading one Accessibility attribute, distinguishing a missing attribute from an error in one IPC.
enum AXAttributeRead<Value> {
    case value(Value)
    case absent
    case error
}

/// Reads the focused text field of the app in front through Accessibility, for the insertion context and the
/// correction watch (ARCHITECTURE.md, section 6, "Accessibility reads"). It reads another app's text, so every
/// call is bounded: each element it uses gets a short messaging timeout, only the role, subrole, focus, character
/// count, selection and `AXStringForRange` attributes are read, and the whole `AXValue` is never requested, not
/// even when range reads are unsupported. A field that is secure, or whose security cannot be established, reads
/// as nothing. Nothing read is logged.
///
/// The calls block until the other app answers or the timeout passes, so callers run them on a queue of their own,
/// never on the main thread or the cooperative pool.
public final class AccessibilityTextFieldReader: BatchTextFieldReading {
    /// How long one Accessibility message may wait for the other app before it fails.
    public static let messagingTimeout: Float = 0.25

    private static let textRoles: Set<String> = [kAXTextAreaRole, kAXTextFieldRole, kAXComboBoxRole]

    private let ownPID = ProcessInfo.processInfo.processIdentifier
    private let systemWide: AXElementHandle

    /// A reader for the app in front. It holds only the system-wide handle, so one instance may serve every caller.
    public init() {
        systemWide = AXElementHandle(element: AXUIElementCreateSystemWide(), timeout: Self.messagingTimeout)
    }

    /// Whether Sorello is trusted for Accessibility. Only reads the state; never prompts.
    public func isTrusted() -> Bool { AXIsProcessTrusted() }

    public func captureFocusedTextField() -> TextFieldTarget? {
        guard let (pid, element) = focusedElement(), pid != ownPID, isEditableText(element) else { return nil }
        return TextFieldTarget(pid: pid, element: AXElementHandle(element: element, timeout: Self.messagingTimeout))
    }

    public func check(_ target: TextFieldTarget) -> TextFieldCheck {
        guard let element = axElement(target) else { return .failed }
        guard let (pid, focused) = focusedElement() else { return .failed }
        guard pid == target.pid, CFEqual(focused, element) else { return .focusChanged }
        switch stringAttributeResult(element, kAXSubroleAttribute) {
        case .value(let subrole): return subrole == kAXSecureTextFieldSubrole ? .secure : .ok
        case .absent: return .ok
        case .error: return .failed
        }
    }

    public func characterCount(_ target: TextFieldTarget) -> Int? {
        guard let element = axElement(target),
              case .value(let value) = copyAttributeResult(element, kAXNumberOfCharactersAttribute) else { return nil }
        return Self.parseCharacterCount(value)
    }

    public func selectedRange(_ target: TextFieldTarget) -> TextFieldRange? {
        guard let element = axElement(target),
              case .value(let value) = copyAttributeResult(element, kAXSelectedTextRangeAttribute) else { return nil }
        return Self.parseSelectedRange(value)
    }

    func selectionAndCharacterCount(_ target: TextFieldTarget) -> (selection: TextFieldRange, count: Int)? {
        guard let element = axElement(target) else { return nil }
        let results = copyMultipleAttributes(element, [kAXSelectedTextRangeAttribute, kAXNumberOfCharactersAttribute])
        guard results.count == 2,
              case .value(let rawSelection) = results[0],
              case .value(let rawCount) = results[1],
              let selection = Self.parseSelectedRange(rawSelection),
              let count = Self.parseCharacterCount(rawCount) else { return nil }
        return (selection, count)
    }

    public func string(_ target: TextFieldTarget, range: TextFieldRange) -> String? {
        guard let element = axElement(target), range.location >= 0, range.length >= 0 else { return nil }
        var cfRange = CFRange(location: range.location, length: range.length)
        guard let parameter = AXValueCreate(.cfRange, &cfRange) else { return nil }
        var value: CFTypeRef?
        let error = AXUIElementCopyParameterizedAttributeValue(
            element, kAXStringForRangeParameterizedAttribute as CFString, parameter, &value)
        guard error == .success, let value, CFGetTypeID(value) == CFStringGetTypeID() else { return nil }
        return unsafeDowncast(value, to: CFString.self) as String
    }

    // MARK: - Helpers

    /// The element inside a target this reader made. Any other payload gives nil, so a target from somewhere else
    /// fails its reads instead of crashing.
    private func axElement(_ target: TextFieldTarget) -> AXUIElement? {
        (target.element as? AXElementHandle)?.element
    }

    /// The system-wide focused element and its process, with a timeout set on the element. The focused application
    /// must own the element. Uses single attribute reads because `AXUIElementCopyMultipleAttributeValues` rejects the
    /// pid-0 system-wide element with `kAXErrorInvalidUIElement`.
    private func focusedElement() -> (Int32, AXUIElement)? {
        guard case .value(let focusedApp) = copyAttributeResult(systemWide.element, kAXFocusedApplicationAttribute),
              CFGetTypeID(focusedApp) == AXUIElementGetTypeID(),
              case .value(let focused) = copyAttributeResult(systemWide.element, kAXFocusedUIElementAttribute),
              CFGetTypeID(focused) == AXUIElementGetTypeID() else { return nil }
        let app = unsafeDowncast(focusedApp, to: AXUIElement.self)
        let element = unsafeDowncast(focused, to: AXUIElement.self)
        var appPID: pid_t = 0, elementPID: pid_t = 0
        guard AXUIElementGetPid(app, &appPID) == .success, AXUIElementGetPid(element, &elementPID) == .success,
              appPID == elementPID, appPID > 0 else { return nil }
        AXUIElementSetMessagingTimeout(element, Self.messagingTimeout)
        return (appPID, element)
    }

    /// An editable text area, text field or combo box that is not secure.
    private func isEditableText(_ element: AXUIElement) -> Bool {
        let results = copyMultipleAttributes(element, [kAXRoleAttribute, kAXSubroleAttribute])
        guard results.count == 2,
              case .value(let role) = Self.asString(results[0]), Self.textRoles.contains(role) else { return false }
        switch Self.asString(results[1]) {
        case .value(let subrole): guard subrole != kAXSecureTextFieldSubrole else { return false }
        case .absent: break
        case .error: return false
        }
        var settable = DarwinBoolean(false)
        guard AXUIElementIsAttributeSettable(element, kAXValueAttribute as CFString, &settable) == .success else {
            return false
        }
        return settable.boolValue
    }

    func copyMultipleAttributes(_ element: AXUIElement, _ attributes: [String]) -> [AXAttributeRead<CFTypeRef>] {
        let cfAttributes = attributes.map { $0 as CFString } as CFArray
        var values: CFArray?
        let error = AXUIElementCopyMultipleAttributeValues(element, cfAttributes, [], &values)
        if error == .success, let values, CFArrayGetCount(values) == attributes.count {
            var results: [AXAttributeRead<CFTypeRef>] = []
            results.reserveCapacity(attributes.count)
            for index in 0..<attributes.count {
                guard let raw = CFArrayGetValueAtIndex(values, index) else {
                    results.append(.error)
                    continue
                }
                let value = Unmanaged<CFTypeRef>.fromOpaque(raw).takeUnretainedValue()
                results.append(Self.decodeBatchedValue(value))
            }
            return results
        }
        if error == .notImplemented || error == .attributeUnsupported || error == .illegalArgument || error == .failure {
            return attributes.map { copyAttributeResult(element, $0) }
        }
        return Array(repeating: .error, count: attributes.count)
    }

    static func decodeBatchedValue(_ value: CFTypeRef) -> AXAttributeRead<CFTypeRef> {
        if CFGetTypeID(value) == AXValueGetTypeID() {
            let axValue = unsafeDowncast(value, to: AXValue.self)
            if AXValueGetType(axValue) == .axError {
                var axError = AXError.failure
                guard AXValueGetValue(axValue, .axError, &axError) else { return .error }
                return (axError == .noValue || axError == .attributeUnsupported) ? .absent : .error
            }
        }
        return .value(value)
    }

    private func copyAttributeResult(_ element: AXUIElement, _ attribute: String) -> AXAttributeRead<CFTypeRef> {
        var value: CFTypeRef?
        let error = AXUIElementCopyAttributeValue(element, attribute as CFString, &value)
        if error == .success, let value { return .value(value) }
        if error == .noValue || error == .attributeUnsupported { return .absent }
        return .error
    }

    private func stringAttributeResult(_ element: AXUIElement, _ attribute: String) -> AXAttributeRead<String> {
        Self.asString(copyAttributeResult(element, attribute))
    }

    private static func asString(_ read: AXAttributeRead<CFTypeRef>) -> AXAttributeRead<String> {
        switch read {
        case .value(let value):
            guard CFGetTypeID(value) == CFStringGetTypeID() else { return .error }
            return .value(unsafeDowncast(value, to: CFString.self) as String)
        case .absent:
            return .absent
        case .error:
            return .error
        }
    }

    private static func parseCharacterCount(_ value: CFTypeRef) -> Int? {
        guard CFGetTypeID(value) == CFNumberGetTypeID() else { return nil }
        var count = 0
        guard CFNumberGetValue(unsafeDowncast(value, to: CFNumber.self), .cfIndexType, &count), count >= 0 else {
            return nil
        }
        return count
    }

    private static func parseSelectedRange(_ value: CFTypeRef) -> TextFieldRange? {
        guard CFGetTypeID(value) == AXValueGetTypeID() else { return nil }
        let axValue = unsafeDowncast(value, to: AXValue.self)
        var range = CFRange()
        guard AXValueGetType(axValue) == .cfRange, AXValueGetValue(axValue, .cfRange, &range),
              range.location >= 0, range.length >= 0, range.location <= Int.max - range.length else { return nil }
        return TextFieldRange(location: range.location, length: range.length)
    }
}
