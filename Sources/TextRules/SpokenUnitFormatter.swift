import Foundation

/// Writes a scientific unit said right after a number as its symbol: "5 milliliters" → "5 ml", "10 microns" →
/// "10 μm", "37 degrees Celsius" → "37 °C". A Labs experiment, off unless the user turns it on (ARCHITECTURE.md,
/// section 1, "Rules, not a language model").
///
/// - The number is digits as the number rule writes them ("2.5", ".5", "10,000"), not part of a longer run of
///   letters, digits or dots ("v2", "1.2.3"), and not a price or a clock time ("$5", "3:05").
/// - With `numberWords`, a number word from zero to nine counts too and is written as its digit, because a symbol
///   takes digits and the number rule leaves those as words. A number word inside a longer number left as words
///   ("a hundred and five", "twenty-five", "three point five") does not; a sign before it is not part of it
///   ("minus 5 °C"), as the number rule has it. "and", "point" and "oh" continue a number only after one:
///   "salt and five grams" → "salt and 5 g". "mole" and "molar" are everyday words too ("two moles on her arm"),
///   so they count only after digits.
/// - The unit follows the number after spaces or tabs, in either spelling, singular or plural, in any case, and
///   ends where its word ends: "5 metersticks" and "5 meter-long" stay. The units are length (km, m, cm, mm, μm,
///   nm, Å), volume (l, ml, μl, nl), mass (kg, g, mg, μg, ng), amount (mol, mmol, μmol, nmol), concentration (M,
///   mM, μM, nM) and temperature (°C, °F, K; "degrees C" too, as the recognizer often writes it). "degrees" alone is
///   an angle and stays.
/// - "per" and a unit after a converted unit become a slash and its symbol: "milligrams per milliliter" → "mg/ml".
///   After "per", seconds, minutes and hours count as well ("m/s", "ml/min", "km/h"); on their own they stay words.
/// - Everything else is kept as written: the number, the space before the unit, and what follows it.
public enum SpokenUnitFormatter {
    /// `text` with each unit said right after a number written as its symbol.
    public static func format(_ text: String, numberWords: Bool) -> String {
        guard let expression, let denominatorExpression else { return text }
        let source = text as NSString
        var result = ""
        var copied = 0
        for match in expression.matches(in: text, range: NSRange(location: 0, length: source.length)) {
            let quantity: String
            if match.range(at: 1).location != NSNotFound {
                quantity = source.substring(with: match.range(at: 1))
            } else {
                guard numberWords,
                      let digit = smallNumbers[source.substring(with: match.range(at: 2)).lowercased()],
                      !digitsOnly.contains(source.substring(with: match.range(at: 4)).lowercased()),
                      !continuesNumber(source, before: match.range.location) else { continue }
                quantity = digit
            }
            result += source.substring(with: NSRange(location: copied, length: match.range.location - copied))
            result += quantity + source.substring(with: match.range(at: 3))
            result += symbol(source.substring(with: match.range(at: 4)))
            if match.range(at: 5).length > 0 {
                let chain = source.substring(with: match.range(at: 5))
                for denominator in denominatorExpression.matches(in: chain, range: NSRange(location: 0,
                                                                                         length: chain.utf16.count)) {
                    result += "/" + symbol((chain as NSString).substring(with: denominator.range(at: 1)))
                }
            }
            copied = NSMaxRange(match.range)
        }
        result += source.substring(from: copied)
        return result
    }

    // MARK: Units

    /// Each unit's spoken forms, lowercased, and its symbol. "μ" is U+03BC, the Greek letter, as Unicode advises.
    private static let units: [(forms: [String], symbol: String)] = [
        (["kilometer", "kilometers", "kilometre", "kilometres"], "km"),
        (["meter", "meters", "metre", "metres"], "m"),
        (["centimeter", "centimeters", "centimetre", "centimetres"], "cm"),
        (["millimeter", "millimeters", "millimetre", "millimetres"], "mm"),
        (["micrometer", "micrometers", "micrometre", "micrometres", "micron", "microns"], "\u{3BC}m"),
        (["nanometer", "nanometers", "nanometre", "nanometres"], "nm"),
        (["angstrom", "angstroms", "\u{E5}ngstr\u{F6}m", "\u{E5}ngstr\u{F6}ms"], "\u{C5}"),
        (["liter", "liters", "litre", "litres"], "l"),
        (["milliliter", "milliliters", "millilitre", "millilitres"], "ml"),
        (["microliter", "microliters", "microlitre", "microlitres"], "\u{3BC}l"),
        (["nanoliter", "nanoliters", "nanolitre", "nanolitres"], "nl"),
        (["kilogram", "kilograms"], "kg"),
        (["gram", "grams"], "g"),
        (["milligram", "milligrams"], "mg"),
        (["microgram", "micrograms"], "\u{3BC}g"),
        (["nanogram", "nanograms"], "ng"),
        (["mole", "moles"], "mol"),
        (["millimole", "millimoles"], "mmol"),
        (["micromole", "micromoles"], "\u{3BC}mol"),
        (["nanomole", "nanomoles"], "nmol"),
        (["molar"], "M"),
        (["millimolar"], "mM"),
        (["micromolar"], "\u{3BC}M"),
        (["nanomolar"], "nM"),
        (["degree celsius", "degrees celsius", "degree centigrade", "degrees centigrade", "degree c", "degrees c"],
         "\u{B0}C"),
        (["degree fahrenheit", "degrees fahrenheit", "degree f", "degrees f"], "\u{B0}F"),
        (["kelvin", "kelvins"], "K"),
    ]

    /// Units that count only after "per".
    private static let timeUnits: [(forms: [String], symbol: String)] = [
        (["second", "seconds"], "s"),
        (["minute", "minutes"], "min"),
        (["hour", "hours"], "h"),
    ]

    private static let symbols: [String: String] = {
        var symbols: [String: String] = [:]
        for (forms, symbol) in units + timeUnits {
            for form in forms { symbols[form] = symbol }
        }
        return symbols
    }()

    /// A unit's symbol from its spoken form as matched: any case, and any spaces or tabs between two words.
    private static func symbol(_ spoken: String) -> String {
        let words = spoken.lowercased().split(whereSeparator: { $0 == " " || $0 == "\t" })
        return symbols[words.joined(separator: " ")] ?? spoken
    }

    // MARK: Numbers

    private static let smallNumbers: [String: String] = [
        "zero": "0", "one": "1", "two": "2", "three": "3", "four": "4", "five": "5", "six": "6", "seven": "7",
        "eight": "8", "nine": "9",
    ]

    /// Units that are everyday words as well, so a number word before them is not enough.
    private static let digitsOnly: Set<String> = ["mole", "moles", "molar"]

    /// A small number word after one of these ends a longer number the number rule left as words.
    private static let numberWords: Set<String> = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
        "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty",
        "fifty", "sixty", "seventy", "eighty", "ninety", "hundred", "thousand", "million", "billion", "trillion",
    ]

    /// Words that join a number only after a number word ("a hundred and five", "three point five", "two oh five"),
    /// and are ordinary words elsewhere ("salt and five grams"). "and" joins only after a scale word: "two and five"
    /// is a range.
    private static let joiners: [String: Set<String>] = [
        "and": ["hundred", "thousand", "million", "billion", "trillion"],
        "point": numberWords, "oh": numberWords,
    ]

    /// Whether the small number word at `location` ends a longer number: the word before it is a number word, or
    /// joins it to one.
    private static func continuesNumber(_ source: NSString, before location: Int) -> Bool {
        guard let (previous, start) = word(in: source, before: location) else { return false }
        if numberWords.contains(previous) { return true }
        guard let after = joiners[previous], let (joined, _) = word(in: source, before: start) else { return false }
        return after.contains(joined)
    }

    /// The word, lowercased, that ends at `location` past spaces and tabs only, and where it starts. Every word this
    /// looks for is ASCII letters, so the word is the run of them; anything else ends it, so a line break or an
    /// opening bracket before it is not part of it. Nil when punctuation comes first ("twenty, five"), or the
    /// letters end a longer word ("2hundred", "café").
    private static func word(in source: NSString, before location: Int) -> (String, Int)? {
        var end = location
        while end > 0, isBlank(source.character(at: end - 1)) { end -= 1 }
        var start = end
        while start > 0, isLetter(source.character(at: start - 1)) { start -= 1 }
        guard start < end else { return nil }
        if start > 0, let before = Unicode.Scalar(source.character(at: start - 1)), joinsWord(before) { return nil }
        return (source.substring(with: NSRange(location: start, length: end - start)).lowercased(), start)
    }

    private static func isBlank(_ unit: unichar) -> Bool { unit == 0x20 || unit == 0x09 }

    private static func isLetter(_ unit: unichar) -> Bool {
        (0x41...0x5A).contains(unit) || (0x61...0x7A).contains(unit)
    }

    /// A letter, digit, underscore, apostrophe or hyphen: what the expressions treat as part of a word.
    private static func joinsWord(_ scalar: Unicode.Scalar) -> Bool {
        scalar.properties.isAlphabetic || scalar.properties.numericType != nil
            || "_'\u{2019}-".unicodeScalars.contains(scalar)
    }

    // MARK: Expressions

    /// Spoken forms as alternatives, longest first so a form never stops inside a longer one; a space between two
    /// words matches any run of spaces and tabs.
    private static func alternatives(_ table: [(forms: [String], symbol: String)]) -> String {
        table.flatMap(\.forms).sorted { $0.count > $1.count }
            .map { NSRegularExpression.escapedPattern(for: $0).replacingOccurrences(of: " ", with: "[ \\t]+") }
            .joined(separator: "|")
    }

    /// Where a word ends: no letter, digit, underscore, apostrophe or hyphen follows.
    private static let wordEnd = "(?![\\p{L}\\p{N}_'\u{2019}-])"

    /// 1: digits; 2: a small number word; 3: the space; 4: the unit; 5: the "per" chain.
    private static let expression: NSRegularExpression? = {
        let unit = alternatives(units), denominator = alternatives(units + timeUnits)
        let digits = "(?<![\\p{L}\\p{N}\\p{Sc}_.,:])((?:[0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)(?:\\.[0-9]+)?|\\.[0-9]+)"
        let word = "(?<![\\p{L}\\p{N}_'\u{2019}-])(" + smallNumbers.keys.sorted().joined(separator: "|") + ")"
        let pattern = "(?:" + digits + "|" + word + ")([ \\t]+)(" + unit + ")" + wordEnd
            + "((?:[ \\t]+per[ \\t]+(?:" + denominator + ")" + wordEnd + ")*)"
        return try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive])
    }()

    /// One "per" and its unit, within a chain the expression matched.
    private static let denominatorExpression: NSRegularExpression? = {
        let pattern = "[ \\t]+per[ \\t]+(" + alternatives(units + timeUnits) + ")" + wordEnd
        return try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive])
    }()
}
