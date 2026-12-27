---
date: 2026-12-27
status: accepted
era: rust-core
validity: current
implementation_status: pending
implementation_checked: 2026-12-27
evidence:
  - docs/adr/adr-036-plugin-tts.md
  - native/core/src/plugin/mod.rs
  - docs/adr/adr-023-final-text-plugins.md
---
# ADR-036: Let registered synthesizers return PCM

[日本語版](#adr-036-登録した読み上げエンジンから音声を受け取る日本語版)

Decision owners: the repository maintainers

Related: [ADR-023](adr-023-final-text-plugins.md), [ADR-012](adr-012-audio-ai-runtime-consolidation.md), [ADR-034](adr-034-resident-plugins-inputs-events-and-actions.md)

## 1. Context

5-1 (B1) needs a synthesis result that final-text plugins cannot return.

## 2. Decision

Give the synthesizer only approved final text and declared non-secret parameters. Check the returned mono PCM rate (16, 24 or 48 kHz), block size and stream budget before playback. Keep received text out of synthesis. Ask separately before sending text to a server or routing audio to a virtual microphone.

For all five 0.11.0 uses, keep `core.plugin` and `settings.pluginNodeId`. Preserve ADR-023 for final text and ADR-034 for control. No secrets, app controls or other people's audio. Check source and destination again on graph changes. Require separate capability grants. Show active unmeasured media plugins in the resource forecast.

Use dedicated length-prefixed pipes (5-0, `native/core/src/plugin/media.rs`). Only measurements can justify shared memory. The core fixes block sizes, enforces deadlines and image limits, and cancels blocked I/O on stop. Do not enable any route by loading a graph.

Isolate offline workers. External services and GPU workers run outside isolation only after explicit consent explaining access and risks, with a continuous indicator. If isolation fails, refuse launch. If a platform cannot both run the fixture and deny network and file probes or cannot stop it reliably, reconsider isolation for that platform. The fallback requires minimization, separate consent and continuous disclosure. Never downgrade silently.

User-registered external runtimes that ASTAROT neither ships, retrieves nor maintains fall outside ADR-012 sections 2.3 and 2.4. Bundled, catalog-distributed or officially maintained audio AI runtimes still require an exception ADR even as plugins. Section 2.6 safety, stop and resource rules always apply.

## 3. Alternatives considered

A separate workflow kind for each engine would tie saved graphs to the installed engines. Keep the existing plugin identity.

## 4. Consequences

Cancellation kills the worker and discards queued samples. A bad reply stops the branch without a second request to another engine.

## 5. Verification / Acceptance criteria

Try a wrong rate, an endless stream and a late reply after stop. Verify silence and no retry. Reject a received-text route before launch.

For Linux x86-64 run `sh tests/plugin-media/run.sh` with static libc, libseccomp headers and Landlock ABI 3 or later. This tests a static fixture only.

Windows AppContainer remains untested. Create a temporary profile without network capabilities or loopback exemptions. Grant its SID read and execute on the fixture alone. Start suspended with SECURITY_CAPABILITIES and an explicit pipe handle list, assign a kill-on-close Job Object, then resume. Confirm the token is an AppContainer. Echo synthetic PCM and RGBA, try loopback and external TCP against controlled listeners and read and write outside the grant. Require successful echo and denied probes. Stall a child, close the job, verify no descendants or late output and delete the profile and ACLs. Repeat from the installed package.

## 6. Revisit triggers

Revisit if a new output format cannot fit bounded PCM blocks.

## 7. Open questions

Measure the stream budget and cancellation deadline before enabling playback.

---

# ADR-036: 登録した読み上げエンジンから音声を受け取る（日本語版）

## 1. Context（背景）

確定文プラグインからは、5-1（B1）で必要な合成音声を受け取れない。

## 2. Decision（決定）

読み上げエンジンに渡すのは許可済みの確定文と宣言済みの非秘密パラメーターに限る。再生前にモノラルPCMの周波数（16、24、48 kHzのいずれか）とブロック長と総量を検査する。受信文は読み上げない。

サーバーへの送信と仮想マイクへの出力には個別に同意を得る。

0.11.0では5用途とも`core.plugin`と`settings.pluginNodeId`を使う。確定文にはADR-023を適用し、制御にはADR-034を適用する。秘密情報もアプリの制御権も他者の声も渡さない。

グラフを変更したら音源と出力先を再検査する。能力ごとに同意を得る。資源の使用量を測っていない音声・画面プラグインが動いていれば資源表示に明記する。

専用パイプで長さ付きフレームを送る（5-0、`native/core/src/plugin/media.rs`）。共有メモリは実測で必要と分かった場合に限る。中核がブロック長を固定し、処理期限と画像の上限を守らせ、停止時に入出力待ちを解除する。

グラフを読み込んだだけでは経路を有効にしない。オフライン用途は隔離する。外部連携とGPUは隔離できない範囲と危険を説明して明示的な同意を取り、動作中は常に表示する。

隔離に失敗したら起動を拒む。試験用プログラムの実行と通信・ファイル操作の拒否を両立できない場合や、確実に停止できない場合はOSごとに隔離を見直す。隔離を外す場合もデータの最小化と能力別の同意と常時表示を必須とし、自動では切り替えない。

利用者が登録し、ASTAROTが同梱も取得も保守もしない外部ランタイムにはADR-012の2.3と2.4を適用しない。同梱やカタログ配布、公式保守の対象になる音声AIにはプラグインでも例外ADRを求める。2.6の安全性と停止と資源表示の条件は全用途に適用する。

## 3. Alternatives considered（検討した案）

エンジンごとにノードの種類を増やすと、保存したグラフが導入済みのエンジンに依存する。既存の識別方法を使う。

## 4. Consequences（影響）

取り消したときは子プロセスを終了し、再生待ちの音声を捨てる。不正な応答があれば枝を止め、別のエンジンに送り直さない。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

周波数の違う応答と終わらない音声、停止後の応答を試す。音が出ず再送もないことを確認する。受信文が届く経路は起動前に拒む。

Linux x86-64では静的リンク用のlibcとlibseccompのヘッダーを用意する。Landlock ABI 3以上で`sh tests/plugin-media/run.sh`を実行する。検証対象は静的リンクした試験用プログラムに限る。

WindowsのAppContainerは未検証。ネットワーク能力もループバックの例外もない一時プロファイルを作り、そのSIDには試験用ファイルだけの読み取りと実行を許す。SECURITY_CAPABILITIESと継承するパイプの一覧を指定して一時停止状態で起動する。

閉じると子孫を終了するJob Objectに割り当ててから再開する。トークンがAppContainerであることを確かめる。合成したPCMとRGBAを往復させる。

管理下の宛先へのループバックと外部TCP接続、許可外の読み書きが拒まれることを確かめる。応答しない子を残してジョブを閉じ、子孫も遅れた出力も残らないことを確認する。プロファイルと追加したACLを削除し、配布版でも試す。

## 6. Revisit triggers（見直す条件）

長さを制限したPCMで表せない出力形式が必要になったら見直す。

## 7. 未決のこと

再生を有効にする前に総量の上限と取り消しの制限時間を実測で決める。
