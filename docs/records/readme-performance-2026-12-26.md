# Idle memory in the README (2026-12-26)

[日本語版](#readmeに掲載した待機時のメモリ使用量2026-12-26日本語版)

The [README chart](../readmes/images/idle-memory-en.svg) uses the idle results from sections 2, 3.1 and 4 of the December 26, 2026 Windows resource usage report. The report and raw samples are outside this repository. The links below point to the releases we tested.

| App and download | Configuration | Processes | Median working set |
|---|---|---:|---:|
| [ASTAROT 0.10.0](https://github.com/kein5/astarot/releases/tag/v0.10.0) | Rust, native Segal UI without WebView2 | 1 | 113.17 MiB |
| [VRCLT 2.2.2](https://github.com/VRCLT/VRCLT/releases/tag/v2.2.2) | Single native executable | 1 | 141.89 MiB |
| [TTS Voice Wizard 1.8.0.2](https://github.com/VRCWizard/TTS-Voice-Wizard/releases/tag/v1.8.0.2) | .NET 6, Windows Forms | 1 | 167.28 MiB |
| [Kikitan Translator 2.0.2](https://github.com/YusufOzmen01/kikitan-translator/releases/tag/v2.0.2) | .NET 9, Photino with WebView2 | 7 | 578.65 MiB |
| [VRCTextboxSTT 2.1.5](https://github.com/unsignedcat/VRCTextboxSTT/releases/tag/v2.1.5) | Python 3.12, Tkinter, faster-whisper small (CUDA float16) | 2 | 652.29 MiB |
| [VRCT 4.0.0](https://github.com/misyaguziya/VRCT/releases/tag/v4.0.0) ([VRCT_cuda.zip](https://huggingface.co/ms-software/VRCT/tree/v4.0.0)) | Tauri with WebView2 and a Rust sidecar | 9 | 678.77 MiB |

We tested one PC running Windows 11 Home Insider Preview (build 26320) with an Intel Core i7-1255U, 32 GB of RAM and an NVIDIA GeForce RTX 3060 Ti (8 GB).

After initialization and any automatic model loading, we waited 10 to 15 seconds. Once a second for 60 seconds, we summed the PowerShell `Get-Process` value `WorkingSet64` across the app and its child processes, including WebView2 processes for the app's profile. We excluded the measurement script and took the median of the 60 totals in MiB.

A shared page can count toward more than one process. VRCTextboxSTT automatically loaded its speech recognition model at startup and kept it in memory. These results describe idle use on this PC only.

---

# READMEに掲載した待機時のメモリ使用量（2026-12-26）（日本語版）

[READMEのグラフ](../readmes/images/idle-memory-ja.svg)には、2026年12月26日にWindowsで実施したリソース使用量の比較計測報告書の第2節、第3.1節、第4節を使いました。報告書と生データはリポジトリの外にあります。表のリンク先は計測に使った版の配布元です。

| アプリと配布元 | 構成 | プロセス数 | ワーキングセットの中央値 |
|---|---|---:|---:|
| [ASTAROT 0.10.0](https://github.com/kein5/astarot/releases/tag/v0.10.0) | Rust、WebView2を使わないSegalのネイティブUI | 1 | 113.17 MiB |
| [VRCLT 2.2.2](https://github.com/VRCLT/VRCLT/releases/tag/v2.2.2) | 単一のネイティブ実行ファイル | 1 | 141.89 MiB |
| [TTS Voice Wizard 1.8.0.2](https://github.com/VRCWizard/TTS-Voice-Wizard/releases/tag/v1.8.0.2) | .NET 6, Windows Forms | 1 | 167.28 MiB |
| [Kikitan Translator 2.0.2](https://github.com/YusufOzmen01/kikitan-translator/releases/tag/v2.0.2) | .NET 9、Photino（WebView2） | 7 | 578.65 MiB |
| [VRCTextboxSTT 2.1.5](https://github.com/unsignedcat/VRCTextboxSTT/releases/tag/v2.1.5) | Python 3.12, Tkinter, faster-whisper small (CUDA float16) | 2 | 652.29 MiB |
| [VRCT 4.0.0](https://github.com/misyaguziya/VRCT/releases/tag/v4.0.0) ([VRCT_cuda.zip](https://huggingface.co/ms-software/VRCT/tree/v4.0.0)) | Tauri（WebView2）とRustのサイドカー | 9 | 678.77 MiB |

計測にはWindows 11 Home Insider Preview（ビルド26320）のPCを1台使いました。CPUはIntel Core i7-1255U、メモリは32 GB、GPUはNVIDIA GeForce RTX 3060 Ti（8 GB）です。

初期化とモデルの自動読み込みが終わってから10〜15秒待ちました。PowerShellの `Get-Process` でアプリ本体と子プロセスの `WorkingSet64` を1秒ごとに合計しました。各アプリのプロファイルを使うWebView2のプロセスも含め、計測スクリプトは除きました。表の値は60回分の合計値の中央値です。

複数のプロセスが共有するメモリは重複して数えることがあります。VRCTextboxSTTは起動時に音声認識モデルを自動で読み込み、待機中もメモリに保持していました。結果はこのPCで各アプリが待機していたときのものです。
