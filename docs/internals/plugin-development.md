# Plugin development guide

[日本語版](#プラグイン開発ガイド日本語版)

This guide covers authoring, packaging and validating local `protocol: 2` (one-shot) and `protocol: 3` (resident) plugins for ASTAROT. The authoritative contracts are [Final text plugins](../spec/external-interfaces.md#final-text-plugins), [ADR-023](../adr/adr-023-final-text-plugins.md) and [ADR-034](../adr/adr-034-resident-plugins-inputs-events-and-actions.md).

## 1. Reference templates

Minimal reference templates live in this repository:

- Rust: [`docs/internals/plugin-templates/rust-prefix/`](plugin-templates/rust-prefix/src/main.rs) (standalone Cargo crate using `serde` and `serde_json`, builds with `cargo build --release`)
- Go: [`docs/internals/plugin-templates/go-prefix/`](plugin-templates/go-prefix/main.go) (standard library only, builds with `go build`)

Both templates declare node parameters (`string`, `int`, `bool`, `select`), read a bundled tab-separated dictionary from `ASTAROT_PLUGIN_FILES_DIR/data/dict.tsv` and write one transformed JSON line to stdout.

## 2. Package layout and `plugin.json`

A `protocol: 2` plugin is distributed as a single directory containing `plugin.json`, the executable named by `program`, and any bundled data files listed in `files`.

```text
my-plugin/
  plugin.json
  my_plugin            # or my_plugin.exe on Windows
  data/
    dict.tsv
```

ASTAROT walks the package folder without following symlinks when validating or registering it. Registration refuses:

- Any file or empty subdirectory not listed in `plugin.json` (`plugin.json`, `program` and `files[].path`)
- Any symlink, junction or special file inside the folder
- Any bundled file whose SHA-256 differs from `files[].sha256`
- Any executable larger than `MAX_PROGRAM_BYTES` (8 MiB) or package larger than `MAX_PACKAGE_BYTES` (32 MiB) in `native/core/src/plugin/registry.rs`

### Manifest fields

| Field | Required | Rules |
|---|---|---|
| `id` | Yes | 1 to 64 ASCII alphanumeric characters plus `._-+`, starting with an alphanumeric character. `org.astarot.prefix` is reserved. |
| `version`, `license`, `program` | Yes | Same token rules as `id`. On Windows, `program` must end with `.exe`. |
| `os`, `arch` | Yes | Rust target constants (`linux`, `windows`; `x86_64`, `aarch64`). |
| `protocol` | Yes | `3` (resident NDJSON), `2` (one-shot with `nodes`/`params`/`files`), or `1` (minimal one-shot). |
| `kind` | Yes | `"text.final"`, `"text.sink"`, or in `protocol: 3` also `"text.input"`, `"event.source"`, `"event.sink"`. |
| `capabilities` | Yes (v3) | Non-empty unique list of declared capabilities (`"resident"`, `"input"`, `"event"`, `"actions"`, `"network"`). Must include `"resident"` in `protocol: 3`, `"input"` for `text.input`, `"event"` for `event.source`/`event.sink`, and `"actions"` when `actions` is non-empty. |
| `actions` | No (v3) | Up to 16 parameterless safe actions of `{"id": "...", "label": "...", "description": "...", "vr_menu": false}`. Set `"vr_menu": true` only for actions safe to trigger from the VR overlay menu. |
| `nodes` | Yes (v2/v3) | 1 to 32 node declarations with unique `id`, `name` (up to 64 chars), optional `description` (up to 200 chars), optional `category` (`"input"`, `"transform"`, `"sink"` or `"extension"`), `kind` (`"text.final"`, `"text.sink"`, or in v3 `"text.input"`, `"event.source"`, `"event.sink"`), optional `events` (core lifecycle topics for `event.sink`), and optional `params`. |
| `files` | No (v2/v3) | Up to `MAX_BUNDLED_FILES` (64) entries of `{"path": "...", "sha256": "..."}`. Paths use POSIX `/` separators with no `..`, no drive letters and no reserved filenames. Digests are 64 lowercase hex characters. |

### Parameter schemas (`nodes[].params`)

Each declared node may define up to `MAX_PARAMS_PER_NODE` (32) non-secret parameters in `native/core/src/plugin/params.rs`. ASTAROT renders the matching input controls in the node detail panel automatically.

| `type` | Fields | Notes |
|---|---|---|
| `"string"` | `default`, optional `max_length` (1 to 512), optional `placeholder` | No control characters. |
| `"int"` | `default`, optional `min`, `max`, `step` | Integer JSON numbers only. `step` must be positive. |
| `"float"` | `default`, optional `min`, `max`, `step` | Finite numbers only. `step` must be positive. |
| `"bool"` | `default` | Rendered as a toggle row. |
| `"select"` | `default`, `options` (`[{"value": "...", "label": "..."}]`, 1 to 64 items) | `default` must match one option's `value`. |

Secret parameter types (such as `"secret"` or `"password"`) and unknown fields are rejected at deserialization.

## 3. Runtime contract

ASTAROT starts one process per final sentence, writes one UTF-8 JSON object followed by `\n` to stdin, and closes stdin.

```json
{"text":"hello vrchat","node":"prefix_replace","params":{"position":"start","prefix":"[TAG] ","repeat":1,"uppercase":false}}
```

- When a node declares `params`, every declared parameter is included in `params` with either the workflow's saved override or the schema default. App common settings, API keys and undeclared keys are never passed.
- Write one JSON object `{"text":"..."}` to stdout (or `{}` for a `text.sink` node) and exit with status 0 within 2 seconds (`STAGE_TIMEOUT`). Serial chains of up to `MAX_SERIAL_STAGES` (4) plugins share a 6-second cumulative timeout (`MAX_CHAIN_TIMEOUT`). Both stdin and stdout are limited to 65,536 bytes.
- Stderr is discarded. Any non-zero exit, timeout, size overflow or malformed JSON stops that branch until the user reapplies the workflow.
- The process runs in a private per-node working directory. Environment variables are cleared except `SystemRoot` on Windows and, when `files` is non-empty, `ASTAROT_PLUGIN_FILES_DIR` pointing to the installed read-only `files/` directory.
- On Stop All, ASTAROT terminates the process and its descendants immediately (Job Object on Windows; process group and seccomp filter on Linux).

### Resident NDJSON frames (`protocol: 3`)

For `protocol: 3`, ASTAROT keeps one child process per active node while the workflow is applied and exchanges newline-delimited UTF-8 JSON frames (max 65,536 bytes per line):

- Startup handshake: host writes `{"type":"init","protocol":3,"node":"<id>","params":{...}}`; plugin must answer `{"type":"ready"}` within 2 seconds.
- Text request / reply: host writes `{"type":"text","id":1,"text":"..."}`; plugin replies `{"type":"text_result","id":1,"text":"..."}` (or `{"type":"text_result","id":1}` for `text.sink`).
- Safe UI action: host writes `{"type":"action","id":2,"action":"<action_id>"}`; plugin replies `{"type":"action_result","id":2,"ok":true,"notice":"optional status"}`.
- Unsolicited plugin frames (capability-gated and rate-limited): `{"type":"input","text":"..."}` (requires `input` capability; strictly receiver-side), `{"type":"event","topic":"...","payload":{...}}` (requires `event` capability), and `{"type":"notify","level":"info"|"warning"|"error","message":"..."}`.
- Shutdown: host writes `{"type":"shutdown"}`, closes stdin and terminates the process group/job object immediately on Stop All or workflow switch.

## 4. Local validation command

Build the executable into a clean package folder alongside `plugin.json` and any declared `files`, then validate it offline before registering it in ASTAROT:

```sh
# Rust template example (Linux)
mkdir -p /tmp/rust-prefix-pkg/data
cp docs/internals/plugin-templates/rust-prefix/data/dict.tsv /tmp/rust-prefix-pkg/data/
cp docs/internals/plugin-templates/rust-prefix/plugin.json.example /tmp/rust-prefix-pkg/plugin.json
cargo build --release --manifest-path docs/internals/plugin-templates/rust-prefix/Cargo.toml
cp docs/internals/plugin-templates/rust-prefix/target/release/rust_prefix /tmp/rust-prefix-pkg/rust_prefix

# Validate with the same checker ASTAROT uses on registration (copies or runs nothing)
mise run plugin:validate -- /tmp/rust-prefix-pkg
# Or invoke the CLI directly (add --json for machine-readable output)
cargo run -p astarot-graph -- --json plugin validate /tmp/rust-prefix-pkg
```

Exit codes match `astarot-graph`: `0` for a valid package, `2` for invalid CLI arguments, and `3` for any manifest, undeclared-file, hash or size failure.

## 5. Security and workflow sharing boundaries

- Users grant permission once on registration (Settings > Plugins), after seeing the executable SHA-256, all declared nodes and all bundled files.
- Editing parameter values in a workflow does not ask for permission again.
- Updating the executable, node declarations or any bundled file requires re-registration and a fresh confirmation.
- Exporting a workflow (`share.rs`) carries only valid non-secret `pluginParams`; plugin IDs, executables, `requires.plugins` and local permissions stay on this PC, and imported plugin nodes start off.

---

# プラグイン開発ガイド（日本語版）

この文書では、ASTAROT向けのローカル `protocol: 2`（単発実行）および `protocol: 3`（常駐実行）プラグインを作成し、パッケージ構成を整えてローカル検証する手順を説明します。仕様の正本は[確定文のプラグイン](../spec/external-interfaces.md#確定文のプラグイン)、[ADR-023](../adr/adr-023-final-text-plugins.md)および[ADR-034](../adr/adr-034-resident-plugins-inputs-events-and-actions.md#adr-034-能力別の登録時同意のもとで常駐プラグイン受信側扱いの入力ノードイベントポート安全な画面アクションを解禁する日本語版)です。

## 1. 参照テンプレート

最小の参照テンプレートをこのリポジトリに含めています。

- Rust: [`docs/internals/plugin-templates/rust-prefix/`](plugin-templates/rust-prefix/src/main.rs)（`serde` と `serde_json` を使う独立したCargoクレートで `cargo build --release` からビルド可能）
- Go: [`docs/internals/plugin-templates/go-prefix/`](plugin-templates/go-prefix/main.go)（標準ライブラリのみで `go build` からビルド可能）

どちらのテンプレートもノードパラメーター（`string`・`int`・`bool`・`select`）を宣言し、`ASTAROT_PLUGIN_FILES_DIR/data/dict.tsv` のタブ区切り辞書を読み込んで標準出力へ1行のJSONを返します。

## 2. パッケージ構成と `plugin.json`

`protocol: 2` のプラグインは、`plugin.json` と `program` で指定した実行ファイル、さらに `files` に列挙した付属データファイルを1つのフォルダーにまとめたディレクトリ型パッケージです。

```text
my-plugin/
  plugin.json
  my_plugin            # Windowsでは my_plugin.exe
  data/
    dict.tsv
```

ASTAROTは検証時と登録時にシンボリックリンクをたどらずフォルダーを走査し、次のいずれかに当たる場合は拒否します。

- `plugin.json`・`program`・`files[].path` に列挙されていないファイルや空のサブディレクトリー
- フォルダー内のシンボリックリンク・ジャンクション・特殊ファイル
- `files[].sha256` と実物のSHA-256が一致しない付属ファイル
- `native/core/src/plugin/registry.rs` の `MAX_PROGRAM_BYTES`（8 MiB）を超える実行ファイル、または `MAX_PACKAGE_BYTES`（32 MiB）を超えるパッケージ合計サイズ

### マニフェストの項目

| 項目 | 必須 | ルール |
|---|---|---|
| `id` | 必須 | 先頭が英数字の1〜64文字（ASCII英数字と `._-+`）。`org.astarot.prefix` は予約済みです。 |
| `version`・`license`・`program` | 必須 | `id` と同じトークン規則です。Windowsでは `program` の末尾に `.exe` が要ります。 |
| `os`・`arch` | 必須 | Rustのターゲット定数名（`linux`・`windows` と `x86_64`・`aarch64`）を書きます。 |
| `protocol` | 必須 | `3`（常駐NDJSON）・`2`（単発実行で `nodes`・`params`・`files` 対応）・`1`（最小の単発実行）。 |
| `kind` | 必須 | `"text.final"`・`"text.sink"`、および `protocol: 3` では `"text.input"`・`"event.source"`・`"event.sink"` も可。 |
| `capabilities` | 必須（v3） | 重複のない宣言capability一覧（`"resident"`・`"input"`・`"event"`・`"actions"`・`"network"`）。`protocol: 3` では `"resident"` が必須で、`text.input` には `"input"`、`event.source`・`event.sink` には `"event"`、`actions` が空でないときは `"actions"` が必須です。 |
| `actions` | 任意（v3） | 最大16件の引数なし安全操作 `{"id": "...", "label": "...", "description": "...", "vr_menu": false}`。VRオーバーレイメニューから実行してよい操作にだけ `"vr_menu": true` を付けます。 |
| `nodes` | 必須（v2/v3） | 1〜32件のノード宣言。重複しない `id`・表示名 `name`（64文字まで）・任意の説明 `description`（200文字まで）・任意の `category`（`"input"`・`"transform"`・`"sink"`・`"extension"`）・`kind`（`"text.final"`・`"text.sink"`、v3では `"text.input"`・`"event.source"`・`"event.sink"` も可）・任意の `events`（`event.sink` 向けコアイベント購読）・任意の `params` を持ちます。 |
| `files` | 任意（v2/v3） | 最大 `MAX_BUNDLED_FILES`（64件）の `{"path": "...", "sha256": "..."}` 配列。パスはPOSIXの `/` 区切りで `..` やドライブ文字や予約名を禁じます。ハッシュは小文字64桁の16進文字列です。 |

### パラメータースキーマ（`nodes[].params`）

各ノードには最大 `MAX_PARAMS_PER_NODE`（32個、`native/core/src/plugin/params.rs`）の非秘密パラメーターを宣言できます。宣言するとノード詳細パネルへ対応する入力欄が自動生成されます。

| `type` | 項目 | 備考 |
|---|---|---|
| `"string"` | `default`、任意の `max_length`（1〜512）、任意の `placeholder` | 制御文字は使えません。 |
| `"int"` | `default`、任意の `min`・`max`・`step` | JSONの整数値のみ。`step` は正の値にします。 |
| `"float"` | `default`、任意の `min`・`max`・`step` | 有限値のみ。`step` は正の値にします。 |
| `"bool"` | `default` | オンオフのスイッチ行として描画されます。 |
| `"select"` | `default`、`options`（`[{"value": "...", "label": "..."}]`、1〜64件） | `default` はいずれかの `options[].value` と一致させます。 |

`"secret"` や `"password"` のような秘密型および未知のフィールドは読み込み時に拒否します。

## 3. 実行時の契約

ASTAROTは確定文1件ごとにプロセスを1回起動し、UTF-8のJSONオブジェクト1件と改行を標準入力へ書いて閉じます。

```json
{"text":"hello vrchat","node":"prefix_replace","params":{"position":"start","prefix":"[TAG] ","repeat":1,"uppercase":false}}
```

- ノードが `params` を宣言している場合、各キーへワークフローの保存値または既定値を埋めた `params` オブジェクトを渡します。アプリ共通設定やAPIキーや未宣言キーは一切渡しません。
- 標準出力へ `{"text":"..."}` だけを1件（`text.sink` ノードは `{}` も可）返し、2秒以内（`STAGE_TIMEOUT`）に終了コード0で終了してください。最大 `MAX_SERIAL_STAGES`（4段）の直列チェーンは合算6秒（`MAX_CHAIN_TIMEOUT`）の上限を共有します。入出力とも上限は65,536バイトです。
- 標準エラー出力は破棄します。異常終了・時間切れ・サイズ超過・不正なJSONは、利用者がワークフローを再適用するまでその枝を止めます。
- 子プロセスはノードごとの作業フォルダーで動きます。環境変数はWindowsの `SystemRoot` と、付属ファイルを宣言したプラグイン向けの `ASTAROT_PLUGIN_FILES_DIR`（コピー済み `files/` を指すパス）を除き空です。
- 「すべて停止」時は子プロセスと派生プロセスを即座に終了させます（WindowsはJob Object、Linuxはプロセスグループとseccompフィルター）。

### 常駐NDJSONフレーム（`protocol: 3`）

`protocol: 3`では、ワークフロー適用中のノードごとに子プロセスを1つ常駐させ、改行区切りUTF-8 JSON（1行65,536バイト上限）をやり取りします。

- 起動ハンドシェイク: ホストが `{"type":"init","protocol":3,"node":"<id>","params":{...}}` を送り、プラグインは2秒以内に `{"type":"ready"}` を返します。
- テキスト要求と応答: ホストが `{"type":"text","id":1,"text":"..."}` を送り、プラグインは `{"type":"text_result","id":1,"text":"..."}`（`text.sink` は `{"type":"text_result","id":1}`）を返します。
- 安全な画面操作: ホストが `{"type":"action","id":2,"action":"<action_id>"}` を送り、プラグインは `{"type":"action_result","id":2,"ok":true,"notice":"任意の状態文言"}` を返します。
- 自発フレーム（capability検証とレート制限あり）: `{"type":"input","text":"..."}`（`input` が必須、受信側専用）、`{"type":"event","topic":"...","payload":{...}}`（`event` が必須）、`{"type":"notify","level":"info"|"warning"|"error","message":"..."}`。
- 終了: ホストは `{"type":"shutdown"}` を送って標準入力を閉じ、「すべて停止」やワークフロー切替時はプロセスグループ／Job Objectを即座に終了させます。

## 4. ローカル検証コマンド

実行ファイルを `plugin.json` や付属ファイルと一緒にパッケージフォルダーへ配置し、ASTAROTへ登録する前にオフラインで検証できます。

```sh
# Rustテンプレートの例（Linux）
mkdir -p /tmp/rust-prefix-pkg/data
cp docs/internals/plugin-templates/rust-prefix/data/dict.tsv /tmp/rust-prefix-pkg/data/
cp docs/internals/plugin-templates/rust-prefix/plugin.json.example /tmp/rust-prefix-pkg/plugin.json
cargo build --release --manifest-path docs/internals/plugin-templates/rust-prefix/Cargo.toml
cp docs/internals/plugin-templates/rust-prefix/target/release/rust_prefix /tmp/rust-prefix-pkg/rust_prefix

# ASTAROT本体と同じ検証器で確かめる（コピーも実行もしません）
mise run plugin:validate -- /tmp/rust-prefix-pkg
# CLIを直接呼ぶ場合（--json で機械可読出力）
cargo run -p astarot-graph -- --json plugin validate /tmp/rust-prefix-pkg
```

終了コードは `astarot-graph` と共通です。正常は `0`、引数の誤りは `2`、マニフェスト不正・宣言外ファイル・ハッシュ不一致・サイズ超過は `3` を返します。

## 5. 安全境界とワークフロー共有

- 利用者は設定の「プラグイン」ページで実行ファイルのSHA-256、宣言ノード一覧、付属ファイル一覧を確認したうえで登録時に1回だけ許可します。
- ワークフロー上でパラメーターの値を変えても再許可は求めません。
- 実行ファイル・ノード宣言・付属ファイルのいずれかを更新したときは再登録と再確認が要ります。
- ワークフロー共有（`share.rs`）へ持ち出すのは有効な非秘密の `pluginParams` だけです。プラグインID・実行ファイル名・`requires.plugins`・ローカルの許可はPCの外へ出さず、取り込んだプラグインノードはオフで始まります。
