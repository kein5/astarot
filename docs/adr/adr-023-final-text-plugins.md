---
date: 2026-12-23
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_checked: 2026-12-27
implementation_note: 設定の「プラグイン」専用ページ（PageId::Plugins）、プロトコルv2マニフェストの複数ノード宣言、登録同意画面での宣言ノード・付属ファイル一覧表示、「ノードを追加」への統合、宣言的非秘密パラメーターの自動生成UIと実行時受け渡し（秘密遮断境界つき）、ディレクトリ型パッケージおよび単一オフラインアーカイブ（.astarot-plugin）のメモリ上ハッシュ・能力検証とファイル選択・ドラッグ＆ドロップ導入、開発者向けRust SDK（native/plugin-sdk）・公式サンプル集（Rust/Go）・ローカル検証/梱包コマンド（astarot-cli plugin validate/pack）、ワークフロー共有への非秘密パラメーター持ち出し、Linux実機受け入れ試験の項目まで実装済み。Windows配布物での実機登録と停止確認は未確認。
evidence:
  - docs/adr/adr-023-final-text-plugins.md
  - docs/spec/external-interfaces.md
  - docs/spec/workflows.md
  - docs/spec/contracts.md
  - docs/internals/plugin-development.md
  - native/core/src/plugin/archive.rs
  - native/core/src/plugin/params.rs
  - native/core/src/plugin/registry.rs
  - native/core/src/plugin/route.rs
  - native/core/src/plugin/text_runner.rs
  - native/core/src/controller/messages/plan/share.rs
  - native/graph-cli/src/main.rs
  - native/plugin-sdk/src/lib.rs
  - native/plugin-sdk/tests/samples_end_to_end.rs
  - native/ui/src/plugins_page.rs
  - native/ui/src/settings_frame/pages.rs
  - native/ui/src/node_graph/catalog.rs
  - native/ui/src/node_graph/plugin.rs
  - tests/platform/test_cpui_plugins.py
---
# ADR-023: Run programs the user registers as plugins, and give them only final text

[日本語版](#adr-023-利用者が登録したプログラムをプラグインとして動かし確定した文だけを渡す日本語版)

Decision owners: the repository maintainers
Related: [ADR-022](adr-022-route-graph-main-window.md) (the route graph), [ADR-032](adr-032-graph-text-execution-and-plugin-placement.md) (graph text execution and plugin placement), [ADR-035](adr-035-plugin-external-catalogs-and-official-registry.md) (external plugin catalogs and signed official registry), PR #2481 (the implementation), PR #2278 (the prototype), Issue #1930 (exposing the pipelines to agents over MCP), Issue #1926 (plugins and the screens), [Final text plugins](../spec/external-interfaces.md#final-text-plugins), CT-35 in [Contracts](../spec/contracts.md)
Status: Accepted. The decision entered `main` on 2026-12-20 (PR #2481) and first shipped in 0.10.0-beta.2. On 2026-12-23 the maintainers decided to record it as an ADR.

> Final-text plugins keep this contract. The five media uses planned for 0.11.0 are pending.
>
> - Speech synthesis [ADR-036](adr-036-plugin-tts.md)
> - Post-TTS effects [ADR-037](adr-037-plugin-tts-dsp.md)
> - Live microphone effects [ADR-038](adr-038-plugin-mic-dsp.md)
> - Window region [ADR-039](adr-039-plugin-screen-region.md)
> - Audio AI [ADR-040](adr-040-plugin-audio-ai.md)

> **Current decision** (as of 2026-12-27): The decision notes below changed these parts of the body.
>
> - Decision 1: ASTAROT bundles one example, supports directory-type and `.astarot-plugin` archive packages with SHA-256 pinned for every file, allows user-added external static catalogs (stage 6b), and offers an official signed static plugin registry with opt-in update notifications and a signed revocation list (stage 6c; full specification in [ADR-035](adr-035-plugin-external-catalogs-and-official-registry.md)). No plugin package is ever downloaded without explicit user consent after showing its origin, license, size, SHA-256 and declared capabilities.
> - Decision 3 and Decision 4: plugins remain unsandboxed unless an OS-isolation ADR supersedes decision 3; official listing is not a safety guarantee. The user gives permission once when registering a program, covering that copy at every node, workflow and destination; a changed program or bundled file asks again. When the signed revocation list marks an installed copy as `revoked`, ASTAROT invalidates its local permission, stops its processes and turns off its workflow nodes automatically without deleting files silently.
> - Decision 2: besides final text, a plugin receives only the non-secret parameters that it declared for that node. App common settings, API keys and other secrets are never passed. Changing parameter values does not ask for permission again. Workflow sharing includes only non-secret parameters, and secret parameter types are forbidden in the schema.
> - The second question in section 7 is settled: plugins are managed on a page of their own in Settings.

> **Decision note** (2026-12-27): The maintainers revised decision 1 (and related boundaries in decisions 3 and 4) to introduce user-added external catalogs (stage 6b) and a signed official plugin registry with update notifications and revocation handling (stage 6c; full specification in [ADR-035](adr-035-plugin-external-catalogs-and-official-registry.md)).
>
> - **External catalogs and the official signed registry are permitted sources, strictly gated by consent.** Decision 1 stated that ASTAROT offers no plugin for download and does not look for any. ASTAROT may now browse and download plugins from HTTPS external catalogs explicitly added by the user (with SSRF blocking and dual-host disclosure when the package URL uses a different host), and from the project's official signed static registry. Reading catalog metadata or checking for updates never downloads a plugin package. Every package download and update requires explicit consent in the desktop UI after displaying origin, license, restrictions, exact size, SHA-256 digests and declared nodes and capabilities, enforced in the core.
> - **Update notifications and the revocation list are signed metadata checks only.** Automatic startup checks follow the app's opt-in update-check setting and fetch only signed metadata (`index.json` and `revocations.json`) verified against the dedicated registry minisign public key with monotonic sequence numbers and expiry checks. They never fetch plugin binaries or modify installed copies automatically.
> - **Official listing is not a safety guarantee, and `revoked` entries disable local permission.** Published versions are immutable by SHA-256 pinning and append-only registry rules. Because plugins are still not sandboxed (decision 3), the UI distinguishes the official registry from unreviewed external catalogs while stating that official review cannot guarantee safety. If the signed revocation list marks an installed copy's SHA-256 as `revoked`, ASTAROT invalidates its local permission, terminates running processes, turns off its workflow nodes and alerts the user without deleting files silently.

> **Decision note** (2026-12-26): The maintainers revised decision 2 and clarified package and sharing boundaries for declarative plugin configuration.
>
> - **A plugin receives only final text and the non-secret parameters it declared.** Decision 2 stated that a plugin receives no settings and no keys. A plugin may now declare non-secret parameter schemas (string, integer, float, boolean and select) on its nodes and receive those values for each node alongside final text. App common settings, API keys and other secrets are still never passed, and secret parameter types are forbidden in the schema. Changing parameter values in a workflow does not ask for permission again.
> - **Directory-type packages may bundle explicitly declared data files with SHA-256 pinned and a total size limit.** Alongside the executable, a manifest may list bundled data files (such as dictionaries) with each file's SHA-256 hash. Registration refuses undeclared files in the package folder, hash mismatches and packages exceeding the total size limit. Every bundled file is bound to the local permission, so modifying or adding files invalidates permission until re-registered.
> - **Shared workflow files carry only non-secret plugin parameters.** With secret parameter types forbidden in the schema, exported workflow files may carry a plugin node's non-secret parameter values. Plugin identifiers, executables, `requires.plugins` entries and local permissions still never leave the PC, and imported plugin nodes start off.

> **Decision note** (2026-12-24): The maintainers decided these points.
>
> - **Permission is given once, when a program is registered.** Decision 4 asked again for each workflow, node and destination, and 0.10.0-beta.2 shipped in that form. The app now asks before it copies the program, and the permission belongs to that copy. Moving the plugin, changing its wires or its destination, and using it in another workflow ask nothing more. An update of the program asks again, because its contents are new. The permission still stays on this PC, apart from the workflow file. A plugin node in a copied or imported workflow is off, and a program that is not registered and allowed on the PC does not run.
> - **One program may stand on both sides, and the app keeps text from mixing by accident.** One program can receive speech from others or text from the screen at one node, and send to VRChat at another. It could then carry that text to VRChat, which decision 4 of [ADR-022](adr-022-route-graph-main-window.md) rules out for the routes of the graph. The decision asked for a warning, one more confirmation, and a working folder for each node. With a permission that is given once, there is no question at the second node to add the confirmation to, so it takes this form. The user confirms the risk when they register a program. A warning appears when an edit puts one program on both sides of a workflow, can undo that edit, and stays on the nodes. It does not stop the edit. Each node has a working folder of its own, and text from others or the screen is kept apart there from what the user says or types, even when a node gets the ID of a deleted one. None of this stops a malicious plugin, and the app says so.
> - **ASTAROT bundles one example**, to show how a plugin works. It is copied only when the user registers and allows it. ASTAROT still offers no plugin for download and does not look for any.
> - **Plugins are managed on a page of their own in Settings**, as Issue #1926 decided on 2026-12-07. Adding a plugin to a workflow and using it stay in the graph. At the time of this note the page is not built yet. Until it is, the plugin node's panel does this.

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
Related: [ADR-022](adr-022-route-graph-main-window.md)（経路のグラフ）、[ADR-032](adr-032-graph-text-execution-and-plugin-placement.md)（テキストのグラフ実行とプラグイン配置）、[ADR-035](adr-035-plugin-external-catalogs-and-official-registry.md)（外部プラグインカタログと署名付き公式レジストリ）、PR #2481（実装）、PR #2278（試作）、Issue #1930（MCPで処理をエージェントに公開する案）、Issue #1926（プラグインと画面）、[確定文のプラグイン](../spec/external-interfaces.md#確定文のプラグイン)、[契約](../spec/contracts.md)のCT-35
Status: 採用。この決定は2026-12-20に`main`に入り（PR #2481）、0.10.0-beta.2で初めて配布した。2026-12-23に、保守担当者がADRとして記録すると決めた。

> 確定文の契約は維持する。0.11.0で予定する次の5用途は未実装。
>
> - 読み上げ [ADR-036](adr-036-plugin-tts.md)
> - 読み上げ後の加工 [ADR-037](adr-037-plugin-tts-dsp.md)
> - 生マイクの加工 [ADR-038](adr-038-plugin-mic-dsp.md)
> - 画面の指定領域 [ADR-039](adr-039-plugin-screen-region.md)
> - 音声AI [ADR-040](adr-040-plugin-audio-ai.md)

> **いまの決定**（2026-12-27の時点）：下の決定の注記が、本文の次の部分を変えた。
>
> - 2章の1。ASTAROTは見本を1つだけ同梱し、全ファイルのSHA-256を固定したディレクトリ型・`.astarot-plugin`アーカイブ型パッケージ、利用者が追加する外部の静的カタログ（段階6b）、および署名付きの公式プラグインレジストリ・オプトインの更新通知・署名付き失効リスト（段階6c、詳細は[ADR-035](adr-035-plugin-external-catalogs-and-official-registry.md)）に対応する。配信元・ライセンス・サイズ・SHA-256・宣言された能力を示して明示の同意を得る前に、プラグイン本体をダウンロードすることはない。
> - 2章の3と4、および5章の「許可」の行。OS隔離のADRで決定3を置き換えない限り、プラグインは引き続き隔離しない。公式レジストリへの掲載は安全の保証ではない。利用者は登録時に1回だけ許可し、許可はそのコピーに対してどのノード・ワークフロー・出力先でも使える（中身が変われば再確認する）。署名付き失効リストで既導入コピーが`revoked`とマークされた場合は、ファイルを黙って消さずにローカルの許可を自動で無効化し、実行中プロセスを止めて関連ノードをオフにする。
> - 2章の2。確定した文に加えて、プラグイン自身がそのノードに宣言した非秘密パラメーターだけを渡す。アプリの共通設定やAPIキーなどの秘密情報は渡さない。パラメーターの値を変えても、もう一度は許可を求めない。ワークフローの共有ファイルに含めるのは非秘密パラメーターだけであり、秘密型のパラメーターはスキーマ上で禁じる。
> - 7章の2つ目の問いは決まった。プラグインの管理は、設定の専用のページで行う。

> **決定の注記**（2026-12-27）：保守担当者が、外部カタログ（段階6b）および署名付きの公式レジストリ・更新通知・失効リスト（段階6c、詳細仕様は[ADR-035](adr-035-plugin-external-catalogs-and-official-registry.md)）の導入に合わせて2章の1と関連する3・4の境界を改訂した。
>
> - **外部カタログと署名付き公式レジストリを取得元として認め、本体取得はすべて同意で閉じる。** 2章の1ではダウンロードを用意せず探しもしないとしていた。今後は利用者が明示的に追加したHTTPS外部カタログ（SSRF遮断およびパッケージが別ホストのときの両ホスト明示つき）と、プロジェクトが署名・配信する静的公式レジストリから一覧の閲覧と取得ができる。一覧の読み込みや更新確認ではプラグイン本体を1バイトも取得しない。初回取得と更新のいずれも、配信元・ライセンスと制限事項・正確なサイズ・SHA-256・宣言ノードと能力一覧を示し、デスクトップ画面で明示同意を得た要求だけを中核が許可する。
> - **更新通知と失効リストは署名付きメタデータの確認に限る。** 起動時の自動確認はアプリの更新確認と同じオプトイン設定に従い、レジストリ専用公開鍵・単調増加連番・有効期限で検証した署名付きメタデータ（`index.json`と`revocations.json`）だけを読む。プラグイン本体の自動ダウンロードや自動置き換えは一切行わない。
> - **公式掲載は安全保証ではなく、`revoked`通知時はローカル許可を無効化する。** 公開済みの版はSHA-256固定と追記専用ルールで改変を禁じる。プラグインは引き続き未隔離（2章の3）のため、画面では公式レジストリと未審査の外部カタログを明確に区別しつつ、公式審査でも安全を保証できない旨を表示する。署名付き失効リストで既導入コピーのSHA-256が`revoked`となった場合は、ファイルを黙って消さずにローカル許可を無効化し、実行中プロセスを止めて関連ノードをオフにして利用者へ警告する。

> **決定の注記**（2026-12-26）：保守担当者が、宣言的なノード設定とパッケージ拡張に合わせて2章の2を一部改訂し、付属ファイルとワークフロー共有の境界を決めた。
>
> - **プラグインへ渡すのは、確定した文とプラグイン自身が宣言した非秘密パラメーターだけにする。** 2章の2では設定もキーも渡さないとしていた。これを一部改訂し、プラグインがノード定義に宣言した非秘密のパラメーター（文字列、整数、小数、真偽値、選択肢）に限り、ノードごとの値を確定した文と一緒に渡す。アプリの共通設定やAPIキーなどの秘密情報は引き続き一切渡さず、秘密型のパラメーターはスキーマ上で禁じる。ワークフロー上でパラメーターの値を変えても、再許可は求めない。
> - **ディレクトリ型のパッケージで、宣言に列挙された付属データファイルを認める。** 実行ファイルに加えて、`plugin.json`に付属データファイル（辞書など）と各ファイルのSHA-256を明示列挙できる。宣言にないファイルがパッケージのフォルダーにある場合、ハッシュが一致しない場合、合計サイズの上限を超える場合は登録を拒否する。すべての付属ファイルはコピーしてローカルの許可と結び付けるため、中身が変われば許可は無効になり、再登録で改めて許可を求める。
> - **ワークフローの共有ファイルへ含めるのは、非秘密パラメーターだけにする。** 秘密型のパラメーターをスキーマ上で禁じたうえで、プラグインノードの非秘密パラメーターの値を書き出しの対象に含める。プラグインの識別子、実行ファイル名、`requires.plugins`、ローカルの許可は引き続きこのPCの外へ出さず、取り込んだワークフローのプラグインノードはオフで始める。

> **決定の注記**（2026-12-24）：保守担当者が次のことを決めた。
>
> - **許可は、プログラムを登録するときに1回だけ求める。** 2章の4では、ワークフロー、ノード、出力先ごとに聞いていて、0.10.0-beta.2はその形で配布した。これからは、プログラムをコピーする前に聞き、許可はそのコピーに対するものとする。置く場所、つなぎ方、出力先を変えても、別のワークフローで使っても、もう一度は聞かない。プログラムを更新するときは、中身が変わるので、もう一度聞く。許可をワークフローのファイルとは別にこのPCに置くことは変わらない。複製や取り込みでできたワークフローのプラグインのノードはオフで、そのPCで登録して許可していないプログラムは動かない。
> - **1つのプログラムを両側に置くことは認め、うっかり混ざることを防ぐ。** 1つのプログラムが、あるノードで聞き取った声や画面の文を受け取り、別のノードからVRChatへ送ることができる。そのプログラムが受け取った文をVRChatへ運ぶと、[ADR-022](adr-022-route-graph-main-window.md) の決定4がグラフの経路について禁じたことが起きる。決めたのは、警告すること、確認を1つ増やすこと、作業フォルダーをノードごとに分けることである。許可が1回だけになり、2つ目のノードをオンにするときには聞かなくなったので、次の形にする。利用者は、プログラムを登録するときに、このおそれを確認する。編集で1つのプログラムがワークフローの両側に置かれると警告を出し、その編集を元に戻せるようにして、ノードにも警告を出し続ける。編集は止めない。作業フォルダーはノードごとに分ける。ほかの人の声や画面の文を受け取るときのフォルダーは、自分の声や入力した文のときと分ける。削除したノードと同じIDのノードが自分の文を受け取っても、このフォルダーは引き継がない。どれも悪意のあるプラグインは防げず、アプリはそのことを利用者に伝える。
> - **ASTAROTは、使い方を示す見本を1つだけ同梱する。** 見本も、利用者が登録して許可するまでコピーしない。プラグインの配布や検索をしないことは変わらない。
> - **プラグインの管理は、設定の専用のページで行う。** 2026-12-07のIssue #1926の決定のとおりである。ワークフローへの追加と使用は、これまでどおりグラフで行う。この注記の時点で、このページはまだない。できるまでは、プラグインのノードのパネルで管理する。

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
