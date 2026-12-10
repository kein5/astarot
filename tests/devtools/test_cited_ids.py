"""The IDs that the code cites exist in the documents that define them.

Comments point to a row of the spec by its ID: an ordering assumption or a risky ordering of
docs/spec/realtime-path.md, a rule or an inventory row of docs/spec/atomicity.md, a contract of
docs/spec/contracts.md, an open issue of docs/spec/open-issues.md, or an ADR. When a row is
renumbered or removed, or a comment gets a number wrong, the comment sends the reader to nothing,
and nothing said so.

This reads every file git tracks outside Markdown and checks that each ID of these kinds is
written in the English version of its document (the version the Japanese one follows), and that
each ADR number has a file in docs/adr. A row moved to another table of its document, such as a
risky ordering moved to the past incidents, still counts. It checks only that the ID is there,
not that the comment says what the row says.
"""
import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# This file cites IDs that do not exist, in its own tests.
SELF = Path(__file__).resolve().relative_to(ROOT).as_posix()

# The prefix of an ID: the document that defines it.
DEFINED_IN = {
    "RO": "docs/spec/realtime-path.md",
    "RR": "docs/spec/realtime-path.md",
    "RD": "docs/spec/realtime-path.md",
    "AR": "docs/spec/atomicity.md",
    "AE": "docs/spec/atomicity.md",
    "RW": "docs/spec/atomicity.md",
    "RV": "docs/spec/atomicity.md",
    "RX": "docs/spec/atomicity.md",
    "CT": "docs/spec/contracts.md",
    "OI": "docs/spec/open-issues.md",
}
# Bounded by ASCII letters, digits and `_` rather than \b, which does not part an ID from the
# Japanese next to it (契約のCT-02); ARR-01 and RO-012 are still other names.
CITED = re.compile(r"(?<![A-Za-z0-9_])(" + "|".join(DEFINED_IN) + r")-(\d{2})(?![A-Za-z0-9_])")
ADR = re.compile(r"(?<![A-Za-z0-9_])ADR-(\d{1,4})(?![A-Za-z0-9_])")
ADR_FILE = re.compile(r"^adr-(\d+)-")
JAPANESE_VERSION = re.compile(r"\n---\n+# [^\n]*（日本語版）")


def english_version(text):
    match = JAPANESE_VERSION.search(text)
    return text[: match.start()] if match else text


def tracked_code():
    output = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True).stdout
    return [name for name in output.decode("utf-8").split("\0") if name and not name.endswith(".md")]


def defined_ids():
    ids = set()
    for document in set(DEFINED_IN.values()):
        text = english_version((ROOT / document).read_text(encoding="utf-8"))
        # Only the prefixes this document defines: a citation in another document is no definition.
        ids.update(f"{prefix}-{number}" for prefix, number in CITED.findall(text) if DEFINED_IN[prefix] == document)
    return ids


def adr_numbers():
    return {int(match.group(1)) for path in (ROOT / "docs/adr").glob("adr-*.md")
            if (match := ADR_FILE.match(path.name))}


def unknown_citations(name, text, ids, adrs):
    found = []
    for number, line in enumerate(text.splitlines(), start=1):
        for prefix, digits in CITED.findall(line):
            if f"{prefix}-{digits}" not in ids:
                found.append(f"{name}:{number}: {prefix}-{digits} is not in {DEFINED_IN[prefix]}")
        for digits in ADR.findall(line):
            if int(digits) not in adrs:
                found.append(f"{name}:{number}: ADR-{digits} has no file in docs/adr")
    return found


class CitedIdTests(unittest.TestCase):
    def test_every_id_the_code_cites_is_in_its_document(self):
        ids, adrs = defined_ids(), adr_numbers()
        self.assertTrue(ids and adrs, "no IDs or ADRs found: the documents moved?")
        unknown = []
        for name in tracked_code():
            # A link Git tracks to a folder (`.claude/skills`) is a folder in the checkout, and
            # Windows refuses to open one as a file with PermissionError.
            if name == SELF or not (ROOT / name).is_file():
                continue
            try:
                text = (ROOT / name).read_text(encoding="utf-8")
            except UnicodeDecodeError:
                continue
            unknown.extend(unknown_citations(name, text, ids, adrs))
        self.assertEqual(unknown, [], "fix the ID in the comment, or say where the row went")

    def test_the_english_version_alone_defines_the_ids(self):
        text = "| RO-01 | one |\n\n---\n\n# Title（日本語版）\n\n| RO-02 | two |\n"
        self.assertEqual(english_version(text), "| RO-01 | one |\n")
        self.assertEqual(english_version("| RO-01 | one |\n"), "| RO-01 | one |\n")

    def test_a_citation_is_checked_by_its_prefix(self):
        ids, adrs = {"RO-01", "CT-98"}, {12}
        text = ("// RO-01 and CT-98 (ADR-012)\n// RO-02, CT-99 and ADR-999\n// ARR-01, SEC-02, RO-1, RO-012\n"
                "// 契約のCT-97、ADR-998参照\n")
        self.assertEqual(unknown_citations("a.rs", text, ids, adrs), [
            "a.rs:2: RO-02 is not in docs/spec/realtime-path.md",
            "a.rs:2: CT-99 is not in docs/spec/contracts.md",
            "a.rs:2: ADR-999 has no file in docs/adr",
            "a.rs:4: CT-97 is not in docs/spec/contracts.md",
            "a.rs:4: ADR-998 has no file in docs/adr",
        ])


if __name__ == "__main__":
    unittest.main()
