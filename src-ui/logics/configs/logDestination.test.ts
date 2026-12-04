import assert from "node:assert/strict";
import { test, vi } from "vitest";
import i18next from "i18next";
import { findIn, hooks, kitStandIns, loadModule, nodesIn } from "../test/hookHarness.ts";
import { requestClock } from "../test/featureAnswers.ts";
import type { WriteOptions } from "../common/ipcClient.ts";
import { localeAt, readLocale } from "../test/locales.ts";
import { createInitializationValidators } from "../common/initializationFields.ts";
import {
    isAbsolutePath,
    LOG_DIRECTORY_ERROR_CODES,
    normalizeLogDirectoryState,
    validateLogDirectoryInput,
} from "./logDestination.ts";
import type { PickFolderResult } from "./logDestination.ts";
import * as fieldChecks from "./fieldChecks.ts";
import { resolveErrorText } from "../errors/errorText.ts";
import type { TranslateKeys } from "../errors/errorText.ts";

test("isAbsolutePath recognizes Unix, Windows drive, and UNC paths and rejects relative paths", () => {
    for (const valid of ["/tmp/logs", "/", "C:\\Users\\user\\logs", "D:/logs", "\\\\server\\share\\logs"]) {
        assert.equal(isAbsolutePath(valid), true, valid);
    }
    for (const invalid of ["", "logs", "./logs", "../logs", "relative/path", "C:relative"]) {
        assert.equal(isAbsolutePath(invalid), false, invalid);
    }
});

test("validateLogDirectoryInput trims valid absolute paths and rejects empty or relative input", () => {
    assert.deepEqual(validateLogDirectoryInput("  /var/tmp/logs  "), { ok: true, path: "/var/tmp/logs" });
    assert.deepEqual(validateLogDirectoryInput("C:\\Logs\\Chat"), { ok: true, path: "C:\\Logs\\Chat" });
    assert.deepEqual(validateLogDirectoryInput("   "), { ok: false, error_code: "log_directory_invalid" });
    assert.deepEqual(validateLogDirectoryInput("relative/logs"), { ok: false, error_code: "log_directory_not_absolute" });
});

test("every log directory error code has non-empty English and Japanese inline validation messages", async () => {
    const errors = "config_page.others.auto_export_message_logs.errors";
    for (const lang of ["en", "ja"] as const) {
        const strings = readLocale(lang);
        const i18n = i18next.createInstance();
        await i18n.init({ lng: lang, fallbackLng: false, resources: { [lang]: { translation: strings } } });
        const t: TranslateKeys = (keys, params) => i18n.t(keys, params);
        for (const code of LOG_DIRECTORY_ERROR_CODES) {
            const text = resolveErrorText(t, code, "log_directory");
            assert.equal(text, localeAt(strings, `${errors}.${code}`), `${lang}: ${code}`);
            assert.ok(text.trim().length > 10, `${lang}: ${code} should state both problem and remedy`);
        }
        // A code the list does not have, no code, or text that is not one is said as an invalid path.
        for (const code of ["unexpected_code", undefined, "C:/not a code"]) {
            assert.equal(resolveErrorText(t, code, "log_directory"), localeAt(strings, `${errors}.log_directory_invalid`), `${lang}: ${code}`);
        }
    }
});

test("normalizeLogDirectoryState and initializationFields accept path_logs with null or string error_code", () => {
    assert.deepEqual(normalizeLogDirectoryState({ path: "/tmp/logs", error_code: null }), { path: "/tmp/logs", error_code: null });
    assert.deepEqual(normalizeLogDirectoryState({ path: "/tmp/logs", error_code: "log_directory_missing" }), { path: "/tmp/logs", error_code: "log_directory_missing" });
    assert.equal(normalizeLogDirectoryState({ path: "/tmp/logs", error_code: 42 }), null);
    assert.equal(normalizeLogDirectoryState("bad"), null);

    const validators = createInitializationValidators([
        { base_endpoint_name: "path_config", logics_template_id: "get_only", default_value: "" },
        { base_endpoint_name: "path_logs", logics_template_id: "get_set", default_value: { path: "", error_code: null } },
    ]);
    assert.equal(validators["/get/data/path_config"]("/state/config.json"), true);
    assert.equal(validators["/get/data/path_config"](null), false);
    assert.equal(validators["/get/data/path_logs"]({ path: "/state/logs", error_code: null }), true);
    assert.equal(validators["/get/data/path_logs"]({ path: "/state/logs", error_code: "log_directory_missing" }), true);
    assert.equal(validators["/get/data/path_logs"]({ path: 123, error_code: null }), false);
    assert.equal(validators["/get/data/path_logs"](null), false);
});

async function mountDestinationRows(options: {
    pathConfig?: string;
    pathLogs?: { path: string; error_code: string | null };
    setPathLogs?: (value: unknown) => Promise<unknown>;
    pickResult?: PickFolderResult;
    // The folder picker as the test drives it, and the setting's state ("pending" while it is saved).
    pick?: () => Promise<PickFolderResult>;
    logsState?: string;
} = {}) {
    const sent: unknown[] = [];
    const opened: string[] = [];
    const fieldHookCalls: unknown[] = [];
    // Where the folder picker was asked to start, and its title.
    const pickerCalls: unknown[][] = [];
    let currentLogs = { state: options.logsState ?? "ok", data: options.pathLogs ?? { path: "/state/logs", error_code: null } };
    const currentConfig = { state: "ok", data: options.pathConfig ?? "/state/config.json" };
    // The folder in effect a refusal carried, as the row applies it (#1096, #1118, #1328).
    const applied: unknown[] = [];
    const updateFromBackendPathLogs = (value: { path: string; error_code: string | null }) => {
        applied.push(value);
        currentLogs = { state: "ok", data: value };
    };
    const setPathLogs = async (value: unknown, write?: WriteOptions) => {
        sent.push(value);
        if (options.setPathLogs) {
            // The save's request keeps the clock the tracker would (requestClock): its wait runs out
            // unless the test answers first. A taken save's answer is what the setting holds now, as
            // the receive route makes it.
            const clock = requestClock(write);
            const answer = await options.setPathLogs(value).finally(clock.end);
            const taken = typeof answer === "object" && answer !== null && Reflect.get(answer, "status") === 200 ? Reflect.get(answer, "result") : null;
            if (taken && typeof taken === "object") currentLogs = { state: "ok", data: { path: String(Reflect.get(taken, "path")), error_code: null } };
            return answer;
        }
        if (value === null) {
            currentLogs = { state: "ok", data: { path: "/state/logs", error_code: null } };
            return { status: 200, result: currentLogs.data };
        }
        currentLogs = { state: "ok", data: { path: String(value), error_code: null } };
        return { status: 200, result: currentLogs.data };
    };
    const runtime = hooks();
    const advancedPath = "../../views/app/config_page/setting_section/setting_box/advanced_settings/AdvancedSettings.tsx";
    const module = await loadModule<typeof import("../../views/app/config_page/setting_section/setting_box/advanced_settings/AdvancedSettings.tsx")>(
        new URL(advancedPath, import.meta.url),
        runtime,
        {
            "../../../../../../logics/configs/fieldChecks.ts": fieldChecks,
            "@logics_common": {
                useCopyToClipboard: () => ({ copyToClipboard() {} }),
                useOpenFolder: () => ({
                    openFolder_MessageLogs: () => opened.push("logs"),
                    openFolder_ConfigFile: () => opened.push("config"),
                }),
                useNotificationStatus: () => ({ showNotification_Success() {} }),
            },
            "@logics_configs": {
                useAdvancedSettings: () => ({ currentPathLogs: currentLogs, setPathLogs, updateFromBackendPathLogs, currentPathConfig: currentConfig }),
                useOthers: () => ({}),
                useSaveButtonLogic: (arg: unknown) => {
                    fieldHookCalls.push(arg);
                    return { variable: null, onChangeFunction() {}, saveFunction() {} };
                },
            },
            "../../../../../../logics/configs/networkPortInput": { parsePortInput: () => null, PORT_INPUT_LIMITS: {} },
            "../../../../../../logics/configs/rvcBlockChoices": { rvcBlockChoiceId: () => "0", rvcBlockChoices: () => ({}) },
            "../../../../../../logics/configs/obsBrowserSourceUrl": { buildObsBrowserSourceUrl: () => ({ url: "", shown: "" }), buildWebsocketUrl: () => ({ url: "", shown: "" }) },
            // i18next's t says the first key of a list it has; here the locale has every key.
            "@useI18n": { useI18n: () => ({ t: (keys: string | string[]) => typeof keys === "string" ? keys : keys[0] }) },
            "../../../../../../logics/configs/logDestination": {
                validateLogDirectoryInput, normalizeLogDirectoryState,
                pickLogDirectory: async (...args: unknown[]) => {
                    pickerCalls.push(args);
                    return options.pick ? options.pick() : options.pickResult ?? { ok: true, path: null };
                },
            },
            "../../../../../../logics/voice/useSettingsDraft": { useSettingsDraft: () => ({}) },
            "../../../../../../logics/common/useConsentDialog": { useConsentDialog: () => ({ dialog: { current: null }, close() {} }) },
            "../../../../../../logics/configs/telemetryToggle": { shownTelemetry: (v: unknown) => v, telemetryUnanswered: () => false, toggleTelemetryOrAnswer() {} },
            "../shared_items/SharedItems": { AutoExportMessageLogsContainer: "log-toggle" },
            "../_components/description/Description": { Description: "description" },
            "../_components/telemetry/TelemetryContents": { TelemetryContents: "telemetry" },
            "./GpuCheck.tsx": { GpuCheck: "gpu-check" },
            "../_templates/Templates": {
                SwitchContainer: "switch",
                ActionButtonContainer: "action-row",
                DropdownMenuContainer: "dropdown",
                EntryWithSaveButtonContainer: "entry",
                ColorEntryWithSaveButtonContainer: "color",
            },
            "../_components": { ActionButton: "action-button", LabelComponent: "label-component", SectionLabelComponent: "section-label" },
            "../_components/_atoms/_entry/_Entry": { _Entry: "entry-input" },
            "../_components/path_field/PathField": { PathPickButton: "path-pick" },
            "../_components/hint/Hint": { HintDescriptions: "hints" },
        },
    );
    return {
        sent,
        applied,
        opened,
        fieldHookCalls,
        pickerCalls,
        renderLog: () => runtime.render(module.LogDestinationContainer),
        renderConfig: () => runtime.render(module.OpenConfigFolderContainer),
    };
}

test("OpenConfigFolderContainer shows the read-only config path and keeps the open-folder action", async () => {
    const env = await mountDestinationRows({ pathConfig: "/home/tester/.config/astarot/config.json" });
    const tree = env.renderConfig();
    assert.equal(tree.type, "action-row");
    // Shown as a path: backslashes stay backslashes, and it breaks only after a separator (#1535).
    assert.deepEqual([tree.props.desc.type, tree.props.desc.props.path], ["path-text", "/home/tester/.config/astarot/config.json"]);
    assert.equal(tree.props.keep_desc, true);
    tree.props.onclickFunction();
    assert.deepEqual(env.opened, ["config"]);
});

test("LogDestinationContainer auto-saves valid paths, blocks invalid syntax client-side, and shows backend 400 errors inline", async () => {
    const env = await mountDestinationRows({
        setPathLogs: async value => {
            if (value === "/missing/dir") {
                return { status: 400, result: { path: "/state/logs", error_code: "log_directory_missing" } };
            }
            return { status: 200, result: { path: value === null ? "/state/logs" : String(value), error_code: null } };
        },
    });

    let tree = env.renderLog();
    assert.equal(env.fieldHookCalls.length, 0, "the row saves by itself, not through the field hook (#1111)");
    assert.equal(findIn(tree, node => node.type === "entry-input").props.ui_variable, "/state/logs");
    // The folder is typed in the monospace face, whose backslash is a backslash (#1535).
    assert.equal(findIn(tree, node => node.type === "entry-input").props.mono, true);

    // Relative path: blocked client-side without sending /set/data/path_logs.
    findIn(tree, node => node.type === "entry-input").props.onChange({ target: { value: "relative/logs" } });
    tree = env.renderLog();
    await findIn(tree, node => node.type === "entry-input").props.onEnterPressed();
    tree = env.renderLog();
    assert.deepEqual(env.sent, [], "relative path is never sent to the backend");
    const alert = findIn(tree, node => node.props?.role === "alert");
    assert.equal(alert.props.children, "config_page.others.auto_export_message_logs.errors.log_directory_not_absolute");
    assert.equal(findIn(tree, node => node.type === "entry-input").props["aria-invalid"], true);

    // Escape reverts the invalid draft and clears the inline error.
    findIn(tree, node => node.type === "entry-input").props.onKeyDown({ key: "Escape" });
    tree = env.renderLog();
    assert.equal(findIn(tree, node => node.type === "entry-input").props.ui_variable, "/state/logs");
    assert.equal(nodesIn(tree).filter(node => node.props?.role === "alert").length, 0);

    // Missing absolute path: backend returns 400, inline error appears beside the input, draft stays for fixing.
    findIn(tree, node => node.type === "entry-input").props.onChange({ target: { value: "/missing/dir" } });
    tree = env.renderLog();
    await findIn(tree, node => node.type === "entry-input").props.onBlur({ relatedTarget: null });
    tree = env.renderLog();
    assert.deepEqual(env.sent, ["/missing/dir"]);
    assert.equal(findIn(tree, node => node.props?.role === "alert").props.children, "config_page.others.auto_export_message_logs.errors.log_directory_missing");
    assert.equal(findIn(tree, node => node.type === "entry-input").props.ui_variable, "/missing/dir");
    // The row applies the folder in effect the refusal carries, as a read of it would (#1328).
    assert.deepEqual(env.applied, [{ path: "/state/logs", error_code: "log_directory_missing" }]);

    // Reset button sends null and clears the error.
    const buttons = nodesIn(tree).filter(node => node.type === kitStandIns.Button);
    const resetButton = buttons.find(node => node.props.children === "config_page.others.auto_export_message_logs.reset_folder");
    assert.ok(resetButton);
    // The kit's plain buttons; pressing one does not save the field as its focus leaves.
    assert.deepEqual(buttons.map(node => [node.props.tone, node.props["data-skip-blur-commit"]]), [[undefined, "true"], [undefined, "true"]]);
    await resetButton.props.onClick();
    tree = env.renderLog();
    assert.deepEqual(env.sent, ["/missing/dir", null]);
    assert.equal(nodesIn(tree).filter(node => node.props?.role === "alert").length, 0);
});

test("LogDestinationContainer chooses a folder via native picker and surfaces picker failures inline", async () => {
    const okEnv = await mountDestinationRows({ pickResult: { ok: true, path: "/picked/logs" } });
    let tree = okEnv.renderLog();
    const chooseBtn = nodesIn(tree).find(node => node.type === kitStandIns.Button && node.props.children === "config_page.others.auto_export_message_logs.choose_folder");
    assert.ok(chooseBtn);
    await chooseBtn.props.onClick();
    tree = okEnv.renderLog();
    assert.deepEqual(okEnv.sent, ["/picked/logs"]);
    assert.equal(nodesIn(tree).filter(node => node.props?.role === "alert").length, 0);

    const failEnv = await mountDestinationRows({ pickResult: { ok: false, error_code: "folder_picker_unavailable" } });
    tree = failEnv.renderLog();
    const failBtn = nodesIn(tree).find(node => node.type === kitStandIns.Button && node.props.children === "config_page.others.auto_export_message_logs.choose_folder");
    assert.ok(failBtn);
    await failBtn.props.onClick();
    tree = failEnv.renderLog();
    assert.deepEqual(failEnv.sent, []);
    assert.equal(findIn(tree, node => node.props?.role === "alert").props.children, "config_page.others.auto_export_message_logs.errors.folder_picker_unavailable");
});

test("LogDestinationContainer surfaces a startup fallback error returned by /get/data/path_logs", async () => {
    const env = await mountDestinationRows({ pathLogs: { path: "/state/logs", error_code: "log_directory_missing" } });
    const tree = env.renderLog();
    assert.equal(findIn(tree, node => node.props?.role === "alert").props.children, "config_page.others.auto_export_message_logs.errors.log_directory_missing");
});

test("a path is absolute only from its start, and a UNC path needs a host and a share", () => {
    for (const invalid of ["logs/C:/chat", "x C:\\logs", "logs\\\\server\\share", "\\\\server", "\\\\server\\"]) {
        assert.equal(isAbsolutePath(invalid), false, invalid);
    }
    assert.equal(isAbsolutePath("\\\\server\\s"), true);
});

test("the backend's log folder answer is read only as an object with a path and an error code or null", () => {
    assert.deepEqual(normalizeLogDirectoryState({ path: "/logs", error_code: null }), { path: "/logs", error_code: null });
    assert.deepEqual(normalizeLogDirectoryState({ path: "/logs", error_code: "log_directory_missing", extra: 1 }), { path: "/logs", error_code: "log_directory_missing" });
    for (const value of [null, undefined, "/logs", 3, [], Object.assign(["/logs"], { path: "/logs", error_code: null }),
        Object.assign(() => {}, { path: "/logs", error_code: null }), { path: 1, error_code: null }, { path: "/logs", error_code: 1 }, { path: "/logs" }]) {
        assert.equal(normalizeLogDirectoryState(value), null, String(typeof value === "function" ? "a function" : JSON.stringify(value)));
    }
});

test("the folder picker starts at the current folder, reads a chosen folder, and says when it cannot open", async () => {
    const asked: [string, unknown][] = [];
    let answer: () => unknown = () => "/chosen";
    const { pickLogDirectory } = await loadModule<typeof import("./logDestination.ts")>(new URL("./logDestination.ts", import.meta.url), hooks(), {
        "@tauri-apps/api/core": { invoke: async (command: string, args: unknown) => { asked.push([command, args]); return answer(); } },
    });
    assert.deepEqual(await pickLogDirectory("/now", "Pick"), { ok: true, path: "/chosen" });
    assert.deepEqual(asked, [["pick_folder", { initialPath: "/now", title: "Pick" }]]);
    for (const initial of ["  ", "", null]) {
        asked.length = 0;
        await pickLogDirectory(initial, "Pick");
        assert.deepEqual(asked, [["pick_folder", { initialPath: null, title: "Pick" }]], JSON.stringify(initial));
    }
    for (const chosen of [null, "   ", 7]) {
        answer = () => chosen;
        assert.deepEqual(await pickLogDirectory(null, "Pick"), { ok: true, path: null }, `nothing chosen: ${JSON.stringify(chosen)}`);
    }
    answer = () => { throw new Error("no dialog"); };
    assert.deepEqual(await pickLogDirectory(null, "Pick"), { ok: false, error_code: "folder_picker_unavailable" });
});

// #1332: the row's save is the forms' save machine. One save at a time, a save not answered in
// time is said and leaves the row free, and the answer to a save put back changes nothing.
test("LogDestinationContainer says a save not answered in time and is free to save again", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const answers: ((value: unknown) => void)[] = [];
    const env = await mountDestinationRows({ setPathLogs: () => new Promise(resolve => answers.push(resolve)) });
    const input = () => findIn(env.renderLog(), node => node.type === "entry-input");
    input().props.onChange({ target: { value: "/slow/dir" } });
    const first = input().props.onEnterPressed();
    assert.equal(input().props.readOnly, true, "the row waits for its save");
    // A second Enter while it waits sends nothing more.
    await input().props.onEnterPressed();
    assert.deepEqual(env.sent, ["/slow/dir"]);
    vi.advanceTimersByTime(5000);
    const failed = env.renderLog();
    assert.equal(findIn(failed, node => node.props?.role === "alert").props.children, "config_page.auto_save.save_failed");
    assert.equal(input().props.readOnly, false);
    // Put back: the late answer changes nothing, and the row saves again.
    input().props.onKeyDown({ key: "Escape" });
    answers[0]({ status: 400, result: { path: "/state/logs", error_code: "log_directory_missing" } }); await first;
    assert.equal(nodesIn(env.renderLog()).filter(node => node.props?.role === "alert").length, 0);
    assert.equal(input().props.ui_variable, "/state/logs", "the put-back field keeps the saved folder");
    input().props.onChange({ target: { value: "/fast/dir" } });
    const second = input().props.onEnterPressed();
    answers[1]({ status: 200, result: { path: "/fast/dir", error_code: null } }); await second;
    assert.deepEqual(env.sent, ["/slow/dir", "/fast/dir"]);
    assert.equal(nodesIn(env.renderLog()).filter(node => node.props?.role === "alert").length, 0);
});

test("LogDestinationContainer waits while the setting or the picker is busy, and says every way a save can end", async context => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    context.onTestFinished(() => { vi.useRealTimers(); });
    const answers: ((value: unknown) => void)[] = [];
    const picks: ((value: PickFolderResult) => void)[] = [];
    let failing = false;
    const env = await mountDestinationRows({
        pathLogs: { path: "/state/logs", error_code: "log_directory_missing" },
        setPathLogs: () => failing ? Promise.reject(new Error("closed")) : new Promise(resolve => answers.push(resolve)),
        pick: () => new Promise(resolve => picks.push(resolve)),
    });
    const input = () => findIn(env.renderLog(), node => node.type === "entry-input");
    const alerts = () => nodesIn(env.renderLog()).filter(node => node.props?.role === "alert").map(node => node.props.children);
    const button = (key: string) => {
        const found = nodesIn(env.renderLog()).find(node => node.type === kitStandIns.Button && node.props.children === `config_page.others.auto_export_message_logs.${key}`);
        assert.ok(found);
        return found;
    };
    // The saved folder's own problem is said while the field is not edited.
    assert.deepEqual(alerts(), ["config_page.others.auto_export_message_logs.errors.log_directory_missing"]);
    input().props.onChange({ target: { value: "/typed/" } });
    assert.deepEqual(alerts(), [], "an edit is not the saved folder's problem");
    // Two Enters of one drawing send one save.
    const enter = input().props.onEnterPressed;
    const first = enter(); void enter();
    assert.deepEqual(env.sent, ["/typed/"]);
    // Taken: the field shows what the setting holds now.
    answers[0]({ status: 200, result: { path: "/typed", error_code: null } }); await first;
    assert.equal(input().props.ui_variable, "/typed");
    // Refused without a code: said as a folder that cannot be used, and the path stays to be fixed.
    input().props.onChange({ target: { value: "/refused" } });
    const refused = input().props.onEnterPressed();
    answers[1]({ status: 400, result: {} }); await refused;
    assert.deepEqual([alerts(), input().props.ui_variable], [["config_page.others.auto_export_message_logs.errors.log_directory_invalid"], "/refused"]);
    // Typed back to the saved folder: an edit no longer says the refusal, and there is nothing to save.
    input().props.onChange({ target: { value: "/typed" } });
    assert.deepEqual(alerts(), []);
    await input().props.onEnterPressed();
    assert.deepEqual([env.sent.length, alerts()], [2, []]);
    // Not answered in time, then answered after all: the late answer says it was saved.
    input().props.onChange({ target: { value: "/late" } });
    const late = input().props.onEnterPressed();
    vi.advanceTimersByTime(5000);
    assert.deepEqual(alerts(), ["config_page.auto_save.save_failed"]);
    answers[2]({ status: 200, result: { path: "/late", error_code: null } }); await late;
    assert.deepEqual([alerts(), input().props.ui_variable], [[], "/late"]);
    // A save that could not be sent is said as every field says it.
    failing = true;
    input().props.onChange({ target: { value: "/unsent" } });
    await input().props.onEnterPressed();
    assert.deepEqual(alerts(), ["config_page.auto_save.save_failed"]);
    failing = false;
    // The picker: busy while it is open, nothing sent when it is cancelled, and its failure cleared by
    // the next save.
    input().props.onKeyDown({ key: "Escape" });
    const choosing = button("choose_folder").props.onClick();
    assert.equal(input().props.readOnly, true, "busy while the picker is open");
    picks[0]({ ok: true, path: null }); await choosing;
    assert.deepEqual([input().props.readOnly, env.sent.length], [false, 4]);
    const failed = button("choose_folder").props.onClick();
    picks[1]({ ok: false, error_code: "folder_picker_unavailable" }); await failed;
    assert.equal(alerts().length, 1);
    const reset = button("reset_folder").props.onClick();
    assert.deepEqual([alerts(), env.sent.at(-1)], [[], null], "the reset's save clears what the picker said");
    answers[3]({ status: 400, result: { error_code: "log_directory_missing" } }); await reset;
    assert.equal(input().props.ui_variable, "/late");
    // A refused reset leaves a path being typed as it was.
    input().props.onChange({ target: { value: "/being/typed" } });
    const again = button("reset_folder").props.onClick();
    answers[4]({ status: 400, result: { error_code: "log_directory_missing" } }); await again;
    assert.equal(input().props.ui_variable, "/being/typed");
    input().props.onKeyDown({ key: "Escape" });
    // A picked folder that is refused stays in the field to be fixed.
    const picked = button("choose_folder").props.onClick();
    picks[2]({ ok: true, path: "/picked" });
    for (let i = 0; i < 10 && answers.length < 6; i++) await Promise.resolve();
    answers[5]({ status: 400, result: { error_code: "log_directory_missing" } }); await picked;
    assert.equal(input().props.ui_variable, "/picked");
});

// #1676: a save that got no answer (not sent, its wait ran out or the core stopped: the setter gives
// false) is not the core refusing the folder. The row says it as every field does, and the path
// stays to be sent again.
test("LogDestinationContainer says a save that got no answer as not saved, not as an invalid folder", async () => {
    const env = await mountDestinationRows({ setPathLogs: async () => false });
    const input = () => findIn(env.renderLog(), node => node.type === "entry-input");
    const alerts = () => nodesIn(env.renderLog()).filter(node => node.props?.role === "alert").map(node => node.props.children);
    input().props.onChange({ target: { value: "/unanswered" } });
    await input().props.onEnterPressed();
    assert.deepEqual([alerts(), input().props.ui_variable, input().props.readOnly], [["config_page.auto_save.save_failed"], "/unanswered", false]);
});

// #1676: Escape while the folder's save waits puts nothing back, as in every field: the save goes
// on, and its refusal is said under the row.
test("LogDestinationContainer keeps a waiting save on Escape and says how it ended", async () => {
    const answers: ((value: unknown) => void)[] = [];
    const env = await mountDestinationRows({ setPathLogs: () => new Promise(resolve => answers.push(resolve)) });
    const input = () => findIn(env.renderLog(), node => node.type === "entry-input");
    const alerts = () => nodesIn(env.renderLog()).filter(node => node.props?.role === "alert").map(node => node.props.children);
    input().props.onChange({ target: { value: "/waiting" } });
    const saving = input().props.onEnterPressed();
    input().props.onKeyDown({ key: "Escape" });
    assert.deepEqual([input().props.ui_variable, input().props.readOnly], ["/waiting", true]);
    answers[0]({ status: 400, result: { error_code: "log_directory_missing" } }); await saving;
    assert.deepEqual([alerts(), input().props.ui_variable], [["config_page.others.auto_export_message_logs.errors.log_directory_missing"], "/waiting"]);
});

test("LogDestinationContainer takes no edit while the setting itself is being saved", async () => {
    const env = await mountDestinationRows({ pathLogs: { path: "/state/logs", error_code: null }, logsState: "pending" });
    const input = findIn(env.renderLog(), node => node.type === "entry-input");
    assert.equal(input.props.readOnly, true);
    await input.props.onEnterPressed();
    const reset = nodesIn(env.renderLog()).find(node => node.type === kitStandIns.Button && node.props.children === "config_page.others.auto_export_message_logs.reset_folder");
    assert.ok(reset);
    await reset.props.onClick();
    assert.deepEqual(env.sent, [], "neither Enter nor the reset sends while the setting is being saved");
    // Nor does the folder picker open: its button waits too.
    const choose = nodesIn(env.renderLog()).find(node => node.type === kitStandIns.Button && node.props.children === "config_page.others.auto_export_message_logs.choose_folder");
    assert.ok(choose);
    assert.equal(choose.props.disabled, true);
    await choose.props.onClick();
    assert.deepEqual(env.pickerCalls, [], "the picker does not open while the setting is being saved");
});

test("LogDestinationContainer opens one folder picker at a time, at the saved folder", async () => {
    const picks: ((value: PickFolderResult) => void)[] = [];
    const env = await mountDestinationRows({ pick: () => new Promise(resolve => picks.push(resolve)) });
    const choose = () => {
        const found = nodesIn(env.renderLog()).find(node => node.type === kitStandIns.Button && node.props.children === "config_page.others.auto_export_message_logs.choose_folder");
        assert.ok(found);
        return found;
    };
    const opening = choose().props.onClick();
    assert.deepEqual(env.pickerCalls, [["/state/logs", "config_page.others.auto_export_message_logs.choose_folder"]], "it starts at the saved folder, titled as its button");
    // While it is open the button waits, and another press opens no second picker.
    assert.equal(choose().props.disabled, true);
    await choose().props.onClick();
    assert.equal(env.pickerCalls.length, 1);
    picks[0]({ ok: true, path: null }); await opening;
    assert.deepEqual([env.sent, choose().props.disabled], [[], false], "cancelled: nothing is sent and the row is free");
});

test("LogDestinationContainer keeps a typed path while focus moves to its own buttons, and saves it when focus leaves the row", async () => {
    const env = await mountDestinationRows();
    const input = () => findIn(env.renderLog(), node => node.type === "entry-input");
    input().props.onChange({ target: { value: "/typed/dir" } });
    // The row's buttons say focus moving onto them is not the end of the edit (data-skip-blur-commit).
    await input().props.onBlur({ relatedTarget: { dataset: { skipBlurCommit: "true" } } });
    assert.deepEqual([env.sent, input().props.ui_variable], [[], "/typed/dir"]);
    // Keys other than Escape put nothing back.
    for (const key of ["a", "Tab"]) input().props.onKeyDown({ key });
    assert.equal(input().props.ui_variable, "/typed/dir");
    await input().props.onBlur({ relatedTarget: { dataset: {} } });
    assert.deepEqual(env.sent, ["/typed/dir"], "focus leaving for anything else saves the path");
});

test("LogDestinationContainer stops saying a path is wrong as soon as it is typed again", async () => {
    const env = await mountDestinationRows();
    const input = () => findIn(env.renderLog(), node => node.type === "entry-input");
    const alerts = () => nodesIn(env.renderLog()).filter(node => node.props?.role === "alert").map(node => node.props.children);
    input().props.onChange({ target: { value: "relative/logs" } });
    await input().props.onEnterPressed();
    assert.deepEqual(alerts(), ["config_page.others.auto_export_message_logs.errors.log_directory_not_absolute"]);
    // Another key in the field says it still.
    input().props.onKeyDown({ key: "Shift" });
    assert.equal(alerts().length, 1);
    input().props.onChange({ target: { value: "/abs" } });
    assert.deepEqual([alerts(), input().props["aria-invalid"], env.sent], [[], undefined, []], "typing clears it; nothing is sent until Enter");
});

// A settings write answers false when its answer never came (lineOf, inFlightRequests.ts).
test("LogDestinationContainer keeps a path whose save got no answer, and says so under the row", async () => {
    const env = await mountDestinationRows({ setPathLogs: async () => false });
    const input = () => findIn(env.renderLog(), node => node.type === "entry-input");
    input().props.onChange({ target: { value: "/no/answer" } });
    await input().props.onEnterPressed();
    const alerts = nodesIn(env.renderLog()).filter(node => node.props?.role === "alert");
    assert.deepEqual([env.sent, input().props.ui_variable, input().props.readOnly, alerts.length], [["/no/answer"], "/no/answer", false, 1]);
});
