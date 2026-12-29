"""Every crate of tools/dev.py's NATIVE_CRATES has its tests run by the main CI, voice-tests.yml
(decision 14 of #1541). The CI names the crates one by one, apart from that list, and
native/audio-routing's own tests ran in no job that could fail: only the ignored tests of three
of its files did. Read without a YAML library, as the tooling tests use the standard library
only."""
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import dev  # noqa: E402

COMMAND = re.compile(r"cargo (?:test|nextest run) (?P<options>[^\n']*?--manifest-path (?P<crate>[\w/-]+)/Cargo\.toml[^\n']*)")


def _tested_crates():
    """The crates whose default tests a command of voice-tests.yml runs: a cargo test or nextest
    run that picks no single test file and runs more than the ignored tests."""
    text = (ROOT / ".github/workflows/voice-tests.yml").read_text(encoding="utf-8")
    crates = set()
    for match in COMMAND.finditer(text):
        options = match.group("options")
        if re.search(r"(^|\s)--(test|lib|bin)\b", options) or "--ignored" in options:
            continue
        crates.add(match.group("crate"))
    return crates


class CiRustCrateTests(unittest.TestCase):
    def test_the_main_ci_runs_the_tests_of_every_native_crate(self):
        missing = sorted(set(dev.NATIVE_CRATES) - _tested_crates())
        self.assertEqual(missing, [], "add a cargo test of these crates to voice-tests.yml")


if __name__ == "__main__":
    unittest.main()
