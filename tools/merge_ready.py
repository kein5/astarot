"""Tells whether a pull request meets the conditions for merging, and what is missing.

    python3 tools/merge_ready.py 2667
    python3 tools/merge_ready.py 2667 --repo kein5/astarot

It only reads, through the GitHub CLI (gh); it never merges, reruns, labels or comments. The
conditions are those of 2026-12-02 (skills/pull-request/SKILL.md, section 6):

1. The checks are for the latest head.
2. Every check has finished. The newest result of each name counts; a cancelled one is no result.
3. The checks the base branch requires all passed.
4. Every other check passed, was neutral or was skipped, or the description records its failure as
   unrelated, by name and with a link to the run.
5. GitHub can merge it: MERGEABLE and CLEAN, or UNSTABLE when only the failures of 4 are left.

Every conversation must be resolved too, and a pull request that changes a file listed in
CODEOWNERS is the code owner's to merge. What a program cannot judge it lists to read by hand:
whether a recorded failure really is unrelated, and what the reviews say outside the threads.

Exit status: 0 when every condition is met, 1 when one is not, 2 when it cannot tell (GitHub is
still computing, or gh failed).
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent / "ci"))

from code_owner_label import CODEOWNERS, owned_files, owned_paths, shown  # noqa: E402

PASSED = {"SUCCESS", "NEUTRAL", "SKIPPED"}
WAITING = {"QUEUED", "IN_PROGRESS", "WAITING", "PENDING", "REQUESTED", "EXPECTED"}
UNRELATED = "## Unrelated check failures"
LABEL_CHECK = "code-owner-label"
QUERY = """
query($owner: String!, $name: String!, $number: Int!, $owners: String!) {
  repository(owner: $owner, name: $name) {
    object(expression: $owners) { ... on Blob { text } }
    pullRequest(number: $number) {
      state isDraft baseRefName headRefOid mergeable mergeStateStatus body
      reviewThreads(first: 100) { pageInfo { hasNextPage } nodes { isResolved path } }
      reviews(first: 100) { nodes { url body author { login } } }
      commits(last: 1) { nodes { commit { oid statusCheckRollup { contexts(first: 100) {
        pageInfo { hasNextPage }
        nodes {
          ... on CheckRun { name status conclusion startedAt detailsUrl isRequired(pullRequestNumber: $number) }
          ... on StatusContext { name: context conclusion: state startedAt: createdAt detailsUrl: targetUrl
                                 isRequired(pullRequestNumber: $number) }
        }
      } } } } }
    }
  }
}
"""


class CannotTell(Exception):
    """GitHub did not answer, or answered with less than the whole."""


def newest(checks):
    """The newest result of each check name. A run that has not started yet is newer than any."""
    latest = {}
    for check in checks:
        held = latest.get(check["name"])
        if held is None or (check["startedAt"] or "9") >= (held["startedAt"] or "9"):
            latest[check["name"]] = check
    return sorted(latest.values(), key=lambda check: check["name"])


def recorded(check, body):
    """Whether the description records the failure of `check`: its name and the failed run's link."""
    _, found, rest = re.sub(r"<!--.*?-->", "", body, flags=re.S).partition(UNRELATED)
    section = rest.split("\n## ")[0] if found else ""
    run = re.search(r"/actions/runs/\d+", check["detailsUrl"] or "")
    return check["name"] in section and (run is None or run[0] in section)


def problems(pull, files, owners):
    """What keeps the pull request from being merged, one sentence each, and the checks whose failure
    the description records as unrelated."""
    if pull["state"] != "OPEN":
        return [f"It is {pull['state'].lower()}."], []
    found = ["It is a draft."] if pull["isDraft"] else []
    owned = owned_files(files, owners)
    commit = pull["commits"]["nodes"][0]["commit"]
    if commit["oid"] != pull["headRefOid"]:
        found.append(f"The checks are for {commit['oid'][:9]}, not for the head {pull['headRefOid'][:9]}.")
    checks = newest((commit["statusCheckRollup"] or {"contexts": {"nodes": []}})["contexts"]["nodes"])
    if not checks:
        found.append("No check is listed yet.")
    unrelated = []
    for check in checks:
        name, result = check["name"], check["conclusion"] or check["status"]
        required = "The required check" if check["isRequired"] else "The check"
        if name == LABEL_CHECK and owned:
            continue  # it waits for the code owner, as the last sentence says
        if result in WAITING:
            found.append(f"{required} {name} has not finished ({result.lower()}).")
        elif result == "CANCELLED":
            found.append(f"{required} {name} was cancelled, which is no result. Rerun it.")
        elif check["isRequired"] and result != "SUCCESS":
            found.append(f"The required check {name} is {result.lower()}, so it stops the merge even if the cause is elsewhere.")
        elif result not in PASSED and recorded(check, pull["body"]):
            unrelated.append(name)
        elif result not in PASSED:
            found.append(f"The check {name} is {result.lower()}. Fix it, or record why it is unrelated, with a link to the "
                         f'run, under "{UNRELATED[3:]}" in the description.')
    open_threads = [thread["path"] for thread in pull["reviewThreads"]["nodes"] if not thread["isResolved"]]
    if open_threads:
        found.append(f"{len(open_threads)} conversations are not resolved: {', '.join(sorted({shown(p) for p in open_threads}))}.")
    if pull["mergeable"] != "MERGEABLE":
        found.append("It conflicts with the base branch.")
    elif pull["mergeStateStatus"] != "CLEAN" and not (pull["mergeStateStatus"] == "UNSTABLE" and unrelated) and not (found or owned):
        found.append(f"GitHub says {pull['mergeStateStatus']}: a required check has not reported, a review is missing, or the "
                     "branch is behind.")
    if owned:
        found.append(f"It changes files of the code owner, who merges it ({CODEOWNERS}): {', '.join(map(shown, owned))}.")
    return found, unrelated


def gh(*args):
    result = subprocess.run(["gh", *args], capture_output=True, text=True, encoding="utf-8", check=False)
    if result.returncode:
        raise CannotTell(f"gh {args[0]} failed: {result.stderr.strip()}")
    return result.stdout


def read(number, repo):
    """The pull request, the files it changes (old names of renamed ones too) and the base's owners' list."""
    base = json.loads(gh("pr", "view", str(number), "--repo", repo, "--json", "baseRefName"))["baseRefName"]
    owner, name = repo.split("/")
    answer = json.loads(gh("api", "graphql", "-f", f"query={QUERY}", "-f", f"owner={owner}", "-f", f"name={name}",
                           "-F", f"number={number}", "-f", f"owners={base}:{CODEOWNERS}"))["data"]["repository"]
    pull = answer["pullRequest"]
    rollup = pull["commits"]["nodes"][0]["commit"]["statusCheckRollup"]
    if pull["reviewThreads"]["pageInfo"]["hasNextPage"] or (rollup and rollup["contexts"]["pageInfo"]["hasNextPage"]):
        raise CannotTell("it has more than 100 checks or conversations")
    if pull["state"] == "OPEN" and "UNKNOWN" in (pull["mergeable"], pull["mergeStateStatus"]):
        raise CannotTell("GitHub is still computing whether it can be merged. Run this again in a while")
    changed = gh("api", "--paginate", f"repos/{repo}/pulls/{number}/files?per_page=100",
                 "--jq", ".[] | [.filename, .previous_filename // empty] | .[] | @json")
    return pull, [json.loads(line) for line in changed.splitlines()], owned_paths((answer["object"] or {"text": ""})["text"])


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("number", type=int, help="the pull request's number")
    parser.add_argument("--repo", help="OWNER/NAME (default: the repository gh finds for this folder)")
    args = parser.parse_args(argv)
    try:
        repo = args.repo or json.loads(gh("repo", "view", "--json", "nameWithOwner"))["nameWithOwner"]
        pull, files, owners = read(args.number, repo)
        found, unrelated = problems(pull, files, owners)
    except (CannotTell, OSError, ValueError, KeyError, TypeError) as error:
        print(f"Cannot tell whether #{args.number} can be merged: {error}", file=sys.stderr)
        return 2
    for review in pull["reviews"]["nodes"]:
        if review["body"].strip():
            print(f"Read by hand: the review of {(review['author'] or {'login': 'a deleted account'})['login']}, {review['url']}")
    for name in unrelated:
        print(f"Read by hand: whether the evidence that {name} failed for an unrelated reason holds")
    if found:
        print(f"#{args.number} is not ready to merge at {pull['headRefOid'][:9]}:")
        for problem in found:
            print(f"- {problem}")
        return 1
    print(f"#{args.number} meets the conditions at {pull['headRefOid'][:9]}. Whoever is entrusted with merging runs:")
    print(f"gh pr merge {args.number} --repo {repo} --merge --match-head-commit {pull['headRefOid']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
