---
date: 2026-12-27
status: accepted
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-12-27
evidence:
  - docs/adr/adr-038-plugin-mic-dsp.md
  - native/core/src/plugin/mod.rs
  - docs/adr/adr-023-final-text-plugins.md
---
# ADR-038: Require separate consent for live microphone effects

[日本語版](#adr-038-生マイクの加工には個別に同意を得る日本語版)

Decision owners: the repository maintainers

Related: [ADR-023](adr-023-final-text-plugins.md), [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [ADR-034](adr-034-resident-plugins-inputs-events-and-actions.md)

## 1. Context

5-3 (A2) can disclose the original voice even if the listener normally hears a converted voice.

## 2. Decision

Open with A1. Require a distinct live-voice grant explaining copying risk and a persistent active indicator. Only an explicitly started, unmuted core.mic may supply blocks under ADR-037. Allow processed output to the approved output or RVC only.

Apply the shared transport, consent, resource and isolation requirements in [ADR-036](adr-036-plugin-tts.md).

## 3. Alternatives considered

Reusing synthesis consent would let an effect read a voice the user never agreed to share.

## 4. Consequences

Mute cuts input immediately and drops pending replies. Apply the same silence and branch stop rules as A1. Never forward dry microphone samples.

## 5. Verification / Acceptance criteria

Refuse mixed and speaker sources. Mute mid-block, revoke access and kill the worker in separate tests. Verify no raw fallback or late output and no automatic restart.

## 6. Revisit triggers

Revisit if source provenance cannot survive graph edits.

## 7. Open questions

Measure mute latency and the overrun threshold with A1.

---

# ADR-038: 生マイクの加工には個別に同意を得る（日本語版）

## 1. Context（背景）

5-3（A2）では、普段は変換後の声しか聞こえない場合でも元の声がプラグインに渡る。

## 2. Decision（決定）

A1と同時に提供する。声を複製される危険を説明して専用の許可を取り、動作中は常に表示する。利用者が開始し、ミュートを解除したcore.micだけからADR-037の条件で音声を渡す。

加工後の出力先は許可済みの出力かRVCに限る。

転送と同意、資源表示と隔離の共通条件は[ADR-036](adr-036-plugin-tts.md)に従う。

## 3. Alternatives considered（検討した案）

合成音声の許可を流用すると、本人が同意していない生の声まで渡ってしまう。

## 4. Consequences（影響）

ミュートしたらすぐに入力を止めて処理中の応答を捨てる。無音にして枝を止める条件はA1と共通にする。生の声を代わりに流さない。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

混合音とスピーカー音声を拒む。処理中のミュートと許可の取り消し、子プロセスの異常終了を別々に試す。生声も遅れた応答も出ず、自動で再開しないことを確かめる。

## 6. Revisit triggers（見直す条件）

グラフを編集したときに音源を追えなくなる場合は見直す。

## 7. 未決のこと

ミュートの遅延と連続して遅れたときの停止条件をA1と一緒に測る。
