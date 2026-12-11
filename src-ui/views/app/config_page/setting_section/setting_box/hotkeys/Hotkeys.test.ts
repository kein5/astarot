import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test, vi } from "vitest";
import { hooks, loadModule, findIn, find, componentName, componentOf, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";

// The Quick Chat part of the hotkeys page: its key's row, a note for the platforms whose key needs
// one, and the button that opens Quick Chat, the kit's plain Button, which leaves settings first.
// failing: the calls to the shell and to the main window that are refused.
async function quickChat(platform: string, inSettingsWindow = false, failing: { platform?: boolean; handOver?: boolean } = {}) {
    const runtime = hooks(), calls: unknown[] = [];
    const { Hotkeys } = await loadModule<typeof import("./Hotkeys.tsx")>(new URL("./Hotkeys.tsx", import.meta.url), runtime, {
        "@logics_configs": { useExperimentalFeature: () => true, useHotkeys: () => ({ currentHotkeys: { data: {}, state: "ok" }, setHotkeys: async () => true,
            openQuickChat: () => calls.push("open quick chat") }) },
        "@tauri-apps/api/core": { invoke: async (command: string) => {
            calls.push(command);
            if (failing.platform) throw new Error("no shell to ask");
            return platform;
        } },
        "@logics_common": { useIsOpenedConfigPage: () => ({ setIsOpenedConfigPage: (open: boolean) => calls.push(["settings open", open]) }) },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components": { SectionLabelComponent: "heading" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/page_pointer/PagePointer": { PagePointer: "pointer" },
        "../_templates/Templates": { HotkeysEntryContainer: "hotkey" },
        "../../../../../../logics/common/settingsWindow.ts": { isSettingsWindow: () => inSettingsWindow,
            handOverQuickChat: async () => { calls.push("hand over"); if (failing.handOver) throw new Error("the main window is gone"); },
            showingHotkeysPage: async (shown: boolean) => { calls.push(["hotkeys page", shown]); } },
    });
    const part = componentOf(findIn(runtime.render(Hotkeys), (node: TreeNode) => componentName(node) === "QuickChatHotkeyContainer"));
    // The page itself, in the settings window, asks for the hotkeys to wait: that is not this part's.
    calls.length = 0;
    runtime.render(part);
    // The platform comes back from the shell after the first render (a refusal a step later).
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    return { tree: runtime.render(part), calls };
}

test("Quick Chat opens from the kit's plain Button, which leaves settings first", async () => {
    const { tree, calls } = await quickChat("native");
    const open = findIn(tree, node => node.type === kitStandIns.Button);
    assert.deepEqual([open.props.tone, open.props.className, open.props.children], [undefined, "open_quick_chat", "quick_chat.open"]);
    assert.equal(find(tree, node => node.type === "readout"), null, "a native key needs no note");
    open.props.onClick();
    assert.deepEqual(calls, ["quick_chat_shortcut_platform", ["settings open", false], "open quick chat"]);
});

// #1236: the main window, which runs Quick Chat, opens it, and the settings window stays open, as
// nothing waits for the settings window (decided on 2026-11-26).
test("in the settings window the button leaves the opening to the main window, and the settings stay", async () => {
    const { tree, calls } = await quickChat("native", true);
    findIn(tree, node => node.type === kitStandIns.Button).props.onClick();
    await Promise.resolve();
    assert.deepEqual(calls, ["quick_chat_shortcut_platform", "hand over"]);
});

// The hotkeys wait while the page is shown, so a key pressed to record it does not act. In the
// settings window the main window pauses them until the page goes; in a page of the main window
// they wait while the settings are open, and the page asks nothing.
// CT-13 (docs/spec/contracts.md): every page that records keys turns the hotkeys off while it is
// shown. A page of the views that draws a key's row (HotkeysEntryContainer, or the HotkeysEntry it
// wraps) asks for the pause as the Hotkeys page does; the test of each page checks when.
test("every page that records keys asks the hotkeys to wait while it is shown", () => {
    const views = new URL("../../../../../", import.meta.url);
    const recorders = readdirSync(views, { recursive: true, encoding: "utf8" })
        .filter(path => path.endsWith(".tsx") && !path.endsWith(".test.tsx"))
        .map(path => ({ path, source: readFileSync(new URL(path, views), "utf8") }))
        .filter(({ source }) => /<HotkeysEntry(Container)?\b/.test(source))
        .map(({ path, source }) => ({ path: path.replaceAll("\\", "/"), pauses: source.includes("showingHotkeysPage(true)") }));
    assert.ok(recorders.some(({ path }) => path.endsWith("hotkeys/Hotkeys.tsx")), "the Hotkeys page draws key rows");
    assert.ok(recorders.some(({ path }) => path.endsWith("saved_phrases/SavedPhrases.tsx")), "the saved phrases draw key rows");
    const definitions = ["_templates/Templates.tsx"];
    for (const { path, pauses } of recorders) {
        if (definitions.some(end => path.endsWith(end))) continue;
        assert.ok(pauses, `${path} records keys but does not ask the hotkeys to wait`);
    }
});

// CT-13 (docs/spec/contracts.md): the hotkeys are off while the settings window shows the Hotkeys page.
test("in the settings window the Hotkeys page pauses the hotkeys while it is shown", async () => {
    for (const inSettingsWindow of [true, false]) {
        const runtime = hooks(), calls: unknown[] = [];
        const { Hotkeys } = await loadModule<typeof import("./Hotkeys.tsx")>(new URL("./Hotkeys.tsx", import.meta.url), runtime, {
            "@logics_configs": { useExperimentalFeature: () => true, useHotkeys: () => ({ currentHotkeys: { data: {}, state: "ok" }, setHotkeys: async () => true, openQuickChat: () => {} }) },
            "@tauri-apps/api/core": { invoke: async () => "native" },
            "@logics_common": { useIsOpenedConfigPage: () => ({ setIsOpenedConfigPage: () => {} }) },
            "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
            "../_components": { SectionLabelComponent: "heading" },
            "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
            "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/page_pointer/PagePointer": { PagePointer: "pointer" },
            "../_templates/Templates": { HotkeysEntryContainer: "hotkey" },
            "../../../../../../logics/common/settingsWindow.ts": { isSettingsWindow: () => inSettingsWindow, handOverQuickChat: async () => {},
                showingHotkeysPage: async (shown: boolean) => { calls.push(shown); } },
        });
        runtime.render(Hotkeys);
        runtime.render(Hotkeys);
        assert.deepEqual(calls, inSettingsWindow ? [true] : [], "once, as the page is shown");
        runtime.unmount();
        assert.deepEqual(calls, inSettingsWindow ? [true, false] : [], "and the hotkeys resume as it goes");
    }
});

test("a platform whose Quick Chat key needs a note shows it above the button", async () => {
    for (const [platform, words] of [["wayland", "quick_chat.wayland_portal"], ["xwayland", "quick_chat.xwayland_hint"],
        ["unknown", "quick_chat.platform_unknown"]]) {
        const note = findIn((await quickChat(platform)).tree, node => node.type === "readout");
        assert.equal(findIn(note, node => node.type === "p").props.children, words, platform);
    }
});

// #445: the saved phrases' keys are beside the phrases; the Hotkeys page's fold ends with the row
// that leads there.
test("the Hotkeys page leads to the saved phrases, where their keys are set", async () => {
    const runtime = hooks();
    const { Hotkeys } = await loadModule<typeof import("./Hotkeys.tsx")>(new URL("./Hotkeys.tsx", import.meta.url), runtime, {
        "@logics_configs": { useExperimentalFeature: () => true, useHotkeys: () => ({ currentHotkeys: { data: {}, state: "ok" }, setHotkeys: async () => true, openQuickChat: () => {} }) },
        "@tauri-apps/api/core": { invoke: async () => "native" },
        "@logics_common": { useIsOpenedConfigPage: () => ({ setIsOpenedConfigPage() {} }) },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components": { SectionLabelComponent: "heading" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/page_pointer/PagePointer": { PagePointer: "pointer" },
        "../_templates/Templates": { HotkeysEntryContainer: "hotkey" },
        "../../../../../../logics/common/settingsWindow.ts": { isSettingsWindow: () => false, handOverQuickChat: async () => {}, showingHotkeysPage: async () => {} },
    });
    const pointer = findIn(runtime.render(Hotkeys), (node: TreeNode) => node.type === "pointer");
    assert.deepEqual([pointer.props.tab, pointer.props.label, pointer.props.description, pointer.props.action], ["saved_phrases",
        "config_page.hotkeys.saved_phrases_pointer.label", "config_page.hotkeys.saved_phrases_pointer.desc", "config_page.hotkeys.saved_phrases_pointer.action"]);
    runtime.unmount();
});

test("when the shell cannot say how the Quick Chat key is taken, the note says it cannot tell", async () => {
    const note = findIn((await quickChat("native", false, { platform: true })).tree, node => node.type === "readout");
    assert.equal(findIn(note, node => node.type === "p").props.children, "quick_chat.platform_unknown");
});

test("a Quick Chat the main window cannot take is logged, and the settings window neither closes nor opens it", async () => {
    const logged: unknown[] = [];
    vi.spyOn(console, "error").mockImplementation((message: unknown) => { logged.push(message); });
    const { tree, calls } = await quickChat("native", true, { handOver: true });
    findIn(tree, node => node.type === kitStandIns.Button).props.onClick();
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(calls, ["quick_chat_shortcut_platform", "hand over"]);
    assert.deepEqual(logged, ["Quick Chat could not be handed over"]);
});

test("hotkeys the main window cannot pause or resume are logged, and the page is drawn all the same", async () => {
    const runtime = hooks(), logged: unknown[] = [];
    vi.spyOn(console, "error").mockImplementation((message: unknown) => { logged.push(message); });
    const { Hotkeys } = await loadModule<typeof import("./Hotkeys.tsx")>(new URL("./Hotkeys.tsx", import.meta.url), runtime, {
        "@logics_configs": { useExperimentalFeature: () => false, useHotkeys: () => ({ currentHotkeys: { data: {}, state: "ok" }, setHotkeys: async () => true, openQuickChat: () => {} }) },
        "@tauri-apps/api/core": { invoke: async () => "native" },
        "@logics_common": { useIsOpenedConfigPage: () => ({ setIsOpenedConfigPage: () => {} }) },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components": { SectionLabelComponent: "heading" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/page_pointer/PagePointer": { PagePointer: "pointer" },
        "../_templates/Templates": { HotkeysEntryContainer: "hotkey" },
        "../../../../../../logics/common/settingsWindow.ts": { isSettingsWindow: () => true, handOverQuickChat: async () => {},
            showingHotkeysPage: async () => { throw new Error("the main window is gone"); } },
    });
    assert.equal(runtime.render(Hotkeys).type, "hints");
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(logged, ["The hotkeys could not be paused"]);
    runtime.unmount();
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(logged, ["The hotkeys could not be paused", "The hotkeys could not be resumed"]);
});

// Every row of the page sets its own key in the page's one list: stop and mute in sight, the toggles
// and Talk AI's keys in 「詳細設定」, whose line counts the keys set there.
test("the stop, toggle and Talk AI parts each list their keys in order, on the page's hotkeys and setter", async () => {
    const runtime = hooks();
    const hotkeys = { stop_voice: ["Ctrl", "Q"], toggle_tts: ["F1"], talk_ai_stop: ["F2"], toggle_rvc: [] };
    const setHotkeys = async () => true;
    const { Hotkeys } = await loadModule<typeof import("./Hotkeys.tsx")>(new URL("./Hotkeys.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key} ${JSON.stringify(values)}` : key }) },
        "@logics_configs": { useExperimentalFeature: () => false,
            useHotkeys: () => ({ currentHotkeys: { data: hotkeys, state: "pending" }, setHotkeys, openQuickChat: () => {} }) },
        "@tauri-apps/api/core": { invoke: async () => "native" },
        "@logics_common": { useIsOpenedConfigPage: () => ({ setIsOpenedConfigPage() {} }) },
        "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
        "../_components": { SectionLabelComponent: "heading" },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        "../_components/page_pointer/PagePointer": { PagePointer: "pointer" },
        "../_templates/Templates": { HotkeysEntryContainer: "hotkey" },
        "../../../../../../logics/common/settingsWindow.ts": { isSettingsWindow: () => false, handOverQuickChat: async () => {}, showingHotkeysPage: async () => {} },
    });
    const page = runtime.render(Hotkeys);
    // Stop and mute are not among the keys of 「詳細設定」; an empty key is not set.
    assert.equal(findIn(page, node => node.type === "advanced").props.status, 'config_page.advanced_status.hotkeys {"count":2}');
    assert.equal(find(page, node => node.type === "pointer"), null, "no way to the saved phrases while their feature is off");
    const part = (name: string) => runtime.render(componentOf(findIn(page, (node: TreeNode) => componentName(node) === name, name)), {});
    const rows = (tree: TreeNode) => {
        // A row an experimental feature leaves out (the proxy's Resume, #1565) is a false child, which React does not draw.
        const [heading, ...entries] = tree.props.children.flat().filter(Boolean);
        for (const entry of entries) assert.deepEqual([entry.type, entry.props.value, entry.props.state, entry.props.setHotkeys], ["hotkey", hotkeys, "pending", setHotkeys]);
        return { heading: [heading.props.label, heading.props.sub ?? false, heading.props.desc],
            entries: entries.map((entry: TreeNode) => [entry.props.hotkey_id, entry.props.label]) };
    };
    assert.deepEqual(rows(part("StopHotkeysContainer")), { heading: ["config_page.hotkeys.section_label_stop", false, undefined], entries: [
        ["stop_voice", "config_page.hotkeys.stop_voice.label"], ["toggle_voice_mute", "config_page.hotkeys.toggle_voice_mute.label"]] });
    assert.deepEqual(rows(part("ToggleHotkeysContainer")), { heading: ["config_page.hotkeys.section_label_toggles", true, undefined], entries: [
        ["toggle_vrct_visibility", "config_page.hotkeys.toggle_vrct_visibility.label"],
        ["toggle_translation", 'config_page.hotkeys.toggle_translation.label {"translation":"main_page.translation"}'],
        ["toggle_transcription_send", 'config_page.hotkeys.toggle_transcription_send.label {"transcription_send":"main_page.transcription_send"}'],
        ["toggle_transcription_receive", 'config_page.hotkeys.toggle_transcription_receive.label {"transcription_receive":"main_page.transcription_receive"}'],
        // The voice switches are named like the main page's.
        ["toggle_tts", 'config_page.hotkeys.toggle_voice_switch.label {"name":"main_page.tts"}'],
        ["toggle_rvc", 'config_page.hotkeys.toggle_voice_switch.label {"name":"main_page.rvc"}']] });
    const talkAi = part("TalkAiHotkeysContainer");
    assert.equal(talkAi.props["data-hotkeys-group"], "talk_ai");
    assert.deepEqual(rows(talkAi), { heading: ["config_page.hotkeys.talk_ai_section_label", true, "config_page.hotkeys.talk_ai_section_desc"], entries: [
        ["talk_ai_stop", "config_page.hotkeys.talk_ai_stop.label"], ["talk_ai_interrupt", "config_page.hotkeys.talk_ai_interrupt.label"],
        ["talk_ai_end_turn", "config_page.hotkeys.talk_ai_end_turn.label"]] });
    runtime.unmount();
});

// #1565 (PR #1644 ★1 (b)): the proxy conversation's Resume has a row under Talk AI's, and is counted
// in the fold's line, only while its experimental feature is on; its key is kept either way.
test("the proxy's Resume row is there only while the proxy conversation is on", async () => {
    for (const proxyOn of [true, false]) {
        const runtime = hooks();
        const keys = { talk_ai_stop: ["Ctrl", "5"], talk_ai_resume: ["Ctrl", "8"] };
        const { Hotkeys } = await loadModule<typeof import("./Hotkeys.tsx")>(new URL("./Hotkeys.tsx", import.meta.url), runtime, {
            // The fold's line names how many keys are set.
            "@useI18n": { useI18n: () => ({ t: (key: string, values?: { count?: number }) => values?.count === undefined ? key : `${key}:${values.count}` }) },
            "@logics_configs": { useExperimentalFeature: (id: string) => id === "talk_ai_proxy" && proxyOn,
                useHotkeys: () => ({ currentHotkeys: { data: keys, state: "ok" }, setHotkeys: async () => true, openQuickChat: () => {} }) },
            "@tauri-apps/api/core": { invoke: async () => "native" },
            "@logics_common": { useIsOpenedConfigPage: () => ({ setIsOpenedConfigPage() {} }) },
            "../_components/env_readout/EnvReadout": { EnvReadout: "readout" },
            "../_components": { SectionLabelComponent: "heading" },
            "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
            "../_components/hint/Hint": { HintDescriptions: "hints" },
            "../_components/page_pointer/PagePointer": { PagePointer: "pointer" },
            "../_templates/Templates": { HotkeysEntryContainer: "hotkey" },
            "../../../../../../logics/common/settingsWindow.ts": { isSettingsWindow: () => false, handOverQuickChat: async () => {}, showingHotkeysPage: async () => {} },
        });
        const page = runtime.render(Hotkeys);
        const fold = findIn(page, (node: TreeNode) => node.type === "advanced");
        assert.equal(fold.props.status, `config_page.advanced_status.hotkeys:${proxyOn ? 2 : 1}`, `proxy ${proxyOn}`);
        const talkAi = runtime.render(componentOf(findIn(page, (node: TreeNode) => componentName(node) === "TalkAiHotkeysContainer")));
        const ids: string[] = [];
        const walk = (node: unknown) => {
            if (!node || typeof node !== "object") return;
            if (Array.isArray(node)) { node.forEach(walk); return; }
            const element = node as TreeNode;
            if (element.type === "hotkey") ids.push(String(element.props.hotkey_id));
            walk(element.props?.children);
        };
        walk(talkAi);
        assert.deepEqual(ids, proxyOn ? ["talk_ai_stop", "talk_ai_interrupt", "talk_ai_end_turn", "talk_ai_resume"] : ["talk_ai_stop", "talk_ai_interrupt", "talk_ai_end_turn"], `proxy ${proxyOn}`);
        runtime.unmount();
    }
});
