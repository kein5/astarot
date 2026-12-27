---
date: 2026-12-27
status: accepted
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-12-27
evidence:
  - docs/adr/adr-039-plugin-screen-region.md
  - native/core/src/plugin/mod.rs
  - docs/adr/adr-023-final-text-plugins.md
---
# ADR-039: Send only a consented window region

[日本語版](#adr-039-同意を得たウィンドウの指定領域だけを渡す日本語版)

Decision owners: the repository maintainers

Related: [ADR-023](adr-023-final-text-plugins.md), [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [ADR-034](adr-034-resident-plugins-inputs-events-and-actions.md)

## 1. Context

5-4 (D) can expose private content outside the requested region.

## 2. Decision

In addition to registration consent, confirm the window and region on every start. Show capture continuously. Only the core captures, crops first, then scales down and rate limits before sending packed RGBA8. Cap the long edge at 1280 pixels, payload at 4 MiB and rate at two frames per second. Never pass handles or paths.

Apply the shared transport, consent, resource and isolation requirements in [ADR-036](adr-036-plugin-tts.md).

## 3. Alternatives considered

A reusable desktop grant or plugin-side cropping exposes unrelated pixels.

## 4. Consequences

Mark every result Received. Block Chatbox and synthesis downstream. Target loss, replacement, revocation or indicator failure ends capture and discards queued frames. Require a fresh start.

## 5. Verification / Acceptance criteria

Use synthetic border markers to check for leaks. Test high DPI, window replacement, burst capture and restart. Verify bounds and Received propagation through every transform.

## 6. Revisit triggers

Revisit if a capture backend cannot identify the selected window reliably.

## 7. Open questions

Validate these ceilings on each backend before enabling it.

---

# ADR-039: 同意を得たウィンドウの指定領域だけを渡す（日本語版）

## 1. Context（背景）

5-4（D）では指定範囲の外に私的な情報が映り込むおそれがある。

## 2. Decision（決定）

登録時に加え、開始のたびに対象ウィンドウと領域を確認して同意を得る。取得中は常に表示する。中核だけが画面を取得し、指定領域を切り出してから縮小し、送る頻度を制限する。

RGBA8の長辺は1280画素までとする。1枚は4 MiBまで、毎秒2枚までとする。ハンドルやパスは渡さない。

転送と同意、資源表示と隔離の共通条件は[ADR-036](adr-036-plugin-tts.md)に従う。

## 3. Alternatives considered（検討した案）

デスクトップ全体の許可を使い回したり、プラグイン側で切り出したりすると無関係な画素まで渡る。

## 4. Consequences（影響）

結果はすべてReceivedとして扱い、Chatboxへの送信と読み上げを禁止する。対象の消失や入れ替わり、許可の取り消し、取得中の表示の失敗があれば取得を止めて待機中の画像を捨てる。再開には改めて同意を得る。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

領域の外側に目印を置いたテスト画像を使う。高DPIや対象の入れ替わり、連続取得と再開を試す。上限を守り、変換後もReceivedが残ることを確認する。

## 6. Revisit triggers（見直す条件）

対象ウィンドウを確実に識別できない取得方式があれば見直す。

## 7. 未決のこと

取得方式ごとに上限を検証してから有効にする。
