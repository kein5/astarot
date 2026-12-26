---
date: 2026-12-26
status: accepted
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-12-26
evidence:
  - docs/adr/adr-031-irodori-cpu-tts-runtime-exception.md
  - docs/adr/adr-012-audio-ai-runtime-consolidation.md
  - docs/adr/adr-019-voicevox-core-tts-runtime-exception.md
  - docs/adr/adr-028-node-kinds-by-runtime.md
---
# ADR-031: Add irodori-cpu as a Linux-only TTS runtime driven over its worker protocol (an exception to ADR-012)

[日本語版](#adr-031-irodori-cpu-を-worker-プロトコル駆動の-linux-専用読み上げランタイムとして導入するadr-012-の例外日本語版)

Decision owners: the repository maintainers
Related: [ADR-012](adr-012-audio-ai-runtime-consolidation.md) (audio AI runtime consolidation), [ADR-019](adr-019-voicevox-core-tts-runtime-exception.md) (in-app VOICEVOX CORE exception), [ADR-028](adr-028-node-kinds-by-runtime.md) (one node kind per runtime), [Model downloads](../internals/model-downloads.md), [Licensing](../internals/licensing.md), `NOTICE.md`
Status: Accepted on 2026-12-26. `irodori-cpu` becomes a managed exception to ADR-012 for Linux-only Japanese text to speech with Irodori-TTS v5 models. What remains open is in section 7.

This ADR applies to the desktop app of this repository, ASTAROT. The premises at the time of writing are the CPUI app (`rust-core`), schema 3 workflows with per-runtime node kinds, `speech.cpp 0.20.0`, and `nyosegawa/irodori-cpu v0.2.1` (published 2026-12-20, Apache-2.0).

## 1. Context

### 1.1 The problem on CPU-only and VRAM-constrained Linux PCs

Under ADR-012, Decision, item 2.2 (Division of responsibilities by function), text to speech runs on speech.cpp. When a user runs ASTAROT alongside VRChat without a GPU or wants to reserve GPU memory for VRChat, running Irodori-TTS v5 models on the `speech.cpp 0.20.0` CPU build is slow and memory-heavy.

A comparative measurement on 2026-12-25 (Linux x64, AMD Ryzen 9 9950X3D, 16 physical cores with AVX-512F/BW/VL and AVX-512 VNNI, no concurrent load, identical Irodori-TTS v5 Q8_0 GGUF files and `.voice.gguf` voice file, model load excluded) compared `speech.cpp 0.20.0` (CPU build, 16 threads) against `nyosegawa/irodori-cpu v0.2.1` (default `int8`, 16 threads):

| Model and decoder | `speech.cpp` CPU short sentence (3.08 s) | `irodori-cpu` short sentence (3.08 s) | 30-sentence sequential speedup | Peak RSS (`speech.cpp` → `irodori-cpu`) |
|---|---|---|---|---|
| Irodori-TTS v5 Small MF (`original`) | 1.216 s (2.53x) | 0.091 s (33.89x) | 19.7x (13.4x short) | 1,942 MiB → 1,011 MiB |
| Irodori-TTS v5 Small PDD4 (`original`) | 1.368 s (2.25x) | 0.091 s (33.64x) | 19.8x (15.0x short) | 1,948 MiB → 1,019 MiB |
| Irodori-TTS v5 Small PDD2 (`original`) | 1.227 s (2.51x) | 0.068 s (45.12x) | 25.1x (18.0x short) | 1,943 MiB → 1,016 MiB |
| Irodori-TTS v5 Small PDD4 (`w384-48k`) | 0.457 s (6.75x) | 0.066 s (46.51x) | 9.2x (6.9x short) | 1,790 MiB → 899 MiB |
| Irodori-TTS v5 Small PDD2 (`w384-48k`) | 0.351 s (8.76x) | 0.044 s (69.98x) | 11.2x (8.0x short) | 1,792 MiB → 897 MiB |
| Irodori-TTS v5 Small MF (`fast-24k`) | Not supported | 0.067 s (46.14x) | Not applicable | 837 MiB |

These measurements come from one high-core AVX-512 VNNI desktop CPU and are not a general guarantee across all CPUs. Upstream documentation notes that AVX2-only CPUs run around 2x real time on 2 cores and CPUs without AVX2 drop below real time.

### 1.2 Evaluation under ADR-012, Decision, item 2.3 (Steps for adding a new audio AI model)

1. **Existing speech.cpp models**: speech.cpp already runs the same four Irodori-TTS v5 GGUF models, and `.voice.gguf` voice files are bidirectionally compatible between `speech.cpp 0.20.0` and `irodori-cpu v0.2.1`. However, on CPU the speech.cpp runtime is 7x to 25x slower and uses roughly twice the RAM.
2. **Upstream contribution to speech.cpp**: `irodori-cpu` is maintained by the same upstream author as `speech.cpp` as a dedicated CPU inference engine for Irodori-TTS v5 using custom AVX-512 VNNI kernels, quantized weight packing, and DFT convolution outside GGML's general graph runtime. Porting those architecture-specific CPU kernels into GGML and `speech.cpp` is outside ASTAROT's maintenance scope and not available upstream.
3. **Compatibility with ASTAROT's HTTP speech server layer**: probing `irodori-cpu v0.2.1 serve` against ASTAROT's speech server contract on 2026-12-25 showed structural incompatibilities: `serve` rejects `--device`, emits a different readiness line on stderr, omits the `speech` metadata object in `/v1/models`, defaults to 24 kHz PCM instead of 48 kHz, and rejects multi-sentence inputs with `voice: "none"` (breaking `voice_caption`-only speech). In contrast, `irodori-cpu worker` speaks JSON Lines protocol 4 over stdin and stdout, outputs native 48 kHz 16-bit mono PCM, and accepts multi-sentence inputs with `voice: "none"` and `voice_caption`.

## 2. Decision

Following ADR-012, Decision, item 2.4 (Adopting a new runtime as an exception) and ADR-028, Decision, item 5 (a new runtime is a new node kind), ASTAROT adopts `irodori-cpu` under these boundaries:

1. **Scope of the exception**: `irodori-cpu` is a managed exception to ADR-012, Decision, item 2.2 (Division of responsibilities by function) for **Linux-only** Japanese text to speech using the four Irodori-TTS v5 GGUF models (`v5`, `v5-MF`, `v5-PDD4`, `v5-PDD2`). The default TTS runtime (`speech.cpp`), in-app VOICEVOX CORE (ADR-019), and external speech engines (ADR-008) remain unchanged.
2. **Satisfaction of both approval conditions (ADR-012, Decision, item 2.1)**:
   - **Technical reason the existing base cannot achieve it**: `speech.cpp` executes Irodori-TTS v5 through general GGML CPU operators without the specialized DFT convolution and quantized CPU kernels of `irodori-cpu`, and does not support the `fast-24k` lightweight decoder.
   - **Clear advantage in performance, maintenance, and distribution cost**: on the measured Linux x64 CPU, `irodori-cpu` runs 13x to 25x faster (`original`) and 7x to 11x faster (`w384-48k`) at roughly half the peak RAM and 0 VRAM, with a single Apache-2.0 binary of 1.62 MB compressed (4.1 MB unpacked) and no extra C++ build or GPU library dependencies.
3. **Dedicated node kind and Linux-only platform boundary**:
   - `irodori-cpu` is exposed as its own node kind, `TTS (irodori-cpu)`, rather than an option on the `speech.cpp` node.
   - Upstream `nyosegawa/irodori-cpu` explicitly excludes Windows (`ROADMAP.md` directs Windows users to WSL2). ASTAROT therefore ships and offers `TTS (irodori-cpu)` on Linux only. On Windows, the node kind is omitted from the Add Node catalog; if a saved or shared workflow contains it, the app keeps the workflow readable, indicates that the node is Linux-only, and refuses to start it without silently switching to another engine.
4. **Integration via the `worker` protocol, not `serve`**:
   - ASTAROT integrates `irodori-cpu` as a `Synthesizer` implementation that launches and drives `irodori-cpu worker` directly over stdin and stdout pipes, following the same process-ownership and cancellation pattern as in-app VOICEVOX CORE (ADR-019).
   - ASTAROT does not adapt its HTTP speech server manager to `irodori-cpu serve`.
   - The child process opens no listening socket, logs no spoken text, captions, instructions, audio, or user paths, and shuts down when TTS turns off, switches engines, or the app closes. Failure, exit, or timeout results in silence and an error code, never fallback to the original voice or another engine.
   - To avoid saturating all physical cores alongside VRChat, speech recognition, and voice conversion, the worker starts with a bounded default thread count rather than leaving thread selection unbounded.
5. **Model reuse, `fast-24k` consent boundary, and distribution**:
   - `irodori-cpu` reuses the Irodori-TTS v5 GGUF models and `.voice.gguf` voice files already managed for Japanese TTS, and guards against unsupported models (Irodori v4, Qwen3-TTS, ASR).
   - The `fast-24k` decoder (`Aratako/Semantic-DACVAE-Japanese-32dim-Fast-Decoder`, MIT) is included in the initial scope and managed through ASTAROT's model download catalog with explicit user consent, license display, pinned revision, size, and SHA-256 verification.
   - ASTAROT never allows `irodori-cpu` to auto-download models or `fast-24k` at run time; the worker runs with an isolated model cache directory controlled by ASTAROT and receives only pre-verified local files.
   - Linux packages bundle the pinned `irodori-cpu` binary (Apache-2.0) verified by SHA-256 and upstream SSH signature, alongside its license and notice texts. Windows packages do not bundle it. No model weights are bundled in any package.
6. **Version pinning and update policy**:
   - Initial adoption pins `nyosegawa/irodori-cpu v0.2.1` (published 2026-12-20, Apache-2.0) as a maintainer-approved one-time exception to the 14-day waiting period, applied solely to `irodori-cpu` itself. All other dependencies remain under the standard 14-day rule.
   - Future upgrades to `irodori-cpu` follow the standard 14-day waiting period, SSH signature and SHA-256 verification, license diff check, and worker protocol compatibility verification.
   - Ownership sits with the repository maintainers. If a serious vulnerability or incompatible license change occurs, the maintainers disable or replace the bundled binary in the next release.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep `speech.cpp` CPU build only | Run Irodori-TTS v5 on `speech.cpp` CPU without adding a runtime | 7x to 25x slower and roughly twice the RAM on CPU; leaves GPU-free and VRAM-constrained Linux setups with impractical latency on `original` decoder |
| Replace `speech serve` in the HTTP speech server layer | Launch `irodori-cpu serve` through the existing speech server manager | Requires divergent CLI arguments, stderr parsing, `/v1/models` handling, and sample-rate branching, and breaks multi-sentence speech with `voice: "none"` and `voice_caption` |
| Port `irodori-cpu` optimizations upstream into `speech.cpp` | Contribute AVX-512 VNNI and DFT convolution kernels to GGML and `speech.cpp` | Outside ASTAROT's upstream maintenance scope; not available in time |
| Let `irodori-cpu` auto-fetch `fast-24k` on first use | Pass `--codec-decoder fast-24k` without cataloging the decoder | Violates ASTAROT's consent-before-download, license display, and pinned SHA-256 policy (ADR-012, Decision, item 2.6) |

## 4. Consequences

**What we gain**

- Linux users without a GPU or reserving VRAM for VRChat can run Irodori-TTS v5 models at interactive CPU speeds with 0 VRAM and roughly half the RAM of `speech.cpp` CPU.
- Reusing the existing Irodori-TTS v5 GGUF models and `.voice.gguf` files avoids duplicate multi-gigabyte model downloads.
- Driving `worker` over pipes keeps the HTTP speech server layer clean, preserves native 48 kHz output and `voice_caption` multi-sentence support, and isolates crashes.

**Costs and risks**

- Adds one Linux-only bundled binary (1.62 MB compressed, glibc 2.34+ requirement) and one cataloged decoder (`fast-24k`) to maintain, monitor for vulnerabilities, and verify across releases.
- Cross-platform workflow parity is asymmetric: workflows containing `TTS (irodori-cpu)` cannot execute that node on Windows.
- `irodori-cpu` is a young upstream project (`v0.2.1`, released 13 days after initial creation), so protocol or CLI flags may evolve in future versions; pinning `v0.2.1` isolates ASTAROT from unreviewed changes.
- CPU throughput varies strongly by SIMD instruction set (AVX-512 VNNI vs AVX2 vs older CPUs).

**Migration**

- Existing workflows, `speech.cpp` TTS, in-app VOICEVOX CORE, external engines, and saved settings remain backward-compatible. New speech setting fields keep defaults omitted from saved config files so older versions continue reading unchanged configurations.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Worker protocol and safety | `ready`, `synthesize`, streaming `chunk`, `end`, `error`, `fatal`, immediate cancel, crash/EOF/stall handling, no fallback to original voice or another engine | Unit and core integration tests with fake worker launchers |
| Consent and no auto-download | `fast-24k` downloads only through ASTAROT's consent flow with SHA-256 verification; worker never fetches models or touches `~/.cache/speech.cpp` | Download catalog tests, converter SHA-256 tests, isolated cache tests |
| Packaging and licenses | Linux packages include verified `irodori-cpu` binary and Apache-2.0 notices; Windows packages omit it; `NOTICE.md` lists both `irodori-cpu` and `fast-24k`; no weights bundled | Bundle tests, distribution policy checks, `notice_table` test, Linux candidate CI |
| Platform boundary and UI | `TTS (irodori-cpu)` is offered on Linux, hidden on Windows, filters models to Irodori v5 + `fast-24k`, and marks imported workflows Linux-only on Windows | Core and CPUI unit and app tests |
| Real hardware | Synthesis works with the pinned `irodori-cpu v0.2.1` binary on Linux x64, and concurrent VRChat / ASR / RVC CPU load and audio quality are verified | Manual Linux real-machine checks (see section 7) |

## 6. Revisit triggers

Revisit this exception ADR when any of the following occurs:

- `speech.cpp` gains CPU inference speed and memory usage for Irodori-TTS v5 comparable to `irodori-cpu`, removing the performance advantage of keeping a separate runtime.
- Upstream `nyosegawa/irodori-cpu` stops maintenance, changes license terms incompatibly, or introduces a serious unresolved vulnerability.
- Subjective listening evaluation finds unacceptable quality degradation in `int8` or `fast-24k` relative to defaults.
- Upstream adds native Windows support or drops Linux x64 glibc compatibility required by ASTAROT's Linux packages.

## 7. Open questions

- **Default thread cap under simultaneous VRChat, ASR, and RVC load**: implementation starts with a conservative bounded default; final tuning will be decided from real-machine Linux concurrency measurements in the implementation pull requests or a follow-up check.
- **Subjective audio quality of `int8`, `w384-48k`, and `fast-24k`**: automated trial checks confirmed non-silent, uncorrupted waveforms; listening comparison by the maintainers will decide whether any decoder or precision needs a user-facing quality note.
- **Performance on AVX2 and non-AVX2 Linux CPUs**: initial measurements cover an AVX-512 VNNI desktop CPU; slower-CPU measurements and any corresponding hardware warning thresholds remain to be collected in real-machine verification.

---

# ADR-031: irodori-cpu を worker プロトコル駆動の Linux 専用読み上げランタイムとして導入する（ADR-012 の例外）（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-012](adr-012-audio-ai-runtime-consolidation.md)（音声 AI のランタイムの集約）、[ADR-019](adr-019-voicevox-core-tts-runtime-exception.md)（アプリ内 VOICEVOX CORE の例外）、[ADR-028](adr-028-node-kinds-by-runtime.md)（ランタイムごとのノード種別）、[モデルの取得](../internals/model-downloads.md)、[ライセンス台帳](../internals/licensing.md)、`NOTICE.md`
Status: 2026-12-26 に採用。Irodori-TTS v5 モデルを使う Linux 専用の日本語読み上げについて、`irodori-cpu` を ADR-012 の管理対象の例外とする。未決定の項目は 7 にある。

この ADR は本リポジトリのデスクトップアプリ ASTAROT に当てはまる。書いた時点の前提は CPUI アプリ（`rust-core`）、ランタイムごとのノード種別を持つスキーマ 3 のワークフロー、`speech.cpp 0.20.0`、`nyosegawa/irodori-cpu v0.2.1`（2026-12-20 公開、Apache-2.0）である。

## 1. Context（背景）

### 1.1 GPU がない環境と VRAM を温存したい Linux PC での課題

ADR-012 の Decision 項 2.2（機能ごとの責務の分担）では、読み上げは原則として speech.cpp が担う。しかし GPU がない環境や VRChat のために VRAM を残したい Linux PC で、`speech.cpp 0.20.0` の CPU ビルドから Irodori-TTS v5 モデルを動かすと、生成が遅くメモリ消費も大きい。

2026-12-25 の実測比較（Linux x64、AMD Ryzen 9 9950X3D、16 物理コア、AVX-512F/BW/VL および AVX-512 VNNI 対応、他負荷なし、同一の Irodori-TTS v5 Q8_0 GGUF と `.voice.gguf`、モデル読み込み時間除外）で、`speech.cpp 0.20.0`（CPU ビルド、16 スレッド）と `nyosegawa/irodori-cpu v0.2.1`（既定 `int8`、16 スレッド）を比べた結果は次のとおりである。

| モデルとデコーダー | `speech.cpp` CPU 短文（3.08 秒） | `irodori-cpu` 短文（3.08 秒） | 30 文逐次の速度比 | Peak RSS（`speech.cpp` → `irodori-cpu`） |
|---|---|---|---|---|
| Irodori-TTS v5 Small MF（`original`） | 1.216 秒（2.53x） | 0.091 秒（33.89x） | 19.7 倍（短文 13.4 倍） | 1,942 MiB → 1,011 MiB |
| Irodori-TTS v5 Small PDD4（`original`） | 1.368 秒（2.25x） | 0.091 秒（33.64x） | 19.8 倍（短文 15.0 倍） | 1,948 MiB → 1,019 MiB |
| Irodori-TTS v5 Small PDD2（`original`） | 1.227 秒（2.51x） | 0.068 秒（45.12x） | 25.1 倍（短文 18.0 倍） | 1,943 MiB → 1,016 MiB |
| Irodori-TTS v5 Small PDD4（`w384-48k`） | 0.457 秒（6.75x） | 0.066 秒（46.51x） | 9.2 倍（短文 6.9 倍） | 1,790 MiB → 899 MiB |
| Irodori-TTS v5 Small PDD2（`w384-48k`） | 0.351 秒（8.76x） | 0.044 秒（69.98x） | 11.2 倍（短文 8.0 倍） | 1,792 MiB → 897 MiB |
| Irodori-TTS v5 Small MF（`fast-24k`） | 非対応 | 0.067 秒（46.14x） | 対象外 | 837 MiB |

これらの値は AVX-512 VNNI 対応の多コア CPU 1 台での実測であり、一般の PC での保証値ではない。上流の文書では AVX2 のみの CPU（2 コア）で約 2 倍速、AVX2 非搭載 CPU では実時間未満になるとされている。

### 1.2 ADR-012 の Decision 項 2.3（新しい音声 AI モデルを足す手順）に沿った評価

1. **既存の speech.cpp モデル**: speech.cpp は同じ 4 種の Irodori-TTS v5 GGUF モデルをすでに動かせる。`.voice.gguf` 声ファイルも `speech.cpp 0.20.0` と `irodori-cpu v0.2.1` の間で双方向に互換である。ただし CPU 実行では speech.cpp のほうが 7〜25 倍遅く、RAM 消費も約 2 倍になる。
2. **speech.cpp への上流貢献**: `irodori-cpu` は `speech.cpp` と同じ上流作者が、GGML の汎用グラフ実行とは別に Irodori-TTS v5 専用の AVX-512 VNNI カーネル、量子化重みパッキング、DFT 畳み込みを実装した CPU 専用推論エンジンである。これらの専用 CPU カーネルを GGML と `speech.cpp` へ移植することは ASTAROT の保守範囲を越えており、上流でもすぐに入る見込みがない。
3. **ASTAROT の HTTP 音声サーバー層との互換性**: 2026-12-25 に `irodori-cpu v0.2.1 serve` を ASTAROT の音声サーバー契約と突き合わせたところ、構造的な非互換が分かった。`serve` は `--device` を拒否し、標準エラーの準備完了行の形式が異なり、`/v1/models` の `speech` オブジェクトを欠き、既定 PCM レートが 48 kHz ではなく 24 kHz である。さらに複数文と `voice: "none"` の組み合わせを HTTP 400 で拒否するため、`voice_caption` のみの利用が壊れる。対して `irodori-cpu worker` は標準入出力の JSON Lines プロトコル 4 で動作し、48 kHz 16-bit モノラル PCM をそのまま返し、複数文と `voice: "none"` および `voice_caption` の併用も通る。

## 2. Decision（決定）

ADR-012 の Decision 項 2.4（新しいランタイムを例外として採用する）と ADR-028 の Decision 項 5（新しいランタイムは新しいノード種別にする）に従い、次の境界で `irodori-cpu` を採用する。

1. **例外とする範囲**: 4 種の Irodori-TTS v5 GGUF モデル（`v5`、`v5-MF`、`v5-PDD4`、`v5-PDD2`）を使う **Linux 専用** の日本語読み上げとして、`irodori-cpu` を ADR-012 の Decision 項 2.2（機能ごとの責務の分担）に対する管理対象の例外とする。既定の読み上げランタイム（`speech.cpp`）、アプリ内 VOICEVOX CORE（ADR-019）、外部合成音声エンジン（ADR-008）は変えない。
2. **承認の 2 条件（ADR-012 の Decision 項 2.1）の確認**:
   - **既存基盤で実現できない技術的理由**: `speech.cpp` は汎用の GGML CPU 演算で Irodori-TTS v5 を動かすため、`irodori-cpu` の専用 DFT 畳み込みと量子化 CPU カーネルを持たず、軽量デコーダー `fast-24k` にも対応しない。
   - **性能・保守・配布コスト上の明確な優位性**: 実測した Linux x64 CPU で `original` は 13〜25 倍、`w384-48k` は 7〜11 倍高速で、ピーク RAM は約半分かつ VRAM は 0 である。配布物は Apache-2.0 の単一バイナリ 1 本（圧縮 1.62 MB、展開後 4.1 MB）だけで、追加の C++ ビルドや GPU ライブラリ依存を持たない。
3. **専用ノード種別と Linux 専用の境界**:
   - `irodori-cpu` は `speech.cpp` ノードの選択肢にせず、独立したノード種別 `TTS（irodori-cpu）` として提供する。
   - 上流の `nyosegawa/irodori-cpu` は Windows 非対応を明記している（`ROADMAP.md` で Windows 利用者には WSL2 を案内している）。そのため ASTAROT でも Linux 専用として同梱・提供する。Windows では「ノードを追加」の一覧から省き、保存済みや共有されたワークフローにこのノードが含まれていた場合は、ワークフローを読めるまま Linux 専用である旨を示し、他エンジンへ黙って切り替えず起動を拒否する。
4. **`serve` ではなく `worker` プロトコルによる組み込み**:
   - ASTAROT は既存の HTTP 音声サーバー管理へ `irodori-cpu serve` を差し替えず、アプリ内 VOICEVOX CORE（ADR-019）と同じプロセス所有とキャンセルの型に従い、`irodori-cpu worker` を標準入出力パイプで直接駆動する `Synthesizer` 実装として組み込む。
   - 子プロセスは待ち受けソケットを開かず、読み上げ文・声の説明・指示・音声・利用者パスをログへ出さない。TTS のオフ、エンジン切り替え、アプリ終了に合わせて停止する。失敗・異常終了・タイムアウト時は無音を保ってエラーコードを返し、元の声や他エンジンへフォールバックしない。
   - VRChat・音声認識・声質変換と同時に動いた際に全物理コアを使い切らないよう、ワーカーのスレッド数は無制限にせず上限つきの既定値で起動する。
5. **モデル流用、`fast-24k` の同意境界、配布**:
   - `irodori-cpu` は日本語読み上げ用にすでに管理している Irodori-TTS v5 の GGUF モデルと `.voice.gguf` 声ファイルを流用し、非対応モデル（Irodori v4、Qwen3-TTS、ASR）を拒否するガードを持つ。
   - `fast-24k` デコーダー（`Aratako/Semantic-DACVAE-Japanese-32dim-Fast-Decoder`、MIT）は初期範囲に含め、明示の同意、ライセンス表示、リビジョン・サイズ・SHA-256 固定を備えた ASTAROT 側のモデル取得カタログで管理する。
   - 実行時に `irodori-cpu` がモデルや `fast-24k` を自動取得することは許さない。ワーカーは ASTAROT が管理する隔離されたキャッシュ領域だけを参照し、検証済みのローカルファイルのみを受け取る。
   - Linux 配布物には、SHA-256 と上流 SSH 署名で検証した固定版の `irodori-cpu` バイナリ（Apache-2.0）とライセンス・帰属文書を同梱する。Windows 配布物には同梱しない。モデルの重みはどの配布物にも同梱しない。
6. **版固定と更新方針**:
   - 初期導入では、保守担当者が承認した 14 日ルールの 1 回限りの例外として `nyosegawa/irodori-cpu v0.2.1`（2026-12-20 公開、Apache-2.0）を固定採用する。この例外は `irodori-cpu` 本体だけに適用し、ほかの依存は通常の 14 日ルールに従う。
   - 今後の `irodori-cpu` 更新では通常の 14 日ルール、SSH 署名と SHA-256 の検証、ライセンス差分の確認、worker プロトコル互換の確認を行う。
   - 担当はリポジトリの保守担当者とする。深刻な脆弱性や両立しないライセンス変更が見つかった場合は、次のリリースで同梱バイナリを無効化または差し替える。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| `speech.cpp` CPU ビルドのままにする | ランタイムを増やさず `speech.cpp` CPU で Irodori-TTS v5 を動かす | CPU では 7〜25 倍遅く RAM も約 2 倍になり、GPU なし・VRAM 温存の Linux 環境で `original` デコーダーの待ち時間が実用的でない |
| HTTP 音声サーバー層の `speech serve` を差し替える | 既存の音声サーバー管理から `irodori-cpu serve` を起動する | 起動引数・標準エラー・`/v1/models`・サンプルレートの分岐が大量に増え、複数文と `voice: "none"`（`voice_caption`）の読み上げが壊れる |
| `irodori-cpu` の最適化を `speech.cpp` へ上流移植する | AVX-512 VNNI と DFT 畳み込みのカーネルを GGML と `speech.cpp` へ貢献する | ASTAROT の上流保守範囲を越え、時期にも間に合わない |
| `irodori-cpu` に `fast-24k` を初回自動取得させる | カタログへ入れず `--codec-decoder fast-24k` で自動取得させる | 同意前ダウンロード禁止・ライセンス提示・SHA-256 固定の方針（ADR-012 の Decision 項 2.6）に反する |

## 4. Consequences（影響）

**得るもの**

- GPU がない、または VRAM を VRChat に残したい Linux 利用者が、VRAM 0 かつ `speech.cpp` CPU の約半分の RAM で Irodori-TTS v5 を実用的な速度で使える。
- 既存の Irodori-TTS v5 GGUF モデルと `.voice.gguf` を流用できるため、数 GB のモデル重複取得を避けられる。
- パイプ経由の `worker` 駆動により HTTP 音声サーバー層を複雑化せず、48 kHz ネイティブ出力と複数文の `voice_caption` を保ち、異常終了も隔離できる。

**負担とリスク**

- Linux 専用の同梱バイナリ 1 本（圧縮 1.62 MB、glibc 2.34 以上が必要）とカタログ項目 `fast-24k` 1 件の保守・脆弱性監視・検証が増える。
- OS 間のワークフロー機能差が生じる。`TTS（irodori-cpu）` を含むワークフローはそのノードを Windows で実行できない。
- `irodori-cpu` は作成から約 2 週間の若い上流プロジェクト（`v0.2.1`）であり、今後の版でプロトコルや引数が変わる可能性がある。`v0.2.1` への固定で未確認の変更を遮断する。
- CPU 速度は SIMD 命令セット（AVX-512 VNNI、AVX2、非 AVX2）で大きく変わる。

**移行の方針**

- 既存のワークフロー、`speech.cpp` 読み上げ、アプリ内 VOICEVOX CORE、外部エンジン、保存済み設定との後方互換を保つ。新しく足す読み上げ設定項目は既定値のとき保存ファイルから省き、旧版がそのまま読める形を保つ。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| worker プロトコルと安全性 | `ready`・`synthesize`・`chunk` ストリーミング・`end`・`error`・`fatal`・即時キャンセル・クラッシュ/EOF/停滞の扱い、元の声や他エンジンへ戻さないこと | 偽ワーカーランチャーを使う単体・中核結合試験 |
| 同意と自動取得の抑止 | `fast-24k` が同意フローと SHA-256 検証を経てのみ取得され、ワーカーが自動取得や `~/.cache/speech.cpp` への書き込みを行わないこと | カタログ試験、変換器 SHA-256 試験、隔離キャッシュ試験 |
| 配布物とライセンス | Linux 配布物に検証済み `irodori-cpu` と Apache-2.0 帰属文書が入り、Windows 配布物には入らないこと。`NOTICE.md` に `irodori-cpu` と `fast-24k` が載り、重みが同梱されないこと | バンドル試験、配布ポリシー検査、`notice_table` 試験、Linux 候補 CI |
| OS 境界と UI | `TTS（irodori-cpu）` が Linux で選択でき Windows では隠れること、モデル一覧が Irodori v5 と `fast-24k` に絞られること、Windows で持ち込まれたワークフローに Linux 専用表示が出ること | 中核・CPUI 単体試験およびアプリ結合試験 |
| 実機確認 | Linux x64 で固定版 `irodori-cpu v0.2.1` バイナリによる合成が動くこと、VRChat・ASR・RVC 同時実行時の CPU 負荷と音質を確かめること | Linux 実機での手動確認（7 を参照） |

## 6. Revisit triggers（見直す条件）

次のいずれかに当たるとき、この例外 ADR を見直す。

- `speech.cpp` が Irodori-TTS v5 について `irodori-cpu` と同等の CPU 速度とメモリ消費を達成し、別ランタイムを保つ優位性がなくなったとき。
- 上流の `nyosegawa/irodori-cpu` が保守停止、両立しないライセンス変更、または未解決の深刻な脆弱性を抱えたとき。
- 主観試聴で `int8` や `fast-24k` に既定値として許容できない音質劣化が見つかったとき。
- 上流が Windows へ正式対応したとき、または ASTAROT の Linux 配布物が求める glibc 互換を下回ったとき。

## 7. 未決のこと

- **VRChat・ASR・RVC 同時実行時の既定スレッド上限**: 実装は控えめな上限つきの既定値から始め、最終値は実装 PR または後続の Linux 実機同時負荷計測で決める。
- **`int8`・`w384-48k`・`fast-24k` の主観音質**: 試走では無音・破損のない波形までを確認している。音質上の注意文が必要かどうかは保守担当者の試聴で決める。
- **AVX2 および非 AVX2 の Linux CPU での性能**: 初期実測は AVX-512 VNNI 対応 CPU によるものである。低速 CPU での実測値とハードウェア警告のしきい値は実機検証で集めて決める。
