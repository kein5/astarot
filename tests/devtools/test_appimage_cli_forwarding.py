"""tools/appimage/AppRun: leading --cli forwards directly to usr/bin/astarot-cli (ADR-029)."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
APPRUN = ROOT / "tools/appimage/AppRun"


@unittest.skipUnless(sys.platform.startswith("linux"), "AppRun is a Linux bash launcher")
class AppRunCliForwardingTests(unittest.TestCase):
    def _make_appdir(self, root: Path) -> Path:
        appdir = root / "AppDir"
        (appdir / "usr/bin").mkdir(parents=True)
        shutil.copyfile(APPRUN, appdir / "AppRun")
        (appdir / "AppRun").chmod(0o755)

        # Mock CLI prints cwd, args, stdin, LD_LIBRARY_PATH, and exits with MOCK_EXIT if set.
        cli_script = appdir / "usr/bin/astarot-cli"
        cli_script.write_text(
            f"#!{sys.executable}\n"
            "import json, os, sys\n"
            "payload = {\n"
            "    'kind': 'cli',\n"
            "    'cwd': os.getcwd(),\n"
            "    'args': sys.argv[1:],\n"
            "    'stdin': sys.stdin.read(),\n"
            "    'ld': os.environ.get('LD_LIBRARY_PATH', ''),\n"
            "}\n"
            "print(json.dumps(payload))\n"
            "sys.exit(int(os.environ.get('MOCK_EXIT', '0')))\n",
            encoding="utf-8",
        )
        cli_script.chmod(0o755)

        gui_script = appdir / "AppRun.gui"
        gui_script.write_text(
            f"#!{sys.executable}\n"
            "import json, os, sys\n"
            "print(json.dumps({'kind': 'gui', 'cwd': os.getcwd(), 'args': sys.argv[1:]}))\n",
            encoding="utf-8",
        )
        gui_script.chmod(0o755)
        return appdir

    def test_leading_cli_flag_forwards_args_cwd_stdio_and_exit_code_without_gui_env(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            appdir = self._make_appdir(root)
            caller_cwd = root / "caller dir"
            caller_cwd.mkdir()
            env = dict(os.environ, LD_LIBRARY_PATH="/host/lib", MOCK_EXIT="5")

            res = subprocess.run(
                [
                    str(appdir / "AppRun"),
                    "--cli",
                    "--mode",
                    "live",
                    "plan",
                    "rm",
                    "id:2",
                    "--confirm-name",
                    "My Space Name",
                    "",
                ],
                cwd=caller_cwd,
                env=env,
                input="hello stdin",
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res.returncode, 5)
            data = json.loads(res.stdout)
            self.assertEqual(data["kind"], "cli")
            self.assertEqual(Path(data["cwd"]).resolve(), caller_cwd.resolve())
            self.assertEqual(
                data["args"],
                ["--mode", "live", "plan", "rm", "id:2", "--confirm-name", "My Space Name", ""],
            )
            self.assertEqual(data["stdin"], "hello stdin")
            # Host LD_LIBRARY_PATH was not rewritten with AppDir GUI libs.
            self.assertEqual(data["ld"], "/host/lib")

    def test_without_leading_cli_launches_gui_unchanged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            appdir = self._make_appdir(root)
            res = subprocess.run(
                [str(appdir / "AppRun"), "--enable-live-cli", "--cli"],
                cwd=root,
                capture_output=True,
                text=True,
                check=True,
            )
            data = json.loads(res.stdout)
            self.assertEqual(data["kind"], "gui")
            self.assertEqual(data["args"], ["--enable-live-cli", "--cli"])
            self.assertEqual(Path(data["cwd"]).resolve(), (appdir / "usr").resolve())


if __name__ == "__main__":
    unittest.main()
