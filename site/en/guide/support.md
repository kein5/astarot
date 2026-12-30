# Platform support

This page lists the systems ASTAROT 0.12.0 supports.

Each version in the tables identifies the build tested. A check on an older version does not verify 0.12.0.

Passing automated tests does not mean a feature has been seen working on a real PC. This page keeps the level of support apart from how it was checked, and says "not verified" wherever there is no record. Memory, GPU and disk space are on [System requirements](requirements).

For 0.12.0, startup on a physical Windows PC, headset behavior and live audio processing remain unverified.

## Reading the tables

Levels of support:

| Level | Meaning |
|---|---|
| Supported | We ship a build for it and fix bugs found on it |
| Best effort | Expected to work, but not checked, or checked only in part. Reports are welcome; a fix is not promised |
| Not supported | No build is shipped for it |

How it was checked:

| Check | Meaning |
|---|---|
| CI | Automated tests on GitHub's servers. No real audio devices, GPU, VRChat or headset |
| Real PC | Run on a real PC, with a written record. The version is given |
| Not verified | No record from either |

0.5.0 rebuilt what runs inside the app. Checks made on versions before 0.5 are marked "before 0.5" and are not counted for 0.5.

## Systems and packages

For [0.12.0](https://github.com/kein5/astarot/releases/tag/v0.12.0), the Windows installer is `ASTAROT-0.12.0-windows-x64-setup.exe` and the ZIP archive is `ASTAROT-0.12.0-windows-x64.zip`.

| System | Package | Level | CI | Real PC |
|---|---|---|---|---|
| Windows 11 (x64) | Installer (0.7–0.10: `ASTAROT_setup.exe`) | Supported | Contents checked. Install, update and rollback tested with a small stand-in payload | 0.5.1: update from 0.5.0 and start after the update. A fresh install is not verified |
| Windows 11 (x64) | ZIP (0.7–0.10: `ASTAROT.zip`) | Supported | Contents checked | 0.5.1: unpacked and started |
| Windows 11 (x64) | CUDA ZIP (releases up to 0.5 only) | Ended with 0.5 | None | Since 0.5.0 it holds the same files as the ZIP. 0.6.0 no longer makes it; every PC uses the ZIP or the installer above |
| Windows 10 (x64) | The installer and the ZIP | Best effort | None | Not verified |
| Ubuntu 24.04, Debian 13 (x64) | deb | Supported | Installed on a clean system: the libraries resolve, the bundled speech engine starts, removal leaves nothing. The window is not opened | Not verified |
| Fedora 44 (x64) | rpm | Supported | Same as the deb | Not verified |
| Linux (x64, glibc 2.39 or later) | AppImage | Supported | On a virtual X11 display on Ubuntu 24.04, started by extraction: startup and drawing the main window. Starting through FUSE is not tested | 0.5.2: start through FUSE and by extraction, drawing, the settings screen and shutdown (CachyOS, KDE Plasma on Wayland) |
| Linux (x64, glibc 2.39 or later) | tar.gz | Best effort | On a virtual X11 display on Ubuntu 24.04, from a read-only location: startup and drawing the main window | 0.11.0: desktop checks on CachyOS in virtual Wayland sessions (see below) |
| Other Linux (x64) | deb, rpm, AppImage, tar.gz | Best effort | None | Not verified |
| ARM64 on Windows or Linux | None | Not supported | None | None |
| macOS | None | Not supported | None | None |

Windows records that give the OS version come from Windows 11 Insider Preview builds (build 26320 for 0.5.1). The 0.6.0–0.8.0 Windows records do not give the OS version. The generally released Windows 11 has not been checked.

## Linux desktops

| Desktop | Real PC | Notes |
|---|---|---|
| KDE Plasma (Wayland) | 0.11.0: KWin 6.8.4 displayed VRM 0.x and 1.0 using layer shell. 0.5.2: AppImage startup, drawing and settings | Screen sharing and hotkeys worked in the same virtual session as the avatars |
| GNOME (Wayland) | 0.11.0: Mutter 51.2 displayed both VRM formats through XWayland. GNOME Shell 51.2 handled screen sharing and hotkeys in a separate session | Without XWayland or layer shell the avatar cannot appear. Using these features together in a logged-in GNOME session is unverified |
| Other desktops | Not verified | Where the tray cannot be shown, closing the main window quits the app |
| X11 session | Not verified | CI runs on a virtual X11 display with no window manager |

On both desktops, the 0.11.0 tar.gz ran in virtual sessions on CachyOS. The Talk AI screen picker captured a monitor or a window. Cancelling started no capture.

The checks did not send images to a service.

The desktop caption overlay runs under X11, XWayland or Wayland with layer shell.

## What you need

| System | Needs |
|---|---|
| Windows | A virtual cable to send your voice to VRChat ([Windows audio route](windows-audio)). NVIDIA driver 580 or later for RVC and local translation on an NVIDIA GPU (CUDA). AMD and Intel GPUs through DirectML (built-in DirectML for in-app VOICEVOX; the downloaded "ONNX Runtime · DirectML" runtime for RVC and local translation) |
| Linux | glibc 2.39 or later, PipeWire and a Wayland or X11 display. The Vulkan loader and a driver for GPU calculation. An NVIDIA GPU with driver 580 or later for RVC and local translation on the GPU. FUSE for the AppImage (or `APPIMAGE_EXTRACT_AND_RUN=1`). Linux 6.9 or later and WirePlumber 0.5 for the audio route the app manages ([Linux audio route](linux-audio)) |

## Features

The Windows and Linux columns show what has been checked on a real PC. Both builds ship nearly the same features: GPU work through DirectML is Windows only, and the virtual microphone the app manages is Linux only.

| Feature | Windows | Linux | Checked in CI |
|---|---|---|---|
| Start, main screen, settings | 0.8.0: first-run setup, "Update channel" on "Updater", tray menu stop/mute and focus handling. Package and OS version not recorded on 0.8.0 (0.5.1 checked with installer and ZIP) | 0.5.2: start, main screen and settings of the AppImage. 0.9.0 not verified on a Linux PC | Linux tar.gz and AppImage startup and drawing, UI unit tests |
| Microphone input, speaker output | 0.7.0: Mic input with a Steam Frame headset's microphone. Mic input's level meter with a cloud ASR engine is not verified | Not verified | Tests without devices only |
| Virtual microphone | Not verified on 0.5–0.9. The app cannot create one, so install a virtual cable | Not verified on 0.5–0.9. Before 0.5, the voice reached VRChat's microphone. The app creates the virtual microphone with PipeWire | Linux: the audio helpers on a test PipeWire. Windows: none |
| Translation | Not verified. From 0.6.0, local translation models (M2M100, NLLB-200) can be downloaded in the app | Not verified. Same as Windows | Tests without devices or network only |
| Speech recognition (ASR) and realtime captions | 0.7.0: Listening on a second server with its own model, switches starting/stopping ASR servers, and first-run setup downloading both models | 0.8.0: bundled speech.cpp 0.11.4 Vulkan build. Full captions in the app not verified since 0.5 (checked before 0.5) | Tests without models only |
| Text to speech (TTS) | 0.8.0: setting up in-app VOICEVOX and reading aloud on CPU and DirectML GPU, and bundled speech servers stopping on GPU. Reading aloud with speech.cpp in the app not verified since 0.5 (checked before 0.5) | Not verified since 0.5 (checked before 0.5). In-app VOICEVOX on Linux (CPU) not verified | Tests without models only |
| Voice changer (RVC) | Not verified since 0.5 (checked before 0.5) | Not verified since 0.5 (checked before 0.5) | Tests without models only |
| Talk AI and proxy conversation | 0.8.0: the Talk AI's pill during a conversation. Real Gemini Live, vLLM-Omni screen sharing, the VRM avatar window and proxy conversation in VRChat are not verified | 0.11.0: opening the Talk AI and proxy settings did not start a connection. VRM display and local screen capture worked. Live services and proxy conversation in VRChat remain unverified | Tests with stand-in Realtime, Live and OpenAI-compatible servers |
| Saved phrases and avatar parameter link | Not verified on a real PC (avatar link in VRChat not verified) | Not verified | Core and OSC adapter tests |
| Chat reading (OCR) | 0.5.1: reading a fixed area of a test window. Detecting chat bubbles in real VRChat is not verified | Not verified since 0.5. The VRChat window is read through XWayland. Chat reading cannot use the Wayland screen picker that Talk AI uses | Tests without models only |
| Sending messages to VRChat (OSC) | 0.6.0-beta.1: used with real VRChat without a Windows Firewall prompt | Not verified | Tests without devices, and an integration test with a stand-in OSC receiver (both systems) |
| Desktop log | Not verified on 0.12.0 | Not verified on 0.12.0 | Open "Log" in the sidebar and select a row to check the text and timing |
| Launcher on your wrist in VR | Not verified with a real headset | Not verified with a real headset | Tests with a mock SteamVR, from a controller to the app core and back |
| VR captions and earlier VR controls | 0.7.0 and 0.8.0: captions, wrist launcher, and "Inputs and outputs", "VR settings" and "Routes" (including "Switch all routes" and "Volume") windows in a Steam Frame headset | Not verified. Before 0.5, checked only with a stand-in for SteamVR | Tests with a mock SteamVR |
| Desktop caption overlay | Not verified since 0.5. Before 0.5, shown on top of VRChat | Not verified | Linux X11 window test |
| Hotkeys | Not verified since 0.5. Checked before 0.5 with keys sent by a program | 0.11.0: on KDE and GNOME, all four Talk AI shortcuts worked with another app in front. Permissions survived an app restart and a simulated login | UI hotkey tests |
| In-app update | 0.5.1: updating the installer version from 0.5.0 | AppImage not verified. deb and rpm update through the package manager | Windows installer update and rollback with a small stand-in payload |

How you update depends on the package. You can update the installer version, a writable AppImage and a replaceable tar.gz folder from inside the app. The ZIP and a read-only AppImage only tell you a new version is out. The deb and rpm do not check for updates ([Install](install#updates)).

## Reporting a problem

On [Issues](https://github.com/kein5/astarot/issues), give your OS and its version, the package and the ASTAROT version. On Linux, also give the distribution, the desktop and whether it is Wayland or X11. A report that ASTAROT works on a system marked "not verified" also helps us update these tables.

## GPU report

Reports on whether speech and speech recognition run on GPUs the developers do not have, AMD GPUs above all, are wanted. From 0.6.0 the app measures this itself and helps you report it.

1. Download a speech model and a speech recognition model first ([Getting models](models)).
2. In Settings → "Advanced" → "GPU report", press "Run the check". It runs one short fixed sentence on the CPU and on each GPU. It can take a few minutes, and it does not use the microphone, the speakers or VRChat.
3. When it ends, the results by device and all of the text that would be sent are shown. Read it, then press "Report on GitHub" to open the report form with the text filled in. Sending needs a GitHub account.

The result holds only the app and OS versions, the CPU and GPU names, the amount of memory, the GPU driver versions, the model names, and the times and differences measured. It holds no user name, no file location, and no text spoken or heard. The app sends nothing: you see all of it before you choose whether to send it.

The records behind this page are listed in the developer page [platform verification records](https://github.com/kein5/astarot/blob/main/docs/internals/platform-verification.md).
