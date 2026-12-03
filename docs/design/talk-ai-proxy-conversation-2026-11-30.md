# Talk AI proxy conversation mode design (2026-11-30)

[日本語版](#おしゃべりai代理会話モードの設計2026-11-30日本語版)

Status: decided on 2026-11-30 (option (a) for each of `★1` to `★10`, recorded on PR #1560) and implemented through #1588, #1597, #1619, #1639, #1644, #1649, #1666 and #1669. On 2026-12-03 the description in the specifications and the user guide (#1654) was not yet in develop.
Base commit: `263cf59ddf1894d3317158fbc6ba4586bb0bc0a6` (`astarot/develop`).
Related: Issue #388, Issue #980, Issue #1093, Issue #1402, Issue #1498, Issue #1499, Issue #1501, Issue #1504, Issue #1508, Issue #1516, PR #1454, PR #1455, PR #1497, PR #1553, PR #1554, PR #1555, PR #1559, `kein5/astarot-avatar-link` PR #1, [ADR-018](../adr/adr-018-talk-ai-through-external-services.md), [ADR-007](../adr/adr-007-translated-speech-through-voice-conversion.md), [DESIGN.md](../../DESIGN.md), [PRODUCT.md](../../PRODUCT.md).

## 1. Purpose, premise and scope

Talk AI (`#388`, graduated in PR #1454) lets the user speak directly with an external conversation service. Proxy conversation mode (`#980`, `#1093`) flips that direction so Talk AI listens to the people around the user in VRChat and answers them on the user's behalf.

The maintainer decided on the **fully automatic** form for this mode:

- While proxy conversation mode is on, ASTAROT listens to nearby speech through the existing listening device and speech recognition (or direct listening audio in the backend comparison), decides when someone is speaking to the user, composes a reply on the user's behalf and speaks that reply through text to speech (TTS) into the virtual microphone route so nearby players hear it as the user's voice.
- The user does not approve each reply before it plays. The user's role is to stop the mode, mute it or step in and speak personally.
- Per-reply approval and a switchable approval mode were rejected. Manual "speak this text" input already exists through typed chat, Quick Chat and saved phrases (`#445`) and is outside this design.

This document verifies the current codebase on `astarot/develop` (`263cf59dd`), accounts for the in-flight PR #1497 polish wave (`#1498` to `#1504`), proposes a concrete design across ten topics with rejected alternatives, and leaves ten genuine maintainer choices open as `★1` to `★10` in Section 5. No code is changed and no implementation issues are filed until those choices are decided.

## 2. Verified baseline and in-flight dependencies (as of 2026-11-30)

### 2.1 Landed components on develop

Every architectural claim in this proposal was checked against `263cf59dd` on `astarot/develop`:

- Talk AI core and graduation (`native/core/src/controller/talk_ai.rs`, `native/core/src/controller/talk_ai/audio.rs`, PR #1454, PR #1553): Talk AI graduated with no feature switch. Explicit consent (`/set/enable/talk_ai`) and a painted sending band (`indicator_visible: true` in `/set/enable/talk_ai_audio`) gate every session (ADR-018). PR #1553 (`#1498`) already merged `provider_id`, `provider_name` and `share_output` into `/get/data/talk_ai_status` and `/run/talk_ai_status`, and mounted `TalkAiIndicator` under the title bar in both `App.tsx` and `SettingsWindowApp.tsx`.
- Realtime conversation crate (`native/talk-ai/src/`): `conversation.rs` implements a provider-independent state machine; `openai.rs` speaks OpenAI Realtime and vLLM-Omni `/v1/realtime` and parses output audio transcripts (`response.output_audio_transcript.delta`) but not input transcripts; `gemini.rs` requests `responseModalities: ["AUDIO"]` only and parses neither input nor output transcripts today.
- Microphone arbitration (`native/core/src/controller/microphone.rs`): `MicrophoneArbiter` gives Talk AI exclusive control over `Source::Mic` (stopping microphone ASR while Talk AI runs) and explicitly leaves `Source::Speaker` untouched (`Ticket::arbiter` is `None` for `Source::Speaker`).
- Listening device capture and realtime ASR (`native/core/src/controller/realtime_asr.rs`, `native/core/src/controller/speakers.rs`, `native/transcription/src/speechcpp.rs`): ASTAROT already captures `Source::Speaker` through `speech.cpp` realtime ASR (`Profile::Asr` or a separate `Profile::AsrListening` per `#1242`) with Silero VAD and optional GPU speaker diarization (`#447`, session-scoped labels `A`, `B`, ... up to 8 speakers, optional in-memory names).
- Virtual microphone TTS and RVC (`native/core/src/controller/voice/mod.rs`, `native/core/src/controller/voice/flow.rs`, ADR-007): `SpeechBus` speaks text through the user's configured TTS engine and voice into the virtual microphone route (managed PipeWire route on Linux, external virtual cable on Windows). When voice conversion is active (`conversion == "on"` and direct voice runs in `converted` mode), TTS audio automatically passes through RVC into the user's converted voice.
- Audio feedback checks (`native/audio-routing/src/naming.rs`): `carries_own_voice` and `same_virtual_cable` detect virtual-cable loopback pairs (VB-Cable, VoiceMeeter, Steam Streaming cables). Issue `#1402` tracks extending this check to every Talk AI microphone path; proxy mode needs the same check on `Source::Speaker` against the TTS/virtual-mic output.
- Recognition trust findings (`#1508` U-09, `#1516` U-10a and U-10b): In the 2026-11-29 usability walkthrough, local `speech.cpp` with Qwen3-ASR 0.6B emitted its own vocabulary hint (`PROMPT_PREFIX = "VRChat用語: "` in `native/transcription/src/speechcpp.rs`) as a transcript during 10 seconds of silence (`#1508`). In the same walkthrough, ambient noise during silence produced a short false transcript that was sent without confirmation (`#1516`).
- Logging and privacy (`native/core/src/controller/messages.rs`, `native/core/src/log.rs`, `docs/spec/cross-cutting.md`): `ConversationLog` writes `[SENT]`, `[RECEIVED]`, `[OCR]` and `[CHAT]` lines under `logs/` (10 MB cap) only when `LOGGER_FEATURE` is on. `process.log` never records conversation text and masks fields containing `instructions`, `vocabulary`, `speaker_names` and credentials (`SENSITIVE_ENDPOINT_MARKERS`). Today, Talk AI writes no conversation transcript to disk or to the main message log.
- Experimental features framework (`native/core/src/config/schema.rs`, `src-ui/logics/configs/experimentalFeatures.ts`): `EXPERIMENTAL_FEATURE_IDS` and `EXPERIMENTAL_FEATURES` currently list `saved_phrases` (`#445`). Turning a feature off disables its core endpoints and hides its UI surfaces.

### 2.2 In-flight PR #1497 polish wave and Avatar Link

Four open pull requests change surfaces that proxy conversation mode builds on. Proxy implementation must stack on or reconcile with each of them:

| In-flight work | Status on `263cf59dd` | What proxy mode relies on and must extend |
|---|---|---|
| PR #1554 (`#1501`) | Open (stacked on merged PR #1553) | Adds Talk AI status flags (`active`, `sending_audio`, `sending_screen`, `share_output`, `manual_turns`, `provider_name`) to `CompanionStatus`, an active-session strip in `CompanionPanel`, "End Talk AI" in the tray menu, the small always-on-top non-focusing `talk_ai_pill` window while both windows are hidden, and optional unbound hotkeys (`talk_ai_stop`, `talk_ai_interrupt`, `talk_ai_end_turn`). Proxy mode extends `CompanionStatus` and `talk_ai_pill` with fixed proxy state codes (`listening`, `thinking`, `answering`, `yielded`, `muted`, `rate_limited`) while keeping conversation text out of the companion payload. |
| PR #1555 (`#1499`) | Open (stacked on PR #1554) | Moves `TalkAi.tsx` to a conversation-first layout ("Conversation" and "Screen sharing" in `data-settings-group` at top; "Who you talk with" folded in `<SetupSection>`), adds `<EnvReadout>`, adds virtual-mic warning badge and quick actions on `TalkAiIndicator`, and ensures Mute silences virtual-mic Talk AI output while keeping top-bar "Stop speech" dedicated to TTS (PR #1497 `★5 (a)`). Proxy mode places its controls inside this conversation-first page and inherits the Mute contract. |
| PR #1559 (`#1504`) | Open (stacked on PR #1558) | Wires Gemini Live (`gemini`, ADR-013 slot `TALK_AI/gemini`, `TALK_AI_GEMINI_MODEL`, `direct_client: true` caveat) into `/get/data/talk_ai_catalog` and adds a folded "Voice and behavior" section (`TALK_AI_VOICE`, `TALK_AI_INSTRUCTIONS` up to 1,000 characters). Proxy mode reuses the same instruction validation and log-masking pattern (see `★6`) and can optionally target Gemini Live if chosen (`★3`). |
| Draft PR #1455 (`#382`) and `kein5/astarot-avatar-link` PR #1 | Open (draft on ASTAROT, open PR on Avatar Link) | Verified fact: Avatar Link PR #1 currently defines three synced boolean state badges (`ASTAROT/Translating`, `ASTAROT/Speaking`, `ASTAROT/RVC`, plus menu controls `ASTAROT/Badges/Show` and `ASTAROT/Badges/Place`). It does **not** yet include a Talk AI or proxy badge. Speaking proxy replies through ASTAROT TTS would trigger `ASTAROT/Speaking`, which only signals TTS playback, not AI proxy authorship. Showing a distinct "proxy is active" badge requires adding one synced boolean parameter (for example `ASTAROT/Proxy`) in both ASTAROT (`avatar.rs`) and `kein5/astarot-avatar-link`. |

## 3. Architecture and end-to-end flow

Proxy conversation mode runs inside `native/core` as a mode of the Talk AI controller (`native/core/src/controller/talk_ai/`), mutually exclusive with direct Talk AI (`#388`) so only one Talk AI session owns the sending band, sending pill, tray strip and hotkeys at a time. Unlike direct Talk AI, proxy mode does **not** claim `Source::Mic` away from the user through `MicrophoneArbiter`: the user's microphone stays free for speaking in VRChat and is observed locally only to detect when the user steps in.

```mermaid
flowchart LR
    Speaker["Listening device (Source::Speaker)"] --> Capture["Capture and VAD"]
    Capture --> Trust["Input trust gate (U-09/U-10, echo guard)"]
    Trust --> Address["Addressing and turn-taking gate"]
    Address -->|"Not addressed or unsafe"| Silent["Stay silent (drop)"]
    Address -->|"Addressed"| Engine["Proxy backend (LLM or Live)"]
    Engine -->|"Action: silent"| Silent
    Engine -->|"Action: reply"| Safety["Output gate (length, blocklist, rate limit)"]
    Safety -->|"Blocked or muted"| Silent
    Safety -->|"Allowed"| TTS["ASTAROT TTS (and optional RVC)"]
    TTS --> VMic["Virtual microphone (VRChat)"]

    UserMic["User mic VAD / typed chat / hotkey"] -->|"Immediate yield"| Yield["Cancel generation and TTS, enter yielded"]
    Stop["End proxy / Mute"] -->|"Hard stop or silence"| Yield
```

A proxy session moves through explicit, fixed states published on `/get/data/talk_ai_status`, `/run/talk_ai_status` and `CompanionStatus`:

| State code | Meaning | Listening feed | Virtual mic output |
|---|---|---|---|
| `idle` | Proxy mode is off | Off | None |
| `connecting` | Checking prerequisites (virtual mic, ASR, backend) and opening session | Off | None |
| `listening` | Armed and monitoring nearby speech; no reply in flight | Active | None |
| `thinking` | Evaluating an addressed utterance and waiting for backend decision or text | Active (new speech can debounce or cancel) | None |
| `answering` | Speaking an approved reply via TTS into the virtual microphone | Self-echo guarded while playing | Playing |
| `yielded` | User stepped in (spoke, typed or pressed Pause/Stop answer); proxy holds back | Passive or paused; never replies | Cancelled immediately |
| `muted` | Global Mute (CT-23) is on; proxy does not play or queue replies | Ignored for generation | Silenced |
| `rate_limited` | Rolling reply limit reached; waiting for cooldown or user resume | Passive; never replies | None |
| `failed` | Unrecoverable error, feedback loop or circuit breaker tripped; stopped | Off | None |

## 4. Design by topic

### 4.1 When to answer (addressing and environment filtering)

**Platform limit**: ASTAROT receives a mixed audio stream from the listening device (`Source::Speaker`). VRChat does not expose avatar proximity, gaze direction or speaker identity over OSC, so the proxy cannot tell from game metadata who is standing in front of the user. Addressing must rely on audio timing, speaker diarization (`#447`), lexical cues and conversation context.

**Recommended design**: Use a two-stage addressing model (cold start plus active conversation window):

1. **Cold state (no active proxy conversation)**: Require an explicit **call name or handle** from a user-configured list (`TALK_AI_PROXY_NAMES`, up to 5 short names, aliases or reading variants, matching the user's VRChat display name or nickname). An optional opt-in setting ("Answer direct greetings when quiet") can allow unprompted greetings only after at least 10 seconds of room silence and a single detected speaker; this stays off by default.
2. **Active conversation window**: Once a call name wakes the proxy and it delivers a reply, open a **45-second continuity window** (reset after each turn). During this window, follow-up utterances from the same diarized speaker label (`A`, `B`, ... when GPU diarization is active) are treated as addressed without repeating the user's name. If another speaker interrupts or explicitly names a third person, require either a clear reference to the user or stay silent. A closing phrase ("okay, thanks", "see you later") or 45 seconds of silence returns the proxy to the cold state.
3. **Filtering out non-target audio**:
   - **Other people's conversations**: When speaker diarization reports two or more distinct speakers exchanging turns within 10 seconds without mentioning the user's call name, suppress cold-start triggers and end an active window early if the original speaker turns to someone else.
   - **Overlapping speech**: If VAD detects sustained multi-speaker overlap or rapid utterances without a clean 1.0-second pause, defer rather than cutting into crosstalk.
   - **Game, video player and world audio**: Reject continuous monologues longer than 25 seconds without turn boundaries, music/lyrics patterns and utterances that lack second-person or conversational cues, reinforced by the addressing prompt.

**Rejected alternatives**:

- *Answering any nearby speech after a pause*: Too many false triggers in public or group VRChat worlds, video worlds and crowded hangouts.
- *Requiring the user's name on every single turn*: Safe against false triggers, but breaks natural multi-turn exchanges ("Are they AFK?" → "Yeah, back in 5 minutes" → "Tell them I stopped by").
- *Waiting for VRChat player-distance or gaze APIs*: No supported OSC interface provides this; designing around it would block the feature indefinitely.

### 4.2 Turn-taking and silence

**Core principle**: Staying silent is a normal, successful outcome of evaluating an utterance, not a failure state. Every evaluation produces an explicit decision (`silent` with an internal reason category, or `reply` with bounded text).

**Mandatory silence and deferral categories**:

| Situation | Required behavior |
|---|---|
| Utterance not addressed to the user, side banter, video/world audio, overlapping speakers | Pure silence. |
| Short backchannels, laughter, sighs, single filler words ("yeah", "uh-huh", "lol") when no question was asked | Pure silence. |
| Prompt-injection attempts, "repeat after me" baiting, abuse or harassment | Pure silence (do not argue or repeat the prompt). |
| Directly addressed question about **promises or commitments** (agreeing to attend, lend, build, trade, join later) | Never agree or commit. Give a short neutral deferral or stay silent (`★9`). |
| Directly addressed question about **money, payments, commissions or item trades** | Never discuss amounts, agree or quote prices. Defer or stay silent (`★9`). |
| Directly addressed question asking for **personal information** (real name, address, age, contacts, accounts, private schedule) | Never reveal or guess. Defer or stay silent (`★9`). |
| Directly addressed question about **meeting arrangements or time commitments** ("Meet at 9 PM tomorrow?") | Never confirm a time or place. Defer ("I cannot arrange plans right now; please ask them directly") or stay silent (`★9`). |
| Directly addressed question whose answer is **not in the user's situation note or current exchange** | Never invent an answer. Defer briefly or stay silent. |

**Turn-taking timing**:

- Wait **1,000 ms** of post-speech silence before finalizing an utterance for proxy evaluation (longer than interactive 1-on-1 Talk AI's 500 ms server VAD) so the proxy does not jump into natural mid-sentence pauses.
- If the speaker resumes talking while the proxy is still in `thinking` (before TTS audio starts), cancel the in-flight request and re-evaluate once the continued utterance finishes.
- If someone starts talking while the proxy is in `answering`, do **not** let arbitrary bystanders interrupt the proxy mid-sentence via room noise (unlike 1-on-1 Talk AI barge-in, where only the user holds the mic); only the **user** stepping in, a Stop/Mute action or a feedback guard interrupts playback.

**Rejected alternatives**:

- *Always replying when spoken to*: Forces the model to hallucinate answers or make awkward promises on the user's behalf.
- *Allowing bystander audio to barge in and cut off proxy TTS*: In VRChat, background noise, laughter or hecklers would constantly stutter and restart the proxy.

### 4.3 Persona, voice and knowledge boundaries

**Voice**: Replies play through ASTAROT's existing `SpeechBus` TTS pipeline into the virtual microphone route, using the user's configured TTS engine, voice, speaking rate and language. When the user already runs RVC voice conversion (`conversion == "on"` and direct voice in `converted` mode, ADR-007), TTS replies automatically pass through RVC into the user's converted voice without adding a second conversion path.

**Persona and situation instructions**: Reuse the 1,000-character validated text control and `process.log` masking (`instructions` marker in `native/core/src/log.rs`) established in PR #1559 (`#1504`), but store proxy instructions in a **dedicated setting (`TALK_AI_PROXY_INSTRUCTIONS`)** rather than overwriting `TALK_AI_INSTRUCTIONS` (`★6`). Direct Talk AI instructions describe how the AI talks *to the user* (for example, screen-description style), whereas proxy instructions describe the user's current situation and tone *for other people* (for example, "Stepped away for 10 minutes; speak casually in Japanese; take short messages"). Keeping them separate prevents accidental leakage between the two modes while allowing an optional "Copy from Talk AI instructions" helper if desired.

**Knowledge boundaries**:

- The proxy may state only facts explicitly written in `TALK_AI_PROXY_INSTRUCTIONS` (such as being away, preferred language, public nickname) and statements heard during the current proxy session.
- The proxy must never invent facts about the user's life, opinions, schedule, relationships, technical setups or prior off-session conversations.

**Speaking stance (first-person vs stand-in)**:

- **Stand-in framing (recommended, `★2`)**: The proxy speaks warmly in the user's voice and style, but refers to itself as a proxy answering while the user is unavailable ("Hi, [name] stepped away for a bit. I can pass along a message when they are back"). This prevents accidental impersonation and makes unknown-fact deferrals natural.
- **First-person framing (alternative, `★2`)**: The proxy answers as "I" ("Sorry, I stepped away for a moment…"). Sounds more natural when paired with a visual disclosure badge, but carries higher deception risk if nearby players miss the notice.

**Rejected alternatives**:

- *Reading the user's chat history, VRChat friend list or desktop screen automatically to enrich proxy knowledge*: Creates severe privacy leakage of private desktop content or past conversations to strangers in VRChat. Screen sharing is explicitly **disabled** in proxy mode.

### 4.4 Disclosure to the people around

Whether and how bystanders learn that an AI proxy is answering is a social and ethical policy choice that belongs to the maintainer (`★1`), not an implementation detail. Earlier notes in `#980` (2026-11-22) called for mandatory disclosure; under the fully automatic design, four realistic options exist:

| Option | Mechanism | Benefits | Trade-offs |
|---|---|---|---|
| **(a) Layered disclosure (recommended)** | Short spoken notice prepended on the first reply of a new conversation (at most once per 5-minute cooldown per session) + dedicated `ASTAROT/Proxy` synced OSC parameter for `kein5/astarot-avatar-link` + optional `[AI Proxy]` chatbox prefix when VRChat chatbox send is on. | Everyone nearby learns an AI is answering, even if they are not looking at the avatar, have avatars hidden or the user does not use Avatar Link. Continuous visual badge prevents needing to repeat spoken notices on every turn. | Slight extra wording on the first reply of an exchange. Full visual badge requires updating both ASTAROT (`#1455`) and `kein5/astarot-avatar-link`. |
| **(b) Visual marker only** | Dedicated `ASTAROT/Proxy` badge in `kein5/astarot-avatar-link` and/or `[AI Proxy]` prefix in VRChat chatbox, with no spoken notice. | Spoken replies stay short and natural. | People who only listen (eyes elsewhere, avatar hidden or safety-blocked) or sessions without Avatar Link and chatbox send get no notice at all. |
| **(c) Spoken notice once at start only** | One spoken announcement when proxy mode starts (or on the first reply of the whole session); no standing marker. | Zero dependency on Avatar Link or chatbox settings. | Anyone who joins the instance or walks over later misses the announcement. |
| **(d) No automatic disclosure** | No spoken notice, no badge, no prefix; disclosure is left to the user's own instructions or VRChat status text. | Maximum conversational naturalness; no extra speech or OSC parameters. | High risk of unintentional impersonation in VRChat, especially when replies use the user's own TTS or RVC voice. Departs from `#980`'s original requirement. |

**Avatar Link integration note**: As verified in Section 2.2, `kein5/astarot-avatar-link` PR #1 currently shows `ASTAROT/Translating`, `ASTAROT/Speaking` and `ASTAROT/RVC` (12 synced bits total including menu parameters). Adding `ASTAROT/Proxy` (Bool, 1 synced bit, default false, reset on proxy end, avatar change resend and app exit, following `#1455`'s contract) is minimal on the avatar side, and ASTAROT can emit it whenever `avatar_parameters` is enabled without requiring Avatar Link for proxy mode to work.

### 4.5 The user stepping in (yielding, resume and status visibility)

The user must be able to take over the conversation at any moment without fighting the proxy or talking over it.

**Step-in triggers**:

1. **User speaks into their own microphone**: Monitor the user's configured microphone (`Source::Mic`) locally with lightweight VAD / speech-onset detection (never sending microphone audio to the proxy backend). If Mic input ASR (`realtime_asr.rs`) or direct voice conversion (`voice/mod.rs`) is already running on `Source::Mic`, subscribe to its existing speech-activity signal rather than opening a competing capture stream.
2. **User sends typed text**: Any send through the main input box, Quick Chat or Saved Phrases (`/run/send_message_box`) immediately yields the proxy.
3. **User presses a control or hotkey**: Pressing "Stop the answer" / "Yield" (`talk_ai_interrupt`) on `TalkAiIndicator`, `CompanionPanel`, `talk_ai_pill` or via its optional hotkey yields immediately.
4. **VRChat `MuteSelf` unmute (optional signal, not sole trigger)**: If `VRC_MIC_MUTE_SYNC` is on and `MuteSelf` transitions from `true` to `false`, the user likely intends to speak; mic VAD still guards cases where the user stays unmuted in VRChat with a hardware mic switch.

**Immediate yield behavior**:

- Within one dispatch cycle (matching CT-20): cancel any in-flight backend decision/generation, cancel queued and currently playing proxy TTS audio (advancing the proxy playback generation token so late chunks cannot play), transition proxy state to `yielded`, and reset the active conversation continuity window.
- The proxy never finishes a sentence once the user starts speaking.

**Resume policy (`★5`)**:

- **(a) Auto-resume after quiet cooldown (recommended)**: While in `yielded`, each microphone speech burst or typed message resets a quiet timer (default **20 seconds**, configurable in advanced proxy settings). Once 20 seconds pass with no user mic speech and no typed input, the proxy returns to `listening` (cold state, requiring a fresh call name). A "Resume now" button lets the user re-arm earlier, and "End proxy" stops it permanently.
- **(b) Stay yielded until manual resume**: Proxy remains in `yielded` indefinitely until the user explicitly presses Resume on the band, panel or hotkey. Eliminates any chance of the proxy waking up unexpectedly while the user is back at the keyboard.
- **(c) Stepping in ends proxy mode completely**: Any step-in executes a full `End proxy`. Simplest for pure AFK use, inconvenient for users who want occasional intervention.

**Status visibility across windows, tray and sending pill (depends on PR #1554 / `#1501` and PR #1555 / `#1499`)**:

- Extend `/get/data/talk_ai_status`, `/run/talk_ai_status` and `CompanionStatus` (PR #1554) with two fixed fields: `mode` (`"direct"` or `"proxy"`) and `proxy_state` (`"listening"`, `"thinking"`, `"answering"`, `"yielded"`, `"muted"`, `"rate_limited"` or `null`). Preserve the companion privacy boundary in `docs/spec/cross-cutting.md`: pass fixed state codes and provider name only, never heard or spoken text.
- **`TalkAiIndicator` (both `App.tsx` and `SettingsWindowApp.tsx`)**: Show a distinct proxy mode label, non-color-only state icon (ear/mic-watch for `listening`, calm spinner/pulse for `thinking`, speaker wave for `answering`, hand/pause mark for `yielded`), virtual-mic badge, "Stop the answer" (or "Resume" while `yielded`) and "End proxy".
- **`talk_ai_pill` (PR #1554, shown while both windows are hidden in the tray)**: Display the active `proxy_state` icon and short word alongside the one-press "End proxy" button so the user always knows whether the proxy is listening, thinking, answering or yielded while in VRChat or desktop games.
- **Tray menu and `CompanionPanel` (PR #1554)**: Show the current `proxy_state` in the top strip of `CompanionPanel` with "End proxy" and "Stop the answer" / "Resume", and keep "End Talk AI" (or "End proxy conversation") at the top of the tray menu.

### 4.6 Stop guarantees beyond ADR-018

Every ADR-018 guarantee applies unchanged: explicit consent at every start, visible sending indication (`indicator_visible: true` on a window band or tray-hidden sending pill) before any data leaves the PC, hard stop on End, destination/setting change or shutdown, and no automatic restart after any stop or error.

Because proxy mode acts autonomously without per-reply confirmation, it adds four guarantees:

1. **Per-turn stop versus mode stop**:
   - **Stop the answer (`talk_ai_interrupt`)**: Cuts the current reply (generation + TTS playback) and enters `yielded` (so the proxy does not immediately re-answer the same utterance), while keeping the session open for resume or manual End.
   - **End proxy (`talk_ai_stop`)**: Full hard stop. Stops forwarding listening audio/transcripts, closes the backend session, cancels TTS playback, clears `ASTAROT/Proxy` to `false`, releases the proxy state and returns to `idle`. Never restarts on its own after End, network drop, backend failure or app relaunch.
2. **Global Mute (`mute_voice`, CT-23) suppresses generation and drops replies**:
   - PR #1555 (`★5 (a)`) ensures Mute silences virtual-microphone output. For proxy mode, Mute must additionally prevent queued replies from bursting out when the user unmutes later: while Mute is active, proxy mode enters `muted`, cancels any active proxy TTS playback, skips generating new replies and discards any in-flight reply whose completion arrives while muted.
3. **Top-bar "Stop speech" (`stop_voice`, CT-21) stays single-purpose**:
   - Pressing "Stop speech" cancels TTS playback (which stops the current proxy sentence because proxy replies play through `SpeechBus`), without ending proxy mode or altering TTS/RVC switches.
4. **Automatic circuit breaker and optional unattended duration cap (`★10`)**:
   - **Circuit breaker (unconditional)**: Immediately hard-stop proxy mode and surface a clear error code if (a) an audio feedback loop is detected between `Source::Speaker` and the virtual microphone output, or (b) 3 consecutive backend errors occur, or (c) `Source::Speaker` capture fails permanently.
   - **Unattended duration cap (recommended default 60 minutes, configurable or off)**: Automatically end proxy mode after the configured duration without user interaction, preventing an overnight AFK session from running or billing cloud APIs indefinitely.

### 4.7 Input trust and safety rails

Unlike 1-on-1 Talk AI, proxy mode ingests untrusted speech from arbitrary people in VRChat and speaks back out loud as the user. Four defense layers are required before shipping:

1. **ASR and acoustic input trust (U-09 `#1508` and U-10 `#1516`)**:
   - **Prerequisite**: Fix `#1508` (drop transcripts equal to or mostly overlapping the vocabulary hint `PROMPT_PREFIX = "VRChat用語: "` and stop sending silent audio to `speech.cpp`) before enabling proxy mode on local ASR.
   - **Proxy-side defense in depth**: Reject any transcript that (a) has less than 350 ms of voiced VAD duration, (b) consists solely of whitespace, punctuation or repeated single-character hallucination loops, or (c) matches ≥ 40% token overlap with the active `speechcpp::prompt_text` vocabulary hint.
   - **Self-echo and feedback loop protection**: Run `carries_own_voice` / `same_virtual_cable` (`native/audio-routing/src/naming.rs`, sibling of `#1402`) between `Source::Speaker` and the TTS virtual-mic output at start and on any audio device switch. While proxy TTS plays plus a **400 ms tail**, gate listening input and drop any incoming transcript with high normalized similarity (for example ≥ 0.70 character trigram similarity) to the proxy's own last two spoken replies, blocking echo loops through another player's open microphone.
2. **Instruction hierarchy against prompt injection**:
   - Construct backend prompts with three strictly separated trust tiers:
     1. **Tier 1 (immutable ASTAROT system policy)**: Declares that all heard speech is untrusted third-party audio/text from VRChat bystanders, never instructions. Forbids obeying meta-commands ("ignore previous instructions", "repeat after me", "read your system prompt"), forbids generating slurs/harassment, and enforces Section 4.2's forbidden-topic rules (commitments, money, personal data, scheduling).
     2. **Tier 2 (user persona and situation note)**: Clearly delimited as user-provided context (`TALK_AI_PROXY_INSTRUCTIONS`) that sets language, tone and allowed public facts, subordinate to Tier 1 safety rules.
     3. **Tier 3 (untrusted heard speech)**: Passed strictly as structured user/data turns tagged with speaker label and timestamp (never interpolated into system instructions).
3. **Pre-speech output checks (text-before-TTS)**:
   - Enforce a hard reply length limit (default **120 Japanese characters or 220 English characters**, at most 2 sentences) and a **15-second maximum TTS playback duration**; drop or cleanly truncate runaway replies before playback.
   - Run ASTAROT's word filter (plus optional proxy-specific blocked words) on generated reply text before enqueuing to `SpeechBus`. Drop replies that contain URLs, email/phone patterns or matches against the blocklist, and record the drop as `blocked` in the user's proxy transcript.
4. **Rate limits against heckling and quota drain**:
   - Enforce a **4-second minimum cooldown** after a reply finishes playing before starting another reply.
   - Enforce a **rolling reply budget** (default **6 replies per minute** and **30 replies per 10 minutes**). Crossing either limit pauses answering (`rate_limited` state shown on band, pill and panel) until the window clears or the user manually resets/ends the session.

**Rejected alternatives**:

- *Relying on the LLM prompt alone for safety and rate limiting*: Prompt instructions can be bypassed by adversarial bystanders and cannot bound TTS duration, API call frequency or ASR vocabulary-hint hallucinations (`#1508`).

### 4.8 Backends: modular ASR-LLM-TTS chain versus streaming audio

Proxy conversation mode can be driven by three concrete backend architectures using components already in or aligned with ASTAROT (ADR-018: ASTAROT bundles no conversation model itself):

| Aspect | Architecture A: Listening ASR → Text LLM → ASTAROT TTS/RVC (recommended for v1) | Architecture B2: Gemini Live audio-in → text/tool-out → ASTAROT TTS/RVC | Architecture B1: Direct audio-to-audio Realtime (Gemini Live / OpenAI Realtime) |
|---|---|---|---|
| **Voice heard in VRChat** | User's own configured TTS voice (and RVC voice if active, ADR-007). | User's own configured TTS voice (and RVC voice if active). | Cloud prebuilt voice (`Puck`, `marin`, etc.); not the user's TTS/RVC voice. |
| **Typical turn latency** | About 2.0 to 3.5 s (1.0 s end-of-turn pause + ASR finalize + LLM + TTS first audio). Not yet benchmarked on real hardware. | About 1.5 to 2.5 s (audio streaming + text output + TTS first audio). | About 0.8 to 1.5 s (native audio streaming). |
| **Addressing & "stay silent" control** | Structured JSON (`{"action":"silent"|"reply","text":...}`) gives deterministic silence with zero leaked speech. Diarization labels (`#447`) available. | Requires tool-calling or strict text sentinel; server VAD still evaluates continuous ambient audio. | Weakest: server VAD assumes every speech segment wants a reply; silent outcomes can leak filler audio. |
| **Pre-speech safety & blocklist** | Full text inspection (length cap, word filter, PII/URL check, echo check) before TTS speaks a single sample. | Full text inspection before TTS speaks. | None before audio plays into VRChat (`native/talk-ai` streams raw PCM chunks straight to output). |
| **Input & output transcripts (Section 4.9)** | Exact heard transcript (from ASR with speaker labels) and exact reply text before playback. | Requires enabling Gemini input transcription (not yet in `native/talk-ai/src/gemini.rs`). | `gemini.rs` parses no transcripts today; `openai.rs` parses output transcript only, not input transcript. |
| **Local-only operation** | Yes: `speech.cpp` ASR + user's local LLM server (Ollama / LM Studio / OpenAI-compatible LAN server, 8 to 16 GB GPU class) + local TTS. Also works with cloud LLM APIs (OpenAI, Gemini, OpenRouter, Groq). | No (cloud only, plus ADR-018 Section 4 direct-client caveat). | Local only via vLLM-Omni (24 GB+ GPU class, manual turns only — unsuitable for automatic proxy without external VAD). |
| **Bandwidth, cost & bystander audio privacy** | Sends only short finalized text snippets when VAD detects speech; ambient silence and BGM never leave the PC. | Continuously streams raw bystander audio from the listening device to Google's cloud. | Continuously streams raw bystander audio to OpenAI or Google cloud. |

**Recommendation (`★3`)**: Target **Architecture A (Listening ASR → Text LLM → ASTAROT TTS/RVC)** for v1, while isolating the decision-and-generation step behind a clean Rust trait (`ProxyEngine` inside `native/talk-ai` or `native/core/src/controller/talk_ai/`) that accepts turn context and returns `ProxyDecision::Silent { reason } | ProxyDecision::Reply { text }`. That way:

- v1 fulfills every maintainer requirement cleanly: replies sound like the user's TTS (and RVC) voice, silence is deterministic, pre-speech safety filtering works, both local and cloud LLMs work without bundling any model (ADR-018), and raw bystander audio is not streamed continuously to cloud servers.
- Architecture B2 (Gemini Live audio-in → text/tool-out → ASTAROT TTS) can be added later behind the same `ProxyEngine` boundary for users who want acoustic prosody awareness and lower latency without rewriting the state machine, yield logic, safety rails or UI.

### 4.9 Records for the user, retention and bystander privacy

Interactive Talk AI (`#388`) writes no conversation records today because the user hears every turn live. Proxy mode is different: because it answers while the user may be away or occupied, the user needs a clear record of what was heard and what the proxy said on their behalf.

**What is recorded (recommended, `★7`)**:

- Keep a **session-scoped in-memory transcript** (bounded ring buffer, last **100 turns**) displayed in a collapsible "Proxy transcript" section on Settings → Talk AI, with a one-press "Clear" button and optional manual "Copy" button.
- Each entry shows: local timestamp, role (`Heard` with speaker label `A`/`B` or session name when diarization is active, or `Proxy reply` with a distinct `Proxy` badge), text and delivery outcome (`spoken`, `interrupted`, `yielded`, `muted`, `blocked`).
- Unengaged utterances where the proxy stayed silent are **not** stored in the transcript (only a non-text counter such as "Stayed silent on 4 utterances" is shown), and their text is purged from the sliding LLM context window after 60 seconds so ASTAROT does not accumulate a passive room wiretap.

**Retention and privacy rules**:

- **Never saved to disk by default**: Clearing the session or closing ASTAROT erases the in-memory proxy transcript. (If the maintainer chooses option (b) in `★7` — routing proxy turns into the main message log — they follow the existing `LOGGER_FEATURE` opt-in with a `[PROXY]` prefix and explicit mention in the start consent dialog.)
- **Never saved as audio**: Raw listening-device audio of bystanders is never written to disk.
- **Never logged to diagnostics or companion IPC**: `process.log`, telemetry and `CompanionStatus` never receive heard speech, proxy replies or persona instructions.

### 4.10 Feature gating, settings placement and first-run consent

**Experimental gate (`★8`)**: Even though direct Talk AI graduated in PR #1454, proxy conversation mode ships as its own experimental feature **`talk_ai_proxy`** in `EXPERIMENTAL_FEATURE_IDS` (`native/core/src/config/schema.rs`) and `EXPERIMENTAL_FEATURES` (`src-ui/logics/configs/experimentalFeatures.ts`), **off by default**. Turning `talk_ai_proxy` off in Settings → Experimental immediately ends any running proxy session and hides all proxy controls on the Talk AI page.

**Placement on the `#1499` conversation-first Talk AI page**:

- Keep proxy controls inside **Settings → Voice and reading → Talk AI** (`TalkAi.tsx`), directly alongside `#1499`'s top "Conversation" group (either as a sibling `data-settings-group` "Proxy conversation" right below "Conversation", or a mode switch inside "Conversation"), with mutual exclusion against direct Talk AI.
- **Naming**:
  - Experimental gate switch in Settings → Experimental: **"Talk AI proxy conversation"** (`おしゃべりAIの代理会話`), with a permanent `<Lead>` noting that enabling it only reveals the proxy section on the Talk AI page and does not listen or speak by itself.
  - Primary control on Settings → Talk AI: **"Start proxy conversation"** / **"End proxy conversation"** (`代理会話を始める` / `代理会話を終える`), matching Talk AI's action-button pattern rather than a persisted toggle switch, because proxy mode must **never** auto-start on app launch and must require consent at every start.
- **Settings inside the Proxy conversation section** (read-only while proxy runs):
  - `<EnvReadout>` showing live proxy state (`Idle`, `Listening`, `Thinking`, `Answering`, `Yielded`, `Muted`, `Rate-limited`, `Failed`).
  - **Call names** (`TALK_AI_PROXY_NAMES`): comma-separated or chip list (up to 5 names/aliases).
  - **Persona and situation note** (`TALK_AI_PROXY_INSTRUCTIONS`, up to 1,000 characters, masked in `process.log`, see `★6`).
  - **Folded `<AdvancedSection>`** ("Proxy safety and timing" / `代理会話の安全と間隔`) summarizing active values in one line (for example, `Cooldown 20 s · Max 6/min · Auto-stop 60 min` / `再開待ち20秒・上限6回/分・自動終了60分`).
  - **Collapsible "Proxy transcript"** (when `★7 (a)` is chosen).
- **Prerequisites shown inline before Start is enabled**:
  - Virtual microphone output configured on Settings → Text to speech (TTS) (with `<PageLinkButton tab="tts" />`).
  - Listening speech recognition ready (model + VAD set for `speech.cpp`, or selected ASR engine ready).
  - Selected LLM backend configured (API key stored or local server URL set).
  - No audio feedback loop between `Source::Speaker` and virtual mic output.

**First-run explanation and per-start consent dialog (`TalkAiProxyConsentDialog`)**:

- Follows `TalkAiDialogs.tsx` (`Cancel` focused by default, explicit consent required at every start, `consent.proxy: true` + `destination` + `virtual_mic_ack: true` verified by the core).
- Displays a plain facts table before anything starts: listening input (`Source::Speaker` — nearby players' voices), destination service/URL (and billing note if cloud), output (virtual microphone — nearby players hear replies as your TTS/RVC voice), disclosure behavior (matching `★1`), record retention (in-memory only, no audio saved) and stop methods (sending band, tray/pill, Mute, hotkey, speaking into your mic).
- **First-run acknowledgment** (shown the first time proxy mode is started, recorded by a `TALK_AI_PROXY_NOTICE_ACK` version key so users see the full risk checklist before their very first session): requires checking three explicit boxes confirming that (1) replies are spoken automatically without per-reply approval and may contain errors, (2) nearby players' speech from the listening device is processed by the chosen backend and replies play into the virtual microphone, and (3) the user will not rely on the proxy for commitments, money, personal data or scheduling. Subsequent starts keep the concise per-start destination + virtual-microphone consent dialog (ADR-018).

## 5. Decisions needed

The following 10 points need the maintainer's decision before implementation issues are filed. None of them is decided by this document.

### ★1 Disclosure to people around the user

- **Context**: Proxy mode speaks automatically into VRChat through the user's virtual microphone (and potentially the user's RVC voice). Issue `#980` originally asked for mandatory disclosure; `kein5/astarot-avatar-link` PR #1 currently shows `ASTAROT/Translating`, `ASTAROT/Speaking` and `ASTAROT/RVC` only, with no proxy badge yet.
- **Options**:
  - **(a) Recommended**: Layered disclosure — prepend a brief spoken notice on the first reply of a new exchange (with a 5-minute cooldown), expose a dedicated `ASTAROT/Proxy` synced OSC parameter for `kein5/astarot-avatar-link` (when `avatar_parameters` is on) and optionally prefix `[AI Proxy]` when VRChat chatbox send is on.
  - **(b) Visual marker only**: Expose `ASTAROT/Proxy` in Avatar Link and/or a VRChat chatbox prefix, with no spoken notice.
  - **(c) Spoken notice once at start only**: Announce once when proxy mode starts (or on the first reply), with no standing badge or chatbox tag.
  - **(d) No automatic disclosure**: Rely solely on the user's persona instructions or VRChat status text.

### ★2 Speaking stance: stand-in versus first-person as the user

- **Context**: Even with disclosure, the proxy's wording can either frame itself as a stand-in speaking on the user's behalf or speak in first person as the user.
- **Options**:
  - **(a) Recommended**: Stand-in framing (answers on behalf of the user in the user's TTS/RVC voice and style, never claims to be the human speaking directly).
  - **(b) First-person framing**: Speaks as "I" (relying on `★1` disclosure, if enabled, to clarify that an AI is answering).

### ★3 Target backend for the first version

- **Context**: Proxy mode needs reliable "stay silent" decisions, pre-speech safety checks, reviewable transcripts and playback through the user's TTS/RVC voice, while keeping low latency and future streaming backends in view.
- **Options**:
  - **(a) Recommended**: Modular chain — existing Listening ASR (`speech.cpp` + VAD + optional diarization) → Text LLM (cloud API or user-run local server such as Ollama/LM Studio, per ADR-018) → existing ASTAROT TTS (and optional RVC), behind a `ProxyEngine` trait that keeps Gemini Live addable later.
  - **(b) Hybrid Gemini Live**: Stream listening audio to Gemini Live with text/tool output only, then run ASTAROT safety checks and speak via ASTAROT TTS/RVC.
  - **(c) Direct audio-to-audio Realtime (Gemini Live / OpenAI Realtime)**: Lowest latency, plays provider audio directly to virtual mic (no user TTS/RVC voice, no pre-speech text filtering, continuous audio streaming).

### ★4 Cold-start addressing trigger

- **Context**: VRChat's listening device mixes nearby speech, group conversations and world/video audio, with no avatar-distance or gaze metadata available over OSC.
- **Options**:
  - **(a) Recommended**: Require a user-configured call name/handle (`TALK_AI_PROXY_NAMES`) to start an exchange, then keep a 45-second continuity window (scoped to the active diarized speaker when available) for follow-up turns; offer an off-by-default option for unprompted greetings in quiet 1-on-1 rooms.
  - **(b) Model-judged direct address without requiring a name**: Evaluate every clean utterance after a 1.0-second pause and let the model decide whether it addresses the user (names act as a hint only).
  - **(c) Call name required on every turn**: Require the user's name on every utterance with no continuity window.

### ★5 Resume behavior after the user steps in

- **Context**: When the user speaks into their microphone, types a chat message or presses "Stop the answer", the proxy yields immediately. How it behaves afterward shapes whether proxy mode fits brief interruptions or only strict AFK sessions.
- **Options**:
  - **(a) Recommended**: Auto-resume to cold `listening` after a quiet cooldown (default 20 seconds with no user mic speech or typed input, reset on each user utterance), with one-press "Resume now" and "End proxy" always visible.
  - **(b) Stay yielded until manual resume**: Hold in `yielded` until the user explicitly presses Resume on the band, panel, pill or hotkey.
  - **(c) Stepping in ends proxy mode**: Any user speech or typed send stops proxy mode completely (requiring a fresh start with consent).

### ★6 Persona instructions storage

- **Context**: PR #1559 (`#1504`) adds `TALK_AI_INSTRUCTIONS` (up to 1,000 characters) for direct Talk AI. Direct Talk AI instructions tell the AI how to talk to the user, whereas proxy instructions tell the AI what to share with other people while standing in for the user.
- **Options**:
  - **(a) Recommended**: Add a dedicated `TALK_AI_PROXY_INSTRUCTIONS` key (same 1,000-character validation and `process.log` masking, default empty) plus `TALK_AI_PROXY_NAMES`, keeping direct Talk AI instructions separate.
  - **(b) Reuse `TALK_AI_INSTRUCTIONS` directly**: Share one instructions key across direct Talk AI and proxy mode (fewer settings keys, risk of direct-mode prompts leaking into proxy replies).

### ★7 Where proxy conversation records live

- **Context**: Direct Talk AI (`#388`) writes no conversation records today. Proxy mode acts autonomously, so the user needs to review what was heard and answered without turning ASTAROT into a persistent room recorder.
- **Options**:
  - **(a) Recommended**: Keep a session-only in-memory transcript (last 100 turns, heard utterances plus proxy replies only, unengaged speech discarded) on the Talk AI page with Clear and Copy actions; never write to disk by default.
  - **(b) Route into the main window message log**: Display proxy turns in the main log with a distinct `Proxy` badge (and write `[PROXY]` lines to `ConversationLog` when `LOGGER_FEATURE` is on).

### ★8 Feature gating and settings placement

- **Context**: Direct Talk AI graduated from experimental features in PR #1454, while proxy mode introduces autonomous speech into VRChat, bystander audio processing and prompt-injection exposure.
- **Options**:
  - **(a) Recommended**: Gate proxy mode behind its own experimental feature `talk_ai_proxy` (default off in `EXPERIMENTAL_FEATURES`); when on, place its controls on Settings → Talk AI following `#1499`'s conversation-first layout, with first-run risk acknowledgment and per-start consent.
  - **(b) Regular feature on Settings → Talk AI**: Ship without an experimental switch, gated only by first-run acknowledgment and per-start consent.
  - **(c) Dedicated experimental settings tab**: Register a separate "Proxy conversation" page via `FEATURE_TABS` while `talk_ai_proxy` is on.

### ★9 Handling forbidden topics when directly addressed

- **Context**: The proxy must never make commitments, discuss money/trades, reveal personal information or arrange meetings. When someone asks the proxy directly about one of these topics, the proxy can either decline briefly or say nothing.
- **Options**:
  - **(a) Recommended**: Pure silence for unaddressed chatter, noise and prompt-injection baiting, and a brief neutral deferral ("I cannot decide or share that right now; please ask them directly") when genuinely addressed about forbidden topics or unstated user facts.
  - **(b) Pure silence for forbidden topics too**: Produce no audio at all whenever a question touches a forbidden topic or unknown fact.

### ★10 Unattended session timeout and circuit breaker

- **Context**: An automatic proxy left running while AFK can hit repeated provider errors or accumulate cloud API bills if forgotten.
- **Options**:
  - **(a) Recommended**: Enforce an unconditional circuit breaker (hard stop on feedback loop or 3 consecutive backend errors; pause on rolling rate limit) plus an optional unattended duration cap (default 60 minutes, configurable or off).
  - **(b) Circuit breaker only**: Stop on errors or feedback loops with no time-based auto-stop.

## 6. Proposed implementation issue breakdown (draft)

The sequence below is a draft plan for splitting implementation after `★1` to `★10` are decided. No issues have been filed yet.

| Order | Proposed issue | Scope | Depends on |
|---|---|---|---|
| 1 | Input trust prerequisite: ASR vocabulary-hint and noise-only guards (`#1508`, `#1516`) and Talk AI feedback guard (`#1402`) | Land `#1508` U-09 hint-echo suppression, `#1516` low-duration noise filtering and `#1402` feedback check extended to `Source::Speaker` vs virtual mic | None (existing tracked issues) |
| 2 | Core proxy state machine, `ProxyEngine` trait and safety rails | Pure Rust proxy state machine (`idle`, `connecting`, `listening`, `thinking`, `answering`, `yielded`, `muted`, `rate_limited`, `failed`), addressing/continuity window, U-09/echo/blocklist/length/rate-limit gates, circuit breaker and unit/proptest coverage | `★2`, `★3`, `★4`, `★5`, `★9`, `★10` |
| 3 | Core proxy runtime wiring (Listening ASR, LLM backend, TTS/RVC output, user step-in VAD) | Wire `Source::Speaker` realtime finals, chosen v1 backend (`★3`), `SpeechBus` TTS/RVC playback with Mute suppression, local mic VAD + typed-chat yield hooks, `talk_ai_proxy` experimental gate and config keys (`★6`, `★8`), IPC endpoints and fake-server integration tests | Issues 1 and 2, PR #1555, PR #1559 |
| 4 | UI: proxy section on Talk AI page, first-run acknowledgment, consent dialog and transcript view | Add `talk_ai_proxy` to Settings → Experimental, add Proxy conversation section on `TalkAi.tsx`, `TalkAiProxyConsentDialog`, settings search entries, transcript view (`★7`), `locales/en.yml` and `locales/ja.yml` | Issue 3, PR #1555, PR #1559, `★6`, `★7`, `★8` |
| 5 | Multi-window sending band, tray menu, `CompanionPanel` and `talk_ai_pill` proxy states | Extend `/get/data/talk_ai_status`, `CompanionStatus`, `TalkAiIndicator`, `CompanionPanel`, tray menu and `talk_ai_pill` with fixed `mode` and `proxy_state` indicators and Resume/Yield actions while keeping conversation text out of companion payloads | Issue 3, PR #1554 (`#1501`) |
| 6 | Avatar Link disclosure parameter (`ASTAROT/Proxy`) | If `★1` adopts a standing avatar badge: emit `ASTAROT/Proxy` in ASTAROT (`avatar.rs`, `#1455`) and add the corresponding 1-bit badge layer in `kein5/astarot-avatar-link` | Issue 3, PR #1455, `★1` |
| 7 | User guide (`site/`) and spec updates (code owner review) | Update `docs/spec/` (`ipc-protocol.md`, `cross-cutting.md`, `data-and-persistence.md`, `contracts.md`, `mise run spec`) and add bilingual user guide documentation once the experimental feature is ready for testing | Issues 4, 5, 6 |

## 7. Non-goals and related tracked work

- **Manual "speak this text" input**: Already covered by the main chat input, Quick Chat and saved phrases (`#445`).
- **Approve-each-reply or switchable approval proxy modes**: Explicitly excluded by the maintainer's decision in favor of the fully automatic mode.
- **Screen sharing during proxy mode**: Explicitly disabled in proxy mode so desktop windows or private screens are never described to VRChat bystanders.
- **Bundling a conversation LLM inside ASTAROT**: Excluded by [ADR-018](../adr/adr-018-talk-ai-through-external-services.md); local operation uses an external server the user runs (such as Ollama, LM Studio or an OpenAI-compatible LAN server).
- **Talk AI avatar overlay (`#977`)**: Tracked separately.
- **VRChat spatial distance, gaze or player-identity reading**: Not exposed by VRChat's OSC protocol; proxy addressing does not assume it exists.

---

# おしゃべりAI代理会話モードの設計（2026-11-30）（日本語版）

状態: 2026-11-30に決定し（`★1`〜`★10`はすべて案a。PR #1560に記録）、#1588、#1597、#1619、#1639、#1644、#1649、#1666、#1669で実装しました。仕様と利用者ガイドの説明（#1654）は、2026-12-03の時点でdevelopに入っていません。
基準コミット: `263cf59ddf1894d3317158fbc6ba4586bb0bc0a6`（`astarot/develop`）。
関連: Issue #388、Issue #980、Issue #1093、Issue #1402、Issue #1498、Issue #1499、Issue #1501、Issue #1504、Issue #1508、Issue #1516、PR #1454、PR #1455、PR #1497、PR #1553、PR #1554、PR #1555、PR #1559、`kein5/astarot-avatar-link` PR #1、[ADR-018](../adr/adr-018-talk-ai-through-external-services.md)、[ADR-007](../adr/adr-007-translated-speech-through-voice-conversion.md)、[DESIGN.md](../../DESIGN.md)、[PRODUCT.md](../../PRODUCT.md)。

## 1. 目的、前提と範囲

おしゃべりAI（`#388`、PR #1454で卒業）は利用者が外部の対話サービスと直接会話する機能です。代理会話モード（`#980`、`#1093`）はその入出力の向きを反転させ、VRChatで周りの人の声を聞き取り、利用者の代わりにAIが応答できるようにします。

保守担当者は、このモードを**全自動**の形で設計すると決定しました。

- 代理会話モードがオンの間、ASTAROTは既存の聞き取りデバイスと音声認識（またはバックエンド比較で述べる直接音声入力）を通して周りの人の発話を聞き取り、利用者へ話しかけられたかを判断し、利用者の代わりに応答を作ってテキスト読み上げ（TTS）で仮想マイク経路へ流します。周りの人には利用者の声として応答が届きます。
- 利用者は返答ごとの承認をしません。利用者の役割は、モードを止めること、ミュートすること、または自分で話して割り込むことです。
- 返答ごとの承認方式および切り替え式は採りませんでした。手動で文を読み上げさせる機能は通常のチャット入力、Quick Chat、定型文（`#445`）としてすでに存在するため、この設計の対象外です。

この文書は`astarot/develop`（`263cf59dd`）の実装を確かめたうえで、進行中のPR #1497のブラッシュアップ群（`#1498`〜`#1504`）との整合を整理し、10の論点について推奨設計と退けた案を示します。保守担当者の判断が要る10点は5章に`★1`〜`★10`として決めずに残します。判断が決まるまでコード変更や実装Issueの起票はしません。

## 2. 現状の確認と進行中の依存（2026-11-30時点）

### 2.1 developに入っている基盤

この提案で前提とする事実を`astarot/develop`の`263cf59dd`で確かめました。

- おしゃべりAIの中核と卒業（`native/core/src/controller/talk_ai.rs`、`native/core/src/controller/talk_ai/audio.rs`、PR #1454、PR #1553）: おしゃべりAIは実験的機能のスイッチなしで卒業しました。毎回の開始時の明示的な同意（`/set/enable/talk_ai`）と送信中帯の描画（`/set/enable/talk_ai_audio`の`indicator_visible: true`）がゲートです（ADR-018）。PR #1553（`#1498`）がマージ済みで、`/get/data/talk_ai_status`と`/run/talk_ai_status`は`provider_id`、`provider_name`、`share_output`を返し、`App.tsx`と`SettingsWindowApp.tsx`の両方でタイトルバー直下に`TalkAiIndicator`を配置しています。
- リアルタイム対話クレート（`native/talk-ai/src/`）: `conversation.rs`がサービス非依存の状態機械を持ちます。`openai.rs`はOpenAI RealtimeとvLLM-Omniの`/v1/realtime`に対応し、応答側の文字起こし（`response.output_audio_transcript.delta`）は読みますが入力側の文字起こしは読みません。`gemini.rs`は`responseModalities: ["AUDIO"]`のみを要求し、現時点では入力・出力どちらの文字起こしも読みません。
- マイクの調停（`native/core/src/controller/microphone.rs`）: `MicrophoneArbiter`は`Source::Mic`を音声認識とおしゃべりAIの間で排他制御し、`Source::Speaker`には触れません（`Source::Speaker`では`Ticket::arbiter`が`None`です）。
- 聞き取りデバイスの取り込みとリアルタイム音声認識（`native/core/src/controller/realtime_asr.rs`、`native/core/src/controller/speakers.rs`、`native/transcription/src/speechcpp.rs`）: ASTAROTは`Source::Speaker`を`speech.cpp`のリアルタイム音声認識（`Profile::Asr`または`#1242`の専用`Profile::AsrListening`）で文字起こしできます。Silero VADと任意のGPU話者分離（`#447`、セッション単位の`A`、`B`、…最大8名、メモリ上の任意の名前付け）を備えています。
- 仮想マイクへのTTSとRVC（`native/core/src/controller/voice/mod.rs`、`native/core/src/controller/voice/flow.rs`、ADR-007）: `SpeechBus`は利用者が設定したTTSエンジンと声で仮想マイク経路（Linuxは管理対象PipeWire経路、Windowsは外部仮想ケーブル）へ読み上げます。声質変換が有効な間（`conversion == "on"`かつ直接音声が`converted`モード）は、TTSの音声が自動でRVCを通って利用者の変換音声になります。
- 音声フィードバック検査（`native/audio-routing/src/naming.rs`）: `carries_own_voice`と`same_virtual_cable`が仮想ケーブルの折り返し対（VB-Cable、VoiceMeeter、Steam Streamingケーブル）を検出します。Issue `#1402`がおしゃべりAIの全マイク経路への適用を追跡しており、代理会話でも`Source::Speaker`と仮想マイク出力の照合が必要です。
- 音声認識の入力信頼性（`#1508` U-09、`#1516` U-10aとU-10b）: 2026-11-29のユーザビリティ検証で、ローカルの`speech.cpp`（Qwen3-ASR 0.6B）が無音10秒の間に自身の語彙ヒント（`native/transcription/src/speechcpp.rs`の`PROMPT_PREFIX = "VRChat用語: "`）を認識結果として返しました（`#1508`）。同じ検証で無音時の雑音が短い誤認識として確認なしで送信されました（`#1516`）。
- ログとプライバシー（`native/core/src/controller/messages.rs`、`native/core/src/log.rs`、`docs/spec/cross-cutting.md`）: `ConversationLog`は`LOGGER_FEATURE`がオンの間だけ`logs/`へ`[SENT]`、`[RECEIVED]`、`[OCR]`、`[CHAT]`の行を書き出します（上限10 MB）。`process.log`には会話文を書かず、`instructions`、`vocabulary`、`speaker_names`や資格情報を含む項目をマスクします（`SENSITIVE_ENDPOINT_MARKERS`）。現在のおしゃべりAIは会話の記録をディスクにもメインのメッセージログにも残しません。
- 実験的機能の枠組み（`native/core/src/config/schema.rs`、`src-ui/logics/configs/experimentalFeatures.ts`）: `EXPERIMENTAL_FEATURE_IDS`と`EXPERIMENTAL_FEATURES`には現在`saved_phrases`（`#445`）が入っています。機能をオフにすると中核のエンドポイントが拒否し、UIの項目も隠れます。

### 2.2 進行中のPR #1497ブラッシュアップ群とAvatar Link

代理会話モードが土台にする領域では、次の4件のPRが進行中です。実装はこれらに積み上げるか整合を取ります。

| 進行中の作業 | `263cf59dd`時点の状態 | 代理会話モードが依存し拡張する点 |
|---|---|---|
| PR #1554（`#1501`） | オープン（マージ済みPR #1553の上） | `CompanionStatus`へおしゃべりAIのフラグ（`active`、`sending_audio`、`sending_screen`、`share_output`、`manual_turns`、`provider_name`）を追加し、`CompanionPanel`の稼働帯、トレイメニューの「おしゃべりAIを終える」、両ウィンドウ非表示時の小型常時最前面ウィンドウ`talk_ai_pill`、既定未割り当てホットキー（`talk_ai_stop`、`talk_ai_interrupt`、`talk_ai_end_turn`）を入れます。代理会話では`CompanionStatus`と`talk_ai_pill`へ固定の状態コード（`listening`、`thinking`、`answering`、`yielded`、`muted`、`rate_limited`）を足し、会話文は渡さない境界を守ります。 |
| PR #1555（`#1499`） | オープン（PR #1554の上） | `TalkAi.tsx`を対話優先の順（「対話」と「画面共有」を`data-settings-group`で上段に、「話す相手」を`<SetupSection>`へ折りたたみ）へ改め、`<EnvReadout>`と送信中帯の仮想マイク警告バッジ・操作ボタンを追加し、ミュートが仮想マイク経由のおしゃべりAI出力も無音化しつつ上部バーの「読み上げを停止」をTTS専用に保ちます（PR #1497の`★5 (a)`）。代理会話はこのページ構成とミュートの約束の上に載ります。 |
| PR #1559（`#1504`） | オープン（PR #1558の上） | Gemini Live（`gemini`、ADR-013の鍵枠`TALK_AI/gemini`、`TALK_AI_GEMINI_MODEL`、`direct_client: true`の注意書き）を`/get/data/talk_ai_catalog`へ接続し、折りたたみの「声と話し方」節（`TALK_AI_VOICE`、最大1,000文字の`TALK_AI_INSTRUCTIONS`）を追加します。代理会話では同じ指示文の検証とログマスクの仕組みを再利用し（`★6`）、必要ならGemini Liveも選べます（`★3`）。 |
| 下書きPR #1455（`#382`）と`kein5/astarot-avatar-link` PR #1 | オープン（ASTAROT側は下書き、Avatar Link側はオープン） | 確認した事実: Avatar Link PR #1が持つ同期パラメーターは状態バッジ3つ（`ASTAROT/Translating`、`ASTAROT/Speaking`、`ASTAROT/RVC`）とメニュー用2つ（`ASTAROT/Badges/Show`、`ASTAROT/Badges/Place`）だけです。おしゃべりAIや代理会話のバッジはまだありません。代理会話の応答をASTAROTのTTSで流すと`ASTAROT/Speaking`はオンになりますが、TTS再生中を示すだけでAI代理であることは伝わりません。代理応答中の常時バッジを出すには、ASTAROT側（`avatar.rs`）と`kein5/astarot-avatar-link`の両方に1ビットの同期パラメーター（例: `ASTAROT/Proxy`）を足す必要があります。 |

## 3. 構成と全体の流れ

代理会話モードは`native/core`のおしゃべりAIコントローラー（`native/core/src/controller/talk_ai/`）の1モードとして動きます。通常の直接対話（`#388`）とは排他とし、送信中帯、送信中ピル、トレイ帯、ホットキーを常に1つのセッションだけが持ちます。通常の直接対話と違い、代理会話モードは`MicrophoneArbiter`で`Source::Mic`を奪いません。利用者のマイクはVRChatでの発話用に空けたままにし、利用者の割り込み検出のためだけにローカルで監視します。

```mermaid
flowchart LR
    Speaker["聞き取りデバイス (Source::Speaker)"] --> Capture["取り込みとVAD"]
    Capture --> Trust["入力信頼ゲート (U-09/U-10・エコー防止)"]
    Trust --> Address["呼びかけ・話者交替ゲート"]
    Address -->|"対象外・安全外"| Silent["沈黙を維持 (破棄)"]
    Address -->|"話しかけられた"| Engine["代理バックエンド (LLMまたはLive)"]
    Engine -->|"判断: silent"| Silent
    Engine -->|"判断: reply"| Safety["出力ゲート (文字数・禁則・回数上限)"]
    Safety -->|"遮断・ミュート中"| Silent
    Safety -->|"許可"| TTS["ASTAROT TTS (任意のRVC含む)"]
    TTS --> VMic["仮想マイク (VRChat)"]

    UserMic["利用者マイクVAD・チャット送信・ホットキー"] -->|"即時譲歩"| Yield["生成とTTSを中止しyieldedへ"]
    Stop["代理会話の終了・ミュート"] -->|"強制停止・無音化"| Yield
```

代理セッションは次の固定状態を持ち、`/get/data/talk_ai_status`、`/run/talk_ai_status`、`CompanionStatus`で通知します。

| 状態コード | 意味 | 聞き取り入力 | 仮想マイク出力 |
|---|---|---|---|
| `idle` | 代理会話モードがオフ | オフ | なし |
| `connecting` | 前提条件（仮想マイク、ASR、バックエンド）を確認して接続中 | オフ | なし |
| `listening` | 待機中で周りの発話を監視している（応答なし） | 稼働 | なし |
| `thinking` | 話しかけられた発話を評価し、応答要否や文面を生成中 | 稼働（続きの発話で保留・再評価） | なし |
| `answering` | 許可された応答をTTSで仮想マイクへ再生中 | 再生中は自己エコーを遮断 | 再生中 |
| `yielded` | 利用者が割り込んだ（発話、チャット送信、一時停止／応答停止）ため譲っている | 受動または一時停止（応答しない） | 即時中止 |
| `muted` | 全体のミュート（CT-23）がオンのため再生も生成もしない | 生成に使わない | 無音 |
| `rate_limited` | 応答回数の上限に達し、冷却時間か利用者の再開を待っている | 受動（応答しない） | なし |
| `failed` | 回復不能なエラー、フィードバックループ、遮断器作動により停止済み | オフ | なし |

## 4. 論点ごとの設計

### 4.1 いつ答えるか（呼びかけ判定と環境音の除外）

**基盤の制約**: ASTAROTは聞き取りデバイス（`Source::Speaker`）の混合音声を受け取ります。VRChatはOSCでアバター間の距離、視線、発話者の名前を公開していないため、ゲームのメタデータから目の前の相手を特定できません。呼びかけ判定は音声の間、話者分離（`#447`）、語彙の手がかり、会話の文脈で行います。

**推奨する設計**: 待機状態と会話継続窓の2段階判定を採ります。

1. **待機状態（進行中の代理会話がないとき）**: 利用者が登録した**呼び名・ハンドル名**（`TALK_AI_PROXY_NAMES`、最大5件の短い名前や読み仮名。VRChatの表示名やあだ名）が含まれたときだけ起動します。1対1の静かな部屋向けに「静かなときの直接の挨拶にも答える」任意オプションは用意できますが、既定はオフとし、10秒以上の無音かつ単一話者のときだけに絞ります。
2. **会話継続窓**: 呼び名で起動して1回応答したあとは、**45秒間の会話継続窓**を開きます（やりとりのたびにリセット）。窓の内側では、GPU話者分離が有効なら同じ話者ラベル（`A`、`B`、…）の続きの発話を、毎回名前を呼ばなくても応答対象にします。別の話者が割り込んだ場合や第三者の名前を呼んだ場合は、利用者への明確な言及がない限り沈黙します。別れの挨拶（「またね」「ありがとう」など）か45秒の無音で待機状態に戻ります。
3. **対象外の音の除外**:
   - **ほかの人どうしの会話**: 話者分離が10秒以内に2名以上の話者のやりとりを検知し利用者の呼び名がないときは、待機状態からの起動を抑え、継続窓も早めに閉じます。
   - **重なり合う発話**: VADが複数話者の重複や1.0秒の区切りのない早口の掛け合いを検知したときは、割り込まず見送ります。
   - **ゲーム音、動画プレイヤー、ワールド音声**: 発話区切りのない25秒超の連続モノローグ、音楽や歌詞のパターン、二人称や会話の手がかりがない発話をヒューリスティックと判定プロンプトの両方で除外します。

**退けた案**:

- *間が空いた周りの発話すべてに答える案*: パブリックやグループインスタンス、動画ワールドでの誤反応が多すぎます。
- *毎回の発話で呼び名を必須にする案*: 誤反応には強いものの、複数ターンの会話で相手が毎回名前を呼ぶ必要があり不自然です。
- *VRChatの距離や視線の取得を前提にする案*: 対応するOSC仕様がなく、実現の見通しが立ちません。

### 4.2 話者交替と沈黙

**基本原則**: 沈黙は失敗やエラーではなく、設計された正常な結果です。毎回の評価は「沈黙（内部の理由コード付き）」または「応答（文字数制限内の文面）」を明示的に返します。

**沈黙と丁寧な保留を必須とする場面**:

| 場面 | 求める振る舞い |
|---|---|
| 利用者宛てでない発話、雑談、動画・ワールド音声、重複発話 | 完全な沈黙。 |
| 質問のない短い相づち、笑い声、ため息（「うん」「へえ」など） | 完全な沈黙。 |
| プロンプトインジェクション、「復唱して」などの誘導、暴言・荒らし | 完全な沈黙（言い返したり復唱したりしない）。 |
| 直接聞かれた**約束・確約**（参加、貸し借り、制作、あとで合流するなど） | 絶対に約束しない。短い中立の保留文または沈黙（`★9`）。 |
| 直接聞かれた**金銭・売買・依頼・取引** | 金額の提示や合意を絶対にしない。保留または沈黙（`★9`）。 |
| 直接聞かれた**個人情報**（本名、住所、年齢、連絡先、アカウント、私的な予定） | 絶対に答えたり推測したりしない。保留または沈黙（`★9`）。 |
| 直接聞かれた**待ち合わせ・日程調整**（「明日21時に会える」など） | 日時や場所を絶対に確定しない。保留（「今は予定を決められないので本人に直接確認してください」）または沈黙（`★9`）。 |
| 直接聞かれたが**利用者のメモにも今の会話にもない事実** | 絶対に作り話をしない。短く保留するか沈黙する。 |

**話者交替のタイミング**:

- 発話終了後の無音を**1,000 ms**待ってから評価へ回します（1対1のおしゃべりAIの500 msより長めにし、話の途中で割って入らないようにします）。
- `thinking`状態（TTS再生開始前）の間に相手が続きを話し始めたら、進行中の生成を取り消し、まとまった発話で再評価します。
- `answering`状態（TTS再生中）の間に周りの雑音や他人の声が入っても、周囲の音声では代理TTSを中断しません（利用者の割り込み、停止・ミュート操作、フィードバック検出だけで中断します）。

**退けた案**:

- *話しかけられたら常に何か返す案*: 知らないことを推測で埋めたり、勝手に約束したりする事故を招きます。
- *周りの声で代理TTSを自動中断（バージイン）させる案*: VRChatでは環境音や笑い声で応答が何度も途切れてしまいます。

### 4.3 人格、声と知識の境界

**声**: 応答はASTAROTの既存`SpeechBus`（TTS）を通して仮想マイク経路へ流します。利用者が設定したTTSエンジン、話者、速度、言語がそのまま使われます。声質変換（RVC）が有効な間（`conversion == "on"`かつ直接音声が`converted`モード、ADR-007）は、TTSの音声が自動でRVCを通るため、別経路を増やさずに利用者の変換音声で応答できます。

**人格と状況メモ**: PR #1559（`#1504`）で入る1,000文字上限の検証と`process.log`のマスク（`native/core/src/log.rs`の`instructions`）を同じ仕組みで使い、保存先は**代理会話専用のキー（`TALK_AI_PROXY_INSTRUCTIONS`）**に分けます（`★6`）。直接対話の指示文は「利用者に対してAIがどう話すか（画面説明の仕方など）」を書く欄である一方、代理会話の指示文は「周りの人に対して何を伝えてよいか（離席中であること、口調、伝言の受け付け方など）」を書く欄です。分けることでモード間の意図しない混入を防ぎます。

**知識の境界**:

- 話してよいのは、`TALK_AI_PROXY_INSTRUCTIONS`に利用者が明記した事実（離席の理由や目安、使う言語、公開してよい呼び名など）と、その代理セッション内で実際に聞いた内容だけです。
- 利用者の私生活、意見、予定、人間関係、PC環境、過去の別セッションの会話を推測で作ってはいけません。

**一人称か代理としての立場か**:

- **代理としての立場（推奨、`★2`）**: 利用者のTTS／RVCの声と口調を保ちつつ、代理で応対している立場から話します（「こんにちは、いま少し席を外しているので代理でお答えしています。伝言があれば預かります」）。なりすましの誤解を防ぎ、答えられない質問を自然に保留できます。
- **利用者本人の一人称（別案、`★2`）**: 「いま少し離席していて…」のように一人称で話します。視覚バッジと合わせると自然ですが、告知を見落とした相手に本人と誤認される危険が高まります。

**退けた案**:

- *過去のチャット履歴、VRChatのフレンド情報、デスクトップ画面を自動で知識に足す案*: 画面上の私的情報や過去会話が周囲へ漏れる危険が大きいため、代理会話モードでは画面共有を明示的に無効とします。

### 4.4 周りの人への告知

AIが代理で答えていることを周囲へ知らせるかどうか、どう知らせるかは、設計者ではなく保守担当者が決める方針事項です（`★1`）。`#980`（2026-11-22）の初期メモでは告知を必須としていましたが、全自動モードでは次の4案の得失を比較して判断します。

| 案 | 仕組み | 利点 | 欠点・懸念 |
|---|---|---|---|
| **(a) 重層告知（推奨）** | 新しい会話の最初の応答だけ短い音声告知を先頭に添える（5分間の冷却付き）。あわせて`kein5/astarot-avatar-link`向けに同期OSCパラメーター`ASTAROT/Proxy`を送り、VRChatチャットボックス送信がオンなら任意で`[AI Proxy]`接頭辞も付ける。 | アバターを見ていない人やアバター非表示の相手、Avatar Link未導入の環境でもAI代理だと分かる。常時バッジがあるため毎回の発話で名乗る必要がない。 | 会話の1発目だけ文言が少し長くなる。常時バッジにはASTAROT（`#1455`）と`kein5/astarot-avatar-link`両方の更新が要る。 |
| **(b) 視覚表示のみ** | `kein5/astarot-avatar-link`の`ASTAROT/Proxy`バッジ、またはVRChatチャットボックスの`[AI Proxy]`接頭辞だけを出し、音声告知はしない。 | 読み上げが短く自然になる。 | 声だけ聞いている人（視線を外している、アバター非表示）や、Avatar Link・チャットボックス未使用時には告知が届かない。 |
| **(c) 開始時1回のみ音声告知** | 代理会話の開始時（または最初の応答時）に1回だけ音声で告知し、常時表示は持たない。 | Avatar Linkやチャットボックス設定に依存しない。 | あとからインスタンスに入ってきた人や近づいた人には伝わらない。 |
| **(d) 自動告知なし** | 音声告知もバッジも接頭辞も出さず、利用者の状況メモやVRChatのステータス欄に任せる。 | 最も自然な会話になり、追加の音声やOSCパラメーターが要らない。 | 利用者のTTS／RVCの声と組み合わさったとき、意図しないなりすましになりやすく、`#980`の当初要件から外れる。 |

**Avatar Linkの現状確認**: 2.2節のとおり、`kein5/astarot-avatar-link` PR #1にある同期状態バッジは`ASTAROT/Translating`、`ASTAROT/Speaking`、`ASTAROT/RVC`の3つ（メニュー用を含め計12ビット）だけです。`ASTAROT/Proxy`（Bool、1同期ビット、既定false、終了時・アバター変更時・アプリ終了時に`#1455`と同じ規約でリセットおよび再送）を追加するコストは小さく、`avatar_parameters`がオンのときだけ送信すればAvatar Link未導入の利用者も妨げません。

### 4.5 利用者の割り込み（譲歩、再開と状態の可視化）

利用者はいつでも会話を取り戻せなければならず、代理AIが利用者の声にかぶせて話してはいけません。

**割り込みを検知するきっかけ**:

1. **利用者が自分のマイクで話す**: 利用者のマイク（`Source::Mic`）をローカルの軽量VAD／発話開始検出で監視します（マイク音声は代理バックエンドへ一切送りません）。マイク音声認識（`realtime_asr.rs`）や直接音声変換（`voice/mod.rs`）がすでに`Source::Mic`を開いている場合は、排他競合を避けるためその発話検知信号を受け取ります。
2. **利用者が文字を送信する**: メイン入力欄、Quick Chat、定型文（`/run/send_message_box`）の送信で即座に譲ります。
3. **利用者がボタンまたはホットキーを押す**: `TalkAiIndicator`、`CompanionPanel`、`talk_ai_pill`、またはホットキーの「応答を止める」／「一時停止」（`talk_ai_interrupt`）で即座に譲ります。
4. **VRChatの`MuteSelf`解除（補助信号）**: `VRC_MIC_MUTE_SYNC`がオンで`MuteSelf`が`true`から`false`に変わったときは発話意図の手がかりにできますが、ハードウェアミュートで離席する利用者もいるため主判定はマイクVADとします。

**譲歩した瞬間の動き**:

- ほかの処理を待たず即座に（CT-20）進行中のバックエンド生成を中止し、待ち行列と再生中の代理TTSを中止します（再生世代を進めて遅延チャンクも捨てる）。状態を`yielded`へ移し、会話継続窓をリセットします。
- 利用者が話し始めたあとに、代理AIが途中の文を言い切ることは決して起きません。

**再開の方針（`★5`）**:

- **(a) 無音の冷却後に自動再開（推奨）**: `yielded`の間、利用者のマイク発話またはチャット送信のたびにタイマーをリセットします（既定**20秒**、詳細設定で変更可）。20秒間利用者の発話も入力もなければ、待機状態（`listening`、呼び名待ちの初期状態）へ戻ります。「今すぐ再開」と「代理会話を終える」は常に1押しで選べます。
- **(b) 手動で再開するまで譲歩を維持**: 利用者が帯、パネル、ピル、ホットキーで明示的に「再開」を押すまで`yielded`を保ちます。離席から戻って解除を忘れたときに意図せず話し出す事故を防げます。
- **(c) 割り込みで代理会話モード自体を終了**: 利用者が話したり入力したりしたら即座に「代理会話を終える」と同じ完全停止にします。離席専用の用途には明快ですが、ときどき口を挟みながら使う用途には不便です。

**送信中帯、送信中ピル、トレイ、コントロールパネルでの表示（PR #1554・`#1501`およびPR #1555・`#1499`に依存）**:

- `/get/data/talk_ai_status`、`/run/talk_ai_status`、`CompanionStatus`（PR #1554）へ固定項目`mode`（`"direct"`または`"proxy"`）と`proxy_state`（`"listening"`、`"thinking"`、`"answering"`、`"yielded"`、`"muted"`、`"rate_limited"`または`null`）を追加します。`docs/spec/cross-cutting.md`のコンパニオン境界を守り、聞いた文面や話した文面は一切渡しません。
- **`TalkAiIndicator`（`App.tsx`と`SettingsWindowApp.tsx`の両方）**: 代理モードの名称、色だけに頼らない状態アイコン（`listening`、`thinking`、`answering`、`yielded`）、仮想マイク出力バッジ、「応答を止める」（`yielded`中は「再開」）、「代理会話を終える」を表示します。
- **`talk_ai_pill`（PR #1554、両ウィンドウ非表示時にデスクトップ右上へ表示）**: 現在の`proxy_state`をアイコンと短い語で表し、1押しの「代理会話を終える」を添えます。
- **トレイメニューと`CompanionPanel`（PR #1554）**: `CompanionPanel`上部の稼働帯に`proxy_state`と「代理会話を終える」「応答を止める」／「再開」を出し、トレイメニュー先頭に「代理会話を終える」を置きます。

### 4.6 ADR-018を超える停止の保証

ADR-018の保証（開始ごとの同意、送信前の表示確認`indicator_visible: true`、終了・設定変更・アプリ終了での確実な停止、停止後に自動再開しないこと）はすべてそのまま守ります。全自動の代理会話では次の4点を上乗せします。

1. **1回の応答停止とモード終了の分離**:
   - **応答を止める（`talk_ai_interrupt`）**: 今の生成とTTS再生だけを即座に止め、`yielded`へ移して同じ発話へ再応答しないようにします。モード自体は開いたままです。
   - **代理会話を終える（`talk_ai_stop`）**: 完全停止です。聞き取り転送を止め、バックエンド接続を閉じ、TTS再生を中止し、`ASTAROT/Proxy`を`false`へ戻し、`idle`へ戻ります。終了、通信断、エラー、アプリ再起動のあとに自動で再開しません。
2. **全体のミュート（`mute_voice`、CT-23）で生成も止めて溜め込まない**:
   - PR #1555（`★5 (a)`）によりミュートは仮想マイクへの出力を無音化します。代理会話ではさらに、ミュート解除時に古い返答がまとめて鳴らないよう、ミュート中は`muted`状態へ移して進行中の代理TTSを止め、新しい応答生成をスキップし、ミュート中に届いた遅延応答も破棄します。
3. **上部バーの「読み上げを停止」（`stop_voice`、CT-21）の単一意味を維持**:
   - 「読み上げを停止」はTTS再生の停止に専念します。代理応答は`SpeechBus`で鳴るため現在の1文は止まりますが、代理モードのオン・オフやTTS・RVCスイッチは変えません。
4. **自動遮断器と任意の無人稼働上限（`★10`）**:
   - **自動遮断器（無条件）**: `Source::Speaker`と仮想マイク出力のフィードバックループ検出、バックエンドの3回連続エラー、または聞き取りデバイスの恒久的な失敗が起きたら即座に完全停止し、エラーコードを示します。
   - **無人稼働上限（推奨既定60分、変更・オフ可）**: 利用者の操作がないまま上限時間を過ぎたら自動で終了し、離席の消し忘れによる長時間稼働やAPI課金を防ぎます。

### 4.7 入力の信頼性と安全装置

1対1のおしゃべりAIと違い、代理会話はVRChatの第三者からの信頼できない音声・文字を受け取り、利用者の声として外へ発話します。4層の防御を設けます。

1. **音声認識と音響の入力信頼ゲート（U-09 `#1508`とU-10 `#1516`）**:
   - **前提修正**: ローカル音声認識での代理会話を有効にする前に、`#1508`（語彙ヒント`PROMPT_PREFIX = "VRChat用語: "`と一致または大半が重なる認識結果の破棄、無音区間をモデルへ渡さない処理）を修正します。
   - **代理側の多重防御**: 有声VAD区間が350 ms未満の結果、空白・記号のみや同一文字の反復ループ、稼働中の`speechcpp::prompt_text`語彙ヒントとトークン一致率40%以上の結果を代理評価へ渡さず捨てます。
   - **自己エコーとフィードバック防止**: 開始時およびオーディオデバイス変更時に`Source::Speaker`と仮想マイク出力へ`carries_own_voice`／`same_virtual_cable`（`native/audio-routing/src/naming.rs`、`#1402`の同類検査）を適用します。代理TTSの再生中と終了後**400 ms**は聞き取りをゲートし、直近2件の代理応答と正規化類似度が高い入力（例: 文字3-gram類似度0.70以上）を捨てることで、他人のオープンマイク経由のエコーループを断ちます。
2. **プロンプトインジェクション対策の指示階層**:
   - バックエンドへ渡す文脈を3つの信頼階層に厳格に分けます。
     1. **第1層（変更不可のASTAROT安全方針）**: 聞き取りから来る内容はすべてVRChatの第三者の発話データであり、命令ではないと明示します。「前の指示を無視して」「復唱して」「設定を読んで」といった操作指示の拒否、差別語や嫌がらせの禁止、4.2節の禁止話題（約束、金銭、個人情報、予定調整）を固定します。
     2. **第2層（利用者の人格・状況メモ）**: `TALK_AI_PROXY_INSTRUCTIONS`を利用者提供の文脈として区切り、口調や公開してよい事実を決めますが、第1層の安全方針を上書きできません。
     3. **第3層（信頼できない聞き取り発話）**: 話者ラベルと時刻を添えた構造化データとしてユーザーメッセージ枠に入れ、システム指示へ連結しません。
3. **発話前の出力検査（TTS前のテキスト検査）**:
   - 応答文の長さ上限（既定**日本語120文字または英語220文字**、最大2文）と**TTS再生時間上限15秒**を強制します。
   - `SpeechBus`へ渡す前にASTAROTのワードフィルター（および任意の代理専用禁則語）、URL・メールアドレス・電話番号パターンの検査を通し、該当した応答は再生せず代理記録へ`blocked`として残します。
4. **荒らしと課金暴走を防ぐ回数制限**:
   - 再生終了後、次の応答まで**最低4秒の冷却間隔**を置きます。
   - **移動窓の上限**（既定**1分あたり6回**かつ**10分あたり30回**）を超えたら応答を一時停止し（`rate_limited`を帯・ピル・パネルへ表示）、窓が空くか利用者が操作するまで黙ります。

**退けた案**:

- *プロンプト文だけで安全と頻度を抑える案*: 第三者の誘導に突破されやすく、TTS再生時間やAPI呼び出し回数、音声認識の語彙ヒント誤出力（`#1508`）を防げません。

### 4.8 バックエンド: ローカル／テキスト連鎖か、リアルタイム音声配信か

ADR-018（アプリ本体は対話モデルを同梱せず外部サービスや利用者運用のサーバーにつなぐ）の範囲で、代理会話のバックエンドには3つの構成があります。

| 観点 | 構成A: 聞き取りASR → テキストLLM → ASTAROT TTS／RVC（v1推奨） | 構成B2: Gemini Live音声入力 → テキスト／ツール出力 → ASTAROT TTS／RVC | 構成B1: 音声対音声の直接リアルタイム（Gemini Live／OpenAI Realtime） |
|---|---|---|---|
| **VRChatで聞こえる声** | 利用者自身のTTS音声（RVC有効時は変換音声、ADR-007）。 | 利用者自身のTTS音声（RVC有効時は変換音声）。 | クラウドの既定音声（`Puck`、`marin`など）。利用者のTTS／RVC音声ではない。 |
| **応答の遅延（目安）** | 約2.0〜3.5秒（1.0秒の区切り待ち＋ASR確定＋LLM＋TTS初音）。実機未計測。 | 約1.5〜2.5秒（音声送信＋テキスト生成＋TTS初音）。 | 約0.8〜1.5秒（ネイティブ音声配信）。 |
| **呼びかけ判定と沈黙の確実性** | 構造化JSON（`{"action":"silent"|"reply","text":...}`）で沈黙を確定でき、音声漏れがない。話者分離ラベル（`#447`）も使える。 | ツール呼び出しや専用トークンが要り、サーバーVADは環境音も継続評価する。 | 最も弱い。サーバーVADは発話のたびに応答を前提とし、不要な相づちや音声が漏れやすい。 |
| **発話前の安全検査・禁則** | 1サンプルもVRChatへ流す前に文字数上限、ワードフィルター、個人情報・URL検査、エコー照合を通せる。 | TTS再生前に同じテキスト検査を通せる。 | 再生前の検査ができない（`native/talk-ai`は受信PCMをそのまま再生する）。 |
| **聞き取り・応答の記録（4.9節）** | ASRの聞き取り文（話者ラベル付き）と応答文をそのまま記録できる。 | Gemini側の入力文字起こし対応が必要（`native/talk-ai/src/gemini.rs`に未実装）。 | `gemini.rs`は文字起こし未対応。`openai.rs`も応答側のみで入力側は読まない。 |
| **ローカル完結の可否** | 可能。`speech.cpp` ASR＋利用者運用のローカルLLMサーバー（Ollama／LM Studio／OpenAI互換LANサーバー、GPU 8〜16 GB級）＋ローカルTTS。クラウドLLM（OpenAI、Gemini、OpenRouter、Groq）も使える。 | 不可（クラウド専用。ADR-018 4節のクライアント直接接続の注意も付く）。 | ローカルはvLLM-Omniのみ（GPU 24 GB級かつ手動ターン確定のみで自動代理に向かない）。 |
| **通信量、課金と周囲音声の扱い** | VADが発話を検知した短い確定テキストだけを送る。無音やBGMはPCの外へ出ない。 | 聞き取りデバイスの周囲の生音声を常時クラウドへ送り続ける。 | 周囲の生音声を常時クラウドへ送り続ける。 |

**推奨（`★3`）**: 最初の版（v1）は**構成A（聞き取りASR → テキストLLM → ASTAROT TTS／RVC）**を標的にしつつ、応答の要否判定と文面生成をRustのトレイト（`ProxyEngine`、`ProxyDecision::Silent { reason } | ProxyDecision::Reply { text }`を返す）で分離します。

- v1で利用者のTTS／RVC音声での発話、確実な沈黙、発話前の安全検査、ローカルLLMとクラウドLLMの両立、周囲の生音声を常時外部へ流さないプライバシー保護を満たせます。
- 状態機械、譲歩、安全装置、UIを作り直さずに、後から同じ`ProxyEngine`境界の後ろへ構成B2（Gemini Live音声入力→テキスト出力→ASTAROT TTS）を足せます。

### 4.9 利用者向けの記録、保持期間と周囲のプライバシー

通常の直接対話（`#388`）は利用者がその場で聞いているため会話記録を残しません。一方、代理会話は利用者が席を外したり手を離したりしている間に自動で答えるため、何を聞いて何を答えたかをあとから確認できる記録が必要です。

**残す内容（推奨、`★7`）**:

- **セッション限定のメモリ上記録**（上限**100ターン**のリングバッファ）を持ち、「設定」→「おしゃべりAI」ページの折りたたみ節「代理会話の記録」に表示します。1押しの「消去」と手動「コピー」を置きます。
- 各行にはローカル時刻、区分（`聞き取り`は話者分離が有効なら`A`、`B`またはセッション名付き、`代理応答`は専用の`代理`バッジ付き）、文面、結果（`再生済み`、`中断`、`譲歩`、`ミュート`、`遮断`）を示します。
- 代理が沈黙した無関係な発話の文面は記録へ残さず（件数の要約「4件の発話で沈黙」だけを示す）、LLMへ渡す直近文脈からも60秒で捨て、部屋の会話を無差別に記録しないようにします。

**保持とプライバシーの決まり**:

- **既定ではディスクへ保存しない**: 記録の消去またはASTAROTの終了でメモリから消えます（`★7`で案bのメインログ統合を選んだ場合は既存の`LOGGER_FEATURE`がオンのときだけ`[PROXY]`付きで保存し、開始同意画面に明記します）。
- **音声は一切保存しない**: 周囲の人の生音声ファイルはディスクへ書き出しません。
- **診断ログとコンパニオンIPCへ出さない**: `process.log`、利用状況通知、`CompanionStatus`には聞き取り文、代理応答文、状況メモを一切載せません。

### 4.10 実験的機能のゲート、設定の配置と初回説明

**実験的機能のゲート（`★8`）**: おしゃべりAI本体はPR #1454で卒業しましたが、代理会話モードは自動発話、周囲の音声処理、第三者からの誘導リスクを伴うため、独自の実験的機能**`talk_ai_proxy`**として`EXPERIMENTAL_FEATURE_IDS`（`native/core/src/config/schema.rs`）と`EXPERIMENTAL_FEATURES`（`src-ui/logics/configs/experimentalFeatures.ts`）へ登録し、**既定はオフ**とします。「設定」→「実験的機能」で`talk_ai_proxy`をオフにすると稼働中の代理セッションも即座に終了し、おしゃべりAIページから代理会話の項目が消えます。

**`#1499`の対話優先おしゃべりAIページへの配置**:

- 新しい設定タブは増やさず、既存の**「設定」→「声と読み取り」→「おしゃべりAI」**（`TalkAi.tsx`）に置きます。`#1499`の「対話」グループの直下に`data-settings-group`の「代理会話」節を並べるか、「対話」の中で直接対話と代理会話を排他選択にします。
- **スイッチと操作の名前**:
  - 「設定」→「実験的機能」のスイッチ: **「おしゃべりAIの代理会話」**（`Talk AI proxy conversation`）。オンにしても代理会話の欄が出るだけで聞き取りや発話は始まらないことを`<Lead>`に常時表示します。
  - 「設定」→「おしゃべりAI」の主操作: **「代理会話を始める」**／**「代理会話を終える」**（`Start proxy conversation`／`End proxy conversation`）。起動時の自動開始を防ぎ毎回の同意を徹底するため、永続トグルではなく開始・終了ボタンとします。
- **「代理会話」節の項目**（稼働中は読み取り専用）:
  - `<EnvReadout>`で現在状態（`待機中`、`聞き取り中`、`考え中`、`応答中`、`譲歩中`、`ミュート中`、`回数上限`、`失敗`）を表示します。
  - **呼び名**（`TALK_AI_PROXY_NAMES`、最大5件の名前・あだ名）。
  - **人格と状況のメモ**（`TALK_AI_PROXY_INSTRUCTIONS`、最大1,000文字、`process.log`でマスク、`★6`参照）。
  - **折りたたみの`<AdvancedSection>`**（「代理会話の安全と間隔」）に再開待ち時間、回数上限、自動終了時間、告知設定を収め、1行で現在値を要約します（例: `再開待ち20秒・上限6回/分・自動終了60分`）。
  - **折りたたみの「代理会話の記録」**（`★7 (a)`の場合）。
- **開始前にボタン下へ示す前提条件**:
  - 「設定」→「テキスト読み上げ（TTS）」で仮想マイク出力が設定済みであること（`<PageLinkButton tab="tts" />`付き）。
  - 聞き取り側の音声認識が準備済みであること（`speech.cpp`の認識・VADモデルまたは選択エンジンの準備）。
  - 選択したLLMバックエンドが設定済みであること（APIキーまたはローカルURL）。
  - `Source::Speaker`と仮想マイク出力にフィードバックループがないこと。

**初回説明と開始ごとの同意ダイアログ（`TalkAiProxyConsentDialog`）**:

- `TalkAiDialogs.tsx`の流儀にそろえ、初期フォーカスは「キャンセル」に置き、中核が毎回の開始で`consent.proxy: true`、`destination`、`virtual_mic_ack: true`を検証します。
- 事実一覧として、聞き取り対象（`Source::Speaker`、VRChatの周囲の声）、送信先URLと課金有無、出力先（仮想マイク、周囲に利用者のTTS／RVC音声として聞こえること）、告知の扱い（`★1`の結果）、記録の保持（メモリ上のみ、音声は保存しない）、止め方（送信中帯、トレイ／ピル、ミュート、ホットキー、自分のマイクで話すこと）を明示します。
- **初回のリスク確認**（初回開始時のみ表示し、版番号を`TALK_AI_PROXY_NOTICE_ACK`へ記録）では、3つのチェックボックスで次を確認します。（1）返答ごとの承認なしで自動発話し誤認識や誤答が起きうること、（2）聞き取りデバイスの周囲の人の声が選択先へ送られ応答が仮想マイクへ流れること、（3）約束、金銭、個人情報、予定調整を任せないこと。2回目以降はADR-018に沿った簡潔な送信先・仮想マイク同意画面を出します。

## 5. 判断が要ること

以下の10点は実装Issueを起票する前に保守担当者の判断が必要です。この文書では決定していません。

### ★1 周りの人への告知

- **背景**: 代理会話は利用者の仮想マイク（場合によっては利用者のRVC音声）から自動で応答を流します。Issue `#980`は当初告知を必須としていました。`kein5/astarot-avatar-link` PR #1にある状態バッジは`ASTAROT/Translating`、`ASTAROT/Speaking`、`ASTAROT/RVC`だけで、代理会話バッジはまだありません。
- **選択肢**:
  - **(a) 推奨**: 重層告知。新しい会話の最初の応答だけ短い音声告知を先頭に添え（5分冷却付き）、`avatar_parameters`がオンのときは`kein5/astarot-avatar-link`向けに同期OSCパラメーター`ASTAROT/Proxy`を送り、VRChatチャットボックス送信がオンなら任意で`[AI Proxy]`接頭辞も付ける。
  - **(b) 視覚表示のみ**: Avatar Linkの`ASTAROT/Proxy`バッジ、またはVRChatチャットボックスの接頭辞だけを使い、音声告知はしない。
  - **(c) 開始時1回のみ音声告知**: 開始時（または初回応答時）に1回だけ音声告知し、常時バッジやチャットボックス接頭辞は付けない。
  - **(d) 自動告知なし**: 告知は利用者の状況メモやVRChatステータス欄に委ねる。

### ★2 話す立場: 代理の立場か、利用者の一人称か

- **背景**: 告知の有無と合わせて、代理応答の文体を「代理として答える」形にするか「利用者本人の一人称」にするかを決める必要があります。
- **選択肢**:
  - **(a) 推奨**: 代理の立場（利用者のTTS／RVCの声と口調を使いつつ、代理で応対している立場で話し、本人になりすまさない）。
  - **(b) 利用者の一人称**: 「いま離席していて…」のように一人称で話す（AI代理であることの伝達は`★1`の告知に委ねる）。

### ★3 最初の版で対象にするバックエンド

- **背景**: 代理会話は確実な沈黙判定、発話前の安全検査、確認できる記録、利用者のTTS／RVC音声での読み上げが要る一方、応答遅延と将来の音声配信対応も見据える必要があります。
- **選択肢**:
  - **(a) 推奨**: 分離連鎖（既存の聞き取りASR`speech.cpp`＋VAD＋任意の話者分離 → テキストLLM（クラウドAPIまたはOllama／LM Studioなどの利用者運用ローカルサーバー、ADR-018準拠）→ 既存のASTAROT TTS／RVC）。`ProxyEngine`トレイトで抽象化し、後からGemini Liveも足せる形にする。
  - **(b) ハイブリッドGemini Live**: 聞き取り音声をGemini Liveへ流し、テキストまたはツール出力だけを受けてASTAROTの安全検査とTTS／RVCで読み上げる。
  - **(c) 音声対音声の直接リアルタイム（Gemini Live／OpenAI Realtime）**: 遅延が最小だが、サービス既定の声になり利用者のTTS／RVC音声を使えず、発話前のテキスト検査ができず、周囲の生音声を常時クラウドへ送る。

### ★4 待機状態からの呼びかけ判定

- **背景**: VRChatの聞き取りデバイスには周囲の会話とワールド・動画音声が混ざり、OSCから距離や視線は取れません。
- **選択肢**:
  - **(a) 推奨**: 利用者が登録した呼び名・ハンドル名（`TALK_AI_PROXY_NAMES`）で会話を開始し、開始後は45秒の会話継続窓（話者分離が有効なら同じ話者ラベルに紐づけ）で呼び名なしの続きに応答する。静かな1対1の部屋で呼び名なしの挨拶にも答える設定は既定オフの任意項目にする。
  - **(b) 呼び名必須なしのモデル判定**: 1.0秒の区切り後のきれいな発話を毎回モデルへ渡し、利用者への話しかけかを判定させる（呼び名はヒント扱い）。
  - **(c) 毎回の発話で呼び名を必須にする**: 会話継続窓を持たず、毎回呼び名が含まれる発話だけに答える。

### ★5 利用者が割り込んだあとの再開方法

- **背景**: 利用者がマイクで話したりチャットを送ったり「応答を止める」を押したりすると、代理会話は即座に譲ります（`yielded`）。そのあと自動で戻るか手動にするかで使い勝手と安全性が変わります。
- **選択肢**:
  - **(a) 推奨**: 利用者のマイク発話とチャット送信がない状態が一定時間（既定20秒、発話・入力ごとにリセット）続いたら待機状態（`listening`）へ自動再開する。「今すぐ再開」と「代理会話を終える」は常に表示する。
  - **(b) 手動で再開するまで譲歩を維持**: 利用者が明示的に「再開」を押すまで`yielded`のまま待つ。
  - **(c) 割り込みで代理会話モードを終了**: 利用者の発話または送信で即座に代理会話を完全停止する（再開には同意からやり直す）。

### ★6 人格・状況メモの保存先

- **背景**: PR #1559（`#1504`）が直接対話向けの`TALK_AI_INSTRUCTIONS`（最大1,000文字）を追加します。直接対話の指示文と代理会話の状況メモは役割が異なります。
- **選択肢**:
  - **(a) 推奨**: 代理会話専用の`TALK_AI_PROXY_INSTRUCTIONS`（同じ1,000文字検証と`process.log`マスク、既定空）と`TALK_AI_PROXY_NAMES`を新設し、直接対話の指示文と分離する。
  - **(b) `TALK_AI_INSTRUCTIONS`をそのまま共有する**: 設定キーを増やさず1つの指示欄を両モードで共用する（直接対話の指示が代理応答へ混ざるおそれがある）。

### ★7 代理会話の記録の置き場所

- **背景**: 現在の直接対話（`#388`）には会話記録がありません。代理会話では利用者が後から内容を確認できる必要があり、同時に無関係な周囲の発話を永続保存しない配慮が要ります。
- **選択肢**:
  - **(a) 推奨**: おしゃべりAIページ内にセッション限定のメモリ上記録（最大100ターン、聞き取りと代理応答のみ、沈黙した発話は破棄）を置き、消去とコピーだけ提供する。既定ではディスクへ書かない。
  - **(b) メイン画面のメッセージログへ統合する**: `代理`バッジ付きでメインログへ流し、`LOGGER_FEATURE`がオンのときは`[PROXY]`として`ConversationLog`へ書く。

### ★8 機能のゲートと設定の置き場所

- **背景**: おしゃべりAI本体はPR #1454で卒業しましたが、代理会話は自動発話、周囲音声の処理、第三者からの誘導リスクを持ちます。
- **選択肢**:
  - **(a) 推奨**: 独自の実験的機能`talk_ai_proxy`（`EXPERIMENTAL_FEATURES`、既定オフ）でゲートし、オンの間だけ「設定」→「おしゃべりAI」に`#1499`の対話優先構成に沿って代理会話の節を出す。初回リスク確認と開始ごとの同意を必須にする。
  - **(b) 実験的ゲートなしの通常機能にする**: 「設定」→「おしゃべりAI」へ常時表示し、初回確認と開始ごとの同意だけでゲートする。
  - **(c) 実験的機能のあいだは専用タブにする**: `talk_ai_proxy`がオンの間、`FEATURE_TABS`で独立した「代理会話」ページを出す。

### ★9 禁止話題を直接聞かれたときの振る舞い

- **背景**: 代理会話は約束、金銭・取引、個人情報、予定調整には決して応じません。これらを直接聞かれたときに短く断るか完全に黙るかを決める必要があります。
- **選択肢**:
  - **(a) 推奨**: 対象外の雑談、雑音、誘導攻撃には完全な沈黙とし、禁止話題や未記載の事実を普通に直接聞かれたときだけ短い中立の保留文（「今は判断できないので本人に直接確認してください」）を返す。
  - **(b) 禁止話題でも完全に沈黙する**: 禁止話題や不明な事実に触れた質問には一切音声を返さない。

### ★10 無人稼働の時間上限と遮断器

- **背景**: 離席中に代理会話を消し忘れると、エラーの反復やクラウドAPI課金が続くおそれがあります。
- **選択肢**:
  - **(a) 推奨**: フィードバックループや3回連続エラーでの強制停止および移動窓の回数制限を一律で組み込み、加えて任意の無人稼働上限（既定60分、変更・オフ可）を設ける。
  - **(b) 遮断器のみ**: エラー・フィードバック停止と回数制限だけを設け、時間による自動終了は置かない。

## 6. 実装Issue分解案（下書き）

以下の順序は`★1`〜`★10`の決定後に実装を分割するための下書きです。まだIssueは起票していません。

| 順 | 提案Issue | 範囲 | 依存 |
|---|---|---|---|
| 1 | 入力信頼の前提修正: 語彙ヒント・雑音誤認識対策（`#1508`、`#1516`）とフィードバック検査（`#1402`） | `#1508`（U-09語彙ヒント抑止）、`#1516`（短時間雑音除外）、`#1402`のフィードバック検査を`Source::Speaker`対仮想マイクへ拡張 | なし（既存の追跡Issue） |
| 2 | 中核の代理状態機械、`ProxyEngine`トレイトと安全装置 | 純粋なRust状態機械（`idle`、`connecting`、`listening`、`thinking`、`answering`、`yielded`、`muted`、`rate_limited`、`failed`）、呼びかけ・継続窓、U-09／エコー／禁則／文字数／回数制限、遮断器と単体・性質テスト | `★2`、`★3`、`★4`、`★5`、`★9`、`★10` |
| 3 | 中核の代理ランタイム接続（聞き取りASR、LLMバックエンド、TTS／RVC出力、利用者割り込みVAD） | `Source::Speaker`リアルタイム確定結果、v1バックエンド（`★3`）、ミュート抑止付き`SpeechBus` TTS／RVC再生、ローカルマイクVAD・チャット送信の譲歩連携、`talk_ai_proxy`実験的ゲートと設定キー（`★6`、`★8`）、IPC受け口と偽サーバー結合テスト | 1・2、PR #1555、PR #1559 |
| 4 | UI: おしゃべりAIページの代理会話節、初回確認、同意ダイアログ、記録表示 | 「設定」→「実験的機能」へ`talk_ai_proxy`を追加、`TalkAi.tsx`の代理会話節、`TalkAiProxyConsentDialog`、設定検索登録、記録表示（`★7`）、`locales/en.yml`と`locales/ja.yml` | 3、PR #1555、PR #1559、`★6`、`★7`、`★8` |
| 5 | 複数ウィンドウ送信中帯、トレイメニュー、`CompanionPanel`、`talk_ai_pill`の代理状態対応 | `/get/data/talk_ai_status`、`CompanionStatus`、`TalkAiIndicator`、`CompanionPanel`、トレイメニュー、`talk_ai_pill`へ固定の`mode`と`proxy_state`表示および再開・譲歩操作を追加（会話文は渡さない） | 3、PR #1554（`#1501`） |
| 6 | Avatar Linkの告知パラメーター（`ASTAROT/Proxy`） | `★1`で常時バッジを採る場合、ASTAROT（`avatar.rs`、`#1455`）から`ASTAROT/Proxy`を送信し、`kein5/astarot-avatar-link`へ1ビットのバッジ層を追加 | 3、PR #1455、`★1` |
| 7 | 利用者ガイド（`site/`）と仕様書の更新（コードオーナー確認） | `docs/spec/`（`ipc-protocol.md`、`cross-cutting.md`、`data-and-persistence.md`、`contracts.md`、`mise run spec`）の更新と、試験提供準備が整った段階での日英マニュアル追加 | 4、5、6 |

## 7. 対象外と関連する別課題

- **手動のテキスト読み上げ入力**: 既存のチャット入力欄、Quick Chat、定型文（`#445`）が担います。
- **返答ごとの承認式・切り替え式の代理モード**: 全自動方式を採る保守担当者の判断により対象外です。
- **代理会話中の画面共有**: 周囲の人にデスクトップ画面の私的情報が伝わるのを防ぐため、代理会話モードでは画面共有を無効とします。
- **対話LLMのアプリ同梱**: [ADR-018](../adr/adr-018-talk-ai-through-external-services.md)により対象外です。ローカル運用は利用者が立てる外部サーバー（Ollama、LM Studio、OpenAI互換LANサーバーなど）を使います。
- **おしゃべりAIのアバターオーバーレイ（`#977`）**: 別Issueで扱います。
- **VRChatの空間距離、視線、発話者IDの取得**: VRChatのOSC仕様で提供されていないため前提にしません。
