# astarot-tts

[日本語版](#astarot-tts日本語版)

Speech synthesis for ASTAROT in Rust (issue #279): requests to a local speech.cpp
server, one bounded speech worker, and the hand-off of streamed PCM to an output.
It is the Rust counterpart of `src-python/models/tts/` and keeps its settings format,
error codes, and queueing, interruption and expiry rules.

The backend core (`native/core`) uses this crate for TTS in the application process. See "Not in this crate" below for what plugs in.

## What it does

| Python | Rust | What |
|---|---|---|
| [`settings.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/settings.py) | `src/settings.rs` | `VoiceSettings` (same keys, all strings, unknown keys refused, including the installed-engine fields of ADR-008), `local_url`, language tags, `engine_for`, `options_for`, `request_for` |
| [`model_options.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/model_options.py) | `src/model_options.rs` | `/v1/models` capabilities: exactly one synthesis model, seed range, instructions |
| [`speechcpp_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/speechcpp_tts.py) | `src/client.rs`, `src/cancel.rs`, `src/http.rs` | Health check, model options, `POST /v1/audio/speech` with PCM streaming; `CancelToken` with the start deadline |
| [`listener_monitor.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/listener_monitor.py), [`listener_table.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/listener_table.py) | `src/listener.rs` | Notices a speech server that went away while its PCM is still being played: process exit for servers this app started, a shared 20 ms probe otherwise (Windows TCP table, then a refused connect) |
| [`tts_scheduler.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/tts_scheduler.py) | `src/scheduler.rs` | `VoiceEventBus`: capacity, chat before microphone, expiry, generations, stop/mute/enable, speech monitors, request timeout, Japanese to an installed engine |
| `AudioRouter.play` (in `audio_routing/`) | `src/playback.rs` | The device-independent part: 10 ms blocks, first audible write, monitor copy, drain or discard |
| [`converted_router.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/converted_router.py) | `src/converted.rs`, `src/resample.rs` | Speech through the running voice conversion (ADR-007): 48 kHz mono, one resampler per stream |
| [`message_hook.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/message_hook.py) | `src/message_hook.rs` | Chat and microphone speech events from pipeline values |
| [`external_engine.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/external_engine.py), [`voicevox_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/voicevox_tts.py), [`coeiroink_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/coeiroink_tts.py), [`engines.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/engines.py) | `src/engines.rs` | Installed engines (ADR-008): VOICEVOX, SHAREVOX, AivisSpeech and COEIROINK v2; version, voice list, sentence-by-sentence WAV synthesis with one sentence prefetched |
| [`voice_trace.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/voice_trace.py) | `src/trace.rs` | Opt-in `ASTAROT_VOICE_TRACE` timing records |
| (none) | `src/onset.rs` | speech.cpp speech starts at its first sound: the near-silence before it is dropped (#556) |
| (none) | `src/in_app_voicevox.rs` | In-app VOICEVOX (ADR-019): the owner of `astarot-voicevox-worker` (`native/voicevox`). It measures parts in a process of its own, starts the worker that reads in parts or whole sentences by that measurement alone, reads a message sentence by sentence a few parts ahead of playback, and cancels in the worker on a stop. A process whose end a stop could not confirm stays listed until it ends, for the resource budget to count (#2136) |

Nothing is logged. Text, instructions, audio, server bodies and device names never go
into errors, status or the trace; failures are short fixed codes.

## Not in this crate

These stay where they are and plug in through traits:

| Need | Trait | Implemented by |
|---|---|---|
| Opening an output device | `playback::OutputFactory`, `playback::OutputSink` | Audio routing (#280): PipeWire, WASAPI, the managed route |
| Speech monitor (a local copy) | `playback::Monitor`, `scheduler::MonitorFactory` | Audio routing (#280): `MonitorTee` |
| The running voice conversion | `converted::ConversionSpeaker` | Voice conversion (`DirectVoice`) |
| A started speech.cpp process | `listener::ProcessExit`, `ListenerMonitors::own`/`forget` | The backend core, from the speech server's `on_listener` hook: a run owns its address until it ends |
| Where in-app VOICEVOX finds its worker, runtime and voice model, and how it starts processes | `in_app_voicevox::Locate`, `in_app_voicevox::Launcher` | The backend core: the shipped worker, the runtime setup and the downloads (`controller/voice/voicevox.rs`) |
| Bundled server URL | `scheduler::ResolveServer` | The backend core, from the speech server hub |
| Failure reports, flow panel | `BusOptions::on_failure`, `on_first_audio`, `on_monitor_error` | The application core |

The backend core (`native/core`, `controller/voice/mod.rs`) wires the bus to the output
devices, the speech.cpp servers and the voice conversion.

## Differences from the Python version

- **Leading silence.** speech.cpp's models begin their audio with near-silence (about
  0.43 s from Qwen3-TTS 0.6B, up to 0.27 s from Irodori-TTS v4.1), which Python played
  as it came. Here the samples at or below 64 (about -54 dBFS) before the first louder
  one are dropped, except the last 20 ms and at most 1 s of them (`src/onset.rs`), so the
  voice is heard that much sooner. In-app VOICEVOX is treated the same way: its AudioQuery
  keeps the 0.1 s VOICEVOX puts before the speech. The installed engines keep the silence
  their own settings put first. The start deadline now counts from that first sound.

- **Resampling for the conversion.** Python used soxr's `HQ` resampler. This crate has
  its own streaming windowed-sinc resampler (Kaiser window, pass band to 95% of the
  lower Nyquist frequency). The output length and timing are the same; the samples are
  not bit-identical.
- **Garbage-collector diagnostics.** Python could record interpreter GC pauses in the
  trace (`ASTAROT_VOICE_GC_DIAGNOSTICS=1`). Rust has no collector; the `gc_pauses` field is
  written empty so the record keeps its shape.
- **Clock.** Event timestamps use the OS monotonic clock (`CLOCK_MONOTONIC` on Linux, the
  performance counter on Windows). On Linux this is the clock Python's
  `time.monotonic_ns()` reads; on Windows it may differ from the Python version in use, so
  timestamps must not be mixed across the two runtimes there.
- **HTTP.** A small HTTP/1.1 client replaces `http.client`. Each receive waits at most
  20 ms before checking for cancellation, as Python's `InterruptibleSocket` did.
  The request body is UTF-8 JSON (Python escaped non-ASCII as `\uXXXX`); the parsed
  values are the same.
- **Monitor callbacks.** Python closed speech monitors while holding its (re-entrant)
  lock. Here they are closed after the lock is released, so a monitor may report its
  error from inside `close`.
- **Typing.** Inputs that Python checked at run time (`set_enabled(True)`, integer
  generations) are typed in Rust, so those checks belong to the IPC layer that parses
  requests.

## Reading the voice status

`/get/data/voice_status` returns the counters of the bus and its last failure
(`VoiceStatus` in `src/scheduler.rs`). When a message was not spoken, these fields say why.

| Field | Meaning |
|---|---|
| `dropped` | Messages dropped before they were spoken: pushed out of a full queue (at most 4 wait), refused because typed chat filled the queue (speech from the microphone does not push chat out), counted in `expired`, or cleared from the queue by a stop, a mute or a change of settings |
| `expired` | Messages whose turn came more than 5 seconds after the app began to handle them. The time a translation took before the message was queued counts too. Typed chat leaves out the time it waited in the queue behind an earlier message. These are counted in `dropped` too, and not in `errors` |
| `cancelled` | Messages stopped while they were being synthesized or spoken |
| `errors` | Messages that failed once their turn had come. Speech from the microphone whose turn came in time, but which did not become audible within 5 seconds of its recognition, counts here with `speech_expired` in `last_error` |
| `last_error` | The code of the last failure. It is cleared when a later message is spoken to its end or the settings change. A message that is stopped partway leaves it |
| `last_error_detail` | How a `transport_error` failed (the next table). `null` for any other code. It is cleared together with `last_error` |

| `last_error_detail` | What failed |
|---|---|
| `socket` | The address did not resolve, or connecting, sending or receiving failed |
| `ended_early` | The answer ended before its head, its announced length or a chunk was complete |
| `malformed` | The head, a length or a chunk did not have the form HTTP/1.1 gives it |
| `stalled` | Connecting, sending or receiving passed its time limit, such as a stream that stopped after the first audio. A wait for the first audio that passes its limit is `first_audio_timeout` instead |
| `interrupted` | The request was interrupted, though the speech itself was not cancelled |

## Tests

```sh
cargo test --locked --manifest-path native/tts/Cargo.toml
cargo clippy --manifest-path native/tts/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path native/tts/Cargo.toml --check
```

The tests port the Python tests that exercised this module (removed with the Python backend in
0.6.0; see the `v0.5.2` tag): [`tests/voice/test_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/tests/voice/test_tts.py),
`test_scheduler.py`, `test_spoken_scheduler.py`, `test_tts_toggle.py` (the bus and the
health check), `test_tts_model_options.py` (the client and the bus),
`test_tts_listener_failure.py`, `test_tts_playback_ownership.py`,
`test_external_speech_engines.py` (the settings and the scheduler),
`test_voice_trace.py`, `test_listener_table_probe.py`, `test_speech_through_conversion.py`
(the router and the bus) and [`src-python/test/test_tts_listener_monitor.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_tts_listener_monitor.py). They run a
fake speech.cpp server on localhost; no model, GPU or audio device is needed. CI runs
them on Linux and Windows (`voice-tests.yml`, `core-integration`).

The speech path through the backend core (the endpoints, the start delay, speech one
after another, stops) is tested in `native/core/tests/voice.rs`. With a real speech.cpp
server and output device, `native/core/examples/live_speech.rs` measures the same.

---

# astarot-tts（日本語版）

ASTAROTの音声合成のRustのクレートです（Issue #279）。手元のspeech.cppのサーバーへの要求、上限のある1つの読み上げのワーカー、流れてくるPCMの出力への受け渡しを受け持ちます。`src-python/models/tts/`にあたるもので、設定の形式、エラーコード、順番待ち、割り込み、期限切れの規則は同じです。

バックエンドの中核（`native/core`）が、アプリのプロセスの中でTTSに使います。つなぐものは下の「このクレートにないもの」にあります。

## すること

| Python | Rust | 内容 |
|---|---|---|
| [`settings.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/settings.py) | `src/settings.rs` | `VoiceSettings`（キーは同じで、値はすべて文字列。知らないキーは断る。ADR-008のインストール済みエンジンの欄も含む）、`local_url`、言語タグ、`engine_for`、`options_for`、`request_for` |
| [`model_options.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/model_options.py) | `src/model_options.rs` | `/v1/models`の機能の読み取り。合成のモデルがちょうど1つであること、seedの範囲、指示 |
| [`speechcpp_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/speechcpp_tts.py) | `src/client.rs`、`src/cancel.rs`、`src/http.rs` | 動いているかの確認、モデルの選択肢、PCMを流して受け取る`POST /v1/audio/speech`、開始の締め切りを持つ`CancelToken` |
| [`listener_monitor.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/listener_monitor.py)、[`listener_table.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/listener_table.py) | `src/listener.rs` | PCMを再生している間に音声サーバーがいなくなったことに気づく。アプリが起動したサーバーではプロセスの終了で、ほかでは共有の20 msごとの確認（WindowsのTCPの表、次に接続の拒否）で知る |
| [`tts_scheduler.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/tts_scheduler.py) | `src/scheduler.rs` | `VoiceEventBus`。容量、マイクよりチャットを先にすること、期限切れ、世代、停止・ミュート・有効化、読み上げのモニター、要求の時間切れ、日本語をインストール済みエンジンへ渡すこと |
| `AudioRouter.play`（`audio_routing/`の中） | `src/playback.rs` | デバイスによらない部分。10 msのブロック、最初に音が出る書き込み、モニターへの写し、最後まで流すか捨てるか |
| [`converted_router.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/converted_router.py) | `src/converted.rs`、`src/resample.rs` | 動いている声質変換を通す読み上げ（ADR-007）。48 kHzのモノラルで、ストリームごとに1つのリサンプラーを使う |
| [`message_hook.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/message_hook.py) | `src/message_hook.rs` | パイプラインの値から作る、チャットとマイクの読み上げのイベント |
| [`external_engine.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/external_engine.py)、[`voicevox_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/voicevox_tts.py)、[`coeiroink_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/coeiroink_tts.py)、[`engines.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/engines.py) | `src/engines.rs` | インストール済みエンジン（ADR-008）。VOICEVOX、SHAREVOX、AivisSpeech、COEIROINK v2。版、声の一覧、1文先まで取っておく文ごとのWAVの合成 |
| [`voice_trace.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/tts/voice_trace.py) | `src/trace.rs` | 有効にしたときだけ残す`ASTAROT_VOICE_TRACE`の時間の記録 |
| （なし） | `src/onset.rs` | speech.cppの声を最初の音から始める。その前のほとんど無音の部分は落とす（#556） |
| （なし） | `src/in_app_voicevox.rs` | アプリ内のVOICEVOX（ADR-019）。`astarot-voicevox-worker`（`native/voicevox`）の持ち主。専用のプロセスで区切りを計測し、その計測だけで決めて、区切りで読むか文を丸ごと読むワーカーを起動する。メッセージを文ごとに、再生より数区切り先まで読み、停止のときはワーカーの中で取り消す。停止しても終わりを確かめられなかったプロセスは、終わるまで一覧に残し、リソースの予算に数える（#2136） |

ログには何も書きません。文章、指示、音声、サーバーの本文、デバイスの名前は、エラーにも状態にも時間の記録にも入れません。失敗は短い固定のコードです。

## このクレートにないもの

次のものはそれぞれの場所に残り、トレイトを通してつなぎます。

| 要るもの | トレイト | 実装しているところ |
|---|---|---|
| 出力デバイスを開く | `playback::OutputFactory`、`playback::OutputSink` | 音声の経路（#280）。PipeWire、WASAPI、管理された経路 |
| 読み上げのモニター（手元で聞く写し） | `playback::Monitor`、`scheduler::MonitorFactory` | 音声の経路（#280）の`MonitorTee` |
| 動いている声質変換 | `converted::ConversionSpeaker` | 声質変換（`DirectVoice`） |
| 起動したspeech.cppのプロセス | `listener::ProcessExit`、`ListenerMonitors::own`/`forget` | バックエンドの中核が、音声サーバーの`on_listener`のフックから渡す。起動した実行は、終わるまでそのアドレスを持つ |
| アプリ内のVOICEVOXのワーカー、実行環境、音声モデルの場所と、プロセスの起動のしかた | `in_app_voicevox::Locate`、`in_app_voicevox::Launcher` | バックエンドの中核。同梱のワーカー、実行環境の準備、ダウンロード（`controller/voice/voicevox.rs`） |
| 同梱サーバーのURL | `scheduler::ResolveServer` | バックエンドの中核が、音声サーバーの管理から渡す |
| 失敗の報告、フローパネル | `BusOptions::on_failure`、`on_first_audio`、`on_monitor_error` | アプリの中核 |

バックエンドの中核（`native/core`、`controller/voice/mod.rs`）が、バスを出力デバイス、speech.cppのサーバー、声質変換につなぎます。

## Python版との違い

- **先頭の無音**。speech.cppのモデルの音声は、ほとんど無音の部分から始まります（Qwen3-TTS 0.6Bで約0.43秒、Irodori-TTS v4.1で最大0.27秒）。Pythonはそのまま再生していました。ここでは、最初の大きな音より前にある64以下（約-54 dBFS）のサンプルを、最後の20 msを残し、最大1秒まで落とします（`src/onset.rs`）。そのぶん声が早く聞こえます。アプリ内のVOICEVOXも同じに扱います。そのAudioQueryは、VOICEVOXが声の前に置く0.1秒を残しているためです。インストール済みエンジンでは、エンジンの設定で先頭に置いた無音を残します。開始の締め切りは、この最初の音から数えるようになりました。

- **変換のためのリサンプリング**。Pythonはsoxrの`HQ`のリサンプラーを使っていました。このクレートは、流しながら使える窓付きsincのリサンプラー（カイザー窓、通過帯域は低いほうのナイキスト周波数の95%まで）を自分で持ちます。出力の長さと時間は同じですが、サンプルの値はビット単位では一致しません。
- **ガベージコレクターの診断**。Pythonは、インタープリターのGCの停止を時間の記録に残せました（`ASTAROT_VOICE_GC_DIAGNOSTICS=1`）。Rustにはコレクターがありません。記録の形を保つため、`gc_pauses`の欄は空で書きます。
- **時計**。イベントの時刻にはOSの単調な時計（Linuxは`CLOCK_MONOTONIC`、Windowsはパフォーマンスカウンター）を使います。Linuxでは、Pythonの`time.monotonic_ns()`が読む時計と同じです。Windowsでは、使っているPythonの版によって違うことがあるので、2つの実行環境の時刻を混ぜてはいけません。
- **HTTP**。`http.client`の代わりに小さなHTTP/1.1のクライアントを使います。受信は、Pythonの`InterruptibleSocket`と同じく、取り消しを確かめるまで最大20 ms待ちます。要求の本文はUTF-8のJSONです（PythonはASCIIでない文字を`\uXXXX`で書いていました）。読み取った値は同じです。
- **モニターのコールバック**。Pythonは、（再入できる）ロックを持ったまま読み上げのモニターを閉じていました。ここではロックを放したあとで閉じるので、モニターは`close`の中からエラーを報告できます。
- **型**。Pythonが実行時に確かめていた入力（`set_enabled(True)`、整数の世代）は、Rustでは型で表します。その検査は、要求を読み取るIPCの層の役目です。

## 読み上げの状態の読み方

`/get/data/voice_status`は、バスが数えた件数と最後の失敗を返します（`src/scheduler.rs`の`VoiceStatus`）。読み上げられなかったメッセージの理由は、次の欄で分かります。

| 欄 | 意味 |
|---|---|
| `dropped` | 読み上げる前に捨てたメッセージの数。満杯の順番待ち（待てるのは4件まで）から押し出されたもの、順番待ちがチャットだけで満杯のために断ったもの（マイクの発話はチャットを押し出さない）、`expired`に数えたもの、停止・ミュート・設定の変更で順番待ちから消したもの |
| `expired` | アプリが扱い始めてから順番が来るまでに5秒を超えたメッセージの数。順番待ちに入る前の翻訳にかかった時間も含む。入力したチャットでは、順番待ちで前のメッセージの読み上げを待った時間を除く。`dropped`にも数え、`errors`には数えない |
| `cancelled` | 合成か読み上げの途中で止めたメッセージの数 |
| `errors` | 順番が来たあとに失敗したメッセージの数。順番は間に合っても、認識から5秒以内に音が出なかったマイクの発話はここに数え、`last_error`は`speech_expired`になる |
| `last_error` | 最後の失敗のコード。あとのメッセージを最後まで読み上げるか、設定を変えると消える。途中で止めたメッセージでは消えない |
| `last_error_detail` | `transport_error`がどう失敗したか（次の表）。ほかのコードでは`null`。`last_error`と一緒に消える |

| `last_error_detail` | 失敗の中身 |
|---|---|
| `socket` | アドレスを解決できなかったか、接続・送信・受信に失敗した |
| `ended_early` | ヘッダーかチャンクの途中で、または予告された長さに届く前に応答が終わった |
| `malformed` | ヘッダー・長さ・チャンクのどれかがHTTP/1.1の形になっていなかった |
| `stalled` | 接続・送信・受信のどれかが時間の上限を過ぎた。最初の音声のあとで流れが止まったときなど。最初の音声を待つ間に上限を過ぎたときは、これではなく`first_audio_timeout`になる |
| `interrupted` | 読み上げは取り消されていないのに、要求が中断された |

## 試験

```sh
cargo test --locked --manifest-path native/tts/Cargo.toml
cargo clippy --manifest-path native/tts/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path native/tts/Cargo.toml --check
```

試験は、このモジュールを確かめていたPythonの試験を移植したものです（0.6.0でPythonのバックエンドと一緒に消しました。`v0.5.2`のタグにあります）。[`tests/voice/test_tts.py`](https://github.com/kein5/astarot/blob/v0.5.2/tests/voice/test_tts.py)、`test_scheduler.py`、`test_spoken_scheduler.py`、`test_tts_toggle.py`（バスと、動いているかの確認）、`test_tts_model_options.py`（クライアントとバス）、`test_tts_listener_failure.py`、`test_tts_playback_ownership.py`、`test_external_speech_engines.py`（設定とスケジューラー）、`test_voice_trace.py`、`test_listener_table_probe.py`、`test_speech_through_conversion.py`（ルーターとバス）、[`src-python/test/test_tts_listener_monitor.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_tts_listener_monitor.py)です。localhostに立てた偽のspeech.cppのサーバーを使い、モデルもGPUも音声デバイスも要りません。CIはLinuxとWindowsで流します（`voice-tests.yml`、`core-integration`）。

バックエンドの中核を通る読み上げの経路（エンドポイント、始まるまでの遅れ、続けての読み上げ、停止）は`native/core/tests/voice.rs`で試験します。本物のspeech.cppのサーバーと出力デバイスでは、`native/core/examples/live_speech.rs`が同じことを計ります。
