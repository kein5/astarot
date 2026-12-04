# astarot-server-runner

アプリが所有するサーバーのプロセスが共通に使う部品の Rust クレートです。speech.cpp のサーバー（`native/speech-server`）と、翻訳の LLM を動かす llama.cpp のサーバー（`native/llama-server`）の両方が使います。#1478 で `native/speech-server` から分けました。

2つのサーバーが同じ GPU を選び、同じように起動するのは、この部品を共有しているからです。

## 持っているもの

| 部品 | 中身 |
|---|---|
| `http` | 数値のループバックのアドレス（`127.0.0.1`）だけに送る HTTP/1.1 のクライアント。接続、ヘッダー、本文に1つの締め切りをかけ、別のスレッドから取り消せる。本文はログにもエラーにも入れない |
| `command`、`Environment` | サーバーと、その機器の一覧を出すコマンドを起動するときの環境。渡された環境があればそれだけで起動し、なければこのプロセスの環境で起動する（AppImage の中ではホストの環境に戻す）。どちらも `NO_COLOR=1` を付け、標準入力には何もつながない |
| `State` | サーバーの状態（`stopped`、`preparing`、`ready`、`stopping`、`failed`）。名前は Python 版と同じ |
| `devices` | 機器の決まり。設定に書ける GPU の名前（`Vulkan0`〜`Vulkan99`）、計算に使えない機器（ソフトウェアの描画と、Direct3D 12 の上の Vulkan）、`auto` と `gpu` が指す GPU（独立した GPU のうちメモリが最も多いもの。同じなら先に並ぶもの） |

`native/speech-server` は、このうち自分の API に出てくる `State`、`Environment` と機器の決まりを、これまでの場所（`server::State`、`devices`、`settings::is_named_gpu`）からも使えるように公開しています。

## 試験

```sh
cargo test --locked --manifest-path native/server-runner/Cargo.toml
# または
python tools/dev.py check --scope rust
```

クライアントの試験は、ループバックの小さなサーバーを相手に、本文の上限、締め切り、取り消しを確かめます。機器の決まりは `speech devices --json` の行の例で確かめます。実行ファイルも GPU も使いません。
