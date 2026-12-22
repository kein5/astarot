# The backend core (`native/core`)

[日本語版](#バックエンドの中核nativecore日本語版)

This page is the way into the Rust core: what it does, how it is divided and which document or source file holds the details. It describes the structure only. Lists that the code or the generated spec defines (endpoints, settings keys, error codes) are linked, not repeated.

How the core was ported from the Python sidecar, and what was decided on the way, is in the record [Core integration](../records/core-integration.md). Look there when the code or another document mentions a numbered item of "Decisions needed".

## What the core does

- `native/core` (`astarot-core`) is the only backend. It keeps the settings, runs each feature, and starts and stops the helper processes. The packages contain no Python.
- The app (`native/app`) runs it inside its own process. `native/ui/src/core_link.rs` starts it, sends the requests of the CPUI screens and hands them the answers and the changes of the state.
- The core does the connecting. The work of a feature is in the other crates under `native/`, and the core calls them from its endpoints. Which crate uses which is in the generated [crate dependency list](../spec/reference/crate-dependencies.md).

## How a request is handled

```mermaid
flowchart LR
  screens["CPUI screens"] --> link["core_link.rs"]
  link -- "one JSON line per request" --> backend["backend.rs"]
  backend --> dispatch["dispatch.rs: queue, lock keys, workers"]
  dispatch --> controller["controller/: endpoints"]
  controller --> crates["feature crates under native/"]
  controller -- "answers and notifications" --> link
```

1. A screen sends a line with an endpoint name through the link. The format, the status codes and the shape of an error are in the [IPC protocol](../spec/ipc-protocol.md), and the endpoints are in the [endpoint list](../spec/reference/ipc-endpoints.md).
2. `dispatch.rs` puts it in one queue. Requests that share a lock key run in the order they arrived; requests under different keys may run at the same time. A request that waits too long for its key, or for start-up to end, is answered 423. The stop requests (`IMMEDIATE_ENDPOINTS`) skip the queue.
3. `controller/routes.rs` leads to the handler. The answer and any notification go back as lines. The names of the common notifications are in one table, `controller::RUN_MAPPING`.
4. Every change the windows can see also gets a number in `ui_snapshot.rs`. A screen reads the state once and takes only the later changes.

Some screens call typed functions of the core directly instead of sending a line, for example to list the saved graphs. Those calls are ordinary Rust methods on `Core`.

## Start and stop

`backend.rs` holds one run of the core. `Backend::start` reads the settings, starts the workers and runs the start-up sequence on a thread of its own. If start-up fails or takes longer than `STARTUP_LIMIT`, the run ends with its own exit code (`STARTUP_FAILED_EXIT`, `STARTUP_TIMEOUT_EXIT`). At the end of a run, the core stops the features and the processes they started and saves the settings.

What must be true at each step, and what is rolled back when a step fails, is in [Sequences](../spec/sequences.md) and [What is kept when something fails](../spec/failure-recovery.md).

## Where things are

| Area | Source | Details |
|---|---|---|
| Settings: keys, checks, reading older files, saving | `native/core/src/config/` (`schema.rs` defines the keys, `persistence.rs` saves) | [Data formats and persistence](../spec/data-and-persistence.md), [settings keys](../spec/reference/config-keys.md) |
| API keys, kept in the OS credential store | `native/core/src/config/secrets.rs` | [ADR-013](../adr/adr-013-secret-store.md) |
| Error codes and their bodies | `native/error-codes/src/codes.rs` (the codes), `native/core/src/errors/` (the bodies) | [Error convention](../spec/error-convention.md), [error codes](../spec/reference/error-codes.md) |
| The order in which locks are taken | `native/core/src/controller/lock_order.rs` | [Read-decide-write atomicity](../spec/atomicity.md) |
| The path of a message: filters, translation, readings, the chatbox, speech, logs | `native/core/src/controller/messages.rs`, `native/core/src/controller/messages/` | [Realtime path: states and ordering](../spec/realtime-path.md), [Sequences](../spec/sequences.md) |
| The saved node graph and the plan made from it | `native/core/src/controller/messages/plan.rs`, `native/core/src/controller/messages/plan/`, `native/core/src/config/project_file.rs` | [Data formats and persistence](../spec/data-and-persistence.md), [ADR-021](../adr/adr-021-native-ui-on-cpui.md) |
| Plugins: permission and running | `native/core/src/plugin/` | [External interfaces](../spec/external-interfaces.md) |
| Logs | `native/core/src/log.rs` | [Cross-cutting behavior](../spec/cross-cutting.md) |
| What the core reaches outside the process through | `native/core/src/controller/services.rs` | The comments in the file |

`controller/` has one file or folder for each feature. The diagnostic logs never contain the user's text, audio or API keys, and neither does the output of the tests. The conversation log holds the text of messages; it is written only while the user has it on (`LOGGER_FEATURE`).

## Tests

The tests in `native/core/tests/` run the core as the app does, with stand-ins for devices, providers and helper processes (`native/core/tests/common` and `native/test-fakes`). They use no models, no real audio devices and no external network. `python tools/dev.py check --scope rust` runs them with cargo-nextest, each test in its own process, and so does the `core-integration` job in CI. Tests marked `#[ignore]` need something more, such as a private PipeWire or a GPU, and are run on their own. What the main files cover is in [`native/core/README.md`](../../native/core/README.md); for the others, read the comment at the top of the file.

## Before you change it

- **A new or changed endpoint, settings key or error code**: write the code first, then regenerate the lists with `mise run spec`. The tests compare the lists with the code.
- **A setting that can no longer be read as before**: provide a migration. The rule is in [Data formats and persistence](../spec/data-and-persistence.md).
- **A new lock of the core itself**: give it a level in `lock_order.rs`. A lock inside one part of the core is taken after all of those and has no level. Debug builds stop when locks are taken out of order.
- **Code on the audio or realtime path**: read [Realtime path: states and ordering](../spec/realtime-path.md) first.
- **A new model or inference engine**: the split between runtimes is in [ADR-012](../adr/adr-012-audio-ai-runtime-consolidation.md).

---

# バックエンドの中核（`native/core`）（日本語版）

この文書は、Rust の中核の入口です。中核が何をするか、どう分かれているか、詳しいことはどの文書やソースにあるかを書きます。書くのは構造だけです。コードや生成する仕様が決めている一覧（エンドポイント、設定のキー、エラーコード）は、写さずにリンクします。

Python のサイドカーからどう移したかと、そのときに決めたことは、記録の[中核の統合](../records/core-integration.md)にあります。コードやほかの文書が「判断が要ること」の番号を挙げているときは、そちらを見てください。

## 中核がすること

- `native/core`（`astarot-core`）が、ただ1つのバックエンドです。設定を持ち、各機能を動かし、補助のプロセスを起動して止めます。配布物に Python は入りません。
- アプリ（`native/app`）が、自分のプロセスの中で動かします。`native/ui/src/core_link.rs` が中核を起動し、CPUI の画面の要求を送り、答えと状態の変化を画面に渡します。
- 中核の役目は、つなぐことです。機能の処理は `native/` のほかのクレートにあり、中核がエンドポイントから呼びます。どのクレートがどれを使うかは、生成した[クレートの依存の一覧](../spec/reference/crate-dependencies.md)にあります。

## 要求の流れ

```mermaid
flowchart LR
  screens["CPUI の画面"] --> link["core_link.rs"]
  link -- "要求ごとに JSON 1 行" --> backend["backend.rs"]
  backend --> dispatch["dispatch.rs: キュー、ロックのキー、ワーカー"]
  dispatch --> controller["controller/: エンドポイント"]
  controller --> crates["native/ の機能のクレート"]
  controller -- "応答と通知" --> link
```

1. 画面が、エンドポイントの名前を入れた行をリンクから送ります。行の形式、状態コード、エラーの形は [IPC プロトコル](../spec/ipc-protocol.md)に、エンドポイントは[エンドポイントの一覧](../spec/reference/ipc-endpoints.md)にあります。
2. `dispatch.rs` が1つのキューに入れます。ロックのキーが同じ要求は届いた順に動き、キーが違う要求は同時に動くことがあります。キーの空きや起動の終わりを長く待った要求には、423 を返します。停止の要求（`IMMEDIATE_ENDPOINTS`）はキューを通りません。
3. `controller/routes.rs` が処理を選びます。応答と通知は、行として戻ります。共通の通知の名前は、1つの表（`controller::RUN_MAPPING`）にまとめてあります。
4. 画面に見える変化には、`ui_snapshot.rs` が番号も付けます。画面は状態を一度読み、そのあとの変化だけを受け取ります。

保存したグラフの一覧のように、行を送らずに中核の型付きの関数を直接呼ぶ画面もあります。`Core` の普通の Rust のメソッドです。

## 起動と終了

`backend.rs` が、中核の1回の実行を受け持ちます。`Backend::start` は設定を読み、ワーカーを起動し、起動の手順を専用のスレッドで進めます。起動に失敗したときと、`STARTUP_LIMIT` を超えたときは、それぞれの終了コード（`STARTUP_FAILED_EXIT`、`STARTUP_TIMEOUT_EXIT`）で終わります。実行の終わりには、機能と、機能が起動したプロセスを止め、設定を保存します。

各段階で成り立つことと、失敗したときに戻すものは、[シーケンス](../spec/sequences.md)と[失敗したときに保つもの](../spec/failure-recovery.md)にあります。

## 置き場所

| 領域 | ソース | 詳しい文書 |
|---|---|---|
| 設定。キー、検査、古いファイルの読み込み、保存 | `native/core/src/config/`（キーは `schema.rs`、保存は `persistence.rs`） | [データ形式と保存](../spec/data-and-persistence.md)、[設定のキー](../spec/reference/config-keys.md) |
| OS の資格情報ストアに置く API キー | `native/core/src/config/secrets.rs` | [ADR-013](../adr/adr-013-secret-store.md) |
| エラーコードと本体の形 | `native/error-codes/src/codes.rs`（コード）、`native/core/src/errors/`（本体） | [エラーの規約](../spec/error-convention.md)、[エラーコード](../spec/reference/error-codes.md) |
| ロックを取る順番 | `native/core/src/controller/lock_order.rs` | [読み→判断→書き込みの原子性](../spec/atomicity.md) |
| メッセージの経路。フィルター、翻訳、読み、チャットボックス、読み上げ、ログ | `native/core/src/controller/messages.rs`、`native/core/src/controller/messages/` | [リアルタイム経路の状態と順序](../spec/realtime-path.md)、[シーケンス](../spec/sequences.md) |
| 保存したノードグラフと、そこから作る計画 | `native/core/src/controller/messages/plan.rs`、`native/core/src/controller/messages/plan/`、`native/core/src/config/project_file.rs` | [データ形式と保存](../spec/data-and-persistence.md)、[ADR-021](../adr/adr-021-native-ui-on-cpui.md) |
| プラグインの許可と実行 | `native/core/src/plugin/` | [外部インターフェース](../spec/external-interfaces.md) |
| ログ | `native/core/src/log.rs` | [横断的な振る舞い](../spec/cross-cutting.md) |
| プロセスの外へ出る口 | `native/core/src/controller/services.rs` | ファイルのコメント |

`controller/` には、機能ごとにファイルかフォルダーが1つあります。診断のログと試験の出力には、利用者の文章、音声、API キーを入れません。会話ログにはメッセージの文章が入りますが、書くのは利用者がオンにしている間だけです（`LOGGER_FEATURE`）。

## 試験

`native/core/tests/` の試験は、アプリと同じ形で中核を動かします。デバイス、プロバイダー、補助のプロセスには代わりのもの（`native/core/tests/common` と `native/test-fakes`）を使います。モデル、本物の音声デバイス、外のネットワークは使いません。`python tools/dev.py check --scope rust` と、CI の `core-integration` のジョブが、cargo-nextest で1つずつ別のプロセスで流します。`#[ignore]` の付いた試験は、専用の PipeWire や GPU などが要るので、別に流します。主なファイルが確かめることは [`native/core/README.md`](../../native/core/README.md) に、ほかのファイルが確かめることは先頭のコメントにあります。

## 変える前に

- **エンドポイント、設定のキー、エラーコードを足すか変えるとき**：先にコードを書き、`mise run spec` で一覧を作り直します。一覧とコードの一致は試験が確かめます。
- **設定を前と同じに読めなくするとき**：移行の処理を用意します。決まりは[データ形式と保存](../spec/data-and-persistence.md)にあります。
- **中核そのもののロックを足すとき**：`lock_order.rs` で段を決めます。1つの部分の中だけで使うロックは、それらのあとに取り、段はありません。順番を破って取ると、デバッグビルドは止まります。
- **音声やリアルタイムの経路のコード**：先に[リアルタイム経路の状態と順序](../spec/realtime-path.md)を読みます。
- **新しいモデルや推論エンジン**：ランタイムの分担は [ADR-012](../adr/adr-012-audio-ai-runtime-consolidation.md) にあります。
