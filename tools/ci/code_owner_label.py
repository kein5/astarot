"""Checks that a pull request that changes a code owner's file has the code owner's label.

Used by `.github/workflows/code-owner-label.yml`. A pull request that changes a file listed in
`.github/CODEOWNERS` fails until it has the label `code-owner-approved`, which only a code owner
adds. GitHub takes the code owner review as met for a pull request opened from the code owner's own
account, so without this check nothing stops such a pull request from being merged by mistake
(decision of 2026-12-23 on #2595). The label is a guard against mistakes, not a lock: whoever works
with that account can add it as well.

    python3 tools/ci/code_owner_label.py --base origin/main --head HEAD --labels '["dependencies"]'

The list is the base's, as GitHub's own review reads it, so a branch cannot take its files off the
list. Exit status: 0 when no listed file changed or the label is there, 1 when the label is missing,
2 when the list or the changes cannot be read.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys

LABEL = "code-owner-approved"
CODEOWNERS = ".github/CODEOWNERS"
# "/path @owner", as tests/devtools/test_codeowners.py keeps every entry. Any other form would need
# GitHub's pattern rules, so it is an error here rather than a file missed.
ENTRY = re.compile(r"(/[^\s*?\[\]!\\]+)(?:\s+@[\w./-]+)+")


def owned_paths(text: str) -> list[str]:
    """The paths of a CODEOWNERS file, from the repository root; a folder ends in "/"."""
    paths = []
    for number, line in enumerate(text.splitlines(), 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        entry = ENTRY.fullmatch(line)
        if entry is None:
            raise ValueError(f"line {number} of {CODEOWNERS} is not a plain path from the root with its owners")
        paths.append(entry[1][1:])
    return paths


def owned_files(changed: list[str], owned: list[str]) -> list[str]:
    """The changed files that a listed file or folder covers."""
    return [path for path in changed
            if any(path == entry or (entry.endswith("/") and path.startswith(entry)) for entry in owned)]


def git(root: Path, *args: str) -> str:
    result = subprocess.run(["git", "-C", str(root), *args], capture_output=True, check=False)
    if result.returncode != 0:
        raise ValueError(f"git {args[0]} failed: {result.stderr.decode('utf-8', 'replace').strip()}")
    return result.stdout.decode("utf-8", "surrogateescape")


def changed_files(root: Path, base: str, head: str) -> list[str]:
    """The files the head changes since it left the base, with the old names of renamed files."""
    return [path for path in git(root, "diff", "--name-only", "--no-renames", "-z", f"{base}...{head}", "--").split("\0")
            if path]


def shown(path: str) -> str:
    """A file name for the log. A line break in one could start a workflow command of its own."""
    return path if path.isprintable() else ascii(path)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", required=True, help="the tip of the branch the pull request goes into")
    parser.add_argument("--head", default="HEAD", help="the tip of the pull request's branch (default: HEAD)")
    parser.add_argument("--labels", default="[]", help="the pull request's label names, as a JSON list")
    parser.add_argument("--root", default=".", help="repository root (default: .)")
    args = parser.parse_args(argv)

    root = Path(args.root)
    try:
        owned = owned_paths(git(root, "show", f"{args.base}:{CODEOWNERS}"))
        files = owned_files(changed_files(root, args.base, args.head), owned)
        labels = json.loads(args.labels)
    except ValueError as error:
        print(f"::error title=Code owner label::Cannot tell whether a code owner's file changed: {shown(str(error))}")
        return 2
    if not files:
        print(f"No file listed in {CODEOWNERS} changed, so this pull request does not need the label {LABEL}.")
        return 0
    print(f"Files listed in {CODEOWNERS} that this pull request changes:")
    for path in files:
        print(f"  {shown(path)}")
    if LABEL in labels:
        print(f"The label {LABEL} is on the pull request.")
        return 0
    print(f"::error title=Waiting for a code owner::This pull request changes {len(files)} file(s) listed in "
          f"{CODEOWNERS}. It passes when a code owner adds the label {LABEL}, which starts this check again. "
          'Nobody else adds it (skills/pull-request/SKILL.md, "Who decides to merge").')
    return 1


if __name__ == "__main__":
    sys.exit(main())
