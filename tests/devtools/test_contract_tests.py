"""Each contract of docs/spec/contracts.md is named by a test that checks it.

The Checked by column of contracts.md names, for each contract, the tests that check it, and
test_spec_named_tests.py checks that those files and names exist. But the tests did not say which
contract they keep: a test could be changed or deleted with no sign that a contract lost its
check.

A test that checks a contract names it in a comment just above it:

    // CT-21 (docs/spec/contracts.md): a stop cuts speech and its queue and keeps TTS on.

This checks that each contract in the English version of contracts.md is named in a test file,
unless its Checked by column says Manual and nothing else. A test file is a file under a tests/
folder, a tests.rs or *_tests.rs, a *.test.* or *.spec.* file, a test_*.py, or the part of a Rust
file after its first #[cfg(test)]. test_cited_ids.py checks the other way, that each ID a comment
cites is in contracts.md. Whether the test named really checks the contract is for review.

The two ways of naming have to agree as well. In both language versions, the Checked by column
lists each file whose tests name the contract, and a test file it lists names the contract.
"""
import re
import subprocess
import unittest
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[2]
CONTRACTS = "docs/spec/contracts.md"
# This file names contracts in its own tests.
SELF = Path(__file__).resolve().relative_to(ROOT).as_posix()

ROW = re.compile(r"^\| (CT-\d{2}) \|")
CITED = re.compile(r"\bCT-\d{2}\b")
CELL_SPLIT = re.compile(r"(?<!\\)\|")
JAPANESE_VERSION = re.compile(r"\n---\n+# [^\n]*（日本語版）")
TEST_FILE = re.compile(r"^(?:tests\.rs|.+_tests\.rs|.+\.(?:test|spec)\.[cm]?[jt]sx?|test_.+\.py)$")
MANUAL = "Manual"
RUST_TEST = re.compile(r"#\[(?:\w+::)?test\b")


def contracts(text):
    """{ID: its Checked by cell} for each row of the English version."""
    match = JAPANESE_VERSION.search(text)
    english = text[: match.start()] if match else text
    found = {}
    for line in english.splitlines():
        if ROW.match(line):
            cells = [cell.strip() for cell in CELL_SPLIT.split(line.strip()[1:-1])]
            found[cells[0]] = cells[-1]
    return found


def checked_by(text):
    """{ID: its Checked by cell} for each version of the page."""
    match = JAPANESE_VERSION.search(text)
    return (contracts(text[: match.start()]), contracts(text[match.start() + len("\n---\n"):])) if match else (contracts(text),)


def disagreements(cell, naming, files):
    """What a Checked by cell and the test files that name its contract say differently. `files`
    are the test files of the repository. A cell may give the end of a path."""
    spans = re.findall(r"`([^`]+)`", cell)
    listed = {name for name in files for span in spans if name == span or name.endswith("/" + span)}
    # The end of a path can fit several files, and then one of them is meant.
    unnamed = {span for span in spans
               if (fits := {name for name in files if name == span or name.endswith("/" + span)}) and not fits & naming}
    return [f"{name} names it and is not listed" for name in sorted(naming - listed)] + [
        f"{span} is listed and names it in no comment" for span in sorted(unnamed)]


def _test_part(name, text):
    """The part of a file that holds tests: all of a test file, the part of another Rust file
    after its first #[cfg(test)], and nothing of any other file."""
    path = PurePosixPath(name)
    if "tests" in path.parts[:-1] or TEST_FILE.match(path.name):
        return text
    if path.suffix == ".rs" and "#[cfg(test)]" in text:
        return text[text.index("#[cfg(test)]"):]
    return ""


def tracked_files():
    output = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True).stdout
    return [name for name in output.decode("utf-8").split("\0") if name]


def named_by_tests():
    """({ID: the test files that name it}, every file with a test)."""
    named, files = {}, set()
    for name in tracked_files():
        if name == SELF or not name.endswith((".rs", ".py", ".ts", ".tsx", ".js", ".mjs")):
            continue
        try:
            text = (ROOT / name).read_text(encoding="utf-8")
        except (UnicodeDecodeError, FileNotFoundError, IsADirectoryError):
            continue
        part = _test_part(name, text)
        if part and (not name.endswith(".rs") or RUST_TEST.search(part)):
            files.add(name)
        for identifier in CITED.findall(part):
            named.setdefault(identifier, set()).add(name)
    return named, files


class ContractTestsTests(unittest.TestCase):
    def test_every_contract_is_named_by_a_test(self):
        rows = contracts((ROOT / CONTRACTS).read_text(encoding="utf-8"))
        self.assertTrue(rows, f"no contracts found in {CONTRACTS}")
        named, _ = named_by_tests()
        missing = sorted(identifier for identifier, checked_by in rows.items()
                         if checked_by != MANUAL and identifier not in named)
        self.assertEqual(missing, [], "add a comment naming the contract above a test that checks it, "
                                      "or write Manual in its Checked by column if no test can")

    def test_the_checked_by_column_and_the_comments_name_the_same_files(self):
        named, files = named_by_tests()
        wrong = [f"{identifier} ({language}): {problem}"
                 for language, rows in zip(("English", "Japanese"), checked_by((ROOT / CONTRACTS).read_text(encoding="utf-8")), strict=True)
                 for identifier, cell in rows.items()
                 for problem in disagreements(cell, named.get(identifier, set()), files)]
        self.assertEqual(wrong, [], f"list the file in the Checked by column of {CONTRACTS}, or put the comment above the test that checks it")

    def test_a_column_that_disagrees_with_the_comments_is_told(self):
        files = {"native/a/tests/x.rs", "native/b/tests/x.rs", "native/a/tests/y.rs"}
        self.assertEqual(disagreements("`tests/x.rs`, `native/a/src/lib.rs` (`a_test`)", {"native/b/tests/x.rs"}, files), [])
        self.assertEqual(disagreements("`native/a/tests/x.rs`", {"native/a/tests/y.rs"}, files),
                         ["native/a/tests/y.rs names it and is not listed", "native/a/tests/x.rs is listed and names it in no comment"])

    def test_the_english_version_alone_lists_the_contracts(self):
        text = ("| ID | Contract | Basis | Checked by |\n|---|---|---|---|\n"
                "| CT-01 | One | Basis | `a.rs` |\n| CT-02 | Two \\| more | Basis | Manual |\n"
                "\n---\n\n# 契約（日本語版）\n\n| CT-03 | 三 | 根拠 | 手動 |\n")
        self.assertEqual(contracts(text), {"CT-01": "`a.rs`", "CT-02": MANUAL})

    def test_only_the_tests_of_a_file_count(self):
        cited = "// CT-01: checked here.\n"
        for name in ("native/core/tests/voice.rs", "native/audio-routing/src/voice_route/tests.rs",
                     "native/ops/src/downloads/manager_tests.rs", "src-ui/logics/a.test.ts",
                     "tests/integration/autoSave.spec.ts", "tools/text-gates/src/tests.rs",
                     "tests/voice/test_ocr_distribution.py"):
            with self.subTest(name=name):
                self.assertEqual(CITED.findall(_test_part(name, cited)), ["CT-01"])
        source = "// CT-02: the code.\nfn a() {}\n#[cfg(test)]\nmod tests {\n    // CT-03: its test.\n}\n"
        self.assertEqual(CITED.findall(_test_part("native/talk-ai/src/proxy/trust.rs", source)), ["CT-03"])
        for name in ("native/core/src/log.rs", "src-ui/logics/a.ts", "tools/dev.py", "docs/spec/contracts.md"):
            with self.subTest(name=name):
                self.assertEqual(_test_part(name, cited), "")


if __name__ == "__main__":
    unittest.main()
