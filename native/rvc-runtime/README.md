# astarot-rvc-runtime

[日本語版](#astarot-rvc-runtime日本語版)

Inference-only RVC voice conversion in Rust (issue #275; Phase 1: offline conversion,
Phase 2: streaming conversion, Phase 3: the application's voice changer).

The application runs it as `astarot-rvc-worker` (`src/bin/rvc_worker.rs`), a separate
process that replaces the external PyTorch runtime the voice changer used before. See
[Application worker](#application-worker-phase-3).

## What it does

| Stage (spec section) | Where | How |
|---|---|---|
| Voice model `.pth` (3.1, 3.2) | `src/pth.rs`, `src/model.rs` | Reads the zip + pickle checkpoint directly. The pickle reader only knows tensors, lists, dicts and numbers and refuses anything else, so a model file cannot run code. Half-precision weights are widened to `f32`. |
| Index `.index` (3.3, 7) | `src/index.rs` | Reads FAISS `IVF…,Flat` (what training writes) and flat L2 files; searches the `nprobe` closest lists like FAISS does. A trained-but-empty index is refused. |
| Input filter (4) | `src/filter.rs` | Fifth-order Butterworth high-pass at 48 Hz, applied forward and backward. |
| Splitting long input (4) | `src/pipeline.rs` | Cuts at the quietest point near every interval, with reflected padding. |
| F0 (5) | `src/f0.rs`, `src/backend.rs` | Log-mel front end and salience decoding here; the RMVPE network runs on ONNX Runtime. Extractors sit behind the `F0Estimator` trait. |
| HuBERT features (6) | `src/backend.rs` | ONNX Runtime; one graph gives both the v2 (768) and the v1 (256) features. |
| Blend, protect, ×2 (7, 8) | `src/index.rs`, `src/pipeline.rs` | |
| Synthesizer (9) | `src/synth.rs`, `src/onnx.rs` | The VITS + NSF network is built as an ONNX graph from the model's own weights at load time, for v1/v2, with or without F0, at any upsampling layout. |
| Noise and seed (9.2, 13.2) | `src/noise.rs` | All randomness is generated here and fed to the graph, so a seed fixes the output. |
| Loudness mix, resampling, peak limit (10) | `src/audio.rs` | |
| Synthesizer window (9.3) | `src/synth.rs`, `src/backend.rs` | `Synthesizer::synthesize_window`: the prior encoder sees the whole window, the flow starts 24 frames before `skip_head`, and only `return_length` frames are decoded. Offline conversion uses the same graph over the whole range. |
| Streaming (12) | `src/stream.rs` | `Stream`: fixed blocks of 16 kHz input, one block of output at the model's rate per call. See [Streaming](#streaming-spec-section-12). |
| Causal input filter (12) | `src/filter.rs` | `CausalFilter`: the same Butterworth run forward twice, keeping its memory between blocks. |
| HuBERT graph from the checkpoint (6) | `src/hubert.rs` | `FeatureExtractor::from_checkpoint`: the Transformers-format `hubert_base` folder (`config.json`, `pytorch_model.bin`) is read with the same pickle reader and turned into the same graph `export_hubert_onnx.py` exports, so no exported file has to be distributed. |
| Streaming rate conversion | `src/audio.rs` | `StreamResampler`: the Kaiser-windowed sinc of `resample`, made causal by a fixed delay (2.1 ms at 48 to 16 kHz, 0.9 ms at 40 to 48 kHz). |
| Application worker | `src/bin/rvc_worker.rs` | The live-VC pipe contract of the application around `Stream`. |

Not implemented: formant shift, and F0 extractors other than RMVPE.

## Assets

The two fixed networks are data, not code, and are not part of this repository.

| File | Source | Licence |
|---|---|---|
| `rmvpe.onnx` | `lj1995/VoiceConversionWebUI` on Hugging Face (pinned revision and SHA-256 in `reference/setup_reference.py`) | MIT |
| `hubert.onnx` | Exported by `reference/export_hubert_onnx.py` from the Transformers-format `hubert_base` of the same repository, with the stock `transformers.HubertModel` | MIT (repository); the upstream ContentVec/HuBERT terms must be confirmed before bundling (spec section 14) |

The application does not bundle them. Its runtime setup fetches `hubert_base`'s
`config.json` and `pytorch_model.bin` and `rmvpe.onnx` after the user's consent, from the
pinned revision above, and the worker builds the HuBERT graph from the checkpoint
(`FeatureExtractor::from_checkpoint`); `hubert.onnx` is only used by the tests. Sources and
licences are recorded in `docs/internals/licensing.md`.

## Use

```sh
cargo run --release --bin rvc-infer -- \
  --model voice.pth --index voice.index \
  --hubert hubert.onnx --rmvpe rmvpe.onnx \
  --input in.wav --output out.wav --seed 1
```

`--seed` makes the output reproducible; without it every run draws new noise, like the
reference. `rvc-infer` prints timings only. The library reports errors without audio or
text content, and nothing in it logs samples.

Streaming conversion of a file, block by block, with the processing time of every block:

```sh
cargo run --release --bin rvc-stream -- \
  --model voice.pth --index voice.index \
  --hubert hubert.onnx --rmvpe rmvpe.onnx \
  --input in.wav --output out.wav --block-ms 250 --extra-ms 2500
```

It feeds the blocks back to back rather than at the pace of a live input and prints the
per-block time, the real-time factor and how many blocks took longer than they last.

ONNX Runtime is downloaded by the `ort` crate at build time (feature `download-binaries`,
on by default). `--features cuda` selects the CUDA provider. The provider needs cuDNN 9 at
run time, found through the library path. If the provider cannot start (no GPU or driver,
a missing CUDA or cuDNN library), loading now fails with `Error::DeviceUnavailable`
instead of ONNX Runtime's silent fall back to the CPU; operators the provider lacks still
run on the CPU.

| Feature | What it does |
|---|---|
| `download-binaries` (default) | links the ONNX Runtime build `ort` downloads; tests and the two tools above |
| `cuda` | the CUDA execution provider |
| `load-dynamic` | no ONNX Runtime at build time: `backend::load_runtime(path)` loads `libonnxruntime.so` / `onnxruntime.dll` at run time |
| `worker` | `load-dynamic` + `cuda`, and the `astarot-rvc-worker` binary |

On Windows the DirectML provider's Rust side is always built in (`ort`'s `directml` feature as a
Windows dependency, as in `native/translate-onnx`); whether it runs depends on the ONNX Runtime
library that is loaded (the DirectML build).

The library and the process's one environment come from `native/onnx-runtime`
(`astarot-onnx-runtime`), the crate the application's chat reading and local translation use
too. `backend::load_runtime(path)` loads exactly that file (`ORT_DYLIB_PATH` is ignored) and
refuses once the environment exists. The binaries stop ONNX Runtime's usage reports first
thing (`astarot_onnx_runtime::disable_telemetry_for_process`).

`backend::set_intra_threads(Some(n))` limits each session's CPU thread pool (ONNX Runtime's
default is one thread per physical core and ignores the process's CPU affinity);
`rvc-infer` and `rvc-stream` do not expose it yet, the worker does (`--threads`).

## Verification

`cargo test` runs three groups:

- **Unit and offline tests** need nothing but the repository. `tests/data` holds tiny
  voice models with random weights, the reference's output for them and a small FAISS
  index (written by `reference/make_test_data.py`; no trained weights, no recordings).
- **Conformance tests** (`tests/conformance.rs`) compare against the reference
  implementation and require `--include-ignored` and all fixtures.
- **Streaming conformance tests** (`tests/streaming.rs`) compare block by block against
  the reference's real-time engine, with fixtures from `reference/dump_streaming.py`, and
  require the same option.

To reproduce the conformance run (about 2.6 GB under `~/.cache/vrct-vox/rvc-reference`,
or `RVC_REFERENCE_DIR`; needs `uv`):

```sh
python native/rvc-runtime/reference/setup_reference.py          # pinned engine, weights, model, clip, venv
REF=~/.cache/vrct-vox/rvc-reference
$REF/venv/bin/python native/rvc-runtime/reference/export_hubert_onnx.py
$REF/venv/bin/python native/rvc-runtime/reference/dump_reference.py
$REF/venv/bin/python native/rvc-runtime/reference/dump_streaming.py   # after dump_reference.py
cd native/rvc-runtime && RVC_REQUIRE_REFERENCE=1 cargo test -- --include-ignored --nocapture   # METRIC lines
```

What is downloaded, all pinned by SHA-256:

- the reference engine at the commit the application already pins (`81eed5e8…`), run on
  the CPU in single precision;
- a real v2 / 48 kHz / F0 voice model with its index: *Saisho Utane* (CC BY 4.0), the
  model in the application's catalogue;
- a real v2 / 40 kHz / F0 model: the published `pretrained_v2/f0G40k.pth` base generator
  (MIT), saved as an inference model by `dump_reference.py` with its weights unchanged;
- a 3.4 s speech clip from the VOiCES corpus (CC BY 4.0), 16 kHz mono, used by the
  conformance tests, and a 7 s LibriSpeech utterance (CC BY 4.0) for the listening set;
- random-weight models for v1/v2 × F0/no-F0 × 32/40/48 kHz, generated locally.

The reference is driven as a black box: the scripts call its public entry points and
record the values that cross them.

### Results

Measured on 2026-11-15, Linux, AMD Ryzen 9 9900X, CPU execution, ONNX Runtime 1.31 via
`ort` 2.0.0-rc.15, reference on PyTorch 2.11.0 (CPU, fp32). These are measurements of
this machine, not guarantees.

| Check (spec 13.1) | Result |
|---|---|
| Input filter and padding | max abs error 2.8e-8 |
| HuBERT features, v2 / v1 | relative error 1.8e-6 / 1.7e-6, cosine similarity 1.0000000 (min over frames) |
| RMVPE F0 | voicing agreement 100 % (941 and 5271 frames); cents error mean 0.016, max 0.08 (max 4.5 on the long input) |
| Quantised pitch from the reference F0 | identical |
| Quantised pitch end to end | 1 of 941, 0 of 941, 0 of 5271 frames differ, never by more than one step |
| Index search (88 024 vectors) | same neighbours in the same order in 469 / 469 frames; distance relative error ≤ 4.9e-7 |
| Blended features | relative error 9.0e-8 |
| Synthesizer input features, end to end | relative error ≤ 1.9e-6 |

| Check (spec 13.2) | Result |
|---|---|
| Synthesizer, noise off, reference inputs: trained v2 48 kHz / 40 kHz | SNR 89.6 – 91.0 dB / 86.1 dB |
| Same, random weights (v1/v2, F0/no-F0, 32/40/48 kHz) | SNR 122 – 132 dB |
| Whole pipeline, noise off, random weights | SNR 70 – 97 dB |
| Whole pipeline, noise off, trained models | SNR 13 – 18 dB sample by sample; 86 – 91 dB once the reference's pitch track is substituted (see below) |
| Long input (110 s, split thresholds 1/6/38/41 s) | same cut position and piece lengths as the reference |
| Loudness mix 0.25 + resampling 48 → 44.1 kHz on the reference's synthesizer output | SNR 81.7 dB |
| Seeded noise | same seed gives identical samples; another seed changes them |
| Seeded noise, log-spectral distance to the reference | 6.91 dB and 7.90 dB, against 6.87 dB and 7.97 dB between two seeds of the reference itself |
| Seeded noise, F0 of the output against the reference's output | voicing agreement 98.8 % / 95.6 %, mean cents error 4.2 / 5.6 (reference against itself: 98.8 % / 99.1 %, 5.8 / 5.4) |

On the trained-model line: a trained source filter follows the excitation phase, and the
phase is the integral of the pitch. Our F0 differs from the reference's by 0.016 cents on
average, which is enough to move the waveform: shifting the *reference's own* pitch input
by 0.02 cents drops its SNR against itself to 10 – 15 dB. With the reference's pitch track
and our own features the output agrees to 86 – 91 dB. So the remaining sample-level
difference is that pitch difference, not the synthesizer.

The 40 kHz output F0 agreement (95.6 % against 99.1 %) looked worse than the reference's
own seed-to-seed spread with a single seed. Measured over four seeds in the objective
comparison below, it is within that spread.

**Listening (spec 13.2), 2026-11-15:** the maintainer listened to the four public cases
below in a browser and could not tell the Rust output from the reference; all four were
judged the same voice and phrasing. ABX trial counts were not recorded.

**Not verified:** listening with v1, 32 kHz or F0-less models (no public model was
available, see below); performance against the external runtime of earlier versions (13.3)
was measured later ([Measurements](#measurements-2026-11-15)); fp16 and CUDA have not been run; no real v1, 32 kHz or F0-less voice
model was available, so those variants are verified with random weights and, for v1, the
HuBERT v1 features.

### Listening comparison (spec 13.2)

The numbers above cannot stand in for listening. `reference/make_listening_set.py`
prepares a blind comparison:

```sh
$REF/venv/bin/python native/rvc-runtime/reference/make_listening_set.py
# your own models and recordings (kept local, never uploaded or committed):
$REF/venv/bin/python native/rvc-runtime/reference/make_listening_set.py \
  --voice my_v1.pth my_v1.index --voice my_32k.pth --input me.wav --transpose 0 --transpose 12
```

For every model and input it converts the same 16 kHz audio three times with the same
settings: the reference with two different noise seeds and this runtime. It then writes
`$REF/listening/index.html`, an ABX page (Japanese) with the audio embedded in it. Open
it in a web browser; an editor's built-in preview may show the page without playing
sound. `--page-only` rebuilds the page from an existing set without converting again.

- Each trial plays A, B and X, where X repeats one of the two, and asks which. Which
  pair is on screen and which side is the reference are hidden and random.
- Half of the trials are the control "reference against reference with another seed".
  Synthesis noise makes any two runs differ a little, so the control shows how well
  that alone can be heard; "reference against Rust" is read against it.
- After the trials, each model gets the specification's question: do the two sound like
  the same voice with the same phrasing?
- The result (correct answers per pair with a binomial p value, and the judgements) can
  be saved as JSON for the pull request.

Without arguments the set holds the two public models and two public clips (the VOiCES
clip and a LibriSpeech utterance, both CC BY 4.0): four cases, 48 trials. The
specification asks for v1/v2, 32/40/48 kHz and with/without F0; the public set covers v2
with F0 at 40 and 48 kHz only, so the other variants need models passed with `--voice`.

### Objective comparison

`reference/objective_compare.py` measures what the listening test asks, with models
pinned in `setup_reference.py` (about 1.4 GB more):

| Question | Measure |
|---|---|
| Same voice? | speaker-embedding cosine similarity (SpeechBrain ECAPA-TDNN, VoxCeleb; Apache-2.0) |
| Same phrasing? | character error rate between Whisper-small transcripts (Apache-2.0), and against the input's transcript |
| As natural? | TorchAudio-Squim subjective MOS estimate |
| Same timbre? | MFCC distortion (mel-cepstral distortion formula on MFCCs), log-spectral distance |
| Same intonation? | F0 voicing agreement and pitch difference in cents (RMVPE) |
| Same level? | RMS level difference |

Synthesis noise is random, so every model and input is converted with four seeds by
both implementations. A measure passes when "runtime against reference" is no further
apart than the reference's own seeds are from each other (for the per-output measures:
the runtime's mean lies within the reference's range widened by half of it).

```sh
$REF/venv/bin/python native/rvc-runtime/reference/objective_compare.py --language en
# your own models and recordings (kept local):
$REF/venv/bin/python native/rvc-runtime/reference/objective_compare.py --voice my.pth my.index --input me.wav --language ja
```

It writes `$REF/objective/report.md` and `report.json`. Transcripts are only used for
the error rates and are neither printed nor stored.

Results (2026-11-15, same machine, CPU; the two public models × the two public clips,
seeds 7–10). Each cell gives the lowest and highest per-case mean over the four cases.

| Measure | Reference against reference | Runtime against reference | Within the spread |
|---|---|---|---|
| Speaker similarity (cosine) | 0.915 – 0.965 | 0.915 – 0.970 | 4 / 4 |
| CER between transcripts | 0.000 – 0.036 | 0.000 – 0.027 | 4 / 4 |
| MFCC distortion | 21.616 – 30.184 | 21.556 – 30.430 | 4 / 4 |
| Log-spectral distance (dB) | 7.031 – 7.936 | 7.044 – 7.933 | 4 / 4 |
| F0 voicing agreement | 0.948 – 0.989 | 0.947 – 0.990 | 4 / 4 |
| F0 difference (cents, median) | 2.504 – 2.857 | 2.444 – 2.894 | 4 / 4 |
| Level difference (dB) | 0.099 – 0.338 | 0.088 – 0.361 | 4 / 4 |
| Squim MOS estimate | 3.760 – 4.450 | 3.741 – 4.426 | 4 / 4 |
| CER against the input transcript | 0.000 – 0.030 | 0.000 – 0.027 | 4 / 4 |

36 of 36 measures are within the reference's own spread. For the per-output measures (MOS and
CER against the input) the columns compare the outputs of each implementation rather than pairs.
The MFCC distortion uses librosa MFCCs, so its values are not comparable with published
mel-cepstral distortion figures; only the comparison between the columns is meaningful.
With four seeds, the 40 kHz voicing agreement that looked low in the single-seed
conformance test (95.6 % against 99.1 %) is within the reference spread (0.947 – 0.965
against 0.948 – 0.955).

### Speed and memory (same machine, CPU)

| Input | Time | Peak memory |
|---|---|---|
| 3.4 s, v2 40 kHz | 1.2 s (RTF 0.35) plus 0.8 s to load | 1.7 – 2.0 GiB |
| 3.4 s, v2 48 kHz with index | 1.3 s (RTF 0.39) plus 1.0 s to load | 2.1 GiB |
| 60 s in one piece, v2 40 kHz | 9.0 s (RTF 0.15) | 6.0 GiB |

Memory grows with the square of the piece length (self-attention at 100 frames per
second). `Chunking` defaults to the reference's values for a capable GPU (3 / 10 / 60 /
65 s); smaller `center` and `max` bound the memory.

## Streaming (spec section 12)

`Stream` converts fixed blocks of 16 kHz audio. Lengths are whole 10 ms frames (`Layout`):

| Setting | Default | Meaning |
|---|---|---|
| `block` | 25 (0.25 s) | audio per call |
| `crossfade` | 5 (0.05 s) | crossfade between consecutive blocks |
| `search` | 1 (0.01 s) | how far the crossfade position is searched |
| `extra` | 250 (2.5 s) | left context the synthesizer sees but does not return |

The defaults are the reference real-time GUI's. Each call moves a window of
`extra + crossfade + search + block` frames by one block and then:

1. filters the new block with the causal high-pass (`highpass`, on by default);
2. takes content features over the whole window, repeats the last frame, blends with the
   index from frame `extra / 2` on, and doubles to 100 fps;
3. extracts pitch from the newest `block + 800` samples (rounded up to 5120 − 160 for
   RMVPE), interpolates, transposes and quantises it, moves the pitch history by one block
   and writes the extractor's frames `[3, n − 1)` over its last `n − 4` frames;
4. synthesizes `block + crossfade + search` frames after `extra` frames of context;
5. joins the result to the previous block: the start of the new audio is compared with the
   kept tail at every offset within `search`, the offset with the highest normalised
   cross-correlation is taken, and the two are crossfaded with a squared-sine curve.

All buffers and the pitch history start at zero, as in the reference. Output appears
`block + crossfade + search` after the input (0.31 s with the defaults), plus the
processing time.

### Against the reference's real-time engine

`reference/dump_streaming.py` drives the reference's real-time engine (`infer.rtrvc.RVC`)
block by block with all noise zero, and records each block's window, features, pitch
history, synthesizer inputs and output. The synthesizer window is also checked on its own
against the reference synthesizer's `infer(…, skip_head, return_length)`.
Measured on 2026-11-15, same machine and setup as above (CPU, fp32):

| Check | Result |
|---|---|
| Synthesizer window, reference inputs (trained 48 / 40 kHz; random v1 F0, v2 F0-less; flow starting inside and after the context) | SNR 102 – 114 dB trained, 130 – 132 dB random |
| Same, tiny committed models (no download) | relative error < 1e-4 |
| Window contents, 13 blocks × 3 models | identical |
| Content features | relative error ≤ 5.9e-6 |
| Synthesizer input features (after repeat, blend, doubling) | relative error ≤ 6.1e-6 |
| Quantised pitch history | identical (0 of 1703 frames differ); continuous pitch 0.015 cents mean, 0.05 max |
| Synthesizer output per block, F0-less random model | SNR ≥ 131 dB |
| Synthesizer output per block, trained models | worst block SNR 38.3 dB (40 kHz) and 40.6 dB (48 kHz); 102 dB and 100 dB with the reference's synthesizer inputs (the remaining difference is the pitch difference explained above) |

### Against offline conversion

The stream's output, delayed by `crossfade + search`, compared with offline conversion of
the same 3.4 s clip (48 kHz model with index, protect off, noise zero, the first second
left out). Log-spectral distance is dominated by the quiet parts of the spectrum, so the
reference's own real-time output (its per-block output joined with the same crossfade) is
the yardstick:

| Stream | Log-spectral distance to offline |
|---|---|
| Reference real-time engine, 0.25 s blocks, 1 s context, no filter | 7.50 dB |
| Runtime, same layout, no filter | 7.50 dB |
| Runtime, same layout, causal filter | 7.65 dB |
| Runtime, 0.25 s blocks, 2.5 s context, causal filter | 7.34 dB |
| Runtime, 0.5 s blocks, 2.5 s context, causal filter | 7.29 dB |

The causal filter has the same magnitude response as the zero-phase one; on the clip the
filtered signals differ by 0.83 dB log-spectral distance, while their waveforms do not line
up (SNR 0.2 dB), because two forward passes still turn the phase by about a radian at
500 Hz.

### Speed

`rvc-stream` on a 31 s speech file (the two public clips, three times over), seed 1,
blocks fed back to back after three untimed warm-up blocks. The real-time factor is a
block's processing time over its duration; it must stay below 1 for every block.

Measured 2026-11-15 on the same machine (AMD Ryzen 9 9900X, 12 cores / 24 threads;
NVIDIA GeForce RTX 4080 SUPER, driver 620.70, CUDA 13, cuDNN 9.26 from the library path).
**The machine was heavily loaded by unrelated work during the run: load average 23 – 30
on 24 hardware threads**, from other jobs using several cores each. The CPU figures are
therefore pessimistic and are not this machine's unloaded speed; the CUDA figures are less
affected but not free of it either. Repeat on an idle machine before drawing conclusions.

| Device | Model | Block / extra | Per block mean / p95 / max | RTF mean / p95 / max | Blocks over time |
|---|---|---|---|---|---|
| CPU | 48 kHz + index | 0.25 s / 2.5 s | 290 / 340 / 393 ms | 1.16 / 1.36 / 1.57 | 122 of 125 |
| CPU | 48 kHz + index | 0.25 s / 1.0 s | 203 / 229 / 266 ms | 0.81 / 0.92 / 1.06 | 2 of 125 |
| CPU | 48 kHz + index | 0.5 s / 2.5 s | 347 / 393 / 417 ms | 0.69 / 0.79 / 0.83 | 0 of 62 |
| CPU | 40 kHz | 0.25 s / 2.5 s | 253 / 304 / 342 ms | 1.01 / 1.22 / 1.37 | 62 of 125 |
| CUDA | 48 kHz + index | 0.25 s / 2.5 s | 37 / 56 / 64 ms | 0.15 / 0.23 / 0.26 | 0 of 125 |
| CUDA | 48 kHz + index | 0.1 s / 2.5 s | 34 / 52 / 96 ms | 0.34 / 0.52 / 0.96 | 0 of 313 |
| CUDA | 48 kHz + index | 0.1 s / 1.0 s | 34 / 55 / 81 ms | 0.34 / 0.55 / 0.81 | 0 of 313 |
| CUDA | 40 kHz | 0.25 s / 2.5 s | 25 / 48 / 64 ms | 0.10 / 0.19 / 0.26 | 0 of 125 |

Under this load, CUDA stays within real time in every layout tried, down to 0.1 s blocks
(0.16 s latency plus processing). The CPU meets RTF < 1 for every block only with 0.5 s
blocks; with the reference GUI's defaults it does not. A stage-by-stage timing on the same
loaded machine put the cost of a 0.25 s block at about 100 ms for content features over the
2.8 s window, 20 ms for pitch, 80 – 100 ms for the synthesizer (almost all of it the decoder
for 0.31 s of 48 kHz audio) and 3 ms for the index.

Not measured: an idle machine, weaker CPUs, and CPU thread limits. ONNX Runtime ignores
the process's CPU affinity (it started 70 threads under `taskset -c 0-3`), so restricting
cores with `taskset` would over-subscribe them and say little about a smaller CPU; a
measurement on weaker hardware needs a thread-count setting (added in Phase 3:
`backend::set_intra_threads`; not yet measured on the CPU). The CUDA output was not
compared against the CPU output.

### Where streaming differs from the reference's real-time GUI

These follow the specification's wording or are left to it; each is a setting or a
small change if the specification decides otherwise.

- **Crossfade length.** The specification says 0.05 s. The reference GUI sizes its window
  with the crossfade setting but caps the fade itself at 0.04 s. The runtime fades over the
  whole `crossfade`.
- **Search range.** The specification says "one block"; the reference searches one 10 ms
  frame, which is what the runtime does by default (`search: 1`). Searching a whole block
  (0.25 s) would let a block start up to 0.25 s early or late.
- **Sample rate of the crossfade.** The reference crossfades at the sound device's rate,
  after resampling; the runtime at the model's rate. Device rates belong to Phase 3.
- **Input filter.** The reference's real-time path has no high-pass; the specification
  asks for one, so the causal filter is on by default (`highpass: false` matches the
  reference).
- **Protect.** The reference's real-time engine has no protect, and neither has `Stream`.
- **Index lookups with missing neighbours.** The reference skips the blend for the whole
  block when any frame gets fewer than eight neighbours; the runtime blends each frame
  with the neighbours it found, as offline conversion does. This only happens with very
  small index lists.
- **Not included:** the GUI's input gate, loudness mix, noise reduction, phase vocoder,
  formant shift, and device input and output.

## Application worker (Phase 3)

`astarot-rvc-worker` is what the application starts for the voice changer. It speaks the
application's live-VC pipe contract (`native/voice-conversion/src/protocol.rs`, "VVC1"; up
to 0.4 [`src-python/models/voice_conversion/protocol.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/protocol.py)): a `ready` packet, or a `failed`
packet with a fixed code, then one `output` packet of 48 kHz mono 16-bit audio for every
`input` packet. Every packet is one block of `--block-ms` (20 to 200 ms in steps of 20; 80 ms
when it is not given, the external runtime's). The application passes its Advanced setting
(`RVC_BLOCK_MS`, #531), and the `ready` packet confirms the block in `block_frames`; the
owner refuses a worker that confirms another. By default the setting is automatic and the
application passes `--block-ms auto`: before `ready` the worker times the GPU on 40 ms blocks
of a test tone (one block to settle, then the median of three) and keeps the shortest of 40,
60, 80, 100, 120, 160 and 200 ms that is at least 1.4 times that time, or 200 ms when none is;
a longer block takes little longer to convert. On DirectML a length other than 40 ms gets the
networks loaded again (about 3 s): DirectML converted blocks of a second length four to six
times slower on the sessions that had run the first. On the CPU it uses 40 ms packets. The
application also passes `--block-cache <state>/vc_runtimes/rvc-block-lengths.json`: the worker
keeps each choice there under a hash of the voice model (path, size, modification time), the
index when one is used, the device, the GPU's name (CUDA device 0 from the NVIDIA driver,
DirectML's preferred adapter), the ONNX Runtime library and the thread count, and a later start
with the same hash converts in that length without timing the GPU (no reload on DirectML
either). The file holds only the hashes and the lengths. When the user chooses Automatic again,
the application puts `rvc-block-lengths.remeasure` beside it; the next automatic start then
times the GPU instead of using its kept length, replaces that entry and removes the file
(decided 2026-11-21). Delete the cache to have every pair timed again. `ready` then says the chosen block and the owner
converts in it. The 1.4 leaves room for the round trip at the microphone's pace, when the
GPU idles between blocks and clocks down ([the measurements](../../docs/records/rvc-low-latency-2026-11-20.md)). The owner
(`native/voice-conversion`, on a thread of the app; on Linux the worker gets
`PR_SET_PDEATHSIG`), the managed sink, mute and the speech-through-conversion path start and
stop the worker.

```sh
python tools/build_rvc_worker.py   # cargo build --no-default-features --features worker → build/astarot-rvc-worker
astarot-rvc-worker --runtime <dir> --model voice.pth --session <32 hex> [--index f.index] [--pitch n] [--index-rate r] [--device auto|cuda|directml|cpu] [--directml <dir>] [--block-ms auto|40] [--block-cache <file>]
astarot-rvc-worker --runtime <dir> --probe [--device cuda|directml|cpu|auto]   # exit 0 runs; 3 the GPU cannot be used (auto: the CPU can); 4 broken
```

- **Runtime folder** (set up by `native/voice-conversion/src/runtime.rs` after consent; up to
  0.4 by [`src-python/models/voice_conversion/runtime_setup.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/runtime_setup.py)). On a PC with an NVIDIA
  driver: `lib/` holds ONNX Runtime 1.31.0 (CUDA 13 build, Microsoft's NuGet package
  `Microsoft.ML.OnnxRuntime.Gpu.Windows` or `.Gpu.Linux`; its GitHub release until
  2026-11-18) with CUDA 13.4 Update 1 and cuDNN 9.26 (NVIDIA's PyPI wheels; driver
  580 or later; the provider has kernels for sm_75 to sm_120, Turing and later). Without
  one: only ONNX Runtime's CPU build. `assets/` holds `hubert_base` and `rmvpe.onnx`. The
  worker loads the CUDA libraries from `lib/` itself, then ONNX Runtime, so nothing depends
  on the system's library path. The list of those libraries is the app's own
  (`astarot_onnx_runtime::Build`, #1347), so the worker and the app's translation load the
  same files.
- **DirectML folder** (Windows, `--directml`): the `lib/` of the app's "ONNX Runtime ·
  DirectML" runtime, shared with the local translation (`onnxruntime-directml`: ONNX Runtime
  1.24.4, the last DirectML build, and DirectML 1.15.4, from NuGet after consent). The owner
  passes it at every start when it is set up; a start cannot name it. A process loads one
  ONNX Runtime, so the worker decides which folder to load before it loads anything, and
  loads `DirectML.dll` first. The DirectML provider takes the GPU DirectML ranks highest for
  performance (`HighPerformance`, GPUs only), so a laptop's discrete GPU over its integrated
  one; memory patterns and parallel execution are off, as DirectML requires. The DirectML
  build of ONNX Runtime ends at 1.24.4 (DirectML is in sustained engineering); the worker's
  `ort` 2.0.0-rc.15 runs it (API 22 on Windows, API 17 elsewhere). This limit was accepted on
  2026-11-20; what to do is decided when the worker's `ort` needs a newer ONNX Runtime than
  1.24.
- **Integrated GPUs** (Windows): before converting under `auto`, the worker asks ONNX
  Runtime's device discovery about the GPU DirectML would take (the first in DXGI's
  high-performance order, `backend::directml_adapters`). When its `Discrete` is `0`, it
  converts on the CPU instead: an Intel Iris Xe took about 240 ms for a 40 ms block
  ([measurements](../../docs/records/rvc-execution-providers-2026-11-20.md)). `--device
  directml` and `--probe` still take an integrated GPU.
- **Where it converts** (`--device`, default `auto`): `auto` takes CUDA when the runtime has
  the CUDA provider and its libraries load, else DirectML when a DirectML folder is there and
  the GPU is not an integrated one, else the CPU; a GPU whose check graph cannot run then leaves the CPU of the library
  already loaded. On a PC with both, CUDA comes first, as before DirectML was offered. The
  `ready` packet says which (`profile`: `low` for a GPU, CUDA or DirectML, `cpu`) and the
  delay the worker adds (`latency_ms`); the application shows both. `--device cuda` and
  `--device directml` keep the strict form (`vc_gpu_unavailable`,
  `vc_directml_unavailable`). Missing or broken libraries are `vc_runtime_incomplete`. The
  setup probes the DirectML runtime with `--device auto` on DirectML (exit 3 and a warning
  when no GPU can be used through it).
- **GPU layout** (CUDA and DirectML): one stream block per packet, a 20 ms crossfade at every
  block length, a 10 ms search for it, 2 s of context, every packet converted before it is
  answered. At 80 ms this is `Layout { block: 8, crossfade: 2, search: 1, extra: 200 }`: the
  external runtime's profile with a 20 ms crossfade instead of 40 ms, which brings the added
  delay (crossfade, search and the two rate conversions) from 52 ms to 32 ms. Every block
  length adds the same 32 ms: at 40 ms the layout is `Layout { block: 4, crossfade: 2, search:
  1, extra: 200 }`, and at 20 ms the crossfade is as long as the block (`Layout { block: 2,
  crossfade: 2, search: 1, extra: 200 }`; 22 ms with the 10 ms crossfade it had before). The
  length comes from a listening check: every 10 ms crossfade broke up at the joins, and every
  one of 20 ms or more sounded fine
  ([decisions](../../docs/records/rvc-low-latency-2026-11-20.md#decisions-2026-11-20), 2026-11-27
  and 2026-11-28, #928).
  The 2026-11-18 measurements of `rvc-stream` ([pipeline latency](../../docs/records/pipeline-latency-2026-11-18.md),
  "Voice conversion") converted a 40 ms block in about 11 ms on average, but a few blocks per run
  took 55 to 72 ms and came too late.
- **CPU layout**: 0.5 s blocks, 50 ms crossfade, 10 ms search, 2.5 s of context, the only
  layout of the Phase 2 measurements in which every CPU block took less time than it lasts.
  The blocks are converted on a thread of their own, whatever the packets' length; every
  packet is answered at once from what that thread finished, a fixed 14 packets (1.12 s) of
  80 ms later (26 packets, 1.04 s, of 40 ms), which leaves a whole block's time for
  converting each block. Added delay 1182 ms with 80 ms packets. Until the first converted audio is
  due, the answers are silence (`vad_silence`). A block that comes after its place was
  answered is dropped, and when more than three blocks of input wait, the oldest is dropped
  unconverted. When more than half of the last eight blocks were late or dropped, the
  worker sends `failed` with `vc_capture_overrun` instead of the next answer and stops, as
  the owner stops a GPU worker that falls behind.
- **CPU speed check** (2026-11-20): before `ready`, the CPU converts one 0.5 s block of a
  test tone to settle its first runs, then two more, timed. When the faster of the two takes
  at least the block's 0.5 s, the CPU cannot keep up from the start and the worker sends
  `failed` with `vc_cpu_too_slow` instead of `ready`. An Intel Core i7-1255U took 1.07 s.
  It applies to `--device cpu` and to `auto` when no GPU can be used; it adds two blocks'
  time to the start (about 0.6 s on a CPU that keeps up).
- Both: index blend from the user's index rate, speaker 0, random synthesis noise; the
  input high-pass of the specification is on (`--highpass off` matches the external runtime,
  for measurements); 48 kHz to 16 kHz in and the model's rate to 48 kHz out with
  `StreamResampler`.
- **CPU threads** per session (`--threads` overrides): 1 with CUDA; on the CPU half the
  logical CPUs, from 2 to 6 (measurements below).
- Before `ready`, three blocks of a test tone (GPU) or one 0.5 s block (CPU) are converted
  and forgotten.

### Measurements (2026-11-15)

Same machine as above (Ryzen 9 9900X, RTX 4080 SUPER, driver 620.70), CUDA, the worker
driven through the application's contract module ([`protocol.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/protocol.py)) with a 22.9 s speech file
(the two public clips, twice, with pauses), fed in real time. Load average 1 – 16 from
unrelated work during the runs. Round trip is the time from writing a block to reading its
output.

| Runtime | Model | Round trip mean / p95 / max | Over 80 ms | Ready after start |
|---|---|---|---|---|
| Rust worker (3 runs) | 48 kHz + index 0.75 | 27 – 36 / 49 – 54 / 61 – 114 ms | 0 – 1 of 286 | 3.1 – 4.8 s |
| External runtime (3 runs) | 48 kHz + index 0.75 | 28 – 45 / 39 – 61 / 45 – 89 ms | 0 – 2 of 286 | 5.6 – 8.1 s |
| Rust worker (3 runs) | 40 kHz | 22 – 28 / 45 – 49 / 48 – 55 ms | 0 of 286 | 2.1 – 4.1 s |
| External runtime (3 runs) | 40 kHz | 25 – 41 / 38 – 53 / 39 – 70 ms | 0 of 286 | 3.6 – 6.8 s |

Each line is the range of the per-run values; the runs of both runtimes alternated. "Ready"
is from start to the `ready` packet, which includes loading the model and the warm-up.

| Worker, 48 kHz + index, one run each | CPU (one core = 100 %) | Threads | Peak memory | Round trip mean |
|---|---|---|---|---|
| Rust, ONNX Runtime's default threads | 44 % | 77 | 2.1 GiB | 24.1 ms |
| Rust, 1 thread (the worker's default on CUDA) | 36 % | 8 | 2.2 GiB | 23.7 ms |
| Rust, 2 / 4 threads | 36 % / 38 % | 11 / 17 | 2.2 / 2.1 GiB | 24.3 / 24.9 ms |
| External runtime | 106 % | 62 | 2.9 GiB | 25.7 ms |

**CUDA 13 and the CPU (2026-11-15, later the same day).** The machine was busy with
unrelated jobs during all of these (load average 18 – 34 on 24 hardware threads), which made
every number slower than the ones above; read them against each other, not against those.

| Same load, alternating runs, 48 kHz + index | Round trip mean / p95 / max | Over 80 ms |
|---|---|---|
| Worker of the first commit with CUDA 12.8 (2 runs) | 64 – 66 / 102 – 108 / 121 – 144 ms | 70 of 286 |
| This worker with CUDA 13.4 (2 runs) | 64 – 65 / 106 / 136 – 172 ms | 62 – 76 of 286 |

So CUDA 13 converts as fast as CUDA 12 did; the slower round trip is the load.

CPU threads, the time to convert one 0.5 s block (48 kHz + index, 2.5 s of context) in the
worker, twelve blocks each, under that load:

| Threads | 2 | 4 | 6 | 8 | 12 | ONNX Runtime's default |
|---|---|---|---|---|---|---|
| Per block | 1.0 – 1.4 s | 0.71 – 0.97 s | 0.48 – 0.89 s | 0.70 – 1.00 s | 1.35 – 1.74 s | 2.3 – 3.0 s |

With every logical CPU busy, more threads only wait for each other; six was fastest. Under
this load no setting converted a block in less than its 0.5 s, so a live CPU conversion on
this machine at that time stopped with `vc_capture_overrun` after about four seconds. With
the input fed at 300 ms per packet instead of 80 ms (so the CPU keeps up), the worker
converted the whole 22.9 s file without a single late block: 14 silent packets at the start,
then 272 packets of voice, measured 1175 ms behind the input (envelope cross-correlation;
the `ready` packet said 1182 ms). The GPU worker measured 45 ms the same way (said 52 ms).
On the screen the delay is shown as the 80 ms block, plus `latency_ms`, plus the round
trip: about 0.2 s on the GPU and 1.3 s on the CPU.

Through the application's private PipeWire graph (the test of that time, [`tests/platform/test_native_rvc_worker.py`](https://github.com/kein5/astarot/blob/v0.5.2/tests/platform/test_native_rvc_worker.py), since removed;
20 s of continuous conversion, index rate 0 and 0.5, stop and worker kill): all four cases
passed; from the end of a captured block to its write to the managed sink 54 – 70 ms
(median), 77 ms at most; start to active 3.2 – 3.3 s; silent 76 – 88 ms after stop or kill.

**Against the external runtime's output.** Synthesis noise is random, so each runtime
converted the file three times and the measures of `reference/objective_compare.py` were
taken between pairs, after aligning the outputs (envelope cross-correlation, all within
4 ms). "Within" means the Rust-against-external mean lies within the external runtime's
spread against itself.

| Measure | 48 kHz + index: external spread | Rust against external | 40 kHz: external spread | Rust against external |
|---|---|---|---|---|
| Speaker similarity | 0.982 – 0.987 | 0.984 (within) | 0.982 – 0.984 | 0.981 (just below) |
| CER between transcripts | 0.000 – 0.009 | 0.012 | 0.026 – 0.044 | 0.026 (within) |
| MFCC distortion | 27.3 – 28.2 | 32.4 | 31.4 – 31.9 | 33.2 |
| Log-spectral distance (dB) | 7.51 – 7.65 | 8.49 | 8.17 – 8.23 | 11.68 |
| F0 voicing agreement | 0.964 – 0.974 | 0.955 | 0.970 – 0.974 | 0.973 (within) |
| F0 difference (cents) | 6.4 – 9.5 | 8.1 (within) | 5.8 – 6.2 | 8.3 |
| Level difference (dB) | 0.04 – 0.11 | 0.09 (within) | 0.05 – 0.16 | 0.09 (within) |
| Squim MOS estimate | 4.30 – 4.31 | 4.36 (higher) | 4.41 – 4.44 | 4.42 (within) |

So the voice, the words and the estimated naturalness are the same, but timbre and pitch
measures show a small systematic difference beyond the noise. What was ruled out and found:

- The Rust runs against each other spread as much as the external ones (40 kHz MFCC
  31.5 – 32.2), so the difference is between the implementations, not more noise.
- The external runtime runs in half precision on this GPU; forcing it to single precision
  stays within its own spread, so precision is not the cause. Turning the Rust input
  high-pass off does not close the gap either (40 kHz MFCC 32.95).
- Long-term spectra agree within 1 dB in every band up to 20 kHz. The 40 kHz LSD is mostly
  the 20 – 24 kHz band, which the external runtime's resampler fills at about −110 dB and
  `StreamResampler` leaves at about −133 dB; LSD weighs such quiet bins heavily.
- Against offline conversion of the same file (this crate, which matches the reference;
  40 kHz, protect off, three seeds), the Rust stream is closer than the external stream:
  MFCC distortion 40.6 against 41.1, F0 difference 8.2 against 9.9 cents, LSD 9.4 against
  12.4 dB. The remaining difference is more likely the external runtime's per-block
  resampling of 80 ms pieces than a fault of this runtime, but it has not been pinned down.

Decided by the maintainer (2026-11-15, PR #312): the live output was checked by ear and
accepted; Windows is accepted on the CI build without a check on a Windows PC.

Not done: other GPUs; a CPU conversion in real time on a machine that is not busy; long runs
under the mixed load of VRChat, TTS and captions; a GUI test with the real worker.

## Decisions on the specification's open questions (section 15)

1. **Reading `.pth`**: read directly, no import step. The reader is about 600 lines, runs
   no code from the file, and the synthesizer graph is built from the weights in under a
   second, so a converted format would add a cache to keep in sync and nothing else.
2. **Graphs**: three separate graphs. HuBERT and RMVPE are fixed. The runtime setup
   fetches both, RMVPE as an ONNX file and HuBERT as a checkpoint the worker builds its graph
   from. The synthesizer differs per voice model and is generated at load time. FAISS is
   replaced by an own reader and search: the tested index (88 024 × 768) scans one list
   of about 40 vectors per frame, which needs no library.
3. **Precision**: fp32 everywhere for now; half-precision model files are widened on
   load. The tolerances above are for fp32. fp16 execution is left for the GPU work.
4. **v1**: supported in the code (features, synthesizer, model reader) and verified with
   random weights; verification with a real v1 model is open.
5. **CPU**: offline conversion runs several times faster than real time on the test
   machine. Streaming on the test machine's CPU: see [Streaming](#streaming-spec-section-12).
   Weaker CPUs have not been measured (below). The application converts on the CPU too,
   after a speed check at the start (see Application worker); `backend::set_intra_threads`
   sets its threads.
6. **Formant shift**: not included.

Where the specification leaves a detail open, the behaviour was taken from black-box
comparison with the reference and is asserted by the conformance tests:

- The distance `d` in the blend weight `(1 / d)^2` is the value the index reports, which
  for these L2 indexes is the *squared* distance.
- The search is the index's own approximate search (the closest `nprobe` lists, `nprobe`
  read from the file), not an exhaustive one.
- Leading and trailing unvoiced frames take the nearest voiced F0.
- Quantised pitch rounds half to even.
- The excitation's phase rule (per-frame linear phase, carried across frames) and noise
  levels, which section 9.1 only names.
- The loudness mix uses the high-passed input.

Two things are deliberately left as they are: an exact index hit (`d = 0`) gives a
non-finite weight, as the formula says, and the input level is used as given. The
conformance runs enter the reference at its pipeline, as the specification describes it;
whether a caller should normalise the peak first is a question for the specification.

## Reimplementation discipline (spec section 14)

No reference source was copied or adapted. The network layout comes from the published
architectures (VITS, HiFi-GAN, NSF, HuBERT) and from the names and shapes of the tensors
in the model files; behaviour the specification does not pin down was determined by
running the reference and comparing numbers. The Python scripts under `reference/` only
call the reference through its entry points (found from their signatures); they are test
tooling and are not shipped.

---

# astarot-rvc-runtime（日本語版）

推論だけのRVCの声質変換のRustのクレートです（Issue #275。段階1はオフラインの変換、段階2はストリーミングの変換、段階3はアプリの声の変換）。

アプリは、これを`astarot-rvc-worker`（`src/bin/rvc_worker.rs`）として、別のプロセスで動かします。声の変換が以前使っていた外部のPyTorchの実行環境を置き換えたものです。[アプリのワーカー](#アプリのワーカー段階3)を見てください。

## すること

| 段階（仕様の節） | 場所 | やり方 |
|---|---|---|
| 声のモデル`.pth`（3.1、3.2） | `src/pth.rs`、`src/model.rs` | zipとpickleのチェックポイントを直接読む。pickleの読み取りが知っているのはテンソル、リスト、辞書、数だけで、ほかは断るので、モデルのファイルからコードは動かない。半精度の重みは`f32`に広げる。 |
| 索引`.index`（3.3、7） | `src/index.rs` | FAISSの`IVF…,Flat`（学習が書くもの）と平坦なL2のファイルを読む。FAISSと同じく、近いほうから`nprobe`個のリストを探す。学習済みで空の索引は断る。 |
| 入力のフィルター（4） | `src/filter.rs` | 48 Hzの5次のバターワースのハイパスを、前向きと後ろ向きにかける。 |
| 長い入力の分割（4） | `src/pipeline.rs` | 一定の間隔の近くでいちばん静かな所で切り、折り返した余白を付ける。 |
| F0（5） | `src/f0.rs`、`src/backend.rs` | 対数メルの前処理とサリエンスの復号はここで行い、RMVPEのネットワークはONNX Runtimeで動かす。抽出器は`F0Estimator`トレイトの裏にある。 |
| HuBERTの特徴量（6） | `src/backend.rs` | ONNX Runtime。1つのグラフが、v2（768）とv1（256）の両方の特徴量を出す。 |
| 混ぜ合わせ、protect、2倍（7、8） | `src/index.rs`、`src/pipeline.rs` | |
| 合成器（9） | `src/synth.rs`、`src/onnx.rs` | VITSとNSFのネットワークを、読み込むときにモデル自身の重みからONNXのグラフとして組み立てる。v1とv2、F0ありとなし、どのアップサンプリングの構成にも対応する。 |
| 雑音とseed（9.2、13.2） | `src/noise.rs` | 乱数はすべてここで作ってグラフに渡すので、seedで出力が決まる。 |
| 音量の混合、リサンプリング、ピークの制限（10） | `src/audio.rs` | |
| 合成器の窓（9.3） | `src/synth.rs`、`src/backend.rs` | `Synthesizer::synthesize_window`。事前分布のエンコーダーは窓の全体を見て、フローは`skip_head`の24フレーム前から始まり、`return_length`のフレームだけを復号する。オフラインの変換は、同じグラフを全体に対して使う。 |
| ストリーミング（12） | `src/stream.rs` | `Stream`。16 kHzの入力の決まった長さのブロックごとに、モデルの周波数の出力を1ブロック返す。[ストリーミング](#ストリーミング仕様の12節)を参照。 |
| 因果的な入力のフィルター（12） | `src/filter.rs` | `CausalFilter`。同じバターワースを前向きに2回かけ、ブロックの間で状態を保つ。 |
| チェックポイントからのHuBERTのグラフ（6） | `src/hubert.rs` | `FeatureExtractor::from_checkpoint`。Transformersの形の`hubert_base`のフォルダー（`config.json`、`pytorch_model.bin`）を同じpickleの読み取りで読み、`export_hubert_onnx.py`が書き出すのと同じグラフにする。書き出したファイルを配る必要がない。 |
| ストリーミングの周波数の変換 | `src/audio.rs` | `StreamResampler`。`resample`のカイザー窓のsincを、固定の遅れで因果的にしたもの（48 kHzから16 kHzで2.1 ms、40 kHzから48 kHzで0.9 ms）。 |
| アプリのワーカー | `src/bin/rvc_worker.rs` | `Stream`を囲む、アプリのリアルタイム変換のパイプの契約。 |

実装していないもの: フォルマントの移動と、RMVPE以外のF0の抽出器。

## 素材

固定の2つのネットワークはコードではなくデータで、このリポジトリには入っていません。

| ファイル | 入手元 | ライセンス |
|---|---|---|
| `rmvpe.onnx` | Hugging Faceの`lj1995/VoiceConversionWebUI`（固定した版とSHA-256は`reference/setup_reference.py`） | MIT |
| `hubert.onnx` | 同じリポジトリのTransformersの形の`hubert_base`から、標準の`transformers.HubertModel`を使って`reference/export_hubert_onnx.py`が書き出したもの | MIT（リポジトリ）。同梱する前に、上流のContentVec/HuBERTの条件を確かめる必要がある（仕様の14節） |

アプリはどちらも同梱しません。アプリの実行環境の準備が、利用者の同意のあとで、`hubert_base`の`config.json`と`pytorch_model.bin`と、`rmvpe.onnx`を上の固定した版から取得し、ワーカーがチェックポイントからHuBERTのグラフを組み立てます（`FeatureExtractor::from_checkpoint`）。`hubert.onnx`を使うのは試験だけです。入手元とライセンスは`docs/internals/licensing.md`に記録しています。

## 使い方

```sh
cargo run --release --bin rvc-infer -- \
  --model voice.pth --index voice.index \
  --hubert hubert.onnx --rmvpe rmvpe.onnx \
  --input in.wav --output out.wav --seed 1
```

`--seed`を付けると、出力を再現できます。付けないと、基準の実装と同じく、実行のたびに新しい雑音を使います。`rvc-infer`が出すのは時間だけです。ライブラリは、音声や文章の中身を入れずにエラーを知らせ、サンプルをログに書くこともありません。

ファイルをブロックごとにストリーミングで変換し、ブロックごとの処理時間を出すには、次を使います。

```sh
cargo run --release --bin rvc-stream -- \
  --model voice.pth --index voice.index \
  --hubert hubert.onnx --rmvpe rmvpe.onnx \
  --input in.wav --output out.wav --block-ms 250 --extra-ms 2500
```

実際の入力の速さではなく、ブロックを続けざまに渡します。ブロックごとの時間、実時間比、自分の長さより時間のかかったブロックの数を出します。

ONNX Runtimeは、`ort`クレートがビルドのときに取得します（`download-binaries`の機能、既定で有効）。`--features cuda`でCUDAのプロバイダーを選びます。このプロバイダーは、実行時にcuDNN 9をライブラリのパスから探します。プロバイダーを始められないとき（GPUやドライバーがない、CUDAかcuDNNのライブラリがない）は、ONNX Runtimeが知らせずにCPUへ切り替えるのではなく、読み込みが`Error::DeviceUnavailable`で失敗するようにしました。プロバイダーにない演算は、今もCPUで動きます。

| 機能 | すること |
|---|---|
| `download-binaries`（既定） | `ort`が取得するONNX Runtimeのビルドにリンクする。試験と上の2つの道具 |
| `cuda` | CUDAの実行プロバイダー |
| `load-dynamic` | ビルドのときにONNX Runtimeが要らない。`backend::load_runtime(path)`が、実行時に`libonnxruntime.so`か`onnxruntime.dll`を読み込む |
| `worker` | `load-dynamic`と`cuda`、それに`astarot-rvc-worker`の実行ファイル |

Windowsでは、DirectMLのプロバイダーのRust側は常にビルドに入ります（`native/translate-onnx`と同じく、`ort`の`directml`の機能をWindowsの依存にしています）。動くかどうかは、読み込むONNX Runtimeのライブラリ（DirectML版かどうか）で決まります。

ライブラリと、プロセスに1つだけの環境は`native/onnx-runtime`（`astarot-onnx-runtime`）から来ます。アプリのチャットの読み取りとローカル翻訳も同じクレートを使います。`backend::load_runtime(path)`は、指定したファイルだけを読み込み（`ORT_DYLIB_PATH`は見ません）、環境ができたあとでは断ります。実行ファイルは、最初にONNX Runtimeの使用状況の報告を止めます（`astarot_onnx_runtime::disable_telemetry_for_process`）。

`backend::set_intra_threads(Some(n))`は、各セッションのCPUのスレッドの数を限ります（ONNX Runtimeの既定は物理コアごとに1スレッドで、プロセスのCPUアフィニティは見ません）。`rvc-infer`と`rvc-stream`からはまだ指定できませんが、ワーカーでは指定できます（`--threads`）。

## 検証

`cargo test`が流すのは次の3つの組です。

- **単体とオフラインの試験**は、リポジトリのほかに何も要りません。`tests/data`には、乱数の重みの小さな声のモデル、それに対する基準の出力、小さなFAISSの索引があります（`reference/make_test_data.py`が書いたもの。学習した重みも録音も入っていません）。
- **適合の試験**（`tests/conformance.rs`）は基準の実装と比べます。`--include-ignored`と、すべてのデータが要ります。
- **ストリーミングの適合の試験**（`tests/streaming.rs`）は、基準のリアルタイムのエンジンとブロックごとに比べます。`reference/dump_streaming.py`のデータを使い、同じ指定が要ります。

適合の実行を再現するには、次のようにします（`~/.cache/vrct-vox/rvc-reference`か`RVC_REFERENCE_DIR`に約2.6 GB。`uv`が要ります）。

```sh
python native/rvc-runtime/reference/setup_reference.py          # pinned engine, weights, model, clip, venv
REF=~/.cache/vrct-vox/rvc-reference
$REF/venv/bin/python native/rvc-runtime/reference/export_hubert_onnx.py
$REF/venv/bin/python native/rvc-runtime/reference/dump_reference.py
$REF/venv/bin/python native/rvc-runtime/reference/dump_streaming.py   # after dump_reference.py
cd native/rvc-runtime && RVC_REQUIRE_REFERENCE=1 cargo test -- --include-ignored --nocapture   # METRIC lines
```

取得するものは次のとおりで、すべてSHA-256で固定しています。

- 基準のエンジン。アプリがすでに固定しているコミット（`81eed5e8…`）で、CPUの単精度で動かします。
- 本物のv2、48 kHz、F0ありの声のモデルとその索引。アプリのカタログにあるモデルの*Saisho Utane*（CC BY 4.0）。
- 本物のv2、40 kHz、F0ありのモデル。公開されている基の生成器`pretrained_v2/f0G40k.pth`（MIT）を、`dump_reference.py`が重みを変えずに推論用のモデルとして保存したものです。
- VOiCESコーパスの3.4秒の話し声（CC BY 4.0、16 kHzのモノラル。適合の試験で使います）と、LibriSpeechの7秒の発話（CC BY 4.0、聞き比べ用）。
- v1とv2、F0ありとなし、32、40、48 kHzの組み合わせの、乱数の重みのモデル（手元で作ります）。

基準の実装はブラックボックスとして動かします。スクリプトは公開された入り口を呼び、そこを通る値を記録します。

### 結果

2026-11-15に、Linux、AMD Ryzen 9 9900XのCPU、`ort` 2.0.0-rc.15のONNX Runtime 1.31で計りました。基準はPyTorch 2.11.0（CPU、fp32）です。この機械での計測で、保証ではありません。

| 確認（仕様の13.1） | 結果 |
|---|---|
| 入力のフィルターと余白 | 絶対誤差の最大2.8e-8 |
| HuBERTの特徴量、v2 / v1 | 相対誤差1.8e-6 / 1.7e-6、コサイン類似度1.0000000（フレームでの最小） |
| RMVPEのF0 | 有声と無声の一致100%（941フレームと5271フレーム）。セントの誤差は平均0.016、最大0.08（長い入力では最大4.5） |
| 基準のF0から量子化した音高 | 同じ |
| 全体を通して量子化した音高 | 941フレーム中1、941フレーム中0、5271フレーム中0が違い、差は1段まで |
| 索引の検索（88,024本のベクトル） | 469フレーム中469フレームで、同じ近傍が同じ順。距離の相対誤差4.9e-7以下 |
| 混ぜ合わせた特徴量 | 相対誤差9.0e-8 |
| 合成器に入れる特徴量、全体を通して | 相対誤差1.9e-6以下 |

| 確認（仕様の13.2） | 結果 |
|---|---|
| 合成器、雑音なし、基準の入力。学習済みのv2の48 kHz / 40 kHz | SNR 89.6〜91.0 dB / 86.1 dB |
| 同じ条件、乱数の重み（v1とv2、F0ありとなし、32、40、48 kHz） | SNR 122〜132 dB |
| パイプライン全体、雑音なし、乱数の重み | SNR 70〜97 dB |
| パイプライン全体、雑音なし、学習済みのモデル | サンプルごとではSNR 13〜18 dB。基準の音高の列に置き換えると86〜91 dB（下を参照） |
| 長い入力（110秒、分割のしきい値1、6、38、41秒） | 切る位置と区切りの長さが基準と同じ |
| 基準の合成器の出力に対する音量の混合0.25と48→44.1 kHzのリサンプリング | SNR 81.7 dB |
| seedを決めた雑音 | 同じseedではサンプルが同じ。別のseedでは変わる |
| seedを決めた雑音、基準との対数スペクトル距離 | 6.91 dBと7.90 dB。基準自身の2つのseedの間では6.87 dBと7.97 dB |
| seedを決めた雑音、出力のF0と基準の出力 | 有声と無声の一致98.8% / 95.6%、平均のセント誤差4.2 / 5.6（基準どうしでは98.8% / 99.1%、5.8 / 5.4） |

学習済みのモデルの行について: 学習したソースフィルターは励振の位相に従い、位相は音高の積分です。このクレートのF0は基準と平均0.016セント違い、それだけで波形が動きます。*基準自身の*音高の入力を0.02セントずらすと、基準自身に対するSNRが10〜15 dBに下がります。基準の音高の列とこのクレートの特徴量を使うと、出力は86〜91 dBで一致します。サンプルの単位で残る差は、合成器ではなくこの音高の差です。

40 kHzの出力のF0の一致（99.1%に対する95.6%）は、1つのseedでは、基準自身のseedの間のばらつきより悪く見えました。下の客観的な比較で4つのseedで計ると、そのばらつきの中に収まりました。

**聞き比べ（仕様の13.2）、2026-11-15:** 保守担当者が、下の4つの公開の例をブラウザーで聞き、Rustの出力と基準を区別できませんでした。4つとも、同じ声で同じ話し方だと判断しました。ABXの試行の数は記録していません。

**確かめていないこと:** v1、32 kHz、F0なしのモデルでの聞き比べ（公開のモデルがなかった。下を参照）。以前の版の外部の実行環境との性能の比較（13.3）は、あとで計りました（[計測](#計測2026-11-15)）。fp16とCUDAは動かしていません。本物のv1、32 kHz、F0なしの声のモデルが手に入らなかったので、それらは乱数の重みと、v1ではHuBERTのv1の特徴量で確かめました。

### 聞き比べ（仕様の13.2）

上の数字は、聞くことの代わりにはなりません。`reference/make_listening_set.py`が、目隠しの聞き比べを用意します。

```sh
$REF/venv/bin/python native/rvc-runtime/reference/make_listening_set.py
# your own models and recordings (kept local, never uploaded or committed):
$REF/venv/bin/python native/rvc-runtime/reference/make_listening_set.py \
  --voice my_v1.pth my_v1.index --voice my_32k.pth --input me.wav --transpose 0 --transpose 12
```

モデルと入力の組ごとに、同じ16 kHzの音声を同じ設定で3回変換します。基準を雑音のseedを変えて2回と、このクレートを1回です。そのあと、音声を埋め込んだABXのページ（日本語）を`$REF/listening/index.html`に書きます。ウェブブラウザーで開いてください。エディターの内蔵のプレビューでは、ページは出ても音が鳴らないことがあります。`--page-only`を付けると、変換し直さずに、今ある組からページを作り直します。

- 1回の試行では、A、B、Xを再生します。XはAかBのどちらかと同じもので、どちらかを尋ねます。どの組を出しているかと、どちらが基準かは隠し、無作為にします。
- 試行の半分は、対照の「基準と、別のseedの基準」です。合成の雑音で、どの2回の実行も少し違います。対照は、その違いだけでどのくらい聞き分けられるかを示し、「基準とRust」はそれと比べて読みます。
- 試行のあとで、モデルごとに、仕様の問い（2つは同じ声で、同じ話し方に聞こえるか）を尋ねます。
- 結果（組ごとの正解の数と二項検定のp値、判断）は、プルリクエスト用にJSONで保存できます。

引数を付けないと、公開の2つのモデルと2つの音声（VOiCESの音声とLibriSpeechの発話。どちらもCC BY 4.0）で、4組、48試行になります。仕様が求めるのは、v1とv2、32、40、48 kHz、F0ありとなしです。公開の組が確かめるのはv2でF0ありの40 kHzと48 kHzだけなので、ほかの組み合わせには`--voice`で渡すモデルが要ります。

### 客観的な比較

`reference/objective_compare.py`は、聞き比べで尋ねることを、`setup_reference.py`に固定したモデル（さらに約1.4 GB）で計ります。

| 問い | 指標 |
|---|---|
| 同じ声か | 話者の埋め込みのコサイン類似度（SpeechBrain ECAPA-TDNN、VoxCeleb。Apache-2.0） |
| 同じ話し方か | Whisper-smallの書き起こしどうしの文字誤り率（Apache-2.0）と、入力の書き起こしに対する文字誤り率 |
| 同じくらい自然か | TorchAudio-Squimの主観的なMOSの推定 |
| 同じ音色か | MFCCの歪み（MFCCに対するメルケプストラム歪みの式）、対数スペクトル距離 |
| 同じ抑揚か | F0の有声と無声の一致と、セントの音高の差（RMVPE） |
| 同じ音量か | RMSの音量の差 |

合成の雑音は乱数なので、どのモデルと入力も、両方の実装で4つのseedで変換します。「このクレートと基準」の差が、基準自身のseedの間の差より大きくなければ、その指標は合格です（出力ごとの指標では、このクレートの平均が、基準の範囲をその半分だけ広げた中に入れば合格です）。

```sh
$REF/venv/bin/python native/rvc-runtime/reference/objective_compare.py --language en
# your own models and recordings (kept local):
$REF/venv/bin/python native/rvc-runtime/reference/objective_compare.py --voice my.pth my.index --input me.wav --language ja
```

`$REF/objective/report.md`と`report.json`を書きます。書き起こしは誤り率にだけ使い、表示も保存もしません。

結果（2026-11-15、同じ機械のCPU。公開の2つのモデルと2つの音声、seed 7〜10）。各欄は、4組の平均の最小と最大です。

| 指標 | 基準と基準 | このクレートと基準 | ばらつきの中 |
|---|---|---|---|
| 話者の類似度（コサイン） | 0.915〜0.965 | 0.915〜0.970 | 4 / 4 |
| 書き起こしどうしのCER | 0.000〜0.036 | 0.000〜0.027 | 4 / 4 |
| MFCCの歪み | 21.616〜30.184 | 21.556〜30.430 | 4 / 4 |
| 対数スペクトル距離（dB） | 7.031〜7.936 | 7.044〜7.933 | 4 / 4 |
| F0の有声と無声の一致 | 0.948〜0.989 | 0.947〜0.990 | 4 / 4 |
| F0の差（セント、中央値） | 2.504〜2.857 | 2.444〜2.894 | 4 / 4 |
| 音量の差（dB） | 0.099〜0.338 | 0.088〜0.361 | 4 / 4 |
| SquimのMOSの推定 | 3.760〜4.450 | 3.741〜4.426 | 4 / 4 |
| 入力の書き起こしに対するCER | 0.000〜0.030 | 0.000〜0.027 | 4 / 4 |

36の指標のうち36が、基準自身のばらつきの中にあります。出力ごとの指標（MOSと、入力に対するCER）の列は、組ではなくそれぞれの実装の出力を比べたものです。MFCCの歪みはlibrosaのMFCCを使うので、公表されているメルケプストラム歪みの値とは比べられません。意味があるのは列どうしの比較だけです。1つのseedの適合の試験で低く見えた40 kHzの有声と無声の一致（99.1%に対する95.6%）は、4つのseedでは基準のばらつきの中にあります（0.948〜0.955に対する0.947〜0.965）。

### 速さとメモリ（同じ機械、CPU）

| 入力 | 時間 | メモリの最大 |
|---|---|---|
| 3.4秒、v2 40 kHz | 1.2秒（RTF 0.35）と、読み込みの0.8秒 | 1.7〜2.0 GiB |
| 3.4秒、v2 48 kHz、索引あり | 1.3秒（RTF 0.39）と、読み込みの1.0秒 | 2.1 GiB |
| 60秒を1区切りで、v2 40 kHz | 9.0秒（RTF 0.15） | 6.0 GiB |

メモリは、区切りの長さの2乗で増えます（1秒あたり100フレームの自己注意）。`Chunking`の既定は、性能の高いGPU用の基準の値（3、10、60、65秒）です。`center`と`max`を小さくすると、メモリを抑えられます。

## ストリーミング（仕様の12節）

`Stream`は、16 kHzの音声の決まった長さのブロックを変換します。長さは、10 msのフレームの整数倍です（`Layout`）。

| 設定 | 既定 | 意味 |
|---|---|---|
| `block` | 25（0.25秒） | 1回に渡す音声 |
| `crossfade` | 5（0.05秒） | 続くブロックの間のクロスフェード |
| `search` | 1（0.01秒） | クロスフェードの位置を探す範囲 |
| `extra` | 250（2.5秒） | 合成器が見るが返さない、前の文脈 |

既定は、基準のリアルタイムのGUIのものです。1回の呼び出しで、`extra + crossfade + search + block`フレームの窓を1ブロック進め、次のことをします。

1. 新しいブロックに因果的なハイパスをかけます（`highpass`、既定で有効）。
2. 窓の全体から内容の特徴量を取り、最後のフレームを繰り返し、`extra / 2`のフレームから先で索引と混ぜ、100 fpsに倍増します。
3. 最も新しい`block + 800`サンプル（RMVPEでは5120−160に切り上げる）から音高を取り、補間し、移調し、量子化します。音高の履歴を1ブロック進め、抽出器の`[3, n − 1)`のフレームを履歴の最後の`n − 4`フレームに書きます。
4. `extra`フレームの文脈のあとの、`block + crossfade + search`フレームを合成します。
5. 結果を前のブロックにつなぎます。`search`の範囲のすべてのずれで、新しい音声の先頭を残しておいた末尾と比べ、正規化した相互相関がいちばん高いずれを取り、2つをsinの2乗の曲線でクロスフェードします。

基準と同じく、すべてのバッファーと音高の履歴は0から始まります。出力は、入力の`block + crossfade + search`あと（既定で0.31秒）に、処理時間を足した時点で出ます。

### 基準のリアルタイムのエンジンとの比較

`reference/dump_streaming.py`は、雑音をすべて0にして基準のリアルタイムのエンジン（`infer.rtrvc.RVC`）をブロックごとに動かし、各ブロックの窓、特徴量、音高の履歴、合成器の入力、出力を記録します。合成器の窓は、基準の合成器の`infer(…, skip_head, return_length)`とも単独で比べます。2026-11-15に、上と同じ機械と準備で計りました（CPU、fp32）。

| 確認 | 結果 |
|---|---|
| 合成器の窓、基準の入力（学習済みの48 kHzと40 kHz、乱数のv1のF0ありとv2のF0なし、フローが文脈の中とあとで始まる場合） | 学習済みでSNR 102〜114 dB、乱数で130〜132 dB |
| 同じ確認、リポジトリの小さなモデル（取得なし） | 相対誤差1e-4未満 |
| 窓の中身、13ブロック×3モデル | 同じ |
| 内容の特徴量 | 相対誤差5.9e-6以下 |
| 合成器に入れる特徴量（繰り返し、混ぜ合わせ、倍増のあと） | 相対誤差6.1e-6以下 |
| 量子化した音高の履歴 | 同じ（1703フレーム中、違うものは0）。連続の音高は平均0.015セント、最大0.05 |
| ブロックごとの合成器の出力、F0なしの乱数のモデル | SNR 131 dB以上 |
| ブロックごとの合成器の出力、学習済みのモデル | いちばん悪いブロックでSNR 38.3 dB（40 kHz）と40.6 dB（48 kHz）。基準の合成器の入力を使うと102 dBと100 dB（残る差は、上で説明した音高の差） |

### オフラインの変換との比較

ストリームの出力を`crossfade + search`だけ遅らせ、同じ3.4秒の音声のオフラインの変換と比べました（48 kHzのモデルと索引、protectなし、雑音0、最初の1秒を除く）。対数スペクトル距離はスペクトルの静かな部分に大きく左右されるので、基準自身のリアルタイムの出力（ブロックごとの出力を同じクロスフェードでつないだもの）を物差しにします。

| ストリーム | オフラインとの対数スペクトル距離 |
|---|---|
| 基準のリアルタイムのエンジン、0.25秒のブロック、文脈1秒、フィルターなし | 7.50 dB |
| このクレート、同じ構成、フィルターなし | 7.50 dB |
| このクレート、同じ構成、因果的なフィルター | 7.65 dB |
| このクレート、0.25秒のブロック、文脈2.5秒、因果的なフィルター | 7.34 dB |
| このクレート、0.5秒のブロック、文脈2.5秒、因果的なフィルター | 7.29 dB |

因果的なフィルターの振幅の応答は、ゼロ位相のものと同じです。この音声では、フィルターをかけた2つの信号の対数スペクトル距離の差は0.83 dBですが、波形は重なりません（SNR 0.2 dB）。前向きに2回かけても、500 Hzで位相が約1ラジアン回るためです。

### 速さ

31秒の話し声のファイル（公開の2つの音声を3回繰り返したもの）に`rvc-stream`を使い、seedは1で、計らない準備の3ブロックのあとにブロックを続けざまに渡しました。実時間比は、ブロックの処理時間をその長さで割ったもので、どのブロックでも1より小さくなければなりません。

2026-11-15に、同じ機械で計りました（AMD Ryzen 9 9900X、12コア24スレッド。NVIDIA GeForce RTX 4080 SUPER、ドライバー620.70、CUDA 13、ライブラリのパスのcuDNN 9.26）。**計測の間、この機械は関係のない作業で重く、24のハードウェアスレッドに対して平均負荷は23〜30でした**。それぞれ数コアを使うほかの仕事のためです。そのためCPUの値は悲観的で、負荷のないときのこの機械の速さではありません。CUDAの値への影響は小さいものの、影響がないわけではありません。結論を出す前に、何も動いていない機械で計り直してください。

| 機器 | モデル | ブロック / extra | 1ブロックの平均 / p95 / 最大 | RTFの平均 / p95 / 最大 | 時間を超えたブロック |
|---|---|---|---|---|---|
| CPU | 48 kHz、索引あり | 0.25秒 / 2.5秒 | 290 / 340 / 393 ms | 1.16 / 1.36 / 1.57 | 125のうち122 |
| CPU | 48 kHz、索引あり | 0.25秒 / 1.0秒 | 203 / 229 / 266 ms | 0.81 / 0.92 / 1.06 | 125のうち2 |
| CPU | 48 kHz、索引あり | 0.5秒 / 2.5秒 | 347 / 393 / 417 ms | 0.69 / 0.79 / 0.83 | 62のうち0 |
| CPU | 40 kHz | 0.25秒 / 2.5秒 | 253 / 304 / 342 ms | 1.01 / 1.22 / 1.37 | 125のうち62 |
| CUDA | 48 kHz、索引あり | 0.25秒 / 2.5秒 | 37 / 56 / 64 ms | 0.15 / 0.23 / 0.26 | 125のうち0 |
| CUDA | 48 kHz、索引あり | 0.1秒 / 2.5秒 | 34 / 52 / 96 ms | 0.34 / 0.52 / 0.96 | 313のうち0 |
| CUDA | 48 kHz、索引あり | 0.1秒 / 1.0秒 | 34 / 55 / 81 ms | 0.34 / 0.55 / 0.81 | 313のうち0 |
| CUDA | 40 kHz | 0.25秒 / 2.5秒 | 25 / 48 / 64 ms | 0.10 / 0.19 / 0.26 | 125のうち0 |

この負荷では、CUDAは試したどの構成でも、0.1秒のブロック（遅れは0.16秒と処理時間）まで実時間に収まりました。CPUがどのブロックでもRTF 1未満になるのは、0.5秒のブロックのときだけです。基準のGUIの既定では収まりません。同じ負荷のかかった機械で段ごとに計ると、0.25秒のブロックの時間は、2.8秒の窓の内容の特徴量に約100 ms、音高に20 ms、合成器に80〜100 ms（ほとんどすべてが、48 kHzの0.31秒の音声の復号）、索引に3 msでした。

計っていないものは、何も動いていない機械、もっと遅いCPU、CPUのスレッドの数の制限です。ONNX RuntimeはプロセスのCPUアフィニティを見ないので（`taskset -c 0-3`の下で70スレッドを始めました）、`taskset`でコアを限ると、そのコアにスレッドを詰め込むことになり、小さなCPUのことはほとんど分かりません。もっと遅い機械で計るには、スレッドの数の設定が要ります（段階3で足した`backend::set_intra_threads`。CPUではまだ計っていません）。CUDAの出力は、CPUの出力と比べていません。

### ストリーミングが基準のリアルタイムのGUIと違う点

次のものは、仕様の文言に従ったか、仕様が任せているものです。どれも設定か小さな変更なので、仕様が別に決めれば変えられます。

- **クロスフェードの長さ**。仕様は0.05秒としています。基準のGUIは、窓の大きさにはクロスフェードの設定を使いますが、クロスフェードそのものは0.04秒までにします。このクレートは、`crossfade`の全体でクロスフェードします。
- **探す範囲**。仕様は「1ブロック」としています。基準は10 msのフレーム1つを探し、このクレートも既定でそうします（`search: 1`）。1ブロック（0.25秒）を探すと、ブロックが最大0.25秒早くか遅く始まることがあります。
- **クロスフェードの周波数**。基準は、リサンプリングのあとの、音声デバイスの周波数でクロスフェードします。このクレートは、モデルの周波数で行います。デバイスの周波数は段階3の範囲です。
- **入力のフィルター**。基準のリアルタイムの経路にはハイパスがありません。仕様が求めているので、因果的なフィルターが既定で有効です（`highpass: false`で基準と同じになります）。
- **protect**。基準のリアルタイムのエンジンにprotectはなく、`Stream`にもありません。
- **近傍の足りない索引の検索**。基準は、どれか1つのフレームの近傍が8つに満たないと、ブロック全体で混ぜ合わせをやめます。このクレートは、オフラインの変換と同じく、フレームごとに見つかった近傍と混ぜます。これが起きるのは、索引のリストがとても小さいときだけです。
- **含まないもの**: GUIの入力のゲート、音量の混合、雑音の除去、フェーズボコーダー、フォルマントの移動、デバイスの入出力。

## アプリのワーカー（段階3）

`astarot-rvc-worker`は、アプリが声の変換のために起動するものです。アプリのリアルタイム変換のパイプの契約（`native/voice-conversion/src/protocol.rs`、「VVC1」。0.4までは[`src-python/models/voice_conversion/protocol.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/protocol.py)）で話します。まず`ready`のパケットか、固定のコードを入れた`failed`のパケットを返し、そのあとは`input`のパケットごとに、48 kHzのモノラルの16ビットの音声の`output`のパケットを1つ返します。どのパケットも、`--block-ms`の長さの1ブロックです（20〜200 msの20 ms刻み。指定がなければ、外部の実行環境と同じ80 ms）。アプリは詳細設定の値（`RVC_BLOCK_MS`、#531）を渡し、`ready`のパケットは`block_frames`でそのブロックを確かめます。持ち主は、別の長さを返したワーカーを断ります。

既定ではこの設定は自動で、アプリは`--block-ms auto`を渡します。ワーカーは`ready`の前に、試験用の音の40 msのブロックでGPUの時間を計り（1ブロックで落ち着かせてから、3ブロックの中央値）、その時間の1.4倍以上あるいちばん短いものを、40、60、80、100、120、160、200 msから選びます。どれも足りなければ200 msです。長いブロックでも、変換の時間はあまり伸びません。DirectMLで40 ms以外の長さを選んだときは、ネットワークを読み込み直します（約3秒）。最初の長さで動かしたセッションで2つ目の長さのブロックを変換すると、DirectMLは4〜6倍遅くなったためです。CPUでは40 msのパケットを使います。

アプリは`--block-cache <state>/vc_runtimes/rvc-block-lengths.json`も渡します。ワーカーは選んだ長さをそこに残します。鍵は、声のモデル（パス、大きさ、更新の時刻）、使っているときは索引、機器、GPUの名前（CUDAではNVIDIAのドライバーのデバイス0、DirectMLでは優先するアダプター）、ONNX Runtimeのライブラリ、スレッドの数のハッシュです。あとで同じハッシュで起動すると、GPUの時間を計らずにその長さで変換します（DirectMLでも読み込み直しません）。このファイルに入るのは、ハッシュと長さだけです。利用者がもう一度「自動」を選ぶと、アプリは隣に`rvc-block-lengths.remeasure`を置きます。次の自動の起動では、残した長さを使わずにGPUの時間を計り、その項目を置き換え、このファイルを消します（2026-11-21に決定）。すべての組を計り直すには、キャッシュを消します。そのあと`ready`が選んだブロックを伝え、持ち主はその長さで変換します。1.4倍にするのは、マイクの速さで動くときの往復の時間に余裕を残すためです。ブロックの間でGPUが暇になり、クロックが下がります（[計測](../../docs/records/rvc-low-latency-2026-11-20.md)）。

持ち主（`native/voice-conversion`、アプリのスレッドの上。Linuxではワーカーに`PR_SET_PDEATHSIG`を設定します）、管理された出力先、ミュート、変換を通す読み上げの経路が、ワーカーを起動し、止めます。

```sh
python tools/build_rvc_worker.py   # cargo build --no-default-features --features worker → build/astarot-rvc-worker
astarot-rvc-worker --runtime <dir> --model voice.pth --session <32 hex> [--index f.index] [--pitch n] [--index-rate r] [--device auto|cuda|directml|cpu] [--directml <dir>] [--block-ms auto|40] [--block-cache <file>]
astarot-rvc-worker --runtime <dir> --probe [--device cuda|directml|cpu|auto]   # exit 0 runs; 3 the GPU cannot be used (auto: the CPU can); 4 broken
```

- **実行環境のフォルダー**（同意のあとで`native/voice-conversion/src/runtime.rs`が準備します。0.4までは[`src-python/models/voice_conversion/runtime_setup.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/runtime_setup.py)）。NVIDIAのドライバーがあるPCでは、`lib/`にONNX Runtime 1.31.0（CUDA 13版。MicrosoftのNuGetのパッケージ`Microsoft.ML.OnnxRuntime.Gpu.Windows`か`.Gpu.Linux`。2026-11-18まではGitHubのリリース）と、CUDA 13.4 Update 1、cuDNN 9.26（NVIDIAのPyPIのwheel。ドライバー580以降。プロバイダーのカーネルはsm_75からsm_120まで、つまりTuring以降）が入ります。ドライバーがなければ、ONNX RuntimeのCPU版だけになります。`assets/`には`hubert_base`と`rmvpe.onnx`が入ります。ワーカーは、`lib/`のCUDAのライブラリを自分で読み込んでからONNX Runtimeを読み込むので、システムのライブラリのパスには左右されません。このライブラリの一覧はアプリ自身のもの（`astarot_onnx_runtime::Build`、#1347）で、ワーカーとアプリの翻訳は同じファイルを読み込みます。
- **DirectMLのフォルダー**（Windows、`--directml`）: アプリの「ONNX Runtime · DirectML」の実行環境の`lib/`で、ローカル翻訳と共有します（`onnxruntime-directml`。最後のDirectML版であるONNX Runtime 1.24.4と、DirectML 1.15.4。同意のあとでNuGetから取得します）。準備してあれば、持ち主が起動のたびに渡し、開始の要求で指定することはできません。1つのプロセスが読み込めるONNX Runtimeは1つなので、ワーカーは何も読み込まないうちにどちらのフォルダーを使うかを決め、`DirectML.dll`を先に読み込みます。DirectMLのプロバイダーは、DirectMLが性能で最も高く並べたGPU（`HighPerformance`、GPUだけ）を取るので、ノートPCでは内蔵のGPUより単体のGPUが選ばれます。DirectMLが求めるとおり、メモリパターンと並列実行は切ってあります。DirectML版のONNX Runtimeは1.24.4で終わっています（DirectMLは保守だけの段階にあります）。ワーカーの`ort` 2.0.0-rc.15はそれを動かせます（WindowsではAPI 22、ほかではAPI 17）。この制限は2026-11-20に受け入れ、ワーカーの`ort`が1.24より新しいONNX Runtimeを求めるようになったら、どうするかを決めます。
- **内蔵のGPU**（Windows）: `auto`では、変換の前に、ワーカーがONNX Runtimeのデバイスの検出で、DirectMLが取るGPU（DXGIの高性能の順の先頭、`backend::directml_adapters`）を調べます。その`Discrete`が`0`なら、代わりにCPUで変換します。Intel Iris Xeは、40 msのブロックに約240 msかかりました（[計測](../../docs/records/rvc-execution-providers-2026-11-20.md)）。`--device directml`と`--probe`は、内蔵のGPUも使います。
- **どこで変換するか**（`--device`、既定は`auto`）: `auto`は、実行環境にCUDAのプロバイダーがあってそのライブラリを読み込めればCUDA、なければ、DirectMLのフォルダーがあってGPUが内蔵のものでなければDirectML、なければCPUを使います。確認用のグラフを動かせないGPUのときは、すでに読み込んだライブラリのCPUを使います。両方があるPCでは、DirectMLを選べるようになる前と同じく、CUDAが先になります。`ready`のパケットは、どれを使うか（`profile`。GPUつまりCUDAかDirectMLなら`low`、CPUなら`cpu`）と、ワーカーが足す遅れ（`latency_ms`）を伝え、アプリはどちらも表示します。`--device cuda`と`--device directml`は、厳しい形のままです（`vc_gpu_unavailable`、`vc_directml_unavailable`）。ライブラリがないか壊れているときは`vc_runtime_incomplete`になります。準備では、DirectMLの上で`--device auto`を使ってDirectMLの実行環境を確かめます（使えるGPUがなければ、終了コード3と注意）。
- **GPUの構成**（CUDAとDirectML）: 1パケットに1ブロックで、どのブロックの長さでもクロスフェードは20 ms、それを探す範囲は10 ms、文脈は2秒。どのパケットも、変換してから答えます。80 msでは`Layout { block: 8, crossfade: 2, search: 1, extra: 200 }`で、外部の実行環境の構成のクロスフェードを40 msから20 msにしたものです。これで、足される遅れ（クロスフェード、探す範囲、2回の周波数の変換）が52 msから32 msになります。どの長さのブロックでも、足される遅れは同じ32 msです。40 msの構成は`Layout { block: 4, crossfade: 2, search: 1, extra: 200 }`で、20 msではクロスフェードがブロックと同じ長さになります（`Layout { block: 2, crossfade: 2, search: 1, extra: 200 }`。以前の10 msのクロスフェードでは22 msでした）。この長さは聞き比べで決めました。10 msのクロスフェードはどれもつなぎ目で途切れ、20 ms以上はどれも問題なく聞こえました（[決まったこと](../../docs/records/rvc-low-latency-2026-11-20.md#決まったこと2026-11-20)の2026-11-27と2026-11-28、#928）。2026-11-18の`rvc-stream`の計測（[音声パイプラインの遅延](../../docs/records/pipeline-latency-2026-11-18.md)の「声の変換」）では、40 msのブロックの変換は平均で約11 msでしたが、1回の実行に数ブロックは55〜72 msかかり、間に合いませんでした。
- **CPUの構成**: 0.5秒のブロック、50 msのクロスフェード、10 msの探す範囲、2.5秒の文脈。段階2の計測で、CPUのどのブロックも自分の長さより短い時間で済んだのはこの構成だけでした。ブロックは、パケットの長さによらず専用のスレッドで変換します。どのパケットにも、そのスレッドが終えたものからすぐに答えます。答えは、80 msのパケットでは決まった14パケット（1.12秒）あと、40 msでは26パケット（1.04秒）あとのもので、ブロックごとの変換に丸1ブロックの時間が残ります。足される遅れは、80 msのパケットで1182 ms。最初に変換した音声の番が来るまで、答えは無音になります（`vad_silence`）。自分の場所にもう答えたあとで来たブロックは捨てます。入力のブロックが3つより多く待っているときは、いちばん古いものを変換せずに捨てます。最近の8ブロックの半分より多くが遅れたか捨てられたときは、ワーカーは次の答えの代わりに`vc_capture_overrun`の`failed`を送って止まります。持ち主が、遅れるGPUのワーカーを止めるのと同じです。
- **CPUの速さの確認**（2026-11-20）: `ready`の前に、CPUは試験用の音の0.5秒のブロックを1つ変換して落ち着かせてから、さらに2つの時間を計ります。速いほうがブロックの長さの0.5秒以上かかるなら、CPUは最初から間に合わないので、ワーカーは`ready`の代わりに`vc_cpu_too_slow`の`failed`を送ります。Intel Core i7-1255Uは1.07秒かかりました。`--device cpu`と、GPUを使えないときの`auto`に当てはまり、起動に2ブロックぶんの時間（間に合うCPUで約0.6秒）を足します。
- 両方の構成に共通すること: 利用者の索引の割合での索引の混ぜ合わせ、話者0、乱数の合成の雑音。仕様の入力のハイパスは有効です（`--highpass off`で、計測のために外部の実行環境と同じにできます）。周波数は、`StreamResampler`で、入力は48 kHzから16 kHzへ、出力はモデルの周波数から48 kHzへ変えます。
- セッションごとの**CPUのスレッドの数**（`--threads`で変えられます）: CUDAでは1。CPUでは論理CPUの半分で、2から6まで（下の計測）。
- `ready`の前に、試験用の音を3ブロック（GPU）か、0.5秒のブロック1つ（CPU）変換して、結果は捨てます。

### 計測（2026-11-15）

上と同じ機械（Ryzen 9 9900X、RTX 4080 SUPER、ドライバー620.70）のCUDAで、アプリの契約のモジュール（[`protocol.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/protocol.py)）を通してワーカーを動かし、22.9秒の話し声のファイル（公開の2つの音声を、間を入れて2回）を実時間で渡しました。計測の間、関係のない作業による平均負荷は1〜16でした。往復は、ブロックを書いてから、その出力を読むまでの時間です。

| 実行環境 | モデル | 往復の平均 / p95 / 最大 | 80 ms超え | 起動から準備完了まで |
|---|---|---|---|---|
| Rustのワーカー（3回） | 48 kHz、索引0.75 | 27〜36 / 49〜54 / 61〜114 ms | 286のうち0〜1 | 3.1〜4.8秒 |
| 外部の実行環境（3回） | 48 kHz、索引0.75 | 28〜45 / 39〜61 / 45〜89 ms | 286のうち0〜2 | 5.6〜8.1秒 |
| Rustのワーカー（3回） | 40 kHz | 22〜28 / 45〜49 / 48〜55 ms | 286のうち0 | 2.1〜4.1秒 |
| 外部の実行環境（3回） | 40 kHz | 25〜41 / 38〜53 / 39〜70 ms | 286のうち0 | 3.6〜6.8秒 |

各行は、実行ごとの値の範囲です。2つの実行環境は交互に動かしました。「準備完了」は、起動から`ready`のパケットまでで、モデルの読み込みと準備の変換を含みます。

| ワーカー、48 kHz、索引あり、1回ずつ | CPU（1コア = 100%） | スレッド | メモリの最大 | 往復の平均 |
|---|---|---|---|---|
| Rust、ONNX Runtimeの既定のスレッド数 | 44% | 77 | 2.1 GiB | 24.1 ms |
| Rust、1スレッド（CUDAでのワーカーの既定） | 36% | 8 | 2.2 GiB | 23.7 ms |
| Rust、2 / 4スレッド | 36% / 38% | 11 / 17 | 2.2 / 2.1 GiB | 24.3 / 24.9 ms |
| 外部の実行環境 | 106% | 62 | 2.9 GiB | 25.7 ms |

**CUDA 13とCPU（2026-11-15、同じ日のあとの時間）**。この間ずっと、機械は関係のない仕事で忙しく（24のハードウェアスレッドに対して平均負荷18〜34）、どの値も上のものより遅くなりました。上の値とではなく、この中で比べてください。

| 同じ負荷で交互に実行、48 kHz、索引あり | 往復の平均 / p95 / 最大 | 80 ms超え |
|---|---|---|
| 最初のコミットのワーカー、CUDA 12.8（2回） | 64〜66 / 102〜108 / 121〜144 ms | 286のうち70 |
| このワーカー、CUDA 13.4（2回） | 64〜65 / 106 / 136〜172 ms | 286のうち62〜76 |

CUDA 13は、CUDA 12と同じ速さで変換します。往復が遅いのは負荷のためです。

CPUのスレッドの数。その負荷の下で、ワーカーが0.5秒のブロックを1つ変換する時間（48 kHz、索引あり、文脈2.5秒）を、12ブロックずつ計りました。

| スレッド | 2 | 4 | 6 | 8 | 12 | ONNX Runtimeの既定 |
|---|---|---|---|---|---|---|
| 1ブロック | 1.0〜1.4秒 | 0.71〜0.97秒 | 0.48〜0.89秒 | 0.70〜1.00秒 | 1.35〜1.74秒 | 2.3〜3.0秒 |

論理CPUがすべて忙しいときは、スレッドを増やしても互いを待つだけで、6がいちばん速くなりました。この負荷では、どの設定でも、ブロックを自分の長さの0.5秒より短い時間で変換できませんでした。そのため、このときのこの機械でのCPUのリアルタイム変換は、約4秒で`vc_capture_overrun`になって止まりました。入力を、80 msではなく300 msに1パケットの速さで渡すと（CPUが間に合うように）、ワーカーは22.9秒のファイル全体を、遅れたブロックなしで変換しました。最初に無音の14パケット、そのあとに声の272パケットが出て、入力からの遅れは1175 ms（包絡線の相互相関での計測。`ready`のパケットは1182 msと伝えた）でした。同じ方法で計ったGPUのワーカーの遅れは45 ms（伝えた値は52 ms）でした。画面では、遅れは80 msのブロック、`latency_ms`、往復を足して表示し、GPUで約0.2秒、CPUで約1.3秒です。

アプリの私用のPipeWireのグラフを通した計測（当時の試験は[`tests/platform/test_native_rvc_worker.py`](https://github.com/kein5/astarot/blob/v0.5.2/tests/platform/test_native_rvc_worker.py)で、今は消えています。20秒の連続の変換、索引の割合0と0.5、停止とワーカーの強制終了）では、4つの場合がすべて通りました。録音したブロックの終わりから、管理された出力先に書くまでは54〜70 ms（中央値）で、最大77 msでした。開始から動き出すまでは3.2〜3.3秒、停止か強制終了のあと無音になるまでは76〜88 msでした。

**外部の実行環境の出力との比較**。合成の雑音は乱数なので、それぞれの実行環境でファイルを3回変換し、出力の位置を合わせてから（包絡線の相互相関で、すべて4 ms以内）、組どうしで`reference/objective_compare.py`の指標を取りました。「範囲内」は、Rustと外部の平均が、外部の実行環境どうしのばらつきの中にあることを示します。

| 指標 | 48 kHz、索引あり: 外部のばらつき | Rustと外部 | 40 kHz: 外部のばらつき | Rustと外部 |
|---|---|---|---|---|
| 話者の類似度 | 0.982〜0.987 | 0.984（範囲内） | 0.982〜0.984 | 0.981（わずかに下） |
| 書き起こしどうしのCER | 0.000〜0.009 | 0.012 | 0.026〜0.044 | 0.026（範囲内） |
| MFCCの歪み | 27.3〜28.2 | 32.4 | 31.4〜31.9 | 33.2 |
| 対数スペクトル距離（dB） | 7.51〜7.65 | 8.49 | 8.17〜8.23 | 11.68 |
| F0の有声と無声の一致 | 0.964〜0.974 | 0.955 | 0.970〜0.974 | 0.973（範囲内） |
| F0の差（セント） | 6.4〜9.5 | 8.1（範囲内） | 5.8〜6.2 | 8.3 |
| 音量の差（dB） | 0.04〜0.11 | 0.09（範囲内） | 0.05〜0.16 | 0.09（範囲内） |
| SquimのMOSの推定 | 4.30〜4.31 | 4.36（高い） | 4.41〜4.44 | 4.42（範囲内） |

声、言葉、自然さの推定は同じですが、音色と音高の指標には、雑音を超える小さな系統的な差があります。除けた原因と、分かったことは次のとおりです。

- Rustどうしのばらつきは、外部どうしと同じくらいです（40 kHzのMFCCで31.5〜32.2）。差は実装の間のもので、雑音が多いためではありません。
- 外部の実行環境は、このGPUで半精度で動きます。単精度にしても自分のばらつきの中に収まるので、精度は原因ではありません。Rustの入力のハイパスを切っても、差は縮まりません（40 kHzのMFCCで32.95）。
- 長時間のスペクトルは、20 kHzまでのどの帯域でも1 dB以内で一致します。40 kHzの対数スペクトル距離のほとんどは20〜24 kHzの帯域のもので、外部の実行環境のリサンプラーはそこを約−110 dBで埋め、`StreamResampler`は約−133 dBのままにします。対数スペクトル距離は、こうした静かな成分を大きく数えます。
- 同じファイルのオフラインの変換（基準と一致するこのクレート。40 kHz、protectなし、seed 3つ）と比べると、Rustのストリームのほうが外部のストリームより近くなります。MFCCの歪みは41.1に対して40.6、F0の差は9.9セントに対して8.2セント、対数スペクトル距離は12.4 dBに対して9.4 dBです。残る差は、このクレートの欠陥というより、外部の実行環境が80 msごとにリサンプリングすることによる可能性が高いのですが、突き止めてはいません。

保守担当者の決定（2026-11-15、PR #312）: 実際の出力を耳で確かめて受け入れました。Windowsは、WindowsのPCで確かめずに、CIのビルドで受け入れました。

していないこと: ほかのGPU、忙しくない機械でのCPUの実時間の変換、VRChat、TTS、字幕が混ざった負荷での長時間の実行、本物のワーカーを使ったGUIの試験。

## 仕様の未解決の問いについての決定（15節）

1. **`.pth`の読み取り**: 取り込みの段階を作らず、直接読みます。読み取りは約600行で、ファイルのコードを動かさず、合成器のグラフは重みから1秒足らずで組み立てられます。変換した形式を作っても、合わせ続けなければならないキャッシュが増えるだけです。
2. **グラフ**: 3つに分けます。HuBERTとRMVPEは固定です。どちらも実行環境の準備で取得します。RMVPEはONNXのファイルで、HuBERTはチェックポイントからワーカーがグラフを作ります。合成器は声のモデルごとに違うので、読み込むときに作ります。FAISSは、自前の読み取りと検索に置き換えます。試した索引（88,024 × 768）では、1フレームで見るのは約40本のベクトルのリスト1つで、ライブラリは要りません。
3. **精度**: 当面はすべてfp32です。半精度のモデルのファイルは、読み込むときに広げます。上の許容の誤差はfp32のものです。fp16での実行は、GPUの作業に残します。
4. **v1**: コード（特徴量、合成器、モデルの読み取り）は対応していて、乱数の重みで確かめました。本物のv1のモデルでの確認は残っています。
5. **CPU**: オフラインの変換は、試験の機械で実時間より数倍速く動きます。試験の機械のCPUでのストリーミングは、[ストリーミング](#ストリーミング仕様の12節)を参照してください。もっと遅いCPUは計っていません（下）。アプリは、起動のときの速さの確認のあとで、CPUでも変換します（「アプリのワーカー」）。スレッドの数は`backend::set_intra_threads`で決めます。
6. **フォルマントの移動**: 含みません。

仕様が細部を決めていない所では、基準とのブラックボックスの比較から振る舞いを取り、適合の試験で確かめています。

- 混ぜる重み`(1 / d)^2`の距離`d`は、索引が返す値です。これらのL2の索引では、距離の*2乗*になります。
- 検索は、すべてを調べるものではなく、索引自身の近似の検索です（近いほうから`nprobe`個のリスト。`nprobe`はファイルから読みます）。
- 先頭と末尾の無声のフレームは、いちばん近い有声のF0を取ります。
- 量子化した音高は、ちょうど半分のとき偶数に丸めます。
- 9.1節が名前だけを挙げている、励振の位相の規則（フレームごとに直線的な位相で、フレームをまたいで続く）と雑音の大きさ。
- 音量の混合には、ハイパスをかけた入力を使います。

次の2つは、わざとそのままにしています。索引とちょうど一致したとき（`d = 0`）は、式のとおり有限でない重みになります。入力の音量は、渡されたまま使います。適合の実行は、仕様の説明のとおり、基準のパイプラインから入ります。呼び出す側が先にピークを正規化すべきかどうかは、仕様への問いです。

## 作り直しの決まり（仕様の14節）

基準のソースは、写しても手直しして使ってもいません。ネットワークの構成は、公表されている構造（VITS、HiFi-GAN、NSF、HuBERT）と、モデルのファイルのテンソルの名前と形から取りました。仕様が決めていない振る舞いは、基準を動かして数値を比べて決めました。`reference/`の下のPythonのスクリプトは、基準をその入り口（シグネチャから見つけたもの）から呼ぶだけです。試験の道具で、配布しません。
