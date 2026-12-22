---
date: 2026-11-19
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_checked: 2026-11-23
implementation_note: 段階 3 の実装は入っている。TranslateGemma を llama.cpp のサーバー（native/llama-server/src/lib.rs。#1349 で native/speech-server から分けた）で動かし、翻訳の要求は native/translation/src/translategemma.rs、取得の項目はカタログにある。5 の検証（実機の計測、品質の比較、実行基盤を落とす試験）がそろったかは確かめていない。
evidence:
  - docs/adr/adr-015-translation-llm-runtime-exception.md
  - docs/adr/adr-012-audio-ai-runtime-consolidation.md
  - docs/records/translategemma.md
  - native/llama-server/src/lib.rs
  - native/translation/src/translategemma.rs
  - native/ops/src/downloads/translation_catalog.rs
---
# ADR-015: Run TranslateGemma translation on a runtime built for LLMs (an exception to ADR-012)

[日本語版](#adr-015-translategemma-の翻訳を-llm-用の実行基盤で動かすadr-012-の例外日本語版)

Status: Accepted (2026-11-19). Running decoder-only translation LLMs such as TranslateGemma on a runtime built for LLMs is an exception to ADR-012. This ADR does not decide which runtime to use (7).
Date: 2026-11-19
Decision owners: the repository maintainers
Related: Issue #412, PR #643, [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [Paths to using TranslateGemma for translation](../records/translategemma.md), [License register](../internals/licensing.md), [Model downloads](../internals/model-downloads.md), `native/translate-onnx`, `NOTICE.md`

In this ADR, "the app" means the app in this repository. Its display name is ASTAROT (ADR-011), and its identifiers are still VRCT-VOX.

> **Stage 2 note** (2026-11-19): The runtime choice and the adoption plan (a proposal) are written up in [Choosing and adopting a runtime for translation LLMs](../records/translation-llm-runtime-plan.md). It recommends running llama.cpp's `llama-server` as a separate process, not bundled, and downloaded when the user chooses it. Once a decision is made, it is added below this note. The body has not been rewritten.

> **Decision note** (2026-12-23, recording the decisions of 2026-11-19 in section 8 of [the plan](../records/translation-llm-runtime-plan.md)): The runtime is llama.cpp. Its `llama-server` runs as a separate process and is not in the packages. The app downloads a pinned version from the GitHub Release of llama.cpp, after the user picks TranslateGemma and agrees on the download screen. Only the Vulkan build is offered, and it also runs on the CPU. This answers the first and third items of section 7. The form of the weights and the quantization (items 3 and 6 of the plan's section 8) had no recorded decision on 2026-12-23. The size, license and VRAM figures are in the plan and in the [license register](../internals/licensing.md).

## 1. Context

### 1.1 The division of work in ADR-012

Section 2.2 of ADR-012 gave inference for local translation to ONNX Runtime. Section 2.5 said that adding ONNX translation models falls outside the exception procedure for audio AI, but that they must run on the existing ONNX Runtime. Adding a new inference runtime needs approval through an ADR for each exception, as 6.2 says.

### 1.2 TranslateGemma and the current runner

TranslateGemma is Google's LLM for translation, a decoder-only model based on Gemma 3 (4B, 12B, 27B). On develop as of 2026-11-19, the local translation runner (`native/translate-onnx`) reads only the encoder-decoder models M2M100 and NLLB-200 (`ARCHITECTURES` in `bundle.rs`). It lacks decoder-only generation, an LLM KV cache, 4-bit quantized arithmetic and chat templates.

Issue #412 compared four ways to run it ([Paths to using TranslateGemma for translation](../records/translategemma.md)).

| Path | What it is |
|---|---|
| (a) ONNX Runtime GenAI | A library that adds LLM generation on top of ONNX Runtime |
| (b) A GGUF runtime (llama.cpp and others) | A runtime that runs LLMs in the GGUF format |
| (c) Add decoder-only generation to `native/translate-onnx` | Keep the current ONNX Runtime and write LLM generation in-house |
| (d) Connect to the user's server | Connect to Ollama and others through an API-type entry in the translation catalog. The app has no runner of its own |

On 2026-11-19 the maintainers decided to run it on a runtime built for LLMs, such as (a) or (b) (the decision records in Issue #412 and PR #643). This is outside the division of work in 2.2 of ADR-012, so it is handled as an exception.

### 1.3 Getting the weights

The official weights are gated on Hugging Face; downloading them needs a Hugging Face account and agreement to the Gemma terms. The weights, and anything made from them, fall under the Gemma Terms of Use, and the prohibited use policy also applies to the people who use them. The app's model downloads handle only fixed downloads that need no login. The maintainers decided that handling agreement to the terms of the gated weights is also within the scope of the implementation.

## 2. Decision

1. **Scope of the exception**: running decoder-only translation LLMs such as TranslateGemma inside the app on a runtime built for LLMs. Other local translation (M2M100, NLLB-200 and future encoder-decoder models) keeps running on ONNX Runtime (`native/translate-onnx`) as before. The division of work for audio AI inference (ASR, TTS, VAD and others) does not change.
2. **Reasons for the exception** (the two conditions in 2.1 of ADR-012)
   - A technical reason that the existing runtimes cannot do it: the current runner runs only encoder-decoder models. A decoder-only LLM needs generation with a KV cache, arithmetic on 4-bit weights and assembly of chat templates. Option (c), writing these in-house on top of ONNX Runtime, would rebuild features that LLM runtimes already have. speech.cpp does not handle machine translation (a non-goal in section 5 of ADR-012), so contributing upstream is not an option either.
   - An advantage in performance, maintenance and distribution: LLM runtimes already handle LLM quantization, GPU use and memory, and conversions of the Gemma 3 family are already available. The expectation is a smaller maintenance burden than in-house generation, and an advantage in speed and memory. This expectation is checked by measurement for the runtime chosen in the stage 2 plan (5).
3. **Stages**: within the exception, work proceeds in this order, with a separate pull request for each stage.
   1. This ADR and a note on ADR-012 (documents).
   2. A plan for choosing and adopting the runtime. It states the effect on distribution size, whether to bundle the runtime or download it later, and the licenses, and is presented in Issue #412 or in a pull request.
   3. The implementation, following the plan.
4. **What to keep** (carried over from 2.6 of ADR-012)
   - A translation failure or a stopped runtime must not drag down the audio route, mute, stop or other translation engines. A failure is reported as a translation failure.
   - Do not log source text or translations. Do not add external communication that the user has not agreed to.
   - Do not download runtimes or models without the user's consent. Pin the version, size and SHA-256 of everything that is downloaded.
   - Record the runtime's license, and whether it may be redistributed, in `NOTICE.md` and the license register.
   - Do not change the default translation engine or model. TranslateGemma is used only when the user chooses it.
5. **Gated weights and terms**: before downloading, show the Gemma Terms of Use, the prohibited use policy and the fact that these conditions also apply to the people who use the model, and download only after getting the user's consent. How the weights are obtained (the official weights with the user's token, or a published conversion that comes with the terms) is decided in the stage 2 plan. If the design takes a token, keep it in the OS credential store (ADR-013), attach it only to requests to `huggingface.co`, and do not log it.

## 3. Alternatives considered

| Option | What it is | Why it was not chosen |
|---|---|---|
| (c) Add decoder-only generation to `native/translate-onnx` | Stay within ADR-012 and write generation in-house on top of ONNX Runtime | It would rebuild the generation, quantization and GPU use that LLM runtimes have. The maintenance burden is large |
| (d) Only the user's server | The app has no runner and connects to Ollama and others | Users would have to set up a server. It does not meet the request to run inside the app. The way the app currently sends LLM translation requests does not match TranslateGemma's template ((d) in [Paths](../records/translategemma.md)) |
| Do not add TranslateGemma | Keep only encoder-decoder models such as NLLB-200 | It does not meet the aim of Issue #412, which is to give more choice in translation quality |

## 4. Consequences

**Gains**

- A way opens to use TranslateGemma (55 languages) without a server of the user's own.
- LLM generation is expected to need less maintenance than writing a runner in-house.

**Costs and risks**

- There is one more inference runtime. Distribution, version tracking, vulnerability response, per-OS builds and combinations of GPU execution providers all grow by that runtime (1.1 of ADR-012).
- Even the 4-bit 4B model has about 3 GB of weights. It runs on the same PC as VRChat, speech recognition and TTS, so it can put pressure on memory and VRAM.
- The redistribution conditions of the Gemma terms (section 3.1) and the prohibited use policy have to be kept both on the download screen and on the distributing side.

## 5. Verification / Acceptance criteria

Before the product takes this in at stage 3, confirm the following. If they cannot be confirmed, revisit this exception (6).

| Aspect | What to confirm | How |
|---|---|---|
| Conditions in 2.1 | The chosen runtime is clearly better than in-house generation (c) in speed, memory or maintenance | The stage 2 plan gives the compared values and the measurement environment |
| Performance | Load time of 4B, peak memory and VRAM, and time per utterance, measured while running alongside VRChat, speech recognition and TTS | Measure on real Windows and Linux machines (2.6 and 2.7 of ADR-012) |
| Quality | Translation quality is no worse than NLLB-200 and M2M100 | Measure in line with the existing comparison (the WMT20 directions) |
| Safety | If the runtime crashes, the audio route, mute, stop and other translation engines are not affected | A test that crashes a fake runtime |
| Distribution and licenses | Licenses of the runtime and the model, whether they may be redistributed, pinned versions and SHA-256, records in `NOTICE.md` and the license register | The existing download rules, `tools/rust_licenses.py` and others |
| Consent | Before downloading, the Gemma terms and the prohibited use policy are shown, and nothing is downloaded without consent | Tests of the download screen |

## 6. Revisit triggers

- When the chosen runtime does not meet the conditions in 5.
- When `native/translate-onnx` or ONNX Runtime can run decoder-only LLMs fast enough.
- When updates to the chosen runtime stop, its license changes or a serious vulnerability is found in it.
- When the Gemma terms or the distribution conditions of TranslateGemma change.
- When another decoder-only translation LLM is added (check whether it falls within this exception).

## 7. Open questions

- Which runtime to use (ONNX Runtime GenAI, llama.cpp or another). Stage 2 presents this together with the distribution size, whether to bundle or download later, the licenses and GPU handling.
- How to obtain the weights (the user's token, a published conversion that comes with the terms, or both), and the screen for agreeing to the terms.
- Whether to run the runtime as a separate process or build it into the core.
- Whether to limit the size that runs inside the app to 4B.
- Section 2.4 of ADR-012 asks an exception ADR to state the distribution size, dependencies, VRAM, owner and update policy. These depend on the runtime, so they are presented in the stage 2 plan and added to this ADR as a note.

---

# ADR-015: TranslateGemma の翻訳を LLM 用の実行基盤で動かす（ADR-012 の例外）（日本語版）

Status: 採用（2026-11-19）。TranslateGemma のような decoder-only の翻訳の LLM を、LLM 用の実行基盤で動かすことを ADR-012 の例外とする。どの実行基盤にするかはこの ADR では決めない（7）。
Date: 2026-11-19
Decision owners: リポジトリの保守担当者
Related: Issue #412、PR #643、[ADR-012](adr-012-audio-ai-runtime-consolidation.md)、[TranslateGemma を翻訳に使う道筋](../records/translategemma.md)、[ライセンス台帳](../internals/licensing.md)、[モデルの取得](../internals/model-downloads.md)、`native/translate-onnx`、`NOTICE.md`

この ADR の「アプリ」は本リポジトリのアプリを指す。表示名は ASTAROT（ADR-011）で、識別子は VRCT-VOX のままである。

> **段階 2 の注記**（2026-11-19）：実行基盤の選定と導入の計画（提案）を[翻訳の LLM の実行基盤の選定と導入の計画](../records/translation-llm-runtime-plan.md)に書いた。推奨は llama.cpp の `llama-server` を別のプロセスで動かし、同梱せずに選んだときに取得する形である。決まったら、この注記の下に決定を足す。本文は書き換えていない。

> **決定の注記**（2026-12-23。[計画](../records/translation-llm-runtime-plan.md)の8節にある2026-11-19の決定を記録する）：実行基盤はllama.cppとする。`llama-server`を別のプロセスで動かし、配布物には入れない。利用者がTranslateGemmaを選び、取得の画面で同意したあとに、llama.cppのGitHubのReleaseから固定した版を取得する。出すのはVulkan版だけで、CPUだけで動かすときも同じ版を使う。これで7節の1つめと3つめの項目に答えた。重みの形と量子化（計画の8節の3と6）は、2026-12-23の時点で決定の記録がない。大きさ、ライセンス、VRAMの値は、計画と[ライセンス台帳](../internals/licensing.md)にある。

## 1. Context（背景）

### 1.1 ADR-012 の分担

ADR-012 の 2.2 はローカル翻訳の推論の担当を ONNX Runtime とした。2.5 は、翻訳の ONNX のモデルを足すことは音声 AI の例外の手続きの対象外だが、既存の ONNX Runtime の上で動くことを求めるとした。新しい推論の基盤を足すには、6.2 のとおり例外ごとの ADR で承認する。

### 1.2 TranslateGemma と今の実行部

TranslateGemma は Google の翻訳用の LLM で、Gemma 3 をもとにした decoder-only のモデルである（4B、12B、27B）。2026-11-19 の develop のローカル翻訳の実行部（`native/translate-onnx`）は、encoder-decoder の M2M100 と NLLB-200 だけを読む（`bundle.rs` の `ARCHITECTURES`）。decoder-only の生成、LLM の KV キャッシュ、4 ビットの量子化の演算、チャットのテンプレートを持たない。

Issue #412 では実行の経路を4つ比べた（[TranslateGemma を翻訳に使う道筋](../records/translategemma.md)）。

| 経路 | 中身 |
|---|---|
| (a) ONNX Runtime GenAI | ONNX Runtime の上に LLM の生成を足すライブラリ |
| (b) GGUF の実行基盤（llama.cpp など） | GGUF の形の LLM を動かす実行基盤 |
| (c) `native/translate-onnx` に decoder-only の生成を足す | 今の ONNX Runtime のまま、LLM の生成を自前で書く |
| (d) 利用者のサーバーにつなぐ | Ollama などに翻訳のカタログの API 系でつなぐ。アプリは実行部を持たない |

2026-11-19 に保守担当者が、(a) か (b) のような LLM 用の実行基盤で動かすことを決めた（Issue #412 と PR #643 の決定の記録）。これは ADR-012 の 2.2 の分担の外なので、例外として扱う。

### 1.3 重みの入手

公式の重みは Hugging Face でゲート付きで、取得には Hugging Face のアカウントと Gemma の規約への同意が要る。重みと、そこから作ったものは Gemma Terms of Use に従い、禁止用途のポリシーは使う人にも及ぶ。アプリのモデルの取得はログインの要らない固定の取得だけを扱っている。保守担当者は、ゲート付きの重みの規約への同意の扱いも実装の範囲に入れると決めた。

## 2. Decision（決定）

1. **例外とする範囲**：TranslateGemma のような decoder-only の翻訳の LLM を、アプリの中で LLM 用の実行基盤で動かすこと。ほかのローカル翻訳（M2M100、NLLB-200、今後の encoder-decoder のモデル）は、これまでどおり ONNX Runtime（`native/translate-onnx`）で動かす。音声 AI の推論（ASR、TTS、VAD など）の分担は変えない。
2. **例外とする理由**（ADR-012 の 2.1 の2つの条件）
   - 既存の基盤で実現できない技術的な理由：今の実行部は encoder-decoder の形だけを動かす。decoder-only の LLM には、KV キャッシュを持つ生成、4 ビットの重みの演算、チャットのテンプレートの組み立てが要る。これらを ONNX Runtime の上に自前で書く案 (c) は、LLM の実行基盤がすでに持つ機能を作り直すことになる。speech.cpp は機械翻訳を扱わない（ADR-012 の 5 の非目標）ので、上流への貢献の道もない。
   - 性能、保守、配布の優位性：LLM 用の実行基盤は LLM の量子化、GPU の利用、メモリーの扱いを持ち、Gemma 3 系の変換がすでに出回っている。自前の生成より保守の負担が小さく、速さとメモリーで有利だと見込む。この見込みは、段階 2 の計画で選ぶ実行基盤について、計測で確かめる（5）。
3. **段階**：例外の範囲で、次の順に進める。段階ごとにプルリクエストを分ける。
   1. この ADR と、ADR-012 への注記（文書）。
   2. 実行基盤の選定と導入の計画。配布の大きさへの影響、同梱するか後から取得するか、ライセンスを明記し、Issue #412 かプルリクエストで示す。
   3. 計画に沿った実装。
4. **守ること**（ADR-012 の 2.6 を引き継ぐ）
   - 翻訳の失敗や実行基盤の停止で、音声の経路、ミュート、停止、ほかの翻訳エンジンを巻き込まない。失敗は翻訳の失敗として知らせる。
   - 翻訳する文と訳文をログに出さない。外部への無断の通信を増やさない。
   - 実行基盤とモデルは、利用者の同意なしに取得しない。取得するものは版、大きさ、SHA-256 を固定する。
   - 実行基盤のライセンスと再配布の可否を、`NOTICE.md` とライセンス台帳に記録する。
   - 既定の翻訳エンジンとモデルは変えない。TranslateGemma は利用者が選んだときだけ使う。
5. **ゲート付きの重みと規約**：取得の前に、Gemma Terms of Use と禁止用途のポリシー、その条件が使う人にも及ぶことを示し、利用者の同意を得てから取得する。重みの入手の形（利用者のトークンで公式の重みを取るか、規約を添えて公開した変換を取るか）は段階 2 の計画で決める。トークンを受け取る形にするときは、OS の資格情報ストアに置き（ADR-013）、`huggingface.co` への要求だけに付け、ログに出さない。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| (c) `native/translate-onnx` に decoder-only の生成を足す | ADR-012 の範囲のまま、ONNX Runtime の上で生成を自前で書く | LLM の実行基盤が持つ生成、量子化、GPU の利用を作り直すことになる。保守の負担が大きい |
| (d) 利用者のサーバーだけにする | アプリは実行部を持たず、Ollama などにつなぐ | 利用者がサーバーを用意する必要がある。アプリの中で動かす要望に応えない。今の LLM の翻訳の送り方は TranslateGemma のテンプレートと合わない（[道筋](../records/translategemma.md)の (d)） |
| TranslateGemma を入れない | NLLB-200 などの encoder-decoder だけにする | 翻訳の質の選択肢を増やすという Issue #412 の目的に応えない |

## 4. Consequences（影響）

**得るもの**

- TranslateGemma（55 言語）を、利用者のサーバーなしで使える道ができる。
- 実行部を自前で書くより、LLM の生成の保守が小さくなる見込み。

**負担とリスク**

- 推論の基盤が1つ増える。配布、版の追従、脆弱性への対応、OS ごとのビルド、GPU の実行プロバイダの組み合わせを、その基盤の分だけ持つ（ADR-012 の 1.1）。
- 4B の 4 ビットでも重みは約 3 GB ある。VRChat、音声認識、読み上げと同じ PC で動かすので、メモリーと VRAM を圧迫しうる。
- Gemma の規約の再配布の条件（3.1 節）と禁止用途のポリシーを、取得の画面と配る側の両方で守る必要がある。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

段階 3 で製品に入れる前に、次を確かめる。確かめられないときは、この例外を見直す（6）。

| 観点 | 確かめること | 方法 |
|---|---|---|
| 2.1 の条件 | 選んだ実行基盤が、(c) の自前の生成より速さかメモリーか保守で明らかに有利なこと | 段階 2 の計画に、比べた値と計測の環境を書く |
| 性能 | 4B の読み込みの時間、メモリーと VRAM の最大値、1発話の時間。VRChat、音声認識、読み上げと同時に動かした値 | Windows と Linux の実機で測る（ADR-012 の 2.6、2.7） |
| 品質 | 訳の質が NLLB-200 と M2M100 より悪くならないこと | 既存の比較（WMT20 の方向）にそろえて測る |
| 安全性 | 実行基盤が落ちても、音声の経路、ミュート、停止、ほかの翻訳エンジンが影響を受けないこと | 偽の実行基盤を落とす試験 |
| 配布とライセンス | 実行基盤とモデルのライセンス、再配布の可否、版と SHA-256 の固定、`NOTICE.md` と台帳の記録 | 既存の取得の決まりと `tools/rust_licenses.py` など |
| 同意 | 取得の前に Gemma の規約と禁止用途のポリシーを示し、同意がなければ取得しないこと | 取得の画面の試験 |

## 6. Revisit triggers（見直す条件）

- 選んだ実行基盤が 5 の条件を満たさなかったとき。
- `native/translate-onnx` か ONNX Runtime が decoder-only の LLM を十分な速さで動かせるようになったとき。
- 選んだ実行基盤の更新が止まったとき、ライセンスが変わったとき、深刻な脆弱性が見つかったとき。
- Gemma の規約や TranslateGemma の配布の条件が変わったとき。
- ほかの decoder-only の翻訳の LLM を足すとき（この例外の範囲に入るかを確かめる）。

## 7. 未決のこと

- どの実行基盤にするか（ONNX Runtime GenAI、llama.cpp、ほか）。配布の大きさ、同梱するか後から取得するか、ライセンス、GPU の扱いと合わせて段階 2 で示す。
- 重みの入手の形（利用者のトークン、規約を添えて公開した変換、その両方）と、規約への同意の画面。
- 実行基盤を別のプロセスで動かすか、中核に組み込むか。
- アプリの中で動かす大きさを 4B だけにするか。
- ADR-012 の 2.4 は例外の ADR に配布の大きさ、依存、VRAM、担当、更新の方針を書くよう求めている。これらは実行基盤によって決まるので、段階 2 の計画で示し、この ADR の注記として足す。
