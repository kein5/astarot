# ライブCLIの使い方

**既定ではASTAROTはライブCLI接続を受け付けません。** 同じPCの端末やスクリプトから`astarot-cli`で実行中のASTAROTを操作できます。

## 接続して状態を確認する

1. ASTAROTで「設定」→「高度な設定」→「ライブCLI操作」を開きます。
2. 「ライブCLI接続を受け付ける」をオンにします。状態の確認だけなら、ほかのスイッチはオフのままにします。
3. ASTAROTを開いたまま端末で次のコマンドを実行し、アプリの状態とワークフローの一覧を確認します。

```sh
astarot-cli --mode live --json live status
astarot-cli --mode live --json plan list
```

端末で`astarot-cli`が見つからないときは、[CLIの場所](../features/cli)を確認してください。どのコマンドにも`--mode live`を付けます。省略するとファイルモードになります。

結果に`"ok": true`と表示されれば成功です。`LiveUnavailable`が出たら、アプリが起動しているか、接続を許可しているかを確認します。

状態の変化を追うには、別の端末で次のコマンドを実行します。イベントごとにJSONが1行ずつ表示されます。Ctrl+Cで監視を終了します。

```sh
astarot-cli --mode live --json live watch
```

## ローカルのMCPクライアントで状態を調べる

[プロトコル2対応のCLI](../features/cli)を使い、クライアントから`astarot-cli --mode live live mcp`を起動します。`astarot_pipeline_activity`で動作中の機能を、`astarot_pipeline_readiness`で準備状況を確認できます。

## ワークフローを保存して切り替える

「ワークフローの編集と削除を許可」をオンにすると、既定のワークフローを「Alpha」という名前で複製できます。

```sh
astarot-cli --mode live --json plan save default --name Alpha
```

保存したワークフローに切り替えるには「待機中のワークフロー切り替えを許可」をオンにします。例の`1`は`plan list`で確認した切り替え先の`id`に置き換えます。切り替えただけではマイク入力も聞き取りも始まりません。

```sh
astarot-cli --mode live --json plan apply id:1
```

切り替えに失敗したら、結果の`error.code`を確認します。

- `WorkflowBusy`（終了コード5）の場合、動作中の経路は切り替わりません。アプリで機能を停止し、録音やファイルの保存が終わるまで待ちます。
- `EditorDirty`（終了コード4）の場合、切り替え先に未保存の変更があります。アプリで変更を保存してから再度試します。

## 機能を開始する

「翻訳・リスニング・チャット読み取りの開始を許可」をオンにすると、次のコマンドで翻訳を開始できます。

```sh
astarot-cli --mode live --json live start translation
```

同じスイッチで聞き取り（`listening`）とチャット読み取り（`ocr`）の開始も許可します。マイク入力（`mic`）と音声出力（`tts`、`rvc`）の開始は別々に許可します。マイクを使うボイスチェンジャーには両方の許可が必要です。

VRChatのチャットボックスへの送信、おしゃべりAI、プラグインの利用にはアプリで同意します。CLIでは同意できません。機能の停止やアプリの終了もアプリ側で操作します。

## 音声出力をミュートする・解除する

「音声出力のミュートを許可」をオンにすると、入力を止めずに音声出力だけをミュートできます。

```sh
astarot-cli --mode live --json live voice mute
```

::: warning ミュート解除を許可する前に
「音声出力のミュート解除を許可」をオンにすると、自分でミュートした後でも外部ツールが解除できます。相手に声が届くことがあります。
:::

解除するにはもう一度`live status`を実行し、`TOKEN`を結果の`data.voice.observationToken`の値に置き換えます。値が変わっているとASTAROTが解除を拒否するため、状態を確認し直してから解除するかどうかを決めます。

```sh
astarot-cli --mode live --json live status
astarot-cli --mode live --json live voice unmute --expected-observation "TOKEN"
```

使い終わったら「ライブCLI接続を受け付ける」をオフにします。すぐに接続の受け付けが止まります。
