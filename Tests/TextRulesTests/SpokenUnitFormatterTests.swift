import Testing
import TextRules

/// The scientific units rule, a Labs experiment (ARCHITECTURE.md, section 1, "Rules, not a language model"): a unit
/// right after a number is written as Nature writes it, whether it was said as a word or the recognizer wrote a
/// symbol, and nothing else changes. All text is invented.
@Suite struct SpokenUnitFormatterTests {
    private func format(_ text: String, numberWords: Bool = true) -> String {
        SpokenUnitFormatter.format(text, numberWords: numberWords)
    }

    private func check(_ cases: [(String, String)], numberWords: Bool = true,
                       sourceLocation: SourceLocation = #_sourceLocation) {
        for (spoken, written) in cases {
            #expect(format(spoken, numberWords: numberWords) == written, "\(spoken)", sourceLocation: sourceLocation)
        }
    }

    private func unchanged(_ cases: [String], sourceLocation: SourceLocation = #_sourceLocation) {
        for spoken in cases { #expect(format(spoken) == spoken, "\(spoken)", sourceLocation: sourceLocation) }
    }

    @Test func aUnitAfterANumberBecomesItsSymbol() {
        check([
            ("Add 5 milliliters of buffer.", "Add 5 ml of buffer."),
            ("The rod is 2 meters long", "The rod is 2 m long"),
            ("Cells were 10 microns across", "Cells were 10 μm across"),
            ("1 meter", "1 m"),
            ("Incubate at 37 degrees Celsius.", "Incubate at 37 °C."),
            ("Spin for 10 minutes", "Spin for 10 min"),
        ])
    }

    @Test func everySpokenUnitHasItsSymbol() {
        let cases = [
            ("kilometers", "km"), ("meters", "m"), ("centimeters", "cm"), ("millimeters", "mm"),
            ("micrometers", "μm"), ("microns", "μm"), ("nanometers", "nm"), ("angstroms", "Å"),
            ("liters", "l"), ("milliliters", "ml"), ("microliters", "μl"), ("nanoliters", "nl"),
            ("kilograms", "kg"), ("grams", "g"), ("milligrams", "mg"), ("micrograms", "μg"), ("nanograms", "ng"),
            ("moles", "mol"), ("millimoles", "mmol"), ("micromoles", "μmol"), ("nanomoles", "nmol"),
            ("molar", "M"), ("millimolar", "mM"), ("micromolar", "μM"), ("nanomolar", "nM"),
            ("degrees Celsius", "°C"), ("degrees centigrade", "°C"), ("degrees Fahrenheit", "°F"),
            ("degrees C", "°C"), ("degrees F", "°F"), ("kelvin", "K"), ("kelvins", "K"),
            ("hours", "h"), ("minutes", "min"), ("seconds", "s"), ("milliseconds", "ms"), ("microseconds", "μs"),
            ("nanoseconds", "ns"),
        ]
        check(cases.map { ("12 \($0.0)", "12 \($0.1)") })
    }

    /// What the recognizer writes itself is put in the same style: Nature's lowercase litre, the Greek mu, and one
    /// space before the unit.
    @Test func aWrittenSymbolIsPutInTheJournalsStyle() {
        check([
            ("Add 5 mL of buffer.", "Add 5 ml of buffer."), ("2 L", "2 l"), ("20 µL", "20 μl"), ("20 uL", "20 μl"),
            ("25 mcg", "25 μg"), ("3 µg", "3 μg"), ("4 µm", "4 μm"), ("10 µM", "10 μM"), ("10 uM", "10 μM"),
            ("37°C", "37 °C"), ("37 ºC", "37 °C"), ("2 hrs", "2 h"), ("30 sec", "30 s"), ("5 mins", "5 min"),
            ("5 ml", "5 ml"), ("10 mg", "10 mg"), ("50 mM", "50 mM"), ("3 nm", "3 nm"),
        ])
    }

    /// Singular and plural, British and American spellings, any case; symbols keep their case.
    @Test func spellingsAndCaseDoNotMatter() {
        check([
            ("1 metre", "1 m"), ("3 metres", "3 m"), ("1 litre", "1 l"), ("250 Millilitres", "250 ml"),
            ("4 MICRONS", "4 μm"), ("1 degree celsius", "1 °C"), ("2 Kilograms", "2 kg"),
            ("6 micrometres", "6 μm"), ("3 ångströms", "3 Å"), ("1 Ångström", "1 Å"),
            ("37 degrees\tCelsius", "37 °C"), ("37 degrees  C", "37 °C"),
        ])
        // "M" is molar and "m" a metre; "MG" is not a symbol.
        check([("5 M", "5 M"), ("5 m", "5 m")])
        unchanged(["5 MG", "5 ML"])
    }

    @Test func decimalsAndThousandsAreNumbers() {
        check([
            ("2.5 milliliters", "2.5 ml"), (".5 grams", ".5 g"), ("0.25 millimolar", "0.25 mM"),
            ("10,000 meters", "10,000 m"), ("5-10 milligrams", "5-10 mg"),
        ])
    }

    /// A spoken number before a unit is written in digits, whatever its size, because a symbol takes digits.
    @Test func aSpokenNumberBeforeAUnitBecomesDigits() {
        check([
            ("five milliliters", "5 ml"), ("Add two grams.", "Add 2 g."), ("Zero degrees Celsius", "0 °C"),
            ("one meter", "1 m"), ("(twenty five milliliters)", "(25 ml)"), ("twenty-five meters", "25 m"),
            ("a hundred and five meters", "105 m"), ("Add a hundred milliliters", "Add 100 ml"),
            ("two thousand and one meters", "2001 m"), ("thirteen thousand grams", "13,000 g"),
            ("three point five grams", "3.5 g"), ("First line.\ntwenty five milliliters", "First line.\n25 ml"),
            ("\"twenty five milliliters\"", "\"25 ml\""),
        ])
    }

    /// With spoken numbers off, number words stay words, and so does the unit after them.
    @Test func withoutNumberWordsOnlyDigitsCount() {
        #expect(format("five milliliters", numberWords: false) == "five milliliters")
        #expect(format("between two and five milliliters", numberWords: false) == "between two and five milliliters")
        #expect(format("5 milliliters", numberWords: false) == "5 ml")
    }

    /// Words around the number are not part of it: only the whole run of number words before the unit is.
    @Test func onlyTheNumberIsRead() {
        check([
            ("Add buffer and five milliliters.", "Add buffer and 5 ml."), ("salt and two grams", "salt and 2 g"),
            ("a good point five meters on", "a good point 5 m on"), ("And five grams", "And 5 g"),
            ("twenty, five milliliters", "twenty, 5 ml"), ("oh five meters", "oh 5 m"),
        ])
        // A run that is not one number is left as it was said.
        unchanged(["two oh five meters", "hundred hundred meters"])
    }

    /// Both ends of a range said before a unit are numbers.
    @Test func bothEndsOfARangeAreDigits() {
        check([
            ("between two and five milliliters", "between 2 and 5 ml"), ("two to five grams", "2 to 5 g"),
            ("Add between 2 and 5 mL", "Add between 2 and 5 ml"), ("two or three hours", "2 or 3 h"),
            ("two to 5 mL", "2 to 5 ml"),
        ])
    }

    /// A temperature below zero takes the minus sign, said or written.
    @Test func aTemperatureBelowZeroTakesTheMinusSign() {
        check([
            ("Store at minus eighty degrees Celsius", "Store at −80 °C"), ("minus 80 degrees C", "−80 °C"),
            ("negative two kelvin", "−2 K"), ("at -20 °C", "at −20 °C"), ("at -20°C", "at −20 °C"),
            ("from 5-10 °C", "from 5-10 °C"),
        ])
        // Only a temperature: elsewhere "minus" is arithmetic.
        check([("10 milliliters minus two milliliters", "10 ml minus 2 ml")])
    }

    /// "mole" and "molar" are also everyday words, so they are units only after digits.
    @Test func molesAndMolarsNeedDigits() {
        check([
            ("She has two moles on her back", "She has two moles on her back"),
            ("One molar was extracted", "One molar was extracted"),
            ("2 moles of salt", "2 mol of salt"), ("0.5 molar", "0.5 M"), ("five millimolar", "5 mM"),
        ])
    }

    /// "per", or a slash between symbols, is a negative exponent, as Nature writes it.
    @Test func perIsANegativeExponent() {
        check([
            ("5 milligrams per milliliter", "5 mg ml⁻¹"),
            ("1 mg per milliliter", "1 mg ml⁻¹"),
            ("25 mcg/mL", "25 μg ml⁻¹"),
            ("10 mg/kg", "10 mg kg⁻¹"),
            ("3 meters per second", "3 m s⁻¹"),
            ("2 mL per minute", "2 ml min⁻¹"),
            ("10 milligrams per kilogram per hour", "10 mg kg⁻¹ h⁻¹"),
            ("1.5 km/h", "1.5 km h⁻¹"),
            ("5 milligrams\tper  milliliter", "5 mg ml⁻¹"),
            ("😀 5 milligrams per milliliter", "😀 5 mg ml⁻¹"),
            // After "per", only a unit counts.
            ("5 grams per person", "5 g per person"),
        ])
    }

    /// Without a number right before it, a unit stays as it is, and so does anything that only looks like a unit.
    @Test func otherWordsStayAsTheyAre() {
        unchanged([
            "The meter is broken.", "a few meters away", "meters of cable", "a few minutes later", "meters per second",
            "5 metersticks", "5 meter-long rods", "5\nmeters", "v2 meters", "1.2.3 meters", "3 molars",
            "5 degrees", "Store at minus 80 degrees", "5 degrees Cooler", "5 percent", "5mL", "4K", "I'm 5", "five", "",
            "a $5 meter", "a €5 liter", "a £20 kilogram bag", "at 3:05 meters", "and/or 5 per",
        ])
    }

    @Test func oneSpaceBeforeTheUnitAndWhatFollowsIsKept() {
        check([
            ("5  meters, then 3 grams!", "5 m, then 3 g!"), ("(5 milliliters)", "(5 ml)"),
            ("\"10 microns\"", "\"10 μm\""),
        ])
    }
}
