---
date: 2026-12-29
status: proposed
era: rust-core
validity: current
implementation_status: partial
implementation_note: "All in-process UI and desktop app callers dispatch typed Rust commands and the UI link's string-endpoint request API is removed. The core's internal JSON-plus-Base64 line parser, string route table, and notification name table remain for core integration tests, the specification catalog generator, and full settings snapshots pending maintainer sign-off on test-harness migration and contract retirement."
implementation_checked: 2026-12-29
evidence:
  - docs/adr/adr-045-typed-internal-ipc.md
  - native/core/src/dispatch/command.rs
  - native/core/src/controller/routes.rs
  - native/core/src/backend.rs
  - native/ui/src/core_link.rs
  - docs/spec/ipc-protocol.md
---
# ADR-045: Unify internal UI-to-core IPC on typed Rust commands while keeping typed external boundaries independent

[日本語版](#adr-045-内部のui中核間ipcを型付きrustコマンドへ一本化し外部境界は独立した型定義で保つ日本語版)

Decision owners: the repository maintainers
Related: Issue #3001 (unify internal IPC on typed Rust method calls), [ADR-021](adr-021-native-ui-on-cpui.md), [ADR-029](adr-029-live-graph-cli-and-shipping-contract.md), [ADR-034](adr-034-resident-plugins-inputs-events-and-actions.md), [ADR-044](adr-044-trimasel-input.md), [IPC protocol](../spec/ipc-protocol.md), [Contracts](../spec/contracts.md)

## 1. Context

Up through 0.4.x, ASTAROT ran a separate Python sidecar process behind a WebView UI and communicated across process boundaries with newline-delimited JSON messages whose request payload was Base64-encoded JSON (`endpoint` strings and untyped JSON values). After the backend moved in-process to the Rust core in 0.5.0 and the desktop UI moved from React/WebView to native Rust CPUI (ADR-021, Decision), both caller and callee live in the same Rust binary.

Continuing to route in-process UI calls through string endpoint names and untyped JSON values carried several ongoing problems observed in the codebase as of 2026-12-29:

- Typos in endpoint strings, missing fields, or mismatched payload shapes only failed at runtime with 400 or 404 responses instead of at compile time.
- The UI link and setting rows maintained parallel string-building helpers, string-keyed queues, and ad hoc JSON payload construction for every settings page and feature control.
- Concurrency serialization (per-toggle locks, credential locks, and server lifecycle locks) and immediate-stop priority (CT-20) had to be inferred from string endpoint prefixes rather than guaranteed by exhaustive compiler checks.
- External interfaces (the shipped CLI contract, resident and single-shot plugins, OS-native local input protocols, OSC, WebSocket, and OBS) already define their own explicit wire contracts and do not depend on the internal Python-era UI wire format.

With the React/Tauri frontend retired and all desktop and VR screens built in Rust (`native/ui` and `native/app`), deciding the permanent boundary for internal IPC versus external contracts removes the remaining sidecar-era indirection without disturbing any external interface.

## 2. Decision

Unify internal in-process communication between the Rust UI/app layer and the Rust core on typed Rust commands and typed state/event channels, while keeping every external boundary on its own independent, typed contract as its single source of truth.

- **Typed in-process commands**: All requests from the UI and desktop application to the core pass through a single typed command enum dispatched through the core's concurrency queue. Request validation types, per-feature lock classification, startup-wait gating, immediate-stop priority (CT-20), and secret-safe diagnostic logging are defined exhaustively on the command type rather than parsed from string paths.
- **Typed UI state and unsolicited channels**: The UI observes numbered typed state slices from the core and subscribes to unsolicited state and meter updates through typed channel identifiers rather than raw endpoint strings.
- **No string-endpoint request API on the UI boundary**: The UI link exposes only typed command dispatch and typed state/event observation. Untyped string-endpoint request helpers are retired from the UI boundary so new screen code cannot reintroduce stringly-typed requests.
- **Preserved runtime guarantees**: Moving from string endpoints to typed commands preserves all existing concurrency, ordering, startup-wait, immediate-stop, mute, consent, and secret-redaction guarantees. Secrets and private speech or chat text are never printed in debug representations or diagnostic logs.
- **Strict isolation of external boundaries**: External interfaces — including the shipped live CLI contract (ADR-029, Decision), plugin protocols (ADR-034, Decision), TRIMASEL local IPC (ADR-044, Decision), local keyboard IME transport, VRChat OSC, WebSocket, and OBS — remain decoupled from the internal command enum and keep their own versioned, typed schemas. Internal refactors must not alter external response shapes or wire formats.
- **Transition property for core internals**: While core integration tests, the specification reference generator, and full-snapshot readers still rely on the core's internal line parser and route table, both dispatch paths share the exact same lock keys, handler logic, and startup/stop semantics until full retirement of the core-side wire layer is decided.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep the JSON-plus-Base64 string-endpoint protocol indefinitely | Retain string endpoint names and untyped JSON values across the in-process UI/core boundary | Preserves runtime-only error detection, duplicate string-to-handler dispatch, and sidecar-era framing overhead with no remaining WebView or Python sidecar consumer |
| Bypass the dispatcher and call core controller methods directly from UI frames | Invoke controller methods straight from UI widgets without a shared command queue | Breaks per-feature lock serialization, startup-wait gating, non-blocking UI frame deadlines, and CT-20 immediate-stop isolation |
| Share one unified schema between internal UI commands and external contracts (CLI / plugins) | Expose internal UI commands directly over external CLI or plugin sockets | Couples internal UI refactors to public compatibility promises and risks leaking internal-only or consent-gated controls across external trust boundaries |

## 4. Consequences

- **Compile-time safety**: Exhaustive matching catches unhandled commands, mismatched input types, missing lock classifications, and unknown switches during compilation.
- **Cleaner UI and app layer**: Removing string-endpoint helpers from the UI link eliminates ad hoc JSON framing and makes every UI-to-core interaction discoverable through standard Rust references.
- **Ongoing maintenance cost during transition**: Adding a new core command currently requires keeping the typed command enum in sync with any remaining core-side route registrations used by core integration tests and the specification catalog generator until those tests and contracts are retired.
- **Clear boundary discipline**: External integrations evolve on their own versioned contracts without forcing or being broken by internal UI command changes.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Exhaustive lock and priority parity | Every typed command maps to the same lock group and CT-20 immediate-stop classification as the core's concurrency rules | Unit tests in `native/core` verifying all command and switch variants |
| Zero string-endpoint requests on the UI boundary | No production or test code in `native/ui` or `native/app` calls string-endpoint request helpers | Compile-time removal of string-endpoint request APIs from `native/ui` and repository-wide search |
| End-to-end UI and core behavior | Settings pages, Talk AI, voice controls, VR UI, node graph, hotkeys, and model downloads keep existing behavior and error handling | Core dispatch tests and desktop app integration test suites |
| External contract stability | CLI schema, plugin protocols, and local IPC contracts remain unchanged | Existing CLI, plugin, and core contract test suites |

## 6. Revisit triggers

- Revisit this decision if ASTAROT ever reintroduces an out-of-process or non-Rust UI frontend that must speak to the core over a process boundary.
- Revisit the transition property once the maintainers decide how to retire the core-internal line parser, string route table, and legacy IPC contracts.

## 7. Open questions

- **Full retirement of core-internal wire layer and legacy IPC contracts**: Whether and how to migrate or isolate the core integration test suite, benchmark examples, full settings snapshot helper, specification catalog generator, and legacy IPC contracts (`CT-01`, `CT-02`, the IPC endpoint clause of `CT-03`, and `CT-31`) so the core-side line parser and string route table can be removed completely. To be decided by the repository maintainers in Issue #3001.
- **Structured core-to-UI push events**: Whether unsolicited core-to-UI notifications that still carry canonical `/run/...` endpoint tags and JSON payloads should be replaced by a fully typed Rust event enum once `CT-02` and its notification table are retired. To be decided by the repository maintainers in Issue #3001.

---

# ADR-045: 内部のUI・中核間IPCを型付きRustコマンドへ一本化し外部境界は独立した型定義で保つ（日本語版）

Decision owners: リポジトリの保守担当者
Related: Issue #3001（内部 IPC の型付き Rust メソッド呼び出しへの一本化）、[ADR-021](adr-021-native-ui-on-cpui.md)、[ADR-029](adr-029-live-graph-cli-and-shipping-contract.md)、[ADR-034](adr-034-resident-plugins-inputs-events-and-actions.md)、[ADR-044](adr-044-trimasel-input.md)、[IPCプロトコル](../spec/ipc-protocol.md)、[契約](../spec/contracts.md)

## 1. Context（背景）

0.4.x までの ASTAROT は、WebView UI の背後で Python サイドカーを別プロセスとして動かし、要求本文を Base64 エンコードした JSON 行（文字列の `endpoint` と型なしの JSON 値）でプロセス間通信していました。0.5.0 でバックエンドが同一プロセス内の Rust 中核へ移り、さらにデスクトップ UI が React/WebView から Rust ネイティブの CPUI へ移行した（ADR-021 の Decision）結果、呼び出し側と受け側の両方が同一の Rust バイナリ内に収まりました。

2026-12-29 時点のコードベースでは、同一プロセス内の UI 呼び出しを文字列エンドポイントと型なし JSON 値のまま維持することによる問題が残っていました。

- エンドポイント文字列の誤記や項目不足、型の不一致がコンパイル時に検出できず、実行時の 400 や 404 応答になって初めて露見する。
- UI リンクや設定行が、文字列組み立ての補助関数、文字列キーの送信キュー、画面ごとの手組み JSON 生成を二重に抱え続ける。
- 並行制御のロック分類（機能トグル、資格情報、サーバー寿命）や即時停止の優先扱い（CT-20）を、網羅検査ではなく文字列接頭辞の規約に頼ることになる。
- 外部境界（同梱 CLI 契約、単発・常駐プラグイン、OS ネイティブのローカル入力プロトコル、OSC、WebSocket、OBS）はすでに独立した型付き契約を持っており、Python サイドカー時代の内部 UI 形式に依存していない。

React/Tauri フロントエンドの廃止と Rust 製 UI（`native/ui`・`native/app`）への移行が完了した今、内部 IPC と外部契約の恒久的な境界を定めることで、外部インターフェースを崩さずにサイドカー時代の間接層を取り除けます。

## 2. Decision（決定）

Rust 製 UI・アプリ層と Rust 中核の間の同一プロセス内通信を、型付き Rust コマンドおよび型付き状態・イベント経路へ一本化します。同時に、すべての外部境界はそれぞれの独立した型付き契約を単一の正本（SSoT）として維持します。

- **型付き同一プロセス内コマンド**: UI とデスクトップアプリから中核への要求は、すべて単一の型付きコマンド列挙型として中核の並行ディスパッチキューを通します。入力検証の型、機能別のロック分類、起動完了待ちの要否、即時停止の優先扱い（CT-20）、秘密情報を漏らさない診断ログは、文字列パスからの推測ではなくコマンド型の網羅分岐で定義します。
- **型付き UI 状態と未要求通知経路**: UI は中核から番号付きの型付き状態スライスを観測し、未要求の状態・メーター通知も生のエンドポイント文字列ではなく型付きの経路識別子で購読します。
- **UI 境界からの文字列エンドポイント要求 API の廃止**: UI リンクは型付きコマンド送信と型付き状態・イベント観測だけを公開します。型なしの文字列エンドポイント要求 API は UI 境界から取り除き、新規の画面コードが文字列ベースの要求を再導入できないようにします。
- **実行時保証の維持**: 文字列エンドポイントから型付きコマンドへ移行しても、既存の並行性・順序保証・起動完了待ち・即時停止・ミュート・同意確認・秘密情報の伏字化をすべて保ちます。秘密情報や利用者の音声・チャット内容は、デバッグ出力や診断ログへ一切出しません。
- **外部境界の厳格な分離**: 外部インターフェース（同梱ライブ CLI 契約［ADR-029 の Decision］、プラグインプロトコル［ADR-034 の Decision］、TRIMASEL ローカル IPC［ADR-044 の Decision］、ローカル IME 通信、VRChat OSC、WebSocket、OBS）は内部コマンド列挙型から切り離し、各自のバージョン付き型定義契約を維持します。内部のリファクタリングで外部応答形状やワイヤー形式を変えてはいけません。
- **中核内部の移行期間における不変条件**: 中核の統合テスト、仕様リファレンス生成、全設定スナップショット読み取りが中核内部の行パーサーと文字列ルート表に依存している間は、中核側ワイヤー層の完全退役が決まるまで、両経路が同一のロックキー、処理本体、起動待ち・停止仕様を共有します。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| JSON＋Base64 の文字列エンドポイント方式を恒久維持する | 同一プロセス内の UI・中核間でも文字列エンドポイントと型なし JSON 値を残す | WebView も Python サイドカーも消えたのに、実行時エラー頼りの検証、二重の振り分け、不要なフレーミングの負債だけが残る |
| ディスパッチャーを通さず UI フレームから中核コントローラーを直接呼ぶ | 共通のコマンドキューを省き、UI ウィジェットから中核のメソッドを直接呼ぶ | 機能別ロックの直列化、起動完了待ち、UI フレームの非ブロッキング性、CT-20 の即時停止割り込みが壊れる |
| 内部 UI コマンドと外部契約（CLI・プラグイン）で単一スキーマを共有する | 内部 UI コマンドをそのまま外部 CLI やプラグインのソケットに公開する | 内部 UI の整理が外部互換性の制約に縛られ、内部専用や同意前提の操作が外部の信頼境界を越えて露出する危険がある |

## 4. Consequences（影響）

- **コンパイル時の安全性**: 未処理コマンド、入力型の食い違い、ロック分類の抜け、未定義スイッチがコンパイル時に検出されます。
- **UI・アプリ層の簡素化**: UI リンクから文字列エンドポイント補助を取り除くことで、手組み JSON 生成がなくなり、UI から中核への全経路を通常の Rust 参照検索で追えます。
- **移行期間中の保守負担**: 中核の統合テストと仕様カタログ生成が残る間は、新しい中核コマンドを足す際に型付きコマンドと中核側ルート登録の同期を保つ必要があります。
- **境界規律の明確化**: 外部連携は各自のバージョン付き契約に沿って独立して進化でき、内部 UI コマンドの整理に引きずられません。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| ロックと優先分類の網羅一致 | すべての型付きコマンドが中核の並行規則と同じロック群・CT-20 即時停止分類に一致すること | 全コマンド・全スイッチ変種を検証する `native/core` の単体テスト |
| UI 境界の文字列要求 0 件 | `native/ui`・`native/app` の本番コードおよびテストに文字列エンドポイント要求 API の呼び出しがないこと | `native/ui` からの旧 API 削除によるコンパイル時保証とリポジトリ横断検索 |
| UI・中核の結合動作 | 設定画面、おしゃべり AI、音声制御、VR UI、ノードグラフ、ホットキー、モデル取得が既存の動作とエラー処理を保つこと | 中核ディスパッチテストとデスクトップアプリ結合テスト群 |
| 外部契約の非破壊 | CLI スキーマ、プラグインプロトコル、ローカル IPC 契約が変わっていないこと | 既存の CLI・プラグイン・中核契約テスト群 |

## 6. Revisit triggers（見直す条件）

- 将来、別プロセスまたは Rust 以外の UI フロントエンドを再導入し、プロセス境界を越えて中核と通信する必要が生じた場合に見直します。
- 中核内部の行パーサー、文字列ルート表、旧 IPC 契約の退役方針を保守担当者が決定した時点で、移行期間中の不変条件を見直します。

## 7. 未決のこと

- **中核内部の旧ワイヤー層および旧 IPC 契約の完全退役**: 中核の統合テスト群、ベンチマーク例、全設定スナップショット補助、仕様カタログ生成、および旧 IPC 契約（`CT-01`・`CT-02`・`CT-03` の IPC エンドポイント条項・`CT-31`）をどのように移行・隔離し、中核側の行パーサーと文字列ルート表を完全削除するか。Issue #3001 でリポジトリの保守担当者が決定します。
- **中核→UI 通知イベントの完全型付き化**: 正規の `/run/...` エンドポイント名と JSON ペイロードを運ぶ未要求通知を、`CT-02` および通知名テーブルの退役と合わせて完全な型付き Rust イベント列挙型へ置き換えるか。Issue #3001 でリポジトリの保守担当者が決定します。
