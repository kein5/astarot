# ライブCLIリファレンス

実行中のASTAROTと同じOSアカウントで`astarot-cli`を使うと、スクリプトから状態を調べたり操作したりできます。コマンドとJSONの項目は[ASTAROT 0.12.0のCLI仕様](https://github.com/kein5/astarot/blob/v0.12.0/docs/spec/cli-protocol.md)に準拠しています。

## 現在の状態を調べる

「設定」→「高度な設定」→「ライブCLI操作」で「ライブCLI接続を受け付ける」をオンにします。この例では、ほかの権限はすべてオフのままにします。アプリを開いたまま端末で[付属のCLI](../features/cli)を実行します。

```sh
astarot-cli --mode live --json live status
astarot-cli --mode live --json plan list
astarot-cli --mode live --json plan show id:0
```

最初の応答の`data.canSwitchNow`で、ワークフローを切り替えられるか確認します。2つ目は各ワークフローのIDとリビジョンを返します。3つ目の`data.document`には既定のワークフローが入ります。

以下のコマンドには、MCPを除いて先頭に`astarot-cli --mode live --json`を付けます。`--mode live`を省くとファイルモードになります。ライブ接続に失敗してもファイルモードには切り替わりません。

## 状態の取得と操作

| コマンド | 動作と必要な権限 |
| --- | --- |
| `live status` | 実行中の機能、開始できるかどうか、権限、音声出力の状態を調べます。 |
| `live watch` | イベントを1行ずつJSONで受け取ります。`data.seq`の番号が飛んだときや再接続したときは`live status`で状態を取り直します。 |
| `live start FEATURE` | 機能を1つ開始します。結果は`data.active`と`data.changed`で確認します。必要な権限は表の下にあります。 |
| `live voice mute` | 出力だけをミュートします。ミュートの権限が必要です。 |
| `live voice unmute --expected-observation TOKEN` | ミュートを解除します。解除の権限と、`live status`で取得した最新の`data.voice.observationToken`が必要です。 |

`translation`、`listening`、`ocr`は開始の権限が共通です。`mic`にはマイク入力、`tts`と`rvc`には音声出力の権限が必要です。マイクを使う声質変換には両方の権限が必要です。

**利用者自身が設定したミュートも解除できます。** トークンが無効になったら、再試行の前に利用者と現在の状態を確認してください。機能の停止や同意の操作は利用者がアプリで行います。各スイッチは[ライブCLIの使い方](../guide/live-cli)で確認できます。

### ローカルMCPツール

MCPクライアントから`--json`を付けずに`astarot-cli --mode live live mcp`を起動します。通信には標準入出力を使います。どちらのツールも引数は不要です。

`astarot_pipeline_activity`は実行中の機能を返します。`astarot_pipeline_readiness`は機能を開始せずに開始条件を調べます。どちらも5項目（`tts`、`rvc`、`asrMic`、`asrListening`、`translation`）の真偽値を返します。

## ワークフロー

`PLAN`には既定の`id:0`、`id:2`のようなID、または`name:Alpha`のように重複しない名前を指定します。角括弧の中は省略できます。変更前に`plan list`でIDとリビジョンを確認します。

| コマンド | 結果 |
| --- | --- |
| `plan list` | ワークフローを表示順に一覧で返します。 |
| `plan show PLAN` | ワークフローの内容とリビジョンを返します。 |
| `plan validate PLAN` | ワークフローを検証します。ファイルを調べるには`PLAN`の代わりに`file:PATH`を指定します。 |
| `plan save PLAN --preset FILE.json` | プリセットを新しいファイルに書き出します。 |
| `plan save PLAN --name NAME` | 別の名前で複製を保存します。 |
| `plan apply --preset FILE.json [--name NAME]` | プリセットをワークフローとして取り込んで保存します。 |
| `plan apply PLAN [--expected-rev N]` | 切り替えの権限があれば待機中に切り替えます。入力は停止したままです。 |
| `plan rm ID --expected-rev REV --confirm-name NAME` | ID、リビジョン、完全に一致する名前を指定して削除します。`--dry-run`で削除前に結果を確認できます。 |
| `plan undo-delete --token TOKEN` | `data.undoToken`で直前のCLIによる削除を取り消します。 |
| `plan reorder ID ... --expected-order ID,...` | 保存済みの全IDを新しい順に並べます。変更前の順序はコンマ区切りで指定します。どちらからもID 0を除きます。 |

複製、取り込み、削除、復元、並べ替え、編集には書き込みの権限が必要です。切り替えの権限は別です。次の例では複製を保存せずに結果を確認します。

```sh
astarot-cli --mode live --json --dry-run plan save id:0 --name Preview
```

## グラフ

接続する前にポート名を確認します。編集時に`--expected-rev N`を付けると、リビジョンが変わっていた場合に変更を拒否します。`--dry-run`で保存前に結果を確認できます。

| コマンド | 結果 |
| --- | --- |
| `graph json PLAN [--with-ports]` | ノードと接続を返します。`--with-ports`でポートの定義も取得できます。 |
| `graph validate PLAN` | ワークフローを検証します。`PLAN`を`-`に置き換えると標準入力からグラフのJSONを読みます。 |
| `graph add PLAN KIND [--xy X,Y] [--name NAME]` | ノードを追加してIDを返します。 |
| `graph dup PLAN NODE [--offset DX,DY]` | 同意の情報を引き継がずにノードを複製します。 |
| `graph rm PLAN NODE [--splice]` | ノードを削除します。`--splice`を付けると前後のノードの再接続を試みます。 |
| `graph connect PLAN FROM:PORT TO:PORT` | ポートを接続します。入力が1つに限られる場合は既存の接続を置き換えます。 |
| `graph disconnect PLAN FROM:PORT TO:PORT` | 指定した接続を外します。 |
| `graph node enable PLAN NODE` | 必要な同意を得たノードを有効にします。 |
| `graph node disable PLAN NODE` | ノードを無効にします。 |
| `graph node set PLAN NODE KEY=VALUE ...` | ノードごとの設定を上書きします。 |
| `graph node clear PLAN NODE` | 共通設定に戻します。 |
| `graph node rename PLAN NODE NAME` | 表示名を変更します。 |
| `graph node mv PLAN NODE X Y` | 指定した座標に移動します。 |
| `graph set PLAN KEY=VALUE ...` | `plan.name`などのワークフロー設定を変更します。 |
| `graph batch PLAN -` | 標準入力から操作のJSON配列を読みます。1つでも失敗すると何も保存しません。 |

## JSONと終了コード

`schema`が`astarot-cli-2`であることを確認します。成功時（`0`）は`ok`が真になり、応答に`data`と`warnings`が入ります。

失敗時は`error.code`で処理を分けます。メッセージの言語は`--lang en`や`--lang ja`で変わります。

| 終了コード | 確認すること |
| --- | --- |
| `2` | `astarot-cli --help`で引数を確認します。 |
| `3` | 対象、検証エラー、必要な同意を確認します。 |
| `4` | リビジョンを取り直すか、アプリの未保存の編集（`EditorDirty`）を確認します。 |
| `5` | 接続、プロトコル、権限、実行中の機能（`WorkflowBusy`）を確認します。 |
| `6` | タイムアウト、ファイルのロック、入出力エラーを確認します。 |
