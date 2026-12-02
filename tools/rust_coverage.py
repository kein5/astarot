"""Measures the coverage of each Rust crate with cargo-llvm-cov and prints it as a table (#550).

    python tools/rust_coverage.py                          # every crate of tools/dev.py
    python tools/rust_coverage.py --crate native/ops       # one crate (repeatable)
    python tools/rust_coverage.py --summary "$GITHUB_STEP_SUMMARY"

Each crate is measured with its own tests, so code its callers' tests reach counts for them only.
A failing test does not stop the measurement (`--ignore-run-fail`); its crate is marked in the
table. A crate that cannot be built or measured is listed as such and the others go on. The
numbers are reported, never held to a threshold: the CI job shows them and does not fail on them
(decision 1 of #871). The source files' test modules count too, so added tests also add lines.
docs/development.md tells how to read and run it.

The tests and the report run as two steps (`cargo llvm-cov --no-report`, then `cargo llvm-cov
report`). In between, llvm-profdata reads every profile the tests wrote (`*.profraw`). One it
cannot read, such as the profile of a child process killed while it was writing it, would stop
the merge for the whole crate, so it is left out of the report and counted in the table. An empty
one, which the merge would skip, is counted too. A crate is not measured only when none of its
profiles can be read. `--no-report` also turns off what
cargo-llvm-cov removes before its tests, so `clean` removes it first.

It needs cargo-llvm-cov (mise.toml) and rustup's llvm-tools component.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from dev import NATIVE_CRATES  # noqa: E402

KINDS = ("lines", "functions", "regions")
NOT_BUILT = "not measured (build or run failed)"


def cargo(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(["cargo", *args], cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace")


def rustc() -> str:
    """The compiler cargo runs: $RUSTC, else $CARGO_BUILD_RUSTC (`build.rustc`), else rustc."""
    return os.environ.get("RUSTC") or os.environ.get("CARGO_BUILD_RUSTC") or "rustc"


def llvm_profdata() -> str:
    """The llvm-profdata cargo-llvm-cov uses: $LLVM_PROFDATA, else the llvm-tools of the compiler
    cargo runs."""
    if os.environ.get("LLVM_PROFDATA"):
        return os.environ["LLVM_PROFDATA"]
    libdir = subprocess.run([rustc(), "--print", "target-libdir"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    return str(Path(libdir).parent / "bin" / ("llvm-profdata.exe" if os.name == "nt" else "llvm-profdata"))


def layout(manifest: Path) -> dict | None:
    """Where cargo-llvm-cov keeps one crate's build and profiles: {"target", "profdata", "package"}."""
    run = cargo("metadata", "--format-version", "1", "--no-deps", "--locked", "--manifest-path", str(manifest))
    if run.returncode != 0:
        return None
    metadata = json.loads(run.stdout)
    packages = [p["name"] for p in metadata["packages"] if Path(p["manifest_path"]).resolve() == manifest.resolve()]
    if not packages:
        return None
    custom = os.environ.get("CARGO_LLVM_COV_TARGET_DIR")
    target = ROOT / custom if custom else Path(metadata["target_directory"]) / "llvm-cov-target"
    return {"target": target, "profdata": target / f"{Path(metadata['workspace_root']).name}.profdata", "package": packages[0]}


def clean(manifest: Path, where: dict) -> None:
    """What `cargo llvm-cov` removes before its tests unless --no-report is given: the earlier
    profiles, their merge and the crate's own build, so that no earlier run counts."""
    for old in [*where["target"].glob("*.profraw"), where["profdata"]]:
        old.unlink(missing_ok=True)
    cargo("clean", "--package", where["package"], "--manifest-path", str(manifest), "--target-dir", str(where["target"]))


def readable(profdata: str, profile: Path) -> bool:
    """Whether llvm-profdata reads the profile, as the merge would. It runs from the root, as cargo
    does, so that a relative $LLVM_PROFDATA names the same program for both."""
    return subprocess.run([profdata, "show", str(profile)], cwd=ROOT, capture_output=True).returncode == 0


def drop_unreadable(profiles: list[Path], profdata: str) -> list[Path]:
    """Removes each profile llvm-profdata cannot read and returns them."""
    dropped = [profile for profile in profiles if not readable(profdata, profile)]
    for profile in dropped:
        profile.unlink(missing_ok=True)
    return dropped


def measure(crate: str, out: Path) -> dict:
    """{"totals": ..., "tests_failed": bool, "profiles": n, "unreadable_profiles": n} for one
    crate, or {"error": reason}."""
    manifest = ROOT / crate / "Cargo.toml"
    where = layout(manifest)
    if where is None:
        return {"error": NOT_BUILT}
    clean(manifest, where)
    run = cargo("llvm-cov", "--locked", "--manifest-path", str(manifest), "--ignore-run-fail", "--no-report")
    if run.returncode != 0:
        return {"error": NOT_BUILT}
    failed = "test result: FAILED" in run.stdout + run.stderr
    profiles = sorted(where["target"].glob("*.profraw"))
    dropped = drop_unreadable(profiles, llvm_profdata())
    if not profiles:
        return {"error": "not measured (no profile written)"}
    if len(dropped) == len(profiles):
        return {"error": f"not measured (none of {len(profiles)} profiles readable)"}
    report = out / (crate.replace("/", "_") + ".json")
    run = cargo("llvm-cov", "report", "--manifest-path", str(manifest), "--summary-only", "--json", "--output-path", str(report))
    if run.returncode != 0 or not report.is_file():
        return {"error": "not measured (report failed)"}
    try:
        totals = json.loads(report.read_text(encoding="utf-8"))["data"][0]["totals"]
    except (ValueError, KeyError, IndexError):
        return {"error": "not measured (unreadable report)"}
    return {"totals": {kind: totals[kind] for kind in KINDS}, "tests_failed": failed,
            "profiles": len(profiles), "unreadable_profiles": len(dropped)}


def percent(part: dict) -> str:
    return f"{100 * part['covered'] / part['count']:.1f}%" if part["count"] else "—"


def aggregate(results: dict[str, dict]) -> dict[str, dict[str, int]]:
    total = {kind: {"covered": 0, "count": 0} for kind in KINDS}
    for result in results.values():
        if "error" in result:
            continue
        totals = result["totals"]
        for kind in KINDS:
            total[kind]["covered"] += totals[kind]["covered"]
            total[kind]["count"] += totals[kind]["count"]
    return total


def note(result: dict) -> str:
    notes = ["a test failed"] if result["tests_failed"] else []
    if result.get("unreadable_profiles"):
        notes.append(f"{result['unreadable_profiles']} of {result['profiles']} profiles unreadable, left out")
    return "; ".join(notes)


def table(results: dict[str, dict]) -> str:
    """A Markdown table of `crate -> measure()`, with the total of the measured crates."""
    lines = ["| Crate | Lines | Functions | Regions | Lines not run | Note |", "|---|---:|---:|---:|---:|---|"]
    for crate, result in results.items():
        name = f"`{crate.removeprefix('native/')}`"
        if "error" in result:
            lines.append(f"| {name} | — | — | — | — | {result['error']} |")
            continue
        totals = result["totals"]
        missed = totals["lines"]["count"] - totals["lines"]["covered"]
        lines.append(f"| {name} | {percent(totals['lines'])} | {percent(totals['functions'])} | {percent(totals['regions'])} | {missed} | {note(result)} |")
    total = aggregate(results)
    missed = total["lines"]["count"] - total["lines"]["covered"]
    lines.append(f"| Total | {percent(total['lines'])} | {percent(total['functions'])} | {percent(total['regions'])} | {missed} | |")
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--crate", action="append", help="a crate folder (native/<name>); default: every crate")
    parser.add_argument("--summary", type=Path, help="also append the table to this file (GITHUB_STEP_SUMMARY)")
    parser.add_argument("--json", type=Path, help="also write the measured totals as JSON")
    args = parser.parse_args(argv)
    crates = args.crate or list(NATIVE_CRATES)
    unknown = [crate for crate in crates if not (ROOT / crate / "Cargo.toml").is_file()]
    if unknown:
        parser.error(f"not a crate: {', '.join(unknown)}")
    with tempfile.TemporaryDirectory() as out:
        results = {}
        for crate in crates:
            print(f"[coverage] {crate}", file=sys.stderr, flush=True)
            results[crate] = measure(crate, Path(out))
    text = "## Rust coverage\n\nEach crate with its own tests (cargo-llvm-cov). Reported, not a threshold.\n\n" + table(results)
    print(text)
    if args.summary:
        with args.summary.open("a", encoding="utf-8") as summary:
            summary.write(text)
    if args.json:
        args.json.parent.mkdir(parents=True, exist_ok=True)
        payload = {"crates": results, "total": aggregate(results)}
        args.json.write_text(json.dumps(payload, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
