import Carbon.HIToolbox
import Foundation

/// The virtual key that pastes in the current keyboard layout: the key that types "v" while Command is held. On
/// Dvorak that is the key labelled period, on "Dvorak - QWERTY ⌘" it is the QWERTY V key, and a layout that types no
/// "v" at all (Russian, Greek) pastes with the key the system's ASCII-capable layout would use.
public enum PasteKey {
    /// Per-instance cache of the resolved paste key, keyed by the active input source IDs and hardware keyboard type
    /// so layout switches take effect immediately even while the app is inactive (when AppKit suspends distributed
    /// notifications). Holds no shared singleton state.
    @MainActor
    public final class Cache {
        struct Key: Equatable {
            let layoutID: String
            let asciiLayoutID: String?
            let keyboardType: UInt32
        }

        private let readKey: @MainActor () -> Key?
        private let resolve: @MainActor () -> UInt16
        private var entry: (key: Key, code: UInt16)?

        public convenience init() {
            self.init(readKey: PasteKey.currentSourceKey, resolve: PasteKey.current)
        }

        init(readKey: @escaping @MainActor () -> Key?, resolve: @escaping @MainActor () -> UInt16) {
            self.readKey = readKey
            self.resolve = resolve
        }

        public func current() -> UInt16 {
            guard let key = readKey() else {
                entry = nil
                return resolve()
            }
            if let entry, entry.key == key { return entry.code }
            let code = resolve()
            entry = (key, code)
            return code
        }
    }

    /// Creates an isolated cached lookup closure backed by its own `Cache` instance.
    public static func cachedLookup() -> @MainActor @Sendable () -> UInt16 {
        let holder = MainActorBox()
        return { holder.current() }
    }

    /// The paste key for the layouts in use now, or the ANSI V key when none of them types "v" under Command.
    ///
    /// Text Input Sources may only be asked on the main thread.
    @MainActor
    public static func current() -> UInt16 {
        let keyboardType = UInt32(LMGetKbdType())
        let sources = [TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue(),
                       TISCopyCurrentASCIICapableKeyboardLayoutInputSource()?.takeRetainedValue()]
        for source in sources {
            guard let layout = source, let key = find(in: layout, keyboardType: keyboardType) else { continue }
            return key
        }
        return KeyCode.ansiV
    }

    @MainActor
    private static func currentSourceKey() -> Cache.Key? {
        guard let current = TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue(),
              let layoutID = inputSourceID(of: current) else { return nil }
        let ascii = TISCopyCurrentASCIICapableKeyboardLayoutInputSource()?.takeRetainedValue()
        let asciiID = ascii.flatMap(inputSourceID(of:))
        return Cache.Key(layoutID: layoutID, asciiLayoutID: asciiID, keyboardType: UInt32(LMGetKbdType()))
    }

    private static func inputSourceID(of source: TISInputSource) -> String? {
        guard let property = TISGetInputSourceProperty(source, kTISPropertyInputSourceID) else { return nil }
        return Unmanaged<CFString>.fromOpaque(property).takeUnretainedValue() as String
    }

    /// Holds a main-actor `Cache` inside a `Sendable` wrapper so `PasteboardInserter` can default to an isolated
    /// per-instance cache from any actor.
    private final class MainActorBox: @unchecked Sendable {
        // Safe: `cache` is only created and read on `@MainActor`.
        @MainActor private var cache: Cache?

        @MainActor
        func current() -> UInt16 {
            let cache = self.cache ?? {
                let created = Cache()
                self.cache = created
                return created
            }()
            return cache.current()
        }
    }

    /// The first virtual key, the ANSI V key first and then in code order, for which `character` gives "v". Nil when
    /// none does.
    public static func find(in character: (UInt16) -> String?) -> UInt16? {
        if character(KeyCode.ansiV) == "v" { return KeyCode.ansiV }
        for code: UInt16 in 0..<128 where code != KeyCode.ansiV {
            if character(code) == "v" { return code }
        }
        return nil
    }

    /// Hoists the layout pointer and keyboard type out of the 128-key scan loop, avoiding per-key `Data` copies and
    /// `LMGetKbdType()` calls.
    private static func find(in source: TISInputSource, keyboardType: UInt32) -> UInt16? {
        guard let property = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else { return nil }
        let cfData = Unmanaged<CFData>.fromOpaque(property).takeUnretainedValue()
        let byteCount = CFDataGetLength(cfData)
        guard byteCount >= MemoryLayout<UCKeyboardLayout>.size, let bytePtr = CFDataGetBytePtr(cfData) else {
            return nil
        }
        return bytePtr.withMemoryRebound(to: UCKeyboardLayout.self, capacity: 1) { layout in
            find { code in characterWithCommand(code, layout: layout, keyboardType: keyboardType) }
        }
    }

    /// What `code` types with Command held in `layout`, ignoring dead keys.
    private static func characterWithCommand(_ code: UInt16, layout: UnsafePointer<UCKeyboardLayout>,
                                             keyboardType: UInt32) -> String? {
        var deadKeyState: UInt32 = 0
        var length = 0
        var buffer: (UniChar, UniChar, UniChar, UniChar) = (0, 0, 0, 0)
        let status: OSStatus = withUnsafeMutablePointer(to: &buffer) { ptr in
            ptr.withMemoryRebound(to: UniChar.self, capacity: 4) { chars in
                UCKeyTranslate(layout, code, UInt16(kUCKeyActionDown), UInt32((cmdKey >> 8) & 0xFF),
                               keyboardType, OptionBits(kUCKeyTranslateNoDeadKeysMask),
                               &deadKeyState, 4, &length, chars)
            }
        }
        guard status == noErr, length > 0 else { return nil }
        return withUnsafePointer(to: &buffer) { ptr in
            ptr.withMemoryRebound(to: UniChar.self, capacity: 4) { chars in
                String(utf16CodeUnits: chars, count: length)
            }
        }
    }
}
