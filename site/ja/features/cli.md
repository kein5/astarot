# コマンドライン操作（CLI）

`astarot-cli`は保存済みのワークフローをオフラインで編集でき（`--mode file`）、設定で許可したときだけ実行中のASTAROTをローカル接続で操作できます（`--mode live`）。ライブ操作は初期状態ではオフです。

## `astarot-cli`の場所

`astarot-cli`はデスクトップアプリに同梱されています。

- **Windows**: `astarot.exe`と同じインストールフォルダーの`astarot-cli.exe`。
- **Linux `tar.gz`・`deb`・`rpm`**: アプリ本体と同じフォルダーの`astarot-cli`（`deb`と`rpm`では`/opt/astarot/astarot-cli`）。
- **Linux AppImage**: 先頭の引数に`--cli`を付けて実行します。

```sh
./ASTAROT.AppImage --cli --mode live live status --json
```

先頭に`--cli`がある場合、AppImageは`--cli`だけを取り除き、残りの引数、作業ディレクトリ、標準入出力、終了コードをそのまま`astarot-cli`へ渡します。`--cli`がない場合は通常どおり画面を開きます。

## 2つのモード

- **ファイルモード（`--mode file`、既定）**: 実行中のアプリへ接続せず、設定フォルダー内のワークフローを直接編集します。
- **ライブモード（`--mode live`）**: お使いのPCで実行中のASTAROTへ接続します。ライブモードからファイルモードへ自動で切り替わることはありません。

## ライブ操作を有効にする

ライブ操作は初期状態ではオフです。オフの間はソケットもパイプも開きません。

1. 「設定」→「高度な設定」→「ライブCLI操作」を開きます。
2. 「ライブCLI接続を受け付ける」をオンにします。このスイッチだけがオンの状態では、`astarot-cli --mode live`から状態とワークフローの読み取りだけができます。
3. 必要な権限だけを個別にオンにします。
   - **ワークフローの編集と削除**: 作成、編集、保存、並び替え、削除、直前のCLI削除の取り消しを許可します。
   - **待機中のワークフロー切り替え**: すべての機能が停止しており、画面に未保存の編集がないときだけ`plan apply`での切り替えを許可します。
   - **機能の開始**: 翻訳・聞き取り・チャット読み取り、マイク入力、音声出力（読み上げ・ボイスチェンジャー）の3つを別々に許可します。稼働中の機能を外部ツールから停止したりアプリを終了したりはできません。
   - **音声出力のミュートと解除**: ASTAROTの音声出力のミュートと、その解除を別々に許可します。

::: warning 外部ツールからのミュート解除
自分でミュートした後でも、外部ツールが解除すると相手に声が届くことがあります。「音声出力のミュート解除を許可」は、外部ツールによる解除を意図して許可するときだけオンにしてください。
:::

### 1回の起動だけ有効にする

デスクトップアプリを`--enable-live-cli`付きで起動すると、設定へ保存せずにその起動だけライブ接続を受け付けます。使える個別操作の上限は、起動時点で設定に許可されていた項目に限られます。画面で「ライブCLI接続を受け付ける」をオフにすると、受け付けはその場で終了します。

## よく使うコマンド

```sh
# 実行中の状態と現在の音声観測トークンを確認する
astarot-cli --mode live --json live status

# 状態の変化を1行ずつのJSONで監視する
astarot-cli --mode live --json live watch

# ワークフローのグラフへノードを追加する
astarot-cli --mode live --json graph add 1 core.translate --xy 240,120

# 待機中のワークフローを切り替える
astarot-cli --mode live --json plan apply 1

# ID・リビジョン・正確な名前を指定して削除し、必要に応じて取り消す
astarot-cli --mode live --json plan rm 2 --expected-rev 1 --confirm-name "My workflow"
astarot-cli --mode live --json plan undo-delete --token <TOKEN>

# 機能の開始、出力ミュート、観測トークン付きミュート解除
astarot-cli --mode live --json live start translation
astarot-cli --mode live --json live voice mute
astarot-cli --mode live --json live voice unmute --expected-observation <TOKEN>
```

## 言語とスクリプト向け出力

ASTAROT 0.12.0はワークフローをSchema 4で保存します。CLIで編集するグラフのJSONはSchema 3のままです。古いファイルは[更新前の手順](../guide/install#before-update)を確認してください。

ライブ接続にはプロトコル2を使ってください。プロトコル1では`ProtocolMismatch`（終了コード5）が返ります。ワークフローやプラン、準備状況や音声の応答を読むスクリプトは項目を確認してください。

`live start`の結果には`feature`、`active`、`changed`が含まれます。

- ヘルプやエラー文の言語は`--lang en`または`--lang ja`で選べます。ライブモードで省略した場合は、実行中のASTAROTの画面言語に合わせます。
- スクリプトから使うときは`--json`を付けます。この指定に対応するコマンドは`"schema": "astarot-cli-2"`のJSON（成功時は`"warnings": [...]`付き）を出力し、`live watch --json`は1行につき1件のイベントJSONを出力します。`--lang`を変えても`schema`と`error.code`、`data`の列挙値や終了コードは変わりません。
- 終了コード: `0`成功、`2`引数不正、`3`対象なし・検証失敗・ポリシー拒否、`4`競合・未保存編集、`5`ライブ無効・権限不足・稼働中、`6`タイムアウト・I/Oエラー。

## 実験版`astarot-graph`からの移行

`astarot-cli`は実験版の開発用コマンド`astarot-graph`を置き換えます。グラフの編集にはSchema 3のJSONを使います。旧形式のJSONは使えません。

既存のスクリプトは`astarot-cli graph json <PLAN>`で書き出し直して移行してください。
