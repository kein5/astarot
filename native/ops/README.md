# astarot-ops

[日本語版](#astarot-ops日本語版)

This Rust crate does the background operations of the backend. It came from these Python modules, moved in issue #284:

| Python | Rust |
|---|---|
| [`src-python/models/model_downloads/`](https://github.com/kein5/astarot/tree/v0.5.2/src-python/models/model_downloads) (downloading models, checking their size and SHA-256, progress, stopping and cleaning up) | `downloads` |
| [`src-python/models/telemetry/`](https://github.com/kein5/astarot/tree/v0.5.2/src-python/models/telemetry) (the usage events `app_started` and `error`) | `telemetry` |

## Connection to the app

Since 0.5.0, the app's core (`native/core`) has used this crate to download models and to send usage events. Applying a model to the settings is in `controller/downloads.rs` of the core.

## Promises it keeps

### Downloads

- Only the fixed files in the catalog (`downloads::catalog`) can be downloaded. The catalog is the reference for versions, sizes and SHA-256 values. The tests in `downloads/catalog.rs` check the rules of the catalog, and `tests/catalog_policy.rs` checks that it holds only what has been published and reviewed. `tests/notice_table.rs` checks that the root `NOTICE.md` lists every model in it. (The comparison with a copy of the Python catalog, which was removed in 0.6.0, was retired by the decision in #746.) The speech recognition entries are made from `data/speechcpp_models.json` (a copy of speech.cpp's catalog) and `data/speechcpp_asr.json` (the names offered and the license reviews) in `downloads/speechcpp.rs`. `data/README.md` describes the fields.
- A request has only the three fields `{id, consent, catalog_version}`. Unless `consent` is `true` and the version matches the current catalog, neither files nor the network are touched.
- A download is written to a work folder, `.partial-<32 hexadecimal digits>`. Once the size and the SHA-256 of every file match, the folder is renamed to `<root>/<id>/<revision>/`, which publishes it. When a download fails, is canceled or is cut off by the app closing, nothing is published, and the work folder is deleted before the result is reported.
- The root folder is claimed with an ownership mark (`.download.lock`). The lock is the same as the Python version's (`flock` on Linux, a lock on the first byte on Windows), so the two exclude each other even if both run during the migration. The next owner cleans up a work folder left by an interrupted process only when its mark (`owner.json`) matches an entry of the catalog exactly and the folder holds nothing but that entry's files. Links are not followed, and anything unknown is left in place.
- Downloaded files are verified again before they are used and before they are applied to the settings. A broken one is reported as a failure. The next download moves it aside and fetches it again when this app wrote everything in its folder, and otherwise keeps it and fails.
- Communication is HTTPS only, to port 443 of a fixed set of hosts (`downloads::transport::HOSTS`). No proxy is used. Redirects are followed up to five times, and each one passes the same checks first. Canceling closes the socket, which also ends a stalled receive at once.
- Error codes are the same strings as in the Python version (`consent_required`, `catalog_changed`, `download_busy`, `size_mismatch`, `hash_mismatch`, `insufficient_space`, `partial_cleanup_failed` and others).

### Telemetry

- Only two events are sent: `app_started` (once a day) and `error` (once a day for each error code). The day is in UTC and matches the time in the event.
- An event holds only the time, the app's version, the OS and its version, the display language and the PC's configuration (CPU, memory, GPU and driver version). Text, audio, audio device names, user names, paths and identifiers are not sent. The HTTP headers are the same six as in the Python version (`http.client`).
- The "what is sent" that users see (`Telemetry::preview`) and what is sent are made by the same function (`client::build_event`), and only the time differs. The last 20 sent events are kept in `telemetry_state.json`. The file's form and the order of its keys are the same as in the Python version.
- Sending does not keep the caller waiting, and a failure does not affect the caller. After sending is turned off, an `error` is neither sent nor recorded as sent.

## Differences from the Python version

- **HTTP implementation**. In place of Python's `urllib` and `http.client`, there is a minimal HTTP/1.1 client on top of TCP and TLS (`native/net-transport`). It keeps three things the same as in the Python version: closing the socket on cancel, checking each redirect and the headers that are sent.
- **Trusted certificates**. The Python version used the OS's certificate store. This crate uses `webpki-roots` (Mozilla's root certificates). Both can verify Hugging Face and the receiving side (Cloudflare Workers), but the result differs in an environment that trusts only a company's own root certificate.
- **Where speech.cpp is, and the environment of child processes**. The Python version looked for the bundled speech.cpp with `bundled_binary()` and started it without PyInstaller's environment variables. This crate takes the location from its caller (`HardwareProbe::new`, `telemetry::hardware::collect`) and passes the environment on as it is.
- **The Windows console**. `speech devices --json` is started with `CREATE_NO_WINDOW` both for the hardware query and for telemetry. (The Python version did so only for telemetry.)
- **Concurrency in telemetry**. The Python version sent events on an event loop of its own. The Rust version uses one thread for each send. These stay the same: an `error` waits up to 30 seconds for the preparation at startup (the hardware query and `app_started`), an event being sent when sending is turned off is not recorded, and turning it off waits up to 5 seconds.
- **A broken state file**. When `errors_sent` is not an object, or the value for a day is not an array, it is treated as empty. (The Python version could raise an exception.)

## Logs and data

This crate writes no log. Error strings are fixed descriptions. They contain no path, URL contents, sent or received body, or user data.

## Tests

```sh
cargo test --locked --manifest-path native/ops/Cargo.toml
# or
python tools/dev.py check --scope rust
```

The tests do not go out to the network. All HTTP is checked against stand-in servers on the loopback of the same PC, and a small executable (`tests/fixture/fake_speech_devices.rs`) runs in place of speech.cpp. The app's build does not include that executable.

---

# astarot-ops（日本語版）

バックエンドの運用基盤を受け持つ Rust クレートです。由来は次の Python モジュールで、Issue #284 で移しました。

| Python | Rust |
|---|---|
| [`src-python/models/model_downloads/`](https://github.com/kein5/astarot/tree/v0.5.2/src-python/models/model_downloads)（モデルの取得、サイズと SHA-256 の検証、進捗、中断と後片付け） | `downloads` |
| [`src-python/models/telemetry/`](https://github.com/kein5/astarot/tree/v0.5.2/src-python/models/telemetry)（利用状況イベント `app_started` と `error`） | `telemetry` |

## アプリとの接続

0.5.0から、アプリの中核（`native/core`）がこのクレートでモデルの取得と利用状況イベントの送信を行います。モデルを設定に反映する処理は中核の `controller/downloads.rs` にあります。

## 守っている約束

### ダウンロード

- 取得できるのはカタログ（`downloads::catalog`）の固定のファイルだけです。版、サイズ、SHA-256 はカタログが正本です。カタログの規則は `downloads/catalog.rs` の試験が、公開して審査した物だけを載せていることは `tests/catalog_policy.rs` が確かめます（0.6.0 で消した Python のカタログの写しとの照合は、#746 の判断で引退させました）。カタログの全モデルがルートの `NOTICE.md` に載っていることは `tests/notice_table.rs` が確かめます。音声認識のエントリは `data/speechcpp_models.json`（speech.cpp のカタログの写し）と `data/speechcpp_asr.json`（出す名前とライセンスの審査）から作ります（`downloads/speechcpp.rs`。欄の説明は `data/README.md`）。
- 要求は `{id, consent, catalog_version}` の3項目だけで、`consent` が `true`、版が現在のカタログと一致しなければ、ファイルにもネットワークにも触れません。
- 取得は `.partial-<32桁の16進>` の作業フォルダに書き、全ファイルのサイズと SHA-256 が合ってから `<root>/<id>/<revision>/` に名前を変えて公開します。失敗、取り消し、終了のときは何も公開せず、作業フォルダを消してから結果を報告します。
- 根元のフォルダには所有の印（`.download.lock`）を取ります。Python 版と同じロック（Linux は `flock`、Windows は先頭1バイトのロック）なので、移行中に両方が動いても互いを排除します。中断されたプロセスが残した作業フォルダは、印（`owner.json`）がカタログの項目と完全に一致し、その項目のファイルだけを含む場合に限り、次の所有者が片付けます。リンクはたどらず、見覚えのないものは消しません。
- 取得済みのものは、使う前と設定に適用する前に再検証します。壊れていたら失敗として報告します。次に取得するときは、フォルダーの中身がすべてこのアプリの書いたものなら脇へ移して取り直し、そうでなければ残して失敗にします。
- 通信は HTTPS で、決まったホスト（`downloads::transport::HOSTS`）の 443 番だけです。プロキシは使わず、リダイレクトは1回ごとに同じ検査をしてから従い、5回までです。取り消しはソケットを閉じて、止まった受信も即座に終わらせます。
- エラーコードは Python 版と同じ文字列です（`consent_required`、`catalog_changed`、`download_busy`、`size_mismatch`、`hash_mismatch`、`insufficient_space`、`partial_cleanup_failed` など）。

### テレメトリ

- 送るイベントは `app_started`（1日1回）と `error`（エラーコードごとに1日1回）だけです。日付は UTC で、イベントの時刻と同じ日です。
- 中身は時刻、アプリの版、OS と版、表示言語、PC の構成（CPU、メモリ、GPU とドライバの版）だけです。文章、音声、音声デバイス名、ユーザー名、パス、識別子は送りません。HTTP ヘッダも Python 版（`http.client`）と同じ6つだけです。
- 利用者に見せる「送る内容」（`Telemetry::preview`）と送る内容は同じ関数（`client::build_event`）で作り、違うのは時刻だけです。送った内容は直近20件を `telemetry_state.json` に残し、ファイルの形とキーの順序は Python 版と同じです。
- 送信は呼び出し元を待たせず、失敗しても呼び出し元に影響しません。止めたあとの `error` は送らず、送ったとも記録しません。

## Python 版と違う点

- **HTTP の実装**。Python の `urllib` と `http.client` の代わりに、TCP/TLS の上に最小限の HTTP/1.1 クライアント（`native/net-transport`）を持ちます。取り消し時のソケットの切断、リダイレクトごとの検査、送るヘッダを Python 版と同じにするためです。
- **証明書の信頼先**。Python 版は OS の証明書ストアを使っていました。このクレートは `webpki-roots`（Mozilla のルート証明書）を使います。Hugging Face と受け側（Cloudflare Workers）はどちらでも検証できますが、社内の独自ルート証明書だけを信頼する環境では結果が変わります。
- **speech.cpp の場所と子プロセスの環境**。Python 版は `bundled_binary()` で同梱の speech.cpp を探し、PyInstaller 固有の環境変数を外して起動していました。このクレートは場所を呼び出し元から受け取り（`HardwareProbe::new`、`telemetry::hardware::collect`）、環境はそのまま引き継ぎます。
- **Windows のコンソール**。`speech devices --json` を起動するとき、ハードウェアの問い合わせでもテレメトリでも `CREATE_NO_WINDOW` を付けます（Python 版はテレメトリ側だけでした）。
- **テレメトリの並行処理**。Python 版は専用のイベントループで送っていました。Rust 版は送信ごとにスレッドを使います。`error` が起動時の準備（ハードウェアの問い合わせと `app_started`）を最大30秒待つこと、止めたら送信中のものも記録しないこと、止めるのを最大5秒待つことは同じです。
- **壊れた状態ファイル**。`errors_sent` がオブジェクトでなかったり、日付ごとの値が配列でなかったりしたときは、空として扱います（Python 版は例外になる場合がありました）。

## ログとデータ

このクレートはログを書きません。エラーの文字列は固定の説明だけで、パス、URL の中身、送受信した本文、利用者のデータは入りません。

## 試験

```sh
cargo test --locked --manifest-path native/ops/Cargo.toml
# または
python tools/dev.py check --scope rust
```

試験はネットワークに出ません。HTTP はすべてこの PC のループバックに立てた代わりのサーバで確かめ、speech.cpp の代わりに小さな実行ファイル（`tests/fixture/fake_speech_devices.rs`）を起動します。この実行ファイルはアプリのビルドには含まれません。
