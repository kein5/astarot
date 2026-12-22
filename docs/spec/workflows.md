# Workflows: the route graph and its operations

[日本語版](#ワークフロー経路グラフの画面と操作日本語版)

This page is the reference for the main window from 0.10.0: the route graph, the list of workflows and what each operation does. Other pages link here instead of describing the screen again. The look is in `DESIGN.md`, the files and the settings keys in [Data formats and storage](data-and-persistence.md#workflow-preferences-and-consent), how a message is accepted and delivered in [Cross-cutting behavior](cross-cutting.md#accepting-and-outputting-messages), and the steps for users in the [user guide](../../site/en/features/io-flow.md).

The screen is `NodeGraphView` in `native/ui/src/node_graph.rs` and the files in `native/ui/src/node_graph/`. The rules for nodes and wires are in `native/core/src/controller/messages/plan/free_graph.rs`, and starting, stopping, ordering and deleting are in `plan/workflow.rs` in the same folder. The UI calls these functions of the core directly, so most operations on this page have no entry in the [IPC endpoint list](reference/ipc-endpoints.md).

## Terms

| Term | Meaning |
|---|---|
| Workflow | A named set of nodes and wires that decides where each input goes. It is saved as `<id>.astarot-graph.json` |
| Default workflow | The built-in workflow at the top of the list. It is made from the current settings, cannot be edited or deleted, and is the one in use after each launch |
| Node | One input, one processing step or one output on the canvas |
| Wire | A connection from an output port to an input port of the same type |
| Open | The workflow is on the canvas. Opening one changes nothing that runs |
| Applied | The workflow decides the routes. One workflow is applied at a time |
| Running | The workflow was applied and has not been stopped since, or one of its inputs or outputs is working. The row's switch is on |
| Unsaved | The open workflow has edits that its file does not have, or was never saved. Only the open workflow can be unsaved |

The code also calls a workflow a "plan" or a "project".

## The main window

The main window opens on the graph. A sidebar stands at its left and a bottom bar at its bottom.

| Place | What it does |
|---|---|
| Sidebar, list | Chooses, starts and arranges workflows ([The list of workflows](#the-list-of-workflows)) |
| Sidebar, buttons | Open the log (UC-27 in [Use cases](use-cases.md)), Resources and the settings. While the sidebar is a narrow strip, a list button opens the list as a page |
| Commands above the canvas | Add a node, search, wire with the keyboard, center the selected node, undo and redo, duplicate the workflow. The [language preset of the workflow](#language-preset-of-the-workflow) is at the right end |
| Commands over the canvas, lower right | Zoom in and out, return to 100%, fit all nodes, the wheel's behavior, the flow animation |
| Row under the canvas | The state of the open workflow, with "Save workflow" and "Discard changes" while it is unsaved, or "Apply this route" for a saved workflow that is not applied. It is shown only when there is something to say, and moves above the canvas in a very low window |
| Bottom bar | What others can hear, with a button that opens "Who can hear you now?" while something is live, the notifications, ASTAROT's output mute, and "Stop all" at the right end |

The settings open in the same window, on Appearance. The button "Route graph" goes back to the graph. On the log, Resources, "Who can hear you now?" and the list page, Escape does the same; on the log it first closes an open entry.

Resources shows how much GPU memory is in use, how much the choices in the settings are expected to need, and links to the resource settings, the model catalog and the nodes of the open workflow. Measuring and the memory budget are in [Cross-cutting behavior](cross-cutting.md#initialization-offline-use-and-missing-capabilities).

In a window narrower than 680 px, or lower than 404 px without its title bar, the sidebar becomes a narrow strip by itself. This does not change the saved choice of the "Collapse workflows" button.

## The list of workflows

The default workflow is always first. The saved workflows follow in the order the user gave them. The open workflow comes last while it has no saved file.

- **Row.** Pressing the name opens the workflow. The switch starts or stops it. The second line gives the number of nodes, how many of them run, and the state of the microphone.
- **Commands of a row.** A right click or Shift+F10 opens Duplicate, Rename and Delete. The default workflow offers only Duplicate. A workflow that was never saved has no Delete. It goes away when the user leaves it without saving.
- **Order.** The user drags a row, or chooses the move command and uses the arrow keys, Enter and Escape. Only saved workflows move.
- **Delete.** The workflow that is open or applied, one with unsaved edits, one that cannot be read and one with a node this version does not know are not deleted. "Undo last deletion" brings the last one back until another is deleted or the app quits. The ID of a deleted workflow is never given to another one.
- **Unreadable file.** A workflow whose file cannot be read has no row. A warning under the list gives its number, and ASTAROT does not write over the file.
- **Unsupported nodes.** A workflow with a node this version does not know opens read-only, and its file stays as it is.

While a dialog is open, the switches of the rows are disabled.

## Creating a workflow

"+" in the sidebar opens the templates (`WorkflowTemplate` in `free_graph.rs`), including an empty one. The user gives a name of up to 64 characters without control characters and presses "Create (starts off)".

- Every node of the new workflow is off.
- No device is chosen for the user, and no consent is filled in.
- The new workflow opens unsaved.

Duplicating a workflow also opens an unsaved one. The copy keeps the nodes, wires and widths, and drops every consent. The default workflow cannot be edited, so its first edit opens a copy and goes into that. When the open workflow has unsaved edits, creating or duplicating a workflow [asks about them](#editing-and-saving) first.

## Editing on the canvas

### With the pointer

| Operation | Result |
|---|---|
| Press a card | Selects the node and opens its [details](#node-details) |
| Press the name on a card | Renames the node in place |
| Press the switch on a card | Turns the node on or off in the open workflow |
| Drag a card | Moves it |
| Drag the right edge of a card | Changes its width |
| Drag from a port to another port | Connects them. The wire snaps to a port that can take it |
| Drag from a port and release over empty space | Opens "Add a node" with the kinds that fit the port |
| Double-click empty space | Opens "Add a node" at that point |
| "Add node" and a kind | Waits for a click on the place for the node. Escape cancels |
| Shift and drag over empty space | Selects several nodes, which can be aligned, duplicated or deleted together |
| Press a wire, then its × or Delete | Removes the wire |
| Drag empty space, or drag with the middle button | Moves the view |
| Wheel | Zooms, or moves the view when the user has switched the wheel to that. Ctrl and the wheel, and a pinch, always zoom |

Zoom goes from 22% to 180% (`ZOOM_MIN` and `ZOOM_MAX`).

In a window 620 px wide or narrower, the nodes stand in one column in three groups: outgoing, incoming and file outputs. In each group, the built-in nodes of the default workflow and its copies follow the flow, and nodes from a template and added nodes come after them in the order of their IDs (`FreeGraph::logical_order`). The view commands are not shown.

### With the keyboard

| Key | Result |
|---|---|
| Arrow keys | Move the focus between nodes, in the order of `FreeGraph::logical_order` |
| Enter, Space | Open the details of the node |
| Shift+Left, Shift+Right | Change the width of the card. Shift+Down returns it to the default |
| C | Starts wiring from the node. The arrow keys or Tab choose the port, Enter or Space connects, and Escape cancels |
| Delete, Backspace | Remove the node that has the focus, the selected wire, or the nodes selected together |
| / | Opens the search |
| +, -, 0, . | Zoom in, zoom out, fit all nodes, center the selected node |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |

In the one-column view, the width keys, C and the zoom keys do nothing. Escape closes one thing at a time: the dialog, then placing, renaming or wiring, then the details. The selection stays.

### Node details

The details stand at the right of the graph, or at the bottom in a window narrower than 960 px. They hold the node's switch, the reason when it cannot run, and these sections:

- "Overview": the destination of the output.
- "Main settings": the node's own settings, the same as on its opened card. A translation node has its language preset (1 to 3) here.
- "Route & behavior": whether the route is on. A translation node also has whether it translates.
- "File outputs": which files the input is saved to.
- "Layout & settings": the position, and links to the model catalog and to the settings page of the feature.

"Route & behavior" and "File outputs" appear only for the built-in input, recognition and translation nodes of the default workflow and its copies, not for nodes from a template or added nodes.

Engines and models are set on the settings pages, and the card shows the choice in use. A device, a language preset, a voice, the pitch and the retrieval blend belong to the node. The card and the details change the same value ([Data formats and storage](data-and-persistence.md#workflow-preferences-and-consent)).

### Language preset of the workflow

"Workflow language preset", at the right end of the bar above the canvas, sets the preset of the whole workflow (`Project::tab`). It is the value for every translation node without a preset of its own, and for speech recognition whose text goes through no translation node.

- Pressing it opens a menu with the three presets, their languages and their translators. The languages of a preset are those the workflow was made with.
- A choice is an edit of the workflow like any other: it can be undone, and it takes effect once the workflow is saved and applied. Choosing the preset in use changes nothing. On the default workflow, a choice makes a copy and changes the copy, and the menu says so.
- Nodes with their own preset keep it. The menu says so when the workflow has one. "Use workflow's preset" in the details of such a node returns it to this value.
- The field is off while the workflow cannot be edited.
- In a narrow window the field drops its name first, then shows the number alone. Its tooltip and accessible name keep both. When even the number has no room beside the commands, the field moves to a line of its own.

### Editing and saving

Edits stay in memory until the user saves, with up to 64 steps of undo (`MAX_UNDO`). "Save workflow" writes the file, and needs a name. "Discard changes" returns to the saved version after a question. Only the graph edits and saves a workflow. The control panel opens the one it shows in the graph.

There are no drafts. When the user leaves a workflow with unsaved edits, the graph asks whether to save, discard or go back (`leave.rs`). A name or a setting still being typed counts as an edit. These steps leave a workflow:

- Opening, creating or duplicating a workflow, and renaming one that is not open.
- Opening the settings.
- Quitting or restarting the app.

"Keep editing" and Escape change nothing. The edits and the undo steps end when the user leaves. Closing the window with the app in the tray asks nothing and keeps the workflow open.

Saving does not apply a workflow. When the file of the open workflow has changed in the meantime, the graph loads the new version only if no edit would be lost, undone edits included. Otherwise the edits stay, and saving is refused until the user duplicates the workflow or discards the edits. No copy is made on its own.

## Nodes and wires

`KNOWN_NODE_KINDS` lists the kinds this version reads, and `ADDABLE_NODE_KINDS` the ones in "Add a node". They come in five groups: Input, Recognition & Transform, Speech, Output and Extension. Each kind has ports for audio or text (`ports_for_kind`).

`FreeGraph::connect_ports` refuses a wire that breaks one of these rules, and the screen gives the reason:

- Both ends have the same type.
- A node is not connected to itself, and wires make no loop.
- An input port takes one wire. A second one replaces the first.
- What ASTAROT hears from others (listening and chat reading) does not reach an output that others in VRChat receive (the chatbox and the virtual microphone).
- No wire goes around the confirmation before sending and the word filter. The core applies both whatever the graph looks like.
- A file output of the default workflow, or of a copy of it, receives only from its own source. A file node from a template or added by the user takes any source.

Removing a node also removes its wires and does not join the nodes on its two sides.

### Consent

Talk AI, the chatbox and plugins (`requires_consent_kind`) are off when they are added. The first time the user turns one on, "Confirm before enabling" lists what happens and has a check for each point. "Keep off" leaves the node off. For a plugin it asks every time, because turning the node off drops its permission.

The consent for Talk AI and the chatbox is saved in the workflow. A copy, an import or a version of the text the user has not seen asks again. The permission for a plugin is saved on the PC, apart from the workflow. Turning on a Talk AI node does not start a conversation, which has [its own consent](cross-cutting.md#consent-and-sending-data-out).

## Applying and starting

The row's switch and "Apply this route" do the same (`Core::start_workflow`):

1. With unsaved edits, "Apply this route" is not shown, and the row's switch asks for "Save and start", "Start saved version" (only when there is one) or "Cancel". When another workflow runs, the question names both. While something is live, the button reads "Stop and switch".
2. The core stops what runs and waits until the stop is confirmed.
3. The core checks that the workflow, its version and the translation engine are still the ones the user confirmed, and then applies the workflow. If anything changed, it applies nothing and says so.

**Applying starts no input.** The microphone starts from "Start" on the speech recognition page, which "Speech recognition → Start" above the canvas opens, and each feature starts from its own switch in the control panel. The workflow only limits where the results may go.

Turning the row's switch off is [Stop all](#stop-all).

The applied workflow is not remembered. After a launch, the default workflow is applied, and the window opens the workflow that was open last.

## What the graph shows while it runs

- A node that runs is marked, and the microphone and listening nodes show the level.
- Recording that this workflow did not start is shown as "Recording outside this node".
- A feature that safe mode holds back says so on its node.
- The bottom bar shows where the output goes: the chatbox, captions, the virtual microphone, your speakers. "Who can hear you now?" lists them.
- When the state is unknown, the screen says that others may hear the user. It never shows an unknown state as stopped.

## Stop all

"Stop all" is in the bottom bar and in the control panel, and can have a hotkey (`stop_all`, unassigned at first). In the main window it also works while a dialog is open.

It stops the routes, the translation, the downloads of models and runtimes, and the speech servers ASTAROT started. It disconnects from external servers and leaves them running. The settings of the nodes do not change.

The result has one line for each of the five parts: routes, downloads, speech servers, translation and connections (`StopReport`). Each is stopped, still running or unconfirmed. ASTAROT reports the stop as done only when all five are stopped (CT-26 in [Contracts](contracts.md)).

After a confirmed stop, "Restore before stop" turns the features that were on back on:

- It does nothing if the routes or the settings have changed since.
- Talk AI stays off, and so does every feature whose output reaches a node that needs consent. The microphone stays off when it sends to the chatbox.
- Typed messages are not sent again.
- To record to files again, the user confirms the folder again.
- The whole restore has 10 seconds. Features that have not started by then are reported as failed.

"Stop speech" and "Mute ASTAROT's audio output" are narrower. They are in [Stop and mute](cross-cutting.md#stop-and-mute).

## Plugins

A plugin node runs a program that the user registered on this PC. The protocol, the limits and how the program is kept are in [Final text plugins](external-interfaces.md#final-text-plugins). On the screen:

- "Choose folder" and "Register" copy the program. Registering does not run it. "Update" replaces the copy, "Remove" deletes it, and "Use" chooses a registered program for the node.
- A plugin node takes one input and one output: SRT, TXT, translated SRT or a confirmed chatbox. The workflow has to be saved.
- Turning the node on asks for permission for that program, node and destination. It tells the user that the plugin receives only final text, and that it runs with the user's permissions and can reach files and the network.
- After an update of the program or a change of the destination, the node stays off until the user gives permission again.

## What is remembered

| What | Where | Shared by export |
|---|---|---|
| Nodes, wires, names, positions, widths, consent for Talk AI and the chatbox | `<id>.astarot-graph.json` | Only the routes, the chosen language preset, the languages and engines of all three presets, and the file outputs |
| Order of the list | `workflow-order.json`, and `workflow-reserved.json` for deleted IDs | No |
| Workflow opened last, zoom and position of each workflow, wheel behavior, flow animation | `graph-view-state.json` in the state folder | No |
| Whether the sidebar is collapsed and the setup card closed | `config.json` | No |
| Registered plugins and permissions | `plugins/registry.json`, `plugins/consent.json` | No |

When `graph-view-state.json` cannot be read, the view starts from the defaults. Nothing that runs depends on it.

## Editing without the app

The developer tool `astarot-graph` edits saved workflows while ASTAROT is not running. The packages do not contain it. Its commands are in [Editing delivery plans offline](../development.md#editing-delivery-plans-offline).

---

# ワークフロー：経路グラフの画面と操作（日本語版）

0.10.0からのメインウィンドウの参照先。経路グラフ、ワークフローの一覧、それぞれの操作で何が起きるかを書く。ほかのページは画面を説明し直さず、ここへリンクする。見た目は`DESIGN.md`、ファイルと設定キーは[データ形式と保存](data-and-persistence.md#ワークフローの設定と同意)、メッセージの受け付けと配信は[横断的な振る舞い](cross-cutting.md#メッセージの受付と出力)、利用者向けの手順は[マニュアル](../../site/ja/features/io-flow.md)にある。

画面は`native/ui/src/node_graph.rs`の`NodeGraphView`と`native/ui/src/node_graph/`のファイルにある。ノードと線の決まりは`native/core/src/controller/messages/plan/free_graph.rs`、開始、停止、並び順、削除は同じフォルダーの`plan/workflow.rs`にある。UIは中核のこれらの関数を直接呼ぶ。そのため、このページの操作の多くは[IPCエンドポイント一覧](reference/ipc-endpoints.md)にない。

## 用語

| 用語 | 意味 |
|---|---|
| ワークフロー | 入力ごとの行き先を決めるノードと線の組。名前を付けて`<id>.astarot-graph.json`に保存する |
| 既定のワークフロー | 一覧の先頭にある組み込みのワークフロー。今の設定から作る。編集も削除もできない。起動のたびにこれを適用する |
| ノード | キャンバスの上の1つの入力、処理、出力 |
| 線 | 出力ポートから同じ型の入力ポートへの接続 |
| 開いている | キャンバスに表示している。開いても、動いているものは変わらない |
| 適用中 | 経路を決めているワークフロー。同時に1つだけである |
| 動作中 | 適用したあと、まだ停止していない。または入力か出力が1つ以上動いている。行のスイッチはオンになる |
| 未保存 | 開いているワークフローに、ファイルへ書いていない編集がある。一度も保存していないワークフローも含む。未保存になるのは開いているものだけである |

コードでは、ワークフローを`plan`や`project`とも呼ぶ。

## メインウィンドウ

メインウィンドウは経路グラフで開く。左にサイドバー、下にボトムバーがある。

| 場所 | すること |
|---|---|
| サイドバーの一覧 | ワークフローを選ぶ、始める、並べ替える（[ワークフローの一覧](#ワークフローの一覧)） |
| サイドバーのボタン | 「ログ」（[ユースケース](use-cases.md)のUC-27）、「リソース」、設定を開く。サイドバーが細いときは、一覧のボタンで一覧をページとして開く |
| キャンバスの上のコマンド | ノードの追加、検索、キーボードでの接続、選んだノードを中央に表示、元に戻すとやり直す、ワークフローの複製。右端に[ワークフローの言語プリセット](#ワークフローの言語プリセット)がある |
| キャンバスの右下のコマンド | 拡大、縮小、100%に戻す、すべてのノードを表示、ホイールの働き、流れの表示 |
| キャンバスの下の行 | 開いているワークフローの状態。未保存なら「ワークフローを保存」と「変更を破棄」、保存済みで適用していないものなら「この経路を適用」も出す。伝えることがあるときだけ出し、高さのないウィンドウではキャンバスの上に出す |
| ボトムバー | 相手に聞こえるもの（何かが動いている間は「今、誰に聞こえるか」を開くボタンも出す）、通知、ASTAROTの音声出力のミュート、右端に「すべて停止」 |

設定は同じウィンドウで開き、最初に「デザイン」を表示する。「経路グラフ」のボタンでグラフへ戻る。「ログ」、「リソース」、「今、誰に聞こえるか」、一覧のページでは、Escでも戻る。「ログ」で行を開いているときは、先にその行を閉じる。

「リソース」は、使用中のGPUメモリ、設定で選んだものが使う見込みの量、リソース設定、モデルカタログ、開いているワークフローのノードへのリンクを表示する。測定とメモリの上限は[横断的な振る舞い](cross-cutting.md#初期化中オフライン能力の不足)にある。

ウィンドウの幅が680px未満か、タイトルバーを除いた高さが404px未満のとき、サイドバーは自動で細くなる。このとき「一覧を畳む」で保存した選択は変わらない。

## ワークフローの一覧

先頭は必ず既定のワークフローである。その下に、保存したワークフローを利用者が決めた順で並べる。開いているワークフローに保存先のファイルがない間は、それを最後に出す。

- **行。** 名前を押すと開く。スイッチは開始と停止である。2行目にノードの数、動作中の数、マイクの状態を出す。
- **行の操作。** 右クリックかShift+F10で「複製」「名前を変更」「ワークフローを削除」を開く。既定のワークフローで選べるのは複製だけである。一度も保存していないワークフローに削除はない。保存せずに離れると消える。
- **並べ替え。** 行をドラッグするか、「並べ替え」を選んで矢印キー、Enter、Escで動かす。動かせるのは保存したワークフローだけである。
- **削除。** 開いているもの、適用中のもの、未保存の変更があるもの、読めないもの、この版が知らないノードを含むものは削除しない。「直前の削除を取り消す」は、次に削除するかアプリを終了するまで使える。削除したワークフローの番号は、ほかのワークフローに使わない。
- **読めないファイル。** ファイルを読めないワークフローの行は出ない。一覧の下の警告に番号を出し、ファイルは上書きしない。
- **未対応のノード。** この版が知らないノードを含むワークフローは読み取り専用で開き、ファイルを変えない。

ダイアログを開いている間、行のスイッチは押せない。

## ワークフローの作成

サイドバーの「+」でテンプレート（`free_graph.rs`の`WorkflowTemplate`）を選ぶ。空のワークフローも選べる。64文字以内で制御文字のない名前を入力し、「オフで作成」を押す。

- 新しいワークフローのノードはすべてオフである。
- 機器は代わりに選ばず、同意も済ませない。
- 新しいワークフローは未保存の状態で開く。

複製も未保存の状態で開く。ノード、線、幅は引き継ぎ、同意はすべて外す。既定のワークフローは編集できないので、最初の編集でコピーを開き、編集はそのコピーに入れる。開いているワークフローに未保存の編集があるときは、作成や複製の前に[確認する](#編集と保存)。

## キャンバスでの編集

### ポインターでの操作

| 操作 | 結果 |
|---|---|
| カードを押す | ノードを選び、[詳細](#ノードの詳細)を開く |
| カードの名前を押す | その場で名前を変える |
| カードのスイッチを押す | 開いているワークフローのノードをオンかオフにする |
| カードをドラッグする | 動かす |
| カードの右端をドラッグする | 幅を変える |
| ポートから別のポートへドラッグする | つなぐ。線は、つなげるポートに吸い付く |
| ポートからドラッグして何もない所で離す | そのポートに合う種類だけを並べた「ノードを追加」を開く |
| 何もない所を続けて2回押す | その位置で「ノードを追加」を開く |
| 「ノードを追加」で種類を選ぶ | 続けて、置く位置を押す。Escでやめる |
| Shiftを押しながら何もない所をドラッグする | 複数のノードを選ぶ。まとめて揃えたり、複製したり、削除したりできる |
| 線を押し、×かDeleteを押す | 線を外す |
| 何もない所をドラッグする、中ボタンでドラッグする | 表示する位置を動かす |
| ホイール | 拡大と縮小。利用者が切り替えていれば表示する位置を動かす。Ctrlを押しながらのホイールとピンチは、いつも拡大と縮小である |

倍率は22%から180%まで（`ZOOM_MIN`と`ZOOM_MAX`）。

ウィンドウの幅が620px以下のとき、ノードは送信、受信、ファイル出力の3つに分かれて縦1列に並ぶ。それぞれの中では、既定のワークフローとその複製にある組み込みのノードが流れの順に並び、テンプレートのノードと追加したノードがそのあとにIDの順で並ぶ（`FreeGraph::logical_order`）。右下のコマンドは出ない。

### キーボードでの操作

| キー | 結果 |
|---|---|
| 矢印キー | `FreeGraph::logical_order`の順にノードのフォーカスを移す |
| Enter、Space | ノードの詳細を開く |
| Shift+左、Shift+右 | カードの幅を変える。Shift+下で既定の幅に戻す |
| C | そのノードから線をつなぎ始める。矢印キーかTabでポートを選び、EnterかSpaceでつなぎ、Escでやめる |
| Delete、Backspace | フォーカスのあるノード、選んだ線、まとめて選んだノードを消す |
| / | 検索を開く |
| +、-、0、. | 拡大、縮小、すべてのノードを表示、選んだノードを中央に表示 |
| Ctrl+Z、Ctrl+Shift+Z | 元に戻す、やり直す |

縦1列の表示では、幅を変えるキー、C、表示を変えるキーは働かない。Escは1つずつ閉じる。ダイアログ、次に配置・改名・接続の途中の操作、最後に詳細の順である。選択は残る。

### ノードの詳細

詳細はグラフの右に出る。ウィンドウの幅が960px未満のときは下に出る。ノードのスイッチ、動かせない理由と、次の項目がある。

- 「概要」：出力先。
- 「主な設定」：そのノードだけの設定。開いたカードにも同じ項目がある。翻訳のノードの言語プリセット（1〜3）はここで選ぶ。
- 「経路と動作」：経路を使うか。翻訳のノードでは翻訳するかも選ぶ。
- 「ファイル出力」：その入力をどのファイルに保存するか。
- 「配置と共通設定」：位置と、モデルカタログ、その機能の設定ページへのリンク。

「経路と動作」と「ファイル出力」が出るのは、既定のワークフローとその複製にある組み込みの入力、認識、翻訳のノードだけである。テンプレートのノードと追加したノードには出ない。

エンジンとモデルは設定のページで決め、カードには今の選択を表示する。機器、言語プリセット、声、ピッチ、検索結果の混合率はノードごとの設定である。カードと詳細のどちらで変えても同じ値になる（[データ形式と保存](data-and-persistence.md#ワークフローの設定と同意)）。

### ワークフローの言語プリセット

キャンバスの上の右端にある「ワークフローの言語プリセット」は、ワークフロー全体のプリセット（`Project::tab`）を決める。自分のプリセットを持たない翻訳のノードと、翻訳のノードを通らない入力の音声認識が、この値を使う。

- 押すとメニューが開き、3つのプリセットの言語と翻訳エンジンが並ぶ。各プリセットの言語は、ワークフローを作ったときのものである。
- 選ぶとワークフローの編集になる。ほかの編集と同じく元に戻せて、保存して適用すると使われる。今のプリセットを選んでも何も変わらない。既定のワークフローで選ぶとコピーができ、コピーのほうが変わる。メニューにもそのことを書く。
- 自分のプリセットを持つノードは変わらない。そういうノードがあるときは、メニューにもそのことを書く。ノードの詳細の「ワークフローに合わせる」を押すと、この値に戻る。
- ワークフローを編集できない間は押せない。
- ウィンドウが狭いときは、まず名前を省き、次に番号だけにする。ツールチップと読み上げの名前には両方を残す。コマンドの横に番号も入らないときは、次の行に置く。

### 編集と保存

編集した内容は、保存するまでメモリにだけある。64回まで元に戻せる（`MAX_UNDO`）。「ワークフローを保存」はファイルに書く。名前が要る。「変更を破棄」は、確かめたあと保存済みの版に戻す。ワークフローを編集して保存できるのはグラフだけである。操作パネルからは、表示中のワークフローをグラフで開ける。

下書きはない。未保存の編集があるワークフローから離れるとき、保存するか、破棄するか、編集に戻るかを聞く（`leave.rs`）。入力途中の名前や設定も編集として数える。離れる操作は次のとおり。

- ワークフローを開く、作成する、複製する。開いていないワークフローの名前を変える。
- 設定を開く。
- アプリを終了する、再起動する。

「編集に戻る」とEscでは何も変わらない。編集と元に戻す履歴は、離れたときに終わる。アプリをトレイに残してウィンドウを閉じるときは聞かず、ワークフローも開いたままである。

保存しても適用はしない。開いているワークフローのファイルが先に変わっていた場合、取り消した編集も含めて失う編集がないときだけ、新しい版を読み込む。それ以外は編集を残し、複製するか編集を破棄するまで保存を断る。自動でコピーを作ることはない。

## ノードと線

この版が読む種類は`KNOWN_NODE_KINDS`、「ノードを追加」に出す種類は`ADDABLE_NODE_KINDS`にある。入力、認識と変換、読み上げ、出力、拡張の5つに分かれる。種類ごとに、音声か文章のポートを持つ（`ports_for_kind`）。

次の決まりに合わない線は`FreeGraph::connect_ports`が断り、画面に理由を出す。

- 両端の型が同じである。
- 同じノードにはつながず、循環も作らない。
- 1つの入力ポートに入る線は1本である。2本目をつなぐと、前の線と入れ替わる。
- 相手から受け取ったもの（聞き取りとチャット読み取り）は、VRChatのほかの人に届く出力（チャットボックスと仮想マイク）へ流れない。
- 送信前の確認とワードフィルターを避ける線はつなげない。グラフの形にかかわらず、中核が両方を適用する。
- 既定のワークフローとその複製にあるファイル出力は、決まった入力からだけ受け取る。テンプレートのファイルのノードと利用者が追加したものは、どの入力からも受け取る。

ノードを消すと、その線も消える。前後のノードを自動でつなぐことはない。

### 同意

おしゃべりAI、チャットボックス、プラグイン（`requires_consent_kind`）は、追加したときはオフである。初めてオンにするときに「オンにする前の確認」を開く。起きることを並べ、項目ごとにチェックを付けてもらう。「やめておく」を選ぶとオフのままである。プラグインは、オフにすると許可が消えるので、オンにするたびに聞く。

おしゃべりAIとチャットボックスの同意はワークフローに保存する。複製したとき、取り込んだとき、同意の文が利用者の見ていない版に変わったときは、もう一度聞く。プラグインの許可はワークフローとは別にそのPCに保存する。おしゃべりAIのノードをオンにしても会話は始まらない。会話の開始には[別の同意](cross-cutting.md#同意と外部への送信)が要る。

## 適用と開始

行のスイッチと「この経路を適用」の動作は同じである（`Core::start_workflow`）。

1. 未保存の変更があるとき「この経路を適用」は出ず、行のスイッチが「保存して開始する」「保存済みの版で開始する」（保存済みの版があるときだけ）「やめる」から選んでもらう。別のワークフローが動作中なら、両方の名前を挙げて確かめる。何かが動いている間、ボタンの名前は「停止して切り替える」になる。
2. 中核が、動いているものを止め、停止を確認できるまで待つ。
3. ワークフローとその版、翻訳エンジンが、利用者が確かめたときと同じかを中核が調べてから適用する。どれかが変わっていれば適用せず、そのことを知らせる。

**適用しても入力は始まらない。** マイクは音声認識のページの「開始」で始める。このページはキャンバスの上の「音声認識 → 開始」から開ける。ほかの機能は操作パネルのそれぞれのスイッチで始める。ワークフローが決めるのは、結果を流してよい先だけである。

行のスイッチをオフにすると、[すべて停止](#すべて停止)と同じ動作になる。

適用中のワークフローは記録しない。次に起動すると既定のワークフローを適用し、画面には最後に開いていたワークフローを出す。

## 動作中の表示

- 動いているノードに印を付ける。マイクと聞き取りのノードには音量を出す。
- このワークフローが始めたのではない収音は「ノード外で収音中」と表示する。
- 安全モードが止めている機能は、そのノードに表示する。
- ボトムバーに、チャットボックス、字幕、仮想マイク、自分のスピーカーのうち、出力が流れる先を出す。「今、誰に聞こえるか」で一覧を見られる。
- 状態が分からないときは、相手に聞こえているかもしれないと表示する。分からない状態を停止とは表示しない。

## すべて停止

「すべて停止」はボトムバーと操作パネルにある。ホットキーも割り当てられる（`stop_all`。初めは未割り当て）。メインウィンドウでは、ダイアログを開いている間も使える。

経路、翻訳、モデルと実行環境のダウンロード、ASTAROTが起動した音声サーバーを止める。外部サーバーとは接続だけを切り、サーバーは止めない。ノードの設定は変えない。

結果は、経路、ダウンロード、音声サーバー、翻訳、外部への接続の5つに分けて出す（`StopReport`）。それぞれ、停止済み、動作中、未確認のどれかである。5つとも停止済みになったときだけ、停止が終わったと知らせる（[契約](contracts.md)のCT-26）。

停止を確認したあとの「止める前に戻す」は、使っていた機能をオンに戻す。

- そのあと経路か設定が変わっていれば、何もしない。
- おしゃべりAIと、同意が要るノードへ出力が流れる機能はオフのままにする。チャットボックスへ送るマイクもオフのままになる。
- 手入力のメッセージは再送しない。
- ファイルへの記録を再開するには、保存先をもう一度確かめてもらう。
- 戻す動作は全体で10秒までである。それまでに始まらない機能があれば、失敗と知らせる。

「読み上げを停止」と「ASTAROTの音声出力をミュート」は、止める範囲がもっと狭い。[停止とミュート](cross-cutting.md#停止とミュート)に書いてある。

## プラグイン

プラグインのノードは、利用者がそのPCに登録したプログラムを動かす。やり取りの形、制限、プログラムの保管は[確定文のプラグイン](external-interfaces.md#確定文のプラグイン)にある。画面での操作は次のとおり。

- 「フォルダーを選ぶ」と「登録」でプログラムをコピーする。登録しただけでは動かない。「更新」でコピーを入れ替え、「削除」で消し、「選択」で登録済みのプログラムをノードに割り当てる。
- プラグインのノードには入力と出力を1つずつつなぐ。出力はSRT、TXT、訳文のSRT、同意済みのチャットボックスのどれかである。ワークフローは保存してある必要がある。
- ノードをオンにするときに、そのプログラム、ノード、出力先への許可を求める。確定した文だけをプラグインに渡すことと、プラグインが利用者の権限で動き、ファイルとネットワークを使えることを伝える。
- プログラムを更新したときと出力先を変えたときは、もう一度許可するまでノードをオフにする。

## 記録するもの

| 内容 | 場所 | 書き出しに含めるか |
|---|---|---|
| ノード、線、名前、位置、幅、おしゃべりAIとチャットボックスの同意 | `<id>.astarot-graph.json` | 経路、選んだ言語プリセット、3つのプリセットの言語とエンジン、ファイル出力だけ |
| 一覧の並び順 | `workflow-order.json`。削除した番号は`workflow-reserved.json` | 含めない |
| 最後に開いたワークフロー、ワークフローごとの倍率と表示位置、ホイールの働き、流れの表示 | 状態のフォルダーの`graph-view-state.json` | 含めない |
| サイドバーを畳んだか、初回設定のカードを閉じたか | `config.json` | 含めない |
| 登録したプラグインと許可 | `plugins/registry.json`、`plugins/consent.json` | 含めない |

`graph-view-state.json`を読めないとき、表示は既定から始まる。動作しているものは、このファイルに左右されない。

## アプリを使わない編集

開発用の道具`astarot-graph`は、ASTAROTを起動せずに保存済みのワークフローを編集する。配布物には入っていない。コマンドは[アプリを起動せずに計画を編集する](../development.md#アプリを起動せずに計画を編集する)にある。
