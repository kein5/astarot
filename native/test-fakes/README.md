# astarot-test-fakes

[日本語版](#astarot-test-fakes日本語版)

Stand-ins that the tests of more than one crate share, so that a crate tests its own code with
the same stand-ins the core's tests drive it with. Only tests use this crate. It is never part of
an application build, and it has no tests of its own: the tests of `native/core`,
`native/voice-conversion` and `native/transcription` build it.

| Module or folder | What it stands in for |
|---|---|
| `src/output.rs` | An output that records what it is given (`Recorder`), and a device that does not open, fails its writes or stalls (`FaultyOutput`, `MonitorFault`). |
| `src/capture.rs` | A microphone that gives a quiet tone at a device's pace (`ToneCapture`). |
| `src/transport.rs` | Downloads served from memory (`Served`), which can hold a body until it is aborted or drop the connection partway. |
| `src/archive.rs` | Zip archives of stored files, as the runtime setups unpack them. |
| `src/asr.rs` (`transcription` feature) | Recognition APIs (OpenAI-compatible, Deepgram) and a speech.cpp Realtime WebSocket server on 127.0.0.1 (`FakeAsr`). |
| `src/transcription_capture.rs` (`transcription` feature) | Microphones and speakers in memory for `astarot-transcription::capture::CapturePlatform` (`FakeCapture`). |
| `tests/fixture/` | The stand-in RVC and VOICEVOX workers, and what they share. |

## The stand-in workers

The workers are programs, not part of the library. A crate whose tests start one names the file
as a `[[bin]]` of its own: its tests find only its own binaries (`CARGO_BIN_EXE_<name>`), and a
`[[bin]]` builds against its own package's dependencies. The core builds `fake-rvc-worker` and
`fake-voicevox-worker`, and the voice-conversion crate builds `fake-rvc-worker-vc` from the same
RVC file, under a name of its own so that a build of both packages writes two files. Under
`tests/`, the programs stay out of the coverage of the crates that build them.

---

# astarot-test-fakes（日本語版）

複数のクレートの試験が共有する代役です。中核の試験が使うものと同じ代役で、各クレートが自分のコードを試験できます。このクレートを使うのは試験だけです。アプリのビルドには入らず、自分の試験も持ちません。`native/core`、`native/voice-conversion`、`native/transcription`の試験がこれをビルドします。

| モジュールかフォルダー | 何の代わりか |
|---|---|
| `src/output.rs` | 渡されたものを記録する出力（`Recorder`）と、開かない、書き込みに失敗する、または止まるデバイス（`FaultyOutput`、`MonitorFault`）。 |
| `src/capture.rs` | デバイスと同じ速さで小さな音を出すマイク（`ToneCapture`）。 |
| `src/transport.rs` | メモリから渡すダウンロード（`Served`）。中止されるまで本文を止めておくことも、途中で接続を切ることもできる。 |
| `src/archive.rs` | 無圧縮のファイルを入れたzip。実行環境の準備が展開するものと同じ形。 |
| `src/asr.rs`（`transcription`の機能） | 127.0.0.1に立てた認識のAPI（OpenAI互換、Deepgram）と、speech.cppのRealtimeのWebSocketサーバー（`FakeAsr`）。 |
| `src/transcription_capture.rs`（`transcription`の機能） | `astarot-transcription::capture::CapturePlatform`のための、メモリの中のマイクとスピーカー（`FakeCapture`）。 |
| `tests/fixture/` | RVCとVOICEVOXのワーカーの代役と、その共通の部分。 |

## 代役のワーカー

ワーカーはプログラムで、ライブラリの一部ではありません。試験でワーカーを起動するクレートは、そのファイルを自分の`[[bin]]`として指定します。試験が見つけられるのは自分のクレートの実行ファイル（`CARGO_BIN_EXE_<名前>`）だけで、`[[bin]]`は自分のパッケージの依存でビルドされるためです。中核は`fake-rvc-worker`と`fake-voicevox-worker`をビルドします。voice-conversionのクレートは、同じRVCのファイルから`fake-rvc-worker-vc`をビルドします。名前を分けてあるので、両方のパッケージをビルドしても2つのファイルになります。`tests/`の下に置くことで、これらのプログラムは、ビルドするクレートのカバレッジに入りません。
