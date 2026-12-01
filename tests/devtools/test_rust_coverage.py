"""tools/rust_coverage.py: the table it reports (decision 1 of #871: numbers, not a threshold), and
the profiles it leaves out of a crate's report when llvm-profdata cannot read them."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import rust_coverage as subject  # noqa: E402


def measured(lines, functions, regions, failed=False, profiles=(0, 0)):
    part = lambda covered, count: {"covered": covered, "count": count}  # noqa: E731
    return {"totals": {"lines": part(*lines), "functions": part(*functions), "regions": part(*regions)}, "tests_failed": failed,
            "profiles": profiles[1], "unreadable_profiles": profiles[0]}


class RustCoverageTableTests(unittest.TestCase):
    def test_each_crate_and_the_total_of_those_measured(self):
        text = subject.table({
            "native/ops": measured((90, 100), (9, 10), (45, 50)),
            "native/tts": measured((30, 100), (1, 10), (5, 50), failed=True),
            "native/audio-routing": {"error": "not measured (build or run failed)"},
        })
        rows = [line for line in text.splitlines() if line.startswith("| `") or line.startswith("| Total")]
        self.assertEqual(rows, [
            "| `ops` | 90.0% | 90.0% | 90.0% | 10 |  |",
            "| `tts` | 30.0% | 10.0% | 10.0% | 70 | a test failed |",
            "| `audio-routing` | — | — | — | — | not measured (build or run failed) |",
            "| Total | 60.0% | 50.0% | 50.0% | 80 | |",
        ])

    def test_left_out_profiles_are_noted_with_the_crates_numbers(self):
        text = subject.table({
            "native/core": measured((90, 100), (9, 10), (45, 50), profiles=(1, 195)),
            "native/tts": measured((30, 100), (1, 10), (5, 50), failed=True, profiles=(2, 9)),
            "native/ops": {"error": "not measured (none of 3 profiles readable)"},
        })
        rows = [line for line in text.splitlines() if line.startswith("| `")]
        self.assertEqual(rows, [
            "| `core` | 90.0% | 90.0% | 90.0% | 10 | 1 of 195 profiles unreadable, left out |",
            "| `tts` | 30.0% | 10.0% | 10.0% | 70 | a test failed; 2 of 9 profiles unreadable, left out |",
            "| `ops` | — | — | — | — | not measured (none of 3 profiles readable) |",
        ])

    def test_a_crate_without_code_counts_as_no_percentage(self):
        self.assertEqual(subject.percent({"covered": 0, "count": 0}), "—")

    def test_aggregate_sums_measured_crates_only(self):
        total = subject.aggregate({
            "native/ops": measured((90, 100), (9, 10), (45, 50)),
            "native/audio-routing": {"error": "not measured (build or run failed)"},
            "native/tts": measured((30, 100), (1, 10), (5, 50)),
        })
        self.assertEqual(total["lines"], {"covered": 120, "count": 200})

    def test_every_crate_of_the_development_cli_is_measured(self):
        # The same list check --scope rust tests, with the two crates CI added for #871.
        self.assertIn("native/ocr-runtime", subject.NATIVE_CRATES)
        self.assertIn("native/rvc-runtime", subject.NATIVE_CRATES)
        for crate in subject.NATIVE_CRATES:
            self.assertTrue((ROOT / crate / "Cargo.toml").is_file(), crate)


class RustCoverageProfileTests(unittest.TestCase):
    """measure() with cargo, cargo-llvm-cov and llvm-profdata stood in for."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.target, self.out = Path(folder.name) / "llvm-cov-target", Path(folder.name) / "out"
        self.target.mkdir()
        self.out.mkdir()
        self.where = {"target": self.target, "profdata": self.target / "astarot.profdata", "package": "astarot-ops"}
        self.calls = []

    def measure(self, written, test_exit=0):
        """Runs measure() on native/ops: the tests write `written` (name -> readable), the report
        sees what is left. An earlier run's profile and merge are there before."""
        (self.target / "earlier-1-2_0.profraw").write_bytes(b"x")
        self.where["profdata"].write_bytes(b"x")

        def cargo(*args):
            self.calls.append(args)
            if args[:1] == ("clean",):
                return subprocess.CompletedProcess(args, 0, "", "")
            if args[:2] == ("llvm-cov", "report"):
                left = sorted(path.name for path in self.target.glob("*.profraw"))
                self.reported = left
                totals = {kind: {"covered": 9, "count": 10} for kind in subject.KINDS}
                Path(args[args.index("--output-path") + 1]).write_text(json.dumps({"data": [{"totals": totals}]}), encoding="utf-8")
                return subprocess.CompletedProcess(args, 0, "", "")
            # The tests: the earlier profile and merge are gone by now.
            self.assertEqual(sorted(path.name for path in self.target.iterdir()), [])
            for name in written:
                (self.target / name).write_bytes(b"profile")
            return subprocess.CompletedProcess(args, test_exit, "test result: ok.", "")

        def readable(_profdata, path):
            return written[path.name]

        with patch.object(subject, "layout", return_value=self.where), patch.object(subject, "cargo", side_effect=cargo), \
                patch.object(subject, "llvm_profdata", return_value="llvm-profdata"), patch.object(subject, "readable", side_effect=readable):
            return subject.measure("native/ops", self.out)

    def test_an_unreadable_profile_is_left_out_and_counted(self):
        result = self.measure({"a-1-7_0.profraw": True, "a-2-9_0.profraw": False, "a-3-7_0.profraw": True})
        self.assertEqual((result["profiles"], result["unreadable_profiles"]), (3, 1))
        self.assertEqual(result["totals"]["lines"], {"covered": 9, "count": 10})
        self.assertEqual(self.reported, ["a-1-7_0.profraw", "a-3-7_0.profraw"])

    def test_the_crate_is_not_measured_only_when_no_profile_is_readable(self):
        result = self.measure({"a-1-7_0.profraw": False, "a-2-9_0.profraw": False})
        self.assertEqual(result, {"error": "not measured (none of 2 profiles readable)"})
        self.assertFalse([call for call in self.calls if call[:2] == ("llvm-cov", "report")])

    def test_the_tests_and_the_report_are_two_steps_after_cargo_llvm_covs_clean(self):
        self.measure({"a-1-7_0.profraw": True})
        self.assertEqual([call[:2] for call in self.calls], [("clean", "--package"), ("llvm-cov", "--locked"), ("llvm-cov", "report")])
        self.assertIn("--no-report", self.calls[1])
        self.assertIn("--ignore-run-fail", self.calls[1])
        self.assertIn("astarot-ops", self.calls[0])

    def test_a_failed_build_is_not_measured(self):
        self.assertEqual(self.measure({}, test_exit=101), {"error": "not measured (build or run failed)"})


if __name__ == "__main__":
    unittest.main()
