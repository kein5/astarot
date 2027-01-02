<h1><a id="astarot"></a>
<!-- draw-readme:hero -->
<picture><source media="(min-width: 481px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-narrow-dark.svg"><img src="assets/readme/hero-narrow-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 480px), (min-width: 668px) and (max-width: 767px), (min-width: 932px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-compact-dark.svg"><img src="assets/readme/hero-compact-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 667px), (min-width: 768px) and (max-width: 931px), (min-width: 1266px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-mid-dark.svg"><img src="assets/readme/hero-mid-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 1265px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-dark.svg"><img src="assets/readme/hero-light.svg" align="absbottom" alt="ASTAROT — Speech, Translation, Accessibility, Revoicing &amp; OCR Toolkit. Node graph pipeline connecting audio and text inputs through ASR, translation and OCR to captions, TTS, RVC and extensible plugins."></picture>
<!-- /draw-readme -->
</h1>

<p align="center">
  <strong>Connect speech recognition, translation, captions and text to speech in a node graph. Extend it with plugins.</strong>
</p>

<p align="center">
  <strong><a href="https://github.com/kein5/astarot/releases/latest">Download</a></strong> &nbsp; · &nbsp; <a href="#getting-started">Get started</a> &nbsp; · &nbsp; <a href="https://kein5.github.io/astarot/en/guide/tasks">User guide</a> &nbsp; · &nbsp; <a href="docs/readmes/README.ja.md">日本語</a>
</p>

<p align="center">
  <a href="https://github.com/kein5/astarot/releases/latest"><img alt="Latest stable release" src="https://img.shields.io/github/v/release/kein5/astarot?label=release"></a>
  <a href="https://kein5.github.io/astarot/en/guide/requirements"><img alt="Platforms: Windows and Linux" src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux-764ABA"></a>
  <a href="/LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-261633"></a>
  <a href="https://github.com/kein5/astarot/actions/workflows/voice-tests.yml?query=branch%3Amain"><img alt="Tests on Linux and Windows (main)" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/voice-tests.yml?branch=main&event=push&label=tests"></a>
  <a href="https://discord.gg/2kd3MSTnbE"><img alt="Discord server" src="https://img.shields.io/badge/discord-join-5865F2?logo=discord&logoColor=white"></a>
</p>

<p align="center">
  <a href="#features">Features</a> &nbsp; · &nbsp; <a href="#status-and-downloads">Status and downloads</a> &nbsp; · &nbsp; <a href="#performance">Performance</a> &nbsp; · &nbsp; <a href="#privacy-and-models">Privacy and models</a> &nbsp; · &nbsp; <a href="#development">Development</a>
</p>

ASTAROT (formerly VRCT-VOX) is a desktop app that composes speech recognition (ASR), translation, text to speech (TTS), voice conversion (RVC) and chat reading (OCR) as a node graph you can extend with plugins. Its main use today is voice chat in VRChat, with local on-device models on Windows and Linux.

ASTAROT is based on [VRCT](https://github.com/misyaguziya/VRCT) and maintained by [kein5](https://github.com/kein5). **It is not an official VRCT release and is not endorsed by the VRCT authors or VRChat.**

<p align="center">
  <img src="site/public/screenshots/en/main.webp" width="100%" alt="ASTAROT’s default workflow showing how input, translation and output nodes connect">
</p>

## Getting started

1. Check the [system requirements](https://kein5.github.io/astarot/en/guide/requirements) and [download ASTAROT](https://github.com/kein5/astarot/releases/latest) for Windows or Linux.
2. Follow the [installation guide](https://kein5.github.io/astarot/en/guide/install). Open ASTAROT and choose your language, where you use the app and which features you want.
3. To send a translation, follow [First setup](https://kein5.github.io/astarot/en/guide/first-setup) to prepare a translation model and enable OSC in VRChat. In ASTAROT, turn on "Send message to VRChat" under Settings → "VRChat". A new installation leaves it off.
4. Choose your languages under Settings → "Translation". Open "Default workflow" in the sidebar and select "Edit a copy". Turn on "VRC chat", review the confirmation and turn off any inputs you do not need.

   <img src="docs/readmes/images/translation-en.webp" width="440" alt="Your language and Target language under Settings → Translation">

5. Select "Save workflow" and turn on the copy in the sidebar. This starts any enabled microphone input.
6. Open the control panel from the tray menu, turn on "Translation" and send a short message. Check the result in "Log" in the sidebar.

## Features

### Workflows on the desktop and in VR

The main window shows a node graph. Start with a template and connect the cards. For example, you can connect typed chat and transcribed speech to the same translation node. Save the workflow and turn it on in the sidebar. In SteamVR, use the [launcher on your wrist](https://kein5.github.io/astarot/en/features/vr) to switch between saved workflows or read the log.

A [plugin](https://kein5.github.io/astarot/en/guide/privacy) can process text, supply inputs or events, add actions or run audio workers in a workflow. Register only programs you trust. They run with your permissions and can access files and the network.

<p>
<!-- draw-readme:workflow -->
<picture><source media="(min-width: 481px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/workflow-narrow-dark.svg"><img src="assets/readme/workflow-narrow-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 480px), (min-width: 668px) and (max-width: 767px), (min-width: 932px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/workflow-compact-dark.svg"><img src="assets/readme/workflow-compact-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 667px), (min-width: 768px) and (max-width: 931px), (min-width: 1266px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/workflow-mid-dark.svg"><img src="assets/readme/workflow-mid-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 1265px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/workflow-dark.svg"><img src="assets/readme/workflow-light.svg" align="absbottom" alt="ASTAROT default workflow diagram. From you to others: Microphone through speech.cpp ASR and Text input merge into Translation, outputting to VRChat chat (OSC and log) and TTS into Virtual mic; Microphone also routes through RVC Voice changer into Virtual mic. From others to you: Speaker audio through speech.cpp ASR and Chat reading (OCR) merge into Translation and Caption overlay (VR and Desktop). Plugins can extend text, inputs, events, actions and audio workers."></picture>
<!-- /draw-readme -->
</p>

### Live captions and translated speech

The bundled speech.cpp ASR servers transcribe what you say into your microphone and what other players say.

[speech.cpp](https://github.com/nyosegawa/speech.cpp) reads your chat input and confirmed translations aloud through a virtual microphone in VRChat. It uses Irodori-TTS for Japanese and Qwen3-TTS for other languages. You control voice output and OSC chat text separately. For example, you can keep speaking in your own voice while ASTAROT sends the translation as speech and text.

### Voice conversion with RVC

Use RVC to change how your voice sounds through the microphone. On Windows and Linux, ASTAROT shows the runtime's license and size before downloading it.

For CUDA, you need an NVIDIA GeForce GTX 16 series or RTX 20 series GPU or newer and driver 580 or later. Since 0.6.0, you can also use DirectML on Windows with a DirectX 12 GPU. CPU conversion adds more delay and needs a CPU fast enough to process live audio.

ASTAROT dropped Seed-VC in 0.5.0. If you saved Seed-VC as your setting, the app switches it to RVC.

<p>
<!-- draw-readme:voice-routes -->
<picture><source media="(min-width: 481px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/voice-routes-narrow-dark.svg"><img src="assets/readme/voice-routes-narrow-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 480px), (min-width: 668px) and (max-width: 767px), (min-width: 932px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/voice-routes-compact-dark.svg"><img src="assets/readme/voice-routes-compact-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 667px), (min-width: 768px) and (max-width: 931px), (min-width: 1266px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/voice-routes-mid-dark.svg"><img src="assets/readme/voice-routes-mid-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 1265px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/voice-routes-dark.svg"><img src="assets/readme/voice-routes-light.svg" align="absbottom" alt="Independent voice and text outputs in ASTAROT. Each path switches on or off separately: Text or translation to OSC chat text in VRChat chatbox; Text or translation through TTS (speech.cpp with Irodori-TTS or Qwen3-TTS, or VOICEVOX) to Virtual microphone with optional monitor; and Your microphone through Voice changer (RVC on CUDA, DirectML or CPU) to Virtual microphone."></picture>
<!-- /draw-readme -->
</p>

### Local translation with TranslateGemma

Add your own TranslateGemma GGUF file to translate on your PC. Before adding the file, check the box to confirm the Gemma terms of use. ASTAROT uses the Vulkan build of the llama.cpp server for translation and downloads it only with your consent.

### Talk AI

Turn on "Talk AI" under Settings → "Experimental". Open Settings → "Talk AI" to choose a service and review where answers will play. A conversation sends microphone audio to that service after you agree. Screen sharing requires separate consent and is unavailable on Windows.

<details><summary>Voice engines, model downloads and Linux support</summary>

- **VOICEVOX inside the app, and engines you install.** To read Japanese aloud with VOICEVOX CORE, choose Settings → Text to speech (TTS) → "VOICEVOX (in the app)". Once you accept the terms, ASTAROT downloads the runtime and voice packs from the official VOICEVOX releases on GitHub.

  Under "External servers and engines", you can also connect to VOICEVOX, AivisSpeech, SHAREVOX or COEIROINK running on your PC. Credit each voice as its terms require.
- **Hear yourself.** Optionally play the same speech on your own speakers or headphones.
- **Bundled servers.** The speech.cpp servers start automatically when you turn on a workflow that uses them or turn on the corresponding switches on the control panel.
- **Model downloads.** You can download fixed versions of Irodori-TTS, Qwen3-TTS and RVC models from Hugging Face. Hugging Face also provides M2M100 and NLLB-200 for translation. For speech recognition, you can download any model that speech.cpp supports, including Qwen3-ASR, ReazonSpeech and Haas-ja.

  ASTAROT suggests standard or lighter models based on your GPU and VRAM. These suggestions do not guarantee that a model will run. Before each download, the app shows the license and size and asks for your consent.

  After downloading a file, ASTAROT checks its size and SHA-256. It applies the model automatically when all of the following conditions hold.

  - The app is idle.
  - You have no unsaved changes to the path.
  - The saved path stayed the same throughout the download.
  - For speech recognition models, Mic input has no model selected yet.

  If ASTAROT skips applying the model, it will not try again automatically. To apply it yourself, open the model card and choose "Use this model". If Mic input already has a speech recognition model, choose "Use this model" to select the input.
- **Linux desktop.** Global shortcuts work on X11 and through the GlobalShortcuts portal on Wayland. With PipeWire, ASTAROT manages a virtual microphone and lets you select a microphone. The AppImage supports Japanese input with fcitx/Mozc or ibus.

  In Voice Typing Mode, you can paste into X11/XWayland windows.

RVC also needs its runtime, HuBERT and RMVPE. The [voice changer guide](https://kein5.github.io/astarot/en/features/voice-conversion) explains how to set them up. To send the audio to VRChat, see the audio route for [Windows](https://kein5.github.io/astarot/en/guide/windows-audio) or [Linux](https://kein5.github.io/astarot/en/guide/linux-audio).

</details>

## Status and downloads

<a href="https://github.com/kein5/astarot/releases"><img alt="Downloads from GitHub Releases" src="https://img.shields.io/github/downloads/kein5/astarot/total?label=downloads"></a>

Download the latest release from **[GitHub Releases](https://github.com/kein5/astarot/releases/latest)**. The release badge above shows the version number. ASTAROT has its own version history starting at 0.1.0, separate from upstream VRCT 3.x.

| Platform | Package | Updates |
| --- | --- | --- |
| Windows | Installer | ASTAROT verifies the update signature before installing. |
| Windows | ZIP | ASTAROT notifies you when an update is available. |
| Linux | AppImage | ASTAROT can replace the AppImage if its folder is writable. Otherwise, download the new file manually. |
| Linux | tar.gz | ASTAROT can install updates if it can replace the unpacked folder. |
| Linux | deb, rpm | Use your package manager. |

Linux packages target x64 and support CPU and Vulkan. Versions before 0.5 were tested with real models on CachyOS (KDE Plasma Wayland).

On Windows, we offer the same installer and zip for all PCs. The 0.5 releases also offer a CUDA zip with identical files. Versions before 0.5 were tested with real models on Windows 11 ([record](/docs/records/windows-voice-report.md)). Windows packages lack a code signature, so SmartScreen warns you on first launch.

**[Platform support](https://kein5.github.io/astarot/en/guide/support)** lists the checks for each package and feature in the current version. It shows which checks ran in CI and which ran on a real PC.

`SHA256SUMS-*` lists the checksums for the packages. The separate `.zip.sha256` file on the release page contains the checksum of the Windows ZIP. These checksums are not signatures.

We plan to offer an AUR package but have not submitted it yet.

The **[Code signing policy](https://kein5.github.io/astarot/en/guide/code-signing)** lists the release files submitted for signing and explains who approves each signing.

### Known limitations

- Chat reading (OCR) requires models that are not bundled. Go to Settings → Chat reading (OCR) → Recognition models and accept the terms to download them.

  On Linux, run VRChat under X11 or XWayland. Chat reading cannot capture native Wayland windows.
- We tested Linux builds only on KDE Plasma (Wayland). We have not verified headset chat reading or the wrist launcher on Linux with a real headset.
- The Google, Bing and Papago web translators are unavailable (see License).

## Code signing policy

Current Windows releases are unsigned. If SignPath Foundation approves our new application, we will submit only Windows releases that GitHub Actions builds automatically in this repository.

Free code signing provided by SignPath.io, certificate by SignPath Foundation

- Committers and reviewers: kein5 (maintainer)
- Approvers: kein5 (repository owner)

ASTAROT can check for updates at startup. See [Privacy](https://kein5.github.io/astarot/en/guide/privacy) for the data each service receives and the permissions plugins have.

## Documentation

- [日本語のREADME](docs/readmes/README.ja.md)
- [Text to speech (TTS)](https://kein5.github.io/astarot/en/features/tts)
- [Troubleshooting](https://kein5.github.io/astarot/en/guide/troubleshooting)
- [Accessibility: help with hearing, speaking and reading, and known limits](/ACCESSIBILITY.md)
- [Model downloads and GPU/VRAM guidance](https://kein5.github.io/astarot/en/guide/models)
- [Original VRCT documentation](https://misyaguziya.github.io/VRCT-Docs/). It covers the upstream app, not the ASTAROT voice features.

## Performance

### Speech recognition and translation on Windows

See [the December 13, 2026 measurements](docs/records/readme-performance-2026-12-13.md#speech-recognition-and-translation-on-windows) for speech recognition and Japanese-to-English translation times on Windows 11.

### Idle memory on Windows

On December 26, 2026, we measured six idle apps on one Windows 11 PC with a Core i7-1255U, 32 GB of RAM and a GeForce RTX 3060 Ti. ASTAROT 0.10.0 had the smallest median working set at 113.17 MiB.

<p>
<!-- draw-readme:idle-memory -->
<picture><source media="(min-width: 481px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/idle-memory-narrow-dark.svg"><img src="assets/readme/idle-memory-narrow-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 480px), (min-width: 668px) and (max-width: 767px), (min-width: 932px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/idle-memory-compact-dark.svg"><img src="assets/readme/idle-memory-compact-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 667px), (min-width: 768px) and (max-width: 931px), (min-width: 1266px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/idle-memory-mid-dark.svg"><img src="assets/readme/idle-memory-mid-light.svg" width="100%" align="absbottom" alt=""></picture><picture><source media="(max-width: 1265px)" srcset="assets/readme/hide.svg" width="0" height="0"><source media="(prefers-color-scheme: dark)" srcset="assets/readme/idle-memory-dark.svg"><img src="assets/readme/idle-memory-light.svg" align="absbottom" alt="Median idle working set on Windows (Dec 26, 2026) · ASTAROT 0.10.0: 113.17 MiB · VRCLT 2.2.2: 141.89 MiB · TTS Voice Wizard 1.8.0.2: 167.28 MiB · Kikitan Translator 2.0.2: 578.65 MiB · VRCTextboxSTT 2.1.5: 652.29 MiB · VRCT 4.0.0: 678.77 MiB"></picture>
<!-- /draw-readme -->
</p>

We counted each app and its child processes. VRCTextboxSTT loads a speech recognition model at startup and keeps it in memory while idle. See [the app versions and measurement method](docs/records/readme-performance-2026-12-26.md).

### UI prototypes on Linux

We [compared CPUI and Tauri versions of the same settings screen](docs/records/ui-base-prototypes-2026-12-05.md) when choosing a framework for ASTAROT. ASTAROT uses CPUI for its native interface.

The [measurement record](docs/records/readme-performance-2026-12-13.md#ui-prototypes-on-linux) lists the time to first frame, idle memory use and test conditions for all eight prototypes.

### Caption delivery in VRChat

For the November 2026 test of eight apps, see [issue #558](https://github.com/kein5/astarot/issues/558). It records the time from the end of speech to caption delivery in VRChat on a Surface Laptop 5 with an external RTX 3060 Ti.

## Names and storage

Since 0.7.0, the executable, packages and release files have used the ASTAROT name.

- Executable: `astarot` (`astarot.exe` on Windows)
- deb and rpm package: `astarot`
- 0.12.0 release files: `ASTAROT-0.12.0-windows-x64.zip`, `ASTAROT-0.12.0-windows-x64-setup.exe` and `ASTAROT-0.12.0-linux-x64-release.*`
- Application ID: `io.github.kein5.astarot`

Through 0.6.x, the names were `vrct-vox`, `VRCT-VOX` and `io.github.kein5.vrct-vox`. We included copies of the release files under the old names throughout 0.7.x and stopped in 0.8.0.

When you update on Windows, the installer replaces `vrct-vox.exe` and moves the installation from `%LOCALAPPDATA%\VRCT-VOX` to `%LOCALAPPDATA%\ASTAROT`. For deb and rpm, the `astarot` package replaces `vrct-vox`.

Since 0.6.0, ASTAROT has stored its settings and data on Linux in two `astarot` directories, `~/.config/astarot` and `~/.local/share/astarot`. The first time you run 0.6.0 or later, the app moves the `vrct-vox` directories from 0.5.x to these locations. It leaves links under the old names. See [names and identifiers](/docs/internals/project-rename.md).

## Privacy and models

ASTAROT sends no usage data until you choose "Send" in the one-time notice, or turn on "Send usage data" in Settings → Advanced. Once enabled, ASTAROT reports two kinds of events to its own server until you turn "Send usage data" off.

- App startup, once a day.
- The fixed code for each error, once a day per code.

Each event includes the app version, OS and OS version, display language and hardware details (CPU, memory, GPUs and their driver versions). Choose "See what gets sent" to see the exact contents.

Usage data never includes conversation text or audio, audio device names or user names. ASTAROT never uses upstream VRCT's Aptabase telemetry, even if an old key file is present.

Turning off usage data does not take every feature offline. The translation and speech services you choose still receive the text or audio you send them. See [privacy](/site/en/guide/privacy.md).

ASTAROT ships without models. You can supply your own TTS, ASR and RVC models or ask the app to download them. Packages contain no OCR weights.

Forks may not distribute the upstream chat-bubble detector in their releases. We removed it from the repository in 0.2.0. Commits through 0.1.0 still contain it under its own [terms](https://github.com/kein5/astarot/blob/250cec9681752c2f897d9a15a38e647c38561842/src-python/models/ocr/onnx/LICENSE.en.txt), so do not package an entire old checkout.

We use the Mia2026 voice only for local testing and never distribute it. The bundled speech.cpp binaries carry their own notices. Each model has its own license.

## Contributing

Use **[Issues](https://github.com/kein5/astarot/issues)** to report bugs or ask questions. Include your OS, ASTAROT version, steps to reproduce the issue and redacted logs. Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md). Do not send ASTAROT support requests to the VRCT maintainers.

## Development

Use [mise](https://mise.jdx.dev/) to set up your development environment. Run `mise install` to get the versions of Node, Rust, Python, uv and Cocogitto pinned in `mise.toml`. The command `mise tasks` lists the available tasks.

1. Check your environment with `mise run doctor`.
2. Install the headless check dependencies with `mise run setup:headless`.
3. Fetch the Rust dependencies for the offline text checks with `mise run setup:rust`.
4. Run the developer-tool, text and lint checks with `mise run check`.

The [developer guide](docs/development.md) covers voice, UI, Rust, and repository checks and Cocogitto. See [CONTRIBUTING.md](CONTRIBUTING.md) for branches, commit messages and pull requests.

[CHANGELOG.md](CHANGELOG.md) lists changes in each stable release since 0.2.0. See [GitHub Releases](https://github.com/kein5/astarot/releases) for the full history.

- [Build and CI guide](/docs/readme_build.md)
- [Linux build pipeline](/docs/internals/linux-build-pipeline.md) and [AppImage](/docs/internals/appimage.md)
- [Release candidate and draft workflow](docs/internals/release-candidates.md)
- [Voice licenses and distribution boundaries](/docs/internals/licensing.md)

## Tech Stack

[![Rust](https://img.shields.io/badge/-Rust-261633?style=flat-square)](https://github.com/rust-lang/rust) [![CPUI](https://img.shields.io/badge/-CPUI-261633?style=flat-square)](https://github.com/DEEIX-AI/cpui) [![Segal](https://img.shields.io/badge/-Segal-261633?style=flat-square)](https://github.com/kein5/segal) [![speech.cpp](https://img.shields.io/badge/-speech.cpp-261633?style=flat-square)](https://github.com/nyosegawa/speech.cpp) [![llama.cpp](https://img.shields.io/badge/-llama.cpp-261633?style=flat-square)](https://github.com/ggml-org/llama.cpp) [![ONNX Runtime](https://img.shields.io/badge/-ONNX%20Runtime-261633?style=flat-square)](https://onnxruntime.ai/)

<details><summary>Development tools and Rust versions</summary>

<p align="center">
  <a href="/native/app/Cargo.toml"><img alt="rust edition of the app" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fnative%2Fapp%2FCargo.toml&query=%24.package.edition&label=rust%20edition&color=blue"></a>
  <a href="/mise.toml"><img alt="rust toolchain pinned in mise.toml" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fmise.toml&query=%24.tools.rust.version&label=rust%20toolchain&color=blue"></a>
</p>

[![mise](https://img.shields.io/badge/-mise-2b2b2b?style=flat-square)](https://github.com/jdx/mise) [![uv](https://img.shields.io/badge/-uv-2b2b2b?style=flat-square)](https://github.com/astral-sh/uv) [![python](https://img.shields.io/badge/-python-2b2b2b?style=flat-square)](https://github.com/python/cpython) [![biome](https://img.shields.io/badge/-biome-2b2b2b?style=flat-square)](https://github.com/biomejs/biome) [![clippy](https://img.shields.io/badge/-clippy-2b2b2b?style=flat-square)](https://github.com/rust-lang/rust-clippy) [![cocogitto](https://img.shields.io/badge/-cocogitto-2b2b2b?style=flat-square)](https://github.com/cocogitto/cocogitto) [![hk](https://img.shields.io/badge/-hk-2b2b2b?style=flat-square)](https://github.com/jdx/hk) [![cargo-nextest](https://img.shields.io/badge/-cargo--nextest-2b2b2b?style=flat-square)](https://github.com/nextest-rs/nextest) [![cargo-llvm-cov](https://img.shields.io/badge/-cargo--llvm--cov-2b2b2b?style=flat-square)](https://github.com/taiki-e/cargo-llvm-cov) [![cargo-mutants](https://img.shields.io/badge/-cargo--mutants-2b2b2b?style=flat-square)](https://github.com/sourcefrog/cargo-mutants) [![github actions](https://img.shields.io/badge/-github%20actions-2b2b2b?style=flat-square)](https://github.com/features/actions) [![actionlint](https://img.shields.io/badge/-actionlint-2b2b2b?style=flat-square)](https://github.com/rhysd/actionlint) [![zizmor](https://img.shields.io/badge/-zizmor-2b2b2b?style=flat-square)](https://github.com/zizmorcore/zizmor) [![cargo-deny](https://img.shields.io/badge/-cargo--deny-2b2b2b?style=flat-square)](https://github.com/EmbarkStudios/cargo-deny) [![gitleaks](https://img.shields.io/badge/-gitleaks-2b2b2b?style=flat-square)](https://github.com/gitleaks/gitleaks) [![osv-scanner](https://img.shields.io/badge/-osv--scanner-2b2b2b?style=flat-square)](https://github.com/google/osv-scanner) [![lychee](https://img.shields.io/badge/-lychee-2b2b2b?style=flat-square)](https://github.com/lycheeverse/lychee)

</details>

<details><summary>Builds, test coverage and code quality</summary>

<!-- Badges read their values from GitHub (Actions, Releases, the repository, the `badges` branch
     published by publish-badges.yml, or docs/testing/badges/ for milestone measurements) or from
     SonarCloud (code quality and maintainability) and OpenSSF Scorecard (published by scorecard.yml),
     except License, Platform, Discord and Conventional Commits: License and Platform follow LICENSE and
     the release files, Discord links to the permanent invite, and Conventional Commits names the commit
     message rules in CONTRIBUTING.md. Keep docs/readmes/README.ja.md the same.
     E2E tests (docs/testing/badges/tests-e2e.json) are omitted until their initial measurement is
     recorded (see docs/testing/overview.md).
     The unit and integration test JSON on the `badges` branch (tests-unit.json, tests-integration.json)
     is still published but not shown, because it overlaps the tests shield. -->
<p align="center">
  <a href="https://github.com/kein5/astarot/actions/workflows/build-linux.yml?query=event%3Aworkflow_dispatch"><img alt="linux build of the latest release candidate" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/build-linux.yml?event=workflow_dispatch&label=linux%20build"></a>
  <a href="https://github.com/kein5/astarot/actions/workflows/release.yml?query=event%3Aworkflow_dispatch"><img alt="windows build of the latest release candidate" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/release.yml?event=workflow_dispatch&label=windows%20build"></a>
  <a href="https://github.com/kein5/astarot/actions/workflows/github-code-scanning/codeql"><img alt="codeql analysis (main)" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/github-code-scanning%2Fcodeql?branch=main&label=codeql"></a>
</p>

<p align="center">
  <a href="/docs/testing/overview.md"><img alt="rust coverage (main)" src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fbadges%2Fcoverage-rust.json"></a>
  <a href="/docs/testing/overview.md"><img alt="rust mutation score for the fixed core files" src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fdocs%2Ftesting%2Fbadges%2Fmutation-rust.json"></a>
</p>

<p align="center">
  <a href="https://sonarcloud.io/project/overview?id=kein5_astarot"><img alt="Code quality (SonarCloud)" src="https://sonarcloud.io/api/project_badges/measure?project=kein5_astarot&metric=alert_status"></a>
  <a href="https://sonarcloud.io/project/overview?id=kein5_astarot"><img alt="Maintainability (SonarCloud)" src="https://sonarcloud.io/api/project_badges/measure?project=kein5_astarot&metric=sqale_rating"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/kein5/astarot"><img alt="OpenSSF Scorecard" src="https://api.scorecard.dev/projects/github.com/kein5/astarot/badge"></a>
</p>

<p align="center">
  <a href="https://www.conventionalcommits.org/en/v1.0.0/"><img alt="Conventional Commits 1.0.0" src="https://img.shields.io/badge/conventional%20commits-1.0.0-fe5196?logo=conventionalcommits"></a>
</p>

</details>

## License and acknowledgements

ASTAROT is under the [MIT License](/LICENSE), and the original VRCT copyright and attribution are retained. External engines and model weights have their own terms.

[NOTICE](/NOTICE.md#lgpl-and-gpl-components-in-vrct-vox-builds) lists the LGPL and GPL components bundled through 0.4.x, including the Seed-VC integration. It gives their sources and explains how to replace them.

We exclude PyAV because its wheels bundle the GPL x264/x265 encoders. We also exclude `translator_engines` because its license covers only official VRCT releases. Without it, the Google, Bing and Papago web translators are unavailable.

Our thanks go to the VRCT team, including **みしゃ / misyaguziya** (main development), **しいな / Shiina_12siy** (UI/UX and localization), **レラ / soumt-r** (technical advice), **どね / done_vrc** (logo), and [all VRCT contributors](https://github.com/misyaguziya/VRCT/graphs/contributors). ASTAROT builds on their work.

ASTAROT no longer tracks upstream VRCT. Nothing is sent upstream without the repository owner's explicit decision ([policy](/docs/internals/publication-and-upstream.md)).

VRChat and its associated properties are trademarks or registered trademarks of VRChat Inc. ASTAROT is not affiliated with VRChat Inc.

<p align="center">
  <a href="#astarot"><img src="docs/brand/astarot/icon-64.png" width="36" alt="Back to top"></a>
</p>
