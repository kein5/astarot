# Plugin development guide

[日本語版](#プラグイン開発ガイド日本語版)

This guide covers building, packing into an offline `.astarot-plugin` archive, validating and installing local `protocol: 2` (one-shot) and `protocol: 3` (including resident and media) plugins for ASTAROT. The authoritative contracts are [Final text plugins](../spec/external-interfaces.md#final-text-plugins), [ADR-023](../adr/adr-023-final-text-plugins.md) and [ADR-034](../adr/adr-034-resident-plugins-inputs-events-and-actions.md).

This guide uses local files. The offline CLI does not query plugin catalogs.

## Create a standalone dictionary plugin

Run `astarot-cli plugin doctor` to see the OS, architecture and whether Cargo and rustc files appear on PATH. It never runs them or checks their versions. Run `astarot-cli plugin init my-dictionary` with a new or empty directory. Both commands accept `--json` and work offline.

The project includes the Rust prefix example, a local copy of the SDK, a lockfile and a test. Review the source first. Native text plugins run with your account's permissions. Follow the generated README to test, build and stage the package manually. An empty prefix gives dictionary replacement alone. Cargo needs the locked crates in its cache for offline builds.

Use the [manifest schema](plugin.schema.json) for structural checks and the [compatibility table and rejection examples](plugin-compatibility.json) for node kinds, minimum grants and graph ports. In v1 the transform is implicit. The host still checks platform, parameters, paths, sizes and hashes with `plugin validate`. Regenerate both files from the Rust types and host checks with `UPDATE_PLUGIN_REFERENCE=1 cargo test --locked -p astarot-core --lib plugin_authoring_reference`.

## 1. Developer SDK and official samples

### Rust SDK (`astarot-plugin-sdk`)

The Rust SDK lives in [`native/plugin-sdk/`](../../native/plugin-sdk/README.md). It handles stdin/stdout JSON framing with ASTAROT's `MAX_FRAME_BYTES` (65,536 bytes) limit, typed non-secret parameter access (`param_str`, `param_i64`, `param_f64`, `param_bool`), multi-node routing (`run_router`), output-sink responses (`PluginOutput::Sink`), and safe relative path lookup under `ASTAROT_PLUGIN_FILES_DIR` (`bundled_file_path`, `read_bundled_string`).

Add it to a standalone plugin crate's `Cargo.toml`:

```toml
[dependencies]
astarot-plugin-sdk = { path = "<path-to-astarot>/native/plugin-sdk" }
```

Single-node transform entrypoint:

```rust
use astarot_plugin_sdk::{SdkError, run_transform};

fn main() -> Result<(), SdkError> {
    run_transform(|req| {
        let prefix = req.param_str("prefix").unwrap_or("[TAG] ");
        Ok(format!("{prefix}{}", req.text))
    })
}
```

Multi-node router entrypoint (`text.final` transform + `text.sink` output-only sink):

```rust
use astarot_plugin_sdk::{PluginOutput, SdkError, run_router};

fn main() -> Result<(), SdkError> {
    run_router(|req| match req.node_id() {
        Some("text_cleanup") => Ok(PluginOutput::Transform(req.text.trim().to_owned())),
        Some("jsonl_archive_sink") => Ok(PluginOutput::Sink),
        other => Err(SdkError::UnknownNode(other.unwrap_or("<missing>").to_owned())),
    })
}
```

### Official sample collection

Three official samples live under `docs/internals/plugin-templates/` and cover all five non-secret parameter types (`string`, `int`, `float`, `bool`, `select`), bundled data files, multi-node declarations and both `text.final` and `text.sink` nodes:

| Sample | Language | Nodes & capabilities | Bundled data |
|---|---|---|---|
| [`rust-prefix`](plugin-templates/rust-prefix/src/main.rs) | Rust (`astarot-plugin-sdk`) | 1 `text.final` transform (`string`, `int`, `bool`, `select` params) | `data/dict.tsv` |
| [`rust-multi-tools`](plugin-templates/rust-multi-tools/src/main.rs) | Rust (`astarot-plugin-sdk`) | 2 nodes: `text_cleanup` (`text.final`, `bool`/`float`/`select`/`string` params) + `jsonl_archive_sink` (`text.sink`, writes JSONL into private working directory) | `data/rules.tsv` |
| [`go-prefix`](plugin-templates/go-prefix/main.go) | Go (standard library only) | 1 `text.final` transform (`string`, `int`, `bool`, `select` params) | `data/dict.tsv` |

Both Rust samples are verified end-to-end in `native/plugin-sdk/tests/samples_end_to_end.rs`, from `.astarot-plugin` archive packing through `Core` installation, workflow execution and branch fault isolation.

## 2. Package layout, `.astarot-plugin` archive and `plugin.json`

A `protocol: 2` plugin is authored as a directory containing `plugin.json`, the executable named by `program`, and any bundled data files listed in `files`. For offline distribution to users, pack that directory into a single `.astarot-plugin` archive.

```text
my-plugin/
  plugin.json
  my_plugin            # or my_plugin.exe on Windows
  data/
    dict.tsv
```

An `.astarot-plugin` archive is a gzip-compressed tar stream whose root matches the directory layout above (`plugin.json` at archive root, executable, and declared `files[]`). ASTAROT validates the entire archive in memory before asking for user consent and writes nothing to disk until the user allows it.

Both folder validation and `.astarot-plugin` archive validation refuse:

- Any file or empty subdirectory not listed in `plugin.json` (`plugin.json`, `program` and `files[].path`)
- Any symlink, hardlink, junction or special file
- Any unsafe archive path (absolute path, `..`, backslashes, drive letters, Windows reserved names, control characters or case-insensitive duplicate entries)
- Any executable whose SHA-256 differs from `program_sha256` (when declared) or any bundled file whose SHA-256 differs from `files[].sha256`
- Any executable larger than `MAX_PROGRAM_BYTES` (8 MiB), package payload larger than `MAX_PACKAGE_BYTES` (32 MiB), compressed archive larger than `MAX_ARCHIVE_BYTES` (32 MiB), uncompressed tar stream larger than `MAX_UNCOMPRESSED_ARCHIVE_BYTES` (34 MiB), archive with more than `MAX_ARCHIVE_ENTRIES` (160) entries, or trailing bytes after the gzip member

### Manifest fields

| Field | Required | Rules |
|---|---|---|
| `id` | Yes | 1 to 64 ASCII alphanumeric characters plus `._-+`, starting with an alphanumeric character. `org.astarot.prefix` is reserved. |
| `version`, `license`, `program` | Yes | Same token rules as `id`. On Windows, `program` must end with `.exe`. |
| `os`, `arch` | Yes | Rust target constants (`linux`, `windows`; `x86_64`, `aarch64`). |
| `protocol` | Yes | 1 or 2 for one-shot plugins, 3 for extended capabilities including resident and media execution. |
| `kind` | Yes | v1 accepts only `text.final`. v2 adds `text.sink`. v3 also accepts `text.input`, `event.source`, `event.sink`, `resident` and `media`. The last two are package kinds only. |
| `program_sha256` | No (v2/v3) | Optional lowercase 64-character hex SHA-256 of the executable. Verified during both folder and `.astarot-plugin` validation when present. |
| `capabilities` | Conditional (v3) | No duplicates. The `resident` package kind requires the matching grant. Input nodes, event nodes and actions require `resident` plus `input`, `event` or `actions` respectively. Text transforms and sinks can omit grants. Text plugins may declare `network`. Media requires the grant in the compatibility table and allows only `network` and `gpu` in addition. |
| `actions` | No (v3) | Up to 16 parameterless safe actions of `{"id": "...", "label": "...", "description": "...", "vr_menu": false}`. Set `"vr_menu": true` only for actions safe to trigger from the VR overlay menu. |
| `nodes` | Yes (v2/v3) | 1 to 32 node declarations with unique `id`, `name` (up to 64 chars), optional `description` (up to 200 chars), optional `category` (`transform`, `sink`, `extension` or, in v3 only, `input`), `kind` (`"text.final"`, `"text.sink"`, or in v3 `"text.input"`, `"event.source"`, `"event.sink"`). For `media`, declare exactly one media node with no files or actions. Other optional fields are `events` (core lifecycle topics for `event.sink`) and `params`. |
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

For one-shot text plugins, ASTAROT starts one process per final sentence, writes one UTF-8 JSON object followed by `\n` to stdin, and closes stdin.

```json
{"text":"hello vrchat","node":"prefix_replace","params":{"position":"start","prefix":"[TAG] ","repeat":1,"uppercase":false}}
```

- When a node declares `params`, every declared parameter is included in `params` with either the workflow's saved override or the schema default. App common settings, API keys and undeclared keys are never passed.
- Write one JSON object `{"text":"..."}` to stdout (or `{}` for a `text.sink` node) and exit with status 0 within 2 seconds (`STAGE_TIMEOUT`). Serial chains of up to `MAX_SERIAL_STAGES` (4) plugins share a 6-second cumulative timeout (`MAX_CHAIN_TIMEOUT`). Both stdin and stdout are limited to 65,536 bytes.
- Stderr is discarded. Any non-zero exit, timeout, size overflow or malformed JSON stops only that plugin's branch until the user reapplies the workflow; other branches and the app keep running.
- The process runs in a private per-node working directory. Environment variables are cleared except `SystemRoot` on Windows and, when `files` is non-empty, `ASTAROT_PLUGIN_FILES_DIR` pointing to the installed read-only `files/` directory.
- On Stop All, ASTAROT terminates the process and its descendants immediately (Job Object on Windows; process group and seccomp filter on Linux).

### Resident NDJSON frames (`protocol: 3`)

For `protocol: 3` with the `resident` capability, ASTAROT keeps one child process per active node while the workflow is applied and exchanges newline-delimited UTF-8 JSON frames (max 65,536 bytes per line):

- Startup handshake: host writes `{"type":"init","protocol":3,"node":"<id>","params":{...}}`; plugin must answer `{"type":"ready"}` within 2 seconds.
- Text request / reply: host writes `{"type":"text","id":1,"text":"..."}`; plugin replies `{"type":"result","id":1,"text":"..."}` (or `{"type":"result","id":1}` for `text.sink`).
- Safe UI action: host writes `{"type":"action","id":2,"action":"<action_id>"}`; plugin replies `{"type":"action_result","id":2,"ok":true,"notice":"optional status"}`.
- Unsolicited plugin frames (capability-gated and rate-limited): `{"type":"input","text":"..."}` (requires `input` capability; strictly receiver-side), `{"type":"event","event":"...","payload":{...}}` (requires `event` capability), and `{"type":"notify","level":"info"|"warning"|"error","message":"..."}`.
- On Stop All or a workflow switch, the host terminates the process group or Job Object immediately and closes stdin.

## 4. Build, pack and validate locally

Build any official sample into a clean staging folder alongside `plugin.json` and its declared `files`, pack it into a `.astarot-plugin` archive and validate it offline before installing in ASTAROT.

### Rust samples (`rust-prefix` or `rust-multi-tools`)

```sh
# Example: build, pack and validate rust-multi-tools on Linux x86_64
STAGE=/tmp/rust-multi-tools-pkg
rm -rf "$STAGE"
mkdir -p "$STAGE/data"
cp docs/internals/plugin-templates/rust-multi-tools/data/rules.tsv "$STAGE/data/"
cp docs/internals/plugin-templates/rust-multi-tools/plugin.json.example "$STAGE/plugin.json"
cargo build --release --manifest-path docs/internals/plugin-templates/rust-multi-tools/Cargo.toml
cp docs/internals/plugin-templates/rust-multi-tools/target/release/rust_multi_tools "$STAGE/rust_multi_tools"

# Validate the folder, then pack into an offline .astarot-plugin archive
mise run plugin:validate -- "$STAGE"
mise run plugin:pack -- "$STAGE" /tmp/rust-multi-tools.astarot-plugin
mise run plugin:validate -- /tmp/rust-multi-tools.astarot-plugin

# Or invoke astarot-cli directly (add --json for machine-readable output)
cargo run -p astarot-cli -- --json plugin pack "$STAGE" /tmp/rust-multi-tools.astarot-plugin
cargo run -p astarot-cli -- --json plugin validate /tmp/rust-multi-tools.astarot-plugin
```

On Windows, set `"os": "windows"`, `"program": "rust_multi_tools.exe"`, and copy `target\release\rust_multi_tools.exe`. Replace `rust-multi-tools` with `rust-prefix` (and `data/dict.tsv` / `rust_prefix`) to build the single-node sample.

### Go sample (`go-prefix`)

```sh
STAGE=/tmp/go-prefix-pkg
rm -rf "$STAGE"
mkdir -p "$STAGE/data"
cp docs/internals/plugin-templates/go-prefix/data/dict.tsv "$STAGE/data/"
cp docs/internals/plugin-templates/go-prefix/plugin.json.example "$STAGE/plugin.json"
(cd docs/internals/plugin-templates/go-prefix && go build -o "$STAGE/go_prefix" .)

mise run plugin:pack -- "$STAGE" /tmp/go-prefix.astarot-plugin
mise run plugin:validate -- /tmp/go-prefix.astarot-plugin
```

Exit codes match `astarot-cli`: `0` for a valid package or archive, `2` for invalid CLI arguments, and `3` for any manifest, undeclared-file, unsafe-archive, hash or size failure.

### Installing in ASTAROT

Open **Settings > Plugins** in ASTAROT and either select **Choose package (.astarot-plugin)** (or **Choose folder**), or drag and drop the `.astarot-plugin` file directly onto the Plugins page. Review the package SHA-256, executable SHA-256, declared nodes and bundled files, check the four consent items and confirm each declared capability and select **Allow**.

## 5. Security and workflow sharing boundaries

- Users grant permission once on registration (Settings > Plugins), after seeing the package SHA-256 (for `.astarot-plugin`), executable SHA-256, all declared nodes (with functional type and setting count) and all bundled files. Nothing is copied before consent.
- Editing parameter values in a workflow does not ask for permission again.
- Updating the executable, node declarations or any bundled file (via **Update (.astarot-plugin)**, **Update from folder**, or dropping an updated archive with the same plugin ID) requires fresh consent before replacing the installed copy.
- Exporting a workflow (`share.rs`) carries only valid non-secret `pluginParams`; plugin IDs, executables, `requires.plugins` and local permissions stay on this PC, and imported plugin nodes start off.

---

# プラグイン開発ガイド（日本語版）

この文書では、ASTAROT向けのローカル `protocol: 2`（単発実行）および `protocol: 3`（常駐実行やメディア処理など）プラグインを作成し、オフライン配布用の `.astarot-plugin` に梱包して検証し、導入する手順を説明します。仕様のSSoTは[確定文のプラグイン](../spec/external-interfaces.md#確定文のプラグイン)、[ADR-023](../adr/adr-023-final-text-plugins.md)および[ADR-034](../adr/adr-034-resident-plugins-inputs-events-and-actions.md#adr-034-能力別の登録時同意のもとで常駐プラグイン受信側扱いの入力ノードイベントポート安全な画面アクションを解禁する日本語版)です。

ここではローカルファイルを使います。オフラインのCLIはカタログに問い合わせません。

## 単独で使える辞書プラグインを作る

`astarot-cli plugin doctor`でOSとCPUの種類を調べます。PATHにCargoとrustcのファイルがあるかも表示します。コマンドの実行や版の確認はしません。新しいディレクトリか空のディレクトリを指定して`astarot-cli plugin init my-dictionary`を実行します。どちらもオフラインで使え、`--json`を指定できます。

生成先にはRustの接頭辞の例とSDKのコピー、ロックファイル、テストが入ります。ネイティブのテキストプラグインは利用者の権限で動きます。先にコードを確認し、生成先のREADMEに沿ってテストとビルドを実行して梱包用のファイルをそろえてください。接頭辞を空にすると辞書の置換だけを試せます。オフラインでビルドするには指定の依存クレートをCargoのキャッシュに入れておきます。

形式は[マニフェストのスキーマ](plugin.schema.json)で確認できます。[互換表と拒否例](plugin-compatibility.json)には各ノードの種類と必要な能力、入出力ポートを載せています。v1では変換ノードの宣言を省きます。対象環境とパラメーターのほか、パスやサイズ、ハッシュは`plugin validate`で確認してください。両ファイルは`UPDATE_PLUGIN_REFERENCE=1 cargo test --locked -p astarot-core --lib plugin_authoring_reference`でRustの型と本体の検査から生成できます。

## 1. 開発者向けSDKと公式サンプル集

### Rust SDK（`astarot-plugin-sdk`）

Rust向けSDKは [`native/plugin-sdk/`](../../native/plugin-sdk/README.md#astarot-plugin-sdk日本語版) にあります。ASTAROTの `MAX_FRAME_BYTES`（65,536バイト）上限つき標準入出力JSONフレーミング、非秘密パラメーターの型つき取得（`param_str`・`param_i64`・`param_f64`・`param_bool`）、複数ノードの振り分け（`run_router`）、出力専用シンク応答（`PluginOutput::Sink`）、`ASTAROT_PLUGIN_FILES_DIR` 配下の安全な相対パス読み込み（`bundled_file_path`・`read_bundled_string`）を提供します。

独立したプラグインクレートの `Cargo.toml` に依存を追加します。

```toml
[dependencies]
astarot-plugin-sdk = { path = "<path-to-astarot>/native/plugin-sdk" }
```

単一ノード変換の入口は次のとおりです。

```rust
use astarot_plugin_sdk::{SdkError, run_transform};

fn main() -> Result<(), SdkError> {
    run_transform(|req| {
        let prefix = req.param_str("prefix").unwrap_or("[TAG] ");
        Ok(format!("{prefix}{}", req.text))
    })
}
```

複数ノード（`text.final` 変換＋`text.sink` 出力専用シンク）の振り分け入口は次のとおりです。

```rust
use astarot_plugin_sdk::{PluginOutput, SdkError, run_router};

fn main() -> Result<(), SdkError> {
    run_router(|req| match req.node_id() {
        Some("text_cleanup") => Ok(PluginOutput::Transform(req.text.trim().to_owned())),
        Some("jsonl_archive_sink") => Ok(PluginOutput::Sink),
        other => Err(SdkError::UnknownNode(other.unwrap_or("<missing>").to_owned())),
    })
}
```

### 公式サンプル集

`docs/internals/plugin-templates/` 配下に3つの公式サンプルを用意しています。5種類の非秘密パラメーター（`string`・`int`・`float`・`bool`・`select`）、付属データファイル、複数ノード宣言、`text.final` と `text.sink` の両方を網羅しています。

| サンプル | 言語 | 宣言ノードと機能 | 付属データ |
|---|---|---|---|
| [`rust-prefix`](plugin-templates/rust-prefix/src/main.rs) | Rust（`astarot-plugin-sdk`） | `text.final` 変換1件（`string`・`int`・`bool`・`select` パラメーター） | `data/dict.tsv` |
| [`rust-multi-tools`](plugin-templates/rust-multi-tools/src/main.rs) | Rust（`astarot-plugin-sdk`） | 2ノード: `text_cleanup`（`text.final`、`bool`・`float`・`select`・`string` パラメーター）＋`jsonl_archive_sink`（`text.sink`、専用作業フォルダーへJSONL追記） | `data/rules.tsv` |
| [`go-prefix`](plugin-templates/go-prefix/main.go) | Go（標準ライブラリのみ） | `text.final` 変換1件（`string`・`int`・`bool`・`select` パラメーター） | `data/dict.tsv` |

Rustの公式サンプル2本は `native/plugin-sdk/tests/samples_end_to_end.rs` で `.astarot-plugin` 梱包から `Core` 登録、ワークフロー実行、障害時の枝停止まで一気通貫で自動検証しています。

## 2. パッケージ構成・`.astarot-plugin` アーカイブ・`plugin.json`

`protocol: 2` のプラグインは、`plugin.json` と `program` で指定した実行ファイル、さらに `files` に列挙した付属データファイルを1つのフォルダーにまとめて作成します。利用者へオフライン配布するときは、このフォルダーを単一の `.astarot-plugin` アーカイブへ梱包します。

```text
my-plugin/
  plugin.json
  my_plugin            # Windowsでは my_plugin.exe
  data/
    dict.tsv
```

`.astarot-plugin` アーカイブは、上記のフォルダー構成（ルート直下の `plugin.json`・実行ファイル・宣言された `files[]`）をそのまま収めたgzip圧縮tar形式です。ASTAROTは利用者の同意を求める前にアーカイブ全体をメモリ上で検証し、利用者が許可するまでディスクへ何も書き出しません。

フォルダー検証と `.astarot-plugin` アーカイブ検証のどちらも、次のいずれかに当たる場合は拒否します。

- `plugin.json`・`program`・`files[].path` に列挙されていないファイルや空のサブディレクトリー
- シンボリックリンク・ハードリンク・ジャンクション・特殊ファイル
- 危険なアーカイブパス（絶対パス・`..`・バックスラッシュ・ドライブ文字・Windows予約名・制御文字・大文字小文字を無視した重複エントリ）
- `program_sha256`（指定時）と実行ファイルのSHA-256不一致、または `files[].sha256` と付属ファイルのSHA-256不一致
- `MAX_PROGRAM_BYTES`（8 MiB）を超える実行ファイル、`MAX_PACKAGE_BYTES`（32 MiB）を超えるパッケージ合計サイズ、`MAX_ARCHIVE_BYTES`（32 MiB）を超える圧縮アーカイブ、`MAX_UNCOMPRESSED_ARCHIVE_BYTES`（34 MiB）を超える展開ストリーム、`MAX_ARCHIVE_ENTRIES`（160件）を超えるエントリ数、gzip終端後の余分なデータ

### マニフェストの項目

| 項目 | 必須 | ルール |
|---|---|---|
| `id` | 必須 | 先頭が英数字の1〜64文字（ASCII英数字と `._-+`）。`org.astarot.prefix` は予約済みです。 |
| `version`・`license`・`program` | 必須 | `id` と同じトークン規則です。Windowsでは `program` の末尾に `.exe` が要ります。 |
| `os`・`arch` | 必須 | Rustのターゲット定数名（`linux`・`windows` と `x86_64`・`aarch64`）を書きます。 |
| `protocol` | 必須 | 1と2は単発実行です。3では常駐実行やメディア処理なども使えます。 |
| `kind` | 必須 | v1は`text.final`だけです。v2では`text.sink`も使えます。v3では`text.input`・`event.source`・`event.sink`・`resident`・`media`も使えます。最後の2つはパッケージ専用です。 |
| `program_sha256` | 任意（v2/v3） | 実行ファイルの小文字64桁16進SHA-256。指定時はフォルダー検証・`.astarot-plugin` 検証の双方で照合します。 |
| `capabilities` | 条件による（v3） | 重複は不可です。`resident`型には同名の能力が要ります。入力、イベント、操作には`resident`に加えてそれぞれ`input`・`event`・`actions`が要ります。テキストの変換や出力だけなら省略できます。テキスト用には`network`も指定できます。メディアには互換表にある能力が必要で、追加できるのは`network`と`gpu`だけです。 |
| `actions` | 任意（v3） | 最大16件の引数なし安全操作 `{"id": "...", "label": "...", "description": "...", "vr_menu": false}`。VRオーバーレイメニューから実行してよい操作にだけ `"vr_menu": true` を付けます。 |
| `nodes` | 必須（v2/v3） | 1〜32件のノード宣言。重複しない `id`・表示名 `name`（64文字まで）・任意の説明 `description`（200文字まで）・任意の `category`（`"input"`・`"transform"`・`"sink"`・`"extension"`）・`kind`（`"text.final"`・`"text.sink"`、v3では `"text.input"`・`"event.source"`・`"event.sink"` も可）・任意の `events`（`event.sink` 向けコアイベント購読）・任意の `params` を持ちます。v2の`category`に`input`は使えません。`media`にはメディア用ノードを1つだけ指定し、付属ファイルや操作は含めません。 |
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

単発のテキスト処理では、ASTAROTは確定文1件ごとにプロセスを1回起動し、UTF-8のJSONオブジェクト1件と改行を標準入力へ書いて閉じます。

```json
{"text":"hello vrchat","node":"prefix_replace","params":{"position":"start","prefix":"[TAG] ","repeat":1,"uppercase":false}}
```

- ノードが `params` を宣言している場合、各キーへワークフローの保存値または既定値を埋めた `params` オブジェクトを渡します。アプリ共通設定やAPIキーや未宣言キーは一切渡しません。
- 標準出力へ `{"text":"..."}` だけを1件（`text.sink` ノードは `{}` も可）返し、2秒以内（`STAGE_TIMEOUT`）に終了コード0で終了してください。最大 `MAX_SERIAL_STAGES`（4段）の直列チェーンは合算6秒（`MAX_CHAIN_TIMEOUT`）の上限を共有します。入出力とも上限は65,536バイトです。
- 標準エラー出力は破棄します。異常終了・時間切れ・サイズ超過・不正なJSONは、利用者がワークフローを再適用するまでそのプラグインの枝だけを止め、ほかの枝とアプリ本体は動き続けます。
- 子プロセスはノードごとの作業フォルダーで動きます。環境変数はWindowsの `SystemRoot` と、付属ファイルを宣言したプラグイン向けの `ASTAROT_PLUGIN_FILES_DIR`（コピー済み `files/` を指すパス）を除き空です。
- 「すべて停止」時は子プロセスと派生プロセスを即座に終了させます（WindowsはJob Object、Linuxはプロセスグループとseccompフィルター）。

### 常駐NDJSONフレーム（`protocol: 3`）

`protocol: 3`で`resident`の能力を宣言すると、ワークフロー適用中のノードごとに子プロセスを1つ常駐させ、改行区切りUTF-8 JSON（1行65,536バイト上限）をやり取りします。

- 起動ハンドシェイク: ホストが `{"type":"init","protocol":3,"node":"<id>","params":{...}}` を送り、プラグインは2秒以内に `{"type":"ready"}` を返します。
- テキスト要求と応答: ホストが `{"type":"text","id":1,"text":"..."}` を送り、プラグインは `{"type":"result","id":1,"text":"..."}`（`text.sink` は `{"type":"result","id":1}`）を返します。
- 安全な画面操作: ホストが `{"type":"action","id":2,"action":"<action_id>"}` を送り、プラグインは `{"type":"action_result","id":2,"ok":true,"notice":"任意の状態文言"}` を返します。
- 自発フレーム（capability検証とレート制限あり）: `{"type":"input","text":"..."}`（`input` が必須、受信側専用）、`{"type":"event","event":"...","payload":{...}}`（`event` が必須）、`{"type":"notify","level":"info"|"warning"|"error","message":"..."}`。
- 「すべて停止」やワークフローの切り替え時に、ホストはプロセスグループまたはJob Objectをすぐに終了し、標準入力を閉じます。

## 4. ローカルでのビルド・梱包・検証

公式サンプルをクリーンなフォルダーへ配置し、`.astarot-plugin` アーカイブへ梱包してASTAROTへ導入する前にオフラインで検証できます。

### Rustサンプル（`rust-prefix` または `rust-multi-tools`）

```sh
# 例: Linux x86_64 で rust-multi-tools をビルド・梱包・検証する
STAGE=/tmp/rust-multi-tools-pkg
rm -rf "$STAGE"
mkdir -p "$STAGE/data"
cp docs/internals/plugin-templates/rust-multi-tools/data/rules.tsv "$STAGE/data/"
cp docs/internals/plugin-templates/rust-multi-tools/plugin.json.example "$STAGE/plugin.json"
cargo build --release --manifest-path docs/internals/plugin-templates/rust-multi-tools/Cargo.toml
cp docs/internals/plugin-templates/rust-multi-tools/target/release/rust_multi_tools "$STAGE/rust_multi_tools"

# フォルダーを検証し、オフラインの .astarot-plugin アーカイブへ梱包する
mise run plugin:validate -- "$STAGE"
mise run plugin:pack -- "$STAGE" /tmp/rust-multi-tools.astarot-plugin
mise run plugin:validate -- /tmp/rust-multi-tools.astarot-plugin

# astarot-cli を直接呼ぶ場合（--json で機械可読出力）
cargo run -p astarot-cli -- --json plugin pack "$STAGE" /tmp/rust-multi-tools.astarot-plugin
cargo run -p astarot-cli -- --json plugin validate /tmp/rust-multi-tools.astarot-plugin
```

Windowsでは `"os": "windows"`・`"program": "rust_multi_tools.exe"` に変更し、`target\release\rust_multi_tools.exe` を配置します。単一ノード版を作る場合は `rust-multi-tools` を `rust-prefix`（付属ファイルは `data/dict.tsv`、実行ファイルは `rust_prefix`）に置き換えてください。

### Goサンプル（`go-prefix`）

```sh
STAGE=/tmp/go-prefix-pkg
rm -rf "$STAGE"
mkdir -p "$STAGE/data"
cp docs/internals/plugin-templates/go-prefix/data/dict.tsv "$STAGE/data/"
cp docs/internals/plugin-templates/go-prefix/plugin.json.example "$STAGE/plugin.json"
(cd docs/internals/plugin-templates/go-prefix && go build -o "$STAGE/go_prefix" .)

mise run plugin:pack -- "$STAGE" /tmp/go-prefix.astarot-plugin
mise run plugin:validate -- /tmp/go-prefix.astarot-plugin
```

終了コードは `astarot-cli` と共通です。正常は `0`、引数の誤りは `2`、マニフェスト不正・宣言外ファイル・不正アーカイブ・ハッシュ不一致・サイズ超過は `3` を返します。

### ASTAROTへの導入

ASTAROTで **設定 > プラグイン** を開き、**パッケージを選ぶ（.astarot-plugin）**（または **フォルダーを選ぶ**）からファイルを選ぶか、`.astarot-plugin` ファイルをページへ直接ドラッグ＆ドロップします。パッケージSHA-256、実行ファイルSHA-256、宣言ノード一覧、付属ファイル一覧を確認し、4つの同意項目にチェックを付けます。宣言した能力もそれぞれ確認してから **許可する** を押します。

## 5. 安全境界とワークフロー共有

- 利用者は設定の「プラグイン」ページでパッケージSHA-256（`.astarot-plugin` 導入時）、実行ファイルのSHA-256、宣言ノード一覧（機能種別と設定項目数つき）、付属ファイル一覧を確認したうえで登録時に1回だけ許可します。同意前には何もコピーしません。
- ワークフロー上でパラメーターの値を変えても再許可は求めません。
- 実行ファイル・ノード宣言・付属ファイルのいずれかを更新したときは（**パッケージで更新**・**フォルダーで更新**・同じプラグインIDの更新アーカイブのドロップのいずれも）、コピーを差し替える前に改めて同意を求めます。
- ワークフロー共有（`share.rs`）へ持ち出すのは有効な非秘密の `pluginParams` だけです。プラグインID・実行ファイル名・`requires.plugins`・ローカルの許可はPCの外へ出さず、取り込んだプラグインノードはオフで始まります。
