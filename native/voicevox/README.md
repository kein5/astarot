# astarot-voicevox

In-app VOICEVOX CORE for ASTAROT (ADR-019): `astarot-voicevox-worker`, the process that loads the official C API of `voicevox_core` 0.17.1, and the pipe contract it speaks with the app.

The app ships the worker only. It loads three things from a runtime folder that the user sets up after consent, and one voice model (VVM) that the user downloads after consent:

- the C API (`voicevox_core.dll`, `libvoicevox_core.so`; MIT),
- the ONNX Runtime built for VOICEVOX (`voicevox_onnxruntime` 1.17.3; the CPU build on Linux, the DirectML build on Windows; under its own terms),
- the Open JTalk system dictionary (BSD-3-Clause).

VOICEVOX's ONNX Runtime is a build of its own and cannot share a process with the app's ONNX Runtime 1.31.0, so the worker is a child process. It never reaches the network, and nothing it writes holds a text, audio or a path beyond the fixed codes of `protocol::codes`.

## What is in it

| Part | What |
|---|---|
| `src/protocol.rs` | The "VVX1" packets on the worker's standard input and output: requests (`speak`, `cancel`, `quit`) and events (`ready`, `failed`, `audio`, `end`, `error`, `measured`, `checked`) |
| `src/files.rs` | The files of a runtime folder: everything flat in `lib/` (the two libraries, the dictionary, the license texts), and the worker's file name |
| `src/synthesis.rs` | The request loop behind a `Synthesizer` trait: synthesis in parts (28 frames, about 0.3 s, at a time) or by whole sentences, cancelling between parts, and the measurement of how fast parts render |
| `src/bin/voicevox_worker.rs` | The worker (`--features worker`): the C API bound with `libloading`, and its three modes |

## The worker

```text
astarot-voicevox-worker --runtime <dir> --model <vvm> --device cpu|gpu [--threads N] [--synthesis parts|whole]
astarot-voicevox-worker --measure --runtime <dir> --model <vvm> --device cpu|gpu [--threads N] [--style ID]
astarot-voicevox-worker --check --runtime <dir> --device cpu|gpu [--threads N]
```

- **Reading aloud** (no mode): writes `ready` with the characters and talk styles of the loaded model, then answers requests until a `quit` or the end of its input.
- **`--measure`**: renders parts of a fixed text after one warm-up part, writes `measured` (the audio and the time it took) and ends. The app runs it in a process of its own and passes `--synthesis whole` to the worker that reads aloud only when parts cannot keep up with playback. A whole sentence is never synthesized in a process that reads in parts: on DirectML, one whole-sentence synthesis made later parts in the same process about five times slower (Issue #1061, 2026-11-29).
- **`--check`**: loads the libraries and starts a synthesizer on the device, writes `checked` and ends: the last step of the runtime setup. It exits with 3 when the GPU route cannot start but the CPU can.

`--threads` defaults to 4 on the GPU route and 8 on the CPU route (decided 2026-11-29). 0, VOICEVOX's automatic choice, is refused: on a PC with 16 cores it started 125 threads and broke up playback.

On Windows the worker limits where the C API's own library loads look: the runtime's `lib/` and System32. The DirectML build of ONNX Runtime then takes the `DirectML.dll` of the operating system, and no library beside the app is loaded in its place.

## Contract

A packet is `b"VVX1"`, the length of a JSON header as a little-endian u32, the header (at most 64 KiB), then `pcm_bytes` of 24 kHz mono s16le audio (at most 2 s per packet).

- `speak` has an id larger than the one before, a style id, the text (at most 4,000 characters) and the four Scale values of the AudioQuery (speed, volume, pitch, intonation, in the ranges of VOICEVOX's sliders). The worker answers with `audio` packets and one `end`, or with one `error` (`voicevox_style_missing`, `voicevox_text_invalid`, `voicevox_synthesis_failed`).
- `cancel` ends every request up to its id: the one being synthesized stops at its next part (`end` with `cancelled: true`), and the queued ones end without audio. A whole sentence cannot be stopped midway by the C API; it ends without its audio.
- `quit` stops the request being synthesized at its next part and ends the worker. When the input closes, the worker finishes what was asked for and ends.
- A start that fails writes `failed` with one of `voicevox_runtime_incomplete`, `voicevox_library_failed`, `voicevox_onnxruntime_failed`, `voicevox_dictionary_failed`, `voicevox_gpu_unavailable`, `voicevox_synthesizer_failed`, `voicevox_model_failed` or `voicevox_arguments_invalid`.

The AudioQuery keeps everything VOICEVOX wrote except the output rate and channels (24 kHz mono) and the Scale fields set away from their defaults. The silence before the speech stays; the app drops the near-silence before the first sound, as it does for speech.cpp.

## Tests

```sh
cargo test --locked --manifest-path native/voicevox/Cargo.toml
cargo test --locked --manifest-path native/voicevox/Cargo.toml --features worker --bin astarot-voicevox-worker
```

`tests/real_runtime.rs` runs the worker with the official files on the PC that runs it. They are never part of the repository or CI, so the tests are ignored by default:

```sh
ASTAROT_VOICEVOX_RUNTIME=<folder with lib/> ASTAROT_VOICEVOX_MODEL=<0.vvm> \
  cargo test --manifest-path native/voicevox/Cargo.toml --features worker --test real_runtime -- --ignored
```

Set `ASTAROT_VOICEVOX_DEVICE=gpu` to try the GPU route (Windows, with the DirectML build).

## Building

`python tools/build_voicevox_worker.py` (`mise run build:voicevox-worker`) builds the worker into `build/` with the `release-lto` profile. The release builds (`tools/build.bat`, `tools/build_linux.py`) run it, and `tools/app_resources.py` stages it in `_internal/build/`.
