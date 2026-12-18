import Foundation
import TextRules

/// A meeting's text: each line's, the times, and what Copy and Save… write (ARCHITECTURE.md, section 15).
public enum MeetingText {
    /// A line's text from what was heard: spoken numbers, units, email addresses and phone numbers as `rules` say, and
    /// nothing else of them. Macros, "press enter", spoken delimiters and the prompt tag never apply: nothing said in a
    /// meeting is a command.
    public static func line(_ heard: String, rules: TextRuleOptions) -> String {
        let only = TextRuleOptions(pressEnterCommand: false, spokenNumbers: rules.spokenNumbers,
                                   spokenDelimiters: false, spokenUnits: rules.spokenUnits,
                                   spokenContacts: rules.spokenContacts, promptTag: "")
        return DictationRules.process(heard, options: only, promptStyle: false).text
    }

    /// "0:07", "12:40", "1:02:05": whole seconds, rounded down; hours only from an hour.
    public static func clock(_ seconds: TimeInterval) -> String {
        let whole = max(Int(seconds.rounded(.down)), 0)
        let h = whole / 3600, m = whole / 60 % 60, s = whole % 60
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%d:%02d", m, s)
    }

    /// What Copy and Save… write: `heading`, a blank line, then "[0:07] Name: text" for each line that has text, in
    /// the order given, each ending in a newline. `name` gives each speaker's word.
    public static func transcript(_ lines: [MeetingLine], heading: String,
                                  name: (MeetingSpeaker) -> String) -> String {
        lines.reduce("\(heading)\n\n") { text, line in
            guard let said = line.text else { return text }
            return text + "[\(clock(line.start))] \(name(line.speaker)): \(said)\n"
        }
    }
}
