// Talk AI (#388, ADR-018): a spoken conversation with an external service, which can also be shown
// the screen. The core holds the session and checks every consent (docs/spec/ipc-protocol.md
// 「おしゃべりAI」); this module reads its answers and builds its requests. No hooks here: the
// settings page, the indicator above the pages and their tests read the same helpers.
//
// The order the core asks for, which the UI keeps:
//   1. The user consents to the destination and to sending the voice, at every start
//      (/set/enable/talk_ai with provider, destination and consent.audio).
//   2. Once the session is ready, the indicator above the pages shows that the voice is sent;
//      only after it is drawn does the UI open the microphone (/set/enable/talk_ai_audio with
//      indicator_visible).
//   3. Screen sharing has a consent of its own, and the indicator shows it before the first frame
//      (/set/enable/talk_ai_screen). Stopping it ends the conversation (#1099, decision 2).

import type { TalkAiState } from "../companion/status.ts";

export type TalkPhase = "idle" | "connecting" | "ready" | "failed";
// Which talk AI session the status is of (#1563): a conversation with the AI, or the proxy
// conversation that answers the people around the user for them (talkAiProxy.ts).
export type TalkMode = "direct" | "proxy";
// What an open proxy session is doing, by the core's fixed codes.
export const PROXY_STATES = ["listening", "thinking", "answering", "yielded", "muted", "rate_limited"] as const;
export type ProxyState = typeof PROXY_STATES[number];

// /get/data/talk_ai_status, the answers of the start and stop requests, and /run/talk_ai_status.
// Whom the conversation is with (provider_id, provider_name) and whether the answer goes into the
// virtual microphone (share_output) come from the core too, so every window draws the same band
// whichever window started the conversation (#1498).
export interface TalkStatus {
    session_id: number | null;
    provider_id: string | null;
    provider_name: string | null;
    phase: TalkPhase;
    error: string | null;
    sending_audio: boolean;
    sending_screen: boolean;
    screen_source: string | null;
    share_output: boolean;
    // The user ends each turn (/set/data/talk_ai_end_turn): the local server waits for it.
    manual_turns: boolean;
    // null before a session started, and from a core that does not say.
    mode: TalkMode | null;
    // A proxy session's state while it is open; null otherwise.
    proxy_state: ProxyState | null;
}

export const IDLE_STATUS: TalkStatus = Object.freeze({
    session_id: null, provider_id: null, provider_name: null, phase: "idle", error: null, sending_audio: false, sending_screen: false,
    screen_source: null, share_output: false, manual_turns: false, mode: null, proxy_state: null,
});

const PHASES: readonly TalkPhase[] = ["idle", "connecting", "ready", "failed"];
const isRecord = (value: unknown): value is Readonly<Record<string, unknown>> => typeof value === "object" && value !== null;
const text = (value: unknown): string | null => typeof value === "string" && value !== "" ? value : null;

// A status the core sent. Anything it cannot read is no session: nothing is shown as sending
// on a value the UI does not understand.
export const readStatus = (value: unknown): TalkStatus => {
    if (!isRecord(value)) return IDLE_STATUS;
    const phase = PHASES.find(each => each === value.phase) ?? "idle";
    const id = value.session_id;
    return {
        session_id: typeof id === "number" && Number.isSafeInteger(id) ? id : null,
        provider_id: text(value.provider_id),
        provider_name: text(value.provider_name),
        phase,
        error: text(value.error),
        sending_audio: value.sending_audio === true,
        sending_screen: value.sending_screen === true,
        screen_source: text(value.screen_source),
        share_output: value.share_output === true,
        manual_turns: value.manual_turns === true,
        mode: value.mode === "direct" || value.mode === "proxy" ? value.mode : null,
        proxy_state: PROXY_STATES.find(each => each === value.proxy_state) ?? null,
    };
};

// An open session is a proxy session (#1563): the conversation's controls wait for it to end.
export const isProxy = (status: TalkStatus): boolean => status.mode === "proxy" && isActive(status);

// A conversation is open (connecting or connected). Only then is anything sent, and only then
// does the indicator stay above the pages.
export const isActive = (status: TalkStatus): boolean =>
    status.session_id !== null && (status.phase === "connecting" || status.phase === "ready");

// What the tray companion is told of the conversation (#1501, TalkAiState in
// logics/companion/status.ts): fixed flags and the service's name, never what was said.
export const companionTalkAi = (status: TalkStatus): TalkAiState => {
    const active = isActive(status);
    return {
        active,
        ready: active && status.phase === "ready",
        sending_audio: active && status.sending_audio,
        sending_screen: active && status.sending_screen,
        share_output: active && status.share_output,
        manual_turns: active && status.manual_turns,
        provider_name: active ? status.provider_name ?? "" : "",
        proxy: active && status.mode === "proxy",
        proxy_state: active && status.mode === "proxy" ? status.proxy_state : null,
    };
};

// An entry of /get/data/talk_ai_catalog: a service in the API family (cloud) or a server the user
// runs on this PC or in the LAN (local). `vision`: it can be shown the screen.
export interface TalkProvider {
    id: string;
    name: string;
    vision: boolean;
    cloud: boolean;
    destination: string;
    recommended_model: string | null;
    minimum_gpu_memory_gib: number | null;
    recommended_gpu_memory_gib: number | null;
    // The model the user named for a service that needs one (Gemini Live, #1504); null when the
    // service needs none, "" while none is named.
    model: string | null;
    // Google means the service for a server's connections; the app connects from the user's PC with
    // the user's key (ADR-018, 4). The card and the consent say so.
    direct_client: boolean;
}

const count = (value: unknown): number | null => typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;

export const readCatalog = (value: unknown): TalkProvider[] => Array.isArray(value)
    ? value.filter(isRecord).flatMap(item => {
        const id = text(item.id), name = text(item.name), destination = typeof item.destination === "string" ? item.destination : null;
        if (!id || !name || destination === null) return [];
        return [{
            id, name, destination,
            vision: item.vision === true,
            cloud: item.cloud === true,
            recommended_model: text(item.recommended_model),
            minimum_gpu_memory_gib: count(item.minimum_gpu_memory_gib),
            recommended_gpu_memory_gib: count(item.recommended_gpu_memory_gib),
            model: typeof item.model === "string" ? item.model : null,
            direct_client: item.direct_client === true,
        }];
    })
    : [];

// The answer of /run/check_talk_ai_local_server (#1524): the address checked, whether the server
// answered there, and why not (a fixed code). Anything else is no answer the page can show.
export interface CheckResult {
    destination: string;
    answered: boolean;
    error: string | null;
}

export const readCheck = (value: unknown): CheckResult | null =>
    isRecord(value) && typeof value.destination === "string" && typeof value.answered === "boolean"
        ? { destination: value.destination, answered: value.answered, error: value.answered ? null : text(value.error) }
        : null;

// Whether the OpenAI key is set, and whether the system's credential store keeps it (otherwise
// it is held only until the app closes, ADR-013). The key itself never comes back to the UI.
export interface TalkKey {
    configured: boolean;
    stored: boolean;
}

export const readKey = (value: unknown): TalkKey | null =>
    isRecord(value) && typeof value.configured === "boolean" ? { configured: value.configured, stored: value.stored === true } : null;

// Where the screen is taken from (#969, decision 4): what chat reading captures (the VRChat window
// and the headset's view) and a whole monitor.
export const SCREEN_SOURCES = ["window", "vr", "monitor"] as const;
export type ScreenSource = typeof SCREEN_SOURCES[number];
export const isScreenSource = (value: unknown): value is ScreenSource => SCREEN_SOURCES.some(source => source === value);

export const readSources = (value: unknown): ScreenSource[] =>
    Array.isArray(value) ? SCREEN_SOURCES.filter(source => value.includes(source)) : [];

// Where the answer is played (#969, decision 3): the user's own output by default, or the
// virtual microphone so the others hear it too.
export type AnswerOutput = "headphones" | "virtual_mic";

// The managed route's TTS input (native/tts/src/settings.rs, MANAGED_TTS): the virtual microphone
// on Linux. A test holds the two equal.
export const MANAGED_TTS = "astarot.managed.tts";

// The virtual microphone the answer goes to: the output TTS speaks into, so it reaches VRChat the
// way read-aloud speech does. On the managed route (Linux) that is the route's TTS input; on a
// device route (Windows) the device chosen on the TTS page. null while none is set up.
export const virtualMicDevice = (settings: { routing?: unknown; output_device?: unknown } | null | undefined): string | null => {
    if (settings?.routing === "managed") return MANAGED_TTS;
    return text(settings?.output_device);
};

// The requests, in the shapes the core checks.
export const startRequest = (provider: Pick<TalkProvider, "id" | "destination">) =>
    ({ provider: provider.id, destination: provider.destination, consent: { audio: true } });

export interface AudioChoice {
    // null: the system's output. A device name otherwise.
    device: string | null;
    // The user agreed that the answer goes into the virtual microphone, where others hear it.
    share: boolean;
}

export const audioRequest = (sessionId: number, choice: AudioChoice) => ({
    session_id: sessionId,
    indicator_visible: true,
    output: choice.device,
    ...(choice.share ? { share_output: true } : {}),
});

export const screenRequest = (sessionId: number, destination: string, source: ScreenSource) => ({
    session_id: sessionId,
    destination,
    source,
    consent: { screen: true },
    indicator_visible: true,
});

export const sessionRequest = (sessionId: number) => ({ session_id: sessionId });

// The words of a code (the core's fixed codes, docs/spec/ipc-protocol.md): i18next takes the first
// key it has, so a code without words of its own gets the general sentence with the code. A server
// of the user's own (local) has words of its own for a few codes first (#1524): one that does not
// answer is more often not running than the network is down.
export const errorKeys = (code: string, local = false): string[] =>
    [...(local ? [`talk_ai.errors_local.${code}`] : []), `talk_ai.errors.${code}`, "talk_ai.errors.other"];

// The rule of the instructions (talk_ai.rs valid_instructions, #1504), which the proxy's note shares
// (prompt.rs valid_note): at most 1,000 characters, on lines, with no other control character. It
// gives the core's refusal code for a text that breaks it, or too_long for one that is only too
// long, so its words can say the length; null for a text the core takes.
export const INSTRUCTIONS_MAX_CHARS = 1000;
// Control characters (Unicode's Cc), which Rust's char::is_control matches.
const CONTROL = /\p{Cc}/u;
export const instructionsRule = (value: string): "too_long" | "talk_settings_invalid" | null => {
    const chars = [...value];
    if (chars.length > INSTRUCTIONS_MAX_CHARS) return "too_long";
    return chars.some(char => char !== "\n" && CONTROL.test(char)) ? "talk_settings_invalid" : null;
};

// The checks of the page's text fields before a value is sent (DESIGN.md: a value a field refuses is
// never sent, and what is wrong is said under it). Each is the core's rule for its setting
// (talk_ai.rs valid_voice, valid_instructions and valid_model), so the core takes what passes; each
// gives the key of its words, or null. The words are in the field's own list under the core's code,
// so the core's refusal is said in them too (TALK_REFUSALS), not in backend_errors' words for
// talk_settings_invalid, which are about the server's address.
export const TALK_REFUSALS = {
    voice: ["talk_ai.voice.errors"],
    instructions: ["talk_ai.instructions.errors"],
    gemini_model: ["talk_ai.gemini_model.errors"],
} as const;

export const instructionsProblem = (value: string): string | null => {
    const problem = instructionsRule(value);
    return problem && `talk_ai.instructions.errors.${problem}`;
};

// A voice by the service's name for it, or empty for the service's own: at most 64 ASCII letters,
// digits, ".", "-" and "_".
export const VOICE_MAX_CHARS = 64;
export const voiceProblem = (value: string): string | null =>
    value.length <= VOICE_MAX_CHARS && /^[A-Za-z0-9._-]*$/.test(value) ? null : "talk_ai.voice.errors.talk_settings_invalid";

// Gemini Live's model by Google's name for it, with or without "models/" before it: a name of at
// most 128 ASCII letters, digits, ".", "-" and "_", or empty until the user names one. "models/"
// alone names none.
export const GEMINI_MODEL_MAX_CHARS = 128;
const GEMINI_MODEL_PREFIX = "models/";
export const geminiModelProblem = (value: string): string | null => {
    const name = value.startsWith(GEMINI_MODEL_PREFIX) ? value.slice(GEMINI_MODEL_PREFIX.length) : value;
    return value === "" || (name.length <= GEMINI_MODEL_MAX_CHARS && /^[A-Za-z0-9._-]+$/.test(name))
        ? null : "talk_ai.gemini_model.errors.talk_settings_invalid";
};

// The choices of the screen settings (#969, decision 5). The core takes any value in its range;
// one saved outside these (by hand in config.json) is offered too, so it is shown as it is.
export const INTERVAL_CHOICES_MS: readonly number[] = Object.freeze([500, 1000, 2000, 5000, 10000]);
export const LONG_EDGE_CHOICES: readonly number[] = Object.freeze([512, 768, 1024, 1536, 2048]);
export const DETAIL_CHOICES = ["auto", "low", "high"] as const;
export const DEFAULT_INTERVAL_MS = 1000;
export const DEFAULT_LONG_EDGE = 1024;
export const DEFAULT_DETAIL = "auto";

const RANGES = { interval: [250, 10_000], edge: [256, 2048] } as const;

export const choicesWith = (choices: readonly number[], current: unknown, range: "interval" | "edge"): number[] => {
    const [min, max] = RANGES[range];
    const saved = typeof current === "number" && Number.isSafeInteger(current) && current >= min && current <= max ? current : null;
    return saved === null || choices.includes(saved) ? [...choices] : [...choices, saved].sort((a, b) => a - b);
};

// Seconds for the interval's words: 500 → "0.5", 1000 → "1".
export const seconds = (ms: number): string => String(Math.round(ms / 100) / 10);

// A server of one's own reached with ws:// on another machine of the LAN: nothing encrypts what goes
// over the network to it, so whoever can watch that network can see it (#388). An address of this PC
// stays on it, and wss:// is encrypted.
const LOOPBACK = /^(localhost|127(?:\.\d{1,3}){3}|\[::1\])$/i;
export const unencryptedOverLan = (destination: string): boolean => {
    try {
        const url = new URL(destination);
        return url.protocol === "ws:" && !LOOPBACK.test(url.hostname);
    } catch {
        return false;
    }
};
