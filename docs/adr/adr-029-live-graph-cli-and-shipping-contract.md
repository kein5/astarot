---
date: 2026-12-26
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_checked: 2026-12-26
implementation_note: "Core service, OS-native IPC, UI/app integration, EN/JA CLI, and packaging are implemented; Windows real-PC verification of Named Pipe DACL and NSIS upgrade/uninstall locks remains pending."
evidence:
  - docs/adr/adr-029-live-graph-cli-and-shipping-contract.md
  - docs/adr/adr-024-offline-graph-cli.md
  - docs/spec/cli-protocol.md
  - native/core/src/controller/live.rs
  - native/core/src/controller/live/transport.rs
  - native/graph-cli/src/main.rs
  - native/ui/src/live_cli.rs
  - tools/appimage/AppRun
---
# ADR-029: Ship astarot-cli with a stable Schema 3 contract and opt-in live control over OS-native IPC

[日本語版](#adr-029-astarot-cliを安定したschema-3契約とオプトインのosネイティブipcライブ操作付きで同梱する日本語版)

Decision owners: the repository maintainers
Related: [ADR-024](adr-024-offline-graph-cli.md) (replaced offline developer tool), [ADR-022](adr-022-route-graph-main-window.md) (the route graph), [ADR-023](adr-023-final-text-plugins.md) (final-text plugins), [ADR-028](adr-028-node-kinds-by-runtime.md) (node kinds by runtime), [CLI protocol](../spec/cli-protocol.md), [Workflows](../spec/workflows.md), Issue #1930 (letting agents work the app), PR #2257 (first offline tool)
Status: Accepted on 2026-12-26. This ADR replaces [ADR-024](adr-024-offline-graph-cli.md). All previously open points in section 7 were finalized on 2026-12-26.

This ADR applies to the command-line tool `astarot-cli` (`native/graph-cli`) and the live control boundary in `native/core` and the CPUI desktop app. The premises are the Rust core, CPUI desktop app, and Schema 3 workflow files targeting 0.11.0.

## 1. Context

ADR-024 introduced an unshipped developer tool (`astarot-graph`) that edited saved workflow files offline through a fixed four-route projection (schema 1 and 2). Three things changed after ADR-024 was written:

1. Workflows moved to Schema 3 free graphs with multi-input ports, per-runtime node kinds, and per-node settings. The fixed four-route projection cannot represent or edit those graphs without losing wires and settings.
2. Users, scripts, and future agent adapters (Issue #1930) need a supported way to inspect running state, edit and manage saved workflows, switch an idle workflow, and trigger explicit start or output mute actions against a running ASTAROT instance without scraping files or simulating clicks.
3. Because the tool was not shipped and had an unstable JSON contract, users could not rely on it from installed packages or AppImages.

Connecting an external process to a running voice app carries safety risks: interrupting an active conversation, overwriting unsaved edits on screen, granting consent without the user, or unmuting speech unexpectedly. The design must keep the safety boundaries that PR #2257 fixed while opening controlled live operations.

## 2. Decision

1. **Rename the tool to `astarot-cli`, ship it in release packages, and stabilize its contract.** `astarot-cli` ships alongside the desktop app in Windows archives and installers, Linux tar.gz, deb, rpm, and AppImage packages. AppImage forwards a leading `--cli` flag directly to the bundled CLI without launching the GUI. Help and human-readable errors support English and Japanese, while machine-readable codes and schema identifiers stay fixed English under the `astarot-cli-1` contract. Existing update signing, ZIP hash verification, and build provenance cover the bundled binary; no standalone Authenticode signature is added for the CLI on Windows.
2. **Unify editing and output on Schema 3 free graphs and drop the legacy projection.** File mode and live mode share one Schema 3 editing engine in `native/core`. The fixed four-route projection is removed without a legacy fallback flag, and legacy projection JSON input is rejected. Existing Schema 3 workflows with older four-translation nodes remain readable and editable without automatic rewriting.
3. **Expose live control through an allowlisted typed service over OS-native IPC, disabled by default.** The running app opens no live IPC endpoint unless explicitly enabled in settings or by a per-launch startup option. Linux uses a Unix domain socket checked against the current user; Windows uses a local-only Named Pipe restricted to the current user SID. A startup option enables live acceptance for that launch only and never grants capabilities beyond what the user already allowed in settings; disabling in the UI overrides it immediately.
4. **Enforce permanent prohibitions structurally.** Regardless of capability settings, the live service provides no operation to stop running features or quit the app, switch a workflow while any feature, voice conversion, Talk AI, file saving, or recording is active, grant consent for chatbox, Talk AI, or plugins, access API keys or secrets, or read utterance or conversation text.
5. **Protect active routes, unsaved screen edits, and deletion recovery.**
   - Switching a workflow is allowed only when all features, voice conversion, Talk AI, file saving, and phrase recording are off; otherwise it fails with exit code 5 (`WorkflowBusy`) without stopping anything. Applying a workflow never starts microphone or listening inputs automatically.
   - Switching to or deleting a workflow with unsaved edits in the UI fails with exit code 4 (`EditorDirty`), except when the app is also busy, in which case `WorkflowBusy` (exit code 5) takes precedence.
   - Deleting a workflow requires exact confirmation of its ID, revision, and name. The UI undo slot and the CLI undo slot are kept separate so a CLI deletion never overwrites the user's UI undo history.
6. **Split live capabilities by risk, all off by default, including Stage 3 start and mute controls.** Stage 1 read-only inspection is available when live acceptance is enabled. Stage 2 adds two independent switches for workflow writes (edit, save, delete, undo-delete, reorder) and idle switching. Stage 3 adds five independent switches: passive feature starts (translation, listening, chat reading), microphone input start, voice output start (TTS, voice conversion), output mute, and output unmute.
   - Start operations are asymmetric: the CLI can start allowed features, while stopping stays exclusive to the user. User stops always take precedence over in-flight start requests.
   - CLI mute blocks output only and does not cancel audition, virtual microphone checks, or Talk AI replies.
   - When output unmute is explicitly allowed, the CLI may unmute output muted by either the CLI or the user, subject to fresh observation matching, respect for OSC microphone suppression, a mandatory audit record, and a mandatory UI notice with a quick re-mute action. If recording the audit entry or registering the notice fails, the output stays muted.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep `astarot-graph` offline-only and unshipped (ADR-024) | File edits only, no live IPC, developer-only | Cannot inspect running state, switch idle workflows, or serve installed users and future MCP adapters safely |
| Expose the internal UI IPC routes directly | Forward `/set/*` and `/run/*` over local IPC | Internal routes mix API keys, consent flags, and feature stops; an allowlisted typed service enforces prohibitions by construction |
| Use loopback HTTP or WebSocket for live IPC | Listen on `127.0.0.1` with a token | Local ports face browser cross-origin risks and port conflicts; OS-native IPC gives OS-enforced same-user isolation |
| Keep a legacy projection fallback flag alongside Schema 3 | Support both fixed four-route JSON and Schema 3 | Maintaining two graph representations causes silent loss of wires and node settings when round-tripping |
| Restrict CLI unmute to CLI-originated mutes only | Refuse to unmute when the user muted output | Blocks legitimate external automation when the user explicitly opts in; guarded unmute with observation checks, mandatory audit, and UI notice meets the use case safely |
| Require standalone Windows Authenticode signing for the CLI | Sign `astarot-cli.exe` separately | The Windows desktop app itself is not Authenticode-signed; existing updater signing, embedded ZIP hashes, and provenance already verify integrity |

## 4. Consequences

- Users and scripts get a shipped, versioned CLI (`astarot-cli-1`) with English and Japanese help that works both offline and against a running app.
- Future agent integrations such as MCP (Issue #1930) can layer on top of the same allowlisted live IPC boundary rather than inventing another control path.
- Shipping the binary adds packaging, license, version-sync, and release-candidate verification obligations across Windows and Linux formats.
- Separating GUI dependencies from localization crates is required so the CLI binary stays lightweight without pulling in UI crates.
- Unmuting user-applied mute is high risk; keeping the toggle off by default, warning users clearly in settings, and requiring audit logging and visible UI notices are mandatory safeguards.
- Scripts written against the unshipped experimental `astarot-graph` tool and its schema 1/2 projection must migrate to `astarot-cli` and Schema 3 commands.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Default-off live IPC | No socket, pipe, or discovery file is created when live control is off; startup flags cannot exceed pre-approved settings | Core, IPC, and app tests |
| Busy and editor conflicts | Running features reject switching with exit code 5 (`WorkflowBusy`); unsaved UI edits reject switching and deletion with exit code 4 (`EditorDirty`); when both apply, `WorkflowBusy` (exit code 5) takes precedence | Core, UI sync, and live CLI tests |
| Delete and undo isolation | Deletion requires exact ID, revision, and name; CLI deletion never overwrites the UI undo slot | Core and live CLI tests |
| Stage 3 safety | No stop or consent path exists; user stop wins races; mute avoids side-effect cancellations; unmute requires permission, fresh observation, audit log, and UI notice | Core, app, and live CLI tests |
| Schema 3 editing | Multi-input wiring, splice safety, consent stripping, legacy four-translation compatibility, and legacy projection rejection | Core and offline CLI tests |
| Contract and localization | `astarot-cli-1` JSON schema and exit codes stay identical across English and Japanese | CLI tests and `text-gates` |
| Packaging | `astarot-cli` is bundled, versioned, license-checked, and works directly and via AppImage `--cli` | Packaging and candidate verification tests |

## 6. Revisit triggers

- A breaking change to the CLI JSON envelope or exit code semantics requires `astarot-cli-2`.
- MCP or external automation asks for read-only transcript access or additional Stage 3 scopes that need new privacy boundaries.
- Windows release policy adopts Authenticode signing for shipped executables.

## 7. Open questions

None. The two points previously listed as provisional were confirmed on 2026-12-26:

- **Audit record retention period (D18)**: confirmed to align with existing diagnostic log retention, while still persisting mandatory output-unmute audit records even when normal diagnostic logging is disabled.
- **Legacy `astarot-graph` command name during transition (D19)**: confirmed to ship `astarot-cli` only without bundling an `astarot-graph` compatibility shim, because `astarot-graph` was never shipped in release packages and the old projection is removed.

---

# ADR-029: astarot-cliを安定したSchema 3契約とオプトインのOSネイティブIPCライブ操作付きで同梱する（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-024](adr-024-offline-graph-cli.md)（置き換えるオフライン開発ツール）、[ADR-022](adr-022-route-graph-main-window.md)（経路グラフ）、[ADR-023](adr-023-final-text-plugins.md)（確定文プラグイン）、[ADR-028](adr-028-node-kinds-by-runtime.md)（ランタイムごとのノード種類）、[CLIプロトコル](../spec/cli-protocol.md#cliプロトコルastarot-cli-1日本語版)、[ワークフロー](../spec/workflows.md#ワークフロー経路グラフの画面と操作日本語版)、Issue #1930（エージェントからのアプリ操作）、PR #2257（初版オフラインツール）
Status: 2026-12-26に採用。このADRは[ADR-024](adr-024-offline-graph-cli.md)を置き換える。7に挙げていた未決の点は2026-12-26にすべて確定した。

このADRはコマンドラインツール`astarot-cli`（`native/graph-cli`）と、`native/core`およびCPUIデスクトップアプリのライブ操作境界に当てはまる。前提は0.11.0を対象とするRust中核、CPUIデスクトップアプリ、Schema 3ワークフローファイルである。

## 1. Context（背景）

ADR-024では、固定4経路の射影（スキーマ1・2）を通じて保存済みワークフローファイルをオフライン編集する未同梱の開発ツール`astarot-graph`を定めた。その後、次の3点が変わった。

1. ワークフローが多入力ポート、ランタイムごとのノード種類、ノード固有設定を持つSchema 3自由グラフへ移行した。固定4経路の射影では配線や設定を失わずに表現・編集できない。
2. 利用者、スクリプト、将来のエージェントアダプター（Issue #1930）が、ファイル直接操作や画面の擬似クリックに頼らず、実行中のASTAROTに対して状態参照、保存済みワークフローの管理、待機中の切り替え、明示的な開始・ミュート操作を安全に行う手段が要る。
3. 未同梱で不安定なJSON形式のままでは、インストール済みの配布物やAppImageから継続的に利用できない。

実行中の音声アプリへ外部プロセスをつなぐことには、通話中の経路中断、画面で未保存の編集の上書き、利用者不在での同意付与、意図しないミュート解除という危険がある。PR #2257で固定した安全境界を守りながら、制御されたライブ操作を開く必要がある。

## 2. Decision（決定）

1. **ツール名を`astarot-cli`へ改名し、配布物へ同梱して契約を安定化する。** `astarot-cli`をWindowsアーカイブ・インストーラー、Linux tar.gz、deb、rpm、AppImageに同梱する。AppImageは先頭の`--cli`引数をGUI起動より前に同梱CLIへ転送する。ヘルプと人間向けのエラー文は日英対応とし、機械可読なコードとスキーマ識別子は安定契約`astarot-cli-1`の下で英語固定とする。同梱バイナリの検証には既存の更新署名、ZIPハッシュ照合、ビルド来歴を使い、WindowsでCLI単体のAuthenticode署名は追加しない。
2. **編集と出力をSchema 3自由グラフへ一本化し、旧射影を廃止する。** ファイルモードとライブモードは`native/core`の単一のSchema 3編集エンジンを共有する。固定4経路の旧射影は切り替えフラグを残さず廃止し、旧射影のJSON入力は拒否する。旧4翻訳ノードを持つ既存のSchema 3ワークフローは自動書き換えせず、そのまま読み書き・編集できる状態を保つ。
3. **ライブ操作は許可リスト制の型付きサービスとしてOSネイティブIPCで公開し、既定オフにする。** 設定または起動時の明示的なオプションで有効にしない限り、実行中のアプリはライブIPCの待ち受けを開かない。Linuxは同一ユーザーを検証するUnixドメインソケット、Windowsは現在ユーザーSIDに限定したローカル専用の名前付きパイプを使う。起動オプションはその起動限りの受け付け有効化に留め、設定で事前に許可した範囲を超える権限は与えない。画面で無効化すると即座に優先される。
4. **恒久禁止の操作を構造的に排除する。** どの権限を有効にしても、ライブサービスには稼働中機能の停止やアプリ終了、機能・声質変換・おしゃべりAI・ファイル保存・録音が動作中のワークフロー切り替え、チャットボックス・おしゃべりAI・プラグインの同意付与、APIキーや秘密情報の読み書き、発話や会話本文の取得を行える経路を持たせない。
5. **稼働中経路、画面の未保存編集、削除の復元を守る。**
   - ワークフロー切り替えは全機能・声質変換・おしゃべりAI・ファイル保存・定型文録音がすべてオフの待機状態に限って許可し、それ以外は停止処理を呼ばずに終了コード5（`WorkflowBusy`）で拒否する。適用時にマイクやリスニングは自動開始しない。
   - 画面で未保存編集中のワークフローに対する切り替えと削除は、終了コード4（`EditorDirty`）で拒否する。ただしアプリが稼働中でもある場合は、`WorkflowBusy`（終了コード5）を優先する。
   - 削除にはID・版・名前の完全一致確認を必須とする。画面側の取り消し枠とCLI側の取り消し枠を分離し、CLIからの削除で画面側の取り消し履歴を上書きしない。
6. **ライブ権限をリスク別に分割してすべて既定オフとし、Stage 3の開始とミュートを含める。** 受け付け有効時にStage 1（読み取り専用）が使える。Stage 2はワークフロー書き込み（編集・保存・削除・削除復元・並び替え）と待機切り替えの2トグルに分ける。Stage 3は受信・補助の開始（翻訳・リスニング・チャット読み取り）、マイク入力の開始、音声出力の開始（TTS・声質変換）、出力ミュート、出力ミュート解除の5トグルに分ける。
   - 開始操作は非対称とし、許可された機能の開始だけを受け付け、停止は利用者の操作に限定する。利用者の停止は進行中の開始要求より常に優先する。
   - CLIのミュートは音声送出だけを遮断し、試聴、仮想マイク確認、おしゃべりAIの返信を取り消さない。
   - 出力ミュート解除が明示許可されている場合、CLI・利用者のどちらがかけた出力ミュートも解除できる。ただし最新の状態観測との一致、OSCマイク抑制の維持、必須の監査記録、再ミュート操作付きの必須画面通知を条件とする。監査記録または通知登録に失敗した場合は無音のまま維持する。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| `astarot-graph`をオフライン専用・未同梱のままにする（ADR-024） | ファイル編集のみでライブIPCなし、開発者向け | 実行中状態の参照、待機切り替え、配布版利用者や将来のMCPアダプターへの安全な提供ができない |
| 内部UI用IPC経路をそのまま公開する | `/set/*`や`/run/*`をローカルIPCへ流す | APIキー、同意フラグ、機能停止が混在するため、許可リスト制の型付きサービスで構造的に防ぐほうが安全である |
| ライブIPCにループバックHTTPやWebSocketを使う | トークン付きで`127.0.0.1`待ち受け | ローカルポートにはブラウザー経由のリスクやポート競合がある。OSネイティブIPCのほうがOSレベルの同一ユーザー隔離を得られる |
| Schema 3と並行して旧射影の互換フラグを残す | 固定4経路JSONとSchema 3の両方を扱う | 二重表現の維持は往復変換時の配線やノード設定の欠落を招く |
| CLIのミュート解除をCLI起源のミュートだけに限定する | 利用者がかけたミュートは常に拒否する | 明示許可の上で外部自動化から解除したい用途を塞ぐ。状態観測照合、必須監査、画面通知で安全に両立できる |
| WindowsでCLI単体にAuthenticode署名を必須にする | `astarot-cli.exe`を個別署名する | Windowsのアプリ本体もAuthenticode未署名であり、既存の更新署名、埋め込みZIPハッシュ、来歴検証で整合性を担保できる |

## 4. Consequences（影響）

- 利用者とスクリプトは、オフラインとライブの両方で使える同梱・版管理済みのCLI（`astarot-cli-1`）と日英ヘルプを得られる。
- MCP（Issue #1930）などの将来のエージェント連携は、別経路を作らず同じ許可リスト制ライブIPC境界の上に載せられる。
- バイナリ同梱に伴い、WindowsとLinuxの各配布形式で梱包、ライセンス収集、版同期、候補ビルド検査の保守が必要になる。
- CLIバイナリへGUIクレートを引き込まないため、ローカライズクレートからGUI依存を分離する必要がある。
- 利用者ミュートの解除は高リスクであり、既定オフ、設定画面での明確な警告、必須の監査記録、可視の画面通知を守り続ける必要がある。
- 未同梱の実験版`astarot-graph`や旧射影に向けて書かれたスクリプトは、`astarot-cli`とSchema 3コマンドへ移行する必要がある。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 既定オフのライブIPC | 無効時にソケット・パイプ・発見ファイルを作らないこと、起動引数が事前許可を超えないこと | 中核・IPC・アプリの試験 |
| 稼働中・編集中の競合 | 稼働中の切り替えを終了コード5（`WorkflowBusy`）で拒否、画面の未保存編集中の切り替え・削除を終了コード4（`EditorDirty`）で拒否（両方が重なるときは`WorkflowBusy`を優先） | 中核・UI同期・ライブCLIの試験 |
| 削除と取り消し枠の分離 | ID・版・名前の完全一致を必須とし、CLI削除が画面の取り消し枠を上書きしないこと | 中核・ライブCLIの試験 |
| Stage 3の安全境界 | 停止や同意の経路が存在しないこと、利用者停止が競合に勝つこと、ミュートが副作用キャンセルを起こさないこと、解除に許可・観測一致・監査・通知が必須であること | 中核・アプリ・ライブCLIの試験 |
| Schema 3編集 | 多入力配線、spliceの安全性、同意剥奪、旧4翻訳ワークフロー互換、旧射影の拒否 | 中核・オフラインCLIの試験 |
| 契約と日英対応 | 言語を変えても`astarot-cli-1`のJSON識別子と終了コードが一致すること | CLIの試験と`text-gates` |
| 同梱配布 | `astarot-cli`が各形式へ同梱され、版・ライセンス検査と直接実行・AppImage `--cli`転送が通ること | 配布と候補ビルドの試験 |

## 6. Revisit triggers（見直す条件）

- CLIのJSONエンベロープや終了コードの意味に破壊的変更が必要になり、`astarot-cli-2`へ進むとき。
- MCPや外部連携で発話本文の参照や新しいStage 3範囲が求められ、プライバシー境界を定め直すとき。
- Windowsのリリース方針で実行ファイルへのAuthenticode署名を導入するとき。

## 7. 未決のこと

なし。以前暫定として挙げていた次の2点は、2026-12-26に確定した。

- **出力ミュート解除の監査記録の保存期間（D18）**: 通常の診断ログを無効にしても必須の解除監査記録を残す前提で、既存の診断ログと同じ保存期間に合わせることを確定した。
- **移行期間中の旧名`astarot-graph`の扱い（D19）**: 旧開発名`astarot-graph`は配布物に同梱しておらず旧射影も廃止するため、移行シムは同梱せず新名`astarot-cli`のみを提供することを確定した。
