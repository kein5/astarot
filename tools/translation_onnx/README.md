# Building and comparing the ONNX local translation models

[日本語版](#onnx-版ローカル翻訳モデルの作成と比較日本語版)

These tools make the models that `native/translate-onnx` loads and compare their translations with the old backend's CTranslate2. The app does not use them when it runs.

## Making a model

Run these at the root of the repository. uv chooses a Python that fits `requires-python` in `pyproject.toml` (3.14 in `mise.toml`).

```sh
uv venv build/translation-onnx/venv
uv pip install --python build/translation-onnx/venv/bin/python --index-strategy unsafe-best-match \
    --extra-index-url https://download.pytorch.org/whl/cpu -r tools/translation_onnx/requirements.txt
build/translation-onnx/venv/bin/python tools/translation_onnx/export.py m2m100_418M --output <output folder>
```

This makes the ONNX of the encoder and the decoder, the vocabulary matrix (`vocabulary.data`), `tokenizer.json`, `vocab.json` and `manifest.json` in `<output folder>/m2m100_418M-onnx-int8/` (or in `-onnx-<form>/` with `--variant`). `manifest.json` contains the SHA-256 of each file, the commit of the original model and the versions of the packages used.

The graphs are written with `torch.onnx.export` (`graphs.py`).

- The weights of each layer are used as they are in the model, and `graphs.py` contains only how they are connected. The decoder's cache is passed as tensors.
- Before quantization, the graphs are compared with the calculation of transformers itself: the output of the encoder, and the logits of the decoder's first step and of each step with the cache. The largest error goes into `verified_max_difference` in `manifest.json`.
- The two decoders (first step and with the cache) are quantized and then merged into one graph that switches by `use_cache_branch`. Weights that both have are stored once.
- The matrices of the size of the vocabulary (the encoder's embedding, the decoder's embedding and the output layer) become the same bytes when quantized (the output layer is transposed). They are therefore stored once in `vocabulary.data`, and both graphs read them as external data (`graphs.share_vocabulary`).
  - The output layer is a Transpose of the embedding. ONNX Runtime folds it into a constant when it loads the graph, so the matrix product stays an integer MatMulInteger.
  - When the bytes do not match, the tool stops. It also checks that the encoder's output and the logits of each step for the comparison input are exactly the same before and after merging, and stops when they differ.
- It used optimum before, but no longer does, because no version of optimum-onnx supports the transformers versions with the known vulnerabilities fixed (5.10 or later).
- The `tokenizer.json` of M2M100 is built directly from the SentencePiece model, because the converter of the transformers 5 series fails on models of the BPE type. The result is byte for byte the same as the one made with the converter of transformers 4.57.

- The commits of the original models are pinned in `export.py`.
- As a guide, the memory needed is about 15 GB for 418M and 600M, 30 GB for 1.2B and 1.3B, and 55 GB for 3.3B. The intermediate files are several times the size of the original model too (about 27 GB for 3.3B). Point `--work` at a place on disk and not at `/tmp` on tmpfs. Quantization also makes temporary files of several GB, so for a large model point the environment variable `TMPDIR` at a place on disk as well.
- `--variant` chooses the quantization form. One form is one folder (`<name>-onnx-<form>/`), and `variant` in `manifest.json` (schema 2) holds the name of the form. Every form is made from the same float32 graph that was compared above.

  | Form | How it is made | Graph files | Suitable execution provider |
  |---|---|---|---|
  | `int8` (default) | Quantizes the weight of each MatMul dynamically to int8 (`quantize_dynamic`). The vocabulary matrix is stored once | `encoder_model_quantized.onnx`, `decoder_model_merged_quantized.onnx` | CPU |
  | `float32` | No quantization. Above 2 GB, the weights are split off into `_data` | `encoder_model.onnx`, `decoder_model_merged.onnx` | GPU. Also used to verify decoding (`--float32` is the old way of writing the same thing) |
  | `float16` | ONNX Runtime's `convert_float_to_float16` (`keep_io_types=True`). Inputs and outputs stay float32 | `encoder_model_fp16.onnx`, `decoder_model_merged_fp16.onnx` | GPU. The CPU execution provider has almost no float16 operations, so it is not run here |
  | `int4` | ONNX Runtime's `MatMulNBitsQuantizer` (blocks of 32, symmetric). Only the weights become int4 | `encoder_model_int4.onnx`, `decoder_model_merged_int4.onnx` | CPU, CUDA and DirectML. The largest difference from the float32 graph is written to `variant_max_difference` in `manifest.json` |

  Only int8 has been made and measured with real models ("Results of the comparison" below). float32, float16 and int4 can be written with the same steps, but they have not been made with a real model yet. When one is made, compare it with CTranslate2 (`compare.py`) and measure its speed on each execution provider before using it. The table of which form works on which execution provider is in `native/translate-onnx/README.md`.
- Every `Reshape` is written with `allowzero=0` (`graphs.clear_reshape_allowzero`), because the DirectML execution provider of ONNX Runtime refuses `allowzero=1`. The shapes in this graph are made of sizes that never become 0, so the results on the CPU do not change. A folder made before 2026-11-18 still has `allowzero=1` and does not work on DirectML.
- For the float16 form, the nodes are put in order after the conversion and then written (`graphs.sort_nodes`). Before they were put in order, the `Cast` of an input came after the node that uses it, and the graph could not be written.

### Making one from a model folder on your PC

A model can also be made from a folder in the form of transformers (`config.json`, the weights and the tokenizer's files), such as an M2M100 or NLLB that has been trained further. The name becomes the name of the folder that is written, and the license is written to `manifest.json` as given. The resulting folder can be added with "Add a model of your own" in the translation catalog.

```sh
build/translation-onnx/venv/bin/python tools/translation_onnx/export.py my-m2m100 \
    --source <model folder> --family m2m100 --license <license> --output <output folder> --variant int8
```

### Small models of random numbers

`tiny.py` writes a small model with random weights (the form of NLLB, 2 layers, width 64, vocabulary 4400) in the same way as `export.py` and makes `<output folder>/tiny-nllb-onnx-<form>/` in the four forms. It downloads nothing. The translations and the speed mean nothing, but on any PC you can check whether the graph works on an execution provider and whether it gives the same translation IDs as the CPU (`a_device_decodes_as_the_cpu_does` in `tests/real.rs` of `native/translate-onnx`).

```sh
build/translation-onnx/venv/bin/python tools/translation_onnx/tiny.py --output <output folder>
```

## Publishing a model and listing it in the catalog

`publish.py` covers everything from publishing a folder made by `export.py` to listing it in the catalog of model downloads. Publishing is an external action, done after a maintainer has checked it.

```sh
python tools/translation_onnx/publish.py stage <folder> --repo <owner>/<name> --out <folder to publish> [--license-file <license text>]
python tools/translation_onnx/publish.py upload <folder to publish> --repo <owner>/<name>       # needs HF_TOKEN
python tools/translation_onnx/publish.py catalog <folder> --repo <owner>/<name> --revision <commit> --write [--notice <name of the text>]
```

- `stage` compares each file with `manifest.json`, copies it and writes the model card (`README.md`). The card contains the original model and its version, the license (the changed model has the same license), what was changed, how it was made, and the SHA-256 of each file. For a CC-BY-NC-4.0 model it also says that the model is for non-commercial use. For an MIT model, the license text has to go with the copy, so `--license-file` is needed.
- `upload` creates the repository with the write token in `HF_TOKEN`, uploads the folder to publish as one commit and prints that commit.
- `catalog` reads the size and SHA-256 of the files in that commit from Hugging Face (small files are downloaded and calculated) and stops when they differ from `manifest.json`. With `--write` it writes the entry to `native/ops/data/translation_models.json`. After that, raise `CATALOG_VERSION` (`native/ops/data/README.md`). To show text for that model only on the confirmation screen, pass its name with `--notice` (a name in `TRANSLATION_NOTICES` in `catalog.rs`; the text is `model_downloads.notice_<name>` in `locales/`).
- `kein5/m2m100_418M-onnx-int8` and `kein5/nllb-200-distilled-600M-onnx-int8` were published on 2026-11-19 ("Published models (2026-11-19, #687)" in `docs/internals/licensing.md`).
- `kein5/nllb-200-distilled-1.3B-onnx-int8` was published on 2026-11-21 ("Publication of NLLB-200 distilled 1.3B (2026-11-21)" in `docs/internals/licensing.md`).
- `kein5/m2m100_1.2B-onnx-int8` was published on 2026-12-03 ("Publication of M2M100 1.2B (2026-12-02)" in `docs/internals/licensing.md`). The results of exporting and checking it are in "Exporting M2M100 1.2B again (2026-12-02)" below.

## Comparing with the old backend's CTranslate2

The comparison uses the Python environment prepared in "Making a model". The versions of the dependencies, CTranslate2 and sacrebleu included, are in `tools/translation_onnx/requirements.txt`.

```sh
cargo build --profile release-lto --manifest-path native/translate-onnx/Cargo.toml
python tools/translation_onnx/compare.py m2m100_418M \
    --onnx <output folder>/m2m100_418M-onnx-int8 \
    --cli target/release-lto/astarot-translate \
    --out <results>.json
```

On the CTranslate2 side, it downloads the model of the version that the old backend used, checks it against the pinned values and translates with the same steps as `translation_translator.py`. What is compared is the first N sentences of each of the 8 directions of WMT20 (English to and from Japanese, Chinese, German and Russian). The results file contains only scores and counts, and no text.

`--directions en-ja,ja-en`, for example, limits the directions.

## Checking for regressions after changing how a model is stored

After you change how a model is stored (where the weights are or how they are compressed), check with `regression.py` that the translations are the same as those of the bundle before the change. It does not use CTranslate2 and needs only sacrebleu.

```sh
python tools/translation_onnx/regression.py \
    --cli target/release-lto/astarot-translate \
    --before <bundle before the change> --after <bundle after the change> --sentences 100 --out <results>.json
```

The sentences are the same as in `compare.py` (the first N sentences of the 8 directions of WMT20). For each direction it writes the number of sentences whose output token IDs matched, the number of failures on each side, and BLEU and chrF against the reference translation. The exit code is 0 only when the IDs of all sentences matched.

## Results of the comparison (2026-11-15)

The results files are in `results/`. The models are those written with `graphs.py` (transformers 5.22.1, without optimum).

- Environment: the CPU of Linux x86_64 (Ryzen 9 9900X), with 4 threads. The compute type of CTranslate2 is int8.
- On the CTranslate2 side, the models pinned by the app ran on the same versions as in the app (ctranslate2 4.8.4, transformers 5.22.1). The scores of the CTranslate2 side were exactly the same as in the previous comparison for every model.
- The sentences compared are the first ones of each of the 8 directions of WMT20: 100 sentences in each direction for 418M and 600M, and 50 for the others.
- The directions were divided into several parts, run in parallel and joined afterwards (recorded in the `runs` field).
- The ONNX versions compared are those before the vocabulary matrix was stored once. The models after that give the same output IDs for all of the same sentences ("Reducing the download size" below), so these results apply to the current models as they are.

### int8 against int8

| Model | Sentences | Difference in BLEU (average) | Difference in chrF (average) | Identical translations | Mismatched input IDs | Failures (CT2 / ONNX) |
|---|---|---|---|---|---|---|
| M2M100 418M | 800 | +0.14 | +0.06 | 326 | 0 | 0 / 0 |
| M2M100 1.2B | 400 | +0.35 | +0.23 | 154 | 0 | 0 / 0 |
| NLLB 600M | 800 | -0.06 | -0.11 | 244 | 0 | 1 / 1 |
| NLLB 1.3B | 400 | -0.07 | -0.22 | 171 | 0 | 0 / 1 |
| NLLB 3.3B | 400 | -0.58 | -0.18 | 149 | 0 | 0 / 0 |

A difference is the ONNX value minus the CT2 value, and both were measured against the reference translation. Mismatches in decoding (a difference between the string that the app's tokenizer makes from the ONNX output IDs and the ONNX translation) were 0 for every model.

- Every **failure** is a sentence for which no end token appeared within 256 tokens, the same condition that the app treats as a failure with CTranslate2. Which sentences fall into repetition changes with the method of quantization. The comparison counts a failure as an empty translation, so one sentence can lower BLEU by several points. zh→en of NLLB 1.3B (-3.32) is an example.
- For **NLLB 3.3B**, all four directions into English were negative (BLEU -1.12 to -1.90). The previous run, exported with optimum, showed the same tendency. With 50 sentences in each direction the variation is large, but it has not been confirmed that there is no regression.
  - Added on 2026-11-20: for English→Japanese and Japanese→English, no difference was visible with all sentences of WMT20 ("Checking English and Japanese (2026-11-20)"). German→English, Russian→English and Chinese→English have not been checked.

### float32 against float32 (checking the search)

ONNX and CTranslate2 (the original model converted in float32) were compared with M2M100 418M without quantization. **The translations of 399 of 400 sentences were identical.** In the remaining one (de→en), two candidates close to a tie changed places because of a difference in float32 rounding. So the difference seen with int8 comes from the method of quantization (CTranslate2's int8 and ONNX Runtime's dynamic int8) and not from the search.

### Speed (for reference)

| Model | Direction (30 sentences) | CT2 | ONNX |
|---|---|---|---|
| M2M100 418M | en→ja | 27.5 s | 40.5 s |
| M2M100 418M | ja→en | 10.0 s | 12.1 s |
| NLLB 600M | en→ja | 18.3 s | 20.4 s |
| NLLB 600M | ja→en | 10.5 s | 11.0 s |

- Conditions: the CPU of the same PC with 4 threads. The load average was 1 to 4 because of work in other sessions.
- The time of ONNX includes starting the command and loading the model.
- On the CPU, ONNX was 1.05 to 1.5 times slower. It was not measured on a GPU (DirectML).

### Size of the models

| Model | CT2 version | ONNX version (before storing once) | ONNX version (current form) |
|---|---|---|---|
| M2M100 418M | 500 MB | 768 MB | 506 MB |
| M2M100 1.2B | 1,259 MB | 1,527 MB | 1,265 MB |
| NLLB 600M | 647 MB | 1,168 MB | 643 MB |
| NLLB 1.3B | 1,401 MB | 1,927 MB | 1,402 MB |
| NLLB 3.3B | 3,379 MB | 4,429 MB | 3,380 MB |

The earlier ONNX version was larger because it had three matrices of the size of the vocabulary (the encoder's embedding, the decoder's embedding and the output layer).

- When the output layer shares the embedding before quantization, quantization does not turn it into an integer matrix product, and the vocabulary matrix is turned back into float at every step, which makes it about three times slower. `graphs.py` therefore gives the output layer its own weight, and `check_quantized` stops on a graph where this is not so.
- After quantization the three are the same byte for byte, so they are stored once in `vocabulary.data` (the section "Making a model"). This brought the size close to that of the CT2 version.

## Reducing the download size (2026-11-15)

Three ways to reduce the download size of the ONNX models were compared. The measure for accepting one was that the translations before and after it are equivalent, checked with the same sentences as in the comparison above (100 sentences in each direction for 418M and 600M, and 50 for the others).

| Method | Kind | M2M100 418M | NLLB 600M | Translations | Result |
|---|---|---|---|---|---|
| Store the vocabulary matrix once | Lossless | 768 → 506 MB (-34%) | 1,168 → 643 MB (-45%) | Output IDs match for all sentences of the 5 models (2,800 sentences) | **Adopted** |
| Compress the distributed files with zstd -19 | Lossless (transfer only) | 506 → 416 MB (-18%) | 643 → 480 MB (-25%) | No change | Not implemented |
| Make the weights of the layers 4-bit | Lossy | 506 → 374 MB (-26%) | 643 → 511 MB (-21%) | Matches: 156/800 sentences for 418M, 97/800 for 600M | Rejected |

- **Storing the vocabulary matrix once**: the results are in `results/vocabulary-shared/` (the output of `regression.py`). 1.2B went from 1,527 to 1,265 MB, 1.3B from 1,927 to 1,402 MB and 3.3B from 4,429 to 3,380 MB. 3.3B no longer needs its files of external data either.
  - The speed does not change (the last table of this section). The output layer is the transposed embedding, which ONNX Runtime makes a constant when it loads the graph, so the matrix product is calculated in integers as before. The peak memory (VmHWM while `astarot-translate` translates one sentence) went down from 1.38 GB to 1.12 GB for 418M.
- **zstd -19**: the model itself does not change. The downloading side, however, would need to decompress and to pin the size and SHA-256 of the compressed files. It stays as an option for when the place of distribution and the download catalog are decided.
- **Making the weights of the layers 4-bit**: this was a one-time trial made for 418M and 600M, and it is not in the tools.
  - Settings: the matrix products of each layer of the encoder and decoder became ONNX Runtime's `MatMulNBits` (4-bit, blocks of 32, symmetric, accuracy level 4). The output layer and the embedding stayed int8, with the vocabulary matrix stored once.
  - Translations: the output matched int8 for 156/800 sentences with 418M and 97/800 with 600M. The difference in BLEU against the reference translation averaged -0.39 for 418M (-1.16 to +0.33 by direction) and -1.10 for 600M (-2.63 to +0.10). With 600M, failures went from 1 sentence to 2.
  - It does not meet the measure for acceptance (equivalent translations), so it is not adopted. Making the models smaller still would need a decision on whether to accept this difference in quality.

### Speed before and after storing the vocabulary matrix once

Measured with 30 sentences. The results are in `results/vocabulary-shared/speed/`.

| Model | Direction | Before | After |
|---|---|---|---|
| M2M100 418M | en→ja | 42.5 s | 42.5 s |
| M2M100 418M | ja→en | 12.0 s | 11.9 s |
| NLLB 600M | en→ja | 19.9 s | 19.7 s |
| NLLB 600M | ja→en | 10.9 s | 10.9 s |

- The CPU of the same PC with 4 threads. The load average was 2.6 to 3.1 because of work in other sessions.
- To remove the effect of the order, each was measured twice with the order of before and after swapped, and averaged. The time includes starting the command and loading the model.
- All 30 sentences had the same output IDs.

## Checking English and Japanese (2026-11-20)

This is the record of comparing the three sizes of NLLB in English→Japanese and Japanese→English. It checked 3.3B into English (decision 77 in `docs/records/core-integration.md`), and 1.3B was measured with the same method. The results files are in `results/english-japanese/`. They contain only scores, counts and times, and no text.

- What was compared: the ONNX version (int8) translated with `astarot-translate`, and the CTranslate2 version (int8) with the same steps as `compare.py`. Both used 4 threads of the CPU.
- 600M of the ONNX version is the published one (`kein5/nllb-200-distilled-600M-onnx-int8`). 1.3B and 3.3B are the folders exported on 2026-11-15.
- The folders of 2026-11-15 still have `Reshape` with `allowzero=1`. For 600M exported on the same day and the published 600M, the output IDs matched for all 200 sentences of English→Japanese and Japanese→English (`export-equivalence.json`). It was therefore judged that on the CPU they give the same translations as the current export.
- The sentences are all of WMT20 (1,000 for English→Japanese, 993 for Japanese→English). BLEU splits Japanese by character and English with 13a. A failed translation counts as an empty one.
- The interval of a difference is the 2.5th and 97.5th percentiles of 1,000 bootstrap runs that resample the sentences.
- The environment is Linux x86_64, AMD Ryzen 9 9950X3D, ONNX Runtime 1.32.0 (PyPI), ctranslate2 4.9.0 and sacrebleu 2.6.0. The measurement of quality ran next to other work, so its time was not recorded.

### Quality of the translations (ONNX version)

| Direction | Measure | 600M | 1.3B | 3.3B |
|---|---|---|---|---|
| English→Japanese | BLEU | 29.18 | 31.11 | 32.34 |
| English→Japanese | chrF | 25.67 | 27.27 | 28.19 |
| Japanese→English | BLEU | 12.74 | 15.32 | 16.25 |
| Japanese→English | chrF | 38.58 | 41.60 | 42.97 |

| Difference in BLEU (95% interval) | English→Japanese | Japanese→English |
|---|---|---|
| 1.3B - 600M | +1.93 (+1.27 to +2.59) | +2.59 (+1.92 to +3.28) |
| 3.3B - 1.3B | +1.23 (+0.65 to +1.83) | +0.93 (+0.30 to +1.59) |
| 3.3B - 600M | +3.16 (+2.46 to +3.83) | +3.51 (+2.78 to +4.25) |

Failed translations (no end token within 256 tokens) were 1 sentence in English→Japanese and 3 in Japanese→English for 600M, and 2 in Japanese→English for 3.3B. 1.3B had none.

### Difference between the ONNX and CTranslate2 versions (decision 77)

These are the BLEU of the ONNX version minus that of the CTranslate2 version. Every 95% interval includes 0. The -1.90 of 3.3B in Japanese→English that was seen with 50 sentences on 2026-11-15 did not appear again. German→English, Russian→English and Chinese→English have not been checked.

| Model | English→Japanese | Japanese→English |
|---|---|---|
| 600M | +0.10 (-0.27 to +0.47) | +0.29 (-0.07 to +0.67) |
| 1.3B | +0.15 (-0.21 to +0.48) | +0.07 (-0.30 to +0.45) |
| 3.3B | -0.06 (-0.43 to +0.32) | -0.09 (-0.45 to +0.27) |

### Speed and memory

As in the app, one sentence was translated at a time. The models were loaded in the order 1.3B, 600M, 3.3B, 3.3B, 600M, 1.3B, and the values of both runs are given. The load average was 4 to 5, and the model files were in the page cache.

| | 600M | 1.3B | 3.3B |
|---|---|---|---|
| Download size | 643 MB | 1,402 MB | 3,380 MB |
| Loading (including the SHA-256 check) | 1.4 s | 2.3 to 2.6 s | 4.6 to 5.4 s |
| Short sentence, English→Japanese (median) | 0.14 s | 0.26 to 0.27 s | 0.53 s |
| Short sentence, Japanese→English (median) | 0.19 s | 0.31 s | 0.73 s |
| First 30 sentences of WMT, English→Japanese (median, maximum) | 0.42 s, 1.8 s | 0.78 to 0.81 s, 3.1 to 3.2 s | 1.72 to 1.75 s, 7.3 s |
| First 30 sentences of WMT, Japanese→English (median) | 0.34 s | 0.65 to 0.67 s | 1.43 s |
| Per output token | 12 to 14 ms | 22 to 26 ms | 46 to 55 ms |
| Peak memory (VmHWM, reached while loading) | 1.48 GiB | 2.65 GiB | 6.34 GiB |
| Peak memory while translating (VmRSS read every 10 ms) | 1.12 GiB | 2.29 GiB | 5.52 GiB |

- The short sentences are 30 sentences of WMT20 after the first 30 whose source has 6 to 16 tokens. That is close to the length of chat messages.
- The memory values are from Linux. The app's guide (`native/ops/src/downloads/guidance.rs`) was measured with the working set of Windows, where 600M is 1.39 GiB (Windows 11, Intel Core i7-1255U). The two are not on the same basis.
- These are values on this PC and do not guarantee the speed on another PC.

## Exporting M2M100 1.2B again (2026-12-02)

This is the record of exporting the int8 of M2M100 1.2B again with the current `export.py` to publish it, and of checking that it gives the same translations as the model used in the measurements (item 4 of what was decided in #565). The results files are in `results/m2m100-1.2B-republish/`. They contain only scores, counts and memory, and no text.

The measurements of 2026-11-21 (#565) used the export of 2026-11-15, whose `Reshape` still had `allowzero=1`. That folder was no longer on this PC, so the output IDs were not compared directly.

- **Export**: the original model, `facebook/m2m100_1.2B`@`7b361841`, which `export.py` pins, was downloaded again. The largest difference from the calculation of transformers was 8.1×10⁻⁶ (`verified_max_difference`). Every `Reshape` has `allowzero=0`.
- **Differences from the export of 2026-11-15**: the SHA-256 of `vocabulary.data`, `tokenizer.json` and `vocab.json` matched the record in `results/vocabulary-shared/m2m100_1.2B.json`. The bytes of the graph files of the encoder and decoder changed because of `allowzero` and other differences.
- **Agreement with the model used in the measurements**: all of WMT20 was translated with the current `astarot-translate` and compared with the results of 2026-11-21. English→Japanese (1,000 sentences) had BLEU 35.17 and chrF 30.01, and Japanese→English (993 sentences) had BLEU 14.19 and chrF 41.00. Both were the same to the second decimal place. For one sentence of Japanese→English, no end token appeared within 256 tokens.
- **Difference from the 50-sentence record of 2026-11-15**: for the first 50 sentences of English→Japanese, the record of 2026-11-15 has BLEU 33.70, and the current export with the current `astarot-translate` had 33.88. The part that runs the model (`native/translate-onnx`) changed between 2026-11-15 and 2026-11-21, and this is thought to be the reason. It has not been checked with the old one.
- **Comparison with CTranslate2** (`compare.py`, 100 sentences in each of 8 directions, 800 in all): the BLEU of ONNX minus that of CTranslate2 averaged +0.30 (-0.03 to +0.80 by direction), and the difference in chrF averaged +0.23. 312 sentences had identical translations. There were 0 mismatches of input IDs and of decoding, and neither side had a sentence that did not end within 256 tokens.
- **Memory**: the folder to publish was loaded with `astarot-translate`, and the first 30 sentences each of English→Japanese and Japanese→English plus 61 short sentences were translated one at a time. The VmHWM of the two runs was 2,401,570,816 and 2,398,961,664 bytes (about 2.24 GiB), reached while loading. That is a little less than the record of 2026-11-21 (2.30 GiB). The app's guide (`guidance.rs`) has the larger one. The short sentences were chosen by the number of characters (20 to 70 for English, 8 to 25 for Japanese) and not by the number of tokens as for 1.3B.
- The environment is Linux x86_64, AMD Ryzen 9 9950X3D, 4 threads of the CPU, ONNX Runtime 1.32.0 (PyPI), ctranslate2 4.9.0 and sacrebleu 2.6.0. It ran next to other work, so the times were not recorded.

---

# ONNX 版ローカル翻訳モデルの作成と比較（日本語版）

`native/translate-onnx` が読み込むモデルを作り、旧バックエンドの CTranslate2 と訳文を比べるための道具です。アプリの実行時には使いません。

## モデルを作る

リポジトリの直下で実行します。uv は `pyproject.toml` の `requires-python` に合う Python（`mise.toml` の 3.14）を選びます。

```sh
uv venv build/translation-onnx/venv
uv pip install --python build/translation-onnx/venv/bin/python --index-strategy unsafe-best-match \
    --extra-index-url https://download.pytorch.org/whl/cpu -r tools/translation_onnx/requirements.txt
build/translation-onnx/venv/bin/python tools/translation_onnx/export.py m2m100_418M --output <出力先>
```

`<出力先>/m2m100_418M-onnx-int8/` に（`--variant` を付けたときは `-onnx-<形>/` に）、エンコーダとデコーダの ONNX、語彙の行列（`vocabulary.data`）、`tokenizer.json`、`vocab.json`、`manifest.json` ができます。`manifest.json` には、各ファイルの SHA-256、元のモデルのコミット、使ったパッケージの版が入ります。

グラフは `torch.onnx.export` で書き出します（`graphs.py`）。

- 各層の重みはモデルのものをそのまま使い、つなぎ方だけを `graphs.py` に書いています。デコーダのキャッシュは、テンソルで受け渡します。
- 量子化の前に、transformers 本来の計算と照合します。対象は、エンコーダの出力と、デコーダの初回とキャッシュ付きの各ステップの logits です。最大の誤差は `manifest.json` の `verified_max_difference` に入ります。
- 2つのデコーダ（初回とキャッシュ付き）は量子化してから、`use_cache_branch` で切り替える1つのグラフにまとめます。両方にある重みは1つにします。
- 語彙の大きさの行列（エンコーダの埋め込み、デコーダの埋め込み、出力層）は、量子化すると同じバイト列になります（出力層は転置）。そこで、`vocabulary.data` に1回だけ置き、両方のグラフから外部データとして読みます（`graphs.share_vocabulary`）。
  - 出力層は埋め込みの転置（Transpose）です。ONNX Runtime が読み込むときに定数へたたみ込むので、行列積は整数の MatMulInteger のままです。
  - バイト列が一致しないときは止めます。まとめる前と後で、照合用の入力に対するエンコーダの出力と各ステップの logits が完全に一致することも確かめ、違えば止めます。
- 以前は optimum を使っていましたが、やめました。optimum-onnx のどの版も、既知の脆弱性が直った transformers（5.10 以上）に対応していないためです。
- M2M100 の `tokenizer.json` は、SentencePiece のモデルから直接組み立てます。transformers 5 系の変換器は、BPE 型のモデルで失敗するためです。結果は、transformers 4.57 の変換器で作ったものとバイト単位で同じです。

- 元のモデルは `export.py` の中でコミットを固定しています。
- 必要なメモリの目安は、418M・600M が 15GB、1.2B・1.3B が 30GB、3.3B が 55GB 程度です。中間ファイルも元のモデルの数倍の大きさになります（3.3B では約 27GB）。tmpfs の `/tmp` ではなく、ディスク上を `--work` に指定してください。量子化も数 GB の一時ファイルを作るので、大きいモデルでは環境変数 `TMPDIR` もディスク上に向けてください。
- `--variant` で量子化の形を選びます。1つの形が1つのフォルダ（`<名前>-onnx-<形>/`）になり、`manifest.json`（schema 2）の `variant` に形の名前が入ります。どの形も、上で照合した同じ float32 のグラフから作ります。

  | 形 | 作り方 | グラフのファイル | 向く実行プロバイダ |
  |---|---|---|---|
  | `int8`（既定） | 各 MatMul の重みを動的に int8 へ量子化（`quantize_dynamic`）。語彙の行列は1つにまとめる | `encoder_model_quantized.onnx`、`decoder_model_merged_quantized.onnx` | CPU |
  | `float32` | 量子化しない。2 GB を超えると重みを `_data` に分ける | `encoder_model.onnx`、`decoder_model_merged.onnx` | GPU。デコードの検証にも使う（`--float32` は同じ意味の古い書き方） |
  | `float16` | ONNX Runtime の `convert_float_to_float16`（`keep_io_types=True`）。入出力は float32 のまま | `encoder_model_fp16.onnx`、`decoder_model_merged_fp16.onnx` | GPU。CPU の実行プロバイダにはほとんどの float16 の演算がないので、ここでは動かさない |
  | `int4` | ONNX Runtime の `MatMulNBitsQuantizer`（32 個ずつの区切り、対称）。重みだけを int4 にする | `encoder_model_int4.onnx`、`decoder_model_merged_int4.onnx` | CPU、CUDA、DirectML。float32 のグラフとの最大の差を `manifest.json` の `variant_max_difference` に書く |

  実際のモデルで作って計ったのは int8 だけです（下の「比較の結果」）。float32、float16、int4 は同じ手順で書けるようにしましたが、実際のモデルではまだ作っていません。作ったら、CTranslate2 との比較（`compare.py`）と、各実行プロバイダでの速さを計ってから使います。各形がどの実行プロバイダで動くかの表は `native/translate-onnx/README.md` にあります。
- `Reshape` はすべて `allowzero=0` で書き出します（`graphs.clear_reshape_allowzero`）。ONNX Runtime の DirectML の実行プロバイダが `allowzero=1` を断るためです。このグラフの形は 0 にならない大きさでできているので、CPU の結果は変わりません。2026-11-18 より前に作ったフォルダは `allowzero=1` のままで、DirectML では動きません。
- float16 の形は、変換のあとでノードを並べ直してから書きます（`graphs.sort_nodes`）。並べ直す前は、入力の `Cast` が使う側より後ろに置かれて、書き出せませんでした。

### 手元のモデルのフォルダから作る

学習し直した M2M100 や NLLB など、transformers の形のフォルダ（`config.json`、重み、トークナイザのファイル）からも作れます。名前は書き出すフォルダの名前になり、ライセンスはそのまま `manifest.json` に書きます。できたフォルダは、翻訳のカタログの「自分のモデルを追加」で足せます。

```sh
build/translation-onnx/venv/bin/python tools/translation_onnx/export.py my-m2m100 \
    --source <モデルのフォルダ> --family m2m100 --license <ライセンス> --output <出力先> --variant int8
```

### 乱数の小さなモデル

`tiny.py` は、乱数の重みの小さなモデル（NLLB の形、2 層、幅 64、語彙 4400）を `export.py` と同じ道で書き出し、`<出力先>/tiny-nllb-onnx-<形>/` を 4 つの形で作ります。何も取得しません。訳と速さには意味がありませんが、グラフが実行プロバイダで動くかと、CPU と同じ訳の ID になるかを、どの PC でも確かめられます（`native/translate-onnx` の `tests/real.rs` の `a_device_decodes_as_the_cpu_does`）。

```sh
build/translation-onnx/venv/bin/python tools/translation_onnx/tiny.py --output <出力先>
```

## 公開してカタログに載せる

`publish.py` が、`export.py` のフォルダを公開してモデル取得のカタログに載せるまでを受け持ちます。公開は外部への操作です。保守担当者が確かめてから行います。

```sh
python tools/translation_onnx/publish.py stage <フォルダ> --repo <持ち主>/<名前> --out <公開用のフォルダ> [--license-file <ライセンスの文>]
python tools/translation_onnx/publish.py upload <公開用のフォルダ> --repo <持ち主>/<名前>       # HF_TOKEN が要る
python tools/translation_onnx/publish.py catalog <フォルダ> --repo <持ち主>/<名前> --revision <コミット> --write [--notice <文面の名前>]
```

- `stage` は、各ファイルを `manifest.json` と照らし合わせてから写し、モデルカード（`README.md`）を書きます。カードには、元のモデルとその版、ライセンス（変えたものも同じライセンス）、変えたこと、作り方、各ファイルの SHA-256 が入ります。CC-BY-NC-4.0 のモデルには非商用であることも書きます。MIT のモデルはライセンスの文を写しに付ける必要があるので、`--license-file` が要ります。
- `upload` は、`HF_TOKEN` の書き込みのトークンでリポジトリを作り、公開用のフォルダを 1 つのコミットで上げて、そのコミットを表示します。
- `catalog` は、そのコミットのファイルの大きさと SHA-256 を Hugging Face から読み（小さなファイルは取得して計算します）、`manifest.json` と食い違えば止めます。`--write` で `native/ops/data/translation_models.json` に項目を書きます。そのあと `CATALOG_VERSION` を上げます（`native/ops/data/README.md`）。確認の画面にそのモデルだけの文面を出すときは `--notice` に名前を渡します（`catalog.rs` の `TRANSLATION_NOTICES` にある名前。文面は `locales/` の `model_downloads.notice_<名前>`）。
- 2026-11-19 に `kein5/m2m100_418M-onnx-int8` と `kein5/nllb-200-distilled-600M-onnx-int8` を公開しました（`docs/internals/licensing.md` の「公開したモデル（2026-11-19、#687）」）。
- 2026-11-21 に `kein5/nllb-200-distilled-1.3B-onnx-int8` を公開しました（`docs/internals/licensing.md` の「NLLB-200 distilled 1.3Bの公開（2026-11-21）」）。
- 2026-12-03 に `kein5/m2m100_1.2B-onnx-int8` を公開しました（`docs/internals/licensing.md` の「M2M100 1.2Bの公開（2026-12-02）」）。書き出しと確認の結果は下の「M2M100 1.2B の書き出し直し（2026-12-02）」にあります。

## 旧バックエンドの CTranslate2 と比べる

比較には「モデルを作る」で用意したPython環境を使います。CTranslate2とsacrebleuを含む依存の版は `tools/translation_onnx/requirements.txt` にあります。

```sh
cargo build --profile release-lto --manifest-path native/translate-onnx/Cargo.toml
python tools/translation_onnx/compare.py m2m100_418M \
    --onnx <出力先>/m2m100_418M-onnx-int8 \
    --cli target/release-lto/astarot-translate \
    --out <結果>.json
```

CTranslate2 の側は、旧バックエンドが使っていた版のモデルを取得し、ピン留めと照合してから、`translation_translator.py` と同じ手順で翻訳します。比べる対象は、WMT20 の8方向（英語と日本語・中国語・ドイツ語・ロシア語の双方向）で、各方向の先頭 N 文です。結果のファイルには点数と件数だけを書き、文章は書きません。

`--directions en-ja,ja-en` のように指定すると、方向を絞れます。

## 保存のしかたを変えたときの回帰確認

モデルの保存のしかた（重みの置き方や圧縮）を変えたときは、変える前のバンドルと訳文が変わらないことを `regression.py` で確かめます。CTranslate2 は使わず、sacrebleu だけで動きます。

```sh
python tools/translation_onnx/regression.py \
    --cli target/release-lto/astarot-translate \
    --before <変える前のバンドル> --after <変えた後のバンドル> --sentences 100 --out <結果>.json
```

比べる文は `compare.py` と同じ（WMT20 の8方向の先頭 N 文）です。方向ごとに、出力のトークン ID が一致した文の数、それぞれの失敗の数、参照訳に対する BLEU と chrF を書きます。すべての文で ID が一致したときだけ、終了コードが 0 になります。

## 比較の結果（2026-11-15）

結果のファイルは `results/` にあります。モデルは `graphs.py` で書き出したもの（transformers 5.22.1、optimum なし）です。

- 環境：Linux x86_64（Ryzen 9 9900X）の CPU。スレッドは4つで、CTranslate2 の計算型は int8 です。
- CTranslate2 の側は、アプリが固定しているモデルを、アプリと同じ版（ctranslate2 4.8.4、transformers 5.22.1）で動かしました。CTranslate2 側の点数は、どのモデルも前回の比較と完全に同じでした。
- 比べた文は、WMT20 の8方向それぞれの先頭の文です。418M と 600M は各方向 100 文、ほかは 50 文です。
- 方向をいくつかの区切りに分けて並行して走らせ、あとで合わせました（`runs` の欄に記録があります）。
- 比べた ONNX 版は、語彙の行列を1つにまとめる前のものです。まとめた後のモデルは、同じ文のすべてで同じ出力 ID を出すので（下の「取得量の対策」）、この結果は今のモデルにもそのまま当てはまります。

### int8 どうしの比較

| モデル | 文数 | BLEU の差（平均） | chrF の差（平均） | 訳文の完全一致 | 入力 ID の不一致 | 失敗（CT2 / ONNX） |
|---|---|---|---|---|---|---|
| M2M100 418M | 800 | +0.14 | +0.06 | 326 | 0 | 0 / 0 |
| M2M100 1.2B | 400 | +0.35 | +0.23 | 154 | 0 | 0 / 0 |
| NLLB 600M | 800 | -0.06 | -0.11 | 244 | 0 | 1 / 1 |
| NLLB 1.3B | 400 | -0.07 | -0.22 | 171 | 0 | 0 / 1 |
| NLLB 3.3B | 400 | -0.58 | -0.18 | 149 | 0 | 0 / 0 |

差は「ONNX − CT2」で、どちらも参照訳に対して測りました。デコードの不一致（ONNX の出力 ID をアプリのトークナイザで戻した文字列と、ONNX の訳文の違い）は、どのモデルでも 0 です。

- **失敗**は、どれも 256 トークンまでに終了トークンが出なかったものです。アプリが CTranslate2 で失敗として扱う条件と同じです。量子化の方式の違いによって、繰り返しに入る文が変わります。比較では失敗を空の訳文として数えるので、1文で BLEU が数点下がることがあります。NLLB 1.3B の zh→en（-3.32）がその例です。
- **NLLB 3.3B** は、英語へ訳す4方向がすべてマイナスでした（BLEU -1.12〜-1.90）。optimum で書き出した前回も同じ傾向でした。各方向 50 文なのでぶれは大きいですが、回帰がないとまでは確認できていません。
  - 2026-11-20 の追記: 英→日と日→英は、WMT20 の全文で差が見えませんでした（「英語と日本語の確認（2026-11-20）」）。独→英、露→英、中→英は確かめていません。

### float32 どうしの比較（探索の確認）

量子化しない M2M100 418M で、ONNX と CTranslate2（元のモデルを float32 で変換したもの）を比べました。**400 文中 399 文で訳文が完全に一致しました。** 残る1文（de→en）は、float32 の丸めの違いで同点に近い候補が入れ替わったものです。int8 で出る差は、探索ではなく量子化の方式（CTranslate2 の int8 と ONNX Runtime の動的 int8）によるものだと言えます。

### 速度（参考）

| モデル | 方向（30 文） | CT2 | ONNX |
|---|---|---|---|
| M2M100 418M | en→ja | 27.5秒 | 40.5秒 |
| M2M100 418M | ja→en | 10.0秒 | 12.1秒 |
| NLLB 600M | en→ja | 18.3秒 | 20.4秒 |
| NLLB 600M | ja→en | 10.5秒 | 11.0秒 |

- 計測の条件：同じ PC の CPU で、スレッドは4つです。ほかのセッションの処理で平均負荷は 1〜4 ありました。
- ONNX の時間には、コマンドの起動とモデルの読み込みも含みます。
- CPU では、ONNX のほうが 1.05〜1.5 倍遅くなりました。GPU（DirectML）では計っていません。

### モデルの大きさ

| モデル | CT2 版 | ONNX 版（まとめる前） | ONNX 版（今の形） |
|---|---|---|---|
| M2M100 418M | 500 MB | 768 MB | 506 MB |
| M2M100 1.2B | 1,259 MB | 1,527 MB | 1,265 MB |
| NLLB 600M | 647 MB | 1,168 MB | 643 MB |
| NLLB 1.3B | 1,401 MB | 1,927 MB | 1,402 MB |
| NLLB 3.3B | 3,379 MB | 4,429 MB | 3,380 MB |

まとめる前の ONNX 版が大きかったのは、語彙の大きさの行列を3つ持っていたためです（エンコーダの埋め込み、デコーダの埋め込み、出力層）。

- 量子化の前に出力層を埋め込みと共有させると、量子化で整数の行列積にならず、毎ステップ語彙の行列を float に戻すので、3倍ほど遅くなります。そこで `graphs.py` は出力層に専用の重みを持たせ、`check_quantized` がそうなっていないグラフを止めます。
- 量子化した後の3つはバイト単位で同じなので、`vocabulary.data` に1回だけ置きます（「モデルを作る」の節）。これで CT2 版とほぼ同じ大きさになりました。

## 取得量の対策（2026-11-15）

ONNX 版のモデルの取得量を減らす方法を3つ比べました。受け入れの物差しは「対策の前後で訳文が同等であること」で、上の比較と同じ文（418M と 600M は各方向 100 文、ほかは 50 文）で確かめました。

| 方法 | 種類 | M2M100 418M | NLLB 600M | 訳文 | 扱い |
|---|---|---|---|---|---|
| 語彙の行列を1つにまとめる | 可逆 | 768 → 506 MB（-34%） | 1,168 → 643 MB（-45%） | 5モデルの全文（2,800 文）で出力 ID が一致 | **採用** |
| 配布するファイルを zstd -19 で圧縮する | 可逆（転送だけ） | 506 → 416 MB（-18%） | 643 → 480 MB（-25%） | 変わらない | 未実装 |
| 層の重みを 4bit にする | 非可逆 | 506 → 374 MB（-26%） | 643 → 511 MB（-21%） | 一致は 418M で 156/800 文、600M で 97/800 文 | 不採用 |

- **語彙の行列を1つにまとめる**：結果は `results/vocabulary-shared/` にあります（`regression.py` の出力）。1.2B は 1,527 → 1,265 MB、1.3B は 1,927 → 1,402 MB、3.3B は 4,429 → 3,380 MB です。3.3B も外部データのファイルが要らなくなりました。
  - 速度は変わりません（この節の最後の表）。出力層は埋め込みの転置で、ONNX Runtime が読み込むときに定数にするので、行列積は今までどおり整数で計算します。メモリの最大使用量（`astarot-translate` で 1 文訳したときの VmHWM）は、418M で 1.38 GB から 1.12 GB に減りました。
- **zstd -19**：モデル自体は変わりません。ただし、取得する側に展開の処理と、圧縮後のファイルのサイズと SHA-256 の固定が要ります。モデルの配布先と取得カタログを決めるときの選択肢として残します。
- **層の重みを 4bit にする**：418M と 600M で作った一度限りの試作で、道具には入れていません。
  - 設定：エンコーダとデコーダの各層の行列積を、ONNX Runtime の `MatMulNBits`（4bit、32 個ごとのブロック、対称、accuracy level 4）にしました。出力層と埋め込みは int8 のままで、語彙の行列もまとめています。
  - 訳文：int8 と出力が一致した文は 418M で 156/800、600M で 97/800 でした。参照訳に対する BLEU の差は、418M が平均 -0.39（方向ごとに -1.16〜+0.33）、600M が平均 -1.10（-2.63〜+0.10）です。600M では失敗が 1 文から 2 文に増えました。
  - 受け入れの物差し（訳文が同等）を満たさないので、採りません。さらに小さくしたい場合は、この品質の差を受け入れるかどうかの判断が要ります。

### 語彙の行列をまとめる前と後の速度

30 文で測りました。結果は `results/vocabulary-shared/speed/` にあります。

| モデル | 方向 | まとめる前 | まとめた後 |
|---|---|---|---|
| M2M100 418M | en→ja | 42.5秒 | 42.5秒 |
| M2M100 418M | ja→en | 12.0秒 | 11.9秒 |
| NLLB 600M | en→ja | 19.9秒 | 19.7秒 |
| NLLB 600M | ja→en | 10.9秒 | 10.9秒 |

- 同じ PC の CPU で、スレッドは4つです。ほかのセッションの処理で、平均負荷は 2.6〜3.1 ありました。
- 順番の影響を除くため、前と後の順を入れ替えて2回ずつ測り、平均しました。時間にはコマンドの起動とモデルの読み込みも含みます。
- 30 文はすべて同じ出力 ID でした。

## 英語と日本語の確認（2026-11-20）

NLLB の 3 つの大きさを、英→日と日→英で比べた記録です。3.3B の英語へ訳す方向（`docs/records/core-integration.md` の判断 77）を確かめ、1.3B も同じ方法で測りました。結果のファイルは `results/english-japanese/` にあります。ファイルには点数と件数と時間だけを書き、文章は書いていません。

- 比べたもの：ONNX 版（int8）は `astarot-translate` で、CTranslate2 版（int8）は `compare.py` と同じ手順で訳しました。どちらも CPU の 4 スレッドです。
- ONNX 版の 600M は公開したもの（`kein5/nllb-200-distilled-600M-onnx-int8`）です。1.3B と 3.3B は、2026-11-15 に書き出したフォルダです。
- 2026-11-15 のフォルダは、`Reshape` が `allowzero=1` のままです。同じ日に書き出した 600M と公開版の 600M では、英日と日英の 200 文すべてで出力 ID が一致しました（`export-equivalence.json`）。そのため、CPU では今の書き出しと同じ訳になると判断しました。
- 文は WMT20 の全文（英→日 1,000 文、日→英 993 文）です。BLEU は、日本語を文字単位で、英語を 13a で区切ります。訳の失敗は、空の訳として数えます。
- 差の区間は、文を選び直すブートストラップ 1,000 回の 2.5 と 97.5 パーセンタイルです。
- 環境は Linux x86_64、AMD Ryzen 9 9950X3D、ONNX Runtime 1.32.0（PyPI）、ctranslate2 4.9.0、sacrebleu 2.6.0 です。訳の質の計測は、ほかの作業と並べて動かしたので、その時間は記録していません。

### 訳の質（ONNX 版）

| 方向 | 指標 | 600M | 1.3B | 3.3B |
|---|---|---|---|---|
| 英→日 | BLEU | 29.18 | 31.11 | 32.34 |
| 英→日 | chrF | 25.67 | 27.27 | 28.19 |
| 日→英 | BLEU | 12.74 | 15.32 | 16.25 |
| 日→英 | chrF | 38.58 | 41.60 | 42.97 |

| BLEU の差（95% 区間） | 英→日 | 日→英 |
|---|---|---|
| 1.3B − 600M | +1.93（+1.27〜+2.59） | +2.59（+1.92〜+3.28） |
| 3.3B − 1.3B | +1.23（+0.65〜+1.83） | +0.93（+0.30〜+1.59） |
| 3.3B − 600M | +3.16（+2.46〜+3.83） | +3.51（+2.78〜+4.25） |

訳の失敗（256 トークンまでに終了トークンが出なかった文）は、600M が英→日で 1 文と日→英で 3 文、3.3B が日→英で 2 文でした。1.3B は 0 文でした。

### ONNX 版と CTranslate2 版の差（判断 77）

ONNX 版から CTranslate2 版を引いた BLEU の差です。どれも 95% 区間が 0 をまたぎます。2026-11-15 に 50 文で見えた 3.3B の日→英の −1.90 は、再現しませんでした。独→英、露→英、中→英は確かめていません。

| モデル | 英→日 | 日→英 |
|---|---|---|
| 600M | +0.10（−0.27〜+0.47） | +0.29（−0.07〜+0.67） |
| 1.3B | +0.15（−0.21〜+0.48） | +0.07（−0.30〜+0.45） |
| 3.3B | −0.06（−0.43〜+0.32） | −0.09（−0.45〜+0.27） |

### 速さとメモリー

アプリと同じく、1 文ずつ訳しました。モデルは 1.3B、600M、3.3B、3.3B、600M、1.3B の順に読み込み、2 回の値を書いています。平均負荷は 4〜5 で、モデルのファイルはページキャッシュに載っていました。

| | 600M | 1.3B | 3.3B |
|---|---|---|---|
| 取得の大きさ | 643 MB | 1,402 MB | 3,380 MB |
| 読み込み（SHA-256 の照合を含む） | 1.4 秒 | 2.3〜2.6 秒 | 4.6〜5.4 秒 |
| 短い文の英→日（中央値） | 0.14 秒 | 0.26〜0.27 秒 | 0.53 秒 |
| 短い文の日→英（中央値） | 0.19 秒 | 0.31 秒 | 0.73 秒 |
| WMT の先頭 30 文の英→日（中央値、最大） | 0.42 秒、1.8 秒 | 0.78〜0.81 秒、3.1〜3.2 秒 | 1.72〜1.75 秒、7.3 秒 |
| WMT の先頭 30 文の日→英（中央値） | 0.34 秒 | 0.65〜0.67 秒 | 1.43 秒 |
| 出力 1 トークンあたり | 12〜14 ms | 22〜26 ms | 46〜55 ms |
| メモリーの最大（VmHWM。読み込みの間に達する） | 1.48 GiB | 2.65 GiB | 6.34 GiB |
| 訳している間のメモリーの最大（VmRSS を 10 ms ごとに読む） | 1.12 GiB | 2.29 GiB | 5.52 GiB |

- 短い文は、WMT20 の先頭 30 文より後ろで、原文が 6〜16 トークンの文を 30 文選びました。チャットの文に近い長さです。
- メモリーは Linux の値です。アプリの目安（`native/ops/src/downloads/guidance.rs`）は Windows の作業集合で測っていて、600M は 1.39 GiB（Windows 11、Intel Core i7-1255U）です。同じ基準ではありません。
- この PC での値で、ほかの PC での速さを保証するものではありません。

## M2M100 1.2B の書き出し直し（2026-12-02）

M2M100 1.2B の int8 を公開するために、今の `export.py` で書き出し直し、計測に使ったモデルと同じ訳を出すことを確かめた記録です（#565 の決まったこと 4）。結果のファイルは `results/m2m100-1.2B-republish/` にあります。ファイルには点数と件数とメモリだけを書き、文章は書いていません。

2026-11-21 の計測（#565）に使ったのは 2026-11-15 の書き出しで、`Reshape` が `allowzero=1` のままでした。そのフォルダーはこの PC に残っていなかったので、出力 ID を直接は比べていません。

- **書き出し**：元のモデルは、`export.py` が固定している `facebook/m2m100_1.2B`@`7b361841` を取り直しました。transformers の計算との最大の差は 8.1×10⁻⁶ でした（`verified_max_difference`）。`Reshape` はすべて `allowzero=0` です。
- **2026-11-15 の書き出しとの違い**：`vocabulary.data`、`tokenizer.json`、`vocab.json` の SHA-256 は、`results/vocabulary-shared/m2m100_1.2B.json` の記録と一致しました。エンコーダーとデコーダーのグラフのファイルは、`allowzero` などの違いでバイト列が変わりました。
- **計測に使ったモデルとの一致**：WMT20 の全文を今の `astarot-translate` で訳し、2026-11-21 の結果と比べました。英→日（1,000 文）は BLEU 35.17、chrF 30.01、日→英（993 文）は BLEU 14.19、chrF 41.00 で、どちらも小数第 2 位まで同じでした。日→英の 1 文は、256 トークンまでに終了トークンが出ませんでした。
- **2026-11-15 の 50 文の記録との差**：英→日の先頭 50 文は、2026-11-15 の記録が BLEU 33.70、今の書き出しと今の `astarot-translate` が 33.88 でした。2026-11-15 と 2026-11-21 の間に実行部（`native/translate-onnx`）が変わっているので、その影響だと考えています。古い実行部では確かめていません。
- **CTranslate2 との比較**（`compare.py`、8 方向の各 100 文、計 800 文）：ONNX から CTranslate2 を引いた BLEU の差は平均 +0.30（方向ごとに −0.03〜+0.80）、chrF の差は平均 +0.23 でした。訳文の完全一致は 312 文です。入力の ID とデコードの不一致は 0 件、256 トークンまでに終わらなかった文はどちらも 0 文でした。
- **メモリ**：公開用のフォルダーを `astarot-translate` で読み込み、英日と日英の先頭各 30 文に短い文 61 文を足して、1 文ずつ訳しました。2 回の VmHWM は 2,401,570,816 バイトと 2,398,961,664 バイト（約 2.24 GiB）で、読み込みの間に達しました。2026-11-21 の記録（2.30 GiB）より少し小さい値です。アプリの目安（`guidance.rs`）には大きいほうを入れました。短い文は、1.3B のときのトークン数ではなく文字数（英語 20〜70 字、日本語 8〜25 字）で選びました。
- 環境は Linux x86_64、AMD Ryzen 9 9950X3D、CPU の 4 スレッド、ONNX Runtime 1.32.0（PyPI）、ctranslate2 4.9.0、sacrebleu 2.6.0 です。ほかの作業と並べて動かしたので、時間は記録していません。
