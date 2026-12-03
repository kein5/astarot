import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { readFileSync } from "node:fs";
import { hooks, kitStandIns, loadModule, find, eventTarget, stubGlobals, unchecked, findIn, nodesIn, componentName, componentOf, drawWith } from "../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../logics/test/hookHarness.ts";
import { deferred, flush } from "../../logics/test/bridgeHarness.ts";
import * as status from "../../logics/companion/status.ts";
import type { CompanionStatus } from "../../logics/companion/status.ts";
import type { CompanionBridge } from "../../logics/companion/bridge.ts";
import { FEATURE_SWITCHES } from "../../logics/catalog/index.ts";
import * as themes from "../../logics/theme/themes.ts";
import type { ThemeSetting } from "../../logics/theme/themes.ts";

// The rows are named as the main screen's switches are (#1235).
const MIC = "main_page.transcription_send", TRANSLATION = "main_page.translation";

const ready: {
    ready: boolean;
    mic: { on: boolean; pending: boolean; blocked?: boolean; muted?: boolean };
    translation: { on: boolean; pending: boolean };
    language: string;
    theme?: ThemeSetting | null;
    menu: { start: string; stop: string; panel: string; main: string; quit: string };
    // The saved phrases with words or audio in them (#445, #1746).
    phrases?: { id: string; label: string; audio?: boolean }[];
} = { ready: true, mic: { on: false, pending: false }, translation: { on: true, pending: false }, language: "ja", theme: null,
    menu: { start: "s", stop: "s", panel: "p", main: "m", quit: "q" } };

type Status = typeof ready;

// How the test answers the panel's reads and language changes, when it holds them back itself, and
// its requests and hiding, when it answers them itself; listen is the error the shell refuses the
// panel's listeners with.
type Held = { status?: () => Promise<Status>; changeLanguage?: (language: string) => Promise<void>;
    request?: (action: string) => Promise<void>; hide?: () => Promise<void>; listen?: Error };

async function setup(context: TestContext, initial: Status = ready, startup?: ThemeSetting | null, held: Held = {}) {
    const runtime = hooks(), properties = new Map<string, string>(), requests: string[] = [], removals: string[] = [], languages: string[] = [];
    const callbacks: { changed?: () => void; opened?: () => void } = {};
    let current = initial, hides = 0;
    const window = eventTarget();
    // Unmount before the stubbed window goes: the panel's cleanup removes its key listener.
    context.onTestFinished(() => runtime.unmount());
    stubGlobals(context, { window, document: { documentElement: { style: {
        setProperty: (key: string, value: string) => properties.set(key, value),
        removeProperty: (key: string) => properties.delete(key),
    } } } });
    const i18n = { language: "en", changeLanguage: async (language: string) => {
        languages.push(language);
        await held.changeLanguage?.(language);
        i18n.language = language;
    } };
    // Test data: the status carries only the switches the panel shows, and the bridge only what the
    // panel calls.
    const bridge = unchecked<CompanionBridge>({
        status: async () => unchecked<CompanionStatus>(await (held.status?.() ?? current)),
        request: async (action: string) => { requests.push(action); await held.request?.(action); },
        hide: async () => { hides++; await held.hide?.(); },
        onChanged: async (callback: () => void) => {
            if (held.listen) throw held.listen;
            callbacks.changed = callback; return () => removals.push("changed");
        },
        onOpened: async (callback: () => void) => {
            if (held.listen) throw held.listen;
            callbacks.opened = callback; return () => removals.push("opened");
        },
    });
    const mark = await loadModule(new URL("./ProxyStateMark.tsx", import.meta.url), runtime, {});
    const strip = await loadModule<typeof import("./TalkAiStrip.tsx")>(new URL("./TalkAiStrip.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n }) },
        "./ProxyStateMark.tsx": mark,
    });
    const { CompanionPanel } = await loadModule<typeof import("./CompanionPanel.tsx")>(new URL("./CompanionPanel.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n }) },
        "./TalkAiStrip.tsx": strip,
        "../../logics/companion/bridge.ts": { companionBridge: bridge },
        "../../logics/companion/status.ts": status,
        "../../logics/theme/themes.ts": themes,
        // The theme the shell gave the page (#1259); none in a browser.
        "../../logics/theme/startupTheme.ts": { startupTheme: () => startup },
    });
    const render = () => runtime.render(CompanionPanel, { bridge });
    render(); await flush(); render();
    return { runtime, render, properties, requests, removals, callbacks, languages, window, unmount: () => runtime.unmount(),
        set: (next: Status) => { current = next; }, get hides() { return hides; },
        row: (label: string) => find(render(), node => node.props?.label === label)?.props,
        stateText: () => findIn(render(), node => node.props?.role === "status").props.children[1] };
}

test("the panel shows the switches as the main window reports them, in its language", async context => {
    const s = await setup(context);
    assert.deepEqual(s.languages, ["ja"]);
    // Translation is on: the app is in use, though the microphone is off (#1503).
    assert.equal(s.stateText(), "companion.state_active");
    assert.equal(s.row(MIC).value.on, false);
    assert.equal(s.row(TRANSLATION).value.on, true);
    assert.equal(s.row(MIC).disabled, false);
});

test("a switch whose main switch is greyed out says it needs setup and still asks, so the main window says why (#562)", async context => {
    const s = await setup(context, { ...ready, mic: { on: false, pending: false, blocked: true } } as Status);
    const row = find(s.render(), node => node.props?.label === MIC);
    assert.ok(row && typeof row.type === "function");
    // The row draws no hooks: its label and switch as the panel shows them.
    const drawn = unchecked<(props: object) => TreeNode>(row.type)(row.props);
    const button = findIn(drawn, node => node.type === kitStandIns.Switch);
    assert.deepEqual([button.props["aria-disabled"], drawn.props["data-blocked"], button.props.disabled], [true, true, false]);
    assert.equal(findIn(drawn, node => node.props?.className === "switchValue").props.children, "companion.unavailable");
    button.props.onClick();
    await flush();
    assert.deepEqual(s.requests, ["toggle_mic"]);
    // Not greyed out: no mark.
    const translation = find(s.render(), node => node.props?.label === TRANSLATION);
    assert.ok(translation && typeof translation.type === "function");
    const shown = unchecked<(props: object) => TreeNode>(translation.type)(translation.props);
    assert.equal(findIn(shown, node => node.type === kitStandIns.Switch).props["aria-disabled"], undefined);
    assert.equal(shown.props["data-blocked"], false);
});

// #1529: Mute silences the app's voice, not the microphone's recognition; Mic input that is on says
// so in the panel as on the main page. Off, it says off.
test("Mic input that is on while Mute is on says that it still recognizes", async context => {
    const s = await setup(context, { ...ready, mic: { on: true, pending: false, muted: true } });
    const words = (label: string) => {
        const row = find(s.render(), node => node.props?.label === label);
        assert.ok(row && typeof row.type === "function");
        return findIn(unchecked<(props: object) => TreeNode>(row.type)(row.props), node => node.props?.className === "switchValue").props.children;
    };
    assert.deepEqual([words(MIC), words(TRANSLATION)], ["main_page.mic_input_muted", "companion.on"]);
    s.set({ ...ready, mic: { on: false, pending: false, muted: true } });
    s.callbacks.changed?.();
    await flush();
    assert.equal(words(MIC), "companion.off");
});

test("each row is the label of the kit's switch, named by the row's words; the footer's buttons are the kit's", async context => {
    const s = await setup(context, { ...ready, translation: { on: true, pending: true } });
    const draw = (label: string) => {
        const row = find(s.render(), node => node.props?.label === label);
        assert.ok(row && typeof row.type === "function");
        return unchecked<(props: object) => TreeNode>(row.type)(row.props);
    };
    const mic = draw(MIC), micSwitch = findIn(mic, node => node.type === kitStandIns.Switch).props;
    // The panel focuses its first switch when it opens, the main screen's first (translation): its
    // ref is on the kit's switch, and on no other.
    const firstRow = find(s.render(), node => node.props?.label === TRANSLATION);
    assert.ok(firstRow?.props.buttonRef);
    assert.equal(findIn(draw(TRANSLATION), node => node.type === kitStandIns.Switch).props.ref, firstRow.props.buttonRef);
    assert.equal(micSwitch.ref, undefined);
    // Pressing anywhere on the row presses the switch: the row is its label.
    assert.equal(mic.type, "label");
    assert.equal(mic.props.htmlFor, micSwitch.id);
    const words = (row: TreeNode) => [row.props.children].flat().filter(child => child?.type === "span").map(child => child.props.id);
    assert.equal(micSwitch["aria-labelledby"], words(mic).join(" "), "what it switches and its state, as the row's button was named");
    assert.deepEqual([mic.props.children].flat().filter(child => child?.type === "span").map(child => child.props["aria-hidden"]), ["true", "true"],
        "read only as the switch's name");
    assert.deepEqual([micSwitch.checked, micSwitch["aria-busy"], micSwitch.disabled], [false, false, false]);
    assert.deepEqual([mic.props["data-checked"], mic.props["data-busy"], mic.props["data-disabled"]], [false, false, false]);
    // A switch that waits for the main window: busy and not pressable, its row dimmed.
    const translation = draw(TRANSLATION), translationSwitch = findIn(translation, node => node.type === kitStandIns.Switch).props;
    assert.ok(micSwitch.id && translationSwitch.id);
    assert.notEqual(translationSwitch.id, micSwitch.id);
    // The state words beside each switch.
    const stateWords = (row: TreeNode) => findIn(row, node => node.props?.className === "switchValue").props.children;
    assert.deepEqual([stateWords(mic), stateWords(translation)], ["companion.off", "companion.on"]);
    assert.deepEqual([translationSwitch.checked, translationSwitch["aria-busy"], translationSwitch.disabled], [true, true, true]);
    assert.deepEqual([translation.props["data-checked"], translation.props["data-busy"], translation.props["data-disabled"]], [true, true, true]);
    // The main window, the settings window (#1236), then closing the panel and quitting the app (#1538).
    const buttons: TreeNode[] = findIn(s.render(), node => node.type === "footer").props.children;
    assert.deepEqual(buttons.map(button => [button.type, button.props.size, button.props.tone, button.props.children]), [
        [kitStandIns.Button, "compact", undefined, "companion.open_main"],
        [kitStandIns.Button, "compact", undefined, "companion.open_settings"],
        [kitStandIns.Button, "compact", undefined, "companion.close"],
        [kitStandIns.Button, "compact", undefined, "companion.quit"]]);
});

test("a switch asks the main window and changes only when the new state comes back", async context => {
    const s = await setup(context);
    s.row(MIC).onClick();
    await flush();
    assert.deepEqual(s.requests, ["toggle_mic"]);
    assert.equal(s.row(MIC).value.on, false);
    s.set({ ...ready, mic: { on: true, pending: false } });
    const changed = s.callbacks.changed;
    assert.ok(changed);
    await changed();
    assert.equal(s.row(MIC).value.on, true);
    assert.equal(s.stateText(), "companion.state_active");
});

// #1503: the panel's state says whether any of the six switches is on, not only the microphone.
test("the panel says in use while any switch is on, and all off only when none is", async context => {
    const s = await setup(context, { ...ready, translation: { on: false, pending: false } });
    assert.equal(s.stateText(), "companion.state_idle");
    s.set({ ...ready, translation: { on: false, pending: false }, listening: { on: true, pending: false } } as Status);
    const changed = s.callbacks.changed;
    assert.ok(changed);
    await changed();
    assert.equal(s.stateText(), "companion.state_active", "listening alone is in use");
    const state = findIn(s.render(), node => node.props?.role === "status");
    assert.equal(state.props["data-state"], "active");
});

// #1503: where a theme token is missing, the panel falls back to the brand's Dark Plum and Lilac,
// the values of variables.css, not the navy of the palette before the brand; its corners are a
// dialog's (12px, DESIGN.md rounded.dialog).
test("the panel's fallback colours are the theme's own values, and its corners a dialog's", () => {
    const css = readFileSync(new URL("./CompanionPanel.css.ts", import.meta.url), "utf8");
    const tokens = readFileSync(new URL("../app/_index_css/variables.css", import.meta.url), "utf8");
    const fallbacks = [...css.matchAll(/fallbackVar\(vars\.(\w+), "([^"]+)"\)/g)];
    assert.ok(fallbacks.length >= 10);
    for (const [, name, value] of fallbacks) {
        const declared = new RegExp(`--${name}:\\s*([^;]+);`).exec(tokens)?.[1].trim();
        assert.equal(value.toLowerCase(), declared?.toLowerCase(), name);
    }
    assert.match(css, /borderRadius: "12px"/);
    assert.doesNotMatch(css, /#0f1622|#5b92ff|#1a2333|#3a4a63|#edf3ff|#bccde2/i);
});

test("until the backend is ready the switches cannot be used", async context => {
    const s = await setup(context, { ...ready, ready: false });
    assert.equal(s.stateText(), "companion.state_starting");
    assert.equal(s.row(MIC).disabled, true);
    assert.equal(s.row(TRANSLATION).disabled, true);
});

test("Escape and the close button hide the panel; the main window and the settings can be opened from it", async context => {
    const s = await setup(context);
    s.window.dispatch("keydown", { key: "Escape" });
    const footer = findIn(s.render(), node => node.type === "footer");
    const [open, settings, close] = footer.props.children;
    open.props.onClick();
    settings.props.onClick();
    close.props.onClick();
    await flush();
    assert.equal(s.hides, 2);
    // The shell hides the panel itself as it opens a window (companion_request).
    assert.deepEqual(s.requests, ["open_main", "open_settings"]);
});

test("the panel follows preset and custom themes and clears overrides on the default theme", async context => {
    const s = await setup(context, { ...ready, theme: { preset: "rose", custom: { base: "#261633", accent: "#a47af5" } } });
    const rose = themes.deriveTokens(themes.PRESETS.find(preset => preset.id === "rose")?.colors ?? themes.PRESETS[0].colors);
    assert.equal(s.properties.get("--vox_canvas"), rose["--vox_canvas"]);
    assert.equal(s.properties.get("--primary_600_color"), rose["--primary_600_color"]);
    // Live update to custom colours.
    s.set({ ...ready, theme: { preset: "custom", custom: { base: "#15261c", accent: "#62c98c" } } });
    assert.ok(s.callbacks.changed);
    await s.callbacks.changed();
    s.render();
    assert.equal(s.properties.get("--vox_canvas"), themes.deriveTokens({ base: "#15261c", accent: "#62c98c" })["--vox_canvas"]);
    // Back to Dark Plum: stylesheet defaults apply again.
    s.set({ ...ready, theme: { preset: "dark_plum", custom: { base: "#15261c", accent: "#62c98c" } } });
    await s.callbacks.changed();
    s.render();
    assert.equal(s.properties.size, 0);
});

// #1259: the panel starts in the theme the shell gave it, and keeps it until the main window's
// report carries the theme, which it then follows.
test("the panel keeps the shell's theme until the main window reports one", async context => {
    const midnight = { preset: "midnight", custom: { base: "#14203a", accent: "#6ea8fe" } };
    const s = await setup(context, { ...ready, theme: null }, midnight);
    const tokens = themes.deriveTokens(midnight.custom);
    assert.equal(s.properties.get("--vox_canvas"), tokens["--vox_canvas"]);
    s.set({ ...ready, theme: { preset: "rose", custom: midnight.custom } });
    assert.ok(s.callbacks.changed);
    await s.callbacks.changed();
    s.render();
    const rose = themes.deriveTokens(themes.PRESETS.find(preset => preset.id === "rose")?.colors ?? themes.PRESETS[0].colors);
    assert.equal(s.properties.get("--vox_canvas"), rose["--vox_canvas"]);
});

test("a panel the shell gave the default theme sets nothing until the main window reports one", async context => {
    const s = await setup(context, { ...ready, theme: null }, null);
    assert.equal(s.properties.size, 0);
});

// #1235: the panel mirrors the main screen's feature switches: the same six, in the order the main
// screen lists them, under its names, each asking for its own switch. The main screen's list is
// read from its source, so a switch added there shows up here as missing.
test("the panel lists the main screen's switches in its order and names, and each asks for its own", async context => {
    // The main screen draws the catalog's switches in its order (#1580).
    const source = readFileSync(new URL("../app/main_page/sidebar_section/main_function_switch/MainFunctionSwitch.tsx", import.meta.url), "utf8");
    assert.match(source, /const switch_items: SwitchItem\[\] = FEATURE_SWITCHES\.map\(feature => \(\{\s*switch_id: feature\.id,/);
    const listed = FEATURE_SWITCHES.map(feature => feature.id);
    assert.deepEqual(status.MAIN_SCREEN_ORDER.map(feature => status.SWITCH_IDS[feature]), listed);
    assert.deepEqual([...status.MAIN_SCREEN_ORDER].sort(), [...status.FEATURES].sort());
    const s = await setup(context, { ...ready, listening: { on: true, pending: false }, tts: { on: false, pending: false, blocked: true } } as Status);
    const rows = nodesIn(s.render()).filter(node => typeof node.props?.label === "string" && typeof node.props?.onClick === "function");
    assert.deepEqual(rows.map(row => row.props.label), listed.map(id => `main_page.${id}`));
    assert.deepEqual(rows.map(row => [row.props.value?.on === true, row.props.value?.blocked === true]),
        [[true, false], [false, false], [true, false], [false, false], [false, true], [false, false]]);
    for (const row of rows) row.props.onClick();
    await flush();
    assert.deepEqual(s.requests, ["toggle_translation", "toggle_mic", "toggle_listening", "toggle_ocr", "toggle_tts", "toggle_rvc"]);
});

// #1337: the panel reads the state again when it opens and each time the main window says it
// changed. Opening moves the focus to its first switch; a change does not. Of reads that cross,
// the newest has the last word, also when an older one was still changing the language. Once the
// panel is gone, a read that answers then moves nothing.
test("opening focuses the first switch, a change does not, and an older read never puts its state back", async context => {
    const answers: ReturnType<typeof deferred<Status>>[] = [], languages: ReturnType<typeof deferred<void>>[] = [];
    let holding = false;
    const s = await setup(context, ready, undefined, {
        status: () => { if (!holding) return Promise.resolve(ready); const answer = deferred<Status>(); answers.push(answer); return answer.promise; },
        changeLanguage: () => { if (!holding) return Promise.resolve(); const changed = deferred<void>(); languages.push(changed); return changed.promise; },
    });
    let focused = 0;
    const first = nodesIn(s.render()).find(node => node.props?.buttonRef);
    assert.ok(first);
    Reflect.set(first.props.buttonRef, "current", { focus: () => { focused++; } });
    s.callbacks.changed?.();
    await flush();
    assert.equal(focused, 0, "a change does not take the focus");
    s.callbacks.opened?.();
    await flush();
    assert.equal(focused, 1, "opening does");

    holding = true;
    // An older read in another language, still changing it when a newer read answers.
    s.callbacks.changed?.();
    answers[0].resolve({ ...ready, language: "en", mic: { on: true, pending: false } });
    await flush();
    s.callbacks.changed?.();
    answers[1].resolve({ ...ready, language: "en" });
    await flush();
    // The newer read's language change ends first; the older one's after it.
    for (const changed of [...languages].reverse()) {
        changed.resolve();
        await flush();
    }
    s.render();
    assert.equal(s.row(MIC).value.on, false, "the newest state stays");

    // Opened, then gone before the state answers: nothing takes the focus.
    s.callbacks.opened?.();
    s.unmount();
    answers[2].resolve(ready);
    await flush();
    assert.equal(focused, 1);
});

// #445: under the switches, the saved phrases with words in them; each button sends its phrase.
test("the saved phrases are offered under the switches, and each asks the main window to send its own", async context => {
    const phrases = [{ id: "saved_phrase_2", label: "こんにちは" }, { id: "saved_phrase_5", label: "マイクないです、文字で話します" }];
    const s = await setup(context, { ...ready, phrases });
    const rows = () => nodesIn(s.render()).filter(node => componentName(node) === "PhraseRow");
    assert.deepEqual(rows().map(node => [node.props.phrase.id, node.props.disabled]), [["saved_phrase_2", false], ["saved_phrase_5", false]]);
    const heading = findIn(s.render(), node => node.type === "h2");
    assert.equal(heading.props.children, "companion.saved_phrases");
    rows()[1].props.onClick();
    await flush();
    assert.deepEqual(s.requests, ["saved_phrase_5"]);
    // The button is named by what it does with the whole phrase, and shows its slot's number.
    const named = (key: string, options?: Record<string, unknown>) => `${key}:${JSON.stringify(options ?? {})}`;
    const button = findIn(hooks().render(componentOf(rows()[0]), { ...rows()[0].props, t: named }), node => node.type === kitStandIns.Button);
    assert.equal(button.props["aria-label"], "companion.saved_phrase_send:{\"number\":2,\"text\":\"こんにちは\"}");
    assert.equal(button.props.title, "こんにちは");
    assert.equal(button.props.children[0].props.children, 2);
});

// #1746: a phrase whose audio plays says so in its name; one of audio only is shown by its file's name.
test("a saved phrase with audio is named as sent with its audio", async context => {
    const phrases = [{ id: "saved_phrase_1", label: "hello", audio: true }, { id: "saved_phrase_3", label: "laughter.wav", audio: true }];
    const s = await setup(context, { ...ready, phrases });
    const rows = nodesIn(s.render()).filter(node => componentName(node) === "PhraseRow");
    const named = (key: string, options?: Record<string, unknown>) => `${key}:${JSON.stringify(options ?? {})}`;
    const names = rows.map(row => findIn(hooks().render(componentOf(row), { ...row.props, t: named }), node => node.type === kitStandIns.Button).props["aria-label"]);
    assert.deepEqual(names, ["companion.saved_phrase_send_audio:{\"number\":1,\"text\":\"hello\"}",
        "companion.saved_phrase_send_audio:{\"number\":3,\"text\":\"laughter.wav\"}"]);
});

test("without a saved phrase there is no heading for them", async context => {
    const s = await setup(context, ready);
    assert.equal(find(s.render(), node => node.type === "h2"), null);
});

test("until the backend is ready a saved phrase cannot be sent", async context => {
    const s = await setup(context, { ...ready, ready: false, phrases: [{ id: "saved_phrase_1", label: "hi" }] });
    const row = findIn(s.render(), node => componentName(node) === "PhraseRow");
    assert.equal(row.props.disabled, true);
});

// Talk AI's strip (#1501): there only while a conversation is open, it says what is sent in words and
// ends it, stops its answer and, for a service that waits for it, ends the user's turn.
test("while a Talk AI conversation is open the panel shows what is sent and its controls", async context => {
    const s = await setup(context);
    // The panel's strip, drawn: nothing without a conversation.
    const strip = () => {
        const node = findIn(s.render(), node => componentName(node) === "TalkAiStrip");
        return drawWith(s.runtime, node);
    };
    assert.equal(strip(), null, "no conversation, no strip");
    const talk = { ...status.NO_TALK_AI, active: true, ready: true, sending_audio: true, share_output: true, manual_turns: true,
        provider_name: "vLLM-Omni" };
    s.set({ ...ready, ...{ talk_ai: talk } });
    s.callbacks.changed?.();
    await flush();
    const open = strip();
    assert.equal(open?.props["data-talk-ai-strip"], "sending");
    const words = componentOf(findIn(open, node => componentName(node) === "TalkAiSending"))({ talk });
    assert.deepEqual(nodesIn(words).map(node => node.props?.["data-sent"]).filter(Boolean), ["voice", "virtual_mic"]);
    const buttons = nodesIn(open).filter(node => node.type === kitStandIns.Button);
    assert.deepEqual(buttons.map(node => node.props.children), ["talk_ai.stop", "talk_ai.interrupt", "talk_ai.end_turn"]);
    for (const button of buttons) button.props.onClick();
    await flush();
    assert.deepEqual(s.requests.slice(-3), ["talk_ai_stop", "talk_ai_interrupt", "talk_ai_end_turn"]);
    // Still connecting: it says so, and only ending is offered.
    s.set({ ...ready, ...{ talk_ai: { ...talk, ready: false, manual_turns: false } } });
    s.callbacks.changed?.();
    await flush();
    const connecting = strip();
    assert.equal(connecting?.props["data-talk-ai-strip"], "connecting");
    assert.deepEqual(nodesIn(connecting).filter(node => node.type === kitStandIns.Button).map(node => node.props.children), ["talk_ai.stop"]);
});

// #1565: a proxy session's strip says what the proxy does by a fixed state, never what was said, and
// offers Stop the answer or Resume as that state allows.
test("a proxy session's strip says its state and offers what it allows", async context => {
    const s = await setup(context);
    const strip = () => drawWith(s.runtime, findIn(s.render(), node => componentName(node) === "TalkAiStrip"));
    const talk = (proxy_state: string) => ({ ...status.NO_TALK_AI, active: true, ready: true, share_output: true, provider_name: "Local server",
        proxy: true, proxy_state });
    const show = async (proxy_state: string) => {
        s.set({ ...ready, ...{ talk_ai: talk(proxy_state) } });
        s.callbacks.changed?.();
        await flush();
        return strip();
    };
    let open = await show("thinking");
    const words = componentOf(findIn(open, node => componentName(node) === "TalkAiSending"))({ talk: talk("thinking") });
    assert.ok(find(words, node => node.props?.["data-proxy-state"] === "thinking"));
    assert.deepEqual(nodesIn(open).filter(node => node.type === kitStandIns.Button).map(node => node.props.children),
        ["talk_ai.proxy.stop", "talk_ai.interrupt"]);
    open = await show("rate_limited");
    const buttons = nodesIn(open).filter(node => node.type === kitStandIns.Button);
    assert.deepEqual(buttons.map(node => node.props.children), ["talk_ai.proxy.stop", "talk_ai.proxy.resume"]);
    buttons[1].props.onClick();
    await flush();
    assert.equal(s.requests.at(-1), "talk_ai_resume");
});

test("a read of the state that fails only warns; the panel keeps what it shows", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const refused = new Error("the main window is gone");
    let failing = false;
    const s = await setup(context, { ...ready, mic: { on: true, pending: false } }, undefined,
        { status: async () => { if (failing) throw refused; return { ...ready, mic: { on: true, pending: false } }; } });
    assert.equal(s.row(MIC)?.value.on, true);
    failing = true;
    s.callbacks.changed?.();
    await flush();
    assert.deepEqual(warn.mock.calls, [["Companion panel could not read the state", refused]]);
    assert.equal(s.row(MIC)?.value.on, true);
});

// #1645 ★2: a panel the shell gives no listeners never reads the state. It says so in the console
// and shows what it shows before its first read.
test("listeners the shell does not set up are warned about; the panel reads nothing and stays starting", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const refused = new Error("the shell refused the subscription");
    let reads = 0;
    const s = await setup(context, ready, undefined, { listen: refused, status: async () => { reads++; return ready; } });
    assert.deepEqual(warn.mock.calls, [["Companion panel could not listen for changes to the state", refused]]);
    assert.equal(reads, 0, "the state is not read");
    assert.equal(s.stateText(), "companion.state_starting");
    assert.equal(s.row(MIC).disabled, true);
});

test("keys other than Escape leave the panel open", async context => {
    const s = await setup(context);
    for (const key of ["Enter", " ", "Tab", "a"]) s.window.dispatch("keydown", { key });
    await flush();
    assert.equal(s.hides, 0);
});

test("a request the shell does not take is warned about; a hide it does not take is dropped", async context => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const refused = new Error("the main window is gone");
    const s = await setup(context, ready, undefined, { request: async () => { throw refused; }, hide: async () => { throw refused; } });
    const footer = findIn(s.render(), node => node.type === "footer");
    const [open, , close] = footer.props.children;
    open.props.onClick();
    close.props.onClick();
    s.window.dispatch("keydown", { key: "Escape" });
    await flush();
    assert.deepEqual([s.requests, s.hides], [["open_main"], 2]);
    assert.deepEqual(warn.mock.calls, [["Companion request failed", refused]], "a hide that fails is dropped without a word");
});

// #1521: the top bar's Stop speech and Mute at the top of the panel, under its names, pressing the main
// window's own presses; the panel shows them as the main window reports them.
test("the panel's top has Stop speech and Mute, which the main window presses as the top bar does", async context => {
    const s = await setup(context);
    const drawn = () => drawWith(s.runtime, findIn(s.render(), node => componentName(node) === "VoiceActions"));
    const parts = () => {
        const group = drawn();
        assert.ok(group);
        return { group, stop: findIn(group, node => node.type === kitStandIns.Button), mute: findIn(group, node => node.type === kitStandIns.Toggle) };
    };
    // Before the main window says: nothing to stop, Mute a plain action.
    const first = parts();
    assert.equal(first.group.props["aria-label"], "voice_ui.stop_actions");
    const panelParts = [findIn(s.render(), node => node.type === "main").props.children].flat().filter(Boolean).map(componentName);
    assert.equal(panelParts.indexOf("VoiceActions"), 1, "right under the header, above Talk AI's strip and the switches");
    assert.deepEqual([first.stop.props.tone, first.stop.props["aria-disabled"], [first.stop.props.children].flat()[0]], ["danger", true, "voice_ui.topbar_stop"]);
    assert.deepEqual([first.mute.props.tone, first.mute.props.pressed, first.mute.props["aria-pressed"], first.mute.props["aria-label"], first.mute.props.disabled],
        ["warning", false, undefined, "voice_ui.mute_row", false]);
    // Half the panel has no room for Mute's name on one line: it shows the short words, and its
    // accessible name stays the name (decided on 2026-12-01 in PR #1600).
    assert.ok(nodesIn(first.mute).some(node => node.props?.children === "voice_ui.mute_short"), "shows the short words");
    assert.ok(!nodesIn(first.mute).some(node => node.props?.children === "voice_ui.mute_row"), "not the name, which would wrap");
    first.stop.props.onClick();
    first.mute.props.onClick();
    await flush();
    assert.deepEqual(s.requests, ["mute"], "nothing to stop: the press asks nothing");
    // Speech plays and the route is muted.
    s.set({ ...ready, ...{ voice: { ...status.NO_VOICE, stop_offered: true, mute_known: true, muted: true } } });
    s.callbacks.changed?.();
    await flush();
    const playing = parts();
    assert.equal(playing.stop.props["aria-disabled"], undefined);
    assert.deepEqual([playing.mute.props.pressed, playing.mute.props["aria-pressed"]], [true, true]);
    assert.ok(nodesIn(playing.mute).some(node => node.props?.children === "voice_ui.topbar_muted"), "says it is muted");
    playing.stop.props.onClick();
    playing.mute.props.onClick();
    await flush();
    assert.deepEqual(s.requests, ["mute", "stop_speech", "unmute"]);
    // The press is answered; unmuting waits for the route.
    s.set({ ...ready, ...{ voice: { ...status.NO_VOICE, stop_offered: true, stop_phase: "stopping", mute_known: true, muted: true, resume_blocked: true } } });
    s.callbacks.changed?.();
    await flush();
    const answering = parts();
    assert.deepEqual([[answering.stop.props.children].flat()[0], answering.stop.props["aria-disabled"], answering.stop.props["aria-busy"]],
        ["voice_ui.topbar_stopping", true, true]);
    assert.equal(answering.mute.props.disabled, true);
    // Not ready: neither can be pressed.
    s.set({ ...ready, ready: false, ...{ voice: { ...status.NO_VOICE, stop_offered: true } } });
    s.callbacks.changed?.();
    await flush();
    assert.deepEqual([parts().stop.props["aria-disabled"], parts().mute.props.disabled], [true, true]);
});

// #1538: "Close panel" closes only the panel; "Quit ASTAROT" asks the shell to end the app as the
// tray menu's Quit does.
test("the panel's foot closes only the panel, and its Quit asks to end the app", async context => {
    const s = await setup(context);
    const button = (words: string) => {
        const buttons: TreeNode[] = findIn(s.render(), node => node.type === "footer").props.children;
        const found = buttons.find(node => node.props.children === words);
        assert.ok(found, words);
        return found;
    };
    button("companion.close").props.onClick();
    await flush();
    assert.deepEqual([s.hides, s.requests], [1, []], "closing asks the main window for nothing");
    button("companion.quit").props.onClick();
    await flush();
    assert.deepEqual([s.hides, s.requests], [1, ["quit"]]);
});
