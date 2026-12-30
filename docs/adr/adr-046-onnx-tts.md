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

This decision covers the local prototype under ADR-012 §2.3 step 4. Product adoption under §2.4 remains subject to the comparison in section 7.

Limit the experiment to mili-tts suqing and K2-3481 (Japanese, US English and Mandarin) on Windows and Linux x64.

Keep the process-wide ORT library selected for translation. Run TTS on the CPU even when translation uses a GPU build. Neither a GPU nor Python is required.

Run reviewed ONNX graphs locally and keep pronunciation rules in Rust.

Seek separate review for any neural reader.

Preserve download consent, stop, mute and independent RVC controls.

Cancel queued audio on failure and report the error without switching voices.

## 3. Alternatives considered

Neither the bundled [model list](https://github.com/nyosegawa/speech.cpp/blob/5397d2bc8bd61063ac279468cf1a88ce381746e6/docs/models.md) nor the families at upstream revision 94dd8f5f include these models. Suqing already comes in GGUF, but the container supplies neither the phoneme mapping nor the synthesis code. We have not verified GGUF conversion for either K2 family.

A speech.cpp port needs three new synthesis paths or adapters. It cannot serve as the reference for this experiment until those paths exist. The ONNX graphs can be checked directly against the original implementations.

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

Creating sessions at app startup costs memory even when nobody uses these voices. Start a background load only when a node or workflow turns on a voice or switches to it. Share one session per voice until the last active input releases it.

Return a not-ready error for speech requested during loading. Discard that request so it cannot play later. Switching to an idle voice still costs one session load before the first PCM is available.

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

Before approving product use, record the feasibility of an upstream port and compare native alternatives on both platforms in a follow-up ADR.

Measure latency, memory, package size and maintenance cost.

Stage 1 did not establish a speed advantage over a port.

Decide reader coverage and INT4 defaults in the language PRs.

---

# ADR-046: mili-tts と K2-3481 を ONNX Runtime で動かす（日本語版）

判断者は ASTAROT の保守担当者。関連する判断は ADR-012 の2.4節と ADR-019、ADR-031 にある。

## 1. 背景

ASTAROT 4ad3b998 が同梱する speech.cpp v0.20.3 には mili-tts、chibi-tts、Tiny Voca の音素定義と合成処理がない。各言語の読みと24 kHzのモノラル出力が必要になる。Rust 版のアプリはほかの機能で ONNX Runtime 1.31.0 を同梱している。

## 2. 判断

今回は ADR-012 の2.3節の手順4に沿ってローカルでの試作に使う方式を決めた。2.4節に基づく製品への採用には7節の比較が必要になる。

試作は Windows と Linux の x64 で mili-tts の suqing と K2-3481（日本語・米国英語・普通話）を使う場合に限る。翻訳用に選んだ ORT ライブラリを共有する。翻訳が GPU 版を使う場合も読み上げは CPU で動かす。GPU と Python は必須ではない。確認済みの ONNX を端末で実行し、読みの規則は Rust で処理する。

読みの推論モデルは別途審査する。取得時の同意と停止、ミュート、RVC の独立操作を維持する。

失敗時は再生待ちの音声を破棄し、声を切り替えずにエラーを知らせる。

## 3. 検討した代案

[同梱版の一覧](https://github.com/nyosegawa/speech.cpp/blob/5397d2bc8bd61063ac279468cf1a88ce381746e6/docs/models.md)にも上流の 94dd8f5f の実装にも対象のモデルはない。suqing は GGUF で配布されているが、形式が同じでも音素の対応表と合成処理が必要になる。K2 の2系統は GGUF に変換できるか未確認。

移植が済むまで speech.cpp では元の実装と照合できない。ONNX は元の実装と直接照合できる。

speech.cpp に移植する場合は3系統の合成処理か接続処理を追加し、英中の公開モデルを使えるよう上流と調整する必要がある。上流が断ったという事実はない。

既存の声や信号処理だけでは学習済みの話者を再現できない。PyTorch を別に配ると推論用の依存が増える。

## 4. 影響

ORT の追加同梱は不要。変換した FP32 は1声約21.4 MBで、Tiny Voca の INT4 は辞書を除き英語4.18 MB、中国語4.30 MBとなる。

Linux の試作版で CPU 1スレッドを使った。日本語の最初の例では読み込みに238 msかかり、再利用時は20回平均で7.5 msだった。

アプリ起動時にセッションを作ると、声を使わない間もメモリを消費する。ノードやワークフローをオンにしたときと声を切り替えたときに、使う声だけを別スレッドで読み込む。同じ声のセッションは共有し、最後の入力が使い終わったら解放する。

読み込み中の要求には準備中と知らせ、その要求は破棄する。使っていなかった声に切り替えた場合は最初の PCM が届くまでにセッションの作成時間がかかる。

保守担当者が変換器と辞書の表示義務を管理し、脆弱性に対処する。

ハッシュでファイルを固定し、入力の長さを制限する。モデルか ORT を更新するたびに基準出力と照合する。

## 5. 検証と受け入れ条件

両 OS で同意後のオフライン利用と破損時の動作を試す。音素と長さを照合し、波形が有限値かを調べる。

再生開始までの時間とメモリを測り、推論中と再生中に停止する。INT4 の長さの差は試聴でも確かめる。配布前に Apache-2.0 の表示と辞書の条件を確認する。

## 6. 見直す条件

speech.cpp が対応したときや脆弱性を直せないときに見直す。保守や取得の負担が再利用の利点を上回る場合も同じとする。安全に更新できない声は無効にする。

## 7. 未決事項

製品への採用を承認する前に上流への移植の可否を調べ、両 OS でネイティブ実装と比較する。結果は後続の ADR に記録する。対象は再生までの時間とメモリ、配布サイズ、保守の負担とする。

段階1では移植版に対する速度の優位は確かめていない。読みの範囲と INT4 を標準にするかは言語別の PR で決める。
