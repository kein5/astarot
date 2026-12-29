# プラグインAPIリファレンス

ASTAROT 0.12.0ではプラグインを使うとワークフローにノードを追加できます。パッケージの`plugin.json`に実行ファイル、ノードの種類、権限を記述します。ASTAROTはプラグインを別のプロセスで実行します。

## 辞書プラグインを作る

[付属のCLI](../features/cli)を既定のファイルモードで使います。この例にはCargoとRust 2024 Editionに対応したコンパイラーが必要です。書き込み可能で`my-dictionary`がまだないフォルダーから始めます。

```sh
astarot-cli plugin doctor
astarot-cli plugin init my-dictionary
cd my-dictionary
```

実行前に生成されたソースコードと依存関係を確認してください。テキスト処理用のネイティブプログラムは利用者のアカウントの権限で動きます。Cargoのキャッシュにない依存関係を取得するにはネットワーク接続が必要です。

```sh
cargo fetch --locked
cargo test --workspace --locked --offline
cargo build --release --locked --offline --target-dir target
cargo run --example stage --locked --offline
astarot-cli plugin validate package
astarot-cli plugin pack package dictionary.astarot-plugin
astarot-cli plugin validate dictionary.astarot-plugin
```

`stage`は実行ファイルと辞書のハッシュを記録した`package/plugin.json`を作ります。配布前に`plugin.json.example`の見本のIDを変更してください。作り直すときは古い`package`フォルダーとアーカイブを先に移動します。

| コマンド | 動作 |
| --- | --- |
| `plugin doctor` | OSとCPUの種類を表示し、PATHにCargoとrustcがあるか調べます。 |
| `plugin init DIRECTORY` | 新しいフォルダーか空のフォルダーにRust SDKを含む辞書のプロジェクトを作ります。 |
| `plugin validate PATH` | プラグインを実行せずにフォルダーやアーカイブがASTAROTの要件を満たすか調べます。 |
| `plugin pack FOLDER OUTPUT.astarot-plugin` | マニフェスト、実行ファイル、宣言したファイルをオフラインで導入できる形式にまとめます。 |

これらのコマンドにライブ接続は不要です。利用者がASTAROTで[パッケージを登録して権限を許可します](../features/plugins)。

## マニフェストの項目

`plugin.json`はパッケージの直下に置きます。[マニフェストのスキーマ](https://github.com/kein5/astarot/blob/v0.12.0/docs/internals/plugin.schema.json)で構造を確認します。`plugin validate`で実際のファイルを検証します。

Linux x86-64向けの最小構成の例です。別の空のフォルダーに次のマニフェストとビルドした`rust_prefix`だけを置きます。この構成では辞書を使わずに既定の接頭辞を付けます。

```json
{
  "id": "org.example.prefix",
  "version": "1",
  "license": "MIT",
  "os": "linux",
  "arch": "x86_64",
  "program": "rust_prefix",
  "protocol": 2,
  "kind": "text.final",
  "nodes": [
    { "id": "prefix_replace", "name": "Prefix", "kind": "text.final" }
  ]
}
```

| 項目 | 意味と制限 |
| --- | --- |
| `id` | パッケージの識別子です。先頭は半角英数字で、全体で半角英数字と`._-+`を64文字まで使えます。`org.astarot.prefix`はASTAROTの予約名です。 |
| `version`, `license`, `program` | すべて必須で、使える文字はIDと同じです。`program`には実行ファイル名を指定します。Windowsでは末尾の`.exe`も含めます。 |
| `os`, `arch` | 対象のOSとCPUです。例は`linux`と`x86_64`です。 |
| `protocol`, `kind` | プロトコル番号とパッケージの種類です。1では`text.final`を1つだけ使います。2はテキストの変換と出力に対応します。3では入力、イベント、常駐処理、メディア処理も使えます。 |
| `nodes` | 2と3ではノードを1〜32個宣言します。重複しない`id`、表示名`name`、種類`kind`が必要です。`description`、`category`、`params`、購読するイベント（`events`）は省略できます。 |
| `program_sha256`, `files` | 2と3で指定できます。実行ファイルのハッシュと、最大64個のデータファイルの相対パス`path`と`sha256`を記述します。ハッシュは小文字の16進数64桁で表します。 |
| `capabilities` | 3で使う権限です。下表の必要な権限を重複しないように指定します。 |
| `actions` | 引数のない操作を16個まで登録できます。`resident`と`actions`の権限が必要です。`id`と`label`を指定します。VRから安全に実行できる操作だけ`vr_menu`を真にします。 |

### ノードのパラメーター

`nodes[].params`の各項目には`key`、`label`、`type`、`default`を指定します。文字列は`string`、数値は`int`か`float`、スイッチは`bool`です。選択式の`select`では`options`に`value`と`label`の組を並べ、既定値を選択肢の値に合わせます。

1ノードにつき32項目まで指定できます。秘密情報は含めないでください。

## ノードの種類と必要な権限

[互換表](https://github.com/kein5/astarot/blob/v0.12.0/docs/internals/plugin-compatibility.json)から`nodes[].kind`を選びます。`resident`と`media`はパッケージ専用の種類です。

| ノード | プロトコル | 必要な権限 | 処理 |
| --- | --- | --- | --- |
| `text.final` | 1, 2, 3 | なし | 確定したテキストを変換します。 |
| `text.sink` | 2, 3 | なし | 確定したテキストを受け取り、テキストは返しません。 |
| `text.input` | 3 | `resident`, `input` | 字幕やログ用の受信テキストを送ります。 |
| `event.source` | 3 | `resident`, `event` | イベントを送ります。 |
| `event.sink` | 3 | `resident`, `event` | イベントを受け取ります。 |
| `audio.tts` | 3 | `synthesis` | テキストを読み上げます。 |
| `audio.post` | 3 | `post_speech` | 合成した音声を加工します。 |
| `audio.mic` | 3 | `live_voice` | 声質変換中のマイク音声を加工します。 |
| `screen.region` | 3 | `window_region` | 利用者が確認した範囲の文字を読み取ります。 |
| `audio.recognize` | 3 | `audio_ai` | 音声を文字にします。 |
| `audio.convert` | 3 | `audio_ai` | 声質を変換します。 |

## プロセスの入出力

### 1文ずつ処理する場合

ASTAROTは1文ごとにプロセスを起動し、標準入力にUTF-8のJSONを1行書き込みます。辞書の例では次のリクエストを送ります。

```json
{"node":"prefix_replace","text":"vrchat","params":{"prefix":"[TAG] ","repeat":1,"uppercase":false,"position":"start"}}
```

プラグインは`data/dict.tsv`の規則を適用し、次の結果を標準出力に書き込みます。

```json
{"text":"[TAG] VRChat"}
```

出力専用ノードは`{}`を返します。入出力はそれぞれ65,536バイト以内に収め、2秒以内に終了コード0で終了します。直列につなげるのは4段までで、合計の制限時間は6秒です。

[Rust SDK](https://github.com/kein5/astarot/tree/v0.12.0/native/plugin-sdk)では変換に`run_transform`、出力だけなら`run_sink`を使います。複数のノードは`run_router`で`node_id()`に応じて処理を分けます。パラメーターは`param_str`、`param_i64`、`param_f64`、`param_bool`で読みます。付属のUTF-8ファイルには`read_bundled_string`を使います。

### 常駐する場合

`resident`の権限がある場合は1行につきUTF-8のJSONオブジェクトを1つ送受信します。上限は1行65,536バイトです。

`init`には2秒以内に`{"type":"ready"}`を返します。`text`には`result`、`action`には`action_result`を同じリクエストIDで返します。[通信例](https://github.com/kein5/astarot/blob/v0.12.0/docs/internals/plugin-development.md)を参照してください。

### メディアを処理する場合

パッケージの種類は`media`にしてノードを1つだけ宣言します。データファイルや操作は追加できません。

ASTAROTはバイト数を32ビットのリトルエンディアンで送り、続けて`node`と`params`を含むJSONを送ります。音声は48 kHzのモノラルPCM16LEで、ASM1の1フレームに960サンプルを収めます。形式と対応環境は[メディアの通信仕様](https://github.com/kein5/astarot/blob/v0.12.0/docs/spec/external-interfaces.md#media-plugins)にあります。
