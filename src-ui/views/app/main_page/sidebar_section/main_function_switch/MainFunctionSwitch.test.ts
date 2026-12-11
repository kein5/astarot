import assert from "node:assert/strict";
import { test } from "vitest";
import { draw, find, findIn, hooks, kitStandIns, loadModule, treeNode } from "../../../../../logics/test/hookHarness.ts";
import { mainSwitchesStandIn } from "../../../../../logics/test/mainSwitches.ts";
import type { TreeNode } from "../../../../../logics/test/hookHarness.ts";
import { readLocale, textAt } from "../../../../../logics/test/locales.ts";
import * as captionState from "../../../../../logics/transcription/realtimeCaptionState.ts";
import * as featureLabel from "../../../../../logics/common/featureLabel.ts";
import * as switchBlocks from "../../../../../logics/main/switchBlocks.ts";
import * as usagePresets from "../../../../../logics/configs/usagePresets.ts";
import * as resourceForecast from "../../../../../logics/resources/resourceForecast.ts";
import type { FeatureForecast, ForecastView, ResourceForecast } from "../../../../../logics/resources/resourceForecast.ts";

// What the main switches show, in the words of the app's locales. How they press and what they
// send is in mainWindowSafety.test.ts.

type SwitchModule = typeof import("./MainFunctionSwitch.tsx");
type Translate = (key: string, options?: Record<string, unknown>) => string;

// The words of a locale, with what they take filled in.
const wordsOf = (language: string): Translate => {
    const locale = readLocale(language);
    return (key, options = {}) => textAt(locale, key).replace(/\{\{(\w+)\}\}/g, (_, name: string) => String(options[name]));
};
const english = wordsOf("en");

interface Setup {
    t?: Translate;
    // The icon rail instead of the wide rail.
    compact?: boolean;
    // The engine runs and has sent the switches' state.
    ready?: boolean;
    blocks?: Record<string, switchBlocks.SwitchBlock>;
    // What turning each switch on would add (#1925), none by default.
    forecast?: ResourceForecast | null;
    // The switches' states by id, all off by default.
    statuses?: Record<string, { data: unknown; state: string }>;
    // Text to speech's switch, known and off by default.
    tts?: { known: boolean; on: boolean; pending: boolean };
    // The caption sessions as /get/data/realtime_asr_state reports them, none by default.
    realtime?: Record<string, unknown>;
}

// The switches, every one in sight and off; the icon buttons' destinations are kept.
const load = async ({ t = english, compact = false, ready = true, blocks = {}, forecast = null, statuses = {}, realtime = {},
    tts = { known: true, on: false, pending: false } }: Setup = {}) => {
    const runtime = hooks(), prepared: unknown[] = [];
    // The latest forecast the poll has read; a test sets a newer one. `asked` counts the reads the
    // switches ask for beside the poll's.
    const read = { forecast, asked: 0 };
    const module = await loadModule<SwitchModule>(new URL("./MainFunctionSwitch.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t }) },
        "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: ready } }) },
        "../../startupContext": { useIsStartingUp: () => false },
        "@logics_main": {
            useIsMainPageCompactMode: () => ({ currentIsMainPageCompactMode: { data: compact } }),
            // The main switches by the catalog's id (#1580), all off.
            useMainFunction: () => ({ switches: mainSwitchesStandIn(statuses) }),
        },
        "../../../../../logics/voice/useVoiceControls.ts": { useVoiceControls: () => ({ tts: { ...tts, serverStarting: false },
            rvc: { known: true, on: false, pending: false }, toggleTts() {}, toggleRvc() {} }) },
        "../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({ state: realtime }) },
        "../../../../../logics/transcription/realtimeCaptionState": captionState,
        "../../../../../logics/common/featureLabel.ts": featureLabel,
        "../../../../../logics/main/switchBlocks": switchBlocks,
        "../../../../../logics/main/useSwitchBlocks": { useSwitchBlocks: () => ({ blocks, prepare: (action: unknown) => { prepared.push(action); } }) },
        "../../../../../logics/setup/useSetupLeads": { useSetupLeads: () => ({ leads: [], settle() {} }) },
        "@logics_configs": { useUsagePresets: () => ({ currentUsagePresets: { data: ["all"] } }) },
        "../../../../../logics/configs/usagePresets.ts": usagePresets,
        "../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
        "./BlockedSwitchDialog": { BlockedSwitchDialog: "blocked-switch-dialog" },
        "../../../../../logics/resources/useResourceForecast.ts": { useResourceForecast: () => ({ currentResourceForecast: { data: read.forecast },
            readResourceForecastNow: () => { read.asked += 1; } }) },
        "../../../../../logics/resources/resourceForecast.ts": resourceForecast,
        // The tooltip as what it shows: the switch's other words and the forecast's.
        "../../../resource_usage/ForecastBars": { forecastTooltip: (words: unknown, view: ForecastView) => ({ words, forecast: view.said }) },
    });
    const rows = (): TreeNode[] => runtime.render(module.MainFunctionSwitch).props.children;
    const row = (id: string) => findIn({ props: { children: rows() } }, node => node.props?.switch_id === id, `${id}'s row`);
    return { ...module, runtime, prepared, row, read };
};

test("a switch held off for missing speech recognition models leads its icon to getting the recommended models", async () => {
    const s = await load({ blocks: { transcription_send: { reason: "asr_models", action: "recognition_setup" } } });
    const mic = s.row("transcription_send");
    assert.equal(mic.props.blockedReason, english("main_page.switch_blocked.asr_models"));
    // The icon button beside the switch says where it leads, in its name and its tooltip.
    const icon = findIn(draw(mic), node => node.type === kitStandIns.Button, "icon button");
    assert.equal(icon.props["aria-label"], "Get the recommended speech recognition models");
    icon.props.onClick();
    assert.deepEqual(s.prepared, ["recognition_setup"]);
});

test("the closed 「other features」 button counts the switches it hides; the icon rail says it in the tooltip only", async () => {
    for (const compact of [false, true]) {
        const s = await load({ compact });
        const tip: TreeNode = s.runtime.render(s.MoreFeaturesButton, { count: 3, expanded: false, onToggle() {} });
        assert.equal(tip.props.title, `Other features (3): ${english("main_page.more_features_hint")}`);
        const button = treeNode(tip.props.children);
        assert.ok(button);
        assert.deepEqual([button.props["aria-label"], button.props["aria-expanded"]], ["Other features (3)", false]);
        // The arrow points down while the switches are hidden.
        assert.equal(findIn(button, node => node.props?.["aria-hidden"] === "true", "arrow").props.className, "more_features_svg");
        const shown = find(button, node => node.props?.className === "more_features_label");
        assert.equal(shown?.props.children ?? null, compact ? null : "Other features (3)");
    }
});

test("while the engine is gone, a switch in the icon rail names itself before why in its tooltip; the wide rail says only why", async () => {
    for (const [compact, title] of [[true, "Translation: Engine disconnected"], [false, "Engine disconnected"]] as const) {
        const s = await load({ compact, ready: false });
        const translation = s.row("translation");
        // The icon rail draws the switch alone; the wide rail draws it beside the icon button.
        const container = compact ? draw(translation) : findIn(draw(translation), node => node.type === s.SwitchContainer, "switch");
        const tip = draw(container);
        assert.equal(tip.props.title, title);
        assert.equal(findIn(tip, node => node.type === kitStandIns.Switch, "switch").props["aria-label"], "Translation: Engine disconnected");
    }
});

test("a feature's short name sits whole after its name, marked when it is in full-width brackets", async () => {
    for (const [language, name, abbr, bracket] of [["en", "Text to speech", "(TTS)", undefined], ["ja", "テキスト読み上げ", "（TTS）", true]] as const) {
        const s = await load({ t: wordsOf(language) });
        const switchOf = (id: string) => draw(findIn(draw(s.row(id)), node => node.type === s.SwitchContainer, "switch"));
        const label = findIn(switchOf("tts"), node => node.type === "p" && node.props.className.startsWith("switch_label"), "label");
        const [words, short] = label.props.children;
        assert.equal(words, name);
        assert.deepEqual([short.props.className.split(" ")[0], short.props.children, short.props["data-bracket"]], ["switch_label_abbr", abbr, bracket]);
        // A name without a short name has nothing after it.
        const plain = findIn(switchOf("translation"), node => node.type === "p" && node.props.className.startsWith("switch_label"), "label");
        assert.deepEqual(plain.props.children, [wordsOf(language)("main_page.translation"), null]);
    }
});

// #1925: what turning each switch on would add. Chat reading (OCR) is off; translation is on.
const GIB = 1024 ** 3, MIB = 1024 ** 2;
const feature = (over: Partial<FeatureForecast> = {}): FeatureForecast =>
    ({ on: false, adds: { vram: 0, ram: 56 * MIB }, measured: true, cpu: "medium", with_chat_reading: false, ...over });
const features = (ocr: Partial<FeatureForecast> = {}) =>
    ({ translation: feature({ on: true }), transcription_send: feature(), transcription_receive: feature(), ocr: feature(ocr), tts: feature(), rvc: feature() });
const forecast: ResourceForecast = {
    state: "ready", vram: { size: 8 * GIB, line: 4 * GIB }, ram: { size: 16 * GIB, line: 12 * GIB },
    in_use: { vram: GIB, ram: 2 * GIB, measured: true },
    features: features(),
};
const saidOf = (id: "ocr" | "translation", from = forecast) => resourceForecast.forecastView(from, id, english)?.said;
// Chat reading would add 4 GiB of VRAM to the 1 GiB the switches on use, past the 4 GiB limit:
// safe mode holds it off, and the hold's total and limit are this forecast's.
const heldFeatures = () => features({ adds: { vram: 4 * GIB, ram: 56 * MIB } });
const held: ResourceForecast = { ...forecast, features: heldFeatures() };
const hold = { reason: "resource_budget", action: "advanced_settings", budget: { resource: "vram", predicted_bytes: 5 * GIB, limit_bytes: 4 * GIB } } as const;
// The rows as the forecast counts the switches: translation on, the others off.
const translationOn = { translation: { state: "ok", data: true } };
const dialogOf = (s: Awaited<ReturnType<typeof load>>) =>
    findIn({ props: { children: s.runtime.render(s.MainFunctionSwitch).props.children } }, node => node.type === "blocked-switch-dialog", "dialog");

test("a switch that is off shows what turning it on would add under its tooltip's words, and is described by it", async () => {
    for (const [compact, words] of [[false, undefined], [true, "Chat reading (OCR)"]] as const) {
        const s = await load({ compact, forecast, statuses: { translation: { state: "ok", data: true } } });
        const switchOf = (id: string) => draw(compact ? draw(s.row(id)) : findIn(draw(s.row(id)), node => node.type === s.SwitchContainer, "switch"));
        const ocr = switchOf("ocr");
        assert.deepEqual(ocr.props.title, { words, forecast: saidOf("ocr") });
        assert.match(String(saidOf("ocr")), /^If you turn it on /);
        const toggle = findIn(ocr, node => node.type === kitStandIns.Switch, "switch");
        assert.equal(toggle.props["aria-describedby"], "main_switch_ocr_forecast");
        assert.equal(findIn(ocr, node => node.props?.id === "main_switch_ocr_forecast", "description").props.children, saidOf("ocr"));
        // The tooltip's wrapper stays while the forecast comes and goes: the switch is not drawn anew.
        assert.equal(typeof ocr.props.inSight, "function");
        // On: no forecast, in the bubble or the description.
        const translation = switchOf("translation");
        assert.equal(translation.props.title, compact ? "Translation" : undefined);
        assert.equal(findIn(translation, node => node.type === kitStandIns.Switch, "switch").props["aria-describedby"], undefined);
    }
});

test("a switch held off by safe mode shows the forecast under why; one held off for something missing does not", async () => {
    const s = await load({ forecast: held, statuses: translationOn, blocks: { ocr: hold, tts: { reason: "tts_model", action: "tts_models" } } });
    const switchOf = (id: string) => draw(findIn(draw(s.row(id)), node => node.type === s.SwitchContainer, "switch"));
    const ocr = switchOf("ocr");
    assert.deepEqual(ocr.props.title, { words: s.row("ocr").props.blockedReason, forecast: saidOf("ocr", held) });
    assert.equal(findIn(ocr, node => node.type === kitStandIns.Switch, "switch").props["aria-describedby"], "main_switch_ocr_reason main_switch_ocr_forecast");
    const tts = switchOf("tts");
    assert.equal(tts.props.title, english("main_page.switch_blocked.tts_model"));
    // Pressed, the switch safe mode holds off opens its dialog with the same forecast, read no more.
    s.row("ocr").props.onBlockedPress();
    assert.equal(dialogOf(s).props.forecast?.said, saidOf("ocr", held));
    assert.equal(s.read.asked, 0);
    // A newer forecast while it is open (a switch turned off by its hotkey): the dialog keeps the
    // forecast of the press, which its reason's figures come from.
    s.read.forecast = { ...held, in_use: { vram: 0, ram: GIB, measured: true } };
    assert.notEqual(resourceForecast.forecastView(s.read.forecast, "ocr", english)?.said, saidOf("ocr", held));
    assert.equal(dialogOf(s).props.forecast?.said, saidOf("ocr", held));
    assert.equal(dialogOf(s).props.reason, s.row("ocr").props.blockedReason);
    s.row("tts").props.onBlockedPress();
    assert.equal(dialogOf(s).props.forecast, null);
    assert.equal(s.read.asked, 0, "a hold for something missing has no forecast to wait for");
});

test("a forecast a moment behind safe mode's hold is not shown beside it; the dialog reads it again and keeps the first of the hold's moment", async () => {
    // Voice changer has just turned on: the hold counts its 2 GiB, the forecast read before it does not.
    const s = await load({ forecast: held, statuses: translationOn, blocks: { ocr: { ...hold, budget: { ...hold.budget, predicted_bytes: 7 * GIB } } } });
    const ocr = draw(findIn(draw(s.row("ocr")), node => node.type === s.SwitchContainer, "switch"));
    // Why alone, in the tooltip and as the switch's description.
    assert.equal(ocr.props.title, s.row("ocr").props.blockedReason);
    assert.equal(findIn(ocr, node => node.type === kitStandIns.Switch, "switch").props["aria-describedby"], "main_switch_ocr_reason");
    // Pressed: no forecast yet, and one read now.
    s.row("ocr").props.onBlockedPress();
    assert.equal(dialogOf(s).props.forecast, null);
    assert.equal(s.read.asked, 1);
    // A forecast of the hold's moment comes: drawn once, the dialog takes it; drawn again, it shows it.
    const now: ResourceForecast = { ...held, in_use: { vram: 3 * GIB, ram: 2 * GIB, measured: true } };
    s.read.forecast = now;
    dialogOf(s);
    assert.equal(dialogOf(s).props.forecast?.said, saidOf("ocr", now));
    // Kept while the dialog is open, whatever is read after.
    s.read.forecast = held;
    assert.equal(dialogOf(s).props.forecast?.said, saidOf("ocr", now));
    assert.equal(s.read.asked, 1);
});

test("beside safe mode's hold, a forecast that counts a switch otherwise than its row shows it is not shown; the dialog waits for one that does", async () => {
    // Translation has just turned on, on the CPU: the hold of the GPU memory is the same, but the
    // forecast read before counts translation off and leaves out its main memory.
    const before: ResourceForecast = { ...held, in_use: { vram: GIB, ram: GIB, measured: true }, features: { ...heldFeatures(), translation: feature() } };
    assert.equal(resourceForecast.forecastAgrees(before, "ocr", hold.budget, {}), true, "the hold's figures alone agree");
    const s = await load({ forecast: before, statuses: translationOn, blocks: { ocr: hold } });
    const titleOf = () => draw(findIn(draw(s.row("ocr")), node => node.type === s.SwitchContainer, "switch")).props.title;
    assert.equal(titleOf(), s.row("ocr").props.blockedReason);
    s.row("ocr").props.onBlockedPress();
    assert.equal(dialogOf(s).props.forecast, null);
    assert.equal(s.read.asked, 1);
    // The forecast that counts translation comes: the dialog takes it.
    s.read.forecast = held;
    dialogOf(s);
    assert.equal(dialogOf(s).props.forecast?.said, saidOf("ocr", held));
    assert.deepEqual(titleOf(), { words: s.row("ocr").props.blockedReason, forecast: saidOf("ocr", held) });
});

test("beside safe mode's hold, no forecast is shown while a switch is on its way; a voice switch not known yet is not compared", async () => {
    for (const translation of [{ state: "pending", data: false }, { state: "pending", data: true }]) {
        const s = await load({ forecast: held, statuses: { translation }, blocks: { ocr: hold } });
        assert.equal(s.row("ocr").props.forecast, null, JSON.stringify(translation));
    }
    // Text to speech's state is not known yet, and its switch is greyed: whatever the forecast
    // counts for it, the others are compared.
    const ttsOn: ResourceForecast = { ...held, features: { ...heldFeatures(), tts: feature({ on: true }) } };
    const unknown = await load({ forecast: ttsOn, statuses: translationOn, blocks: { ocr: hold }, tts: { known: false, on: false, pending: false } });
    assert.ok(unknown.row("ocr").props.forecast);
    const known = await load({ forecast: ttsOn, statuses: translationOn, blocks: { ocr: hold } });
    assert.equal(known.row("ocr").props.forecast, null);
});

test("a switch that says something of itself under its name is described by that alone, without a forecast", async () => {
    // Listening is off, its captions stopped on an error; Mic input waits for its server.
    const s = await load({ forecast, realtime: { speaker: { state: "failed" }, mic: { state: "idle", server_stage: "launching" } } });
    for (const id of ["transcription_receive", "transcription_send"]) {
        assert.ok(s.row(id).props.statusText, id);
        assert.equal(s.row(id).props.forecast, null, id);
    }
    assert.equal(s.row("ocr").props.forecast?.said, saidOf("ocr"));
});

test("no forecast is shown while the engine is gone, nor before it is answered", async () => {
    for (const setup of [{ forecast, ready: false }, { forecast: null }]) {
        const s = await load(setup);
        const ocr = draw(findIn(draw(s.row("ocr")), node => node.type === s.SwitchContainer, "switch"));
        assert.equal(typeof ocr.props.title === "object" && ocr.props.title !== null, false, JSON.stringify(setup));
        assert.equal(find(ocr, node => node.props?.id === "main_switch_ocr_forecast"), null);
    }
});
