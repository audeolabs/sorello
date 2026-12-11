"""Offline contract tests for the PR check and the nightly, with invented GitHub responses."""
import html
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


if __name__ == "__main__":
    unittest.main()
