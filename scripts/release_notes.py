"""Check a PR or list one app's changes between two build commits. See ARCHITECTURE.md §10."""
import argparse
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from functools import cache
import json
import os
import re
import subprocess
import sys


APPS = ("Mac", "iOS", "Windows", "Linux")
KINDS = ("New", "Labs", "Improved", "Fixed")
SHARED = ("Sources/DictationCore/", "Sources/TextRules/", "Sources/DictionaryKit/",
          "Sources/SpeechEngine/", "Resources/Fonts/", "Resources/ModelNotices/")


def platforms(path):
    if path in ("ThirdPartyNotices.md", "scripts/build-app.sh"):
        return {"Mac"}
    if path.endswith(".md") or "Tests" in path.split("/"):
        return set()
    if path.startswith(SHARED) or path in ("Package.swift", "Package.resolved", "Models/model.lock.json"):
        return {"Mac", "iOS"}
    if path.startswith(("Sources/", "Config/", "Models/", "Resources/")):
        return {"Mac"}
    return {app for app in APPS if app != "Mac" and path.startswith(app + "/")}


def section(body):
    """Read one ATX section, skipping example fences and hidden comments outside code."""
    active = seen = comment = False
    fence = ""
    for raw in (body or "").replace("\r\n", "\n").replace("\r", "\n").split("\n"):
        if fence:
            candidate = raw.lstrip(" ")
            if (len(raw) - len(candidate) <= 3 and candidate.startswith(fence)
                    and not candidate.lstrip(fence[0]).strip()):
                fence = ""
            continue
        parts = []
        start = 0
        # A comment marker inside a code span is visible text. Match runs
        # of backticks of equal length, leaving unmatched ticks literal.
        ticks = Counter(len(m[0]) for m in re.finditer(r"`+", raw))
        code = 0
        for token in re.finditer(r"`+|<!--|-->", raw):
            marker = token[0]
            if marker.startswith("`"):
                size = len(marker)
                ticks[size] -= 1
                if not comment:
                    if code == size:
                        code = 0
                    elif not code and ticks[size]:
                        code = size
            elif not code and marker == ("-->" if comment else "<!--"):
                if not comment:
                    parts.append(raw[start:token.start()])
                start = token.end()
                comment = not comment
        if not comment:
            parts.append(raw[start:])
        line = "".join(parts)
        opening = re.match(r" {0,3}(`{3,}|~{3,})", line)
        if opening and (opening[1].startswith("~") or "`" not in line[opening.end():]):
            fence = opening[1]
            if active:
                raise ValueError("Use plain lines in the Release note section, without a code fence.")
            continue
        heading = re.match(r" {0,3}#{1,6}(?:\s|$)", line)
        if heading:
            title = line[heading.end():].strip()
            if title.rstrip("#").endswith((" ", "\t")):
                title = title.rstrip("#")
            active = title.strip().lower().rstrip(":").split() in (["release", "note"], ["release", "notes"])
            if active and seen:
                raise ValueError("Use only one Release note section.")
            seen = seen or active
        elif active and line.strip():
            yield re.sub(r"^[-*+]\s+", "", line.strip())
    if not seen:
        raise ValueError("Add a ## Release note section.")


@dataclass
class Review:
    entries: list = field(default_factory=list)
    errors: list = field(default_factory=list)
    warnings: list = field(default_factory=list)
    reverts: tuple = ()


def review(body, paths):
    result = Review()
    try:
        lines = list(section(body))
    except ValueError as error:
        return Review(errors=[str(error)])
    if not lines:
        return Review(errors=["The Release note section is empty."])
    reached = set()
    for path in paths:
        reached.update(platforms(path))
    stated = set()
    for index, line in enumerate(lines, 1):
        if line.strip("`").lower() in ("none", "none."):
            if len(lines) != 1:
                return Review(errors=["None must stand alone."])
            break
        fields = re.split("[·|]", line, maxsplit=1)
        names, rest = fields if len(fields) == 2 else ("", "")
        kind, colon, text = rest.partition(":")
        apps = {name.strip().lower() for name in names.split(",")}
        selected = {app for app in APPS if app.lower() in apps}
        category = next((k for k in KINDS if k.lower() == kind.strip().lower()), None)
        if not names.strip() or not colon or not text.strip().strip("."):
            result.errors.append(f"Note {index} needs an app, kind and text.")
        elif len(selected) != len(apps):
            result.errors.append(f"Note {index} must name apps from {', '.join(APPS)}.")
        elif not category:
            result.errors.append(f"Note {index} must use one of {', '.join(KINDS)}.")
        else:
            result.entries.append((selected, category, text.strip()))
            stated.update(selected)
    for app in APPS:
        if app in stated - reached:
            result.errors.append(f"No changed file reaches {app}. Remove it from the note.")
        elif app in reached - stated and not result.errors:
            result.warnings.append(f"Files affecting {app} changed. Check that {app} users will notice nothing.")
    return result


class GitHub:
    """The only GitHub boundary. Fetch every page and fail closed on incomplete PR data."""
    def __init__(self, repo):
        self.repo = repo

    def get(self, path):
        listing = path.endswith(("/files", "/commits", "/pulls"))
        url = f"repos/{self.repo}/{path}"
        args = ["gh", "api", url + "?per_page=100" if listing else url]
        if listing:
            args += ["--paginate", "--slurp"]
        call = subprocess.run(args, capture_output=True, text=True)
        if call.returncode:
            # A revert can name a commit that never reached GitHub.
            if path.startswith("git/commits/") and re.search(r"\(HTTP (404|422)\)", call.stderr):
                return None
            raise RuntimeError(f"Could not read {path}: {call.stderr.strip()}")
        data = json.loads(call.stdout)
        return [item for page in data for item in page] if listing else data

    def merged(self, sha):
        return [pr for pr in self.get(f"commits/{sha}/pulls") if pr["merged_at"]]

    def ensure_commit(self, number, sha):
        # A squash can leave the PR's own commits off main. Fetch only
        # that PR if needed. Never check out or execute its contents.
        if subprocess.run(["git", "cat-file", "-e", sha], stderr=subprocess.DEVNULL).returncode:
            subprocess.run(["git", "fetch", "--quiet", "--no-tags", "origin", f"refs/pull/{number}/head"],
                           check=True)

    @staticmethod
    def merge_tree(*args):
        merge = subprocess.run(["git", "merge-tree", "--write-tree", *args], capture_output=True, text=True)
        if merge.returncode == 1:  # Conflict resolution needs a note.
            return None
        merge.check_returncode()
        return merge.stdout.strip()

    def landing(self, number, tip, parents):
        """Which first-parent commits landed this PR? A merge or squash has just one."""
        if len(parents) > 1:
            return {tip}
        pr = self.get(f"pulls/{number}")
        if pr["commits"] == 1:
            return {tip}
        # Rebase rewrites SHAs. Undo the original branch's net change on the
        # landed tip, then locate the resulting tree in first-parent history.
        # This works even when GitHub associates only the tip with the PR.
        head = pr["head"]["sha"]
        self.ensure_commit(number, head)
        base = subprocess.check_output(["git", "merge-base", tip, head], text=True).strip()
        before = self.merge_tree(f"--merge-base={head}", tip, base)
        history = subprocess.check_output(["git", "log", "--first-parent", "--format=%H %T",
                                           "-n", str(pr["commits"]), tip + "^"], text=True)
        landed = {tip}
        for row in history.splitlines():
            sha, tree = row.split()
            if tree == before:
                return landed
            landed.add(sha)
        return set()

    def inverse(self, number, commit, target):
        # Merge the original parent into the pre-revert tree using the original commit as the base.
        self.ensure_commit(number, commit["sha"])
        tree = self.merge_tree(f"--merge-base={target}", commit["sha"] + "^", target + "^")
        return tree == commit["commit"]["tree"]["sha"]

    def branch_update(self, number, commit, base):
        if len(commit["parents"]) != 2:
            return False
        first, second = (p["sha"] for p in commit["parents"])
        self.ensure_commit(number, commit["sha"])
        history = subprocess.check_output(["git", "rev-list", "--first-parent", base], text=True)
        return second in history.splitlines() and self.merge_tree(first, second) == commit["commit"]["tree"]["sha"]


# Git's ordinary revert and its two-line merge revert. A sentence about a partial revert is neither.
REVERT = re.compile(r"^This reverts commit ([0-9a-f]{40})(?:\.|, reversing\nchanges made to ([0-9a-f]{40})\.)$",
                    re.MULTILINE)


def revert_targets(repo, number, commits, base):
    pairs = []
    merges = []
    for commit in commits:
        if len(commit["parents"]) > 1:
            merges.append(commit)
            continue
        matches = REVERT.findall(commit["commit"]["message"])
        if len(matches) != 1:
            return ()
        pairs.append((commit, *matches[0]))

    if not pairs or not all(repo.branch_update(number, m, base["sha"]) for m in merges):
        return ()
    targets = {sha for _, sha, _ in pairs}
    covered = set()
    reverted = []
    for _, sha, mainline in pairs:
        original = repo.get(f"git/commits/{sha}")
        if not original or not original["parents"]:
            return ()
        parents = original["parents"]
        if mainline and mainline != parents[0]["sha"]:
            return ()
        for pr in repo.merged(sha):
            if pr["base"]["ref"] == base["ref"] and pr["merge_commit_sha"] == sha and pr["number"] != number:
                covered.update(repo.landing(pr["number"], sha, parents))
                reverted.append(pr["number"])
                break
    if covered != targets or not all(repo.inverse(number, c, sha) for c, sha, _ in pairs):
        return ()
    return tuple(sorted(reverted))


def check(repo, number):
    path = f"pulls/{number}"
    pr = repo.get(path)
    commits = repo.get(path + "/commits")
    if len(commits) == pr["commits"]:
        targets = revert_targets(repo, number, commits, pr["base"])
        if targets:
            return Review(reverts=targets)
    files = repo.get(path + "/files")
    if len(files) != pr["changed_files"]:
        raise RuntimeError(f"Incomplete changed files for #{number}")
    paths = {f[key] for f in files for key in ("filename", "previous_filename") if key in f}
    return review(pr["body"], paths)


def literal(text):
    # Character references display as punctuation without introducing Markdown syntax.
    if text.endswith(".") and not text.endswith(".."):
        text = text[:-1]
    # GitHub links mentions and references *after* decoding entities. Separate
    # those tokens with fixed markup, never with HTML supplied by the author.
    def escape(match):
        char = match[0]
        if char in "@/#:$":
            return f"<span>{char}</span>"
        return f"&#{ord(char)};"

    text = re.sub(r"[&<>\[\]*_`~\\|@/$]|\.(?=\w)|#(?=\d)|:(?=[/\w+-])", escape, text)
    text = re.sub(r"^[#+-]|^\d{1,9}[.)]", lambda m: f"&#{ord(m[0][0])};" + m[0][1:], text)
    text = re.sub(r"(?i)\b(gh)-(?=\d)", r"\1<span>-</span>", text)
    # A bare abbreviated commit ID can also turn into a link.
    return re.sub(r"(?i)\b[0-9a-f]{7,40}\b", lambda m: re.sub(".{1,6}", r"<span>\g<0></span>", m[0]), text)


def nightly(repo, commits, platform):
    """Sum each PR's effect (+1 for a change, -1 for its revert) over first-parent history."""
    numbers = dict.fromkeys(pr["number"] for sha in commits for pr in repo.merged(sha)
                            if pr["base"]["ref"] == "main")

    @cache
    def read(n):
        return check(repo, n)

    @cache
    def effect(n):
        targets = read(n).reverts
        if not targets:
            return Counter({n: 1})
        delta = Counter()
        for target in targets:
            delta.subtract(effect(target))
        return delta

    totals = Counter()
    last = {}
    for n in numbers:
        delta = effect(n)
        totals.update(delta)
        for original in delta:
            last[original] = n

    groups = defaultdict(list)
    references = []
    missing = []
    for n, count in totals.items():
        if not count:
            continue
        action = "reverted" if count < 0 else "relanded"
        suffix = f"{action} in #{last[n]}" if last[n] != n else ""
        note = read(n)
        if note.errors:
            missing.append(f"#{n}" + (f" ({suffix})" if suffix else ""))
            continue
        ref = f"#{n}" + (f", {suffix}" if suffix else "")
        entries = [(kind, text) for apps, kind, text in note.entries if platform in apps]
        if entries:
            references.append(ref)
        for kind, text in entries:
            heading = "Reverted" if count < 0 else kind
            groups[heading].append(f"- {literal(text)} ({ref})")

    sections = [f"### {kind}\n\n" + "\n".join(groups[kind]) for kind in (*KINDS, "Reverted") if groups[kind]]
    # Leave room for the build footer and stay under the runner's single
    # environment-variable and argument limits, even after escaping.
    if sum(len(s.encode()) for s in sections) > 60_000:
        sections = [f"See the {platform} changes in " + ", ".join(references) + "."]
    if missing:
        sections.append("Merged without a release note: " + ", ".join(missing) + ".")
    return "\n\n".join(sections) or f"Nothing a user of the {platform} app will notice."


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(required=True, dest="command")
    commands.add_parser("check").add_argument("--pr", type=int, required=True)
    notes = commands.add_parser("notes")
    notes.add_argument("--from", dest="start", required=True)
    notes.add_argument("--to", dest="end", required=True)
    notes.add_argument("--platform", choices=APPS, required=True)
    args = parser.parse_args()
    repo = GitHub(os.environ["GH_REPO"])
    if args.command == "check":
        result = check(repo, args.pr)
        for error in result.errors:
            print(f"::error::{error}")
        for warning in result.warnings:
            print(f"::warning::{warning}")
        if result.errors:
            print("Example:\n## Release note\nMac · Fixed: Cancelling closes the pill.\n"
                  "Write None alone if nobody will notice.")
            return 1
        print("Reverts " + ", ".join(f"#{n}" for n in result.reverts) if result.reverts else "Release note OK.")
    elif not args.start:
        print("No previous nightly build commit was recorded.")
    else:
        subprocess.run(["git", "merge-base", "--is-ancestor", args.start, args.end], check=True)
        commits = subprocess.check_output(["git", "rev-list", "--reverse", "--first-parent",
                                           f"{args.start}..{args.end}"], text=True)
        print(nightly(repo, commits.splitlines(), args.platform))
    return 0


if __name__ == "__main__":
    sys.exit(main())
