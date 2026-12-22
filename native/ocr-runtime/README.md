# astarot-ocr-runtime

[日本語版](#astarot-ocr-runtime日本語版)

Chat-bubble OCR and VRChat frame capture in Rust (issue #281): a port of
`src-python/models/ocr` (about 3,600 lines). Recognition runs PP-OCR on ONNX Runtime
through `ort`, with RapidOCR's pre- and post-processing reproduced exactly.

The backend core (`native/core`, `controller::ocr`) runs it in the application process
and handles chat reading requests, startup checks, status and settings for a running
pipeline. Read lines go to the core's message pipeline.

ONNX Runtime is linked in one of two ways, chosen by a feature:

- `download-binaries` (default): `ort`'s prebuilt ONNX Runtime 1.31.0, fetched at build
  time and linked statically. This crate's tests and `ocr-read` use it. On Windows the
  build links `DirectML.dll`, which is copied next to the binaries.
- `load-dynamic`: the library is loaded when the engine is first used, from
  `ORT_DYLIB_PATH`, else the library the application ships (`_internal/onnxruntime`), else
  `onnxruntime.dll` / `libonnxruntime.so` by name. A missing library is an error value
  (`engine::is_available()` is false), not a panic. The core uses this.

Either way the library and the process's one environment come from `native/onnx-runtime`
(`astarot-onnx-runtime`), which the local translation (`native/translate-onnx`) and the RVC
worker use too: `ort` keeps the first library a process loads and allows one environment per
process. The binaries stop ONNX Runtime's usage reports first thing
(`astarot_onnx_runtime::disable_telemetry_for_process`).

## What it does

| Python | Rust | Notes |
|---|---|---|
| [`ocr_engine_rapidocr.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_engine_rapidocr.py) + RapidOCR 3.9.2 | `engine.rs`, `det.rs`, `rec.rs`, `unclip.rs`, `numeric.rs` | Size bounds and vertical padding, DB detection and its post-processing, the perspective crop, batched CTC recognition, score rounding, Arabic display order (with brackets mirrored, as python-bidi's `bidi.algorithm` gives it), final filtering, `readtext_bgr_or_raise`. |
| OpenCV 4.10 calls RapidOCR makes | `cv/` | Bilinear and area resizing, contour tracing, convex hull, minimum-area rectangle, polygon filling, perspective warp with bicubic weights, 2×2 dilation, masked mean. Same arithmetic as `opencv-python-headless` 4.10.0.84. |
| [`ocr_models.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_models.py), [`ocr_languages.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_languages.py) | `models.rs`, `languages.rs` | Catalog pins (checked against [`catalog.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/catalog.py); now `native/core/tests/downloads.rs` checks them against the model download catalog), size and SHA-256 checks, the character list read from `inference.yml` as PyYAML reads the pinned files. |
| [`ocr_detection.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_detection.py) | `detection.rs` | Reading regions per view, line grouping, block bounds, the chatbox style check. |
| [`ocr_bubble_detector.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_bubble_detector.py), [`ocr_chatbox_detector.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_chatbox_detector.py) | `chatbox.rs` | ASTAROT's own detector only (the verified download's file name; the upstream detector is never loaded). |
| [`ocr_pipeline.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_pipeline.py), [`ocr_failure.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_failure.py) | `pipeline.rs`, `text.rs`, `failure.rs`, `priority.rs` | The tick, recognition reuse, deduplication, merging lines into a message, retries and backoff, settings while running, start checks with the `OCR_DISABLED_*` reasons, thread priority on Windows. |
| `ocr_capture*.py`, [`process_check.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/process_check.py) | `capture/` | The facade (headset view while SteamVR runs, else the desktop window), PrintWindow (Windows), X11/XWayland (Linux), the ScreenCast portal's frame file (Linux), the OpenVR mirror (D3D11 on Windows, OpenGL on Linux), blank frames, the start probe. |

`ocr-read` reads PNG pictures and writes boxes, texts and scores to a JSON file; the
terminal only gets counts and timings. Nothing in the crate logs recognised text or
pixels; `Debug` output of words, messages and pictures shows sizes only.

### Where it differs from the Python implementation on purpose

- X11 is spoken directly (`x11rb`) instead of through `libX11` with ctypes. A vanished
  window or a lost server is an error value; there is no Xlib error handler that could
  exit the process.
- The OpenVR client library is loaded at run time, from where `astarot-openvr-client` looks
  for it for the whole process: `ASTAROT_OPENVR_API` (or its legacy name `VRCT_OPENVR_API`),
  else `openvr_api.dll` / `libopenvr_api.so` beside the executable, else the library the app
  ships (`_internal/openvr`), else by name. The check before reading loads it once and keeps
  it (#1347). The interface versions are those of pyopenvr 2.12.1401 (`IVRCompositor_029`,
  `IVRSystem_023`). Their functions are called by position; each position is declared
  with its function's name (`astarot_openvr_client::fn_table!`) and checked against
  pyopenvr's tables (`native/openvr-client/tests/data/pyopenvr_fn_tables.json`).
- On Linux the mirror's OpenGL context comes from EGL (an offscreen pbuffer) instead of
  a hidden GLFW window.
- The derived keys file (`downloaded_models/.ocr-keys/`) is not written; the character
  list is read from `inference.yml` directly.
- The thread count uses the CPUs available to the process (`available_parallelism`)
  where Python used `os.cpu_count()`; both give "half the cores, at most four".
- Text keys use Unicode case folding (`caseless`) where Python hashed `str.casefold()`.

## Verification

Run `cargo test -- --include-ignored` for the full reference suite. The default run keeps the committed samples and reports tests that require external data as ignored.

Part of the recorded cases is in the repository, so CI checks them too: `tests/data/cv/`
holds 180 of the 2,962 cases of the image operations and the box offset, with their
positions in the recorded set. They were chosen so that they run every line that the whole
set runs. `tests/cv_conformance.rs` checks them everywhere, the whole set as well where the
reference directory has it, and that the kept cases are the recorded ones. The steps around
the networks (DB post-processing, CTC decoding, the chatbox detector's letterbox and
non-maximum suppression) are checked on small made-up inputs against what RapidOCR 3.9.2,
NumPy 1.26.4, python-bidi 0.6.11 and the 0.5.2 detector returned for them (`tests/det.rs`,
`tests/rec.rs`, `tests/cv.rs`, `tests/chatbox.rs`). Lines that no test runs on purpose are
listed in `tools/rust_coverage_exclusions.toml` with the reason. The fixtures were made with the scripts
below, which ran the Python backend's OCR (`src-python/models/ocr`); they went with it in
0.6.0 (#285), so new fixtures can no longer be made this way. The commands and results are
the record of how the core was checked. The scripts are in the
[`v0.5.2` tag](https://github.com/kein5/astarot/tree/v0.5.2/native/ocr-runtime/reference); run the commands in that
folder of a checkout of the tag.

```sh
python setup_reference.py      # models and venv, ~/.cache/vrct-vox/ocr-reference
REF=~/.cache/vrct-vox/ocr-reference
$REF/venv/bin/python dump_cv_cases.py
$REF/venv/bin/python dump_reference.py
$REF/venv/bin/python dump_pipeline_cases.py
cd .. && OCR_REQUIRE_REFERENCE=1 cargo test --release -- --include-ignored --nocapture   # METRIC lines
```

`setup_reference.py` fetches the OCR catalog's models at their pinned revisions (checked
by SHA-256) and installs the application's own pins of RapidOCR, ONNX Runtime and
OpenCV with the hashes in `uv.lock`. `dump_reference.py` builds the test picture set and
records what `src-python/models/ocr` reads from it through the application's own code
(`getReader`, `readtext_bgr_or_raise`):

- **synthetic** (72 pictures): VRChat-like frames with chatbox bubbles and world signs,
  and crops of each bubble, in Japanese/English, Chinese, Korean, Russian, Thai, Arabic
  and Hindi, drawn with the repository's Noto Sans JP/KR/SC and the system's Noto fonts;
- **lab-crops** (150) and **lab-frames** (40): chatbox crops and whole frames from the
  chatbox lab's validation split (`tools/chatbox_lab`). These are VRCT-VOX's own captures
  and may not be published; they are only read locally and never committed.

### Results

Measured on 2026-11-15, Linux, AMD Ryzen 9 9900X, CPU, four inference threads. These
are measurements of this machine, not guarantees.

| Check | Result |
|---|---|
| Resizing (bilinear, area; 1 and 3 channels) | 192 / 192 cases identical |
| Contours (`RETR_LIST`, `CHAIN_APPROX_SIMPLE`) | 7,600 contours identical, in the same order (150 masks) |
| Convex hull, minimum-area rectangle, corner points | 600 / 600 identical |
| Polygon filling | 400 / 400 identical |
| Perspective transform and bicubic warp | 120 / 120 identical (matrices and pixels) |
| Box offset (Shapely area and perimeter, pyclipper offset) | 1,500 / 1,500 identical |
| Character lists from `inference.yml` | 6 / 6 identical to PyYAML |
| **Recognition, 262 pictures, 905 lines** | **texts 905 / 905 and boxes 905 / 905 identical** |
| Scores, with the ONNX Runtime library of the application's wheel (1.31.1) | 905 / 905 identical; `readtext` results identical in 262 / 262 pictures |
| Scores, with the ONNX Runtime `ort` bundles (1.31.0) | 891 / 905 identical, the rest differ by 1e-5 (one unit in the fifth decimal) |
| Line grouping, block bounds, chatbox style check, merged message | 708 / 708 blocks identical (384 judged chatboxes) |
| Near-duplicate check and case-insensitive keys | 3,000 / 3,000 string pairs identical |
| Chatbox detector boxes | 48 / 48 frames identical (43 chatboxes) |
| Pipeline behaviour (55 tests ported from the Python pipeline tests) | pass |
| Capture: frame file and facade (30 ported tests), X11 on a real XWayland window (opt-in) | pass |

About the scores: with identical input tensors (checked: 154,368 / 154,368 values), the
two ONNX Runtime builds differ by up to 1.1e-6 in the recogniser's probabilities, which
moves a score rounded to five decimals by one unit now and then. The conformance test
requires identical texts and boxes and scores within 1e-5; with
`OCR_EXACT_REFERENCE=1` (and the wheel's library through `--features ort/load-dynamic`
and `ORT_DYLIB_PATH`) it requires everything to be identical.

```sh
ORT_DYLIB_PATH=$REF/venv/lib/python3.14/site-packages/onnxruntime/capi/libonnxruntime.so.1.31.1 \
OCR_EXACT_REFERENCE=1 cargo test --release --features ort/load-dynamic --test engine_conformance -- --ignored
```

Two places where the reference itself is not the same on every machine:

- RapidOCR sorts lines by aspect ratio with NumPy's unstable sort before batching them
  in sixes. Lines with exactly equal ratios may land in different batches, which changes
  their padding. This runtime sorts stably.
- The chatbox style check computes luminance with `bgr @ weights` in float32, which
  NumPy hands to OpenBLAS; its last bit depends on the CPU's kernels. This runtime uses
  the fused chain that matches FMA-capable CPUs (99.99 % of values identical here); the
  decisions were identical on all test pictures.

### Speed (same machine)

| Pictures | Python (RapidOCR) | Rust, `ort`'s ONNX Runtime 1.31.0 | Rust, wheel's ONNX Runtime 1.31.1 |
|---|---|---|---|
| lab-crops, 150 chatbox crops | 143.7 ms each | 154.8 ms each (PNG decoding included) | – |
| lab-frames, 40 whole frames (2560 px wide) | 1,152 ms each | 1,286 ms each (PNG decoding included) | about 967 ms (sum of stages over 20 frames, PNG decoding included) |

Inference dominates (whole frame: detection 897 ms and recognition 281 ms with `ort`'s
build, 751 ms and 162 ms with the wheel's library); the reimplemented image steps take
about 45 ms per frame, plus 15 ms to decode the PNG. Python's figures exclude reading the
file. The packages ship the official CPU build of ONNX Runtime 1.31.0 (item 2 below).

### Not verified

- Windows: the crate's tests run on Windows in CI (`voice-tests.yml`, `crates`), and reading a
  fixed area of a test window was checked in 0.5.1 (`site/en/guide/support.md`). The D3D11
  mirror has not been run against a headset.
- The OpenVR mirror on any headset, and the Linux OpenGL path against SteamVR (the
  Python path was only checked against a fake compositor too).
- The ScreenCast portal with the real helper (the frame file format is tested).
- The whole pipeline reading a live VRChat window. The core runs the pipeline in the
  application (`native/core/src/controller/ocr.rs`).

## Open questions

1. **Bridge to the application.** Settled: the core runs the pipeline in the application
   process (#285); `src-python/models/ocr` went with the Python backend in 0.6.0, and with it the
   chatbox lab's `label.py`, which used the Python reader.
2. **ONNX Runtime build.** Settled on 2026-11-17 (#509): the packages ship the official CPU
   build 1.31.0 in `_internal/onnxruntime`, which the core loads (item 2 of
   `docs/records/core-integration.md`). What led there: `ort`'s own ONNX Runtime 1.31.0 made detection 19 % and
   recognition 73 % slower than the official 1.31.1 library on this machine, and some
   scores differ by 1e-5. The core loads the library at run time (`load-dynamic`), so
   the official library gives identical results; which one ships, and where, is
   item 2 of `docs/records/core-integration.md`. The static build also failed to
   link with MSVC 14.43 (it needs a newer C++ library).
3. **OpenVR client library.** Settled: the packages ship `libopenvr_api_64` of the OpenVR SDK
   in `_internal/openvr` (BSD-3-Clause, Valve), listed in `NOTICE.md`.
4. **Linux headset view.** EGL instead of GLFW for the OpenGL context: equivalent on paper,
   untested against SteamVR either way.
5. **Notices.** The crate reimplements algorithms of OpenCV (Apache-2.0), RapidOCR
   (Apache-2.0) and Clipper (Boost Software License) and follows GEOS's operation order
   for two formulas. Settled: `NOTICE.md` credits them.
6. **CI.** Settled: the `crates` job of `voice-tests.yml` runs these tests, and those of
   `native/rvc-runtime`, on Linux and Windows.

## Provenance and licences

The image operations follow the published source of OpenCV 4.10.0 (Apache-2.0), the box
offset that of Clipper 6.4.2 as bundled by pyclipper 1.4.0 (Boost Software License 1.0),
and the pre- and post-processing that of RapidOCR 3.9.2 (Apache-2.0), so that results
match bit for bit; the conformance tests are the check. The display order of
right-to-left lines applies the rules of the Unicode Bidirectional Algorithm (UAX #9) as
they stood before Unicode 6.3, with the mirror pairs of `BidiMirroring.txt` of Unicode 6.0.0,
because python-bidi 0.6.11's `bidi.algorithm`, which RapidOCR calls, does so. python-bidi
(LGPL-3.0-or-later) only served to check the results; none of its code is included. The Python scripts that were
under `reference/` (in the [`v0.5.2` tag](https://github.com/kein5/astarot/tree/v0.5.2/native/ocr-runtime/reference)) were test tooling and were not shipped. Rust dependencies: `ort` (MIT/Apache),
`x11rb`, `windows`, `unicode-bidi`, `caseless`, `sha2`, `png`, `serde_json`,
`thiserror` (MIT/Apache), `libloading` (ISC).

---

# astarot-ocr-runtime（日本語版）

チャットの吹き出しのOCRとVRChatの画面の撮影のRustのクレートです（Issue #281）。`src-python/models/ocr`（約3,600行）を移植しました。認識は、`ort`を通してONNX RuntimeでPP-OCRを動かし、RapidOCRの前処理と後処理を正確に再現します。

バックエンドの中核（`native/core`、`controller::ocr`）が、アプリのプロセスの中でこれを動かし、チャットの読み取りの要求、起動時の確認、動いているパイプラインの状態と設定を受け持ちます。読んだ行は、中核のメッセージのパイプラインに入ります。

ONNX Runtimeのつなぎ方は、機能で選ぶ次の2つです。

- `download-binaries`（既定）: `ort`がビルド済みで配るONNX Runtime 1.31.0を、ビルドのときに取得して静的にリンクします。このクレートの試験と`ocr-read`が使います。Windowsでは`DirectML.dll`にリンクし、それを実行ファイルの隣へ写します。
- `load-dynamic`: エンジンを最初に使うときにライブラリを読み込みます。`ORT_DYLIB_PATH`、なければアプリが同梱するライブラリ（`_internal/onnxruntime`）、なければ`onnxruntime.dll`か`libonnxruntime.so`を名前で探します。ライブラリがないときはパニックではなくエラーの値になります（`engine::is_available()`がfalse）。中核はこちらを使います。

どちらの場合も、ライブラリと、プロセスに1つだけの環境は`native/onnx-runtime`（`astarot-onnx-runtime`）から来ます。ローカル翻訳（`native/translate-onnx`）とRVCのワーカーも同じクレートを使います。`ort`は、プロセスが最初に読み込んだライブラリを使い続け、環境を1つしか許さないためです。実行ファイルは、最初にONNX Runtimeの使用状況の報告を止めます（`astarot_onnx_runtime::disable_telemetry_for_process`）。

## すること

| Python | Rust | 補足 |
|---|---|---|
| [`ocr_engine_rapidocr.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_engine_rapidocr.py)とRapidOCR 3.9.2 | `engine.rs`、`det.rs`、`rec.rs`、`unclip.rs`、`numeric.rs` | 大きさの限度と上下の余白、DBの検出と後処理、遠近の切り出し、まとめて行うCTCの認識、点数の丸め、アラビア文字の表示の順（python-bidiの`bidi.algorithm`と同じく括弧を反転する）、最後の絞り込み、`readtext_bgr_or_raise`。 |
| RapidOCRが呼ぶOpenCV 4.10の関数 | `cv/` | バイリニアと面積の拡大縮小、輪郭の追跡、凸包、最小面積の長方形、多角形の塗りつぶし、バイキュービックの重みの遠近変換、2×2の膨張、マスク付きの平均。計算は`opencv-python-headless` 4.10.0.84と同じ。 |
| [`ocr_models.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_models.py)、[`ocr_languages.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_languages.py) | `models.rs`、`languages.rs` | カタログの固定した版（[`catalog.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/catalog.py)と突き合わせていた。今は`native/core/tests/downloads.rs`がモデル取得のカタログと突き合わせる）、大きさとSHA-256の確認、固定したファイルをPyYAMLと同じように`inference.yml`から読む文字の一覧。 |
| [`ocr_detection.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_detection.py) | `detection.rs` | 表示ごとの読む領域、行のまとめ方、ブロックの範囲、チャットボックスの見た目の確認。 |
| [`ocr_bubble_detector.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_bubble_detector.py)、[`ocr_chatbox_detector.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_chatbox_detector.py) | `chatbox.rs` | ASTAROT独自の検出モデルだけ（確認済みのダウンロードのファイル名。上流の検出モデルは決して読み込まない）。 |
| [`ocr_pipeline.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_pipeline.py)、[`ocr_failure.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_failure.py) | `pipeline.rs`、`text.rs`、`failure.rs`、`priority.rs` | 周期の処理、認識の使い回し、重複の除去、行をメッセージにまとめること、再試行と待ち時間の延長、動いている間の設定、`OCR_DISABLED_*`の理由を伴う開始の確認、Windowsのスレッドの優先度。 |
| `ocr_capture*.py`、[`process_check.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/process_check.py) | `capture/` | 撮影の入口（SteamVRが動いている間はヘッドセットの表示、ほかはデスクトップのウィンドウ）、PrintWindow（Windows）、X11とXWayland（Linux）、ScreenCastポータルのフレームのファイル（Linux）、OpenVRのミラー（WindowsはD3D11、LinuxはOpenGL）、真っ黒なフレーム、開始の探り。 |

`ocr-read`は、PNGの画像を読み、枠、文字、点数をJSONのファイルに書きます。端末に出すのは件数と時間だけです。このクレートは、認識した文字も画素もログに書きません。単語、メッセージ、画像の`Debug`の表示は大きさだけです。

### Pythonの実装とわざと変えた点

- X11は、ctypesで`libX11`を通すのではなく、直接話します（`x11rb`）。ウィンドウが消えたりサーバーを失ったりしたときはエラーの値になります。プロセスを終わらせるかもしれないXlibのエラーハンドラーはありません。
- OpenVRのクライアントライブラリは実行時に読み込みます。場所は、`astarot-openvr-client`がプロセス全体のために探す順です。`ASTAROT_OPENVR_API`（または旧名の`VRCT_OPENVR_API`）、なければ実行ファイルの隣の`openvr_api.dll`か`libopenvr_api.so`、なければアプリが同梱するライブラリ（`_internal/openvr`）、なければ名前で探します。読む前の確認で一度読み込み、そのまま持ち続けます（#1347）。インターフェースの版は、pyopenvr 2.12.1401のもの（`IVRCompositor_029`、`IVRSystem_023`）です。関数は位置で呼びます。位置は関数の名前と一緒に宣言し（`astarot_openvr_client::fn_table!`）、pyopenvrの表（`native/openvr-client/tests/data/pyopenvr_fn_tables.json`）と突き合わせます。
- Linuxでは、ミラーのOpenGLのコンテキストを、隠したGLFWのウィンドウの代わりにEGL（画面に出ないpbuffer）から作ります。
- 派生したキーのファイル（`downloaded_models/.ocr-keys/`）は書きません。文字の一覧は`inference.yml`から直接読みます。
- スレッドの数は、Pythonが`os.cpu_count()`を使っていたところで、プロセスが使えるCPUの数（`available_parallelism`）を使います。どちらも「コアの半分、最大4つ」になります。
- 文字のキーは、Pythonが`str.casefold()`をハッシュしていたところで、Unicodeのケースフォールディング（`caseless`）を使います。

## 検証

基準との照合をすべて流すには、`cargo test -- --include-ignored`を実行します。既定の実行では、リポジトリにある見本を確かめ、外部のデータが要る試験は無視したと報告します。

記録した場面の一部はリポジトリにあるので、CIでも確かめます。`tests/data/cv/`には、画像の処理と枠の広げ方の2,962件のうち180件が、記録の中の位置と一緒にあります。全件が通る行をすべて通るように選びました。`tests/cv_conformance.rs`は、どこでもこの180件を確かめ、基準のフォルダーに全件があるところでは全件も確かめます。残した件が記録のものであることも確かめます。ネットワークの前後の処理（DBの後処理、CTCのデコード、チャットボックスの検出のレターボックスとnon-maximum suppression）は、小さな作り物の入力に対してRapidOCR 3.9.2、NumPy 1.26.4、python-bidi 0.6.11、0.5.2の検出器が返したものと比べます（`tests/det.rs`、`tests/rec.rs`、`tests/cv.rs`、`tests/chatbox.rs`）。わざと試験を通さない行は、理由と一緒に`tools/rust_coverage_exclusions.toml`に挙げています。これらのデータは、PythonのバックエンドのOCR（`src-python/models/ocr`）を動かす下のスクリプトで作りました。スクリプトは0.6.0でPythonと一緒になくなったので（#285）、新しいデータをこの方法では作れません。コマンドと結果は、中核をどう確かめたかの記録です。スクリプトは[`v0.5.2`のタグ](https://github.com/kein5/astarot/tree/v0.5.2/native/ocr-runtime/reference)にあります。コマンドは、そのタグのcheckoutのこのフォルダーで実行してください。

```sh
python setup_reference.py      # models and venv, ~/.cache/vrct-vox/ocr-reference
REF=~/.cache/vrct-vox/ocr-reference
$REF/venv/bin/python dump_cv_cases.py
$REF/venv/bin/python dump_reference.py
$REF/venv/bin/python dump_pipeline_cases.py
cd .. && OCR_REQUIRE_REFERENCE=1 cargo test --release -- --include-ignored --nocapture   # METRIC lines
```

`setup_reference.py`は、OCRのカタログのモデルを固定した版で取得し（SHA-256で確かめます）、アプリが固定しているRapidOCR、ONNX Runtime、OpenCVを`uv.lock`のハッシュで入れます。`dump_reference.py`は、試験の画像の組を作り、`src-python/models/ocr`がそこから読むものを、アプリ自身のコード（`getReader`、`readtext_bgr_or_raise`）を通して記録します。

- **synthetic**（72枚）: チャットボックスの吹き出しとワールドの看板のあるVRChatに似せたフレームと、各吹き出しの切り抜き。日本語と英語、中国語、韓国語、ロシア語、タイ語、アラビア語、ヒンディー語を、リポジトリのNoto Sans JP/KR/SCとシステムのNotoの書体で描いたもの。
- **lab-crops**（150枚）と**lab-frames**（40枚）: チャットボックスラボの検証用の組（`tools/chatbox_lab`）の、チャットボックスの切り抜きとフレーム全体。VRCT-VOX自身が撮影したもので、公開できません。手元で読むだけで、コミットしません。

### 結果

2026-11-15に、Linux、AMD Ryzen 9 9900XのCPU、推論のスレッド4つで計りました。この機械での計測で、保証ではありません。

| 確認 | 結果 |
|---|---|
| 拡大縮小（バイリニア、面積。1チャンネルと3チャンネル） | 192件中192件が同じ |
| 輪郭（`RETR_LIST`、`CHAIN_APPROX_SIMPLE`） | 7,600本の輪郭が、同じ順で同じ（マスク150枚） |
| 凸包、最小面積の長方形、角の点 | 600件中600件が同じ |
| 多角形の塗りつぶし | 400件中400件が同じ |
| 遠近変換とバイキュービックの変形 | 120件中120件が同じ（行列と画素） |
| 枠の広げ方（Shapelyの面積と周の長さ、pyclipperの広げ方） | 1,500件中1,500件が同じ |
| `inference.yml`からの文字の一覧 | 6件中6件がPyYAMLと同じ |
| **認識、262枚、905行** | **文字は905件中905件、枠は905件中905件が同じ** |
| 点数。アプリのwheelのONNX Runtimeのライブラリ（1.31.1） | 905件中905件が同じ。`readtext`の結果は262枚中262枚が同じ |
| 点数。`ort`が同梱するONNX Runtime（1.31.0） | 905件中891件が同じで、残りは1e-5の差（小数第5位の1） |
| 行のまとめ方、ブロックの範囲、チャットボックスの見た目の確認、まとめたメッセージ | 708ブロック中708ブロックが同じ（チャットボックスと判定したものは384） |
| ほぼ同じ文の確認と、大文字と小文字を区別しないキー | 3,000組中3,000組が同じ |
| チャットボックスの検出の枠 | 48フレーム中48フレームが同じ（チャットボックス43個） |
| パイプラインの振る舞い（Pythonのパイプラインの試験から移植した55件） | 通過 |
| 撮影。フレームのファイルと入口（移植した30件の試験）、本物のXWaylandのウィンドウでのX11（指定したときだけ） | 通過 |

点数について: 入力のテンソルが同じでも（確かめた154,368個の値がすべて一致）、2つのONNX Runtimeのビルドは、認識器の確率が最大1.1e-6違います。そのため、小数第5位に丸めた点数が、ときどき1だけ動きます。適合の試験は、文字と枠が同じで、点数が1e-5以内であることを求めます。`OCR_EXACT_REFERENCE=1`（と、`--features ort/load-dynamic`と`ORT_DYLIB_PATH`でwheelのライブラリ）を指定すると、すべてが同じであることを求めます。

```sh
ORT_DYLIB_PATH=$REF/venv/lib/python3.14/site-packages/onnxruntime/capi/libonnxruntime.so.1.31.1 \
OCR_EXACT_REFERENCE=1 cargo test --release --features ort/load-dynamic --test engine_conformance -- --ignored
```

基準そのものが、機械によって同じにならない所が2つあります。

- RapidOCRは、行を6つずつまとめる前に、NumPyの安定でない並べ替えで縦横比の順に並べます。縦横比がまったく同じ行は、別のまとまりに入ることがあり、そのとき余白が変わります。このクレートは安定な並べ替えを使います。
- チャットボックスの見た目の確認は、輝度をfloat32の`bgr @ weights`で計算します。NumPyはそれをOpenBLASに渡し、最後の1ビットはCPUのカーネルで変わります。このクレートは、FMAの使えるCPUと一致する融合積和の順で計算します（ここでは値の99.99%が一致）。判定は、試験のすべての画像で同じでした。

### 速さ（同じ機械）

| 画像 | Python（RapidOCR） | Rust、`ort`のONNX Runtime 1.31.0 | Rust、wheelのONNX Runtime 1.31.1 |
|---|---|---|---|
| lab-crops、チャットボックスの切り抜き150枚 | 1枚143.7 ms | 1枚154.8 ms（PNGの復号を含む） | – |
| lab-frames、フレーム全体40枚（幅2560 px） | 1枚1,152 ms | 1枚1,286 ms（PNGの復号を含む） | 約967 ms（20フレームの各段の合計。PNGの復号を含む） |

時間のほとんどは推論です（フレーム全体で、`ort`のビルドでは検出897 msと認識281 ms、wheelのライブラリでは751 msと162 ms）。作り直した画像の処理は1フレームあたり約45 msで、ほかにPNGの復号に15 msかかります。Pythonの値は、ファイルを読む時間を含みません。配布物には、ONNX Runtime 1.31.0の公式のCPU版が入っています（下の2）。

### 確かめていないこと

- Windows: このクレートの試験は、CIのWindowsで動きます（`voice-tests.yml`、`crates`）。試験用のウィンドウの決まった領域の読み取りは、0.5.1で確かめました（`site/en/guide/support.md`）。D3D11のミラーは、ヘッドセットに対しては動かしていません。
- ヘッドセットでのOpenVRのミラーと、SteamVRに対するLinuxのOpenGLの経路（Pythonの経路も、偽のコンポジターでしか確かめていませんでした）。
- 本物の補助プログラムを使ったScreenCastポータル（フレームのファイルの形式は試験しています）。
- 動いているVRChatのウィンドウを読むパイプライン全体。中核は、アプリの中でパイプラインを動かします（`native/core/src/controller/ocr.rs`）。

## 未解決の問い

1. **アプリとの橋渡し**。決着しました。中核がアプリのプロセスの中でパイプラインを動かします（#285）。`src-python/models/ocr`は0.6.0でPythonのバックエンドと一緒になくなり、Pythonの読み取りを使っていたチャットボックスラボの`label.py`もなくなりました。
2. **ONNX Runtimeのビルド**。2026-11-17に決着しました（#509）。配布物は公式のCPU版1.31.0を`_internal/onnxruntime`に入れ、中核がそれを読み込みます（`docs/records/core-integration.md`の2）。そこに至った事情は次のとおりです。`ort`のONNX Runtime 1.31.0は、この機械では公式の1.31.1のライブラリより検出が19%、認識が73%遅く、一部の点数が1e-5違いました。中核は実行時にライブラリを読み込む（`load-dynamic`）ので、公式のライブラリなら同じ結果になります。どれをどこに同梱するかは、`docs/records/core-integration.md`の2にあります。静的なビルドは、MSVC 14.43ではリンクもできませんでした（より新しいC++のライブラリが要ります）。
3. **OpenVRのクライアントライブラリ**。決着しました。配布物は、OpenVR SDKの`libopenvr_api_64`（BSD-3-Clause、Valve）を`_internal/openvr`に入れ、`NOTICE.md`に載せています。
4. **Linuxのヘッドセットの表示**。OpenGLのコンテキストに、GLFWの代わりにEGLを使います。理屈の上では同じですが、どちらもSteamVRでは試していません。
5. **表示**。このクレートは、OpenCV（Apache-2.0）、RapidOCR（Apache-2.0）、Clipper（Boost Software License）のアルゴリズムを作り直し、2つの式ではGEOSの計算の順に従っています。決着しました。`NOTICE.md`に載せています。
6. **CI**。決着しました。`voice-tests.yml`の`crates`のジョブが、これらの試験と`native/rvc-runtime`の試験をLinuxとWindowsで流します。

## 由来とライセンス

結果がビット単位で一致するように、画像の処理は公開されているOpenCV 4.10.0（Apache-2.0）のソースに、枠の広げ方はpyclipper 1.4.0が同梱するClipper 6.4.2（Boost Software License 1.0）のソースに、前処理と後処理はRapidOCR 3.9.2（Apache-2.0）のソースに従っています。それを確かめるのが適合の試験です。右から左へ書く行の表示の順には、Unicodeの双方向アルゴリズム（UAX #9）のUnicode 6.3より前の規則と、Unicode 6.0.0の`BidiMirroring.txt`の反転の組を使います。RapidOCRが呼ぶpython-bidi 0.6.11の`bidi.algorithm`がそうしているためです。python-bidi（LGPL-3.0-or-later）は結果を確かめるためだけに使い、そのコードは入っていません。`reference/`の下にあったPythonのスクリプト（[`v0.5.2`のタグ](https://github.com/kein5/astarot/tree/v0.5.2/native/ocr-runtime/reference)にあります）は試験の道具で、配布していませんでした。Rustの依存は、`ort`（MIT/Apache）、`x11rb`、`windows`、`unicode-bidi`、`caseless`、`sha2`、`png`、`serde_json`、`thiserror`（MIT/Apache）、`libloading`（ISC）です。
