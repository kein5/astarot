import assert from "node:assert/strict";
import { test, vi } from "vitest";
import i18next from "i18next";
import { parsePortInput, PORT_INPUT_LIMITS } from "./networkPortInput.ts";
import { rvcBlockChoiceId, rvcBlockChoices } from "./rvcBlockChoices.ts";
import { buildObsBrowserSourceUrl, buildWebsocketUrl } from "./obsBrowserSourceUrl.ts";
import { hooks, kitStandIns, loadModule, find, findIn, componentName, componentOf, nodesIn, unchecked } from "../test/hookHarness.ts";
import type { TreeNode } from "../test/hookHarness.ts";
import { loadBridgeRoutes, settingAtom } from "../test/bridgeHarness.ts";
import { localeAt, readLocale, textAt } from "../test/locales.ts";
import type { SaveButtonLogicOptions } from "./config_page_setter/useSettingsLogics.ts";
import type { SettingsDraftOptions } from "../voice/useSettingsDraft.tsx";
import type { EntryProps } from "../../views/app/config_page/setting_section/setting_box/_components/_atoms/_entry/_Entry.tsx";
import type { EntryWithSaveButtonProps } from "../../views/app/config_page/setting_section/setting_box/_components/entry_with_save_button/EntryWithSaveButton.tsx";
import * as fieldChecks from "./fieldChecks.ts";
import { rebaseDraft } from "../voice/draftRebase.ts";
import { INLINE } from "../errors/inlineSave.ts";
import type { WriteOptions } from "../common/ipcClient.ts";


test("port drafts accept only digits in range and serialize as integers", () => {
    for (const [value, expected] of [[0, null], [1, 1], [65535, 65535], [65536, null], [-1, null],
        [true, null], [1.5, null], ["80", 80], ["8x", null], ["1.0", null], ["1e2", null],
        ["-1", null], ["+1", null], ["", null], [" 80", null], ["８０", null]]) {
        assert.equal(parsePortInput(value), expected, String(value));
    }
    assert.deepEqual(PORT_INPUT_LIMITS, { min: 1, max: 65535, step: 1 });
});

const obsNumeric = [
    ["MaxMessages", "max_messages", 1, 50], ["DisplayDuration", "display_duration", 1, 120],
    ["FadeoutDuration", "fadeout_duration", 0, 120], ["FontSize", "font_size", 10, 200],
    ["FontOutlineThickness", "font_outline_thickness", 0, 20],
] satisfies [string, string, number, number][];
const box = "../../views/app/config_page/setting_section/setting_box/";
interface HarnessOptions {
    host?: string;
    // The pair's form as the app makes it (useSettingsDraft.tsx), not the minimal one below.
    realDraft?: boolean;
    // The pair's setting while the core saves it, and the core's answer to the pair's save.
    tlsState?: string;
    tlsAnswer?: (value: unknown) => Promise<unknown>;
    // The core's answer to making a new connection key.
    tokenAnswer?: unknown;
}
async function settingsHarness({ host = "127.0.0.1", realDraft = false, tlsState = "ok", tlsAnswer, tokenAnswer = { ok: true, endpoint: "/run/regenerate_websocket_auth_token", status: 200, result: "new-token" } }: HarnessOptions = {}) {
    const runtime = hooks(), drafts: unknown[] = [], sent: [string, unknown, unknown?][] = [], copied: string[] = [],
        ipc: [string, unknown][] = [], notices: string[] = [], dialogs: boolean[] = [], tlsWrites: unknown[] = [];
    let saveOptions: SaveButtonLogicOptions | undefined, draftOptions: SettingsDraftOptions<unknown> | undefined;
    const advanced: Record<string, unknown> = {};
    for (const name of ["OscPort", "WebsocketPort", "ObsBrowserSourcePort", "RvcBlockMs", ...obsNumeric.map(([name]) => `ObsBrowserSource${name}`)]) {
        advanced[`current${name}`] = { state: "ok", data: 2231 };
        advanced[`set${name}`] = (value: unknown, write?: unknown) => sent.push(write === undefined ? [name, value] : [name, value, write]);
    }
    // The fields whose value is text: where OSC goes, and the OBS page's two colors.
    for (const [name, data] of [["OscIpAddress", "127.0.0.1"], ["ObsBrowserSourceFontColor", "#FFFFFF"], ["ObsBrowserSourceFontOutlineColor", "#000000"]]) {
        advanced[`current${name}`] = { state: "ok", data };
        advanced[`set${name}`] = (value: unknown, write?: unknown) => sent.push(write === undefined ? [name, value] : [name, value, write]);
    }
    Object.assign(advanced, {
        currentWebsocketHost: { state: "ok", data: host }, currentWebsocketAuthToken: { data: "test+token&あ" },
        setWebsocketHost: (value: unknown, write?: unknown) => sent.push(["WebsocketHost", value, write]),
        currentEnableObsBrowserSource: { state: "ok", data: true },
        currentWebsocketTls: { state: tlsState, data: { cert_file: "C:/certs/vox.pem", key_file: "C:/certs/vox-key.pem" } },
        setWebsocketTls: async (value: unknown, write?: unknown) => {
            sent.push(["WebsocketTls", value]);
            tlsWrites.push(write);
            return tlsAnswer ? tlsAnswer(value) : { status: 200, result: value };
        },
    });
    // A minimal draft: the saved pair, edited in place, submitted through the given write. Its edits go
    // through the draft's own updater (ifDrafted, #1655 ★4).
    const draftModule = await loadModule<typeof import("../voice/useSettingsDraft.tsx")>(new URL("../voice/useSettingsDraft.tsx", import.meta.url), runtime, { "./draftRebase": { rebaseDraft } });
    const minimalDraft = { ifDrafted: draftModule.ifDrafted, useSettingsDraft: (saved: Record<string, unknown>, _error: unknown, _updateError: unknown, options: SettingsDraftOptions<unknown>) => {
        draftOptions = options;
        const draft = { ...saved };
        return { draft, dirty: true, saving: false, failure: null, navigationDialog: null,
            setDraft: (update: (draft: Record<string, unknown>) => Record<string, unknown>) => Object.assign(draft, update(draft)),
            submit: (write: (draft: Record<string, unknown>) => unknown) => write(draft) };
    } };
    const settingsDraft = realDraft ? draftModule : minimalDraft;
    const module = await loadModule<typeof import("../../views/app/config_page/setting_section/setting_box/advanced_settings/AdvancedSettings.tsx")>(new URL(box + "advanced_settings/AdvancedSettings.tsx", import.meta.url), runtime, {
        "./DirectVoiceSettings": { DirectVoiceSettings: () => null },
        "../shared_items/SharedItems": { AutoExportMessageLogsContainer: () => null },
        "../_components/description/Description": { Description: () => null },
        "../_components/telemetry/TelemetryContents": { TelemetryContents: () => null },
        "./GpuCheck.tsx": { GpuCheck: () => null },
        "../../../../../../logics/configs/obsBrowserSourceUrl": { buildObsBrowserSourceUrl, buildWebsocketUrl },
        "../../../../../../logics/configs/logDestination": {},
        "../../../../../../logics/configs/networkPortInput": { parsePortInput, PORT_INPUT_LIMITS },
        "../../../../../../logics/configs/fieldChecks.ts": fieldChecks,
        "../../../../../../logics/configs/rvcBlockChoices": { rvcBlockChoiceId, rvcBlockChoices },
        "../../../../../../logics/voice/useSettingsDraft": settingsDraft,
        "../../../../../../logics/configs/telemetryToggle": { toggleTelemetryOrAnswer: () => {}, shownTelemetry: (value: unknown) => value, telemetryUnanswered: () => false },
        "../../../../../../logics/common/useConsentDialog": { useConsentDialog: (open: boolean) => {
            dialogs.push(open);
            return { dialog: { current: null }, close: () => {} };
        } },
        "../../../../../../logics/common/ipcClient.ts": { requestCommand: async (endpoint: string, data?: unknown) => {
            ipc.push([endpoint, data]);
            return tokenAnswer;
        } },
        "@logics_common": {
            useCopyToClipboard: () => ({ copyToClipboard: (url: string) => copied.push(url) }),
            useNotificationStatus: () => ({ showNotification_Success: (text: string) => notices.push(text) }),
        },
        "@logics_configs": {
            useAdvancedSettings: () => advanced,
            useSaveButtonLogic: (options: SaveButtonLogicOptions) => {
                saveOptions = options;
                return { variable: options.variable, onChangeFunction: (value: unknown) => drafts.push(value), saveFunction: () => {} };
            },
        },
        "../_templates/Templates": { EntryWithSaveButtonContainer: () => null, ColorEntryWithSaveButtonContainer: () => null,
            ActionButtonContainer: () => null, DropdownMenuContainer: "DropdownMenuContainer" },
        "../_components": { SectionLabelComponent: () => null },
        "../_components/_atoms/_entry/_Entry": { _Entry: () => null },
        "../_components/path_field/PathField": { PathPickButton: "path-pick" },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
    });
    const root = runtime.render(module.AdvancedSettings);
    // The containers the page draws are components without props that draw one element.
    const child = (tree: unknown, name: string) => componentOf(findIn(tree, node => componentName(node) === name));
    const ws = runtime.render(child(root, "WebsocketContainer"));
    const obs = runtime.render(child(root, "ObsBrowserSourceContainer"));
    // The options are there once the page has drawn the field that gives them.
    return { runtime, drafts, sent, copied, ipc, notices, dialogs, tlsWrites, get saveOptions() { assert.ok(saveOptions); return saveOptions; },
        get draftOptions() { assert.ok(draftOptions); return draftOptions; }, root, rvcBlockComponent: module.RvcBlockMsContainer,
        components: [module.OscPortContainer, child(ws, "WebsocketPortContainer"), child(obs, "ObsBrowserSourcePortContainer")],
        oscAddressComponent: module.OscIpAddressContainer,
        hostComponent: child(ws, "WebsocketHostContainer"),
        colorComponents: [child(obs, "ObsBrowserSourceFontColorContainer"), child(obs, "ObsBrowserSourceFontOutlineColorContainer")],
        urlComponent: child(ws, "WebsocketUrlContainer"),
        obsUrlComponent: child(obs, "ObsBrowserSourceUrlContainer"),
        tlsComponent: child(ws, "WebsocketTlsContainer"),
        tokenComponent: child(ws, "WebsocketTokenContainer"),
        numericComponents: obsNumeric.map(([name]) => child(obs, `ObsBrowserSource${name}Container`)),
    };
}

test("all three production port fields enforce range and send numeric IPC values", async () => {
    const s = await settingsHarness();
    for (const component of s.components) {
        const row = s.runtime.render(component);
        assert.equal(row.props.type, "number");
        for (const key of ["min", "max", "step"] as const) assert.equal(row.props[key], PORT_INPUT_LIMITS[key]);
        s.drafts.length = 0;
        for (const value of ["0", "65536", "-1", "1.5", "1e2", "8x"]) row.props.onChangeFunction(value);
        assert.deepEqual(s.drafts, []);
        for (const value of ["", "1", "65535"]) row.props.onChangeFunction(value);
        assert.deepEqual(s.drafts, ["", "1", "65535"]);
        // The port's own write hands its policy on to the setter (#1328).
        s.saveOptions.setFunction("80", { errorPolicy: "inline" });
        assert.deepEqual(s.sent.at(-1)?.slice(1), [80, { errorPolicy: "inline" }]);
        s.saveOptions.setFunction("", { errorPolicy: "inline" });
        assert.equal(s.sent.at(-1)?.[1], null); // backend returns existing localized invalid-port error
    }
});

test("the RVC block length is Automatic or 20 to 200 ms in steps of 20 under Advanced (#531)", async () => {
    const s = await settingsHarness();
    assert.ok(find(s.root, node => node.type === s.rvcBlockComponent), "the Advanced page shows it");
    const row = s.runtime.render(s.rvcBlockComponent);
    assert.equal(row.type, "DropdownMenuContainer");
    assert.equal(row.props.setting_id, "rvc_block_ms");
    // Automatic (0) first, then every length the backend accepts, in order.
    assert.deepEqual(Object.keys(row.props.list), ["0", "20", "40", "60", "80", "100", "120", "140", "160", "180", "200"]);
    assert.equal(row.props.list["0"], "config_page.advanced_settings.rvc_block_ms.automatic");
    // A saved value the backend would not keep shows as Automatic, as the backend loads it.
    assert.equal(row.props.selected_id, "0");
    row.props.selectFunction({ dropdown_id: "rvc_block_ms", selected_id: "60" });
    assert.deepEqual(s.sent.at(-1), ["RvcBlockMs", 60]);
    row.props.selectFunction({ dropdown_id: "rvc_block_ms", selected_id: "0" });
    assert.deepEqual(s.sent.at(-1), ["RvcBlockMs", 0]);
    for (const language of ["en", "ja"]) {
        const strings = readLocale(language);
        const key = (name: string) => textAt(strings, `config_page.advanced_settings.rvc_block_ms.${name}`);
        assert.ok(key("desc").includes(key("automatic")), `${language}: the description says what Automatic does`);
        assert.equal(key("length"), "{{ms}} ms", language);
        assert.equal(typeof localeAt(strings, "backend_errors.VALIDATION_RVC_BLOCK_MS"), "string", language);
    }
});

test("the block choices keep a saved length and show anything else as Automatic", () => {
    const list = rvcBlockChoices("Automatic", ms => `${ms} ms`);
    assert.equal(list["0"], "Automatic");
    assert.equal(list["120"], "120 ms");
    for (const [saved, shown] of [[0, "0"], [40, "40"], [200, "200"], [30, "0"], [220, "0"], ["40", "0"], [null, "0"], [undefined, "0"]] as const) {
        assert.equal(rvcBlockChoiceId(saved), shown, String(saved));
    }
});

test("native number input receives min, max and step through the shared components", async () => {
    const runtime = hooks();
    runtime.api.useImperativeHandle = () => {};
    const { _Entry } = await loadModule<typeof import("../../views/app/config_page/setting_section/setting_box/_components/_atoms/_entry/_Entry.tsx")>(new URL(box + "_components/_atoms/_entry/_Entry.tsx", import.meta.url), runtime);
    const { EntryWithSaveButton } = await loadModule<typeof import("../../views/app/config_page/setting_section/setting_box/_components/entry_with_save_button/EntryWithSaveButton.tsx")>(new URL(box + "_components/entry_with_save_button/EntryWithSaveButton.tsx", import.meta.url), runtime,
        { "../_atoms/_entry/_Entry": { _Entry }, "../field_problem/FieldProblem": { FieldProblem: "field-problem" } });
    // Test data: only the props the number input reads, without a save.
    const wrapper = runtime.render(EntryWithSaveButton, unchecked<EntryWithSaveButtonProps>({ type: "number", variable: 2231, ...PORT_INPUT_LIMITS }));
    const entry = findIn(wrapper, node => node.type === _Entry);
    const tree = runtime.render(_Entry, unchecked<EntryProps>(entry.props));
    const input = findIn(tree, node => node.type === "input");
    for (const key of ["min", "max", "step"] as const) assert.equal(input.props[key], PORT_INPUT_LIMITS[key]);
});

test("WebSocket copy uses the exact token returned by the backend and masks only the display", async () => {
    const s = await settingsHarness();
    const row = s.runtime.render(s.urlComponent);
    row.props.onclickFunction();
    assert.equal(new URL(s.copied[0]).searchParams.get("token"), "test+token&あ");
    assert.ok(!JSON.stringify(row.props).includes("test+token"));
});

test("a LAN host copies encrypted URLs for WebSocket and OBS", async () => {
    const s = await settingsHarness({ host: "192.168.1.20" });
    s.runtime.render(s.urlComponent).props.onclickFunction();
    s.runtime.render(s.obsUrlComponent).props.children[0].props.onclickFunction();
    assert.ok(s.copied[0].startsWith("wss://192.168.1.20:2231/?token="), s.copied[0]);
    assert.ok(s.copied[1].startsWith("https://192.168.1.20:"), s.copied[1]);
});

test("the certificate and key are saved together as one pair", async () => {
    const s = await settingsHarness();
    const rows = s.runtime.render(s.tlsComponent).props.children.filter(Boolean);
    const [cert, key] = rows.filter((row: TreeNode) => row.props?.setting_id?.startsWith("websocket_tls_"));
    assert.deepEqual([cert.props.variable, key.props.variable], ["C:/certs/vox.pem", "C:/certs/vox-key.pem"]);
    cert.props.onChangeFunction("D:/new.pem");
    await key.props.saveFunction();
    assert.deepEqual(s.sent.at(-1), ["WebsocketTls", { cert_file: "D:/new.pem", key_file: "C:/certs/vox-key.pem" }]);
    // #1111, decided 3: the pair saves by itself as one, when focus leaves both fields and their
    // pickers (#1231). The pair's rows tell focus moving inside the pair from focus leaving it; a
    // field's own blur saves nothing by itself.
    const other = {}, outside = {};
    const pair = s.runtime.render(s.tlsComponent);
    pair.props.ref({ contains: (target: unknown) => target === other });
    const sentBefore = s.sent.length;
    assert.equal(await cert.props.leaveFunction({ relatedTarget: outside }), undefined);
    assert.equal(s.sent.length, sentBefore, "a field's blur is the pair's to judge");
    await pair.props.onBlur({ relatedTarget: other });
    assert.equal(s.sent.length, sentBefore, "focus moving inside the pair saves nothing");
    await pair.props.onBlur({ relatedTarget: outside });
    assert.equal(s.sent.length, sentBefore + 1, "focus leaving the pair saves it");
    // One path without the other is said under the pair and not sent.
    cert.props.onChangeFunction("");
    await key.props.saveFunction();
    assert.equal(s.sent.length, sentBefore + 1);
    const refused = s.runtime.render(s.tlsComponent).props.children.filter(Boolean)
        .find((row: TreeNode) => row.props?.setting_id === "websocket_tls_key_file");
    assert.equal(refused.props.error, "config_page.advanced_settings.websocket_tls_errors.one_side");
    // Beside each field, the button that picks a file: a PEM file of any name, so every file shows.
    // A picked path is an edit as a typed one is, and a picker that cannot open is said under the pair.
    const drawn = s.runtime.render(s.tlsComponent).props.children.filter(Boolean);
    const pickers = drawn.map((row: TreeNode) => row.props.trailing);
    assert.deepEqual(pickers.map((picker: TreeNode) => [picker.type, picker.props.pick, picker.props.label, picker.props.disabled]), [
        ["path-pick", { kind: "file" }, "config_page.advanced_settings.websocket_tls_cert_file.label", false],
        ["path-pick", { kind: "file" }, "config_page.advanced_settings.websocket_tls_key_file.label", false]]);
    // The picked path goes into the drawn pair's draft, which the key's Enter saves.
    pickers[0].props.onPicked("E:/picked.pem");
    await drawn.find((row: TreeNode) => row.props?.setting_id === "websocket_tls_key_file").props.saveFunction();
    assert.deepEqual(s.sent.at(-1), ["WebsocketTls", { cert_file: "E:/picked.pem", key_file: "C:/certs/vox-key.pem" }]);
    const keyRow = () => s.runtime.render(s.tlsComponent).props.children.filter(Boolean)
        .find((row: TreeNode) => row.props?.setting_id === "websocket_tls_key_file");
    assert.equal(keyRow().props.error, null, "a picked path clears what was said");
    pickers[1].props.onUnavailable("file_picker_unavailable");
    assert.equal(keyRow().props.error, "path_picker.file_picker_unavailable");
});

// #1111: each field checks a value before it is sent and says what is wrong in its own words; a
// value it may save gets none. The rules are fieldChecks.ts's; here, which rule and which words each
// field of the page uses.
test("each address, port, number and color field says what is wrong with a value before it is sent", async () => {
    const s = await settingsHarness();
    const checked = (component: () => unknown, values: string[]) => {
        s.runtime.render(component);
        const { validate } = s.saveOptions;
        assert.ok(validate);
        return values.map(value => validate(value));
    };
    const words: string[] = [];
    const refusedWith = (key: string) => { words.push(key); return key; };
    const osc = refusedWith("config_page.advanced_settings.osc_ip_address.errors.invalid");
    assert.deepEqual(checked(s.oscAddressComponent, ["127.0.0.1", "fe80::1%eth0", "192.168.0.300", " 127.0.0.1", ""]), [null, null, osc, osc, osc]);
    const host = refusedWith("config_page.advanced_settings.websocket_host.errors.invalid");
    assert.deepEqual(checked(s.hostComponent, ["192.168.1.20", "0.0.0.0", "::1", "localhost"]), [null, host, host, host]);
    for (const [index, code] of ["VALIDATION_OSC_PORT_INVALID", "WEBSOCKET_PORT_INVALID", "OBS_BROWSER_SOURCE_PORT_INVALID"].entries()) {
        const key = refusedWith(`backend_errors.${code}`);
        assert.deepEqual(checked(s.components[index], ["1", " 65535 ", "0", "65536", "80.5", ""]), [null, null, key, key, key, key], code);
    }
    for (const [index, [name, suffix, min, max]] of obsNumeric.entries()) {
        const key = refusedWith(`backend_errors.OBS_BROWSER_SOURCE_${suffix.toUpperCase()}_INVALID`);
        assert.deepEqual(checked(s.numericComponents[index], [String(min), String(max), String(min - 1), String(max + 1), "1.5"]),
            [null, null, key, key, key], name);
    }
    for (const [index, code] of ["OBS_BROWSER_SOURCE_FONT_COLOR_INVALID", "OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR_INVALID"].entries()) {
        const key = refusedWith(`backend_errors.${code}`);
        assert.deepEqual(checked(s.colorComponents[index], ["#a1B2c3", " #FFFFFF ", "#12345", "red", "#1234567"]), [null, null, key, key, key], code);
    }
    // The color rows show the saved color, and the address rows the saved address.
    assert.deepEqual([...s.colorComponents, s.oscAddressComponent, s.hostComponent].map(component => s.runtime.render(component).props.variable),
        ["#FFFFFF", "#000000", "127.0.0.1", "127.0.0.1"]);
    for (const language of ["en", "ja"]) {
        const strings = readLocale(language);
        for (const key of words) assert.equal(typeof localeAt(strings, key), "string", `${language}: ${key}`);
    }
});

// The pair's form as the app makes it (useSettingsDraft.tsx): nothing to save until it is edited,
// one save at a time while the fields wait, a refusal said under the pair, and Escape puts the
// saved pair back.
test("the certificate and key pair waits for its save, says a refusal under the pair, and can be put back", async () => {
    const answers: ((value: unknown) => void)[] = [];
    const s = await settingsHarness({ realDraft: true, tlsAnswer: () => new Promise(resolve => answers.push(resolve)) });
    const pair = () => s.runtime.render(s.tlsComponent);
    const row = (name: string) => findIn(pair(), node => node.props?.setting_id === `websocket_tls_${name}`, name).props;
    const outside = {};
    const saved = { cert_file: "C:/certs/vox.pem", key_file: "C:/certs/vox-key.pem" };
    assert.deepEqual([row("cert_file").variable, row("key_file").variable], [saved.cert_file, saved.key_file], "the saved pair from the first drawing");
    // Nothing edited: neither Enter nor focus leaving the pair sends it.
    await row("key_file").saveFunction();
    await pair().props.onBlur({ relatedTarget: outside });
    assert.deepEqual(s.sent, []);
    row("cert_file").onChangeFunction("D:/new.pem");
    const saving = row("key_file").saveFunction();
    // Sent once, quietly: its refusal is said under the pair, not as a notice too (#1328).
    // Inline, with the save's wait for its answer (#1327).
    assert.deepEqual([s.sent, s.tlsWrites.map(write => ({ ...unchecked<WriteOptions>(write), late: undefined }))],
        [[["WebsocketTls", { ...saved, cert_file: "D:/new.pem" }]], [{ ...INLINE, late: undefined }]]);
    assert.equal(unchecked<WriteOptions>(s.tlsWrites[0]).late?.afterMs, 5000);
    // While it waits, both fields and their pickers wait, and neither Enter nor leaving sends again.
    assert.deepEqual(["cert_file", "key_file"].map(name => [row(name).state, row(name).trailing.props.disabled]), [["pending", true], ["pending", true]]);
    await row("key_file").saveFunction();
    await pair().props.onBlur({ relatedTarget: outside });
    assert.equal(s.sent.length, 1);
    answers[0]({ status: 400, result: { error_code: "WEBSOCKET_TLS_INVALID", data: saved } });
    await saving;
    // Refused: the core's words for its code under the pair, and the typed pair stays to be fixed.
    const refusal = row("key_file").error;
    assert.ok(Array.isArray(refusal) && refusal.includes("backend_errors.WEBSOCKET_TLS_INVALID"), JSON.stringify(refusal));
    assert.deepEqual([row("cert_file").variable, row("cert_file").state, row("cert_file").error], ["D:/new.pem", "ok", undefined]);
    // Escape in a field puts the saved pair back, and the refusal is no longer said.
    row("cert_file").onRevert();
    assert.deepEqual([row("cert_file").variable, row("key_file").error], [saved.cert_file, null]);
    await pair().props.onBlur({ relatedTarget: outside });
    assert.equal(s.sent.length, 1, "the pair put back has nothing to save");
});

test("the certificate and key wait while the setting itself is being saved", async () => {
    const s = await settingsHarness({ realDraft: true, tlsState: "pending" });
    const pair = () => s.runtime.render(s.tlsComponent);
    const row = (name: string) => findIn(pair(), node => node.props?.setting_id === `websocket_tls_${name}`, name).props;
    assert.deepEqual(["cert_file", "key_file"].map(name => [row(name).state, row(name).trailing.props.disabled]), [["pending", true], ["pending", true]]);
    row("cert_file").onChangeFunction("D:/new.pem");
    await pair().props.onBlur({ relatedTarget: {} });
    assert.deepEqual(s.sent, [], "focus leaving the pair sends nothing while the setting is being saved");
});

test("a new connection key the core did not make is not said as made", async () => {
    // Refused (the receive routes say why), or no answer at all.
    for (const tokenAnswer of [{ ok: false, reason: "refused", endpoint: "/run/regenerate_websocket_auth_token", status: 500, result: {} }, { ok: false, reason: "not_sent" }]) {
        const s = await settingsHarness({ tokenAnswer });
        s.runtime.render(s.tokenComponent).props.children[0].props.onclickFunction();
        const dialog = find(s.runtime.render(s.tokenComponent), node => node.type === kitStandIns.Dialog);
        assert.ok(dialog);
        const [, make] = nodesIn(findIn(dialog, node => node.type === kitStandIns.DialogFooter)).filter(node => node.type === kitStandIns.Button);
        await make.props.onClick();
        assert.deepEqual([s.ipc, s.notices], [[["/run/regenerate_websocket_auth_token", undefined]], []], JSON.stringify(tokenAnswer));
        assert.equal(s.runtime.render(s.tokenComponent).props.children[1], false, "the question closes all the same");
    }
});

test("a new connection key is made only after the question is answered", async () => {
    const s = await settingsHarness();
    let tree = s.runtime.render(s.tokenComponent);
    const [button] = tree.props.children;
    assert.equal(tree.props.children[1], false); // No dialog yet.
    button.props.onclickFunction();
    assert.deepEqual(s.ipc, []);
    tree = s.runtime.render(s.tokenComponent);
    // The kit's Dialog (D-23), named by its title alone, as before (D-43).
    const dialog = find(tree, node => node.type === kitStandIns.Dialog);
    assert.ok(dialog && s.dialogs.at(-1) === true);
    assert.deepEqual([dialog.props.open, "aria-describedby" in dialog.props, dialog.props["aria-describedby"]], [true, true, undefined]);
    assert.equal(findIn(dialog, node => node.type === kitStandIns.DialogTitle).props.children, "config_page.advanced_settings.websocket_token.confirm_title");
    // What stops working, under the title in the header.
    assert.deepEqual(nodesIn(findIn(dialog, node => node.type === kitStandIns.DialogHeader)).filter(node => node.type === "p").map(node => node.props.children),
        ["config_page.advanced_settings.websocket_token.confirm_body"]);
    // Cancel, then making the key, both plain as before, in the kit's footer (D-24).
    const footerButtons = (node: TreeNode) => nodesIn(findIn(node, child => child.type === kitStandIns.DialogFooter)).filter(child => child.type === kitStandIns.Button);
    const [cancel, make] = footerButtons(dialog);
    assert.deepEqual([cancel.props.children, cancel.props.tone, make.props.children, make.props.tone],
        ["config_page.advanced_settings.websocket_token.confirm_cancel", undefined, "config_page.advanced_settings.websocket_token.confirm_ok", undefined]);
    assert.equal(cancel.props.autoFocus, true); // The safe choice has the focus.
    // Inside the forms' container (the words) and the shared host, which takes no room of its own.
    assert.deepEqual(String(tree.props.children[1].props.className).split(" ").sort(), ["container", "host"]);
    cancel.props.onClick();
    assert.deepEqual(s.ipc, []);
    assert.equal(s.runtime.render(s.tokenComponent).props.children[1], false);

    s.runtime.render(s.tokenComponent).props.children[0].props.onclickFunction();
    const again = find(s.runtime.render(s.tokenComponent), node => node.type === kitStandIns.Dialog);
    assert.ok(again);
    await footerButtons(again)[1].props.onClick();
    assert.deepEqual(s.ipc, [["/run/regenerate_websocket_auth_token", undefined]]);
    assert.deepEqual(s.notices, ["config_page.advanced_settings.websocket_token.done"]);
});

for (const language of ["en", "ja"]) {
    const translation = readLocale(language);
    for (const [endpoint, code, field, previous] of [
        ["osc_port", "VALIDATION_OSC_PORT_INVALID", "OscPort", 9000],
        ["websocket_port", "WEBSOCKET_PORT_INVALID", "WebsocketPort", 2231],
        ["obs_browser_source_port", "OBS_BROWSER_SOURCE_PORT_INVALID", "ObsBrowserSourcePort", 2232],
        ["websocket_host", "VALIDATION_INVALID_IP", "WebsocketHost", "127.0.0.1"],
        ["websocket_host", "WEBSOCKET_HOST_NEEDS_TLS", "WebsocketHost", "127.0.0.1"],
        ["websocket_host", "WEBSOCKET_HOST_RESET_WITHOUT_TLS", "WebsocketHost", "127.0.0.1"],
        ["websocket_tls", "WEBSOCKET_HOST_NEEDS_TLS", "WebsocketTls", { cert_file: "a.pem", key_file: "b.pem" }],
        ["websocket_tls", "WEBSOCKET_TLS_INVALID", "WebsocketTls", { cert_file: "", key_file: "" }],
    ] satisfies [string, string, string, unknown][]) {
        test(`${language}: ${code} restores the setting and shows localized guidance`, async () => {
            vi.spyOn(console, "error").mockImplementation(() => {});
            const i18n = i18next.createInstance();
            await i18n.init({ lng: language, resources: { [language]: { translation } } });
            const s = await loadBridgeRoutes(undefined, i18n);
            // The registry keeps each setting's atom, which the setting's hook writes.
            const atom = settingAtom(s.stores.dynamicStoreAtoms, `Atom_${field}`);
            s.runtime.store.set(atom, { state: "pending", data: previous });
            s.receiveRoutes({ endpoint: `/set/data/${endpoint}`, status: 400,
                result: { error_code: code, data: previous } });
            assert.deepEqual(s.runtime.store.get(atom), { state: "ok", data: previous });
            const text = i18n.t(`backend_errors.${code}`);
            assert.ok(i18n.exists(`backend_errors.${code}`));
            assert.equal(s.notices[0].key, text);
            if (endpoint.endsWith("_port")) assert.match(text, /65535/);
        });
    }
    test(`${language}: WebSocket host label states IPv4`, () => {
        assert.match(textAt(translation, "config_page.advanced_settings.websocket_host.label"), /IPv4/);
    });
}

for (const [index, [name, suffix, min, max]] of obsNumeric.entries()) test(`OBS ${name} exposes its bounds and preserves invalid drafts for validation`, async () => {
    const s = await settingsHarness();
    const row = s.runtime.render(s.numericComponents[index]);
    assert.deepEqual([row.props.min, row.props.max, row.props.step], [min, max, 1]);
    for (const value of ["-1", "1.5", String(max + 1), ""]) row.props.onChangeFunction(value);
    assert.deepEqual(s.drafts, ["-1", "1.5", String(max + 1), ""]);
    for (const lang of ["en", "ja"]) {
        const strings = readLocale(lang);
        const description = textAt(strings, `config_page.advanced_settings.obs_browser_source_${suffix}.desc`);
        assert.ok(description.includes(String(min)) && description.includes(String(max)));
    }
});
