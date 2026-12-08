---
name: ci-triage
description: "Steps for telling, with evidence, whether a CI check that failed or warned on a pull request or on main is a real regression, variation on the runner's side or a known flaky test. Use when investigating failed checks on a pull request, reading Bencher Report warnings and alerts, fixing an advisory that fails the known vulnerabilities check on main or in its daily run, judging known flaky tests and recording them in Issue #1073, choosing the unit for rerunning failed jobs, or telling cancelled runs and Dependabot statuses apart from results. For the whole flow from creating a pull request to merging it, use the pull-request skill. PRやmainのCIチェックが失敗・警告になったときに、本物の退行か、ランナー側のばらつきか、既知のフレーキーかを根拠付きで切り分ける手順。PRのチェック失敗の調査、Bencher Reportの警告やアラートの読み方、既知の脆弱性の検査がmainや毎日の実行で落ちたときに勧告を直すこと、既知のフレーキーテストの判定とIssue #1073への記録、失敗ジョブの再実行単位の選定、cancelledやDependabotステータスとの区別に使う。PRの作成からマージ手順全体はpull-requestスキルを使う。"
---

# Triaging CI failures

[日本語版](#ciの失敗の切り分け日本語版)

These are the steps for when a check on a pull request or on `main` turns red or shows a warning. Do not jump to "the runner acting up" or to "a real regression". Separate the cause using the scope of the change and the logs, and leave the evidence. The authoritative source for a pull request's merge conditions is [skills/pull-request/SKILL.md](../pull-request/SKILL.md).

## 1. First see how the scope of the change relates to the failed check

First, check whether the failed check is in an area related to the changes in this pull request.

1. Check the list of files the pull request changes (`gh pr view <number> --json files` or `git diff --name-only <base>...HEAD`).
2. Read the end of the failed job's log and its first error line, and find which test, tool or step it stopped at.
3. Tentatively sort how the changed files relate to the failure into one of these three.
   - **Directly related to the change**: a check of the code, settings, workflows, documents or dependencies you changed fails. Move on to reproducing it locally and fixing it, as a real regression or a configuration mistake.
   - **Looks unrelated to the change**: for example, you changed only documents or CI settings, yet an unrelated Rust or Playwright timing test or an external benchmark fails. In the following sections, confirm with evidence whether the cause is the Bencher Report, a flaky test or the runner.
   - **Cannot tell**: you cannot rule out an indirect effect (a dependency update, a change to a shared utility and so on). Do not decide that it is a regression or a flaky test. Gather the evidence and escalate to a maintainer.

When you judge a failure unrelated, do not stop at "I did not change it". Always show the list of changed files and the key points of the failure log with it.

## 2. Tell `cancelled` and Dependabot statuses apart from pass and fail

Not every red mark or status other than completed is a CI failure.

- **`cancelled` is not a failure**: it comes from the automatic cancellation by concurrency control when you push to the pull request again, or from a manual cancellation. Check the result of the run on the latest commit (HEAD).
- **Dependabot statuses are separate from whether CI passed**: do not confuse the state of Dependabot's dependency alerts or automatic update pull requests with whether the tests and builds passed. On the other hand, the `dependency-review` job is a required check on `main`. If it fails, check its log and job summary for newly introduced vulnerabilities.

## 3. What the Bencher Report is and how to read its warnings

`Bencher Report (astarot)` is an **external performance report** that [docs/internals/pipeline-latency-tracking.md](../../docs/internals/pipeline-latency-tracking.md) and `.github/workflows/pipeline-latency.yml` send, and it is **not a required check** (an alert does not fail CI itself and does not block a merge).

When the Bencher Report shows `failure` or a warning, check these three points in order.

1. **Whether the pull request touches performance code**: what is measured is the audio pipeline latency of `native/core` (`core: final to chatbox` and `core: final to audible speech`, measured on a debug build with fake servers). For a pull request that does not touch the audio pipeline or the core's processing, a change in the numbers is less likely to be a performance regression.
2. **Which testbed measured it**: GitHub-hosted runners such as `ubuntu-latest` and `windows-latest` vary a lot with the load on their virtual machines, and single spikes happen.
3. **Whether a threshold is set**: by the decision of 2026-11-21 (#738), a threshold (t-test, over the latest 64 results at most and 10 at least) is set only for `latency-p50`. `latency-p95` is only recorded and shown in graphs, with no threshold, so the Bencher Report itself prints `WARNING: No Threshold found!`. This is the designed behavior, not a fault.

### Example (pull request #1079, 2026-11-24)

Pull request #1079 changed only the README shields, a CI workflow and the test overview document, and did not touch the code in `native/core` at all. Even so, `latency-p50` of `core: final to audible speech` on the `windows-latest` testbed came to `17.30 ms` (baseline `8.16 ms`, upper limit `16.19 ms`), and an alert was raised (a warning with no threshold also appeared for `latency-p95`). After checking the three points above (no performance code touched, a hosted runner and no p95 threshold by design), it was judged to be variation on the runner's side.

Conversely, when a `latency-p50` alert recurs on a pull request that changed the audio pipeline or thread and queue control, do not blame the runner. Measure `pipeline_latency` locally and check whether there is a regression.

## 4. Known flaky tests and how to connect them to Issue #1073

There is a group of tests that fail now and then on heavily loaded runners because of fixed-time waits or timing races (the timing tests of `core-integration` on the Rust side, and `layoutStability.spec.ts`, `messagePipeline.spec.ts`, `buttonFeedback.test.ts` and others on the TS side). The weekly count of CI failures (`.github/workflows/ci-failures.yml`, `tools/ci_failures.py`) reads the logs of the failed jobs and lists each test that failed and then passed on a rerun, with an owner and a deadline ("Flaky tests" in [docs/development.md](../../docs/development.md#flaky-tests)).

- **Look at the list first**: the job summary of the latest weekly run names the known flaky tests with their owners and deadlines, and `tools/flaky_tests.toml` holds what was decided about each (fixed in which pull request, or quarantined with which issue). A test listed there as fixed that fails again is a new failure: record it as below.
- **Do not stop at whether a rerun passes**: if you let a failure go with "it passed on a rerun, so it was congestion", you miss real regressions and flaky tests left unattended.
- **Record it in Issue #1073 when it repeats**: when the same test fails now and then across several pull requests or before and after a rerun, leave the following in Issue #1073 (the flow for detecting and handling flaky tests). Then lead it to a root fix by its owner (the Rust side or the TS side), or to quarantine with the reason written down.
  - The name of the failed test and of its job
  - The job URL of the failed run, and the job URL of the rerun if it passed
  - The date and the pull request (or the `main` commit)
  - The key points of the error message (the timeout value or the difference from the expected value)
- **When the weekly run fails on a deadline**: the step "Fail while a flaky test is past its deadline" names each test that is past its deadline with no decision. Its owner fixes or quarantines it and records which in `tools/flaky_tests.toml`. If the fix needs more time, the entry `state = "open"` with a later `deadline` and the `reason` records that.

## 5. Units of rerun and when to use each

When you rerun, choose the unit to suit the situation.

| Unit | When to use it | Examples |
|---|---|---|
| Only the failed jobs (or only one job) | When an independent single job failed because of a runner problem or as a flaky candidate. You can verify without redoing the other jobs that passed | `gh run rerun <run-id> --failed`, `gh run rerun <run-id> --job <job-id>` |
| The whole workflow run | When you need to rebuild from an earlier job that hands over artifacts, or when you want the whole workflow consistent again | `gh run rerun <run-id>` |

- **A run in progress cannot be rerun**: a rerun command is not accepted for a run that is `queued` or `in_progress`. Wait for it to finish before you decide, or, if it is an old run and you have already pushed a new commit, stop it with `gh run cancel <run-id>`.
- Do not rerun again and again until it turns green. Even when it passes on one rerun, record that it failed and the name of the test.

## 6. How to leave the triage result

Do not keep the conclusion in your head or only on your local terminal. Always leave it, with its evidence, on the pull request or the related issue (Issue #1073 for a flaky test).

```markdown
### CI triage record

- Check: <workflow name / job name> (run URL)
- Conclusion: real regression / runner variation / known flaky candidate (added to #1073) / needs checking (escalated to a maintainer)
- Relation to the scope of the change: <how the changed files relate to where it failed>
- Logs checked: <key points such as the first error line, numbers and the testbed>
- Rerun result: <unit (failed jobs only / whole run), result, job URL if it passed; if not run, say so>
- Next step: <a fix commit, a record in #1073, a request to a maintainer to check and so on>
```

When you cannot decide, do not state "flaky" or "unrelated" on a guess. Gather the evidence above and escalate to a maintainer.

## 7. Known vulnerabilities (osv-scanner)

The step "Known vulnerabilities (osv-scanner)" in the `checks` job of `repo-checks.yml` checks every lock file against the advisories on osv.dev. A new advisory can turn it red without any change to the repository. Where it fails was decided on 2026-12-02 ([docs/development.md](../../docs/development.md#repository-checks)).

| Run | An advisory not listed in `osv-scanner.toml` |
|---|---|
| A pull request that changes a lock file, a dependency manifest (`Cargo.toml`, `package.json`, `pyproject.toml`) or `osv-scanner.toml` | Fails the step. Fix it in that pull request |
| Any other pull request | A warning on the run, and the step passes. Do not fix it in that pull request |
| A push to `main` (or `develop` while `repo-checks.yml` keeps dual-branch compatibility), the daily run on `main` (21:37 UTC), a run by hand | Fails the step |

**When `main` or the daily run fails on an advisory, the agent or maintainer who sees it opens a pull request that fixes it.** Pull requests that leave the dependencies alone only warn of an advisory, so `main` and the daily run are the only places where a new one fails. Do not leave it for someone else.

1. Read the table at the end of the step's log: the advisory, the package and its version, the fixed version and the lock file.
2. Check that no open pull request fixes it already (`gh pr list --search "<advisory ID>"`). If one does, follow that one instead.
3. Update the package to a fixed version in that lock file. For an indirect npm dependency, use `overrides` in its `package.json`, as #1678 and #1704 did. When no fixed version can be used yet, list the advisory in `osv-scanner.toml` with the reason and a review date (`ignoreUntil`).
4. A fixed version is often younger than the 14 days that `docs/development.md` asks of a version. An update to the version that fixes the advisory does not wait for the 14 days and needs no decision of its own (the exception in `docs/development.md`, decided on 2026-12-09). Before that decision, #960 and #1704 asked for one each time.
5. Check `NOTICE.md` and the license register, as `AGENTS.md` asks whenever the dependencies change.

The weekly summary (`tools/ci_failures.py`) does not count the daily run, so it does not find this red. Look at the runs of `main` and of the daily run themselves.

---

# CIの失敗の切り分け（日本語版）

PRや `main` のチェックが赤や警告になったとき、安易に「ランナーの気まぐれ」とも「本物の退行」とも決めつけず、変更範囲とログから原因を切り分けて根拠を残す手順です。PRのマージ条件の正本は [skills/pull-request/SKILL.md](../pull-request/SKILL.md) にあります。

## 1. まず変更範囲と失敗したチェックの関係を見る

最初に、失敗したチェックが「このPRの変更と関係ある領域か」を確かめます。

1. PRの変更ファイル一覧を確認します（`gh pr view <番号> --json files` または `git diff --name-only <base>...HEAD`）。
2. 失敗したジョブのログの末尾と最初のエラー行を読み、どのテスト・ツール・ステップで止まったかを特定します。
3. 変更ファイルと失敗箇所の対応を次の3つに仮分類します。
   - **変更と直接関係する**：修正したコード、設定、ワークフロー、文書、依存の検査が落ちている。本物の退行または設定ミスとしてローカル再現と修正へ進みます。
   - **変更と無関係に見える**：たとえば文書やCI設定しか変えていないのに、無関係なRustやPlaywrightのタイミング試験や外部ベンチマークが落ちている。次の節以降で、Bencher Report・フレーキー・ランナー起因を根拠付きで確認します。
   - **判断が付かない**：間接的な影響（依存更新、共通ユーティリティ変更など）を否定できない。退行ともフレーキーとも決めつけず、証拠をそろえて保守担当者へ上げます。

無関係と判断するときは「変更していないから」だけで済ませず、変更ファイル一覧と失敗ログの要点を必ず添えて示します。

## 2. `cancelled` と Dependabot ステータスを合否と分ける

赤い印や完了以外の表示がすべてCIの失敗とは限りません。

- **`cancelled` は失敗ではない**：PRへ続けてpushしたときのconcurrency制御による自動キャンセルや、手動キャンセルで発生します。最新コミット（HEAD）の実行結果を確認します。
- **DependabotのステータスはCIの合否とは別**：Dependabotによる依存アラートや自動更新PRの状態を、テスト・ビルドの合否と混同しません。一方、`dependency-review` ジョブは `main` の必須チェックであり、失敗した場合は新規の脆弱性が混入していないかログとジョブの要約を確認します。

## 3. Bencher Report の位置づけと警告の読み方

`Bencher Report (astarot)` は [docs/internals/pipeline-latency-tracking.md](../../docs/internals/pipeline-latency-tracking.md) と `.github/workflows/pipeline-latency.yml` が送る**外部の性能報告**であり、**必須チェックではありません**（アラートが出てもCI自体は失敗せず、マージを止めません）。

Bencher Report が `failure` や警告を表示したときは、次の3点を順に確かめます。

1. **PRが性能のコードに触れているか**：計測対象は `native/core` の音声パイプライン遅延（`core: final to chatbox` と `core: final to audible speech`、偽サーバーを使ったデバッグビルド計測）です。音声パイプラインや中核の処理に触れていないPRでの変動は、性能退行である可能性が低くなります。
2. **どの testbed の測定か**：`ubuntu-latest` や `windows-latest` のGitHubホスト型ランナーは仮想マシンの負荷変動によるばらつきが大きく、単発の上振れが起きます。
3. **しきい値が設定されているか**：2026-11-21の決定（#738）により、しきい値（t-test、直近最大64件・最小10件）は `latency-p50` にだけ設定しています。`latency-p95` は記録とグラフ表示のみでしきい値を置いていないため、Bencher Report 自身が `WARNING: No Threshold found!` を出します。これは設計どおりの挙動であり異常ではありません。

### 実例（PR #1079、2026-11-24）

PR #1079 はREADMEのシールド・CIワークフロー・テスト概要文書のみの変更で、`native/core` のコードには一切触れていませんでした。それにもかかわらず `windows-latest` testbed の `core: final to audible speech` で `latency-p50` が `17.30 ms`（基準 `8.16 ms`、上限 `16.19 ms`）となりアラートが付きました（あわせて `latency-p95` にはしきい値なしの警告が表示されました）。上の3点（性能コード無関係・ホスト型ランナー・p95しきい値なしは仕様）を確認し、ランナー側のばらつきと判断しました。

逆に、音声パイプラインやスレッド・キュー制御を変更したPRで `latency-p50` のアラートが再現する場合は、ランナーのせいにせずローカルで `pipeline_latency` を測って退行の有無を確かめます。

## 4. 既知のフレーキーなテストと Issue #1073 へのつなぎ方

負荷の高いランナーで固定時間の待機やタイミング競合により断続的に失敗するテスト群（Rust側の `core-integration` のタイミング系、TS側の `layoutStability.spec.ts`、`messagePipeline.spec.ts`、`buttonFeedback.test.ts` など）が存在します。CIの失敗の週次集計（`.github/workflows/ci-failures.yml`、`tools/ci_failures.py`）は、落ちたジョブのログを読み、落ちたあと再実行で通ったテストを、担当と期限を付けて一覧にします（[docs/development.md](../../docs/development.md#揺らぐ試験)の「揺らぐ試験」）。

- **まず一覧を見る**：最新の週次集計のジョブの要約に、既知のフレーキーなテストとその担当と期限が出ます。それぞれについて決めたこと（どのPRで直したか、どのIssueで追って隔離したか）は `tools/flaky_tests.toml` にあります。そこで直したとされたテストがまた落ちたら、新しい失敗として下のとおり記録します。
- **再実行で通るかだけで終わらせない**：「再実行したら通ったから混雑のせい」で流すと、本物の退行や放置されたフレーキーを見逃します。
- **繰り返す場合は Issue #1073 へ記録する**：同じテストが複数PRや再実行前後で断続的に落ちたときは、Issue #1073（フレーキーなテストの検出と処理の流れ）へ次の情報を残し、担当（Rust側 / TS側）による根本修正または理由明記の隔離へつなぎます。
  - 失敗したテスト名とジョブ名
  - 失敗した実行のジョブURLと、再実行で成功した場合はそのジョブURL
  - 発生日と対象PR（または `main` のコミット）
  - エラーメッセージの要点（タイムアウト値や期待値との差）
- **週次集計が期限で落ちたとき**：「Fail while a flaky test is past its deadline」の手順が、期限を過ぎて決めたことのないテストを挙げます。その担当がテストを直すか隔離し、どちらにしたかを `tools/flaky_tests.toml` に書きます。直すのにまだ時間が要るときは、`state = "open"` の項目に新しい `deadline` と `reason` を書いて記録します。

## 5. 再実行の単位と使い分け

再実行するときは、状況に応じて単位を選びます。

| 単位 | 使う場面 | 例 |
|---|---|---|
| 失敗したジョブだけ（またはジョブ1件だけ） | 独立した単発ジョブがランナー不調やフレーキー候補で落ちたとき。他の成功ジョブをやり直さず検証できる | `gh run rerun <run-id> --failed`、`gh run rerun <run-id> --job <job-id>` |
| ワークフロー実行全体 | アーティファクトを受け渡す前段ジョブから作り直す必要があるとき、またはワークフロー全体の一貫性を取り直したいとき | `gh run rerun <run-id>` |

- **実行中のものは再実行できない**：`queued` や `in_progress` の実行に対して再実行コマンドは受け付けられません。完了を待ってから判断するか、すでに新しいコミットをpushした古い実行であれば `gh run cancel <run-id>` で止めます。
- 再実行を何度も繰り返して緑になるまで粘ることはしません。1回の再実行で通った場合も、落ちた事実とテスト名を記録します。

## 6. 切り分け結果の残し方

切り分けの結論は、頭の中やローカル端末だけに留めず、必ず根拠と一緒にPRまたは関連Issue（フレーキーならIssue #1073）へ残します。

```markdown
### CI切り分けの記録

- 対象チェック：<ワークフロー名 / ジョブ名>（実行URL）
- 結論：本物の退行 / ランナーのばらつき / 既知のフレーキー候補（#1073へ追記） / 要確認（保守担当者へエスカレーション）
- 変更範囲との関係：<変更ファイル一覧と失敗箇所の関係>
- 確認したログ：<最初のエラー行・数値・testbedなどの要点>
- 再実行の結果：<単位（失敗ジョブのみ / 全体）、結果、成功時のジョブURL。未実施ならその旨>
- 次の対応：<修正コミット、#1073への記録、保守担当者への確認依頼など>
```

判断が付かない場合は、推測で「フレーキー」「無関係」と断定せず、上の根拠をそろえて保守担当者へ上げます。

## 7. 既知の脆弱性（osv-scanner）

`repo-checks.yml` の `checks` ジョブのステップ「Known vulnerabilities (osv-scanner)」は、すべてのロックファイルをosv.devの勧告と照らします。新しい勧告が出ると、リポジトリが何も変わっていなくても赤になります。どこで失敗にするかは、2026-12-02に決めました（[docs/development.md](../../docs/development.md#リポジトリの検査)）。

| 実行 | `osv-scanner.toml` に載っていない勧告 |
|---|---|
| ロックファイル、依存のマニフェスト（`Cargo.toml`、`package.json`、`pyproject.toml`）、`osv-scanner.toml` のどれかを変えるPR | ステップが失敗する。そのPRで直す |
| ほかのPR | 実行に警告が出て、ステップは通る。そのPRでは直さない |
| `main`（および `repo-checks.yml` が両ブランチ互換を保つ間の `develop`）へのpush、`main` での毎日の定期の実行（21:37 UTC）、手動の実行 | ステップが失敗する |

**`main` か定期の実行が勧告で落ちたら、それを見たエージェントか保守担当者が、勧告を直すPRを出します。** 依存に触れないPRは勧告を警告で出すだけなので、新しい勧告で失敗するのは `main` と定期の実行だけです。ほかの人に任せて待ちません。

1. ステップのログの最後の表で、勧告、パッケージとその版、直った版、ロックファイルを確かめます。
2. 直すPRがもう開いていないかを確かめます（`gh pr list --search "<勧告のID>"`）。開いていれば、そちらを進めます。
3. そのロックファイルで、パッケージを直った版に上げます。npmの間接の依存は、#1678と#1704のように、その `package.json` の `overrides` で上げます。使える直った版がまだなければ、`osv-scanner.toml` に理由と見直す日（`ignoreUntil`）を書いて例外にします。
4. 直った版は、`docs/development.md` が版に求める公開から14日に満たないことがよくあります。勧告を直す版への更新は、14日を待たず、個別の判断も要りません（`docs/development.md` の例外。2026-12-09の決定）。この決定の前は、#960と#1704のように、毎回判断を求めていました。
5. 依存を変えたら、`AGENTS.md` のとおり `NOTICE.md` とライセンス台帳を確かめます。

週次の集計（`tools/ci_failures.py`）は定期の実行を数えないので、この赤は集計では見つかりません。`main` と定期の実行の結果を、直接見ます。
