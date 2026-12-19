import Foundation

enum PunctuationTests {
    static let tests: [TestCase] = [
        ("onlyTheHighlightChanges", selection),
        ("joinOnlyVerifiedSentences", join),
        ("outsideTextRequiresIndependentContext", outside),
        ("partialSelectionsCannotAuthorizeThemselves", incomplete),
        ("caseChangesOnlyTheSelection", changeCase),
        ("joinRespectsWordCase", wordCase),
        ("localDictationAndRepeatedEdges", local),
        ("missingOrStaleTextIsNeverReplaced", stale),
        ("dictationEndingKeepsUndoAndItsDeadline", ending),
        ("protectedPunctuation", protected),
        ("aRepeatedEndingCannotAuthenticateMissingWords", repeatedEnding),
        ("selectionCallbacksAndBlankLineSplices", selectionCallbacks),
        ("editsRetireSelectionEvidence", changedText),
        ("joinsRequireWholeWordsAndRespectInsertedSpaces", boundaries),
    ]

    private static func highlighted(_ text: String, dictated: Bool = false) -> KeyboardHarness {
        let h = KeyboardHarness(FakeTextHost(text: "Left  Right", caret: 5))
        if dictated {
            h.editor.insertDictation(text, now: 100, watching: UUID())
        } else {
            h.document.insertText(text)
        }
        h.document.host.select(from: 5, length: text.utf16.count)
        h.editor.hostChanged(textChanged: false, now: 101)
        return h
    }

    private static func selection() {
        let h = highlighted("Yes, we have 1,500, really. ")
        let offer = h.editor.punctuation(now: 102)!
        TestSupport.expectEqual(offer.actions, [.commas, .uppercase, .lowercase, .question, .exclamation])
        h.editor.applyPunctuation(.commas, shown: offer, now: 102)
        TestSupport.expectEqual(h.document.text, "Left Yes we have 1,500 really.  Right")
        TestSupport.expectEqual(h.document.insertions.count, 2)
        TestSupport.expectEqual(h.editor.punctuation(now: 103), nil)
        TestSupport.expect(!h.editor.canUndo(now: 103), "selection replacement is not a dictation")
        let other = highlighted("Is it done! ")
        let ending = other.editor.punctuation(now: 102)!
        TestSupport.expectEqual(ending.actions, [.uppercase, .lowercase, .period, .question])
        other.editor.applyPunctuation(.question, shown: ending, now: 102)
        TestSupport.expectEqual(other.document.text, "Left Is it done?  Right")
    }

    private static func join() {
        let h = highlighted("Call Dr. Lee, now. Meet at 3.15. Bring tea... Please.", dictated: true)
        let offer = h.editor.punctuation(now: 102)!
        TestSupport.expectEqual(offer.actions, [.commas, .join, .uppercase, .lowercase, .question, .exclamation])
        TestSupport.expectEqual(offer.controls(width: 240, choosingCase: false), offer.actions.map(PunctuationOffer.Control.edit))
        TestSupport.expectEqual(offer.controls(width: 186, choosingCase: false),
                                [.edit(.commas), .edit(.join), .chooseCase, .edit(.question), .edit(.exclamation)])
        TestSupport.expectEqual(offer.controls(width: 186, choosingCase: true),
                                [.back, .edit(.uppercase), .edit(.lowercase)])
        h.editor.applyPunctuation(.join, shown: offer, now: 103)
        TestSupport.expectEqual(h.document.text, "Left Call Dr. Lee, now meet at 3.15 bring tea... Please. Right")
        let part = highlighted("Before this. Try it. Once more. After this.", dictated: true)
        part.document.host.select(from: 18, length: 19)
        let portion = part.editor.punctuation(now: 102)!
        part.editor.applyPunctuation(.join, shown: portion, now: 103)
        TestSupport.expectEqual(part.document.text, "Left Before this. Try it once more. After this. Right")
    }

    private static func outside() {
        let text = "We can. Go now."
        let h = KeyboardHarness(FakeTextHost(text: text, caret: 8))
        h.document.host.select(from: 0, length: text.utf16.count)
        h.editor.hostChanged(textChanged: false, now: 101)
        let offer = h.editor.punctuation(now: 102)!
        h.editor.applyPunctuation(.join, shown: offer, now: 103)
        TestSupport.expectEqual(h.document.text, "We can go now.")

        // A word at the start of the second sentence can also show both sides.
        let word = KeyboardHarness(FakeTextHost(text: ""))
        word.document.host.text = text
        word.document.host.select(from: 8, length: 2)
        word.editor.hostChanged(textChanged: false, now: 101)
        word.document.host.select(from: 0, length: text.utf16.count)
        word.editor.hostChanged(textChanged: false, now: 102)
        TestSupport.expectEqual(word.editor.punctuation(now: 102)?.actions.contains(.join), true)
        for n in [64, 65] {
            let sample = "Go. " + String(repeating: "x", count: n - 7) + "🐟."
            let field = KeyboardHarness(FakeTextHost(text: sample))
            field.document.host.select(from: 0, length: sample.utf16.count)
            field.editor.hostChanged(textChanged: false, now: 101)
            TestSupport.expectEqual(field.editor.punctuation(now: 102) != nil, n == 64)
        }
    }

    private static func incomplete() {
        let text = "Yes. Keep every word in the middle of the selection even when it is very long. End."
        let h = KeyboardHarness(FakeTextHost(text: text))
        h.document.host.select(from: 0, length: text.utf16.count)
        h.document.reportedSelection = "Yes.  End."
        for callback in [true, false, true] {
            h.editor.hostChanged(textChanged: callback, now: 101)
            TestSupport.expectEqual(h.editor.punctuation(now: 102), nil)
        }
        let complete = KeyboardHarness(FakeTextHost(text: "Yes.  End."))
        complete.document.host.select(from: 0, length: 10)
        complete.editor.hostChanged(textChanged: false, now: 101)
        TestSupport.expectEqual(complete.editor.punctuation(now: 102)?.actions.contains(.join), true)
        complete.document.isSecure = true
        complete.editor.hostChanged(textChanged: false, now: 102)
        TestSupport.expectEqual(complete.editor.punctuation(now: 102), nil)
        complete.document.isSecure = false
        complete.editor.hostChanged(textChanged: false, now: 103)
        TestSupport.expectEqual(complete.editor.punctuation(now: 103), nil)
        complete.document.documentID = UUID()
        complete.editor.hostChanged(textChanged: false, now: 103)
        TestSupport.expectEqual(complete.editor.punctuation(now: 104), nil)
    }

    private static func changeCase() {
        let h = highlighted("Été, Straße 🫖")
        let offer = h.editor.punctuation(now: 101)!
        h.editor.applyPunctuation(.uppercase, shown: offer, now: 102)
        TestSupport.expectEqual(h.document.text, "Left ÉTÉ, STRASSE 🫖 Right")
        let loud = highlighted("LOUD 1,500")
        let lower = loud.editor.punctuation(now: 101)!
        TestSupport.expectEqual(lower.actions, [.lowercase])
        loud.editor.applyPunctuation(.lowercase, shown: lower, now: 102)
        TestSupport.expectEqual(loud.document.text, "Left loud 1,500 Right")
        TestSupport.expectEqual(highlighted("quiet").editor.punctuation(now: 101)?.actions, [.uppercase])
    }

    private static func wordCase() {
        let h = highlighted("Stay.  I agree. I’ll go. NASA can. Try again. Then stop!", dictated: true)
        let shown = h.editor.punctuation(now: 101)!
        h.editor.applyPunctuation(.join, shown: shown, now: 102)
        TestSupport.expectEqual(h.document.text, "Left Stay  I agree I’ll go NASA can try again then stop! Right")
    }

    private static func local() {
        let h = KeyboardHarness(FakeTextHost(text: "Earlier"))
        let phrase = "Take tea. At noon."
        h.editor.insertDictation(" " + phrase, now: 100)
        h.document.host.select(from: 8, length: phrase.utf16.count)
        h.editor.hostChanged(textChanged: false, now: 101)
        TestSupport.expectEqual(h.editor.punctuation(now: 102)?.actions, [.join, .uppercase, .lowercase, .question, .exclamation])
        TestSupport.expectEqual(h.editor.punctuation(now: 130), nil)
        h.editor.serviceCorrection(now: 131)
        TestSupport.expectEqual(h.editor.correctionOffer, nil)

        // The returned edges happen to form a unique substring, but there is more text at the end.
        let repeated = KeyboardHarness(FakeTextHost(text: ""))
        let original = "One. Done. Keep the entire long sentence in the middle of this selection. Done."
        repeated.editor.insertDictation(original, now: 100, watching: UUID())
        repeated.document.host.select(from: 0, length: original.utf16.count)
        repeated.document.reportedSelection = "One. Done."
        TestSupport.expectEqual(repeated.editor.punctuation(now: 101), nil)
    }

    private static func stale() {
        let h = highlighted("One, two. Keep every word of this middle sentence in the document. End.", dictated: true)
        h.document.reportedSelection = "One, two. End."
        TestSupport.expectEqual(h.editor.punctuation(now: 102), nil)
        h.document.reportedSelection = nil
        let shown = h.editor.punctuation(now: 102)!
        h.editor.applyPunctuation(.join, shown: shown, now: 161)
        TestSupport.expectEqual(h.document.insertions.count, 1)
        let short = highlighted("Yes, really.")
        let first = short.editor.punctuation(now: 102)!
        short.document.host.select(from: 5, length: 4)
        short.editor.applyPunctuation(.commas, shown: first, now: 103)
        short.document.host.select(from: 5, length: 12)
        short.document.documentID = UUID()
        short.editor.applyPunctuation(.commas, shown: first, now: 104)
        TestSupport.expectEqual(short.document.insertions.count, 1)
    }

    private static func ending() {
        for suffix in ["", " "] {
            let h = KeyboardHarness(FakeTextHost(text: "Go "))
            h.editor.insertDictation("now." + suffix, now: 100, watching: UUID())
            let shown = h.editor.punctuation(now: 101)!
            TestSupport.expectEqual(shown.actions, [.question, .exclamation])
            h.editor.applyPunctuation(.question, shown: shown, now: 102)
            TestSupport.expectEqual(h.document.text, "Go now?" + suffix)
            TestSupport.expectEqual(h.document.insertions.last, "?" + suffix)
            TestSupport.expectEqual(h.editor.punctuation(now: 103), nil)
            TestSupport.expect(h.editor.canUndo(now: 129), "Undo disappeared")
            TestSupport.expect(!h.editor.canUndo(now: 130), "punctuation extended Undo")
            TestSupport.expectEqual(h.editor.beginUndo(now: 129), .finished)
            TestSupport.expectEqual(h.document.text, "Go ")
        }
        let delayed = KeyboardHarness(FakeTextHost(text: ""))
        delayed.editor.insertDictation("Ready.", now: 100)
        let old = delayed.editor.punctuation(now: 101)!
        var published = false
        delayed.editor.onUndoChanged = { published = delayed.editor.canUndo(now: 102.1) }
        delayed.document.lateBefore = .some("Ready.")
        delayed.editor.applyPunctuation(.exclamation, shown: old, now: 102)
        TestSupport.expect(delayed.editor.needsService, "lagging punctuation needs confirmation")
        delayed.document.lateBefore = nil
        delayed.editor.service(now: 102.1)
        TestSupport.expect(published, "confirmed punctuation must restore Undo")

        let h = KeyboardHarness(FakeTextHost(text: ""))
        h.editor.insertDictation("Ready.", now: 100)
        let shown = h.editor.punctuation(now: 101)!
        h.document.host.select(from: 0, length: 3)
        h.editor.applyPunctuation(.exclamation, shown: shown, now: 102)
        TestSupport.expectEqual(h.document.text, "Ready.")
    }

    private static func selectionCallbacks() {
        let field = KeyboardHarness(FakeTextHost(text: "Can we. Go now.", caret: 8))
        field.document.host.select(from: 0, length: 15)
        field.editor.hostChanged(textChanged: true, now: 101)
        TestSupport.expectEqual(field.editor.punctuation(now: 102)?.actions.contains(.join), true)
        let original = "Yes, please\n\nKeep every word in this extra long paragraph between the two lines\n\nCome back"
        let broken = KeyboardHarness(FakeTextHost(text: original))
        broken.document.host.select(from: 0, length: original.utf16.count)
        broken.document.reportedSelection = "Yes, please  Come back"
        broken.editor.hostChanged(textChanged: true, now: 101)
        TestSupport.expectEqual(broken.editor.punctuation(now: 102), nil)
        TestSupport.expectEqual(highlighted(String(repeating: "abc, ", count: 20)).editor.punctuation(now: 101), nil)
    }

    private static func repeatedEnding() {
        let h = KeyboardHarness(FakeTextHost(text: "", model: .uikit))
        let text = "One. Done. Keep the entire long sentence in the middle of this selection. Done. Next."
        h.editor.insertDictation(text, now: 100, watching: UUID())
        h.document.host.select(from: 0, length: text.utf16.count - ". Next.".utf16.count)
        h.document.reportedSelection = "One. Done"
        h.editor.hostChanged(textChanged: false, now: 101)
        TestSupport.expectEqual(h.editor.punctuation(now: 102), nil)
    }

    private static func changedText() {
        let short = "Yes.  End."
        for dictated in [false, true] {
            for outside in [false, true] {
                let h = KeyboardHarness(FakeTextHost(text: dictated ? "" : short))
                if dictated { h.editor.insertDictation(short, now: 100, watching: UUID()) }
                let more = "Keep these extra words even when the proxy only returns the two ends."
                if outside {
                    h.document.host.hostInsert(more, at: 5)
                } else {
                    h.document.host.moveCaret(to: 5)
                    h.editor.hostChanged(textChanged: false, now: 101)
                    h.press(.character(more))
                }
                h.document.host.select(from: 0, length: h.document.text.utf16.count)
                h.document.reportedSelection = short
                h.editor.hostChanged(textChanged: outside, now: 102)
                TestSupport.expectEqual(h.editor.punctuation(now: 103), nil)
                TestSupport.expectEqual(h.editor.isWatchingCorrection, dictated)
            }
        }
    }

    private static func boundaries() {
        let h = KeyboardHarness(FakeTextHost(text: "Next", caret: 0))
        h.editor.insertDictation("Go. Now. ", now: 100, watching: UUID())
        h.document.host.select(from: 0, length: 8)
        h.editor.hostChanged(textChanged: false, now: 101)
        TestSupport.expectEqual(h.editor.punctuation(now: 102)?.actions.contains(.join), true)
        for (text, start, length) in [("Go. NASA.", 0, 5), ("Dr. Jones", 1, 8)] {
            let field = KeyboardHarness(FakeTextHost(text: text))
            field.document.host.select(from: start, length: length)
            field.editor.hostChanged(textChanged: false, now: 101)
            TestSupport.expectEqual(field.editor.punctuation(now: 102)?.actions.contains(.join), false)
        }
    }

    private static func protected() {
        TestSupport.expectEqual(highlighted("3.14", dictated: true).editor.punctuation(now: 102), nil)
        TestSupport.expectEqual(highlighted("Wait...", dictated: true).editor.punctuation(now: 102)?.actions,
                                [.uppercase, .lowercase])
        for text in ["1,500", "3.14", "Wait...", "Yes,\nno.", "Try. Again.", "a,\u{FFFC}"] {
            TestSupport.expectEqual(highlighted(text).editor.punctuation(now: 102), nil)
        }
        TestSupport.expectEqual(highlighted("No…").editor.punctuation(now: 102)?.actions, [.uppercase, .lowercase])
        for text in ["Wait...", "Already?", "Done.\n", "Now!"] {
            let h = KeyboardHarness(FakeTextHost(text: ""))
            h.editor.insertDictation(text, now: 100)
            TestSupport.expectEqual(h.editor.punctuation(now: 101), nil)
        }
    }
}
