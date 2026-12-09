import Testing
import TextRules

/// The scientific units rule, a Labs experiment (ARCHITECTURE.md, section 1, "Rules, not a language model"): a unit
/// said right after a number is written as its symbol, and nothing else changes. All text is invented.
@Suite struct SpokenUnitFormatterTests {
    private func format(_ text: String, numberWords: Bool = true) -> String {
        SpokenUnitFormatter.format(text, numberWords: numberWords)
    }

    @Test func aUnitAfterANumberBecomesItsSymbol() {
        let cases = [
            ("Add 5 milliliters of buffer.", "Add 5 ml of buffer."),
            ("The rod is 2 meters long", "The rod is 2 m long"),
            ("Cells were 10 microns across", "Cells were 10 μm across"),
            ("1 meter", "1 m"),
            ("Incubate at 37 degrees Celsius.", "Incubate at 37 °C."),
        ]
        for (spoken, written) in cases { #expect(format(spoken) == written, "\(spoken)") }
    }

    @Test func everyUnitHasItsSymbol() {
        let cases = [
            ("kilometers", "km"), ("meters", "m"), ("centimeters", "cm"), ("millimeters", "mm"),
            ("micrometers", "μm"), ("microns", "μm"), ("nanometers", "nm"), ("angstroms", "Å"),
            ("liters", "l"), ("milliliters", "ml"), ("microliters", "μl"), ("nanoliters", "nl"),
            ("kilograms", "kg"), ("grams", "g"), ("milligrams", "mg"), ("micrograms", "μg"), ("nanograms", "ng"),
            ("moles", "mol"), ("millimoles", "mmol"), ("micromoles", "μmol"), ("nanomoles", "nmol"),
            ("molar", "M"), ("millimolar", "mM"), ("micromolar", "μM"), ("nanomolar", "nM"),
            ("degrees Celsius", "°C"), ("degrees centigrade", "°C"), ("degrees Fahrenheit", "°F"),
            ("degrees C", "°C"), ("degrees F", "°F"),
            ("kelvin", "K"), ("kelvins", "K"),
        ]
        for (unit, symbol) in cases { #expect(format("12 \(unit)") == "12 \(symbol)", "\(unit)") }
    }

    /// Singular and plural, British and American spellings, any case.
    @Test func spellingsAndCaseDoNotMatter() {
        let cases = [
            ("1 metre", "1 m"), ("3 metres", "3 m"), ("1 litre", "1 l"), ("250 Millilitres", "250 ml"),
            ("4 MICRONS", "4 μm"), ("1 degree celsius", "1 °C"), ("2 Kilograms", "2 kg"),
            ("6 micrometres", "6 μm"), ("3 ångströms", "3 Å"), ("1 Ångström", "1 Å"),
            ("37 degrees\tCelsius", "37 °C"), ("37 degrees  C", "37 °C"),
        ]
        for (spoken, written) in cases { #expect(format(spoken) == written, "\(spoken)") }
    }

    @Test func decimalsAndThousandsAreNumbers() {
        let cases = [
            ("2.5 milliliters", "2.5 ml"), (".5 grams", ".5 g"), ("0.25 millimolar", "0.25 mM"),
            ("10,000 meters", "10,000 m"), ("between 5 and 10 meters", "between 5 and 10 m"),
            ("5-10 milligrams", "5-10 mg"), ("-20 degrees Celsius", "-20 °C"),
        ]
        for (spoken, written) in cases { #expect(format(spoken) == written, "\(spoken)") }
    }

    /// Zero to nine, which the number rule leaves as words, are written as digits before a symbol: a symbol takes
    /// digits.
    @Test func aSmallNumberWordBecomesADigit() {
        let cases = [
            ("five milliliters", "5 ml"), ("Add two grams.", "Add 2 g."), ("Zero degrees Celsius", "0 °C"),
            ("one meter", "1 m"),
        ]
        for (spoken, written) in cases { #expect(format(spoken) == written, "\(spoken)") }
    }

    /// With spoken numbers off, number words stay words, and so does the unit after them.
    @Test func withoutNumberWordsOnlyDigitsCount() {
        #expect(format("five milliliters", numberWords: false) == "five milliliters")
        #expect(format("5 milliliters", numberWords: false) == "5 ml")
    }

    /// A number word that is part of a longer number left as words is not the whole number.
    @Test func aNumberWordInsideALongerNumberIsLeftAlone() {
        let cases = [
            "a hundred and five meters", "two thousand and one meters", "twenty five meters", "twenty-five meters",
            "three point five grams", "two oh five meters",
            // The word before is found past a line break or an opening bracket or quote.
            "First line.\ntwenty five milliliters", "(twenty five milliliters)", "\"twenty five milliliters\"",
            "(a hundred and five milliliters)", "(three point five grams)",
        ]
        for spoken in cases { #expect(format(spoken) == spoken, "\(spoken)") }
    }

    /// A sign is not part of the number word, as the number rule has it: "minus 5 degrees Celsius".
    @Test func aSignBeforeASmallNumberWordStays() {
        #expect(format("minus five degrees Celsius") == "minus 5 °C")
        #expect(format("negative two kelvin") == "negative 2 K")
        #expect(format("10 milliliters minus two milliliters") == "10 ml minus 2 ml")
    }

    /// A price or a clock time is not a quantity of the unit after it.
    @Test func pricesAndTimesAreNotQuantities() {
        for spoken in ["a $5 meter", "a €5 liter", "a £20 kilogram bag", "at 3:05 meters"] {
            #expect(format(spoken) == spoken, "\(spoken)")
        }
    }

    /// "and", "point" and "oh" continue a number only after one; elsewhere they are ordinary words.
    @Test func aConjunctionBeforeANumberWordDoesNotHideIt() {
        let cases = [
            ("Add buffer and five milliliters.", "Add buffer and 5 ml."),
            ("salt and two grams", "salt and 2 g"),
            ("a good point five meters on", "a good point 5 m on"),
            ("And five grams", "And 5 g"),
        ]
        for (spoken, written) in cases { #expect(format(spoken) == written, "\(spoken)") }
    }

    /// "mole" and "molar" are also everyday words, so they are units only after digits.
    @Test func molesAndMolarsNeedDigits() {
        let cases = [
            ("She has two moles on her back", "She has two moles on her back"),
            ("One molar was extracted", "One molar was extracted"),
            ("2 moles of salt", "2 mol of salt"),
            ("0.5 molar", "0.5 M"),
            ("five millimolar", "5 mM"),
        ]
        for (spoken, written) in cases { #expect(format(spoken) == written, "\(spoken)") }
    }

    /// "per" between units becomes a slash, and seconds, minutes and hours count after "per".
    @Test func perBecomesASlash() {
        let cases = [
            ("5 milligrams per milliliter", "5 mg/ml"),
            ("3 meters per second", "3 m/s"),
            ("2 milliliters per minute", "2 ml/min"),
            ("10 milligrams per kilogram per hour", "10 mg/kg/h"),
            ("1.5 kilometers per hour", "1.5 km/h"),
            ("5 milligrams\tper  milliliter", "5 mg/ml"),
            ("😀 5 milligrams per milliliter", "😀 5 mg/ml"),
            // After "per", only a unit counts.
            ("5 grams per person", "5 g per person"),
        ]
        for (spoken, written) in cases { #expect(format(spoken) == written, "\(spoken)") }
    }

    /// Without a number right before it, a unit stays a word, and so does anything that only looks like a unit.
    @Test func otherWordsStayAsTheyAre() {
        let cases = [
            "The meter is broken.", "a few meters away", "meters of cable", "5 seconds later", "10 minutes",
            "5 metersticks", "5 meter-long rods", "5\nmeters", "v2 meters", "1.2.3 meters", "3 molars",
            "5 degrees", "5 degrees Cooler", "5 percent", "5 m", "5 ml", "five", "",
        ]
        for spoken in cases { #expect(format(spoken) == spoken, "\(spoken)") }
    }

    @Test func theSpaceAndWhatFollowsAreKept() {
        #expect(format("5  meters, then 3 grams!") == "5  m, then 3 g!")
        #expect(format("(5 milliliters)") == "(5 ml)")
        #expect(format("\"10 microns\"") == "\"10 μm\"")
    }
}
