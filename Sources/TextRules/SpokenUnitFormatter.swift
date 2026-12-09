import Foundation

/// Writes a unit right after a number as Nature writes it, whether it was said as a word or the recognizer wrote a
/// symbol: "5 milliliters" and "5 mL" → "5 ml", "10 microns" → "10 μm", "37 degrees C" → "37 °C", "1 mg per
/// milliliter" and "1 mg/mL" → "1 mg ml⁻¹". A Labs experiment, off unless the user turns it on (ARCHITECTURE.md,
/// section 1, "Rules, not a language model").
///
/// The style is Nature's, the journal with the highest impact factor of those compared (Nature, Science, JACS): one
/// space between number and unit, a lowercase litre ("ml", "μl"), the Greek letter mu, "h", "min" and "s" for
/// time, a negative exponent for "per" ("mg ml⁻¹", "m s⁻¹"), and the minus sign below zero ("−80 °C").
///
/// - The number is digits as the number rule writes them ("2.5", ".5", "10,000"), not part of a longer run of
///   letters, digits or dots ("v2", "1.2.3"), and not a price or a clock time ("$5", "3:05").
/// - With `numberWords`, a number said in words right before the unit is written in digits, whatever its size,
///   because a symbol takes digits: "twenty five milliliters" → "25 ml", "a hundred and five meters" → "105 m".
///   The words are the run of number words before the unit, past spaces and tabs only; a run that is not one
///   number ("two oh five") stays as it is. "mole" and "molar" are everyday words too ("two moles on her arm"),
///   so they count only after digits.
/// - A range before the unit has both ends in digits: "between two and five milliliters" → "between 2 and 5 ml";
///   "two to five" and "two or three" too.
/// - The unit follows the number after spaces or tabs, which become one space; "°C" may follow it directly. A
///   spoken unit is matched in either spelling, singular or plural, in any case; a written symbol only as it is
///   written ("mL", "µl", "uL", "mcg", "hrs"), so "MG" is not one. It ends where its word ends: "5 metersticks"
///   and "5 meter-long" stay. The units are length (km, m, cm, mm, μm, nm, Å), volume (l, ml, μl, nl), mass (kg,
///   g, mg, μg, ng), amount (mol, mmol, μmol, nmol), concentration (M, mM, μM, nM), temperature (°C, °F, K) and
///   time (h, min, s, ms, μs, ns). "degrees" alone is an angle and stays.
/// - "per" and a unit, or a slash and a unit, after the unit become a negative exponent: "mg/kg/h" → "mg kg⁻¹ h⁻¹".
/// - Before a temperature, "minus", "negative", or a hyphen that does not follow a number, is the minus sign.
/// - Everything else is kept as written.
public enum SpokenUnitFormatter {
    /// `text` with each unit right after a number written in the journal's style.
    public static func format(_ text: String, numberWords: Bool) -> String {
        guard let expression else { return text }
        let source = text as NSString
        var result = ""
        var copied = 0
        for match in expression.matches(in: text, range: NSRange(location: 0, length: source.length)) {
            let unitRange = match.range(at: 1)
            let unit = source.substring(with: unitRange)
            guard let symbol = symbol(unit) else { continue }
            let temperature = symbol == "\u{B0}C" || symbol == "\u{B0}F" || symbol == "K"
            guard let quantity = Quantity(before: unitRange.location, in: source, numberWords: numberWords,
                                          tight: symbol.hasPrefix("\u{B0}"), temperature: temperature),
                  quantity.start >= copied,
                  quantity.isDigits || !digitsOnly.contains(unit.lowercased()) else { continue }
            var replacement = quantity.text + " " + symbol
            if match.range(at: 2).length > 0 { replacement += exponents(source.substring(with: match.range(at: 2))) }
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

    /// Units that are everyday words as well, so a number said in words before them is not enough.
    private static let digitsOnly: Set<String> = ["mole", "moles", "molar"]

    /// A unit's symbol from its form as matched: a written form exactly, a spoken one in any case with any spaces
    /// or tabs between its words.
    private static func symbol(_ matched: String) -> String? {
        if let symbol = symbols.written[matched] { return symbol }
        let words = matched.lowercased().split(whereSeparator: { $0 == " " || $0 == "\t" })
        return symbols.spoken[words.joined(separator: " ")]
    }

    /// "per gram per hour" or "/g/h" as negative exponents: " g⁻¹ h⁻¹".
    private static func exponents(_ chain: String) -> String {
        guard let unitExpression else { return "" }
        let source = chain as NSString
        return unitExpression.matches(in: chain, range: NSRange(location: 0, length: source.length))
            .compactMap { symbol(source.substring(with: $0.range)) }
            .map { " " + $0 + "\u{207B}\u{B9}" }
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

    /// Where a word ends: no letter, digit, underscore, apostrophe or hyphen follows.
    private static let wordEnd = "(?![\\p{L}\\p{N}_'\u{2019}-])"

    /// No letter, underscore or apostrophe right before a unit. A digit may be: "37°C".
    private static let unitStart = "(?<![\\p{L}_'\u{2019}])"

    /// 1: a unit; 2: the "per" or "/" chain after it.
    private static let expression: NSRegularExpression? = {
        let pattern = unitStart + "(" + unitPattern + ")" + wordEnd
            + "((?:(?:[ \\t]+per[ \\t]+|[ \\t]*/[ \\t]*)" + unitPattern + wordEnd + ")*)"
        return try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive])
    }()

    /// One unit, within a chain the expression matched.
    private static let unitExpression: NSRegularExpression? = {
        try? NSRegularExpression(pattern: unitStart + unitPattern + wordEnd, options: [.caseInsensitive])
    }()

    /// A number in digits, as the number rule writes it.
    private static let digitsExpression: NSRegularExpression? = {
        try? NSRegularExpression(pattern: "^(?:(?:[0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)(?:\\.[0-9]+)?|\\.[0-9]+)$")
    }()

    // MARK: The number

    /// What goes before a unit's symbol: its number in digits, with a range's first number or a minus sign.
    private struct Quantity {
        /// Where the text it replaces starts.
        var start: Int
        /// The digits, with the range or the sign.
        var text: String
        /// The number was written in digits, not said in words.
        var isDigits: Bool

        /// The quantity whose number ends just before `location`, past spaces and tabs (none needed when `tight`).
        init?(before location: Int, in source: NSString, numberWords: Bool, tight: Bool, temperature: Bool) {
            let end = skipBlanks(back: location, in: source)
            guard tight || end < location, let number = Number(endingAt: end, in: source, numberWords: numberWords)
            else { return nil }
            start = number.start
            text = number.digits
            isDigits = number.isDigits
            // A range: "two to five", "between two and 5", "two or three".
            let joinerEnd = skipBlanks(back: number.start, in: source)
            if joinerEnd < number.start, let (joiner, joinerStart) = word(endingAt: joinerEnd, in: source),
               ["to", "and", "or"].contains(joiner.lowercased()) {
                let firstEnd = skipBlanks(back: joinerStart, in: source)
                if firstEnd < joinerStart, let first = Number(endingAt: firstEnd, in: source, numberWords: numberWords) {
                    text = first.digits
                        + source.substring(with: NSRange(location: firstEnd, length: number.start - firstEnd)) + text
                    start = first.start
                    return
                }
            }
            guard temperature else { return }
            // A sign: a hyphen or minus sign that does not follow a number, or "minus" or "negative".
            if number.start > 0, [0x2D, 0x2212].contains(source.character(at: number.start - 1)),
               number.start < 2 || !continuesWord(source.character(at: number.start - 2)) {
                start = number.start - 1
                text = "\u{2212}" + text
            } else if joinerEnd < number.start, let (sign, signStart) = word(endingAt: joinerEnd, in: source),
                      ["minus", "negative"].contains(sign.lowercased()) {
                start = signStart
                text = "\u{2212}" + text
            }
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
                if start > 0, let before = Unicode.Scalar(source.character(at: start - 1)),
                   before.properties.isAlphabetic || before.properties.generalCategory == .currencySymbol
                    || "_'\u{2019}:".unicodeScalars.contains(before) {
                    return nil
                }
                self.start = start
                digits = candidate
                isDigits = true
                return
            }
            guard numberWords else { return nil }
            var run = numberWordRun(endingAt: end, in: source)
            var digits = SpokenNumberFormatter.digits(forNumberWords: run.flatMap(\.pieces))
            // "two and five": the number is the five, and the two may begin a range.
            if digits == nil, let and = run.lastIndex(where: { $0.pieces == ["and"] }) {
                run = Array(run[(and + 1)...])
                digits = SpokenNumberFormatter.digits(forNumberWords: run.flatMap(\.pieces))
            }
            guard let digits, let first = run.first else { return nil }
            self.start = first.start
            self.digits = digits
            isDigits = false
        }
    }

    /// The number words that end at `end`, each split at its hyphens, and where each starts: the longest run of
    /// words, separated by spaces or tabs only, that are number words, "and", "point", or "a", less an "and",
    /// "point", "oh" or "a" that starts it, unless that "a" comes before a scale ("a hundred").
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
            if first[0] == "a", run.count > 1, ["hundred", "thousand", "million", "billion", "trillion"]
                .contains(run[1].pieces[0]) { break }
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
        if start > 0, continuesWord(source.character(at: start - 1)) { return nil }
        return (source.substring(with: NSRange(location: start, length: end - start)), start)
    }

    /// Where the spaces and tabs before `location` start.
    private static func skipBlanks(back location: Int, in source: NSString) -> Int {
        var position = location
        while position > 0, [0x20, 0x09].contains(source.character(at: position - 1)) { position -= 1 }
        return position
    }

    /// A letter, digit, underscore, apostrophe or hyphen: part of a word, so a word or number cannot start after it.
    private static func continuesWord(_ unit: unichar) -> Bool {
        guard let scalar = Unicode.Scalar(unit) else { return false }
        return scalar.properties.isAlphabetic || scalar.properties.numericType != nil
            || "_'\u{2019}-".unicodeScalars.contains(scalar)
    }
}
