"""tools/ci_failures.py: the weekly count of CI failures per workflow and job."""
from contextlib import redirect_stdout
from datetime import date, datetime, timedelta, timezone
import io
import os
from pathlib import Path
import sys
import unittest
from unittest import mock
from urllib.parse import parse_qs, urlsplit

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from tools import ci_failures  # noqa: E402


def run(id, name, event="pull_request", branch="feature", conclusion="success", attempt=1):
    return {"id": id, "name": name, "event": event, "head_branch": branch, "conclusion": conclusion, "run_attempt": attempt}


def job(name, attempt, conclusion):
    return {"name": name, "run_attempt": attempt, "conclusion": conclusion}


DAY = datetime(2026, 11, 22, tzinfo=timezone.utc)


def created(seconds):
    return DAY + timedelta(seconds=seconds)


def stamp(text):
    return datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)


class FakeApi:
    """`actions/runs?created=A..B` as GitHub answers it: newest first, `total_count` stops at 2,500,
    and the pages after the 1,000th run are empty."""

    def __init__(self, times):
        self.runs = [{"id": i, "created_at": time} for i, time in enumerate(times)]
        self.windows, self.sizes = [], []

    def fetch(self, path):
        query = parse_qs(urlsplit(path).query)
        first, last = query["created"][0].split("..")
        page = int(query["page"][0])
        found = sorted((run for run in self.runs if stamp(first) <= run["created_at"] <= stamp(last)),
                       key=lambda run: run["created_at"], reverse=True)
        if page == 1:
            self.windows.append((first, last))
            self.sizes.append(len(found))
        shown = found[:ci_failures.API_LIMIT][(page - 1) * 100:page * 100]
        return {"total_count": min(len(found), 2500) if shown else 0, "workflow_runs": shown}


class CountTests(unittest.TestCase):
    def test_only_develops_pushes_and_pull_requests_are_counted(self):
        self.assertTrue(ci_failures.counted(run(1, "w", "push", "develop")))
        self.assertTrue(ci_failures.counted(run(2, "w", "pull_request")))
        self.assertFalse(ci_failures.counted(run(3, "w", "push", "feature")))
        self.assertFalse(ci_failures.counted(run(4, "w", "schedule", "develop")))

    def test_a_failure_that_passed_when_run_again_is_told_apart(self):
        runs = [
            run(1, "voice", conclusion="success", attempt=2),
            run(2, "voice", conclusion="failure"),
            run(3, "voice"),
        ]
        jobs = {
            1: [job("core (windows)", 1, "failure"), job("headless", 1, "success"), job("core (windows)", 2, "success")],
            2: [job("core (windows)", 1, "failure"), job("headless", 1, "failure")],
        }
        asked = []

        def jobs_of(r):
            asked.append(r["id"])
            return jobs[r["id"]]

        table, totals = ci_failures.tally(runs, jobs_of)
        self.assertEqual(asked, [1, 2], "a run that passed on its only try is not asked for its jobs")
        self.assertEqual(dict(table[("voice", "core (windows)")]), {"failed": 2, "passed_again": 1})
        self.assertEqual(dict(table[("voice", "headless")]), {"failed": 1})
        self.assertEqual(dict(totals), {"runs": 3, "tries": 4, "failed_tries": 2})

    def test_the_table_lists_the_most_failing_job_first(self):
        table = {("w", "a"): {"failed": 1, "passed_again": 0}, ("w", "b"): {"failed": 3, "passed_again": 2}}
        lines = ci_failures.markdown(table, {"runs": 9, "tries": 10, "failed_tries": 4}, date(2026, 11, 17), date(2026, 11, 23))
        self.assertEqual(lines[0], "## CI failures from 2026-11-17 to 2026-11-23")
        rows = [line for line in lines if line.startswith("| w |")]
        self.assertEqual(rows, ["| w | b | 3 | 2 |", "| w | a | 1 | 0 |"])

    def test_a_week_without_failures_says_so(self):
        lines = ci_failures.markdown({}, {"runs": 2, "tries": 2, "failed_tries": 0}, date(2026, 11, 17), date(2026, 11, 23))
        self.assertIn("No job failed.", lines)

    def test_every_page_of_a_window_is_read(self):
        api = FakeApi([created(minute * 60) for minute in range(101)])
        runs = ci_failures.runs_created(DAY, DAY + timedelta(days=1), "o/r", api.fetch)
        self.assertEqual(len(runs), 101)
        self.assertEqual(api.windows, [("2026-11-22T00:00:00Z", "2026-11-22T23:59:59Z")])

    def test_a_window_over_the_limit_is_halved_until_every_run_is_read(self):
        # 2,880 runs, one every 30 seconds: more than one query gives, and more than total_count tells.
        api = FakeApi([created(seconds) for seconds in range(0, 86400, 30)])
        runs = ci_failures.runs_created(DAY, DAY + timedelta(days=1), "o/r", api.fetch)
        self.assertEqual(sorted(run["id"] for run in runs), list(range(2880)))
        self.assertEqual(api.windows[0], ("2026-11-22T00:00:00Z", "2026-11-22T23:59:59Z"))
        read = sorted(window for window, size in zip(api.windows, api.sizes) if size <= ci_failures.API_LIMIT)
        self.assertEqual(read[0][0], "2026-11-22T00:00:00Z")
        self.assertEqual(read[-1][1], "2026-11-22T23:59:59Z")
        for before, after in zip(read, read[1:]):
            self.assertEqual(stamp(after[0]) - stamp(before[1]), timedelta(seconds=1), "the windows read meet without a gap or an overlap")

    def test_a_window_taken_over_the_limit_while_it_is_read_is_read_again_in_parts(self):
        # 1,000 runs fit at first; one created after the first page pushes the oldest out of reach.
        api = FakeApi([created(minute * 60) for minute in range(1000)])

        def fetch(path):
            answer = api.fetch(path)
            if len(api.runs) == 1000:
                api.runs.append({"id": 1000, "created_at": created(86399)})
            return answer

        runs = ci_failures.runs_created(DAY, DAY + timedelta(days=1), "o/r", fetch)
        self.assertEqual(sorted(run["id"] for run in runs), list(range(1001)))

    def test_a_run_read_twice_while_the_pages_move_is_counted_once(self):
        page_one = [{"id": i} for i in range(100)]
        pages = {1: page_one, 2: [page_one[-1], {"id": 100}]}

        def fetch(path):
            return {"total_count": 101, "workflow_runs": pages[int(path.rsplit("page=", 1)[1])]}

        self.assertEqual(len(ci_failures.runs_created(DAY, DAY + timedelta(days=1), "o/r", fetch)), 101)

    def test_a_second_over_the_limit_is_an_error_not_a_short_count(self):
        api = FakeApi([created(0) for _ in range(ci_failures.API_LIMIT + 1)])
        with self.assertRaises(RuntimeError):
            ci_failures.runs_created(DAY, DAY + timedelta(seconds=1), "o/r", api.fetch)


class MainTests(unittest.TestCase):
    def test_the_days_end_yesterday_so_that_the_weekly_runs_meet(self):
        asked = []

        def runs_created(start, end):
            asked.append((start, end))
            return []

        class Monday(datetime):
            @classmethod
            def now(cls, tz=None):
                return datetime(2026, 12, 7, 0, 17, tzinfo=timezone.utc)

        with mock.patch.object(ci_failures, "runs_created", runs_created), mock.patch.object(ci_failures, "datetime", Monday), \
                mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""}), redirect_stdout(io.StringIO()) as out:
            self.assertEqual(ci_failures.main([]), 0)
        self.assertEqual(asked, [(datetime(2026, 11, 30, tzinfo=timezone.utc), datetime(2026, 12, 7, tzinfo=timezone.utc))])
        self.assertIn("## CI failures from 2026-11-30 to 2026-12-06", out.getvalue())


if __name__ == "__main__":
    unittest.main()
