---
date: 2026-12-23
status: accepted
era: rust-core
validity: current
implementation_status: implemented
implementation_checked: 2026-12-23
evidence:
  - docs/adr/adr-023-final-text-plugins.md
  - docs/spec/external-interfaces.md
  - docs/spec/contracts.md
  - native/core/src/plugin/registry.rs
  - native/core/src/plugin/text_runner.rs
  - native/ui/src/node_graph/plugin.rs
---
# ADR-023: Run programs the user registers as plugins, and give them only final text

[日本語版](#adr-023-利用者が登録したプログラムをプラグインとして動かし確定した文だけを渡す日本語版)

Decision owners: the repository maintainers
Related: [ADR-022](adr-022-route-graph-main-window.md) (the route graph), PR #2481 (the implementation), PR #2278 (the prototype), Issue #1930 (exposing the pipelines to agents over MCP), Issue #1926 (plugins and the screens), [Final text plugins](../spec/external-interfaces.md#final-text-plugins), CT-35 in [Contracts](../spec/contracts.md)
Status: Accepted. The decision entered `main` on 2026-12-20 (PR #2481) and first shipped in 0.10.0-beta.2. On 2026-12-23 the maintainers decided to record it as an ADR.

This ADR applies to the desktop app, with the route graph of ADR-022 on Windows and Linux.

## 1. Context

Users want to change recognized text before it is saved or sent: add a prefix, replace names, reformat subtitles. Each such rule is small and personal, and building all of them into the app does not scale.

A plugin runs code that this project did not write, on a PC where a microphone is live and text goes out to other people. In December 2026 the app had no way to keep such a program from reading files or using the network. The prototype (PR #2278) registered a program for display only and ran nothing but a bundled child. It put off running other people's programs until the separation of resources and permissions had been checked on each OS.

## 2. Decision

1. **The app runs a program that the user registered from a folder on this PC.** ASTAROT bundles no plugin, offers none for download and does not look for any. Registering a program does not run it.
2. **A plugin receives only final text and returns text.** It gets no audio, no text that is still being recognized, no settings, no keys and no way to operate the app.
3. **A plugin is not sandboxed, and the app says so.** It runs as a separate process with the user's permissions, and can reach files and the network. The user is told this each time permission is asked for.
4. **The user gives permission for one program at one place.** The permission covers the program's exact contents, the workflow, the node and the destination. When any of these changes, the node stays off until the user agrees again. The permission stays on this PC, apart from the workflow file, so sharing a workflow does not share it.
5. **The app keeps its responsibilities around the plugin.** The core checks the returned text against the word filter and the confirmation before sending. A failure stops only that branch, and the original text is not sent in its place. Stop all ends the program and discards its result.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Show a registered program, but do not run it (the prototype, PR #2278) | Wait until each OS can separate a program's resources and permissions | Users get nothing until then. This decision relies on the narrow input, the permission for each place and a plain warning instead, for programs that the user chose |
| Let programs operate the app over MCP (Issue #1930) | Expose speech, recognition and translation as tools for agents | It has another purpose and a wider reach, the live microphone included. It stays a plan for later (decided on 2026-12-15) |

## 4. Consequences

- A user can adapt the text without a change to ASTAROT.
- A harmful program can do what the user can do. The app lowers the chance of running one by accident. It does not make one safe.
- A plugin adds its own time to each sentence, and a slow or stuck one stops its branch.
- The exchange with the program becomes a contract that plugin authors rely on (`docs/spec/external-interfaces.md`).

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Permission | A changed program, destination or workflow does not run without a new permission | The tests named in CT-35 |
| Input | Text that is still being recognized never reaches a plugin | Tests of the core |
| Stop | Stop all leaves no child process and sends nothing afterwards | The tests named in CT-35, on Windows and Linux |
| Output | Blank or filtered results are not sent, and the original is not sent in their place | Tests of the core |

## 6. Revisit triggers

- Both OSes offer a way to separate a child process that fits the app, so that item 3 of the decision can become stricter.
- A plugin needs audio, or has to act on the app.
- Plugins are to be handed out by the project, or found from inside the app.

## 7. Open questions

- How a plugin's expected load is shown before the user turns it on. Decided in Issue #1925.
- Whether plugins get a page of their own in Settings. Decided in Issue #1926.

---

# ADR-023: 利用者が登録したプログラムをプラグインとして動かし、確定した文だけを渡す（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-022](adr-022-route-graph-main-window.md)（経路のグラフ）、PR #2481（実装）、PR #2278（試作）、Issue #1930（MCPで処理をエージェントに公開する案）、Issue #1926（プラグインと画面）、[確定文のプラグイン](../spec/external-interfaces.md#確定文のプラグイン)、[契約](../spec/contracts.md)のCT-35
Status: 採用。この決定は2026-12-20に`main`に入り（PR #2481）、0.10.0-beta.2で初めて配布した。2026-12-23に、保守担当者がADRとして記録すると決めた。

このADRは、ADR-022の経路のグラフを持つ、WindowsとLinuxのデスクトップアプリに当てはまる。

## 1. Context（背景）

利用者は、認識した文を保存や送信の前に変えたいことがある。接頭辞を付ける、名前を置き換える、字幕の形を整えるなどである。こうした決まりは小さく、人によって違うので、すべてをアプリに作り込むことはできない。

プラグインは、このプロジェクトが書いていないコードを、マイクが動き、文がほかの人へ出ていくPCで動かす。2026年12月のアプリには、そのプログラムがファイルを読むことやネットワークを使うことを止める手段がなかった。試作（PR #2278）では、登録したプログラムは表示するだけで、動かしたのは付属の子プロセスだけだった。ほかの人のプログラムを動かすことは、資源と権限の分離をOSごとに確かめるまで先送りにしていた。

## 2. Decision（決定）

1. **利用者がこのPCのフォルダーから登録したプログラムを動かす。** ASTAROTはプラグインを同梱せず、ダウンロードも用意せず、探しもしない。登録しただけではプログラムは動かない。
2. **プラグインには確定した文だけを渡し、文を受け取る。** 音声、認識の途中の文、設定、キーは渡さない。アプリを操作する手段も渡さない。
3. **プラグインを隔離しないことを、アプリが利用者に伝える。** プラグインは利用者の権限で別のプロセスとして動き、ファイルとネットワークを使える。許可を求めるたびにこのことを示す。
4. **利用者は、1つのプログラムを1つの場所について許可する。** 許可の対象は、プログラムの中身そのもの、ワークフロー、ノード、出力先である。どれかが変わったら、もう一度同意するまでノードをオフにする。許可はワークフローのファイルとは別にこのPCに置くので、ワークフローを共有しても許可は渡らない。
5. **プラグインの前後の責任はアプリが持つ。** 返ってきた文には、中核がワードフィルターと送信前の確認を適用する。失敗したときに止めるのはその枝だけで、元の文を代わりに送ることはしない。「すべて停止」はプログラムを終わらせ、結果を捨てる。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| 登録したプログラムを表示するだけで動かさない（試作、PR #2278） | OSごとにプログラムの資源と権限を分けられるまで待つ | それまで利用者は何もできない。この決定は分離を待たず、利用者が自分で選んだプログラムについて、渡すものを絞ること、場所ごとの許可、はっきりした警告に頼る |
| MCPでプログラムにアプリを操作させる（Issue #1930） | 読み上げ、認識、翻訳をエージェントの道具として公開する | 目的が違い、動いているマイクを含めて及ぶ範囲が広い。将来の案として残す（2026-12-15の決定） |

## 4. Consequences（影響）

- 利用者は、ASTAROTを変えずに文を自分に合わせられる。
- 悪意のあるプログラムは、利用者にできることなら何でもできる。アプリが減らすのは、うっかり動かす機会である。プログラムを安全にするわけではない。
- プラグインの処理の時間は、文ごとに加わる。遅いプログラムや止まったプログラムは、その枝を止める。
- プログラムとのやり取りの形は、プラグインを作る人が頼る契約になる（`docs/spec/external-interfaces.md`）。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 許可 | プログラム、出力先、ワークフローが変わったら、新しい許可なしに動かない | CT-35に挙げた試験 |
| 入力 | 認識の途中の文がプラグインに届かない | 中核の試験 |
| 停止 | 「すべて停止」のあとに子プロセスが残らず、何も送らない | CT-35に挙げた試験をWindowsとLinuxで流す |
| 出力 | 空の結果とフィルターに当たる結果は送らず、元の文も代わりに送らない | 中核の試験 |

## 6. Revisit triggers（見直す条件）

- 両方のOSで、アプリに合う形で子プロセスを分離できるようになる。決定の3を厳しくできる。
- プラグインに音声を渡す必要や、アプリを操作させる必要が出る。
- プロジェクトがプラグインを配る、またはアプリの中から探せるようにする。

## 7. 未決のこと

- オンにする前に、プラグインの負荷の見込みをどう見せるか。Issue #1925で決める。
- 設定にプラグインの専用のページを置くか。Issue #1926で決める。
