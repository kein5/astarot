# Usage presets review design (2026-11-30)

[日本語版](#用途別プリセットの見直し設計2026-11-30日本語版)

Status: decided on 2026-11-30 (option (a) for each of `★1` to `★7`, recorded on PR #1568) and implemented through #1591, #1602, #1638, #1652 and #1656.
Base commit: `astarot/develop` at `87541d4a9f5d5490de14918d820133d543e8c7df`.
Placement: Placed under `docs/design/information-architecture/` alongside [README.md](README.md) (`#554`), where usage presets were originally designed (Q-09 to Q-15), because presets govern app-wide progressive disclosure across the main window, settings menu, settings pages and first-run setup rather than a single voice-stack runtime component.
Related: Issue #554, Issue #557, Issue #1107, Issue #1509 (U-12), Issue #1512 (U-02), Issue #1539 (U-26), PR #1255, PR #1453, PR #1454, PR #1497, PR #1555, [ADR-011](../../adr/adr-011-astarot-brand-and-multimodal-accessibility.md), [cross-cutting.md](../../spec/cross-cutting.md), [data-and-persistence.md](../../spec/data-and-persistence.md), [ACCESSIBILITY.md](../../../ACCESSIBILITY.md), [PRODUCT.md](../../../PRODUCT.md), [DESIGN.md](../../../DESIGN.md).

## 1. Purpose and scope

ASTAROT's usage presets were added in `#554` (Stage 4 of [README.md](README.md)) to narrow the main screen's switches and the Settings menu to the features a user needs. Their names and groupings were explicitly marked provisional until users tried them (Q-14 in `#554`). After real-world use and the 2026-11-29 usability walkthrough (`#1509`, `#1512`, `#1539`), three problems stand out: new users are never asked what they use the app for (U-02), the default `"basic"` preset still exposes overwhelming settings content (U-12) and the current preset list overlaps in purpose while ignoring the difference between desktop use and VR use.

The maintainer asked to review the preset set around concrete usage directions: people who do not speak (mute / nonverbal users), voice-changer users, translation, accessibility, desktop use and VR use, and to determine what the right set should be from evidence in the codebase. This document audits the preset implementation as of 2026-11-30, derives candidate presets directly from the actual settings inventory, resolves the mix of purposes and platforms, defines lossless migration and first-run integration, and lists open maintainer decisions (`★1` to `★7`) without implementing any code changes.

All product safety guarantees in [PRODUCT.md](../../../PRODUCT.md) remain binding: no preset change may turn on a microphone, download a model, send a message or alter an audio route on its own. Prior decisions from PR #1255 and PR #1555 stand unless explicitly reopened in `★7`.

## 2. Audit of usage presets (as of 2026-11-30)

### 2.1 Current preset table, switches and settings pages

All preset definitions live in one UI table, `USAGE_PRESETS` in `src-ui/logics/configs/usagePresets.ts`, paired with the allowed ID list `USAGE_PRESET_IDS` in `native/core/src/config/schema.rs` and the strings under `config_page.usage_presets` in `locales/en.yml` and `locales/ja.yml`.

ASTAROT has 6 main switches (`MAIN_SWITCHES`: `translation`, `transcription_send`, `transcription_receive`, `ocr`, `tts`, `rvc`) and 16 settings pages (`SETTINGS_MENU_TABS` in `src-ui/logics/configs/settingsMenu.ts`: 15 regular pages plus `saved_phrases`, which exists only while `EXPERIMENTAL_FEATURES.saved_phrases` is on via `FEATURE_TABS`). Eight pages belong to `ALWAYS_SHOWN_TABS` and appear in every preset: `appearance`, `hotkeys`, `updater`, `advanced_settings`, `experimental_features`, `about_vrct`, `talk_ai` and `saved_phrases` (when enabled).

| ID | English label and description | Japanese label and description | Main switches shown | Preset tabs shown (plus 7 regular always-shown tabs) | Visible regular tabs |
|---|---|---|---|---|---|
| `basic` (new install default) | Basic: "Your voice, recognized and translated, to the captions and the chatbox" | 基本: 「自分の声を認識して翻訳し、字幕とチャットボックスに出す」 | `translation`, `transcription_send`, `transcription_receive` (3) | `translation`, `transcription`, `vrchat`, `vr`, `device` (5) | 12 / 15 |
| `nonverbal` | Nonverbal: "Talk in text without speaking; read others' voices and chat" | 無言勢向け: 「声を出さずに文字で話す。相手の声やチャットを読む」 | `translation`, `transcription_receive`, `tts`, `ocr` (4) | `translation`, `transcription`, `vrchat`, `vr`, `tts`, `ocr` (6) | 13 / 15 |
| `multilingual` | Multilingual conversation: "Talk by voice with people of several languages" | 多言語会話向け: 「いくつもの言語の相手と、声で会話する」 | `translation`, `transcription_send`, `transcription_receive`, `tts` (4) | `translation`, `transcription`, `vrchat`, `vr`, `tts` (5) | 12 / 15 |
| `voice_changer` | Voice changer (RVC): "Talk in a changed voice, with or without translation" | RVC向け: 「自分の声を変えて話す。翻訳は使っても使わなくてもよい」 | `rvc`, `translation`, `transcription_send` (3) | `rvc`, `device`, `vrchat`, `translation` (4) | 11 / 15 |
| `all` (upgrade default) | Everything: "Every feature and page" | すべて表示: 「すべての機能とページを出す」 | All 6 switches | All preset tabs (8) | 15 / 15 |

Zero setting defaults flip when any preset is selected or changed. Every feature toggle (`ENABLE_TRANSLATION`, `ENABLE_TRANSCRIPTION_SEND`, `ENABLE_TRANSCRIPTION_RECEIVE`, `ENABLE_OCR_CAPTURE`, TTS, RVC), overlay switch (`OVERLAY_SMALL_LOG`, `OVERLAY_LARGE_LOG`, `OVERLAY_DESKTOP`, `OVERLAY_VR_PANEL`), theme, font size, audio device and model path keeps its single static default in `native/core/src/config/schema.rs`.

### 2.2 Complete code map of every preset consumer

Searching the entire repository (`src-ui/` and `native/`) confirms that only 4 UI surfaces read `USAGE_PRESETS`:

1. **Core storage and validation** (`native/core/src/config/schema.rs`, `persistence.rs`, `typed.rs`, `controller/routes.rs`): validates `USAGE_PRESETS` against `USAGE_PRESET_IDS`, strips unknown IDs (rejecting an empty result), collapses any list containing `"all"` to `["all"]` (`#1107`), saves immediately on `/set/data/usage_presets` and reads via `/get/data/usage_presets`. New installs default to `["basic"]`; upgrades from a saved `config.json` without `USAGE_PRESETS` migrate to `["all"]` (`Config::migrate_usage_presets`).
2. **Settings menu filtering** (`src-ui/views/app/config_page/sidebar_section/SidebarSection.tsx` + `settingsMenu.ts`): filters `SETTINGS_MENU_GROUPS` via `visibleMenuGroups` and `isTabShown(picked, tab, selected)`. Groups with zero visible tabs are omitted. The active tab (`selected`) stays visible even if hidden by the preset.
3. **Main-window switch filtering** (`src-ui/views/app/main_page/sidebar_section/main_function_switch/MainFunctionSwitch.tsx`): filters the 6 switches via `isSwitchShown(picked, switch_id, active || pending || leads.includes(id))`. Any switch that is on, changing or highlighted after setup stays visible. Hidden switches are placed under an unpersisted "Other features (N)" (`ほかの機能（N）`) disclosure button.
4. **First-run setup ASR source hint** (`src-ui/views/app/_app_controllers/FirstRunSetupController.tsx` + `src-ui/logics/setup/firstRunSetup.ts`): calls `setupSources(currentUsagePresets.data)` to check whether `transcription_send` and `transcription_receive` are shown (`#1308` `★2`). This is the **only** non-visibility effect of presets in the codebase: when only one speech input is in scope (for example `nonverbal` has `{ mic: false, speaker: true }` and `voice_changer` has `{ mic: true, speaker: false }`), setup recommends a single language-detecting ASR model instead of downloading a second model for Listening, and adjusts the missing-model wording. It still does not mutate any setting automatically, and it does not hide the Translation or TTS sections or skip the microphone check in `Findings`.

Every other part of the application ignores `USAGE_PRESETS`:

- **Inside every settings page** (`SettingBox.tsx` and all 16 page components): zero references to `useUsagePresets()`. Every tab renders its entire interior unchanged regardless of preset.
- **Settings search** (`useConfigSearch.ts`): indexes every available page (`VALID_TABS` plus `TALK_AI_PARTS`) regardless of preset; jumping to a hidden page shows that page temporarily in the sidebar.
- **Tray, control panel, hexagram overlay, hotkeys and VR UI** (`src-tauri/src/companion.rs`, `CompanionPanel`, `CompanionHandle`, `GlobalHotKeyController`, `VrSettingsWindow.tsx`): all 6 switches and all bound hotkeys remain operable regardless of preset.
- **Top bar Quick settings** (`RightSideComponents.tsx`): always displays Always on top, VRC mic mute sync and the VR Subtitle overlay toggle regardless of preset.

### 2.3 Lifecycle: who picks a preset, when and what changing it does

- **First run**: Nobody asks the user to pick a preset. A new install starts silently on `["basic"]`. First-run setup (`FirstRunSetupController.tsx`) does not open automatically (`#935`), and even when opened from the empty-state card it offers no UI language or preset choice.
- **Changing later**: The only control is `UsagePresetSelector.tsx` at the top of the Settings sidebar, collapsed behind a button labeled `Used for: Basic` (`用途：基本`). Specific presets are multi-select checkboxes (union of switches and tabs); `"all"` is mutually exclusive with specific presets (`#1107`); the last remaining checked item cannot be unchecked.
- **Effect on customized settings**: Changing presets is strictly non-destructive. No feature turns on or off, no audio device, route, API key, overlay setting or model path is reset or modified, and any active switch stays in sight on the main screen. Any customized setting on a hidden page keeps working in the background and stays reachable via settings search or `"all"`.

### 2.4 Known usability complaints and audit-discovered gaps

Three complaints from the 2026-11-29 usability walkthrough directly touch presets:

| ID / Issue | Finding | Cause in the 2026-11-30 codebase |
|---|---|---|
| U-12 (`#1509`) | Even on `"basic"`, Settings feels overloaded with unrelated items. | `"basic"` still shows 12 of 15 regular tabs (including `advanced_settings`, `experimental_features` and `talk_ai`), and presets do not filter inside pages: `Translation` lists 11 external/local API providers plus the local catalog and LLM privacy note; `Speech recognition (ASR)` renders over 100 elements including cloud API folds, filters, timing and dictionary. |
| U-02 (`#1512`) | First-run setup does not open on its own and never asks for UI language or uses. | `FirstRunSetupController.tsx` waits for the user to press "Open setup" on the empty-state card (`#935`), and `UsagePresetSelector` exists only inside Settings. New users hit the English UI and full settings before tailoring the app. |
| U-26 (`#1539`, PR `#1255`, PR `#1555`) | On `"basic"`, the "Voice and reading" (`声と読み取り`) group contains only `Talk AI`. | `tts`, `rvc` and `ocr` are hidden on `"basic"`, `saved_phrases` is experimental (off), and `talk_ai` is in `ALWAYS_SHOWN_TABS` inside `voice_and_reading`. On 2026-11-30 (PR `#1555`), the maintainer decided `(a)` to keep `talk_ai` in "Voice and reading" per PR `#1255`. |

In addition, the audit found 4 structural inconsistencies in the current `USAGE_PRESETS` table:

1. **Switch without its settings page**: `voice_changer` shows the `transcription_send` main switch, yet omits `transcription` from its `tabs` list.
2. **Listening without audio-device settings**: `nonverbal` and `multilingual` show `transcription_receive` (and `multilingual` also shows `transcription_send`), yet both omit `device` from `tabs`. Speaker loopback selection and sensitivity thresholds live on `device`, not on `tts`.
3. **Weak separation between `basic` and `multilingual`**: `basic` already describes voice translation ("Your voice, recognized and translated"), differing from `multilingual` by only 1 switch (`tts`) and 2 tabs (`device` vs `tts`). Users cannot tell which one to pick for translation.
4. **Platform mismatch**: `basic`, `nonverbal` and `multilingual` expose full SteamVR overlay controls (`vr`) to desktop-only users, while `voice_changer` hides `vr` even when the user plays in VR.

## 3. Purpose-based preset redesign

### 3.1 Resolving the purpose-vs-platform mix (two orthogonal axes)

The maintainer's candidate directions mix two independent questions: **where** the user runs ASTAROT (Desktop vs VR) and **what** the user wants ASTAROT to do (mute/nonverbal, voice changer, translation, accessibility). In VRChat, these combine freely: a user can be in VR **and** using a voice changer **and** translating, or on Desktop **and** mute **and** using captions.

Putting platforms and purposes into a single flat list creates two failures:

- A single-select flat list would need at least 8 to 12 combinations to cover real pairings (for example VR translation, Desktop translation, VR mute, Desktop mute, VR voice changer, VR voice changer + translation), defeating the goal of simplicity.
- A flat multi-select tag list mixing platforms with purposes lets a user accidentally pick zero platforms (making caption visibility ambiguous) or treat platform tags as feature tags.

The design resolves this with **two orthogonal axes**:

```mermaid
flowchart LR
  subgraph E["Axis 1: Environment (single choice)"]
    E1["VR"]
    E2["Desktop"]
    E3["VR and desktop"]
  end
  subgraph P["Axis 2: Purpose (multi-select union, or Everything)"]
    P1["Translation"]
    P2["Silent / text and TTS"]
    P3["Voice changer (RVC)"]
    P4["Captions and reading support"]
    P5["Everything (mutually exclusive)"]
  end
  E --> R["Effective view:<br/>main switches + settings pages +<br/>page-interior sections + setup plan"]
  P --> R
```

- **Axis 1 — Environment (single choice: `vr`, `desktop` or `both`)** controls platform-specific surfaces: VR overlays (`OVERLAY_SMALL_LOG`, `OVERLAY_LARGE_LOG`, 3D editor, `SteamVrAutoLaunch`, `VOICE_TYPING_MODE`, VR UI pointer, Quick settings VR overlay toggle) vs Desktop overlays and controls (`DesktopCaptionOverlay`, `IO_FLOW_OVERLAY_SETTINGS`, `TrayCompanion` hexagram section, Always on top). Shared surfaces (`VRChat` chatbox/OSC, `Device`, `Appearance` display/theme, `Hotkeys`) work in both environments.
- **Axis 2 — Purpose (multi-select union, plus mutually exclusive `all`)** controls communication capabilities (switches, feature tabs, purpose-specific page sections and first-run model recommendations).

### 3.2 Deriving each candidate preset from the codebase settings inventory

Every candidate direction named by the maintainer maps directly onto concrete controls in the codebase:

#### 3.2.1 Mute / nonverbal users (`nonverbal`)

- **Core workflow**: Type in the main composer or Quick Chat (or experimental Saved phrases) → send to VRChat chatbox and/or speak via Text to speech (TTS) through a virtual microphone; follow others via Listening (`transcription_receive`) and Chat reading (`ocr`). Own-voice speech recognition (`transcription_send`) is not needed.
- **Main switches**: `tts`, `transcription_receive`, `ocr` (3 switches). `transcription_send` stays hidden (unless active). Translation (`translation`) is **not** forced on Japanese-only mute users; users who also translate combine `nonverbal` + `translation`.
- **Settings tabs**: `tts`, `ocr`, `transcription`, `vrchat`, `device`, `vr` (captions), plus always-shown pages. Including `device` fixes the audit gap where speaker loopback selection for Listening was hidden.
- **Page interiors**:
  - `Device`: speaker loopback and voice route stay in sight; microphone device and mic sensitivity fold or hide unless `transcription_send` or `voice_changer` is also picked (or customized).
  - `Speech recognition (ASR)`: Listening model and speaker timing stay in sight; mic model, mic word filter and mic timing hide unless `transcription_send` is in scope.
  - `Hotkeys`: Stop speech, Mute and Quick Chat (`open_quick_chat`) are emphasized (Quick Chat is central for mute users).
- **First-run setup effect**: `setupSources` returns `{ mic: false, speaker: true }` (recommends a single language-detecting Listening model, skips the missing-microphone warning in `Findings`), pre-selects the recommended TTS model for the UI language instead of defaulting to `SKIP` (still requiring GPU check and explicit consent), and surfaces the Windows virtual microphone guide.

#### 3.2.2 Voice changer users (`voice_changer`)

- **Core workflow**: Speak through own microphone → RVC real-time conversion → virtual microphone to VRChat.
- **Main switches**: `rvc` (1 switch). Unlike the 2026-11-30 `voice_changer` preset, `translation` and `transcription_send` do **not** ride along automatically. A user who wants voice changing in one language gets a clean single-purpose setup; a user who wants voice changing **and** translation or captions checks `translation` (or `accessibility`) alongside `voice_changer`, and a user who wants translated TTS routed through RVC (ADR-007) checks `nonverbal` or `translation` alongside `voice_changer`.
- **Settings tabs**: `rvc`, `device`, plus always-shown pages (`appearance`, `hotkeys`, etc.). This eliminates the audit bug where `transcription_send` was shown without the `transcription` tab. (Note: `vrchat` is omitted when `voice_changer` is picked alone because `VRC_MIC_MUTE_SYNC` pauses microphone ASR, not RVC, and RVC sends audio over the virtual cable rather than OSC chatbox.)
- **Page interiors**:
  - `Device`: microphone input and audio route stay in sight; speaker loopback hides unless a listening purpose is also picked.
  - `RVC`: model choice, runtime/model downloads and worker settings stay in sight; `Advanced` keeps `RVC_BLOCK_MS` reachable via search or `"all"`.
- **First-run setup effect**: Skips forcing ASR and translation model downloads by default; checks microphone and Windows virtual microphone cable, and offers a direct pointer to Settings → Voice changer (RVC) for runtime/model setup.

#### 3.2.3 Translation (`translation`)

- **Core workflow**: Speak into own microphone (`transcription_send`) and hear others (`transcription_receive`), translate both ways (`translation`), send to VRChat chatbox (`vrchat`) and read live captions (VR and/or desktop according to Axis 1).
- **Main switches**: `translation`, `transcription_send`, `transcription_receive` (3 switches). Replaces both old `basic` and old `multilingual` as the clear translation purpose.
- **Why `tts` is not bundled into `translation` by default**: On `speech.cpp`, local TTS requires a GPU and a virtual microphone cable (`FirstRunSetupController.tsx` already defaults TTS to `SKIP`). Bundling `tts` into the base translation preset forces virtual-mic warnings and 40+ rows of TTS configuration onto users who only want chatbox and caption translation. Users who want translated speech read aloud combine `translation` + `nonverbal` (or enable TTS from "Other features"), unless the maintainer chooses option `(c)` in `★3` to keep a separate spoken-translation preset.
- **Settings tabs**: `translation`, `transcription`, `vrchat`, `vr` (captions), `device`, plus always-shown pages.
- **Page interiors (U-12 relief)**:
  - `Translation`: shows the engine selector and the active system (local CTranslate2 model and compute device by default); collapses the 11 external API and local LLM provider forms plus custom catalog behind a single folded "Add an API or local LLM" section (while keeping any provider that already has a saved key or is selected expanded).
  - `Speech recognition (ASR)`: shows the engine selector and the active system (bundled `speech.cpp` models by default); collapses cloud API providers behind one folded "Use a cloud API" section and keeps filters, timing and realtime server details inside `More settings`.
- **First-run setup effect**: `setupSources` returns `{ mic: true, speaker: true }`; checks microphone, VRChat/OSC, local ASR models (plus Listening model when needed) and default local translation model.

#### 3.2.4 Accessibility (`accessibility`): honest inventory check

Before deciding whether `accessibility` belongs in the preset list, here is the complete inventory of accessibility-relevant settings that **exist in the codebase as of 2026-11-30** (`ACCESSIBILITY.md`, `Appearance.tsx`, `Vr.tsx`, `DesktopCaptionOverlay.tsx`, `themes.ts`, `Hotkeys.tsx`, `Ocr.tsx`):

| Accessibility area | What exists in the app today | What does NOT exist yet (known gaps) |
|---|---|---|
| Hearing | Listening (`transcription_receive`), Mic (`transcription_send`), speaker diarization with 4 color-coded voices (`themes.ts`, `caption_overlay.rs`), desktop captions (`OVERLAY_DESKTOP`, `font_size` 16 to 72 px, `opacity` 0 to 100%, `display_duration` 1 to 60 s, top/bottom or Ctrl+drag), VR captions (`OVERLAY_SMALL_LOG`, `OVERLAY_LARGE_LOG`, size/opacity/duration/font), OBS captions | Sound-event annotations such as `[applause]` (`#386`, not implemented); automatic screen-reader live-region announcements for incoming log lines (`ACCESSIBILITY.md`) |
| Speaking | Text to speech (`tts`), Quick Chat (`open_quick_chat`), Stop speech and Mute (`stop_voice`, `toggle_voice_mute`), experimental Saved phrases (`saved_phrases`) | Graduated Saved phrases (still experimental, off by default) |
| Seeing and reading | Chat reading (`ocr` — reads small VRChat bubbles into scalable log and captions), `UI_SCALING` (40 to 200%), `TEXTBOX_UI_SCALING` (40 to 200% + `A−`/`A＋`), `FONT_FAMILY`, `TRANSPARENCY` (40 to 100%), `CONVERT_MESSAGE_TO_HIRAGANA`, `CONVERT_MESSAGE_TO_ROMAJI` (inside `Appearance` → `More settings`), 6 dark themes + custom OKLCH contrast enforcement (WCAG AA 4.5:1 text / 3:1 borders and focus) | Light theme; dedicated high-contrast theme; OS high-contrast (`forced-colors`) support (`ACCESSIBILITY.md`); OCR text read-aloud via TTS; in-app reduced-motion toggle (only honors OS `prefers-reduced-motion: reduce`) |

**Honest conclusion from the inventory**: [ADR-011](../../adr/adr-011-astarot-brand-and-multimodal-accessibility.md) (Section 4) states that accessibility is a cross-cutting requirement whose needs vary widely from person to person. Today, ASTAROT has **too few a11y-exclusive settings** (no high-contrast theme, no in-app reduced-motion toggle, no sound-event caption switch, no OCR-to-TTS toggle) for a generic "Accessibility" preset to turn on unique a11y-only pages. Most speaking-support features already belong to `nonverbal`, and display basics (`UI_SCALING`, `THEME`) already appear on `Appearance` for every user.

However, one real accessibility workflow is **not** cleanly covered by `translation`, `nonverbal` or `voice_changer` alone: **same-language captioning and visual reading support** (for d/Deaf, hard-of-hearing or low-vision users who do not need translation or TTS, and want Listening captions, Chat reading OCR, speaker diarization and legibility controls immediately visible without digging into folds).

Therefore, if an accessibility preset is included (see `★3`), it should be scoped honestly as **Captions and reading support** (`accessibility` / `字幕・読み取り支援`):

- **Main switches**: `transcription_receive`, `ocr` (2 switches — hearing others and reading small chat bubbles; pairs cleanly with `nonverbal` for speaking support or `translation` for cross-language captions).
- **Settings tabs**: `transcription`, `ocr`, `vr` (captions), `device`, plus always-shown `appearance` and `hotkeys`.
- **Page interiors**: Brings legibility and reading-aid settings out of `More settings` folds so they are immediately reachable:
  - `Appearance`: promotes `TEXTBOX_UI_SCALING` (log font size), `FONT_FAMILY` and reading aids (`CONVERT_MESSAGE_TO_HIRAGANA`, `CONVERT_MESSAGE_TO_ROMAJI`) out of `More settings`.
  - `Captions and VR`: promotes caption font size, opacity, display duration and `OverlayFontFamily` out of `More settings` for the active environment (`vr` and/or `desktop`).
  - `Speech recognition (ASR)`: keeps speaker diarization visible alongside Listening models; hides microphone-only sections unless `transcription_send` is also in scope.
- **First-run setup effect**: `setupSources` returns `{ mic: false, speaker: true }` (single Listening ASR model, skips mic warning), points to OCR models, and — only if opt-in safe display defaults are approved in `★1` — offers comfortable starting legibility defaults (for example desktop caption `font_size: 36`, `opacity: 0.8`, `UI_SCALING: 120`) with explicit user confirmation.

#### 3.2.5 Desktop environment (`desktop`)

- **Surfaced**:
  - `Captions` page (label adapts from "Captions and VR" / `字幕とVR` to "Captions" / `字幕` when `desktop` is chosen, or keeps the stable tab name with desktop controls first — see Section 3.4): `DesktopCaptionOverlay` (`OVERLAY_DESKTOP`, position, font size, display duration, opacity, `IO_FLOW_OVERLAY_SETTINGS`) and `OverlayFontFamily`.
  - `Appearance`: System tray note and `TrayCompanion` (Hexagram overlay switch, edge and monitor).
  - `Hotkeys`: `open_quick_chat` and `toggle_vrct_visibility` promoted for keyboard-driven desktop use.
  - Top bar Quick settings: Always on top (`ENABLE_FOREGROUND`) and VRC mic mute sync (when VRChat is used).
- **Hidden (unless already turned on or customized)**:
  - `OVERLAY_SMALL_LOG`, `OVERLAY_LARGE_LOG`, the 3D VR overlay position/rotation/scale editor, sample text button, `SteamVrAutoLaunch`, `VOICE_TYPING_MODE` (uses OpenVR `steam.app.*` window lookup) and the `PagePointer` to the experimental VR UI (`OVERLAY_VR_PANEL`).
  - Top bar Quick settings: VR Subtitle overlay toggle (`useOverlayQuickToggle` controls VR small/large overlays only).
- **Platform caveat**: In `src-tauri/src/caption_overlay.rs` (`platform_supported`) and `src-tauri/src/companion.rs`, desktop captions and hexagram edge polling require Windows or Linux X11/XWayland; native Wayland does not support them today. The Desktop environment must still show the existing native-Wayland notice rather than hiding the explanation when those features are unavailable.

#### 3.2.6 VR environment (`vr`)

- **Surfaced**:
  - `Captions and VR`: VR single-line (`OVERLAY_SMALL_LOG`) and multi-line (`OVERLAY_LARGE_LOG`) switches, `SteamVrAutoLaunch`, the 3D overlay position/rotation/scale/opacity/duration editor, `OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES`, `VOICE_TYPING_MODE`, `OverlayFontFamily` and the `PagePointer` to VR UI (`OVERLAY_VR_PANEL`).
  - Top bar Quick settings: VR Subtitle overlay toggle, VRC mic mute sync and VRChat presence readout.
- **Hidden or folded (unless already turned on or customized)**:
  - `DesktopCaptionOverlay` (`OVERLAY_DESKTOP` and its details) moves into `More settings` (or hides unless enabled).
  - `TrayCompanion` (Hexagram screen-edge overlay) on `Appearance` moves into `More settings` (or stays folded unless `TRAY_COMPANION_HEXAGRAM` is on), since screen-edge pointer polling is a desktop interaction. The System tray residency readout stays visible because ASTAROT lives in the tray on every run (`#1453`).

### 3.3 Proposed preset matrix

#### Axis 1: Environment (`USAGE_ENVIRONMENT`, single choice)

| ID | English label and description | Japanese label and description | What it changes |
|---|---|---|---|
| `vr` | VR: "Using a VR headset with SteamVR overlays" | VR: 「VRヘッドセットとSteamVRの字幕オーバーレイを使う」 | Shows full VR overlay set, SteamVR auto-launch, VR voice typing, VR UI pointer and Quick settings VR overlay toggle; folds/hides desktop captions and hexagram overlay unless enabled |
| `desktop` | Desktop: "Playing on a monitor without a VR headset" | デスクトップ: 「VRヘッドセットなしでモニター画面で使う」 | Shows desktop captions, I/O flow overlay, hexagram overlay and desktop hotkeys; hides SteamVR overlay controls, SteamVR auto-launch, VR voice typing, VR UI pointer and Quick settings VR overlay toggle unless enabled |
| `both` | VR and desktop: "Switching between VR and desktop" | VRとデスクトップ: 「VRとデスクトップの両方で使う」 | Shows both VR and desktop caption/overlay sections (default when migrating existing users or when skipped on first run) |

#### Axis 2: Purpose (`USAGE_PRESETS`, multi-select union; `all` mutually exclusive)

| ID | English label and description | Japanese label and description | Main switches | Preset tabs | Distinct felt difference |
|---|---|---|---|---|---|
| `translation` | Translation: "Speak and hear across languages with captions and chatbox" | 翻訳: 「自分の声と相手の声を翻訳し、字幕とチャットボックスに出す」 | `translation`, `transcription_send`, `transcription_receive` | `translation`, `transcription`, `vrchat`, `vr`, `device` | Two-way voice translation; local engine first with APIs folded; ASR setup prepares both mic and Listening |
| `nonverbal` | Silent (text and TTS): "Talk by typing and text to speech; read others' voices and chat" | 無言勢: 「声を出さずに文字と読み上げで話し、相手の声やチャットを読む」 | `tts`, `transcription_receive`, `ocr` | `tts`, `ocr`, `transcription`, `vrchat`, `vr`, `device` | Own-mic ASR off; TTS + virtual mic + Quick Chat + OCR + Listening centered; setup skips mic warning and offers TTS |
| `voice_changer` | Voice changer (RVC): "Speak in a changed voice through RVC" | ボイチェン勢: 「RVCで自分の声を変えて話す」 | `rvc` | `rvc`, `device` | Clean single-switch voice changer with mic/route ready; zero unwanted translation/ASR/chatbox clutter |
| `accessibility` | Captions and reading support: "Live captions, chat reading and larger text without translation" | 字幕・読み取り支援: 「翻訳なしで相手の声の字幕、チャット読み取り、文字の読みやすさを整える」 | `transcription_receive`, `ocr` | `transcription`, `ocr`, `vr`, `device` | Receiving accessibility without translation/TTS; promotes log size, reading aids, speaker diarization and caption legibility out of folds |
| `all` | Everything: "Every switch, settings page and advanced section" | すべて表示: 「すべてのスイッチ、設定ページ、詳細項目を出す」 | All 6 switches | All preset tabs + `advanced_settings`, `experimental_features` | Full unfiltered view (no page-interior hiding) for power users and troubleshooting |

Every specific purpose differs materially from every other purpose in switches, tabs, interior focus and first-run setup behavior. No preset shows a switch whose settings tab is hidden, and every preset that uses a microphone or speaker includes `device`.

### 3.4 Page-interior scoping and customized-setting preservation (addressing U-12)

To resolve U-12 (`#1509`) without breaking discoverability or safety, specific presets (anything other than `all`) apply narrow, predictable interior scoping on top of tab filtering:

1. **Engine system folding on `Translation` and `Speech recognition (ASR)`**: Keep the engine picker and the active system in view. Fold the unused system (the 11 external/local API providers on `Translation`, or the 4 cloud ASR providers on `Speech recognition`) into a single collapsed `<SetupSection>` ("Add an API or local LLM" / "Use a cloud ASR API") whose summary line shows how many providers are configured.
2. **Input-direction scoping**: When `transcription_send` is out of scope and inactive (for example `nonverbal` or `accessibility` alone), collapse or omit microphone-only recognition rows (mic model, mic word filter, mic timing) and mic sensitivity on `Device` (unless `voice_changer` is also selected). When `transcription_receive` is out of scope and inactive (for example `voice_changer` alone), collapse or omit speaker loopback and speaker timing.
3. **Environment scoping**: On `desktop`, hide VR-only overlay sections on `Captions and VR` and the VR overlay toggle in Quick settings. On `vr`, fold `DesktopCaptionOverlay` and `TrayCompanion` (Hexagram) into `More settings`.
4. **App-group pages (`Advanced` and `Experimental`)**: Under specific presets, `updater` and `about_vrct` stay in the `App` group, while `advanced_settings` and `experimental_features` move behind either `"Everything"` or a single compact "Advanced & experimental" link at the foot of the menu (`★4`).
5. **Strict customized-setting preservation invariant** (what happens when a user customizes a setting their preset would hide):
   - **Active switches never hide**: unchanged from `#554` (`isSwitchShown(..., active || pending || lead)`).
   - **Open pages never hide**: unchanged from `#554` (`isTabShown(..., selected)`).
   - **Configured interior sections auto-surface**: if a user has saved an API key (`AUTH_KEYS`, `TRANSCRIPTION_AUTH_KEYS`), selected a cloud/local-LLM engine, enabled a VR overlay while on `desktop` (`OVERLAY_SMALL_LOG` / `OVERLAY_LARGE_LOG`), enabled `OVERLAY_DESKTOP` or `TRAY_COMPANION_HEXAGRAM` while on `vr`, or turned on an item on `Advanced` or `Experimental` (for example `WEBSOCKET_SERVER`, `OBS_BROWSER_SOURCE`, `OVERLAY_VR_PANEL`, `saved_phrases`), that section or page **automatically surfaces** even under a narrow preset. The user never loses visibility of a feature they configured and never has to guess which preset hides it.
   - **Search always finds everything**: `useConfigSearch.ts` continues to index every page and every setting regardless of preset. Selecting a hidden setting opens its page and unfolds its container (`revealSetting.ts`).

### 3.5 First-run setup flow (addressing U-02) and ongoing selector placement

Issue `#1512` (U-02) asks first-run setup to open automatically on first run (after the usage data notice) and ask for the UI language and uses up front.

- **Step 1 — Language and use (compact, single screen before model preparation)**:
  1. **UI language** (`UI Language / 言語`): English / 日本語 radio or choice cards. Switching applies immediately so every remaining word in setup is in the user's language.
  2. **Environment** (`Where do you use ASTAROT?` / `どこでASTAROTを使いますか` — phrased without trailing question mark in Japanese prose): `VR` / `Desktop` (`デスクトップ`) / `Both` (`両方`).
  3. **Purpose** (`What will you use it for? Pick as many as you like.` / `何に使いますか。いくつ選んでもかまいません。`): multi-select cards for `Translation`, `Silent (text and TTS)`, `Voice changer (RVC)` and `Captions and reading support`, plus a quiet `"Show everything"` (`すべて表示`) toggle.
- **Step 2 — Tailored findings and preparation**: Immediately reflects Step 1's picks (skipping mic check for `nonverbal`/`accessibility`, recommending the right ASR/translation/TTS models, showing Windows virtual-mic guidance when `nonverbal` or `voice_changer` is picked, and showing VRChat/SteamVR checks only when relevant).
- **No-answer / "Later" default**: If the user closes setup or presses "Later" without choosing, ASTAROT keeps `USAGE_ENVIRONMENT = "both"` and `USAGE_PRESETS = ["translation"]` (closest match to the previous `["basic"]`, so neither VR nor desktop captions are hidden before the user has answered; alternatives in `★6`).
- **Ongoing selector in Settings**: `UsagePresetSelector.tsx` stays at the top of the Settings sidebar (preserving `#554` Q-13). Its closed button summarizes both axes in one line (for example `VR · Translation` / `VR・翻訳`, or `Desktop · Silent` / `デスクトップ・無言勢`). Opening it shows the Environment 3-way choice above the Purpose checkboxes.

## 4. Migration and backward compatibility

Existing users must never lose a switch or settings page they already see when updating to the new preset scheme.

### 4.1 Mapping table from 2026-11-30 `USAGE_PRESETS` to the new scheme

| Existing saved `USAGE_PRESETS` | Migrated `USAGE_ENVIRONMENT` | Migrated `USAGE_PRESETS` | Switches before → after | Tabs before → after (excluding always-shown) |
|---|---|---|---|---|
| Missing key (pre-`#554` config) | `"both"` | `["all"]` | All 6 → All 6 | All → All |
| `["all"]` (or any list containing `"all"`) | `"both"` | `["all"]` | All 6 → All 6 | All → All |
| `["basic"]` | `"both"` | `["translation"]` | `translation`, `transcription_send`, `transcription_receive` → identical (3) | `translation`, `transcription`, `vrchat`, `vr`, `device` → identical (5) |
| `["nonverbal"]` | `"both"` | `["nonverbal", "translation"]` | `translation`, `transcription_receive`, `tts`, `ocr` → gains `transcription_send` (superset; loses nothing) | `translation`, `transcription`, `vrchat`, `vr`, `tts`, `ocr` → gains `device` (superset; loses nothing) |
| `["multilingual"]` | `"both"` | `["translation", "nonverbal"]` | `translation`, `transcription_send`, `transcription_receive`, `tts` → gains `ocr` (superset; loses nothing) | `translation`, `transcription`, `vrchat`, `vr`, `tts` → gains `ocr`, `device` (superset; loses nothing) |
| `["voice_changer"]` | `"both"` | `["voice_changer", "translation"]` | `rvc`, `translation`, `transcription_send` → gains `transcription_receive` (superset; loses nothing) | `rvc`, `device`, `vrchat`, `translation` → gains `transcription`, `vr` (superset; loses nothing) |
| Multi-select combinations (for example `["nonverbal", "voice_changer"]`) | `"both"` | Union of each mapped ID above, deduplicated in canonical order | Union of mapped switches (strict superset) | Union of mapped tabs (strict superset) |
| New install (no `config.json` or unreadable file) | `"both"` (until chosen in Step 1 of setup) | `["translation"]` (until chosen in Step 1 of setup) | Same 3 switches as old `basic` until chosen | Same 5 preset tabs as old `basic` until chosen |

Note on `["nonverbal"]` migration: mapping old `nonverbal` to `["nonverbal", "translation"]` guarantees that existing nonverbal users who rely on the `translation` switch do not lose it on upgrade, at the minor cost of also showing `transcription_send` (which they can hide by unchecking `Translation` if they do not translate, or we can evaluate a stricter 1:1 mapping in `★5`).

### 4.2 Config keys and downgrade safety

- Keeping `USAGE_PRESETS` as an array of strings and adding `USAGE_ENVIRONMENT` (`"vr" | "desktop" | "both"`, default `"both"`, immediate save, `/get/data/usage_environment` and `/set/data/usage_environment`) avoids breaking the existing `USAGE_PRESETS` shape.
- `native/core/src/config/persistence.rs` runs a one-step migration during load: whenever `USAGE_PRESETS` contains any retired ID (`basic`, `multilingual`) or `USAGE_ENVIRONMENT` is absent on an existing file, it maps `USAGE_PRESETS` via the table above and sets `USAGE_ENVIRONMENT` to `"both"` (or inferred environment under `★5` option `(c)`).
- Downgrade safety: if an older build opens a config written by the new build, `schema.rs` in the older build ignores the unknown key `USAGE_ENVIRONMENT` and strips unknown IDs (`translation`, `accessibility`) from `USAGE_PRESETS`; if no old IDs remain, the older build falls back to its default without crashing.

## 5. Decisions needed

The following 7 structural decisions need the maintainer's choice before implementation issues are filed. None of them is decided by this document.

### ★1 What a preset is (and how customized hidden settings behave)

- **Context**: Today presets are a pure display filter (`usagePresets.ts`) plus a single ASR-source hint in `firstRunSetup.ts`. Users reported settings overload (U-12), while [PRODUCT.md](../../../PRODUCT.md) forbids silently turning on microphones, downloads, messages or audio routes.
- **Options**:
  - **(a) Recommended — Standing visibility filter + tailored first-run setup + optional opt-in safe display defaults**: Presets act as a standing visibility filter for switches, tabs and page interiors, tailor what first-run setup checks and offers, never mutate settings when changed later, and automatically keep any customized/active setting visible. Inside first-run setup only, presets may propose safe display-only defaults (such as enabling desktop captions for `desktop`, VR captions for `vr`, or 36 px / 80% opacity captions for `accessibility`) behind an explicit checkbox, never silently.
  - **(b) Strict visibility filter + tailored first-run setup only**: Same standing visibility filter, customized-setting preservation and tailored setup model recommendations as `(a)`, with zero display-default proposals even inside first-run setup.
  - **(c) One-time initial template only**: Apply a template once during first-run setup and remove standing preset filtering afterward. Does not resolve U-12's ongoing settings overload.

### ★2 Preset structure: two axes vs flat list

- **Context**: The maintainer's directions combine platforms (`desktop`, `vr`) with purposes (`nonverbal`, `voice_changer`, `translation`, `accessibility`), and real VRChat users frequently combine them (for example VR + Voice changer + Translation).
- **Options**:
  - **(a) Recommended — Two orthogonal axes (Environment × Purpose)**: Single-choice Environment (`vr`, `desktop`, `both`) paired with multi-select Purpose (`translation`, `nonverbal`, `voice_changer`, `accessibility`, plus mutually exclusive `all`). Prevents combinatorial bloat and keeps every platform/purpose pairing crisp.
  - **(b) Flat multi-select tag list**: Keep one `USAGE_PRESETS` array containing both platform tags (`desktop`, `vr`) and purpose tags (`translation`, `nonverbal`, `voice_changer`, `accessibility`, `all`). Avoids a second config key, but allows ambiguous zero-platform states and mixes two different concepts in one checklist.
  - **(c) Flat single-select list**: Offer 6 to 8 combined presets, one active at a time. Simplest picker, but forces users with multiple purposes (such as VR + RVC + Translation) into `"Everything"`.

### ★3 Final preset set and whether Accessibility is a distinct preset

- **Context**: Auditing the 2026-11-30 codebase shows ASTAROT has few a11y-exclusive settings today (no high-contrast theme, no in-app reduced-motion toggle, no sound-event annotations `#386`, no OCR read-aloud), and [ADR-011](../../adr/adr-011-astarot-brand-and-multimodal-accessibility.md) defines accessibility as cross-cutting. At the same time, same-language captioning + OCR + legibility controls is a distinct workflow not covered cleanly by `translation`, `nonverbal` or `voice_changer` alone.
- **Options**:
  - **(a) Recommended — 3 Environments + 4 Purposes (+ Everything)**: Environments `vr`, `desktop`, `both`; Purposes `translation`, `nonverbal`, `voice_changer`, `accessibility` ("Captions and reading support" / `字幕・読み取り支援`, surfacing Listening, OCR, captions, speaker diarization, log font size and reading aids), and `all`.
  - **(b) Defer a standalone `accessibility` preset**: Ship 3 Environments + 3 Purposes (`translation`, `nonverbal`, `voice_changer`) + `all` now, keeping accessibility cross-cutting per ADR-011 until dedicated a11y features (high-contrast theme, `#386` sound annotations, OCR read-aloud) land.
  - **(c) Add a 5th purpose for spoken translation (`multilingual_voice`)**: Same as `(a)`, plus a separate preset for speaking + translation + TTS (replacing old `multilingual`) instead of asking those users to combine `translation` + `nonverbal`.

### ★4 Page-interior scoping and App-group visibility (U-12 / #1509)

- **Context**: Issue `#1509` (U-12) found that tab-only filtering still leaves 12 tabs (including `Advanced` and `Experimental`) and 100+ interior elements on `"basic"`.
- **Options**:
  - **(a) Recommended — Scope page interiors AND tuck `Advanced` / `Experimental` away in specific presets**: Under any specific preset, fold unused engine/API systems into one "Add an API" fold, hide out-of-scope mic/speaker/VR/desktop sections, and hide `advanced_settings` and `experimental_features` from the main sidebar behind a compact "More pages" disclosure or `"Everything"` — while automatically surfacing any section or page that holds a user-configured/active setting, and keeping search complete.
  - **(b) Scope page interiors only**: Fold unused engine/API systems and out-of-scope platform/direction sections inside pages, but keep `advanced_settings` and `experimental_features` in `ALWAYS_SHOWN_TABS` so logs, config folder and VR UI stay one click away.
  - **(c) Keep presets at tab/switch level only**: Leave page interiors unfiltered by presets and address `#1509` solely through unconditional page folds.

### ★5 Migration of existing users (`USAGE_PRESETS`)

- **Context**: Existing users on 0.7.0-beta builds may already have `["basic"]`, `["nonverbal"]`, `["multilingual"]`, `["voice_changer"]`, combinations of them or `["all"]` saved in `config.json`.
- **Options**:
  - **(a) Recommended — Lossless superset mapping (Section 4.1)**: Map `basic` → `both` + `["translation"]`, `nonverbal` → `both` + `["nonverbal", "translation"]`, `multilingual` → `both` + `["translation", "nonverbal"]`, `voice_changer` → `both` + `["voice_changer", "translation"]`, `all` / missing key → `both` + `["all"]`. Guarantees zero existing users lose a switch or page.
  - **(b) Migrate all existing configs to `both` + `["all"]`**: Simplest migration with zero risk of hiding anything, at the cost of denying existing `basic` users the U-12 declutter unless they opt back in.
  - **(c) Strict 1:1 purpose mapping + inferred environment**: Infer `vr` / `desktop` / `both` from saved `OVERLAY_SMALL_LOG`, `OVERLAY_LARGE_LOG` and `OVERLAY_DESKTOP` flags, and map `nonverbal` → `["nonverbal"]` and `voice_changer` → `["voice_changer"]` without adding `translation`. Cleaner defaults for existing users, but some existing `nonverbal` or `voice_changer` users who used translation would need to check `Translation` (unless `ENABLE_TRANSLATION` or an API key auto-surfaces it).

### ★6 First-run setup auto-open, wording and no-answer default (U-02 / #1512)

- **Context**: Today first-run setup never opens by itself (`#935`) and asks neither UI language nor presets. Issue `#1512` (U-02) proposes opening setup automatically on first run and asking UI language and uses in Step 1.
- **Options**:
  - **(a) Recommended — Auto-open on first run after the usage data notice; default to `both` + `["translation"]` if skipped**: Reverses `#935`'s manual-only trigger so new users immediately pick language, environment and purpose in Step 1, then see tailored findings and model preparation in Step 2. Pressing "Later" or closing without picking falls back to `both` + `["translation"]`.
  - **(b) Keep manual trigger (`#935`) and add Step 1 inside setup**: Keep setup closed until the user presses "Open setup" on the empty-state card; add language, environment and purpose inside the dialog when opened. No-answer default stays `both` + `["translation"]`.
  - **(c) Auto-open on first run; default to `both` + `["all"]` if skipped**: Same auto-open flow as `(a)`, but skipping without picking shows `"Everything"` instead of narrowing to `"Translation"`.

### ★7 Settings menu grouping and Talk AI placement (U-26 / #1539, PR #1255, PR #1555)

- **Context**: On `"basic"` (and under `"translation"` alone in the new scheme), `tts`, `rvc` and `ocr` are hidden and `saved_phrases` is experimental (off), leaving `"Voice and reading"` (`声と読み取り`) holding only `talk_ai` (U-26, `#1539`). On 2026-11-30 (PR `#1555`), the maintainer decided to keep `talk_ai` in `"Voice and reading"` per PR `#1255`.
- **Options**:
  - **(a) Recommended — Keep PR #1255 and PR #1555 as decided**: Keep the 4 menu groups and keep `talk_ai` in `"Voice and reading"` (`ALWAYS_SHOWN_TABS`). Keep `UsagePresetSelector` at the top of the Settings sidebar (updated for Environment + Purpose). Accept that `"Voice and reading"` shows 1 page (`Talk AI`) when only `translation` is picked, preserving spatial stability and the 2026-11-30 decision.
  - **(b) Reopen PR #1555 and PR #1255**: Move `talk_ai` into `"Conversation"` (or make `talk_ai` a selectable purpose instead of `ALWAYS_SHOWN_TABS`) so `"Voice and reading"` disappears cleanly via `visibleMenuGroups` when `tts`, `rvc`, `ocr` and `saved_phrases` are all hidden. Resolves U-26 completely, at the cost of overturning PR `#1555` (and if moved out of `ALWAYS_SHOWN_TABS`, changing `#388`'s post-graduation visibility rule).
  - **(c) Dynamic fallback group**: Keep `talk_ai` in `"Voice and reading"` when another tab in that group is visible, and show it under `"Conversation"` otherwise. Avoided in `(a)` because shifting a tab between groups depending on preset breaks spatial memory.

## 6. Proposed implementation issue breakdown (draft)

The sequence below is a draft plan for splitting implementation after `★1` to `★7` are decided. No issues have been filed yet.

| Order | Proposed issue | Scope | Depends on |
|---|---|---|---|
| 1 | Core config schema, IPC and migration for redesigned usage presets | Add `USAGE_ENVIRONMENT` (if `★2` is `(a)`), update `USAGE_PRESET_IDS`, implement lossless migration in `persistence.rs`, add schema/persistence/endpoint tests and update `docs/spec/data-and-persistence.md` and `docs/spec/cross-cutting.md` | `★2`, `★3`, `★5` |
| 2 | UI preset model, selector and sidebar grouping | Rewrite `usagePresets.ts`, update `UsagePresetSelector.tsx` for the chosen structure, enforce customized-setting auto-surface helpers and apply `★4` / `★7` sidebar rules (`locales/en.yml`, `locales/ja.yml`) | Issue 1, `★1`, `★4`, `★7` |
| 3 | Page-interior and Quick settings scoping (U-12 / `#1509`) | Apply environment and purpose scoping inside `Translation`, `Speech recognition (ASR)`, `Captions and VR`, `Device`, `Appearance`, `Hotkeys` and `RightSideComponents`, preserving active/configured auto-surfacing and full search reachability | Issue 2, `★1`, `★4` |
| 4 | First-run setup Step 1: UI language, environment and purpose (U-02 / `#1512`) | Wire auto-open policy, add Step 1 (language + environment + purpose) to `FirstRunSetupController.tsx`, tailor Step 2 findings/model defaults (mic check, TTS pre-selection, virtual mic guide, optional safe display defaults per `★1`) | Issue 2, `★1`, `★6` |
| 5 | Verification and browser usability walk | Add unit tests for all preset combinations, migration cases and customized-setting auto-surface invariants; verify narrow windows, keyboard focus and long Japanese labels (`DESIGN.md`) | Issues 1 to 4 |
| 6 | User guide (`site/`) and `ACCESSIBILITY.md` updates | Update user guide pages and screenshots for the new preset names, environment switch and first-run flow; align `ACCESSIBILITY.md` if `accessibility` preset or display defaults ship | Issues 3, 4 |

## 7. Non-goals and related tracked work

- **Full settings profile switching**: Switching independent bundles of devices, audio routes, models and OSC targets remains out of scope (`#554`).
- **New accessibility features outside preset visibility**: Adding a light or high-contrast theme, OS `forced-colors` support, sound-event annotations (`#386`), OCR read-aloud or screen-reader live regions is tracked separately; this review only organizes settings that exist in the codebase.
- **Unrelated settings-page moves**: Moving Update channel from `Experimental` to `Updater` (`#1537`), unifying microphone pickers (`#1510`), or Talk AI proxy conversation mode (`#980`, `#1093`, PR `#1560`) are tracked independently.
- **VR UI wire contract**: Neither axis changes the SteamVR overlay or VR UI wire contract (`vrPanelWire.ts`).

---

# 用途別プリセットの見直し設計（2026-11-30）（日本語版）

状態: 2026-11-30に決定し（`★1`〜`★7`はすべて案a。PR #1568に記録）、#1591、#1602、#1638、#1652、#1656で実装しました。
基準コミット: `astarot/develop`の`87541d4a9f5d5490de14918d820133d543e8c7df`。
配置場所: 用途別プリセットを最初に設計した[README.md](README.md)（`#554`、Q-09〜Q-15）と同じ`docs/design/information-architecture/`に置きます。プリセットは音声ランタイム単体ではなく、メイン画面、設定メニュー、設定ページの内部、初回セットアップにまたがるアプリ全体の情報設計と段階的開示の仕組みであるためです。
関連: Issue #554、Issue #557、Issue #1107、Issue #1509（U-12）、Issue #1512（U-02）、Issue #1539（U-26）、PR #1255、PR #1453、PR #1454、PR #1497、PR #1555、[ADR-011](../../adr/adr-011-astarot-brand-and-multimodal-accessibility.md)、[cross-cutting.md](../../spec/cross-cutting.md)、[data-and-persistence.md](../../spec/data-and-persistence.md)、[ACCESSIBILITY.md](../../../ACCESSIBILITY.md)、[PRODUCT.md](../../../PRODUCT.md)、[DESIGN.md](../../../DESIGN.md)。

## 1. 目的と範囲

ASTAROTの用途別プリセットは、`#554`（[README.md](README.md)の段4）でメイン画面のスイッチと設定メニューを利用者の用途に合わせて絞る仕組みとして導入しました。名称と構成は、利用者が試してから決める仮のものとして位置づけていました（`#554`のQ-14）。その後の利用と2026-11-29のユーザビリティ検証（`#1509`、`#1512`、`#1539`）により、新規利用者が初回に用途を聞かれない問題（U-02）、既定の`basic`でも設定の情報量が多い問題（U-12）、さらに現在のプリセット一覧が目的どうしで重なる一方、デスクトップ利用とVR利用の違いを扱えていない問題が明らかになりました。

保守担当者から、無言勢、ボイチェン勢、翻訳、アクセシビリティ（a11y）、デスクトップ、VRといった方向を起点にプリセット全体を見直し、コードベースの裏付けから適切な構成を提案するよう依頼がありました。この文書は2026-11-30時点の実装を棚卸しし、実際の設定項目から候補プリセットを導き、目的と利用環境の混在を整理し、既存利用者の移行と初回セットアップとの連動を設計したうえで、保守担当者の判断事項（`★1`〜`★7`）を実装なしでまとめます。

[PRODUCT.md](../../../PRODUCT.md)にある安全の約束はすべて保ちます。プリセットの選択や切り替えだけでマイクがオンになる、モデルがダウンロードされる、メッセージが送信される、音声経路が変わるといった動作は起きません。PR #1255とPR #1555の決定は、`★7`で明示的に再検討しない限り維持します。

## 2. 用途別プリセットの現状棚卸し（2026-11-30時点）

### 2.1 現在のプリセット一覧、スイッチ、設定ページ

現在のプリセット定義はUI側の1か所（`src-ui/logics/configs/usagePresets.ts`の`USAGE_PRESETS`）にあり、許可するIDの一覧は`native/core/src/config/schema.rs`の`USAGE_PRESET_IDS`に、表示文言は`locales/en.yml`と`locales/ja.yml`の`config_page.usage_presets`にあります。

ASTAROTにはメインスイッチが6個（`MAIN_SWITCHES`: `translation`、`transcription_send`、`transcription_receive`、`ocr`、`tts`、`rvc`）、設定ページが16ページ（`src-ui/logics/configs/settingsMenu.ts`の`SETTINGS_MENU_TABS`: 通常15ページに加え、`EXPERIMENTAL_FEATURES.saved_phrases`がオンの間だけ`FEATURE_TABS`で出る`saved_phrases`）あります。このうち8ページは`ALWAYS_SHOWN_TABS`に含まれ、どのプリセットでも常に表示されます（`appearance`、`hotkeys`、`updater`、`advanced_settings`、`experimental_features`、`about_vrct`、`talk_ai`、および有効時の`saved_phrases`）。

| ID | 英語の表示名と説明 | 日本語の表示名と説明 | 表示するメインスイッチ | プリセット固有のタブ（＋常時表示の通常7タブ） | 表示される通常タブ数 |
|---|---|---|---|---|---|
| `basic`（新規の既定） | Basic: "Your voice, recognized and translated, to the captions and the chatbox" | 基本: 「自分の声を認識して翻訳し、字幕とチャットボックスに出す」 | `translation`、`transcription_send`、`transcription_receive`（3個） | `translation`、`transcription`、`vrchat`、`vr`、`device`（5個） | 12 / 15 |
| `nonverbal` | Nonverbal: "Talk in text without speaking; read others' voices and chat" | 無言勢向け: 「声を出さずに文字で話す。相手の声やチャットを読む」 | `translation`、`transcription_receive`、`tts`、`ocr`（4個） | `translation`、`transcription`、`vrchat`、`vr`、`tts`、`ocr`（6個） | 13 / 15 |
| `multilingual` | Multilingual conversation: "Talk by voice with people of several languages" | 多言語会話向け: 「いくつもの言語の相手と、声で会話する」 | `translation`、`transcription_send`、`transcription_receive`、`tts`（4個） | `translation`、`transcription`、`vrchat`、`vr`、`tts`（5個） | 12 / 15 |
| `voice_changer` | Voice changer (RVC): "Talk in a changed voice, with or without translation" | RVC向け: 「自分の声を変えて話す。翻訳は使っても使わなくてもよい」 | `rvc`、`translation`、`transcription_send`（3個） | `rvc`、`device`、`vrchat`、`translation`（4個） | 11 / 15 |
| `all`（更新時の既定） | Everything: "Every feature and page" | すべて表示: 「すべての機能とページを出す」 | 全6個 | プリセット固有の全8タブ | 15 / 15 |

プリセットを選んだり切り替えたりしても、設定値の既定は1つも変わりません。機能のスイッチ（`ENABLE_TRANSLATION`、`ENABLE_TRANSCRIPTION_SEND`、`ENABLE_TRANSCRIPTION_RECEIVE`、`ENABLE_OCR_CAPTURE`、TTS、RVC）、オーバーレイ（`OVERLAY_SMALL_LOG`、`OVERLAY_LARGE_LOG`、`OVERLAY_DESKTOP`、`OVERLAY_VR_PANEL`）、テーマ、文字サイズ、音声デバイス、モデルパスは、すべて`native/core/src/config/schema.rs`の固定の既定値を保ちます。

### 2.2 プリセットを参照する全箇所のコード調査

リポジトリ全体（`src-ui/`と`native/`）を検索した結果、`USAGE_PRESETS`を読むUI上の箇所は次の4か所だけです。

1. **コアの保存と検証**（`native/core/src/config/schema.rs`、`persistence.rs`、`typed.rs`、`controller/routes.rs`）: `USAGE_PRESETS`を`USAGE_PRESET_IDS`で検証し、知らないIDは除きます（空になる場合は拒否）。`"all"`を含む配列は`["all"]`にまとめ（`#1107`）、`/set/data/usage_presets`で即時保存し、`/get/data/usage_presets`で返します。新規導入は`["basic"]`、`USAGE_PRESETS`がない既存`config.json`からの更新は`["all"]`へ移行します（`Config::migrate_usage_presets`）。
2. **設定メニューの絞り込み**（`src-ui/views/app/config_page/sidebar_section/SidebarSection.tsx`、`settingsMenu.ts`）: `visibleMenuGroups`と`isTabShown(picked, tab, selected)`で`SETTINGS_MENU_GROUPS`を絞ります。表示ページが0件になったグループは見出しごと省きます。現在開いているページ（`selected`）はプリセットに含まれなくてもメニューに残ります。
3. **メイン画面のスイッチ絞り込み**（`src-ui/views/app/main_page/sidebar_section/main_function_switch/MainFunctionSwitch.tsx`）: `isSwitchShown(picked, switch_id, active || pending || leads.includes(id))`で6スイッチを絞ります。オンになっている、切り替え中である、または初回セットアップ後の強調対象になっているスイッチは隠しません。隠れたスイッチは未保存の開閉ボタン「ほかの機能（件数）」の下に並びます。
4. **初回セットアップの音声認識入力元ヒント**（`src-ui/views/app/_app_controllers/FirstRunSetupController.tsx`、`src-ui/logics/setup/firstRunSetup.ts`）: `setupSources(currentUsagePresets.data)`が`transcription_send`と`transcription_receive`の表示有無を調べます（`#1308` `★2`）。これがコードベース中で唯一の表示絞り込み以外の影響箇所です。片方の入力だけを使う用途（例: `nonverbal`は`{ mic: false, speaker: true }`、`voice_changer`は`{ mic: true, speaker: false }`）では、聞き取り専用の2つ目のモデルを足さずに言語判別可能な1モデルを勧め、不足モデルの文言も合わせます。ただし設定値の自動変更はせず、翻訳やTTSの節を隠したり`Findings`のマイク未検出表示を省いたりもしません。

次の箇所はすべて`USAGE_PRESETS`を参照していません。

- **各設定ページの内部**（`SettingBox.tsx`と全16ページ）: `useUsagePresets()`の呼び出しは0件です。どのプリセットでも各ページは全項目をそのまま描画します。
- **設定検索**（`useConfigSearch.ts`）: プリセットに関係なく利用可能な全ページ（`VALID_TABS`と`TALK_AI_PARTS`）を検索し、隠れたページへ移動するとそのページがメニューに一時表示されます。
- **トレイ、コントロールパネル、六芒星オーバーレイ、ホットキー、VR UI**（`src-tauri/src/companion.rs`、`CompanionPanel`、`CompanionHandle`、`GlobalHotKeyController`、`VrSettingsWindow.tsx`）: 6スイッチと割り当て済みホットキーはプリセットに関係なくすべて操作できます。
- **上部バーのクイック設定**（`RightSideComponents.tsx`）: 常に最前面固定、VRChatマイクミュート同期、VR字幕オーバーレイのスイッチを出します。

### 2.3 利用の流れ（いつ誰が選び、変更時に何が起きるか）

- **初回起動**: プリセットを利用者に尋ねる画面はありません。新規導入は暗黙に`["basic"]`で始まります。初回セットアップ（`FirstRunSetupController.tsx`）も自動では開かず（`#935`）、会話欄の空状態カードから手動で開いてもUI言語や用途の選択はありません。
- **あとからの変更**: 変更できる場所は設定サイドバー最上部の`UsagePresetSelector.tsx`だけです。普段は「用途：基本」というボタンに折りたたまれています。個別プリセットは複数選択のチェックボックス（和集合）、`"all"`は個別プリセットと排他（`#1107`）、最後に残った1つは外せません。
- **変更済み設定への影響**: プリセットを変えても保存済みの設定は一切変わりません。機能のオン・オフ、音声デバイス、経路、APIキー、オーバーレイ設定、モデルパスはすべて保たれ、オンのスイッチはメイン画面に残り、隠れたページで変更した設定も動作し続け、設定検索か「すべて表示」から到達できます。

### 2.4 既知のユーザビリティ指摘と棚卸しで見つかった不整合

2026-11-29のユーザビリティ検証のうち、3件の指摘がプリセットに直接関わります。

| ID / Issue | 指摘内容 | 2026-11-30時点のコード上の原因 |
|---|---|---|
| U-12（`#1509`） | `basic`のままでも設定の情報量が過剰です。 | `basic`でも通常15タブ中12タブ（`advanced_settings`、`experimental_features`、`talk_ai`を含む）が出ており、ページ内部を絞っていません。翻訳ページは外部・ローカルAPI11種とカタログ・LLM注意文を並べ、音声認識ページはクラウドAPIやフィルター・タイミング・辞書を含め100を超える要素を出します。 |
| U-02（`#1512`） | 初回セットアップが自動で開かず、UI言語と用途を尋ねません。 | `FirstRunSetupController.tsx`は空状態カードのボタン押し待ち（`#935`）で、`UsagePresetSelector`も設定画面の中にしかありません。新規利用者は絞る前に英語UIと全設定に出会います。 |
| U-26（`#1539`、PR `#1255`、PR `#1555`） | `basic`では「声と読み取り」グループにおしゃべりAI1件だけが残ります。 | `basic`で`tts`、`rvc`、`ocr`が隠れ、`saved_phrases`は実験的機能（既定オフ）である一方、`talk_ai`は`ALWAYS_SHOWN_TABS`として`voice_and_reading`に属します。2026-11-30のPR `#1555`では、PR `#1255`の決定どおり「声と読み取り」に残す判断（a）が採られました。 |

さらに2026-11-30時点の棚卸しで、現行の`USAGE_PRESETS`表に4件の内部不整合が見つかりました。

1. **スイッチがあるのに設定ページがない**: `voice_changer`はメイン画面に`transcription_send`を出すのに、`tabs`に`transcription`を含めていません。
2. **聞き取りがあるのにデバイス設定がない**: `nonverbal`と`multilingual`は`transcription_receive`（`multilingual`は`transcription_send`も）を出すのに、`tabs`に`device`を含めていません。スピーカーのループバック選択や感度しきい値は`tts`ではなく`device`にあります。
3. **`basic`と`multilingual`の境界が曖昧**: `basic`自体が音声の認識と翻訳を指しており、`multilingual`との差はスイッチ1個（`tts`）とタブ2個（`device`と`tts`の入れ替え）だけです。翻訳を使いたい利用者がどちらを選ぶか迷います。
4. **利用環境の不一致**: `basic`、`nonverbal`、`multilingual`はデスクトップ利用者にもSteamVRのオーバーレイ設定（`vr`）を全部出す一方、`voice_changer`はVR利用者であっても`vr`を隠します。

## 3. 用途ベースの新プリセット設計

### 3.1 目的と利用環境の混在を解く構造（直交する2軸）

保守担当者が挙げた方向には、独立した2つの問いが混ざっています。**どこで**ASTAROTを使うか（デスクトップかVRか）という軸と、**何のために**使うか（無言勢、ボイチェン勢、翻訳、アクセシビリティ）という軸です。VRChatではこの2つが自由に組み合わさります。VR環境でボイチェンと翻訳を併用する利用者もいれば、デスクトップ環境で無言勢として字幕と読み上げを使う利用者もいます。

利用環境と目的を1つの平坦な一覧に混ぜると、次の2つの破綻が起きます。

- 単一選択の一覧にすると、現実的な組み合わせを覆うだけで8〜12個以上になり、単純さが失われます。
- 複数選択のタグ一覧に環境と目的を混ぜると、環境を1つも選ばない曖昧な状態が生まれ、環境タグと機能タグの意味がぶつかります。

そのため本設計では、**直交する2軸**に分けます。

```mermaid
flowchart LR
  subgraph E["軸1: 利用環境（単一選択）"]
    E1["VR"]
    E2["デスクトップ"]
    E3["VRとデスクトップ"]
  end
  subgraph P["軸2: 用途（複数選択の和集合、またはすべて表示）"]
    P1["翻訳"]
    P2["無言勢"]
    P3["ボイチェン勢"]
    P4["字幕・読み取り支援"]
    P5["すべて表示（排他）"]
  end
  E --> R["表示と案内:<br/>メインスイッチ＋設定ページ＋<br/>ページ内部の節＋初回セットアップ計画"]
  P --> R
```

- **軸1: 利用環境（単一選択: `vr`、`desktop`、`both`）**は環境固有の面を制御します。VRオーバーレイ群（`OVERLAY_SMALL_LOG`、`OVERLAY_LARGE_LOG`、3D位置・回転編集、`SteamVrAutoLaunch`、`VOICE_TYPING_MODE`、VR UIへの案内、クイック設定のVR字幕スイッチ）と、デスクトップ向け機能（`DesktopCaptionOverlay`、`IO_FLOW_OVERLAY_SETTINGS`、`TrayCompanion`の六芒星オーバーレイ、最前面固定）を出し分けます。共通面（`VRChat`チャットボックス・OSC、`デバイス`、`デザイン`の表示とテーマ、`ホットキー`）は両環境で機能します。
- **軸2: 用途（複数選択の和集合、および排他的な`all`）**は会話上の機能（スイッチ、機能ページ、ページ内部の該当節、初回セットアップの推奨モデル）を制御します。

### 3.2 実コードの設定棚卸しから導く各候補プリセットの中身

保守担当者が挙げた6方向を、現在のコードベースの設定項目へそのまま対応づけます。

#### 3.2.1 無言勢（`nonverbal`）

- **中心となる使い方**: メイン入力欄やQuick Chat（および実験的機能の定型文）で文字を打ち、VRChatチャットボックスとテキスト読み上げ（TTS、仮想マイク経由）で届けます。相手の声は聞き取り（`transcription_receive`）で、チャット吹き出しはチャット読み取り（`ocr`）で受け取ります。自分の声の音声認識（`transcription_send`）は使いません。
- **メインスイッチ**: `tts`、`transcription_receive`、`ocr`（3個）。`transcription_send`は隠します（オン時は除く）。日本語どうしの無言勢に翻訳を押しつけないため、`translation`は含めません。翻訳も使う無言勢は`nonverbal`と`translation`の両方を選びます。
- **設定ページ**: `tts`、`ocr`、`transcription`、`vrchat`、`device`、`vr`（字幕）と常時表示ページ。`device`を入れることで、聞き取り用スピーカー選択が隠れていた現行の不整合を解消します。
- **ページ内部**:
  - `デバイス`: スピーカーのループバックと音声経路を表に出し、マイク選択とマイク感度は`transcription_send`や`voice_changer`を併用していない限り折りたたむか隠します。
  - `音声認識（ASR）`: 聞き取りモデルとスピーカーの区切り設定を表に出し、マイク側モデル・単語フィルター・マイクタイミングは`transcription_send`が対象外のとき隠します。
  - `ホットキー`: 停止、ミュートに加えてQuick Chat（`open_quick_chat`）を前面に置きます。
- **初回セットアップへの影響**: `setupSources`は`{ mic: false, speaker: true }`を返し、聞き取り用の言語判別モデル1本を勧め、`Findings`のマイク未検出警告を省きます。TTSは既定`SKIP`ではなくUI言語に合う推奨モデルを初期選択にし（GPU確認と明示同意は維持）、Windowsの仮想マイク案内も前面に出します。

#### 3.2.2 ボイチェン勢（`voice_changer`）

- **中心となる使い方**: 自分のマイク入力をRVCでリアルタイム変換し、仮想マイク経由でVRChatへ届けます。
- **メインスイッチ**: `rvc`（1個）。2026-11-30時点の`voice_changer`と異なり、`translation`と`transcription_send`を自動で抱き合わせません。単一言語で声質変換だけ使う人は不要な翻訳・音声認識の項目を見ずに済み、翻訳や字幕も併用したい人は`translation`や`accessibility`を追加で選びます。翻訳したTTS音声をRVCへ通す使い方（ADR-007）も`nonverbal`または`translation`との併用で自然に成り立ちます。
- **設定ページ**: `rvc`、`device`と常時表示ページ（`appearance`、`hotkeys`など）。スイッチとページの不整合（`transcription_send`が出て`transcription`タブがない問題）を解消します。なお`VRC_MIC_MUTE_SYNC`はRVCではなくマイクの音声認識を止める設定であり、RVC音声はOSCチャットボックスではなく仮想マイクを通るため、`voice_changer`単独時は`vrchat`も省きます。
- **ページ内部**:
  - `デバイス`: マイク入力と音声経路を表に出し、スピーカーのループバックは聞き取り用途を併用していない限り隠します。
  - `ボイスチェンジャー（RVC）`: モデル選択、実行環境・モデルの取得、ワーカー設定を表に出します（高度な設定の`RVC_BLOCK_MS`は検索か「すべて表示」から到達できます）。
- **初回セットアップへの影響**: ASRと翻訳モデルの既定ダウンロードを押しつけず、マイクとWindows仮想ケーブルの確認を出したうえで、「設定」→「ボイスチェンジャー（RVC）」への案内を示します。

#### 3.2.3 翻訳（`translation`）

- **中心となる使い方**: 自分のマイク（`transcription_send`）と相手の声（`transcription_receive`）を双方向に翻訳（`translation`）し、VRChatチャットボックス（`vrchat`）と字幕（軸1に応じたVRまたはデスクトップ字幕）へ出します。
- **メインスイッチ**: `translation`、`transcription_send`、`transcription_receive`（3個）。役割が重なっていた旧`basic`と旧`multilingual`を、意図が明確な1つの用途に統合します。
- **`tts`を既定で同梱しない理由**: `speech.cpp`のローカルTTSはGPUと仮想マイクを要し、`FirstRunSetupController.tsx`でも既定は「インストールしない（`SKIP`）」です。基本の翻訳用途に`tts`を同梱すると、チャットボックスと字幕だけで翻訳したい利用者にも仮想マイク案内や40行超のTTS設定が出てU-12が再発します。翻訳結果を声で読み上げたい利用者は`translation`＋`nonverbal`を組み合わせる（または「ほかの機能」からTTSを使う）構成を基本とし、専用の声付き翻訳プリセットを残すかは`★3`の選択肢（c）で判断を仰ぎます。
- **設定ページ**: `translation`、`transcription`、`vrchat`、`vr`（字幕）、`device`と常時表示ページ。
- **ページ内部（U-12への対処）**:
  - `翻訳`: エンジン選択と現在使っている方式（既定はローカルCTranslate2モデルと計算装置）を表に出し、外部API・ローカルLLM11種とカスタムカタログは1つの折りたたみ「APIやローカルLLMを追加」にまとめます（キー登録済みまたは選択中の提供元は自動で開きます）。
  - `音声認識（ASR）`: エンジン選択と現在使っている方式（既定は同梱`speech.cpp`とモデル）を表に出し、クラウドAPI4種は1つの折りたたみ「クラウドAPIを使う」にまとめ、フィルター・タイミング・リアルタイムサーバー詳細は「詳細設定」のままにします。
- **初回セットアップへの影響**: `setupSources`は`{ mic: true, speaker: true }`となり、マイク、VRChat／OSC、ローカルASRモデル（必要なら聞き取りモデルも）、既定ローカル翻訳モデルの準備を案内します。

#### 3.2.4 アクセシビリティ（`accessibility`）：実態の率直な確認

`accessibility`をプリセットに入れるべきかを判断するため、2026-11-30時点のコードベースに**実際にある**アクセシビリティ関連設定と**まだない**機能を漏れなく整理します（`ACCESSIBILITY.md`、`Appearance.tsx`、`Vr.tsx`、`DesktopCaptionOverlay.tsx`、`themes.ts`、`Hotkeys.tsx`、`Ocr.tsx`）。

| 支援の領域 | 2026-11-30時点でアプリにある設定・機能 | まだ実装されていないもの（既知の不足） |
|---|---|---|
| 聞こえの支援 | 聞き取り（`transcription_receive`）、マイク入力（`transcription_send`）、4色分けの話者分離（`themes.ts`、`caption_overlay.rs`）、デスクトップ字幕（`OVERLAY_DESKTOP`、文字サイズ16〜72 px、不透明度0〜100%、表示時間1〜60秒、上下配置とCtrlドラッグ）、VR字幕（`OVERLAY_SMALL_LOG`、`OVERLAY_LARGE_LOG`、大きさ・不透明度・時間・フォント）、OBS字幕 | 話し声以外の音注記（`[拍手]`など、`#386`、未実装）。会話ログ新着時のスクリーンリーダー向け自動読み上げ通知（`ACCESSIBILITY.md`） |
| 話すことの支援 | テキスト読み上げ（`tts`）、Quick Chat（`open_quick_chat`）、停止とミュート（`stop_voice`、`toggle_voice_mute`）、実験的機能の定型文（`saved_phrases`） | 定型文の正式卒業（実験的機能のまま、既定オフ） |
| 見え・読みの支援 | チャット読み取り（`ocr`、小さなVRChat吹き出しを拡大可能なログと字幕へ取り込む）、`UI_SCALING`（40〜200%）、`TEXTBOX_UI_SCALING`（40〜200%と`A−`／`A＋`）、`FONT_FAMILY`、`TRANSPARENCY`（40〜100%）、`CONVERT_MESSAGE_TO_HIRAGANA`、`CONVERT_MESSAGE_TO_ROMAJI`（`デザイン`→`詳細設定`内）、6種のダークテーマとOKLCHカスタム配色（WCAG AA 4.5:1文字・3:1境界とフォーカスを自動確保） | ライトテーマ、専用ハイコントラストテーマ、OSハイコントラスト（強制カラー）追従（`ACCESSIBILITY.md`）、OCR読み取り文のTTS読み上げ、アプリ内の「動きを減らす」スイッチ（OSの`prefers-reduced-motion: reduce`追従のみ） |

**棚卸しからの率直な結論**: [ADR-011](../../adr/adr-011-astarot-brand-and-multimodal-accessibility.md)（4節）は、アクセシビリティを1機能ではなく横断的な要件と位置づけており、必要とする支援は人によって大きく異なります。2026-11-30時点のASTAROTには、アクセシビリティ専用の独立設定（ハイコントラストテーマ、アプリ内モーション抑制スイッチ、音注記、OCR読み上げ）がまだ少なく、発話支援は`nonverbal`と重なり、基本的な文字拡大とテーマはすでに全利用者の`デザイン`に出ています。

一方で、`translation`・`nonverbal`・`voice_changer`のどれでもきれいに覆えない現実の支援用途が1つあります。**翻訳もTTSも使わず、相手の声のリアルタイム字幕、チャット吹き出しの読み取り、話者分離、文字の読みやすさ調整を前面に出したい利用**（ろう・難聴、弱視・読みやすさ重視の利用者）です。

したがってアクセシビリティのプリセットを設ける場合（`★3`）は、過剰な約束を避けて**字幕・読み取り支援**（`accessibility` / `字幕・読み取り支援`）として中身を明確にします。

- **メインスイッチ**: `transcription_receive`、`ocr`（2個。受け取り側の支援に特化し、話す支援が要る場合は`nonverbal`、翻訳が要る場合は`translation`と組み合わせます）。
- **設定ページ**: `transcription`、`ocr`、`vr`（字幕）、`device`、および常時表示の`appearance`と`hotkeys`。
- **ページ内部**: 普段「詳細設定」に畳まれている読みやすさ関連設定を表に出します。
  - `デザイン`: `TEXTBOX_UI_SCALING`（ログの文字サイズ）、`FONT_FAMILY`、読みの補助（`CONVERT_MESSAGE_TO_HIRAGANA`、`CONVERT_MESSAGE_TO_ROMAJI`）を「詳細設定」の外へ出します。
  - `字幕とVR`: 選んだ利用環境（`vr`または`desktop`）の字幕文字サイズ、不透明度、表示時間、`OverlayFontFamily`を「詳細設定」の外へ出します。
  - `音声認識（ASR）`: 聞き取りモデルと並べて話者分離を見える位置に出し、`transcription_send`が対象外ならマイク専用項目を隠します。
- **初回セットアップへの影響**: `setupSources`は`{ mic: false, speaker: true }`（聞き取りモデル1本、マイク未検出警告なし）とし、OCRモデルを案内します。さらに`★1`で安全な表示既定値の任意提案を採る場合のみ、確認チェック付きで見やすい初期値（例: デスクトップ字幕`font_size: 36`、`opacity: 0.8`、`UI_SCALING: 120`）を提案します。

#### 3.2.5 デスクトップ環境（`desktop`）

- **表に出すもの**:
  - `字幕とVR`（`desktop`時はデスクトップ項目を先頭に配置）: `DesktopCaptionOverlay`（`OVERLAY_DESKTOP`、位置、文字サイズ、表示時間、不透明度、`IO_FLOW_OVERLAY_SETTINGS`）と`OverlayFontFamily`。
  - `デザイン`: システムトレイの説明と`TrayCompanion`（六芒星オーバーレイのスイッチ、隠す端、モニター）。
  - `ホットキー`: デスクトップでのウィンドウ切り替えに要る`open_quick_chat`と`toggle_vrct_visibility`。
  - 上部バーのクイック設定: 最前面固定（`ENABLE_FOREGROUND`）とVRChatマイクミュート同期。
- **隠すもの（オンまたは変更済みの場合は除く）**:
  - `OVERLAY_SMALL_LOG`、`OVERLAY_LARGE_LOG`、VR字幕の3D位置・回転・拡大編集、サンプル送信、`SteamVrAutoLaunch`、`VOICE_TYPING_MODE`（OpenVRの`steam.app.*`ウィンドウ検索を使うため）、実験的VR UI（`OVERLAY_VR_PANEL`）への案内。
  - 上部バーのクイック設定のVR字幕オーバーレイスイッチ（`useOverlayQuickToggle`はVR字幕のみを操作するため）。
- **環境の制約**: `src-tauri/src/caption_overlay.rs`（`platform_supported`）と`src-tauri/src/companion.rs`のとおり、デスクトップ字幕と六芒星の画面端監視はWindowsおよびLinuxのX11／XWaylandでのみ動作し、ネイティブWaylandでは使えません。デスクトップ環境を選んだ場合も、ネイティブWaylandでの制限案内は隠さず表示します。

#### 3.2.6 VR環境（`vr`）

- **表に出すもの**:
  - `字幕とVR`: VR 1行字幕（`OVERLAY_SMALL_LOG`）と複数行字幕（`OVERLAY_LARGE_LOG`）、`SteamVrAutoLaunch`、3D位置・回転・拡大・不透明度・表示時間の編集、`OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES`、`VOICE_TYPING_MODE`、`OverlayFontFamily`、実験的VR UI（`OVERLAY_VR_PANEL`）への案内。
  - 上部バーのクイック設定: VR字幕オーバーレイ、VRChatマイクミュート同期、VRChat接続状態。
- **折りたたむ・隠すもの（オンまたは変更済みの場合は除く）**:
  - `DesktopCaptionOverlay`（`OVERLAY_DESKTOP`と詳細）は「詳細設定」へ移すか、オフの間は隠します。
  - `デザイン`の`TrayCompanion`（六芒星オーバーレイ）は画面端ポインター監視がデスクトップ操作向けであるため、オフの間は「詳細設定」へ折りたたみます。システムトレイ常駐の説明は毎回の起動で共通のため残します（`#1453`）。

### 3.3 提案するプリセット構成表

#### 軸1: 利用環境（`USAGE_ENVIRONMENT`、単一選択）

| ID | 英語の表示名と説明 | 日本語の表示名と説明 | 変わる範囲 |
|---|---|---|---|
| `vr` | VR: "Using a VR headset with SteamVR overlays" | VR: 「VRヘッドセットとSteamVRの字幕オーバーレイを使う」 | VR字幕群、SteamVR自動起動、VR音声タイピング、VR UI案内、クイック設定のVR字幕を表示。オフのデスクトップ字幕と六芒星を折りたたみ・非表示 |
| `desktop` | Desktop: "Playing on a monitor without a VR headset" | デスクトップ: 「VRヘッドセットなしでモニター画面で使う」 | デスクトップ字幕、入出力フロー表示、六芒星オーバーレイ、デスクトップ向けホットキーを表示。オフのSteamVR群とクイック設定のVR字幕を非表示 |
| `both` | VR and desktop: "Switching between VR and desktop" | VRとデスクトップ: 「VRとデスクトップの両方で使う」 | VRとデスクトップの両方の字幕・オーバーレイを表示（既存利用者の移行先および初回未選択時の既定） |

#### 軸2: 用途（`USAGE_PRESETS`、複数選択の和集合。`all`のみ排他）

| ID | 英語の表示名と説明 | 日本語の表示名と説明 | メインスイッチ | プリセット固有のタブ | 利用者が体感できる違い |
|---|---|---|---|---|---|
| `translation` | Translation: "Speak and hear across languages with captions and chatbox" | 翻訳: 「自分の声と相手の声を翻訳し、字幕とチャットボックスに出す」 | `translation`、`transcription_send`、`transcription_receive` | `translation`、`transcription`、`vrchat`、`vr`、`device` | 双方向の音声・文字翻訳。ローカル方式を前面にしAPI群を折りたたみ。初回セットアップはマイクと聞き取りの両方を準備 |
| `nonverbal` | Silent (text and TTS): "Talk by typing and text to speech; read others' voices and chat" | 無言勢: 「声を出さずに文字と読み上げで話し、相手の声やチャットを読む」 | `tts`、`transcription_receive`、`ocr` | `tts`、`ocr`、`transcription`、`vrchat`、`vr`、`device` | 自分の声のASRなし。TTS・仮想マイク・Quick Chat・OCR・聞き取りが中心。初回はマイク警告を省きTTSを提案 |
| `voice_changer` | Voice changer (RVC): "Speak in a changed voice through RVC" | ボイチェン勢: 「RVCで自分の声を変えて話す」 | `rvc` | `rvc`、`device` | 単一スイッチのRVC特化でマイクと音声経路に集中。不要な翻訳・ASR・チャットボックスを排除 |
| `accessibility` | Captions and reading support: "Live captions, chat reading and larger text without translation" | 字幕・読み取り支援: 「翻訳なしで相手の声の字幕、チャット読み取り、文字の読みやすさを整える」 | `transcription_receive`、`ocr` | `transcription`、`ocr`、`vr`、`device` | 翻訳・TTSなしの受け取り支援。ログ文字サイズ、読みの補助、話者分離、字幕の視認性設定を折りたたみの外へ昇格 |
| `all` | Everything: "Every switch, settings page and advanced section" | すべて表示: 「すべてのスイッチ、設定ページ、詳細項目を出す」 | 全6個 | 全プリセットタブ＋`advanced_settings`、`experimental_features` | ページ内部の絞り込みも外した完全表示。上級設定や切り分け向け |

個別用途はいずれもスイッチ、タブ、ページ内部、初回セットアップの振る舞いが明確に異なります。設定タブのないスイッチや、マイク／スピーカーを使うのに`device`がない状態もなくなります。

### 3.4 ページ内部の絞り込みと変更済み設定の保護（U-12への対処）

見つけやすさと安全性を損なわずにU-12（`#1509`）を解消するため、`all`以外の個別プリセットではタブ絞り込みに加えて次のページ内部ルールを当てはめます。

1. **翻訳・音声認識の方式折りたたみ**: エンジン選択と現在使っている方式（既定はローカル）を表に出し、使っていない方式（`翻訳`の外部API・ローカルLLM11種、`音声認識`のクラウドAPI4種）は1つの`<SetupSection>`（「APIやローカルLLMを追加」「クラウドAPIを使う」）にまとめ、設定済み件数を1行要約に出します。
2. **入力方向の絞り込み**: `transcription_send`が対象外かつオフのとき（`nonverbal`や`accessibility`単独）、マイク専用認識項目（マイクモデル、単語フィルター、マイクタイミング）と`デバイス`のマイク感度を折りたたむか隠します（`voice_changer`併用時はマイクを維持）。`transcription_receive`が対象外かつオフのとき（`voice_changer`単独）、スピーカーのループバックとスピーカータイミングを隠します。
3. **利用環境の絞り込み**: `desktop`では`字幕とVR`のVR専用節とクイック設定のVR字幕トグルを隠し、`vr`では`DesktopCaptionOverlay`と`TrayCompanion`（六芒星）を「詳細設定」へ畳みます。
4. **`アプリ`グループの扱い（`高度な設定`と`実験的機能`）**: 個別プリセットでは`updater`と`about_vrct`を`アプリ`グループに残し、`advanced_settings`と`experimental_features`は「すべて表示」またはメニュー末尾の小さな「高度な設定・実験的機能」開閉の奥へ移します（`★4`）。
5. **変更済み設定の自動表示ルール（プリセットが隠す項目を利用者が変更していた場合）**:
   - **オンのスイッチは隠さない**: `#554`から継続（`isSwitchShown(..., active || pending || lead)`）。
   - **開いているページは隠さない**: `#554`から継続（`isTabShown(..., selected)`）。
   - **設定済みの内部節・ページは自動で出す**: APIキーを保存済み（`AUTH_KEYS`、`TRANSCRIPTION_AUTH_KEYS`）、クラウド／ローカルLLMを選択済み、`desktop`中にVR字幕（`OVERLAY_SMALL_LOG`／`OVERLAY_LARGE_LOG`）がオン、`vr`中に`OVERLAY_DESKTOP`または`TRAY_COMPANION_HEXAGRAM`がオン、あるいは`高度な設定`や`実験的機能`で1つ以上オン（`WEBSOCKET_SERVER`、`OBS_BROWSER_SOURCE`、`OVERLAY_VR_PANEL`、`saved_phrases`など）の場合、該当する節またはページは狭いプリセットでも**自動で表示**します。利用者が自分で設定した項目を見失わず、プリセットを切り替えずに戻せます。
   - **設定検索は常に全件対象**: `useConfigSearch.ts`はプリセットに関係なく全ページ・全項目を検索し、選んだ結果のページと折りたたみを開きます（`revealSetting.ts`）。

### 3.5 初回セットアップとの連動（U-02への対処）と常設セレクター

Issue `#1512`（U-02）では、初回起動時にセットアップを自動で開き、最初にUI言語と用途を尋ねることが提案されています。

- **ステップ1（言語と使い方の選択。モデル準備の前に1画面で完結）**:
  1. **UI言語**（`UI Language / 言語`）: English／日本語の選択。選んだ瞬間に画面言語が切り替わり、以降の案内を利用者の言語で読めます。
  2. **利用環境**（`どこでASTAROTを使いますか`）: `VR`／`デスクトップ`／`両方`の単一選択。
  3. **用途**（`何に使いますか。いくつ選んでもかまいません。`）: `翻訳`、`無言勢`、`ボイチェン勢`、`字幕・読み取り支援`の複数選択カードと、控えめな「すべて表示」の選択肢。
- **ステップ2（選んだ内容に合わせた状態確認とモデル準備）**: ステップ1の結果を即座に反映します（`nonverbal`／`accessibility`でマイク警告を省く、選んだ用途に合うASR・翻訳・TTSモデルを初期選択する、`nonverbal`／`voice_changer`でWindows仮想マイク案内を出すなど）。
- **選ばずに閉じた（「あとで」）場合の既定値**: 何も選ばずに閉じたときは`USAGE_ENVIRONMENT = "both"`、`USAGE_PRESETS = ["translation"]`とします。旧`["basic"]`に最も近く、VRとデスクトップのどちらの字幕も先走って隠さないためです（別案は`★6`）。
- **設定画面の常設セレクター**: `UsagePresetSelector.tsx`は引き続き設定サイドバーの最上部に置きます（`#554` Q-13を維持）。閉じているときは「`VR・翻訳`」「`デスクトップ・無言勢`」のように2軸を1行で要約し、開くと上に利用環境の3択、下に用途のチェックボックスを並べます。

## 4. 移行と後方互換性

新しいプリセット構成へ更新したとき、既存のどの利用者も、それまで見えていたスイッチや設定ページを失わないようにします。

### 4.1 2026-11-30時点の`USAGE_PRESETS`から新構成への対応表

| 既存の保存値（`USAGE_PRESETS`） | 移行後の`USAGE_ENVIRONMENT` | 移行後の`USAGE_PRESETS` | スイッチの変化（旧 → 新） | タブの変化（旧 → 新、常時表示を除く） |
|---|---|---|---|---|
| キーなし（`#554`以前の保存） | `"both"` | `["all"]` | 全6個 → 全6個 | すべて → すべて |
| `["all"]`（または`"all"`を含む配列） | `"both"` | `["all"]` | 全6個 → 全6個 | すべて → すべて |
| `["basic"]` | `"both"` | `["translation"]` | `translation`、`transcription_send`、`transcription_receive` → 同一（3個） | `translation`、`transcription`、`vrchat`、`vr`、`device` → 同一（5個） |
| `["nonverbal"]` | `"both"` | `["nonverbal", "translation"]` | `translation`、`transcription_receive`、`tts`、`ocr` → `transcription_send`が追加（上位集合・欠落なし） | `translation`、`transcription`、`vrchat`、`vr`、`tts`、`ocr` → `device`が追加（上位集合・欠落なし） |
| `["multilingual"]` | `"both"` | `["translation", "nonverbal"]` | `translation`、`transcription_send`、`transcription_receive`、`tts` → `ocr`が追加（上位集合・欠落なし） | `translation`、`transcription`、`vrchat`、`vr`、`tts` → `ocr`、`device`が追加（上位集合・欠落なし） |
| `["voice_changer"]` | `"both"` | `["voice_changer", "translation"]` | `rvc`、`translation`、`transcription_send` → `transcription_receive`が追加（上位集合・欠落なし） | `rvc`、`device`、`vrchat`、`translation` → `transcription`、`vr`が追加（上位集合・欠落なし） |
| 複数選択（例: `["nonverbal", "voice_changer"]`） | `"both"` | 各IDの移行先の和集合（重複除去・正規順） | 移行先の和集合（厳密な上位集合） | 移行先の和集合（厳密な上位集合） |
| 新規導入（`config.json`なし、または読めない） | `"both"`（初回ステップ1で変更可） | `["translation"]`（初回ステップ1で変更可） | 選ぶまで旧`basic`と同じ3個 | 選ぶまで旧`basic`と同じ5タブ |

旧`["nonverbal"]`を`["nonverbal", "translation"]`へ移すのは、旧`nonverbal`に含まれていた翻訳スイッチを既存利用者が失わないようにするためです。翻訳を使わない利用者は`翻訳`のチェックを外せば`transcription_send`も消せます（より厳密な1対1移行との比較は`★5`で扱います）。

### 4.2 設定キーとダウングレード時の安全性

- `USAGE_PRESETS`は文字列配列のまま維持し、利用環境用に`USAGE_ENVIRONMENT`（`"vr" | "desktop" | "both"`、既定`"both"`、即時保存、`/get/data/usage_environment`および`/set/data/usage_environment`）を追加することで、既存キーの型互換性を保ちます。
- `native/core/src/config/persistence.rs`の読み込み処理で、`USAGE_PRESETS`に旧ID（`basic`、`multilingual`）が含まれる場合、または既存ファイルに`USAGE_ENVIRONMENT`がない場合に一度だけ表のとおり移行します。
- ダウングレード耐性: 旧版が新版の設定ファイルを読んだ場合、旧版の`schema.rs`は未知のキー`USAGE_ENVIRONMENT`を無視し、`USAGE_PRESETS`の未知ID（`translation`、`accessibility`）を除去します。残りが空でも異常終了せず旧版の既定値にフォールバックします。

## 5. 判断が要ること

以下の7点は実装Issueを起票する前に保守担当者の決定が要ります。この文書では決定していません。

### ★1 プリセットの役割（と変更済みの非表示項目の扱い）

- **背景**: 現行のプリセットは表示フィルター（`usagePresets.ts`）と初回セットアップのASR入力元ヒント（`firstRunSetup.ts`）だけを担います。設定の情報過多（U-12）がある一方、[PRODUCT.md](../../../PRODUCT.md)はマイク・ダウンロード・送信・音声経路の自動変更を禁じています。
- **選択肢**:
  - **（a、推奨）常設の表示フィルター＋初回セットアップ案内＋初回限定・同意付きで安全な表示既定値を提案**: スイッチ、タブ、ページ内部を常時絞り込み、初回セットアップの確認項目と推奨モデルを合わせます。あとからの切り替えで設定値は変えず、変更済み・オンの項目は自動表示します。初回セットアップの中でだけ、送信やマイクに影響しない表示設定（例: `desktop`のデスクトップ字幕オン、`vr`のVR字幕オン、`accessibility`の文字36 px・不透明度80%）を明示チェック付きで提案します。
  - **（b）純粋な表示フィルター＋初回セットアップのモデル案内のみ**: 常設の表示フィルター、変更済み項目の自動表示、初回モデル案内は（a）と同じにし、初回セットアップ内でも表示設定の初期値提案はしません。
  - **（c）初回1回限りのテンプレート適用のみ**: 初回セットアップで1回だけ初期値を当て、その後の常設表示フィルターは廃止します。U-12の常時の情報過多は解消しません。

### ★2 プリセットの構造（直交する2軸か、平坦な一覧か）

- **背景**: 保守担当者の方向案には利用環境（`desktop`、`vr`）と用途（`nonverbal`、`voice_changer`、`translation`、`accessibility`）が混在し、VRChatでは両者を自由に組み合わせます（例: VR＋ボイチェン＋翻訳）。
- **選択肢**:
  - **（a、推奨）直交する2軸（利用環境 × 用途）**: 単一選択の利用環境（`vr`、`desktop`、`both`）と、複数選択の用途（`translation`、`nonverbal`、`voice_changer`、`accessibility`、および排他的な`all`）を分けます。組み合わせ爆発を防ぎ、どの環境と用途の組み合わせも明確になります。
  - **（b）平坦な複数選択タグ一覧**: `USAGE_PRESETS`1配列に環境タグ（`desktop`、`vr`）と用途タグ（`translation`、`nonverbal`、`voice_changer`、`accessibility`、`all`）を並べます。設定キーは増えませんが、環境タグを1つも選ばない曖昧な状態が生じ、異質な概念が1つのチェックリストに混ざります。
  - **（c）平坦な単一選択一覧**: 6〜8個の複合プリセットから1つだけ選びます。選択UIは最も単純ですが、VR＋RVC＋翻訳のような併用利用者を「すべて表示」へ追い出す結果になります。

### ★3 最終的なプリセット一覧とアクセシビリティ独立プリセットの是非

- **背景**: 2026-11-30時点のコード棚卸しでは、アクセシビリティ専用の独立設定（ハイコントラストテーマ、アプリ内モーション抑制、音注記`#386`、OCR読み上げ）がまだ少なく、[ADR-011](../../adr/adr-011-astarot-brand-and-multimodal-accessibility.md)もアクセシビリティを横断要件と定めています。一方、翻訳やTTSなしで「聞き取り字幕＋OCR＋文字の読みやすさ」を前面に出す使い方はほかの用途だけでは覆えません。
- **選択肢**:
  - **（a、推奨）利用環境3種＋用途4種（＋すべて表示）**: 利用環境は`vr`、`desktop`、`both`。用途は`translation`（翻訳）、`nonverbal`（無言勢）、`voice_changer`（ボイチェン勢）、`accessibility`（字幕・読み取り支援: 聞き取り、OCR、字幕、話者分離、ログ文字サイズ、読みの補助を表に出す）、および`all`（すべて表示）。
  - **（b）単独の`accessibility`プリセットは見送る**: 当面は利用環境3種＋用途3種（`translation`、`nonverbal`、`voice_changer`）＋`all`とし、ハイコントラストテーマ・音注記`#386`・OCR読み上げなど専用機能がそろってから再検討します（ADR-011の横断方針を維持）。
  - **（c）声付き多言語翻訳（`multilingual_voice`）を5つ目の用途として残す**: （a）に加え、声で話して翻訳しTTSで読み上げる用途（旧`multilingual`相当）を独立させ、`translation`＋`nonverbal`の併用を不要にします。

### ★4 ページ内部の絞り込みとアプリグループ（高度な設定・実験的機能）の表示（U-12／#1509）

- **背景**: Issue `#1509`（U-12）では、タブ単位の絞り込みだけでは`basic`でも12タブ（高度な設定・実験的機能を含む）と100超のページ内要素が残ることが課題になりました。
- **選択肢**:
  - **（a、推奨）ページ内部を絞り、個別プリセットでは`高度な設定`と`実験的機能`も折りたたむ**: 個別プリセットでは使っていないエンジン／API方式を1つの「APIを追加」折りたたみへまとめ、対象外のマイク・スピーカー・VR・デスクトップ節を隠し、サイドバーの`advanced_settings`と`experimental_features`も「すべて表示」または末尾の小さな開閉の奥へ移します。ただし利用者が設定済み・オンにした節やページは自動表示し、検索は常に全件対象とします。
  - **（b）ページ内部のみ絞り、`高度な設定`と`実験的機能`は常時表示を維持**: ページ内部のAPI折りたたみと環境／入力方向の絞り込みだけを採り、ログ・設定フォルダー・VR UIへすぐ届くよう`advanced_settings`と`experimental_features`は`ALWAYS_SHOWN_TABS`のままにします。
  - **（c）プリセットはタブとスイッチ単位にとどめる**: ページ内部の絞り込みはプリセットに連動させず、`#1509`は全利用者共通のページ内折りたたみだけで対処します。

### ★5 既存利用者の移行方針（`USAGE_PRESETS`）

- **背景**: 0.7.0-betaの利用者の`config.json`には、`["basic"]`、`["nonverbal"]`、`["multilingual"]`、`["voice_changer"]`、その組み合わせ、または`["all"]`が保存されています。
- **選択肢**:
  - **（a、推奨）欠落のない上位集合マッピング（4.1の表）**: `basic`→`both`＋`["translation"]`、`nonverbal`→`both`＋`["nonverbal", "translation"]`、`multilingual`→`both`＋`["translation", "nonverbal"]`、`voice_changer`→`both`＋`["voice_changer", "translation"]`、`all`／キーなし→`both`＋`["all"]`。どの既存利用者も見ていたスイッチとページを失いません。
  - **（b）既存設定ファイルはすべて`both`＋`["all"]`へ移行**: 何も隠れないため最も安全ですが、既存の`basic`利用者がU-12の整理の恩恵を受けるには手動で選び直す必要があります。
  - **（c）厳密な1対1移行＋保存済みオーバーレイからの環境推定**: 保存済みの`OVERLAY_SMALL_LOG`・`OVERLAY_LARGE_LOG`・`OVERLAY_DESKTOP`から`vr`／`desktop`／`both`を推定し、`nonverbal`→`["nonverbal"]`、`voice_changer`→`["voice_changer"]`へ1対1で移します。移行後の見た目はすっきりしますが、翻訳を併用していた旧`nonverbal`／`voice_changer`利用者は`翻訳`を付け直す手間が出る場合があります（`ENABLE_TRANSLATION`やAPIキーによる自動表示で緩和可能）。

### ★6 初回セットアップの自動起動、文言、未選択時の既定値（U-02／#1512）

- **背景**: 現行の初回セットアップは自動で開かず（`#935`）、UI言語も用途も尋ねません。Issue `#1512`（U-02）は、初回に自動で開いてステップ1で言語と用途を尋ねる案を出しています。
- **選択肢**:
  - **（a、推奨）利用データの確認の直後に自動で開き、未選択（「あとで」）の既定値は`both`＋`["translation"]`**: `#935`の手動起動方針を改め、ステップ1で言語・利用環境・用途を選んだうえでステップ2のモデル準備へ進めます。選ばずに閉じたときは`both`＋`["translation"]`にします。
  - **（b）手動起動（`#935`）を保ち、開いたセットアップ内にステップ1を追加**: 空状態カードのボタンから開いたときにだけ言語・利用環境・用途を尋ねます。未選択時の既定値は`both`＋`["translation"]`です。
  - **（c）自動で開き、未選択時の既定値は`both`＋`["all"]`**: 自動起動は（a）と同じですが、選ばずに閉じた場合は絞り込まず「すべて表示」にします。

### ★7 設定メニューのグループ分けとおしゃべりAIの配置（U-26／#1539、PR #1255、PR #1555）

- **背景**: `basic`（および新案の`translation`単独）では`tts`、`rvc`、`ocr`が隠れ、`saved_phrases`は実験的機能（既定オフ）のため、「声と読み取り」グループに`talk_ai`1ページだけが残ります（U-26、`#1539`）。2026-11-30のPR `#1555`では、PR `#1255`の決定どおり`talk_ai`を「声と読み取り」に残す判断が下されています。
- **選択肢**:
  - **（a、推奨）PR #1255とPR #1555の決定を維持**: 4グループ構成と`talk_ai`の「声と読み取り」（`ALWAYS_SHOWN_TABS`）配置を保ち、`UsagePresetSelector`も設定サイドバー最上部（2軸対応）のままにします。`translation`単独時に「声と読み取り」が1ページになる点は、場所の一貫性と2026-11-30の決定を優先して許容します。
  - **（b）PR #1555とPR #1255を再検討する**: `talk_ai`を「会話の基本」へ移す（または`ALWAYS_SHOWN_TABS`から外して選択可能な用途にする）ことで、`tts`・`rvc`・`ocr`・`saved_phrases`がすべて隠れるときに`visibleMenuGroups`が「声と読み取り」グループごと省くようにします。U-26は完全に解消しますが、PR `#1555`の決定（用途化の場合は`#388`卒業後の常時表示方針も）を見直す必要があります。
  - **（c）動的にグループを移す**: 「声と読み取り」にほかの表示ページがある間はそこへ置き、1件だけのときは「会話の基本」へ移します。プリセットでタブの居場所が変わると空間記憶を壊すため、（a）では採っていません。

## 6. 実装Issue分解案（下書き）

以下の表は、`★1`〜`★7`が決まったあとに実装を分割するための下書きです。まだIssueは起票していません。

| 順序 | 候補Issue | 範囲 | 依存する決定 |
|---|---|---|---|
| 1 | 新プリセット構成のコアスキーマ、IPC、移行処理 | `USAGE_ENVIRONMENT`の追加（`★2`が（a）の場合）、`USAGE_PRESET_IDS`更新、`persistence.rs`の欠落なし移行、スキーマ・永続化・エンドポイントのテスト追加、`docs/spec/data-and-persistence.md`と`docs/spec/cross-cutting.md`の更新 | `★2`、`★3`、`★5` |
| 2 | UIプリセット定義、セレクター、サイドバー表示 | `usagePresets.ts`の刷新、`UsagePresetSelector.tsx`の2軸化、変更済み項目の自動表示判定ヘルパー、`★4`／`★7`のサイドバールール適用（`locales/en.yml`、`locales/ja.yml`） | 候補1、`★1`、`★4`、`★7` |
| 3 | ページ内部とクイック設定の絞り込み（U-12／`#1509`） | `翻訳`、`音声認識（ASR）`、`字幕とVR`、`デバイス`、`デザイン`、`ホットキー`、`RightSideComponents`への環境・用途絞り込み適用（変更済み・オンの自動表示と全件検索を維持） | 候補2、`★1`、`★4` |
| 4 | 初回セットアップのステップ1（UI言語・利用環境・用途、U-02／`#1512`） | 自動起動方針の反映、`FirstRunSetupController.tsx`へのステップ1追加、ステップ2の状態確認と推奨モデル連動（マイク警告の省略、TTS初期選択、仮想マイク案内、`★1`次第で安全な表示初期値提案） | 候補2、`★1`、`★6` |
| 5 | テストと画面・キーボード検証 | 全プリセット組み合わせ・移行・変更済み項目自動表示の単体テスト、狭いウィンドウ・キーボードフォーカス・長い日本語ラベルの検証（`DESIGN.md`） | 候補1〜4 |
| 6 | 利用者ガイド（`site/`）と`ACCESSIBILITY.md`の更新 | 新プリセット名、利用環境切り替え、初回セットアップの流れに合わせたガイドとスクリーンショットの更新、`accessibility`プリセットや表示初期値が入る場合は`ACCESSIBILITY.md`も同期 | 候補3、4 |

## 7. 対象外と関連する進行中作業

- **設定プロファイルの丸ごと切り替え**: デバイス、音声経路、モデル、OSC接続先をセットで切り替えるプロファイル機能は引き続き対象外です（`#554`）。
- **プリセット表示範囲を超える新しいアクセシビリティ機能**: ライトテーマやハイコントラストテーマ、OS強制カラー対応、音注記（`#386`）、OCR読み上げ、スクリーンリーダーのライブリージョン通知は別課題として扱い、本見直しは現行コードにある設定の整理に絞ります。
- **無関係な設定ページの移動**: アップデートチャンネルの`実験的機能`から`アップデート`への移動（`#1537`）、マイク選択の統合（`#1510`）、おしゃべりAI代理会話モード（`#980`、`#1093`、PR `#1560`）は別個に進めます。
- **VR UIの通信契約**: 2軸の導入はSteamVRオーバーレイとVR UIの通信契約（`vrPanelWire.ts`）を変えません。
