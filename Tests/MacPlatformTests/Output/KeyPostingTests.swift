import Carbon.HIToolbox
import CoreGraphics
import DictationCore
import Foundation
@testable import MacPlatform
import Testing

/// The events the real poster would send, built but never posted, and the choice of paste key.
@Suite struct KeyPostingTests {
    @Test func everyEventCarriesTheTagAndOnlyTheModifiersAskedFor() throws {
        let (down, up) = try #require(SystemKeyPoster.events(key: KeyCode.ansiV, modifiers: .command))
        for event in [down, up] {
            #expect(event.getIntegerValueField(.eventSourceUserData) == SyntheticEvents.tag)
            #expect(event.getIntegerValueField(.keyboardEventKeycode) == Int64(KeyCode.ansiV))
            #expect(event.flags.contains(.maskCommand))
            #expect(!event.flags.contains(.maskShift))
            #expect(!event.flags.contains(.maskAlternate))
            #expect(!event.flags.contains(.maskControl))
        }
        #expect(down.type == .keyDown)
        #expect(up.type == .keyUp)

        let (paste, _) = try #require(SystemKeyPoster.events(key: KeyCode.ansiV, modifiers: .command, dictation: true))
        #expect(paste.getIntegerValueField(.eventSourceUserData) == SyntheticEvents.dictationPaste)
        #expect(SyntheticEvents.dictationPaste != SyntheticEvents.tag)

        let (returnDown, _) = try #require(SystemKeyPoster.events(key: KeyCode.returnKey, modifiers: []))
        #expect(returnDown.getIntegerValueField(.eventSourceUserData) == SyntheticEvents.tag)
        #expect(!returnDown.flags.contains(.maskCommand))
    }

    @Test func pasteKeyIsTheKeyThatTypesVWithCommand() {
        // QWERTY, and "Dvorak - QWERTY ⌘", whose Command layer is QWERTY.
        #expect(PasteKey.find { $0 == KeyCode.ansiV ? "v" : "x" } == KeyCode.ansiV)
        // Dvorak types "v" on the key labelled period (47).
        #expect(PasteKey.find { $0 == 47 ? "v" : "q" } == 47)
        // A layout that types no "v" has no paste key of its own.
        #expect(PasteKey.find { _ in "м" } == nil)
        // When two keys type "v", the ANSI V key wins.
        #expect(PasteKey.find { $0 == 3 || $0 == KeyCode.ansiV ? "v" : nil } == KeyCode.ansiV)
    }

    @MainActor @Test func theCurrentLayoutGivesAKey() {
        let lookup = PasteKey.cachedLookup()
        let first = lookup()
        let second = lookup()
        #expect(first < 128)
        #expect(first == second)
        #expect(first == PasteKey.current())
    }

    @MainActor @Test func pasteKeyCacheInvalidatesImmediatelyWhenInputSourceChanges() {
        @MainActor final class State {
            var key: PasteKey.Cache.Key? = .init(layoutID: "com.apple.keylayout.US",
                                                 asciiLayoutID: "com.apple.keylayout.US", keyboardType: 40)
            var resolvedKey: UInt16 = KeyCode.ansiV
            var resolves = 0
        }
        let state = State()
        let cache = PasteKey.Cache(readKey: { state.key }, resolve: {
            state.resolves += 1
            return state.resolvedKey
        })

        // Same input source hits cache.
        #expect(cache.current() == KeyCode.ansiV)
        #expect(cache.current() == KeyCode.ansiV)
        #expect(state.resolves == 1)

        // Switching to Dvorak invalidates immediately without relying on distributed notifications.
        state.key = .init(layoutID: "com.apple.keylayout.Dvorak", asciiLayoutID: "com.apple.keylayout.US",
                          keyboardType: 40)
        state.resolvedKey = 47
        #expect(cache.current() == 47)
        #expect(cache.current() == 47)
        #expect(state.resolves == 2)

        // Missing source ID bypasses cache instead of returning a stale key.
        state.key = nil
        state.resolvedKey = KeyCode.ansiV
        #expect(cache.current() == KeyCode.ansiV)
        #expect(cache.current() == KeyCode.ansiV)
        #expect(state.resolves == 4)
    }
}
