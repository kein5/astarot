import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { fieldOf, hooks, loadModule, unchecked } from "../../test/hookHarness.ts";
import { settingAtom } from "../../test/bridgeHarness.ts";
import { loadSettingsList } from "../../test/settingsHarness.ts";
import type { SentRequest, SettingsList } from "../../test/settingsHarness.ts";
import * as utils from "../../utils.ts";
import { ctranslate2_weight_type_status } from "../../ui_configs.ts";
import type { SaveButtonLogicOptions, SettingLogicsEntry, SliderLogicOptions } from "./useSettingsLogics.ts";
import type { Answer, WriteOptions } from "../../common/ipcClient.ts";
import { requestClock } from "../../test/featureAnswers.ts";

// A save the test answers later, with the value it was asked to save.
interface PendingSave {
    value: unknown;
    // What the save said of itself (#1328).
    write: unknown;
    resolve: (answer: unknown) => void;
}

// A field's setter whose saves the test answers later. Each save's request keeps the clock the
// tracker would (requestClock): its wait runs out unless the test answers first.
const waitingSave = (requests: PendingSave[]): SaveButtonLogicOptions["setFunction"] => (value, write) => {
    const clock = requestClock(write);
    return new Promise<Answer>(resolve => requests.push({ value, write, resolve: answer => { clock.end(); resolve(unchecked<Answer>(answer)); } }));
};

async function setup(context: TestContext) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), requests: PendingSave[] = [];
    context.onTestFinished(() => runtime.unmount());
    const { useSaveButtonLogic } = await loadModule<typeof import("./useSettingsLogics.ts")>(new URL("./useSettingsLogics.ts", import.meta.url), runtime, {
        "@store": {}, "@logics_common": {}, "@utils": {},
    });
    const props: SaveButtonLogicOptions = { variable: "old", state: "ok",
        // Test data: the answers carry only the fields the save reads (no endpoint).
        setFunction: waitingSave(requests) };
    let last: ReturnType<typeof useSaveButtonLogic> | undefined;
    const render = () => {
        runtime.render(useSaveButtonLogic, props);
        last = runtime.render(useSaveButtonLogic, props);
        return last;
    };
    render();
    // The field's state as the tests read it, from its latest render (the save bar that listed it
    // is gone, #1111): a save is Enter, a discard is Escape.
    const entry = () => {
        const field = render();
        const settled = field.saveState === "saving" || field.saveState === "save_failed";
        const edited = settled || String(field.variable ?? "") !== String(props.variable ?? "");
        return { saveState: settled ? field.saveState : edited ? "unsaved" : "saved", edited, dirty: edited,
            save: () => field.saveFunction(), discard: () => field.revert() };
    };
    return { props, requests, render, runtime, get entry() { return entry(); }, get last() { return last; } };
}

for (const result of [false, { status: 400, result: { data: "old" } }]) {
    test(`text save retains its draft and reports failure on ${JSON.stringify(result)}`, async context => {
        const s = await setup(context);
        s.render().onChangeFunction("attempted");
        const saving = s.render().saveFunction();
        s.props.state = "pending"; s.render();
        s.props.state = "ok"; s.render();
        s.requests[0].resolve(result); await saving;
        assert.equal(s.render().variable, "attempted");
        assert.equal(s.entry?.saveState, "save_failed");
        assert.equal(s.entry?.edited, true);
        const retry = s.entry?.save();
        assert.equal(s.requests[1].value, "attempted");
        s.props.variable = "canonical"; s.render();
        s.requests[1].resolve({ status: 200, result: "canonical" }); await retry;
        assert.equal(s.render().variable, "canonical");
        assert.equal(s.entry?.saveState, "saved");
    });
}

// #1111: a field that saves by itself is out of the save bar, sends only a changed value that its
// check accepts, says a refused value or a failed save under it, and shows no "saved" notice.
test("a field that saves by itself checks a changed value before sending it and shows no saved notice", async context => {
    const s = await setup(context);
    s.props.validate = value => value.trim() ? null : "empty";
    s.render();
    await s.render().saveFunction();
    assert.equal(s.requests.length, 0, "an unchanged value has nothing to save");
    s.render().onChangeFunction("  ");
    await s.render().saveFunction();
    assert.equal(s.requests.length, 0, "a refused value is not sent");
    assert.equal(s.render().error, "empty");
    s.render().onChangeFunction("new");
    assert.equal(s.render().error, null, "editing takes the problem away");
    const saving = s.render().saveFunction();
    assert.equal(s.requests[0].value, "new");
    s.props.variable = "new";
    s.requests[0].resolve({ status: 200, result: "new" }); await saving;
    assert.equal(s.render().variable, "new");
    assert.equal(s.render().error, null);
});

test("a field that saves by itself says a failed save under it and keeps the value until it is put back", async context => {
    const s = await setup(context);
    s.render();
    s.render().onChangeFunction("attempted");
    const saving = s.render().saveFunction();
    s.requests[0].resolve({ status: 400, result: { data: "old" } }); await saving;
    assert.equal(s.render().variable, "attempted");
    assert.equal(s.render().error, "config_page.auto_save.save_failed");
    s.render().revert();
    assert.equal(s.render().variable, "old");
    assert.equal(s.render().error, null);
});

// CT-43 (docs/spec/contracts.md): leaving with a refused or unsaved value drops it without asking.
// The field drawn again from scratch, as leaving the page and coming back draws it, shows the saved
// value with nothing under it, and the value dropped was never sent.
for (const how of ["refused", "failed"] as const) test(`a ${how} value is gone after leaving the page and coming back`, async context => {
    const s = await setup(context);
    s.props.validate = value => value.trim() ? null : "empty";
    s.render();
    if (how === "refused") {
        s.render().onChangeFunction("  ");
        await s.render().saveFunction();
        assert.equal(s.render().error, "empty");
    } else {
        s.render().onChangeFunction("attempted");
        const saving = s.render().saveFunction();
        s.requests[0].resolve({ status: 400, result: { data: "old" } }); await saving;
        assert.equal(s.render().error, "config_page.auto_save.save_failed");
    }
    assert.notEqual(s.render().variable, "old");
    const sent = s.requests.length;
    s.runtime.remount();
    s.render();
    assert.deepEqual([s.render().variable, s.render().error, s.entry?.saveState], ["old", null, "saved"]);
    assert.equal(s.requests.length, sent, "leaving sends nothing");
});

// #1111, decided 2: an API key that saves by itself is kept when its field is left empty, and
// deleted only by Enter on the empty field.
test("a key left empty is put back, and only Enter on the empty field deletes it", async context => {
    const s = await setup(context);
    let deletes = 0;
    s.props.deleteFunction = async () => { deletes += 1; return unchecked<Answer>({ status: 200, result: "" }); };
    s.render();
    s.render().onChangeFunction("");
    await s.render().leaveFunction?.();
    assert.equal(s.render().variable, "old", "leaving the empty field keeps the saved key");
    assert.equal(deletes, 0);
    assert.equal(s.requests.length, 0);
    s.render().onChangeFunction("");
    await s.render().saveFunction();
    assert.equal(deletes, 1, "Enter on the empty field deletes the key");
});

test("leaving a field saves a changed value as Enter does, and a key typed in a key's field is saved", async context => {
    const s = await setup(context);
    s.render();
    s.render().onChangeFunction("new");
    const leaving = s.render().leaveFunction?.();
    assert.deepEqual(s.requests.map(request => request.value), ["new"]);
    s.requests[0].resolve({ status: 200, result: "new" }); await leaving;
    let deletes = 0;
    s.props.variable = "new";
    s.props.deleteFunction = async () => { deletes += 1; return unchecked<Answer>({ status: 200, result: "" }); };
    s.render().onChangeFunction("sk-typed");
    void s.render().leaveFunction?.();
    assert.deepEqual([s.requests.map(request => request.value), deletes], [["new", "sk-typed"], 0]);
});

test("leaving a key's field that was never set sends nothing", async context => {
    const s = await setup(context);
    // An unset key is null (initializationFields.ts lets the credentials be unset).
    s.props.variable = null;
    s.props.deleteFunction = async () => assert.fail("nothing to delete");
    s.render();
    await s.render().leaveFunction?.();
    assert.equal(s.requests.length, 0);
    assert.equal(s.render().variable, null);
});

// A refusal of the field's own save is said under it in its code's words (#1111). The save says so
// of itself (#1328), so the receive routes raise no notice for it as well.
test("a field that saves by itself says a coded refusal in that code's words, and its save says the field says it", async context => {
    const s = await setup(context);
    s.render();
    s.render().onChangeFunction("sk-bad");
    const saving = s.render().saveFunction();
    s.requests[0].resolve({ status: 400, result: { error_code: "AUTH_OPENAI_FAILED", data: "old" } }); await saving;
    const { late, ...write } = unchecked<WriteOptions>(s.requests[0].write);
    assert.deepEqual([write, late?.afterMs], [{ errorPolicy: "inline" }, 5000], "the save's wait goes with its request");
    assert.deepEqual(s.render().error, ["backend_errors.AUTH_OPENAI_FAILED", "config_page.auto_save.save_failed"]);
    s.render().onChangeFunction("sk-good");
    const accepted = s.render().saveFunction();
    s.props.variable = "sk-good";
    s.requests[1].resolve({ status: 200, result: "sk-good" }); await accepted;
    assert.equal(s.render().error, null, "an accepted save takes the words away");
});

test("batched transport failure and thrown saves preserve text until explicit discard", async context => {
    const s = await setup(context);
    s.render().onChangeFunction("draft");
    s.props.setFunction = async () => false as const;
    await s.render().saveFunction();
    assert.equal(s.render().variable, "draft");
    assert.equal(s.entry?.saveState, "save_failed");
    s.props.setFunction = async () => { throw new Error("transport"); };
    await s.render().saveFunction();
    assert.equal(s.render().variable, "draft");
    s.entry?.discard();
    assert.equal(s.render().variable, "old");
    assert.equal(s.entry?.saveState, "saved");
});

test("text saves await their own response, preserve later edits and ignore discarded responses", async context => {
    const s = await setup(context);
    s.render().onChangeFunction("first");
    const saving = s.render().saveFunction(); s.render();
    s.props.variable = "first"; s.render(); // A GET is not an acknowledgement.
    assert.equal(s.entry?.saveState, "saving");
    vi.advanceTimersByTime(5000); s.render();
    assert.equal(s.entry?.saveState, "save_failed");
    s.render().onChangeFunction("newer"); s.render();
    s.requests[0].resolve({ status: 200, result: "first" }); await saving;
    assert.equal(s.render().variable, "newer");
    const second = s.entry?.save(); s.render();
    s.entry?.discard(); s.render().onChangeFunction("latest"); s.render();
    s.requests[1].resolve({ status: 400 }); await second;
    assert.equal(s.render().variable, "latest");
    assert.equal(s.entry?.saveState, "unsaved");
});

test("VR sliders can hand edits to the parent debounce synchronously", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const writes: number[] = [], runtime = hooks();
    const props: SliderLogicOptions = { variable: 0, min: 0, max: 1, setter_timing: "on_change", debounce_ms: 0,
        setterFunction: value => writes.push(value) };
    const { useSliderLogic } = await loadModule<typeof import("./useSettingsLogics.ts")>(new URL("./useSettingsLogics.ts", import.meta.url), runtime, {
        "@store": {}, "@logics_common": {}, "@utils": {}, 
    });
    // Set for both timings; a missing one fails on the assertion below, as the TypeError did.
    runtime.render(useSliderLogic, props).onChangeFunction?.(0.1);
    assert.deepEqual(writes, [0.1]);
    runtime.unmount();
});

test("text acknowledgement preserves an edit back to the old value in a batched render", async context => {
    const s = await setup(context);
    s.render().onChangeFunction("attempted");
    const saving = s.render().saveFunction(); s.render();
    s.render().onChangeFunction("old"); s.render();
    s.props.variable = "canonical";
    s.requests[0].resolve({ status: 200, result: "canonical" }); await saving;
    assert.equal(s.render().variable, "old");
    assert.equal(s.entry?.saveState, "unsaved");
});

// --- The functions made for a setting, by its template --------------------------------------

// useSettingsLogics with a store of the test's own: each named setting's store hook gives what the
// test put there, and a setting that is not named has no store hook.
async function loadTemplates(stores: Record<string, Record<string, unknown>>) {
    const runtime = hooks(), sent: SentRequest[] = [], requested: unknown[][] = [];
    const logics = await loadModule<typeof import("./useSettingsLogics.ts")>(new URL("./useSettingsLogics.ts", import.meta.url), runtime, {
        "@store": { getStoreHook: (name: string) => name in stores ? () => stores[name] : undefined },
        "@utils": utils, "@logics_common": { useNotificationStatus: () => ({ showNotification_SaveSuccess: () => {} }) },
        // The commands the settings send, and the requests, which the core takes with the value sent.
        "../../common/ipcClient.ts": {
            sendCommand: async (...request: SentRequest) => { sent.push(request); return true; },
            requestCommand: async (endpoint: string, data: unknown, options: unknown) => {
                requested.push([endpoint, data, options]);
                return { ok: true, endpoint, status: 200, result: data };
            },
        },
    });
    const settings = (list: readonly SettingLogicsEntry[], category = "Test") => runtime.render(() => logics.useSettingsLogics(list, category)).settings;
    return { sent, requested, settings, logics, runtime };
}
// A store hook's fields for a setting named name: its value, and the updates and waits it records.
const storeOf = (name: string, data: unknown = null) => {
    const updates: unknown[] = [], waits: string[] = [];
    return { updates, waits, fields: { [`current${name}`]: { state: "ok", data },
        [`update${name}`]: (value: unknown) => updates.push(value), [`pending${name}`]: () => waits.push(name) } };
};
const run = (settings: Record<string, unknown>, name: string, ...args: unknown[]): unknown => {
    const fn = settings[name];
    assert.equal(typeof fn, "function", name);
    return typeof fn === "function" ? fn(...args) : undefined;
};

test("a listed setting (get_list) can be read and not written", async () => {
    const things = storeOf("Things", []);
    const t = await loadTemplates({ Things: things.fields });
    const settings = t.settings([{ Category: "Test", Base_Name: "Things", logics_template_id: "get_list", base_endpoint_name: "things" }]);
    await run(settings, "getThings");
    assert.deepEqual(t.sent, [["/get/data/things"]]);
    assert.deepEqual(things.waits, ["Things"]);
    for (const name of ["setThings", "setSuccessThings", "toggleThings", "deleteThings"]) assert.equal(settings[name], undefined, name);
    run(settings, "updateFromBackendThings", ["a"]);
    assert.deepEqual(things.updates, [["a"]]);
});

test("a setting the UI sends to the backend on its own gets a run function, and the others do not", async () => {
    const sent = storeOf("Sent"), received = storeOf("Received");
    const t = await loadTemplates({ Sent: sent.fields, Received: received.fields });
    const settings = t.settings([
        { Category: "Test", Base_Name: "Sent", logics_template_id: "get_only", base_endpoint_name: "sent", add_endpoint_run_array: ["to_backend"] },
        { Category: "Test", Base_Name: "Received", logics_template_id: "get_only", base_endpoint_name: "received", add_endpoint_run_array: ["from_backend"] },
    ]);
    run(settings, "runSuccessSent");
    assert.deepEqual(t.sent, [["/run/sent"]]);
    assert.equal(settings.runSuccessReceived, undefined);
    assert.deepEqual(sent.waits, [], "a run request does not wait for an answer");
});

test("only the settings of the category asked for are made, and one without a store atom is left out", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const kept = storeOf("Kept"), other = storeOf("Other");
    const t = await loadTemplates({ Kept: kept.fields, Other: other.fields });
    const settings = t.settings([
        { Category: "Test", Base_Name: "Missing", logics_template_id: "get_set", base_endpoint_name: "missing" },
        { Category: "Test", Base_Name: "Kept", logics_template_id: "get_set", base_endpoint_name: "kept" },
        { Category: "Elsewhere", Base_Name: "Other", logics_template_id: "get_set", base_endpoint_name: "other" },
    ]);
    assert.deepEqual(Object.keys(settings).sort(), ["currentKept", "getKept", "setKept", "setSuccessKept", "updateFromBackendKept", "updateKept"]);
});

// #1327: a setting's set and delete only send without a write option. With one (AWAIT_ANSWER, or the
// error policy of a field that says its own refusal) they request, and give the core's line.
test("a setting's set and delete send without a write option, and request with one", async () => {
    const kept = storeOf("Kept", "a");
    const t = await loadTemplates({ Kept: kept.fields });
    const settings = t.settings([{ Category: "Test", Base_Name: "Kept", logics_template_id: "get_set_delete", base_endpoint_name: "kept" }]);
    assert.equal(await run(settings, "setKept", "b"), true);
    assert.deepEqual(await run(settings, "setKept", "c", { errorPolicy: "inline" }), { endpoint: "/set/data/kept", status: 200, result: "c" });
    assert.deepEqual(await run(settings, "deleteKept", undefined, {}), { endpoint: "/delete/data/kept", status: 200, result: undefined });
    assert.equal(await run(settings, "deleteKept"), true);
    assert.deepEqual(t.sent, [["/set/data/kept", "b"], ["/delete/data/kept", undefined]]);
    assert.deepEqual(t.requested, [["/set/data/kept", "c", { errorPolicy: "inline" }], ["/delete/data/kept", undefined, {}]]);
    assert.deepEqual(kept.waits, ["Kept", "Kept", "Kept", "Kept"]);
});

test("a list answer becomes id and label pairs, and a transform the logic does not know stops with its name", async () => {
    const pairs = storeOf("Pairs"), odd = storeOf("Odd");
    const t = await loadTemplates({ Pairs: pairs.fields, Odd: odd.fields });
    const settings = t.settings([
        { Category: "Test", Base_Name: "Pairs", logics_template_id: "get_only", base_endpoint_name: "pairs", response_transform: "arrayToIdLabel" },
        // A transform name the type does not allow, given on purpose.
        { Category: "Test", Base_Name: "Odd", logics_template_id: "get_only", base_endpoint_name: "odd", response_transform: unchecked<SettingLogicsEntry["response_transform"]>("toSomething") },
    ]);
    run(settings, "updateFromBackendPairs", ["a", 2, null]);
    assert.deepEqual(pairs.updates, [[{ id: "a", label: "a" }, { id: 2, label: 2 }, { id: null, label: null }]]);
    assert.throws(() => run(settings, "updateFromBackendPairs", "a"), { name: "TypeError", message: "[transformResponse] arrayToIdLabel expects a list." });
    assert.throws(() => run(settings, "updateFromBackendOdd", []),
        { name: "Error", message: "[transformResponse] Unknown transform name: \"toSomething\". Please add it to the switch in settingAnswers.ts." });
});

test("a switch whose value is true or false is on when it is true", async () => {
    for (const [data, sent] of [[true, "/set/disable/flag"], [false, "/set/enable/flag"]] as const) {
        const flag = storeOf("Flag", data);
        const t = await loadTemplates({ Flag: flag.fields });
        const settings = t.settings([{ Category: "Test", Base_Name: "Flag", logics_template_id: "toggle_enable_disable", base_endpoint_name: "flag" }]);
        run(settings, "toggleFlag");
        assert.deepEqual([t.sent, flag.waits], [[[sent]], ["Flag"]], String(data));
    }
});

test("a switch whose answer is an object is on by its enabled field", async () => {
    // SteamVR's auto-launch (#1384): { available, enabled } or { available: false, reason, enabled: null }.
    for (const [data, sent] of [
        [{ available: true, enabled: true }, "/set/disable/steamvr_auto_launch"],
        [{ available: true, enabled: false }, "/set/enable/steamvr_auto_launch"],
        [{ available: false, reason: "steamvr_not_running", enabled: null }, "/set/enable/steamvr_auto_launch"],
    ] as const) {
        const t = await loadTemplates({ SteamVrAutoLaunch: { currentSteamVrAutoLaunch: { state: "ok", data }, updateSteamVrAutoLaunch: () => {},
            pendingSteamVrAutoLaunch: () => {} } });
        const settings = t.settings([{ Category: "Test", Base_Name: "SteamVrAutoLaunch", logics_template_id: "toggle_enable_disable", base_endpoint_name: "steamvr_auto_launch" }]);
        run(settings, "toggleSteamVrAutoLaunch");
        assert.deepEqual(t.sent, [[sent]], JSON.stringify(data));
    }
});

test("a setting of a template the logic does not know gets only its value and its updates", async () => {
    const odd = storeOf("Odd");
    const t = await loadTemplates({ Odd: odd.fields });
    // A template the type does not allow, given on purpose.
    const settings = t.settings([{ Category: "Test", Base_Name: "Odd", logics_template_id: unchecked<SettingLogicsEntry["logics_template_id"]>("custom"), base_endpoint_name: "odd" }]);
    assert.deepEqual(Object.keys(settings).sort(), ["currentOdd", "updateFromBackendOdd", "updateOdd"]);
});

test("only the VR settings have functions of their own", async () => {
    const t = await loadTemplates({});
    const functions = (category: string) => t.runtime.render(() => t.logics.useConfigFunctions(category));
    assert.deepEqual(Object.keys(functions("Vr")), ["sendTextToOverlay"]);
    for (const category of ["Device", "Translation", "vr", ""]) assert.deepEqual(functions(category), {}, category);
});

// --- The translation weights' list (weight_download_status) ----------------------------------

const WEIGHTS = "CTranslate2WeightTypeStatus";
const weightsOf = (s: SettingsList) => s.runtime.store.get(settingAtom(s.stores.dynamicStoreAtoms, `Atom_${WEIGHTS}`)).data;
const weights = async () => {
    const s = await loadSettingsList();
    const send = (name: string, ...args: unknown[]) => {
        const fn = fieldOf(s.category("Translation"), `${name}${WEIGHTS}`);
        assert.equal(typeof fn, "function", name);
        if (typeof fn === "function") fn(...args);
    };
    const item = (id: string): unknown => {
        const list = weightsOf(s);
        return Array.isArray(list) ? list.find((entry: unknown) => fieldOf(entry, "id") === id) : undefined;
    };
    return { s, send, item, ids: ctranslate2_weight_type_status.map(entry => entry.id) };
};

// A weight comes from the model catalog's download (#1015): the core says so, and the setting sends
// nothing of its own (#1052).
test("a weight is on the PC once the backend says it is downloaded, and the list sends nothing", async () => {
    const w = await weights();
    const [first, second, third] = w.ids;
    w.send("downloaded", { weight_type: first, downloaded: false });
    w.send("downloaded", null);
    assert.deepEqual(w.item(first), ctranslate2_weight_type_status[0], "a weight the core did not bring stays as it was");
    w.send("downloaded", { weight_type: first, downloaded: true });
    assert.deepEqual(w.item(first), { ...ctranslate2_weight_type_status[0], is_downloaded: true });
    assert.deepEqual(w.item(second), ctranslate2_weight_type_status[1], "the others stay as they were");
    w.send("downloaded", third);
    assert.deepEqual(w.item(third), { ...ctranslate2_weight_type_status[2], is_downloaded: true });
    const api = w.s.category("Translation");
    for (const name of ["download", "pending", "updateDownloadProgress", "get", "set", "setSuccess"]) {
        assert.equal(fieldOf(api, `${name}${WEIGHTS}`), undefined, name);
    }
    assert.deepEqual(w.s.sent, []);
});

test("the backend's list of downloaded weights marks the built-in ones and lists the user's own after them", async () => {
    const w = await weights();
    const [first, second] = w.ids;
    // Test data: a value that is not a boolean, given on purpose.
    w.send("updateDownloaded", unchecked<Record<string, boolean>>({ [first]: true, "user:mine": true, "user:other": "yes", unknown: true }));
    assert.equal(fieldOf(w.item(first), "is_downloaded"), true);
    assert.equal(fieldOf(w.item(second), "is_downloaded"), false, "a weight the list does not name keeps what it had");
    const list = weightsOf(w.s);
    assert.deepEqual(Array.isArray(list) ? list.slice(w.ids.length) : null,
        [{ id: "user:mine", is_custom: true, is_downloaded: true }, { id: "user:other", is_custom: true, is_downloaded: false }]);
    w.send("updateDownloaded", { [second]: true, "user:new": true, "user:other": true, "user:mine": false });
    const next = weightsOf(w.s);
    assert.deepEqual(Array.isArray(next) ? next.map(entry => [fieldOf(entry, "id"), fieldOf(entry, "is_downloaded")]) : null,
        [[first, true], [second, true], ...w.ids.slice(2).map(id => [id, false]), ["user:mine", false], ["user:other", true], ["user:new", true]],
        "the user's models keep their places, and a new one comes after them");
    w.send("updateDownloaded", { "user:other": true });
    const last = weightsOf(w.s);
    assert.deepEqual(Array.isArray(last) ? last.map(entry => fieldOf(entry, "id")) : null, [...w.ids, "user:other"],
        "the user's models the backend no longer lists leave");
});

// --- Sliders ----------------------------------------------------------------------------------

async function slider(context: TestContext, props: Partial<SliderLogicOptions> = {}) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), writes: number[] = [];
    context.onTestFinished(() => runtime.unmount());
    const { useSliderLogic } = await loadModule<typeof import("./useSettingsLogics.ts")>(new URL("./useSettingsLogics.ts", import.meta.url), runtime, {
        "@store": {}, "@logics_common": {}, "@utils": {}, 
    });
    const options: SliderLogicOptions = { variable: 0, state: "ok", min: 0, max: 1, setterFunction: (value: number) => { writes.push(value); }, ...props };
    return { options, writes, runtime, render: () => runtime.render(useSliderLogic, options) };
}
const marksOf = async (context: TestContext, props: Partial<SliderLogicOptions>) => (await slider(context, props)).render().marks;

test("a slider has marks only when it is given a step or values to label", async context => {
    assert.equal(await marksOf(context, {}), null);
    assert.deepEqual(await marksOf(context, { show_label_values: [] }), []);
    assert.deepEqual(await marksOf(context, { marks_step: 0 }), []);
    assert.deepEqual(await marksOf(context, { marks_step: -0.5, show_label_values: [0.5] }), [{ value: 0.5, label: "0.5" }]);
});

test("a step marks the scale from min to max, labelled where asked, without the sums' rounding errors", async context => {
    assert.deepEqual(await marksOf(context, { marks_step: 0.25, show_label_values: [0, 1] }),
        [{ value: 0, label: "0" }, { value: 0.25, label: "" }, { value: 0.5, label: "" }, { value: 0.75, label: "" }, { value: 1, label: "1" }]);
    // 0.1 added three times is 0.30000000000000004: the mark is 0.3, and it is not past max.
    assert.deepEqual(await marksOf(context, { min: 0, max: 0.3, marks_step: 0.1 }),
        [0, 0.1, 0.2, 0.3].map(value => ({ value, label: "" })));
    assert.deepEqual(await marksOf(context, { min: -1, max: 2000, marks_step: 500, show_label_values: [999] }),
        [{ value: -1, label: "" }, { value: 499, label: "" }, { value: 999, label: "999" }, { value: 1499, label: "" }, { value: 1999, label: "" }]);
    // A scale longer than a thousand steps stops at the thousandth.
    const long = await marksOf(context, { min: 0, max: 5000, marks_step: 1 });
    assert.equal(long?.length, 1001);
    assert.deepEqual(long?.at(-1), { value: 1000, label: "" });
});

test("values to label are marks of their own, in order, when they are on the scale", async context => {
    assert.deepEqual(await marksOf(context, { min: -1, max: 1, show_label_values: [0.5, 1, -1, 2, -1.5, 0] }),
        [-1, 0, 0.5, 1].map(value => ({ value, label: `${value}` })));
});

test("marks follow a change of the scale", async context => {
    const s = await slider(context, { marks_step: 1, max: 2 });
    assert.deepEqual(s.render().marks?.map(mark => mark.value), [0, 1, 2]);
    s.options.max = 3;
    assert.deepEqual(s.render().marks?.map(mark => mark.value), [0, 1, 2, 3]);
    s.options.min = 1;
    assert.deepEqual(s.render().marks?.map(mark => mark.value), [1, 2, 3]);
    s.options.marks_step = 2;
    assert.deepEqual(s.render().marks?.map(mark => mark.value), [1, 3]);
    s.options.show_label_values = [2];
    assert.deepEqual(s.render().marks?.map(mark => mark.label), ["", "2", ""]);
});

test("by default a slider moves freely and saves when let go; a refused save puts it back", async context => {
    const s = await slider(context, { variable: 0.2 });
    const first = s.render();
    assert.equal(first.ui_value, 0.2);
    first.onChangeFunction?.(0.4);
    assert.deepEqual([s.render().ui_value, s.writes], [0.4, []]);
    vi.advanceTimersByTime(1000);
    assert.deepEqual(s.writes, [], "moving alone saves nothing");
    s.render().onChangeCommittedFunction?.(0.6);
    assert.deepEqual(s.writes, [0.6]);
    s.options.setterFunction = async () => false;
    s.render().onChangeFunction?.(0.8);
    s.render().onChangeCommittedFunction?.(0.8);
    assert.equal(s.render().ui_value, 0.8);
    await Promise.resolve(); await Promise.resolve();
    assert.equal(s.render().ui_value, 0.2, "a save that was not sent puts the slider back to the saved value");
    s.options.setterFunction = () => true;
    s.render().onChangeFunction?.(0.9);
    s.render().onChangeCommittedFunction?.(0.9);
    await Promise.resolve(); await Promise.resolve();
    assert.equal(s.render().ui_value, 0.9);
});

test("a slider that saves while it moves waits for a pause, sends the last value, and goes back when refused", async context => {
    const s = await slider(context, { setter_timing: "on_change", variable: 1, max: 10 });
    assert.equal(s.render().onChangeCommittedFunction, null);
    s.render().onChangeFunction?.(2);
    vi.advanceTimersByTime(150);
    s.render().onChangeFunction?.(3);
    vi.advanceTimersByTime(199);
    assert.deepEqual([s.writes, s.render().ui_value], [[], 3]);
    vi.advanceTimersByTime(1);
    assert.deepEqual(s.writes, [3]);
    await Promise.resolve(); await Promise.resolve();
    assert.equal(s.render().ui_value, 3, "a save that was sent leaves the slider where it is");
    s.options.debounce_ms = 50;
    s.render().onChangeFunction?.(4);
    vi.advanceTimersByTime(50);
    assert.deepEqual(s.writes, [3, 4]);
    s.options.setterFunction = async () => false;
    s.render().onChangeFunction?.(5);
    vi.advanceTimersByTime(50);
    await Promise.resolve(); await Promise.resolve();
    assert.equal(s.render().ui_value, 1, "a refused save puts the slider back to the saved value");
});

test("a slider uses the setter it was last given", async context => {
    const later: number[] = [];
    const moving = await slider(context, { setter_timing: "on_change", debounce_ms: 10 });
    moving.render();
    moving.options.setterFunction = (value: number) => { later.push(value); };
    moving.render().onChangeFunction?.(0.5);
    vi.advanceTimersByTime(10);
    const released = await slider(context, {});
    released.render();
    released.options.setterFunction = (value: number) => { later.push(-value); };
    released.render().onChangeCommittedFunction?.(0.5);
    assert.deepEqual([moving.writes, released.writes, later], [[], [], [0.5, -0.5]]);
});

test("a slider left before its pause saves nothing", async context => {
    const s = await slider(context, { setter_timing: "on_change" });
    s.render().onChangeFunction?.(0.5);
    s.runtime.unmount();
    vi.advanceTimersByTime(1000);
    assert.deepEqual(s.writes, []);
});

test("a slider with an unknown timing has no handlers", async context => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    // A timing the type does not allow, given on purpose.
    const s = await slider(context, { setter_timing: unchecked<SliderLogicOptions["setter_timing"]>("on_release") });
    const drawn = s.render();
    assert.deepEqual([drawn.onChangeFunction, drawn.onChangeCommittedFunction], [undefined, undefined]);
});

test("the slider follows the saved value, except while the setting waits, and then runs the follow-up", async context => {
    const followUps: number[] = [];
    const s = await slider(context, { variable: 0.1, postUpdateAction: () => { followUps.push(s.options.variable); } });
    s.render();
    assert.deepEqual(followUps, [0.1]);
    s.render().onChangeFunction?.(0.5);
    s.options.state = "pending";
    s.options.variable = 0.3;
    s.render();
    assert.deepEqual([s.render().ui_value, followUps], [0.5, [0.1]], "while the setting waits the slider stays where the user put it");
    s.options.state = "ok";
    s.render();
    assert.deepEqual([s.render().ui_value, followUps], [0.3, [0.1, 0.3]]);
    s.render();
    assert.deepEqual(followUps, [0.1, 0.3], "nothing runs again while nothing changed");
    s.options.variable = 0.3;
    s.render().onChangeFunction?.(0.7);
    s.options.state = "error";
    s.render();
    assert.deepEqual([s.render().ui_value, followUps], [0.3, [0.1, 0.3, 0.3]], "a new state brings the saved value back too");
});

// --- Text fields that save by themselves (#1111) ------------------------------------------------

async function field(context: TestContext, props: Partial<SaveButtonLogicOptions> = {}) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), requests: PendingSave[] = [], deletes: number[] = [];
    context.onTestFinished(() => runtime.unmount());
    const { useSaveButtonLogic } = await loadModule<typeof import("./useSettingsLogics.ts")>(new URL("./useSettingsLogics.ts", import.meta.url), runtime, {
        "@store": {}, "@utils": {}, "@logics_common": {},
    });
    const options: SaveButtonLogicOptions = { variable: "old", state: "ok",
        // Test data: the answers carry only the fields the save reads (no endpoint).
        setFunction: waitingSave(requests),
        ...props };
    const render = () => runtime.render(useSaveButtonLogic, options);
    // The field's state as the tests read it, from a render (the save bar that listed it is gone):
    // a save is Enter, a discard is Escape.
    const entry = () => {
        const shown = render();
        const settled = shown.saveState === "saving" || shown.saveState === "save_failed";
        const edited = settled || String(shown.variable ?? "") !== String(options.variable ?? "");
        return { saveState: settled ? shown.saveState : edited ? "unsaved" : "saved", dirty: edited, edited,
            canSave: options.state !== "pending", save: () => shown.saveFunction(), discard: () => shown.revert() };
    };
    return { options, requests, deletes, runtime, render, get entry() { return entry(); } };
}

test("while its setting waits, the field cannot be saved", async context => {
    const f = await field(context, { state: "pending" });
    f.render().onChangeFunction("new");
    assert.equal(f.render().variable, "new");
    assert.equal(f.entry?.canSave, false);
    assert.equal(await f.render().saveFunction(), undefined);
    assert.deepEqual(f.requests, []);
    f.options.state = "ok";
    f.render();
    assert.equal(f.entry?.canSave, true);
});

test("a second save while one is on its way sends nothing", async context => {
    const f = await field(context);
    f.render().onChangeFunction("new");
    const saving = f.render().saveFunction();
    f.render();
    assert.equal(await f.render().saveFunction(), undefined);
    assert.equal(f.requests.length, 1);
    f.requests[0].resolve({ status: 200, result: "new" });
    await saving;
});

test("an emptied field deletes the value where it can, and saves it empty where it cannot", async context => {
    for (const empty of ["", null]) {
        const f = await field(context, { deleteFunction: async () => { f.deletes.push(1); return unchecked<Answer>({ status: 200, result: "" }); } });
        f.render().onChangeFunction(empty);
        await f.render().saveFunction();
        assert.deepEqual([f.deletes, f.requests.length], [[1], 0], JSON.stringify(empty));
        const plain = await field(context);
        plain.render().onChangeFunction(empty);
        void plain.render().saveFunction();
        assert.deepEqual(plain.requests.map(request => request.value), [""], JSON.stringify(empty));
    }
    const typed = await field(context, { deleteFunction: async () => false as const });
    typed.render().onChangeFunction(" ");
    void typed.render().saveFunction();
    assert.deepEqual(typed.requests.map(request => request.value), [" "], "a field with text is saved, not deleted");
});

// #1327: the save's wait is its request's clock, which ends with the request. An answer without a
// status (a setter of another shape; the setters give the core's line or false) leaves nothing to
// wait for: the save is not confirmed at once, as one whose answer could not be read.
test("a save answered without a status is not confirmed, and waits for nothing more", async context => {
    for (const answer of [true, null, {}, { result: "x" }]) {
        const f = await field(context);
        f.render().onChangeFunction("new");
        const saving = f.render().saveFunction();
        f.render();
        assert.equal(f.entry?.saveState, "saving", JSON.stringify(answer));
        f.requests[0].resolve(answer);
        assert.deepEqual(await saving, answer);
        f.render();
        assert.deepEqual([f.entry?.saveState, f.render().error], ["save_failed", SAVE_FAILED], JSON.stringify(answer));
        assert.equal(vi.getTimerCount(), 0, "no wait is left");
    }
});

test("only a save on its way can time out", async context => {
    const f = await field(context);
    f.render().onChangeFunction("new");
    f.render();
    vi.advanceTimersByTime(6000); f.render();
    assert.equal(f.entry?.saveState, "unsaved");
    const saving = f.render().saveFunction();
    f.render();
    f.requests[0].resolve({ status: 200, result: "new" });
    await saving;
    f.options.variable = "new";
    f.render();
    vi.advanceTimersByTime(6000); f.render();
    assert.equal(f.entry?.saveState, "saved", "an answered save does not time out later");
});

test("a save that failed stays failed until the field is edited; edited back, it is saved again", async context => {
    const f = await field(context);
    f.render().onChangeFunction("new");
    const saving = f.render().saveFunction();
    f.render();
    f.requests[0].resolve({ status: 400 });
    await saving;
    f.render();
    assert.deepEqual([f.entry?.saveState, f.entry?.dirty], ["save_failed", true]);
    f.render().onChangeFunction("old");
    f.render();
    assert.deepEqual([f.entry?.saveState, f.entry?.dirty], ["saved", false]);
});

test("while a save is on its way, edits keep it saving and the field counts as edited", async context => {
    const f = await field(context);
    f.render().onChangeFunction("new");
    const saving = f.render().saveFunction();
    f.options.variable = "new";
    f.render();
    assert.deepEqual([f.entry?.saveState, f.entry?.dirty], ["saving", true], "the backend's value is not the answer to the save");
    f.render().onChangeFunction("newer");
    f.render();
    assert.equal(f.entry?.saveState, "saving");
    f.requests[0].resolve({ status: 200, result: "new" });
    await saving;
    assert.equal(f.render().variable, "newer");
});

test("a save that fails after a newer save began leaves the newer one alone", async context => {
    const f = await field(context);
    f.render().onChangeFunction("first");
    let fail: (reason: Error) => void = () => {};
    // Its request is never answered: the save's wait runs out on its clock.
    f.options.setFunction = (_value, write) => { requestClock(write); return new Promise<Answer>((_, reject) => { fail = reject; }); };
    const first = f.render().saveFunction();
    f.render();
    vi.advanceTimersByTime(5000); f.render();
    f.options.setFunction = waitingSave(f.requests);
    const second = f.render().saveFunction();
    f.render();
    fail(new Error("late"));
    assert.equal(await first, false);
    f.render();
    assert.equal(f.entry?.saveState, "saving");
    f.requests[0].resolve({ status: 200, result: "first" });
    await second;
    f.options.variable = "first";
    f.render();
    assert.equal(f.entry?.saveState, "saved");
});

test("an untouched field follows the saved value, and an edited one keeps the edit", async context => {
    const f = await field(context);
    f.render();
    f.options.variable = "from backend";
    f.render();
    assert.equal(f.render().variable, "from backend");
    f.render().onChangeFunction("mine");
    f.options.variable = "again";
    f.render();
    assert.equal(f.render().variable, "mine");
});

test("an empty field and a value not yet known read the same", async context => {
    for (const [variable, typed] of [[null, ""], ["", null], [undefined, ""]]) {
        const f = await field(context, { variable });
        f.render().onChangeFunction(typed);
        f.render();
        assert.deepEqual([f.entry?.saveState, f.entry?.dirty], ["saved", false], `${String(variable)} and ${JSON.stringify(typed)}`);
    }
});

test("a save that throws is a failed save, and the next edit starts over", async context => {
    const f = await field(context);
    f.render().onChangeFunction("new");
    f.options.setFunction = async () => { throw new Error("transport"); };
    assert.equal(await f.render().saveFunction(), false);
    f.render();
    assert.deepEqual([f.entry?.saveState, f.render().variable], ["save_failed", "new"]);
    f.render().onChangeFunction("newer");
    f.render();
    assert.equal(f.entry?.saveState, "unsaved");
});

test("while a save is on its way, the field keeps what the user typed, also when it is the old value", async context => {
    const f = await field(context);
    f.render().onChangeFunction("new");
    void f.render().saveFunction();
    f.render().onChangeFunction("old");
    f.options.variable = "fresh";
    f.render();
    assert.equal(f.render().variable, "old");
});

test("a failed save stays failed even when the backend's value comes to match the field", async context => {
    const f = await field(context);
    f.render().onChangeFunction("new");
    const saving = f.render().saveFunction();
    f.render();
    f.requests[0].resolve({ status: 500 });
    await saving;
    f.options.variable = "new";
    f.render();
    assert.deepEqual([f.entry?.saveState, f.entry?.dirty], ["save_failed", true]);
});

// --- Text fields that save by themselves (#1111) -----------------------------------------------

const SAVE_FAILED = "config_page.auto_save.save_failed";

test("a field that saves by itself says under it when a save throws or times out", async context => {
    const thrown = await field(context, { setFunction: async () => { throw new Error("transport"); } });
    thrown.render().onChangeFunction("new");
    assert.equal(await thrown.render().saveFunction(), false);
    assert.equal(thrown.render().error, SAVE_FAILED);
    const slow = await field(context);
    slow.render().onChangeFunction("new");
    void slow.render().saveFunction();
    slow.render();
    vi.advanceTimersByTime(4999);
    assert.equal(slow.render().error, null);
    vi.advanceTimersByTime(1);
    slow.render();
    assert.equal(slow.render().error, SAVE_FAILED);
});

test("a field that saves by itself sends nothing while its setting waits or while a save is on its way", async context => {
    const waiting = await field(context, { state: "pending" });
    waiting.render().onChangeFunction("new");
    assert.equal(await waiting.render().saveFunction(), undefined);
    assert.deepEqual(waiting.requests, []);
    const busy = await field(context);
    busy.render().onChangeFunction("new");
    void busy.render().saveFunction();
    busy.render().onChangeFunction("newer");
    assert.equal(await busy.render().saveFunction(), undefined);
    assert.deepEqual(busy.requests.map(request => request.value), ["new"]);
});

test("a refused value's note goes when the saved value comes to match the field", async context => {
    const f = await field(context, { validate: value => value === "bad" ? "not that" : null });
    f.render().onChangeFunction("bad");
    await f.render().saveFunction();
    assert.equal(f.render().error, "not that");
    f.options.variable = "bad";
    f.render();
    await f.render().saveFunction();
    assert.deepEqual([f.render().error, f.requests.length], [null, 0]);
});

test("a field that saves by itself checks an emptied value as empty text", async context => {
    const checked: string[] = [];
    const f = await field(context, { validate: value => { checked.push(value); return "empty"; } });
    f.render().onChangeFunction(null);
    await f.render().saveFunction();
    f.render().onChangeFunction(undefined);
    await f.render().saveFunction();
    assert.deepEqual(checked, ["", ""]);
});

test("putting a field that saves by itself back to its saved value while a save is on its way still lets that save time out", async context => {
    const f = await field(context);
    f.render().onChangeFunction("new");
    void f.render().saveFunction();
    f.render().onChangeFunction("old");
    assert.equal(await f.render().saveFunction(), undefined);
    f.render();
    vi.advanceTimersByTime(5000);
    f.render();
    assert.equal(f.render().error, SAVE_FAILED);
});

test("while its setting waits, a field that saves by itself keeps the note on a refused value", async context => {
    const f = await field(context, { validate: value => value === "bad" ? "not that" : null });
    f.render().onChangeFunction("bad");
    await f.render().saveFunction();
    f.options.state = "pending";
    f.options.variable = "bad";
    f.render();
    await f.render().saveFunction();
    assert.equal(f.render().error, "not that");
});

// The UI's own code, tests left out.
const sources = (dir: URL): URL[] => readdirSync(dir, { withFileTypes: true }).flatMap(entry =>
    entry.isDirectory() ? sources(new URL(`${entry.name}/`, dir))
        : /\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name) ? [new URL(entry.name, dir)] : []);
// The object that starts at `start` (an opening brace), up to the brace that closes it.
const objectAt = (text: string, start: number) => {
    let depth = 0;
    for (let index = start; index < text.length; index++) {
        if (text[index] === "{") depth++;
        else if (text[index] === "}" && --depth === 0) return text.slice(start, index + 1);
    }
    assert.fail(`no end to the object at ${start}`);
};

// #1328: a field that saves by itself gives its write the inline policy, so the receive routes
// raise no notice for the refusal it says, and the save's wait for its answer (#1327). A setting's
// own setter passes them on; a function of the field's own has to pass them on too, which
// TypeScript cannot hold it to (a function with fewer parameters fits the type).
test("every field that saves by itself passes its write's policy on to the setter", () => {
    const fields = sources(new URL("../../../", import.meta.url)).flatMap(file => {
        const text = readFileSync(file, "utf8");
        return [...text.matchAll(/useSaveButtonLogic\(\{/g)].map(match => ({ file: file.pathname, options: objectAt(text, (match.index ?? 0) + match[0].length - 1) }));
    });
    assert.ok(fields.length > 20, String(fields.length));
    for (const { file, options } of fields) {
        for (const name of ["setFunction", "deleteFunction"]) {
            const given = new RegExp(`\\b${name}:\\s*([^\\n]+)`).exec(options)?.[1];
            if (given === undefined) continue;
            // A setter as it is, or an arrow that hands `write` to it.
            assert.ok(/^[\w.[\]`${}]+,?$/.test(given.trim()) || /^\(value: unknown, write: WriteOptions\) => \w+\(.*, write\),?$/.test(given.trim()),
                `${name} in ${file} passes the write on: ${given}`);
        }
    }
});

// #1332: a save not answered in time no longer holds the field. It is said under the field; an edit
// is then unsaved, a refresh is followed again, and the field saves again.
test("a save not answered in time leaves the field free to be edited, follow a refresh and save again", async context => {
    const s = await setup(context);
    s.render().onChangeFunction("first");
    const first = s.render().saveFunction(); s.render();
    vi.advanceTimersByTime(5000);
    assert.equal(s.render().saveState, "save_failed");
    assert.equal(s.render().error, "config_page.auto_save.save_failed");
    s.render().onChangeFunction("second");
    assert.deepEqual([s.render().saveState, s.render().error], ["unsaved", null], "an edit after the wait is an edit");
    s.render().revert();
    s.props.variable = "refreshed";
    assert.deepEqual([s.render().variable, s.render().saveState], ["refreshed", "saved"], "an untouched field follows a refresh");
    s.render().onChangeFunction("third");
    const third = s.render().saveFunction(); s.render();
    assert.deepEqual(s.requests.map(request => request.value), ["first", "third"]);
    // The first save's answer after all: it no longer says how the field was saved.
    s.requests[0].resolve({ status: 200, result: "first" }); await first;
    assert.deepEqual([s.render().variable, s.render().saveState], ["third", "saving"]);
    s.requests[1].resolve({ status: 200, result: "third" }); await third;
    assert.deepEqual([s.render().variable, s.render().saveState], ["third", "saved"]);
});

test("a late answer to a save not answered in time still says how it went while the field is untouched", async context => {
    const s = await setup(context);
    s.render().onChangeFunction("slow");
    const saving = s.render().saveFunction(); s.render();
    vi.advanceTimersByTime(5000);
    assert.equal(s.render().saveState, "save_failed");
    s.requests[0].resolve({ status: 200, result: "slow" }); await saving;
    assert.deepEqual([s.render().saveState, s.render().error], ["saved", null]);
});

test("the answer to a save put back changes nothing, and the field still follows a refresh", async context => {
    const s = await setup(context);
    s.render().onChangeFunction("first");
    const saving = s.render().saveFunction(); s.render();
    s.render().revert();
    s.requests[0].resolve({ status: 200, result: "first" }); await saving;
    assert.deepEqual([s.render().variable, s.render().saveState], ["old", "saved"]);
    s.props.variable = "refreshed";
    assert.equal(s.render().variable, "refreshed", "the put-back field is untouched");
});

test("an edit back to the saved value is saved again without sending, and putting back clears a refused check", async context => {
    const s = await setup(context);
    s.render().onChangeFunction("x");
    s.render().onChangeFunction("old");
    assert.equal(s.render().saveState, "unsaved");
    await s.render().saveFunction();
    assert.deepEqual([s.render().saveState, s.requests.length], ["saved", 0]);
    s.props.validate = (value: string) => value === "bad" ? "config_page.field_problem" : null;
    s.render().onChangeFunction("bad");
    await s.render().saveFunction();
    assert.equal(s.render().error, "config_page.field_problem");
    s.render().revert();
    assert.deepEqual([s.render().error, s.render().variable, s.requests.length], [null, "old", 0]);
});
