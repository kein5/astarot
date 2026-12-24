# astarot-llama-server

[日本語版](#astarot-llama-server日本語版)

This Rust crate owns the process of llama.cpp's `llama-server`, which runs the LLMs used for translation. It starts the server, stops it and watches that it is alive. It was split from `native/speech-server` in #1349. The speech.cpp server and its profiles are in `native/speech-server`. The loopback communication, the startup environment, the server states and the rules for devices are the same as for the speech.cpp server, and they come from `native/server-runner` (`astarot-server-runner`, #1478).

## The llama.cpp server (LLMs for translation)

This crate owns llama.cpp's `llama-server`, which runs translation LLMs such as TranslateGemma, in the same way as the speech.cpp server (ADR-015). The executable is not bundled. The app downloads a pinned release after the user agrees (`runtime.rs` in `native/voice-conversion`).

- The server starts with `--host 127.0.0.1 --port 0`. The crate reads the port from the line `listening on http://127.0.0.1:<port>` that the server prints, then waits until `/health` returns `{"status":"ok"}`. It keeps waiting through the 503 answers the server gives while it loads the model.
- Each start makes a new API key and passes it in the environment variable `LLAMA_API_KEY`. The key never appears on the command line. Everything except `/health` answers only with this key. `--no-webui` turns the web page off.
- Each sentence is translated on its own, so `--cache-ram 0` turns the prompt cache off. By default, llama.cpp uses up to 8 GiB of RAM for it. In a measurement, the memory of the process grew to about 11 GB over 800 sentences.
- Devices are named with the same words as for the speech.cpp server (`cpu`, `auto`, `gpu`, `Vulkan1` and so on). For `auto` and `gpu`, the crate takes the GPU that speech.cpp chooses (of the discrete GPUs, the one with the most memory) and looks for it by name and description in the list from llama.cpp's `--list-devices`. The two programs may number the GPU differently and still get the same one.
- A failure is reported only as a fixed code, for example when the model cannot be read (`llama_server_model_invalid`), when memory runs out, when the start times out or when the server exits. The lines the server prints, the model's path, the key and the text appear neither in the log nor in return values.

The tests in `tests/llama.rs` start `tests/fixture/fake_llama.rs`, a real process that stands in for llama.cpp. They use neither a model nor a GPU.

## Tests

```sh
cargo test --locked --manifest-path native/llama-server/Cargo.toml
# or
python tools/dev.py check --scope rust
```

---

# astarot-llama-server（日本語版）

翻訳の LLM を動かす llama.cpp の `llama-server` のプロセスを所有する Rust クレートです。起動、停止、死活監視を受け持ちます。#1349 で `native/speech-server` から分けました。speech.cpp のサーバーとそのプロファイルは `native/speech-server` にあります。ループバックの通信、起動の環境、サーバーの状態、機器の決まりは、speech.cpp のサーバーと同じものを `native/server-runner`（`astarot-server-runner`）から使います（#1478）。

## llama.cpp のサーバー（翻訳の LLM）

このクレートは、TranslateGemma のような翻訳の LLM を動かす llama.cpp の `llama-server` を、speech.cpp のサーバーと同じ形で所有します（ADR-015）。実行ファイルは同梱せず、利用者が同意したあとで固定のリリースを取得します（`native/voice-conversion` の `runtime.rs`）。

- 起動は `--host 127.0.0.1 --port 0` で、サーバーが出す `listening on http://127.0.0.1:<port>` の行からポートを読みます。`/health` が `{"status":"ok"}` を返すまで待ちます。読み込み中の 503 は待ちます。
- 起動ごとに API キーを作り、環境変数 `LLAMA_API_KEY` で渡します。コマンドラインには出しません。`/health` 以外はこのキーがないと答えません。Web の画面は `--no-webui` で止めます。
- 翻訳は1文ずつ独立しているので、プロンプトのキャッシュは `--cache-ram 0` で切ります。llama.cpp の既定では RAM を最大 8 GiB まで使い、計測では 800 文でプロセスのメモリが約 11 GB まで増えました。
- 機器の指定は speech.cpp のサーバーと同じ言葉です（`cpu`、`auto`、`gpu`、`Vulkan1` など）。`auto` と `gpu` は speech.cpp が選ぶ GPU（独立した GPU のうちメモリが最も多いもの）を、llama.cpp の `--list-devices` の一覧で名前と説明から探します。2つの番号が違っても同じ GPU になります。
- 失敗はモデルを読めない（`llama_server_model_invalid`）、メモリ不足、起動の時間切れ、終了などの固定のコードだけで知らせます。サーバーが出した行、モデルのパス、キー、文章はログにも戻り値にも入れません。

試験は `tests/llama.rs` が、llama.cpp の代わりをする `tests/fixture/fake_llama.rs` を実際に起動して確かめます。モデルも GPU も使いません。

## 試験

```sh
cargo test --locked --manifest-path native/llama-server/Cargo.toml
# または
python tools/dev.py check --scope rust
```
