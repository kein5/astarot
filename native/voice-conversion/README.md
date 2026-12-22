# astarot-voice-conversion

[日本語版](#astarot-voice-conversion日本語版)

Direct voice and voice conversion for ASTAROT in Rust: one direct producer at a time
(the microphone passed through or converted), the owner of the RVC worker process
(`astarot-rvc-worker`, built from `native/rvc-runtime`), and the consent-gated setup of the
runtime that worker loads.

The backend core (`native/core`, `controller/voice`) uses it for `/run/start_direct_voice`,
`/run/stop_direct_voice`, `/get/data/direct_voice_state`, the speech that goes through a
running conversion (ADR-007) and `/get/data/vc_runtime_*`, `/run/*_vc_runtime_setup`.

## What replaces what

| Python | Rust | Notes |
|---|---|---|
| [`voice_conversion/direct_voice.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/direct_voice.py) | `src/direct.rs` | Same rules: one producer, generations that refuse a late start, a failed backend stops the request, never a fallback to the original voice. |
| [`voice_conversion/protocol.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/protocol.py) | `src/protocol.rs` | The "VVC1" pipe contract, the same checks of the `ready`, `failed`, `input` and `output` packets. Only the RVC worker's `ready` is taken: Seed-VC's, which said neither where it converts nor its delay, ended with Python. |
| [`voice_conversion/process.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/process.py), [`rvc_process.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/rvc_process.py) | `src/process.rs`, `src/worker.rs` | Capture in blocks of the start's `block_ms` (from the Advanced setting `RVC_BLOCK_MS`; by default the RVC worker chooses and says so in `ready`; Python's were 80 ms), the worker's checked answer to the output, late blocks dropped on a device route, speech in place of the microphone, the monitor. |
| [`voice_conversion/isolated.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/isolated.py), [`router_worker.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/router_worker.py), [`router_protocol.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/router_protocol.py) | — | Python ran the owner in a router process of its own, away from its garbage collector and global lock. Here it runs on a thread of the app; the worker is still a process. |
| [`voice_conversion/runtime_setup.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/runtime_setup.py) (the `native` kind) | `src/runtime.rs`, `src/archive.rs` | The same pinned files, sizes, hashes, steps, resume and version text (a runtime the Python setup installed stays installed). |
| [`voice_conversion/runtime_setup.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/runtime_setup.py) (Seed-VC), [`seed_process.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/seed_process.py) | — | Seed-VC needs Python and ends with it. |
| [`models/owned_child.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/owned_child.py), the `rvc-native` mode of `vrct-vc-worker` | `astarot_ops::process::OwnedChild` (`native/ops/src/process.rs`, shared with the other crates since #1348) | Windows: a kill-on-close job. Linux: the kernel ends the worker when the owning thread ends (`PR_SET_PDEATHSIG`), which the helper did before. |

## Differences from the Python implementation

- **No router process.** Mute, the direct-voice suppression and speech reach the owner by
  direct calls instead of control frames on a pipe.
- **Linux capture.** The core opens the managed voice-conversion input through PipeWire.
  On Windows it opens the selected input device.
- **Archives.** Zip files are read with a small reader of their own (stored and deflate,
  ZIP64 sizes), gzip tars with the `tar` crate. Only the named regular files are taken.

## Tests

```sh
cargo test --locked --manifest-path native/voice-conversion/Cargo.toml
cargo clippy --locked --manifest-path native/voice-conversion/Cargo.toml --all-targets
```

The unit tests cover the pipe contract, the archive reader, the setup's pinned versions and the
session's rules for blocks, the playback token and the monitor. The integration tests run the
stand-in worker (`fake-rvc-worker-vc`, built from `native/test-fakes/tests/fixture/`) with the
stand-ins of `native/test-fakes`: `tests/worker.rs` the pipe and the voice audition,
`tests/session.rs` conversion sessions on a route in memory, and `tests/runtime_setup.rs` the
runtime setup from consent to receipt with downloads served from memory. The core's
`tests/voice.rs` drives the owner, direct voice and the setup through the UI's connection, with
the same stand-ins.

---

# astarot-voice-conversion（日本語版）

ASTAROTの直接音声と声質変換のRustのクレートです。一度に1つだけの直接音声の出どころ（マイクをそのまま通すか、変換する）、RVCのワーカーのプロセス（`native/rvc-runtime`からビルドする`astarot-rvc-worker`）の持ち主、そのワーカーが読み込む実行環境の、同意を得てから行う準備を受け持ちます。

バックエンドの中核（`native/core`、`controller/voice`）が、`/run/start_direct_voice`、`/run/stop_direct_voice`、`/get/data/direct_voice_state`、動いている変換を通す読み上げ（ADR-007）、`/get/data/vc_runtime_*`、`/run/*_vc_runtime_setup`に使います。

## 置き換えの対応

| Python | Rust | 補足 |
|---|---|---|
| [`voice_conversion/direct_voice.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/direct_voice.py) | `src/direct.rs` | 規則は同じ。出どころは1つで、遅れて来た開始は世代の番号で断る。バックエンドが失敗したら要求を止め、元の声には決して切り替えない。 |
| [`voice_conversion/protocol.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/protocol.py) | `src/protocol.rs` | 「VVC1」のパイプの契約と、`ready`、`failed`、`input`、`output`のパケットの同じ検査。`ready`はRVCのワーカーのものだけを受け取る。変換する場所も遅れも示さなかったSeed-VCのものは、Pythonと一緒になくなった。 |
| [`voice_conversion/process.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/process.py)、[`rvc_process.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/rvc_process.py) | `src/process.rs`、`src/worker.rs` | 開始のときの`block_ms`のブロックで録音する（詳細設定の`RVC_BLOCK_MS`から。既定ではRVCのワーカーが選んで`ready`で知らせる。Pythonでは80 msだった）。ワーカーの答えを検査して出力に渡し、デバイスの経路では遅れたブロックを捨てる。マイクの代わりの読み上げと、モニターも受け持つ。 |
| [`voice_conversion/isolated.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/isolated.py)、[`router_worker.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/router_worker.py)、[`router_protocol.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/router_protocol.py) | — | Pythonは、ガベージコレクターとグローバルなロックから離すために、持ち主を専用のrouterのプロセスで動かしていた。ここではアプリのスレッドで動く。ワーカーは今もプロセスである。 |
| [`voice_conversion/runtime_setup.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/runtime_setup.py)（`native`の種類） | `src/runtime.rs`、`src/archive.rs` | 固定したファイル、大きさ、ハッシュ、手順、再開、版の文字列は同じ（Pythonの準備が入れた実行環境は、そのまま入っていることになる）。 |
| [`voice_conversion/runtime_setup.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/runtime_setup.py)（Seed-VC）、[`seed_process.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/seed_process.py) | — | Seed-VCはPythonが要るので、Pythonと一緒になくなった。 |
| [`models/owned_child.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/owned_child.py)、`vrct-vc-worker`の`rvc-native`のモード | `astarot_ops::process::OwnedChild`（`native/ops/src/process.rs`。#1348からほかのクレートと共有） | Windowsでは、閉じると終了するジョブに入れる。Linuxでは、所有するスレッドが終わるとカーネルがワーカーを終わらせる（`PR_SET_PDEATHSIG`）。以前は補助プログラムがしていた。 |

## Pythonの実装との違い

- **routerのプロセスはない**。ミュート、直接音声の抑止、読み上げは、パイプの制御のフレームではなく直接の呼び出しで持ち主に届きます。
- **Linuxの録音**。中核は、管理された声質変換の入力をPipeWireで開きます。Windowsでは、選ばれた入力デバイスを開きます。
- **アーカイブ**。zipは専用の小さな読み取り（無圧縮とdeflate、ZIP64の大きさ）で、gzipのtarは`tar`クレートで読みます。指定した通常のファイルだけを取り出します。

## 試験

```sh
cargo test --locked --manifest-path native/voice-conversion/Cargo.toml
cargo clippy --locked --manifest-path native/voice-conversion/Cargo.toml --all-targets
```

単体の試験は、パイプの契約、アーカイブの読み取り、準備の固定した版、ブロックについてのセッションの規則、再生のトークン、モニターを確かめます。結合の試験は、代役のワーカー（`native/test-fakes/tests/fixture/`からビルドする`fake-rvc-worker-vc`）を`native/test-fakes`の代役と一緒に動かします。`tests/worker.rs`はパイプと声の試聴を、`tests/session.rs`はメモリの中の経路での変換のセッションを、`tests/runtime_setup.rs`はメモリから渡すダウンロードを使って、同意から受領の記録までの実行環境の準備を確かめます。中核の`tests/voice.rs`は、同じ代役を使い、UIの接続を通して持ち主、直接音声、準備を動かします。
