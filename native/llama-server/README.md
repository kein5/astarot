# astarot-llama-server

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
