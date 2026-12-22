# astarot-server-runner

[日本語版](#astarot-server-runner日本語版)

This Rust crate holds the parts shared by the server processes the app owns. Both the speech.cpp server (`native/speech-server`) and the llama.cpp server that runs the LLMs for translation (`native/llama-server`) use it. It was split from `native/speech-server` in #1478.

Because the two servers share these parts, they choose the same GPU and start in the same way.

## What is in it

| Part | Contents |
|---|---|
| `http` | An HTTP/1.1 client that sends only to the numeric loopback address (`127.0.0.1`). One deadline covers the connection, the headers and the body, and another thread can cancel the request. The body appears neither in the log nor in errors |
| `command`, `Environment` | The environment for starting the servers and the commands that list their devices. If the caller passes an environment, the process starts with that alone. Otherwise it starts with this process's environment (inside an AppImage, restored to the host's). Both add `NO_COLOR=1` and connect nothing to standard input |
| `State` | The state of a server (`stopped`, `preparing`, `ready`, `stopping`, `failed`). The names are the ones of the Python version |
| `devices` | The rules for devices: the GPU names the settings accept (`Vulkan0` to `Vulkan99`), the devices that cannot be used for computation (software rendering, and Vulkan on top of Direct3D 12), and the GPU that `auto` and `gpu` mean (of the discrete GPUs, the one with the most memory; of two equal ones, the one listed first) |

`native/speech-server` re-exports the parts that appear in its own API, `State`, `Environment` and the rules for devices, so that they can also be used from their earlier places (`server::State`, `devices`, `settings::is_named_gpu`).

## Tests

```sh
cargo test --locked --manifest-path native/server-runner/Cargo.toml
# or
python tools/dev.py check --scope rust
```

The client's tests check the limit on the body, the deadline and cancellation against a small server on the loopback. The rules for devices are checked with sample lines of `speech devices --json`. No server executable and no GPU are used.

---

# astarot-server-runner（日本語版）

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
