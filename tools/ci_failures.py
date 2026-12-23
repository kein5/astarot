"""Counts the CI failures of the last days, per workflow and job (the CI audit of 2026-11-22, item 7).

    python3 -m tools.ci_failures --days 7

It reads the workflow runs of the default branch's pushes and of pull requests through `gh api` (splitting the
days into windows small enough for the API to give every run), and for each run that failed or was
run again, the jobs of every try. It writes Markdown to stdout and to the job summary
($GITHUB_STEP_SUMMARY): per workflow and job, how many tries failed, and how many of those passed
when the same run was run again (a sign of a flaky test or a passing outage, not of a broken
change). The days are the whole days up to yesterday (UTC), so the weekly runs meet without a gap.

Then it reads the logs of the failed jobs of the workflows that run tests and lists the flaky tests
with their owners and deadlines (tools/flaky_tests.py, issue #1073). --json keeps this week's
records and the list for the next weekly runs (the artifact flaky-tests); --no-logs leaves the
logs alone and gives the first table only.
"""
import argparse
from collections import Counter
from datetime import datetime, timedelta, timezone
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import urllib.error
import zipfile

if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from tools import flaky_tests  # noqa: E402

REPOSITORY = "kein5/astarot"
DEFAULT_BRANCH = "main"
# The most runs the API gives for one query filtered by `created`: the pages after the 1,000th run come
# back empty. `total_count` stops at 2,500, so it tells only whether a window is over the limit.
API_LIMIT = 1000
# Fails on every pull request that waits for the code owner's label, so its failures say nothing
# about the CI. Its results after a label come from new runs, not from running the same run again.
WAITS_FOR_A_LABEL = ".github/workflows/code-owner-label.yml"


def api(path):
    result = subprocess.run(["gh", "api", path], capture_output=True, text=True, encoding="utf-8", check=True)
    return json.loads(result.stdout)


def default_branch(fetch=None, repository=REPOSITORY):
    """The repository's default branch from GitHub, falling back to DEFAULT_BRANCH."""
    fetch = fetch or api
    info = fetch(f"repos/{repository}")
    branch = info.get("default_branch") if isinstance(info, dict) else None
    return branch if isinstance(branch, str) and branch else DEFAULT_BRANCH


def midnight(day):
    """The start of `day` (a date) in UTC."""
    return datetime(day.year, day.month, day.day, tzinfo=timezone.utc)


def runs_created(start, end, repository=REPOSITORY, fetch=None):
    """The runs created from `start` up to, not including, `end` (UTC datetimes in whole seconds), every page.

    A busy day has more runs than the API gives for one query (from 1,161 to 3,459 a day from
    2026-11-28 to 12-01), so a window over the limit is halved until each part fits in it. A single
    second over the limit cannot be split and is an error, not a count that leaves runs out."""
    fetch = fetch or api
    last = end - timedelta(seconds=1)
    path = (f"repos/{repository}/actions/runs?created={start:%Y-%m-%dT%H:%M:%SZ}..{last:%Y-%m-%dT%H:%M:%SZ}"
            "&per_page=100")
    runs, page = [], 1
    while True:
        answer = fetch(f"{path}&page={page}")
        # Every page is checked: runs created while the pages are read can take the window over the
        # limit and push its oldest runs out of reach, so what was read of it is dropped.
        if answer["total_count"] > API_LIMIT:
            seconds = int((end - start).total_seconds())
            if seconds < 2:
                raise RuntimeError(f"more than {API_LIMIT} runs were created at {start:%Y-%m-%dT%H:%M:%SZ}; "
                                   "the API cannot give them all")
            middle = start + timedelta(seconds=seconds // 2)
            return runs_created(start, middle, repository, fetch) + runs_created(middle, end, repository, fetch)
        runs += answer["workflow_runs"]
        if len(answer["workflow_runs"]) < 100:
            # A run created while the pages are read moves the later ones down a place, so one can come twice.
            return list({run["id"]: run for run in runs}.values())
        page += 1


def run_jobs(run_id, fetch=None, repository=REPOSITORY):
    """Every job of every try of a run, every page: a run tried many times can have more than 100."""
    fetch = fetch or api
    jobs, page = [], 1
    while True:
        answer = fetch(f"repos/{repository}/actions/runs/{run_id}/jobs?filter=all&per_page=100&page={page}")
        jobs += answer["jobs"]
        if len(answer["jobs"]) < 100:
            return jobs
        page += 1


def counted(run, branch=DEFAULT_BRANCH):
    """Pushes to the default branch (or branches) and pull requests; not scheduled, released or dispatched runs,
    nor the check that waits for a label."""
    if run.get("path") == WAITS_FOR_A_LABEL:
        return False
    branches = {branch} if isinstance(branch, str) else set(branch)
    return (run["event"] == "push" and run["head_branch"] in branches) or run["event"] == "pull_request"


def tally(runs, jobs_of):
    """{(workflow, job): Counter(failed=, passed_again=)} and Counter(runs=, tries=, failed_tries=).

    `jobs_of(run)` gives the jobs of every try of a run that failed or was run again. A try failed
    when one of its jobs failed; a failed job passed again when a later try of the same run has a
    job of that name that passed."""
    table, totals = {}, Counter()
    for run in runs:
        tries = run.get("run_attempt") or 1
        totals["runs"] += 1
        totals["tries"] += tries
        if run.get("conclusion") != "failure" and tries == 1:
            continue
        jobs = jobs_of(run)
        failed_tries = {job["run_attempt"] for job in jobs if job["conclusion"] == "failure"}
        totals["failed_tries"] += len(failed_tries)
        for job in jobs:
            if job["conclusion"] != "failure":
                continue
            row = table.setdefault((run["name"], job["name"]), Counter())
            row["failed"] += 1
            if any(other["name"] == job["name"] and other["run_attempt"] > job["run_attempt"]
                   and other["conclusion"] == "success" for other in jobs):
                row["passed_again"] += 1
    return table, totals


def markdown(table, totals, since, until, branch=DEFAULT_BRANCH):
    lines = [f"## CI failures from {since:%Y-%m-%d} to {until:%Y-%m-%d}", "",
             f"{branch}'s pushes and pull requests: {totals['runs']} runs, {totals['tries']} tries, "
             f"{totals['failed_tries']} failed tries.", ""]
    if not table:
        return lines + ["No job failed.", ""]
    lines += ["| Workflow | Job | Failed tries | Passed when run again |", "|---|---|---:|---:|"]
    for (workflow, job), row in sorted(table.items(), key=lambda item: (-item[1]["failed"], item[0])):
        lines.append(f"| {workflow} | {job} | {row['failed']} | {row['passed_again']} |")
    return lines + ["", "A job that passed when run again failed for a passing reason: a flaky test "
                    "(the list of flaky tests names them) or an outage. Find what failed in the job's log.", ""]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--days", type=int, default=7)
    parser.add_argument("--json", metavar="FILE", help="keep this week's records of failed tests and the list of flaky tests here")
    parser.add_argument("--max-logs", type=int, default=300,
                        help="read at most this many job logs in all, failed jobs' and passed tries' "
                             "(each is an API request; GITHUB_TOKEN has 1,000 an hour)")
    parser.add_argument("--no-logs", action="store_true", help="count the jobs only, without the flaky tests")
    args = parser.parse_args(argv)
    until = datetime.now(timezone.utc).date() - timedelta(days=1)
    since = until - timedelta(days=args.days - 1)
    branch = default_branch()
    runs = [run for run in runs_created(midnight(since), midnight(until + timedelta(days=1))) if counted(run, branch)]
    asked = {}

    def jobs_of(run):
        if run["id"] not in asked:
            asked[run["id"]] = run_jobs(run["id"])
        return asked[run["id"]]

    # The job table goes out first: it needs no log, and the list's work cannot take it away.
    emit("\n".join(markdown(*tally(runs, jobs_of), since, until, branch=branch)) + "\n")
    if not args.no_logs:
        emit(flaky(runs, jobs_of, since, until, args.max_logs, args.json, branch=branch))
    return 0


def emit(text):
    """Print Markdown to stdout and add it to the job summary ($GITHUB_STEP_SUMMARY).

    Names in it come from the runs (job names, and test names from their logs), which a pull request
    controls, so on GitHub Actions the runner is told not to read workflow commands in them: a
    `##[warning]` in a test name would otherwise show as the weekly run's own annotation."""
    token = secrets.token_hex(16) if os.environ.get("GITHUB_ACTIONS") == "true" else ""
    if token:
        print(f"::stop-commands::{token}")
    print(text)
    if token:
        print(f"::{token}::")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as out:
            out.write(text)


def flaky(runs, jobs_of, since, until, max_logs, keep, branch=DEFAULT_BRANCH):
    """The list of flaky tests, from this week's logs and the records of the earlier weekly runs.

    The deadlines are compared with the day the count runs (UTC), not with `until`, the last day
    counted. The runs created in the RERUN_DAYS before this week are looked at again: a failure an
    earlier weekly run kept may have passed on a try made after that run, and a later try may have
    failed in a job that run did not see. Every log, this week's and those, shares `max_logs`."""
    key = flaky_tests.token()

    def log_of(job):
        return flaky_tests.job_log(job, key)

    logs = flaky_tests.Logs(log_of, max_logs)
    found = flaky_tests.records(runs, jobs_of, logs, branch=branch)
    updated, firsts = [], {}
    try:
        earlier, kept, firsts = flaky_tests.history(api, key, until, branch=branch)
        if earlier:
            start = since - timedelta(days=flaky_tests.RERUN_DAYS)
            history_branches = flaky_tests.artifact_branches(branch)
            before = [run for run in runs_created(midnight(start), midnight(since)) if counted(run, history_branches)]
            updated = flaky_tests.rechecked(earlier, before, jobs_of, logs)
            # Failed jobs of later tries that the earlier run did not see, each once.
            retried = [run for run in before if (run.get("run_attempt") or 1) > 1]
            updated += flaky_tests.records(retried, jobs_of, logs, skip={record["job_id"] for record in earlier}, branch=branch)
        history = "read" if kept else "none"
        note = (f"The list also reads the records that {kept} earlier weekly runs kept." if kept else
                "No earlier weekly run's records were found, so the list covers this week only.")
    except (subprocess.CalledProcessError, urllib.error.URLError, OSError, ValueError, KeyError, zipfile.BadZipFile) as error:
        earlier, history = [], f"failed: {error}"
        note = (f"The earlier weekly runs' records could not be read ({error}), so the list covers this week "
                "only, and the deadline step fails: a test seen only in those records could be past its deadline.")
    everything = flaky_tests.merge(found, updated, earlier)
    today = datetime.now(timezone.utc).date()
    rows, candidates = flaky_tests.listing(everything, flaky_tests.load(), today, since, firsts)
    counts = flaky_tests.summary(rows, candidates, everything, since, until)
    if keep:
        Path(keep).parent.mkdir(parents=True, exist_ok=True)
        with open(keep, "w", encoding="utf-8") as out:
            json.dump(flaky_tests.document(everything, rows, candidates, counts, since, until, history, updated,
                                           logs.counts()), out, indent=1)
    return "\n".join(flaky_tests.markdown(rows, candidates, counts, logs.counts(), note)) + "\n"


if __name__ == "__main__":
    sys.exit(main())
