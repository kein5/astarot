import assert from "node:assert/strict";
import { test } from "vitest";
import { settingCodecs } from "./settings.ts";

// Which answers of a setting are checked (#1334): those of a setting whose value is an object,
// by the routes its template has (settingAnswers.ts), and the hotkeys'.
test("a setting whose value is an object has its read, its write and the change the core sends checked", () => {
    const codecs = settingCodecs([
        { base_endpoint_name: "panel", logics_template_id: "get_set", default_value: { x: 0 }, add_endpoint_run_array: ["from_backend"] },
        { base_endpoint_name: "layout", logics_template_id: "get_only", default_value: { x: 0 } },
        { base_endpoint_name: "listed", logics_template_id: "get_list", default_value: { x: 0 } },
        { base_endpoint_name: "sent", logics_template_id: "get_set", default_value: { x: 0 }, add_endpoint_run_array: ["to_backend"] },
        { base_endpoint_name: "devices", logics_template_id: "get_set", default_value: {}, response_transform: "arrayToObject" },
        { base_endpoint_name: "volume", logics_template_id: "get_set", default_value: 1 },
        { base_endpoint_name: "chosen", logics_template_id: "get_set", default_value: null },
    ]);
    assert.deepEqual(Object.keys(codecs).sort(), ["/get/data/hotkeys", "/get/data/layout", "/get/data/listed", "/get/data/panel", "/get/data/sent",
        "/run/panel", "/set/data/hotkeys", "/set/data/panel", "/set/data/sent"]);
    for (const endpoint of ["/get/data/panel", "/set/data/panel", "/run/panel"]) {
        assert.deepEqual(codecs[endpoint].decode({ x: "1" }), { ok: false, error: "answer.x is not a number" }, endpoint);
        assert.deepEqual(codecs[endpoint].decode({ x: 1, y: 2 }), { ok: true, value: { x: 1, y: 2 } }, endpoint);
    }
});

// The settings with a rule of their own keep it whatever their default says.
test("the theme, the caption window's place and the log folder keep their own rules", () => {
    const codecs = settingCodecs(["theme", "overlay_desktop_placement", "path_logs"].map(name => ({
        base_endpoint_name: name, logics_template_id: "get_set", default_value: {} })));
    const error = (endpoint: string, value: unknown) => { const decoded = codecs[endpoint].decode(value); return decoded.ok ? null : decoded.error; };
    assert.equal(error("/get/data/theme", { preset: "a", custom: { base: "#000000", accent: "#FFFFFF" } }), null);
    assert.equal(error("/get/data/theme", { preset: "a", custom: { base: "#000000" } }), "answer.custom.accent is not a colour");
    assert.deepEqual([{ x: null, y: null }, { x: 0, y: -12 }].map(value => error("/set/data/overlay_desktop_placement", value)), [null, null]);
    assert.equal(error("/get/data/overlay_desktop_placement", { x: 1, y: null }), "answer.y is not a whole number");
    assert.deepEqual([{ path: "a", error_code: null }, { path: "a", error_code: "log_directory_invalid" }].map(value => error("/get/data/path_logs", value)),
        [null, null]);
    assert.equal(error("/get/data/path_logs", { error_code: null }), "answer.path is not a string");
});
