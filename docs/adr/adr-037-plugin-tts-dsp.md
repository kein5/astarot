---
date: 2026-12-27
status: accepted
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-12-27
evidence:
  - docs/adr/adr-037-plugin-tts-dsp.md
  - native/core/src/plugin/mod.rs
  - docs/adr/adr-023-final-text-plugins.md
---
# ADR-037: Process only synthesized audio after TTS

[日本語版](#adr-037-読み上げ後の加工には合成音声だけを渡す日本語版)

Decision owners: the repository maintainers

Related: [ADR-023](adr-023-final-text-plugins.md), [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [ADR-034](adr-034-resident-plugins-inputs-events-and-actions.md)

## 1. Context

5-2 (A1) adds effects after synthesis. It needs no access to the microphone.

## 2. Decision

Accept only verified synthesized PCM. Return the same number of mono samples at 48 kHz per fixed 20 or 40 ms block. The core selects one size at start. Open A1 and A2 together with separate grants and workers.

Apply the shared transport, consent, resource and isolation requirements in [ADR-036](adr-036-plugin-tts.md).

## 3. Alternatives considered

A mixed output bus would expose other voices and defeat source consent.

## 4. Consequences

Keep output selection in the core. On a deadline miss emit silence. Consecutive overruns stop this branch and clear its queue. Never bypass the effect on failure.

## 5. Verification / Acceptance criteria

Inject a microphone or speaker edge and reject it. Delay successive replies and verify silence, branch stop and uninterrupted independent RVC.

## 6. Revisit triggers

Revisit if measured jitter prevents sustained playback.

## 7. Open questions

Set the consecutive miss threshold from latency tests before release.

---

# ADR-037: 読み上げ後の加工には合成音声だけを渡す（日本語版）

## 1. Context（背景）

5-2（A1）では読み上げた音声に効果を加える。マイクへのアクセスは要らない。

## 2. Decision（決定）

検証済みの合成音声だけを渡す。中核は開始時に48 kHzのモノラルPCMを20 msか40 msの固定長に決め、同じ標本数の応答だけを受け取る。A1とA2は同時に提供し、許可と子プロセスを分ける。

転送と同意、資源表示と隔離の共通条件は[ADR-036](adr-036-plugin-tts.md)に従う。

## 3. Alternatives considered（検討した案）

出力を混ぜて渡すと他者の声が入り、音源ごとに同意を得る意味がなくなる。

## 4. Consequences（影響）

出力先は中核で管理する。期限に遅れたら無音にし、遅れが続いたらこの枝を止めて再生待ちの音声を捨てる。失敗時に加工前の音を流さない。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

マイクやスピーカーからの接続を拒むことを確かめる。応答を連続で遅らせ、無音になって枝が止まり、独立したRVCは続くことを確認する。

## 6. Revisit triggers（見直す条件）

遅延のばらつきで再生が続かないときは見直す。

## 7. 未決のこと

何回続けて遅れたら止めるかは公開前の遅延試験で決める。
