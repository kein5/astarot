---
name: release
description: Steps for releasing an ASTAROT version. Covers the release/X.Y branch, merging main into it before each beta and stable release, cherry-picking fixes for patches, version bump, CHANGELOG, release notes (docs/release-notes), candidate builds, the draft from prepare-release.yml, checks before publishing (tag_name, real PCs, telemetry), publishing, checks after it (latest, the Worker's latest.json, asset count), the support matrix and verification records, retiring old release branches and stopping delivery. Use when asked to prepare, draft, publish, check or halt a release (beta, stable or hotfix), bump a version or write release notes. Not for ordinary pull requests (pull-request skill).
---

# Releasing a version

Versions are published on GitHub Releases. A workflow makes the draft, and the maintainer publishes it after checking the draft.

- Do not create tags by hand, and do not push them. Do not use `cog bump` either. GitHub creates the tag when the draft is published.
- Do not delete or move published releases and tags.
- `docs/internals/release-candidates.md` is authoritative for the overall diagram and the detailed description of each stage.

| Kind | Branch | Version | GitHub Releases |
|---|---|---|---|
| Beta | `release/X.Y` cut from `main` | `X.Y.Z-beta.N` | A pre-release. Not made the latest |
| Stable release | `release/X.Y` | `X.Y.0` | Made the latest |
| Patch / hotfix | `release/X.Y` | `X.Y.Z` (`Z >= 1`) | Made the latest |

Follow the steps in this order.

1. The release branch (`release/X.Y`, with `main` merged into it before each beta and the stable release)
2. Building the candidates
3. The draft
4. Checks before publishing (tag_name, real PCs and, for a stable release, the beta period's telemetry)
5. Publishing
6. Immediately open the pull request into `main` for the version bump, changelog section and notes (stable releases and patches). Check publication (make_latest, releases/latest, the Worker's latest.json and the asset count)
7. Updating the support matrix, the verification records and the README (stable releases and patches), and the user guide (stable releases)
8. Post-release cleanup (retiring the previous `release/X.(Y-1)` branch)

## 1. The release branch

Cut `release/X.Y` from `origin/main` when starting the first beta of a minor series (`X.Y.0-beta.1`), and reuse it for the later betas, the stable release and the patches of that series (ADR-020).

```sh
git fetch origin --tags
# First beta of a new minor series (creates release/X.Y from main; push it before anything else)
git worktree add ../<repository-name>-release-<X.Y> -b release/X.Y origin/main
# Existing release/X.Y
git worktree add ../<repository-name>-release-<X.Y> -b <work-branch> origin/release/X.Y
```

After that, changes reach `release/X.Y` only through pull requests into it. The sections named below are in `release-candidates.md`.

1. **Bring in `main`** before the version bump of every beta and of `X.Y.0`, by "Bring main into the release branch". It has the checks before and after the merge, and the two exceptions. A patch takes only its fix instead, by "Urgent fixes to a published version". A fix lands on `main` first, except by the first exception.
2. **Bump the version** without mixing in code changes. Submit code changes separately to `main`. Follow step 1 of "Build the candidates". A stable release or a patch also gets its `CHANGELOG.md` section there: read the new section and stderr's list of rule-assigned labels for unscoped commits, fix unclear summaries or ill-fitting auto-assigned labels in the file, keep valid explicit commit scopes as written, and leave already-published sections untouched ("What goes where" in `CONTRIBUTING.md`). A beta goes neither in `CHANGELOG.md` nor in `docs/release-notes/`.
3. **Write the notes** of a stable release or a patch with the release-notes skill, and commit them as `docs(release): add the X.Y.Z release notes`.
4. **Open the pull request** into `release/X.Y`, with the changes it includes, what you checked and what needs a decision. Merge it with a merge commit after the maintainer has reviewed it. The `CHANGELOG.md` section links to the commits on the branch, so do not use squash or rebase.

If you add commits after the version bump, compare the section with the output of `python tools/changelog.py print`, then rewrite it with `python tools/changelog.py write --force`.

Before you merge the pull request of a stable release, run the full mutation testing and comment the results on the issue that keeps the record ("When to run mutation testing" in `docs/development.md`). Do not run it for a beta.

## 2. Building the candidates

For betas, stable releases and patches alike, run "Release: automatic draft" by hand on `release/X.Y`. It builds the Linux and Windows candidates at the tip of the branch and goes straight on to the draft in 3.

```sh
gh workflow run release-draft-auto.yml --ref release/X.Y
gh run list --workflow release-draft-auto.yml --limit 3
gh run watch <run-id>
```

If the run stops, fix the cause on `release/X.Y` and run the same workflow again. It reuses the candidates that succeeded at the same commit.

## 3. The draft

The run in 2 ends with the draft for `v<version>`. "Make the draft" in `release-candidates.md` says what the workflow checks first and how to go on by hand from the run IDs of two candidates.

When the draft is ready, note its id and contents.

```sh
gh api 'repos/{owner}/{repo}/releases?per_page=10' \
  --jq '.[] | select(.draft) | {id, tag_name, target_commitish, name, assets: (.assets | length)}'
```

## 4. Before publishing

Run [both checks](../../docs/internals/release-candidates.md#decide-whether-to-publish) for every beta, stable release and patch before proceeding.

- Fetch the branches and inspect the actual diff from `main` to the candidate commit, including version bumps and merge resolutions. For any code change beyond version fields and documentation that is missing from `main`, stop publication until a separate pull request lands it on `main` and you verify the result.
- Read every package name in `.assets[].name` from the draft's `candidate-windows.json` and `candidate-linux.json`. Check the OS and CPU architecture against the build target. If either is missing or wrong, stop and rebuild the affected packages and draft before publishing.

1. Replace the body with the notes: `docs/release-notes/X.Y.Z.md` for a stable release, and for a beta, the notes written with the steps of the release-notes skill (see 9).

   ```sh
   gh api -X PATCH repos/{owner}/{repo}/releases/<id> -F body=@docs/release-notes/X.Y.Z.md
   ```

2. PATCH the draft with `tag_name` and `target_commitish` stated explicitly, then read it back to check. The commands and the values to check are in "Rewrite the tag name just before publishing" in `release-candidates.md`. If a tag with the same name already exists, stop and tell the maintainer.
   Keep `latest.json` in the draft.
3. Follow [Decide whether to publish](../../docs/internals/release-candidates.md#decide-whether-to-publish) and the Windows and Linux procedures below it. Hash the draft packages before testing. Fill in the [acceptance record](../../docs/internals/platform-verification.md#candidate-acceptance-record) on a separate branch from `main`. Put gaps and support limits under `## 🐞 Known issues` in the beta draft or, for a stable release or patch, in `docs/release-notes/X.Y.Z.md` on `release/X.Y` through a PR. If the candidate commit changes, rebuild both candidates, prepare a new signed draft and repeat the pre-publication checks. Use the updated file for the stable draft body and compare them before publication. Bring that same file back to `main` in step 6.
4. For a stable release, compare the errors during the beta period (`X.Y.Z-beta.N`) with the previous stable release, using the `app_started` and `error` events of ASTAROT's own telemetry system (`vrct-vox-telemetry`). Check that there is no notable rise in the rate of `error` against `app_started`, in the breakdown by `error_code` or in the skew by `os` and `os_version` (the detailed steps are in "Check the beta period's telemetry before publishing" in `release-candidates.md`). If there is a notable rise or a new error with no explanation, hold the release, and check again with the next beta, which fixes the cause. A hotfix has no beta period before it, so check the trend after publishing instead.
5. Send the record for maintainer review. Immediately before publication, the maintainer checks the final hashes against the manifests and record, the ZIP against the hash built into the installer, and the updater signatures against the final packages. Record the decision. [Stop on a mismatch, rebuild the affected candidate, recreate the signed draft and retest](../../docs/internals/release-candidates.md#rewrite-the-tag-name-just-before-publishing).

## 5. Publishing

The maintainer publishes. When you are asked to publish, publish with a PATCH that states `make_latest` explicitly as a string (`"true"` for a stable release, `"false"` for a beta). The command is at the end of "Rewrite the tag name just before publishing" in `release-candidates.md`.

## 6. After publishing

Immediately after publishing a stable release or patch, open a pull request into `main` with the version bump, this version's `CHANGELOG.md` section and `docs/release-notes/X.Y.Z.md` from `release/X.Y`. Follow [Check after publishing](../../docs/internals/release-candidates.md#check-after-publishing) and fetch `origin/main` after the merge. Record its commit and the results for the version, the single matching changelog section and the release notes. If any check fails, report the missing or mismatched content, correct it by pull request and repeat all three checks. Skip this pull request for betas.

For every release, without waiting for the merge, check the four points in "Check after publishing" in `release-candidates.md`: the tag's commit, `releases/latest`, the version the update-check Worker returns, and the names and number of the assets. If anything differs, fix it or tell the maintainer.

## 7. Update the support matrix and the verification records

After a stable release or a patch, bring these up to the published version in pull requests into `main`. `main` publishes the site and shows the README, so prepare them before the release and merge them after the version is published. The steps are in the sections of `release-candidates.md` named here.

- The support matrix (`site/*/guide/support.md`) and the records behind it, `docs/internals/platform-verification.md`: "Update the support matrix after publishing". Do not mark a cell that has only an earlier version's record as checked on this version.
- The README (`README.md` and `docs/readmes/README.ja.md`): "Update the README after publishing".
- The rest of the user guide: "Update the user guide after publishing".

A beta changes none of them. When you check a beta on a real PC, add it only to the real-PC records in the evidence list.

## 8. Post-release cleanup

Keep `release/X.Y` while its series is the latest stable one, and delete the previous series' branch once no more patches are planned for it.

## 9. Release notes

Write the notes of stable releases and betas alike with the [release-notes skill](../release-notes/SKILL.md). It says where each kind goes and how to put them into the draft.

## 10. Stopping delivery when a problem is found

When a serious bug is found in a published version, do not delete the published release and tag, and do not downgrade automatically. Stop delivery to users who have not updated by pointing it back at the previous version, and release the fix as a new patch version (`X.Y.(Z+1)`). Follow "Stop delivery when a problem is found" in `release-candidates.md` in its order: the stable channel, the beta channel, the notes of the faulty version, then the fix. While a newer minor beta that has the same problem is published, its fix goes out before the patch.
