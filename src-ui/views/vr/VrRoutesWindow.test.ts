import assert from "node:assert/strict";
import { test } from "vitest";
import { drawWith, findIn, hooks, loadModule, nodesIn } from "../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../logics/test/hookHarness.ts";
import * as routeSwitches from "../../logics/routes/routeSwitches.ts";
import type { RouteState, VrRoutes } from "../../logics/routes/routeSwitches.ts";

// #1077: the route window. Every route of the Issue is a row under its input, with the small
// translation switch before its output; "stop all" leads, then the presets; each side's heading is
// its language pair. A press asks the main window (vr-panel-route), which turns the switches.

const t = (key: string, values?: Record<string, unknown>) => values ? `${key} ${JSON.stringify(values)}` : key;
const VrWindowStandIn = ({ children }: { children?: unknown }) => children;
const off: RouteState = { on: false, translate: false, pending: false, block: null };
const slot = (language: string, enable = true) => ({ language, country: "", enable });

async function routeWindow(routes: Partial<VrRoutes> = {}, { configOpen = false } = {}) {
    const runtime = hooks();
    const sent: unknown[][] = [], opened: unknown[] = [];
    const states = { ...routeSwitches.INITIAL_VR_ROUTES.routes, ...routes.routes };
    const data: VrRoutes = { ...routeSwitches.INITIAL_VR_ROUTES, ...routes, routes: states };
    const { VrRoutesWindow } = await loadModule<typeof import("./VrRoutesWindow.tsx")>(new URL("./VrRoutesWindow.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t, i18n: { language: "en" } }) },
        "@logics_common": { useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: configOpen } }) },
        "@logics_main": { useLanguageSettings: () => ({
            currentSelectedPresetTabNumber: { data: "1" },
            currentSelectedYourLanguages: { data: { 1: { 1: slot("Japanese") } } },
            currentSelectedTargetLanguages: { data: { 1: { 1: slot("English"), 2: slot("German", false), 3: slot("French") } } },
        }) },
        "@store": { useStore_VrRoutes: () => ({ currentVrRoutes: { data } }) },
        "../../logics/common/languageNames.ts": { createLanguageNames: () => ({ name: (entry: { language: string }) => ({ language: entry.language, country: "" }) }) },
        "../../logics/common/vrPanelSend.ts": { sendToMain: async (...args: unknown[]) => { sent.push(args); } },
        "../../logics/routes/routeSwitches.ts": routeSwitches,
        "./VrLauncherIcons": { RoutesSvg: "routes-svg", StopSvg: "stop-svg" },
        "./VrWindow": { VrWindow: VrWindowStandIn },
    });
    const tree = runtime.render(VrRoutesWindow, { onOpen: (popup: unknown) => { opened.push(popup); }, onClose: () => {} });
    // The window's frame is a stand-in that draws its children; the rows are components of the file.
    const body = findIn(tree, node => node.type === VrWindowStandIn, "window").props.children;
    const rows = nodesIn(body).filter(node => typeof node.type === "function" && "id" in node.props)
        .map(node => ({ id: node.props.id as string, drawn: drawWith(runtime, node) }));
    const row = (id: string) => {
        const found = rows.find(candidate => candidate.id === id);
        assert.ok(found, id);
        const buttons = nodesIn(found.drawn).filter(node => node.type === "button");
        return { translate: buttons[0], output: buttons[1] };
    };
    const button = (label: string) => findIn(body, node => node.type === "button" && node.props["aria-label"] === label, label);
    return { tree, body, rows, row, button, sent, opened };
}

const press = (node: TreeNode) => (node.props.onClick as () => void)();

test("every route is a row under its input, sends first and receives second, and the pairs open the language window", async () => {
    const view = await routeWindow();
    assert.deepEqual(view.rows.map(row => row.id), routeSwitches.ROUTE_IDS);
    const sides = nodesIn(view.body).filter(node => node.type === "section").map(node => node.props["aria-label"]);
    assert.deepEqual(sides, ["vr_panel.routes.send", "vr_panel.routes.receive"]);
    const groups = nodesIn(view.body).filter(node => node.props.role === "group" && node.type === "div").map(node => node.props["aria-label"]);
    assert.deepEqual(groups, ["vr_panel.routes.presets", "vr_panel.routes.inputs.voice", "vr_panel.routes.inputs.chat",
        "vr_panel.routes.inputs.others_voice", "vr_panel.routes.inputs.others_chat"]);
    // The send side is yours to the recipients that are on; the receive side the first recipient's to yours.
    const pairs = nodesIn(view.body).filter(node => node.type === "button" && String(node.props["aria-label"]).startsWith("vr_panel.routes.pair_name"));
    assert.deepEqual(pairs.map(node => JSON.parse(String(node.props["aria-label"]).slice("vr_panel.routes.pair_name ".length))), [
        { side: "vr_panel.routes.send", from: "Japanese", to: "English · French" },
        { side: "vr_panel.routes.receive", from: "English", to: "Japanese" },
    ]);
    for (const pair of pairs) press(pair);
    assert.deepEqual(view.opened, ["language", "language"]);
    // A recognized route names its step in its accessible name.
    assert.equal(view.row("others_chat_caption").output.props["aria-label"], `vr_panel.routes.path_recognized ${JSON.stringify({
        input: "vr_panel.routes.inputs.others_chat", step: "vr_panel.routes.steps.others_chat", output: "vr_panel.routes.outputs.caption" })}`);
});

test("a route's switch and its translation ask the main window, and a route that cannot be on says why", async () => {
    const view = await routeWindow({ routes: { ...routeSwitches.INITIAL_VR_ROUTES.routes,
        voice_chatbox: { on: true, translate: false, pending: false, block: null },
        voice_tts: { ...off, block: "asr_models" },
        chat_tts: { ...off, pending: true } } });
    const chatbox = view.row("voice_chatbox");
    assert.deepEqual([chatbox.output.props["aria-pressed"], chatbox.translate.props["aria-pressed"], chatbox.translate.props["aria-disabled"]], [true, false, undefined]);
    press(chatbox.output);
    press(chatbox.translate);
    assert.deepEqual(view.sent, [
        ["vr-panel-route", { route: "voice_chatbox", part: "on", value: false }],
        ["vr-panel-route", { route: "voice_chatbox", part: "translate", value: true }],
    ]);
    // A route that is off chooses its translation once it is on.
    const rvc = view.row("voice_rvc");
    assert.equal(rvc.translate.props["aria-disabled"], true);
    press(rvc.translate);
    // Blocked, changing and unavailable routes cannot be pressed, and say why.
    const blocked = view.row("voice_tts"), pending = view.row("chat_tts"), unavailable = view.row("others_voice_tts");
    assert.deepEqual([blocked.output.props["aria-disabled"], blocked.output.props["aria-description"]], [true, "vr_panel.switch_blocked.state"]);
    assert.deepEqual([pending.output.props["aria-busy"], pending.output.props["aria-description"]], [true, "vr_panel.settings.changing_short"]);
    assert.deepEqual([unavailable.output.props["aria-disabled"], unavailable.output.props["aria-description"]], [true, "vr_panel.routes.unavailable"]);
    for (const row of [blocked, pending, unavailable]) press(row.output);
    assert.equal(view.sent.length, 2);
});

// "Stop all" is never locked; the presets and the routes wait while the settings page pauses the
// main features. The preset the routes are as is marked. The presets are named for the routes they
// turn, apart from the usage presets, which only choose what is shown (#1077, decision 6 (b)).
test("stop all always works, and the presets mark the one in use and wait while the settings are open", async () => {
    const view = await routeWindow({ preset: "voice_changer", running: true }, { configOpen: true });
    const stop = view.button("vr_panel.routes.stop_all");
    press(stop);
    const presets = findIn(view.body, node => node.props["aria-label"] === "vr_panel.routes.presets", "presets").props.children as TreeNode[];
    assert.deepEqual(presets.map(node => [node.props.children, node.props["aria-pressed"]]), routeSwitches.ROUTE_PRESET_IDS.map(id =>
        [`vr_panel.routes.preset_names.${id}`, id === "voice_changer"]));
    for (const preset of presets) press(preset);
    press(view.row("voice_chatbox").output);
    assert.deepEqual(view.sent, [["vr-panel-route", { stop_all: true }]]);
    assert.ok(nodesIn(view.body).some(node => node.props.role === "status" && node.props.children === "vr_panel.locked_by_config_page"));
    // Nothing running: the stop is drawn at half strength and still pressed.
    const idle = await routeWindow();
    const idleStop = idle.button("vr_panel.routes.stop_all");
    assert.match(String(idleStop.props.className), /is_idle/);
    press(idleStop);
    assert.deepEqual(idle.sent, [["vr-panel-route", { stop_all: true }]]);
});

// #1837: under what the user receives, the volumes of text to speech and of the voice changer, each
// small, medium or large, the one in use pressed. A press asks the main window (vr-panel-route),
// which sends the setting; a volume starts nothing, so it is not locked while the settings are open.
test("the volumes of text to speech and the voice changer are pressed at their steps, also while the settings are open", async () => {
    const view = await routeWindow({ volumes: { tts: 200, rvc: 100 } }, { configOpen: true });
    const element = nodesIn(view.body).find(node => typeof node.type === "function" && "volumes" in node.props);
    assert.ok(element, "the volumes are drawn");
    assert.deepEqual(element.props.volumes, { tts: 200, rvc: 100 });
    const drawn = drawWith(hooks(), element);
    assert.equal(drawn.props["aria-label"], "vr_panel.routes.volume.title");
    const groups = nodesIn(drawn).filter(node => node.props?.role === "group");
    assert.deepEqual(groups.map(node => [node.props["data-volume"], node.props["aria-label"]]), [
        ["tts", `vr_panel.routes.volume.name ${JSON.stringify({ output: "vr_panel.routes.volume.outputs.tts" })}`],
        ["rvc", `vr_panel.routes.volume.name ${JSON.stringify({ output: "vr_panel.routes.volume.outputs.rvc" })}`],
    ]);
    const steps = groups.map(group => nodesIn(group).filter(node => node.type === "button"));
    assert.deepEqual(steps.map(buttons => buttons.map(button => [button.props.children, button.props["aria-pressed"], button.props["aria-disabled"]])), [
        [["vr_panel.routes.volume.levels.small", false, undefined], ["vr_panel.routes.volume.levels.medium", false, undefined], ["vr_panel.routes.volume.levels.large", true, undefined]],
        [["vr_panel.routes.volume.levels.small", false, undefined], ["vr_panel.routes.volume.levels.medium", true, undefined], ["vr_panel.routes.volume.levels.large", false, undefined]],
    ]);
    press(steps[0][0]);
    press(steps[1][2]);
    assert.deepEqual(view.sent, [["vr-panel-route", { volume: "tts", value: 50 }], ["vr-panel-route", { volume: "rvc", value: 200 }]]);
});
