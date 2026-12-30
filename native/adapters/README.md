# astarot-adapters

[日本語版](#astarot-adapters日本語版)

This Rust crate connects the app to outside tools: OSC and OSCQuery for VRChat, the OBS browser source, the local WebSocket server, and copying to the clipboard with automatic pasting. It came from `osc/`, `obs/`, `websocket/` and `clipboard/` in the Python backend's `src-python/models/`, moved in issue #283.

## Connection to the app

The [Anki adapter](src/anki.rs) has no caller in the app yet. See the [language learning design](../../docs/design/language-learning.md) for the planned selection and confirmation steps.

Since 0.5.0, the app's core (`native/core`) has used this crate. The callers of OSC, OBS and WebSocket are in `native/core/src/controller/adapters/`, and the caller of the clipboard is `native/core/src/controller/clipboard.rs`.

## What replaces what in the Python version

| Python (`src-python/models/`) | Rust |
|---|---|
| [`websocket/tls.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/websocket/tls.py) | `tls` |
| `WebSocketServer` in [`websocket/websocket_server.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/websocket/websocket_server.py) | `websocket::WebSocketServer` |
| `ObsBrowserSourceServer` in [`obs/obs_browser_source_server.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/obs/obs_browser_source_server.py) | `obs::ObsBrowserSourceServer` |
| `_build_overlay_html` in [`obs/obs_browser_source_server.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/obs/obs_browser_source_server.py) | `obs::build_overlay_html` (the template is `src/obs/page.html`) |
| [`obs/settings.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/obs/settings.py) | `obs::settings` |
| `OSCHandler` in [`osc/osc.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/osc/osc.py) | `osc::OscHandler` |
| python-osc (the format of what is sent and received) | `osc::packet` |
| tinyoscquery (the JSON of the tree and the host information, HTTP) | `osc::query` |
| python-zeroconf (announcing and discovery) | `osc::mdns` |
| `Clipboard` in [`clipboard/clipboard.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/clipboard/clipboard.py) | `clipboard::Clipboard` |
| The Windows functions in [`clipboard/clipboard.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/clipboard/clipboard.py) | `clipboard::windows` |
| The window search in [`clipboard/x11_paste.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/clipboard/x11_paste.py) and [`ocr/ocr_capture_x11.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_capture_x11.py) | `clipboard::x11` |
| pyperclip (the external commands used for copying) | `clipboard::copy` |

## What stays the same for outside tools

Users do not have to change the settings of the outside tools.

- **VRChat (OSC)**: the default destination is `127.0.0.1:9000`. The chatbox gets `[text, True, notification]` at `/chatbox/input`, and the typing indicator gets `[flag]` at `/chatbox/typing`. The bytes are the same as python-osc's (compared in a test).
- **VRChat (OSCQuery)**: receiving works only while the destination is the loopback (`127.0.0.1` or `localhost`). The UDP receiver and the HTTP server each listen on a free port of 127.0.0.1. They are announced over mDNS as `_oscjson._tcp` and `_osc._udp` with the name `ASTAROT:<nanoseconds>` (`VRCT:<nanoseconds>` up to 0.5.x). The JSON of the tree and the host information is the same string as tinyoscquery's (compared in a test).
- **mDNS**: it follows python-zeroconf's default behavior. It joins 224.0.0.251:5353 on every IPv4 address, the loopback included, and announces 127.0.0.1 on the other interfaces too. On Windows it receives nothing on port 5353 (#442): each interface has a socket on a port the OS picks, and services are announced again at intervals instead of answering queries (`src/osc/mdns.rs`). The TTL of its packets is 0, so they reach only the same PC. The existing library mdns-sd is not used, because it leaves out of an announcement any address that does not fit the interface's subnet. A test checks that this crate and python-zeroconf discover each other.
- **OBS**: the browser source's URL (`/` or `/obs` with `?token=`), `/obs/connection` (`Authorization: Bearer`), `/health`, the check of the Host header, the response headers and the page's HTML are the same. A test checks that the HTML matches what the Python version made byte for byte, apart from the title (`ASTAROT OBS Browser Source` since 0.6.0).
- **WebSocket**: without `?token=`, the answer is 403 before the handshake. The limits (64 KiB received, the rate of receiving, 256 KiB sent, 128 messages and 4 MiB waiting to be sent, 1 MiB for each client), the disconnection with 1008 and the ping every 20 seconds are the same.
- **Certificates**: only loopback IPv4 listens in plain text. Everything else needs a PEM certificate and key chosen by the user, up to 1 MiB, and one file may hold both. A key with a passphrase cannot be used. The reason for a failure is returned only as one of the strings `missing`, `unreadable`, `not_a_file`, `size` and `load_failed`.

## Differences from the Python version

- **TLS implementation**. It is rustls (ring) and not OpenSSL. The requirement of TLS 1.2 or later is the same, but the cipher suites and key formats that can be used differ. Keys in PKCS#8, PKCS#1 (RSA) and SEC1 (EC) can be read. A certificate or key in a rare format that OpenSSL could read may end in `load_failed`.
- **Checking the mDNS name**. Before announcing, python-zeroconf asked whether the same name was in use (probing). The Rust version leaves this out and announces three times at once. The name contains nanoseconds, so the design assumes that no collision happens in practice.
- **mDNS does not leave the PC** (#559). python-zeroconf set the IP TTL to 255, announced on the LAN as well and answered queries from the LAN. The announced address is 127.0.0.1, so other devices had no use for it, and all it told them was that the app was running. The Rust version sets the TTL of its packets to 0. The OS then passes them only to members of the group on the same PC and does not send them to the network. Packets that do not come from the same PC (the loopback or one of the PC's own addresses) are ignored. When it joined and sent on the loopback interface alone, VRChat (checked in desktop mode on Windows) and the app could not find each other.
- **HTTP of OSCQuery**. Anything other than GET gets 501. The base of the Python version (`SimpleHTTPRequestHandler`) was built to answer HEAD with files from the working folder.
- **HTTP response headers**. The answers of OBS and OSCQuery carry no `Server` or `Date`.
- **Reusing the OBS port**. `SO_REUSEADDR` is set only on Unix. Python's `HTTPServer` set it on Windows too, but there it allows binding to a port that is in use, so it is left out.
- **Stopping WebSocket**. When the server stops, it sends 1001 to each client, waits 0.5 seconds and disconnects. A message over 64 KiB is closed with 1009.
- **Logs**. Lines are fixed strings only (received through `log::set_sink`). The Python version wrote the OSCQuery address, the name of the window to paste into and a list of window handles; this crate does not.
- **Clipboard (Linux)**. tkinter, the last resort when no external command was available, is not used. The standard output and standard error of the external commands are thrown away. (The Python version passed on the sidecar's standard output, which could have mixed into the IPC channel.)
- **Clipboard (Windows)**. When `clip.exe` cannot be started, the text is written with Win32's clipboard API, as pyperclip does. `clip.exe` starts without a console window. Process names are read with `QueryFullProcessImageNameW` and not with psutil.
- **The SteamVR app name**. The Python version checked every 10 seconds whether SteamVR had started. Once it had, it read the first `steam.app.*` name among the registered apps, one time only. The game was often not running yet at that point, so it could pick up the name of another game or of SteamVR itself. This crate has no waiting thread. It asks `clipboard::VrAppName` each time it pastes without a window name. The side that holds the OpenVR connection supplies the reading of the app name from OpenVR (the core reads SteamVR's scene app over the connection it shares with the overlays).

## Logs and data

The text that is sent and received, translations, tokens, and the paths and contents of certificates appear neither in the log nor in returned errors. Log lines are limited to `&'static str`, so the types leave no way for them to get in.

## Tests

```sh
cargo test --locked --manifest-path native/adapters/Cargo.toml
# or
python tools/dev.py check --scope rust
```

The tests use loopback sockets. The mDNS tests require multicast. Outside CI they skip a local conflict on UDP port 5353. The OBS page tests require Node and both scripts in `tests/fixtures/`.

The next two run only when asked for.

```sh
# Mutual discovery with python-zeroconf (name a Python that has zeroconf installed)
# e.g. uv venv build/dev/zeroconf-venv && uv pip install --python build/dev/zeroconf-venv zeroconf
ASTAROT_ZEROCONF_PYTHON=build/dev/zeroconf-venv/bin/python \
cargo test --manifest-path native/adapters/Cargo.toml --test zeroconf_interop -- --ignored

# The window search on a real X11 display on Linux (it neither raises a window nor sends keys)
ASTAROT_X11_WINDOW=<title of a window on display> \
cargo test --manifest-path native/adapters/Cargo.toml --lib -- --ignored finds_a_window
```

The clipboard tests do not touch the real clipboard or real key input. On a fake desktop, they check the order of raising the window, copying and pasting, and what happens on a failure. The window operations and key sending on Windows, `clip.exe` and the connection to VRChat itself have not been checked on a real machine.

---

# astarot-adapters（日本語版）

外部のツールとつなぐ部分（VRChat への OSC と OSCQuery、OBS のブラウザソース、ローカルの WebSocket サーバ、クリップボードへのコピーと自動貼り付け）を受け持つ Rust クレートです。由来は Python のバックエンドの `src-python/models/` にあった `osc/`、`obs/`、`websocket/`、`clipboard/` で、Issue #283 で移しました。

## アプリとの接続

[Anki との接続処理](src/anki.rs)はまだアプリから呼び出しません。文の選択と登録前の確認は[言語学習の設計](../../docs/design/language-learning.md)にまとめました。

0.5.0から、アプリの中核（`native/core`）がこのクレートを使います。OSC、OBS、WebSocketの呼び出し元は `native/core/src/controller/adapters/`、クリップボードは `native/core/src/controller/clipboard.rs` です。

## Python 版との対応

| Python（`src-python/models/`） | Rust |
|---|---|
| [`websocket/tls.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/websocket/tls.py) | `tls` |
| [`websocket/websocket_server.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/websocket/websocket_server.py) の `WebSocketServer` | `websocket::WebSocketServer` |
| [`obs/obs_browser_source_server.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/obs/obs_browser_source_server.py) の `ObsBrowserSourceServer` | `obs::ObsBrowserSourceServer` |
| [`obs/obs_browser_source_server.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/obs/obs_browser_source_server.py) の `_build_overlay_html` | `obs::build_overlay_html`（テンプレートは `src/obs/page.html`） |
| [`obs/settings.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/obs/settings.py) | `obs::settings` |
| [`osc/osc.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/osc/osc.py) の `OSCHandler` | `osc::OscHandler` |
| python-osc（送受信の形式） | `osc::packet` |
| tinyoscquery（ツリーとホスト情報の JSON、HTTP） | `osc::query` |
| python-zeroconf（告知と探索） | `osc::mdns` |
| [`clipboard/clipboard.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/clipboard/clipboard.py) の `Clipboard` | `clipboard::Clipboard` |
| [`clipboard/clipboard.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/clipboard/clipboard.py) の Windows の関数 | `clipboard::windows` |
| [`clipboard/x11_paste.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/clipboard/x11_paste.py) と [`ocr/ocr_capture_x11.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/ocr/ocr_capture_x11.py) のウィンドウ検索 | `clipboard::x11` |
| pyperclip（コピーに使う外部コマンド） | `clipboard::copy` |

## 外部のツールから見て変わらないこと

外部のツール側の設定は変えずに済むようにしています。

- **VRChat（OSC）**: 送信先の既定は `127.0.0.1:9000`。チャットボックスは `/chatbox/input` に `[本文, True, 通知]`、入力中の表示は `/chatbox/typing` に `[flag]`。バイト列は python-osc と同じです（試験で照合）。
- **VRChat（OSCQuery）**: 受信は送信先がループバック（`127.0.0.1` か `localhost`）のときだけです。UDP の受信と HTTP のサーバはどちらも 127.0.0.1 の空きポートで待ち受け、`ASTAROT:<ナノ秒>`（0.5.x までは `VRCT:<ナノ秒>`）の名前で `_oscjson._tcp` と `_osc._udp` を mDNS で告知します。ツリーとホスト情報の JSON は tinyoscquery と同じ文字列です（試験で照合）。
- **mDNS**: python-zeroconf の既定の動きに合わせています。すべての IPv4 アドレス（ループバックを含む）で 224.0.0.251:5353 に参加し、ループバック以外のインターフェースでも127.0.0.1を告知します。Windowsでは5353番ポートで受信しません（#442）。インターフェースごとにOSが選んだポートを使い、問い合わせに答える代わりに一定の間隔で告知し直します（`src/osc/mdns.rs`）。パケットのTTLは0で、届くのは同じPCの中だけです。既存のライブラリ（mdns-sd）は、インターフェースのサブネットに合わないアドレスを告知から外すため使っていません。python-zeroconf との相互の発見は試験で確かめています。
- **OBS**: ブラウザソースの URL（`/` または `/obs` に `?token=`）、`/obs/connection`（`Authorization: Bearer`）、`/health`、Host ヘッダの検査、応答ヘッダ、ページの HTML は同じです。HTML は、題名（0.6.0 から `ASTAROT OBS Browser Source`）のほかは Python 版が作ったものとバイト単位で一致することを、試験で確かめています。
- **WebSocket**: `?token=` がなければハンドシェイクの前に 403。上限（受信 64 KiB、受信の速さ、送信 256 KiB、送信待ち 128 件と 4 MiB、クライアントごと 1 MiB）、1008 での切断、20 秒ごとの ping は同じです。
- **証明書**: ループバックの IPv4 だけが平文で待ち受けます。それ以外は利用者が選んだ PEM の証明書と鍵が必要で、1 MiB まで、1つのファイルに両方を入れても使えます。パスフレーズ付きの鍵は使えません。失敗の理由は `missing`、`unreadable`、`not_a_file`、`size`、`load_failed` の文字列だけで返します。

## Python 版と違う点

- **TLS の実装**。OpenSSL ではなく rustls（ring）です。TLS 1.2 以上という条件は同じですが、使える暗号スイートと鍵の形式が違います。鍵は PKCS#8、PKCS#1（RSA）、SEC1（EC）を読めます。OpenSSL なら読めた珍しい形式の証明書や鍵は、`load_failed` になることがあります。
- **mDNS の名前の確認**。python-zeroconf は告知の前に、同じ名前がないかを問い合わせていました（probing）。Rust 版はこれを省き、すぐ3回告知します。名前にナノ秒を含むため、衝突は実際には起きない前提です。
- **mDNS を PC の外へ出さない**（#559）。python-zeroconf は IP の TTL を 255 にして LAN にも告知し、LAN からの問い合わせにも答えていました。告知のアドレスは 127.0.0.1 なので、ほかの機器には使い道がなく、アプリが動いていることだけが伝わっていました。Rust 版は送るパケットの TTL を 0 にします。OS はこれを同じ PC のグループの参加者にだけ渡し、ネットワークには送りません。送り元が同じ PC（ループバックか PC 自身のアドレス）でないパケットは無視します。ループバックのインターフェースだけで参加して送る形では、VRChat（Windows のデスクトップモードで確認）と互いに見つけられませんでした。
- **OSCQuery の HTTP**。GET 以外は 501 を返します。Python 版の土台（`SimpleHTTPRequestHandler`）は HEAD に対して作業フォルダのファイルを返す作りでした。
- **HTTP の応答ヘッダ**。OBS と OSCQuery の応答に `Server` と `Date` を付けません。
- **OBS のポートの再利用**。`SO_REUSEADDR` は Unix だけで設定します。Python の `HTTPServer` は Windows でも設定していましたが、Windows では使用中のポートにも bind できてしまう設定のため、付けていません。
- **WebSocket の停止**。停止するとき、各クライアントに 1001 を送り、0.5 秒待ってから切ります。64 KiB を超えて受信したときは 1009 で閉じます。
- **ログ**。行は固定の文字列だけです（`log::set_sink` で受け取る）。Python 版がログに入れていた OSCQuery のアドレス、貼り付け先のウィンドウ名、ウィンドウのハンドルの一覧は入れません。
- **クリップボード（Linux）**。外部コマンドがないときの最後の手段だった tkinter は使いません。外部コマンドの標準出力と標準エラーは捨てます（Python 版は sidecar の標準出力を引き継いでおり、IPC の経路に混ざるおそれがありました）。
- **クリップボード（Windows）**。`clip.exe` を起動できないときは、pyperclip と同じく Win32 のクリップボード API で書きます。`clip.exe` はコンソールの窓を出さずに起動します。プロセス名は psutil ではなく `QueryFullProcessImageNameW` で読みます。
- **SteamVR のアプリ名**。Python 版は SteamVR の起動を 10 秒ごとに待ち、起動したときに一度だけ、登録済みのアプリから最初の `steam.app.*` の名前を読んでいました。この時点ではゲームがまだ動いていないことが多く、別のゲームや SteamVR 自身の名前を拾うこともありました。このクレートは待つスレッドを持たず、ウィンドウ名のない貼り付けのたびに `clipboard::VrAppName` に聞きます。アプリ名を OpenVR から読む部分は、OpenVR の接続を持つ側が渡します（core は SteamVR のシーンのアプリを、オーバーレイと共有する接続で読みます）。

## ログとデータ

送受信する文章、翻訳、トークン、証明書のパスと中身は、ログにも戻り値のエラーにも入れません。ログの行は `&'static str` に限っているため、型の上で入りようがありません。

## 試験

```sh
cargo test --locked --manifest-path native/adapters/Cargo.toml
# または
python tools/dev.py check --scope rust
```

試験にはループバックを使います。mDNS の試験にはマルチキャストが必要です。CI の外では UDP ポート5353が使用中なら試験を省きます。OBS のページの試験には Node と `tests/fixtures/` のスクリプト2本が必要です。

次の2つは、指定したときだけ動きます。

```sh
# python-zeroconf との相互の発見（zeroconf の入った Python を指定）
# 例: uv venv build/dev/zeroconf-venv && uv pip install --python build/dev/zeroconf-venv zeroconf
ASTAROT_ZEROCONF_PYTHON=build/dev/zeroconf-venv/bin/python \
cargo test --manifest-path native/adapters/Cargo.toml --test zeroconf_interop -- --ignored

# Linux の実際の X11 ディスプレイでのウィンドウ検索（前面に出したりキーを送ったりはしない）
ASTAROT_X11_WINDOW=<表示中のウィンドウの題名> \
cargo test --manifest-path native/adapters/Cargo.toml --lib -- --ignored finds_a_window
```

クリップボードの試験は、本物のクリップボードやキー入力には触れません。偽のデスクトップで、前面に出す、コピーする、貼り付けるの順序と失敗時の扱いを確かめます。Windows のウィンドウ操作とキー送出、`clip.exe`、VRChat 本体との接続は、実機では確かめていません。
