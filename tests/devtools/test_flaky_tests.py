"""tools/flaky_tests.py: the failed tests a CI log names, the list of flaky tests and the file of decisions (#1073)."""
from contextlib import redirect_stdout
from datetime import date
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock
import urllib.error
import zipfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from tools import flaky_tests  # noqa: E402

STAMP = "2026-12-01T10:00:00.1234567Z "


def log(*lines):
    """A job log as the API gives it: a time stamp on every line, a byte order mark on the first."""
    return "﻿" + "\n".join(STAMP + line for line in lines) + "\n"


def tests_in(*lines, root=None):
    return flaky_tests.failed_tests(log(*lines), root)


class LogTests(unittest.TestCase):
    def test_cargo_test_names_the_crate_from_its_step_and_the_target_it_ran(self):
        found = tests_in(
            "##[group]Run cargo test --locked --manifest-path native/adapters/Cargo.toml",
            "\x1b[36;1mcargo test --locked --manifest-path native/adapters/Cargo.toml\x1b[0m",
            "##[endgroup]",
            "     Running unittests src/lib.rs (target/debug/deps/astarot_adapters-1)",
            "test osc::tests::a_port_is_kept ... FAILED",
            r"     Running tests\obs.rs (target\debug\deps\obs-2.exe)",
            "test the_page_refuses_invalid_tokens ... ok",
            "test the_page_accepts_the_token_and_protects_the_response ... FAILED",
            "failures:",
            "    the_page_accepts_the_token_and_protects_the_response",
        )
        self.assertEqual(found, [("native/adapters/src/lib.rs::osc::tests::a_port_is_kept", ""),
                                 ("native/adapters/tests/obs.rs::the_page_accepts_the_token_and_protects_the_response", "")])

    def test_a_step_that_tests_two_crates_names_the_target_only(self):
        found = tests_in(
            "##[group]Run cargo test --manifest-path native/a/Cargo.toml && cargo test --manifest-path native/b/Cargo.toml",
            "     Running tests/x.rs (target/debug/deps/x-1)",
            "test y ... FAILED",
        )
        self.assertEqual(found, [("tests/x.rs::y", "")])

    def test_cargo_nextest_names_the_binary_and_does_not_count_the_tests_own_output(self):
        found = tests_in(
            "##[group]Run cargo nextest run --locked --manifest-path native/core/Cargo.toml --profile ci",
            "    Starting 719 tests across 55 binaries (6 tests skipped)",
            "        FAIL [  10.115s] (445/719) astarot-core::realtime_asr the_captions_listen_unless_overridden",
            "  stdout ───",
            "    test the_captions_listen_unless_overridden ... FAILED",
            "     TIMEOUT [  60.000s] astarot-core controller::tests::a_stop_waits",
            "  TRY 1 FAIL [   1.000s] (3/9) astarot-core::bin/astarot-host starts",
            "        PASS [   0.100s] (4/9) astarot-core::voice something_else",
            "     Summary [  91.345s] 719 tests run: 718 passed, 1 failed, 6 skipped",
            "        FAIL [  10.115s] (445/719) astarot-core::realtime_asr the_captions_listen_unless_overridden",
        )
        self.assertEqual([test for test, _ in found], [
            "native/core/tests/realtime_asr.rs::the_captions_listen_unless_overridden",
            "native/core/src/lib.rs::controller::tests::a_stop_waits",
            "native/core/src/bin/astarot-host.rs::starts",
        ])

    def test_vitest_names_the_file_and_the_titles(self):
        found = tests_in(
            "   × Mic input's model is the setup's 13ms",
            "⎯⎯⎯⎯⎯⎯⎯ Failed Tests 2 ⎯⎯⎯⎯⎯⎯⎯",
            " FAIL  src-ui/logics/voice/recommendedModels.test.ts > Mic input's model is the setup's",
            " FAIL  src-ui/views/Page.test.ts > a page > opens",
            " FAIL  src-ui/views/Broken.test.ts [ src-ui/views/Broken.test.ts ]",
        )
        self.assertEqual([test for test, _ in found], [
            "src-ui/logics/voice/recommendedModels.test.ts::Mic input's model is the setup's",
            "src-ui/views/Page.test.ts::a page > opens",
        ])

    def test_playwright_gives_one_test_failed_in_two_browsers_once(self):
        found = tests_in(
            r"  ✘  17 [chromium] › tests\integration\ocrSetup.spec.ts:8:1 › chat reading offers its models (16.5s)",
            "  ok   5 [chromium] › tests/integration/autoSave.spec.ts:164:1 › the settings save by themselves (2.1s)",
            "  2 failed",
            "    [chromium] › tests/integration/ocrSetup.spec.ts:8:1 › chat reading offers its models ",
            "    [webkit] › tests/integration/ocrSetup.spec.ts:8:1 › chat reading offers its models ",
            "    [webkit] › messagePipeline.spec.ts:10:1 › a rail › a message is read once ",
            "  55 passed (3.7m)",
        )
        self.assertEqual(found, [("tests/integration/ocrSetup.spec.ts::chat reading offers its models", "chromium, webkit"),
                                 ("tests/integration/messagePipeline.spec.ts::a rail › a message is read once", "webkit")])

    def test_pytest_leaves_out_the_parameters_and_finds_a_file_outside_its_root(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "tests/platform").mkdir(parents=True)
            (root / "tests/platform/test_teardown.py").write_text("def test_teardown_stops(tmp_path):\n    pass\n", encoding="utf-8")
            found = tests_in(
                "FAILED tests/voice/test_contracts.py::test_the_variable[a-b] - AssertionError: assert 1 == 2",
                r"FAILED tests\voice\test_contracts.py::TestX::test_y",
                "FAILED tests/voice::test_teardown_stops[False-False] - ValueError: invalid literal",
                "FAILED tests/voice::test_nowhere - ValueError",
                "FAILED tests/voice/test_ids.py::test_nested[a[b]] - AssertionError: x[1] - y",
                "FAILED tests/voice/test_ids.py::test_spaced[a b]",
                root=root,
            )
        self.assertEqual([test for test, _ in found], [
            "tests/voice/test_contracts.py::test_the_variable",
            "tests/voice/test_contracts.py::TestX::test_y",
            "tests/platform/test_teardown.py::test_teardown_stops",
            "tests/voice::test_nowhere",
            "tests/voice/test_ids.py::test_nested",
            "tests/voice/test_ids.py::test_spaced",
        ])

    def test_unittest_names_the_file_in_tests_devtools(self):
        found = tests_in(
            "FAIL: test_check (test_spec_diagrams.SpecDiagramsTests.test_check)",
            "ERROR: test_old (test_old_style.OldTests)",
            "FAIL: test_sub (tests.voice.test_x.XTests.test_sub) [astarot-voice]",
        )
        self.assertEqual([test for test, _ in found], [
            "tests/devtools/test_spec_diagrams.py::SpecDiagramsTests::test_check",
            "tests/devtools/test_old_style.py::OldTests::test_old",
            "tests/voice/test_x.py::XTests::test_sub",
        ])

    def test_a_log_without_failed_tests_names_none(self):
        self.assertEqual(tests_in("test result: ok. 131 passed; 0 failed", "##[error]Process completed with exit code 1."), [])

    def test_the_owner_is_the_side_the_file_is_on(self):
        self.assertEqual(flaky_tests.owner_of("native/core/tests/voice.rs::x"), "rust")
        self.assertEqual(flaky_tests.owner_of("src-tauri/src/lib.rs::x"), "rust")
        self.assertEqual(flaky_tests.owner_of("tests/x.rs::y"), "rust", "a cargo test of a step that ran two crates")
        self.assertEqual(flaky_tests.owner_of("?::y"), "rust", "a cargo test whose target was not named")
        self.assertEqual(flaky_tests.owner_of("src-ui/logics/a.test.ts::x"), "ts")
        self.assertEqual(flaky_tests.owner_of("tests/integration/a.spec.ts::x"), "ts")
        self.assertEqual(flaky_tests.owner_of("tests/devtools/test_a.py::A::x"), "python")


class RegisterTests(unittest.TestCase):
    def check(self, text, files=None, today=date(2026, 12, 3)):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for name, content in (files or {}).items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(content, encoding="utf-8")
            (root / "flaky.toml").write_text(text, encoding="utf-8")
            return flaky_tests.problems(root / "flaky.toml", root, today)

    def test_the_repositorys_list_is_in_order(self):
        self.assertEqual(flaky_tests.problems(), [])

    def test_each_state_with_what_it_needs_is_in_order(self):
        found = self.check("""
[[tests]]
test = "native/a/tests/b.rs::fixed_one"
state = "fixed"
fixed = 2026-11-28
pull_request = 1416

[[tests]]
test = "native/a/tests/b.rs::skipped_one"
state = "quarantined"
issue = 1500
reason = "Waits for a fixed time."

[[tests]]
test = "tests/integration/c.spec.ts::a rail › opens"
state = "open"
owner = "rust"
deadline = 2026-12-20
reason = "Failed on three branches; the core answers late."
""", {"native/a/tests/b.rs": '#[ignore = "flaky, #1500"]\nfn skipped_one() {}\n', "tests/integration/c.spec.ts": "test('opens')"})
        self.assertEqual(found, [])

    def test_a_wrong_form_is_said_for_each_entry(self):
        found = self.check("""
[[tests]]
test = "no-separator"
state = "open"

[[tests]]
test = "native/a.rs::x"
state = "done"

[[tests]]
test = "native/a.rs::y"
state = "fixed"
fixed = "2026-11-28"
owner = "me"
colour = "red"

[[tests]]
test = "native/a.rs::y"
state = "fixed"
fixed = 2026-12-04
pull_request = 0

[[tests]]
test = "native/a.rs::z"
state = "open"
reason = " "

[[tests]]
test = "native/a.rs::w"
state = "open"
deadline = 2026-12-20T00:00:00Z
reason = "r"
""", {"native/a.rs": ""})
        expected = [
            "entry 1 (no-separator): `test` is not <file>::<name>",
            "entry 2 (native/a.rs::x): `state` is not one of open, fixed, quarantined",
            "entry 3 (native/a.rs::y): unknown fields ['colour']",
            "entry 3 (native/a.rs::y): `owner` is not one of rust, ts, python",
            "entry 3 (native/a.rs::y): `fixed` is not a date (YYYY-MM-DD, without quotes)",
            "entry 3 (native/a.rs::y): a test that is fixed needs `pull_request`",
            "entry 4 (native/a.rs::y): the test is listed twice",
            "entry 4 (native/a.rs::y): `pull_request` is not an issue or pull request number",
            "entry 4 (native/a.rs::y): `fixed` is a day still to come",
            "entry 5 (native/a.rs::z): `reason` is empty",
            "entry 5 (native/a.rs::z): a test that is open needs `deadline`",
            "entry 6 (native/a.rs::w): `deadline` is not a date (YYYY-MM-DD, without quotes)",
        ]
        self.assertEqual(found, expected)

    def test_a_quarantined_test_must_be_in_its_file_and_the_file_must_name_its_issue(self):
        entry = '[[tests]]\ntest = "native/a/tests/b.rs::skipped_one"\nstate = "quarantined"\nissue = 1500\nreason = "r"\n'
        self.assertEqual(self.check(entry, {"native/a/tests/b.rs": "#[ignore]\nfn skipped_one() {}\n"}),
                         ["entry 1 (native/a/tests/b.rs::skipped_one): native/a/tests/b.rs does not name #1500, the issue its skip is tracked in"])
        self.assertEqual(self.check(entry, {"native/a/tests/b.rs": "// #1500\nfn another() {}\n"}),
                         ["entry 1 (native/a/tests/b.rs::skipped_one): native/a/tests/b.rs does not hold the test `skipped_one`"])
        self.assertEqual(self.check(entry), ["entry 1 (native/a/tests/b.rs::skipped_one): native/a/tests/b.rs is not a file"])

    def test_wrong_types_are_said_rather_than_stopping_the_check(self):
        self.assertEqual(self.check('tests = [1]\n'), ["entry 1: not a [[tests]] table"])
        self.assertEqual(self.check('tests = "x"\n'), ["`tests` is not a list of [[tests]] tables"])
        self.assertEqual(self.check('[[tests]]\ntest = 123\nstate = "open"\n'), ["entry 1: `test` is not a string"])
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "flaky.toml"
            path.write_text('tests = [1, {test = 2}, {test = "native/a.rs::t", state = "open"}]\n', encoding="utf-8")
            self.assertEqual(list(flaky_tests.load(path)), ["native/a.rs::t"], "the weekly run skips what the check refuses")

    def test_a_file_that_is_not_toml_is_one_problem(self):
        found = self.check("[[tests]\n")
        self.assertEqual(len(found), 1)
        self.assertIn("flaky.toml", found[0])

    def test_the_command_says_whether_the_list_is_in_order(self):
        with redirect_stdout(io.StringIO()) as out:
            self.assertEqual(flaky_tests.main(["--check"]), 0)
        self.assertIn("tools/flaky_tests.toml", out.getvalue())


def run(id, conclusion="failure", attempt=1, branch="feature", path=".github/workflows/voice-tests.yml"):
    return {"id": id, "conclusion": conclusion, "run_attempt": attempt, "head_branch": branch, "path": path}


def job(id, name, attempt, conclusion, created="2026-12-01T10:00:00Z"):
    return {"id": id, "name": name, "run_attempt": attempt, "conclusion": conclusion, "created_at": created,
            "html_url": f"https://github.com/o/r/actions/runs/1/job/{id}"}


FAILED = log("##[group]Run cargo test --manifest-path native/a/Cargo.toml", "     Running tests/b.rs (x)", "test flaky ... FAILED")
PASSED = log("##[group]Run cargo test --manifest-path native/a/Cargo.toml", "     Running tests/b.rs (x)", "test flaky ... ok")


class RecordTests(unittest.TestCase):
    def test_a_failed_job_that_passed_when_run_again_links_the_try_that_passed(self):
        runs = [run(1, "success", 2), run(2), run(3, "success"), run(4, path=".github/workflows/repo-checks.yml")]
        jobs = {1: [job(11, "crates", 1, "failure"), job(12, "crates", 2, "success")],
                2: [job(21, "crates", 1, "failure"), job(22, "headless", 1, "success")],
                4: [job(41, "checks", 1, "failure")]}
        read = []

        def log_of(j):
            read.append(j["id"])
            return FAILED if j["conclusion"] == "failure" else PASSED

        logs = flaky_tests.Logs(log_of)
        found = flaky_tests.records(runs, lambda r: jobs[r["id"]], logs)
        self.assertEqual((logs.unread, logs.unconfirmed, logs.errors), (0, 0, 0))
        self.assertEqual(sorted(read), [11, 12, 21], "failed jobs of workflows that run tests, and the try that passed")
        by_job = {record["job_id"]: record for record in found}
        self.assertEqual(by_job[11]["again"], "https://github.com/o/r/actions/runs/1/job/12")
        self.assertEqual(by_job[21]["again"], "")
        self.assertEqual(by_job[11]["test"], "native/a/tests/b.rs::flaky")
        self.assertEqual(by_job[11]["date"], "2026-12-01")
        self.assertEqual(by_job[11]["workflow"], "voice-tests.yml")

    def test_the_limit_counts_every_log_and_the_jobs_that_passed_again_and_default_branch_come_first(self):
        runs = [run(1, branch="feature"), run(2, branch="main"), run(3, "success", 2, branch="old")]
        jobs = {1: [job(11, "a", 1, "failure", "2026-12-02T00:00:00Z")],
                2: [job(21, "a", 1, "failure", "2026-11-30T00:00:00Z")],
                3: [job(31, "a", 1, "failure", "2026-11-29T00:00:00Z"), job(32, "a", 2, "success")]}
        read = []

        def log_of(j):
            read.append(j["id"])
            return None if j["id"] == 21 else FAILED if j["conclusion"] == "failure" else PASSED

        logs = flaky_tests.Logs(log_of, limit=3)
        found = flaky_tests.records(runs, lambda r: jobs[r["id"]], logs, branch="main")
        self.assertEqual(read, [31, 32, 21], "the try that passed is read with the failure it answers, and counts")
        self.assertEqual(logs.counts(), {"read": 3, "limit": 3, "unread": 2, "unconfirmed": 0, "errors": 0},
                         "one log gone, one over the limit")
        self.assertEqual([record["job_id"] for record in found], [31])

    def test_a_failed_request_is_counted_and_the_other_logs_are_read(self):
        runs = [run(1), run(2)]
        jobs = {1: [job(11, "a", 1, "failure", "2026-12-02T00:00:00Z")], 2: [job(21, "a", 1, "failure", "2026-12-01T00:00:00Z")]}

        def log_of(j):
            if j["id"] == 11:
                raise urllib.error.HTTPError("https://api.github.com/x", 502, "Bad Gateway", {}, io.BytesIO(b""))
            return FAILED

        logs = flaky_tests.Logs(log_of)
        found = flaky_tests.records(runs, lambda r: jobs[r["id"]], logs)
        self.assertEqual([record["job_id"] for record in found], [21])
        self.assertEqual((logs.unread, logs.errors), (1, 1))

    def test_a_test_that_failed_again_in_the_try_that_passed_gets_no_link(self):
        # The job passed on its second try, but a step that may fail (continue-on-error) failed
        # again with the same test in it; the other test did pass.
        runs = [run(1, "success", 2)]
        both = log("##[group]Run cargo nextest run --manifest-path native/core/Cargo.toml --profile ci",
                   "        FAIL [   1.000s] (1/9) astarot-core::voice a_wait",
                   "##[group]Run cargo test --manifest-path native/core/Cargo.toml --test pipeline_overhead -- --ignored",
                   "     Running tests/pipeline_overhead.rs (x)", "test measures ... FAILED")
        overhead = log("##[group]Run cargo test --manifest-path native/core/Cargo.toml --test pipeline_overhead -- --ignored",
                       "     Running tests/pipeline_overhead.rs (x)", "test measures ... FAILED")
        jobs = {1: [job(11, "core-integration", 1, "failure"), job(12, "core-integration", 2, "success")]}
        asked = []

        def log_of(j):
            asked.append(j["id"])
            return both if j["id"] == 11 else overhead

        logs = flaky_tests.Logs(log_of)
        found = flaky_tests.records(runs, lambda r: jobs[r["id"]], logs)
        self.assertEqual({item["test"]: item["again"] for item in found},
                         {"native/core/tests/voice.rs::a_wait": "https://github.com/o/r/actions/runs/1/job/12",
                          "native/core/tests/pipeline_overhead.rs::measures": ""})
        earlier = [dict(item, again="", job="core-integration") for item in found]
        updated = flaky_tests.rechecked(earlier, runs, lambda r: jobs[r["id"]], logs)
        self.assertEqual([item["test"] for item in updated], ["native/core/tests/voice.rs::a_wait"])
        self.assertEqual(asked, [11, 12], "each log is read once, and kept for the next use")

    def test_a_passed_try_whose_log_cannot_be_read_gives_no_link(self):
        runs = [run(1, "success", 2)]
        jobs = {1: [job(11, "crates", 1, "failure"), job(12, "crates", 2, "success")]}
        logs = flaky_tests.Logs(lambda j: FAILED if j["id"] == 11 else None)
        [record] = flaky_tests.records(runs, lambda r: jobs[r["id"]], logs)
        self.assertEqual((record["again"], logs.unconfirmed), ("", 1))
        logs = flaky_tests.Logs(lambda j: None)
        self.assertEqual(flaky_tests.rechecked([record], runs, lambda r: jobs[r["id"]], logs), [])
        self.assertEqual(logs.unconfirmed, 1)

    def test_a_later_try_that_failed_after_a_weekly_run_read_the_run_is_found(self):
        # Try 1 failed (kept by the earlier weekly run as job 11), try 2 failed in another test,
        # try 3 passed.
        runs = [run(1, "success", 3)]
        jobs = {1: [job(11, "crates", 1, "failure"), job(15, "crates", 2, "failure"), job(16, "crates", 3, "success")]}
        read = []

        def log_of(j):
            read.append(j["id"])
            return FAILED if j["conclusion"] == "failure" else PASSED

        found = flaky_tests.records(runs, lambda r: jobs[r["id"]], flaky_tests.Logs(log_of), skip={11})
        self.assertEqual([(item["job_id"], item["again"]) for item in found], [(15, "https://github.com/o/r/actions/runs/1/job/16")])
        self.assertEqual(read, [15, 16], "the failure kept already is not read again")

    def test_a_failure_kept_by_two_runs_is_counted_once_and_a_pass_on_a_rerun_is_kept(self):
        record = {"job_id": 1, "test": "t", "again": ""}
        self.assertEqual(flaky_tests.merge([record], [dict(record, again="x"), {"job_id": 2, "test": "t"}]),
                         [dict(record, again="x"), {"job_id": 2, "test": "t"}])
        self.assertEqual(flaky_tests.merge([dict(record, again="x")], [record]), [dict(record, again="x")])

    def test_a_run_run_again_after_a_weekly_run_read_it_is_found_passed(self):
        earlier = [{"test": "a", "job": "crates", "job_id": 11, "run_id": 1, "attempt": 1, "again": ""},
                   {"test": "b", "job": "crates", "job_id": 21, "run_id": 2, "attempt": 1, "again": ""},
                   {"test": "c", "job": "crates", "job_id": 31, "run_id": 3, "attempt": 1, "again": "kept"},
                   {"test": "d", "job": "headless", "job_id": 12, "run_id": 1, "attempt": 1, "again": ""}]
        runs = [run(1, "success", 2), run(2, "failure", 1), run(3, "success", 2)]
        jobs = {1: [job(11, "crates", 1, "failure"), job(13, "crates", 2, "success"), job(12, "headless", 1, "failure"),
                    job(14, "headless", 2, "failure")]}
        asked = []

        def jobs_of(r):
            asked.append(r["id"])
            return jobs[r["id"]]

        updated = flaky_tests.rechecked(earlier, runs, jobs_of, flaky_tests.Logs(lambda j: ""))
        self.assertEqual([(item["test"], item["again"]) for item in updated], [("a", "https://github.com/o/r/actions/runs/1/job/13")])
        self.assertEqual(earlier[0]["again"], "", "the earlier record itself is left as it was")
        self.assertEqual(asked, [1, 1], "a run not run again, or a record that passed already, is not asked about")


def record(test, day, branch="feature", again=False, job_id=None):
    return {"test": test, "detail": "", "date": day, "branch": branch, "workflow": "voice-tests.yml", "job": "crates",
            "job_id": job_id or hash((test, day, branch, again)), "url": f"https://x/{day}", "again": "https://x/again" if again else ""}


TODAY = date(2026, 12, 7)
WEEK = date(2026, 12, 1)


class ListingTests(unittest.TestCase):
    def listing(self, found, register=None):
        return flaky_tests.listing(found, register or {}, TODAY, WEEK)

    def test_a_test_that_passed_again_is_listed_with_its_owner_and_a_deadline_from_that_failure(self):
        flaky, candidates = self.listing([record("native/a.rs::t", "2026-11-20"), record("native/a.rs::t", "2026-12-02", again=True),
                                          record("native/a.rs::t", "2026-12-05", "develop", again=True)])
        self.assertEqual(candidates, [])
        [row] = flaky
        self.assertEqual((row["owner"], row["state"], row["first"], row["deadline"], row["overdue"]),
                         ("rust", "new", date(2026, 12, 2), date(2026, 12, 16), False))
        self.assertEqual((row["failures"], row["again"], row["branches"]), (3, 2, ["develop", "feature"]))
        self.assertEqual(row["last"]["date"], "2026-12-05")

    def test_one_first_seen_before_this_week_is_open_and_past_its_deadline_after_fourteen_days(self):
        [row], _ = self.listing([record("src-ui/a.test.ts::t", "2026-11-22", again=True)])
        self.assertEqual((row["owner"], row["state"], row["deadline"], row["overdue"]), ("ts", "open", date(2026, 12, 6), True))
        [row], _ = self.listing([record("src-ui/a.test.ts::t", "2026-11-23", again=True)])
        self.assertFalse(row["overdue"], "the deadline's own day is not past it")

    def test_a_fixed_test_counts_only_what_failed_after_its_fix(self):
        register = {"native/a.rs::t": {"test": "native/a.rs::t", "state": "fixed", "fixed": date(2026, 11, 28), "pull_request": 1416}}
        flaky, candidates = self.listing([record("native/a.rs::t", "2026-11-28", again=True)], register)
        self.assertEqual((flaky, candidates), ([], []))
        [row], _ = self.listing([record("native/a.rs::t", "2026-11-28", again=True), record("native/a.rs::t", "2026-12-03", again=True)], register)
        self.assertEqual((row["state"], row["failures"], row["deadline"]), ("failed again after #1416", 1, date(2026, 12, 17)))

    def test_a_quarantined_test_has_no_deadline_and_is_listed_last(self):
        register = {"native/q.rs::t": {"state": "quarantined", "issue": 1500, "reason": "r"}}
        flaky, _ = self.listing([record("native/a.rs::t", "2026-12-02", again=True)], register)
        self.assertEqual([row["test"] for row in flaky], ["native/a.rs::t", "native/q.rs::t"])
        self.assertEqual((flaky[1]["state"], flaky[1]["deadline"], flaky[1]["overdue"], flaky[1]["last"]),
                         ("quarantined (#1500)", None, False, None))

    def test_an_open_entry_gives_its_owner_and_deadline_and_is_listed_without_failures(self):
        register = {"tests/integration/a.spec.ts::t": {"state": "open", "owner": "rust", "deadline": date(2026, 12, 6), "reason": "r"}}
        [row], _ = self.listing([], register)
        self.assertEqual((row["owner"], row["state"], row["deadline"], row["overdue"], row["failures"]), ("rust", "open", date(2026, 12, 6), True, 0))

    def test_a_test_still_listed_keeps_the_first_day_an_earlier_run_gave_it(self):
        found = [record("native/a.rs::t", "2026-12-02", again=True)]
        [row], _ = flaky_tests.listing(found, {}, date(2026, 12, 14), date(2026, 12, 8), {"native/a.rs::t": {date(2026, 11, 10)}})
        self.assertEqual((row["first"], row["deadline"], row["overdue"], row["state"]), (date(2026, 11, 10), date(2026, 11, 24), True, "open"))
        register = {"native/a.rs::t": {"state": "fixed", "fixed": date(2026, 11, 20), "pull_request": 9}}
        [row], _ = flaky_tests.listing(found, register, date(2026, 12, 14), date(2026, 12, 8), {"native/a.rs::t": {date(2026, 11, 10)}})
        self.assertEqual(row["first"], date(2026, 12, 2), "a first day before the fix does not count")
        flaky, _ = flaky_tests.listing([record("native/a.rs::t", "2026-12-02")], {}, date(2026, 12, 14), date(2026, 12, 8),
                                       {"native/a.rs::t": {date(2026, 11, 10)}})
        self.assertEqual(flaky, [], "a test with no failure that passed again in the 28 days leaves the list")

    def test_a_fixed_test_keeps_its_first_day_after_the_fix_when_one_before_it_was_also_given(self):
        # Failed 11-10, fixed 11-20, failed again 11-22 and 12-16: on 12-21 the 11-22 record is out
        # of the 28 days, and the earlier runs gave both 11-10 (before the fix) and 11-22.
        register = {"native/a.rs::t": {"state": "fixed", "fixed": date(2026, 11, 20), "pull_request": 9}}
        firsts = {"native/a.rs::t": {date(2026, 11, 10), date(2026, 11, 22)}}
        [row], _ = flaky_tests.listing([record("native/a.rs::t", "2026-12-16", again=True)], register,
                                       date(2026, 12, 21), date(2026, 12, 15), firsts)
        self.assertEqual((row["first"], row["deadline"], row["overdue"]), (date(2026, 11, 22), date(2026, 12, 6), True))

    def test_a_test_failed_on_two_branches_this_week_is_a_candidate_until_it_is_in_the_list(self):
        found = [record("native/a.rs::t", "2026-12-02", "develop"), record("native/a.rs::t", "2026-12-03", "feature"),
                 record("native/b.rs::t", "2026-11-25", "develop"), record("native/b.rs::t", "2026-12-03", "feature"),
                 record("native/c.rs::t", "2026-12-02"), record("native/c.rs::t", "2026-12-03")]
        flaky, candidates = self.listing(found)
        self.assertEqual(flaky, [])
        self.assertEqual([(row["test"], row["failures"], row["branches"]) for row in candidates],
                         [("native/a.rs::t", 2, ["develop", "feature"])], "the failures must be this week's, on two branches")
        register = {"native/a.rs::t": {"state": "open", "deadline": date(2026, 12, 20), "reason": "r"}}
        flaky, candidates = self.listing(found, register)
        self.assertEqual(([row["test"] for row in flaky], candidates), (["native/a.rs::t"], []))

    def test_a_candidate_that_failed_on_more_days_comes_first(self):
        found = [record("native/burst.rs::t", "2026-12-02", branch) for branch in ("a", "b", "c", "develop")]
        found += [record("native/spread.rs::t", "2026-12-01", "a"), record("native/spread.rs::t", "2026-12-04", "develop")]
        _, candidates = self.listing(found)
        self.assertEqual([(row["test"], row["days"]) for row in candidates], [("native/spread.rs::t", 2), ("native/burst.rs::t", 1)])

    def test_past_the_deadline_comes_first(self):
        flaky, _ = self.listing([record("native/a.rs::t", "2026-12-02", again=True), record("native/a.rs::t", "2026-12-03", again=True),
                                 record("native/b.rs::t", "2026-11-20", again=True)])
        self.assertEqual([row["test"] for row in flaky], ["native/b.rs::t", "native/a.rs::t"])

    def test_the_counts_and_the_markdown(self):
        found = [record("native/a.rs::t", "2026-12-02", again=True, job_id=1), record("native/a.rs::t", "2026-11-20", again=True, job_id=2),
                 record("native/c.rs::x|y", "2026-12-02", "develop", job_id=3), record("native/c.rs::x|y", "2026-12-03", job_id=4)]
        flaky, candidates = self.listing(found)
        counts = flaky_tests.summary(flaky, candidates, found + [record("native/a.rs::t", "2026-12-08", again=True, job_id=5)],
                                     WEEK, TODAY)
        self.assertEqual(counts, {"flaky": 1, "new": 0, "overdue": 1, "quarantined": 0, "candidates": 1,
                                  "failures_passed_again": 1, "tests_passed_again": 1},
                         "a try made after the week's last day is the next week's")
        lines = flaky_tests.markdown(flaky, candidates, counts, {"read": 9, "limit": 300, "unread": 2, "unconfirmed": 1,
                                                                 "errors": 1}, "A note.")
        self.assertEqual(lines[0], "## Flaky tests (issue #1073)")
        self.assertIn("The logs of 2 failed jobs were not read (the limit of 300 logs, no log, or a failed request): "
                      "their tests are not counted.", lines)
        self.assertIn("The logs of 1 tries that passed when run again could not be read: the tests of the jobs before "
                      "them do not count as passed on a rerun.", lines)
        self.assertIn("1 requests for a log failed, so the deadline step fails: run the workflow again.", lines)
        self.assertIn("A note.", lines)
        self.assertIn("| `native/a.rs::t` | rust | open | 2026-12-04 **past** | 2 | [2](https://x/again) | 1 | [2026-12-02](https://x/2026-12-02) |", lines)
        self.assertIn("| `native/c.rs::x\\|y` | rust | 2 | 2 | develop, feature | [2026-12-03](https://x/2026-12-03) |", lines)

    def test_a_week_without_flaky_tests_says_so(self):
        counts = flaky_tests.summary([], [], [], WEEK, TODAY)
        none = {"read": 0, "limit": 300, "unread": 0, "unconfirmed": 0, "errors": 0}
        lines = flaky_tests.markdown([], [], counts, none)
        self.assertIn("No test failed and passed when run again.", lines)
        self.assertFalse([line for line in lines if "were not read" in line or "requests for a log" in line])


def artifact_zip(document):
    body = io.BytesIO()
    with zipfile.ZipFile(body, "w") as archive:
        archive.writestr("flaky-tests.json", json.dumps(document))
    return body.getvalue()


class HistoryTests(unittest.TestCase):
    def test_the_earlier_weekly_runs_records_from_the_last_28_days_are_read_back(self):
        def artifact(id, created, branch="develop", expired=False, head_repository=42):
            return {"id": id, "expired": expired, "created_at": f"{created}T00:20:00Z",
                    "workflow_run": {"head_branch": branch, "repository_id": 42, "head_repository_id": head_repository}}

        # A full first page, then the rest: every page is read, and the order the API gives is not trusted.
        pages = {1: [artifact(100 + i, "2026-09-01") for i in range(99)] + [artifact(4, "2026-11-30", branch="main")],
                 2: [artifact(1, "2026-12-07", branch="main"), artifact(2, "2026-12-07", expired=True), artifact(3, "2026-12-07", "feature"),
                     artifact(5, "2026-11-09", branch="develop"), artifact(6, "2026-12-07", branch="main", head_repository=7)]}
        bodies = {1: artifact_zip({"records": [record("a", "2026-12-01", job_id=1), record("a", "2026-11-09", job_id=2)],
                                   "flaky": [{"test": "a", "first": "2026-11-20", "state": "open"},
                                             {"test": "q", "first": "2026-11-01", "state": "quarantined (#1)"}]}),
                  4: artifact_zip({"records": [record("a", "2026-11-10", job_id=3), record("a", "2026-12-01", job_id=1)],
                                   "flaky": [{"test": "a", "first": "2026-11-12", "state": "open"}, {"test": "b", "first": None}]}),
                  5: artifact_zip({"records": [record("a", "2026-11-10", job_id=6)]})}
        asked = []

        def download(url, key):
            asked.append(int(url.split("/")[-2]))
            return bodies[asked[-1]]

        def api(path):
            return {"artifacts": pages[int(path.rsplit("page=", 1)[1])]}

        with mock.patch.object(flaky_tests, "download", download):
            found, kept, firsts = flaky_tests.history(api, "key", date(2026, 12, 7), "o/r")
        self.assertEqual((kept, sorted(asked)), (3, [1, 4, 5]),
                         "develop's unexpired artifacts made from 2026-11-03 on, not a fork's branch called develop")
        self.assertEqual(sorted(item["job_id"] for item in found), [1, 3, 6], "from 2026-11-10 on, each failure once")
        self.assertEqual(firsts, {"a": {date(2026, 11, 12), date(2026, 11, 20)}}, "every first day, not a quarantined test's")

    def test_an_artifact_listed_but_not_fetched_is_an_error_not_an_empty_week(self):
        listed = {"artifacts": [{"id": 7, "created_at": "2026-12-07T00:20:00Z",
                                 "workflow_run": {"head_branch": "develop", "repository_id": 1, "head_repository_id": 1}}]}
        with mock.patch.object(flaky_tests, "download", lambda url, key: None), self.assertRaises(OSError):
            flaky_tests.history(lambda path: listed, "key", date(2026, 12, 7), "o/r")

    def test_the_kept_document_holds_this_weeks_records_and_reads_as_json(self):
        found = [record("native/a.rs::t", "2026-12-02", again=True, job_id=1), record("native/a.rs::t", "2026-11-20", job_id=2)]
        flaky, candidates = flaky_tests.listing(found, {}, TODAY, WEEK)
        counts = flaky_tests.summary(flaky, candidates, found, WEEK, TODAY)
        updated = [record("native/b.rs::t", "2026-11-29", again=True, job_id=3)]
        logs = {"read": 2, "limit": 300, "unread": 0, "unconfirmed": 0, "errors": 0}
        kept = json.loads(json.dumps(flaky_tests.document(found, flaky, candidates, counts, WEEK, TODAY, "none", updated, logs)))
        self.assertEqual((kept["since"], kept["until"], kept["history"], kept["logs"]), ("2026-12-01", "2026-12-07", "none", logs))
        self.assertEqual([item["job_id"] for item in kept["records"]], [1, 3], "with the earlier failure found passed later")
        self.assertEqual(kept["flaky"][0]["deadline"], "2026-12-16")

    def test_the_deadline_step_fails_only_when_a_test_is_past_it(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "flaky-tests.json"
            path.write_text(json.dumps({"flaky": [{"test": "native/a.rs::t", "owner": "rust", "state": "open", "deadline": "2026-12-04",
                                                   "overdue": True}, {"test": "native/b.rs::t", "overdue": False}]}), encoding="utf-8")
            with redirect_stdout(io.StringIO()) as out:
                self.assertEqual(flaky_tests.main(["--overdue", str(path)]), 1)
            self.assertIn("::error title=Flaky test past its deadline::native/a.rs::t (rust, open, deadline 2026-12-04)", out.getvalue())
            self.assertNotIn("native/b.rs", out.getvalue())
            path.write_text(json.dumps({"flaky": [], "history": "none"}), encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(flaky_tests.main(["--overdue", str(path)]), 0)

    def test_the_deadline_step_fails_when_a_log_request_failed_and_warns_when_a_log_was_not_read(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "flaky-tests.json"
            path.write_text(json.dumps({"flaky": [], "history": "read", "logs": {"unread": 3, "unconfirmed": 1, "errors": 1}}),
                            encoding="utf-8")
            with redirect_stdout(io.StringIO()) as out:
                self.assertEqual(flaky_tests.main(["--overdue", str(path)]), 1)
            self.assertIn("::error title=Deadlines not all checked::1 requests for a job log failed", out.getvalue())
            self.assertIn("::warning title=Not every log read::3 failed jobs' logs and 1 passed tries' logs", out.getvalue())
            path.write_text(json.dumps({"flaky": [], "history": "read", "logs": {"unread": 3, "unconfirmed": 0, "errors": 0}}),
                            encoding="utf-8")
            with redirect_stdout(io.StringIO()) as out:
                self.assertEqual(flaky_tests.main(["--overdue", str(path)]), 0, "the limit alone warns")
            self.assertIn("No flaky test is past its deadline.", out.getvalue())

    def test_the_deadline_step_fails_when_the_earlier_records_could_not_be_read(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "flaky-tests.json"
            path.write_text(json.dumps({"flaky": [], "history": "failed: HTTP Error 502"}), encoding="utf-8")
            with redirect_stdout(io.StringIO()) as out:
                self.assertEqual(flaky_tests.main(["--overdue", str(path)]), 1)
        self.assertIn("::error title=Deadlines not all checked::", out.getvalue())
        self.assertIn("(failed: HTTP Error 502)", out.getvalue())

    def test_the_command_line_names_a_pytest_test_by_its_file_as_the_weekly_count_does(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "job.log"
            path.write_text(log("FAILED tests/voice::test_teardown_stops_owned_child_even_when_driver_exits_first[False-False] - x"),
                            encoding="utf-8")
            with redirect_stdout(io.StringIO()) as out:
                self.assertEqual(flaky_tests.main(["--log", str(path)]), 0)
        self.assertEqual(out.getvalue(), "tests/platform/test_native_driver_teardown.py::"
                                         "test_teardown_stops_owned_child_even_when_driver_exits_first  [python]\n")

    def test_a_log_file_is_read_from_the_command_line(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "job.log"
            path.write_text(log("  1 failed", "    [webkit] › startup.spec.ts:3:1 › the window opens "), encoding="utf-8")
            with redirect_stdout(io.StringIO()) as out:
                self.assertEqual(flaky_tests.main(["--log", str(path)]), 0)
        self.assertEqual(out.getvalue(), "tests/integration/startup.spec.ts::the window opens  [ts, webkit]\n")


if __name__ == "__main__":
    unittest.main()
