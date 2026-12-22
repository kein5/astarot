# astarot-speech-server

[日本語版](#astarot-speech-server日本語版)

This Rust crate owns the processes of the bundled speech.cpp servers: two for TTS, one for ASR, and one more for ASR when there is a listening-only model. It starts, stops and restarts them and watches whether they are alive. It came from the Python backend's `src-python/models/speech_server/`, moved in issue #276.

The speech.cpp executable is still a separate process. This crate holds only the management layer and does no inference.

## Connection to the app

The core (`native/core`) inside `native/app` uses this crate to start and stop the bundled servers. The endpoints for the settings and the operations are in the core's `controller/speech.rs`.

## What replaces what in the Python version

| Python (`models/speech_server/`) | Rust |
|---|---|
| [`settings.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/settings.py) (`normalize_settings`, `start_options`) | `settings` |
| `bundled_binary` in [`runtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py) | `bundle::bundled_binary` |
| `parse_devices`, `preferred_gpu`, `resolve_device` and `list_gpus` in [`runtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py) | `devices` (`preferred_gpu` is in `native/server-runner` and can be used from here too) |
| `SpeechServer` in [`runtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py) | `server::SpeechServer` |
| `SpeechServers` in [`runtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py) | `servers::SpeechServers` |
| [`warmup.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/warmup.py) | `warmup` |
| [`low_latency.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/low_latency.py) | `standby::LowLatencyStandby` |
| (not in the Python version) | `builds` (chooses between the two Linux builds) |

The form of the settings file, the state names (`stopped`, `preparing`, `ready`, `stopping`, `failed`) and the error code strings are the same as in the Python version. The error codes are collected in `codes`.

## Differences from the Python version

- **Ownership on Linux**. The Python version put a helper program, `vrct-vc-worker`, in between and had it watch the pidfd of the thread that started it. The Rust version uses no helper program and sets `PR_SET_PDEATHSIG(SIGKILL)` on the child process. The signal arrives when the thread that started the child ends (each server has its own watching thread). The promise is the same: no server is left behind when the app ends abnormally.
- **Ownership on Windows** is the same. The child is created suspended, put into a job that ends it when the job is closed, and then resumed. The setting that lifts the power-saving speed limit is the same too.
- **Working with the monitor of the audio output**. The Python version registered the listening port of the TTS servers in `listener_monitors` directly. The Rust version tells the caller through `Hooks::on_listener`.
- **Reporting failures**. `Hooks::on_failure` corresponds to the Python version's `report_failure`. The sending of the usage event itself is not in this crate.
- **The noise for warming up**. Its length (6 seconds) and its level are the same, but the sequence of random numbers does not match the Python version. The result is thrown away, so this does not affect the behavior.
- **Low-latency standby**. The Python version first asked whether the model accepts `seed`. The Rust version does not ask. When a request with `seed` returns anything other than 200, the standby fails.

## How the bundled build is chosen

speech.cpp is bundled with the app and is not fetched at run time. Windows has only one build, the Vulkan build. Linux has two, the CPU build and the Vulkan build (item 5 under "Decisions needed" in `docs/records/core-integration.md`). When the bundle folders are passed to `server::Launch::bundles`, each folder is checked against its pinned hash at every start, and the end of the variant in `bundle.json` (`-cpu` or `-vulkan`) says which build it is. The name of the folder does not decide it.

| `device` in the settings | With two builds (Linux) | With one build (Windows) |
|---|---|---|
| `cpu` | The CPU build with `--device cpu` | That build with `--device cpu` |
| `gpu` | The Vulkan build, with the GPU chosen from `speech devices --json` | The same |
| `Vulkan0` and the like | The Vulkan build with that name | The same |
| `auto` | If `speech devices --json` of the Vulkan build works and there is a GPU usable for computing, the Vulkan build with that GPU. Without a GPU, the CPU build. If the list does not work (for example because `libvulkan.so.1` is missing), the CPU build, with `notice: speech_server_cpu_fallback` added to the state | As before (choose a GPU or leave it to speech.cpp) |

When `gpu` or the name of a GPU is chosen and the Vulkan build does not start, the start fails and does not move to the CPU build. When the Linux dynamic loader could not find `libvulkan.so.1`, the error code is `speech_server_vulkan_missing`. On Windows the CPU works even without `vulkan-1.dll`. When only the CPU build is present (in a development checkout, for example), it behaves the same as a package with only the CPU.

`builds::survey` returns what the settings screen shows. It takes the list of GPUs from the Vulkan build, and adds what the CPU runs on (`separate`, `shared`, `missing`) and whether the Vulkan build works (`ready`, `unavailable`, `missing`).

## The llama.cpp server (the LLM for translation)

`native/llama-server` (`astarot-llama-server`) owns llama.cpp's `llama-server`, which runs the LLM for translation (#1349). Both crates use the loopback communication (`http`), the environment for starting (`command`), the server's state (`State`) and the rules about devices (`devices`) of `native/server-runner` (`astarot-server-runner`) (#1478).

## Logs and data

The lines the server printed, the paths of models, text and audio go neither into the log nor into return values. Only these are read from the server's standard error: the line with the listening port, the two classes of failure `out_of_memory` and `device`, and that the Linux dynamic loader could not find `libvulkan.so.1`.

## Tests

```sh
cargo test --locked --manifest-path native/speech-server/Cargo.toml
# or
python tools/dev.py check --scope rust
```

The tests start a small executable that stands in for speech.cpp (`tests/fixture/fake_speech.rs`) and check the process from start to end. They use neither a model nor a GPU. The executable is not part of the app's build. `tests/builds.rs` puts copies of it in two bundle folders as on Linux and in one folder as on Windows, pins the hashes of the copies, and checks how the build is chosen and the switch to the CPU build.

A stop after which the process is still there when the wait is over (#1786) is not produced by putting load on the PC. `Launch::slow_end` makes the stand-in's process count as still there after the cleanup until the test releases it. With it, the tests check the path that later finds the process gone, and the path where that cannot be confirmed even after the limit (`Launch::end_check_limit`).

The tests that check with the real speech.cpp and a model are in `tests/real.rs`. A normal run does not run them and shows them as ignored. To run one, set the environment variables and pass `--ignored` and the test's name. It fails when a variable it needs is missing.

```sh
ASTAROT_SPEECHCPP_BUNDLE=<folder of build/speechcpp> \
ASTAROT_SPEECH_MODEL=<.gguf of a TTS model> \
ASTAROT_SPEECH_DEVICE=cpu \
cargo test --manifest-path native/speech-server/Cargo.toml --test real -- --ignored --nocapture the_real_server_starts
```

The environment variables that the stop checks on a GPU need (#1342) are at the top of `tests/real.rs`.

The check for #2006 needs only `ASTAROT_SPEECHCPP_BUNDLE`.

```sh
ASTAROT_SPEECHCPP_BUNDLE=<folder of build/speechcpp> \
cargo test --manifest-path native/speech-server/Cargo.toml --test real -- --ignored the_real_server_tells
```

This check makes the GGUF headers of files that speech.cpp refuses (a file for a later version, a model of a kind it does not run, a file cut off partway), and checks that the app reports each with a different code. The app reads the kind of refusal from the wording of speech.cpp's line, so run this check when you update speech.cpp. If the wording has changed, it fails here.

`the_real_bundle_is_admitted_and_lists_devices` in `tests/devices.rs` is an ignored test with the real speech.cpp too. It checks that the bundled folder is accepted as the pinned version and that the devices of this PC can be listed. It needs only `ASTAROT_SPEECHCPP_BUNDLE`.

```sh
ASTAROT_SPEECHCPP_BUNDLE=<folder of build/speechcpp> \
cargo test --manifest-path native/speech-server/Cargo.toml --test devices -- --ignored
```

---

# astarot-speech-server（日本語版）

同梱の speech.cpp サーバ（TTS用2つ、ASR用1つ、聞き取り専用モデルがあればASR用にもう1つ）のプロセスを所有する Rust クレートです。起動、停止、再起動、死活監視を受け持ちます。由来は Python のバックエンドの `src-python/models/speech_server/` で、Issue #276 で移しました。

speech.cpp の実行ファイルは従来どおり別プロセスです。このクレートが持つのは管理層だけで、推論はしません。

## アプリとの接続

`native/app`内の中核（`native/core`）がこのクレートを使って同梱サーバーを起動・停止します。設定と操作のエンドポイントは中核の `controller/speech.rs` にあります。

## Python 版との対応

| Python（`models/speech_server/`） | Rust |
|---|---|
| [`settings.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/settings.py)（`normalize_settings`、`start_options`） | `settings` |
| [`runtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py) の `bundled_binary` | `bundle::bundled_binary` |
| [`runtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py) の `parse_devices`、`preferred_gpu`、`resolve_device`、`list_gpus` | `devices`（`preferred_gpu` は `native/server-runner` にあり、ここからも使える） |
| [`runtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py) の `SpeechServer` | `server::SpeechServer` |
| [`runtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py) の `SpeechServers` | `servers::SpeechServers` |
| [`warmup.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/warmup.py) | `warmup` |
| [`low_latency.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/low_latency.py) | `standby::LowLatencyStandby` |
| （Python 版にはない） | `builds`（Linux の2つのビルドから選ぶ） |

設定ファイルの形、状態名（`stopped`、`preparing`、`ready`、`stopping`、`failed`）、エラーコードの文字列は Python 版と同じです。エラーコードは `codes` にまとめてあります。

## Python 版と違う点

- **Linux での所有の仕組み**。Python 版は補助プログラム `vrct-vc-worker` を挟み、起動したスレッドの pidfd を監視させていました。Rust 版は補助プログラムを使わず、子プロセスに `PR_SET_PDEATHSIG(SIGKILL)` を設定します。このシグナルは、子を起動したスレッド（サーバごとの監視スレッド）が終わったときに届きます。アプリが異常終了したときにサーバが残らない、という約束は同じです。
- **Windows での所有の仕組み**は同じです。子を停止状態で作り、閉じると終了するジョブに入れてから再開します。省電力による速度制限を外す指定も同じです。
- **音声出力の監視との連携**。Python 版は TTS 用サーバの待ち受けポートを `listener_monitors` に直接登録していました。Rust 版は `Hooks::on_listener` で呼び出し側に知らせます。
- **失敗の通知**。Python 版の `report_failure` に当たるものは `Hooks::on_failure` です。利用状況イベントへの送信そのものは、このクレートにはありません。
- **ウォームアップ用の雑音**。長さ（6秒）と大きさは同じですが、乱数の列は Python 版と一致しません。結果は捨てるので、動作には影響しません。
- **低遅延スタンバイ**。Python 版は、最初にモデルが `seed` を受け付けるかを問い合わせていました。Rust 版は問い合わせず、`seed` を付けた要求が 200 以外で返ったらスタンバイを失敗にします。

## 同梱のビルドの選び方

speech.cpp はアプリに同梱し、実行時には取得しません。Windows は Vulkan 版の1つだけを、Linux は CPU 版と Vulkan 版の2つを同梱します（`docs/records/core-integration.md` の「判断が要ること」の 5）。`server::Launch::bundles` に同梱のフォルダを渡すと、起動のたびに各フォルダを固定のハッシュで確かめ、`bundle.json` の variant の末尾（`-cpu`、`-vulkan`）でどちらのビルドかを決めます。フォルダの名前では決めません。

| 設定の `device` | 2つのビルドがあるとき（Linux） | 1つのビルドのとき（Windows） |
|---|---|---|
| `cpu` | CPU 版を `--device cpu` で | そのビルドを `--device cpu` で |
| `gpu` | Vulkan 版。`speech devices --json` で選んだ GPU | 同じ |
| `Vulkan0` など | Vulkan 版をその名前で | 同じ |
| `auto` | Vulkan 版の `speech devices --json` が動き、計算に使える GPU があれば Vulkan 版でその GPU。GPU がなければ CPU 版。一覧が動かなければ（`libvulkan.so.1` がないなど）CPU 版にして、状態に `notice: speech_server_cpu_fallback` を付ける | 今までどおり（GPU を選ぶか、speech.cpp に任せる） |

`gpu` や GPU の名前を選んでいて Vulkan 版が起動しないときは、CPU 版に移さず失敗にします。Linux の動的ローダーが `libvulkan.so.1` を見つけられなかったときのエラーコードは、`speech_server_vulkan_missing` です。Windows では `vulkan-1.dll` がなくても CPU で動きます。CPU 版だけがあるとき（開発の checkout など）は、CPU だけの配布物と同じに動きます。

`builds::survey` は設定の画面に出すものを返します。GPU の一覧は Vulkan 版から取り、CPU を何で動かすか（`separate`、`shared`、`missing`）と Vulkan 版が動くか（`ready`、`unavailable`、`missing`）を添えます。

## llama.cpp のサーバー（翻訳の LLM）

翻訳の LLM を動かす llama.cpp の `llama-server` は、`native/llama-server`（`astarot-llama-server`）が所有します（#1349）。ループバックの通信（`http`）、起動の環境（`command`）、サーバーの状態（`State`）、機器の決まり（`devices`）は、どちらのクレートも `native/server-runner`（`astarot-server-runner`）のものを使います（#1478）。

## ログとデータ

サーバが出力した行、モデルのパス、文章、音声は、ログにも戻り値にも入れません。サーバの標準エラー出力から読み取るのは、待ち受けポートの行と、`out_of_memory`・`device` の2種類の失敗分類と、Linux の動的ローダーが `libvulkan.so.1` を見つけられなかったことだけです。

## 試験

```sh
cargo test --locked --manifest-path native/speech-server/Cargo.toml
# または
python tools/dev.py check --scope rust
```

試験は、speech.cpp の代わりをする小さな実行ファイル（`tests/fixture/fake_speech.rs`）を実際に起動して、プロセスの起動から終了までを確かめます。モデルも GPU も使いません。この実行ファイルはアプリのビルドには含まれません。`tests/builds.rs` は、この実行ファイルの写しを Linux と同じ2つの同梱フォルダと Windows と同じ1つのフォルダに置き、写しのハッシュで固定して、ビルドの選び方と CPU 版への切り替えを確かめます。

停止の待ちのあとにもプロセスが残る停止（#1786）は、負荷をかけて作りません。`Launch::slow_end` で、試験が解くまで、代わりのサーバーのプロセスが後始末のあとも残っていることにします。それで、あとでなくなったのを見つける経路と、上限（`Launch::end_check_limit`）を過ぎても確かめられない経路を確かめます。

実物の speech.cpp とモデルで確かめる試験は `tests/real.rs` にあります。通常の実行では流さず、ignored と表示します。流すときは、環境変数を指定して、`--ignored` と試験の名前を渡します。必要な環境変数がなければ失敗します。

```sh
ASTAROT_SPEECHCPP_BUNDLE=<build/speechcpp のフォルダ> \
ASTAROT_SPEECH_MODEL=<TTS モデルの .gguf> \
ASTAROT_SPEECH_DEVICE=cpu \
cargo test --manifest-path native/speech-server/Cargo.toml --test real -- --ignored --nocapture the_real_server_starts
```

GPU で停止を確かめる試験（#1342）に要る環境変数は、`tests/real.rs` の冒頭にあります。

#2006 の確かめに要るのは `ASTAROT_SPEECHCPP_BUNDLE` だけです。

```sh
ASTAROT_SPEECHCPP_BUNDLE=<build/speechcpp のフォルダ> \
cargo test --manifest-path native/speech-server/Cargo.toml --test real -- --ignored the_real_server_tells
```

この確かめでは、speech.cpp が断るファイル（後の版が読むファイル、動かさない種類のモデル、途中で切れたファイル）の GGUF のヘッダーを試験の中で作り、アプリがそれぞれを別のコードで伝えることを確かめます。アプリは断りの種類を speech.cpp の行の言い回しから読むので、speech.cpp の版を上げたらこの確かめを流してください。言い回しが変わっていれば、ここで落ちます。

`tests/devices.rs` の `the_real_bundle_is_admitted_and_lists_devices` も、実物の speech.cpp で確かめる ignored の試験です。同梱のフォルダーが固定した版として受け入れられることと、この PC の機器を一覧にできることを確かめます。要るのは `ASTAROT_SPEECHCPP_BUNDLE` だけです。

```sh
ASTAROT_SPEECHCPP_BUNDLE=<build/speechcpp のフォルダ> \
cargo test --manifest-path native/speech-server/Cargo.toml --test devices -- --ignored
```
