"""The files moved out of docs/voice-stack are not named by their old paths.

On 2026-12-02 the dated records, the design proposals and two pinned data files left
docs/voice-stack, so that the folder keeps only the current references. The old paths no longer
exist, and GitHub does not redirect the URL of a moved file. A tool or a test that reads an old
path fails, and lychee stops a Markdown link to one; but a path in text or in a comment, or a
GitHub URL on the site, sends the reader nowhere without any error. This list keeps the old
paths from coming back, as tools/adr_catalog.py does for the ADRs moved to docs/adr.

When a file moves out of docs/voice-stack, add it to MOVED. CHANGELOG.md is history and keeps
the paths it was written with.
"""
import posixpath
import re
import subprocess
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
OLD = "docs/voice-stack"
# File name in docs/voice-stack: the folder it moved to.
MOVED = {
    "architecture-evaluation-2026-10-27.md": "docs/records",
    "astarot-rename-inventory.md": "docs/records",
    "benchmarks.md": "docs/records",
    "inference-runtime-comparison.md": "docs/records",
    "local-translation-gpu-2026-11-18.md": "docs/records",
    "pipeline-latency-2026-11-18.md": "docs/records",
    "repository-rename.md": "docs/records",
    "rvc-base-artifacts.proposal.json": "docs/records",
    "rvc-execution-providers-2026-11-20.md": "docs/records",
    "rvc-low-latency-2026-11-20.md": "docs/records",
    "seed-vc-poc-artifacts.json": "docs/records",
    "single-package.md": "docs/records",
    "speaker-diarization-2026-11-13.md": "docs/records",
    "speechcpp-bundle-report.md": "docs/records",
    "translategemma.md": "docs/records",
    "translation-llm-runtime-plan.md": "docs/records",
    "web-translators-research.md": "docs/records",
    "windows-field-tests.md": "docs/records",
    "windows-pending-checks.md": "docs/records",
    "windows-voice-report.md": "docs/records",
    "quick-chat-design.md": "docs/design",
    "talk-ai-and-hexagram-polish-2026-11-29.md": "docs/design",
    "talk-ai-proxy-conversation-2026-11-30.md": "docs/design",
    "appimage-tools.json": "tools/appimage",
    "speechcpp-bundle-artifacts.json": "tools",
}
HISTORY = {"CHANGELOG.md"}

# "voice-stack/<moved name>" in any form: a path from the root, a relative path, a GitHub URL. The
# name ends where no other file name character follows (a sentence's full stop may).
NAMES = "|".join(re.escape(name) for name in sorted(MOVED, key=len, reverse=True))
OLD_PATH = re.compile(r"voice-stack/(" + NAMES + r")(?![A-Za-z0-9_-]|\.[A-Za-z0-9_-])")
# The target of an inline Markdown link.
LINK = re.compile(r"\]\(<?([^)\s>]+)")
SCHEME = re.compile(r"[A-Za-z][A-Za-z0-9+.-]*:")


def tracked():
    listing = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True).stdout
    return [path for path in listing.decode("utf-8").split("\0") if path and (ROOT / path).is_file()]


def text_of(path):
    data = (ROOT / path).read_bytes()
    return None if b"\0" in data else data.decode("utf-8", errors="replace")


def new_place(name):
    return f"{MOVED[name]}/{name}"


class MovedDocumentsTest(unittest.TestCase):
    def test_each_file_is_in_its_new_folder_and_gone_from_the_old_one(self):
        for name in MOVED:
            with self.subTest(name=name):
                self.assertTrue((ROOT / new_place(name)).is_file(), f"{new_place(name)} is not a file")
                self.assertFalse((ROOT / OLD / name).exists(), f"{OLD}/{name} is back")

    def test_no_file_names_an_old_path(self):
        found = []
        for path in tracked():
            text = None if path in HISTORY else text_of(path)
            for number, line in enumerate((text or "").splitlines(), 1):
                for match in OLD_PATH.finditer(line):
                    found.append(f"{path}:{number}: {match.group(0)} moved to {new_place(match.group(1))}")
        self.assertEqual([], found)

    def test_no_link_in_docs_voice_stack_leads_to_a_moved_file(self):
        found = []
        for path in tracked():
            if posixpath.dirname(path) != OLD or not path.endswith(".md"):
                continue
            for number, line in enumerate(text_of(path).splitlines(), 1):
                for target in LINK.findall(line):
                    if SCHEME.match(target) or target.startswith(("#", "/")):
                        continue
                    resolved = posixpath.normpath(posixpath.join(OLD, target.split("#", 1)[0]))
                    name = posixpath.basename(resolved)
                    if posixpath.dirname(resolved) == OLD and name in MOVED:
                        found.append(f"{path}:{number}: {target} moved to {new_place(name)}")
        self.assertEqual([], found)


if __name__ == "__main__":
    unittest.main()
