# VR keyboard input protocol 2 (draft)

[日本語版](#vrキーボード入力プロトコル2の草案日本語版)

A VR keyboard opens a local connection to ASTAROT each time the user confirms text. Only confirmed text travels from the keyboard to ASTAROT. ASTAROT sends a greeting and an admission result. There are no messages for composition, workflow control or text in the reverse direction.

## When ASTAROT listens

The user adds and enables the VR Keyboard node (`core.trimasel_input`) and applies the workflow. New nodes and nodes imported through sharing start disabled. Stopping all processing, switching workflows or quitting can close the receiver. A new workflow must qualify on its own.

Both processes run under the same local OS account. The checks below establish a user boundary. They do not identify a particular keyboard application. An enabled receiver can accept text from other processes under that account. The workflow determines where the text goes.

## Find and verify the receiver

### Windows

1. Use an absolute drive path for `%LOCALAPPDATA%`. Read `%LOCALAPPDATA%\ASTAROT\trimasel-input.nonce` for each confirmation. The file contains exactly 32 lowercase ASCII hexadecimal digits without a newline. ASTAROT creates a fresh value when it starts the receiver.
2. Substitute the current user's string SID for `<SID>` in `\\.\pipe\astarot-trimasel-input-<SID>`. Open this local byte-mode named pipe for reading and writing. ASTAROT restricts access to that user and rejects remote clients. TRIMASEL uses `FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION` and checks that the pipe owner matches the user SID.
3. Compare the greeting's `nonce` with the file contents in constant time. If any check fails, close without sending text. A file left on disk alone cannot establish readiness.

### Linux

Connect to the Unix stream socket at `$XDG_RUNTIME_DIR/astarot/trimasel-input.sock`. The runtime path must be absolute. The current user owns the `astarot` directory (mode `0700`), and the socket mode is `0600`. Check the peer UID against the effective UID with `SO_PEERCRED` before sending. ASTAROT checks the connecting peer the same way. Linux uses no nonce. This describes the ASTAROT receiver and the peer check in ADR-044. The TRIMASEL sender described here runs on Windows.

## One exchange per confirmation

Read through LF (byte `0x0A`) even if a read returns only part of a message. Each frame is one UTF-8 JSON object followed by LF. Count bytes after JSON escaping, including the object syntax and excluding the final LF. Encode line breaks inside text as JSON escapes such as `\n`.

| Order and direction | Maximum bytes | Fields |
|---|---:|---|
| 1. ASTAROT to keyboard | 1,024 | Required `protocol` (unsigned 32-bit integer, `2`) and `ready` (boolean, `true`). Windows also requires `nonce` (string as above). |
| 2. Keyboard to ASTAROT | 262,144 | Required `kind` (string, `"input"`) and `text` (string). |
| 3. ASTAROT to keyboard | 1,024 | Required `ok` (boolean). ASTAROT includes `reason` (string) only on failure. TRIMASEL requires only `ok`. |

On Linux the greeting is `{"protocol":2,"ready":true}`. Windows adds the `nonce` field. An input frame such as `{"kind":"input","text":"A\nB"}` carries two lines in one JSON string.

Wait for a valid greeting before writing. Close on a missing or invalid greeting. Send exactly one input frame, read the reply and close. ASTAROT closes after replying. For the next confirmation, find and verify the receiver again. There is no session to resume.

ASTAROT allows one second for the whole exchange (`EXCHANGE_LIMIT`). Partial reads do not restart the clock. Windows TRIMASEL allows up to one second to wait for a busy pipe and uses a separate one-second deadline for the exchange.

## Interpret the result

`{"ok":true}` means ASTAROT queued the input in FIFO order. A workflow change can still prevent delivery. The reply gives no assurance of translation, speech or VRChat delivery.

For a rejection such as `{"ok":false,"reason":"busy"}`, use the following table.

| Reason | What ASTAROT detected |
|---|---|
| `too_large` | The encoded input frame exceeds the limit. |
| `invalid_request` | JSON or fields could not be decoded, or extra bytes were already waiting after the first frame. Later bytes can be discarded. |
| `invalid_kind` | The string differs from `"input"`. |
| `invalid_text` | The decoded text contains NUL, even if escaped. |
| `empty_text` | The text is empty or consists entirely of whitespace. ASTAROT queues other text without trimming it. |
| `busy` | The queue is full (`MAX_QUEUED_MESSAGES` is 32). |
| `inactive` | The receiver is stopping or its delivery channel has closed. |

## Check a sender

- With the node disabled or the peer check failing, verify that no text leaves the keyboard over this connection.
- Confirm multiline text. Check the size of the complete encoded frame and send only one terminating LF. Use a new connection for the next confirmation.
- Handle a close without a reply. This can happen on timeout, invalid UTF-8 or when all eight connection slots are taken (`MAX_CONCURRENT_CONNECTIONS`). Once writing starts, a write error or missing or unreadable reply leaves admission unknown. TRIMASEL neither resends nor types the text elsewhere in that case. Repeating it could duplicate input.

## Version and open decisions

ASTAROT announces `PROTOCOL_VERSION` in the greeting. TRIMASEL accepts only 2. There is no negotiation or fallback to the retired protocol 1, which sent text in the opposite direction. The live CLI uses a separate endpoint.

**Undecided.** No public policy defines which changes can keep version 2, how to introduce a new version, how long to support older senders or how to announce migration. The current parsers ignore extra object fields. This draft makes no promise about future extensions or compatibility.

---

# VRキーボード入力プロトコル2の草案（日本語版）

VRキーボードは利用者が文章を確定するたびに、ローカルでASTAROTに接続する。キーボードからASTAROTに送るのは確定したテキストだけである。ASTAROTは接続時の通知と受け付け結果を返す。変換中の文字列を送ったり、ワークフローを操作したり、逆方向にテキストを送ったりするメッセージはない。

## ASTAROTが接続を待ち受ける条件

利用者が「VRキーボード」ノード（`core.trimasel_input`）を置いて有効にし、ワークフローを適用する。追加直後のノードと共有機能で取り込んだノードは無効になっている。全停止、ワークフローの切り替え、アプリの終了で接続が切れることがある。切り替え先でも待ち受けるには、そのワークフローで同じ条件を満たす必要がある。

同じ端末上で、両方のプロセスを同じOSアカウントで実行する。以下の手順で確認できるのは利用者のアカウントまでで、キーボードアプリの種類は識別できない。受信を有効にすると、そのアカウントで動くほかのプロセスからもテキストを受け付ける。受け取ったテキストの行き先はワークフローで決まる。

## 接続先の特定と確認

### Windows

1. `%LOCALAPPDATA%`にはドライブ文字で始まる絶対パスを使う。確定するたびに`%LOCALAPPDATA%\ASTAROT\trimasel-input.nonce`を読む。内容は小文字のASCII十六進数字32桁で、末尾に改行はない。ASTAROTは待ち受けを始めるたびに新しい値を作る。
2. `\\.\pipe\astarot-trimasel-input-<SID>`の`<SID>`を現在の利用者のSID文字列に置き換える。このローカルのバイトモードの名前付きパイプを読み書き用に開く。ASTAROTはアクセスをこの利用者に限り、リモート接続を拒む。TRIMASELは`FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`を指定し、パイプの所有者が利用者のSIDと一致することを確かめる。
3. 接続時の通知にある`nonce`とファイルの内容を定数時間で比較する。どの確認に失敗してもテキストを送らずに接続を閉じる。ファイルが残っているだけでは受信できるかどうかは分からない。

### Linux

Unixドメインのストリームソケット`$XDG_RUNTIME_DIR/astarot/trimasel-input.sock`に接続する。ランタイムディレクトリには絶対パスを使う。`astarot`ディレクトリの所有者は現在の利用者で、モードは`0700`、ソケットのモードは`0600`である。送信前に`SO_PEERCRED`で相手のUIDが自分の実効UIDと一致することを確かめる。ASTAROTも接続元を同じ方法で確認する。Linuxではnonceを使わない。この節はASTAROTの受信実装とADR-044の接続相手の確認手順に基づく。ここで参照したTRIMASELの送信実装はWindows用である。

## 確定ごとの通信手順

一度の読み取りで途中までしか届かなくても、LF（`0x0A`）まで読み続ける。1フレームはUTF-8のJSONオブジェクト1個と末尾のLFで構成する。サイズはJSONのエスケープ後に括弧などの構文も含めてバイト単位で数え、末尾のLFだけを除く。本文中の改行は`\n`などのJSONのエスケープで表す。

| 順序と方向 | 上限（バイト） | 項目 |
|---|---:|---|
| 1. ASTAROTからキーボードへ | 1,024 | `protocol`（符号なし32ビット整数の`2`）と`ready`（真偽値の`true`）は必須。Windowsでは`nonce`（前述の文字列）も必須。 |
| 2. キーボードからASTAROTへ | 262,144 | `kind`（文字列の`"input"`）と`text`（文字列）は必須。 |
| 3. ASTAROTからキーボードへ | 1,024 | `ok`（真偽値）は必須。ASTAROTは拒否したときだけ`reason`（文字列）を付ける。TRIMASELが必須とするのは`ok`だけである。 |

Linuxの接続時の通知は`{"protocol":2,"ready":true}`である。Windowsでは`nonce`も付く。入力フレーム`{"kind":"input","text":"A\nB"}`は2行の本文を1個のJSON文字列で送る例である。

接続時の通知が正しいことを確認してから書き込む。通知が来ない場合や内容が不正な場合は接続を閉じる。入力を1フレームだけ送り、返信を読んで接続を閉じる。ASTAROTも返信後に接続を閉じる。次の確定時には改めて接続先を特定し、相手を確認する。前の接続を再開する仕組みはない。

ASTAROTの制限時間は通信全体で1秒（`EXCHANGE_LIMIT`）である。分割して読み取っても延長しない。Windows版TRIMASELはパイプが空くまで最長1秒待ち、接続後の通信には別に1秒の制限を設ける。

## 返信の読み方

`{"ok":true}`はASTAROTが先入れ先出しのキューに入力を入れたことを示す。その後にワークフローが変わると入力が届かない場合がある。翻訳、読み上げ、VRChatへの送信が完了したかどうかは分からない。

`{"ok":false,"reason":"busy"}`のように拒否された場合は次の表で理由を確認できる。

| 理由 | ASTAROTが検出した状態 |
|---|---|
| `too_large` | 符号化した入力フレームが上限を超えた。 |
| `invalid_request` | JSONや項目を読み取れなかった。または最初のフレームの直後に余分なバイトがすでに届いていた。確認後に届いた分は破棄されることがある。 |
| `invalid_kind` | 文字列が`"input"`と異なる。 |
| `invalid_text` | 復号した本文にNULが含まれる。エスケープしても受け付けない。 |
| `empty_text` | 本文が空か空白文字だけである。それ以外の本文は前後の空白を残してキューに入れる。 |
| `busy` | キューが上限の32件（`MAX_QUEUED_MESSAGES`）に達した。 |
| `inactive` | 受信を停止している途中か、配送用のチャネルが閉じた。 |

## 送信側の適合確認

- ノードが無効な場合や相手の確認に失敗した場合に、この接続でテキストを送らないことを確かめる。
- 複数行の文章を確定する。符号化したフレーム全体のサイズを確かめ、末尾のLFは1個だけ送る。次の確定には新しい接続を使う。
- 返信がないまま切断された場合も扱う。時間切れ、UTF-8の不正、同時接続数の上限8件（`MAX_CONCURRENT_CONNECTIONS`）への到達で起こりうる。書き込みを始めてからエラーが起きると、受け付け結果は分からない。返信が届かない場合や読み取れない場合も同様である。重複を避けるため、TRIMASELはこのとき再送も別の入力先への書き込みもしない。

## 版と未定の事項

ASTAROTは接続時に`PROTOCOL_VERSION`を通知する。TRIMASELが受け付けるのは2だけである。版を交渉する手順はなく、逆方向に送っていた廃止済みの版1にも切り替えない。ライブCLIの接続先は別である。

**未定。** 版2のまま変更できる範囲、新しい版の導入手順、旧版の送信側をサポートする期間、移行の告知方法について、公開仕様としての取り決めはない。現行の実装はオブジェクトの余分な項目を読み飛ばす。今後の拡張や互換性についてはこの草案では約束しない。
