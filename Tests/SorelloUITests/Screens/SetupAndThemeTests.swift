import DesignCore
import Testing
@testable import SorelloUI

@MainActor
struct SetupFlowTests {
    @Test func setupAlwaysHasFourSteps() {
        #expect(SetupStep.allCases == [.welcome, .access, .shortcut, .test])
        #expect(SetupStep.welcome.previous == nil)
        #expect(SetupStep.access.next == .shortcut)
        #expect(SetupStep.test.previous == .shortcut)
        #expect(SetupStep.test.next == nil)
        #expect(SetupStep.access.spokenPosition == "Step 2 of 4")
    }

    @Test func welcomeOffersOnlyAnAvailableDownloadAndExplainsSkipping() {
        let size: Int64 = 138_084_519
        let setup = SetupModel.sample(step: .welcome, model: .notDownloaded(.notStarted(size: size)))
        #expect(setup.installTitle == "Install Speech Model")
        #expect(setup.modelLine == "One time speech model download (138 MB)")
        #expect(setup.skip == .model)
        #expect(setup.skip?.message.contains("transcribe") == true)
        setup.model = .notDownloaded(.failed(.connection, size: size))
        #expect(setup.installTitle == "Try Again")
        #expect(setup.skip == .model)
        for model in [ModelStatus.notDownloaded(.downloading(received: 1, size: size)), .notDownloaded(.unavailable),
                      .preparing, .ready, .failed(.couldNotLoad)] {
            setup.model = model
            #expect(setup.installTitle == nil)
            #expect(setup.skip == nil)
            #expect(setup.modelLine == nil)
        }
    }

    @Test func accessOffersIndependentRepairsAndWarnsOnlyAboutWhatIsMissing() {
        let setup = SetupModel.sample(step: .access)
        #expect(setup.skip == .both)
        #expect(setup.microphoneButton?.action == .requestMicrophone)
        #expect(setup.accessibilityButton?.action == .openAccessibilitySettings)
        setup.microphone = .denied
        #expect(setup.microphoneButton?.action == .openMicrophoneSettings)
        setup.accessibility = .granted
        #expect(setup.accessibilityButton == nil)
        #expect(setup.skip == .microphone)
        setup.microphone = .granted
        #expect(setup.microphoneButton == nil)
        #expect(setup.skip == nil)
        setup.accessibility = .missing
        #expect(setup.skip == .accessibility)
        #expect(setup.skip?.message.contains("paste") == true)
        setup.step = .shortcut
        #expect(setup.skip == nil)
        setup.step = .test
        #expect(setup.skip == .accessibility)
        #expect(!setup.canTry)
    }

    @Test func trialAndPhysicalRecordingRequireARunningMonitor() {
        let setup = SetupModel.sample(step: .shortcut, microphone: .granted, accessibility: .granted)
        var captures = 0
        setup.actions.record = { captures += 1 }
        for state in [SetupShortcutStatus.unavailable, .secureInput] {
            setup.shortcutStatus = state
            setup.beginCustom()
            setup.recordKeys()
            #expect(setup.draft != nil)
            #expect(!setup.canTry)
            #expect(captures == 0)
        }
        setup.shortcutStatus = .running
        setup.beginCustom()
        #expect(captures == 0)
        setup.recordKeys()
        #expect(captures == 1)
        #expect(setup.canTry)
    }

    @Test func savedChordsHighlightEitherSideOnlyWhenTheBindingAllowsBoth() {
        let setup = SetupModel.sample(step: .shortcut)
        setup.holdToTalk = .rightOption
        #expect(setup.lights(.modifier(.option(.right))))
        #expect(!setup.lights(.modifier(.option(.left))))
        setup.holdToTalk = SetupChord(modifiers: [.option(.left)], key: 40)
        #expect(setup.lights(.modifier(.option(.right))))
        #expect(setup.lights(.modifier(.option(.left))))
        #expect(setup.lights(.key(40)))
        #expect(!setup.lights(.key(49)))
    }

    @Test func onlyDictationInTheTestFieldShowsReady() {
        let setup = SetupModel.sample(step: .test, microphone: .granted, accessibility: .granted)
        #expect(setup.canTry)
        setup.editTest("Typed.")
        #expect(!setup.isReady)
        setup.editTest("Manual paste.")
        #expect(!setup.isReady)
        setup.isDictationPaste = { true }
        setup.editTest("")
        #expect(!setup.isReady)
        setup.editTest("Meet at seven.")
        #expect(setup.isReady)
        #expect(setup.testText == "Meet at seven.")
        setup.resetTest()
        #expect(!setup.isReady && setup.testText.isEmpty)
        setup.step = .shortcut
        setup.editTest("Elsewhere.")
        #expect(!setup.isReady && setup.testText.isEmpty)
    }

    /// Until the model is ready, the test says what it is waiting for.
    @Test func theTestSaysWhatItWaitsFor() {
        let size: Int64 = 138_084_519
        #expect(SetupCopy.testWaiting(for: .notDownloaded(.downloading(received: 62_400_000, size: size)))
                == "The speech model is still downloading, 62 MB of 138 MB. Try it once it has arrived.")
        #expect(SetupCopy.testWaiting(for: .notDownloaded(.notStarted(size: size)))
                == "The speech model isn’t downloaded yet. Download it to try dictating here.")
        #expect(SetupCopy.testWaiting(for: .notDownloaded(.unavailable)) == "There is no speech model for this Mac yet.")
        for model in [ModelStatus.ready, .preparing, .failed(.couldNotLoad)] {
            #expect(SetupCopy.testWaiting(for: model) == nil)
        }
    }

}

/// Text meets 4.5:1 on every surface it is drawn on, and the accents 3:1 (ARCHITECTURE.md, section 8).
struct ThemeContrastTests {
    @Test func whiteInkIsLegibleEverywhere() {
        for surface in ThemeColors.textSurfaces {
            #expect(RGB.contrast(Palette.ink, surface) >= 4.5, "\(surface)")
        }
    }

    @Test func secondaryInkIsLegibleEverywhere() {
        for surface in ThemeColors.textSurfaces {
            #expect(RGB.contrast(ThemeColors.secondaryInk(over: surface), surface) >= 4.5, "\(surface)")
        }
    }

    @Test func accentsStandOutEverywhere() {
        for surface in ThemeColors.textSurfaces {
            for accent in [Palette.aurora, Palette.glacier, Palette.ember, Palette.coral] {
                #expect(RGB.contrast(accent, surface) >= 3, "\(accent) on \(surface)")
            }
        }
    }
}
