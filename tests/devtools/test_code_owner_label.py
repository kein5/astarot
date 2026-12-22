"""tools/ci/code_owner_label.py and the workflow that runs it: a pull request that changes a file in
.github/CODEOWNERS fails until it has the code owner's label (decision of 2026-12-23 on #2595)."""
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "ci"))
import code_owner_label as subject  # noqa: E402

LIST = """# Code owners.

/LICENSE @owner
/tools/changelog.py @owner @org/team
/licenses/ @owner
"""


class ListTests(unittest.TestCase):
    def test_reads_the_paths_and_leaves_comments_out(self):
        self.assertEqual(subject.owned_paths(LIST), ["LICENSE", "tools/changelog.py", "licenses/"])

    def test_a_pattern_it_cannot_match_is_an_error(self):
        for line in ("*.py @owner", "/docs/**/x.md @owner", "docs/ @owner", "/LICENSE", "/LICENSE @owner # note"):
            with self.subTest(line=line), self.assertRaises(ValueError):
                subject.owned_paths(line)

    def test_matches_files_and_folders_as_written(self):
        owned = subject.owned_paths(LIST)
        changed = ["LICENSE", "LICENSE.md", "docs/LICENSE", "licenses/a/b.txt", "licenses-old/a.txt", "tools/changelog.py",
                   "tools/changelog_areas.toml"]
        self.assertEqual(subject.owned_files(changed, owned), ["LICENSE", "licenses/a/b.txt", "tools/changelog.py"])

    def test_every_entry_of_the_repository_covers_its_files(self):
        owned = subject.owned_paths((ROOT / subject.CODEOWNERS).read_text(encoding="utf-8"))
        self.assertTrue(owned)
        for entry in owned:
            with self.subTest(entry=entry):
                path = f"{entry}file.txt" if entry.endswith("/") else entry
                self.assertEqual(subject.owned_files([path], owned), [path])


@unittest.skipUnless(shutil.which("git"), "needs git")
class PullRequestTests(unittest.TestCase):
    def setUp(self):
        self.repo = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.repo, ignore_errors=True)
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.email", "t@example.invalid")
        self.git("config", "user.name", "tester")
        self.commit({".github/CODEOWNERS": LIST, "LICENSE": "MIT\n", "licenses/a.txt": "a long enough license text\n",
                     "README.md": "readme\n"})
        self.git("checkout", "-q", "-b", "topic")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.repo, check=True, capture_output=True)

    def commit(self, files):
        for name, content in files.items():
            path = self.repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "change")

    def check(self, *labels, base="main"):
        out = io.StringIO()
        with redirect_stdout(out):
            code = subject.main(["--root", str(self.repo), "--base", base, "--head", "topic", "--labels", json.dumps(labels)])
        return code, out.getvalue()

    def test_an_owned_file_without_the_label_fails(self):
        self.commit({"LICENSE": "changed\n", "README.md": "changed\n"})
        for labels in ((), ("dependencies", "code-owner")):
            with self.subTest(labels=labels):
                code, out = self.check(*labels)
                self.assertEqual(code, 1)
                self.assertIn("  LICENSE\n", out)
                self.assertNotIn("README.md", out)
                self.assertIn("::error ", out)

    def test_an_owned_file_with_the_label_passes(self):
        self.commit({"LICENSE": "changed\n"})
        code, out = self.check("dependencies", subject.LABEL)
        self.assertEqual(code, 0)
        self.assertIn("  LICENSE\n", out)
        self.assertNotIn("::error ", out)

    def test_other_files_pass_without_the_label(self):
        self.commit({"README.md": "changed\n"})
        code, out = self.check()
        self.assertEqual(code, 0)
        self.assertNotIn("::error ", out)

    def test_a_file_moved_out_of_an_owned_folder_needs_the_label(self):
        self.git("mv", "licenses/a.txt", "a.txt")
        self.commit({})
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("licenses/a.txt", out)

    def test_a_branch_cannot_take_its_file_off_the_list(self):
        self.commit({".github/CODEOWNERS": "/licenses/ @owner\n", "LICENSE": "changed\n"})
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("  LICENSE\n", out)

    def test_what_the_base_gained_since_does_not_count(self):
        self.commit({"README.md": "changed\n"})
        self.git("checkout", "-q", "main")
        self.commit({"LICENSE": "changed on main\n"})
        self.assertEqual(self.check()[0], 0)

    def test_it_fails_when_it_cannot_tell(self):
        self.commit({"README.md": "changed\n"})
        self.assertEqual(self.check(base="no-such-branch")[0], 2)
        self.git("checkout", "-q", "main")
        self.commit({".github/CODEOWNERS": "*.md @owner\n"})
        self.assertEqual(self.check()[0], 2)

    def test_a_file_name_cannot_start_a_workflow_command(self):
        self.assertEqual(subject.shown("licenses/許諾.txt"), "licenses/許諾.txt")
        self.assertNotIn("\n", subject.shown("licenses/a\n::notice::b"))


class WorkflowTests(unittest.TestCase):
    """Read without a YAML library, as the tooling tests use the standard library only."""

    def setUp(self):
        self.text = (ROOT / ".github/workflows/code-owner-label.yml").read_text(encoding="utf-8")

    def test_it_runs_again_when_the_labels_or_the_base_change(self):
        self.assertIn("    types: [opened, synchronize, reopened, labeled, unlabeled, edited]\n", self.text)

    def test_it_reads_the_labels_the_pull_request_has_now(self):
        # A rerun keeps the event of its first run, with a label that may be gone since.
        self.assertIn('labels=$(gh api "repos/$GITHUB_REPOSITORY/pulls/$NUMBER"', self.text)
        self.assertNotIn("github.event.pull_request.labels", self.text)

    def test_no_run_of_a_pull_request_is_skipped(self):
        # GitHub counts a skipped job as passed, and a workflow a filter leaves out reports nothing.
        conditions = [line.strip() for line in self.text.splitlines() if line.strip().startswith("if:")]
        self.assertEqual(conditions, ["if: github.event_name == 'pull_request'"])
        self.assertNotRegex(self.text, r"(?m)^\s+(paths|paths-ignore|branches|branches-ignore):")

    def test_the_documents_name_the_label_and_the_check(self):
        for name in ("CONTRIBUTING.md", "skills/pull-request/SKILL.md"):
            with self.subTest(document=name):
                text = (ROOT / name).read_text(encoding="utf-8")
                for word in (subject.LABEL, "code-owner-label"):
                    self.assertTrue(f"`{word}`" in text, f"no `{word}` in {name}")


if __name__ == "__main__":
    unittest.main()
