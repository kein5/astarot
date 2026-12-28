---
date: 2026-12-28
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_note: "Linux local IPC receiver and end-to-end workflow tests pass. Windows named-pipe verification and interoperability with the TRIMASEL sender (TRIMASEL Issue #424) remain."
implementation_checked: 2026-12-28
evidence:
  - docs/adr/adr-044-trimasel-input.md
  - native/core/src/controller/live/trimasel.rs
  - native/core/src/controller/messages.rs
  - native/core/src/controller/messages/plan/free_graph.rs
---
# ADR-044: Receive confirmed text from TRIMASEL as a workflow input over local IPC

[日本語版](#adr-044-ローカルipcでtrimaselの確定テキストをワークフロー入力として受け取る日本語版)

Decision owners: the repository maintainers (decided 2026-12-28 in Issue #3047)
Related: supersedes [ADR-041](adr-041-trimasel.md); [Live CLI](adr-029-live-graph-cli-and-shipping-contract.md), [Chatbox](adr-025-chatbox-sending-starts-off.md), [External interfaces](../spec/external-interfaces.md)

## 1. Context

[ADR-041](adr-041-trimasel.md) defined a one-way output node (`core.trimasel`) that sent final text from ASTAROT to TRIMASEL for review. That direction did not match the intended workflow: TRIMASEL is a Japanese input support application, and users want to type and confirm Japanese text in TRIMASEL and feed that text into ASTAROT's speech synthesis, translation, captions, or other workflow nodes.

For 0.11.0 on the Rust core (`native/core`), the maintainers decided on 2026-12-28 (Issue #3047) to reverse the integration direction strictly to one-way TRIMASEL -> ASTAROT input and abolish the old output node.

## 2. Decision

Replace the old `core.trimasel` output node with a workflow input node (`core.trimasel_input`) in the **Input** category (`NodeCategory::Input`) of the Add Node palette.

- `core.trimasel_input` has no input ports and one `Text` output port (`text`). It represents the user's own confirmed text input (the same trust boundary as typed chat, while applying the configured word filter).
- Downstream routing follows the active graph strictly: text reaches speech synthesis (original or translated according to the wired path), translation, text utilities, captions, local sinks, or VRChat Chatbox only when an enabled path connects `core.trimasel_input` to that node. Public sinks such as `core.chatbox` keep their own consent and settings guards.
- Newly added and imported/shared `core.trimasel_input` nodes start disabled (`enabled: false`). ASTAROT binds the local IPC receiver only while an applied workflow has an enabled `core.trimasel_input` node, and immediately closes the listener and cleans up its endpoint on `Stop all`, workflow switch, or shutdown.
- The old ASTAROT -> TRIMASEL output node (`core.trimasel`) is removed from the node catalog, palette, runtime pipeline, and UI; saved graphs referencing `"core.trimasel"` are rejected as unknown kinds.
- Integration remains strictly one-way (no bidirectional mode) and TRIMASEL is not bundled with ASTAROT. The sender side in TRIMASEL is tracked separately (TRIMASEL Issue #424) against Protocol 2 below.

### Protocol 2 (TRIMASEL sender -> ASTAROT receiver)

Reuse ASTAROT's OS-native local IPC primitives without enabling live CLI control. Open one connection per confirmed line. Both peers run as the same OS user.

- **Linux**: Unix domain socket at `$XDG_RUNTIME_DIR/astarot/trimasel-input.sock` (parent directory mode `0700` owned by the current eUID, symlink rejected; socket mode `0600`). `$XDG_RUNTIME_DIR` must be an absolute path. Both peers verify the other's UID via `SO_PEERCRED`.
- **Windows**: Byte-mode Named Pipe `\\.\pipe\astarot-trimasel-input-<SID>` using the current user's SID, a protected user-only DACL `D:P(A;;GRGW;;;{SID})`, `FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS`, and `FILE_FLAG_OVERLAPPED`. Before accepting connections, ASTAROT atomically writes 16 cryptographically random bytes encoded as 32 lowercase ASCII hex characters (no trailing newline) to `%LOCALAPPDATA%\ASTAROT\trimasel-input.nonce` with protected user-only DACL `D:P(A;;FA;;;{SID})`, and removes the file on shutdown only if its contents still match that instance's nonce. TRIMASEL connects with `SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT`.

All frames are LF-terminated UTF-8 JSON. Byte limits exclude the trailing LF. The receiver (ASTAROT) speaks first.

1. **Ready greeting (ASTAROT -> TRIMASEL, up to 1,024 bytes)**:
   - Linux: `{"protocol":2,"ready":true}`
   - Windows: `{"protocol":2,"ready":true,"nonce":"<32 lowercase hex chars>"}`
   - Before sending text, TRIMASEL must verify `protocol == 2` and `ready == true`. On Windows, TRIMASEL must also read `%LOCALAPPDATA%\ASTAROT\trimasel-input.nonce` and verify `ready.nonce` in constant time.
2. **Input frame (TRIMASEL -> ASTAROT, up to 256 KiB including JSON escaping)**:
   - `{"kind":"input","text":"..."}`
   - One frame per connection; pipelined trailing bytes already buffered in the reader or OS stream buffer at the moment the check runs are rejected with `invalid_request` without blocking for EOF. Any bytes arriving after that check completes (whether before or after the reply is written) are never read and are discarded when the receiver closes the connection. Text is treated strictly as data (UTF-8 newlines are preserved; NUL bytes and blank/whitespace-only text are rejected).
3. **Reply (ASTAROT -> TRIMASEL, up to 1,024 bytes)**:
   - On admission into ASTAROT's bounded FIFO delivery queue (capacity 32): `{"ok":true}`.
   - On rejection: `{"ok":false,"reason":"<code?>"}`, where `reason` is one of `too_large`, `invalid_request`, `invalid_kind`, `invalid_text`, `empty_text`, `busy`, or `inactive`.
   - ASTAROT closes the connection immediately after writing the reply.
   - `{"ok":true}` confirms admission into the active workflow queue; it does not wait for or guarantee downstream translation, speech synthesis, or VRChat delivery.

Limits and failure behavior:

- Connect wait on a busy Windows pipe: up to 1 second.
- Total per-connection exchange deadline (greeting + input + reply): 1 second.
- Maximum concurrent receiver connections: 8.
- Never retry automatically, launch the peer application, or fall back to OSC or network sockets.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep bidirectional integration (both output and input) | Keep `core.trimasel` output alongside `core.trimasel_input` | Explicitly rejected in Issue #3047; doubles protocol surface and user confusion for an unused output direction |
| Reuse `core.trimasel` kind ID with flipped ports | Keep the string `"core.trimasel"` and change its ports from input to output | Ambiguous against any saved draft from the abolished output direction; removing `"core.trimasel"` makes retirement verifiable and unambiguous |
| Reuse Protocol 1 framing/path | Share `trimasel/astarot.sock` or `protocol: 1` | Reversing client/server ownership on the same endpoint and protocol number risks silent cross-version collisions; Protocol 2 with ASTAROT-owned endpoints isolates the new contract cleanly |
| Loopback HTTP/WebSocket or plugin | Receive text over localhost TCP or bundle a plugin | Network listeners widen exposure beyond same-user OS IPC; a plugin ties the two apps' lifecycles together |

## 4. Consequences

- Users can type and confirm Japanese text in TRIMASEL and route it directly to ASTAROT's speech synthesis (TTS), translation, utilities, captions, or Chatbox.
- Because the receiver binds only when an applied workflow enables `core.trimasel_input`, default installs open no extra sockets or pipes.
- A missing endpoint on the TRIMASEL sender side means ASTAROT is not installed, not running, or has no applied workflow with an enabled `core.trimasel_input` node; TRIMASEL should report delivery failure cleanly without retrying automatically or falling back to OSC.
- Workflows saved during the brief unreleased 0.11.0 window containing `core.trimasel` will load as unresolved plans with unknown kind `"core.trimasel"`.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Protocol 2 framing & limits | Greeting, exact UTF-8 multi-line text, rejection of empty/NUL/oversized/wrong-kind/pipelined frames, `0700`/`0600` permissions, socket cleanup on stop | Unit tests in `native/core/src/controller/live/trimasel.rs` |
| End-to-end workflow delivery | IPC input flows through text utilities to speech synthesis and captions, does not leak to unwired Chatbox, binds only when applied & enabled, stops on `Stop all` | Integration test in `native/core/tests/messages.rs` |
| Old output retirement | `"core.trimasel"` absent from `KNOWN_NODE_KINDS`, `ADDABLE_NODE_KINDS`, palette, and bundled workflows | Unit tests in `free_graph.rs` and `catalog.rs` |
| Cross-OS interoperability | Windows Named Pipe + nonce handshake and live exchange with TRIMASEL sender (Issue #424) | Pending manual/integration test on Windows and Linux once TRIMASEL #424 lands |

## 6. Revisit triggers

Revisit this ADR if TRIMASEL requires metadata beyond plain confirmed text (such as language tags or explicit destination hints), persistent multi-message streams, or a second direction.

## 7. Open questions

Confirm end-to-end interoperability on Windows and Linux once the TRIMASEL sender (TRIMASEL Issue #424) is implemented.

---

# ADR-044: ローカルIPCでTRIMASELの確定テキストをワークフロー入力として受け取る（日本語版）

Decision owners: リポジトリの保守担当者（2026-12-28、Issue #3047 で決定）
Related: [ADR-041](adr-041-trimasel.md) を置き換え、[ライブCLI](adr-029-live-graph-cli-and-shipping-contract.md)、[チャット欄](adr-025-chatbox-sending-starts-off.md)、[外部インターフェース](../spec/external-interfaces.md)

## 1. Context（背景）

[ADR-041](adr-041-trimasel.md) では ASTAROT から TRIMASEL へ確認用の文を送る片方向の出力ノード（`core.trimasel`）を定めていました。しかし TRIMASEL は日本語入力支援アプリであり、TRIMASEL で入力・確定したテキストを ASTAROT の読み上げや翻訳などのワークフローへ流すのが本来の想定でした。

0.11.0（Rust の中核 `native/core`）では、リポジトリの保守担当者が 2026-12-28（Issue #3047）に連携の向きを TRIMASEL → ASTAROT の片方向入力のみへ反転し、旧来の出力ノードを廃止すると決定しました。

## 2. Decision（決定）

旧来の出力ノード `core.trimasel` を廃止し、ノード追加パレットの「入力」カテゴリ（`NodeCategory::Input`）へ新しい入力ノード `core.trimasel_input` を置きます。

- `core.trimasel_input` は入力ポートを持たず、`Text` 出力ポート（`text`）を1つ持ちます。利用者が確定したテキスト入力として扱い（チャット入力と同じ信頼境界）、設定済みのワードフィルターを適用します。
- 後段への配送は適用中グラフの配線に厳密に従います。`core.trimasel_input` から有効な経路でつながっている読み上げ（直結なら原文、翻訳経由なら訳文）・翻訳・テキスト加工・字幕・ローカル出力・VRChat チャット欄にだけ流れます。`core.chatbox` など公開送信先の同意や設定ガードはそのまま維持します。
- 新規追加および共有取り込み直後の `core.trimasel_input` はオフ（`enabled: false`）で始まります。ASTAROT は有効な `core.trimasel_input` を含むワークフローが適用されている間だけローカル IPC の受け口を開き、「すべて停止」・ワークフロー切り替え・終了時に即座に待ち受けを閉じてソケットや nonce ファイルを削除します。
- 旧出力ノード `core.trimasel` はノード一覧・パレット・実行経路・UI から取り除きます。旧名称を含む保存済みグラフは未対応ノード（unknown kind）として扱います。
- 連携は片方向のみとし（双方向化しない）、TRIMASEL は同梱しません。TRIMASEL 側の送り口は別 Issue（TRIMASEL Issue #424）で下のプロトコル 2 に合わせて実装します。

### プロトコル 2（TRIMASEL 送信側 → ASTAROT 受信側）

ライブ CLI の操作機能は有効にせず、ASTAROT の OS ネイティブローカル IPC 基盤を再利用します。確定テキスト1件ごとに接続を開きます。双方とも同じ OS ユーザーで動かします。

- **Linux**：`$XDG_RUNTIME_DIR/astarot/trimasel-input.sock` の Unix ドメインソケットを使います（親ディレクトリの権限は `0700`・現ユーザーの eUID 所有・シンボリックリンク拒否、ソケットの権限は `0600`）。`$XDG_RUNTIME_DIR` は絶対パスを要求し、双方が `SO_PEERCRED` で相手の UID を照合します。
- **Windows**：現在のユーザーの SID を用いたバイト型名前付きパイプ `\\.\pipe\astarot-trimasel-input-<SID>` を使います。保護 DACL `D:P(A;;GRGW;;;{SID})`、`FILE_FLAG_FIRST_PIPE_INSTANCE`、`PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS`、`FILE_FLAG_OVERLAPPED` を設定します。接続を受け付ける前に、ASTAROT は 16 バイトの暗号論的乱数を小文字 16 進数 32 桁（末尾改行なし）で `%LOCALAPPDATA%\ASTAROT\trimasel-input.nonce` へ保護 DACL `D:P(A;;FA;;;{SID})` 付きで一括置換し、終了時に内容が一致するときだけ削除します。TRIMASEL は `SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT` を付けて接続します。

フレームはすべて LF 区切りの UTF-8 JSON で、サイズ上限に末尾の LF は含めません。受信側（ASTAROT）が先に話します。

1. **準備完了通知（ASTAROT → TRIMASEL、上限 1,024 バイト）**
   - Linux：`{"protocol":2,"ready":true}`
   - Windows：`{"protocol":2,"ready":true,"nonce":"<小文字16進数32桁>"}`
   - TRIMASEL は本文を送る前に `protocol == 2` と `ready == true` を確認します。Windows では `%LOCALAPPDATA%\ASTAROT\trimasel-input.nonce` を読み込み、`ready.nonce` と定数時間で照合します。
2. **入力フレーム（TRIMASEL → ASTAROT、JSON エスケープ込みで上限 256 KiB）**
   - `{"kind":"input","text":"..."}`
   - 1 接続につき 1 フレームとします。検査時点で受信バッファーまたは OS のストリームバッファーに既に届いている後続バイトのパイプライン送信は EOF を待たずに `invalid_request` で拒否します。検査完了後に届いたバイト（応答の前後を問わず）は読み取られず、接続切断時に破棄します。本文はデータとして扱い、UTF-8 の改行は保持し、NUL バイトや空白のみの本文は拒否します。
3. **応答（ASTAROT → TRIMASEL、上限 1,024 バイト）**
   - 有界 FIFO 配送キュー（上限 32 件）へ受理できたとき：`{"ok":true}`
   - 拒否するとき：`{"ok":false,"reason":"<コード>"}`（`too_large`・`invalid_request`・`invalid_kind`・`invalid_text`・`empty_text`・`busy`・`inactive` のいずれか）
   - ASTAROT は応答を書き出したら直ちに接続を閉じます。
   - `{"ok":true}` は適用中ワークフローのキューへ受理したことを示し、後段の翻訳・読み上げ・VRChat 送信の完了は待たず保証もしません。

制限時間と失敗時の扱いは次のとおりです。

- Windows でパイプが使用中のときの接続待ちは最大 1 秒。
- 1 接続あたりの往復全体（準備完了通知＋入力＋応答）の期限は 1 秒。
- 同時接続の上限は 8 本。
- 自動再送、相手アプリの自動起動、OSC やネットワークソケットへのフォールバックは行いません。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| 双方向連携の維持 | 旧出力ノード `core.trimasel` を残しつつ入力ノードも追加する | Issue #3047 で逆向きのみと明示決定済みであり、使わない出力を残すと仕様と画面が複雑になる |
| `core.trimasel` の識別子再利用 | 文字列 `"core.trimasel"` のままポート向きだけ反転する | 旧出力時代の保存済み下書きと意味が衝突する。旧識別子を廃止するほうが撤去の検証が明確になる |
| プロトコル 1 のパス・番号流用 | `trimasel/astarot.sock` や `protocol: 1` をそのまま使う | 接続の主従反転で旧実装と誤接続する恐れがある。ASTAROT 所有の受け口とプロトコル 2 に分けることで契約を明確化できる |
| ローカル HTTP/WebSocket やプラグイン化 | TCP 待ち受けやプラグインで連携する | ネットワーク待ち受けは同一ユーザー IPC の境界を広げ、プラグイン化は両アプリの結合を強める |

## 4. Consequences（影響）

- TRIMASEL で入力・確定した日本語テキストを ASTAROT の読み上げ・翻訳・加工・字幕・チャット欄へそのまま流せます。
- 受け口は有効な `core.trimasel_input` を含むワークフロー適用中だけ開くため、既定構成では余分なソケットやパイプを作りません。
- TRIMASEL 側から接続先が見つからないときは、ASTAROT 未導入・未起動・ノード未有効のいずれかであり、TRIMASEL 側は自動再送や OSC 代替をせず送信失敗を知らせます。
- 未公開の 0.11.0 開発中に旧 `core.trimasel` を含めて保存したワークフローは、未対応ノードとして読み込まれます。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| プロトコル 2 の形式と上限 | 準備通知、改行含む UTF-8 本文の一致、空文字・NUL・上限超過・不正種別・後続バイトの拒否、`0700`/`0600` 権限、停止時のソケット削除 | `native/core/src/controller/live/trimasel.rs` の単体テスト |
| ワークフロー通し配送 | IPC 入力が加工ノードを経て読み上げと字幕へ届き、未接続のチャット欄へ漏れず、適用・有効中のみ待ち受け「すべて停止」で閉じること | `native/core/tests/messages.rs` の結合テスト |
| 旧出力ノードの撤去 | `"core.trimasel"` が `KNOWN_NODE_KINDS`・`ADDABLE_NODE_KINDS`・パレット・同梱ワークフローに残らないこと | `free_graph.rs` と `catalog.rs` の単体テスト |
| 両 OS での相互接続 | Windows 名前付きパイプ＋nonce 照合および TRIMASEL 送信側（Issue #424）との実機往復 | TRIMASEL #424 実装後に Windows・Linux で確認 |

## 6. Revisit triggers（見直す条件）

確定テキスト以外のメタデータ（言語タグや送信先指定など）を渡す必要が出たとき、持続接続で複数件を送るとき、または双方向化を検討するときに見直します。

## 7. 未決のこと

TRIMASEL 側の送り口（TRIMASEL Issue #424）が実装された段階で、Windows と Linux の双方で相互接続を確かめます。
