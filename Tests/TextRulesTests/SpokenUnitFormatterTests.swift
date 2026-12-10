import Testing
import TextRules

/// The scientific units rule, a Labs experiment (ARCHITECTURE.md, section 1, "Rules, not a language model"): a unit
/// right after a number is written as Nature writes it, with a capital L for the litre, whether it was said as a
/// word or the recognizer wrote a symbol, and nothing else changes. All text is invented.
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
            ("Add 5 milliliters of buffer.", "Add 5 mL of buffer."),
            ("The rod is 2 meters long", "The rod is 2 m long"),
            ("Cells were 10 microns across", "Cells were 10 μm across"),
            ("1 meter", "1 m"),
            ("Incubate at 37 degrees Celsius.", "Incubate at 37 °C."),
            ("Spin for 10 minutes", "Spin for 10 min"),
        ])
    }

    /// Hours, minutes and seconds are everyday words too ("give me one minute"), so they are symbols only after
    /// digits, as the recognizer writes a timing ("2 hours").
    @Test func timeNeedsDigits() {
        check([
            ("Incubate for 2 hours", "Incubate for 2 h"), ("30 seconds", "30 s"), ("five milliseconds", "5 ms"),
            ("1 second", "1 s"), ("0.5 second", "0.5 s"),
        ])
        unchanged(["Hold on one second", "Give me one minute", "Wait two seconds", "a few minutes later"])
    }

    @Test func everySpokenUnitHasItsSymbol() {
        let cases = [
            ("kilometers", "km"), ("meters", "m"), ("centimeters", "cm"), ("millimeters", "mm"),
            ("micrometers", "μm"), ("microns", "μm"), ("nanometers", "nm"), ("angstroms", "Å"),
            ("liters", "L"), ("milliliters", "mL"), ("microliters", "μL"), ("nanoliters", "nL"), ("deciliters", "dL"),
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

    /// What the recognizer writes itself is put in the same style: a capital L for the litre, the Greek mu, and one
    /// space before the unit.
    @Test func aWrittenSymbolIsPutInTheJournalsStyle() {
        check([
            ("Add 5 ml of buffer.", "Add 5 mL of buffer."), ("2 l", "2 L"), ("20 µL", "20 μL"), ("20 ul", "20 μL"),
            ("25 mcg", "25 μg"), ("3 µg", "3 μg"), ("4 µm", "4 μm"), ("10 µM", "10 μM"), ("10 uM", "10 μM"),
            ("37°C", "37 °C"), ("37 ºC", "37 °C"), ("2 hrs", "2 h"), ("30 sec", "30 s"), ("5 mins", "5 min"),
            ("5 ml", "5 mL"), ("10 mg", "10 mg"), ("50 mM", "50 mM"), ("3 nm", "3 nm"),
        ])
    }

    @Test func everyWrittenFormHasItsSymbol() {
        let cases = [
            ("km", "km"), ("m", "m"), ("cm", "cm"), ("mm", "mm"), ("μm", "μm"), ("µm", "μm"), ("nm", "nm"),
            ("Å", "Å"), ("l", "L"), ("L", "L"), ("ml", "mL"), ("mL", "mL"), ("μl", "μL"), ("μL", "μL"),
            ("µl", "μL"), ("µL", "μL"), ("ul", "μL"), ("uL", "μL"), ("nl", "nL"), ("nL", "nL"), ("kg", "kg"),
            ("g", "g"),
            ("mg", "mg"), ("μg", "μg"), ("µg", "μg"), ("ug", "μg"), ("mcg", "μg"), ("ng", "ng"), ("mol", "mol"),
            ("mmol", "mmol"), ("μmol", "μmol"), ("µmol", "μmol"), ("umol", "μmol"), ("nmol", "nmol"), ("M", "M"),
            ("mM", "mM"), ("μM", "μM"), ("µM", "μM"), ("uM", "μM"), ("nM", "nM"), ("°C", "°C"), ("ºC", "°C"),
            ("°F", "°F"), ("ºF", "°F"), ("K", "K"), ("h", "h"), ("hr", "h"), ("hrs", "h"), ("min", "min"),
            ("mins", "min"), ("s", "s"), ("sec", "s"), ("secs", "s"), ("ms", "ms"), ("μs", "μs"), ("µs", "μs"),
            ("ns", "ns"),
        ]
        check(cases.map { ("12 \($0.0)", "12 \($0.1)") })
        // Written forms match only as written.
        unchanged(["5 MG", "5 ML", "2 Min", "5 S", "3 KG", "4 Hrs", "2 UL"])
    }

    /// Units beyond the lab bench's, each with the SI prefixes it is used with, said as one word with it.
    @Test func everyOtherUnitHasItsSymbol() {
        let cases = [
            ("hertz", "Hz"), ("kilohertz", "kHz"), ("megahertz", "MHz"), ("gigahertz", "GHz"), ("joules", "J"),
            ("kilojoules", "kJ"), ("millijoules", "mJ"), ("electronvolts", "eV"), ("electron volts", "eV"),
            ("kiloelectron volts", "keV"), ("megaelectronvolts", "MeV"), ("watts", "W"), ("milliwatts", "mW"),
            ("kilowatts", "kW"), ("volts", "V"), ("millivolts", "mV"), ("kilovolts", "kV"), ("amperes", "A"),
            ("milliamperes", "mA"), ("milliamps", "mA"), ("microamps", "μA"), ("picoamps", "pA"), ("ohms", "Ω"),
            ("kiloohms", "kΩ"), ("kilohms", "kΩ"), ("megohms", "MΩ"), ("coulombs", "C"), ("nanocoulombs", "nC"),
            ("farads", "F"), ("picofarads", "pF"), ("microfarads", "μF"), ("microsiemens", "μS"),
            ("millisiemens", "mS"), ("milliteslas", "mT"), ("microtesla", "μT"), ("newtons", "N"),
            ("kilonewtons", "kN"), ("pascals", "Pa"), ("kilopascals", "kPa"), ("megapascals", "MPa"),
            ("millibars", "mbar"), ("becquerels", "Bq"), ("megabecquerels", "MBq"), ("milligrays", "mGy"),
            ("sieverts", "Sv"), ("microsieverts", "μSv"), ("kilodaltons", "kDa"), ("base pairs", "bp"),
            ("kilobases", "kb"), ("megabases", "Mb"), ("picograms", "pg"), ("femtomoles", "fmol"),
            ("picomolar", "pM"), ("picoseconds", "ps"), ("millikelvin", "mK"),
        ]
        check(cases.map { ("12 \($0.0)", "12 \($0.1)") })
        check([
            ("three kilojoules", "3 kJ"), ("five megahertz", "5 MHz"), ("ten milliamps", "10 mA"),
            ("3 kilojoules per mole", "3 kJ mol⁻¹"), ("5 joules per gram per kelvin", "5 J g⁻¹ K⁻¹"),
            ("100 mV/s", "100 mV s⁻¹"), ("9.8 newtons per kilogram", "9.8 N kg⁻¹"),
        ])
    }

    /// "amps", "Teslas", "grays", "Siemens", "daltons" and "bars" are everyday words or names too, so they are units
    /// only with a prefix.
    @Test func everydayNamesNeedAPrefix() {
        unchanged([
            "2 amps on stage", "We own 2 Teslas", "two grays and a blue", "3 Siemens scanners", "the 2 Daltons",
            "12 bars of music", "a 12 bar blues",
        ])
        check([
            ("2 milliamps", "2 mA"), ("3 milliteslas", "3 mT"), ("2 milligrays", "2 mGy"),
            ("50 kilodaltons", "50 kDa"),
        ])
    }

    /// The recognizer's symbols for the other units are put in the same style. Its one-letter symbols are already in
    /// it, and a capital letter after a number is often something else, so they stay as written.
    @Test func otherWrittenSymbols() {
        check([
            ("20 uA", "20 μA"), ("5 µF", "5 μF"), ("10 uV", "10 μV"), ("3 \u{2126}", "3 Ω"),
            ("10 k\u{2126}", "10 kΩ"), ("5 kHz", "5 kHz"), ("2 MPa", "2 MPa"), ("50 kDa", "50 kDa"),
            ("3 mSv", "3 mSv"), ("5 dl", "5 dL"), ("at 70 mv", "at 70 mV"),
            ("10 centigrays", "10 cGy"), ("10 cGy", "10 cGy"), ("3 \u{212B}", "3 Å"),
        ])
        unchanged(["5 V", "2 A", "grade 5 A/B", "a 5 S/N ratio", "5 J/g", "5 um", "the 3 us", "at 5 pm", "two mv"])
        // "kb" and "Mb" written are as often data as base pairs.
        unchanged(["a 100 Mb/s link", "download at 10 kb/s"])
    }

    /// A written symbol with a prefix is a unit after a number said in words too; one without stays.
    @Test func aPrefixedSymbolCountsAfterWords() {
        check([
            ("Dissolve one mg per milliliter in water.", "Dissolve 1 mg mL⁻¹ in water."),
            ("Add a hundred and five mL of ethanol.", "Add 105 mL of ethanol."), ("two kHz", "2 kHz"),
            ("five µL", "5 μL"), ("Add one mcg of protein", "Add 1 μg of protein"),
            ("Hold at seventy mV", "Hold at 70 mV"),
        ])
        unchanged(["He makes a hundred K a year", "set two min values", "two Hz"])
    }

    /// Singular and plural, British and American spellings, any case; symbols keep their case.
    @Test func spellingsAndCaseDoNotMatter() {
        check([
            ("1 metre", "1 m"), ("3 metres", "3 m"), ("1 litre", "1 L"), ("250 Millilitres", "250 mL"),
            ("4 MICRONS", "4 μm"), ("1 degree celsius", "1 °C"), ("2 Kilograms", "2 kg"),
            ("6 micrometres", "6 μm"), ("3 ångströms", "3 Å"), ("1 Ångström", "1 Å"),
            ("37 degrees\tCelsius", "37 °C"), ("37 degrees  C", "37 °C"),
        ])
        // "M" is molar and "m" a metre; "MG" is not a symbol.
        check([("5 M", "5 M"), ("5 m", "5 m")])
    }

    @Test func decimalsAndThousandsAreNumbers() {
        check([
            ("5 million milliliters", "5 million mL"), ("2.5 billion nanometers", "2.5 billion nm"),
            ("2.5 milliliters", "2.5 mL"), (".5 grams", ".5 g"), ("0.25 millimolar", "0.25 mM"),
            ("10,000 meters", "10,000 m"), ("5-10 milligrams", "5-10 mg"),
        ])
    }

    /// A spoken number before a unit is written in digits, whatever its size, because a symbol takes digits.
    @Test func aSpokenNumberBeforeAUnitBecomesDigits() {
        check([
            ("five milliliters", "5 mL"), ("Add two grams.", "Add 2 g."), ("Zero degrees Celsius", "0 °C"),
            ("one meter", "1 m"), ("(twenty five milliliters)", "(25 mL)"), ("twenty-five meters", "25 m"),
            ("a hundred and five meters", "105 m"), ("Add a hundred milliliters", "Add 100 mL"),
            ("two thousand and one meters", "2001 m"), ("thirteen thousand grams", "13,000 g"),
            ("three point five grams", "3.5 g"), ("Add point oh five milliliters", "Add 0.05 mL"),
            ("three point oh five grams", "3.05 g"), ("First line.\ntwenty five milliliters", "First line.\n25 mL"),
            ("\"twenty five milliliters\"", "\"25 mL\""),
        ])
    }

    /// With spoken numbers off, number words stay words, and so does the unit after them.
    @Test func withoutNumberWordsOnlyDigitsCount() {
        #expect(format("five milliliters", numberWords: false) == "five milliliters")
        #expect(format("between two and five milliliters", numberWords: false) == "between two and five milliliters")
        #expect(format("5 milliliters", numberWords: false) == "5 mL")
    }

    /// Words around the number are not part of it: only the whole run of number words before the unit is.
    @Test func onlyTheNumberIsRead() {
        check([
            ("Add buffer and five milliliters.", "Add buffer and 5 mL."), ("salt and two grams", "salt and 2 g"),
            ("a good point five meters on", "a good point 5 m on"), ("And five grams", "And 5 g"),
            ("twenty, five milliliters", "twenty, 5 mL"), ("oh five meters", "oh 5 m"),
        ])
        // A run that is not one number is left as it was said.
        unchanged(["two oh five meters", "hundred hundred meters"])
    }

    /// Both ends of a range said before a unit are numbers.
    @Test func bothEndsOfARangeAreDigits() {
        check([
            ("between two and five milliliters", "between 2 and 5 mL"), ("two to five grams", "2 to 5 g"),
            ("Add between 2 and 5 mL", "Add between 2 and 5 mL"), ("two or three grams", "2 or 3 g"),
            ("two to 5 mL", "2 to 5 mL"), ("two through five milliliters", "2 through 5 mL"),
        ])
        // "and" joins a range only after "between", and a number with "and" in it stays one number.
        check([
            ("steps one and five grams", "steps one and 5 g"),
            ("between two and a hundred and five milliliters", "between 2 and 105 mL"),
            ("Take five and a hundred and five milliliters", "Take five and 105 mL"),
        ])
    }

    /// A temperature below zero takes the minus sign, said or written.
    @Test func aTemperatureBelowZeroTakesTheMinusSign() {
        check([
            ("Store at minus eighty degrees Celsius", "Store at −80 °C"), ("minus 80 degrees C", "−80 °C"),
            ("negative two kelvin", "−2 K"), ("at -20 °C", "at −20 °C"), ("at -20°C", "at −20 °C"),
            ("from 5-10 °C", "from 5-10 °C"),
            ("Store at minus twenty to minus eighty degrees Celsius", "Store at −20 to −80 °C"),
            ("between minus ten and five degrees C", "between −10 and 5 °C"),
            ("minus two to five degrees Celsius", "−2 to 5 °C"),
            ("-20 to -5 °C", "−20 to −5 °C"), ("between -10 and 5 °C", "between −10 and 5 °C"),
        ])
        // After a number or a temperature, "minus" is arithmetic; a written "K" is not a temperature's sign.
        check([
            ("100 minus 20 degrees Celsius", "100 minus 20 °C"), ("20 °C minus 5 °C", "20 °C minus 5 °C"),
            ("37 degrees Celsius minus 2 degrees Celsius", "37 °C minus 2 °C"), ("a -50 K drop", "a -50 K drop"),
            ("minus 50 K in revenue", "minus 50 K in revenue"), ("minus 50 kelvin", "−50 K"),
            ("a change of minus five millikelvin", "a change of −5 mK"), ("at -20 mK", "at −20 mK"),
        ])
        // Only a temperature: elsewhere "minus" is arithmetic.
        check([("10 milliliters minus two milliliters", "10 mL minus 2 mL")])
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
            ("5 milligrams per milliliter", "5 mg mL⁻¹"),
            ("1 mg per milliliter", "1 mg mL⁻¹"),
            ("25 mcg/mL", "25 μg mL⁻¹"),
            ("10 mg/kg", "10 mg kg⁻¹"),
            ("3 meters per second", "3 m s⁻¹"),
            ("2 mL per minute", "2 mL min⁻¹"),
            ("10 milligrams per kilogram per hour", "10 mg kg⁻¹ h⁻¹"),
            ("1.5 km/h", "1.5 km h⁻¹"),
            ("5 milligrams\tper  milliliter", "5 mg mL⁻¹"),
            ("😀 5 milligrams per milliliter", "😀 5 mg mL⁻¹"),
            // After "per", only a unit counts.
            ("5 grams per person", "5 g per person"),
            ("9.8 meters per second squared", "9.8 m s⁻²"),
            ("2 grams per centimeter cubed", "2 g cm⁻³"),
            ("5 meters squared", "5 m²"),
        ])
    }

    /// Without a number right before it, a unit stays as it is, and so does anything that only looks like a unit.
    @Test func otherWordsStayAsTheyAre() {
        unchanged([
            "The meter is broken.", "a few meters away", "meters of cable", "a few minutes later", "meters per second",
            "5 metersticks", "5 meter-long rods", "5\nmeters", "v2 meters", "1.2.3 meters", "3 molars",
            "5 degrees", "Store at minus 80 degrees", "5 degrees Cooler", "5 percent", "5mL", "4K", "I'm 5", "five", "",
            "a $5 meter", "a €5 liter", "a £20 kilogram bag", "at 3:05 meters", "and/or 5 per",
            "We took 2 L.A. trips", "two M&Ms", "the 2 M.D. reports", "𝑥5 meters", "٢5 meters",
            "cafe\u{301}5 meters", "37degrees Celsius",
            // An identifier or a date is not a number, nor a word number before a written symbol.
            "COVID-19 L", "UTF-8 L", "ISO-8601 sec", "v2-5 meters", "p-5°C", "2026-05-10 L",
            "He makes a hundred K a year", "spelled with two s", "set two min values", "two min/max",
            // "second" after a number other than one is the ordinal.
            "2024 second quarter", "2025 second half", "a 30 second delay",
            // A slash chain that runs on past the units is left as written.
            "10 mg/kg/day",
        ])
    }

    /// Text already in the journal's style is left as it is.
    @Test func journalStyleIsKept() {
        unchanged(["1 mg mL⁻¹", "25 μg mL⁻¹", "−80 °C", "5 mL", "9.8 m s⁻²", "between 2 and 5 mL"])
    }

    @Test func oneSpaceBeforeTheUnitAndWhatFollowsIsKept() {
        check([
            ("5  meters, then 3 grams!", "5 m, then 3 g!"), ("(5 milliliters)", "(5 mL)"),
            ("\"10 microns\"", "\"10 μm\""),
        ])
    }
}
