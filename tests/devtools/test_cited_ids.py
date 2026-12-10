"""The IDs that the code cites exist in the documents that define them.

Comments point to a row of the spec by its ID: an ordering assumption or a risky ordering of
docs/spec/realtime-path.md, a rule of docs/spec/atomicity.md or a row of the inventory it links,
a contract of docs/spec/contracts.md, an open issue of docs/spec/open-issues.md, or an ADR. When a
row is renumbered or removed, or a comment gets a number wrong, the comment sends the reader to
nothing, and nothing said so.

This reads every file git tracks outside Markdown and checks that each ID of these kinds is
written in the English version of its document (the version the Japanese one follows), and that
each ADR number has a file in docs/adr. A row moved to another table of its document, such as a
risky ordering moved to the past incidents, still counts. The inventory of read-decide-write flows
(RW, RV, RX) is a dated record in docs/records that docs/spec/atomicity.md links, and the spec says
that a comment naming one of its rows with the spec means that record, so those IDs are read from
the records the spec links. It checks only that the ID is there, not that the comment says what the
row says.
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
ATOMICITY = "docs/spec/atomicity.md"
# The rows of the inventory, which the spec of atomicity links as dated records instead of keeping.
INVENTORY = ("RW", "RV", "RX")
INVENTORY_LINK = re.compile(r"\]\(\.\./records/(atomicity-inventory-[0-9-]+\.md)[)#]")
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


def defining_documents():
    """Each document that defines IDs, with the prefixes it defines."""
    found = {}
    for prefix, document in DEFINED_IN.items():
        found.setdefault(document, set()).add(prefix)
    found[ATOMICITY] -= set(INVENTORY)
    spec = english_version((ROOT / ATOMICITY).read_text(encoding="utf-8"))
    for name in INVENTORY_LINK.findall(spec):
        found.setdefault(f"docs/records/{name}", set()).update(INVENTORY)
    return found


def defined_ids():
    ids = set()
    for document, prefixes in defining_documents().items():
        text = english_version((ROOT / document).read_text(encoding="utf-8"))
        # Only the prefixes this document defines: a citation in another document is no definition.
        ids.update(f"{prefix}-{number}" for prefix, number in CITED.findall(text) if prefix in prefixes)
    return ids


def where_defined(prefix):
    return f"the inventory {ATOMICITY} links" if prefix in INVENTORY else DEFINED_IN[prefix]


def adr_numbers():
    return {int(match.group(1)) for path in (ROOT / "docs/adr").glob("adr-*.md")
            if (match := ADR_FILE.match(path.name))}


def unknown_citations(name, text, ids, adrs):
    found = []
    for number, line in enumerate(text.splitlines(), start=1):
        for prefix, digits in CITED.findall(line):
            if f"{prefix}-{digits}" not in ids:
                found.append(f"{name}:{number}: {prefix}-{digits} is not in {where_defined(prefix)}")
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
        ids, adrs = {"RO-01", "CT-30"}, {12}
        text = ("// RO-01 and CT-30 (ADR-012)\n// RO-02, CT-31 and ADR-999\n// ARR-01, SEC-02, RO-1, RO-012\n"
                "// 契約のCT-32、ADR-998参照\n")
        self.assertEqual(unknown_citations("a.rs", text, ids, adrs), [
            "a.rs:2: RO-02 is not in docs/spec/realtime-path.md",
            "a.rs:2: CT-31 is not in docs/spec/contracts.md",
            "a.rs:2: ADR-999 has no file in docs/adr",
            "a.rs:4: CT-32 is not in docs/spec/contracts.md",
            "a.rs:4: ADR-998 has no file in docs/adr",
        ])

    def test_the_inventory_rows_are_read_from_the_records_the_spec_links(self):
        documents = defining_documents()
        records = [name for name, prefixes in documents.items() if name.startswith("docs/records/")]
        self.assertTrue(records, f"{ATOMICITY} links no inventory record")
        for name in records:
            self.assertTrue((ROOT / name).is_file(), name)
            self.assertEqual(documents[name], set(INVENTORY))
        # The spec keeps its rules, and a row it names in passing is no definition.
        self.assertEqual(documents[ATOMICITY], {"AR", "AE"})
        text = ("the [inventory](../records/atomicity-inventory-2026-12-10.md) and "
                "([棚卸し](../records/atomicity-inventory-2027-01-02.md#x))")
        self.assertEqual(INVENTORY_LINK.findall(text),
                         ["atomicity-inventory-2026-12-10.md", "atomicity-inventory-2027-01-02.md"])

    def test_a_missing_inventory_row_names_the_records(self):
        self.assertEqual(unknown_citations("a.rs", "// RV-01 and RV-02\n", {"RV-01"}, set()),
                         ["a.rs:1: RV-02 is not in the inventory docs/spec/atomicity.md links"])


if __name__ == "__main__":
    unittest.main()
