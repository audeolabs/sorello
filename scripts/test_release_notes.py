"""Offline contract tests for the PR check and the nightly, with invented GitHub responses."""
import html
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from release_notes import GitHub, check, nightly


MAC = "Sources/SorelloApp/App.swift"
IOS = "iOS/App/App.swift"
SHARED = "Sources/TextRules/Words.swift"
FIX = "## Release note\nMac · Fixed: Cancelling closes the pill."
A, B, C, D = (letter * 40 for letter in "abcd")


class Repository(GitHub):
    def __init__(self):
        self.responses = {}
        self.partial = set()
        self.landings = {}

    def landing(self, number, tip, parents):
        return self.landings[tip]

    def inverse(self, number, commit, target):
        return target not in self.partial

    def branch_update(self, number, commit, base):
        return commit["parents"][1]["sha"] == base and commit["sha"] not in self.partial

    def get(self, path):
        return self.responses[path]

    def pr(self, n, body=FIX, paths=(MAC,), messages=("Make a change",)):
        self.responses[f"pulls/{n}"] = {
            "base": {"sha": D, "ref": "main"}, "body": body, "commits": len(messages), "changed_files": len(paths)
        }
        self.responses[f"pulls/{n}/files"] = [
            {"filename": p} if isinstance(p, str) else p for p in paths
        ]
        self.responses[f"pulls/{n}/commits"] = [
            {"sha": str(n) * 40, "commit": {"message": m}, "parents": [{"sha": D}]} for m in messages
        ]

    def landed(self, sha, n, parents=(D,), tip=None):
        self.landings.setdefault(tip or sha, set()).add(sha)
        self.responses[f"commits/{sha}/pulls"] = [
            {"number": n, "merged_at": "today", "merge_commit_sha": tip or sha, "base": {"ref": "main"}}
        ] if n else []
        self.responses[f"git/commits/{sha}"] = {"parents": [{"sha": p} for p in parents]}


class Notes(unittest.TestCase):
    def setUp(self):
        self.repo = Repository()
        self.repo.pr(1)
        self.repo.landed(A, 1, (D, C))
        self.repo.landed(D, None)

    def test_section(self):
        example = "<!--\n## Release note\nNone\n-->\n````md\n```\n## Release note\nNone\n````\n"
        body = example + "### Release notes:\n<!-- hidden -->\n- mac, IOS | new: One: two.\n## Proof\nx"
        self.repo.pr(1, body.replace("\n", "\r\n"), [SHARED])
        self.assertEqual(nightly(self.repo, [A], "Mac"), "### New\n\n- One: two (#1)")
        for bad in (None, example, "    " + FIX, "<!--\n" + FIX, FIX + "\nNone", FIX + "\n" + FIX,
                    "## Release note\n", "## Release note\nMac · Other: No.", FIX + "\nInvalid",
                    "## Release note\nMac · Fixed: .", "## Release note\nMac · Fixed: ", "## Release note\n```\nNone\n```"):
            with self.subTest(body=bad):
                self.repo.pr(1, bad)
                self.assertTrue(check(self.repo, 1).errors)

    def test_paths_and_warnings(self):
        for path in (SHARED, "Sources/DictationCore/X.swift", "Sources/DictionaryKit/X.swift",
                     "Sources/SpeechEngine/X.swift", "Package.swift", "Package.resolved",
                     "Models/model.lock.json", "Resources/Fonts/A.ttf", "Resources/ModelNotices/LICENSE"):
            self.repo.pr(1, FIX, [path])
            result = check(self.repo, 1)
            self.assertFalse(result.errors)
            self.assertIn("iOS", " ".join(result.warnings))
        for path in ("ThirdPartyNotices.md", "scripts/build-app.sh", "Config/identity.conf",
                     "Resources/Icon.icns", "Models/voice-isolation.lock.json",
                     {"filename": IOS, "previous_filename": MAC}):
            self.repo.pr(1, FIX, [path])
            self.assertFalse(check(self.repo, 1).errors)
        self.repo.pr(1, "## Release note\nNone", ["iOS/Tests/A.swift", "iOS/README.md", "Tests/A.swift",
                                                 "scripts/test.py", ".github/workflows/check.yml"])
        self.assertFalse(check(self.repo, 1).warnings)
        self.repo.pr(1, "## Release note\nNone", [MAC])
        self.assertTrue(check(self.repo, 1).warnings)
        self.assertIn("Nothing", nightly(self.repo, [A], "Mac"))

    def test_nightly_rechecks_the_whole_note(self):
        self.repo.pr(1, FIX, [IOS])
        self.assertTrue(check(self.repo, 1).errors)
        self.assertEqual(nightly(self.repo, [A], "Mac"), "Merged without a release note: #1.")
        self.repo.pr(1, FIX.replace("Mac", "iOS"), [IOS])
        self.assertIn("Nothing", nightly(self.repo, [A], "Mac"))

    def test_one_diagnostic_per_bad_line(self):
        self.repo.pr(1, "## Release note\n" + "Bad," * 500 + "Mac · New: Example.")
        self.assertEqual(len(check(self.repo, 1).errors), 1)

    def test_long_rendered_notes_still_fit_the_release(self):
        self.repo.pr(1, "## Release note\nMac · Improved: " + "/" * 12000)
        output = nightly(self.repo, [A], "Mac")
        self.assertLess(len(output.encode()), 65536)
        self.assertIn("#1", output)

    def test_inline_example_is_not_a_comment(self):
        body = "The marker `<!--` starts a comment.\n" + FIX.replace("pill.", "pill with `<!--` displayed.")
        self.repo.pr(1, body)
        self.assertIn("displayed (#1)", nightly(self.repo, [A], "Mac"))

    def test_no_block_formatting(self):
        for prefix in ("# ", "## ", "+ ", "- ", "1. ", "42) "):
            self.repo.pr(1, "## Release note\nMac · New: " + prefix + "Text.")
            rendered = nightly(self.repo, [A], "Mac")
            self.assertNotIn("- " + prefix, rendered)
            self.assertIn(prefix + "Text", html.unescape(rendered))

    def test_literal_text(self):
        text = "![a](https://example.org) <img> @user #23 **bold** &lt; `x` :rocket: GH-99 abc1234 $x$ :+1:"
        self.repo.pr(1, "## Release note\nMac · Improved: " + text)
        result = nightly(self.repo, [A], "Mac")
        visible = result.replace("<span>", "").replace("</span>", "")
        self.assertEqual(html.unescape(visible), f"### Improved\n\n- {text} (#1)")
        # GitHub expands these even after decoding numeric character references.
        for token in ("@user", "#23", ":rocket:", "GH-99", "abc1234", "$x$", ":+1:"):
            self.assertNotIn(token, html.unescape(result))
        for markup in ("![", "https:", "<img", "@user", " #23", "**", "`x`"):
            self.assertNotIn(markup, result)

    def test_range_groups_by_kind_and_counts_a_rebase_once(self):
        self.repo.landed(A, 1, tip=B)
        self.repo.landed(B, 1, (A,))
        self.repo.landed(C, 2)
        self.repo.pr(2, "## Release note\nMac · Labs: Two.\nMac · New: One.")
        self.assertEqual(nightly(self.repo, [D, A, B, C], "Mac"),
                         "### New\n\n- One (#2)\n\n### Labs\n\n- Two (#2)\n\n"
                         "### Fixed\n\n- Cancelling closes the pill (#1)")

    def test_revert_and_restore(self):
        self.repo.pr(2, None, messages=[f'Revert "Merge"\n\nThis reverts commit {A}, reversing\nchanges made to {D}.'])
        self.repo.landed(B, 2, (A,))
        self.repo.pr(3, None, messages=[f'Revert "Revert"\n\nThis reverts commit {B}.'])
        self.repo.landed(C, 3, (B,))
        self.assertFalse(check(self.repo, 2).errors)
        self.assertFalse(check(self.repo, 3).errors)
        self.assertIn("Nothing", nightly(self.repo, [A, B], "Mac"))
        self.assertIn("Nothing", nightly(self.repo, [B, C], "Mac"))
        self.assertEqual(nightly(self.repo, [B], "Mac"),
                         "### Reverted\n\n- Cancelling closes the pill (#1, reverted in #2)")
        self.assertIn("Cancelling closes the pill (#1, relanded in #3)", nightly(self.repo, [C], "Mac"))
        self.repo.pr(1, None)
        self.assertIn("#1 (reverted in #2)", nightly(self.repo, [B], "Mac"))

    def test_partial_reverts_need_notes(self):
        self.repo.landed(A, 1, tip=B)
        self.repo.landed(B, 1, (A,))
        self.repo.landed(C, 2, (B,))
        for messages in ([f"This reverts commit {B}."], [f"This reverts commit {A}."]):
            self.repo.pr(2, None, messages=messages)
            self.assertTrue(check(self.repo, 2).errors)
            self.assertIn("Cancelling closes the pill", nightly(self.repo, [A, B, C], "Mac"))
        self.repo.landed(A, 1)
        for messages in ([f"This reverts commit {A} only for Mac."], [f"This reverts commit {A}.", "More work"]):
            self.repo.pr(2, None, messages=messages)
            self.assertTrue(check(self.repo, 2).errors)

    def test_edited_revert_and_wrong_parent_need_notes(self):
        self.repo.partial.add(A)
        self.repo.pr(2, None, messages=[f"This reverts commit {A}."])
        self.assertTrue(check(self.repo, 2).errors)
        self.repo.partial.clear()
        self.repo.pr(2, None, messages=[f"This reverts commit {A}, reversing\nchanges made to {C}."])
        self.assertTrue(check(self.repo, 2).errors)

    def test_only_clean_base_updates_can_accompany_a_revert(self):
        self.repo.pr(2, None, messages=[f"This reverts commit {A}.", "Update branch"])
        merge = self.repo.responses["pulls/2/commits"][1]
        merge["parents"].append({"sha": B})
        self.assertTrue(check(self.repo, 2).errors)
        merge["parents"][1]["sha"] = D
        self.assertFalse(check(self.repo, 2).errors)
        self.repo.partial.add(merge["sha"])
        self.assertTrue(check(self.repo, 2).errors)

    def test_revert_of_a_side_branch_needs_a_note(self):
        self.repo.responses[f"commits/{A}/pulls"][0]["base"]["ref"] = "feature"
        self.repo.pr(2, None, messages=[f"This reverts commit {A}."])
        self.assertTrue(check(self.repo, 2).errors)

    def test_whole_rebased_pr(self):
        self.repo.landed(A, 1, tip=B)
        self.repo.landed(B, 1, (A,))
        self.repo.landed(C, 2, (B,))
        # GitHub may associate only the last rewritten commit with the PR.
        self.repo.responses[f"commits/{A}/pulls"] = []
        self.repo.pr(2, None, messages=[f"This reverts commit {B}."])
        self.assertTrue(check(self.repo, 2).errors)
        self.repo.pr(2, None, messages=[f"This reverts commit {sha}." for sha in (B, A)])
        self.assertFalse(check(self.repo, 2).errors)
        self.assertIn("Nothing", nightly(self.repo, [A, B, C], "Mac"))

    def test_multiple_reverts(self):
        self.repo.landed(B, 2, (A,))
        self.repo.landed(C, 3, (B,))
        self.repo.pr(2, FIX)
        self.repo.pr(3, None, messages=[f"This reverts commit {sha}." for sha in (A, B)])
        self.assertIn("Nothing", nightly(self.repo, [A, B, C], "Mac"))


class GitRepository(GitHub):
    """Real Git plumbing (`landing`, `inverse`, `branch_update`) backed by local commits."""
    def __init__(self, root):
        self.root = Path(root)
        self.responses = {}
        self.git("init", "-b", "main")
        self.git("config", "user.name", "Test")
        self.git("config", "user.email", "test@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.git("config", "core.hooksPath", os.devnull)

    def git(self, *args):
        env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
        result = subprocess.run(["git", *args], cwd=self.root, env=env, check=True, capture_output=True, text=True)
        return result.stdout.strip()

    def write(self, path, content):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content)
        self.git("add", path)

    def commit(self, message, path=None, content=None):
        if path is not None:
            self.write(path, content)
        self.git("commit", "-m", message)
        return self.git("rev-parse", "HEAD")

    def commit_data(self, sha):
        tree, parents_line = self.git("show", "-s", "--format=%T%n%P", sha).splitlines()
        message = self.git("show", "-s", "--format=%B", sha)
        parents = [{"sha": p} for p in parents_line.split()]
        return {"sha": sha, "commit": {"message": message, "tree": {"sha": tree}}, "parents": parents}

    def get(self, path):
        if path.startswith("git/commits/"):
            sha = path.split("/", 2)[2]
            return {"parents": self.commit_data(sha)["parents"]}
        return self.responses.get(path, [])

    def register_pr(self, n, base_sha, commits, body=FIX, paths=(MAC,), merge_sha=None):
        self.responses[f"pulls/{n}"] = {
            "base": {"sha": base_sha, "ref": "main"},
            "head": {"sha": commits[-1]},
            "body": body,
            "commits": len(commits),
            "changed_files": len(paths),
        }
        self.responses[f"pulls/{n}/commits"] = [self.commit_data(sha) for sha in commits]
        self.responses[f"pulls/{n}/files"] = [{"filename": p} for p in paths]
        if merge_sha:
            self.responses[f"commits/{merge_sha}/pulls"] = [
                {"number": n, "merged_at": "today", "merge_commit_sha": merge_sha, "base": {"ref": "main"}}
            ]


class GitPlumbing(unittest.TestCase):
    def setUp(self):
        tmpdir = tempfile.TemporaryDirectory()
        self.addCleanup(tmpdir.cleanup)
        original = os.getcwd()
        os.chdir(tmpdir.name)
        self.addCleanup(os.chdir, original)
        self.repo = GitRepository(tmpdir.name)
        self.base = self.repo.commit("Initial", MAC, "v0\n")

    def test_merge_commit_revert_and_edited_revert(self):
        self.repo.git("checkout", "-b", "feat")
        head = self.repo.commit("Add feature", MAC, "v1\n")
        self.repo.git("checkout", "main")
        self.repo.git("merge", "--no-ff", "feat", "-m", "Merge PR #1")
        merge_sha = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(1, self.base, [head], merge_sha=merge_sha)

        # Clean revert of the merge commit is accepted and cancels #1 in nightly.
        self.repo.git("checkout", "-b", "revert-clean")
        self.repo.git("revert", "-m", "1", "--no-edit", merge_sha)
        clean_revert = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(2, merge_sha, [clean_revert], body=None, merge_sha=clean_revert)
        self.assertEqual(check(self.repo, 2).reverts, (1,))
        self.assertIn("Nothing", nightly(self.repo, [merge_sha, clean_revert], "Mac"))

        # Amending the revert with an extra change keeps the message but fails inverse().
        self.repo.write(MAC, "v0\nextra\n")
        self.repo.git("commit", "--amend", "--no-edit")
        edited_revert = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(3, merge_sha, [edited_revert], body=None)
        self.assertTrue(check(self.repo, 3).errors)

    def test_branch_update_merge_clean_and_edited(self):
        self.repo.git("checkout", "-b", "feat")
        head = self.repo.commit("Add feature", MAC, "v1\n")
        self.repo.git("checkout", "main")
        self.repo.git("merge", "--no-ff", "feat", "-m", "Merge PR #1")
        merge_sha = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(1, self.base, [head], merge_sha=merge_sha)

        # Start a revert branch, then advance main with an unrelated file.
        self.repo.git("checkout", "-b", "revert-pr")
        self.repo.git("revert", "-m", "1", "--no-edit", merge_sha)
        rev = self.repo.git("rev-parse", "HEAD")
        self.repo.git("checkout", "main")
        other = self.repo.commit("Unrelated", IOS, "ios\n")

        # A clean "Update branch" merge of main passes branch_update().
        self.repo.git("checkout", "revert-pr")
        self.repo.git("merge", "--no-ff", "main", "-m", "Update branch")
        clean_update = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(2, other, [rev, clean_update], body=None)
        self.assertEqual(check(self.repo, 2).reverts, (1,))

        # Adding an extra edit to that merge fails branch_update().
        self.repo.write(IOS, "ios-edited\n")
        self.repo.git("commit", "--amend", "--no-edit")
        dirty_update = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(3, other, [rev, dirty_update], body=None)
        self.assertTrue(check(self.repo, 3).errors)

    def test_rebased_multi_commit_pr_revert(self):
        self.repo.git("checkout", "-b", "feat")
        c1 = self.repo.commit("Part one", MAC, "v1\n")
        c2 = self.repo.commit("Part two", "Sources/SorelloApp/Other.swift", "o1\n")
        self.repo.git("checkout", "main")
        other = self.repo.commit("Advance main", IOS, "ios\n")

        # Rebase-merge the two commits onto main (rewriting SHAs while keeping feat head).
        self.repo.git("cherry-pick", c1)
        r1 = self.repo.git("rev-parse", "HEAD")
        self.repo.git("cherry-pick", c2)
        r2 = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(1, other, [c1, c2], merge_sha=r2)

        # Reverting only the tip commit fails because landing() finds both r1 and r2.
        self.repo.git("checkout", "-b", "revert-rebase")
        self.repo.git("revert", "--no-edit", r2)
        rev2 = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(2, r2, [rev2], body=None)
        self.assertTrue(check(self.repo, 2).errors)

        # Reverting both commits passes and cancels #1 in nightly.
        self.repo.git("revert", "--no-edit", r1)
        rev1 = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(3, r2, [rev2, rev1], body=None, merge_sha=rev1)
        self.assertEqual(check(self.repo, 3).reverts, (1,))
        self.assertIn("Nothing", nightly(self.repo, [r1, r2, rev1], "Mac"))

    def test_squashed_multi_commit_pr_revert(self):
        self.repo.git("checkout", "-b", "feat")
        c1 = self.repo.commit("Part one", MAC, "v1\n")
        c2 = self.repo.commit("Part two", "Sources/SorelloApp/Other.swift", "o1\n")
        self.repo.git("checkout", "main")
        other = self.repo.commit("Advance main", IOS, "ios\n")

        self.repo.git("merge", "--squash", "feat")
        squash = self.repo.commit("Squash PR #1")
        self.repo.register_pr(1, other, [c1, c2], merge_sha=squash)

        self.repo.git("checkout", "-b", "revert-squash")
        self.repo.git("revert", "--no-edit", squash)
        rev = self.repo.git("rev-parse", "HEAD")
        self.repo.register_pr(2, squash, [rev], body=None, merge_sha=rev)
        self.assertEqual(check(self.repo, 2).reverts, (1,))
        self.assertIn("Nothing", nightly(self.repo, [squash, rev], "Mac"))


if __name__ == "__main__":
    unittest.main()
