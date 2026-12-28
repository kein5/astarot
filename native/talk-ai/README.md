# astarot-talk-ai

[日本語版](#astarot-talk-ai日本語版)

The talk AI's connection to a realtime conversation service (#388, [ADR-018](../../docs/adr/adr-018-talk-ai-through-external-services.md)).
The core connects this crate to settings, credentials and consent in `native/core/src/controller/talk_ai.rs`. Its `talk_ai/audio.rs` and `talk_ai/screen.rs` send voice and pictures to the selected service. Spoken answers return over WebSocket. The app runs no conversation model.

## What it does

| File | What |
|---|---|
| `src/openai.rs` | The events sent (`session.update`, `input_audio_buffer.append`, `input_audio_buffer.commit`, `response.create`, `response.cancel`, `conversation.item.create` with a JPEG, `conversation.item.delete`, `conversation.item.truncate`) and the events read, by their GA names |
| `src/gemini.rs` | Gemini Live setup, audio and JPEG input, spoken replies and turn boundaries |
| `src/conversation.rs` | What the conversation is doing, without I/O: opening, listening, answering; how far the app played an answer; where an answer the user cut into is cut |
| `src/connection.rs` | Opening the WebSocket: `wss://` over TLS with the Mozilla roots, through the system proxy; `ws://` only to this PC and the LAN; `Authorization` for OpenAI-compatible services and `x-goog-api-key` for Gemini Live |
| `src/session.rs` | One conversation on a thread of its own: what the app sends, what it hears, and the right to stop it |
| `src/codex.rs` | NDJSON JSON-RPC 2.0 client and stdio child transport for a local `codex app-server` (Issue #3038, [ADR-043](../../docs/adr/adr-043-talk-ai-codex-provider.md)) |

Audio is 16-bit PCM, mono, little-endian, at 24 kHz both ways. The OpenAI adapter keeps only the newest JPEG by default (`Options::keep_images`).

## Services

Gemini Live uses the Gemini Developer API (`gemini::URL` on `generativelanguage.googleapis.com`). It detects turns automatically and accepts PCM audio and JPEG frames in `realtimeInput`. The two services below use OpenAI Realtime events.

| | OpenAI | vLLM-Omni (v0.34.0, turn-based) |
|---|---|---|
| URL | `wss://api.openai.com/v1/realtime` | `ws://<host>:<port>/v1/realtime` |
| Model | `?model=` (required) | `?model=` may be left out; a name that is not the served one is refused |
| Key | `Authorization: Bearer` | Optional |
| Turns | Server VAD by default: the service answers and cancels an answer the user cuts into by itself | The app ends each turn (`Talk::end_turn`) |
| Instructions | In the session | Read only from `response.create`, so they go there too |
| Pictures | `conversation.item.create` with `input_image` (a JPEG as a data URL) and the `detail` the user chose | The same item without `detail`. It passes `input_image` on to the model it serves, so the core sends pictures only once the user says that model takes images (#388) |

What was checked of the OpenAI-compatible protocols, and where, is in the pull request of stage 1. The
pictures of vLLM-Omni were checked later, in the code of v0.34.0 (`entrypoints/openai/realtime/`)
and in its realtime example, which sends the same data URL.

## Interrupting an answer

Gemini Live has no item to truncate. When the app stops an answer, it discards the rest of that turn.

For OpenAI Realtime, the service makes an answer's audio faster than it plays. When the user cuts in, the app stops
playing it (`Event::StopPlayback`) and the answer's item is cut where the user stopped hearing
it (`conversation.item.truncate` with the milliseconds the app reported through
`Talk::played`), so that the model knows what was said. The cut is never past the audio that
came. Each answer is assumed to carry one audio item. If a response sends another audio item,
tracking moves to the latest item, so interrupting only cuts that last item, and the core writes a
fixed diagnostic step to `process.log`.

## Proxy conversation

`src/proxy/` is the proxy conversation mode (#980, #1093; the design is
`docs/design/talk-ai-proxy-conversation-2026-11-30.md`): the talk AI listens to the
people around the user and answers them on the user's behalf. It is pure, like
`src/conversation.rs`: no I/O and no clock; the core gives it the time.

| File | What |
|---|---|
| `src/proxy/trust.rs` | Whether something heard may reach the proxy (#1561): too little voice, no words, one character over and over, the recognition's vocabulary hint written out (#1508), anything heard while an answer plays and 400 ms after it, and a transcript that repeats one of the last two answers |
| `src/proxy/machine.rs` | The session's fixed states (`idle`, `connecting`, `listening`, `thinking`, `answering`, `yielded`, `muted`, `rate_limited`, `failed`) and what each input asks of it (#1562): the call names and the 45-second window, the 1-second pause, the user stepping in and the return after 20 seconds, mute, the 4-second cooldown and the rolling budget, the 15-second answer, the circuit breaker, the unattended limit and the in-memory transcript of 100 lines. Turn numbers drop anything late |
| `src/proxy/address.rs` | What a turn's words say: a call name, a backchannel, a goodbye, an attempt to steer the proxy, a question after the user's personal information |
| `src/proxy/engine.rs` | Turn context, decisions and error types for the service that decides each turn: the turn and its context in, `Silent` or `Reply` out |
| `src/proxy/prompt.rs` | The three tiers a text engine is told (ASTAROT's policy, the user's note, what was heard as JSON data) and the reading of its JSON answer |
| `src/proxy/safety.rs` | The checks before an answer is spoken (two sentences, 120 characters in Japanese or 220 in other languages, no links, addresses or numbers, no blocked words), the spoken notice, the fixed deferral and the budget |

## Privacy

Nothing is logged. Audio, pictures, what was said and the key never go into errors or
updates; failures are fixed codes (`talk_*`), and a service's error keeps only its code. The
key's `Debug` shows `Key(..)`.

## Tests

`cargo test --manifest-path native/talk-ai/Cargo.toml`: the events and the conversation as pure
functions (with proptest for the reading of events), and a conversation through the real
WebSocket with a stand-in for the service on this PC (`tests/fake_service.rs`). No test reaches
a real service: `Network::LoopbackOnly` refuses any other host.

---

# astarot-talk-ai（日本語版）

おしゃべりAIと、リアルタイム会話のサービスとの接続です（#388、[ADR-018](../../docs/adr/adr-018-talk-ai-through-external-services.md)）。中核は`native/core/src/controller/talk_ai.rs`で、このクレートを設定、認証情報、同意につなぎます。`talk_ai/audio.rs`と`talk_ai/screen.rs`が、選んだサービスに声と画像を送ります。声の答えはWebSocketで返ってきます。アプリは会話のモデルを動かしません。

## すること

| ファイル | 内容 |
|---|---|
| `src/openai.rs` | 送るイベント（`session.update`、`input_audio_buffer.append`、`input_audio_buffer.commit`、`response.create`、`response.cancel`、JPEGを入れた`conversation.item.create`、`conversation.item.delete`、`conversation.item.truncate`）と読むイベント。名前はGAのもの |
| `src/gemini.rs` | Gemini Liveの準備、音声とJPEGの入力、声の返答、番の区切り |
| `src/conversation.rs` | 会話がいま何をしているかを、入出力なしで表す。接続中、聞いている、答えている。アプリが答えをどこまで再生したか、利用者が割り込んだ答えをどこで切るかも持つ |
| `src/connection.rs` | WebSocketを開く。`wss://`はMozillaのルート証明書のTLSで、システムのプロキシを通す。`ws://`はこのPCとLANだけ。認証はOpenAI互換のサービスでは`Authorization`、Gemini Liveでは`x-goog-api-key` |
| `src/session.rs` | 専用のスレッドで動く1つの会話。アプリが送るもの、アプリに届くもの、会話を止める権利 |
| `src/codex.rs` | ローカルの`codex app-server`向けNDJSON JSON-RPC 2.0クライアントとstdio子プロセストランスポート（Issue #3038、[ADR-043](../../docs/adr/adr-043-talk-ai-codex-provider.md)） |

音声は、送るほうも受けるほうも、24 kHz、モノラル、リトルエンディアンの16ビットPCMです。OpenAIのアダプターが残すJPEGは、既定では最新の1枚だけです（`Options::keep_images`）。

## サービス

Gemini LiveはGemini Developer API（`generativelanguage.googleapis.com`の`gemini::URL`）を使います。番を自動で検出し、`realtimeInput`でPCMの音声とJPEGのフレームを受け取ります。下の2つのサービスはOpenAI Realtimeのイベントを使います。

| | OpenAI | vLLM-Omni（v0.34.0、番の区切りはアプリ側） |
|---|---|---|
| URL | `wss://api.openai.com/v1/realtime` | `ws://<ホスト>:<ポート>/v1/realtime` |
| モデル | `?model=`（必須） | `?model=`は省ける。動いているモデルと違う名前は断られる |
| キー | `Authorization: Bearer` | なくてもよい |
| 番 | 既定はサーバーのVAD。サービスが自分で答え、利用者が割り込んだ答えを自分で取り消す | アプリが番を終わらせる（`Talk::end_turn`） |
| 指示 | セッションに入れる | `response.create`からしか読まないので、そこにも入れる |
| 画像 | `input_image`（JPEGのdata URL）を入れた`conversation.item.create`と、利用者が選んだ`detail` | 同じ項目で、`detail`はなし。`input_image`は動いているモデルにそのまま渡るので、中核は、利用者がそのモデルは画像を受け取ると答えてから画像を送る（#388） |

OpenAI互換の通信について何をどこで確かめたかは、段階1のプルリクエストにあります。vLLM-Omniの画像はあとから、v0.34.0のコード（`entrypoints/openai/realtime/`）と、同じdata URLを送るそのリアルタイムの例で確かめました。

## 答えへの割り込み

Gemini Liveには途中で切れる項目がありません。アプリが答えを止めたときは、その番の残りを捨てます。

OpenAI Realtimeでは、サービスは答えの音声を再生より速く作ります。利用者が割り込むと、アプリは再生を止め（`Event::StopPlayback`）、利用者が聞いたところまでで答えの項目を切ります（`Talk::played`でアプリが知らせたミリ秒を入れた`conversation.item.truncate`）。これで、モデルは何が話されたかが分かります。届いた音声より先で切ることはありません。1つの答えに音声の項目は1つという前提で、同じ答えに2つ目の音声の項目が届いた場合は追跡が後の項目へ移るため、割り込み時に切るのは最後の項目だけです。実際に2つ目の項目が届いたときは、中核が固定の文言で`process.log`に記録します。

## 代理会話

`src/proxy/`は代理会話のモードです（#980、#1093。設計は`docs/design/talk-ai-proxy-conversation-2026-11-30.md`）。おしゃべりAIが利用者の周りの人の話を聞き、利用者の代わりに答えます。`src/conversation.rs`と同じく純粋で、入出力も時計も持たず、時刻は中核が渡します。

| ファイル | 内容 |
|---|---|
| `src/proxy/trust.rs` | 聞こえたものを代理に渡してよいか（#1561）。声が少なすぎる、言葉がない、同じ文字の繰り返し、認識に渡した語彙のヒントがそのまま書かれたもの（#1508）、答えの再生中とそのあと400 msに聞こえたもの、直前の2つの答えのどちらかと同じ文を断る |
| `src/proxy/machine.rs` | セッションの決まった状態（`idle`、`connecting`、`listening`、`thinking`、`answering`、`yielded`、`muted`、`rate_limited`、`failed`）と、それぞれの入力で何をするか（#1562）。呼び名と45秒の窓、1秒の間、利用者が話に入ったときと20秒後の復帰、ミュート、4秒の休みと一定時間の予算、15秒までの答え、ブレーカー、離席の上限、メモリの中の100行の書き起こし。番の番号で、遅れて来たものを捨てる |
| `src/proxy/address.rs` | 番の言葉が何を言っているか。呼び名、相づち、別れのあいさつ、代理を操ろうとする言葉、利用者の個人情報を尋ねる質問 |
| `src/proxy/engine.rs` | 番ごとに決めるサービスとの境界で使う型（文脈・判断・エラー）。番とその文脈を渡すと、`Silent`か`Reply`が返る |
| `src/proxy/prompt.rs` | 文章のエンジンに伝える3つの段（ASTAROTの方針、利用者のメモ、JSONのデータとしての聞こえた内容）と、返ってきたJSONの答えの読み取り |
| `src/proxy/safety.rs` | 答えを話す前の検査（2文まで、日本語は120字、ほかの言語は220字まで、リンク、メールアドレス、電話番号、郵便番号なし、禁止した言葉なし）、声での知らせ、決まった断りの言葉、予算 |

## プライバシー

ログには何も書きません。音声、画像、話した内容、キーは、エラーにも更新の知らせにも入れません。失敗は固定のコード（`talk_*`）で、サービスのエラーはコードだけを残します。キーの`Debug`は`Key(..)`と表示します。

## 試験

`cargo test --manifest-path native/talk-ai/Cargo.toml`は、イベントと会話を純粋な関数として（イベントの読み取りにはproptestも使って）確かめます。さらに、このPCに立てたサービスの代役と、本物のWebSocketを通して会話します（`tests/fake_service.rs`）。本物のサービスにつなぐ試験はありません。`Network::LoopbackOnly`が、ほかのホストをすべて断ります。
