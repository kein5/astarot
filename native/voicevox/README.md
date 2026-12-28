# astarot-voicevox

[日本語版](#astarot-voicevox日本語版)

In-app VOICEVOX CORE for ASTAROT (ADR-019): `astarot-voicevox-worker`, the process that loads the official C API of `voicevox_core` 0.17.1, and the pipe contract it speaks with the app.

The app ships the worker only. It loads three things from a runtime folder that the user sets up after consent, and one voice model (VVM) that the user downloads after consent:

- the C API (`voicevox_core.dll`, `libvoicevox_core.so`; MIT),
- the ONNX Runtime built for VOICEVOX (`voicevox_onnxruntime` 1.17.3; the CPU build on Linux, the DirectML build on Windows; under its own terms),
- the Open JTalk system dictionary (BSD-3-Clause).

VOICEVOX's ONNX Runtime is a build of its own and cannot share a process with the app's ONNX Runtime 1.31.0, so the worker is a child process. It never reaches the network, and nothing it writes holds a text, audio or a path beyond the fixed codes of `protocol::codes`.

## What is in it

The worker treats a missing or empty library or dictionary file as an incomplete runtime. It checks both libraries and all eight dictionary files before loading them.

| Part | What |
|---|---|
| `src/protocol.rs` | The "VVX1" packets on the worker's standard input and output: requests (`speak`, `cancel`, `quit`) and events (`ready`, `failed`, `audio`, `end`, `error`, `measured`, `checked`) |
| `src/files.rs` | The files of a runtime folder: everything flat in `lib/` (the two libraries, the dictionary, the license texts), and the worker's file name |
| `src/synthesis.rs` | The request loop behind a `Synthesizer` trait: synthesis in parts (28 frames, about 0.3 s, at a time) or by whole sentences, cancelling between parts, and the measurement of how fast parts render |
| `src/bin/voicevox_worker.rs` | The worker (`--features worker`): the C API bound with `libloading`, and its three modes |

## The worker

A worker option such as `--check` cannot serve as the path after `--runtime` or `--model`. Use `./--check` for a file with that name. An out-of-range JSON number such as `1e999` invalidates all model metadata, even in an unused field.

```text
astarot-voicevox-worker --runtime <dir> --model <vvm> --device cpu|gpu [--threads N] [--synthesis parts|whole]
astarot-voicevox-worker --measure --runtime <dir> --model <vvm> --device cpu|gpu [--threads N] [--style ID]
astarot-voicevox-worker --check --runtime <dir> --device cpu|gpu [--threads N]
```

- **Reading aloud** (no mode): writes `ready` with the characters and talk styles of the loaded model, then answers requests until a `quit` or the end of its input.
- **`--measure`**: renders parts of a fixed text after one warm-up part, writes `measured` (the audio and the time it took) and ends. The app runs it in a process of its own and passes `--synthesis whole` to the worker that reads aloud only when parts cannot keep up with playback. A whole sentence is never synthesized in a process that reads in parts: on DirectML, one whole-sentence synthesis made later parts in the same process about five times slower (Issue #1061, 2026-11-29).
- **`--check`**: loads the libraries and starts a synthesizer on the device, writes `checked` and ends: the last step of the runtime setup. It exits with 3 when the GPU route cannot start but the CPU can.

`--threads` defaults to 4 on the GPU route and 8 on the CPU route (decided 2026-11-29). 0, VOICEVOX's automatic choice, is refused: on a PC with 16 cores it started 125 threads and broke up playback.

On Windows the worker limits where the C API's own library loads look: the runtime's `lib/` and System32. The DirectML build of ONNX Runtime then takes the `DirectML.dll` of the operating system, and no library beside the app is loaded in its place.

## Contract

Request and event writers check the same fields as readers before writing any bytes. IDs must be below 2^53. Each time in `measured` must be below 2^40 ms and `first_part_ms` must not exceed `elapsed_ms`. An overflowing JSON number such as `1e999` invalidates the entire packet even in an unused field.

A packet is `b"VVX1"`, the length of a JSON header as a little-endian u32, the header (at most 64 KiB), then `pcm_bytes` of 24 kHz mono s16le audio (at most 2 s per packet).

- `speak` has an id larger than the one before, a style id, the text (at most 4,000 characters) and the four Scale values of the AudioQuery (speed, volume, pitch, intonation, in the ranges of VOICEVOX's sliders). The worker answers with `audio` packets and one `end`, or with one `error` (`voicevox_style_missing`, `voicevox_text_invalid`, `voicevox_synthesis_failed`).
- `cancel` ends every request up to its id: the one being synthesized stops at its next part (`end` with `cancelled: true`), and the queued ones end without audio. A whole sentence cannot be stopped midway by the C API; it ends without its audio.
- `quit` stops the request being synthesized at its next part and ends the worker. When the input closes, the worker finishes what was asked for and ends.
- A start that fails writes `failed` with one of `voicevox_runtime_incomplete`, `voicevox_library_failed`, `voicevox_onnxruntime_failed`, `voicevox_dictionary_failed`, `voicevox_gpu_unavailable`, `voicevox_synthesizer_failed`, `voicevox_model_failed` or `voicevox_arguments_invalid`.

The AudioQuery keeps everything VOICEVOX wrote except the output rate and channels (24 kHz mono) and the Scale fields set away from their defaults. The silence before the speech stays; the app drops the near-silence before the first sound, as it does for speech.cpp.

## Tests

```sh
cargo test --locked --manifest-path native/voicevox/Cargo.toml
cargo test --locked --manifest-path native/voicevox/Cargo.toml --features worker --bin astarot-voicevox-worker
```

`tests/real_runtime.rs` runs the worker with the official files on the PC that runs it. They are never part of the repository or CI, so the tests are ignored by default:

```sh
ASTAROT_VOICEVOX_RUNTIME=<folder with lib/> ASTAROT_VOICEVOX_MODEL=<0.vvm> \
  cargo test --manifest-path native/voicevox/Cargo.toml --features worker --test real_runtime -- --ignored
```

Set `ASTAROT_VOICEVOX_DEVICE=gpu` to try the GPU route (Windows, with the DirectML build).

## Building

`python tools/build_voicevox_worker.py` (`mise run build:voicevox-worker`) builds the worker into `build/` with the `release-lto` profile. The release builds (`tools/build.bat`, `tools/build_linux.py`) run it, and `tools/app_resources.py` stages it in `_internal/build/`.

---

# astarot-voicevox（日本語版）

ASTAROTのアプリ内のVOICEVOX CORE（ADR-019）です。`voicevox_core` 0.17.1の公式のC APIを読み込むプロセス`astarot-voicevox-worker`と、アプリとの間のパイプの契約からなります。

アプリに同梱するのはワーカーだけです。ワーカーは、利用者が同意してから準備する実行環境のフォルダーから次の3つを、利用者が同意してから取得する音声モデル（VVM）を1つ読み込みます。

- C API（`voicevox_core.dll`、`libvoicevox_core.so`。MIT）
- VOICEVOX用にビルドされたONNX Runtime（`voicevox_onnxruntime` 1.17.3。LinuxはCPU版、WindowsはDirectML版。独自の利用規約）
- Open JTalkのシステム辞書（BSD-3-Clause）

VOICEVOXのONNX Runtimeは独自のビルドで、アプリのONNX Runtime 1.31.0と同じプロセスには入れられません。そのため、ワーカーは子プロセスです。ネットワークには一切つながりません。書き出すものには、`protocol::codes`の固定のコードのほかに、文章、音声、パスを入れません。

## 中身

ワーカーは起動前にライブラリ2個と辞書ファイル8個を確認します。1つでも欠けているか0バイトなら、実行環境が不完全と判断します。

| 部分 | 内容 |
|---|---|
| `src/protocol.rs` | ワーカーの標準入力と標準出力でやり取りする「VVX1」のパケット。要求（`speak`、`cancel`、`quit`）とイベント（`ready`、`failed`、`audio`、`end`、`error`、`measured`、`checked`） |
| `src/files.rs` | 実行環境のフォルダーのファイル。`lib/`の直下にすべて（2つのライブラリ、辞書、ライセンスの文）を置く。ワーカーのファイル名もここにある |
| `src/synthesis.rs` | `Synthesizer`トレイトの裏の要求のループ。区切りごと（28フレーム、約0.3秒ずつ）か文ごとの合成、区切りの間での取り消し、区切りを作る速さの計測 |
| `src/bin/voicevox_worker.rs` | ワーカー（`--features worker`）。`libloading`でつないだC APIと、3つのモード |

## ワーカー

`--runtime` と `--model` のパスに `--check` などのオプション名は指定できません。同名のファイルには `./--check` と指定します。モデルのメタデータに `1e999` などの範囲外の数値があると、未使用の項目でもメタデータ全体を拒否します。

```text
astarot-voicevox-worker --runtime <dir> --model <vvm> --device cpu|gpu [--threads N] [--synthesis parts|whole]
astarot-voicevox-worker --measure --runtime <dir> --model <vvm> --device cpu|gpu [--threads N] [--style ID]
astarot-voicevox-worker --check --runtime <dir> --device cpu|gpu [--threads N]
```

- **読み上げ**（モードの指定なし）: 読み込んだモデルのキャラクターとトークのスタイルを入れた`ready`を書き、`quit`か入力の終わりまで要求に答えます。
- **`--measure`**: 準備の区切りを1つ作ったあと、決まった文の区切りを作り、`measured`（音声の長さとかかった時間）を書いて終わります。アプリはこれを専用のプロセスで動かし、区切りごとの合成が再生に追いつかないときだけ、読み上げるワーカーに`--synthesis whole`を渡します。区切りで読むプロセスでは、文を丸ごと合成することはありません。DirectMLでは、文を丸ごと1回合成すると、同じプロセスのあとの区切りが約5倍遅くなったためです（Issue #1061、2026-11-29）。
- **`--check`**: ライブラリを読み込み、指定のデバイスで合成器を始め、`checked`を書いて終わります。実行環境の準備の最後の段階です。GPUの経路が始められず、CPUなら始められるときは、終了コードが3になります。

`--threads`の既定は、GPUの経路では4、CPUの経路では8です（2026-11-29に決定）。VOICEVOXの自動の選択である0は断ります。16コアのPCでは125個のスレッドが始まり、再生が途切れたためです。

Windowsでは、C API自身がライブラリを読み込む場所を、実行環境の`lib/`とSystem32に限ります。これで、DirectML版のONNX RuntimeはOSの`DirectML.dll`を使い、アプリの隣にあるライブラリが代わりに読み込まれることはありません。

## 契約

要求と通知の送信側は書き込み前に受信側と同じ項目を検査します。要求IDは2の53乗未満です。`measured` の各時間は2の40乗ミリ秒未満で、`first_part_ms` は `elapsed_ms` 以下です。未使用の項目でも `1e999` などの範囲外の数値があるとパケット全体を拒否します。

パケットは、`b"VVX1"`、JSONのヘッダーの長さ（リトルエンディアンのu32）、ヘッダー（最大64 KiB）、`pcm_bytes`バイトの24 kHzモノラルのs16leの音声（1パケット最大2秒）の順です。

- `speak`は、前のものより大きいid、スタイルのid、文章（最大4,000字）、AudioQueryの4つのScaleの値（話速、音量、音高、抑揚。範囲はVOICEVOXのスライダーと同じ）を持ちます。ワーカーは、`audio`のパケットと1つの`end`か、1つの`error`（`voicevox_style_missing`、`voicevox_text_invalid`、`voicevox_synthesis_failed`）で答えます。
- `cancel`は、そのidまでの要求をすべて終わらせます。合成中のものは次の区切りで止まり（`cancelled: true`の`end`）、待っているものは音声なしで終わります。C APIは文を丸ごと合成している途中では止められないので、その文は音声なしで終わります。
- `quit`は、合成中の要求を次の区切りで止め、ワーカーを終わらせます。入力が閉じたときは、ワーカーは頼まれたことを済ませてから終わります。
- 開始に失敗すると、`voicevox_runtime_incomplete`、`voicevox_library_failed`、`voicevox_onnxruntime_failed`、`voicevox_dictionary_failed`、`voicevox_gpu_unavailable`、`voicevox_synthesizer_failed`、`voicevox_model_failed`、`voicevox_arguments_invalid`のどれかを入れた`failed`を書きます。

AudioQueryは、出力の周波数とチャンネル（24 kHzのモノラル）と、既定から変えたScaleの欄のほかは、VOICEVOXが書いたままにします。声の前の無音も残ります。最初の音までのほとんど無音の部分は、speech.cppのときと同じくアプリが落とします。

## 試験

```sh
cargo test --locked --manifest-path native/voicevox/Cargo.toml
cargo test --locked --manifest-path native/voicevox/Cargo.toml --features worker --bin astarot-voicevox-worker
```

`tests/real_runtime.rs`は、実行するPCにある公式のファイルでワーカーを動かします。そのファイルはリポジトリにもCIにも入れないので、この試験は既定では無視されます。

```sh
ASTAROT_VOICEVOX_RUNTIME=<lib/ のあるフォルダー> ASTAROT_VOICEVOX_MODEL=<0.vvm> \
  cargo test --manifest-path native/voicevox/Cargo.toml --features worker --test real_runtime -- --ignored
```

GPUの経路を試すときは、`ASTAROT_VOICEVOX_DEVICE=gpu`を指定します（Windows、DirectML版）。

## ビルド

`python tools/build_voicevox_worker.py`（`mise run build:voicevox-worker`）は、`release-lto`のプロファイルでワーカーを`build/`にビルドします。配布用のビルド（`tools/build.bat`、`tools/build_linux.py`）がこれを実行し、`tools/app_resources.py`が`_internal/build/`に置きます。
