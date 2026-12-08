import Foundation
import Testing
import TextRules

/// Hand cases for the spoken number and delimiter rules where one rewrite changes what the next one sees. The
/// shared vectors (`VectorTests`) pin the rest. All text is invented.
@Suite struct SpokenFormatterTests {
    /// An ordinal of two words is joined into one, and the word after it sees the joined word, not its parts.
    @Test func ordinalsSeeTheWordsBeforeThemAsRewritten() {
        let cases = [
            ("twenty first twenty second", "21st 22nd"),
            ("the twenty first, twenty second", "the 21st, 22nd"),
            ("the twenty first tenth", "the 21st 10th"),
            ("march fourth twenty first", "March 4th 21st"),
            // After another number word a tens word is part of a year, and "a tenth" is a fraction.
            ("twenty twenty first quarter", "2020 first quarter"),
            ("nineteen twenty-first", "19 twenty-first"),
            ("twenty-first and a tenth", "21st and a tenth"),
        ]
        for (spoken, written) in cases { #expect(SpokenNumberFormatter.format(spoken) == written, "\(spoken)") }
    }

    /// The period of "p.m." stays only where a sentence ends: at the end, or before a capital.
    @Test func aClockTimesPeriodLooksAtTheWordAfterIt() {
        let cases = [
            ("at three p.m. then we left", "at 3 PM then we left"),
            ("at three p.m. Then we left", "at 3 PM. Then we left"),
            ("at five p.m. Monday", "at 5 PM. Monday"),
            ("at five p.m. monday", "at 5 PM monday"),
            ("meet at five p.m.", "meet at 5 PM."),
            ("three pm. ten pm. Done", "3 PM. 10 PM. Done"),
        ]
        for (spoken, written) in cases { #expect(SpokenNumberFormatter.format(spoken) == written, "\(spoken)") }
    }

    /// Suffixes and cents join the number before them, one after another along the text.
    @Test func suffixesJoinInTurn() {
        let cases = [
            ("five percent ten percent", "5% 10%"),
            ("twelve thirty pm, five percent, two thousand dollars", "12:30 PM, 5%, $2,000"),
            ("two dollars and thirty seven cents.", "$2.37."),
            ("twenty dollars and five cents and three dollars and ten cents", "$20.05 and $3.10"),
            ("five-hundred twenty-three", "523"),
            ("Forty-Two", "42"),
            ("twenty--one", "twenty--one"),
            ("-five", "-five"),
        ]
        for (spoken, written) in cases { #expect(SpokenNumberFormatter.format(spoken) == written, "\(spoken)") }
    }

    /// "paren" as the recognizer spells it: "p", "a" or "e", one or two "r"s, "a" or "e", then "n", in any case.
    @Test func parenHasEightSpellings() {
        for spelling in ["paran", "paren", "peran", "peren", "parran", "parren", "perran", "perren", "Paran", "PERREN"] {
            #expect(SpokenDelimiterFormatter.format("open \(spelling) a close \(spelling)") == "(a)", "\(spelling)")
        }
        for other in ["parrran", "pirren", "parens", "pran"] {
            let text = "open \(other) a close \(other)"
            #expect(SpokenDelimiterFormatter.format(text) == text, "\(other)")
        }
        #expect(SpokenDelimiterFormatter.format("open paren, a close paran.") == "(a).")
    }
}
