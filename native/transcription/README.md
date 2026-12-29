# astarot-transcription

[日本語版](#astarot-transcription日本語版)

This is the Rust crate for speech recognition. It came from the Python backend's `src-python/models/transcription/` and the recording part of [`model.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py) (`_AudioDeviceSession`), moved in issue #278. The core (`native/core`) connects this crate to the endpoints (`controller::transcription` and `controller::realtime_asr`).

## Contents

| Module | Role | Python |
|---|---|---|
| `recorder` | Recording one source. Runs the level meter, the cutting of phrases and the recognition together | `_AudioDeviceSession` in [`model.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py), [`transcription_recorder.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_recorder.py) |
| `energy` | Cutting phrases by level (threshold, automatic threshold, `MIC_RECORD_TIMEOUT`) | `listen_energy_and_audio` of `speech_recognition` |
| `vad` | The place where a VAD plugs in (`VadEngine`, `Segmenter`) | `VadRecognizerAdapter` in [`audio_vad.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/audio_vad.py) |
| `server_vad` | A VAD engine that cuts with speech.cpp's Silero VAD (a Realtime session with only `server_vad`). When it cannot be used, it switches to cutting by level | `VadSegmenter` and `SileroFrameProbability` in [`audio_vad.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/audio_vad.py) |
| `phrases` | Joins phrases into utterances (`MIC_PHRASE_TIMEOUT`, the limit of 15 seconds, `MIC_MAX_PHRASES`) | `transcribeAudioQueue` in [`transcription_transcriber.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_transcriber.py) |
| `providers` | The OpenAI-compatible API (Groq, OpenAI, custom) and Deepgram. Checking keys and listing models | [`transcription_providers.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_providers.py), [`transcription_openai_compatible.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_openai_compatible.py), [`transcription_deepgram.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_deepgram.py) |
| `speechcpp` | speech.cpp's list of models and vocabulary. The built-in VRChat terms are in `data/vrchat_terms.txt` and are embedded at build time (#792) | [`speechcpp_asr.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/speechcpp_asr.py), [`asr_vocabulary.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/asr_vocabulary.py), [`vrchat_terms.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/vrchat_terms.py) |
| `terms` | Applies the vocabulary (the glossary) to recognized text, text to read aloud and the instructions for translation (#446) | None (added in the core) |
| `realtime` | Streams audio to speech.cpp's Realtime WebSocket and delivers captions and final text | [`realtime_session.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_session.py), [`speechcpp_realtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/speechcpp_realtime.py), [`realtime_audio.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_audio.py), [`realtime_events.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_events.py), [`realtime_delivery.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_delivery.py) |
| `capture` | Recording. WASAPI on Windows (loopback for the speaker), and the PipeWire recording of `astarot-audio-routing` on Linux (the helper program `vrct-asr-capture` up to 0.5.x) | [`capture_windows.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_windows.py), [`capture_pipewire.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_pipewire.py), [`capture_packets.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_packets.py) |
| `endpoint_choice` | How the node to record is chosen on Linux. It refuses VRCT's own nodes. For "follow the default" it chooses the default, or the configured default when the default belongs to VRCT. It only receives the graph, so it can be tested on any OS | `_validate`, `_select` and `default_endpoint` in [`capture_pipewire.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_pipewire.py) |
| `pcm` | Level (`audioop.rms`), mixing down to mono, converting the sampling rate, WAV | `audioop`, `numpy`, `soxr` |

## What is the same as in Python

- Cutting phrases. The level is measured every 1024 frames. A phrase starts when it exceeds the threshold and ends after 0.8 seconds of silence. Up to 0.5 seconds of silence is kept before and after, and a sound shorter than 0.3 seconds is thrown away. The decay of the automatic threshold (0.15 per second) and its ratio (1.5) are the same too. The limit on the length of a phrase is `MIC_RECORD_TIMEOUT` (0 means no limit).
- Joining utterances. Each time the queue becomes empty, the utterance so far is recognized again as a whole. An utterance ends after silence longer than `MIC_PHRASE_TIMEOUT`, after 15 seconds of audio, or when `MIC_PHRASE_TIMEOUT` passes in silence. Up to `MIC_MAX_PHRASES` plus one results wait, and the oldest are dropped on overflow. The queue from recording to recognition holds 20 items, and the oldest are dropped on overflow.
- Asking the engines. A request is made for each candidate language, and the result with the highest confidence is used. The language is specified only when there is one. For the Whisper API, the segments of `verbose_json` are selected with `MIC_AVG_LOGPROB` and `MIC_NO_SPEECH_PROB` (`json` for `gpt-*-transcribe`). The audio sent is WAV at 16 kHz.
- Handling failures. A candidate that could not be recognized is skipped. When no candidate gives a result and the engine failed, the failure is `ASR_ERROR` with the reason of the first failure (`TRANSCRIPTION_API_*`) in `Failure::cause`. A key is checked by whether the list of models can be fetched (for Deepgram, by `/auth/token`), with a timeout of 3 seconds. The timeouts of recognition are 10 seconds to connect and 60 seconds to read and write.
- The rules of Realtime. 24 kHz mono is sent every 20 ms, and audio older than 250 ms is not sent. Up to 32 caption updates and 4 final texts wait. An utterance that does not end within 15 seconds (120 seconds for the first one after connecting) is a failure. A final text that could not be delivered within 2 seconds of arriving is marked "not delivered" in the captions. It is a failure when the microphone passes on nothing for 5 seconds after it opened or for 2 seconds after the last audio (the same as [`capture_windows.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_windows.py) and the Linux helper; the speaker is excepted).
- The longest section of the VAD. An utterance that goes on is cut at 7 seconds (`vad::MAX_SPEECH_SECONDS`). The VAD path does not use `MIC_RECORD_TIMEOUT`.
- speech.cpp's list of models. Only a JSON answer (`Content-Type` is `application/json`) is read, and an answer over 1 MiB or a list in the wrong form is refused. A model with two or more language choices whose default is `auto` counts as a model that detects the language. A model that separates speakers can be used only while it runs on a GPU.
- The nodes to record on Linux. VRCT's own nodes (by name and mark) are not recorded, and neither are nodes whose name contains NUL or is longer than 512 bytes.

## Differences from Python

- **Resampler**. Python used soxr (HQ). Here it is a windowed-sinc resampler whose passband is 95% of the output's Nyquist frequency.
- **Silence in the speaker's loopback**. WASAPI's loopback passes on nothing while nothing is playing. Python added silence only on the Realtime path. Here the recording path also fills gaps of 60 ms or more with silence, so that the end of an utterance does not have to wait until the next sound plays.
- **Stopping**. When stopping, Python waited up to 15 seconds for a recognition request to end. Here only the recording is stopped before returning, and the result of a request in progress is thrown away.
- **Retrying the OpenAI-compatible API**. As in the SDK, it retries up to twice on a communication failure and on 408, 409, 429 and 5xx. The wait differs slightly from that of the Python SDK (which has jitter).
- **The Google engine**. Python had a Google engine that worked without an API key. It sent audio to an unofficial web speech recognition endpoint with the generic key in `speech_recognition`. The endpoint is not official and the key was not issued for other apps to use, so it has not been ported ("Decided" in [core-integration.md](../../docs/records/core-integration.md)).
- **Cutting utterances in Realtime**. Python sent only `server_vad` in `turn_detection`, and the length of silence and the padding were the server's defaults (500 ms and 300 ms). Here the length of silence (350 ms by default, changeable with `REALTIME_ASR_SETTINGS.silence_duration_ms`, which keeps 400 ms and 500 ms available) and a padding of half of it, up to 300 ms, (`prefix_padding_ms`) are sent. The bundled speech.cpp (0.20.3; the same since 0.11.2) finalizes an utterance once the silence has lasted that long. When as much silence as the padding after the utterance has arrived, it starts reading the utterance without waiting for that (speech.cpp's #232 and #233). The shorter the padding, the more easily this reading ends before the utterance is finalized. speech.cpp up to 0.11.1 did not finalize an utterance until it knew that no new one started within twice the padding, so halving the padding made finalizing faster even with the server's default silence of 500 ms. On the PC used for the measurement it was about 60 ms at p50. Changing the default silence from 500 ms to 400 ms made it about another 100 ms faster, and changing from 400 ms to 350 ms cut finalization by about 60 ms and audible speech by about 53 ms at p50 on the formal 7-sentence check. In exchange, an utterance is more easily cut at a pause in the middle of a sentence (#556, [the latency of the voice pipeline](../../docs/records/pipeline-latency-2026-11-18.md)).
- **VAD**. With `MIC_ENABLE_VAD`, Python cut phrases with Silero VAD. `vad` has a place for it. When a `VadEngine` is passed in the recording settings (`Settings::vad`), its `Segmenter` cuts in place of the level, and `Phrases::segmented` joins as on Python's VAD path: it finalizes an utterance at a natural break, joins a section cut at the limit to the next one (up to 15 seconds), and adds 0.3 seconds of silence before and 0.5 seconds after the audio sent for recognition. The engine is `server_vad` (item 13 (c) under "Decisions needed" in [core-integration.md](../../docs/records/core-integration.md)). It opens a Realtime session without transcription on the speech.cpp server, sends the same threshold (0.25), padding before (160 ms) and silence (768 ms) as Python, and cuts the recorded audio at the times of `speech_started` and `speech_stopped`. It differs from Python in three ways. The shortest utterance is the server's value (250 ms by default; 64 ms in Python). The silence included at the end of a section goes only as far as the server's padding (all 768 ms in Python). When the server cannot be used, recognition does not stop but cuts by level (items 85 and 87 of the same document).

## When a microphone takes long to open

`/get/data/realtime_asr_state` carries `capture_waiting` for each source of the realtime captions. It is `true` once opening the microphone has taken 3 seconds, and goes back to `false` when the open returns (`capture_waiting` in `src/realtime/session.rs`). A source without a session does not have the field. On Windows this usually means that a question on the desktop asks whether the app may use the microphone: Windows holds the open until the user answers, and the question cannot be seen from inside a VR headset (#1300). For the speaker, `capture_waiting` is always `false`, because its loopback asks nothing.

On Windows the open is given up after 120 seconds, and the session fails with `asr_capture_start_timeout`. On both Windows and Linux, a microphone that opens but passes on nothing for 5 seconds fails with the same code.

## Tests

```sh
cargo test --manifest-path native/transcription/Cargo.toml
```

The unit tests cover audio processing (level, mixing down to mono, conversion, cutting and joining phrases, deadlines), matching languages, the engines' answers (over fake communication), speech.cpp's list of models (language detection, separating speakers, refused lists), the vocabulary, the Realtime events (including the detected language) and their receiver, and how the default node is chosen on Linux. The tests that go through the endpoints are the core's `tests/transcription.rs`, `tests/realtime_asr.rs` and `tests/recognition_revocation.rs`, which use fake devices and a fake server on 127.0.0.1.

To measure the delay with the real speech.cpp and a model, use the core's `examples/live_asr.rs` (how to use it is at the top of the file).

Recognized text, audio and API keys go neither into the log nor into the output of the tests.

---

# astarot-transcription（日本語版）

音声認識の Rust クレートです。由来は Python のバックエンドの `src-python/models/transcription/` と、[`model.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py) の録音の部分（`_AudioDeviceSession`）で、Issue #278 で移しました。中核（`native/core`）がこのクレートをエンドポイントにつなぎます（`controller::transcription` と `controller::realtime_asr`）。

## 内容

| モジュール | 役割 | Python |
|---|---|---|
| `recorder` | 1 つの音源の録音。音量メーター、フレーズの切り出し、認識をまとめて動かす | [`model.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py) の `_AudioDeviceSession`、[`transcription_recorder.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_recorder.py) |
| `energy` | 音量によるフレーズの切り出し（しきい値、自動しきい値、`MIC_RECORD_TIMEOUT`） | `speech_recognition` の `listen_energy_and_audio` |
| `vad` | VAD を差し込む口（`VadEngine`、`Segmenter`） | [`audio_vad.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/audio_vad.py) の `VadRecognizerAdapter` |
| `server_vad` | speech.cpp の Silero VAD で区切る VAD のエンジン（Realtime の `server_vad` だけのセッション）。使えないときは音量の区切りに替える | [`audio_vad.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/audio_vad.py) の `VadSegmenter`、`SileroFrameProbability` |
| `phrases` | フレーズをつないで発話にする（`MIC_PHRASE_TIMEOUT`、15 秒の上限、`MIC_MAX_PHRASES`） | [`transcription_transcriber.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_transcriber.py) の `transcribeAudioQueue` |
| `providers` | OpenAI 互換の API（Groq、OpenAI、カスタム）と Deepgram。キーの確認とモデルの一覧 | [`transcription_providers.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_providers.py)、[`transcription_openai_compatible.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_openai_compatible.py)、[`transcription_deepgram.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/transcription_deepgram.py) |
| `speechcpp` | speech.cpp のモデルの一覧と語彙。内蔵の VRChat の用語は `data/vrchat_terms.txt` にあり、ビルドのときに埋め込む（#792） | [`speechcpp_asr.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/speechcpp_asr.py)、[`asr_vocabulary.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/asr_vocabulary.py)、[`vrchat_terms.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/vrchat_terms.py) |
| `terms` | 語彙（用語辞書）を認識した文、読み上げる文、翻訳の指示に当てる（#446） | なし（中核で足した） |
| `realtime` | speech.cpp の Realtime の WebSocket に音声を流し、字幕と確定した文を届ける | [`realtime_session.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_session.py)、[`speechcpp_realtime.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/speechcpp_realtime.py)、[`realtime_audio.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_audio.py)、[`realtime_events.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_events.py)、[`realtime_delivery.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_delivery.py) |
| `capture` | 録音の口。Windows は WASAPI（スピーカーはループバック）、Linux は `astarot-audio-routing` の PipeWire の録音（0.5.x までは補助プログラム `vrct-asr-capture`） | [`capture_windows.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_windows.py)、[`capture_pipewire.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_pipewire.py)、[`capture_packets.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_packets.py) |
| `endpoint_choice` | Linux で録るノードの選び方。VRCT 自身のノードを断り、「既定に従う」では既定か、それが VRCT のものなら設定した既定を選ぶ。グラフを受け取るだけなので、どの OS でも試験できる | [`capture_pipewire.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_pipewire.py) の `_validate`、`_select`、`default_endpoint` |
| `pcm` | 音量（`audioop.rms`）、モノラル化、サンプリング周波数の変換、WAV | `audioop`、`numpy`、`soxr` |

## Python と同じにしていること

- フレーズの切り出し。1024 フレームずつ音量を測り、しきい値を超えたら始め、0.8 秒の無音で終えます。前後に 0.5 秒までの無音を残し、0.3 秒に満たない音は捨てます。自動しきい値の減衰（毎秒 0.15）と倍率（1.5）も同じです。フレーズの長さの上限は `MIC_RECORD_TIMEOUT`（0 は上限なし）です。
- 発話のまとめ方。キューが空になるたびに、それまでの発話をまとめて認識し直します。`MIC_PHRASE_TIMEOUT` より長い無音、15 秒の音声、または無音のまま `MIC_PHRASE_TIMEOUT` が過ぎたら発話を終えます。結果は `MIC_MAX_PHRASES` に 1 を足した数まで待たせ、あふれたら古いものから捨てます。録音から認識へのキューは 20 件で、あふれたら古いものを捨てます。
- エンジンへの頼み方。候補の言語ごとに頼み、いちばん確かな結果を使います。言語が 1 つのときだけ言語を指定します。Whisper の API は `verbose_json` のセグメントを `MIC_AVG_LOGPROB` と `MIC_NO_SPEECH_PROB` で選びます（`gpt-*-transcribe` は `json`）。送る音声は 16 kHz の WAV です。
- 失敗の扱い。認識できなかった候補は飛ばし、どの候補でも結果がなくエンジンが失敗したときは `ASR_ERROR` で、最初の失敗の理由（`TRANSCRIPTION_API_*`）を `Failure::cause` に添えます。キーの確認はモデルの一覧が取れるか（Deepgram は `/auth/token`）で決め、待ち時間は 3 秒です。認識の待ち時間は接続 10 秒、読み書き 60 秒です。
- Realtime の約束事。24 kHz のモノラルを 20 ms ずつ送り、250 ms より古い音声は送りません。字幕の更新は 32 件、確定した文は 4 件まで待たせます。1 つの発話は 15 秒（接続して最初の発話は 120 秒）で終わらなければ失敗です。確定した文は受け取ってから 2 秒以内に届けられなければ「届けなかった」と字幕に書きます。マイクが開いてから 5 秒、最後の音声から 2 秒、何も渡さなければ失敗です（[`capture_windows.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_windows.py) と Linux の補助と同じ。スピーカーは除く）。
- VAD の区間の最長。話し続ける発話は 7 秒で切ります（`vad::MAX_SPEECH_SECONDS`）。VAD の経路では `MIC_RECORD_TIMEOUT` を使いません。
- speech.cpp のモデルの一覧。JSON の答え（`Content-Type` が `application/json`）だけを読み、1 MiB を超える答えと形の合わない一覧を断ります。言語の選択肢が `auto` を既定にして 2 つ以上あるモデルを、言語を検出するモデルとします。話者を分けるモデルは、GPU で動いているときだけ使えるとします。
- Linux で録るノード。VRCT 自身のノード（名前と印）と、NUL を含む名前や 512 バイトを超える名前は録りません。

## Python と違う点

- **リサンプラー**。Python は soxr（HQ）でした。ここでは窓付き sinc のリサンプラーで、通過帯域は出力のナイキスト周波数の 95% です。
- **スピーカーのループバックの無音**。WASAPI のループバックは何も鳴っていない間は何も渡しません。Python は Realtime の経路だけで無音を足していました。ここでは録音の経路でも 60 ms 以上の空きを無音で埋めます。発話の終わりが、次に音が鳴るまで待たされないためです。
- **停止**。Python は止めるときに認識の要求が終わるのを最大 15 秒待ちました。ここでは録音だけを止めて戻り、途中の要求の結果は捨てます。
- **OpenAI 互換の API の再試行**。SDK と同じく、通信の失敗と 408、409、429、5xx のときに 2 回まで再試行します。Python の SDK の待ち時間（揺らぎつき）とは少し違います。
- **Google のエンジン**。Python には API キーなしで使える Google のエンジンがありました。`speech_recognition` が持つ汎用のキーで非公式の Web 音声認識の窓口に音声を送るものです。公式の窓口ではなく、キーもほかのアプリに発行されたものではないので、移植していません（[core-integration.md](../../docs/records/core-integration.md) の「決まったこと」）。
- **Realtime の発話の区切り**。Python は`turn_detection`に`server_vad`だけを送り、無音の長さと余白はサーバーの既定（500 ms と 300 ms）でした。ここでは無音の長さ（既定 350 ms、`REALTIME_ASR_SETTINGS.silence_duration_ms`で 400 ms や 500 ms を含め変更できる）と、その半分で 300 ms を超えない余白（`prefix_padding_ms`）を送ります。同梱の speech.cpp（0.20.3。0.11.2 から同じ）は、無音が続いた時点で発話を確定し、後ろの余白のぶんの無音が来た時点で確定を待たずに発話を読み始めます（speech.cpp の #232、#233）。余白が短いほど、この読み取りが確定までに終わりやすくなります。0.11.1 までの speech.cpp は、余白の 2 倍のあいだに次の発話が始まらないと分かるまで発話を確定しなかったため、余白を半分にすると、サーバーの既定と同じ無音 500 ms でも確定が早くなりました。計測した PC では p50 で約 60 ms でした。既定の無音を 500 ms から 400 ms にするとさらに約 100 ms 早くなり、400 ms から 350 ms にすると規定 7 文の計測で確定が p50 で約 60 ms、音声出力が約 53 ms 短くなりました。そのかわり文の途中の間でも区切られやすくなります（#556、[音声パイプラインの遅延](../../docs/records/pipeline-latency-2026-11-18.md)）。
- **VAD**。Python は `MIC_ENABLE_VAD` のときに Silero VAD でフレーズを切っていました。`vad` に差し込み口があります。`VadEngine` を録音の設定（`Settings::vad`）に渡すと、音量の代わりにその `Segmenter` で切り、`Phrases::segmented` が Python の VAD の経路と同じにまとめます。自然な区切りで発話を確定し、上限で切れた区間は次とつなぎ（15 秒まで）、認識に送る音声の前に 0.3 秒、後に 0.5 秒の無音を足します。エンジンは `server_vad` です（[core-integration.md](../../docs/records/core-integration.md) の「判断が要ること」の 13 の (c)）。speech.cpp のサーバーに文字起こしをしない Realtime のセッションを開き、Python と同じしきい値（0.25）、前の余白（160 ms）、無音（768 ms）を送って、`speech_started` と `speech_stopped` の時刻で録音の音声を切ります。Python と違うのは、最短の発話がサーバーの値（既定 250 ms、Python は 64 ms）であること、区間の終わりに含める無音がサーバーの余白までであること（Python は 768 ms すべて）、サーバーを使えないときに認識を止めず音量で区切ることです（同じ文書の 85、87）。

## マイクが開くのに時間がかかるとき

`/get/data/realtime_asr_state` は、リアルタイム字幕の音源ごとに `capture_waiting` を返します。マイクを開き始めて 3 秒たつと `true` になり、開く処理が戻ると `false` に戻ります（`src/realtime/session.rs` の `capture_waiting`）。セッションのない音源には、この欄はありません。Windows では多くの場合、アプリにマイクを使わせてよいかをデスクトップで尋ねています。Windows は利用者が答えるまで開く処理を待たせ、その確認は VR のヘッドセットの中からは見えません（#1300）。スピーカーのループバックは何も尋ねないので、いつも `false` です。

Windows では開く処理を 120 秒で諦め、セッションは `asr_capture_start_timeout` で失敗します。開いたのに 5 秒間何も渡さないマイクは、Windows でも Linux でも同じコードで失敗します。

## 試験

```sh
cargo test --manifest-path native/transcription/Cargo.toml
```

単体の試験は音声の処理（音量、モノラル化、変換、フレーズの切り出しとまとめ方、締め切り）、言語の照合、エンジンの答え（偽の通信で）、speech.cpp のモデルの一覧（言語の検出、話者の分離、断る一覧）、語彙、Realtime のイベント（検出した言語を含む）と受け口、Linux の既定のノードの選び方です。エンドポイントを通した試験は中核の `tests/transcription.rs`、`tests/realtime_asr.rs`、`tests/recognition_revocation.rs` にあり、偽のデバイスと 127.0.0.1 の偽のサーバを使います。

本物の speech.cpp とモデルで遅れを計るときは、中核の `examples/live_asr.rs` を使います（使い方はファイルの先頭）。

認識した文、音声、API キーは、ログにも試験の出力にも入れません。
