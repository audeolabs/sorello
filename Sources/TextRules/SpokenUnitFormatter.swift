import Foundation

/// Writes a unit right after a number as Nature writes it, whether it was said as a word or the recognizer wrote a
/// symbol: "5 milliliters" and "5 mL" → "5 ml", "10 microns" → "10 μm", "37 degrees C" → "37 °C", "1 mg per
/// milliliter" and "1 mg/mL" → "1 mg ml⁻¹". A Labs experiment, off unless the user turns it on (ARCHITECTURE.md,
/// section 1, "Rules, not a language model").
///
/// The style is Nature's, the journal with the highest impact factor of those compared (Nature, Science, JACS): one
/// space between number and unit, a lowercase litre ("ml", "μl"), the Greek letter mu, "h", "min" and "s" for
/// time, negative exponents for "per" ("mg ml⁻¹", "m s⁻²"), and the minus sign below zero ("−80 °C").
///
/// - The number is digits as the number rule writes them ("2.5", ".5", "10,000", "5 million"), not part of a longer
///   run of letters, digits or dots ("v2", "1.2.3"), and not a price or a clock time ("$5", "3:05").
/// - With `numberWords`, a number said in words right before the unit is written in digits, whatever its size,
///   because a symbol takes digits: "twenty five milliliters" → "25 ml", "a hundred and five meters" → "105 m",
///   "point oh five grams" → "0.05 g". The words are the run of number words before the unit, past spaces and tabs
///   only; a run that is not one number ("two oh five") stays as it is. "mole", "molar", "hour", "minute" and
///   "second" are everyday words too ("two moles on her arm", "give me one minute"), so they count only after
///   digits, which is how the recognizer writes a timing ("2 hours").
/// - A range before the unit has both ends in digits: "two to five", "two through five", "two or three", and
///   "between two and five".
/// - The unit follows the number after spaces or tabs, which become one space; "°C" may follow it directly. A
///   spoken unit is matched in either spelling, singular or plural, in any case; a written symbol only as it is
///   written ("mL", "µl", "uL", "mcg", "hrs"), so "MG" is not one. It ends where its word ends: "5 metersticks",
///   "5 meter-long", "2 L.A. trips" and "two M&Ms" stay. The units are length (km, m, cm, mm, μm, nm, Å), volume
///   (l, ml, μl, nl), mass (kg, g, mg, μg, ng), amount (mol, mmol, μmol, nmol), concentration (M, mM, μM, nM),
///   temperature (°C, °F, K) and time (h, min, s, ms, μs, ns). "degrees" alone is an angle and stays.
/// - "squared" or "cubed" after a unit is its power ("m²"). "per" and a unit, or a slash and a unit, after the unit
///   become a negative exponent: "mg/kg/h" → "mg kg⁻¹ h⁻¹", "meters per second squared" → "m s⁻²".
/// - Before a temperature, "minus" or "negative", or a hyphen, that does not follow a number is the minus sign, at
///   either end of a range: "minus twenty to minus eighty degrees Celsius" → "−20 to −80 °C".
/// - Everything else is kept as written.
public enum SpokenUnitFormatter {
    /// `text` with each unit right after a number written in the journal's style.
    public static func format(_ text: String, numberWords: Bool) -> String {
        guard let expression else { return text }
        let source = text as NSString
        var result = ""
        var copied = 0
        for match in expression.matches(in: text, range: NSRange(location: 0, length: source.length)) {
            let unit = source.substring(with: match.range(at: 1))
            guard let symbol = symbol(unit) else { continue }
            let written = symbols.written[unit] != nil
            // A written "K" is as often a thousand ("50 K in revenue") as a kelvin, so it takes no sign.
            let temperature = symbol == "\u{B0}C" || symbol == "\u{B0}F" || (symbol == "K" && !written)
            guard let quantity = Quantity(before: match.range(at: 1).location, in: source, numberWords: numberWords,
                                          tight: unit.hasPrefix("\u{B0}") || unit.hasPrefix("\u{BA}"),
                                          temperature: temperature, after: copied),
                  quantity.start >= copied,
                  // The recognizer writes a symbol after digits; after words it is something else ("two min values").
                  quantity.isDigits || !(written || digitsOnly.contains(unit.lowercased())),
                  // "second" is also the ordinal ("2024 second quarter"); as a unit it follows one or a fraction.
                  unit.lowercased() != "second" || quantity.number == "1" || quantity.number.contains(".")
            else { continue }
            var replacement = quantity.text + " " + symbol + power(match.range(at: 2), in: source, negative: false)
            let chain = source.substring(with: match.range(at: 3))
            if !chain.isEmpty {
                // A slash chain that runs on past the units ("mg/kg/day") is left as written.
                replacement += continuesWithSlash(after: NSMaxRange(match.range), in: source) ? chain : exponents(chain)
            }
            result += source.substring(with: NSRange(location: copied, length: quantity.start - copied)) + replacement
            copied = NSMaxRange(match.range)
        }
        result += source.substring(from: copied)
        return result
    }

    // MARK: Units

    /// Each unit's spoken forms, matched in any case, its written forms, matched as written, and its symbol. "μ" is
    /// U+03BC, the Greek letter, which Nature mostly sets; "µ" (U+00B5, the micro sign), "u" and "mc" stand for it.
    private static let units: [(spoken: [String], written: [String], symbol: String)] = [
        (["kilometer", "kilometers", "kilometre", "kilometres"], ["km"], "km"),
        (["meter", "meters", "metre", "metres"], ["m"], "m"),
        (["centimeter", "centimeters", "centimetre", "centimetres"], ["cm"], "cm"),
        (["millimeter", "millimeters", "millimetre", "millimetres"], ["mm"], "mm"),
        (["micrometer", "micrometers", "micrometre", "micrometres", "micron", "microns"], ["\u{3BC}m", "\u{B5}m"],
         "\u{3BC}m"),
        (["nanometer", "nanometers", "nanometre", "nanometres"], ["nm"], "nm"),
        (["angstrom", "angstroms", "\u{E5}ngstr\u{F6}m", "\u{E5}ngstr\u{F6}ms"], ["\u{C5}"], "\u{C5}"),
        (["liter", "liters", "litre", "litres"], ["l", "L"], "l"),
        (["milliliter", "milliliters", "millilitre", "millilitres"], ["ml", "mL"], "ml"),
        (["microliter", "microliters", "microlitre", "microlitres"],
         ["\u{3BC}l", "\u{3BC}L", "\u{B5}l", "\u{B5}L", "ul", "uL"], "\u{3BC}l"),
        (["nanoliter", "nanoliters", "nanolitre", "nanolitres"], ["nl", "nL"], "nl"),
        (["kilogram", "kilograms"], ["kg"], "kg"),
        (["gram", "grams"], ["g"], "g"),
        (["milligram", "milligrams"], ["mg"], "mg"),
        (["microgram", "micrograms"], ["\u{3BC}g", "\u{B5}g", "ug", "mcg"], "\u{3BC}g"),
        (["nanogram", "nanograms"], ["ng"], "ng"),
        (["mole", "moles"], ["mol"], "mol"),
        (["millimole", "millimoles"], ["mmol"], "mmol"),
        (["micromole", "micromoles"], ["\u{3BC}mol", "\u{B5}mol", "umol"], "\u{3BC}mol"),
        (["nanomole", "nanomoles"], ["nmol"], "nmol"),
        (["molar"], ["M"], "M"),
        (["millimolar"], ["mM"], "mM"),
        (["micromolar"], ["\u{3BC}M", "\u{B5}M", "uM"], "\u{3BC}M"),
        (["nanomolar"], ["nM"], "nM"),
        (["degree celsius", "degrees celsius", "degree centigrade", "degrees centigrade", "degree c", "degrees c"],
         ["\u{B0}C", "\u{BA}C"], "\u{B0}C"),
        (["degree fahrenheit", "degrees fahrenheit", "degree f", "degrees f"], ["\u{B0}F", "\u{BA}F"], "\u{B0}F"),
        (["kelvin", "kelvins"], ["K"], "K"),
        (["hour", "hours"], ["h", "hr", "hrs"], "h"),
        (["minute", "minutes"], ["min", "mins"], "min"),
        (["second", "seconds"], ["s", "sec", "secs"], "s"),
        (["millisecond", "milliseconds"], ["ms"], "ms"),
        (["microsecond", "microseconds"], ["\u{3BC}s", "\u{B5}s"], "\u{3BC}s"),
        (["nanosecond", "nanoseconds"], ["ns"], "ns"),
    ]

    /// Spoken forms, lowercased with one space between words, and written forms as written, to their symbols.
    private static let symbols: (spoken: [String: String], written: [String: String]) = {
        var spoken: [String: String] = [:], written: [String: String] = [:]
        for unit in units {
            for form in unit.spoken { spoken[form] = unit.symbol }
            for form in unit.written { written[form] = unit.symbol }
        }
        return (spoken, written)
    }()

    /// Spoken units that are everyday words as well, so a number said in words before them is not enough.
    private static let digitsOnly: Set<String> = [
        "mole", "moles", "molar", "hour", "hours", "minute", "minutes", "second", "seconds",
    ]

    /// A unit's symbol from its form as matched: a written form exactly, a spoken one in any case with any spaces
    /// or tabs between its words.
    private static func symbol(_ matched: String) -> String? {
        if let symbol = symbols.written[matched] { return symbol }
        let words = matched.lowercased().split(whereSeparator: { $0 == " " || $0 == "\t" })
        return symbols.spoken[words.joined(separator: " ")]
    }

    /// The superscript for "squared" or "cubed" in `range`, negative after "per"; empty when there is none.
    private static func power(_ range: NSRange, in source: NSString, negative: Bool) -> String {
        let sign = negative ? "\u{207B}" : ""
        guard range.location != NSNotFound, range.length > 0 else { return negative ? sign + "\u{B9}" : "" }
        let word = source.substring(with: range).trimmingCharacters(in: .whitespaces).lowercased()
        return sign + (word == "cubed" ? "\u{B3}" : "\u{B2}")
    }

    /// Whether a slash and a letter come at `location`, past spaces and tabs.
    private static func continuesWithSlash(after location: Int, in source: NSString) -> Bool {
        var position = location
        while position < source.length, [0x20, 0x09].contains(source.character(at: position)) { position += 1 }
        guard position < source.length, source.character(at: position) == 0x2F else { return false }
        position += 1
        while position < source.length, [0x20, 0x09].contains(source.character(at: position)) { position += 1 }
        return position < source.length && (Unicode.Scalar(source.character(at: position))?.properties.isAlphabetic
                                             ?? true)
    }

    /// "per gram per second squared" or "/g/s" as negative exponents: " g⁻¹ s⁻²".
    private static func exponents(_ chain: String) -> String {
        guard let chainUnitExpression else { return "" }
        let source = chain as NSString
        return chainUnitExpression.matches(in: chain, range: NSRange(location: 0, length: source.length))
            .compactMap { match in
                symbol(source.substring(with: match.range(at: 1)))
                    .map { " " + $0 + power(match.range(at: 2), in: source, negative: true) }
            }
            .joined()
    }

    // MARK: Expressions

    /// Every unit's forms as alternatives, longest first so a form never stops inside a longer one: spoken forms in
    /// any case, with any spaces or tabs between two words, then written forms only as written.
    private static let unitPattern: String = {
        let spoken = units.flatMap(\.spoken).sorted { $0.count > $1.count }
            .map { NSRegularExpression.escapedPattern(for: $0).replacingOccurrences(of: " ", with: "[ \\t]+") }
        let written = units.flatMap(\.written).sorted { $0.count > $1.count }
            .map { NSRegularExpression.escapedPattern(for: $0) }
        return "(?:" + spoken.joined(separator: "|") + "|(?-i:" + written.joined(separator: "|") + "))"
    }()

    /// Where a word ends: no letter, digit, underscore, apostrophe, hyphen or "&" follows, nor a dot and a letter
    /// ("L.A.").
    private static let wordEnd = "(?![\\p{L}\\p{N}_'\u{2019}&-])(?!\\.\\p{L})"

    /// No letter, underscore or apostrophe right before a unit. A digit may be: "37°C".
    private static let unitStart = "(?<![\\p{L}_'\u{2019}])"

    /// "squared" or "cubed" after a unit.
    private static let powerPattern = "(?:[ \\t]+(?:squared|cubed)" + wordEnd + ")"

    /// "per" or "/" and a unit, with its power; `capturing` makes the unit group 1 and the power group 2.
    private static func chainStep(capturing: Bool) -> String {
        let open = capturing ? "(" : "(?:"
        return "(?:[ \\t]+per[ \\t]+|[ \\t]*/[ \\t]*)" + unitStart + open + unitPattern + ")" + wordEnd
            + open + powerPattern + ")?"
    }

    /// 1: a unit; 2: its power; 3: the "per" or "/" chain after it.
    private static let expression: NSRegularExpression? = {
        let pattern = unitStart + "(" + unitPattern + ")" + wordEnd + "(" + powerPattern + ")?"
            + "((?:" + chainStep(capturing: false) + ")*)"
        return try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive])
    }()

    /// One step of a chain the expression matched. 1: its unit; 2: its power.
    private static let chainUnitExpression: NSRegularExpression? = {
        try? NSRegularExpression(pattern: chainStep(capturing: true), options: [.caseInsensitive])
    }()

    /// A number in digits, as the number rule writes it.
    private static let digitsExpression: NSRegularExpression? = {
        try? NSRegularExpression(pattern: "^(?:(?:[0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)(?:\\.[0-9]+)?|\\.[0-9]+)$")
    }()

    // MARK: The number

    /// What goes before a unit's symbol: its number in digits, with a range's first number and the signs.
    private struct Quantity {
        /// Where the text it replaces starts.
        var start: Int
        /// The digits, with the range and the signs.
        var text: String
        /// The number was written in digits, not said in words.
        var isDigits: Bool
        /// The number right before the unit, in digits, without the range or a sign.
        var number: String

        /// The quantity whose number ends just before `location`, past spaces and tabs (none needed when `tight`).
        /// `after` is where the text the previous unit replaced ends: a "minus" right after it is arithmetic.
        init?(before location: Int, in source: NSString, numberWords: Bool, tight: Bool, temperature: Bool,
              after: Int) {
            let end = skipBlanks(back: location, in: source)
            guard tight || end < location, let number = Number(endingAt: end, in: source, numberWords: numberWords)
            else { return nil }
            (start, text) = Self.signed(number, in: source, temperature: temperature, after: after)
            isDigits = number.isDigits
            self.number = number.digits
            // A range: "two to five", "two through five", "two or three", "between two and 5".
            let joinerEnd = skipBlanks(back: start, in: source)
            guard joinerEnd < start, let (joiner, joinerStart) = word(endingAt: joinerEnd, in: source),
                  ["to", "through", "or", "and"].contains(joiner.lowercased()) else { return }
            let firstEnd = skipBlanks(back: joinerStart, in: source)
            guard firstEnd < joinerStart,
                  let first = Number(endingAt: firstEnd, in: source, numberWords: numberWords) else { return }
            let (firstStart, firstText) = Self.signed(first, in: source, temperature: temperature, after: after)
            if joiner.lowercased() == "and" {
                let before = skipBlanks(back: firstStart, in: source)
                guard before < firstStart, let (word, _) = word(endingAt: before, in: source),
                      word.lowercased() == "between" else { return }
            }
            text = firstText + source.substring(with: NSRange(location: firstEnd, length: start - firstEnd)) + text
            start = firstStart
        }

        /// The number's start and digits, with the minus sign before a temperature: from a hyphen or minus sign, or
        /// "minus" or "negative", that does not follow a number or the previous unit (`after`).
        private static func signed(_ number: Number, in source: NSString, temperature: Bool,
                                   after: Int) -> (Int, String) {
            let unsigned = (number.start, number.digits)
            guard temperature else { return unsigned }
            let signStart: Int
            if number.start > 0, [0x2D, 0x2212].contains(source.character(at: number.start - 1)) {
                let beforeSign = scalar(before: number.start - 1, in: source)
                guard !(beforeSign.map(continuesWord) ?? false) else { return unsigned }
                signStart = number.start - 1
            } else {
                let signEnd = skipBlanks(back: number.start, in: source)
                guard signEnd < number.start, let (sign, start) = word(endingAt: signEnd, in: source),
                      ["minus", "negative"].contains(sign.lowercased()) else { return unsigned }
                signStart = start
            }
            let before = skipBlanks(back: signStart, in: source)
            if after > 0, before == after { return unsigned }
            if before < signStart, Number(endingAt: before, in: source, numberWords: true) != nil { return unsigned }
            return (signStart, "\u{2212}" + number.digits)
        }
    }

    /// One number: digits, or with `numberWords` a run of number words that is one number.
    private struct Number {
        var start: Int
        var digits: String
        var isDigits: Bool

        init?(endingAt end: Int, in source: NSString, numberWords: Bool) {
            var start = end
            while start > 0, let scalar = Unicode.Scalar(source.character(at: start - 1)),
                  ("0"..."9").contains(scalar) || scalar == "." || scalar == "," { start -= 1 }
            if start < end {
                let candidate = source.substring(with: NSRange(location: start, length: end - start))
                guard let expression = digitsExpression,
                      expression.firstMatch(in: candidate, range: NSRange(location: 0, length: end - start)) != nil
                else { return nil }
                if let before = scalar(before: start, in: source) {
                    if continuesWord(before) && before != "-" || before.properties.generalCategory == .currencySymbol
                        || before == ":" {
                        return nil
                    }
                    // After a hyphen, a range ("5-10") or a sign, but not an identifier or a date ("COVID-19",
                    // "2026-05-10").
                    if before == "-" {
                        var digitsStart = start - 1
                        while digitsStart > 0, (0x30...0x39).contains(source.character(at: digitsStart - 1)) {
                            digitsStart -= 1
                        }
                        let joined = scalar(before: digitsStart, in: source)
                        if let joined, joined == "-" || continuesWord(joined) { return nil }
                    }
                }
                self.start = start
                digits = candidate
                isDigits = true
                return
            }
            var run = numberWordRun(endingAt: end, in: source)
            // "5 million", as the number rule writes a whole number of millions.
            if run.count == 1, let scale = run.first?.pieces, scale.count == 1,
               ["million", "billion", "trillion"].contains(scale[0]) {
                let digitsEnd = skipBlanks(back: run[0].start, in: source)
                guard digitsEnd < run[0].start, let head = Number(endingAt: digitsEnd, in: source, numberWords: false)
                else { return nil }
                self.start = head.start
                digits = head.digits + " " + scale[0]
                isDigits = true
                return
            }
            guard numberWords else { return nil }
            var digits = SpokenNumberFormatter.digits(forNumberWords: run.flatMap(\.pieces))
            // "two and a hundred and five": the number is the longest that follows an "and", and what comes before
            // it may begin a range.
            for and in run.indices where digits == nil && run[and].pieces == ["and"] {
                let rest = Array(run[(and + 1)...])
                if let value = SpokenNumberFormatter.digits(forNumberWords: rest.flatMap(\.pieces)) {
                    run = rest
                    digits = value
                }
            }
            guard let digits, let first = run.first else { return nil }
            self.start = first.start
            self.digits = digits
            isDigits = false
        }
    }

    /// The number words that end at `end`, each split at its hyphens, and where each starts: the longest run of
    /// words, separated by spaces or tabs only, that are number words, "and", "point", or "a", less an "and",
    /// "point", "oh" or "a" that starts it. "a" before a scale stays ("a hundred"), and so does "point" before
    /// "oh" ("point oh five").
    private static func numberWordRun(endingAt end: Int, in source: NSString) -> [(pieces: [String], start: Int)] {
        var run: [(pieces: [String], start: Int)] = []
        var position = end
        while let (word, start) = word(endingAt: position, in: source) {
            let pieces = word.lowercased().split(separator: "-", omittingEmptySubsequences: false).map(String.init)
            guard pieces.allSatisfy({ SpokenNumberFormatter.isCardinalWord($0) || ["and", "point", "a"].contains($0) })
            else { break }
            run.insert((pieces, start), at: 0)
            let before = skipBlanks(back: start, in: source)
            guard before < start else { break }
            position = before
        }
        while let first = run.first?.pieces, first.count == 1, ["and", "point", "oh", "a"].contains(first[0]) {
            let next = run.count > 1 ? run[1].pieces[0] : nil
            if first[0] == "a", let next, ["hundred", "thousand", "million", "billion", "trillion"].contains(next) {
                break
            }
            if first[0] == "point", next == "oh" { break }
            run.removeFirst()
        }
        return run
    }

    /// The word of ASCII letters and hyphens that ends at `end`, and where it starts. Nil when none does, or when it
    /// is the end of a longer word ("café", "x5").
    private static func word(endingAt end: Int, in source: NSString) -> (String, Int)? {
        var start = end
        while start > 0, let scalar = Unicode.Scalar(source.character(at: start - 1)),
              ("a"..."z").contains(scalar) || ("A"..."Z").contains(scalar) || scalar == "-" { start -= 1 }
        guard start < end else { return nil }
        if let before = scalar(before: start, in: source), continuesWord(before) { return nil }
        return (source.substring(with: NSRange(location: start, length: end - start)), start)
    }

    /// The character, as one scalar, that ends just before `location`, a surrogate pair included; nil at the start.
    private static func scalar(before location: Int, in source: NSString) -> Unicode.Scalar? {
        guard location > 0 else { return nil }
        let last = source.character(at: location - 1)
        if UTF16.isTrailSurrogate(last), location > 1, UTF16.isLeadSurrogate(source.character(at: location - 2)) {
            return String(decoding: [source.character(at: location - 2), last], as: UTF16.self).unicodeScalars.first
        }
        return Unicode.Scalar(last)
    }

    /// Where the spaces and tabs before `location` start.
    private static func skipBlanks(back location: Int, in source: NSString) -> Int {
        var position = location
        while position > 0, [0x20, 0x09].contains(source.character(at: position - 1)) { position -= 1 }
        return position
    }

    /// A letter, digit, combining mark, underscore, apostrophe or hyphen: part of a word, so a word or number
    /// cannot start after it.
    private static func continuesWord(_ scalar: Unicode.Scalar) -> Bool {
        let properties = scalar.properties
        return properties.isAlphabetic || properties.numericType != nil
            || [.nonspacingMark, .spacingMark, .enclosingMark].contains(properties.generalCategory)
            || "_'\u{2019}-".unicodeScalars.contains(scalar)
    }
}

