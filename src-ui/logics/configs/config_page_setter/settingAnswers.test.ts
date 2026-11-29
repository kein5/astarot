import assert from "node:assert/strict";
import { test } from "vitest";
import { settingAnswers, settingRoutes } from "./settingAnswers.ts";
import type { RoutedSetting } from "./settingAnswers.ts";
import type { SettingLogicsEntry } from "./useSettingsLogics.ts";

// The endpoints each template takes answers on, and the function of the setting that takes each
// (#1326): the settings register them for their category (ui_config_setter.ts).
const setting = (logics_template_id: string, more: Partial<RoutedSetting> = {}): RoutedSetting =>
    ({ Base_Name: "Thing", base_endpoint_name: "thing", logics_template_id, ui_template_id: "select", ...more });

test("each template takes its answers on its own endpoints", () => {
    const routes = (s: RoutedSetting) => settingRoutes(s).map(([endpoint, name]) => `${endpoint} ${name}`);
    assert.deepEqual(routes(setting("get_list")), ["/get/data/thing updateFromBackendThing"]);
    assert.deepEqual(routes(setting("get_only", { add_endpoint_run_array: ["from_backend"] })),
        ["/run/thing updateFromBackendThing", "/get/data/thing updateFromBackendThing"]);
    assert.deepEqual(routes(setting("get_only", { add_endpoint_run_array: ["to_backend"] })), ["/get/data/thing updateFromBackendThing"]);
    assert.deepEqual(routes(setting("get_set")), ["/get/data/thing updateFromBackendThing", "/set/data/thing setSuccessThing"]);
    assert.deepEqual(routes(setting("get_set_delete")),
        ["/get/data/thing updateFromBackendThing", "/delete/data/thing deleteSuccessThing", "/set/data/thing setSuccessThing"]);
    // A switch saves with /set/enable/ and /set/disable/, whether its template or only its drawing is one.
    const toggled = ["/get/data/thing updateFromBackendThing", "/set/data/thing setSuccessThing",
        "/set/enable/thing setSuccessThing", "/set/disable/thing setSuccessThing"];
    assert.deepEqual(routes(setting("toggle_enable_disable")), toggled);
    assert.deepEqual(routes(setting("get_set", { ui_template_id: "toggle" })), toggled);
    assert.deepEqual(routes(setting("weight_download_status")), ["/get/data/thing updateFromBackendThing", "/set/data/thing setSuccessThing",
        "/get/data/selectable_thing_type_dict updateDownloadedThing", "/run/download_progress_thing updateDownloadProgressThing",
        "/run/downloaded_thing downloadedThing", "/run/pending_thing pendingThing", "/run/download_thing downloadedThing"]);
});

test("each template has the functions its routes name, under those names", () => {
    const entry = (logics_template_id: SettingLogicsEntry["logics_template_id"]): SettingLogicsEntry =>
        ({ Category: "Device", Base_Name: "Thing", base_endpoint_name: "thing", logics_template_id });
    const names = (template: SettingLogicsEntry["logics_template_id"]) => Object.entries(settingAnswers(entry(template), () => {}))
        .map(([key, answer]) => { assert.equal(answer.name, key); return key; });
    assert.deepEqual(names("get_list"), ["updateFromBackendThing"]);
    assert.deepEqual(names("get_only"), ["updateFromBackendThing"]);
    for (const template of ["get_set", "toggle_enable_disable"] as const) assert.deepEqual(names(template), ["updateFromBackendThing", "setSuccessThing"]);
    assert.deepEqual(names("get_set_delete"), ["updateFromBackendThing", "setSuccessThing", "deleteSuccessThing"]);
    assert.deepEqual(names("weight_download_status"), ["updateFromBackendThing", "setSuccessThing",
        "updateDownloadProgressThing", "updateDownloadedThing", "pendingThing", "downloadedThing"]);
});
