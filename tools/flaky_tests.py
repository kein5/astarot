"""Finds the tests that fail now and then in CI, and checks the list of decisions about them (issue #1073).

    python3 tools/flaky_tests.py --check                    # the form of tools/flaky_tests.toml
    python3 tools/flaky_tests.py --log job.log              # the failed tests a job's log names
    python3 tools/flaky_tests.py --overdue flaky-tests.json # fails when a test is past its deadline
    python3 tools/flaky_tests.py --trend                    # the weekly runs' counts, for #550

The weekly count (tools/ci_failures.py, .github/workflows/ci-failures.yml) reads the log of each
job that failed in a workflow that runs tests and finds the tests the log names as failed. A test
is flaky when it failed and the same job then passed when the run was run again: the same commit
gave both results. Each weekly run keeps its records as the artifact `flaky-tests`, and the next
runs read them back, so the list covers the last 28 days. A flaky test is given an owner (the
side its file is on) and a deadline (14 days after the first failure that passed when run again).
By the deadline its owner fixes it, or quarantines it (skips it with the reason and an issue that
tracks it), and records which in tools/flaky_tests.toml. A test that failed on more than one branch
in the week without passing when run again is listed apart, as one to look at: most such tests are
a regression that reached several branches. docs/development.md, "Flaky tests", has the steps.

A test is named by the file it is in and its name in that file:

- Rust (cargo test, cargo-nextest): native/adapters/tests/obs.rs::the_page_refuses_invalid_tokens,
  native/ops/src/lib.rs::downloads::manager::tests::a_second_start_while_one_runs_is_busy
- Vitest: src-ui/logics/voice/recommendedModels.test.ts::<describe> > <test>
- Playwright: tests/integration/startup.spec.ts::<describe> › <test> (the browser is not part of it)
- pytest: tests/voice/test_x.py::test_y (the parameters are not part of it)
- unittest (tests/devtools): tests/devtools/test_x.py::Class::test_y

Only the standard library is used.
"""
import argparse
from collections import defaultdict
from datetime import date, datetime, timedelta
import http.client
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
import urllib.error
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
REGISTER = ROOT / "tools/flaky_tests.toml"
REPOSITORY = "kein5/astarot"
ARTIFACT = "flaky-tests"
OWNERS = ("rust", "ts", "python")
STATES = ("open", "fixed", "quarantined")
# The days from the first failure that passed when run again to the deadline, and the days of
# records the list covers (issue #1073).
DEADLINE_DAYS = 14
HISTORY_DAYS = 28
# A run that the weekly run read as failed can be run again after it and pass. The next weekly run
# looks again at the runs created in these last days before its week (CodeRabbit on #1773).
RERUN_DAYS = 3
# The workflows whose jobs run no tests: their logs are not read.
NO_TESTS = frozenset({
    ".github/workflows/dependency-review.yml",
    ".github/workflows/pages.yml",
    ".github/workflows/repo-checks.yml",
    ".github/workflows/rust-crates.yml",
    ".github/workflows/scorecard.yml",
})

_STAMP = re.compile(r"^﻿?\d{4}-\d\d-\d\dT[\d:.]+Z ")
_ESCAPE = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
_GROUP = re.compile(r"^##\[group\]")
_MANIFEST = re.compile(r"--manifest-path[= ](\S+?)[/\\]Cargo\.toml")
_CARGO_TARGET = re.compile(r"^\s+Running (?:unittests )?(\S+?) \(")
_CARGO_FAILED = re.compile(r"^test (\S+) \.\.\. FAILED$")
_NEXTEST = re.compile(r"^\s+(?:TRY \d+ )?(?:FAIL|TIMEOUT|ABORT|LEAK-FAIL|SIG[A-Z]+) \[\s*[\d.]+m?s\]\s+"
                      r"(?:\(\s*\d+/\d+\)\s+)?(\S+)\s+(\S+)$")
_VITEST = re.compile(r"^\s?FAIL\s+(\S+\.(?:test|spec)\.[cm]?[jt]sx?) > (.+)$")
_PLAYWRIGHT = re.compile(r"^\s+(?:✘\s+\d+\s+)?\[([\w-]+)\] › (\S+?\.spec\.[cm]?[jt]sx?):\d+:\d+ › (.+?)"
                         r"(?: \(\d+(?:\.\d+)?m?s\))?\s*$")
# The parameters in brackets can hold brackets and spaces of their own (test_y[a[b]], test_y[a b]).
_PYTEST = re.compile(r"^FAILED (\S+?)::([^\s\[]+)(?:\[.*?\])?(?: - .*)?$")
_UNITTEST = re.compile(r"^(?:FAIL|ERROR): (\w+) \(([\w.]+)\)")


def clean(line):
    """A log line without the runner's time stamp and the terminal's colours."""
    return _ESCAPE.sub("", _STAMP.sub("", line.rstrip("\r\n")))


_python_tests = {}


def _python_file(name, root):
    """The one file under tests/ that defines the pytest test `name`, or None."""
    if root not in _python_tests:
        index = defaultdict(set)
        for file in sorted((root / "tests").rglob("*.py")):
            for match in re.finditer(r"^\s*def (test_\w+)\(", file.read_text(encoding="utf-8", errors="replace"), re.MULTILINE):
                index[match.group(1)].add(file.relative_to(root).as_posix())
        _python_tests[root] = index
    files = _python_tests[root].get(name, set())
    return next(iter(files)) if len(files) == 1 else None


def failed_tests(text, root=None):
    """The tests a job's log names as failed, in the order first named: [(test, detail)].

    `detail` is the browser for Playwright and "" otherwise; one test failed in two browsers is
    given once, as "chromium, webkit". With `root` (a checkout), a pytest test that pytest names
    by its root folder instead of its file (a file outside the folder of `-c tests/voice/pytest.ini`
    shows as tests/voice::test_x) is named by the file under tests/ that defines it."""
    found = {}
    manifests, target = set(), None

    def add(test, detail=""):
        details = found.setdefault(test, [])
        if detail and detail not in details:
            details.append(detail)

    def crate():
        # The step names its crate with --manifest-path. A step that runs the tests of more than
        # one crate cannot tell which one a test is in, so the test goes by its target alone.
        return next(iter(manifests)) + "/" if len(manifests) == 1 else ""

    for raw in text.splitlines():
        line = clean(raw)
        if _GROUP.match(line):
            manifests, target = set(), None
        manifests.update(match.group(1).replace("\\", "/") for match in _MANIFEST.finditer(line))
        if match := _CARGO_TARGET.match(line):
            target = match.group(1).replace("\\", "/")
        elif match := _CARGO_FAILED.match(line):
            add(f"{crate()}{target or '?'}::{match.group(1)}")
        elif match := _NEXTEST.match(line):
            binary, name = match.groups()
            # astarot-core::voice is tests/voice.rs, astarot-core::bin/x is src/bin/x.rs, and
            # astarot-core alone is the library's own tests.
            part = binary.split("::", 1)[1] if "::" in binary else ""
            where = (f"src/{part}.rs" if part.startswith("bin/") else f"tests/{part}.rs") if part else "src/lib.rs"
            add(f"{crate()}{where}::{name}")
        elif match := _VITEST.match(line):
            add(f"{match.group(1)}::{match.group(2).strip()}")
        elif match := _PLAYWRIGHT.match(line):
            browser, path, title = match.groups()
            path = path.replace("\\", "/")
            if not path.startswith("tests/"):
                path = f"tests/integration/{path}"
            add(f"{path}::{title.strip()}", browser)
        elif match := _PYTEST.match(line):
            path, name = match.group(1).replace("\\", "/"), match.group(2)
            if root is not None and not path.endswith(".py") and "::" not in name:
                path = _python_file(name, root) or path
            add(f"{path}::{name}")
        elif match := _UNITTEST.match(line):
            name, where = match.groups()
            parts = where.split(".")
            # Python 3.11 and later give module.Class.test; before, module.Class.
            if parts[-1] == name:
                parts = parts[:-1]
            module, cls = parts[:-1], parts[-1]
            # tools/dev.py discovers the developer CLI tests in tests/devtools.
            path = "/".join(module) + ".py" if len(module) > 1 else f"tests/devtools/{module[0]}.py"
            add(f"{path}::{cls}::{name}")
    return [(test, ", ".join(details)) for test, details in found.items()]


def owner_of(test):
    """Who fixes it, by where the test is: the Rust side, the TS side or the Python tools."""
    path = test.split("::", 1)[0]
    # A cargo test whose step ran more than one crate has no crate folder (tests/x.rs, or ? for an
    # unknown target), but it is still Rust.
    if path.startswith(("native/", "src-tauri/")) or path.endswith((".rs", "?")):
        return "rust"
    if path.startswith(("src-ui/", "packages/", "tests/integration/")):
        return "ts"
    return "python"


# ---- tools/flaky_tests.toml ------------------------------------------------------------------

def load(path=REGISTER):
    """{test: entry} from the list of decisions (the entries `--check` would refuse are left out)."""
    with open(path, "rb") as stream:
        entries = tomllib.load(stream).get("tests", [])
    if not isinstance(entries, list):
        return {}
    return {entry["test"]: entry for entry in entries if isinstance(entry, dict) and isinstance(entry.get("test"), str)}


def _is_day(value):
    """A date alone: TOML gives a datetime for a value with a time, and a datetime is a date too."""
    return isinstance(value, date) and not isinstance(value, datetime)


def problems(path=REGISTER, root=ROOT, today=None):
    """What is wrong with the list's form, as sentences; empty when nothing is.

    It never depends on the date's passing a deadline, so a pull request's check cannot turn red
    by itself: the weekly run says when a deadline has passed."""
    today = today or date.today()
    try:
        with open(path, "rb") as stream:
            entries = tomllib.load(stream).get("tests", [])
    except (OSError, tomllib.TOMLDecodeError) as error:
        return [f"{path}: {error}"]
    if not isinstance(entries, list):
        return ["`tests` is not a list of [[tests]] tables"]
    found, seen = [], set()
    for number, entry in enumerate(entries, 1):
        if not isinstance(entry, dict):
            found.append(f"entry {number}: not a [[tests]] table")
            continue
        test = entry.get("test", "")
        if not isinstance(test, str):
            found.append(f"entry {number}: `test` is not a string")
            continue
        where = f"entry {number} ({test or 'no test'})"
        path_part, _, name = test.partition("::")
        if not path_part or not name:
            found.append(f"{where}: `test` is not <file>::<name>")
            continue
        if test in seen:
            found.append(f"{where}: the test is listed twice")
        seen.add(test)
        unknown = set(entry) - {"test", "state", "owner", "deadline", "fixed", "pull_request", "issue", "reason"}
        if unknown:
            found.append(f"{where}: unknown fields {sorted(unknown)}")
        state = entry.get("state")
        if state not in STATES:
            found.append(f"{where}: `state` is not one of {', '.join(STATES)}")
            continue
        if "owner" in entry and entry["owner"] not in OWNERS:
            found.append(f"{where}: `owner` is not one of {', '.join(OWNERS)}")
        for field in ("deadline", "fixed"):
            if field in entry and not _is_day(entry[field]):
                found.append(f"{where}: `{field}` is not a date (YYYY-MM-DD, without quotes)")
        for field in ("pull_request", "issue"):
            if field in entry and not (isinstance(entry[field], int) and entry[field] > 0):
                found.append(f"{where}: `{field}` is not an issue or pull request number")
        if "reason" in entry and not (isinstance(entry["reason"], str) and entry["reason"].strip()):
            found.append(f"{where}: `reason` is empty")
        needs = {"open": ("deadline", "reason"), "fixed": ("fixed", "pull_request"),
                 "quarantined": ("issue", "reason")}[state]
        found += [f"{where}: a test that is {state} needs `{field}`" for field in needs if field not in entry]
        if state == "fixed" and _is_day(entry.get("fixed")) and entry["fixed"] > today:
            found.append(f"{where}: `fixed` is a day still to come")
        if state in ("open", "quarantined"):
            file = root / path_part
            if not file.is_file():
                found.append(f"{where}: {path_part} is not a file")
            elif state == "quarantined" and isinstance(entry.get("issue"), int):
                text = file.read_text(encoding="utf-8", errors="replace")
                short = re.split(r" › | > |::", name)[-1]
                if short not in text:
                    found.append(f"{where}: {path_part} does not hold the test `{short}`")
                if f"#{entry['issue']}" not in text:
                    found.append(f"{where}: {path_part} does not name #{entry['issue']}, the issue its skip is tracked in")
    return found


# ---- the records of the weekly runs ----------------------------------------------------------

class Logs:
    """Job logs read through `log_of`, each once, and at most `limit` of them in all: the logs of
    failed jobs and of the tries that passed after them share the limit, as each is one API request.

    It counts what could not be read: failed jobs' logs (`unread`), passed tries' logs (`unconfirmed`:
    the tests before them then do not count as passed on a rerun), and of both, the requests that
    failed (`errors`, as opposed to the limit or a log that is gone). A failed request does not stop
    the reading of the rest."""

    def __init__(self, log_of, limit=300):
        self.log_of, self.limit = log_of, limit
        self.texts, self.asked = {}, 0
        self.unread = self.unconfirmed = self.errors = 0

    def read(self, job):
        """The log's text, or None: over the limit, gone (404, 410), or the request failed."""
        if job["id"] in self.texts:
            return self.texts[job["id"]]
        if self.asked >= self.limit:
            return None
        self.asked += 1
        try:
            text = self.log_of(job)
        except (OSError, http.client.HTTPException) as error:
            # An HTTPError holds the answer's body open.
            if isinstance(error, urllib.error.HTTPError):
                error.close()
            self.errors += 1
            text = None
        self.texts[job["id"]] = text
        return text

    def counts(self):
        return {"read": self.asked, "limit": self.limit, "unread": self.unread,
                "unconfirmed": self.unconfirmed, "errors": self.errors}


def records(runs, jobs_of, logs, root=ROOT, skip=frozenset(), branch="main"):
    """The failed tests of the runs' failed jobs, read through `logs` (a Logs).

    Each record: {test, detail, date, branch, workflow, job, job_id, run_id, attempt, url, again},
    where `again` is the link to a later try of the same run whose job of that name passed (or "").
    A job can pass with a test failing in a step that may fail (`continue-on-error`), so that log
    is read too, and a test it names as failed again gets no link; nor does a test whose passed
    try's log cannot be read. Only the jobs of workflows that run tests are read, and not those in
    `skip` (job IDs already recorded): first those that passed when run again, then the default
    branch's, then the newest."""
    failed = []
    for run in runs:
        if run.get("path") in NO_TESTS or (run.get("conclusion") != "failure" and (run.get("run_attempt") or 1) == 1):
            continue
        jobs = jobs_of(run)
        for job in jobs:
            if job["conclusion"] != "failure" or job["id"] in skip:
                continue
            later = [other for other in jobs if other["name"] == job["name"]
                     and other["run_attempt"] > job["run_attempt"] and other["conclusion"] == "success"]
            failed.append((run, job, later[0] if later else None))
    # Newest first, then (the sort keeps that order within each group) the jobs that passed when
    # run again, then the default branch's.
    failed.sort(key=lambda item: item[1].get("created_at", ""), reverse=True)
    failed.sort(key=lambda item: (not item[2], item[0].get("head_branch") != branch))
    found = []
    for run, job, later in failed:
        text = logs.read(job)
        if text is None:
            logs.unread += 1
            continue
        tests = failed_tests(text, root)
        still = _still_failed(later, logs, root) if later and tests else set()
        if still is None:
            logs.unconfirmed += 1
        for test, detail in tests:
            again = later["html_url"] if later and still is not None and test not in still else ""
            found.append({"test": test, "detail": detail, "date": job.get("created_at", "")[:10],
                          "branch": run.get("head_branch") or "", "workflow": Path(run.get("path", "")).name,
                          "job": job["name"], "job_id": job["id"], "run_id": run["id"], "attempt": job["run_attempt"],
                          "url": job["html_url"], "again": again})
    return found


def merge(*groups):
    """The records of several runs, each failure once (a run by hand can read days a weekly run read).

    The first record of a failure is kept, unless a later one knows that the job passed when its run
    was run again."""
    kept = {}
    for group in groups:
        for record in group:
            key = (record["job_id"], record["test"])
            if key not in kept or (record.get("again") and not kept[key].get("again")):
                kept[key] = record
    return list(kept.values())


def _still_failed(job, logs, root):
    """The tests a passed job's log still names as failed (in a step that may fail), or None when
    the log cannot be read: then whether its tests passed is not known."""
    text = logs.read(job)
    return {test for test, _ in failed_tests(text, root)} if text is not None else None


def rechecked(earlier, runs, jobs_of, logs, root=ROOT):
    """The earlier records whose job passed when its run was run again after a weekly run read it.

    `runs` are runs as the API gives them now (those created in the RERUN_DAYS before this week);
    each that was run again is asked for its jobs. As in `records`, a test that the passing try's
    log still names as failed does not count. Each record found is a copy with `again` set."""
    again_runs = {run["id"]: run for run in runs if (run.get("run_attempt") or 1) > 1}
    still, updated = {}, []
    for record in earlier:
        run = again_runs.get(record.get("run_id"))
        if record.get("again") or run is None:
            continue
        later = [job for job in jobs_of(run) if job["name"] == record["job"]
                 and job["run_attempt"] > record.get("attempt", 1) and job["conclusion"] == "success"]
        if not later:
            continue
        if later[0]["id"] not in still:
            still[later[0]["id"]] = _still_failed(later[0], logs, root)
            if still[later[0]["id"]] is None:
                logs.unconfirmed += 1
        if still[later[0]["id"]] is not None and record["test"] not in still[later[0]["id"]]:
            updated.append(dict(record, again=later[0]["html_url"]))
    return updated


def _day(text):
    return date.fromisoformat(text)


def listing(found, register, today, week_start, firsts=None):
    """(flaky, candidates): the rows of the two tables.

    `found` holds the records of the last HISTORY_DAYS days, `week_start` is the first day of this
    week's count. A fixed test counts only what failed after its fix. `firsts` gives the first days
    the earlier weekly runs listed a test from: a test that is still listed keeps the earliest (for
    a fixed test, the earliest after its fix) as its first day when its first record has fallen out
    of the HISTORY_DAYS, so its deadline does not move."""
    firsts = firsts or {}
    by_test = defaultdict(list)
    for record in found:
        by_test[record["test"]].append(record)
    flaky, candidates = [], []
    for test in sorted(set(by_test) | {name for name, entry in register.items() if entry.get("state") != "fixed"}):
        entry = register.get(test, {})
        mine = by_test.get(test, [])
        if entry.get("state") == "fixed":
            mine = [record for record in mine if _day(record["date"]) > entry["fixed"]]
        again = [record for record in mine if record["again"]]
        if not (again or entry.get("state") in ("open", "quarantined")):
            this_week = [record for record in mine if _day(record["date"]) >= week_start]
            branches = sorted({record["branch"] for record in this_week})
            if not entry and len(branches) > 1:
                candidates.append({"test": test, "owner": owner_of(test), "failures": len(this_week),
                                   "days": len({record["date"] for record in this_week}),
                                   "branches": branches, "last": max(this_week, key=lambda r: r["date"])})
            continue
        first = min((_day(record["date"]) for record in again), default=None)
        carried = min((day for day in firsts.get(test, ())
                       if not (entry.get("state") == "fixed" and day <= entry["fixed"])), default=None)
        if first and carried and carried < first:
            first = carried
        if entry.get("state") == "quarantined":
            state = f"quarantined (#{entry['issue']})"
        elif entry.get("state") == "fixed":
            state = f"failed again after #{entry['pull_request']}"
        elif entry.get("state") == "open":
            state = "open"
        else:
            state = "new" if first >= week_start else "open"
        deadline = entry.get("deadline") or (first + timedelta(days=DEADLINE_DAYS) if first else None)
        if entry.get("state") == "fixed":
            deadline = first + timedelta(days=DEADLINE_DAYS)
        overdue = entry.get("state") != "quarantined" and deadline is not None and today > deadline
        flaky.append({"test": test, "owner": entry.get("owner") or owner_of(test), "state": state,
                      "first": first, "deadline": None if entry.get("state") == "quarantined" else deadline,
                      "overdue": overdue, "failures": len(mine), "again": len(again),
                      "branches": sorted({record["branch"] for record in mine}),
                      "last": max(mine, key=lambda r: r["date"]) if mine else None,
                      "last_again": max(again, key=lambda r: r["date"]) if again else None})
    flaky.sort(key=lambda row: (not row["overdue"], row["state"].startswith("quarantined"),
                                -row["again"], -row["failures"], row["test"]))
    # A regression that reached several branches fails on one day or two; a flaky test, on days apart.
    candidates.sort(key=lambda row: (-row["days"], -len(row["branches"]), -row["failures"], row["test"]))
    return flaky, candidates


def summary(flaky, candidates, found, week_start, week_end):
    """The counts the weekly run keeps for the trend (#550). The failures counted are those of the
    week, from `week_start` to `week_end` (the last day counted): a try made after the week (a run of
    its last day run again before the count) belongs to the next week's count."""
    this_week = [record for record in found if week_start <= _day(record["date"]) <= week_end]
    return {"flaky": sum(not row["state"].startswith("quarantined") for row in flaky),
            "new": sum(row["state"] == "new" for row in flaky),
            "overdue": sum(row["overdue"] for row in flaky),
            "quarantined": sum(row["state"].startswith("quarantined") for row in flaky),
            "candidates": len(candidates),
            "failures_passed_again": len({record["job_id"] for record in this_week if record["again"]}),
            "tests_passed_again": len({record["test"] for record in this_week if record["again"]})}


def _cell(text):
    return str(text).replace("|", "\\|")


def _link(record, text=None):
    return f"[{text or record['date']}]({record['url']})" if record else "–"


def markdown(flaky, candidates, totals, logs, history_note=""):
    """The job summary's section; `logs` are the counts of Logs."""
    lines = ["## Flaky tests (issue #1073)", "",
             f"Tests that failed and passed when the same run was run again, in the last {HISTORY_DAYS} days, "
             "and the tests that tools/flaky_tests.toml lists. By its deadline, the owner fixes the test, "
             "or quarantines it with the reason and an issue that tracks it, and records which in "
             "tools/flaky_tests.toml (docs/development.md, \"Flaky tests\").", ""]
    lines.append(f"Flaky: {totals['flaky']} (new this week {totals['new']}, past the deadline {totals['overdue']}), "
                 f"quarantined: {totals['quarantined']}. This week, {totals['failures_passed_again']} failed jobs "
                 f"passed when run again, in {totals['tests_passed_again']} named tests.")
    if logs["unread"]:
        lines.append(f"The logs of {logs['unread']} failed jobs were not read (the limit of {logs['limit']} logs, "
                     "no log, or a failed request): their tests are not counted.")
    if logs["unconfirmed"]:
        lines.append(f"The logs of {logs['unconfirmed']} tries that passed when run again could not be read: the tests "
                     "of the jobs before them do not count as passed on a rerun.")
    if logs["errors"]:
        lines.append(f"{logs['errors']} requests for a log failed, so the deadline step fails: run the workflow again.")
    if history_note:
        lines.append(history_note)
    lines.append("")
    if flaky:
        lines += ["| Test | Owner | State | Deadline | Failures | Passed again | Branches | Last failed |",
                  "|---|---|---|---|---:|---:|---:|---|"]
        for row in flaky:
            deadline = "–" if row["deadline"] is None else f"{row['deadline']}{' **past**' if row['overdue'] else ''}"
            # The count links the latest try that passed when its run was run again.
            again = f"[{row['again']}]({row['last_again']['again']})" if row["last_again"] else str(row["again"])
            lines.append(f"| `{_cell(row['test'])}` | {row['owner']} | {row['state']} | {deadline} | "
                         f"{row['failures']} | {again} | {len(row['branches'])} | {_link(row['last'])} |")
        lines.append("")
    else:
        lines += ["No test failed and passed when run again.", ""]
    if candidates:
        lines += ["### Failed on more than one branch this week, never passed when run again", "",
                  "Most of these are a regression that reached several branches, which fails on one day "
                  "or two; those that failed on more days come first. A test that is flaky goes in "
                  "tools/flaky_tests.toml as `open`, with the evidence in the reason.", "",
                  "| Test | Owner | Failures | Days | Branches | Last failed |", "|---|---|---:|---:|---|---|"]
        for row in candidates:
            shown = ", ".join(row["branches"][:3]) + (f" and {len(row['branches']) - 3} more" if len(row["branches"]) > 3 else "")
            lines.append(f"| `{_cell(row['test'])}` | {row['owner']} | {row['failures']} | {row['days']} | {_cell(shown)} | "
                         f"{_link(row['last'])} |")
        lines.append("")
    return lines


def document(found, flaky, candidates, totals, since, until, history="read", updated=(), logs=None):
    """What the weekly run keeps as its artifact: this week's records, the earlier records it found
    passed when run again (`updated`), the list, its counts and the counts of the logs it could not
    read (`logs`). `history` says whether the earlier weekly runs' records were read ("read"), there
    were none ("none"), or reading them failed ("failed: ..."), when some deadlines could not be
    checked. The records keep a try made after `until` too (the next weekly run does not read its
    run, which was made before its week); the lists merge each failure once."""
    def plain(row):
        return {key: (value.isoformat() if isinstance(value, date) else value) for key, value in row.items()}
    return {"since": since.isoformat(), "until": until.isoformat(), "history": history, "summary": totals,
            "logs": logs or {"read": 0, "limit": 0, "unread": 0, "unconfirmed": 0, "errors": 0},
            "records": [record for record in found if record["date"] >= since.isoformat()] + list(updated),
            "flaky": [plain(row) for row in flaky], "candidates": [plain(row) for row in candidates]}


# ---- GitHub ----------------------------------------------------------------------------------

def token():
    found = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
    if found:
        return found
    return subprocess.run(["gh", "auth", "token"], capture_output=True, text=True, check=True).stdout.strip()


def download(url, key):
    """The body at an API address that answers with a redirect to storage (a log, an artifact).

    The token goes to the API only: a header added as unredirected is not sent on to the address
    the API redirects to. None when there is nothing there any more (404, 410)."""
    request = urllib.request.Request(url, headers={"Accept": "application/vnd.github+json"})
    request.add_unredirected_header("Authorization", f"Bearer {key}")
    try:
        with urllib.request.urlopen(request, timeout=120) as response:
            return response.read()
    except urllib.error.HTTPError as error:
        if error.code in (404, 410):
            return None
        raise


def job_log(job, key, repository=REPOSITORY):
    body = download(f"https://api.github.com/repos/{repository}/actions/jobs/{job['id']}/logs", key)
    return None if body is None else body.decode("utf-8", errors="replace")


def _own(run):
    """Whether a run's branch is in the repository the run belongs to, not in a fork."""
    return run.get("repository_id") is not None and run.get("head_repository_id") == run.get("repository_id")


def artifact_branches(branch="main"):
    """The branches whose weekly artifacts count: the default branch, plus develop during migration."""
    return (branch,) if branch == "develop" else (branch, "develop")


def _artifacts(api, repository, since="", branches=None):
    """The unexpired artifacts that weekly runs on the default branch kept, created on `since`
    (YYYY-MM-DD) or later, every page: the API does not say in which order it lists them.

    Only runs of this repository's own branch count: a pull request from a fork whose branch has
    the same name could run a workflow of its own that keeps an artifact of the same name."""
    allowed = set(artifact_branches()) if branches is None else set(branches)
    found, page = [], 1
    while True:
        listed = api(f"repos/{repository}/actions/artifacts?name={ARTIFACT}&per_page=100&page={page}")["artifacts"]
        found += [artifact for artifact in listed if not artifact.get("expired")
                  and (artifact.get("workflow_run") or {}).get("head_branch") in allowed
                  and _own(artifact.get("workflow_run") or {})
                  and artifact.get("created_at", "") >= since]
        if len(listed) < 100:
            return sorted(found, key=lambda artifact: artifact.get("created_at", ""), reverse=True)
        page += 1


def _documents(artifact, key, repository):
    """The JSON documents in an artifact. One that was listed but cannot be fetched is an error, not
    an empty week: the deadlines would be checked without its records."""
    body = download(f"https://api.github.com/repos/{repository}/actions/artifacts/{artifact['id']}/zip", key)
    if body is None:
        raise OSError(f"artifact {artifact['id']} was listed but could not be fetched")
    with zipfile.ZipFile(io.BytesIO(body)) as archive:
        return [json.loads(archive.read(name)) for name in archive.namelist() if name.endswith(".json")]


def history(api, key, until, repository=REPOSITORY, branch="main"):
    """(records, runs, firsts): the records the earlier weekly runs on the default branch kept from
    HISTORY_DAYS days before `until`, how many runs' artifacts were read, and for each test they
    listed as flaky the set of first days they gave it (a fixed test's first day after its fix can
    differ from the one before it)."""
    start = until - timedelta(days=HISTORY_DAYS - 1)
    # An artifact holds the week before the day it was made, so one made up to 7 days after `start`'s
    # week began can still hold records of the window.
    kept = _artifacts(api, repository, (start - timedelta(days=7)).isoformat(), branches=artifact_branches(branch))
    found, firsts = [], {}
    for artifact in kept:
        for data in _documents(artifact, key, repository):
            found += [record for record in data.get("records", []) if record.get("date", "") >= start.isoformat()]
            for row in data.get("flaky", []):
                if row.get("first") and not row.get("state", "").startswith("quarantined"):
                    firsts.setdefault(row["test"], set()).add(_day(row["first"]))
    return merge(found), len(kept), firsts


# ---- the command -----------------------------------------------------------------------------

def overdue(path):
    """Exit status 1, with an error on the run for each, when a listed test is past its deadline."""
    with open(path, encoding="utf-8") as stream:
        data = json.load(stream)
    rows = [row for row in data.get("flaky", []) if row.get("overdue")]
    for row in rows:
        print(f"::error title=Flaky test past its deadline::{row['test']} ({row['owner']}, {row['state']}, "
              f"deadline {row['deadline']}): fix or quarantine it and record which in tools/flaky_tests.toml")
    history = data.get("history", "read")
    logs = data.get("logs", {})
    if history.startswith("failed"):
        print(f"::error title=Deadlines not all checked::the earlier weekly runs' records could not be read ({history}), "
              "so a test seen only in them is missing from the list; run the workflow again")
    if logs.get("errors"):
        print(f"::error title=Deadlines not all checked::{logs['errors']} requests for a job log failed, so this "
              "week's records are not complete; run the workflow again")
    if logs.get("unread") or logs.get("unconfirmed"):
        print(f"::warning title=Not every log read::{logs.get('unread', 0)} failed jobs' logs and "
              f"{logs.get('unconfirmed', 0)} passed tries' logs were not read (the limit, or no log)")
    if not (rows or history.startswith("failed") or logs.get("errors")):
        print("No flaky test is past its deadline.")
    return 1 if rows or history.startswith("failed") or logs.get("errors") else 0


def trend(api, key, repository=REPOSITORY, branch="main"):
    """A table of the counts each weekly run on the default branch kept, newest first."""
    lines = ["| Week | Flaky | New | Past the deadline | Quarantined | Failed jobs that passed again | On more than one branch |",
             "|---|---:|---:|---:|---:|---:|---:|"]
    for artifact in _artifacts(api, repository, branches=artifact_branches(branch)):
        for data in _documents(artifact, key, repository):
            counts = data["summary"]
            lines.append(f"| {data['since']} to {data['until']} | {counts['flaky']} | {counts['new']} | "
                         f"{counts['overdue']} | {counts['quarantined']} | {counts['failures_passed_again']} | "
                         f"{counts['candidates']} |")
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true", help="check the form of tools/flaky_tests.toml")
    group.add_argument("--log", metavar="FILE", help="list the failed tests a job's log names")
    group.add_argument("--overdue", metavar="FILE", help="fail when a test in a weekly run's list is past its deadline")
    group.add_argument("--trend", action="store_true", help="the counts of the weekly runs on the default branch, for #550")
    args = parser.parse_args(argv)
    if args.check:
        found = problems()
        for problem in found:
            print(f"tools/flaky_tests.toml: {problem}", file=sys.stderr)
        if not found:
            print(f"tools/flaky_tests.toml: {len(load())} tests, in order.")
        return 1 if found else 0
    if args.log:
        for test, detail in failed_tests(Path(args.log).read_text(encoding="utf-8", errors="replace"), ROOT):
            print(f"{test}  [{owner_of(test)}{', ' + detail if detail else ''}]")
        return 0
    if args.overdue:
        return overdue(args.overdue)
    from tools.ci_failures import api, default_branch
    print("\n".join(trend(api, token(), branch=default_branch(api))))
    return 0


if __name__ == "__main__":
    sys.path.insert(0, str(ROOT))
    sys.exit(main())
