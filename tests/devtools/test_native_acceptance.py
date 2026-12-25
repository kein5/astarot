"""tools/native_acceptance.py decides what to run from the build and the flags at hand."""
from pathlib import Path
from types import SimpleNamespace
import shutil
import subprocess
import sys
import unittest
from unittest.mock import patch
import tempfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import native_acceptance as subject  # noqa: E402

# The plan writes paths into the environment as the OS spells them.
IMAGE, COPY, DEV = Path("/candidates/app.AppImage"), Path("/out/candidate.AppImage"), Path("/dev/astarot")


def args(**changes):
    values = dict(appimage=IMAGE, app=None, copy=COPY, only=None)
    values.update(changes)
    return SimpleNamespace(**values)


def by_name(rows):
    return {name: (tests, env, reason) for name, tests, env, reason in rows}


class NativeAcceptancePlanTests(unittest.TestCase):
    def test_a_packaged_build_runs_the_image_itself(self):
        rows = by_name(subject.plan(args()))
        self.assertEqual(set(rows), {"appimage", "ui", "plugins"})
        self.assertIn("::test_appimage_cpui_app_starts_and_draws_its_window", rows["appimage"][0][0])
        self.assertEqual(rows["ui"][0], ["tests/platform/test_cpui_settings.py"])
        self.assertEqual(rows["plugins"][0], ["tests/platform/test_cpui_plugins.py"])
        self.assertEqual(rows["appimage"][1]["ASTAROT_TEST_APPIMAGE"], str(IMAGE))
        self.assertEqual(rows["ui"][1]["ASTAROT_TEST_APP"], str(COPY))
        self.assertEqual(rows["ui"][1]["APPIMAGE_EXTRACT_AND_RUN"], "1")
        self.assertEqual(rows["plugins"][1]["ASTAROT_TEST_APP"], str(COPY))
        self.assertEqual(rows["plugins"][1]["APPIMAGE_EXTRACT_AND_RUN"], "1")
        for _, env, reason in rows.values():
            self.assertIsNone(reason)
            self.assertEqual(env["ASTAROT_TEST_CPUI_GUI"], "1")

    def test_a_development_build_is_not_treated_as_an_image(self):
        rows = by_name(subject.plan(args(appimage=None, app=DEV, copy=None)))
        self.assertEqual(rows["appimage"][2], "needs --appimage")
        self.assertIsNone(rows["ui"][2])
        self.assertIsNone(rows["plugins"][2])
        self.assertEqual(rows["ui"][1]["ASTAROT_TEST_APP"], str(DEV))
        self.assertEqual(rows["plugins"][1]["ASTAROT_TEST_APP"], str(DEV))
        self.assertNotIn("ASTAROT_TEST_APPIMAGE", rows["ui"][1])
        self.assertNotIn("APPIMAGE_EXTRACT_AND_RUN", rows["ui"][1])
        self.assertNotIn("ASTAROT_TEST_APPIMAGE", rows["plugins"][1])
        self.assertNotIn("APPIMAGE_EXTRACT_AND_RUN", rows["plugins"][1])

    def test_skips_and_absent_reports_do_not_pass_cpui_acceptance(self):
        with tempfile.TemporaryDirectory() as output, patch.object(subject.subprocess, "check_output", return_value=""), \
                patch.object(subject, "run_cpui", return_value=0):
            options = args(output=Path(output), python=sys.executable, timeout=5)
            for tally in (None, (0, 0, 1), (1, 0, 1)):
                with self.subTest(tally=tally), patch.object(subject, "counts", return_value=tally):
                    self.assertNotEqual(subject.run_group(options, "ui", [], {})[0], 0)

    @unittest.skipUnless(sys.platform == "linux" and all(shutil.which(tool) for tool in ("Xvfb", "xvfb-run", "xauth")),
                         "needs Xvfb with xvfb-run and xauth")
    def test_timeout_releases_xvfb_and_its_display_lock(self):
        # Force -a: servers using -displayfd may not create a lock at all.
        with tempfile.TemporaryDirectory() as output, patch.object(subject.subprocess, "check_output", return_value=""):
            root = Path(output)
            probe = root / "probe"
            probe.write_text(
                '#!/bin/sh\n'
                'lock=/tmp/.X${DISPLAY#:}-lock\n'
                'echo "$lock $(cat "$lock")"\n'
                'exec sleep 30\n', encoding="utf-8")
            probe.chmod(0o755)
            options = args(output=root, python=probe, timeout=8)
            with self.assertRaises(subprocess.TimeoutExpired):
                subject.run_group(options, "ui", [], {})
            log = (root / "ui/pytest.log").read_text(encoding="utf-8")
            lock, pid = log.strip().split()
            self.assertTrue(pid.isdecimal(), log)
            self.assertFalse(Path(lock).exists(), log)
            self.assertFalse(Path("/proc", pid).exists(), log)

    def test_only_limits_the_run_and_every_test_file_exists(self):
        rows = subject.plan(args(only=["ui"]))
        self.assertEqual([name for name, *_ in rows], ["ui"])
        for tests, *_ in subject.groups().values():
            for test in tests:
                self.assertTrue((ROOT / "tests/platform" / test.split("::")[0]).is_file(), test)


if __name__ == "__main__":
    unittest.main()
