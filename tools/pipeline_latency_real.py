"""Measures the voice pipeline on real models and sends the result to Bencher (#738).

docs/internals/pipeline-latency-tracking.md ("Real-model values") describes the hand measurement
that follows #556's target: native/core/examples/pipeline_latency.rs on the maintainer's PCs,
sent to the Bencher branch `real-models` with one testbed for each PC. This tool runs that
procedure in two steps:

- `measure` checks the inputs and the models against their SHA-256 and the Bencher CLI against
  the version CI uses, fetches the speech.cpp and ONNX Runtime this commit pins, builds
  pipeline_latency, measures, checks the result (how many utterances were counted, how busy the
  PC was) and shows what would be sent with `bencher run --dry-run`. It needs no key and sends
  nothing.
- `send` checks a measurement again, asks for the Bencher key without showing it and sends the
  measurement once, to Bencher Cloud whatever the shell sets. The key goes to `bencher` in its
  environment only: never in an argument, a file or the output. What it sends is a copy of the
  results it checked, taken before the key is asked for.

  python tools/pipeline_latency_real.py measure --testbed <os>-<cpu>-<gpu> --device <speech.cpp device> \
      --clips <folder of clip0.wav to clip6.wav and texts.txt> --models <folder with the models> \
      [--runs 10] [--out build/pipeline-latency] [--bencher <bencher executable>]
  python tools/pipeline_latency_real.py send <folder that measure wrote>

`--models` is searched with its subfolders, so the `downloaded_models` folder next to the app's
config.json can be given as it is. The models' SHA-256 come from the catalogs of this checkout,
and the inputs' from INPUTS below.
"""
from __future__ import annotations

import argparse
import datetime
import getpass
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

PROJECT = "astarot"
BRANCH = "real-models"
# Given as an argument, so a BENCHER_HOST in the shell cannot send the key elsewhere.
HOST = "https://api.bencher.dev"
# What the shell may hold for the Bencher CLI; the tool passes neither a key nor a host of its own.
BENCHER_VARIABLES = ("BENCHER_API_KEY", "BENCHER_API_TOKEN", "BENCHER_HOST")
# CI's testbeds (pipeline-latency.yml): a hand measurement sent under one would mix with CI's.
CI_TESTBEDS = ("ubuntu-latest", "windows-latest")
# `<os>-<cpu>-<gpu>`, lower case: the Bencher project is public, so no host names.
TESTBED = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+){2,}")
# The seven clips and their expected text. They are not in the repository; the maintainer
# copies them to each PC. The document lists the same values.
INPUTS = {
    "clip0.wav": "311b8c48cc5a1879e17483e8e528105c4a48a274c288d3bdda79dbed6e026f81",
    "clip1.wav": "0c854d1dfa74d4683bb1707d6a6ab501016782aaee68ccc097a39fd1e0852cbf",
    "clip2.wav": "8e73a92dbe19b63e7655b69ba3658ff07f15f56ffbc7c1f6bc5dc7da1063b01d",
    "clip3.wav": "1edb5214b04a7491b43c1c548e081618e2cb6cf80271ee5fb5952ef7fd487aae",
    "clip4.wav": "bd7e8d909097e43e53ac0f5f3e87dcf33fcd6ada82f077a21e0e66b5e7ab9912",
    "clip5.wav": "34822f755f988456461ffa722664daffdd8229307eac7a50c2cd166846899821",
    "clip6.wav": "e64d770924f2fad354e114032977abd3ef0204e20f276d2e52ff8e80986c300e",
    "texts.txt": "dc39540143ace64b680bdaa0331b7706c487f5226bffcf41396dc71ff88331eb",
}
# The speech.cpp models, by file name in native/ops/data/speechcpp_models.json.
SPEECH_MODELS = {
    "asr": "Qwen3-ASR-0.6B-Q8_0.gguf",
    "vad": "silero-vad-309K-v6.2-F32.gguf",
    "tts": "Qwen3-TTS-12Hz-0.6B-CustomVoice-Q8_0.gguf",
}
# The translation model, by id in native/ops/data/translation_models.json.
TRANSLATION_MODEL = "m2m100-418m-onnx-int8"
# What pipeline_latency's --bmf writes.
BENCHMARKS = (
    "pipeline: end of speech to audible speech",
    "pipeline: end of speech to chatbox",
    "pipeline: end of speech to final",
    "pipeline: translation",
)
MEASURES = ("latency-p50", "latency-p95")
# A quiet PC, as #556's target is judged: native/core/tests/machine_load.rs has the same lines.
QUIET_LOAD_AVERAGE = 1.0
QUIET_CPU_USAGE = 10.0
# p95 is the nearest rank: from 20 utterances on, the slowest one alone does not decide it.
MIN_COUNTED = 20
RUNS = 10
MEASUREMENT = "measurement.json"
# Exists from just before the key is asked for until the send is recorded. It is removed without
# a send only when no key was entered; after a failed or interrupted send it stays until the
# maintainer has looked on Bencher.
LOCK = "send.lock"


class ToolError(Exception):
    """A check that failed before anything was measured or sent."""


# ---------------------------------------------------------------------------------------------
# Checks that need no PC


def check_testbed(name):
    if name in CI_TESTBEDS:
        raise ToolError(f"{name} is a CI testbed: a hand measurement would mix with CI's values")
    if not TESTBED.fullmatch(name):
        raise ToolError(f"{name!r} is not a testbed name of the form <os>-<cpu>-<gpu> in lower case "
                        "(for example cachyos-9950x3d-rtx4080super)")


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def check_inputs(folder):
    """The problems with the clips in `folder`; empty when every one is there unchanged and no
    other WAVE file is: pipeline_latency plays every `.wav` in the folder."""
    problems = []
    if Path(folder).is_dir():
        for path in sorted(Path(folder).iterdir()):
            if path.suffix.lower() == ".wav" and path.name not in INPUTS:
                problems.append(f"{path.name} in {folder} is not one of the shared inputs and would be played too")
    for name, expected in INPUTS.items():
        path = Path(folder) / name
        if not path.is_file():
            problems.append(f"{name} is missing from {folder}")
        elif sha256(path) != expected:
            problems.append(f"{name} in {folder} is not the shared input (SHA-256 differs)")
    return problems


def catalog_models(root=ROOT):
    """The models of the measurement as this checkout's catalogs pin them: for each speech.cpp
    model its file, size and SHA-256, and for the translation its id, revision and files."""
    speech = json.loads((root / "native/ops/data/speechcpp_models.json").read_text(encoding="utf-8"))
    files = {entry["file"]: entry for model in speech["models"] for entry in model["files"]}
    found = {}
    for role, name in SPEECH_MODELS.items():
        if name not in files:
            raise ToolError(f"{name} is not in native/ops/data/speechcpp_models.json")
        found[role] = {"file": name, "size": files[name]["size"], "sha256": files[name]["sha256"]}
    translation = json.loads((root / "native/ops/data/translation_models.json").read_text(encoding="utf-8"))
    model = next((m for m in translation["models"] if m["id"] == TRANSLATION_MODEL), None)
    if model is None:
        raise ToolError(f"{TRANSLATION_MODEL} is not in native/ops/data/translation_models.json")
    found["translation"] = {"id": model["id"], "revision": model["revision"],
                            "files": {a["filename"]: a["sha256"] for a in model["artifacts"]}}
    return found


def find_models(folder, catalog):
    """The paths of the models under `folder` that match `catalog`, and the problems.

    A file is taken only when its SHA-256 is the catalog's; the translation model is the folder
    whose files all are.
    """
    folder = Path(folder)
    paths, problems = {}, []
    for role in SPEECH_MODELS:
        entry = catalog[role]
        candidates = sorted(folder.rglob(entry["file"]))
        match = next((path for path in candidates
                      if path.is_file() and path.stat().st_size == entry["size"] and sha256(path) == entry["sha256"]), None)
        if match:
            paths[role] = match
        elif candidates:
            problems.append(f"{entry['file']} under {folder} is not the version the catalog pins (SHA-256 differs)")
        else:
            problems.append(f"{entry['file']} is not under {folder}")
    files = catalog["translation"]["files"]
    manifests = sorted(path for path in folder.rglob("manifest.json") if path.is_file() and sha256(path) == files["manifest.json"])
    match = next((path.parent for path in manifests
                  if all((path.parent / name).is_file() and sha256(path.parent / name) == digest for name, digest in files.items())), None)
    if match:
        paths["translation"] = match
    elif manifests:
        problems.append(f"the files of {TRANSLATION_MODEL} under {folder} are not the ones the catalog pins")
    else:
        problems.append(f"{TRANSLATION_MODEL} (revision {catalog['translation']['revision'][:8]}) is not under {folder}")
    return paths, problems


def pinned_bencher_version(root=ROOT):
    """The Bencher CLI version CI uses: the comment of bencherdev/bencher in pipeline-latency.yml."""
    text = (root / ".github/workflows/pipeline-latency.yml").read_text(encoding="utf-8")
    match = re.search(r"uses:\s*bencherdev/bencher@[0-9a-f]{40}\s*#\s*v(\d+\.\d+\.\d+)", text)
    if not match:
        raise ToolError("pipeline-latency.yml names no bencherdev/bencher version")
    return match.group(1)


def read_summary(results):
    """The summary line pipeline_latency appends to its --out file (the last one)."""
    summary = None
    for line in Path(results).read_text(encoding="utf-8").splitlines():
        if line.strip():
            row = json.loads(line)
            if row.get("summary") is True:
                summary = row
    if summary is None:
        raise ToolError(f"{results} has no summary: the measurement did not finish")
    return summary


def check_bmf(bmf):
    """The problems with a --bmf file: it must hold every benchmark with both measures."""
    problems = []
    if not isinstance(bmf, dict) or set(bmf) != set(BENCHMARKS):
        return [f"the benchmarks are {sorted(bmf) if isinstance(bmf, dict) else bmf!r}, not {sorted(BENCHMARKS)}"]
    for name in BENCHMARKS:
        measures = bmf[name]
        if not isinstance(measures, dict) or set(measures) != set(MEASURES):
            problems.append(f"{name} has {sorted(measures) if isinstance(measures, dict) else measures!r}, not {list(MEASURES)}")
            continue
        for measure in MEASURES:
            value = measures[measure].get("value") if isinstance(measures[measure], dict) else None
            if not isinstance(value, (int, float)) or isinstance(value, bool) or value < 0:
                problems.append(f"{name} {measure} has no value")
    return problems


def judge(summary, platform):
    """The reasons a measurement is not one to send: too few utterances counted or a busy PC."""
    problems = []
    counted = (summary.get("speech_after_end_ms") or {}).get("n", 0)
    if counted < MIN_COUNTED:
        problems.append(f"{counted} utterances were counted; {MIN_COUNTED} or more are needed (measure with --runs {RUNS})")
    if platform == "linux":
        readings = summary.get("load_average") or {}
        for moment in ("start", "end"):
            reading = readings.get(moment)
            if not reading:
                problems.append(f"the load average at the {moment} was not read")
            elif reading[0] > QUIET_LOAD_AVERAGE:
                problems.append(f"the load average at the {moment} was {reading[0]:g}, above {QUIET_LOAD_AVERAGE:g}")
    elif platform == "windows":
        readings = summary.get("cpu_usage") or {}
        for moment in ("start", "end"):
            reading = readings.get(moment)
            if reading is None:
                problems.append(f"the CPU usage at the {moment} was not read")
            elif reading > QUIET_CPU_USAGE:
                problems.append(f"the CPU usage at the {moment} was {reading:g}%, above {QUIET_CPU_USAGE:g}%")
    else:
        problems.append(f"measurements are judged on Linux and Windows only, not {platform}")
    return problems


def bencher_command(bencher, measurement, bmf_path, dry_run):
    """`bencher run` for a measurement. The key is never an argument: `send` passes it in the
    environment only."""
    command = [str(bencher), "run", "--host", HOST, "--project", PROJECT, "--branch", BRANCH,
               "--hash", measurement["commit"], "--testbed", measurement["testbed"],
               "--adapter", "json", "--file", str(bmf_path)]
    return command + ["--dry-run"] if dry_run else command


def bencher_environment(environment, key=None):
    """The environment for `bencher`: none of the shell's Bencher keys, tokens or hosts, and the
    key entered for this send only when there is one. Without a key nothing can be sent."""
    kept = {name: value for name, value in environment.items() if name not in BENCHER_VARIABLES}
    return dict(kept, BENCHER_API_KEY=key) if key else kept


def problems_of(measurement, bmf):
    """Every reason not to send a measurement that `measure` wrote."""
    problems = judge(measurement["summary"], measurement["platform"]) + check_bmf(bmf)
    if not measurement.get("clean"):
        problems.append("the checkout had changes that are not in the commit")
    if not measurement.get("on_default_branch", measurement.get("on_develop")):
        problems.append(f"commit {measurement['commit'][:9]} is not on the default branch")
    if measurement.get("sent_at"):
        problems.append(f"it was already sent at {measurement['sent_at']}")
    return problems


# ---------------------------------------------------------------------------------------------
# The PC


def current_platform():
    if sys.platform.startswith("linux"):
        return "linux"
    if sys.platform == "win32":
        return "windows"
    return sys.platform


def git(root, *args):
    return subprocess.run(["git", "-C", str(root), *args], check=True, capture_output=True, text=True).stdout.strip()


def default_branch_refs(root):
    """Full remote-tracking ref names advertised by any remote's HEAD (e.g. {'refs/remotes/origin/main'})."""
    refs = git(root, "for-each-ref", "--format=%(symref)", "refs/remotes/*/HEAD").splitlines()
    targets = {ref.strip() for ref in refs if ref.strip().startswith("refs/remotes/")}
    if not targets:
        raise ToolError(
            "cannot determine the remote default branch from refs/remotes/*/HEAD; "
            "run `git remote set-head origin -a` first"
        )
    return targets


def on_default_branch(root, commit):
    """Whether any remote's default branch contains the commit (matching the full remote ref)."""
    targets = default_branch_refs(root)
    branches = {line.strip() for line in git(root, "branch", "-r", "--format=%(refname)", "--contains", commit).splitlines()}
    return bool(targets & branches)


def bencher_version(bencher):
    output = subprocess.run([str(bencher), "--version"], check=True, capture_output=True, text=True).stdout
    match = re.search(r"(\d+\.\d+\.\d+)", output)
    if not match:
        raise ToolError(f"`{bencher} --version` printed no version: {output.strip()!r}")
    return match.group(1)


def find_bencher(given):
    path = shutil.which(given) if given else shutil.which("bencher")
    if not path:
        raise ToolError("the Bencher CLI was not found: put it on the PATH as `bencher` or give --bencher")
    return Path(path)


def run(command, **options):
    print("$ " + " ".join(str(part) for part in command), flush=True)
    return subprocess.run([str(part) for part in command], **options)


def target_directory(root):
    metadata = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps",
                               "--manifest-path", str(root / "native/core/Cargo.toml")],
                              check=True, capture_output=True, text=True).stdout
    return Path(json.loads(metadata)["target_directory"])


def measure_into(command, environment, log):
    """Runs pipeline_latency, showing its stderr and keeping it in `log`."""
    print("$ " + " ".join(str(part) for part in command), flush=True)
    with open(log, "w", encoding="utf-8") as kept:
        process = subprocess.Popen([str(part) for part in command], env=environment, stderr=subprocess.PIPE,
                                   text=True, encoding="utf-8", errors="replace")
        for line in process.stderr:
            sys.stderr.write(line)
            kept.write(line)
        return process.wait()


def report(measurement, bmf, problems):
    summary = measurement["summary"]
    print(f"\ntestbed {measurement['testbed']}, commit {measurement['commit'][:9]}, device {measurement['device']} "
          f"({measurement['device_description']}), runs {measurement['runs']}")
    print(f"counted {(summary.get('speech_after_end_ms') or {}).get('n', 0)} of {summary.get('clips')} clips, "
          f"split {summary.get('split_utterances')}, load average {summary.get('load_average')}, "
          f"CPU usage {summary.get('cpu_usage')}")
    for name in BENCHMARKS:
        values = bmf.get(name, {}) if isinstance(bmf, dict) else {}
        print(f"  {name}: " + ", ".join(f"{m} {values.get(m, {}).get('value')} ms" for m in MEASURES))
    if problems:
        print("\nNot to be sent:\n" + "\n".join(f"- {problem}" for problem in problems))


# ---------------------------------------------------------------------------------------------
# Commands


def measure(args, root=ROOT):
    check_testbed(args.testbed)
    platform = current_platform()
    if platform not in ("linux", "windows"):
        raise ToolError(f"the measurement runs on Linux and Windows, not {platform}")
    commit = git(root, "rev-parse", "HEAD")
    clean = git(root, "status", "--porcelain", "--untracked-files=no") == ""
    default_branch_refs(root)
    if not clean and not args.allow_changes:
        raise ToolError("the checkout has changes: the measurement would not be of the commit it names "
                        "(--allow-changes measures anyway, and such a measurement is not sent)")
    problems = check_inputs(args.clips)
    paths, model_problems = find_models(args.models, catalog_models(root))
    problems += model_problems
    bencher = find_bencher(args.bencher)
    pinned, installed = pinned_bencher_version(root), bencher_version(bencher)
    if installed != pinned:
        problems.append(f"the Bencher CLI is {installed}; CI uses {pinned} (pipeline-latency.yml)")
    if problems:
        raise ToolError("\n".join(problems))

    windows = platform == "windows"
    python = sys.executable
    build = root / "build"
    run([python, root / "tools/speechcpp_bundle.py", "--variant", "windows-x64-vulkan" if windows else "linux-x64-vulkan",
         "--download", "--output", build / "speechcpp", "--replace"], check=True)
    run([python, root / "tools/runtime_libraries.py", "--platform", platform, "--download", "--output", build], check=True)
    speech = build / "speechcpp" / ("speech.exe" if windows else "speech")
    devices = json.loads(run([speech, "devices", "--json"], check=True, capture_output=True, text=True).stdout)["devices"]
    device = next((d for d in devices if d["name"] == args.device), None)
    if device is None:
        raise ToolError(f"speech.cpp has no device {args.device}: " + ", ".join(f"{d['name']} ({d['description']})" for d in devices))
    print(f"{args.device} is {device['description']}")
    run(["cargo", "build", "--release", "--locked", "--manifest-path", root / "native/core/Cargo.toml",
         "--example", "pipeline_latency"], check=True)
    binary = target_directory(root) / "release" / "examples" / ("pipeline_latency.exe" if windows else "pipeline_latency")

    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    out = Path(args.out) / f"{args.testbed}-{commit[:9]}-{stamp}"
    out.mkdir(parents=True)
    results, bmf_path = out / "results.jsonl", out / "pipeline.json"
    environment = dict(os.environ, ORT_DYLIB_PATH=str(build / "onnxruntime" / ("onnxruntime.dll" if windows else "libonnxruntime.so")))
    code = measure_into([binary, "--app-dir", root, "--clips", args.clips,
                         "--asr-model", paths["asr"], "--vad-model", paths["vad"], "--tts-model", paths["tts"],
                         "--translation", paths["translation"], "--device", args.device, "--runs", str(args.runs),
                         "--label", f"{args.testbed}-{commit[:9]}", "--out", results, "--bmf", bmf_path],
                        environment, out / "pipeline_latency.log")
    if code != 0:
        raise ToolError(f"pipeline_latency failed (exit {code}); its output is in {out / 'pipeline_latency.log'}")

    measurement = {
        "testbed": args.testbed, "commit": commit, "clean": clean, "on_default_branch": on_default_branch(root, commit),
        "platform": platform, "device": args.device, "device_description": device["description"],
        "runs": args.runs, "bencher_version": installed, "measured_at": stamp,
        "summary": read_summary(results),
    }
    (out / MEASUREMENT).write_text(json.dumps(measurement, indent=2) + "\n", encoding="utf-8")
    bmf = json.loads(bmf_path.read_text(encoding="utf-8"))
    problems = problems_of(measurement, bmf)
    report(measurement, bmf, problems)
    print()
    dry = run(bencher_command(bencher, measurement, bmf_path, dry_run=True), env=bencher_environment(os.environ))
    if dry.returncode != 0:
        raise ToolError(f"`bencher run --dry-run` failed (exit {dry.returncode})")
    print(f"\nKept in {out}")
    if problems:
        return 1
    print(f"To send it: python tools/pipeline_latency_real.py send {out}")
    return 0


def send(args):
    folder = Path(args.folder)
    measurement = json.loads((folder / MEASUREMENT).read_text(encoding="utf-8"))
    check_testbed(measurement["testbed"])
    lock = folder / LOCK
    if lock.exists():
        raise ToolError(f"a send of this measurement started at {lock.read_text(encoding='utf-8').strip()} and was not "
                        f"recorded. Look in the branch {BRANCH} of the Bencher project {PROJECT} for a report of commit "
                        f"{measurement['commit'][:9]} on {measurement['testbed']}: if there is one, it was sent; if "
                        f"there is none, delete {lock} and send again")
    # Read once: what is checked is what is sent, even if the folder changes meanwhile.
    data = (folder / "pipeline.json").read_bytes()
    bmf = json.loads(data)
    problems = problems_of(measurement, bmf)
    bencher = find_bencher(args.bencher)
    installed = bencher_version(bencher)
    if installed != measurement["bencher_version"]:
        problems.append(f"the Bencher CLI is {installed}; the measurement was checked with {measurement['bencher_version']}")
    report(measurement, bmf, problems)
    if problems:
        return 1
    with tempfile.TemporaryDirectory() as scratch:
        bmf_path = Path(scratch) / "pipeline.json"
        bmf_path.write_bytes(data)
        dry = run(bencher_command(bencher, measurement, bmf_path, dry_run=True), env=bencher_environment(os.environ))
        if dry.returncode != 0:
            raise ToolError(f"`bencher run --dry-run` failed (exit {dry.returncode})")
        # Taken before the key is asked for: a folder that cannot be written stops here, and a
        # second send of the same measurement, or one after an interrupted send, is refused.
        try:
            with open(lock, "x", encoding="utf-8") as stream:
                stream.write(datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ") + "\n")
        except OSError as error:
            raise ToolError(f"cannot mark {folder} as being sent ({error}); nothing was sent") from error
        # Another send may have finished between the check above and the lock.
        if json.loads((folder / MEASUREMENT).read_text(encoding="utf-8")).get("sent_at"):
            lock.unlink()
            raise ToolError("another send of this measurement has just finished; nothing was sent")
        key = getpass.getpass("Bencher key for this PC (not shown): ").strip()
        if not key:
            lock.unlink()
            raise ToolError("no key was entered; nothing was sent")
        sent = run(bencher_command(bencher, measurement, bmf_path, dry_run=False), env=bencher_environment(os.environ, key))
        del key
    if sent.returncode != 0:
        # Bencher may have taken the report before the answer was lost: the lock stays until
        # someone has looked.
        raise ToolError(f"`bencher run` failed (exit {sent.returncode}). Look in the branch {BRANCH} of the Bencher "
                        f"project {PROJECT} for a report of commit {measurement['commit'][:9]} on "
                        f"{measurement['testbed']}: if there is one, it was sent; if there is none, delete {lock} "
                        "and send again")
    measurement["sent_at"] = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    try:
        (folder / MEASUREMENT).write_text(json.dumps(measurement, indent=2) + "\n", encoding="utf-8")
    except OSError as error:
        # The lock stays, so this measurement is not sent a second time.
        raise ToolError(f"it was sent, but {folder / MEASUREMENT} could not record it ({error}); {lock} keeps "
                        "it from being sent again") from error
    lock.unlink()
    print(f"Sent to the branch {BRANCH} of the Bencher project {PROJECT} as {measurement['testbed']}")
    return 0


def absolute(value):
    """A path argument made absolute: pipeline_latency links the translation model from another
    folder on Linux, where a relative link would point nowhere, and its servers run elsewhere."""
    return Path(value).resolve()


def parser():
    top = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    commands = top.add_subparsers(dest="command", required=True)
    m = commands.add_parser("measure", help="measure on this PC and check the result; sends nothing")
    m.add_argument("--testbed", required=True, help="this PC's testbed, <os>-<cpu>-<gpu> (see the document's table)")
    m.add_argument("--device", required=True, help="the speech.cpp device for recognition and speech, e.g. Vulkan0")
    m.add_argument("--clips", required=True, type=absolute, help="the folder of clip0.wav to clip6.wav and texts.txt")
    m.add_argument("--models", required=True, type=absolute, help="a folder the models are under, e.g. the app's downloaded_models")
    m.add_argument("--runs", type=int, default=RUNS, help=f"rounds of the six clips (default {RUNS})")
    m.add_argument("--out", type=absolute, default=ROOT / "build" / "pipeline-latency", help="where the measurement is kept")
    m.add_argument("--bencher", help="the Bencher CLI (default: `bencher` on the PATH)")
    m.add_argument("--allow-changes", action="store_true",
                   help="measure a checkout with changes to try the procedure; the result is not sent")
    s = commands.add_parser("send", help="send a measurement once; asks for the key")
    s.add_argument("folder", type=Path, help="the folder `measure` wrote")
    s.add_argument("--bencher", help="the Bencher CLI (default: `bencher` on the PATH)")
    return top


def main(argv=None):
    args = parser().parse_args(argv)
    try:
        return measure(args) if args.command == "measure" else send(args)
    except ToolError as error:
        print(f"pipeline_latency_real: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
