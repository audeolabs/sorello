#!/usr/bin/env python3
"""Release notes from pull requests (ARCHITECTURE.md, section 10, "Release notes").

Every pull request says, in a section of its description headed "Release note", what a user of each app will
notice, or `None` when nobody will:

    ## Release note
    Mac · Fixed: Starting a dictation right after an abandoned shortcut no longer credits the wrong app.
    Mac, iOS · Improved: Dictionary casing is restored up to 10× faster.

    check --pr N
        Holds pull request N to that. The section must be there and well formed, and every app it names must be
        one that the pull request's files reach. A pull request that only reverts others needs no section.
    notes --from A --to B --platform Mac
        Writes, as Markdown, the notes for one app of the pull requests merged into main after commit A, up to and
        including commit B, with reverts applied. It reads the history from the Git checkout it runs in.
    --self-test
        Runs the regression cases.

It reads pull requests from GitHub with the gh command, in the repository that GH_REPO names. Runs on Python 3.9 or
later, on macOS and Linux.
"""
import argparse
import json
import os
import re
import subprocess
import sys

PLATFORMS = ("Mac", "iOS", "Windows", "Linux")
CATEGORIES = ("New", "Labs", "Improved", "Fixed")
MAC_AND_IOS = frozenset({"Mac", "iOS"})

# Which apps a changed file reaches. The first matching entry wins; a file that matches none reaches no app (tests,
# docs, CI, the scripts that do not build an app). A path ending in "/" matches everything under it. The iPhone app
# builds from iOS/ and from the shared files that iOS/Makefile names (ARCHITECTURE.md, section 13).
PATH_PLATFORMS = (
    ("iOS/", frozenset({"iOS"})),
    ("Windows/", frozenset({"Windows"})),
    ("Linux/", frozenset({"Linux"})),
    ("Sources/DictationCore/", MAC_AND_IOS),
    ("Sources/TextRules/", MAC_AND_IOS),
    ("Sources/DictionaryKit/", MAC_AND_IOS),
    ("Sources/SpeechEngine/", MAC_AND_IOS),
    ("Package.swift", MAC_AND_IOS),
    ("Package.resolved", MAC_AND_IOS),
    ("Models/model.lock.json", MAC_AND_IOS),
    ("Resources/ModelNotices/", MAC_AND_IOS),
    ("Resources/Fonts/", MAC_AND_IOS),
    ("Sources/", frozenset({"Mac"})),
    ("Config/", frozenset({"Mac"})),
    ("Resources/", frozenset({"Mac"})),
    ("Models/", frozenset({"Mac"})),
    ("scripts/build-app.sh", frozenset({"Mac"})),
)

FORMAT_HELP = """\
Add a section like this to the pull request's description:

    ## Release note
    Mac · Fixed: One sentence a user of the Mac app would understand.

Each line names the apps it is for (Mac, iOS, Windows, Linux, separated by commas), then "·" or "|", then New, Labs,
Improved or Fixed, a colon and the note. Write one line per app or change that needs its own words. Write `None`
alone when no user will notice the change. A pull request that only reverts others needs no section."""

HEADING = re.compile(r"^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$")
FENCE = re.compile(r"^ {0,3}(```|~~~)")
NOTE_HEADING = re.compile(r"release\s+notes?", re.IGNORECASE)
COMMENT = re.compile(r"<!--.*?-->", re.DOTALL)
BULLET = re.compile(r"^[-*+]\s+")
NONE = re.compile(r"none\.?", re.IGNORECASE)
NOTE_LINE = re.compile(r"^(?P<platforms>[^·|:]+?)\s*[·|]\s*(?P<category>[^:]+?)\s*:\s*(?P<text>\S.*)$")
BODY_REVERT = re.compile(r"^Reverts\s+([\w.-]+/[\w.-]+)#(\d+)\s*$", re.MULTILINE)
COMMIT_REVERT = re.compile(r"This reverts commit ([0-9a-f]{7,40})")
MERGE_SUBJECT = re.compile(r"^Merge pull request #(\d+) from ")


class Note:
    """What a pull request's description says in its Release note section."""

    def __init__(self, found, none, entries, errors):
        self.found = found  # whether the section is there
        self.none = none  # whether it says `None`
        self.entries = entries  # (platforms, category, text) for each line
        self.errors = errors  # what is wrong with it, empty when it is well formed

    @property
    def valid(self):
        return self.found and not self.errors


def note_section(body):
    """The lines under the first "Release note" heading, up to the next heading; None when there is no such
    heading. Headings inside fenced code are not headings, so an example of the format is not the section."""
    lines = COMMENT.sub("", (body or "").replace("\r\n", "\n")).split("\n")
    section = None
    fenced = False
    for line in lines:
        if FENCE.match(line):
            fenced = not fenced
            if section is not None:
                section.append(line)
            continue
        heading = None if fenced else HEADING.match(line)
        if heading:
            if section is not None:
                return section
            if NOTE_HEADING.fullmatch(heading.group(2)):
                section = []
            continue
        if section is not None:
            section.append(line)
    return section


def parse_note(body):
    """The Release note in a pull request's description."""
    section = note_section(body)
    if section is None:
        return Note(False, False, [], ["The description has no Release note section."])
    entries = []
    errors = []
    none = False
    for raw in section:
        line = BULLET.sub("", raw.strip())
        if not line:
            continue
        if NONE.fullmatch(line):
            none = True
            continue
        match = NOTE_LINE.match(line)
        if not match:
            errors.append("This Release note line is not of the form \"<apps> · <kind>: <note>\": %s" % line)
            continue
        platforms = []
        for name in match.group("platforms").split(","):
            platform = canonical(name.strip(), PLATFORMS)
            if platform is None:
                errors.append("\"%s\" is not one of the apps %s: %s" % (name.strip(), ", ".join(PLATFORMS), line))
            elif platform not in platforms:
                platforms.append(platform)
        category = canonical(match.group("category"), CATEGORIES)
        if category is None:
            errors.append("\"%s\" is not one of the kinds %s: %s"
                          % (match.group("category"), ", ".join(CATEGORIES), line))
        if platforms and category is not None:
            entries.append((tuple(platforms), category, match.group("text").strip()))
    if none and (entries or errors):
        errors.append("`None` must be alone in the Release note section.")
    if not none and not entries and not errors:
        errors.append("The Release note section is empty.")
    return Note(True, none, entries, errors)


def canonical(name, names):
    for known in names:
        if known.lower() == name.strip().lower():
            return known
    return None


def reached_platforms(paths):
    """The apps that a change to these files reaches."""
    reached = set()
    for path in paths:
        for prefix, platforms in PATH_PLATFORMS:
            if path == prefix or (prefix.endswith("/") and path.startswith(prefix)):
                reached |= platforms
                break
    return reached


def judge(note, paths, reverts):
    """The errors and warnings for a pull request with this note, changing these files, reverting these pull
    requests (empty when it reverts none)."""
    if reverts:
        return [], []
    if not note.valid:
        return list(note.errors), []
    reached = reached_platforms(paths)
    stated = set()
    for platforms, _, _ in note.entries:
        stated.update(platforms)
    errors = []
    warnings = []
    for platform in ordered(stated - reached):
        errors.append("The Release note names %s, but none of the files this pull request changes reaches the %s "
                      "app. Name only the apps the change reaches." % (platform, platform))
    if note.none:
        if reached:
            warnings.append("The Release note says `None`, though this pull request changes files of the %s app. "
                            "That is right only if no user will notice." % " and ".join(ordered(reached)))
    else:
        for platform in ordered(reached - stated):
            warnings.append("This pull request changes files of the %s app, but its Release note has no %s line. "
                            "That is right only if no %s user will notice." % (platform, platform, platform))
    return errors, warnings


def ordered(platforms):
    return [platform for platform in PLATFORMS if platform in platforms]


def body_revert_target(body, repository):
    """The pull request that GitHub's Revert button made this description for, if any."""
    for match in BODY_REVERT.finditer(body or ""):
        if match.group(1).lower() == repository.lower():
            return int(match.group(2))
    return None


def reverted_commits(messages):
    """The commits that these commits revert, when every one of them is a revert; otherwise None."""
    if not messages:
        return None
    reverted = []
    for message in messages:
        found = COMMIT_REVERT.findall(message)
        if not found:
            return None
        reverted.extend(found)
    return reverted


class GitHub:
    """Pull requests read with the gh command. Answers are kept, as each is read more than once."""

    def __init__(self, repository):
        self.repository = repository
        self.cache = {}

    def get(self, path):
        if path not in self.cache:
            # gh writes hints to standard error even when it succeeds, so that is shown only when it fails.
            done = subprocess.run(["gh", "api", "repos/%s/%s" % (self.repository, path)],
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            if done.returncode != 0:
                sys.stderr.write(done.stderr.decode("utf-8", "replace"))
                raise RuntimeError("gh api repos/%s/%s failed" % (self.repository, path))
            self.cache[path] = json.loads(done.stdout)
        return self.cache[path]

    def pages(self, path):
        items = []
        page = 1
        while True:
            batch = self.get("%s?per_page=100&page=%d" % (path, page))
            items.extend(batch)
            if len(batch) < 100:
                return items
            page += 1

    def body(self, number):
        return self.get("pulls/%d" % number).get("body") or ""

    def files(self, number):
        paths = []
        for item in self.pages("pulls/%d/files" % number):
            paths.append(item["filename"])
            if item.get("previous_filename"):
                paths.append(item["previous_filename"])
        return paths

    def commit_messages(self, number):
        return [item["commit"]["message"] for item in self.pages("pulls/%d/commits" % number)]

    def pull_request_of(self, sha):
        """The merged pull request a commit of main came from: the one its merge commit names, or the one GitHub
        lists for it."""
        message = self.get("commits/%s" % sha)["commit"]["message"]
        match = MERGE_SUBJECT.match(message)
        if match:
            return int(match.group(1))
        for pull in self.get("commits/%s/pulls" % sha):
            if pull.get("merged_at"):
                return pull["number"]
        return None


def revert_targets(github, number):
    """The pull requests that pull request `number` reverts: the one its description names when GitHub's Revert
    button made it, or those its commits revert when every commit is a revert. Empty when it is not a revert."""
    target = body_revert_target(github.body(number), github.repository)
    if target is not None and target != number:
        return (target,)
    reverted = reverted_commits(github.commit_messages(number))
    if not reverted:
        return ()
    targets = []
    for sha in reverted:
        target = github.pull_request_of(sha)
        if target is None or target == number:
            return ()
        if target not in targets:
            targets.append(target)
    return tuple(targets)


def roots(number, targets_of, depth=0):
    """(original pull request, number of reverts between) for each pull request that `number` reverts, or that it
    is when it reverts nothing. Reverting a revert puts the original back."""
    targets = targets_of(number)
    if not targets:
        return [(number, depth)]
    if depth > 20:
        raise ValueError("pull request #%d is at the end of a chain of more than 20 reverts" % number)
    found = []
    for target in targets:
        found.extend(roots(target, targets_of, depth + 1))
    return found


def apply_reverts(merged, targets_of):
    """For each original pull request that the merges in `merged` (pull request numbers, oldest first) touch:
    whether its change was in main before them, whether it is after them, and the last of them to touch it.
    An original merged among them was not in before; one that is first reverted among them was."""
    state = {}
    for number in merged:
        for root, depth in roots(number, targets_of):
            after = depth % 2 == 0
            if root not in state:
                before = False if root == number else not after
                state[root] = [before, after, number]
            else:
                state[root][1] = after
                state[root][2] = number
    return [(root, before, after, last) for root, (before, after, last) in state.items()]


def collect(changes, note_of, platform):
    """The notes for one app: {heading: [line]} and the references of pull requests without a valid note."""
    groups = {}
    missing = []
    for root, before, after, last in changes:
        if before == after:
            continue
        if after:
            heading = None
            reference = "#%d" % root if last == root else "#%d, relanded in #%d" % (root, last)
        else:
            heading = "Reverted"
            reference = "#%d, reverted in #%d" % (root, last)
        note = note_of(root)
        if not note.valid:
            missing.append(reference)
            continue
        for platforms, category, text in note.entries:
            if platform in platforms:
                if text.endswith(".") and not text.endswith(".."):
                    text = text[:-1]
                groups.setdefault(heading or category, []).append("%s (%s)" % (text, reference))
    return groups, missing


def render(groups, missing, platform):
    parts = []
    for heading in CATEGORIES + ("Reverted",):
        if groups.get(heading):
            parts.append("### %s\n\n%s" % (heading, "\n".join("- " + line for line in groups[heading])))
    if missing:
        parts.append("Merged without a release note: %s." % ", ".join(missing))
    if not parts:
        parts.append("Nothing a user of the %s app will notice." % platform)
    return "\n\n".join(parts) + "\n"


def merged_between(start, end):
    """The pull requests merged into main after commit `start`, up to and including `end`, oldest first."""
    out = subprocess.run(["git", "log", "--first-parent", "--reverse", "--format=%s", "%s..%s" % (start, end)],
                         check=True, stdout=subprocess.PIPE, universal_newlines=True).stdout
    numbers = []
    for subject in out.splitlines():
        match = MERGE_SUBJECT.match(subject)
        if match:
            numbers.append(int(match.group(1)))
    return numbers


def command_check(github, number):
    note = parse_note(github.body(number))
    reverts = revert_targets(github, number)
    errors, warnings = judge(note, github.files(number), reverts)
    for warning in warnings:
        print("::warning::%s" % warning)
    for error in errors:
        print("::error::%s" % error)
    if errors:
        print(FORMAT_HELP)
        return 1
    if reverts:
        print("Pull request #%d reverts %s, so it needs no Release note."
              % (number, ", ".join("#%d" % target for target in reverts)))
    else:
        print("The Release note is well formed.")
    return 0


def command_notes(github, start, end, platform):
    if not start:
        sys.stdout.write("The changes could not be listed: the commit they start from is not known.\n")
        return 0
    notes = {}

    def note_of(number):
        if number not in notes:
            notes[number] = parse_note(github.body(number))
        return notes[number]

    changes = apply_reverts(merged_between(start, end), lambda number: revert_targets(github, number))
    groups, missing = collect(changes, note_of, platform)
    sys.stdout.write(render(groups, missing, platform))
    return 0


class FakeGitHub(GitHub):
    """Pull requests for the self-test: {number: (body, [commit message])} and {sha: pull request}."""

    def __init__(self, pulls, commits):
        GitHub.__init__(self, "audeolabs/sorello")
        self.pulls = pulls
        self.commits = commits

    def body(self, number):
        return self.pulls[number][0]

    def commit_messages(self, number):
        return self.pulls[number][1]

    def pull_request_of(self, sha):
        return self.commits.get(sha)


def self_test():
    failures = []

    def expect(name, got, wanted):
        if got != wanted:
            failures.append("%s: got %r, wanted %r" % (name, got, wanted))

    # The section and its lines.
    note = parse_note("## Problem\nIt broke.\n\n## Release note\n"
                      "Mac · Fixed: The pill no longer sticks.\n- Mac, ios | improved: Casing is faster.\n\n## Proof\nx")
    expect("two lines", (note.valid, note.entries),
           (True, [(("Mac",), "Fixed", "The pill no longer sticks."), (("Mac", "iOS"), "Improved", "Casing is faster.")]))
    expect("none", (parse_note("### Release notes\nNone.\n").valid, parse_note("### Release notes\nNone.\n").none),
           (True, True))
    expect("missing", parse_note("## Change\nSomething.").found, False)
    expect("empty", parse_note("## Release note\n\n## Proof").errors, ["The Release note section is empty."])
    expect("unknown app", parse_note("## Release note\nAndroid · Fixed: x").errors,
           ["\"Android\" is not one of the apps Mac, iOS, Windows, Linux: Android · Fixed: x"])
    expect("unknown kind", len(parse_note("## Release note\nMac · Changed: x").errors), 1)
    expect("no kind", len(parse_note("## Release note\nMac: x").errors), 1)
    expect("none with a note", parse_note("## Release note\nNone\nMac · Fixed: x").errors,
           ["`None` must be alone in the Release note section."])
    expect("example in a fence is not the section",
           parse_note("Write:\n```\n## Release note\nMac · Fixed: x\n```\n").found, False)
    expect("code in the section is not a note", parse_note("## Release note\n```\nMac · Fixed: x\n```\n").valid, False)
    expect("comments are not notes", parse_note("## Release note\n<!-- Mac · Fixed: x -->\nNone").valid, True)
    expect("windows line endings", parse_note("## Release note\r\nNone\r\n").none, True)

    # The apps a change reaches.
    expect("ios", reached_platforms(["iOS/Keyboard/Key.swift"]), {"iOS"})
    expect("shared", reached_platforms(["Sources/TextRules/Units.swift"]), {"Mac", "iOS"})
    expect("mac", reached_platforms(["Sources/SorelloApp/App.swift", "Config/identity.conf"]), {"Mac"})
    expect("build script", reached_platforms(["scripts/build-app.sh"]), {"Mac"})
    expect("nothing", reached_platforms([".github/workflows/nightly.yml", "ARCHITECTURE.md", "Tests/X.swift",
                                         "scripts/check-rules.py", "iOSnot/x"]), set())
    expect("future apps", reached_platforms(["Windows/App.cs", "Linux/main.c"]), {"Windows", "Linux"})

    # What the check says.
    mac_fix = parse_note("## Release note\nMac · Fixed: x")
    expect("named app reached", judge(mac_fix, ["Sources/SorelloApp/A.swift"], ()), ([], []))
    expect("named app not reached", len(judge(mac_fix, ["iOS/A.swift"], ())[0]), 1)
    expect("narrower than reached is a warning", (len(judge(mac_fix, ["Sources/TextRules/A.swift"], ())[0]),
                                                 len(judge(mac_fix, ["Sources/TextRules/A.swift"], ())[1])), (0, 1))
    none = parse_note("## Release note\nNone")
    expect("none for docs", judge(none, ["README.md"], ()), ([], []))
    expect("none for app code warns", (len(judge(none, ["iOS/A.swift"], ())[0]),
                                       len(judge(none, ["iOS/A.swift"], ())[1])), (0, 1))
    expect("missing fails", len(judge(parse_note(""), ["README.md"], ())[0]), 1)
    expect("a revert needs no note", judge(parse_note(""), ["iOS/A.swift"], (12,)), ([], []))

    # What counts as a revert.
    expect("revert button", body_revert_target("Reverts audeolabs/sorello#90\n", "audeolabs/sorello"), 90)
    expect("other repository", body_revert_target("Reverts someone/else#90", "audeolabs/sorello"), None)
    expect("all reverts", reverted_commits(["Revert \"x\"\n\nThis reverts commit abc1234.",
                                            "Revert \"y\"\n\nThis reverts commit def5678, reversing\nchanges"]),
           ["abc1234", "def5678"])
    expect("partial revert", reverted_commits(["This reverts commit abc1234.", "Add a thing"]), None)
    expect("no commits", reverted_commits([]), None)
    github = FakeGitHub({
        1: ("## Release note\nMac · New: One", []),
        2: ("Reverts audeolabs/sorello#1", ["Revert \"Merge pull request #1\"\n\nThis reverts commit aaaaaaa."]),
        3: ("", ["Revert \"Revert ...\"\n\nThis reverts commit bbbbbbb."]),
        4: ("## Release note\nMac · Fixed: Four.", ["Fix it"]),
        5: ("", ["Revert\n\nThis reverts commit ccccccc.", "Revert\n\nThis reverts commit ddddddd."]),
        6: ("", ["This reverts commit eeeeeee."]),
    }, {"aaaaaaa": 1, "bbbbbbb": 2, "ccccccc": 4, "ddddddd": 1})
    expect("targets by button", revert_targets(github, 2), (1,))
    expect("targets by commits", revert_targets(github, 3), (2,))
    expect("not a revert", revert_targets(github, 4), ())
    expect("reverts two", revert_targets(github, 5), (4, 1))
    expect("revert of an unknown commit", revert_targets(github, 6), ())

    # Reverts across a range of merges.
    targets = {2: (1,), 3: (2,), 5: (4, 1), 7: (6,)}.get

    def changes(merged):
        return sorted(apply_reverts(merged, lambda number: targets(number, ())))

    expect("merged and reverted in range", changes([1, 2]), [(1, False, False, 2)])
    expect("reverted in range", changes([2]), [(1, True, False, 2)])
    expect("relanded in range", changes([3]), [(1, False, True, 3)])
    expect("reverted and relanded in range", changes([2, 3]), [(1, True, True, 3)])
    expect("one revert of two", changes([4, 5]), [(1, True, False, 5), (4, False, False, 5)])

    # The notes for one app.
    notes = {1: parse_note("## Release note\nMac · New: One."), 4: parse_note("## Release note\niOS · Fixed: Four"),
             6: parse_note("## Release note\nMac, iOS · Improved: Six."), 8: parse_note("## Release note\nNone"),
             9: parse_note("## Change\nNo note.")}

    def notes_for(merged, platform):
        groups, missing = collect(apply_reverts(merged, lambda number: targets(number, ())), notes.get, platform)
        return render(groups, missing, platform)

    expect("mac notes", notes_for([1, 4, 6, 8, 9], "Mac"),
           "### New\n\n- One (#1)\n\n### Improved\n\n- Six (#6)\n\nMerged without a release note: #9.\n")
    expect("ios notes", notes_for([4, 6], "iOS"), "### Improved\n\n- Six (#6)\n\n### Fixed\n\n- Four (#4)\n")
    expect("reverted notes", notes_for([7], "Mac"), "### Reverted\n\n- Six (#6, reverted in #7)\n")
    expect("relanded notes", notes_for([3], "Mac"), "### New\n\n- One (#1, relanded in #3)\n")
    expect("cancelled out", notes_for([1, 2], "Mac"), "Nothing a user of the Mac app will notice.\n")
    expect("nothing", notes_for([8], "Mac"), "Nothing a user of the Mac app will notice.\n")

    for failure in failures:
        print("release-notes self-test: %s" % failure, file=sys.stderr)
    return len(failures)


def main():
    if "--self-test" in sys.argv[1:]:
        return 1 if self_test() else 0
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("check", help="check a pull request's Release note")
    check.add_argument("--pr", type=int, required=True)
    notes = commands.add_parser("notes", help="write the notes for a range of main")
    notes.add_argument("--from", dest="start", default="", help="the commit the notes start after")
    notes.add_argument("--to", dest="end", required=True, help="the last commit the notes cover")
    notes.add_argument("--platform", required=True, choices=PLATFORMS)
    arguments = parser.parse_args()
    repository = os.environ.get("GH_REPO")
    if not repository:
        parser.error("GH_REPO must name the repository, such as audeolabs/sorello")
    github = GitHub(repository)
    if arguments.command == "check":
        return command_check(github, arguments.pr)
    return command_notes(github, arguments.start, arguments.end, arguments.platform)


if __name__ == "__main__":
    sys.exit(main())
