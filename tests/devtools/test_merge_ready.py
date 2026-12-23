"""tools/merge_ready.py answers from what GitHub reports: each condition for merging on its own."""
import contextlib
import copy
import io
from pathlib import Path
import sys
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import merge_ready  # noqa: E402

RUN = "https://github.com/kein5/astarot/actions/runs/7/job/8"


def check(name, conclusion="SUCCESS", required=False, started="2026-12-24T00:00:00Z", url=RUN):
    return {"name": name, "status": "COMPLETED" if conclusion else "QUEUED", "conclusion": conclusion,
            "startedAt": started, "detailsUrl": url, "isRequired": required}


def pull(*checks, **fields):
    return {"state": "OPEN", "isDraft": False, "baseRefName": "main", "headRefOid": "a" * 40, "mergeable": "MERGEABLE",
            "mergeStateStatus": "CLEAN", "body": "", "reviewThreads": {"nodes": []}, "reviews": {"nodes": []},
            "commits": {"nodes": [{"commit": {"oid": "a" * 40, "statusCheckRollup": {"contexts": {
                "nodes": list(checks) or [check("headless", required=True)]}}}}]}, **fields}


class Conditions(unittest.TestCase):
    def found(self, given, files=(), owners=("NOTICE.md", "distribution/")):
        return merge_ready.problems(given, list(files), list(owners))

    def refused(self, words, given, **more):
        found, _ = self.found(given, **more)
        self.assertEqual(len(found), 1, found)
        self.assertIn(words, found[0])

    def test_a_pull_request_that_meets_every_condition_is_ready(self):
        self.assertEqual(self.found(pull(check("headless", required=True), check("CodeRabbit", "NEUTRAL"),
                                         check("coverage", "SKIPPED"))), ([], []))

    def test_a_draft_and_a_closed_one_are_not(self):
        self.refused("draft", pull(isDraft=True))
        self.refused("merged", pull(state="MERGED", mergeable="UNKNOWN"))

    def test_the_checks_must_be_for_the_head(self):
        self.refused("not for the head", pull(headRefOid="b" * 40))

    def test_no_check_yet_is_not_ready(self):
        given = pull()
        given["commits"]["nodes"][0]["commit"]["statusCheckRollup"] = None
        self.refused("No check is listed", given)

    def test_every_check_must_have_finished(self):
        self.refused("has not finished", pull(check("slow", None, started=None)))
        self.refused("cancelled", pull(check("slow", "CANCELLED")))

    def test_the_newest_result_of_a_name_counts(self):
        old, new = "2026-12-24T00:00:00Z", "2026-12-24T01:00:00Z"
        self.assertEqual(self.found(pull(check("x", started=new), check("x", "FAILURE", started=old))), ([], []))
        self.refused("The check x is failure", pull(check("x", "FAILURE", started=new), check("x", started=old)))
        self.refused("has not finished", pull(check("x"), check("x", None, started=None)))

    def test_a_required_check_stops_the_merge_even_when_recorded(self):
        body = f"## Unrelated check failures / 変更と無関係なチェックの失敗\n\n- headless: {RUN}\n"
        for result in ("FAILURE", "NEUTRAL", "SKIPPED", "TIMED_OUT"):
            self.refused("The required check headless", pull(check("headless", result, required=True), body=body))

    def test_another_failure_needs_its_record_with_the_run(self):
        failed = check("crates", "FAILURE")
        heading = "## Unrelated check failures / 変更と無関係なチェックの失敗\n\n"
        for body in ("", "crates " + RUN, heading + "なし", heading + "crates failed", heading + RUN,
                     heading + f"<!-- crates {RUN} -->", heading + "なし\n\n## Platforms\n\ncrates " + RUN):
            with self.subTest(body=body):
                self.refused("record why it is unrelated", pull(failed, body=body))
        given = pull(failed, body=heading + f"- crates: {RUN}", mergeStateStatus="UNSTABLE")
        self.assertEqual(self.found(given), ([], ["crates"]))

    def test_every_conversation_must_be_resolved(self):
        threads = {"nodes": [{"isResolved": True, "path": "a"}, {"isResolved": False, "path": "b.rs"}]}
        self.refused("1 conversations are not resolved: b.rs", pull(reviewThreads=threads))

    def test_github_must_be_able_to_merge_it(self):
        self.refused("conflicts", pull(mergeable="CONFLICTING", mergeStateStatus="DIRTY"))
        for state in ("BLOCKED", "BEHIND", "UNSTABLE"):
            self.refused(state, pull(mergeStateStatus=state))

    def test_the_code_owner_merges_a_change_to_an_owned_file(self):
        waiting = check("code-owner-label", "FAILURE", required=True)
        for file in ("NOTICE.md", "distribution/nsis/template.nsi"):
            self.refused("code owner, who merges it", pull(waiting, mergeStateStatus="BLOCKED"), files=[file, "README.md"])
            self.refused("code owner, who merges it", pull(check("code-owner-label", required=True)), files=[file])
        self.refused("required check code-owner-label", pull(waiting), files=["README.md"])


class CommandLine(unittest.TestCase):
    def run_with(self, answer):
        output = io.StringIO()
        with mock.patch.object(merge_ready, "read", **answer), contextlib.redirect_stdout(output), \
                contextlib.redirect_stderr(output):
            return merge_ready.main(["5", "--repo", "o/n"]), output.getvalue()

    def test_the_merge_command_is_held_to_the_head_that_was_checked(self):
        code, output = self.run_with({"return_value": (pull(), [], [])})
        self.assertEqual(code, 0)
        self.assertIn(f"gh pr merge 5 --repo o/n --merge --match-head-commit {'a' * 40}", output)

    def test_a_review_with_text_outside_the_threads_is_named(self):
        given = copy.deepcopy(pull(reviews={"nodes": [{"url": "https://r/1", "body": "outside the diff", "author": None},
                                                      {"url": "https://r/2", "body": "", "author": {"login": "x"}}]}))
        code, output = self.run_with({"return_value": (given, [], [])})
        self.assertEqual(code, 0)
        self.assertIn("https://r/1", output)
        self.assertNotIn("https://r/2", output)

    def test_what_is_missing_exits_1_and_no_answer_exits_2(self):
        self.assertEqual(self.run_with({"return_value": (pull(isDraft=True), [], [])})[0], 1)
        code, output = self.run_with({"side_effect": merge_ready.CannotTell("GitHub is still computing")})
        self.assertEqual(code, 2)
        self.assertIn("Cannot tell whether #5", output)


if __name__ == "__main__":
    unittest.main()
