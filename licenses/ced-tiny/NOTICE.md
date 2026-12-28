# CED-Tiny sound event classifier

CED-Tiny is the bundled audio event classification model used by ASTAROT's
experimental sound captions feature (`EXPERIMENTAL_FEATURES.sound_events`,
off by default, Issue #386).

It is published at [mispeech/ced-tiny](https://huggingface.co/mispeech/ced-tiny/tree/ace276d29dd0bb3f3517b0fa8cf300738c409019)
under the Apache License, Version 2.0, Copyright 2023 Xiaomi Corporation and
The HuggingFace Inc. team. The repository carries no standalone `LICENSE` or
`NOTICE` file; its model card (`README.md`) declares `license: apache-2.0` and
its source files (`modeling_ced.py`, `configuration_ced.py`,
`feature_extraction_ced.py`) carry the Apache-2.0 header and copyright notice
above. `LICENSE-2.0.txt` in this folder is the canonical text of the Apache
License, Version 2.0.

## Bundled file

| Field | Value |
|---|---|
| File | `_internal/build/ced-tiny/model.onnx` (fetched at package build time by `tools/ced_tiny_model.py`, unmodified) |
| Model | CED-Tiny (ONNX export, 5.5M parameters, 16 kHz mono waveform input, 527 AudioSet classes) |
| Source | [mispeech/ced-tiny](https://huggingface.co/mispeech/ced-tiny/tree/ace276d29dd0bb3f3517b0fa8cf300738c409019) @ `ace276d29dd0bb3f3517b0fa8cf300738c409019` |
| Size | `6,681,767` bytes (6.37 MiB) |
| SHA-256 | `3890f227660be71886ff48633d11a731993e0206db8a486781412c28a0873435` |
| License | Apache-2.0 (unmodified; full text in `LICENSE-2.0.txt`) |

## Provenance and boundaries

- No source code from the upstream GPL-3.0 training repository
  ([RicherMans/CED](https://github.com/RicherMans/CED)) is included in ASTAROT.
- CED-Tiny was trained on Google's [AudioSet](https://research.google.com/audioset/download.html)
  (dataset under CC BY 4.0; ontology under CC BY-SA 4.0, Google Inc.). ASTAROT
  does not bundle `config.json` or the AudioSet ontology file; the app reads
  fixed class indices from the model output and displays its own localized cue
  labels.
