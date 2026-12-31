# VRキーボード入力リファレンス

VRキーボードで利用者が確定した文を[プロトコル2](https://github.com/kein5/astarot/blob/9587a3907bb14290b7e4b6254de3a8de854e95d5/docs/internals/vr-keyboard-protocol.md#vrキーボード入力プロトコル2の草案日本語版)でASTAROTに送れます。両方のアプリを同じ端末上で同じOSアカウントで実行してください。ASTAROTはアカウントを確認するため、同じアカウントで動くほかのプロセスからも入力を受け付けます。

ASTAROT 0.12.0では、[ワークフロー](../features/io-flow)に「TRIMASEL 入力」（`core.trimasel_input`）を追加して送り先につなぎます。ノードをオンにしてワークフローを適用してください。ライブCLI操作はオフでも使えます。

## 接続して相手を確認する

文を確定するたびに新しく接続し、ASTAROTからの通知を待ちます。以下の確認に一つでも失敗したら、文を送らずに接続を閉じてください。

### Windows

1. 毎回`%LOCALAPPDATA%\ASTAROT\trimasel-input.nonce`を読みます。内容は小文字のASCII十六進数字32桁で、末尾に改行はありません。
2. `\\.\pipe\astarot-trimasel-input-<SID>`の`<SID>`を現在の利用者のSIDに置き換え、名前付きパイプを読み書き用に開きます。`SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`を指定し、パイプの所有者がそのSIDと一致することを確認します。
3. 通知の`protocol`が数値の`2`で、`ready`が真偽値の`true`であることを確認します。通知の`nonce`文字列とファイルの内容を定数時間で比較します。

### Linux

Unixドメインのストリームソケット`$XDG_RUNTIME_DIR/astarot/trimasel-input.sock`に接続します。ランタイムディレクトリには絶対パスを使います。`SO_PEERCRED`で取得した相手のUIDが自分の実効UIDと一致することを確認します。通知は`{"protocol":2,"ready":true}`です。Linuxではnonceを使いません。

## 1件送って返信を読む

1フレームはUTF-8のJSONオブジェクト1個と末尾のLFで構成します。分割して届いてもLFまで読み続けてください。受信側の制限時間は通信全体で1秒です。通知と返信はそれぞれ1,024バイト以内です。入力の上限はJSONの構文やエスケープを含めて262,144バイトです。いずれも末尾のLFは数えません。

文字列の項目を2つとも指定して1フレームだけ送ります。次の例では2行の文をまとめて送ります。

```json
{"kind":"input","text":"A\nB"}
```

`kind`には必ず`"input"`を指定します。本文が空の場合、空白文字だけの場合、NULを含む場合は受け付けません。返信を読んだら接続を閉じます。

| 結果 | 意味 |
| --- | --- |
| `{"ok":true}` | ASTAROTが文をキューに入れました。翻訳、読み上げ、VRChatへの送信はワークフローによって決まります。 |
| `{"ok":false,"reason":"busy"}` | キューが満杯で入力を拒否しました。ほかの理由は[返信の読み方](https://github.com/kein5/astarot/blob/9587a3907bb14290b7e4b6254de3a8de854e95d5/docs/internals/vr-keyboard-protocol.md#返信の読み方)を参照してください。 |
| 書き込み開始後にエラーが起きた、または返信を読み取れなかった | すでに受け付けた可能性があります。自動で再送すると入力が重複するおそれがあります。 |
