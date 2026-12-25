---
date: 2026-12-23
status: superseded
era: rust-core
validity: replaced
validity_note: Replaced by ADR-029, which renames the tool to astarot-cli, ships it with the app under a stable Schema 3 contract, and adds opt-in live control over OS-native IPC.
superseded_by:
  - ADR-029
implementation_status: implemented
implementation_checked: 2026-12-23
evidence:
  - docs/adr/adr-024-offline-graph-cli.md
  - docs/development.md
  - native/graph-cli/Cargo.toml
  - native/graph-cli/src/main.rs
  - native/core/src/controller/messages/plan/graph.rs
  - docs/adr/adr-029-live-graph-cli-and-shipping-contract.md
---
# ADR-024: Edit saved workflows from the command line with a developer tool that works on files and is not shipped

[日本語版](#adr-024-保存したワークフローを配布しない開発用の道具でファイルのままコマンドラインから編集する日本語版)

Decision owners: the repository maintainers
Related: [ADR-022](adr-022-route-graph-main-window.md) (the route graph), PR #2257 (the first version), PR #2277 (safer saves), Issue #2259 (findings left from the first review), Issue #1930 (letting agents work the app), [Editing delivery plans offline](../development.md#editing-delivery-plans-offline)
Status: Accepted. The decision entered `main` on 2026-12-15 (PR #2257). On 2026-12-23 the maintainers decided to record it as an ADR.

> **Status note** (2026-12-26): [ADR-029](adr-029-live-graph-cli-and-shipping-contract.md) replaced this ADR. For 0.11.0, the tool is renamed to `astarot-cli`, shipped with release packages under the `astarot-cli-1` Schema 3 contract, and extended with opt-in live control over OS-native IPC. The body below stays as a record of the earlier offline-only decision.

This ADR applies to `astarot-graph` (`native/graph-cli`). The code and the tool's messages also call a workflow a plan.

## 1. Context

Workflows are files that the app writes. Developers, scripts and coding agents need to inspect, check and change them without going through the screen, for example to prepare a case for a test. Editing the JSON by hand gets around the checks the core makes, and can overwrite what the app saves at the same moment.

There are two ways to reach a workflow from outside the app: talk to the running app, or work on its files. The channel between the UI and the core had no typed operations for plans when the tool was made. Talking to the running app also means that a script can stop or switch what a user is saying to other people.

## 2. Decision

1. **The tool works on the saved files only.** It does not connect to the running app. It cannot switch the workflow in use, stop a feature, start an input or change mute, and it does not handle API keys.
2. **The core owns the rules.** The operations, the checks of the graph and the locked save are in `native/core`, and the tool only calls them. A change the app would refuse is refused by the tool too.
3. **An edit does not overwrite another one.** A save names the version it started from, takes the same lock as the app, and stops when the file has changed.
4. **The tool cannot agree for the user.** An edit from the command line gives no consent for a node that needs it.
5. **The tool is for development.** The packages leave it out, and the form of its JSON may change without notice.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Connect to the running app | Edit and switch workflows live | It needs typed operations between the UI and the core first. If it comes later, switching while a feature runs is still refused, and the tool does not stop anything by itself (decided in PR #2257) |
| Ship the tool with the app | A command for every user | Its form would become a contract, and its messages and help would need both languages. No user has asked for it |

## 4. Consequences

- A script or an agent can prepare and check a workflow without a screen, and the result passes the same checks as in the app.
- To use what it saved, the workflow is opened again in the app.
- The tool has to follow every change of the file format, which the shared code in the core makes hard to miss.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Conflicts | Of two edits that start from the same version, one is saved and the other is refused | Tests of `native/graph-cli` |
| Checks | Broken input, unknown nodes and an edit of the default workflow are refused | Tests of `native/graph-cli` |
| Consent | An edit never turns on a node that needs consent | Tests of the core's plans |
| Packages | The tool is not in the packages | The file list of a candidate build |

## 6. Revisit triggers

- The core gets typed operations for workflows that a process outside the app can call safely.
- Agents are to work the running app (Issue #1930).
- Users ask to prepare workflows from the command line.

## 7. Open questions

- None at the time of writing.

---

# ADR-024: 保存したワークフローを、配布しない開発用の道具で、ファイルのままコマンドラインから編集する（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-022](adr-022-route-graph-main-window.md)（経路のグラフ）、PR #2257（最初の版）、PR #2277（保存の安全）、Issue #2259（最初のレビューで残った指摘）、Issue #1930（エージェントにアプリを操作させる案）、[アプリを起動せずに計画を編集する](../development.md#アプリを起動せずに計画を編集する)
Status: 採用。この決定は2026-12-15に`main`に入った（PR #2257）。2026-12-23に、保守担当者がADRとして記録すると決めた。

> **状態の注記**（2026-12-26）：[ADR-029](adr-029-live-graph-cli-and-shipping-contract.md)がこのADRを置き換えた。0.11.0に向けて、ツールは`astarot-cli`へ改名し、安定契約`astarot-cli-1`とSchema 3編集で配布物へ同梱し、OSネイティブIPCによるオプトインのライブ操作を加える。下の本文は、オフライン専用だった時点の記録としてそのまま残す。

このADRは`astarot-graph`（`native/graph-cli`）に当てはまる。コードとこの道具の表示では、ワークフローを計画（plan）とも呼ぶ。

## 1. Context（背景）

ワークフローは、アプリが書くファイルである。開発者、スクリプト、コードを書くエージェントは、画面を通さずに中身を見て、確かめ、変える必要がある。試験の場面を用意するときなどである。JSONを手で書き換えると、中核の検査を通らないうえ、同じときにアプリが保存したものを上書きすることがある。

アプリの外からワークフローに届く道は2つある。動いているアプリと話すか、ファイルを扱うかである。この道具を作ったとき、UIと中核の間には、計画のための型付きの操作がなかった。動いているアプリと話せるようにすると、利用者がほかの人と話している最中に、スクリプトがそれを止めたり切り替えたりできてしまう。

## 2. Decision（決定）

1. **扱うのは保存したファイルだけにする。** 動いているアプリにはつながない。使っているワークフローの切り替え、機能の停止、入力の開始、ミュートの変更はできず、APIキーも扱わない。
2. **決まりは中核が持つ。** 操作、グラフの検査、ロックを取る保存は`native/core`に置き、道具はそれを呼ぶだけにする。アプリが断る変更は、道具も断る。
3. **ほかの編集を上書きしない。** 保存では元にした版を示し、アプリと同じロックを取り、ファイルが変わっていたら止める。
4. **道具は利用者に代わって同意しない。** コマンドラインからの編集で、同意が要るノードに同意を付けない。
5. **開発のための道具とする。** 配布物に入れず、JSONの形は断りなく変えてよい。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| 動いているアプリにつなぐ | ワークフローをその場で編集し、切り替える | 先にUIと中核の間に型付きの操作が要る。あとで作る場合も、機能が動いている間の切り替えは断り、道具から自動では止めない（PR #2257の決定） |
| アプリと一緒に配る | すべての利用者がコマンドを使える | 形が契約になり、表示とヘルプに2つの言語が要る。利用者からの要望はない |

## 4. Consequences（影響）

- スクリプトやエージェントが、画面なしでワークフローを用意して確かめられる。結果はアプリと同じ検査を通る。
- 保存したものを使うには、アプリでワークフローを開き直す。
- ファイルの形式が変わるたびに、道具も追う必要がある。中核のコードを共有しているので、見落としにくい。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 競合 | 同じ版から始めた2つの編集のうち、片方だけが保存され、もう片方は断られる | `native/graph-cli`の試験 |
| 検査 | 壊れた入力、知らないノード、既定のワークフローの編集を断る | `native/graph-cli`の試験 |
| 同意 | 編集で、同意が要るノードがオンにならない | 中核の計画の試験 |
| 配布物 | 道具が配布物に入っていない | 候補のビルドのファイルの一覧 |

## 6. Revisit triggers（見直す条件）

- アプリの外のプロセスから安全に呼べる、ワークフローの型付きの操作が中核にできる。
- 動いているアプリをエージェントに操作させる（Issue #1930）。
- コマンドラインでワークフローを用意したいという要望が利用者から出る。

## 7. 未決のこと

- 書いた時点ではない。
