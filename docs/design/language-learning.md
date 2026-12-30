# Language learning from selected sentences

[日本語版](#選んだ文で言葉を学ぶ日本語版)

The first release will let users save a sentence directly to Anki, look up words offline and ask a local model about their own sentences. The [Anki adapter](../../native/adapters/src/anki.rs) implements the first step. It has no caller in the app yet. [ADR-020 D5](../adr/adr-020-trunk-based-development.md) keeps unfinished work off the screens that ship.

## Selection and confirmation

The host will freeze the selected final text, its source, language and message ID. A new caption must leave that selection intact. An edit or a change of destination invalidates the previous confirmation. Discard late results and clear the selection on cancellation. Keep each destination separate. Looking up a word must never add a note or start inference.

Manual entry will cover Japanese, English, Korean and both simplified and traditional Chinese. Start automatic word extraction with Japanese and English. Keep the original spelling and sentence alongside the dictionary form. Do not start recording or turn on conversation logs for any of these actions.

## Direct additions to Anki

The adapter uses [AnkiConnect API v1](https://github.com/FooSoft/anki-connect/blob/ae5579e797fcce724afc1b72f6460e591f1f6c1b/API_V1.md) at `127.0.0.1:8765`. It takes an optional bearer key for the call. It does not follow redirects, use a proxy or log server responses.

1. The host will load the key from the [OS credential store](../adr/adr-013-secret-store.md) and let the user set or remove it. If the store fails, stop. Never copy the key into a workflow or silently reconnect without it.
2. On request, read the active collection. The host will list decks and normal note types, map the sentence to the first field and the meaning to a different field, and show the profile, destination and exact text. Warn that Anki can sync the note and its recovery tag to AnkiWeb. Require confirmation before sending text, including for validation.
3. The adapter calls `notes.validate` and checks for duplicates across the collection. The host will allow only one pending operation per selection. It passes the checked note once to `notes.create` with the same session and duplicate policy. A profile change requires a fresh selection of the destination.
4. If the reply is lost, retain the receipt in memory. On request, search for the random tag and check the exact tag on the single matching note. No match, several matches or a changed session leave the outcome unresolved. Never retry automatically. After a restart, ask the user to check Anki before adding again. A stop can interrupt the request but cannot undo a committed write.

## Offline lookup and local analysis

The dictionary will start with a small Japanese and English vocabulary. Include the source, version, license and changes with each data set. Keep attribution when copying a definition to Anki. Verify redistribution terms before shipping data. Missing entries must not trigger a network lookup.

Analysis will accept only sentences the user selected from their own speech or typed text. Reject received audio, OCR and unknown or mixed sources before inference. Use a local model with no cloud fallback. Display suggestions privately and discard pending work on stop.

## Checks before release

The adapter tests use a temporary loopback server. Before connecting the screens, check key storage and removal, duplicate submissions, lost replies and profile changes with a disposable Anki profile. Check manual entry in each language and script. Disconnect the network and check dictionary lookup and local analysis. Verify that no unselected text reaches any destination.

---

# 選んだ文で言葉を学ぶ（日本語版）

初版では選んだ文を Anki に直接登録できるようにします。辞書をオフラインで引き、自分の文を端末内のモデルで分析できるようにします。最初の段階では [Anki との接続処理](../../native/adapters/src/anki.rs)を実装しました。アプリからはまだ呼び出しません。[ADR-020 D5](../adr/adr-020-trunk-based-development.md) に従い、開発途中の機能は配布するアプリの画面から切り離します。

## 文の選択と確認

利用者が選んだ確定文を、入力元、言語、メッセージ ID とともにホストが保持します。次の字幕が届いても選択は変えません。文や登録先を変えたらもう一度確認を求めます。変更前の文に対する応答は破棄します。取り消し時には選択を解除し、その後に届いた辞書の検索結果なども破棄します。処理先は個別に選びます。辞書を引いただけでノートを追加したり、推論を始めたりすることはありません。

手動登録の対象は日本語、英語、韓国語、中国語の簡体字と繁体字です。単語の自動抽出は日本語と英語から始めます。辞書形とともに元の表記と例文を残します。どの操作も録音や会話ログの保存を開始しません。

## Anki への直接登録

接続先は `127.0.0.1:8765` の [AnkiConnect API v1](https://github.com/FooSoft/anki-connect/blob/ae5579e797fcce724afc1b72f6460e591f1f6c1b/API_V1.md) です。認証が必要な場合は呼び出し時に鍵を受け取ります。転送先やプロキシには接続しません。サーバーの応答はログに残しません。

1. ホストが [OS の資格情報ストア](../adr/adr-013-secret-store.md)から鍵を読み、利用者が鍵を設定・削除できるようにします。ストアでエラーが起きたら処理を止めます。鍵はワークフローに含めません。鍵を外して自動で再接続することもありません。
2. 利用者の操作で現在のコレクションを読みます。ホストはデッキと通常のノートタイプを一覧にし、文を先頭の項目に、意味を別の項目に割り当てます。プロフィール、登録先、送る内容を表示します。ノートと照合用のタグが AnkiWeb に同期される場合があると伝えます。重複の確認も含め、文を送る前に利用者の同意を得ます。
3. 接続処理は `notes.validate` でコレクション全体の重複を調べます。ホストは一つの選択に対して複数の登録を同時に進めないようにします。同じセッションと重複条件で検査済みのノートを一度だけ `notes.create` に渡します。プロフィールが変わったら登録先を選び直します。
4. 応答を受け取れなかったときは照合用の情報をメモリに保持します。利用者が照合を求めたら、登録時に無作為に作ったタグを検索します。ノートが一件だけ見つかった場合はタグが完全に一致するか確かめます。該当なし、複数の一致、セッションの変更はいずれも成否不明のままにします。自動では再送しません。再起動後は登録前に Anki での確認を促します。停止で通信を中断しても登録済みのノートは残ります。

## オフライン辞書と端末内での分析

辞書は小規模な日英の語彙から始めます。データごとに出典、版、ライセンス、加工内容を添えます。語義を Anki に写すときも出典を残します。配布前に再配布の条件を確認します。未収録の語を外部に問い合わせることはありません。

分析は本人が自分の発話や手入力から選んだ文に限ります。相手の音声、画面から読み取った文、入力元が不明な文や複数の入力元が混ざった文は推論前に除きます。端末内のモデルを使い、クラウドには切り替えません。提案は本人だけに表示し、停止時に処理待ちの文を破棄します。

## 公開前の確認

接続処理の試験では一時的なループバックサーバーを使います。画面をつなぐ前に試験用の Anki プロフィールで鍵の保存と削除、二重登録、応答の途絶、プロフィール変更を確認します。対象の言語と表記ごとに手動登録を試します。通信を遮断して辞書検索と端末内での分析を試します。選択しなかった文がどの処理先にも渡らないことを確かめます。
