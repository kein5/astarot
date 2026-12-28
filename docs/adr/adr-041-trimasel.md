---
date: 2026-12-27
status: superseded
era: rust-core
validity: replaced
validity_note: "Replaced on 2026-12-28 (Issue #3047): integration direction reversed to TRIMASEL -> ASTAROT input under ADR-044, and the ASTAROT -> TRIMASEL output node was removed."
superseded_by:
  - ADR-044
implementation_status: partial
implementation_note: "Replaced by ADR-044; the output client described here was removed and replaced by the local IPC input receiver."
implementation_checked: 2026-12-28
evidence:
  - docs/adr/adr-041-trimasel.md
  - docs/adr/adr-044-trimasel-input.md
  - native/core/src/controller/live/trimasel.rs
---
# ADR-041: Send text to TRIMASEL for review over local IPC

[日本語版](#adr-041-ローカルipcでtrimaselに確認用の文を渡す日本語版)

Related: [Live CLI](adr-029-live-graph-cli-and-shipping-contract.md), [Chatbox](adr-025-chatbox-sending-starts-off.md)

> **Status note (2026-12-28, Issue #3047)**: Superseded by [ADR-044](adr-044-trimasel-input.md). The maintainers reversed the TRIMASEL integration direction to one-way TRIMASEL -> ASTAROT text input and removed the ASTAROT -> TRIMASEL output node described below.

## 1. Context

For 0.11.0, users of the Rust desktop app need a way to review their words in TRIMASEL before sending them to VRChat.

## 2. Decision

Offer a separate output in the graph. Connect microphone recognition or typed chat directly and turn the output on. Send the original final text once per message. Leave direct chatbox output off to review every line first. Each existing route keeps its own switch.

TRIMASEL runs separately and handles conversion, confirmation and any subsequent send. We do not bundle it or require its receiver for TRIMASEL 1.0.0. Reuse the live CLI byte streams and framing without enabling CLI control.

### Protocol 1

Open one connection per line. Both ends run as the same user.

- Linux uses `$XDG_RUNTIME_DIR/trimasel/astarot.sock` (directory 0700, socket 0600). Both peers check the UID with SO_PEERCRED.
- Windows uses the byte pipe `\\.\pipe\trimasel-astarot-<SID>` with the current user's SID, a user-only DACL, first-instance protection and remote clients rejected. On startup the receiver atomically writes 16 random bytes as 32 lowercase hex characters without a newline to `%LOCALAPPDATA%\TRIMASEL\astarot.nonce` with a user-only DACL. Remove it on shutdown.

Use LF-terminated UTF-8 JSON. Limits exclude LF. The receiver speaks first.

1. Receiver (up to 1,024 bytes) sends `{"protocol":1,"ready":true}`. On Windows include the string field `nonce`. ASTAROT checks it before sending text.

2. ASTAROT sends `{"kind":"review","text":"..."}` (up to 256 KiB including JSON escaping). Treat the text as data.

3. Once the review queue accepts the line, reply `{"ok":true}`. Otherwise reply `{"ok":false}`. Close after the reply (up to 1,024 bytes). Acceptance says nothing about delivery to VRChat.

## 3. Alternatives considered

A plugin would tie the two applications together. A network listener would allow connections beyond the local IPC boundary.

## 4. Consequences

A missing endpoint covers an absent, stopped or incompatible installation. Start a compatible receiver manually. A busy Windows pipe gets one second to connect. The exchange has a separate one-second deadline.

On failure report an output error without the text. A lost reply leaves acceptance uncertain. Never retry automatically, launch the app or fall back to OSC.

## 5. Verification / Acceptance criteria

Check exact text, rejection, cancellation and missing peers with a local receiver. Check that existing routes work independently and that private inputs cannot reach this output.

## 6. Revisit triggers

Revisit the protocol before adding other sources or returning converted text.

## 7. Open questions

Confirm interoperability with the independently released receiver on both systems.

---

# ADR-041: ローカルIPCでTRIMASELに確認用の文を渡す（日本語版）

関連文書は[ライブCLI](adr-029-live-graph-cli-and-shipping-contract.md)と[チャット欄](adr-025-chatbox-sending-starts-off.md)です。

> **状態の注記（2026-12-28、Issue #3047）**：[ADR-044](adr-044-trimasel-input.md) で置き換えました。保守担当者の決定により、TRIMASEL 連携は TRIMASEL → ASTAROT の片方向テキスト入力へ反転し、以下の出力ノードは廃止しました。

## 1. Context（背景）

0.11.0では、Rust製のデスクトップアプリで入力した文をVRChatに送る前にTRIMASELで確認できるようにします。

## 2. Decision（決定）

グラフの出力にTRIMASELを追加します。マイクの音声認識かチャット入力を直接つないでオンにすると、確定した原文を一度だけ渡します。毎回確認したいときは、チャット欄への直接送信をオフにしておきます。

既存の経路は個別に切り替えられます。変換と確認、その後の送信は別アプリのTRIMASELが担当します。

ASTAROTにはTRIMASELを同梱しません。受信機能はTRIMASEL 1.0.0の公開条件に含めません。ライブCLIの通信と行の読み書きを使い、CLIからの操作は有効にしません。

### プロトコル1

同じユーザーのアプリ間で文ごとに接続します。

- Linuxでは `$XDG_RUNTIME_DIR/trimasel/astarot.sock` を使います。ディレクトリの権限は0700、ソケットは0600です。双方がSO_PEERCREDで相手のUIDを確かめます。
- Windowsでは現在のユーザーのSIDを使い、バイト型の名前付きパイプ `\\.\pipe\trimasel-astarot-<SID>` を開きます。最初のインスタンスを保護し、リモート接続を拒否します。

Windowsの受信側は起動時に16バイトの乱数を小文字の16進数32桁にします。末尾に改行を付けずに `%LOCALAPPDATA%\TRIMASEL\astarot.nonce` を一括で置き換え、終了時に削除します。ファイルとパイプのDACLは本人だけにアクセスを許可します。

UTF-8のJSONをLFで区切ります。上限に末尾のLFは含めません。

1. 受信側が先に `{"protocol":1,"ready":true}` を送ります。上限は1,024バイトです。Windowsでは文字列の `nonce` を加え、ASTAROTが照合してから本文を渡します。

2. ASTAROTが `{"kind":"review","text":"..."}` を送ります。エスケープ後のJSON全体で256 KiBまでです。本文はデータとして扱います。

3. 確認待ちの一覧に追加できたら `{"ok":true}` を返し、断るときは `{"ok":false}` を返します。応答は1,024バイト以内で、返したら接続を閉じます。受領してもVRChatへの送信は確定しません。

## 3. Alternatives considered（検討した案）

プラグインにすると両アプリが互いに依存します。ネットワークで接続を待つ方式では、ローカルIPCの範囲を超えて接続できてしまいます。

## 4. Consequences（影響）

接続先がないときは、未導入と未起動と非対応版を区別できません。対応版を手動で起動してください。

Windowsでパイプが使用中のときは接続を1秒待ちます。接続後のやり取りには別に1秒の期限を設けます。

失敗したら本文を含めずに出力エラーを知らせます。応答が途切れると受領したかどうかが分かりません。自動再送や自動起動はせず、OSCへの切り替えもしません。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

ローカルの受信側で本文の一致と拒否を試し、取り消し時と接続先がないときの動作を確かめます。既存の経路が独立して動き、相手の発言が届かないことも確認します。

## 6. Revisit triggers（見直す条件）

入力元を増やすときや変換結果を返すときに見直します。

## 7. 未決のこと

別途公開する受信側と両OSで接続を確かめます。
