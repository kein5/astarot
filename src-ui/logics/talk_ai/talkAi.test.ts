import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import { companionReport } from "../companion/status.ts";
import {
    GEMINI_MODEL_MAX_CHARS, IDLE_STATUS, INSTRUCTIONS_MAX_CHARS, INTERVAL_CHOICES_MS, isProxy, LONG_EDGE_CHOICES, MANAGED_TTS, TALK_REFUSALS, VOICE_MAX_CHARS,
    audioRequest, choicesWith, companionTalkAi, errorKeys, geminiModelProblem, instructionsProblem, isActive, isScreenSource, readCatalog, readCheck, readKey,
    readSources, readStatus, screenRequest, seconds, sessionRequest, startRequest, unencryptedOverLan, virtualMicDevice, voiceProblem,
} from "./talkAi.ts";
import { saveFailureText } from "../configs/saveMachine.ts";
import { AUDIO, CHECK, INITIAL_VIEW, SCREEN, START, answered, checked, partnerIsLocal, refused, withStatus } from "./talkView.ts";
import type { TalkView } from "./talkView.ts";
import { FEATURE_TABS, SETTINGS_MENU_TABS, isTabAvailable } from "../configs/settingsMenu.ts";
import { ALWAYS_SHOWN_TABS, isTabShown } from "../configs/usagePresets.ts";
import { EXPERIMENTAL_FEATURES, experimentalFeatureLeadKey } from "../configs/experimentalFeatures.ts";

const OPENAI = { id: "openai", name: "OpenAI Realtime", vision: true, cloud: true, destination: "wss://api.openai.com/v1/realtime" };
const VLLM = { id: "vllm_omni", name: "vLLM-Omni", vision: false, cloud: false, destination: "ws://127.0.0.1:8000/v1/realtime",
    recommended_model: "Qwen3-Omni", minimum_gpu_memory_gib: 24, recommended_gpu_memory_gib: 32 };

test("a status the core did not send in its shape is no session, and nothing shows as sent", () => {
    assert.deepEqual(readStatus(null), IDLE_STATUS);
    assert.deepEqual(readStatus({ phase: "talking", session_id: "1", sending_audio: "yes" }), IDLE_STATUS);
    const ready = readStatus({ session_id: 3, provider_id: "openai", provider_name: "OpenAI Realtime", phase: "ready", error: null,
        sending_audio: true, sending_screen: false, screen_source: "window", share_output: true, manual_turns: false });
    assert.deepEqual(ready, { session_id: 3, provider_id: "openai", provider_name: "OpenAI Realtime", phase: "ready", error: null,
        sending_audio: true, sending_screen: false, screen_source: "window", share_output: true, manual_turns: false, mode: null, proxy_state: null });
    // #1563: which session, and what an open proxy session does.
    const proxy = readStatus({ session_id: 4, phase: "ready", mode: "proxy", proxy_state: "yielded" });
    assert.deepEqual([proxy.mode, proxy.proxy_state, isProxy(proxy)], ["proxy", "yielded", true]);
    const odd = readStatus({ session_id: 4, phase: "ready", mode: "other", proxy_state: "dancing" });
    assert.deepEqual([odd.mode, odd.proxy_state, isProxy(odd)], [null, null, false]);
    assert.equal(isProxy(readStatus({ session_id: 4, phase: "idle", mode: "proxy" })), false, "an ended proxy session is not open");
    // A status from before the core named its partner: no name, and the answer is not shared.
    const older = readStatus({ session_id: 3, phase: "ready", provider_name: 5, share_output: "yes", manual_turns: 1 });
    assert.deepEqual([older.provider_id, older.provider_name, older.share_output, older.manual_turns], [null, null, false, false]);
    assert.equal(isActive(ready), true);
    assert.equal(isActive(readStatus({ session_id: 3, phase: "connecting" })), true);
    assert.equal(isActive(readStatus({ session_id: 3, phase: "failed", error: "talk_unreachable" })), false);
    // The idle status the core sends has no session.
    assert.equal(isActive(readStatus({ session_id: null, phase: "ready" })), false);
});

// #1501: the tray companion is told fixed flags and the partner's name, never what was said.
test("the tray is told the flags of an open conversation and its partner's name, and nothing of one that is not open", () => {
    const flags = { sending_audio: true, sending_screen: true, share_output: true, manual_turns: true };
    assert.deepEqual(companionTalkAi(readStatus({ session_id: 3, provider_name: "OpenAI Realtime", phase: "ready", ...flags })),
        { active: true, ready: true, ...flags, provider_name: "OpenAI Realtime", proxy: false, proxy_state: null });
    // Connecting, with a status from before the core named its partner: open, not ready, no name.
    assert.deepEqual(companionTalkAi(readStatus({ session_id: 3, provider_name: 5, phase: "connecting", ...flags })),
        { active: true, ready: false, ...flags, provider_name: "", proxy: false, proxy_state: null });
    const off = { active: false, ready: false, sending_audio: false, sending_screen: false, share_output: false, manual_turns: false, provider_name: "",
        proxy: false, proxy_state: null };
    assert.deepEqual(companionTalkAi(readStatus({ session_id: 3, provider_name: "OpenAI Realtime", phase: "failed", ...flags })), off);
    assert.deepEqual(companionTalkAi(IDLE_STATUS), off);
});

// #388: only ws:// to another machine crosses the network unencrypted; this PC's own address stays
// on it, wss:// is encrypted, and an address that cannot be read is not called unencrypted.
test("only ws:// to another machine of the LAN is unencrypted on the network", () => {
    for (const address of ["ws://192.168.1.20:8000/v1/realtime", "ws://10.0.0.2/v1/realtime", "ws://server.lan:8000/v1/realtime", "WS://192.168.1.20/v1/realtime"]) {
        assert.equal(unencryptedOverLan(address), true, address);
    }
    for (const address of ["ws://127.0.0.1:8000/v1/realtime", "ws://127.10.0.1/v1/realtime", "ws://localhost:8000/v1/realtime", "ws://LOCALHOST/v1/realtime",
        "ws://[::1]:8000/v1/realtime", "wss://192.168.1.20/v1/realtime", "wss://api.openai.com/v1/realtime", "", "not an address"]) {
        assert.equal(unencryptedOverLan(address), false, address);
    }
});

test("the screen's source is one of the three the core takes", () => {
    assert.deepEqual(["window", "vr", "monitor", "screen", "", null, 1].map(isScreenSource), [true, true, true, false, false, false, false]);
});

test("the conversation is with a server of the user's own only when the catalog says its entry is not a cloud service", () => {
    const catalog = readCatalog([OPENAI, VLLM]);
    const view = (provider_id: string | null, list: typeof catalog | null = catalog) =>
        ({ status: readStatus({ session_id: 3, phase: "ready", provider_id }), catalog: list });
    assert.equal(partnerIsLocal(view("vllm_omni")), true);
    assert.equal(partnerIsLocal(view("openai")), false);
    // An entry the catalog no longer has, no partner, or no catalog yet: not said to be local.
    assert.equal(partnerIsLocal(view("gone")), false);
    assert.equal(partnerIsLocal(view(null)), false);
    assert.equal(partnerIsLocal(view("vllm_omni", null)), false);
});

test("the catalog keeps the entries it can read, with the local entry's model and GPU memory", () => {
    const catalog = readCatalog([OPENAI, VLLM, { id: "broken" }, "text"]);
    assert.deepEqual(catalog.map(item => item.id), ["openai", "vllm_omni"]);
    assert.equal(catalog[0].vision, true);
    assert.equal(catalog[0].recommended_model, null);
    assert.equal(catalog[1].cloud, false);
    assert.equal(catalog[1].recommended_model, "Qwen3-Omni");
    assert.deepEqual([catalog[1].minimum_gpu_memory_gib, catalog[1].recommended_gpu_memory_gib], [24, 32]);
    assert.deepEqual(readCatalog({}), []);
    // Gemini Live (#1504): the model the user named, and that it is reached straight from the PC.
    const [gemini] = readCatalog([{ id: "gemini", name: "Gemini Live", vision: true, cloud: true, destination: "wss://g", model: "", direct_client: true }]);
    assert.deepEqual([gemini.model, gemini.direct_client], ["", true]);
    assert.deepEqual([catalog[0].model, catalog[0].direct_client], [null, false]);
});

test("the key's state never carries the key, and the sources keep the core's order of the known ones", () => {
    assert.deepEqual(readKey({ configured: true, stored: false }), { configured: true, stored: false });
    assert.equal(readKey({ configured: "yes" }), null);
    assert.deepEqual(readSources(["monitor", "window", "screen", "vr"]), ["window", "vr", "monitor"]);
    assert.deepEqual(readSources(null), []);
});

test("the requests carry what the core checks: the destination with each consent, and the indicator", () => {
    assert.deepEqual(startRequest(OPENAI), { provider: "openai", destination: OPENAI.destination, consent: { audio: true } });
    assert.deepEqual(audioRequest(7, { device: null, share: false }), { session_id: 7, indicator_visible: true, output: null });
    // The virtual microphone is named, and its own consent goes with it.
    assert.deepEqual(audioRequest(7, { device: MANAGED_TTS, share: true }),
        { session_id: 7, indicator_visible: true, output: MANAGED_TTS, share_output: true });
    assert.deepEqual(screenRequest(7, OPENAI.destination, "vr"),
        { session_id: 7, destination: OPENAI.destination, source: "vr", consent: { screen: true }, indicator_visible: true });
    assert.deepEqual(sessionRequest(7), { session_id: 7 });
});

test("the virtual microphone is where text to speech speaks: the managed route on Linux, the chosen device otherwise", () => {
    assert.equal(virtualMicDevice({ routing: "managed", output_device: "ignored" }), MANAGED_TTS);
    assert.equal(virtualMicDevice({ routing: "device", output_device: "CABLE Input (VB-Audio Virtual Cable)" }), "CABLE Input (VB-Audio Virtual Cable)");
    assert.equal(virtualMicDevice({ routing: "device", output_device: "" }), null);
    assert.equal(virtualMicDevice(null), null);
    // The name the core plays into for the managed route (native/tts/src/settings.rs).
    const tts = readFileSync(new URL("../../../native/tts/src/settings.rs", import.meta.url), "utf8");
    assert.match(tts, new RegExp(`pub const MANAGED_TTS: &str = "${MANAGED_TTS.replaceAll(".", "\\.")}";`));
});

test("a start keeps its voice for the session it waits for, and an ended session drops it", () => {
    const starting: TalkView = { ...INITIAL_VIEW, pending: "start", partner: { id: "openai", name: "OpenAI Realtime" }, audio: { device: null, share: false } };
    // An older poll that still says idle does not drop the voice of the start waiting for its answer.
    const polled = withStatus(starting, { session_id: null, phase: "idle" });
    assert.deepEqual(polled.audio, { device: null, share: false });
    assert.equal(polled.partner?.name, "OpenAI Realtime");
    // The answer: the session is connecting; the voice waits for it to be ready and for the indicator.
    const connecting = answered(polled, { session_id: 4, phase: "connecting" });
    assert.equal(connecting.pending, null);
    assert.deepEqual(connecting.audio, { device: null, share: false });
    // The session ended before the voice started: nothing waits for it any more.
    const ended = withStatus(connecting, { session_id: 4, phase: "failed", error: "talk_unreachable" });
    assert.equal(ended.audio, null);
    assert.equal(ended.partner, null);
    assert.equal(ended.status.error, "talk_unreachable");
});

test("the virtual microphone is chosen for one conversation: when it ends, the answer goes back to the user's own output", () => {
    const chosen: TalkView = { ...INITIAL_VIEW, output: "virtual_mic" };
    // A status without a conversation, before one starts, keeps the choice.
    assert.equal(withStatus(chosen, { session_id: null, phase: "idle" }).output, "virtual_mic");
    const talking = withStatus(chosen, { session_id: 2, phase: "ready" });
    assert.equal(talking.output, "virtual_mic");
    assert.equal(withStatus(talking, { session_id: 2, phase: "idle" }).output, "headphones");
    assert.equal(withStatus(talking, { session_id: 2, phase: "failed", error: "talk_connection_lost" }).output, "headphones");
});

test("a refusal says why at the request it answered, and drops only what waited for that request", () => {
    const waiting: TalkView = { ...INITIAL_VIEW, pending: "start", audio: { device: null, share: false },
        screen: { source: "window", destination: OPENAI.destination, sent: false } };
    const start = refused(waiting, "talk_key_required", START);
    assert.deepEqual(start.error, { code: "talk_key_required", endpoint: START });
    assert.equal(start.audio, null);
    assert.equal(start.pending, null);
    const screen = refused({ ...waiting, pending: "screen" }, "talk_window_unavailable", SCREEN);
    assert.equal(screen.screen, null);
    assert.deepEqual(screen.audio, waiting.audio);
    assert.equal(refused(waiting, "talk_microphone_missing", AUDIO).audio, null);
});

test("a code without words of its own gets the general sentence", () => {
    assert.deepEqual(errorKeys("talk_unreachable"), ["talk_ai.errors.talk_unreachable", "talk_ai.errors.other"]);
});

test("every code the core and the connection send has words in both languages", async () => {
    const { load } = await import("js-yaml");
    const sources = ["native/core/src/controller/talk_ai.rs", "native/core/src/controller/talk_ai/audio.rs", "native/core/src/controller/talk_ai/screen.rs",
        ...["connection", "conversation", "gemini", "openai", "session"].map(name => `native/talk-ai/src/${name}.rs`)]
        .map(path => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8")).join("\n");
    const codes = new Set([...sources.matchAll(/"(talk_[a-z_]+)"/g)].map(match => match[1])
        .filter(code => !code.startsWith("talk_ai") && code !== "talk_settings_invalid"));
    assert.ok(codes.size > 20, String(codes.size));
    for (const language of ["en", "ja"]) {
        const texts = load(readFileSync(new URL(`../../../locales/${language}.yml`, import.meta.url), "utf8")) as { talk_ai: { errors: Record<string, string> } };
        for (const code of codes) assert.ok(code in texts.talk_ai.errors, `${language}: ${code}`);
    }
});

// The app's words in English and Japanese, as the locale files hold them.
const locales = async () => {
    const { load } = await import("js-yaml");
    return ["en", "ja"].map(language => load(readFileSync(new URL(`../../../locales/${language}.yml`, import.meta.url), "utf8")) as
        { talk_ai: Record<string, { errors?: Record<string, string> } | undefined> });
};

// #1504: the instructions' field checks the core's rule (talk_ai.rs valid_instructions) before it
// sends. The proxy's note keeps the same rule (prompt.rs valid_note).
test("the instructions take 1,000 characters on lines and no other control character, and too many are said with their count", async () => {
    for (const [path, name] of [["native/core/src/controller/talk_ai.rs", "INSTRUCTIONS_MAX_CHARS"], ["native/talk-ai/src/proxy/prompt.rs", "NOTE_MAX_CHARS"]] as const)
        assert.match(readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8"), new RegExp(`const ${name}: usize = ${INSTRUCTIONS_MAX_CHARS};`), path);
    assert.equal(instructionsProblem(""), null);
    assert.equal(instructionsProblem(`${"あ".repeat(INSTRUCTIONS_MAX_CHARS - 1)}\n`), null);
    assert.equal(instructionsProblem("😀".repeat(INSTRUCTIONS_MAX_CHARS)), null, "characters, not UTF-16 units");
    assert.equal(instructionsProblem("あ".repeat(INSTRUCTIONS_MAX_CHARS + 1)), "talk_ai.instructions.errors.too_long");
    for (const text of ["Answer\tbriefly", "bell\u0007", "one\r\ntwo", "next\u0085line"])
        assert.equal(instructionsProblem(text), "talk_ai.instructions.errors.talk_settings_invalid", JSON.stringify(text));
    // Too long and with a tab: the length is said, as its words give the count.
    assert.equal(instructionsProblem(`\t${"あ".repeat(INSTRUCTIONS_MAX_CHARS)}`), "talk_ai.instructions.errors.too_long");
    for (const texts of await locales()) assert.match(texts.talk_ai.instructions?.errors?.too_long ?? "", /\{\{count\}\}/);
});

// #1504: a voice and Gemini Live's model are names of the service's. Their fields check the core's
// rules (talk_ai.rs valid_voice and valid_model) before they send.
test("a voice and a Gemini Live model are the service's names: letters, digits, \".\", \"-\" and \"_\", up to 64 and 128", () => {
    const core = readFileSync(new URL("../../../native/core/src/controller/talk_ai.rs", import.meta.url), "utf8");
    assert.match(core, new RegExp(`voice\\.len\\(\\) <= ${VOICE_MAX_CHARS} `));
    assert.match(core, new RegExp(`name\\.len\\(\\) <= ${GEMINI_MODEL_MAX_CHARS}\\b`));
    for (const voice of ["", "marin", "Puck", "en-US.voice_2", "a".repeat(VOICE_MAX_CHARS)]) assert.equal(voiceProblem(voice), null, voice);
    for (const voice of ["mar in", " marin", "marin ", "a/b", "声", "é", "bell\u0007", "a".repeat(VOICE_MAX_CHARS + 1)])
        assert.equal(voiceProblem(voice), "talk_ai.voice.errors.talk_settings_invalid", JSON.stringify(voice));
    // Empty until the user names one, and a name with or without "models/" before it.
    for (const model of ["", "test-live-model", "models/test-live-model", "gemini-2.5.flash_live", `models/${"a".repeat(GEMINI_MODEL_MAX_CHARS)}`])
        assert.equal(geminiModelProblem(model), null, model);
    // The core's tests' refusals, "models/" twice or after a space, and too long a name.
    for (const model of ["models/", "bad model", "a/b", "models/models/x", " models/x", "モデル", "a".repeat(GEMINI_MODEL_MAX_CHARS + 1)])
        assert.equal(geminiModelProblem(model), "talk_ai.gemini_model.errors.talk_settings_invalid", JSON.stringify(model));
});

// Each text field of the page says the core's refusal (talk_settings_invalid) in its own words,
// before backend_errors', whose words are about the server's ws:// address (#1504).
test("each text field says the core's refusal in its own words, in both languages, and none speaks of ws://", async () => {
    const t = (keys: string | string[]) => [keys].flat().join("|");
    const texts = await locales();
    assert.deepEqual(Object.keys(TALK_REFUSALS), ["voice", "instructions", "gemini_model"]);
    for (const [field, lists] of Object.entries(TALK_REFUSALS)) {
        assert.deepEqual(lists, [`talk_ai.${field}.errors`]);
        assert.equal(saveFailureText(t, { reason: "refused", result: { error_code: "talk_settings_invalid" } }, lists),
            `talk_ai.${field}.errors.talk_settings_invalid|backend_errors.talk_settings_invalid|config_page.auto_save.save_failed`);
        for (const language of texts) {
            const words = language.talk_ai[field]?.errors?.talk_settings_invalid ?? "";
            assert.ok(words !== "" && !words.includes("ws://"), `${field}: ${words}`);
        }
    }
});

test("the screen settings offer their choices, and a value saved outside them as it is", () => {
    assert.deepEqual(choicesWith(INTERVAL_CHOICES_MS, 1000, "interval"), [...INTERVAL_CHOICES_MS]);
    assert.deepEqual(choicesWith(INTERVAL_CHOICES_MS, 1500, "interval"), [500, 1000, 1500, 2000, 5000, 10000]);
    // Out of the core's range: not offered (the core would not have kept it).
    assert.deepEqual(choicesWith(INTERVAL_CHOICES_MS, 20, "interval"), [...INTERVAL_CHOICES_MS]);
    assert.deepEqual(choicesWith(LONG_EDGE_CHOICES, 640, "edge"), [512, 640, 768, 1024, 1536, 2048]);
    assert.deepEqual([seconds(500), seconds(1000), seconds(2500)], ["0.5", "1", "2.5"]);
});

// #388: Talk AI graduated from the experimental features with no switch. Its conversations ask for
// consent each time; the page is in the menu whatever the usage presets, as it was for whoever had
// turned the feature on.
test("the Talk AI page is in the menu whatever the usage presets, with no switch before it", () => {
    assert.ok(SETTINGS_MENU_TABS.includes("talk_ai"));
    assert.equal(EXPERIMENTAL_FEATURES.some(feature => feature.id === "talk_ai"), false);
    // No feature gates its page any more; the table stays for the next feature on trial.
    assert.equal(FEATURE_TABS.talk_ai, undefined);
    assert.equal(isTabAvailable("talk_ai", () => false), true);
    assert.equal(isTabAvailable("talk_ai", () => false, { talk_ai: "first_trial" }), false);
    assert.equal(isTabAvailable("talk_ai", id => id === "first_trial", { talk_ai: "first_trial" }), true);
    assert.equal(experimentalFeatureLeadKey("talk_ai"), null);
    assert.ok(ALWAYS_SHOWN_TABS.includes("talk_ai"));
    for (const picked of [["translation"], ["nonverbal", "voice_changer"], ["accessibility"], ["all"], null]) assert.equal(isTabShown(picked, "talk_ai"), true, String(picked));
});

// #1565: the tray is told that a proxy session is open and what it does, by fixed codes only.
test("the tray is told of a proxy session by its fixed state", () => {
    const proxy = companionTalkAi(readStatus({ session_id: 2, mode: "proxy", phase: "ready", provider_name: "OpenAI", proxy_state: "yielded", share_output: true }));
    assert.deepEqual([proxy.active, proxy.proxy, proxy.proxy_state, proxy.share_output], [true, true, "yielded", true]);
    const direct = companionTalkAi(readStatus({ session_id: 3, mode: "direct", phase: "ready" }));
    assert.deepEqual([direct.proxy, direct.proxy_state], [false, null]);
    const ended = companionTalkAi(readStatus({ session_id: 2, mode: "proxy", phase: "idle", proxy_state: "listening" }));
    assert.deepEqual([ended.active, ended.proxy, ended.proxy_state], [false, false, null]);
    const menu = companionReport({ mic: undefined, translation: undefined, talkAi: proxy, t: key => key }).menu;
    assert.equal(menu.talk_ai_stop, "companion.menu_talk_ai_proxy_stop");
    assert.equal(companionReport({ mic: undefined, translation: undefined, t: key => key }).menu.talk_ai_stop, "companion.menu_talk_ai_stop");
});

// #1524: the check's answer names the address it checked; the view keeps it for that address, and a
// refused check leaves nothing said of the server.
test("the check of the user's own server is kept for the address the core checked", () => {
    const destination = "ws://127.0.0.1:8000/v1/realtime";
    assert.deepEqual(readCheck({ destination, answered: true, error: null }), { destination, answered: true, error: null });
    assert.deepEqual(readCheck({ destination, answered: false, error: "talk_unreachable" }), { destination, answered: false, error: "talk_unreachable" });
    assert.equal(readCheck({ destination, answered: true, error: "talk_unreachable" })?.error, null, "an answer has no reason");
    for (const value of [null, true, { answered: true }, { destination, answered: "yes" }]) assert.equal(readCheck(value), null);
    const checking: TalkView = { ...INITIAL_VIEW, check: { destination, phase: "checking", error: null } };
    assert.deepEqual(checked(checking, { destination, answered: true, error: null }).check, { destination, phase: "answered", error: null });
    assert.deepEqual(checked(checking, { destination, answered: false, error: "talk_endpoint_not_found" }).check,
        { destination, phase: "no_answer", error: "talk_endpoint_not_found" });
    assert.equal(checked(checking, "nonsense").check, null);
    const refusedCheck = refused(checking, "talk_already_running", CHECK);
    assert.deepEqual([refusedCheck.check, refusedCheck.error], [null, { code: "talk_already_running", endpoint: CHECK }]);
    assert.deepEqual(refused(checking, "talk_key_invalid", "/set/data/talk_ai_auth_key").check, checking.check, "another refusal keeps the check");
});
