"""Run the native GUI acceptance tests against a built app.

    python tools/native_acceptance.py --appimage path/to/ASTAROT.AppImage
    python tools/native_acceptance.py --app target/debug/astarot-app --only ui

The groups run on a private Xvfb display. Install xvfb-run, xauth, xdotool, ImageMagick,
Tesseract with English data and python-xlib in addition to the headless test environment.
The ui group changes a theme in an isolated home and checks it after reopening the app.

The groups of the Tauri app (0.8.x), which used tauri-driver, a KDE desktop and two local VRChat
clients, went when 0.8.x stopped being maintained. The speech route is checked by the core on a
private PipeWire graph (native/core/tests/spoken_route_live.rs, in CI).
"""
import argparse
import contextlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
PLATFORM = "tests/platform/"


def groups():
    """name -> (tests, extra environment, kind). kind: "any" or "packaged"."""
    return {
        "appimage": (["test_appimage.py::test_appimage_cpui_app_starts_and_draws_its_window"],
                     {"ASTAROT_TEST_APPIMAGE_FUSE": "1"}, "packaged"),
        "ui": (["test_cpui_settings.py"], {}, "any"),
        "plugins": (["test_cpui_plugins.py"], {}, "any"),
    }


def plan(args):
    """[(name, tests, environment, skip reason or None)] for the chosen build. Pure: it starts nothing."""
    packaged = bool(args.appimage)
    rows = []
    for name, (tests, extra, kind) in groups().items():
        if args.only and name not in args.only:
            continue
        reason = "needs --appimage" if kind == "packaged" and not packaged else None
        env = {"ASTAROT_TEST_CPUI_GUI": "1", "ASTAROT_TEST_XVFB": "1", **extra}
        if name == "appimage":
            env["ASTAROT_TEST_APPIMAGE"] = str(args.appimage)
        else:
            env["ASTAROT_TEST_APP"] = str(args.copy if packaged else args.app)
            if packaged:
                env.update(ASTAROT_TEST_APPIMAGE="1", APPIMAGE_EXTRACT_AND_RUN="1")
        rows.append((name, [PLATFORM + test for test in tests], env, reason))
    return rows


def counts(report):
    """(passed, failed, skipped) from a JUnit report, or None if pytest did not get that far."""
    try:
        suite = ET.parse(report).getroot()
    except (OSError, ET.ParseError):
        return None
    suite = suite if suite.tag == "testsuite" else suite.find("testsuite")
    tests, failed, skipped = (int(suite.get(key, 0)) for key in ("tests", "failures", "skipped"))
    failed += int(suite.get("errors", 0))
    return tests - failed - skipped, failed, skipped


def run_cpui(command, *, timeout, **kwargs):
    """Keep xvfb-run, its server and pytest in a group owned by this run."""
    with subprocess.Popen(command, start_new_session=True, **kwargs) as process:
        try:
            return process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            # Killing the wrapper alone strands Xvfb. Give the server time to remove
            # its display lock even if the wrapper exits before its children.
            with contextlib.suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGTERM)
                deadline = time.monotonic() + 5
                while time.monotonic() < deadline:
                    process.poll()
                    os.killpg(process.pid, 0)
                    time.sleep(.05)
                os.killpg(process.pid, signal.SIGKILL)
            raise


def run_group(args, name, tests, env):
    out = args.output / name
    out.mkdir(parents=True, exist_ok=True)
    report = out / "junit.xml"
    # Prefer server-assigned displays. Older xvfb-run versions only scan lock files.
    help_text = subprocess.check_output(["xvfb-run", "--help"], text=True, stderr=subprocess.STDOUT, timeout=5)
    auto = "--auto-display" if "--auto-display" in help_text else "-a"
    command = ["xvfb-run", auto, "-s", "-screen 0 1280x900x24", str(args.python), "-m", "pytest",
               "-c", "tests/voice/pytest.ini", *tests, "-q", "-rs", "--tb=short", f"--basetemp={out / 'tmp'}",
               f"--junitxml={report}"]
    with (out / "pytest.log").open("w", encoding="utf-8") as log:
        code = run_cpui(command, cwd=ROOT, env={**os.environ, **env}, stdout=log, stderr=subprocess.STDOUT,
                        timeout=args.timeout)
    tally = counts(report)
    if not tally or not tally[0] or tally[2]:
        # A skipped GUI test (including a missing display) is not acceptance.
        code = 1
    return code, tally


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    build = parser.add_mutually_exclusive_group(required=True)
    build.add_argument("--appimage", type=Path, help="a candidate or published AppImage")
    build.add_argument("--app", type=Path, help="a built executable")
    parser.add_argument("--only", action="append", choices=sorted(groups()), help="run only this group (repeatable)")
    parser.add_argument("--output", type=Path, default=ROOT / "build/native-acceptance")
    parser.add_argument("--python", type=Path, default=Path(sys.executable), help="the Python that runs pytest (default: this one)")
    parser.add_argument("--timeout", type=int, default=1800, help="seconds for one group")
    args = parser.parse_args(argv)
    if not shutil.which("xvfb-run"):
        parser.error("install xvfb-run for the CPUI tests")
    args.output = args.output.absolute()
    build = (args.appimage or args.app).resolve()
    if not build.is_file():
        parser.error(f"not found: {build}")
    args.appimage, args.app = (build, None) if args.appimage else (None, build)
    shutil.rmtree(args.output, ignore_errors=True)
    args.output.mkdir(parents=True)
    args.copy = None
    if args.appimage:
        # The other groups run the image directly; keep the candidate itself read-only and untouched.
        args.copy = args.output / "candidate.AppImage"
        shutil.copyfile(args.appimage, args.copy)
        args.copy.chmod(0o755)

    results, failed = [], False
    rows = plan(args)
    for name, tests, env, reason in rows:
        if reason:
            results.append({"group": name, "result": "skipped", "reason": reason})
            print(f"{name:10} skipped  {reason}", flush=True)
            continue
        started = time.monotonic()
        try:
            code, tally = run_group(args, name, tests, env)
        except subprocess.TimeoutExpired:
            code, tally = 1, None
        row = {"group": name, "result": "passed" if code == 0 else "failed", "seconds": round(time.monotonic() - started),
               "log": str(args.output / name / "pytest.log")}
        if tally:
            row.update(passed=tally[0], failed=tally[1], skipped=tally[2])
        failed |= code != 0
        results.append(row)
        detail = f"{tally[0]} passed, {tally[1]} failed, {tally[2]} skipped" if tally else "no report (see the log)"
        print(f"{name:10} {row['result']:8} {detail}  {row['seconds']} s", flush=True)
    summary = {"build": str(build), "packaged": bool(args.appimage), "groups": results}
    (args.output / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(f"report: {args.output / 'summary.json'}")
    if all(row["result"] == "skipped" for row in results):
        return 1
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
