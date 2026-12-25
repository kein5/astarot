---
date: 2026-12-23
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_checked: 2026-12-23
implementation_note: "経路グラフ、ワークフローの一覧、適用と「すべて停止」、編集したワークフローから離れるときに保存か破棄を選ぶ動作（2 の 6）は実装済み。Windows の実機での確認は済んでいない。"
evidence:
  - docs/adr/adr-022-route-graph-main-window.md
  - docs/adr/adr-021-native-ui-on-cpui.md
  - DESIGN.md
  - native/ui/src/node_graph.rs
  - native/ui/src/node_graph/leave.rs
  - native/core/src/controller/messages/plan/free_graph.rs
  - native/core/src/controller/messages/plan/workflow.rs
  - native/app/tests/workflow_inputs.rs
---
# ADR-022: Make a graph of the routes the main window of the desktop app

[日本語版](#adr-022-デスクトップのメインウィンドウを経路のグラフにする日本語版)

Decision owners: the repository maintainers
Related: [ADR-021](adr-021-native-ui-on-cpui.md) (the UI on CPUI), [ADR-023](adr-023-final-text-plugins.md) (plugins as nodes), [ADR-025](adr-025-chatbox-sending-starts-off.md) (sending starts off), Issue #1926 (the composition of the screens), PR #2246 (plans in the control panel), PR #2461 and PR #2465 (the graph), PR #2483 (consent in copied and imported plans), PR #2555 (saving), [DESIGN.md](../../DESIGN.md), [Data formats and storage](../spec/data-and-persistence.md), [user guide](../../site/en/features/io-flow.md)
Status: Accepted. The decision entered `main` on 2026-12-19 (PR #2461) and first shipped in 0.10.0-beta.2. On 2026-12-23 the maintainers decided to record it as an ADR.

> **Decision note** (2026-12-24): one part of decision 3 no longer holds. When the user turns a workflow on, its microphone and Listening now start as well, if a path of switched-on nodes leads from them into speech recognition. An audit of the user journeys had found that people turned a workflow on, spoke and got nothing, because the start of the microphone was on another screen. The maintainers chose this over a second button for the start. Opening or saving a workflow, and the launch, still start no input, and the other features still have switches of their own. The row "Applying" in section 5 is checked in this form by `native/app/tests/workflow_inputs.rs`. The rules are in [Workflows](../spec/workflows.md#applying-and-starting).

This ADR applies to the desktop app of this repository, ASTAROT. The premises are the CPUI app of ADR-021 after 0.9.0, with 0.10.0 in beta.

## 1. Context

ASTAROT takes four kinds of input (the microphone, typed text, the voices of others and chat reading) and sends the results to several outputs: VRChat's chatbox, captions, speech, the virtual microphone and files. Which input reaches which output is a matter of privacy as well as of convenience, because some of these outputs reach other people in VRChat.

Up to 0.9.0 the routes were set by switches on several settings pages. The 0.8.x main screen had a diagram of where input goes, which only showed the state. The main window of 0.9.0 opens on Settings and has no such diagram. In December 2026 the core began to run every route from one plan (PR #2245), and the control panel got an editor that listed the outputs of each input (PR #2246). A list of switches still did not show where a result passes through and who receives it.

Issue #1926 records a decision of 2026-12-07 that points the other way: the main window leaves the basic composition, and the tray, the control panel, the overlays and Settings remain. It was made before the routes became something a user edits.

## 2. Decision

1. **The main window opens on a graph of the routes.** Inputs, processing steps and outputs are nodes, and the wires between them are the routes. Settings and Resources open in the same window. This replaces the part of the decision in Issue #1926 that takes the main window away. The control panel and the tray stay, and each feature can still be used without editing a graph.
2. **A named graph is a workflow, and one workflow is applied at a time.** A default workflow made from the current settings is always there, cannot be edited, and is the one in use after each start.
3. **A workflow only limits where results go.** Opening, saving or applying one starts no microphone and no other input.
4. **No edit takes away a safety boundary.** Whatever the graph looks like, the core applies the confirmation before sending and the word filter, and what ASTAROT hears from others does not reach an output that others in VRChat receive. A node that sends to other people, talks to an outside service or runs a program stays off until the user agrees, and a copy or an import never carries that agreement.
5. **The files stay usable for an older version.** A workflow that this version cannot read in full opens read-only, and its file is not changed.
6. **An edited workflow is saved or discarded** (decided on 2026-12-22). There are no drafts that stay behind. Leaving an edited workflow asks which of the two the user wants.

How the graph looks and answers to the pointer and the keyboard is in `DESIGN.md`, not here. Where no decision says otherwise it follows ComfyUI (decided on 2026-12-22).

## 3. Alternatives considered

The comparison made at the time was not kept in the repository. The table lists the forms that existed or had been decided before this one.

| Option | What it is | Why it was not taken |
|---|---|---|
| No main window (Issue #1926) | The tray, the control panel, the overlays and Settings only | None of these surfaces has room to show a whole route. The control panel stays for everyday operation |
| Settings as the main window (0.9.0) | The main window opens on Settings, and routes are switches on its pages | The user has to put the route together from several pages |
| A list of outputs for each input in the control panel (PR #2246) | Pick outputs from a list, with fixed routes | It cannot hold more than one step between an input and an output, such as a plugin, and does not show what lies between them |

## 4. Consequences

- The layout itself shows which input reaches which output, and the same picture shows what runs now. This follows the first principle of `DESIGN.md`.
- A feature that processes text or audio, such as a plugin, has a place in the UI without a page of its own.
- The first start needs more explaining than a page of switches does. Templates and the default workflow carry that load.
- Everything a pointer does on the graph also has to work with a keyboard and have a name for a screen reader. In a narrow window the graph becomes one column.
- The files of workflows become user data that later versions have to keep reading.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Safety boundaries | No wiring, copy, import or edit from outside the app gets around section 2, item 4 | Tests of the core's plans (`native/core/src/controller/messages/plan/`) and the contracts in `docs/spec/contracts.md` |
| Applying | Applying a workflow starts no input | Tests of the core |
| Files | An unknown node leaves the file unchanged | Tests of the core |
| Operation | The keyboard reaches every operation, in narrow windows and at 200% too | Tests of `native/ui`, and checks by hand |
| Real PCs | Building, applying and stopping a workflow on Windows and Linux with a real microphone | Checks by hand on the betas |

## 6. Revisit triggers

- Users of the betas cannot set up a first route without help, even from a template.
- The routes become few enough again that a list of switches shows them completely.
- A second screen needs to edit workflows, for example in VR.

## 7. Open questions

- What remains of the composition in Issue #1926 now that the main window stays. Decided in Issue #1926.

---

# ADR-022: デスクトップのメインウィンドウを経路のグラフにする（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-021](adr-021-native-ui-on-cpui.md)（CPUIのUI）、[ADR-023](adr-023-final-text-plugins.md)（ノードとしてのプラグイン）、[ADR-025](adr-025-chatbox-sending-starts-off.md)（送信はオフから始める）、Issue #1926（画面の構成）、PR #2246（操作パネルの計画）、PR #2461とPR #2465（グラフ）、PR #2483（複製と取り込みの同意）、PR #2555（保存）、[DESIGN.md](../../DESIGN.md)、[データ形式と保存](../spec/data-and-persistence.md)、[マニュアル](../../site/ja/features/io-flow.md)
Status: 採用。この決定は2026-12-19に`main`に入り（PR #2461）、0.10.0-beta.2で初めて配布した。2026-12-23に、保守担当者がADRとして記録すると決めた。

> **決定の注記**（2026-12-24）：決定3の一部は、いまは当てはまらない。利用者がワークフローをオンにすると、オンのノードだけを通って音声認識までつながるマイクと聞き取りも始まる。操作の流れを監査したところ、ワークフローをオンにして話しても何も起きなかった。マイクを始める操作が別の画面にあったためである。保守担当者は、始めるためのボタンをもう1つ置く案ではなく、この形を選んだ。ワークフローを開くときと保存するとき、起動したときには、これまでどおり入力は始まらない。ほかの機能にはそれぞれのスイッチが残る。5節の表の「適用」は、この形で`native/app/tests/workflow_inputs.rs`が確かめる。決まりは[ワークフロー](../spec/workflows.md#適用と開始)にある。

このADRは、このリポジトリのデスクトップアプリASTAROTに当てはまる。前提は、0.9.0のあとのADR-021のCPUI版で、0.10.0はベータの段階である。

## 1. Context（背景）

ASTAROTは4種類の入力（マイク、手入力の文、相手の声、チャット読み取り）を受け、結果をいくつもの出力へ送る。出力はVRChatのチャットボックス、字幕、読み上げ、仮想マイク、ファイルである。どの入力がどの出力へ届くかは、使い勝手だけでなくプライバシーにも関わる。出力のいくつかはVRChatのほかの人に届くからである。

0.9.0までは、いくつもの設定のページにあるスイッチで経路を決めていた。0.8.xのメイン画面には入力の行き先を示す図があったが、状態を見せるだけだった。0.9.0のメインウィンドウは設定を開き、その図もない。2026年12月に、中核はすべての経路を1つの計画から動かすようになり（PR #2245）、操作パネルには入力ごとに出力を並べる編集画面が入った（PR #2246）。それでもスイッチの一覧では、結果が何を通り、だれに届くかが見えなかった。

Issue #1926には、これと逆の向きの決定が2026-12-07に残っている。メインウィンドウを基本の構成から外し、トレイ、操作パネル、オーバーレイ、設定だけにするというものである。経路を利用者が編集するものになる前の決定だった。

## 2. Decision（決定）

1. **メインウィンドウは経路のグラフで開く。** 入力、処理、出力をノードにし、その間の線を経路とする。設定とリソースは同じウィンドウで開く。Issue #1926の決定のうち、メインウィンドウをなくす部分をこれで置き換える。操作パネルとトレイは残し、グラフを編集しなくても各機能を使えるようにする。
2. **名前を付けたグラフをワークフローと呼び、同時に適用するのは1つにする。** 今の設定から作る既定のワークフローをいつも置く。既定のワークフローは編集できず、起動のたびにこれを使う。
3. **ワークフローが決めるのは、結果を流してよい先だけである。** 開く、保存する、適用するのどれでも、マイクやほかの入力は始まらない。
4. **どの編集でも安全の境界はなくならない。** グラフの形にかかわらず、中核は送信前の確認とワードフィルターを適用し、相手から受け取ったものをVRChatのほかの人に届く出力へ流さない。ほかの人へ送るノード、外のサービスと話すノード、プログラムを動かすノードは、利用者が同意するまでオフにする。複製と取り込みでは同意を引き継がない。
5. **ファイルは前の版でも使えるようにする。** この版が全部を読めないワークフローは読み取り専用で開き、ファイルを変えない。
6. **編集したワークフローは、保存するか破棄する**（2026-12-22の決定）。あとに残る下書きは作らない。編集したワークフローから離れるときに、どちらにするかを聞く。

グラフの見た目と、ポインターやキーボードへの反応は、このADRではなく`DESIGN.md`に書く。ほかに決定がない所はComfyUIに合わせる（2026-12-22の決定）。

## 3. Alternatives considered（検討した案）

当時の比較はリポジトリに残っていない。下の表には、この決定より前にあった形と、前に決まっていた形を挙げる。

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| メインウィンドウをなくす（Issue #1926） | トレイ、操作パネル、オーバーレイ、設定だけにする | どの画面にも、経路の全体を見せる広さがない。ふだんの操作には操作パネルを残す |
| 設定をメインウィンドウにする（0.9.0） | メインウィンドウで設定を開き、経路はページごとのスイッチで決める | 利用者がいくつものページから経路を組み立てて考えることになる |
| 操作パネルで入力ごとに出力を並べる（PR #2246） | 決まった経路の中で、一覧から出力を選ぶ | プラグインのように、入力と出力の間に段が増えると表せない。間に何があるかも見えない |

## 4. Consequences（影響）

- どの入力がどの出力へ届くかを、配置そのものが示す。いま動いているものも同じ図に出る。`DESIGN.md`の1つ目の原則に沿う。
- プラグインのように文や音声を処理する機能を、専用のページを作らずに置ける。
- 初めて使うときの説明は、スイッチのページより多く要る。それをテンプレートと既定のワークフローが受け持つ。
- グラフでポインターができることは、すべてキーボードでもでき、読み上げソフトに伝える名前も持たせる必要がある。狭いウィンドウでは縦1列にする。
- ワークフローのファイルは利用者のデータになり、後の版も読み続ける必要がある。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 安全の境界 | 配線、複製、取り込み、アプリの外からの編集のどれでも、2の4を避けられない | 中核の計画の試験（`native/core/src/controller/messages/plan/`）と`docs/spec/contracts.md`の契約 |
| 適用 | 適用しても入力が始まらない | 中核の試験 |
| ファイル | 知らないノードがあるファイルを変えない | 中核の試験 |
| 操作 | 狭いウィンドウと200%の表示でも、すべての操作にキーボードで届く | `native/ui`の試験と手での確認 |
| 実機 | WindowsとLinuxで、実際のマイクを使ってワークフローを作り、適用し、止める | ベータでの手での確認 |

## 6. Revisit triggers（見直す条件）

- ベータの利用者が、テンプレートからでも最初の経路を自分で作れない。
- 経路がまた少なくなり、スイッチの一覧で全部を見せられる。
- VRなど、別の画面でもワークフローを編集する必要が出る。

## 7. 未決のこと

- メインウィンドウを残したあと、Issue #1926の構成のうち何を続けるか。Issue #1926で決める。
