---
name: release
description: Steps for releasing an ASTAROT version. Covers the release/X.Y branch, the beta change freeze on that branch, cherry-picking fixes from main, version bump, CHANGELOG, release notes (docs/release-notes), candidate builds, the draft from prepare-release.yml, checks before publishing (tag_name, real PCs, telemetry), publishing, checks after it (latest, the Worker's latest.json, asset count), the support matrix and verification records, retiring old release branches and stopping delivery. Use when asked to prepare, draft, publish, check or halt a release (beta, stable or hotfix), bump a version or write release notes. Not for ordinary pull requests (pull-request skill). ASTAROTの版を出す手順。release/X.Yブランチ、そのブランチ上のベータ期間の変更凍結、mainからの修正のcherry-pick、版上げとCHANGELOG、リリースノート（docs/release-notes）、候補のビルド、prepare-release.ymlでの下書き、公開前のtag_name・実機・テレメトリの確認、公開、公開後のlatest・Workerのlatest.json・資産の件数の確認、対応環境の表と検証の記録の更新、古いreleaseブランチの後始末、問題が見つかったときの配信停止を扱う。リリース、版上げ、ベータ、正式版、ホットフィックスの版、下書き、公開、リリースノート、配信停止を頼まれたときに使う。通常のPRはpull-requestスキル。
---

# Releasing a version

[日本語版](#版を出す日本語版)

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

1. The release branch (`release/X.Y`, with the beta change freeze on that branch only)
2. Building the candidates
3. The draft
4. Checks before publishing (tag_name, real PCs and, for a stable release, the beta period's telemetry)
5. Publishing
6. Checks after publishing (make_latest, releases/latest, the Worker's latest.json and the asset count)
7. Updating the support matrix and the verification records (stable releases and patches)
8. Post-release cleanup (retiring the previous `release/X.(Y-1)` branch)

## 1. The release branch

Cut `release/X.Y` from `origin/main` when starting the first beta of a minor series (`X.Y.0-beta.1`), and reuse `origin/release/X.Y` for later betas, the stable release (`X.Y.0`) and patches (`X.Y.Z`) of that series (ADR-020). For a series that predates `release/*` branches (such as `0.8` before `0.9.0` ships), create `release/0.8` from `v0.8.0` only when `origin/release/0.8` does not exist yet, push it, merge a pull request into `release/0.8` that cherry-picks the `release/*` workflow and release-tooling commits from `main`, and reuse `origin/release/0.8` for subsequent patches ("Urgent fixes to a published version" in `release-candidates.md`).

```sh
git fetch origin --tags
# First beta of a new minor series (creates release/X.Y from main)
git worktree add ../<repository-name>-release-<X.Y> -b release/X.Y origin/main
# First patch of a pre-release/* series when origin/release/X.Y does not exist yet
git worktree add ../<repository-name>-release-<X.Y> -b release/X.Y v<X.Y>.0
# Existing release/X.Y (later betas, stable release and subsequent patches)
git worktree add ../<repository-name>-release-<X.Y> -b <work-branch> origin/release/X.Y
```

When creating a new `release/X.Y`, push it to `origin` first; after that, bring changes onto `release/X.Y` through pull requests into `release/X.Y` (passing the required checks, including the candidate checks).

- **Beta (`X.Y.Z-beta.N`):** On a PR branch targeting `release/X.Y`, set `package.json` to `X.Y.Z-beta.N`, run `npm run update-version`, commit `chore(release): version X.Y.Z-beta.N` and merge into `release/X.Y` with a merge commit. Do not write a beta in `CHANGELOG.md` or in `docs/release-notes/`; its changes go in the pre-release notes.
- **Fixes during the beta period and patches (`X.Y.Z`):** Land the fix on `main` first through an ordinary PR, then cherry-pick its commits onto a PR branch targeting `release/X.Y` with `git cherry-pick -x <commit>` (leaving out merge commits). Confirm with `git diff` that the cherry-picked files match `main`.
- **Stable release (`X.Y.0`) and patches (`X.Y.Z`):**
  1. Set `version` in `package.json` to `X.Y.Z`, and apply it to each file with `npm run update-version`.
  2. Write this version's section in `CHANGELOG.md` with `npm run changelog`. Read the section, and fix lines that are hard to understand in the file. The section is in English only (decision of 2026-11-29); do not add a Japanese section.
  3. Make 1 and 2 one commit, `chore(release): version X.Y.Z`.
  4. Create the scaffold of `docs/release-notes/X.Y.Z.md` with `python tools/changelog.py scaffold-notes` (`mise run changelog:notes`), and rewrite it with the steps of the release-notes skill (see 9). Commit it as `docs(release): add the X.Y.Z release notes`.
  5. Open a pull request into `release/X.Y` (`gh pr create --base release/X.Y`). In its description, write the changes it includes, what you checked and what needs a decision.
  6. Merge the pull request into `release/X.Y` with a merge commit after the maintainer has reviewed it. The `CHANGELOG.md` section links to the commits on the branch, so do not use squash or rebase.

For a stable release, run the full mutation testing (the whole UI side and the list of the main Rust crates) before merging the release pull request into `release/X.Y`, and comment the results on the issue that keeps the record (for now, #550). The commands and the rough times are in "When to run mutation testing" in `docs/development.md`. Do not run it for a beta.

If you add commits after the version bump, rewrite the section with `python tools/changelog.py write --force`. Before rewriting, compare it with the output of `python tools/changelog.py print`.

During the beta period, the change freeze applies only to `release/X.Y`: only fixes for problems found in the betas and release-preparation changes (version bumps, `CHANGELOG.md` updates and release notes) may merge into `release/X.Y`, while `main` stays open for ongoing work ("Change freeze during the beta period" in `release-candidates.md`).

## 2. Building the candidates

For betas, stable releases and patches alike, run "Release: automatic draft" (`release-draft-auto.yml`) by hand on `release/X.Y`. It builds the Linux and Windows candidates at the tip of `release/X.Y` and goes straight on to the draft in 3. Its progress appears in that job's Summary.

```sh
gh workflow run release-draft-auto.yml --ref release/X.Y
gh run list --workflow release-draft-auto.yml --limit 3
gh run watch <run-id>
```

- The workflows that build the candidates are `build-linux.yml` for Linux and `release.yml` for Windows. Build both from the same commit on `release/X.Y`. Candidates are kept for 7 days.
- If the run stops, fix the cause on `release/X.Y`, then run the same workflow by hand on `release/X.Y` again (`gh workflow run release-draft-auto.yml --ref release/X.Y`). Candidates that succeeded at the same commit are reused as they are.

## 3. The draft

"Release: verified draft" (`prepare-release.yml`) makes the draft. The automatic flow in 2 calls it, so you do not usually run it by hand. The workflow checks the candidates' origin, commit, branch (`release/X.Y` matching the version series), version, SHA-256 and build provenance, adds the updater signatures and `latest.json`, and then makes the draft for `v<version>`. A stable release (`X.Y.Z`) is made with `--latest`, and a beta (`X.Y.Z-beta.N`) with `--prerelease --latest=false`.

When you run it by hand, pass the run IDs of the candidates built from the same commit on the same `release/X.Y` branch.

```sh
gh workflow run prepare-release.yml --ref release/X.Y -f linux_run=<run-id> -f windows_run=<run-id>
```

When the draft is ready, note its id and contents.

```sh
gh api 'repos/{owner}/{repo}/releases?per_page=10' \
  --jq '.[] | select(.draft) | {id, tag_name, target_commitish, name, assets: (.assets | length)}'
```

## 4. Before publishing

1. Replace the body with the notes: `docs/release-notes/X.Y.Z.md` for a stable release, and for a beta, the notes written with the steps of the release-notes skill (see 9).

   ```sh
   gh api -X PATCH repos/{owner}/{repo}/releases/<id> -F body=@docs/release-notes/X.Y.Z.md
   ```

2. PATCH the draft with `tag_name` and `target_commitish` stated explicitly, then read it back to check. The commands and the values to check are in "Rewrite the tag name just before publishing" in `release-candidates.md`. If a tag with the same name already exists, stop and tell the maintainer.
3. Finish the checks on real PCs. For Windows, follow "Start the Windows package before publishing" in `release-candidates.md`, and for Linux, "Check on a Linux desktop before publishing". Each section also gives the scope to check (the OS for Windows, the package formats and desktops for Linux, and VR). Write what you could not check under `## 🐞 Known issues` in the release notes. Note what you checked and what you did not, together with the version, the OS and its version, and the package format (they are used in 7).
4. For a stable release, compare the errors during the beta period (`X.Y.Z-beta.N`) with the previous stable release, using the `app_started` and `error` events of ASTAROT's own telemetry system (`vrct-vox-telemetry`). Check that there is no notable rise in the rate of `error` against `app_started`, in the breakdown by `error_code` or in the skew by `os` and `os_version` (the detailed steps are in "Check the beta period's telemetry before publishing" in `release-candidates.md`). If there is a notable rise or a new error with no explanation, hold the release, and check again with the next beta, which fixes the cause. A hotfix has no beta period before it, so check the trend after publishing instead.
5. Report that the release is ready to publish, and wait for the maintainer's review.

## 5. Publishing

The maintainer publishes. When you are asked to publish, publish with a PATCH that states `make_latest` explicitly as a string (`"true"` for a stable release, `"false"` for a beta). The command is at the end of "Rewrite the tag name just before publishing" in `release-candidates.md`.

## 6. After publishing

Check the four points in "Check after publishing" in `release-candidates.md`.

1. The tag's commit is the same as the commit the candidates were built from
2. `releases/latest` is `vX.Y.Z` for a stable release, and stays at the previous stable release for a beta (the result of `make_latest`)
3. For a stable release, the update-check Worker's `latest.json` returns `X.Y.Z`
4. The number and names of the assets match the list of the candidates (the expected count is "(the sum of the `assets` counts of the two candidates) + (the number of Windows ZIP assets) + 5")

If anything differs, fix it or tell the maintainer.

## 7. Update the support matrix and the verification records

After publishing a stable release or a hotfix version, update the user-facing support matrix (`site/ja/guide/support.md` and `site/en/guide/support.md`) and the evidence behind it, `docs/internals/platform-verification.md`, to match the published version (#516). The steps are in "Update the support matrix after publishing" in `release-candidates.md`.

1. Cut a branch such as `docs/support-matrix-X.Y.Z` from `main`.
2. Add the results of the real-PC checks you noted in step 3 of 4 to the evidence list, and update the version and date at the top of the Japanese and English tables, the rows of package formats and the real-PC columns. Do not mark a cell that has only an earlier version's record as checked on this version.
3. Run `python tools/dev.py check --scope voice` (`tests/voice/test_support_matrix.py`) and the build of `site/`.
4. Open a pull request into `main`. The site is published from `main`, so merge it after the version is published.

For a beta, do not change the tables. When you check a beta on a real PC, add it only to the real-PC records in the evidence list.

## 8. Post-release cleanup

Releases ship from `release/X.Y`, so there is no back-merge pull request into `develop`.

1. Keep `release/X.Y` while `X.Y` is the latest published stable series (including while the next series is in beta) so patches (`X.Y.Z`) can ship from it.
2. Delete the previous series' branch (`release/X.(Y-1)`) after the next series' stable release is published and no further patches are planned for it.
3. For a stable release or patch, bring `CHANGELOG.md` and `docs/release-notes/X.Y.Z.md` written on `release/X.Y` back into `main` through a pull request (this can go together with step 7; Issue #1792, D4).

## 9. Release notes

Write the release notes for both stable releases and betas with the steps of the [release-notes skill](../release-notes/SKILL.md). It covers how to collect the pull requests in the range, how to check the facts, how to put the notes together, revising, the checks and putting the notes into the draft. `docs/release-notes/README.md` is authoritative for the format.

- For a stable release, write `docs/release-notes/<version>.md` on the release branch (step 4 of 1) and use it as the body of the GitHub release.
- For a beta, write the notes neither in `docs/release-notes/` nor in `CHANGELOG.md`, and use them only as the body of the pre-release. The notes of stable releases and betas alike are in English only (decision of 2026-11-29, which replaces the bilingual beta notes of the decision of 2026-11-25).
- If the notes disagree with `CHANGELOG.md`, fix `CHANGELOG.md` first, then fix the notes.

## 10. Stopping delivery when a problem is found

When a serious bug is found in a published version, do not delete the published release and tag. Instead, stop delivery to users who have not updated by pointing it back at the previous version. Do not downgrade automatically; release the fix as a new patch version (`X.Y.(Z+1)`) (roll forward). "Stop delivery when a problem is found" in `release-candidates.md` is authoritative for the commands and the detailed cautions.

1. PATCH `make_latest=true` onto the release of the last safe stable version (`v<previous>`), and point `releases/latest`, the stable Worker's `/latest.json` and the official site's download back at the previous version.
2. To stop delivery on the beta channel as well, replace `beta/latest.json` on the `updater-channels` branch with the previous version's `latest.json` and push (`update-channels.yml` does not point it back automatically).
3. At the top of the faulty version's release notes, add what the problem is, that delivery is stopped, and guidance for users who already updated.
4. After the fix is in `main`, if a newer minor beta (`X'.Y'.0-beta.N`) is already published and affected, cherry-pick the fix onto `release/X'.Y'` and publish the fixed beta (`X'.Y'.0-beta.(N+1)`) first so `update-channels.yml` does not point `beta/latest.json` back at an unfixed beta; then cherry-pick onto `release/X.Y` and publish a new patch version (`X.Y.(Z+1)`).

---

# 版を出す（日本語版）

版はGitHub Releasesで公開します。下書きはワークフローが作り、公開は保守担当者が下書きを確かめてから行います。

- タグは手で作らず、pushもしません。`cog bump`も使いません。タグは下書きを公開したときにGitHubが作ります。
- 公開したリリースとタグは、消したり動かしたりしません。
- 全体の図と各段の詳しい説明は`docs/internals/release-candidates.md`が正本です。

| 種類 | ブランチ | 版 | GitHub Releases |
|---|---|---|---|
| ベータ | `main`から切った`release/X.Y` | `X.Y.Z-beta.N` | プレリリース。latestにしない |
| 正式版 | `release/X.Y` | `X.Y.0` | latestにする |
| パッチ・ホットフィックス | `release/X.Y` | `X.Y.Z`（`Z >= 1`） | latestにする |

手順は次の順に進めます。

1. releaseブランチ（`release/X.Y`。ベータ期間の変更凍結はこのブランチだけ）
2. 候補のビルド
3. 下書き
4. 公開の前の確認（tag_name、実機、正式版はベータ期間のテレメトリ）
5. 公開
6. 公開の後の確認（make_latest、releases/latest、Workerのlatest.json、資産の件数）
7. 対応環境の表と検証の記録の更新（正式版とパッチ）
8. 公開後の片付け（前の`release/X.(Y-1)`ブランチの削除）

## 1. releaseブランチ

マイナー版の最初のベータ（`X.Y.0-beta.1`）を始めるときに`origin/main`から`release/X.Y`を切り、同じ系列の以降のベータ、正式版（`X.Y.0`）、パッチ（`X.Y.Z`）はすべて既存の`origin/release/X.Y`を再利用します（ADR-020）。`release/*`導入前の系列（`0.9.0`公開前の`0.8`系統など）にパッチを出すときは、`origin/release/0.8`がまだない初回だけ`v0.8.0`から`release/0.8`を作ってpushし、`main`から`release/*`対応のワークフローとリリース用ツールのコミットをcherry-pickするPRを`release/0.8`へマージしたうえで、以降のパッチでは既存の`origin/release/0.8`を再利用します（`release-candidates.md`の「公開済みの版を急いで直す」）。

```sh
git fetch origin --tags
# 新しいマイナー系列の最初のベータ（main から release/X.Y を新規作成）
git worktree add ../<リポジトリ名>-release-<X.Y> -b release/X.Y origin/main
# release/* 導入前の系列で origin/release/X.Y がまだない初回のパッチ
git worktree add ../<リポジトリ名>-release-<X.Y> -b release/X.Y v<X.Y>.0
# 既存の release/X.Y を使う場合（2回目以降のベータ、正式版、2回目以降のパッチ）
git worktree add ../<リポジトリ名>-release-<X.Y> -b <作業ブランチ> origin/release/X.Y
```

`release/X.Y`を新しく作ったときは先に`origin`へpushし、以降の変更はすべて`release/X.Y`宛てのPRで統合します（候補の検査を含む必須チェックを通します）。

- **ベータ（`X.Y.Z-beta.N`）:** `release/X.Y`宛てのPRブランチで`package.json`を`X.Y.Z-beta.N`にして`npm run update-version`を実行し、`chore(release): version X.Y.Z-beta.N`をマージコミットで`release/X.Y`へ統合します。ベータは`CHANGELOG.md`にも`docs/release-notes/`にも書かず、変更はプレリリースのノートに載せます。
- **ベータ期間の修正とパッチ（`X.Y.Z`）:** 修正はまず通常のPRで`main`へ統合し、そのコミットを`git cherry-pick -x <コミット>`で`release/X.Y`宛てのPRブランチへ取り込みます（マージコミットは除きます）。取り込んだファイルが`main`と一致することを`git diff`で確かめます。
- **正式版（`X.Y.0`）とパッチ（`X.Y.Z`）:**
  1. `package.json`の`version`を`X.Y.Z`にし、`npm run update-version`で各ファイルへ反映します。
  2. `npm run changelog`で`CHANGELOG.md`にこの版の節を書きます。節を読み、分かりにくい行はファイルの上で直します。節は英語だけで、日本語の節は足しません（2026-11-29の決定）。
  3. 1と2を`chore(release): version X.Y.Z`の1つのコミットにします。
  4. `python tools/changelog.py scaffold-notes`（`mise run changelog:notes`）で`docs/release-notes/X.Y.Z.md`の雛形を作り、release-notesスキルの手順で書き直します（9）。`docs(release): add the X.Y.Z release notes`でコミットします。
  5. `release/X.Y`へのPRを開きます（`gh pr create --base release/X.Y`）。本文には、含める変更、確かめたこと、判断が要ることを書きます。
  6. `release/X.Y`へのPRは保守担当者の確認を受けてからマージコミットで統合します。`CHANGELOG.md`の節がブランチ上のコミットへリンクしているので、squashとrebaseは使いません。

正式版では、`release/X.Y`へのリリースPRをマージするまでに、ミューテーションテストの全体（画面側の全体と、Rustの主なクレートの一覧）を回し、結果を記録のIssue（いまは#550）にコメントします。コマンドと時間の目安は`docs/development.md`の「ミューテーションテストを回す場面」にあります。ベータでは回しません。

版上げのあとにコミットを足したときは、`python tools/changelog.py write --force`で節を書き直します。書き直す前に`python tools/changelog.py print`の結果と比べます。

ベータ期間の変更凍結は`release/X.Y`だけに適用します。`release/X.Y`へマージしてよいのはベータで見つかった問題の修正とリリース準備の変更（版番号の更新、`CHANGELOG.md`の追記、リリースノート）だけで、`main`の開発は止めません（`release-candidates.md`の「ベータ期間の変更凍結」）。

## 2. 候補のビルド

ベータ、正式版、パッチのいずれも、「Release: automatic draft」（`release-draft-auto.yml`）を`release/X.Y`で手動実行します。`release/X.Y`の先頭コミットでLinuxとWindowsの候補を作り、そのまま3の下書きまで進めます。経過はそのジョブのSummaryに出ます。

```sh
gh workflow run release-draft-auto.yml --ref release/X.Y
gh run list --workflow release-draft-auto.yml --limit 3
gh run watch <run-id>
```

- 候補を作るワークフローは、Linuxが`build-linux.yml`、Windowsが`release.yml`です。両方を`release/X.Y`の同じコミットから作ります。候補の保存期間は7日です。
- 実行が止まったら、`release/X.Y`の上で原因を直してから同じワークフローを`release/X.Y`で手動実行し直します（`gh workflow run release-draft-auto.yml --ref release/X.Y`）。同じコミットで成功した候補はそのまま再利用されます。

## 3. 下書き

「Release: verified draft」（`prepare-release.yml`）が下書きを作ります。2の自動の流れが呼ぶので、ふつうは手で動かしません。このワークフローは候補の出どころ、コミット、ブランチ（版の系統と一致する`release/X.Y`）、版、SHA-256、ビルドの来歴を確かめ、updaterの署名と`latest.json`を付けてから、`v<版>`の下書きを作ります。正式版（`X.Y.Z`）は`--latest`、ベータ（`X.Y.Z-beta.N`）は`--prerelease --latest=false`で作ります。

手で動かすときは、同じ`release/X.Y`ブランチの同じコミットで作った候補のrun IDを渡します。

```sh
gh workflow run prepare-release.yml --ref release/X.Y -f linux_run=<run-id> -f windows_run=<run-id>
```

下書きができたら、そのidと中身を控えます。

```sh
gh api 'repos/{owner}/{repo}/releases?per_page=10' \
  --jq '.[] | select(.draft) | {id, tag_name, target_commitish, name, assets: (.assets | length)}'
```

## 4. 公開の前

1. 本文をノートに差し替えます。正式版は`docs/release-notes/X.Y.Z.md`、ベータ版はrelease-notesスキルの手順で書いたノートです（9）。

   ```sh
   gh api -X PATCH repos/{owner}/{repo}/releases/<id> -F body=@docs/release-notes/X.Y.Z.md
   ```

2. `tag_name`と`target_commitish`を明示してPATCHし、読み直して確かめます。コマンドと確かめる値は`release-candidates.md`の「公開の直前にタグ名を書き直す」にあります。同じ名前のタグがすでにあったら止めて、保守担当者に伝えます。
3. 実機での確認を済ませます。Windowsは`release-candidates.md`の「公開前にWindowsのパッケージを起動して確かめる」、Linuxは「公開前にLinuxのデスクトップで確かめる」の手順です。確かめる範囲（WindowsのOS、Linuxの配布形式とデスクトップ、VR）もそれぞれの節にあります。確かめられなかったことは、リリースノートの`## 🐞 Known issues`に書きます。確かめたことと確かめなかったことは、版、OSとその版、配布形式と一緒に控えます（7で使います）。
4. 正式版では、自前のテレメトリ基盤（`vrct-vox-telemetry`）の`app_started`と`error`イベントで、ベータ期間（`X.Y.Z-beta.N`）のエラー発生状況を前の正式版と比べます。`app_started`に対する`error`の割合、`error_code`ごとの内訳、`os`と`os_version`ごとの偏りに目立った増加がないことを確かめます（具体的な手順は`release-candidates.md`の「公開前にベータ期間のテレメトリを確かめる」）。目立った増加や説明のつかない新しいエラーがあれば公開を止め、原因を直した次のベータ版で確かめ直します。ホットフィックスは事前のベータ期間がないため、公開したあとの推移を確かめます。
5. 公開の準備ができたことを報告し、保守担当者の確認を待ちます。

## 5. 公開

公開は保守担当者が行います。公開を任されたときは、`make_latest`を文字列で明示したPATCHで公開します（正式版は`"true"`、ベータは`"false"`）。コマンドは`release-candidates.md`の「公開の直前にタグ名を書き直す」の最後にあります。

## 6. 公開の後

`release-candidates.md`の「公開してから確かめる」の4つを確かめます。

1. タグのコミットが候補を作ったコミットと同じこと
2. `releases/latest`が、正式版なら`vX.Y.Z`、ベータなら前の正式版のままであること（`make_latest`の結果）
3. 更新確認のWorkerの`latest.json`が、正式版なら`X.Y.Z`を返すこと
4. 資産の件数と名前が候補の一覧と合うこと（期待する件数は「（2つの候補の`assets`の数の合計）+（WindowsのZIPの件数）+ 5」）

違うものがあれば、直すか保守担当者に伝えます。

## 7. 対応環境の表と検証の記録を更新する

正式版とホットフィックスの版を公開したら、利用者向けの対応環境の表（`site/ja/guide/support.md`と`site/en/guide/support.md`）と、その根拠の`docs/internals/platform-verification.md`を、公開した版に合わせて更新します（#516）。手順は`release-candidates.md`の「公開したあとに対応環境の表を更新する」にあります。

1. `main`から`docs/support-matrix-X.Y.Z`のようなブランチを切ります。
2. 4の3で控えた実機の確認の結果を根拠の一覧に足し、日英の表の冒頭の版と日付、配布形式の行、実機の欄を直します。前の版の記録しかない欄を、この版で確かめたことにしません。
3. `python tools/dev.py check --scope voice`（`tests/voice/test_support_matrix.py`）と、`site/`のビルドを流します。
4. `main`へのPRを開きます。サイトは`main`から公開されるので、版を公開したあとにマージします。

ベータ版では表を変えません。ベータ版を実機で確かめたときは、根拠の一覧の実機の記録にだけ足します。

## 8. 公開後の片付け

リリースは`release/X.Y`から出すため、`develop`への戻しPRはありません。

1. `X.Y`が最新の公開済み安定系統である間（次の系統のベータ期間を含む）は、パッチ（`X.Y.Z`）のために`release/X.Y`を保持します。
2. 次の系統の正式版を公開し、前の系統へのパッチ予定がなくなったら、前の系統の`release/X.(Y-1)`を削除します。
3. 正式版とパッチでは、`release/X.Y`で書いた`CHANGELOG.md`と`docs/release-notes/X.Y.Z.md`をPRで`main`へ取り込みます（手順7とまとめても構いません。Issue #1792の判断D4）。

## 9. リリースノート

リリースノートは、正式版もベータ版も[release-notesスキル](../release-notes/SKILL.md)の手順で書きます。範囲のPRの集め方、事実の確かめ方、ノートの組み方、推敲、検査、下書きへの反映はそこにあります。書式の正本は`docs/release-notes/README.md`です。

- 正式版は`docs/release-notes/<版>.md`をreleaseブランチで書き（1の4）、GitHubのリリースの本文にします。
- ベータ版は`docs/release-notes/`にも`CHANGELOG.md`にも書かず、プレリリースの本文だけにします。ノートは正式版もベータ版も英語だけで書きます（2026-11-29の決定。ベータ版のノートを2か国語にした2026-11-25の決定を置き換えます）。
- `CHANGELOG.md`と食い違ったら、`CHANGELOG.md`を先に直してからノートを直します。

## 10. 問題が見つかったときの配信停止

公開した版で重大な不具合が見つかったときは、公開済みのリリースとタグを消さず、未更新の利用者への配信を前版へ戻して止めます。自動ダウングレードはせず、修正版を新しいパッチ版（`X.Y.(Z+1)`）として出し直します（ロールフォワード）。コマンドと詳しい注意は`release-candidates.md`の「問題が見つかったときに配信を止める」が正本です。

1. 直前の安全な安定版（`v<前版>`）のリリースへ`make_latest=true`をPATCHし、`releases/latest`、安定版Workerの`/latest.json`、公式サイトのダウンロード先を前版へ戻します。
2. ベータチャンネルへの配信も止めるときは、`updater-channels`ブランチの`beta/latest.json`を前版の`latest.json`で置き換えてpushします（`update-channels.yml`は自動で戻しません）。
3. 問題のある版のリリースノート先頭に、問題の内容、配信停止中であること、すでに更新した利用者向けの案内を書き足します。
4. 修正を`main`へ入れたあと、より新しいマイナー系統のベータ版（`X'.Y'.0-beta.N`）が公開済みで同じ問題を含むときは、`update-channels.yml`が未修正ベータを`beta/latest.json`へ再配信しないよう先に`release/X'.Y'`へcherry-pickして修正済みベータ（`X'.Y'.0-beta.(N+1)`）を公開し、そのあとに`release/X.Y`へcherry-pickして新しいパッチ版（`X.Y.(Z+1)`）を公開します。
