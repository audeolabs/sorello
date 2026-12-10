import Foundation

/// Missed and accidental spaces on the shipped word model (ARCHITECTURE.md, "Word autocorrect", Evaluation of spaces):
/// 60 invented messages, each boundary typed without its space, with the space bar tapped low as a bottom-row letter, each
/// word with a bottom-row letter above the space bar typed with the space bar tapped high for that letter, and each word of
/// four letters or more typed with a space at the space bar's centre inside it; against the same messages typed as meant,
/// typos, names, brands and chat spellings that must not be split, and pairs of words typed with the space tapped high or
/// at the centre that must not be merged or have their space moved. Every case runs the whole commit
/// (`WordAutocorrect.review`) with taps at the key centres. The test runs only when `SORELLO_AUTOCORRECT_BUNDLE` names a
/// swipe bundle directory and guards the counts measured on bundle b34. Every message and word list is invented.
enum SpaceEvaluation {
    static var tests: [TestCase] {
        [("missedAndAccidentalSpacesCommitAsExpected", testMissedAndAccidentalSpacesCommitAsExpected)]
    }

    static let messages: [String] = [
        "see how it goes and let me know",
        "i think we should leave at noon",
        "can you pick up some milk on the way home",
        "the meeting got moved to friday afternoon",
        "did you see the game last night",
        "we are almost there just parking now",
        "thanks for the help with the move",
        "i will call you when i get out of work",
        "do you want to grab dinner this week",
        "the kids loved the park today",
        "my phone is about to die",
        "let me check with her and get back to you",
        "it was a really nice day at the beach",
        "can we talk about the plan for tomorrow",
        "i left my keys in the car again",
        "she said the movie was pretty good",
        "we need to book the hotel soon",
        "how was your trip to the mountains",
        "i am running a few minutes late",
        "the dog needs a walk before bed",
        "send me the address when you can",
        "what time does the show start",
        "i forgot to buy bread at the store",
        "he is coming over for lunch on sunday",
        "the train was delayed by an hour",
        "we should try that new place downtown",
        "my brother is visiting next month",
        "do not forget to water the plants",
        "i found a great deal on a new couch",
        "the weather looks good for the weekend",
        "could you send the report by monday",
        "it is way too cold outside today",
        "i just finished the book you gave me",
        "they are moving into a bigger house",
        "we had so much fun at the party",
        "please remind me to call the doctor",
        "the coffee shop on the corner is closed",
        "my mom made a delicate lemon cake",
        "i have a doctor appointment at nine",
        "are you free to talk after dinner",
        "the bus is running about ten minutes behind",
        "she brought a bottle of wine to the dinner",
        "let me know if you need anything else",
        "this is the best pizza in town",
        "we watched the whole season in one weekend",
        "can you believe how expensive gas is now",
        "i need to clean the kitchen before they come",
        "he forgot his jacket at the restaurant",
        "the concert was amazing last night",
        "our neighbor has a very loud dog",
        "i will bring the snacks for the game",
        "it took forever to find a parking spot",
        "the baby finally fell asleep",
        "we can meet at the library at four",
        "do you remember the name of that band",
        "my back hurts from moving boxes all day",
        "they announced the winner this morning",
        "i combined the two lists into one",
        "the number on the receipt was wrong",
        "can you believe the view from the balcony",
    ]

    /// Names outside the lexicon: kept whole.
    static let names: [String] = [
        "kanye", "jaxon", "kaitlyn", "deshawn", "tamsin", "marisol", "anakin", "brianna", "oaxaca", "lowkey",
        "highkey", "yasss", "bruhh", "venmo", "airbnb", "zelda", "khaleesi", "beyonce", "rihanna", "timbuktu",
        "nashira", "jolene", "keanu", "shaquille", "giannis", "lebron", "kendrick", "selena", "ariana", "dua",
        "zendaya", "saoirse", "aoife", "siobhan", "niamh", "oisin", "thandiwe", "chidi", "ngozi", "oluwaseun",
        "xiaoming", "haruto", "yuki", "sakura", "takeshi", "jiyeon", "minseo", "anaya", "ishaan", "priyanka",
        "rohan", "arjun", "deepika", "farhan", "zainab", "yusuf", "amira", "leilani", "kalani", "moana",
        "pokemon", "minecraft", "fortnite", "roblox", "spotify", "netflix", "tiktok", "snapchat", "whatsapp", "uber",
        "lyft", "doordash", "grubhub", "instacart", "costco", "walmart", "chipotle", "starbucks", "tesla", "rivian",
    ]

    /// Names, places and brands made of words: kept whole, or split into the two words they are made of.
    static let compounds: [String] = [
        "mayfield", "hartwell", "woodrow", "kingsley", "ashbury", "sunnyvale", "lakewood", "fairview", "westfield", "brookside",
        "greenberg", "silverstein", "goldberg", "rosewood", "redwood", "pinehurst", "foxhall", "bridgewater", "longview",
        "youtube", "facebook", "instagram", "playstation", "airpods", "macbook", "nintendo", "github", "linkedin", "dropbox",
        "mailchimp", "bandcamp", "soundcloud", "pinterest", "wordpress", "photoshop", "powerpoint", "onedrive", "icloud",
        "hotmail", "gmail", "ticketmaster", "eventbrite", "hellofresh", "seamless", "postmates", "wayfair", "homedepot",
        "bestbuy", "traderjoes", "wholefoods", "sweetgreen", "pizzahut", "tacobell", "redbull", "gatorade", "cheerios",
    ]

    /// Chat spellings and stretched words, typed on purpose: never split.
    static let slang: [String] = [
        "dunno", "wassup", "whatcha", "lemme", "outta", "betcha", "imma", "tryna", "finna", "boutta", "hehe", "hahaha", "lolol",
        "sooo", "noooo", "yesss", "okayyy", "pleaseee", "thankss", "yeahhh", "ughhh", "omgg", "duhh", "hmmm", "awww", "wooo",
        "yayyy", "heyyy", "hiii", "byee", "lmaooo", "goodnightt", "loveee", "cuteee", "sameee", "frfr", "istg", "gotcha",
        "kinda", "gimme", "wanna", "shoulda", "coulda", "woulda", "musta", "dontcha", "howdy", "yall", "bestie", "selfie",
        "hangry", "adulting", "vibing", "stan", "yeet", "sus", "lowkey", "noob", "pwned", "gg", "ttyl", "omw", "brb", "wyd",
    ]

    /// The counts on bundle b34 (ARCHITECTURE.md, "Word autocorrect", Evaluation of spaces): at least `right` put in as
    /// meant and at most `wrong` changed otherwise; for the kinds that must stay, at most `wrong` split or merged.
    static let guards: [String: (right: Int, wrong: Int)] = [
        "omitted": (361, 2), "slipped": (383, 0), "merged": (123, 0), "extra": (829, 0),
        "clean": (0, 0), "typos": (0, 0), "names": (0, 0), "compounds": (0, 2), "slang": (0, 0), "pairs": (0, 0), "spaced": (0, 0),
    ]

    static let keys = KeyboardLayout.keys(for: .letters, metrics: KeyboardMetrics(width: 402, height: KeyboardMetrics.regularHeight),
                                          showsGlobe: false)

    static func centre(_ letter: Character) -> TapPoint? {
        keys.first { $0.action == .character(String(letter)) }.map { TapPoint(x: $0.frame.midX, y: $0.frame.midY) }
    }

    static var space: KeyRect { keys.first { $0.action == .space }!.frame }

    /// The bottom-row letters above the space bar, each with a tap at its key's bottom edge: a space tapped low.
    static var lowTaps: [(letter: Character, point: TapPoint)] {
        keys.compactMap { key -> (Character, TapPoint)? in
            guard case .character(let letter) = key.action, "zxcvbnm".contains(letter),
                  key.frame.midX > space.x, key.frame.midX < space.x + space.width else { return nil }
            return (Character(letter), TapPoint(x: key.frame.midX, y: key.frame.y + key.frame.height - 2))
        }
    }

    /// A tap at the space bar's centre: a space typed as meant.
    static var centreSpace: TapPoint { TapPoint(x: space.midX, y: space.midY) }

    /// A tap at the space bar's top edge below `letter`, a bottom-row letter above it: the letter tapped high.
    static func highSpace(below letter: Character) -> TapPoint? {
        guard "zxcvbnm".contains(letter), let key = keys.first(where: { $0.action == .character(String(letter)) }),
              key.frame.midX > space.x, key.frame.midX < space.x + space.width else { return nil }
        return TapPoint(x: key.frame.midX, y: space.y + 2)
    }

    /// What the commit puts in, lowercase, for `typed` (one tap per letter, at `points`) after `before` typed by the
    /// keyboard, or nil to keep it. With `previous`, that word was typed first and its space tapped at `space`, and a
    /// merge of both is marked " (merged)".
    static func commit(_ setup: AutocorrectSetup, before: String, previous: (word: String, space: TapPoint)? = nil,
                       typed: String, points: [TapPoint?]) -> String? {
        var record = WordTapRecord()
        record.startOwned(after: before.isEmpty ? nil : " ")
        var text = before
        if let previous {
            for letter in previous.word { record.edited(deleted: 0, inserted: String(letter), point: centre(letter)) }
            record.edited(deleted: 0, inserted: " ")
            record.noteSpace(at: previous.space)
            text += previous.word + " "
        }
        for (letter, point) in zip(typed, points) { record.edited(deleted: 0, inserted: String(letter), point: point) }
        let review = WordAutocorrect.review(before: text + typed, record: record, reverted: [], merges: previous != nil,
                                            setup: setup)
        guard let correction = review?.correction else { return nil }
        // A merge replaces both words and the space between them (and so does a space moved between them).
        let merged = correction.typed.contains(" ")
        return correction.replacement.lowercased() + (merged && previous != nil ? " (merged)" : "")
    }

    struct Counts: Equatable, CustomStringConvertible {
        var right = 0, wrong = 0, kept = 0
        var description: String { "right \(right), wrong \(wrong), kept \(kept)" }
    }

    /// Each kind of case: put in as meant (right), changed otherwise (wrong) or kept. For the kinds that must stay, any
    /// change holding a space (a split, or a pair merged) is wrong; other corrections are the corrector's own.
    static func measure(_ corrector: WordCorrecting, params: AutocorrectParams, report: Bool = false) -> [String: Counts] {
        let setup = AutocorrectSetup(corrector: corrector, keys: keys, params: params, secureTextEntry: false)
        var counts: [String: Counts] = [:]
        func count(_ kind: String, _ result: String?, meant: String?, _ line: String) {
            var c = counts[kind] ?? Counts()
            if let meant {
                if result == meant { c.right += 1 } else if result == nil { c.kept += 1 } else { c.wrong += 1 }
            } else if result?.contains(" ") == true {
                c.wrong += 1
            } else {
                c.kept += 1
            }
            counts[kind] = c
            if report, result != meant { print("  \(kind): \(line) -> \(result ?? "(kept)")") }
        }
        let lows = lowTaps
        var turn = 0
        for message in messages {
            let words = message.split(separator: " ").map(String.init)
            for index in words.indices {
                let before = words[..<index].map { $0 + " " }.joined()
                let word = words[index]
                count("clean", commit(setup, before: before, typed: word, points: word.map(centre)), meant: nil, before + word)
                // One letter slipped onto the key beside it on its row.
                var letters = Array(word)
                let slipped = turn % letters.count
                if letters.count >= 4, let aimed = keys.first(where: { $0.action == .character(String(letters[slipped])) }),
                   let beside = keys.filter({ $0.action.letterIndex != nil && $0.action != aimed.action
                       && abs($0.frame.midY - aimed.frame.midY) < 1 && abs($0.frame.midX - aimed.frame.midX) < aimed.frame.width * 1.5 })
                       .min(by: { $0.frame.midX < $1.frame.midX }), case .character(let typo) = beside.action {
                    letters[slipped] = Character(typo)
                    let typed = String(letters)
                    count("typos", commit(setup, before: before, typed: typed, points: typed.map(centre)), meant: nil, before + typed)
                }
                // A word of four letters or more with a space typed inside it, at the space bar's centre.
                let characters = Array(word)
                if characters.count >= 4 {
                    for position in 1 ..< characters.count {
                        let previous = String(characters[..<position]), rest = String(characters[position...])
                        // Merged into another word is wrong; a correction of the second part alone is the corrector's own.
                        let result = commit(setup, before: before, previous: (previous, centreSpace), typed: rest,
                                            points: rest.map(centre))
                        count("extra", result?.hasSuffix(" (merged)") == true ? result : nil, meant: word + " (merged)",
                              before + previous + " " + rest)
                    }
                }
                // A word with a bottom-row letter above the space bar, typed with the space bar tapped high for it.
                for position in characters.indices.dropFirst().dropLast() {
                    guard let high = highSpace(below: characters[position]) else { continue }
                    let previous = String(characters[..<position]), rest = String(characters[(position + 1)...])
                    count("merged", commit(setup, before: before, previous: (previous, high), typed: rest, points: rest.map(centre)),
                          meant: word + " (merged)", before + previous + " " + rest)
                }
                guard index + 1 < words.count else { continue }
                let next = words[index + 1]
                // The space left out, and the space tapped low as a bottom-row letter.
                let run = word + next
                count("omitted", commit(setup, before: before, typed: run, points: run.map(centre)), meant: word + " " + next,
                      before + run)
                let low = lows[turn % lows.count]
                let slip = word + String(low.letter) + next
                count("slipped", commit(setup, before: before, typed: slip, points: word.map(centre) + [low.point] + next.map(centre)),
                      meant: word + " " + next, before + slip)
                // Two words as meant, the space tapped at the space bar's centre: never merged, nor the space moved.
                let spaced = commit(setup, before: before, previous: (word, centreSpace), typed: next, points: next.map(centre))
                count("spaced", spaced?.hasSuffix(" (merged)") == true ? spaced : nil, meant: nil, before + word + " " + next)
                // Two words as meant, the space tapped high under each bottom-row letter: never merged.
                for (letter, _) in lows {
                    let result = commit(setup, before: before, previous: (word, highSpace(below: letter)!), typed: next,
                                        points: next.map(centre))
                    // Merged: one word in place of both (a correction of the second word alone is the corrector's own).
                    count("pairs", result?.hasSuffix(" (merged)") == true ? result : nil, meant: nil,
                          before + word + " " + next + " (under \(letter))")
                }
                turn += 1
            }
        }
        for (kind, list) in [("names", names), ("compounds", compounds), ("slang", slang)] {
            for (index, word) in list.enumerated() {
                let before = messages[(index * 7) % messages.count].split(separator: " ").prefix(1 + index % 4)
                    .map { $0 + " " }.joined()
                count(kind, commit(setup, before: before, typed: word, points: word.map(centre)), meant: nil, before + word)
            }
        }
        return counts
    }

    private static func testMissedAndAccidentalSpacesCommitAsExpected() {
        TestSupport.expectEqual(messages.count, 60)
        TestSupport.expect(lowTaps.count >= 4, "bottom-row letters above the space bar: \(lowTaps.map(\.letter))")
        guard let path = ProcessInfo.processInfo.environment["SORELLO_AUTOCORRECT_BUNDLE"] else { return }
        let directory = URL(fileURLWithPath: path)
        guard let data = try? Data(contentsOf: directory.appendingPathComponent("bundle.json")),
              let manifest = try? AutocorrectManifest.decode(from: data),
              let corrector = AutocorrectLoader.load(manifest: manifest, bundleURL: directory, model: manifest.defaultModel) else {
            TestSupport.expect(false, "no autocorrect model in \(path)")
            return
        }
        let counts = measure(corrector, params: manifest.defaultParams,
                             report: ProcessInfo.processInfo.environment["SORELLO_EVALUATION_REPORT"] != nil)
        print("space evaluation: " + counts.sorted { $0.key < $1.key }.map { "\($0.key) \($0.value)" }.joined(separator: "; "))
        for (kind, bound) in guards {
            let measured = counts[kind] ?? Counts()
            TestSupport.expect(measured.right >= bound.right, "\(kind): right \(measured.right) < \(bound.right)")
            TestSupport.expect(measured.wrong <= bound.wrong, "\(kind): wrong \(measured.wrong) > \(bound.wrong)")
        }
    }
}
