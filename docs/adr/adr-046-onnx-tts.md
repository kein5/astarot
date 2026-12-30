---
date: 2026-12-30
status: accepted
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-12-30
evidence:
  - docs/adr/adr-046-onnx-tts.md
  - docs/adr/adr-012-audio-ai-runtime-consolidation.md
  - tools/runtime_libraries.py
  - native/tts/src/scheduler.rs
---
# ADR-046: Run mili-tts and K2-3481 with ONNX Runtime

[日本語版](#adr-046-mili-tts-と-k2-3481-を-onnx-runtime-で動かす日本語版)

Decision owners: ASTAROT maintainers  
Related: ADR-012 §2.4, ADR-019, ADR-031

## 1. Context

At ASTAROT 4ad3b998 the bundled speech.cpp v0.20.3 lacks the phoneme layouts and synthesis paths for mili-tts, chibi-tts and Tiny Voca.

These voices need language-specific readings and 24 kHz mono output.

The Rust app already ships ONNX Runtime 1.31.0 for other features.

## 2. Decision

Limit the exception to ADR-012 §§2.2–2.4 to mili-tts suqing and K2-3481 (Japanese, US English and Mandarin) on Windows and Linux x64.

Use the existing CPU library without a GPU or Python.

Run reviewed ONNX graphs locally and keep pronunciation rules in Rust.

Seek separate review for any neural reader.

Preserve download consent, stop, mute and independent RVC controls.

Cancel queued audio on failure and report the error without switching voices.

## 3. Alternatives considered

A speech.cpp port needs three new synthesis paths or adapters.

Using the published English and Mandarin graphs would also require upstream coordination.

No upstream rejection is assumed.

Existing voices and DSP cannot reproduce these trained speakers.

Shipping a separate PyTorch runtime would duplicate inference dependencies.

## 4. Consequences

The design adds no second ORT library.

Each converted FP32 graph costs about 21.4 MB.

Tiny Voca INT4 costs 4.18 MB for English and 4.30 MB for Mandarin before dictionaries.

The Linux prototype used one CPU thread.

The first Japanese example took 238 ms to load.

The next 20 runs after the first inference averaged 7.5 ms.

Prepare up to four sessions in the background before switching voices.

The maintainers own the exporter, dictionary notices and security fixes.

Pin files by hash, limit input sizes and rerun reference tests on every model or ORT update.

## 5. Verification / Acceptance criteria

On both systems test offline use after consent and corrupt downloads.

Check phonemes, durations and finite samples.

Measure playback delay and memory.

Cancel during inference and playback.

Require listening tests for INT4 timing changes.

Verify Apache-2.0 notices and dictionary terms before distribution.

## 6. Revisit triggers

Review the exception if speech.cpp gains support, a security fix is unavailable or maintenance and download costs outweigh reuse.

Disable affected voices if a safe update is unavailable.

## 7. Open questions

Before distribution the maintainers must compare native alternatives on both platforms.

Measure latency, memory, package size and maintenance cost.

Stage 1 did not establish a speed advantage over a port.

Decide reader coverage and INT4 defaults in the language PRs.

---

# ADR-046: mili-tts と K2-3481 を ONNX Runtime で動かす（日本語版）

判断者は ASTAROT の保守担当者。関連する判断は ADR-012 の2.4節と ADR-019、ADR-031 にある。

## 1. 背景

ASTAROT 4ad3b998 が同梱する speech.cpp v0.20.3 には mili-tts、chibi-tts、Tiny Voca の音素定義と合成処理がない。各言語の読みと24 kHzのモノラル出力が必要になる。Rust 版のアプリはほかの機能で ONNX Runtime 1.31.0 を同梱している。

## 2. 判断

ADR-012 の2.2～2.4節の例外は Windows と Linux の x64 で mili-tts の suqing と K2-3481（日本語・米国英語・普通話）を使う場合に限る。既存の CPU 版を使い、GPU と Python は必要としない。確認済みの ONNX を端末で実行し、読みの規則は Rust で処理する。

読みの推論モデルは別途審査する。取得時の同意と停止、ミュート、RVC の独立操作を維持する。

失敗時は再生待ちの音声を破棄し、声を切り替えずにエラーを知らせる。

## 3. 検討した代案

speech.cpp に移植する場合は3系統の合成処理か接続処理を追加し、英中の公開モデルを使えるよう上流と調整する必要がある。上流が断ったという事実はない。

既存の声や信号処理だけでは学習済みの話者を再現できない。PyTorch を別に配ると推論用の依存が増える。

## 4. 影響

ORT の追加同梱は不要。変換した FP32 は1声約21.4 MBで、Tiny Voca の INT4 は辞書を除き英語4.18 MB、中国語4.30 MBとなる。

Linux の試作版で CPU 1スレッドを使った。日本語の最初の例では読み込みに238 msかかり、再利用時は20回平均で7.5 msだった。

声を切り替える前にバックグラウンドで最大4件のセッションを用意する。保守担当者が変換器と辞書の表示義務を管理し、脆弱性に対処する。

ハッシュでファイルを固定し、入力の長さを制限する。モデルか ORT を更新するたびに基準出力と照合する。

## 5. 検証と受け入れ条件

両 OS で同意後のオフライン利用と破損時の動作を試す。音素と長さを照合し、波形が有限値かを調べる。

再生開始までの時間とメモリを測り、推論中と再生中に停止する。INT4 の長さの差は試聴でも確かめる。配布前に Apache-2.0 の表示と辞書の条件を確認する。

## 6. 見直す条件

speech.cpp が対応したときや脆弱性を直せないときに見直す。保守や取得の負担が再利用の利点を上回る場合も同じとする。安全に更新できない声は無効にする。

## 7. 未決事項

配布前に保守担当者が両 OS でネイティブ実装と比較する。対象は再生までの時間とメモリ、配布サイズ、保守の負担とする。

段階1では移植版に対する速度の優位は確かめていない。読みの範囲と INT4 を標準にするかは言語別の PR で決める。
