# astarot-translation

[日本語版](#astarot-translation日本語版)

This Rust crate handles the online translation providers and the readings in kana and romaji. It came from the Python backend's `src-python/models/translation/` and `src-python/models/transliteration/`, moved in issue #277. The core (`native/core`) connects this crate to the endpoints.

## Contents

| Module | Role | Python |
|---|---|---|
| `providers` | Checking keys, listing models and translating for DeepL, Google Cloud Translation, Papago (NAVER Cloud Platform), Plamo, Gemini, OpenAI, Groq, OpenRouter, OpenAI-compatible servers, LM Studio and Ollama. One file for each provider (such as `providers/deepl.rs`), with the shared parts in traits (`Api`, `ChatCompletions`) | Each client in `translation_*.py` |
| `prompt` | The system prompt and the conversation history passed to chat providers | `translation_settings/prompt/*.yml` |
| `transliteration` | How readings are split, the rules for 何 (nani or nan), and katakana to hiragana and to Hepburn romaji | `transliteration_*.py` |
| `http` | A small HTTP/1.1 client for communicating with providers | A part of [`models/network_policy.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/network_policy.py) |
| `translategemma` | Builds the text of TranslateGemma's official template and sends it to `/completion` of the llama.cpp server that the app started (ADR-015). It sends neither a system prompt nor the context of the conversation and generates at temperature 0. It is not a provider in the list of engines. Its contract is `tests/translategemma.rs` and `tests/contract/translategemma.json` | (none) |

## The form of a provider

They are written as zero-cost abstractions (the owner's decision, corrected on 2026-11-16). Shared behavior is written once, in the default methods and associated constants of a trait, and each provider implements the trait as a unit struct (such as `DeepL` or `OpenAi`). Traits are used only as bounds of generics (`P: Api`), and neither `dyn` nor a table of function pointers is used. Calls are resolved at compile time, and the only cost at run time is a single `match`. Each provider is one file in `src/providers/` and corresponds to one file in Python.

| Trait | Role |
|---|---|
| `Api` | Every provider. Its associated constants are `PROVIDER` (the name at run time), `ENGINE` (the name kept in the settings), `MODELS` (whether a model is chosen; `false` for machine translation APIs), `LOCAL` (a server the user runs: no key, a long timeout and no retry) and `TRANSLATE_WAIT` (the timeout of translation in the cloud). A check is `reach` (the provider's own check; by default it does nothing) followed by `list` (the list of models; empty by default). `check`, `models` and `attempt` (the timeout and the single retry) are default methods, and only `translate` is written by each provider |
| `chat::ChatCompletions` | Chat in OpenAI's form (PLaMo, OpenAI, Groq, OpenRouter, OpenAI-compatible, LM Studio). `GET /models` and `POST /chat/completions` are written once, in the default methods (`list_models`, `chat`). The differences are expressed with the associated constants `PLAMO_PROMPT` (PLaMo's prompt) and `INCOMPLETE_DETAILS` (whether an answer cut off by `incomplete_details` is also looked at; only OpenAI and OpenAI-compatible), and by overriding `authorization` (`Bearer lmstudio` for LM Studio) and `keep` (narrowing down the models) |

What remains in each provider is only what that provider alone has.

- DeepL: where a `:fx` key is sent, the check that translates `" "`, and upper-case codes.
- Google Cloud Translation: the `x-goog-api-key` header, the check with the list of languages, and `format: "text"`.
- Papago: the headers for the Client ID (`Access::client_id`) and the Client Secret, the check with empty text, and the pairs it can translate.
- Gemini: the list of models page by page (8 seconds in all), `generateContent`, `MAX_TOKENS`, and leaving out the thinking parts.
- OpenRouter: the check with `/auth/key`. OpenAI-compatible: `local` is true when the address is this PC or on the LAN.
- LM Studio and Ollama: the check of whether the server answers within 0.2 seconds, and a list of models without a key. Ollama uses `/api/chat` and `done_reason`.

The settings choose an engine by name at run time, so somewhere a name has to be turned into a type. That is a single `match` in `Provider::call`. When it is given a `Call` trait (the generic `call::<P>()`), it calls it with the type of that provider. The core only calls `Provider::check`, `models`, `translate` and `reach` and has no branch for each provider.

Other shared parts:

- `http`: sending and receiving over HTTP/1.1, and where plain HTTP is allowed ("This PC and the LAN" below). The way HTTP is sent (`http::Transport`) is there so that tests can replace it with a fake. It is not a branch in the calls for translation.
- `prompt`: the text of the prompt and the history passed to chat providers.
- `providers/mod.rs`: the fixed addresses (`Endpoints`, pointed at a fake server in tests), the error values, the timeouts, and small functions for URLs, JSON, the single retry and choosing a model.

ASTAROT does not distribute the web translation of Google, Bing and Papago, because of the upstream license. They did not work in Python either, so this crate does not have them. In their place it calls the companies' official APIs (Google Cloud Translation and Papago Translation) with the user's key.

## What is the same as in Python

- How keys are checked. For DeepL, it tries to translate `" "` into `EN-US`. A key that ends in `:fx` is sent to the free API. OpenRouter is checked by fetching `/auth/key`, and the others by fetching the list of models.
- Narrowing down the models. The words that each client excluded (such as `whisper` and `embedding`) and OpenAI's `gpt-` condition are used as they were. The list is in order of name.
- Timeouts. Checking a key and listing models: 3 seconds (8 seconds for one whole check). Translation in the cloud: 5 seconds to connect and 30 seconds to read. A server on the PC: 120 seconds to read. DeepL: 5 seconds to connect and 10 seconds to read. A translation with Gemini takes up to 30 seconds with connecting included, as in Google's SDK. Whether LM Studio and Ollama are running is checked within 0.2 seconds.
- Retries. The cloud providers retry only once, on a communication failure and on the status codes below. Which status is retried, and how long to wait before the retry, are the rules of the SDKs that the Python clients used (`providers/retry.rs`). LM Studio and Ollama are not retried.
  - OpenAI's SDK (PLaMo, OpenAI, Groq, OpenRouter, OpenAI-compatible, and also Google Cloud Translation and Papago, which were added in the core): 408, 409, 429, 5xx. When the response has `x-should-retry`, that decides, and when `retry-after` is over 120 seconds, there is no retry. The wait is the value of `retry-after-ms` or `retry-after` (seconds or an HTTP date), or 0.375 to 0.5 seconds without them.
  - DeepL's SDK: 429, 5xx. The second attempt starts 1 second after the first one started.
  - Google's SDK (Gemini): 408, 429, 500, 502, 503, 504. It waits 1 to 2 seconds.
- A response cut off at the length limit (`finish_reason` is `length`, `MAX_TOKENS` in Gemini, `done_reason` is `length` in Ollama, `incomplete_details` in the Responses API of OpenAI and OpenAI-compatible) counts as not translated, and an empty string is returned.
- The body of a request. Gemini gets the generation settings that LangChain sent (`temperature` 0.7, one candidate, empty `safetySettings`). DeepL gets `show_billed_characters`, as from its SDK, and Ollama gets empty `options` and `tools`.
- The Responses API. LangChain called models whose name starts with `gpt-5-pro`, `gpt-5.2-pro`, `gpt-5.4-pro`, `gpt-5.5-pro` or `gpt-5.6-sol`, or contains `codex`, with the Responses API (`POST /responses`) and not with Chat Completions. The providers of chat in OpenAI's form choose by the same rule (`chat::responses_only`).
- The text of the prompt, how the list of languages is written (the notation of a Python list), and the number of items (5) and characters (4000) of the history.

## Official translation APIs (added in the core)

These providers did not exist in Python. Both are machine translation APIs, and no model is chosen. Their timeouts are the same as DeepL's (5 seconds to connect, 10 seconds to read), and retries follow the rules of OpenAI's SDK ("What is the same as in Python" above). They have not been checked with the real services.

| Provider | How it is sent | Checking the key | References (checked on 2026-11-16) |
|---|---|---|---|
| Google Cloud Translation (Basic, v2) | `POST https://translation.googleapis.com/language/translate/v2`. The body is `q`, `source`, `target` and `format: "text"` in JSON. The key goes in the `x-goog-api-key` header (`key=` in the URL is not used) | `GET /language/translate/v2/languages` (translates nothing) | [translate](https://docs.cloud.google.com/translate/docs/reference/rest/v2/translate), [languages](https://docs.cloud.google.com/translate/docs/reference/rest/v2/languages), [API keys](https://docs.cloud.google.com/docs/authentication/api-keys-use), [languages supported](https://docs.cloud.google.com/translate/docs/languages) |
| Papago Translation (NAVER Cloud Platform) | `POST https://papago.apigw.ntruss.com/nmt/v1/translation`. The body is `source`, `target` and `text` in JSON. The Client ID goes in the `X-NCP-APIGW-API-KEY-ID` header and the Client Secret in the `X-NCP-APIGW-API-KEY` header. Up to 5,000 characters at a time | Sends empty text. When the gateway refuses the credentials, the answer is 401 (or 429). When they are accepted, Papago refuses with 400 and a code `N2MT…`, so the key can be checked without translating anything | [Translation](https://api.ncloud-docs.com/docs/en/ai-naver-papagonmt-translation), [error codes](https://api.ncloud-docs.com/docs/en/ai-naver-papagonmt), [the gateway](https://api.ncloud-docs.com/docs/en/common-naverapi-naverapi) |

The pairs that Papago can translate directly are limited (`papago::supports`). For other pairs, nothing is sent and `Error::UnsupportedPair` is returned.

## This PC and the LAN

Plain HTTP is sent only to this PC and the LAN (`http::is_local_host`). The core's check of URLs (`net_policy`) uses the same function.

- This PC: `localhost`, 127.0.0.0/8, ::1.
- The LAN: 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, fe80::/10, fc00::/7, and `.local` names (mDNS).
- For a name, the address found when connecting is checked again to be in this range, and nothing is sent when it is outside (`HttpError::Url`).
- 100.64.0.0/10 (CGNAT, Tailscale and others) is not included.

LM Studio and Ollama count as servers on this PC or the LAN, with a long timeout (120 seconds to read) and no retry. An OpenAI-compatible endpoint is treated the same when its address is this PC or on the LAN (Python used 30 seconds and one retry, the same as for the cloud).

## Differences from Python

- **Proxy**. Python used `HTTP(S)_PROXY` for communication with the cloud providers. This crate communicates in the way it is given (`http::Transport`). For both translation and speech recognition, the core passes `http::system_proxy`, which goes through the proxy in the environment variables or in the Internet settings of Windows (item 18 of #924). Destinations on this PC and the LAN do not go through the proxy.
- **Small differences from the SDKs**. It calls each API directly and not through LangChain or the companies' SDKs. The content sent and the rules for retries are the same as those of the Python clients, and the contract tests ("Tests" below) check them. The headers that the SDKs add on their own (`User-Agent`, `x-stainless-*` and others) are not sent.
- **OpenAI-compatible endpoints on this PC and the LAN**. They have the same timeouts as LM Studio and are not retried ("This PC and the LAN" above).

## Readings (transliteration)

The morphological analysis uses Sudachi in split mode C, as in Python. sudachi.rs (Apache-2.0), which is what is inside Python's SudachiPy, is used in `transliteration::sudachi` under the feature `sudachi`. The core turns the feature on. A crate that uses only the providers (`native/transcription`) leaves it off.

- sudachi.rs is not on crates.io, so it is a git dependency pinned to the commit of the tag v0.6.11. The 0.6 series reads the format of SudachiDict 20250825 (V0). 0.7 reads only the new format (V1), so replace the dictionary together with it when you update.
- The dictionary `system.dic` (SudachiDict) is read as a file and mapped into memory (`Sudachi::open`). The settings (`sudachi.json`) and the character definitions (`char.def` and others) are those built into sudachi.rs, the same as those that SudachiPy bundled.
- `SudachiFile` opens the dictionary at the first text. When the file is missing or cannot be read (a file cut off partway included), it returns `Unavailable`, and `unavailable_reason` returns the reason (only the location of the file, never the text). It is not opened again until the app is started again.
- The packages contain the full edition (item 3 under "Decisions needed" in `docs/records/core-integration.md`, decided on 2026-11-21, #924). `tools/sudachi_dictionary.py` fetches the dictionary from the official distribution at a pinned version and checks its size and SHA-256.

The processing after the analysis (splitting readings, the rules of context, hiragana and Hepburn romaji) returns the same results as Python. It was compared with SudachiPy's output on 152 sentences, and with SudachiDict full all of them matched (the measurement is in `core-integration.md`).

## Logs and data

Nothing is written to the log. Errors are only fixed values and contain no key, URL or text of the user. Keys go only into headers. `Access`, which holds the destination and the credentials, has no `Debug`, so a key cannot be printed by mistake either.

## Tests

```sh
cargo test --locked --manifest-path native/translation/Cargo.toml
```

`tests/providers.rs` calls the type of each provider directly against fake providers on the loopback (`fake::FakeProviders` of the feature `fake-server`), and checks the check of keys, the list of models, translation, failures and retries, and the form of the requests to Google Cloud Translation and Papago. It also checks that a call by the name at run time sends the same request as a call by type, that only OpenAI and OpenAI-compatible look at `incomplete_details`, and that a chat without a model sends nothing. It does not reach any network outside.

`tests/sudachi.rs` builds a dictionary of a few words on the spot with the dictionary builder of sudachi.rs and checks from Sudachi's analysis to the readings. It also checks a missing and a broken dictionary. It does not fetch SudachiDict. The build fetches sudachi.rs from GitHub (it has no C dependencies).

Besides examples, the unit tests in `src/transliteration/` use proptest to check properties that hold for any input. No reading of any string keeps a `-`, and no reading of katakana in the table keeps kana. When ン, ッ, small kana and ー are not at the boundary, joining two words does not change the readings. Turning text into hiragana goes character by character and changes nothing when done twice. Joining the parts of a split word gives back the word and its reading. Joining `orig` of the readings to send gives back the original text, and a word whose reading differs from its surface is read in parts that are either only kanji or only other characters.

### Contract tests (equivalence with Python)

Two files in `tests/contract/` check that the crate works the same as the Python implementation. Both were recorded from that implementation. Python was removed in 0.6.0, so these files are now the specification. To add a case, write its record by hand.

| File | Contents | Rust test | Python test that recorded it (removed in 0.6.0) |
|---|---|---|---|
| `providers.json` | Cases for each provider (the operation asked for and the response the provider returns), with the request that the Python client sent then (method, URL, headers, body, timeout) and the result it returned | `tests/contract.rs` | `src-python/test/test_translation_contract.py` |
| `transliteration.json` | Sudachi's morphemes and readings for each sentence (with and without macrons), and the Hepburn romaji of each kana | `tests/transliteration_contract.rs` | `src-python/test/test_transliteration_contract.py` |

- The contract of the providers was recorded with the communication replaced and the real addresses kept. It does not reach any network outside, and the keys are made up. Only two things are not compared: the headers that an HTTP library or an SDK adds on its own (`User-Agent`, `Accept`, `x-stainless-*` and others), and the `Content-Type` of a request without a body. Python's requests has no timeout for writing, so that field is not compared either.
- A response can carry headers such as `retry-after`. The wait before a retry has a random part under the SDK's rules, so it is written as a range (`retry_pause`) and not as a record, and the time between the first and the second request was checked in both Python and Rust. Some cases wait, so the Rust test runs the cases in parallel.
- For a case where the core differs from Python on purpose, the record under `python` is kept, the core's record is written under `rust`, and the reason and where it was decided are written under `differences`. (At present this is only the timeouts and retries of OpenAI-compatible endpoints on this PC and the LAN.) Google Cloud Translation and Papago did not exist in Python, so they are compared with `expect`, which was written from the companies' documents.
- The contract of the readings passes the recorded morphemes to the Rust readings and compares, so it runs without a dictionary. The test that compares the analysis of sudachi.rs with the record (`sudachi_gives_the_recorded_morphemes`) needs a dictionary, so a normal run does not run it and shows it as ignored. To run it, set `ASTAROT_SUDACHI_DICTIONARY` to the `system.dic` of SudachiDict (the version written in the file) and pass `--ignored`. On 2026-11-18, all 170 sentences matched with SudachiDict full 20250825 from the Python environment.
- When you change a case, write the case and its record by hand (the Python tests that wrote the records are gone since 0.6.0).

---

# astarot-translation（日本語版）

オンラインの翻訳プロバイダと、かな・ローマ字の読みを扱う Rust クレートです。由来は Python のバックエンドの `src-python/models/translation/` と `src-python/models/transliteration/` で、Issue #277 で移しました。中核（`native/core`）がこのクレートをエンドポイントにつなぎます。

## 内容

| モジュール | 役割 | Python |
|---|---|---|
| `providers` | DeepL、Google Cloud Translation、Papago（NAVER Cloud Platform）、Plamo、Gemini、OpenAI、Groq、OpenRouter、OpenAI 互換、LM Studio、Ollama のキーの確認、モデルの一覧、翻訳。プロバイダごとに 1 ファイル（`providers/deepl.rs` など）で、共通の部分はトレイト（`Api`、`ChatCompletions`）に書く | `translation_*.py` の各クライアント |
| `prompt` | チャット型のプロバイダに渡すシステムプロンプトと会話の履歴 | `translation_settings/prompt/*.yml` |
| `transliteration` | 読みの分け方、何（なに・なん）の規則、カタカナからひらがなとヘボン式 | `transliteration_*.py` |
| `http` | プロバイダとの通信に使う小さな HTTP/1.1 クライアント | [`models/network_policy.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/network_policy.py) の一部 |
| `translategemma` | TranslateGemma の公式のテンプレートの文を組み立て、アプリが起動した llama.cpp のサーバーの `/completion` に送る（ADR-015）。system を送らず、会話の文脈も送らず、温度 0 で生成する。エンジンの一覧のプロバイダではない。契約は `tests/translategemma.rs` と `tests/contract/translategemma.json` | （なし） |

## プロバイダの形

ゼロコスト抽象化で書いています（2026-11-16 に訂正したオーナーの決定）。共通の振る舞いはトレイトの既定のメソッドと関連定数に 1 回だけ書き、各プロバイダは単位構造体（`DeepL`、`OpenAi` など）としてトレイトを実装します。トレイトはジェネリクスの境界（`P: Api`）としてだけ使い、`dyn` や関数ポインタの表は使いません。呼び出しはコンパイル時に決まり、実行時の負担は 1 つの `match` だけです。各プロバイダは `src/providers/` の 1 ファイルで、Python の 1 ファイルに当たります。

| トレイト | 役割 |
|---|---|
| `Api` | すべてのプロバイダ。関連定数は `PROVIDER`（実行時の名前）、`ENGINE`（設定に残る名前）、`MODELS`（モデルを選ぶか。機械翻訳の API は `false`）、`LOCAL`（利用者が動かすサーバ。キーなし、長い待ち時間、再試行なし）、`TRANSLATE_WAIT`（クラウドの翻訳の待ち時間）。確認は `reach`（そのプロバイダ独自の確認。既定は何もしない）のあとに `list`（モデルの一覧。既定は空）です。`check`、`models`、`attempt`（待ち時間と 1 回の再試行）は既定のメソッドで、`translate` だけは各プロバイダが書きます |
| `chat::ChatCompletions` | OpenAI 形式のチャット（PLaMo、OpenAI、Groq、OpenRouter、OpenAI 互換、LM Studio）。`GET /models` と `POST /chat/completions` を既定のメソッド（`list_models`、`chat`）に 1 回だけ書きます。違いは関連定数の `PLAMO_PROMPT`（PLaMo のプロンプト）と `INCOMPLETE_DETAILS`（`incomplete_details` で切れた答えも見るか。OpenAI と OpenAI 互換だけ）と、`authorization`（LM Studio は `Bearer lmstudio`）と `keep`（モデルの絞り込み）の上書きで表します |

各プロバイダに残るのは、そのプロバイダだけの部分です。

- DeepL: `:fx` のキーの送り先、`" "` を訳す確認、大文字のコード。
- Google Cloud Translation: `x-goog-api-key` ヘッダー、言語の一覧での確認、`format: "text"`。
- Papago: Client ID（`Access::client_id`）と Client Secret のヘッダー、空の文での確認、訳せる組。
- Gemini: ページごとのモデルの一覧（全体で 8 秒）、`generateContent`、`MAX_TOKENS`、思考の部分を除くこと。
- OpenRouter: `/auth/key` での確認。OpenAI 互換: アドレスがこの PC か LAN なら `local` を真にする。
- LM Studio と Ollama: 0.2 秒でサーバが答えるかの確認と、キーなしのモデルの一覧。Ollama は `/api/chat` と `done_reason`。

設定は実行時にエンジンの名前で選ぶので、名前を型に変える場所が要ります。それは `Provider::call` の 1 つの `match` だけです。`Call` トレイト（ジェネリックな `call::<P>()`）を渡すと、そのプロバイダの型で呼びます。中核は `Provider::check`、`models`、`translate`、`reach` を呼ぶだけで、プロバイダごとの分岐を持ちません。

ほかに共有するもの。

- `http`: HTTP/1.1 の送受信と、平文の HTTP を許す範囲（下の「この PC と LAN」）。HTTP の送り口（`http::Transport`）は試験で偽物に替えるための口で、翻訳の呼び出しの分岐ではありません。
- `prompt`: チャット型のプロバイダに渡すプロンプトの文面と履歴。
- `providers/mod.rs`: 固定のアドレス（`Endpoints`、試験では偽のサーバに向ける）、エラーの値、待ち時間、URL と JSON と 1 回の再試行とモデルの選び方の小さな関数。

Google、Bing、Papago の Web 翻訳は、上流のライセンスにより ASTAROT では配布していません。Python でも動いていなかったので、このクレートにもありません。代わりに、各社の公式の API（Google Cloud Translation と Papago Translation）を利用者のキーで呼びます。

## Python と同じにしていること

- キーの確かめ方。DeepL は `" "` を `EN-US` に訳してみます。`:fx` で終わるキーは無料版の API へ送ります。OpenRouter は `/auth/key` を、ほかはモデルの一覧を取得して確かめます。
- モデルの絞り込み。各クライアントが除いていた語（`whisper`、`embedding` など）と、OpenAI の `gpt-` の条件をそのまま使います。一覧は名前の順に並べます。
- 待ち時間。キーの確認とモデルの一覧は 3 秒（1 回の確認全体で 8 秒）、クラウドの翻訳は接続 5 秒・読み取り 30 秒、PC の中のサーバは読み取り 120 秒、DeepL は接続 5 秒・読み取り 10 秒です。Gemini の翻訳は Google の SDK と同じく接続も含めて 30 秒です。LM Studio と Ollama が動いているかは 0.2 秒で確かめます。
- 再試行。クラウドのプロバイダは通信の失敗と次の状態コードのときに 1 回だけ再試行します。どの状態で再試行するかと、再試行の前にどれだけ待つかは、Python のクライアントが使っていた SDK の規則です（`providers/retry.rs`）。LM Studio と Ollama は再試行しません。
  - OpenAI の SDK（PLaMo、OpenAI、Groq、OpenRouter、OpenAI 互換。中核で足した Google Cloud Translation と Papago も）: 408、409、429、5xx。応答に `x-should-retry` があればそれに従い、`retry-after` が 120 秒を超えるときは再試行しません。待つのは `retry-after-ms` か `retry-after`（秒か HTTP の日付）の値で、なければ 0.375〜0.5 秒です。
  - DeepL の SDK: 429、5xx。2 回目は 1 回目を始めてから 1 秒後に始めます。
  - Google の SDK（Gemini）: 408、429、500、502、503、504。1〜2 秒待ちます。
- 長さの上限で切れた応答（`finish_reason` が `length`、Gemini の `MAX_TOKENS`、Ollama の `done_reason` が `length`、OpenAI と OpenAI 互換の Responses API の `incomplete_details`）は、訳せなかったものとして空の文字列を返します。
- 要求の本文。Gemini には LangChain が送っていた生成の設定（`temperature` 0.7、候補 1 つ、空の `safetySettings`）を送ります。DeepL には SDK と同じく `show_billed_characters` を付け、Ollama には空の `options` と `tools` を付けます。
- Responses API。LangChain は、名前が `gpt-5-pro`、`gpt-5.2-pro`、`gpt-5.4-pro`、`gpt-5.5-pro`、`gpt-5.6-sol` で始まるか `codex` を含むモデルを Chat Completions ではなく Responses API（`POST /responses`）で呼んでいました。OpenAI 形式のチャットのプロバイダは同じ規則で選びます（`chat::responses_only`）。
- プロンプトの文面、言語の一覧の書き方（Python のリストの表記）、履歴の件数（5 件）と文字数（4000 字）。

## 公式の翻訳 API（中核で足したもの）

Python にはなかったプロバイダです。どちらも機械翻訳の API で、モデルを選びません。待ち時間は DeepL と同じ（接続 5 秒、読み取り 10 秒）で、再試行は OpenAI の SDK の規則に従います（上の「Python と同じにしていること」）。本物のサービスでは確かめていません。

| プロバイダ | 送り方 | キーの確認 | 参照（2026-11-16 に確認） |
|---|---|---|---|
| Google Cloud Translation（Basic、v2） | `POST https://translation.googleapis.com/language/translate/v2`。本文は JSON の `q`、`source`、`target`、`format: "text"`。キーは `x-goog-api-key` ヘッダー（URL の `key=` は使わない） | `GET /language/translate/v2/languages`（何も訳さない） | [translate](https://docs.cloud.google.com/translate/docs/reference/rest/v2/translate)、[languages](https://docs.cloud.google.com/translate/docs/reference/rest/v2/languages)、[API キー](https://docs.cloud.google.com/docs/authentication/api-keys-use)、[言語](https://docs.cloud.google.com/translate/docs/languages) |
| Papago Translation（NAVER Cloud Platform） | `POST https://papago.apigw.ntruss.com/nmt/v1/translation`。本文は JSON の `source`、`target`、`text`。Client ID は `X-NCP-APIGW-API-KEY-ID`、Client Secret は `X-NCP-APIGW-API-KEY` ヘッダー。1 回 5,000 字まで | 空の文を送る。ゲートウェイが認証を断ると 401（または 429）。通れば Papago が 400 と `N2MT…` のコードで断るので、何も訳さずに確かめられる | [Translation](https://api.ncloud-docs.com/docs/en/ai-naver-papagonmt-translation)、[エラーコード](https://api.ncloud-docs.com/docs/en/ai-naver-papagonmt)、[ゲートウェイ](https://api.ncloud-docs.com/docs/en/common-naverapi-naverapi) |

Papago が直接訳せる組は限られます（`papago::supports`）。ほかの組は送らずに `Error::UnsupportedPair` を返します。

## この PC と LAN

平文の HTTP は、この PC と LAN にだけ送ります（`http::is_local_host`）。中核の URL の検査（`net_policy`）も同じ関数を使います。

- この PC: `localhost`、127.0.0.0/8、::1。
- LAN: 10.0.0.0/8、172.16.0.0/12、192.168.0.0/16、169.254.0.0/16、fe80::/10、fc00::/7、`.local` の名前（mDNS）。
- 名前は接続のときに引いたアドレスがこの範囲にあるかをもう一度確かめ、範囲の外なら送りません（`HttpError::Url`）。
- 100.64.0.0/10（CGNAT、Tailscale など）は含めません。

LM Studio と Ollama はこの PC か LAN のサーバとして、再試行せずに長く待ちます（読み取り 120 秒）。OpenAI 互換のエンドポイントも、アドレスがこの PC か LAN のときは同じにします（Python はクラウドと同じ 30 秒と 1 回の再試行でした）。

## Python と違う点

- **プロキシ**。Python はクラウドのプロバイダへの通信で `HTTP(S)_PROXY` を使っていました。このクレートは、渡された送り方（`http::Transport`）で通信します。中核は、翻訳にも音声認識にも、環境変数か Windows のインターネットの設定のプロキシを通す `http::system_proxy` を渡します（#924 の項目 18）。この PC と LAN の宛先はプロキシを通しません。
- **SDK の細かな違い**。LangChain や各社の SDK ではなく各 API を直接呼びます。送る中身と再試行の規則は Python のクライアントと同じにしてあり、契約テスト（下の「試験」）で確かめます。SDK が自分で付けるヘッダー（`User-Agent`、`x-stainless-*` など）は送りません。
- **この PC と LAN の OpenAI 互換のエンドポイント**。LM Studio と同じ待ち時間で再試行しません（上の「この PC と LAN」）。

## 読み（transliteration）

形態素解析は Python と同じく Sudachi で、分割モード C を使います。Python の SudachiPy の中身にあたる sudachi.rs（Apache-2.0）を、機能 `sudachi` の `transliteration::sudachi` で使います。中核はこの機能を有効にします。プロバイダだけを使うクレート（`native/transcription`）は無効のままです。

- sudachi.rs は crates.io にないので、git の依存としてタグ v0.6.11 のコミットに固定しています。0.6 の系列は SudachiDict 20250825 の形式（V0）を読みます。0.7 は新しい形式（V1）だけを読むので、上げるときは辞書も一緒に替えます。
- 辞書は `system.dic`（SudachiDict）をファイルのまま読み、メモリーに写像します（`Sudachi::open`）。設定（`sudachi.json`）と文字の定義（`char.def` など）は sudachi.rs に組み込まれたものを使います。SudachiPy が同梱していたものと同じです。
- `SudachiFile` は最初の文で辞書を開きます。ファイルがない、または読めない（途中で切れたファイルを含む）ときは `Unavailable` を返し、`unavailable_reason` が理由（ファイルの場所だけで、文章は入りません）を返します。アプリをもう一度起動するまで開き直しません。
- 配布物には full を入れます（`docs/records/core-integration.md` の「判断が要ること」の 3、2026-11-21 に決定、#924）。辞書は `tools/sudachi_dictionary.py` が公式の配布から固定の版で取得し、大きさと SHA-256 を確かめます。

解析のあとの処理（読みの分け方、文脈の規則、ひらがなとヘボン式）は Python と同じ結果を返します。152 文で SudachiPy の出力と比べ、SudachiDict full ではすべて一致しました（計測は `core-integration.md`）。

## ログとデータ

ログには何も書きません。エラーは固定の値だけで、キー、URL、利用者の文章は入りません。キーはヘッダーにだけ入れます。呼び出し先と資格情報をまとめた `Access` は `Debug` を持たないので、キーを誤って表示することもありません。

## 試験

```sh
cargo test --locked --manifest-path native/translation/Cargo.toml
```

`tests/providers.rs` は、ループバックに立てた偽のプロバイダ（機能 `fake-server` の `fake::FakeProviders`）を相手に、各プロバイダの型を直接呼んで、キーの確認、モデルの一覧、翻訳、失敗と再試行、Google Cloud Translation と Papago の要求の形を確かめます。実行時の名前からの呼び出しが型からの呼び出しと同じ要求を送ること、`incomplete_details` を見るのが OpenAI と OpenAI 互換だけであること、モデルのないチャットは何も送らないことも確かめます。外のネットワークには出ません。

`tests/sudachi.rs` は、sudachi.rs の辞書の作成機能で数語の辞書をその場で作り、Sudachi の解析から読みまでを確かめます。ない辞書と壊れた辞書も確かめます。SudachiDict は取得しません。ビルドでは sudachi.rs を GitHub から取得します（C の依存はありません）。

`src/transliteration/` の単体の試験では、例のほかに、どんな入力でも成り立つ性質を proptest で確かめます。どの文字列の読みにも `-` が残らず、表にあるカタカナの読みにかなが残らないこと、ン・ッ・小さいかな・ー が境目にかからなければ 2 つの語をつないでも読みが変わらないこと、ひらがなへの置き換えが 1 文字ずつで、2 回かけても変わらないこと、語を分けた部分をつなぐと語と読みに戻ること、送る読みの `orig` をつなぐと元の文に戻り、読みが表層と違う語は漢字だけか漢字以外だけの部分に分けて読むことです。

### 契約テスト（Python との同等性）

Python の実装と同じに動くことは、`tests/contract/` の 2 つのファイルで確かめます。どちらも Python の実装から記録したもので、0.6.0 で Python を消したので、このファイルが仕様です。場面を足すときは、記録を手で書きます。

| ファイル | 中身 | Rust の試験 | 記録した Python の試験（0.6.0 で消した） |
|---|---|---|---|
| `providers.json` | プロバイダごとの場面（頼む操作と、プロバイダが返す応答）と、そのとき Python のクライアントが送った要求（メソッド、URL、ヘッダー、本文、待ち時間）と返した結果 | `tests/contract.rs` | `src-python/test/test_translation_contract.py` |
| `transliteration.json` | 文ごとの Sudachi の形態素と読み（マクロンありとなし）、かなごとのヘボン式 | `tests/transliteration_contract.rs` | `src-python/test/test_transliteration_contract.py` |

- プロバイダの契約は通信を差し替えて実際のアドレスのまま記録します。外のネットワークには出ません。キーは作り物です。比べないのは、HTTP のライブラリや SDK が自分で付けるヘッダー（`User-Agent`、`Accept`、`x-stainless-*` など）と、本文のない要求の `Content-Type` だけです。Python の requests には書き込みの待ち時間がないので、その欄も比べません。
- 応答には `retry-after` などのヘッダーを付けられます。再試行の前の待ちは SDK の規則に乱数が入るので、記録ではなく範囲（`retry_pause`）で書き、1 回目と 2 回目の要求の間の時間を Python と Rust の両方で確かめます。待つ場面があるので、Rust の試験は場面を並べて流します。
- 中核が意図して Python と違う場面は、`python` の記録を残したまま `rust` に中核の記録を書き、`differences` にその理由と決めた場所を書きます（いまは、この PC と LAN の OpenAI 互換のエンドポイントの待ち時間と再試行だけです）。Google Cloud Translation と Papago は Python になかったので、各社の文書から書いた `expect` と比べます。
- 読みの契約は記録した形態素を Rust の読みに渡して比べるので、辞書なしで動きます。sudachi.rs の解析結果を記録と比べる試験（`sudachi_gives_the_recorded_morphemes`）は辞書が要るので、通常の実行では流さず、ignored と表示します。流すときは、`ASTAROT_SUDACHI_DICTIONARY` に SudachiDict の `system.dic`（ファイルに書いた版）を指定して `--ignored` を渡します。2026-11-18 に Python の環境の SudachiDict full 20250825 で 170 文すべてが一致しました。
- 場面を変えたときは、場面と記録を手で書きます（記録を書き出した Python の試験は 0.6.0 でなくなりました）。
