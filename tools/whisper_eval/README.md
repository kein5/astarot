# Evaluation tools for speech recognition (formerly the Whisper evaluation tools)

[日本語版](#音声認識の評価ツール旧-whisper-評価ツール日本語版)

These tools make a reproducible evaluation set for speech recognition from the audio and transcripts of Common Voice Japanese, and calculate the CER. They do not measure time.

They were first made to evaluate local Whisper. Local Whisper was removed in #288, and local speech recognition now runs on speech.cpp alone. Making the evaluation set and calculating the CER do not depend on the engine, so they can be used as they are. The old integration test that used Google's speech recognition was removed in 0.6.0. speech.cpp is outside the scope of these tools.

## Approach

- The audio of Common Voice is not in the repository. Unpack it locally
- Choose utterances with a fixed seed from `path`, `sentence` and `client_id` in `validated.tsv`
- Choose short, medium and long sentences evenly, from three or more speakers
- Convert everything to 16 kHz, mono, 16-bit PCM WAV
- Mix white noise and environmental sound into the clean audio with a fixed seed, at SNRs of 10 dB and 20 dB
- `metadata.csv` records the input for each utterance, and `manifest.json` records the source and the conditions
- The tools convert audio and make noise, but do not download speech recognition models

Get the Japanese dataset of Common Voice from Mozilla's data catalog after checking its license and version there. Record the version you got in `--dataset-version`.

## What you need

- The Python environment for developing ASTAROT (`voice-test`)
- `numpy` (among the dependencies in `pyproject.toml`)
- The unpacked data of Common Voice Japanese
- `ffmpeg`, to convert MP3. It is not needed when the input is 16 kHz, mono, 16-bit PCM WAV
- For `--environment-noise`, a WAV of environmental sound that you have permission to use, or audio that can be converted to one

## Making the evaluation set

Run this from the root of the repository.

```powershell
python -m tools.whisper_eval.prepare_common_voice `
  --input-dir .\tmp\commonvoice-ja `
  --tsv validated.tsv `
  --output-dir .\tmp\whisper_eval\dataset `
  --environment-noise .\tmp\noise\environment.wav `
  --count 150 `
  --seed 20260911 `
  --dataset-version <common-voice-version>
```

It makes these files:

```text
tmp/whisper_eval/dataset/
  clean/cv_0001.wav
  white_snr10/cv_0001.wav
  white_snr20/cv_0001.wav
  environment_snr10/cv_0001.wav
  environment_snr20/cv_0001.wav
  metadata.csv
  manifest.json
```

`manifest.json` records the SHA-256 of the original audio and the environmental sound, the license, the version of the dataset, the audio format, the noise conditions, the chosen utterances with their transcripts, and the total length of the clean audio. A count of 100 to 200 utterances does not guarantee 20 to 30 minutes of audio. Check `total_clean_duration_seconds`, and change the number of utterances or the conditions if needed.

## Checking the transcription feature of VRCT end to end

Up to 0.5, `run_vrct_transcription_test.py` split the prepared audio with the Python backend's `VadRecognizerAdapter`, put it in the queue of `AudioTranscriber` and checked that the recognized text was stored. The engine was Google's speech recognition. Google's speech recognition was dropped in #288, and this tool was removed with the backend in 0.6.0 (#285). `native/core/tests/transcription.rs` and other tests now check the transcription path of the core.

## Kept apart from the evaluation of VAD on real microphones

These tools evaluate ASR with a public dataset. To find how many utterances VAD misses, record separately with two or more real microphones, then mark the start and end time of each utterance on the waveform. The recordings are not kept in Git. This repository has no annotation format or script for that evaluation.

---

# 音声認識の評価ツール（旧 Whisper 評価ツール）（日本語版）

Common Voice日本語の音声と正解テキストから、再現可能な音声認識の評価セットを作成し、
CERを計算するためのツールです。時間は計りません。

もとはローカルWhisperの評価用に作りました。ローカルWhisperは #288 で削除し、ローカルの
音声認識は speech.cpp に一本化しました。評価セットの作成とCERの計算はエンジンに依らないので
そのまま使えます。Google音声認識を使う旧統合試験は0.6.0で削除しました。
speech.cppはこのツールの対象外です。

## 方針

- Common Voiceの音声本体はリポジトリに含めず、ローカルに展開する
- `validated.tsv` の `path` / `sentence` / `client_id` を使って、seed固定で発話を選ぶ
- 短文・中程度・長文を均等に選び、3人以上の話者を含める
- 16kHz・モノラル・16-bit PCM WAVへ統一する
- クリーン音声に、固定seedのホワイトノイズ／環境音をSNR 10dB・20dBで重ねる
- `metadata.csv` は発話ごとの入力、`manifest.json` は取得元と生成条件を記録する
- 音声の変換・雑音生成はこのツールで行うが、音声認識のモデルはダウンロードしない

Common Voiceの日本語データセットは、Mozillaのデータカタログでライセンスとバージョンを確認して取得してください。
取得時のバージョンを `--dataset-version` に記録します。

## 必要なもの

- ASTAROTの開発用Python環境（`voice-test`）
- `numpy`（`pyproject.toml`の依存に含まれる）
- Common Voice日本語の展開済みデータ
- MP3を変換する場合は `ffmpeg`。16kHz・モノラル・16-bit PCM WAVを入力する場合は不要
- `--environment-noise` 用の利用許諾済み環境音WAVまたは変換可能な音声

## 評価セットの作成

リポジトリルートから実行します。

```powershell
python -m tools.whisper_eval.prepare_common_voice `
  --input-dir .\tmp\commonvoice-ja `
  --tsv validated.tsv `
  --output-dir .\tmp\whisper_eval\dataset `
  --environment-noise .\tmp\noise\environment.wav `
  --count 150 `
  --seed 20260911 `
  --dataset-version <common-voice-version>
```

生成物:

```text
tmp/whisper_eval/dataset/
  clean/cv_0001.wav
  white_snr10/cv_0001.wav
  white_snr20/cv_0001.wav
  environment_snr10/cv_0001.wav
  environment_snr20/cv_0001.wav
  metadata.csv
  manifest.json
```

`manifest.json` には、元音声と環境音のSHA-256、ライセンス、データセットバージョン、
音声形式、雑音条件、選択した発話と正解テキスト、クリーン音声の合計時間を記録します。
100〜200発話という件数だけでは20〜30分になることを保証できないため、
`total_clean_duration_seconds` を確認して必要なら発話数や選定条件を調整します。

## VRCT文字起こし機能の統合確認

0.5までは、準備した音声をPythonのバックエンドの `VadRecognizerAdapter` で区切り、`AudioTranscriber` のキューへ入れて認識結果が格納されるまでを確かめる `run_vrct_transcription_test.py` がありました。エンジンはGoogleの音声認識でした。Googleの音声認識は #288 で外し、この道具は0.6.0でバックエンドと一緒に消しました（#285）。中核の文字起こしの経路は `native/core/tests/transcription.rs` などが確かめます。

## 実機VAD評価との分離

このツールは公開データセットを使ったASR評価用です。VADの取りこぼし率は、別途2種類以上の
実機マイクで録音し、録音後に波形から発話開始・終了時刻をアノテーションして評価します。
実機音声はGitで管理しません。その評価のためのアノテーション形式やスクリプトは、このリポジトリにはありません。
