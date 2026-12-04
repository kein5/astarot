"""The `rust` row of the scopes table in docs/development.md, in English and in Japanese, names
every crate of tools/dev.py's NATIVE_CRATES, whose tests that scope runs. native/voicevox was
added to the list but not to the rows, so the document said less than the check did."""
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import dev  # noqa: E402

ROW = re.compile(r"^\| `rust` \|.*$", re.MULTILINE)


def rust_rows():
    """The rows of the check scopes table for `rust`, the English one then the Japanese one: those
    that run cargo-nextest. The setup table has a `rust` row of its own, which fetches."""
    rows = ROW.findall((ROOT / "docs/development.md").read_text(encoding="utf-8"))
    return [row for row in rows if "cargo nextest run" in row]


class DevelopmentDocCrateTests(unittest.TestCase):
    def test_each_version_of_the_rust_row_names_every_native_crate(self):
        rows = rust_rows()
        self.assertEqual(len(rows), 2, "one `rust` row in each language")
        for row in rows:
            named = set(re.findall(r"`(native/[\w-]+)`", row))
            self.assertEqual(sorted(set(dev.NATIVE_CRATES) - named), [], row[:80])


if __name__ == "__main__":
    unittest.main()
