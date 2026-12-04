# Audit of the GitHub Actions workflows, 2026-11-29

[日本語版](#2026-11-29のgithub-actionsのワークフローの監査日本語版)

This is a dated record of an audit of the workflows in `.github/workflows/` and the composite action in `.github/actions/`, on develop at c291ed159 (the `.github/` folder is the same at 1d7287e47). It lists every workflow, then gives the findings on the design, the names, the grouping and the maintainability, the fixes made in pull requests, and the points a maintainer decides (★1 to ★16). Statements such as "now" refer to that commit.

The tools were actionlint 1.7.12 and zizmor 1.32.0 (through `python tools/dev.py check --scope workflows`, and zizmor again with `--persona=pedantic` and `--persona=auditor`), SonarCloud's public API for the project `kein5_astarot`, and the GitHub API for the rulesets, the Actions caches, code scanning and the runs.

## Summary

- There are 19 workflows with 27 jobs, and one composite action. Every job has a timeout, every workflow's top-level permissions only read (`contents: read`, and `actions: read` in `prepare-release.yml`), all 24 checkouts set `persist-credentials: false`, and all 75 uses of an external action are pinned to a full commit SHA.
- actionlint found nothing. zizmor's default settings found nothing (5 findings are ignored, with reasons, in `.github/zizmor.yml` and in comments). Its auditor setting reports 24 informational and 20 low findings, and 7 medium ones (secrets outside an environment, ★12).
- SonarCloud had 14 findings in the workflows, all in `voice-tests.yml`: rules `githubactions:S8541` and `githubactions:S8544` at seven uv commands. #1507 fixes them. SonarCloud closed them as "fixed" on 2026-11-29 because `.github/**` was added to the analysis exclusions, not because the workflow changed (★1).
- Two more fixes needed no decision. #1518 makes the Linux candidate and the app's tests on Windows run when only the root `Cargo.toml` and `Cargo.lock` change, which every Dependabot update for Rust does since #1353. #1530 lets Dependabot update the actions in the composite action, which #490 had left behind.
- The larger points are decisions: concurrency for the main CI, the size of the caches, caches in release builds, the names of the workflows and their grouping, and the duplicated steps. There are 16 decisions.

## Inventory

### Workflows

| File | `name:` | Triggers | Jobs | Role |
|---|---|---|---|---|
| `voice-tests.yml` | ASTAROT voice contracts (no models) | push to develop and main, every pull request, `merge_group`, by hand | `headless`, `core-integration`, `crates`, `integration` (each on Ubuntu and Windows), `rust-coverage`, `commit-conventions` | The main CI: developer tools, voice contracts, lint, UI, the Rust core and crates, coverage, the Playwright integration tests and the commit messages. Four of its checks are required on develop. |
| `repo-checks.yml` | Repository checks | push to develop and main, every pull request, `merge_group`, by hand | `checks` | actionlint, zizmor, lychee, hk, gitleaks and osv-scanner, one step each. |
| `dependency-review.yml` | Dependency review | every pull request, `merge_group` | `dependency-review` | Stops a pull request that adds a dependency with a known vulnerability. Required. |
| `rust-crates.yml` | Rust crate licenses and sources | pull requests that change a manifest or the lock, push to develop and main, by hand | `deny` | cargo-deny on the root workspace. |
| `app-tests-windows.yml` | App unit tests on Windows | push to develop and pull requests, both filtered by paths, by hand | `src-tauri` | The Tauri app's unit tests on Windows. |
| `installer-update-tests.yml` | Windows installer update scenarios | pull requests filtered by paths, by hand | `windows-update` | Builds the NSIS installer and runs the install, update and rename scenarios. |
| `windows-package.yml` | Windows package resources | pull requests into develop filtered by paths, by hand | `resources` | Runs `bat\build.bat` and inspects `_internal`. |
| `build-linux.yml` | ASTAROT Linux candidate (no publication) | pull requests filtered by paths, by hand | `candidate` | Builds and accepts the Linux packages. A manual run is a release candidate with signed build provenance. Required on main. |
| `release.yml` | Validate ASTAROT distribution | pull requests into main, by hand | `changelog`, `build`, `candidate` | Builds the Windows package and installer, then inspects and records the candidate. `candidate` is required on main. |
| `release-draft-auto.yml` | Start ASTAROT release draft | a merged release pull request into main, by hand | `draft` | Starts the two candidate workflows, waits for them and starts `prepare-release.yml`. |
| `prepare-release.yml` | Prepare verified ASTAROT release draft | by hand | `draft` | Verifies the candidates, signs the updater files and makes the draft release. |
| `release-back-merge.yml` | Open ASTAROT back-merge pull request | a published stable release | `back-merge` | Opens the pull request from main back into develop. |
| `update-channels.yml` | Point the ASTAROT beta update channel | a published release, by hand | `beta` | Writes `beta/latest.json` on the `updater-channels` branch. |
| `pages.yml` | ASTAROT user documentation (GitHub Pages) | pull requests and pushes to develop filtered by paths, by hand | `build`, `deploy` | Builds `site/` and deploys it from develop. |
| `publish-badges.yml` | Publish ASTAROT test and coverage badges | after `voice-tests.yml`, by hand | `publish` | Writes the badge JSON files to the `badges` branch. |
| `pipeline-latency.yml` | Pipeline latency on Bencher | after `voice-tests.yml` | `send` (one per OS) | Sends the measured pipeline times to Bencher. |
| `bencher-measures.yml` | Bencher measures | by hand | `measures` | Creates the two Bencher measures and their units. |
| `scorecard.yml` | Scorecard supply-chain security | push to develop, weekly, a change of branch protection, by hand | `analysis` | Publishes the OpenSSF Scorecard score. |
| `ci-failures.yml` | Weekly CI failures | weekly, by hand | `count` | Counts the failed jobs of the last 7 days in the job summary. |

The composite action `.github/actions/windows-package` ("Build a Windows package") is used only by the `build` job of `release.yml`. CodeQL runs through GitHub's default setup, not a file in the repository, and main requires its results.

### Chains between workflows

- `publish-badges.yml` and `pipeline-latency.yml` follow `voice-tests.yml` with `workflow_run`, by its name "ASTAROT voice contracts (no models)". Both run from develop's copy of their file and check out no code from the run they follow.
- `release-draft-auto.yml` starts `build-linux.yml` and `release.yml` with `gh workflow run` (`tools/release_automation.py`), waits for them, and then starts `prepare-release.yml` with their run IDs.
- `prepare-release.yml` accepts a candidate file only with signed build provenance from `.github/workflows/build-linux.yml` or `.github/workflows/release.yml` (`tools/prepare_release.py`).
- A published release starts `release-back-merge.yml` (stable releases only) and `update-channels.yml`.
- `bencher-measures.yml` prepares the Bencher measures that `pipeline-latency.yml` sends.

### Names that other things depend on

| Name | Used by | What a rename breaks |
|---|---|---|
| Job names `headless (ubuntu-latest)`, `headless (windows-latest)`, `commit-conventions`, `dependency-review` | The develop ruleset's required checks | Pull requests into develop cannot merge until the ruleset names the new check. |
| Job names `candidate` (`build-linux.yml`) and `Windows candidate (not a release)` | The main ruleset's required checks, with the four above | The release pull request cannot merge until the ruleset is changed. |
| Workflow name "ASTAROT voice contracts (no models)" | `workflow_run` of two workflows, `tests/voice/test_security_regressions.py` | The badges and Bencher stop without an error (as in #1412); the test catches it now. |
| Job names starting with `headless`, `core-integration`, `crates` | `tools/test_badges.py` | The unit and integration badges stop counting those jobs. |
| File names `voice-tests.yml`, `build-linux.yml`, `release.yml` | README badges (both languages), `tools/prepare_release.py` (signer workflow of the provenance), `tools/release_automation.py`, `.github/CODEOWNERS`, many documents | The badges, the verification of existing candidates and the release automation. |
| Artifact names (`badge-*`, `core-tests-junit-*`, `pipeline-latency-*`, `ASTAROT-*-candidate`) | `publish-badges.yml`, `pipeline-latency.yml`, `tools/prepare_release.py` | The publishing and the release draft. |
| Workflow and job names in general | `tools/ci_failures.py` groups the weekly count by them | Only the continuity of the weekly table. |

## Findings by area

### Overall design

- Triggers. Three workflows run on every pull request (`voice-tests.yml`, `repo-checks.yml`, `dependency-review.yml`) and six are filtered by paths. The release workflows are started by hand or by `release-draft-auto.yml`. `merge_group` appears in three workflows, but the repository belongs to a personal account, and merge queues are available only to organizations (★8).
- Path filters. Since #1353, a Rust dependency update changes only the root `Cargo.toml` and `Cargo.lock`, which `build-linux.yml` and `app-tests-windows.yml` did not list (fixed in #1518). `build-linux.yml` listed `*.html`, which no file matches since the pages moved into `src-ui/` (fixed in #1518). A change to the composite action runs no workflow on a pull request into develop: `release.yml` runs only on pull requests into main.
- Concurrency. Eleven workflows have a group and eight do not. The main CI (`voice-tests.yml`, ten jobs, four of them on Windows) has none, so a push to a pull request leaves the run for the previous commit going (★2). `installer-update-tests.yml` (a 40-minute Windows job) has none either.
- Permissions. Every workflow's top-level permissions only read (`contents: read`, and `actions: read` in `prepare-release.yml`), and each job that needs more says why in a comment. `tests/voice/test_security_regressions.py` pins them, with the secrets each step may see and the rule against `${{` in `run:`. Secrets are used in three workflows, none of them through an environment (★12).
- Caches. Eight steps use `Swatinem/rust-cache`, and `jdx/mise-action` caches the tools by default. The caches take 10.7 GB in 52 entries, over the 10 GB that GitHub keeps for a repository, so entries are evicted. Pull request runs save their own copies: the `rust-coverage` cache (685 MB) was stored three times on that day, once for develop and twice for pull requests (★3). The release builds use caches although the comments and the tests say they should not (★4).
- Matrix. The four main CI jobs run on `ubuntu-latest` and `windows-latest` with `fail-fast: false`. The runner labels are mixed: `ubuntu-latest`, which is now Ubuntu 26.04 by the mise cache keys, in four workflows, and `ubuntu-24.04` in the others (★9).
- Reuse. There is one composite action. Several steps are copied between workflows (★13).

### Naming

- File names are in kebab case, but they follow no single pattern: `app-tests-windows.yml` and `installer-update-tests.yml`, `build-linux.yml` and `windows-package.yml`. Two file names no longer describe the workflow: `release.yml` builds the Windows candidate, and `voice-tests.yml` holds the whole main CI. The README badges, the provenance check of `tools/prepare_release.py` and the release automation depend on the file names (★6).
- Workflow names follow no convention. Nine contain "ASTAROT", which every workflow in the repository is about. Six are imperative phrases ("Start ASTAROT release draft") and thirteen are noun phrases ("Repository checks"). Some carry a remark in parentheses ("(no models)", "(no publication)"). "ASTAROT voice contracts (no models)" describes what the workflow ran in 0.5 (★5).
- Job IDs are in kebab case throughout. Only `release.yml` gives its jobs names. The Linux candidate's job has none, so the required check on main reads "candidate", next to "Windows candidate (not a release)" (★7). zizmor's auditor setting reports 24 jobs without a name.
- Concurrency groups mostly take the form `<file name>-${{ github.ref }}`. The exceptions are `windows-candidate-…` (`release.yml`), `linux-build-${{ github.workflow }}-…` (`build-linux.yml`) and `release-draft` (`prepare-release.yml`). Nothing refers to them, so they can follow the names when ★5 is carried out.
- Many steps have no name (`- run: …`), so the log shows the command. This is easy to read for one-line commands and needs no change.

### Grouping

- The workflows fall into four groups: the checks of a change (the main CI, the repository checks, the dependency review, and the path-filtered builds and tests), the release chain (the two candidates, the automatic draft, the draft, the back merge and the update channel), the publishing after CI (badges, Bencher, Scorecard, Pages) and the scheduled reports (weekly CI failures). GitHub lists the workflows in alphabetical order of their names, so these groups do not show in the Actions tab (★5).
- `voice-tests.yml` holds jobs of several kinds. `commit-conventions` checks the repository, like the jobs of `repo-checks.yml` (★15).
- The Rust tests are spread over five workflows: `voice-tests.yml` (`core-integration`, `crates`, `headless` on Linux, `rust-coverage`), `app-tests-windows.yml`, `build-linux.yml` (the app's tests on Linux), and `rust-crates.yml` (cargo-deny). The crates are listed one by one in `voice-tests.yml`, apart from the list in `tools/dev.py` (★14).
- The Dependabot groups are named by ecosystem (`npm-react-major`, `cargo-minor-and-patch`). The GitHub Actions entry has no group (★16).

### Maintainability

- Every external action is pinned to a commit SHA with its version in a comment. Each is at the newest release that is at least 14 days old, except the composite action's `jdx/mise-action` (5.2.7, while the workflows use 5.2.8). Dependabot did not see the composite action, which #1530 fixes. Newer releases that are not yet 14 days old: dependency-review-action 5.0.1, bencher 0.6.18, scorecard-action 2.6.0 and codeql-action 4.39.4. Dependabot's cooldown of 14 days covers them.
- The mise version `2026.11.8` is written in all 16 uses of `jdx/mise-action`. Dependabot does not update that input, and no test keeps the 16 equal (★13).
- Two Python installs bypass `uv.lock`: `uv pip install --system tqdm` in the composite action, with no version, and `python -m pip install pywinauto==0.6.9` in `installer-update-tests.yml`, without hashes and with its dependencies unpinned (★10). Two `npm ci` commands run the packages' install scripts, where the other workflows pass `--ignore-scripts` (★11).
- The steps that install the system packages with retries (four copies), prepare the private PipeWire graph (three copies), check the version fields (two copies) and inspect `_internal` on Windows (two copies) are copied by hand (★13).
- The tests that keep the workflows in line are `tests/voice/test_security_regressions.py`, `tests/devtools/test_toolchain_pins.py`, `tests/devtools/test_dependabot_groups.py`, `tests/devtools/test_codeowners.py` and, since #1518, `tests/devtools/test_cargo_workspace.py`. Before #1530 none of them read the composite action's steps.
- The comments explain why a step or a setting exists, and most are accurate. Two are out of date: the merge queue in `dependency-review.yml` (★8), and "a manual run builds without [caches]" in `build-linux.yml`, which holds for Linux but not for the Windows package (★4).

### Tool results

- actionlint 1.7.12: no findings.
- zizmor 1.32.0, default settings: no findings. With `--persona=auditor`: 24 jobs without a name (informational), 12 permissions without the comment zizmor looks for (low), 8 workflows without concurrency (low), and 7 uses of secrets outside an environment (medium).
- SonarCloud: 14 findings in `voice-tests.yml`, `githubactions:S8541` and `githubactions:S8544` at lines 44, 60, 70, 71, 72, 90 and 101 (the `uv pip sync` and six `uv run` commands). All were closed as "fixed" at 09:00 UTC on 2026-11-29, the analysis after `sonar.exclusions` gained `.github/**` and `tools/**`. The same change closed 20 `shell:S7688` findings in `tools/ci/*.sh`, which are outside this audit.
- Code scanning: 9 open alerts, all Scorecard checks of the repository as a whole (Binary-Artifacts 4, Maintained, Fuzzing, Code-Review, CII-Best-Practices and Branch-Protection). None is in a workflow; Scorecard's Token-Permissions and Pinned-Dependencies checks pass.

## Fixed in pull requests

| Pull request | What it changes | Code owner review |
|---|---|---|
| #1507 | The 14 SonarCloud findings: `voice-tests.yml` installs with `uv sync --locked --no-build --only-group voice-test` and runs the tools with `uv run --locked --no-build --only-group voice-test`. | Not needed |
| #1518 | `build-linux.yml` and `app-tests-windows.yml` list the root `Cargo.toml` and `Cargo.lock`; `build-linux.yml` drops `*.html`; a test keeps the rule. | Needed (`build-linux.yml`) |
| #1530 | Dependabot reads `.github/actions/*` too; a test keeps every composite action covered, and the security test of the steps covers composite actions. | Not needed |

## Decisions

Each item gives the options and a recommendation. None of them is carried out in the pull requests above. On 2026-11-29 all sixteen were decided as recommended (the record is in #1541); the note at the end of each item says where it is carried out.

### ★1 SonarCloud analysis scope

Since 2026-11-29, `sonar.exclusions` holds `.github/**` and `tools/**` (with fixtures, tests and the UI's test files). SonarCloud's GitHub Actions rules found the uv commands that actionlint and zizmor do not look at.

- (a) Remove `.github/**` from the exclusions and keep the rest.
- (b) Remove `.github/**` and `tools/**`. The 20 shell findings in `tools/ci/` and the findings in the Python tools come back.
- (c) Keep the exclusions, and rely on actionlint and zizmor for the workflows.

Recommended: (a), after #1507 is merged, so that the workflows start from no findings. The setting is in the SonarCloud project's analysis scope, which only a maintainer can change.

Decided on 2026-11-29: (a). Carried out in SonarCloud's settings on 2026-11-29: `sonar.exclusions` now holds `tools/**`, `**/fixtures/**`, `**/tests/**`, `**/*.test.ts` and `**/*.test.tsx`.

### ★2 Concurrency for the main CI

- (a) Give `voice-tests.yml` the group `voice-tests-${{ github.ref }}` and cancel a run in progress only for pull requests, as `pages.yml` does. Do the same for `installer-update-tests.yml`.
- (b) Cancel for every event, the pushes to develop too.
- (c) Leave it.

Recommended: (a). A new push to a pull request then frees the runners of the old run. Every push to develop still runs to the end, so `publish-badges.yml` and Bencher get a result for each commit. The required checks keep their names.

Decided on 2026-11-29: (a). Carried out in #1542. Every run that is not a pull request's has a group of its own, so pushes to develop never wait for each other or drop one.

### ★3 Size of the caches

- (a) Save the Rust caches only on develop (`save-if: ${{ github.ref == 'refs/heads/develop' }}` on each `Swatinem/rust-cache` step), and the mise caches likewise (`cache_save`). Pull requests read develop's caches and save none.
- (b) Make the cache keys coarser, so that jobs share entries.
- (c) Leave it.

Recommended: (a). The comment in `app-tests-windows.yml` already says that develop's pushes keep the caches the pull requests read. A run that is started again on a pull request then builds without its own cache.

Decided on 2026-11-29: (a). Carried out in #1543. `installer-update-tests.yml`, which never runs on develop, reads the cache that `app-tests-windows.yml` saves there.

### ★4 Caches in release builds

The comments in `build-linux.yml` and the tests say that a manual run builds the candidate without caches. That holds for Linux. In `release.yml`, the `build` job builds the Windows package through the composite action, which restores a Rust cache in every run, and the test reads only the `candidate` jobs. `jdx/mise-action` restores its tool cache in the candidate jobs of both platforms. In `prepare-release.yml` it is off.

- (a) Use caches in pull request runs only: a condition on the composite action's Rust cache, `cache: false` for `jdx/mise-action` in manual runs of the candidate workflows, and the test extended to the `build` job and the composite action. Give the composite action's `jdx/mise-action` an `install_args` list too; it now installs every tool in `mise.toml`, including the ones built from source.
- (b) Accept the caches for the Windows build, and write the exception in the comments and the test.

Recommended: (a). In recent runs the Windows build took 6 minutes with the cache and 14 to 18 minutes without it, well inside its 75-minute limit. The files that change are code owner files.

Decided on 2026-11-29: (a). Carried out in #1543. The composite action's Rust cache was removed, since under ★3 no run would save it.

### ★5 Workflow names

- (a) Give every workflow a name in the form "<group>: <what>", without "ASTAROT": for example "CI: tests and checks" for `voice-tests.yml`, "Release: Linux candidate", "Publish: badges", "Report: weekly CI failures". The Actions tab then lists each group together. Rename the followers' `workflow_run` and the tests in the same pull request.
- (b) Only drop "ASTAROT" and rename `voice-tests.yml`'s outdated name.
- (c) Leave them.

Recommended: (a), in one pull request of its own. The required checks are job names, so they do not change. The weekly CI failure table starts new rows.

Decided on 2026-11-29: (a). Carried out in #1544, with ★9 and ★15.

### ★6 File names

- (a) Rename the files to one pattern (for example `windows-candidate.yml` for `release.yml`, `ci.yml` for `voice-tests.yml`).
- (b) Keep the file names and let the workflow names (★5) describe them.

Recommended: (b). A renamed file starts a new history in the Actions tab, breaks the README badges, and changes the signer workflow that `tools/prepare_release.py` requires in the provenance of a candidate. Candidates built before the rename would then fail verification.

Decided on 2026-11-29: (b). No change.

### ★7 Name of the Linux candidate's required check

- (a) Name the job `Linux candidate (not a release)` and change the required check of the main ruleset at the same time.
- (b) Leave it as "candidate".

Recommended: (a), when no release pull request is open, because the main ruleset requires its checks to be up to date.

Decided on 2026-11-29: (a). Carried out in #1545, and the main ruleset requires "Linux candidate (not a release)" since 2026-11-29.

### ★8 The `merge_group` triggers

- (a) Remove `merge_group` from `voice-tests.yml`, `repo-checks.yml` and `dependency-review.yml`, with the comments about the merge queue.
- (b) Keep them for a later move to an organization.

Recommended: (a). The repository is owned by a personal account, and the CI audit of 2026-11-22 left the merge queue out for that reason.

Decided on 2026-11-29: (a). Carried out in #1542.

### ★9 Runner labels

- (a) Keep the mix and write the rule down: the release candidates and the jobs that build them on a fixed version (the glibc of the packages), the tests on `ubuntu-latest`, and Scorecard on `ubuntu-latest` because its API requires it.
- (b) Name a fixed version everywhere. The matrix values are part of the required check names, so the rulesets change too.

Recommended: (a). `bencher-measures.yml` and `pipeline-latency.yml` can then move to the fixed version or stay, by the same rule.

Decided on 2026-11-29: (a). The rule is in `docs/development.md`, "GitHub Actions workflows" (#1544).

### ★10 Python packages outside uv.lock

- (a) Add dependency groups to `pyproject.toml` for the two needs (tqdm for `utils/zip.py` in the Windows package build; pywinauto for the installer GUI tests) and install them from `uv.lock` with hashes and `--no-build`.
- (b) Pin the exact versions and hashes in the workflows.
- (c) Leave them.

Recommended: (a). The versions follow the 14-day rule, and none of these packages ship in the app. The composite action is a code owner file.

Decided on 2026-11-29: (a). Carried out in #1547 (the groups `windows-package` and `installer-test`).

### ★11 Install scripts in `npm ci`

- (a) Add `--ignore-scripts` to `npm ci` in the composite action and in `installer-update-tests.yml`, then check one manual run of `release.yml` on develop and the installer workflow.
- (b) Leave them.

Recommended: (a). `package.json` has no install scripts of its own, and the other workflows already build the UI and run the Tauri CLI after `npm ci --ignore-scripts`.

Decided on 2026-11-29: (a). Carried out in #1547. The manual run of `release.yml` on develop follows its merge.

### ★12 Secrets in environments

- (a) Move `TAURI_SIGNING_PRIVATE_KEY`, its password and `IMMUTABLE_RELEASES_READ_TOKEN` into an environment `release` that only main and develop can use, and set `environment: release` on the job of `prepare-release.yml`. The Bencher key stays a repository secret.
- (b) Put the Bencher key in an environment as well.
- (c) Leave them.

Recommended: (a). The updater signing key is the most sensitive secret, and an environment limits it to the branches that release. The repository settings and `tests/voice/test_security_regressions.py` change together.

Decided on 2026-11-29: (a). Carried out in #1550. The environment `release` (main and develop only) was created on 2026-11-29; a maintainer moves the three secrets' values into it.

### ★13 Copied steps and the mise version

- (a) Move the system package installs with retries and the PipeWire preparation into scripts in `tools/ci/` (as `prefer_ubuntu_archive.sh` already is), take the version checks of `release.yml` from the composite action, and add a test that keeps the 16 mise versions equal.
- (b) Make composite actions of them in `.github/actions/`, which are code owner files.
- (c) Leave them.

Recommended: (a). Scripts can be tested with the other tools and need no code owner review.

Decided on 2026-11-29: (a). Carried out in #1549.

### ★14 How the Rust tests are listed

The CI tests the crates one by one, with 28 commands that name a `--manifest-path` in `voice-tests.yml`. No test keeps them in line with `tools/dev.py`'s `NATIVE_CRATES`. The unit tests of `native/audio-routing` (167 in `src/`) run in no job that can fail: `headless` runs only the ignored tests of three of its test files, on the private PipeWire graph, and `rust-coverage` never fails the workflow.

- (a) Add the `audio-routing` tests to the Linux `headless` job, and add a test that every crate in `NATIVE_CRATES` is tested in `voice-tests.yml`.
- (b) Replace the lines with one run over the workspace (`cargo nextest run --workspace`, leaving out what an OS cannot build) or a scope of `tools/dev.py`.
- (c) Leave it.

Recommended: (a) now and (b) later. Adding tests that never ran in CI may show failures at first.

Decided on 2026-11-29: (a), then (b). (a) is carried out in #1551. (b) is open.

### ★15 Where `commit-conventions` lives

- (a) Move the job into `repo-checks.yml`. The check keeps its name, so the rulesets do not change.
- (b) Leave it in `voice-tests.yml`.

Recommended: (a), with ★5. It checks the repository, as the other steps of `repo-checks.yml` do.

Decided on 2026-11-29: (a). Carried out in #1544, with ★5.

### ★16 A Dependabot group for the actions

After #1530 Dependabot opens one pull request per folder, so a bump of an action that the workflows and the composite action share comes in two pull requests.

- (a) Add a group for every action update, so that each week's updates come in one pull request.
- (b) Leave one pull request per action and folder.

Recommended: (a). The CI then runs once for the week's action updates.

Decided on 2026-11-29: (a). Carried out in #1552.

## Follow-ups

What is left after the decisions, as of 2026-11-29:

- ★14 (b): one run over the workspace (`cargo nextest run --workspace`, leaving out what an OS cannot build) or a scope of `tools/dev.py`, in place of the per-crate commands. It changes how the Rust jobs are split and how long they take, so it is a pull request of its own.
- ★12: a maintainer adds `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` and `IMMUTABLE_RELEASES_READ_TOKEN` to the environment `release`, then deletes the repository secrets of the same names after #1550 is merged.
- ★4 and ★11: one manual run of `release.yml` on develop after #1543 and #1547 are merged, to see the Windows package built without caches and without install scripts.
- ★16: the first weekly Dependabot run after #1552 shows whether the composite action's update comes in the same pull request as the workflows'.

## Method and limits

- The inventory script read the workflows with PyYAML, and the path patterns were matched against `git ls-files`.
- The SonarCloud findings were read through its public API (`api/issues/search`, `api/settings/values`, `api/project_analyses/search`). The rule descriptions were not available without signing in, so the fixes follow the findings' messages.
- Not checked: SonarCloud's analysis of the fixes (excluded, ★1), how Dependabot reads the new entry (it reads the default branch only), and the workflows changed by the pull requests, which CI runs on them.

---

# 2026-11-29のGitHub Actionsのワークフローの監査（日本語版）

この文書は、develop のc291ed159（`.github/`は1d7287e47でも同じ）で行った、`.github/workflows/`のワークフローと`.github/actions/`の複合アクションの監査の記録です。日付を付けた記録で、全ワークフローの一覧、設計・名前・まとまり・保守性の所見、PRで直したこと、保守担当者が決めること（★1〜★16）を挙げます。「今」はそのコミットの時点を指します。

使った道具は、actionlint 1.7.12とzizmor 1.32.0（`python tools/dev.py check --scope workflows`、zizmorは`--persona=pedantic`と`--persona=auditor`でも流した）、プロジェクト`kein5_astarot`のSonarCloudの公開API、ルールセット・Actionsのキャッシュ・code scanning・実行の記録を読むGitHubのAPIです。

## 要約

- ワークフローは19本、ジョブは27個、複合アクションは1つです。どのジョブにも時間の上限があり、どのワークフローも最上位の権限は読み取りだけです（`contents: read`。`prepare-release.yml`は`actions: read`も）。24か所のcheckoutはすべて`persist-credentials: false`で、外部のアクションの75か所の利用はすべて40桁のコミットのSHAで固定しています。
- actionlintの指摘は0件です。zizmorの既定の設定でも0件でした（5件は`.github/zizmor.yml`とコメントで、理由を書いて除外）。auditorの設定では、情報が24件、軽い指摘が20件、中程度の指摘が7件（environmentの外でsecretsを使う、★12）でした。
- SonarCloudの指摘は、ワークフローでは14件で、すべて`voice-tests.yml`でした。規則`githubactions:S8541`と`githubactions:S8544`が、uvのコマンド7か所に出ていました。#1507で直しました。SonarCloudは2026-11-29にこれらを「修正済み」で閉じましたが、ワークフローを変えたからではなく、解析の除外に`.github/**`が足されたためです（★1）。
- 判断の要らない直しがほかに2つあります。#1518では、ルートの`Cargo.toml`と`Cargo.lock`だけが変わったときにも、Linux候補とWindowsのアプリの試験が動くようにしました。#1353からは、Rustの依存の更新はどれもこの2つしか変えません。#1530では、#490で取り残された複合アクションのアクションを、Dependabotが上げられるようにしました。
- 大きな点は判断事項にしました。主なCIの同時実行、キャッシュの大きさ、リリースのビルドのキャッシュ、ワークフローの名前とまとまり、写した手順です。判断事項は16件です。

## 一覧

### ワークフロー

| ファイル | `name:` | きっかけ | ジョブ | 役割 |
|---|---|---|---|---|
| `voice-tests.yml` | ASTAROT voice contracts (no models) | developとmainへのpush、すべてのPR、`merge_group`、手動 | `headless`、`core-integration`、`crates`、`integration`（それぞれUbuntuとWindows）、`rust-coverage`、`commit-conventions` | 主なCI。開発の道具、音声の契約、lint、UI、Rustの中核とクレート、カバレッジ、Playwrightの結合テスト、コミットメッセージ。developでは4つのチェックが必須。 |
| `repo-checks.yml` | Repository checks | developとmainへのpush、すべてのPR、`merge_group`、手動 | `checks` | actionlint、zizmor、lychee、hk、gitleaks、osv-scannerを1ステップずつ。 |
| `dependency-review.yml` | Dependency review | すべてのPR、`merge_group` | `dependency-review` | 既知の脆弱性のある依存を足すPRを止める。必須。 |
| `rust-crates.yml` | Rust crate licenses and sources | マニフェストかロックを変えるPR、developとmainへのpush、手動 | `deny` | ルートのワークスペースにcargo-deny。 |
| `app-tests-windows.yml` | App unit tests on Windows | developへのpushとPR（どちらもpathsで絞る）、手動 | `src-tauri` | Windowsで、Tauriのアプリの単体試験。 |
| `installer-update-tests.yml` | Windows installer update scenarios | pathsで絞ったPR、手動 | `windows-update` | NSISのインストーラーを作り、インストール、更新、改名の手順を試す。 |
| `windows-package.yml` | Windows package resources | pathsで絞ったdevelopへのPR、手動 | `resources` | `bat\build.bat`を動かし、`_internal`を検査する。 |
| `build-linux.yml` | ASTAROT Linux candidate (no publication) | pathsで絞ったPR、手動 | `candidate` | Linuxの配布物を作り、受け入れの試験をする。手動の実行は、署名したビルドの来歴つきのリリース候補。mainでは必須。 |
| `release.yml` | Validate ASTAROT distribution | mainへのPR、手動 | `changelog`、`build`、`candidate` | Windowsの配布物とインストーラーを作り、候補を検査して記録する。mainでは`candidate`が必須。 |
| `release-draft-auto.yml` | Start ASTAROT release draft | mainへマージしたリリースのPR、手動 | `draft` | 2つの候補のワークフローを始めて待ち、`prepare-release.yml`を始める。 |
| `prepare-release.yml` | Prepare verified ASTAROT release draft | 手動 | `draft` | 候補を検証し、アップデーターのファイルに署名し、リリースの下書きを作る。 |
| `release-back-merge.yml` | Open ASTAROT back-merge pull request | 正式版の公開 | `back-merge` | mainからdevelopへ戻すPRを開く。 |
| `update-channels.yml` | Point the ASTAROT beta update channel | リリースの公開、手動 | `beta` | `updater-channels`のブランチに`beta/latest.json`を書く。 |
| `pages.yml` | ASTAROT user documentation (GitHub Pages) | pathsで絞ったPRとdevelopへのpush、手動 | `build`、`deploy` | `site/`をビルドし、developから公開する。 |
| `publish-badges.yml` | Publish ASTAROT test and coverage badges | `voice-tests.yml`の後、手動 | `publish` | バッジのJSONを`badges`のブランチに書く。 |
| `pipeline-latency.yml` | Pipeline latency on Bencher | `voice-tests.yml`の後 | `send`（OSごと） | 計ったパイプラインの時間をBencherに送る。 |
| `bencher-measures.yml` | Bencher measures | 手動 | `measures` | Bencherの2つの計測の項目と単位を作る。 |
| `scorecard.yml` | Scorecard supply-chain security | developへのpush、毎週、ブランチの保護の変更、手動 | `analysis` | OpenSSF Scorecardの点を公開する。 |
| `ci-failures.yml` | Weekly CI failures | 毎週、手動 | `count` | 直近7日間に失敗したジョブを、ジョブの要約に数える。 |

複合アクション`.github/actions/windows-package`（「Build a Windows package」）を使うのは、`release.yml`の`build`のジョブだけです。CodeQLはリポジトリのファイルではなくGitHubの既定の設定で動き、mainはその結果を必須にしています。

### ワークフローのつながり

- `publish-badges.yml`と`pipeline-latency.yml`は、`workflow_run`で`voice-tests.yml`の後に動きます。追う相手は名前「ASTAROT voice contracts (no models)」で決まります。どちらもdevelopにある自分のファイルで動き、追う実行のコードはcheckoutしません。
- `release-draft-auto.yml`は、`gh workflow run`で`build-linux.yml`と`release.yml`を始め（`tools/release_automation.py`）、終わりを待ってから、その実行のIDで`prepare-release.yml`を始めます。
- `prepare-release.yml`は、`.github/workflows/build-linux.yml`か`.github/workflows/release.yml`が署名したビルドの来歴のある候補のファイルだけを受け付けます（`tools/prepare_release.py`）。
- リリースを公開すると、`release-back-merge.yml`（正式版だけ）と`update-channels.yml`が動きます。
- `bencher-measures.yml`は、`pipeline-latency.yml`が送るBencherの計測の項目を用意します。

### ほかから参照されている名前

| 名前 | 使っているところ | 名前を変えると壊れるもの |
|---|---|---|
| ジョブ名`headless (ubuntu-latest)`、`headless (windows-latest)`、`commit-conventions`、`dependency-review` | developのルールセットの必須チェック | ルールセットが新しい名前を挙げるまで、developへのPRをマージできない。 |
| ジョブ名`candidate`（`build-linux.yml`）と`Windows candidate (not a release)` | 上の4つと合わせて、mainのルールセットの必須チェック | ルールセットを直すまで、リリースのPRをマージできない。 |
| ワークフロー名「ASTAROT voice contracts (no models)」 | 2本のワークフローの`workflow_run`、`tests/voice/test_security_regressions.py` | バッジとBencherが、エラーを出さずに止まる（#1412と同じ）。今は試験が気づく。 |
| `headless`、`core-integration`、`crates`で始まるジョブ名 | `tools/test_badges.py` | 単体試験と結合テストのバッジが、それらのジョブを数えなくなる。 |
| ファイル名`voice-tests.yml`、`build-linux.yml`、`release.yml` | READMEのバッジ（両方の言語）、`tools/prepare_release.py`（来歴の署名をしたワークフロー）、`tools/release_automation.py`、`.github/CODEOWNERS`、多くの文書 | バッジ、作った候補の検証、リリースの自動化。 |
| 成果物の名前（`badge-*`、`core-tests-junit-*`、`pipeline-latency-*`、`ASTAROT-*-candidate`） | `publish-badges.yml`、`pipeline-latency.yml`、`tools/prepare_release.py` | 公開とリリースの下書き。 |
| ワークフロー名とジョブ名の全般 | `tools/ci_failures.py`が週ごとの集計を名前でまとめる | 週ごとの表のつながりだけ。 |

## 観点ごとの所見

### 全体の設計

- きっかけ。すべてのPRで動くのは3本（`voice-tests.yml`、`repo-checks.yml`、`dependency-review.yml`）で、6本はpathsで絞っています。リリースのワークフローは、手動か`release-draft-auto.yml`から始まります。`merge_group`が3本にありますが、このリポジトリは個人のアカウントのもので、マージキューは組織でしか使えません（★8）。
- pathsの絞り込み。#1353から、Rustの依存の更新はルートの`Cargo.toml`と`Cargo.lock`しか変えませんが、`build-linux.yml`と`app-tests-windows.yml`はこの2つを挙げていませんでした（#1518で直した）。`build-linux.yml`は`*.html`を挙げていましたが、ページが`src-ui/`に移ってから当たるファイルはありません（#1518で直した）。複合アクションを変えても、developへのPRではどのワークフローも動きません。`release.yml`はmainへのPRでしか動きません。
- 同時実行。グループがあるのは11本で、8本にはありません。主なCI（`voice-tests.yml`、ジョブ10個のうち4個がWindows）にもないため、PRにpushしても、前のコミットの実行が動き続けます（★2）。40分のWindowsのジョブを持つ`installer-update-tests.yml`にもありません。
- 権限。どのワークフローも最上位の権限は読み取りだけで（`contents: read`。`prepare-release.yml`は`actions: read`も）、それより広い権限が要るジョブは、理由をコメントに書いています。`tests/voice/test_security_regressions.py`がこれを固定し、ステップごとに見てよいsecretsと、`run:`に`${{`を書かない決まりも確かめています。secretsを使うのは3本で、どれもenvironmentを通していません（★12）。
- キャッシュ。`Swatinem/rust-cache`を使うステップが8か所あり、`jdx/mise-action`は既定で道具をキャッシュします。キャッシュは52個で10.7 GBあり、GitHubがリポジトリごとに残す10 GBを超えているので、古いものから消えます。PRの実行は自分の写しを保存します。`rust-coverage`のキャッシュ（685 MB）は、その日にdevelopの分とPRの分2つの、合わせて3回保存されていました（★3）。リリースのビルドは、コメントと試験の決まりに反してキャッシュを使っています（★4）。
- matrix。主なCIの4つのジョブは、`ubuntu-latest`と`windows-latest`で`fail-fast: false`で動きます。ランナーの名前は混ざっています。4本は`ubuntu-latest`（miseのキャッシュのキーから見ると、今はUbuntu 26.04）、ほかは`ubuntu-24.04`です（★9）。
- 使い回し。複合アクションは1つです。いくつかの手順は、ワークフローの間で写しています（★13）。

### 名前

- ファイル名はケバブケースですが、決まった形はありません（`app-tests-windows.yml`と`installer-update-tests.yml`、`build-linux.yml`と`windows-package.yml`）。2つのファイル名は、中身を表さなくなっています。`release.yml`はWindowsの候補を作り、`voice-tests.yml`は主なCI全体を持っています。READMEのバッジ、`tools/prepare_release.py`の来歴の検査、リリースの自動化は、ファイル名に頼っています（★6）。
- ワークフロー名に決まりはありません。9本が名前に「ASTAROT」を含みますが、どのワークフローもASTAROTのものです。6本は命令の形（「Start ASTAROT release draft」）、13本は名詞句（「Repository checks」）です。かっこの注記が付くものもあります（「(no models)」「(no publication)」）。「ASTAROT voice contracts (no models)」は、0.5のころにこのワークフローが動かしていたものを表しています（★5）。
- ジョブのIDはどれもケバブケースです。ジョブに名前を付けているのは`release.yml`だけです。Linux候補のジョブには名前がないため、mainの必須チェックは「Windows candidate (not a release)」の隣で「candidate」と表示されます（★7）。zizmorのauditorの設定は、名前のないジョブを24個挙げます。
- 同時実行のグループは、ほとんどが`<ファイル名>-${{ github.ref }}`の形です。例外は`windows-candidate-…`（`release.yml`）、`linux-build-${{ github.workflow }}-…`（`build-linux.yml`）、`release-draft`（`prepare-release.yml`）です。どこからも参照されていないので、★5の直しで名前に合わせられます。
- 名前のないステップ（`- run: …`）が多く、ログにはコマンドが出ます。1行のコマンドなら読みやすく、変える必要はありません。

### まとまり

- ワークフローは4つのまとまりに分かれます。変更の検査（主なCI、リポジトリの検査、依存の確認、pathsで絞ったビルドと試験）、リリースの流れ（2つの候補、自動の下書き、下書き、mainからの戻し、更新のチャネル）、CIの後の公開（バッジ、Bencher、Scorecard、Pages）、定期の報告（週ごとのCIの失敗）です。GitHubはワークフローを名前のアルファベット順に並べるので、Actionsのタブではこのまとまりが見えません（★5）。
- `voice-tests.yml`には、種類の違うジョブが入っています。`commit-conventions`は、`repo-checks.yml`のジョブと同じく、リポジトリそのものを検査します（★15）。
- Rustの試験は、5本のワークフローに分かれています。`voice-tests.yml`（`core-integration`、`crates`、Linuxの`headless`、`rust-coverage`）、`app-tests-windows.yml`、`build-linux.yml`（Linuxでのアプリの試験）、`rust-crates.yml`（cargo-deny）です。`voice-tests.yml`はクレートを1つずつ挙げていて、`tools/dev.py`の一覧とは別です（★14）。
- Dependabotのグループは、エコシステムの名前で始まります（`npm-react-major`、`cargo-minor-and-patch`）。GitHub Actionsの設定にはグループがありません（★16）。

### 保守性

- 外部のアクションは、どれもコミットのSHAで固定し、版をコメントに書いています。複合アクションの`jdx/mise-action`（5.2.7。ワークフローは5.2.8）を除き、どれも公開から14日以上たった最新の版です。Dependabotは複合アクションを見ていませんでした。#1530で直します。14日に満たない新しい版は、dependency-review-action 5.0.1、bencher 0.6.18、scorecard-action 2.6.0、codeql-action 4.39.4です。Dependabotの14日の待ち期間が受け持ちます。
- miseの版`2026.11.8`は、`jdx/mise-action`の16か所すべてに書いてあります。Dependabotはこの入力を上げず、16か所がそろっていることを確かめる試験もありません（★13）。
- 2つのPythonのインストールが`uv.lock`を通っていません。複合アクションの`uv pip install --system tqdm`は版がなく、`installer-update-tests.yml`の`python -m pip install pywinauto==0.6.9`はハッシュがなく、依存の版も固定していません（★10）。2つの`npm ci`はパッケージのインストールのスクリプトを動かします。ほかのワークフローは`--ignore-scripts`を付けています（★11）。
- 再試行つきでシステムのパッケージを入れる手順（4か所）、PipeWireの私用のグラフを用意する手順（3か所）、版の欄を確かめる手順（2か所）、Windowsの`_internal`を検査する手順（2か所）は、手で写しています（★13）。
- ワークフローを決まりどおりに保つ試験は、`tests/voice/test_security_regressions.py`、`tests/devtools/test_toolchain_pins.py`、`tests/devtools/test_dependabot_groups.py`、`tests/devtools/test_codeowners.py`、#1518からの`tests/devtools/test_cargo_workspace.py`です。#1530の前は、どれも複合アクションのステップを読んでいませんでした。
- コメントは、そのステップや設定がある理由を書いていて、ほとんどは正確です。古いものが2つあります。`dependency-review.yml`のマージキューの話（★8）と、`build-linux.yml`の「手動の実行はキャッシュなしでビルドする」です。後者はLinuxでは正しいのですが、Windowsの配布物には当てはまりません（★4）。

### 道具の結果

- actionlint 1.7.12: 指摘なし。
- zizmor 1.32.0の既定の設定: 指摘なし。`--persona=auditor`では、名前のないジョブ24個（情報）、zizmorが求めるコメントのない権限12か所（軽い）、同時実行のないワークフロー8本（軽い）、environmentの外でのsecretsの利用7か所（中程度）。
- SonarCloud: `voice-tests.yml`の14件。`githubactions:S8541`と`githubactions:S8544`が、44、60、70、71、72、90、101行目（`uv pip sync`と6つの`uv run`）に出ていました。すべて2026-11-29の09:00（UTC）に「修正済み」で閉じられました。`sonar.exclusions`に`.github/**`と`tools/**`が足された後の解析です。同じ変更で、`tools/ci/*.sh`の`shell:S7688`の20件も閉じられましたが、この監査の範囲の外です。
- code scanning: 未解決の警告は9件で、すべてリポジトリ全体を見るScorecardの項目です（Binary-Artifacts 4件、Maintained、Fuzzing、Code-Review、CII-Best-Practices、Branch-Protection）。ワークフローの中のものはなく、ScorecardのToken-PermissionsとPinned-Dependenciesは通っています。

## PRで直したこと

| PR | 変えること | コードオーナーのレビュー |
|---|---|---|
| #1507 | SonarCloudの14件。`voice-tests.yml`は`uv sync --locked --no-build --only-group voice-test`で入れ、道具を`uv run --locked --no-build --only-group voice-test`で動かす。 | 不要 |
| #1518 | `build-linux.yml`と`app-tests-windows.yml`にルートの`Cargo.toml`と`Cargo.lock`を足し、`build-linux.yml`から`*.html`を外す。試験で決まりを守る。 | 必要（`build-linux.yml`） |
| #1530 | Dependabotが`.github/actions/*`も読む。どの複合アクションも対象に入ることを試験で守り、ステップのセキュリティの試験を複合アクションにも当てる。 | 不要 |

## 判断事項

それぞれに選択肢とおすすめを書きます。上のPRでは、どれも行っていません。2026-11-29に、16件すべてがおすすめのとおりに決まりました（記録は#1541）。各項目の終わりの注記に、行う場所を書きます。

### ★1 SonarCloudの解析の範囲

2026-11-29から、`sonar.exclusions`に`.github/**`と`tools/**`（ほかにfixtures、tests、UIの試験のファイル）が入っています。actionlintとzizmorが見ないuvのコマンドを見つけたのは、SonarCloudのGitHub Actionsの規則でした。

- (a) 除外から`.github/**`を外し、ほかは残す。
- (b) `.github/**`と`tools/**`を外す。`tools/ci/`のシェルの20件と、Pythonの道具の指摘が戻ってくる。
- (c) 除外を残し、ワークフローはactionlintとzizmorに任せる。

おすすめ: (a)。#1507のマージの後にすれば、ワークフローは指摘0件から始まります。設定はSonarCloudのプロジェクトの解析の範囲にあり、変えられるのは保守担当者だけです。

決定（2026-11-29）: 選択肢a。2026-11-29にSonarCloudの設定で行いました。`sonar.exclusions`は、今は`tools/**`、`**/fixtures/**`、`**/tests/**`、`**/*.test.ts`、`**/*.test.tsx`です。

### ★2 主なCIの同時実行

- (a) `voice-tests.yml`にグループ`voice-tests-${{ github.ref }}`を付け、動いている実行を取り消すのはPRのときだけにする（`pages.yml`と同じ）。`installer-update-tests.yml`にも同じものを付ける。
- (b) developへのpushも含め、すべてのきっかけで取り消す。
- (c) 変えない。

おすすめ: (a)。PRに新しくpushすると、古い実行のランナーが空きます。developへのpushはどれも最後まで動くので、`publish-badges.yml`とBencherはコミットごとに結果を受け取れます。必須チェックの名前は変わりません。

決定（2026-11-29）: 選択肢a。#1542で行います。PR以外の実行はそれぞれ別のグループなので、developへのpushは互いを待たず、消えることもありません。

### ★3 キャッシュの大きさ

- (a) Rustのキャッシュはdevelopでだけ保存する（`Swatinem/rust-cache`の各ステップに`save-if: ${{ github.ref == 'refs/heads/develop' }}`）。miseのキャッシュも同じにする（`cache_save`）。PRはdevelopのキャッシュを読み、何も保存しない。
- (b) キャッシュのキーを粗くし、ジョブの間で分け合う。
- (c) 変えない。

おすすめ: (a)。`app-tests-windows.yml`のコメントも、developのpushがPRの読むキャッシュを保つと書いています。PRで実行をやり直したときは、自分のキャッシュなしでビルドすることになります。

決定（2026-11-29）: 選択肢a。#1543で行います。developで動かない`installer-update-tests.yml`は、`app-tests-windows.yml`がdevelopで保存するキャッシュを読みます。

### ★4 リリースのビルドのキャッシュ

`build-linux.yml`のコメントと試験は、手動の実行は候補をキャッシュなしでビルドすると書いています。Linuxではそのとおりです。`release.yml`では、`build`のジョブが複合アクションでWindowsの配布物をビルドし、複合アクションは毎回Rustのキャッシュを戻します。試験が読むのは`candidate`のジョブだけです。`jdx/mise-action`は、両方の候補のジョブで道具のキャッシュを戻します。`prepare-release.yml`では切ってあります。

- (a) キャッシュはPRの実行だけで使う。複合アクションのRustのキャッシュに条件を付け、候補のワークフローを手動で動かすときは`jdx/mise-action`を`cache: false`にし、試験を`build`のジョブと複合アクションにも広げる。複合アクションの`jdx/mise-action`には`install_args`も付ける。今は`mise.toml`の道具をすべて入れていて、ソースからビルドするものも含みます。
- (b) Windowsのビルドではキャッシュを認め、例外としてコメントと試験に書く。

おすすめ: (a)。最近の実行では、Windowsのビルドはキャッシュありで6分、なしで14〜18分で、上限の75分に十分収まります。変えるファイルはコードオーナーの対象です。

決定（2026-11-29）: 選択肢a。#1543で行います。複合アクションのRustのキャッシュは、★3のもとでは保存する実行がないので外しました。

### ★5 ワークフローの名前

- (a) どのワークフローにも「<まとまり>: <何をするか>」の形で、「ASTAROT」を付けない名前を付ける。たとえば`voice-tests.yml`は「CI: tests and checks」、ほかに「Release: Linux candidate」「Publish: badges」「Report: weekly CI failures」。Actionsのタブで、まとまりごとに並びます。追う側の`workflow_run`と試験は、同じPRで直す。
- (b) 「ASTAROT」を外し、`voice-tests.yml`の古い名前だけを直す。
- (c) 変えない。

おすすめ: (a)。専用のPRを1本にします。必須チェックはジョブ名なので変わりません。週ごとのCIの失敗の表は、新しい行から始まります。

決定（2026-11-29）: 選択肢a。#1544で、★9、★15と一緒に行います。

### ★6 ファイル名

- (a) ファイル名を1つの形にそろえる（たとえば`release.yml`を`windows-candidate.yml`に、`voice-tests.yml`を`ci.yml`に）。
- (b) ファイル名は残し、中身はワークフロー名（★5）で表す。

おすすめ: (b)。ファイル名を変えると、Actionsのタブで履歴が分かれ、READMEのバッジが壊れ、`tools/prepare_release.py`が候補の来歴に求める署名のワークフローも変わります。変える前に作った候補は、検証を通らなくなります。

決定（2026-11-29）: 選択肢b。変更はありません。

### ★7 Linux候補の必須チェックの名前

- (a) ジョブに`Linux candidate (not a release)`と名前を付け、同時にmainのルールセットの必須チェックも直す。
- (b) 「candidate」のまま残す。

おすすめ: (a)。mainのルールセットはチェックが最新であることを求めるので、リリースのPRが開いていないときに行います。

決定（2026-11-29）: 選択肢a。#1545で行い、mainのルールセットは2026-11-29から「Linux candidate (not a release)」を求めます。

### ★8 `merge_group`のきっかけ

- (a) `voice-tests.yml`、`repo-checks.yml`、`dependency-review.yml`から`merge_group`を外し、マージキューのコメントも消す。
- (b) 組織へ移る日に備えて残す。

おすすめ: (a)。リポジトリは個人のアカウントのもので、2026-11-22のCIの監査も、この理由でマージキューを対象から外しました。

決定（2026-11-29）: 選択肢a。#1542で行います。

### ★9 ランナーの名前

- (a) 混ざったまま残し、決まりを書く。リリース候補とそれを作るジョブは固定の版（配布物のglibcのため）、試験は`ubuntu-latest`、ScorecardはAPIが求めるので`ubuntu-latest`。
- (b) どこでも固定の版を書く。matrixの値は必須チェックの名前に入るので、ルールセットも変わる。

おすすめ: (a)。`bencher-measures.yml`と`pipeline-latency.yml`は、同じ決まりで固定の版に移しても、そのままでも構いません。

決定（2026-11-29）: 選択肢a。決まりは`docs/development.md`の「GitHub Actionsのワークフロー」にあります（#1544）。

### ★10 uv.lockの外のPythonのパッケージ

- (a) 2つの用途（Windowsの配布物のビルドで`utils/zip.py`が使うtqdm、インストーラーのGUIの試験のpywinauto）の依存グループを`pyproject.toml`に足し、`uv.lock`からハッシュと`--no-build`で入れる。
- (b) ワークフローに正確な版とハッシュを書く。
- (c) 変えない。

おすすめ: (a)。版は14日の決まりに従い、どのパッケージもアプリには入りません。複合アクションはコードオーナーの対象です。

決定（2026-11-29）: 選択肢a。#1547で行います（グループ`windows-package`と`installer-test`）。

### ★11 `npm ci`のインストールのスクリプト

- (a) 複合アクションと`installer-update-tests.yml`の`npm ci`に`--ignore-scripts`を付け、developでの`release.yml`の手動の実行1回と、インストーラーのワークフローで確かめる。
- (b) 変えない。

おすすめ: (a)。`package.json`自身にはインストールのスクリプトがなく、ほかのワークフローはすでに`npm ci --ignore-scripts`の後でUIをビルドし、TauriのCLIを動かしています。

決定（2026-11-29）: 選択肢a。#1547で行います。developでの`release.yml`の手動の実行は、そのマージの後です。

### ★12 environmentに入れるsecrets

- (a) `TAURI_SIGNING_PRIVATE_KEY`とそのパスワード、`IMMUTABLE_RELEASES_READ_TOKEN`を、mainとdevelopだけが使えるenvironment`release`に移し、`prepare-release.yml`のジョブに`environment: release`を付ける。Bencherのキーはリポジトリのsecretsのまま。
- (b) Bencherのキーもenvironmentに入れる。
- (c) 変えない。

おすすめ: (a)。アップデーターの署名の鍵はいちばん大事なsecretsで、environmentに入れれば、リリースするブランチだけに限れます。リポジトリの設定と`tests/voice/test_security_regressions.py`を一緒に変えます。

決定（2026-11-29）: 選択肢a。#1550で行います。environment`release`（mainとdevelopだけ）は2026-11-29に作りました。3つのsecretsの値は、保守担当者が移します。

### ★13 写した手順とmiseの版

- (a) 再試行つきでシステムのパッケージを入れる手順とPipeWireの用意を`tools/ci/`の台本に移し（`prefer_ubuntu_archive.sh`と同じ形）、`release.yml`の版の確認は複合アクションのものを使い、16か所のmiseの版がそろうことを確かめる試験を足す。
- (b) `.github/actions/`の複合アクションにする。コードオーナーの対象のファイルになる。
- (c) 変えない。

おすすめ: (a)。台本はほかの道具と一緒に試験でき、コードオーナーのレビューも要りません。

決定（2026-11-29）: 選択肢a。#1549で行います。

### ★14 Rustの試験の挙げ方

CIは、`voice-tests.yml`で`--manifest-path`を指定する28個のコマンドで、クレートを1つずつ試しています。これが`tools/dev.py`の`NATIVE_CRATES`とそろっているかを確かめる試験はありません。`native/audio-routing`の単体試験（`src/`に167件）は、失敗を返すどのジョブでも動いていません。`headless`は私用のPipeWireのグラフで、3つの試験のファイルの無視の印の付いた試験を動かすだけで、`rust-coverage`はワークフローを失敗にしません。

- (a) Linuxの`headless`のジョブに`audio-routing`の試験を足し、`NATIVE_CRATES`のどのクレートも`voice-tests.yml`で試されることを確かめる試験を足す。
- (b) 各行を、ワークスペース全体の1回の実行（`cargo nextest run --workspace`。OSがビルドできないものは外す）か、`tools/dev.py`のスコープに置き換える。
- (c) 変えない。

おすすめ: (a)。選択肢bは、その後に回します。CIで一度も動いていない試験を足すので、初めは失敗が出るかもしれません。

決定（2026-11-29）: 選択肢aの後に選択肢b。aは#1551で行います。bは残りの作業です。

### ★15 `commit-conventions`の置き場所

- (a) ジョブを`repo-checks.yml`に移す。チェックの名前は変わらないので、ルールセットはそのままでよい。
- (b) `voice-tests.yml`に残す。

おすすめ: (a)。★5と一緒に行います。`repo-checks.yml`のほかのステップと同じく、リポジトリそのものを検査するものです。

決定（2026-11-29）: 選択肢a。#1544で、★5と一緒に行います。

### ★16 アクションのDependabotのグループ

#1530の後、Dependabotは場所ごとにPRを出すので、ワークフローと複合アクションが使う同じアクションの更新は、2本のPRで来ます。

- (a) アクションの更新を全部1つのグループにし、週ごとの更新を1本のPRにまとめる。
- (b) アクションと場所ごとに1本のPRのままにする。

おすすめ: (a)。その週のアクションの更新に対して、CIが1回で済みます。

決定（2026-11-29）: 選択肢a。#1552で行います。

## 残りの作業

判断の後に残っていること（2026-11-29の時点）:

- ★14の選択肢b: クレートごとのコマンドを、ワークスペース全体の1回の実行（`cargo nextest run --workspace`。OSがビルドできないものは外す）か、`tools/dev.py`のスコープに置き換えること。Rustのジョブの分け方とかかる時間が変わるので、別のPRにします。
- ★12: 保守担当者が、environment`release`に`TAURI_SIGNING_PRIVATE_KEY`、`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`、`IMMUTABLE_RELEASES_READ_TOKEN`を足し、#1550のマージの後に、同じ名前のリポジトリのsecretsを消すこと。
- ★4と★11: #1543と#1547のマージの後に、developで`release.yml`を手動で1回動かし、Windowsの配布物がキャッシュなし、インストールのスクリプトなしでビルドできるのを見ること。
- ★16: #1552の後の最初の週のDependabotの実行で、複合アクションの更新がワークフローの更新と同じPRで来るかを見ること。

## やり方と限界

- 一覧の台本はワークフローをPyYAMLで読み、pathsの型は`git ls-files`に当てて確かめました。
- SonarCloudの指摘は公開API（`api/issues/search`、`api/settings/values`、`api/project_analyses/search`）で読みました。規則の説明はサインインしないと読めなかったので、直し方は指摘の文面に従っています。
- 確かめていないこと: 直しのSonarCloudでの解析（除外されている、★1）、新しい設定をDependabotがどう読むか（既定のブランチしか読まない）、PRで変えたワークフローの実行（各PRのCIが動かす）。
