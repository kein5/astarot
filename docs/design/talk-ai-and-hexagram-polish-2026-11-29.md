# Talk AI and hexagram overlay polish design (2026-11-29)

[日本語版](#おしゃべりaiと六芒星オーバーレイのブラッシュアップ設計2026-11-29日本語版)

Status: decided on 2026-11-29 (option (a) for each of `★1` to `★9`, recorded on PR #1497) and implemented through #1553, #1554, #1555, #1556, #1557, #1558 and #1559.
Related: Issue #388, Issue #355, Issue #536, Issue #1402, PR #911, PR #969, PR #1453, PR #1454, [ADR-018](../adr/adr-018-talk-ai-through-external-services.md), [DESIGN.md](../../DESIGN.md), [PRODUCT.md](../../PRODUCT.md).

## 1. Purpose and scope

Both Talk AI (`talk_ai`, Issue #388) and the tray companion's hexagram overlay (`TRAY_COMPANION_HEXAGRAM`, Issue #355) graduated from experimental features to regular features on 2026-11-29 (PR #1454 and PR #1453). Because both features were built while experimental and before several architectural shifts landed (the separate settings window in #1236, always-on tray residency in #1453, the Dark Plum and Lilac brand palette, and the Motion kit in #1378), friction points and gaps remain in their look, ergonomics and end-to-end flow.

This document records the verified current state of both features on `develop` as of 2026-11-29, proposes concrete polish designs aligned with [DESIGN.md](../../DESIGN.md) and [ADR-018](../adr/adr-018-talk-ai-through-external-services.md), lists open maintainer decisions (`★1` to `★9`) without deciding them, and outlines a draft issue breakdown for implementation.

## 2. Current state (as of 2026-11-29)

### 2.1 Talk AI (#388, PR #1454, ADR-018)

Talk AI connects to an external realtime conversation service (`native/talk-ai`, `native/core/src/controller/talk_ai.rs`) so the user can speak with an AI and optionally share the screen. The app runs no conversation model itself.

- **Graduation and gate**: PR #1454 removed `EXPERIMENTAL_FEATURES.talk_ai`. There is no feature switch; explicit consent at every start (`/set/enable/talk_ai` with `provider`, `destination` and `consent.audio: true`) and a separate consent for screen sharing (`/set/enable/talk_ai_screen`) gate sending. The Talk AI page sits under Settings → "Voice and reading" for every usage preset (`ALWAYS_SHOWN_TABS`).
- **Stop guarantees (ADR-018)**: Sending audio requires `indicator_visible: true` (`/set/enable/talk_ai_audio`). Microphone transcription stops while Talk AI holds the microphone (`Core::microphone`). Changing the destination, closing the app or stopping screen sharing ends the conversation.
- **Multi-window gap after #1236**: In desktop runs, Settings opens in its own window (`SettingsWindowApp.tsx`), while `TalkAiIndicator` is mounted only in `App.tsx` (the `main` window) and `TalkAiController` only in `MainRuntimeControllers.tsx`. Because `useTalkAiSession` keeps pending `audio`, `screen` and `partner` inside each window's own JavaScript store, starting a conversation from the settings window sets `audio` in the settings window (where `TalkAiIndicator` is not mounted), while `main` receives `/run/talk_ai_status` with `audio: null` and empty `partner`. As a result, the settings window draws no sending band, and the `TalkAiIndicator` effect that sends `/set/enable/talk_ai_audio` (and `/set/enable/talk_ai_screen`) does not fire reliably across the two windows.
- **Tray visibility gap after #1453**: ASTAROT now starts hidden in the tray on every run. If the user closes or hides the desktop windows while Talk AI is active, neither the tray menu, the control panel nor the desktop shows that voice or screen frames are leaving the PC.
- **Settings search and page layout**: `talk_ai` lives outside `config_page` in `locales/*.yml` and is omitted from `VALID_TABS` in `useConfigSearch.ts`, so settings search cannot find Talk AI or its settings. On `TalkAi.tsx`, the Conversation and Screen sharing sections do not use `data-settings-group` (#1233) or `<EnvReadout>`, the provider catalog sits above daily conversation controls, all four screen settings (`source`, `interval`, `long_edge`, `detail`) stay expanded at top level, and `TalkAiScreenDialog` omits `detail` despite its direct billing impact (Issue #388, 2026-11-23).
- **Implemented backend pieces not yet wired**: `native/talk-ai/src/gemini.rs` already implements Gemini Live on the shared session loop (PR #1092, PR #1457, PR #1458), and `SessionSettings` already accepts `instructions` and `voice`, but `native/core/src/controller/talk_ai.rs` exposes only `openai` and `vllm_omni` with empty instructions and default voice.

### 2.2 Hexagram overlay and control panel (#355, PR #911, PR #1453)

PR #1453 made tray residency, the tray menu and the control panel (`CompanionPanel`) unconditional on every run. Only the screen-edge hexagram handle keeps a switch (`TRAY_COMPANION_HEXAGRAM`, off by default) under Settings → "Appearance" → "Hexagram overlay", separate from the "System tray" section. Desktop captions follow their own setting only.

- **Trigger and hide (`src-tauri/src/companion.rs`)**: Hidden by default with no visible window. A polling thread checks `cursor_position()` every 80 ms (`WATCH_EVERY`) against a strip 14 px deep (`HOT_DEPTH`) and 158 px wide (`(STAR_PLATE + 8) * 2`) centered on the chosen edge's midpoint. The pointer must stay within 4 px depth (`STAY_STILL`) for 160 ms (`COME_OUT_AFTER`) to prevent false triggers when crossing between monitors (#563). Leaving the window plus 18 px (`STAY_MARGIN`) hides it after 450 ms (`HIDE_AFTER`).
- **Visual design and feedback (`CompanionHandle.tsx`, `CompanionHandle.css.ts`, PR #911)**: Half of an ASTAROT magic-circle hexagram (`OPEN_RADIUS = 58 px`) protrudes from the edge, exposing 3 of 6 switch triangles (`mic`, `translation`, `tts`, `rvc`, `listening`, `ocr`) with upright 13 px icons. Off is Off-White (`#FAFAFC`) outline and icon; on is Lilac (`#A47AF5`) outline, icon and 16% plate tint, with the same 2.4 px stroke width in both states (3.2 px when docked; maintainer decision in PR #911). The mouse wheel rotates 60 degrees per step; a one-time 5-second pill introduces the wheel (`TRAY_COMPANION_WHEEL_HINT_SHOWN`). Hovering a triangle (180 ms) docks its label pill; pressing toggles immediately and shows switching/failed/flash feedback. Hovering the center hexagon docks "Common settings" (edge choice, open main, open settings, open panel); pressing it opens the control panel.
- **Concrete gaps observed in the code**:
  - **Default right-edge orientation**: `FEATURES` is `["mic", "translation", "tts", "rvc", "listening", "ocr"]` and `baseRotation("right")` is 30 degrees. At `turns = 0`, the three triangles facing inward (120, 180 and 240 degrees) are `rvc`, `listening` and `ocr`, hiding `mic`, `translation` and `tts` behind the right edge until the user scrolls.
  - **Hidden state and rotation discoverability**: After the one-time wheel hint expires, nothing shows that three other switches exist or whether any hidden switch is currently on, and there is no click-based way to rotate without a mouse wheel. Rotation `turns` resets on reload.
  - **Edge geometry and hover corridor**: On `top` and `bottom` edges (`OUT_ALONG = 580 × 250 px`), `MENU_DISTANCE` is about 81 px, leaving 169 px for the "Common settings" card (which can clip vertically with long localized text), and angled triangle pills at `±60°` can overlap the hexagram plate. Moving from the center hexagon toward the "Common settings" card crosses the center triangle, which steals the dock if the pointer pauses for 180 ms.
  - **Abrupt hide and missing edge preview**: Entrance slides smoothly (`arrive`, 0.18 s), whereas hiding (`go_in`) hides the OS window immediately with no retract animation. Turning the hexagram on or changing edge/monitor in Settings gives no live peek on screen.
  - **Platform and panel gaps**: Clicking the handle on Windows still steals keyboard focus from games (Issue #355 constraint 2). On native Wayland, global cursor polling cannot read outside ASTAROT's windows, yet Settings → Appearance shows no warning. In `CompanionPanel.css.ts`, fallback colors still use the pre-brand navy hex values, `borderRadius` is 10 px instead of 12 px (`rounded.dialog`), and `panelState()` reports `idle` whenever `mic` is off even if `listening`, `tts`, `rvc` or `ocr` is on.

### 2.3 Shared architecture and boundary between the two features

The hexagram's six triangles map one-to-one to the six toggleable switches on the main screen (`MAIN_SCREEN_ORDER`). Talk AI intentionally has no toggle switch (PR #1454 decision 1) and requires explicit consent before each start (ADR-018). For that reason, Talk AI does not belong inside one of the six hexagram triangles. Instead, the two features meet cleanly through the tray ecosystem: the tray menu and the control panel (reachable both from the tray icon and from the hexagram's center hexagon) are the natural shared surface for monitoring and stopping an active Talk AI session alongside everyday switches.

## 3. Talk AI polish design

### 3.1 Multi-window indicator and session orchestration fix

This is an unconditional correctness fix required by the separate settings window (#1236) and ADR-018.

1. **Move session identity into the core status payload**: Extend `/get/data/talk_ai_status` and `/run/talk_ai_status` with `provider_id`, `provider_name` and `share_output` (boolean indicating virtual microphone playback). Every window then renders the exact sending state from core truth without depending on which window called `start()`.
2. **Mount `TalkAiIndicator` in both `App.tsx` and `SettingsWindowApp.tsx`**: Place the same sending band directly under `WindowTitleBar` in both windows so the sending state and the "End conversation" button remain visible whether the user stays in Settings or switches to the main window.
3. **Eliminate cross-window audio/screen start race**: Keep the window that initiated consent responsible for sending `/set/enable/talk_ai_audio` (and `/set/enable/talk_ai_screen`) as soon as its own `TalkAiIndicator` confirms paint, or move the pending `audio`/`screen` request metadata into a single core-tracked handshake so `indicator_visible: true` is acknowledged by whichever visible window draws the band first. Also mount error notifications for Talk AI failures in whichever window is visible (avoiding duplicate toasts).

### 3.2 Visibility while running in the tray

Because ASTAROT starts in the tray on every run (#1453), an active Talk AI conversation can outlive closed desktop windows.

- Expose Talk AI active state (`active`, `sending_audio`, `sending_screen`, `share_output`, `provider_name`) in `CompanionStatus` (`src-tauri/src/companion.rs`) as fixed flags and service ID/name only — never conversation words or audio (preserving the companion privacy rule in [cross-cutting.md](../spec/cross-cutting.md)).
- While a Talk AI conversation is open, show a dedicated top status strip in `CompanionPanel` and an "End Talk AI" item in the tray menu.
- Whether hiding all desktop windows should keep Talk AI running with a small desktop sending pill, keep running with tray/panel indication only, or automatically stop Talk AI is left for maintainer decision `★1`.

### 3.3 Settings page layout, roles and search

Bring `TalkAi.tsx` in line with [DESIGN.md](../../DESIGN.md) ("Principles" and "Roles in settings", #614, #1233):

- **Settings search**: Include `talk_ai` in `useConfigSearch.ts` (`VALID_TABS` and `TAB_LABEL_KEYS`), keeping the locale keys organized so searching for "Talk AI", "おしゃべりAI", "OpenAI Realtime", "vLLM-Omni" or "Screen sharing" jumps directly to the matching section.
- **Settings groups and `<EnvReadout>`**: Wrap `Conversation` and `ScreenSharing` in consistent `data-settings-group` containers. Replace the plain status `<p>` in `Conversation` with `<EnvReadout>` using `tone` (`neutral`, `warning`, `active`, `failed`) and `progress="working"` while `starting` or `connecting`.
- **Fold infrequent screen parameters**: Keep "Screen to show" (`source`) and the Start/Stop sharing buttons visible at top level in `ScreenSharing`. Move `interval`, `long_edge` and `detail` into a folded `<AdvancedSection>` whose one-line status summarizes the active values (for example, `Every 1 s · 1024 px · Auto` / `1秒ごと・1024 px・自動`), matching how other settings pages fold once-per-taste parameters (#554).
- **Page vertical order**: Returning users want Start/Stop and Screen sharing at the top without scrolling past configured provider cards every time; first-time users need the missing API key or server URL immediately visible. Placing the provider catalog in a `<SetupSection>` fold that stays open when unconfigured and folds with a one-line status when ready follows ASR/TTS/RVC conventions (`★3`).

### 3.4 Sending band and consent dialog polish

- **Virtual-microphone warning on `TalkAiIndicator`**: When `share_output` is `true`, show a distinct badge on the sending band (such as `Playing to virtual mic` / `仮想マイクへ出力中`) so the user cannot forget that others in VRChat hear the AI's voice.
- **Quick actions on `TalkAiIndicator`**: Place "Stop the answer" (`応答を止める`) — and "Done speaking" (`話し終わり`) when connected to vLLM-Omni — next to "End conversation" (`対話を終える`) on the sending band, plus a compact button to jump to Settings → Talk AI when viewing the band from the main window.
- **Clearer phase distinction**: Differentiate `connecting` (warning tone with calm pulse or spinner respecting `prefers-reduced-motion`), `sending audio` (active lilac dot) and `sending audio + screen` (explicit screen icon alongside the text) without relying on color alone.
- **Include image detail in `TalkAiScreenDialog`**: When talking with a cloud service that uses `TALK_AI_SCREEN_DETAIL`, show the active `detail` (`auto`, `low`, `high`) in the screen-sharing consent facts table alongside interval and long edge so cost and legibility trade-offs are explicit before consenting.

### 3.5 Everyday entry points, hotkeys and stop or mute behavior

- **Hotkeys (conditional on `★2`)**: Offer optional, unbound-by-default hotkeys in Settings → Hotkeys for stopping a conversation (`talk_ai_stop`), interrupting the AI's answer (`talk_ai_interrupt`) and ending a manual turn on vLLM-Omni (`talk_ai_end_turn`). No hotkey starts a conversation without showing the consent dialog.
- **Stop and Mute alignment (`★5`)**: Keep [PRODUCT.md](../../PRODUCT.md) and [DESIGN.md](../../DESIGN.md) guarantees clear: the user must always know which button stops which voice. Document and verify that virtual-microphone output respects Mute, while keeping TTS "Stop speech" semantics unambiguous.
- **Audio feedback guard**: Cross-reference Issue #1402 (`talk_ai/audio.rs` checking the microphone against the output device on every path) as a sibling implementation item rather than duplicating its design here.

### 3.6 Provider catalog and conversation options

- **Gemini Live (`★4`)**: `native/talk-ai/src/gemini.rs` is already built on the shared session loop. Wiring it into `native/core/src/controller/talk_ai.rs` requires adding a `gemini` catalog entry (`cloud: true`, `vision: true`), storing its key under `TALK_AI/gemini` via ADR-013, surfacing the ADR-018 Section 4 direct-client authentication note in its card and consent dialog, and routing `start()` to `gemini::start`.
- **Voice and instructions (`★4`)**: `SessionSettings` already carries `voice` and `instructions`. Adding an optional folded "Voice and behavior" (`声と話し方`) section lets users pick a provider voice and write brief guidance (for example, responding concisely in Japanese or focusing on accessibility screen descriptions). Both stay optional and empty/default by default.

## 4. Hexagram overlay polish design

### 4.1 Geometry, edge clipping and hover corridor

All items in this subsection are unconditional fixes that keep the existing magic-circle aesthetic intact while removing real layout and pointer-targeting defects.

1. **Fix `top` and `bottom` edge window sizing and label clamping**:
   - Increase `OUT_ALONG` height from 250 px to 290 px (or compute dynamically from `MENU_DISTANCE + maxMenuHeight`) so the "Common settings" card never clips vertically on `top` or `bottom` edges even with long Japanese/English text or fallback fonts.
   - Adjust `dockAt` for angled triangles (`±60°` on `top` and `bottom` edges) so docked pills anchor outward along the horizontal side away from the center rather than growing directly back over the hexagram plate, and clamp label coordinates inside the window's inner padding.
2. **Add a safe hover corridor for "Common settings"**:
   - When `docked === "common"`, track the pointer trajectory (triangle/corridor between the center hexagon and the menu bounding box) so crossing the middle inward triangle on the way to the "Common settings" card does not trigger `aim(feature)` and steal the dock. Keep `AIM_MS = 180 ms` responsive for intentional switches to a triangle.
3. **Prevent overlapping docked pill and wheel hint**:
   - Keep the existing rule that docking any triangle or turning the wheel dismisses the first-run wheel hint immediately.

### 4.2 Default orientation, rotation feedback and hidden active state

- **Fix default right-edge switch orientation (`★7`)**: Today, `baseRotation(edge)` aligns geometric symmetry but ignores which index points inward, causing `turns = 0` on the default `right` edge to show `rvc`, `listening` and `ocr` while hiding `mic`, `translation` and `tts`. Define `baseRotation(edge)` so index `0..2` (`mic`, `translation`, `tts` — or the aligned top-three daily switches) face inward on every edge by default.
- **Hidden active-switch indicator (`★7`)**: While 3 switches are rotated behind the screen edge, a user cannot tell whether one of them (for example, Mic or RVC) is still on. Add a compact Lilac pip (or segmented arc mark) on the outer ring near the edge boundary whenever at least one off-screen switch is active, paired with a screen-reader summary in the handle's status text.
- **Rotation persistence and non-wheel affordance (`★7`, `★8`)**: Persist the last rotation step (either for the session or via a config key) so returning users keep their preferred 3 switches facing inward. For users without a mouse wheel or after the one-time hint disappears, add subtle click-to-rotate controls at the outer ring's two ends (or allow clicking the partially visible edge triangles to step the star by 60 degrees).

### 4.3 Entrance, retract motion and figure-ground readability

- **Preserve PR #911 visual decisions**: Keep uniform 2.4 px triangle stroke width for both on and off (3.2 px while docked) and the Lilac (`#A47AF5`) vs Off-White (`#FAFAFC`) on/off color encoding decided by the maintainer in PR #911.
- **Symmetric retract animation**: Instead of hiding the OS window abruptly in `go_in()`, emit a retract event to `CompanionHandle` so the hexagram slides back behind the edge (`0.14 s`, `cubic-bezier(0.2, 0, 0, 1)`, matching `MOTION_FAST` in `src-ui/views/kit/motion.ts`), then hide the window once the animation completes (with a 200 ms Rust-side fallback timer and instant hide when `prefers-reduced-motion: reduce` is active). If the pointer returns during retract, cancel the retract smoothly.
- **Figure-ground contrast over bright scenes**: Over bright VRChat worlds or white desktop windows, `PLATE = rgba(38, 22, 51, 0.72)` and the translucent outer rings (`opacity: 0.7`) lose edge separation. Add a subtle dark outer halo (`drop-shadow` in Dark Plum) around the magic circle plate and raise plate opacity slightly (for example, `0.82`) while keeping `ON_TINT` and icon contrast at or above 4.2:1.
- **Center hexagon affordance (`★8`)**: Place a crisp, low-profile glyph inside the center hexagon (for example, a small ASTAROT mark or menu/panel icon) that brightens slightly on hover so users immediately recognize the center as interactive.

### 4.4 Discoverability, edge position and blocked switch feedback

- **Live preview when configuring in Settings (`★6`)**: Whenever the user turns `TRAY_COMPANION_HEXAGRAM` on or changes `TRAY_COMPANION_EDGE` or `TRAY_COMPANION_MONITOR`, briefly peek the hexagram out at the chosen edge/monitor for 2 seconds (without requiring the pointer there), and offer a "Check position" (`位置を確かめる`) button in Settings → Appearance → Hexagram overlay.
- **Anchor position along the edge (`★9`)**: Allow choosing where along the edge the hexagram anchors (such as Start / Center / End, mapped to 25% / 50% / 75% of the edge's work area, default 50%) so users can avoid overlapping game HUDs, scrollbars or window buttons.
- **Clearer blocked-switch label**: When a switch is `blocked` (missing model or setup), pressing the hexagram triangle or docked pill brings the main window forward to show the reason. Add a concise cue in the docked pill (for example, `未準備・押して設定へ` / `Setup needed · press to view`) so the focus jump to the main window is expected rather than jarring.

### 4.5 Windows focus preservation, Wayland notice and control panel alignment

- **Windows focus-stealing mitigation (Issue #355 constraint 2)**: On Windows, WebView2 activates the handle window on mouse-down even with `focusable(false)`. Subclass the `companion_handle` HWND to return `MA_NOACTIVATE` on `WM_MOUSEACTIVATE` (and verify mouse click delivery inside WebView2), or capture the previous foreground HWND before activation and restore focus immediately after non-panel toggle clicks (`toggle_*`, `edge_*`). Opening the control panel, main window or settings window intentionally takes focus as today.
- **Native Wayland warning in Settings**: Expose a `companion_hexagram_supported` check (mirroring `caption_overlay_supported` in `src-tauri/src/caption_overlay.rs`). On native Wayland where global cursor polling cannot observe pointer movement outside ASTAROT windows, display an `<EnvReadout tone="warning">` inside the Hexagram overlay section explaining that edge detection needs X11 or XWayland while the tray icon and control panel continue to work normally.
- **Control panel (`CompanionPanel`) visual and state alignment**:
  - Replace the leftover pre-brand navy fallback colors (`#0f1622`, `#5b92ff`, `#1a2333`, `#3a4a63`) in `CompanionPanel.css.ts` with the Dark Plum and Lilac tokens from [DESIGN.md](../../DESIGN.md), and align `borderRadius` to 12 px (`rounded.dialog`).
  - Update `panelState()` in `src-ui/logics/companion/status.ts` so the panel header reflects active work when *any* of the six switches is on (or shows how many features are active, plus Talk AI status when active), instead of showing "Idle" (`停止中`) whenever `mic` is off while `listening`, `tts`, `rvc` or `ocr` is running.
  - Reconcile PR #1453's open saved-phrases items (decisions 9 to 11 in PR #1453: panel wording in `locales/*.yml`, `docs/spec/` and `site/`) once decided there.

## 5. Decisions needed

The following 9 points need the maintainer's decision before implementation begins. None of them is decided by this document.

### ★1 Talk AI behavior when all ASTAROT windows are hidden in the tray

- **Context**: ASTAROT starts in the tray on every run (#1453), and users may close the main and settings windows to the tray while talking with Talk AI inside VRChat. ADR-018 requires a visible indication while voice or screen frames leave the PC.
- **Options**:
  - **(a) Recommended**: Keep Talk AI running in the tray; show active status and "End Talk AI" in the tray menu and control panel, AND show a small always-on-top, non-focusing sending pill on the desktop while both windows are hidden. Preserves VRChat tray workflow while keeping the ADR-018 sending indication always visible on screen.
  - **(b) Tray and panel only**: Keep Talk AI running in the tray; show active status and "End Talk AI" in the tray menu and control panel without adding a floating desktop window.
  - **(c) Stop when all windows hide**: Automatically end the Talk AI conversation when both the main window and the settings window are hidden or closed. Strongest privacy guarantee with zero extra window, at the cost of requiring a desktop window to stay open.

### ★2 Talk AI entry points outside the Settings page

- **Context**: Talk AI is now a regular feature in every usage preset, yet starting, interrupting or ending a conversation currently requires navigating to Settings → "Voice and reading" → "Talk AI" (or using the sending band once open).
- **Options**:
  - **(a) Recommended**: Keep setup in Settings → Talk AI; show active-session controls (End conversation, Stop answer, Done speaking) in the control panel and tray menu while active, and add optional unbound hotkeys for End conversation, Stop answer and Done speaking. Starting still happens through the consent dialog in Settings.
  - **(b) Same as (a), plus quick-start entry**: Also add a "Talk AI" launch button in the control panel that opens the Talk AI consent dialog (or navigates to Settings → Talk AI if unconfigured).
  - **(c) Settings and sending band only**: Add no tray, control panel or hotkey entries for Talk AI.

### ★3 Talk AI page order (Conversation first vs Service catalog first)

- **Context**: On `TalkAi.tsx`, the provider catalog, local server URL and OpenAI key currently sit above Conversation and Screen sharing. Returning users scroll past setup on every visit, while first-time users need setup visible right away.
- **Options**:
  - **(a) Recommended**: Put Conversation (with `<EnvReadout>`, active service summary, output selector and Start/End) and Screen sharing first, and place the Service catalog and credentials in a `<SetupSection>` fold that opens automatically while setup is incomplete and folds to a one-line status when ready (matching ASR, TTS and RVC pages).
  - **(b) Keep Service catalog first**: Preserve the current top-to-bottom order (local then API, #1266 decision 17) and apply visual polish (`<EnvReadout>`, `data-settings-group`, folded screen details) in place.

### ★4 Exposing Gemini Live and conversation options (voice and instructions)

- **Context**: `native/talk-ai/src/gemini.rs` is already implemented and tested on the shared session loop, and `SessionSettings` already supports `voice` and `instructions`, but neither is wired into `native/core/src/controller/talk_ai.rs` or the UI.
- **Options**:
  - **(a) Recommended**: Wire Gemini Live into `/get/data/talk_ai_catalog` (with its own ADR-013 secret slot `TALK_AI/gemini` and ADR-018 Section 4 direct-client caveat) and add a folded "Voice and behavior" section for optional voice selection and short system instructions, scheduled after the core UX fixes.
  - **(b) Gemini Live only**: Expose Gemini Live in the catalog without adding voice or instruction settings.
  - **(c) Defer both**: Keep OpenAI Realtime and vLLM-Omni with default voice and empty instructions for now.

### ★5 Relationship between Talk AI and the top bar's Stop speech and Mute controls

- **Context**: On the main and settings top bars, "Stop speech" clears TTS playback and "Mute" silences TTS / virtual microphone output. Pressing "Stop speech" during a Talk AI reply currently does not interrupt the AI's voice.
- **Options**:
  - **(a) Recommended**: Keep "Stop speech" strictly for TTS (preserving its single meaning in [DESIGN.md](../../DESIGN.md)), ensure "Mute" silences Talk AI when routed to the virtual microphone, and put "Stop the answer" directly on the Talk AI sending band next to "End conversation".
  - **(b) Shared stop**: Have "Stop speech" also interrupt an active Talk AI answer playback in addition to stopping TTS.

### ★6 Hexagram discoverability while hidden at a screen edge

- **Context**: While hidden, the hexagram leaves zero visual mark on screen, so users who enable it or change edges/monitors have no immediate confirmation of where the 158 px trigger zone sits.
- **Options**:
  - **(a) Recommended**: Stay completely invisible while hidden (zero clutter over games), and trigger a 2-second live peek at the chosen edge/monitor when turning the switch on or changing edge/monitor, plus a "Check position" button in Settings → Appearance → Hexagram overlay.
  - **(b) Subtle resting edge tab**: Show a thin (2 to 3 px) resting cue along the trigger zone while hidden, with an optional toggle to hide it completely.
  - **(c) Stay invisible with no preview**: Keep the current behavior with no Settings peek.

### ★7 Initial three visible switches, rotation memory and hidden-active indicator

- **Context**: At `turns = 0` on the default `right` edge, `baseRotation("right")` currently exposes `rvc`, `listening` and `ocr` while hiding `mic`, `translation` and `tts` behind the edge. Users also cannot tell if a hidden switch is currently on, and rotation resets on reload.
- **Options**:
  - **(a) Recommended**: Align `turns = 0` on every edge so `mic`, `translation` and `tts` face inward by default, remember the user's rotation step across reloads, and show a small Lilac indicator pip on the outer ring whenever at least one hidden switch is on.
  - **(b) Fix default orientation only**: Align `turns = 0` so `mic`, `translation` and `tts` face inward on every edge, without persisting rotation or adding a hidden-active indicator.
  - **(c) Keep current geometry**: Leave `baseRotation` and rotation state unchanged.

### ★8 Non-wheel rotation affordance and center hexagon glyph

- **Context**: After the one-time 5-second wheel hint disappears, there is no visual cue that the hexagram rotates, no way to rotate without a scroll wheel, and no glyph inside the center hexagon to signal that pressing it opens the control panel.
- **Options**:
  - **(a) Recommended**: Place a subtle glyph inside the center hexagon and add subtle click-to-rotate controls at the outer ring's ends (or clickable partially visible edge triangles) alongside wheel rotation.
  - **(b) Center glyph only**: Add a center glyph for panel/common-settings affordance while keeping rotation mouse-wheel-only to preserve the minimal silhouette.
  - **(c) Keep both unchanged**: Keep the blank center hexagon and wheel-only rotation.

### ★9 Position of the hexagram along the chosen screen edge

- **Context**: The hexagram always anchors at the exact midpoint (50%) of the chosen edge's work area, which can collide with game HUDs, scrollbars or window borders.
- **Options**:
  - **(a) Recommended**: Keep the midpoint (50%) as default and add a 3-step position choice in Settings (`Start` / `Center` / `End`, mapped to 25% / 50% / 75% along the edge) under the Hexagram overlay section.
  - **(b) Drag along the edge**: Let users drag the open hexagram along its edge and persist the percentage offset.
  - **(c) Keep fixed at midpoint**: Leave the hexagram centered on the edge with no position setting.

## 6. Proposed implementation issue breakdown (draft)

The table below is a draft plan for splitting implementation after `★1` to `★9` are decided. No issues have been filed yet.

| Order | Proposed issue | Scope | Depends on |
|---|---|---|---|
| 1 | Talk AI: fix multi-window sending band and core status metadata | Add `provider_id`, `provider_name` and `share_output` to core status; mount `TalkAiIndicator` in `SettingsWindowApp.tsx` and `App.tsx`; ensure audio/screen start works from the separate settings window | None (unconditional fix) |
| 2 | Talk AI: settings search, `<EnvReadout>`, groups, screen fold and sending band polish | Index `talk_ai` in `useConfigSearch.ts`; apply `data-settings-group` and `<EnvReadout>`; fold screen parameters; show `detail` in `TalkAiScreenDialog`; add virtual-mic badge and quick actions on `TalkAiIndicator` | `★3`, `★5` |
| 3 | Talk AI: tray/panel visibility, tray-hidden behavior and optional hotkeys | Add Talk AI state to `CompanionStatus`, tray menu and `CompanionPanel`; implement chosen tray-hidden behavior and optional hotkeys | Issue 1, `★1`, `★2` |
| 4 | Hexagram: edge clipping, hover corridor, retract motion and readability | Fix `OUT_ALONG` sizing and angled pill placement; add safe corridor for "Common settings"; add smooth retract motion; improve figure-ground contrast and blocked-switch wording | None (unconditional fix) |
| 5 | Hexagram: orientation, rotation feedback, edge preview and anchor position | Fix right-edge default orientation; add live Settings peek, optional rotation persistence, hidden-active pip, center glyph, click-to-rotate and edge position setting per decisions | Issue 4, `★6` to `★9` |
| 6 | Hexagram and panel: Windows focus preservation, Wayland notice and `CompanionPanel` alignment | Mitigate Windows WebView2 mouse-down focus steal on `companion_handle`; add native Wayland `<EnvReadout>` notice in Settings; update `CompanionPanel` colors, radius and `panelState()` | Issue 4 |
| 7 | Talk AI: wire Gemini Live catalog entry and conversation options | Expose `native/talk-ai/src/gemini.rs` in core catalog with ADR-013 key slot and ADR-018 caveat; add folded voice/instructions settings if approved | Issue 2, `★4` |
| 8 | User guide (`site/`) and license register updates (code owner review) | Add Talk AI guide page and update licensing notes (Stage 7 of #388); add tray residency, control panel and hexagram guide pages (PR #1453 decision 8) | Issues 2, 5, 6 |

## 7. Non-goals and related tracked work

- **Talk AI avatar overlay (#977) and proxy conversation mode (#980, #1093)**: Tracked separately and outside the scope of this polish pass.
- **Talk AI microphone-vs-output feedback check (#1402)**: Already tracked as its own issue; keep separate so it can land independently.
- **Non-vision voice models (Moshi, Shizuku-Duplex)**: Excluded per PR #969 decision 7 and ADR-018 licensing checks.
- **PR #1453 saved-phrases wording follow-ups (decisions 9 to 11)**: Tracked on PR #1453 and coordinated with Issue 8 (`site/`).
- **VR UI changes**: Neither Talk AI nor the desktop hexagram overlay alters the SteamVR overlay or VR UI wire contract (`vrPanelWire.ts`, SEC-03).

---

# おしゃべりAIと六芒星オーバーレイのブラッシュアップ設計（2026-11-29）（日本語版）

状態: 2026-11-29に決定し（`★1`〜`★9`はすべて案a。PR #1497に記録）、#1553、#1554、#1555、#1556、#1557、#1558、#1559で実装しました。
関連: Issue #388、Issue #355、Issue #536、Issue #1402、PR #911、PR #969、PR #1453、PR #1454、[ADR-018](../adr/adr-018-talk-ai-through-external-services.md)、[DESIGN.md](../../DESIGN.md)、[PRODUCT.md](../../PRODUCT.md)。

## 1. 目的と範囲

おしゃべりAI（`talk_ai`、Issue #388）とトレイ常駐コンパニオンの六芒星オーバーレイ（`TRAY_COMPANION_HEXAGRAM`、Issue #355）は、どちらも2026-11-29に実験的機能から通常機能へ卒業しました（PR #1454、PR #1453）。2つの機能は実験的機能だった時期に作られ、その後に設定の独立ウィンドウ化（#1236）、トレイ常駐の常時有効化（#1453）、ダークプラムとライラックのブランド配色、Motionキット（#1378）といった基盤の変更が入りました。そのため見た目、操作感、体験の流れに食い違いや未整備の部分が残っています。

この文書は2026-11-29時点の`develop`の実装から両機能の現状を整理し、[DESIGN.md](../../DESIGN.md)と[ADR-018](../adr/adr-018-talk-ai-through-external-services.md)に沿ったブラッシュアップの設計を提案します。保守担当者の判断が要る点は`★1`〜`★9`として決めずに残し、実装に向けたIssue分解案を添えます。

## 2. 現状（2026-11-29時点）

### 2.1 おしゃべりAI（#388、PR #1454、ADR-018）

おしゃべりAIは外部のリアルタイム対話サービス（`native/talk-ai`、`native/core/src/controller/talk_ai.rs`）につなぎ、音声での対話と任意の画面共有を提供する機能です。アプリ自身は対話モデルを動かしません。

- **卒業とゲート**: PR #1454で`EXPERIMENTAL_FEATURES.talk_ai`を外しました。機能のオン・オフスイッチはなく、開始ごとの明示的な同意（`/set/enable/talk_ai`の`provider`、`destination`、`consent.audio: true`）と、画面共有ごとの別同意（`/set/enable/talk_ai_screen`）がゲートです。設定の「声と読み取り」に、すべての利用プリセットで表示されます（`ALWAYS_SHOWN_TABS`）。
- **停止の保証（ADR-018）**: 音声の送信には`indicator_visible: true`が要ります（`/set/enable/talk_ai_audio`）。おしゃべりAIがマイクを掴んでいる間、マイクの文字起こしは止まります（`Core::microphone`）。接続先の変更、アプリの終了、画面共有の停止で対話は終わります。
- **#1236（設定の独立ウィンドウ化）後の複数ウィンドウの課題**: デスクトップ版では設定が独立した`settings`ウィンドウ（`SettingsWindowApp.tsx`）で開く一方、`TalkAiIndicator`は`App.tsx`（`main`ウィンドウ）にだけ、`TalkAiController`も`MainRuntimeControllers.tsx`にだけ置かれています。`useTalkAiSession`が未送信の`audio`、`screen`、`partner`をウィンドウごとのJavaScriptストアに持つため、設定ウィンドウから対話を始めると、`TalkAiIndicator`のない設定ウィンドウに`audio`が残り、`main`ウィンドウには`audio: null`かつ`partner`空のまま`/run/talk_ai_status`が届きます。その結果、設定ウィンドウには送信中帯が出ず、`/set/enable/talk_ai_audio`（および`/set/enable/talk_ai_screen`）を送る`TalkAiIndicator`の副作用が2ウィンドウ間で安定して発火しません。
- **#1453（トレイ常駐化）後の送信表示の空白**: ASTAROTは毎回の起動でトレイに隠れて始まります。おしゃべりAIの稼働中にメイン画面と設定ウィンドウをトレイへ閉じると、トレイメニューにもコントロールパネルにもデスクトップ上にも、音声や画面がPCの外へ送られている表示が残りません。
- **設定検索とページ構成**: `locales/*.yml`で`talk_ai`が`config_page`の外に置かれ、`useConfigSearch.ts`の`VALID_TABS`にも含まれていないため、設定検索でおしゃべりAIが見つかりません。`TalkAi.tsx`では「対話」と「画面共有」の節に`data-settings-group`（#1233）と`<EnvReadout>`が使われておらず、日常使う対話操作より上に接続先カタログが並びます。画面共有の4項目（取り込み元、間隔、長辺、細かさ）もすべて展開されたままで、`TalkAiScreenDialog`には課金へ直結する`detail`（絵の細かさ、Issue #388、2026-11-23の決定）が出ていません。
- **実装済みで未接続のバックエンド機能**: `native/talk-ai/src/gemini.rs`には共通セッションループ上のGemini Live実装が入っており（PR #1092、PR #1457、PR #1458）、`SessionSettings`も`instructions`と`voice`を受け取れますが、`native/core/src/controller/talk_ai.rs`は`openai`と`vllm_omni`だけをカタログに出し、指示は空、声は既定値に固定しています。

### 2.2 六芒星オーバーレイとコントロールパネル（#355、PR #911、PR #1453）

PR #1453でトレイ常駐、トレイメニュー、コントロールパネル（`CompanionPanel`）は設定なしで常時有効になりました。スイッチが残るのは画面端の六芒星ハンドル（`TRAY_COMPANION_HEXAGRAM`、既定オフ）だけで、「設定」→「デザイン」→「六芒星のオーバーレイ」に、「システムトレイ」とは別の節として置かれます。デスクトップ字幕は字幕自身の設定だけに従います。

- **出現と収納（`src-tauri/src/companion.rs`）**: 待機中はウィンドウを出さず、ゲームの操作を妨げません。監視スレッドが80 msごと（`WATCH_EVERY`）に`cursor_position()`を読み、選んだ端の中央から幅158 px（`(STAR_PLATE + 8) * 2`）、奥行き14 px（`HOT_DEPTH`）の帯を監視します。ポインターが奥行き4 px以内（`STAY_STILL`）に160 msとどまったとき（`COME_OUT_AFTER`）だけ出現させ、マルチモニター間の通過での誤出現を防いでいます（#563）。ウィンドウ外周18 px（`STAY_MARGIN`）から離れて450 ms（`HIDE_AFTER`）で隠します。
- **見た目と操作感（`CompanionHandle.tsx`、`CompanionHandle.css.ts`、PR #911）**: ASTAROTの六芒星の魔法陣（`OPEN_RADIUS = 58 px`）を画面端から半分出し、6つのスイッチ三角形（マイク、翻訳、読み上げ、RVC、聞き取り、OCR）のうち内向きの3つを正立13 pxアイコン付きで描きます。オフはOff-White（`#FAFAFC`）の輪郭とアイコン、オンはLilac（`#A47AF5`）の輪郭、アイコン、16%の淡い塗りで、輪郭の太さはオン・オフとも同じ2.4 px（ドックアウト中3.2 px。PR #911での保守担当者決定）です。マウスホイール1段で60度回転し、初回出現時のみ5秒間の案内（「ホイールで回すと、ほかの3つが出ます」、`TRAY_COMPANION_WHEEL_HINT_SHOWN`）を出します。三角形のホバー（180 ms）で札が開き、押すと即時切り替えと「切り替え中…」「切り替えられませんでした」およびフラッシュの反応を返します。中央六角形のホバーで「共通の設定」（隠す端、メイン画面、設定、コントロールパネル）が開き、押すとコントロールパネルを開きます。
- **コードから確認した具体的な課題**:
  - **既定の右端での初期表示**: `FEATURES`は`["mic", "translation", "tts", "rvc", "listening", "ocr"]`で、`baseRotation("right")`は30度です。そのため`turns = 0`のとき右端で画面内側（120度、180度、240度）に向くのは`rvc`、`listening`、`ocr`になり、最もよく使う`mic`、`translation`、`tts`が右端の外に隠れています。
  - **隠れた3つの状態と回転の見つけにくさ**: 初回5秒の案内が消えたあとは、残りの3機能があることも、隠れている側でオンになっている機能があることも見た目では分かりません。マウスホイールなしで回す手段もなく、回転位置`turns`は再読み込みで戻ります。
  - **上下端の幾何配置とホバー経路**: 上端・下端（`OUT_ALONG = 580 × 250 px`）では`MENU_DISTANCE`が約81 pxのため、「共通の設定」カードに使える高さは169 pxしかなく、長い文言やフォントで上下が見切れるおそれがあります。また上下端の左右に傾いた三角形（`±60°`）の札は中央揃えのため魔法陣の板と重なりやすい配置です。さらに中央六角形から「共通の設定」カードへポインターを移す経路が中央の三角形を横切るため、途中で180 ms止まると三角形の札に奪われます。
  - **収納時の急な消滅と設定時のプレビュー不足**: 出現は0.18秒のスライド（`arrive`）で入りますが、収納（`go_in`）はOSウィンドウを即時非表示にするため動きが非対称です。設定でスイッチをオンにしたり端やモニターを変えたりしても、画面上のどの位置に出るか確かめる手段がありません。
  - **環境制約とパネルの整合**: Windowsではハンドルを押した瞬間にWebView2がゲームからキーボードのフォーカスを奪う制約（Issue #355の制約2）が残っています。ネイティブWaylandではグローバルなポインター位置が取れず端への反応が動きませんが、「設定」→「デザイン」に案内がありません。`CompanionPanel.css.ts`のフォールバック色はブランド改定前の紺色のままで、`borderRadius`も12 px（`rounded.dialog`）ではなく10 pxです。また`panelState()`は`mic.on`だけを見るため、聞き取り、TTS、RVC、OCRがオンでもマイクがオフならヘッダーが「停止中」と出ます。

### 2.3 2つの機能に共通する構成と境界

六芒星の6つの三角形は、メイン画面の6つのトグルスイッチ（`MAIN_SCREEN_ORDER`）と1対1に対応しています。一方、おしゃべりAIは意図的にトグルスイッチを持たず（PR #1454の決定1）、開始のたびに明示的な同意を求めます（ADR-018）。したがって、おしゃべりAIを六芒星の三角形の1つへ押し込むことはしません。2つの機能はトレイの枠組みで自然に接続します。トレイアイコンと六芒星の中央六角形のどちらからも開けるコントロールパネルとトレイメニューが、日常スイッチとおしゃべりAIの稼働状態・停止操作を並べて見せる共通の受け皿になります。

## 3. おしゃべりAIのブラッシュアップ設計

### 3.1 複数ウィンドウでの送信中帯とセッション制御の修正

設定の独立ウィンドウ化（#1236）とADR-018を満たすための必須修正です。

1. **中核の状態応答にセッション情報を持たせる**: `/get/data/talk_ai_status`と`/run/talk_ai_status`に`provider_id`、`provider_name`、`share_output`（仮想マイク出力の有無）を加えます。これにより、どのウィンドウから開始しても、すべてのウィンドウが中核の正本から同じ送信状態を描けます。
2. **`App.tsx`と`SettingsWindowApp.tsx`の両方に`TalkAiIndicator`を置く**: 両方のウィンドウで`WindowTitleBar`の直下に同じ送信中帯を配置し、設定ウィンドウに留まっている間もメイン画面へ移ったあとも送信表示と「対話を終える」が見えるようにします。
3. **ウィンドウ間の音声・画面開始の競合をなくす**: 同意を受け付けたウィンドウが自身の`TalkAiIndicator`描画後に`/set/enable/talk_ai_audio`（および`/set/enable/talk_ai_screen`）を送るか、中核側で開始待ちの音声・画面要求を一元管理し、表示中のウィンドウから最初の`indicator_visible: true`が届いた時点で開始します。エラー通知も表示中のウィンドウで重複なく出します。

### 3.2 トレイ常駐中の送信表示

ASTAROTは毎回トレイで起動するため（#1453）、おしゃべりAIの稼働中にデスクトップのウィンドウが閉じられる場面が起きます。

- `CompanionStatus`（`src-tauri/src/companion.rs`）におしゃべりAIの稼働状態（`active`、`sending_audio`、`sending_screen`、`share_output`、`provider_name`）を固定フラグとサービス名だけで渡します。会話の文面や音声は一切載せません（[cross-cutting.md](../spec/cross-cutting.md)のコンパニオンの境界を守ります）。
- おしゃべりAIの稼働中は、`CompanionPanel`の上部に専用の稼働帯を、トレイメニューに「おしゃべりAIを終える」を出します。
- メイン画面と設定ウィンドウの両方をトレイへ隠したとき、小さな常時最前面ピルで送信表示を保つか、トレイとパネルだけに留めるか、自動で対話を終えるかは判断事項`★1`に残します。

### 3.3 設定ページの構成、役割、検索

`TalkAi.tsx`を[DESIGN.md](../../DESIGN.md)（「原則」と「設定の役割」、#614、#1233）にそろえます。

- **設定検索への登録**: `useConfigSearch.ts`の`VALID_TABS`と`TAB_LABEL_KEYS`に`talk_ai`を加え、「おしゃべりAI」「Talk AI」「OpenAI Realtime」「vLLM-Omni」「画面共有」などの語で該当箇所へ飛べるようにします。
- **設定グループと`<EnvReadout>`**: 「対話」と「画面共有」の節を`data-settings-group`で包み、ほかのページと同じ枠と余白にそろえます。「対話」の単純な状態`<p>`は`<EnvReadout>`へ置き換え、`tone`（`neutral`、`warning`、`active`、`failed`）と`starting`・`connecting`時の`progress="working"`を付けます。
- **画面詳細パラメーターの折りたたみ**: 「画面共有」の上段には「見せる画面」（`source`）と共有の開始・停止ボタンだけを残します。`interval`、`long_edge`、`detail`は`<AdvancedSection>`相当の折りたたみへ移し、一行状態に現在の値（例: `1秒ごと・1024 px・自動`）を示します（#554の「一度好みに合わせる数値は畳む」方針に合わせます）。
- **ページの縦の並び順**: 設定済みの利用者が毎回接続先カードを越えてスクロールせずに済むよう、「対話」を先頭に置き、接続先カタログと認証情報を`<SetupSection>`で畳む形（未設定のときは自動で開き、準備済みなら一行状態に畳む）を推奨案として`★3`で提案します。

### 3.4 送信中帯と同意ダイアログの磨き上げ

- **仮想マイク出力の明示バッジ**: `share_output`が`true`のあいだ、`TalkAiIndicator`に「仮想マイクへ出力中」などの明確なバッジを出し、VRChat内の周囲へAIの声が届いている状態を忘れないようにします。
- **送信中帯からの直接操作**: `TalkAiIndicator`の「対話を終える」の隣に「応答を止める」（vLLM-Omni接続中は「話し終わり」も）を置き、メイン画面から見ているときはおしゃべりAIの設定ページへ戻る小さなボタンも添えます。
- **状態の視覚的な区別**: `connecting`（警告色と`prefers-reduced-motion`に配慮した控えめな待機表示）、音声のみ送信中（Lilacの点灯マーク）、音声と画面の送信中（画面アイコンの併記）を色だけに頼らず区別します。
- **`TalkAiScreenDialog`への`detail`表示**: OpenAI Realtimeのように`TALK_AI_SCREEN_DETAIL`を使う相手では、画面共有の同意ダイアログの項目一覧に間隔と長辺と並べて絵の細かさ（`auto`、`low`、`high`）も示し、料金と文字の読みやすさを同意前に確かめられるようにします。

### 3.5 日常の導線、ホットキー、停止・ミュートとの関係

- **ホットキー（`★2`次第）**: 「設定」→「ホットキー」に、既定未割り当ての操作として「おしゃべりAIを終える」（`talk_ai_stop`）、「おしゃべりAIの応答を止める」（`talk_ai_interrupt`）、「おしゃべりAIの話し終わり」（`talk_ai_end_turn`）を用意する案を挙げます。同意ダイアログを飛ばして開始するホットキーは設けません。
- **停止・ミュートとの整合（`★5`）**: [PRODUCT.md](../../PRODUCT.md)と[DESIGN.md](../../DESIGN.md)の約束どおり、どのボタンがどの音を止めるかが一意に分かる状態を保ちます。仮想マイクへ流す応答音声がミュートに従うことを確かめつつ、「読み上げを停止」の役割を広げずに済む設計を推奨します。
- **音声の回り込み防止**: おしゃべりAIの全経路でマイクと出力先を照合する対策は既存のIssue #1402で追跡されているため、重複設計は避けて関連課題として参照します。

### 3.6 プロバイダーのカタログと対話オプション

- **Gemini Liveの接続（`★4`）**: `native/talk-ai/src/gemini.rs`は共通セッションループ上で実装済みです。中核へつなぐには、`/get/data/talk_ai_catalog`へ`gemini`（`cloud: true`、`vision: true`）を足し、ADR-013で`TALK_AI/gemini`にキーを保存し、カードと同意ダイアログにADR-018の4にあるクライアント直接接続の注意書きを添え、`start()`から`gemini::start`へ振り分けます。
- **声と話し方の設定（`★4`）**: `SessionSettings`はすでに`voice`と`instructions`を持ちます。折りたたんだ「声と話し方」の節を足すと、応答の声の選択や短い指示（日本語で簡潔に答える、視覚補助向けに画面を説明するなど）を設定できます。どちらも任意で、既定は空・サービス既定のままにします。

## 4. 六芒星オーバーレイのブラッシュアップ設計

### 4.1 幾何配置、画面端での見切れ、ホバー経路

この節の項目は、現在の魔法陣の見た目を壊さずに実害のある配置とポインター操作の不具合を解消する必須の磨き上げです。

1. **上端・下端のウィンドウ寸法と札のクランプ修正**:
   - `OUT_ALONG`の高さを250 pxから290 pxへ広げる（または`MENU_DISTANCE`とカードの最大高さから算出する）ことで、上端・下端で「共通の設定」カードを開いても長い文言やフォントで見切れないようにします。
   - 上端・下端の斜め三角形（`±60°`）の`dockAt`を見直し、札が魔法陣の板へ重ならない向きに外側へ寄せ、ウィンドウ内側の余白に収まるようクランプします。
2. **「共通の設定」カードへの安全ホバー経路**:
   - `docked === "common"`のあいだ、中央六角形とメニュー矩形を結ぶ経路（安全三角形）を監視し、中央の三角形を横切ってメニューへ向かう途中で180 ms止まっても三角形の札に奪われないようにします。三角形を意図して狙ったときの`AIM_MS = 180 ms`の応答性は保ちます。
3. **札とホイール案内の重なり防止**:
   - いずれかの三角形がドックアウトしたかホイールを回した時点で初回案内を即時閉じる現在の挙動を保ちます。

### 4.2 初期の向き、回転の手がかり、隠れた3つのオン状態

- **既定の右端での初期表示を直す（`★7`）**: 現状の`baseRotation(edge)`は幾何の対称性だけを見ており、既定の右端で`turns = 0`のとき`rvc`、`listening`、`ocr`が前に出て、`mic`、`translation`、`tts`が画面外へ隠れます。どの端を選んでも`turns = 0`で`mic`、`translation`、`tts`（日常の主要3スイッチ）が内側を向くよう基準角をそろえます。
- **画面外のオン状態を示す小さな印（`★7`）**: 画面外に回った3つのスイッチのどれか（マイクやRVCなど）がオンのままでも、現在の六芒星では分かりません。外周リングの端寄りに控えめなLilacの点（または弧の印）を出し、画面外のスイッチがオンであることをひと目で伝え、スクリーンリーダー向けの状態文にも含めます。
- **回転位置の記憶とホイール以外の回転手段（`★7`、`★8`）**: 最後に回した位置を記憶し、再読み込みや再起動で好みの3スイッチが戻らないようにします。また初回5秒の案内が消えたあとやマウスホイールのない環境向けに、外周リングの両端に控えめな回転ボタンを置く（または端から覗く三角形を押して60度回す）操作を用意する案を`★8`に挙げます。

### 4.3 出現と収納の動き、背景に対する視認性

- **PR #911の見た目判断を守る**: オン・オフとも輪郭の太さを2.4 pxでそろえ（ドックアウト中は3.2 px）、Lilac（`#A47AF5`）とOff-White（`#FAFAFC`）の色で状態を示すPR #911の決定をそのまま保ちます。
- **収納時のアニメーションを対称にする**: `go_in()`でOSウィンドウを即座に隠す代わりに、ハンドル画面へ収納イベントを送って端の向こうへ戻る動き（`0.14 s`、`cubic-bezier(0.2, 0, 0, 1)`、`src-ui/views/kit/motion.ts`の`MOTION_FAST`と同じ曲線）を再生してからウィンドウを隠します。Rust側には200 msの安全タイマーを置き、`prefers-reduced-motion: reduce`では即時非表示にします。収納中にポインターが戻ったら滑らかに引き戻します。
- **明るい背景の上での視認性**: 明るいVRChatワールドや白いウィンドウの上では、`PLATE = rgba(38, 22, 51, 0.72)`と半透明リング（`opacity: 0.7`）の境界が溶けやすくなります。ダークプラム系の控えめな外側シャドウを添え、板の不透明度をわずかに上げる（例: `0.82`）ことで、`ON_TINT`とアイコンのコントラスト（4.2:1以上）を保ちながら輪郭を際立たせます。
- **中央六角形の手がかり（`★8`）**: 中央の六角形に控えめな記号（ASTAROTの小さな印やパネル記号）を置き、ホバーでわずかに明るくすることで、中央が操作対象であると一目で分かるようにします。

### 4.4 隠れた端の見つけやすさ、端に沿った位置、未準備スイッチの伝え方

- **設定時のライブプレビュー（`★6`）**: 「設定」→「デザイン」→「六芒星のオーバーレイ」でスイッチをオンにしたとき、または隠す端やモニターを変えたときに、ポインターを近づけなくても選んだ端へ2秒間だけ六芒星を顔出しさせ、位置を確かめられるようにします。あわせて「位置を確かめる」ボタンを置きます。
- **画面端に沿った位置の調整（`★9`）**: 端の中央（50%）を既定にしつつ、ゲームのHUDやスクロールバーと重なる場合に避けられるよう、3段階の位置（先頭・中央・末尾。作業領域の25%・50%・75%）を選べる案を`★9`に挙げます。
- **未準備スイッチを押す前の予告**: 未準備（`blocked`）のスイッチを六芒星から押すと、理由を伝えるためにメイン画面が前面へ出ます。ドックアウトした札に「未準備・押して設定へ」のように短い予告を添え、突然メイン画面が前に出る驚きを減らします。

### 4.5 Windowsのフォーカス維持、Waylandの案内、コントロールパネルの整合

- **Windowsでのフォーカス奪取対策（Issue #355の制約2）**: Windowsでは`focusable(false)`を指定しても、ハンドルを押した瞬間にWebView2がウィンドウをアクティブにしてゲームからキーボードのフォーカスを奪います。`companion_handle`のHWNDをサブクラス化して`WM_MOUSEACTIVATE`へ`MA_NOACTIVATE`を返す方法（WebView2内の押下イベントが通ることを実機で検証）、またはパネル以外の切り替え操作（`toggle_*`、`edge_*`）の直後に直前の前面HWNDへフォーカスを戻す方法で、ゲーム操作を途切れさせないようにします。コントロールパネル、メイン画面、設定ウィンドウを開く操作は意図的にフォーカスを移します。
- **ネイティブWaylandでの案内**: `src-tauri/src/caption_overlay.rs`の`caption_overlay_supported`にならい、`companion_hexagram_supported`を追加します。グローバルなポインター位置が取れないネイティブWaylandでは、「六芒星のオーバーレイ」の節に`<EnvReadout tone="warning">`を出し、端の検出にはX11またはXWaylandが必要であること、トレイアイコンとコントロールパネルはそのまま使えることを明示します。
- **コントロールパネル（`CompanionPanel`）の見た目と状態の整合**:
  - `CompanionPanel.css.ts`に残っているブランド改定前の紺色フォールバック値（`#0f1622`、`#5b92ff`、`#1a2333`、`#3a4a63`）を[DESIGN.md](../../DESIGN.md)のダークプラムとライラックのトークンへ更新し、`borderRadius`を12 px（`rounded.dialog`）にそろえます。
  - `src-ui/logics/companion/status.ts`の`panelState()`を見直し、`mic.on`だけでなく6つのスイッチのいずれかがオンの間（およびおしゃべりAIの稼働中）は稼働中としてヘッダーに反映するようにします。
  - PR #1453に残っている定型文とコントロールパネルの文言・仕様の整合（PR #1453の判断9〜11）は、そちらの決定に合わせてそろえます。

## 5. 判断が要ること

実装を始める前に、次の9点について保守担当者の判断が必要です。この文書ではどれも決めずに残します。

### ★1 すべてのASTAROTウィンドウをトレイへ隠したときのおしゃべりAIの扱い

- **背景**: ASTAROTは毎回トレイで起動し（#1453）、VRChat中におしゃべりAIを使いながらメイン画面と設定ウィンドウをトレイへ閉じる使い方がありえます。一方、ADR-018は音声や画面を送っている間、それと分かる表示を求めています。
- **選択肢**:
  - **(a) 推奨**: トレイへ隠しても対話を続け、トレイメニューとコントロールパネルに稼働状態と「おしゃべりAIを終える」を出し、さらに両ウィンドウが隠れている間だけデスクトップにフォーカスを奪わない小さな常時最前面の送信中ピルを出す。VRChatでのトレイ運用とADR-018の常時表示を両立できます。
  - **(b) トレイとパネルのみ**: 対話は続け、稼働状態と終了操作はトレイメニューとコントロールパネルだけに置く（デスクトップに独立したピルは出さない）。
  - **(c) 全ウィンドウを隠したら終了**: メイン画面と設定ウィンドウの両方を閉じるか隠したら、おしゃべりAIの対話を自動で終える。追加ウィンドウなしで最も強いプライバシー保証になりますが、対話中はウィンドウを開いておく必要があります。

### ★2 設定ページの外に置くおしゃべりAIの導線

- **背景**: おしゃべりAIはすべての利用プリセットで常時表示される通常機能になりましたが、開始・割り込み・終了には「設定」→「声と読み取り」→「おしゃべりAI」（または稼働中の帯）へ行く必要があります。
- **選択肢**:
  - **(a) 推奨**: 設定と準備は「設定」→「おしゃべりAI」に置き、稼働中だけコントロールパネルとトレイメニューに操作（対話を終える、応答を止める、話し終わり）を出し、ホットキーに既定未割り当てで終了・割り込み・話し終わりを足す。開始は引き続き同意ダイアログから行います。
  - **（b） （a）に加えて開始ボタンを置く**: コントロールパネルに「おしゃべりAI」ボタンを置き、準備済みなら同意ダイアログを、未設定なら設定ページを開く。
  - **(c) 設定ページと送信中帯のみ**: トレイ、コントロールパネル、ホットキーにはおしゃべりAIの導線を足さない。

### ★3 おしゃべりAIページの並び順（対話先頭か接続先先頭か）

- **背景**: 現在の`TalkAi.tsx`では接続先カタログ、ローカルURL、OpenAIキーが「対話」と「画面共有」より上にあります。設定済みの利用者は毎回スクロールが要り、初回利用者は未設定のキーやURLをすぐ見つける必要があります。
- **選択肢**:
  - **(a) 推奨**: 「対話」（`<EnvReadout>`、選択中サービスの要約、出力先、開始・終了）と「画面共有」を先に置き、接続先カタログと認証情報は`<SetupSection>`で畳む（未設定なら自動で開き、準備済みなら一行状態に畳む。ASR、TTS、RVCのページと同じ作法）。
  - **(b) 接続先カタログを先頭のままにする**: 現在の並び順（ローカル系→API系、#1266の決定17）を保ちつつ、`<EnvReadout>`、`data-settings-group`、画面詳細の折りたたみだけを適用する。

### ★4 Gemini Liveのカタログ掲載と対話オプション（声と指示）

- **背景**: `native/talk-ai/src/gemini.rs`は共通セッションループ上で実装・試験済みで、`SessionSettings`も`voice`と`instructions`を受け取れますが、中核のカタログとUIにはまだつながっていません。
- **選択肢**:
  - **(a) 推奨**: Gemini Liveを`/get/data/talk_ai_catalog`へ載せ（ADR-013の専用キー枠`TALK_AI/gemini`とADR-018の4の注意書き付き）、折りたたみの「声と話し方」節で任意の声と短い指示を設定できるようにする（基礎UX修正の次の段階として実装）。
  - **(b) Gemini Liveのみ載せる**: カタログにGemini Liveを足すが、声と指示の設定は足さずサービス既定のままにする。
  - **(c) 両方見送る**: 当面はOpenAI RealtimeとvLLM-Omni、既定の声・空の指示のままとする。

### ★5 上部バーの「読み上げを停止」「ミュート」とおしゃべりAIの関係

- **背景**: メイン画面と設定画面の上部バーにある「読み上げを停止」はTTSの再生を止め、「ミュート」はTTSや仮想マイク出力を無音にします。現在、おしゃべりAIの応答中に「読み上げを停止」を押してもAIの応答音声は止まりません。
- **選択肢**:
  - **(a) 推奨**: 「読み上げを停止」はTTS専用に保ち（[DESIGN.md](../../DESIGN.md)の一意な意味を守る）、「ミュート」は仮想マイクへ流すおしゃべりAI出力も確実に無音にし、おしゃべりAIの送信中帯に「応答を止める」ボタンを「対話を終える」と並べて置く。
  - **(b) 共通の停止にする**: 上部バーの「読み上げを停止」で、TTSのキュー消去に加えておしゃべりAIの応答再生も割り込んで止める。

### ★6 画面の端に隠れている間の六芒星の見つけやすさ

- **背景**: 隠れている間は画面上に目印が一切ないため、オンにした直後や端・モニターを変えた直後に、幅158 pxの反応帯がどこにあるか分かりにくくなります。
- **選択肢**:
  - **(a) 推奨**: 普段は完全に非表示のまま（ゲーム画面の邪魔をしない）にし、設定でオンにしたときと端・モニターを変えたときに選んだ端へ2秒間だけライブ表示し、「設定」→「デザイン」→「六芒星のオーバーレイ」に「位置を確かめる」ボタンを置く。
  - **(b) 待機中も薄い端タブを出す**: 隠れている間も反応帯の位置に2〜3 pxの細い目印を出し、完全非表示へ切り替える項目を添える。
  - **(c) 非表示のままプレビューなし**: 現状どおり完全非表示とし、設定からのプレビューも足さない。

### ★7 初期表示の3スイッチ、回転位置の記憶、隠れた側のオン表示

- **背景**: 既定の右端で`turns = 0`のとき、`baseRotation("right")`の計算上`rvc`、`listening`、`ocr`が前に出て、`mic`、`translation`、`tts`が画面外へ隠れています。画面外に回ったスイッチがオンでも分からず、回転位置も再読み込みで戻ります。
- **選択肢**:
  - **(a) 推奨**: どの端でも`turns = 0`で`mic`、`translation`、`tts`が内側を向くよう基準角を直し、利用者が回した位置を記憶し、画面外にオンのスイッチが1つ以上ある間は外周リングに小さなLilacの印を出す。
  - **(b) 初期の向きだけ直す**: どの端でも`mic`、`translation`、`tts`が初期表示になるようにだけ直し、回転位置の記憶と画面外オンの印は足さない。
  - **(c) 現在の幾何のままにする**: `baseRotation`と回転状態の扱いを変えない。

### ★8 ホイール以外の回転操作と中央六角形の記号

- **背景**: 初回5秒の案内が消えたあとは、六芒星を回せることが見た目から伝わらず、マウスホイールなしでは回せません。また中央の六角形は空欄のままで、押すとコントロールパネルが開くことが分かりにくい状態です。
- **選択肢**:
  - **(a) 推奨**: 中央の六角形に控えめな記号を入れ、ホイール回転に加えて外周リングの両端の小さな回転ボタン（または端の半見え三角形を押して回す操作）を足す。
  - **(b) 中央の記号のみ**: 中央六角形にだけ記号を入れ、魔法陣のすっきりした輪郭を保つため回転はホイール専用にする。
  - **(c) どちらも変えない**: 空の中央六角形とホイール専用のままにする。

### ★9 選んだ画面端に沿った六芒星の位置

- **背景**: 六芒星は常に選んだ端の中央（50%）に出るため、ゲームのHUD、スクロールバー、ウィンドウの端の操作と重なる場合があります。
- **選択肢**:
  - **(a) 推奨**: 中央（50%）を既定にしつつ、「六芒星のオーバーレイ」の節に端に沿った3段階の位置（先頭・中央・末尾。作業領域の25%・50%・75%）を選ぶ項目を足す。
  - **(b) 端に沿ってドラッグ移動**: 開いている六芒星を端に沿ってドラッグで動かし、位置の割合を保存する。
  - **(c) 中央に固定のまま**: 位置の設定は足さず、端の中央（50%）に固定する。

## 6. 実装のIssue分解案（起票前）

`★1`〜`★9`が決まったあとに実装を分けるための案です。Issueはまだ起票していません。

| 順 | Issue案 | 範囲 | 前提 |
|---|---|---|---|
| 1 | おしゃべりAI: 複数ウィンドウの送信中帯と中核状態の修正 | 中核の状態応答に`provider_id`、`provider_name`、`share_output`を足し、`SettingsWindowApp.tsx`と`App.tsx`の両方に`TalkAiIndicator`を置き、独立設定ウィンドウからの音声・画面開始を確実にする | なし（必須修正） |
| 2 | おしゃべりAI: 設定検索、`<EnvReadout>`、グループ枠、画面詳細の折りたたみ、送信中帯の磨き上げ | `useConfigSearch.ts`へ`talk_ai`を登録し、`data-settings-group`と`<EnvReadout>`を適用し、画面パラメーターを畳み、`TalkAiScreenDialog`へ`detail`を足し、`TalkAiIndicator`に仮想マイク出力バッジと直接操作を足す | `★3`、`★5` |
| 3 | おしゃべりAI: トレイ・パネルでの表示、トレイ収納時の挙動、任意ホットキー | `CompanionStatus`、トレイメニュー、`CompanionPanel`におしゃべりAIの状態を足し、決まったトレイ収納時の挙動と任意ホットキーを実装する | Issue 1、`★1`、`★2` |
| 4 | 六芒星: 画面端の見切れ修正、安全ホバー経路、収納アニメーション、視認性向上 | `OUT_ALONG`寸法と斜め三角形の札配置を直し、「共通の設定」の安全経路を入れ、収納アニメーションを付け、背景コントラストと未準備スイッチの文言を整える | なし（必須修正） |
| 5 | 六芒星: 初期の向き、回転の手がかり、設定プレビュー、端に沿った位置 | 右端の既定の向きを直し、決定に応じて設定時の2秒プレビュー、回転位置の記憶、画面外オンの印、中央記号、押して回す操作、端の位置設定を入れる | Issue 4、`★6`〜`★9` |
| 6 | 六芒星とパネル: Windowsのフォーカス維持、Waylandの案内、`CompanionPanel`の整合 | `companion_handle`のWindowsフォーカス奪取対策、ネイティブWaylandでの`<EnvReadout>`案内、`CompanionPanel`の配色・角丸・`panelState()`の修正を入れる | Issue 4 |
| 7 | おしゃべりAI: Gemini Liveのカタログ接続と対話オプション | `native/talk-ai/src/gemini.rs`を中核カタログへつなぎ（ADR-013キー枠とADR-018注意書き付き）、採用なら声と指示の折りたたみ設定を足す | Issue 2、`★4` |
| 8 | 利用者ガイド（`site/`）とライセンス台帳の更新（コードオーナーのレビュー対象） | おしゃべりAIのガイドページとライセンス台帳の追記（#388の段階7）、トレイ常駐・コントロールパネル・六芒星のガイドページ追加（PR #1453の決定8） | Issue 2、5、6 |

## 7. 対象外と関連する既存の課題

- **おしゃべりAIの「ガワ」オーバーレイ（#977）と代理会話モード（#980、#1093）**: 別のIssueで追跡しており、今回のブラッシュアップの対象外です。
- **おしゃべりAIのマイクと出力先の回り込み検査（#1402）**: 独立したIssueとして既に起票されているため、並行して進められるよう切り分けます。
- **視覚入力のない音声対話モデル（Moshi、Shizuku-Duplex）**: PR #969の決定7とADR-018のライセンス確認方針に従い対象外のままにします。
- **PR #1453の定型文の文言と仕様の整合（判断9〜11）**: PR #1453側で追跡しており、Issue 8（`site/`）と合わせてそろえます。
- **VR UIの変更**: おしゃべりAIもデスクトップの六芒星オーバーレイも、SteamVRオーバーレイやVR UIの通信契約（`vrPanelWire.ts`、SEC-03）は変えません。
