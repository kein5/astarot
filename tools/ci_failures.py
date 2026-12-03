"""Counts the CI failures of the last days, per workflow and job (the CI audit of 2026-11-22, item 7).

    python3 -m tools.ci_failures --days 7

It reads the workflow runs of develop's pushes and of pull requests through `gh api` (splitting the
days into windows small enough for the API to give every run), and for each run that failed or was
run again, the jobs of every try. It writes a Markdown table to stdout and to the job summary
($GITHUB_STEP_SUMMARY): per workflow and job, how many tries failed, and how many of those passed
when the same run was run again (a sign of a flaky test or a passing outage, not of a broken
change). The days are the whole days up to yesterday (UTC), so the weekly runs meet without a gap.
It reads no logs; what failed inside a job is in its own log.
"""
import argparse
from collections import Counter
from datetime import datetime, timedelta, timezone
import json
import os
import subprocess
import sys

REPOSITORY = "kein5/astarot"
# The most runs the API gives for one query filtered by `created`: the pages after the 1,000th run come
# back empty. `total_count` stops at 2,500, so it tells only whether a window is over the limit.
API_LIMIT = 1000


def api(path):
    result = subprocess.run(["gh", "api", path], capture_output=True, text=True, encoding="utf-8", check=True)
    return json.loads(result.stdout)


def midnight(day):
    """The start of `day` (a date) in UTC."""
    return datetime(day.year, day.month, day.day, tzinfo=timezone.utc)


def runs_created(start, end, repository=REPOSITORY, fetch=api):
    """The runs created from `start` up to, not including, `end` (UTC datetimes in whole seconds), every page.

    A busy day has more runs than the API gives for one query (from 1,161 to 3,459 a day from
    2026-11-28 to 12-01), so a window over the limit is halved until each part fits in it. A single
    second over the limit cannot be split and is an error, not a count that leaves runs out."""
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


def counted(run):
    """develop's pushes and pull requests; not the scheduled, released or dispatched runs."""
    return (run["event"] == "push" and run["head_branch"] == "develop") or run["event"] == "pull_request"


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


def markdown(table, totals, since, until):
    lines = [f"## CI failures from {since:%Y-%m-%d} to {until:%Y-%m-%d}", "",
             f"develop's pushes and pull requests: {totals['runs']} runs, {totals['tries']} tries, "
             f"{totals['failed_tries']} failed tries.", ""]
    if not table:
        return lines + ["No job failed.", ""]
    lines += ["| Workflow | Job | Failed tries | Passed when run again |", "|---|---|---:|---:|"]
    for (workflow, job), row in sorted(table.items(), key=lambda item: (-item[1]["failed"], item[0])):
        lines.append(f"| {workflow} | {job} | {row['failed']} | {row['passed_again']} |")
    return lines + ["", "A job that passed when run again failed for a passing reason: a flaky test "
                    "(issue #861 lists the known ones) or an outage. Find what failed in the job's log.", ""]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--days", type=int, default=7)
    args = parser.parse_args(argv)
    until = datetime.now(timezone.utc).date() - timedelta(days=1)
    since = until - timedelta(days=args.days - 1)
    runs = [run for run in runs_created(midnight(since), midnight(until + timedelta(days=1))) if counted(run)]

    def jobs_of(run):
        return api(f"repos/{REPOSITORY}/actions/runs/{run['id']}/jobs?filter=all&per_page=100")["jobs"]

    text = "\n".join(markdown(*tally(runs, jobs_of), since, until)) + "\n"
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as out:
            out.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
