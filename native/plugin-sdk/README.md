# `astarot-plugin-sdk`

[日本語版](#astarot-plugin-sdk日本語版)

Rust SDK for authoring ASTAROT `protocol: 2` final-text transform (`text.final`) and output-sink (`text.sink`) plugins.

## What this crate provides

- Typed stdin/stdout JSON framing (`Request`, `PluginOutput`) enforcing ASTAROT's `MAX_FRAME_BYTES` (65,536-byte) contract on both input and output.
- Entrypoint helpers (`run_transform`, `run_sink`, `run_router`) and testable stream variants (`run_transform_io`, `run_sink_io`, `run_router_io`).
- Typed accessors for declared non-secret node parameters (`param_str`, `param_i64`, `param_f64`, `param_bool`).
- Safe relative path resolution and UTF-8 reading for bundled data files under `ASTAROT_PLUGIN_FILES_DIR` (`bundled_file_path`, `read_bundled_string`).

## Official samples and documentation

- Developer guide (manifest, packaging into `.astarot-plugin`, validation, and installation): [`docs/internals/plugin-development.md`](../../docs/internals/plugin-development.md)
- Single-node transform sample with bundled dictionary: [`docs/internals/plugin-templates/rust-prefix/`](../../docs/internals/plugin-templates/rust-prefix/src/main.rs)
- Multi-node transform + output-sink sample: [`docs/internals/plugin-templates/rust-multi-tools/`](../../docs/internals/plugin-templates/rust-multi-tools/src/main.rs)

## Running tests

```sh
cargo test -p astarot-plugin-sdk
cargo test --doc -p astarot-plugin-sdk
```

---

# `astarot-plugin-sdk`（日本語版）

ASTAROT の `protocol: 2` 確定文変換（`text.final`）および出力専用シンク（`text.sink`）プラグインを Rust で作成するための SDK です。

## このクレートが提供するもの

- ASTAROT の `MAX_FRAME_BYTES`（65,536 バイト）契約を入出力の両方で守る型つき標準入出力 JSON フレーミング（`Request`・`PluginOutput`）
- 実行入口ヘルパー（`run_transform`・`run_sink`・`run_router`）と単体試験しやすいストリーム版（`run_transform_io`・`run_sink_io`・`run_router_io`）
- 宣言した非秘密ノードパラメーターの型つき読み取り（`param_str`・`param_i64`・`param_f64`・`param_bool`）
- `ASTAROT_PLUGIN_FILES_DIR` 配下の付属ファイルを安全な相対パス検証つきで開くヘルパー（`bundled_file_path`・`read_bundled_string`）

## 公式サンプルと文書

- 開発ガイド（マニフェスト、`.astarot-plugin` への梱包、ローカル検証、導入手順）: [`docs/internals/plugin-development.md`](../../docs/internals/plugin-development.md#プラグイン開発ガイド日本語版)
- 付属辞書つき単一ノード変換サンプル: [`docs/internals/plugin-templates/rust-prefix/`](../../docs/internals/plugin-templates/rust-prefix/src/main.rs)
- 複数ノード（変換＋出力専用シンク）サンプル: [`docs/internals/plugin-templates/rust-multi-tools/`](../../docs/internals/plugin-templates/rust-multi-tools/src/main.rs)

## テストの実行

```sh
cargo test -p astarot-plugin-sdk
cargo test --doc -p astarot-plugin-sdk
```
