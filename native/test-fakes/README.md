# astarot-test-fakes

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
