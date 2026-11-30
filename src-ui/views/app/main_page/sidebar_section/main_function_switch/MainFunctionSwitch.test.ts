import assert from "node:assert/strict";
import { test } from "vitest";
import { draw, find, findIn, hooks, kitStandIns, loadModule, treeNode } from "../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../logics/test/hookHarness.ts";
import { readLocale, textAt } from "../../../../../logics/test/locales.ts";
import * as captionState from "../../../../../logics/transcription/realtimeCaptionState.ts";
import * as featureLabel from "../../../../../logics/common/featureLabel.ts";
import * as switchBlocks from "../../../../../logics/main/switchBlocks.ts";
import * as usagePresets from "../../../../../logics/configs/usagePresets.ts";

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
}

// The switches, every one in sight and off; the icon buttons' destinations are kept.
const load = async ({ t = english, compact = false, ready = true, blocks = {} }: Setup = {}) => {
    const runtime = hooks(), prepared: unknown[] = [];
    const off = { data: false, state: "ok" };
    const module = await loadModule<SwitchModule>(new URL("./MainFunctionSwitch.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t }) },
        "@logics_common": { useIsBackendReady: () => ({ currentIsBackendReady: { data: ready } }) },
        "../../startupContext": { useIsStartingUp: () => false },
        "@logics_main": {
            useIsMainPageCompactMode: () => ({ currentIsMainPageCompactMode: { data: compact } }),
            useMainFunction: () => ({ currentTranslationStatus: off, toggleTranslation() {}, currentTranscriptionSendStatus: off, toggleTranscriptionSend() {},
                currentTranscriptionReceiveStatus: off, toggleTranscriptionReceive() {}, currentOcrCaptureStatus: off, toggleOcrCapture() {} }),
        },
        "../../../../../logics/voice/useVoiceControls.ts": { useVoiceControls: () => ({ tts: { known: true, on: false, pending: false, serverStarting: false },
            rvc: { known: true, on: false, pending: false }, toggleTts() {}, toggleRvc() {} }) },
        "../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({ state: {} }) },
        "../../../../../logics/transcription/realtimeCaptionState": captionState,
        "../../../../../logics/common/featureLabel.ts": featureLabel,
        "../../../../../logics/main/switchBlocks": switchBlocks,
        "../../../../../logics/main/useSwitchBlocks": { useSwitchBlocks: () => ({ blocks, prepare: (action: unknown) => { prepared.push(action); } }) },
        "../../../../../logics/setup/useSetupLeads": { useSetupLeads: () => ({ leads: [], settle() {} }) },
        "@logics_configs": { useUsagePresets: () => ({ currentUsagePresets: { data: ["all"] } }) },
        "../../../../../logics/configs/usagePresets.ts": usagePresets,
        "../../../../common_components/stable_words/StableWords": { StableWords: "stable-words" },
        "./BlockedSwitchDialog": { BlockedSwitchDialog: "blocked-switch-dialog" },
    });
    const rows = (): TreeNode[] => runtime.render(module.MainFunctionSwitch).props.children;
    const row = (id: string) => findIn({ props: { children: rows() } }, node => node.props?.switch_id === id, `${id}'s row`);
    return { ...module, runtime, prepared, row };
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
