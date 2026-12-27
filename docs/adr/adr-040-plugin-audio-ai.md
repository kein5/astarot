---
date: 2026-12-27
status: accepted
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-12-27
evidence:
  - docs/adr/adr-040-plugin-audio-ai.md
  - native/core/src/plugin/mod.rs
  - docs/adr/adr-023-final-text-plugins.md
---
# ADR-040: Limit audio AI plugins to the user's microphone

[日本語版](#adr-040-音声aiに渡す音源を本人のマイクに限る日本語版)

Decision owners: the repository maintainers

Related: [ADR-023](adr-023-final-text-plugins.md), [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [ADR-034](adr-034-resident-plugins-inputs-events-and-actions.md)

## 1. Context

5-5 (C) needs continuous audio for recognition or voice conversion. A runtime may retain GPU memory after stop.

## 2. Decision

Apply ADR-038 microphone consent. Accept only the user's microphone and one declared result type per node, transcription or validated PCM. Keep partial transcripts out of final-text sinks. Require independent network and GPU disclosure under ADR-036 and retain the ADR-012 distribution boundary.

Apply the shared transport, consent, resource and isolation requirements in [ADR-036](adr-036-plugin-tts.md).

## 3. Alternatives considered

Allowing speaker input even for local recognition would expose other people's voices.

## 4. Consequences

Stop cancels inference, closes pipes, terminates descendants and releases GPU resources. Drop stale results and never substitute the original voice.

## 5. Verification / Acceptance criteria

Simulate a hung worker with descendants and late partial text. Check stop, GPU release, source rejection and output permissions before restart.

## 6. Revisit triggers

Revisit if resource release cannot be verified for a supported runtime.

## 7. Open questions

Measure startup and shutdown deadlines per runtime class.

---

# ADR-040: 音声AIに渡す音源を本人のマイクに限る（日本語版）

## 1. Context（背景）

5-5（C）の認識や声質変換には連続した音声が要る。停止後もランタイムがGPUメモリを使い続けるおそれがある。

## 2. Decision（決定）

ADR-038の同意を得て本人のマイクだけを使う。ノードごとに認識文か検証済みPCMの一方を宣言し、途中の認識文は確定文の出力先に送らない。外部通信とGPUはADR-036に従って個別に説明し、配布にはADR-012の条件を守る。

転送と同意、資源表示と隔離の共通条件は[ADR-036](adr-036-plugin-tts.md)に従う。

## 3. Alternatives considered（検討した案）

端末内での認識でも、スピーカー入力を許すと他者の声が渡ってしまう。

## 4. Consequences（影響）

停止時は推論を中断してパイプを閉じ、子孫プロセスを終了してGPU資源を解放する。遅れた結果を捨て、生の声を代わりに流さない。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

子プロセスが応答せず孫プロセスが残る場合と、途中の認識文が遅れて届く場合を試す。再開前に停止とGPUの解放、音源の拒否と出力許可を確かめる。

## 6. Revisit triggers（見直す条件）

対応するランタイムで資源の解放を確認できないときは見直す。

## 7. 未決のこと

ランタイムの種類ごとに起動と終了の制限時間を実測で決める。
