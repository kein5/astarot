import assert from "node:assert/strict";
import { test } from "vitest";
import { coreDefaults } from "../../test/settingsHarness.ts";
import { DESKTOP_CAPTION_FIELDS, OVERLAY_LOG_FIELDS, fieldChanges } from "./fieldChanges.ts";

// The core refuses a request without every field of the setting (`exactly` in protocol/input.rs),
// so the lists are the fields of the core's defaults (tools/spec_core_catalog.json).
const fieldsOf = (key: string): string[] => {
    const value = coreDefaults.get(key);
    assert.ok(typeof value === "object" && value !== null, `the core keeps ${key} as an object`);
    return Object.keys(value);
};

test("the lists name the fields of the core's settings, in their order", () => {
    assert.deepEqual([...DESKTOP_CAPTION_FIELDS], fieldsOf("OVERLAY_DESKTOP_SETTINGS"));
    assert.deepEqual([...OVERLAY_LOG_FIELDS], fieldsOf("OVERLAY_SMALL_LOG_SETTINGS"));
    assert.deepEqual([...OVERLAY_LOG_FIELDS], fieldsOf("OVERLAY_LARGE_LOG_SETTINGS"));
});

test("a request gives the changed fields and leaves the others at null", () => {
    assert.deepEqual(fieldChanges(DESKTOP_CAPTION_FIELDS, { font_size: 32 }),
        { position: null, font_size: 32, display_duration: null, opacity: null });
    assert.deepEqual(fieldChanges(DESKTOP_CAPTION_FIELDS, { position: "top", opacity: 0 }),
        { position: "top", font_size: null, display_duration: null, opacity: 0 });
    assert.deepEqual(fieldChanges(DESKTOP_CAPTION_FIELDS, {}), { position: null, font_size: null, display_duration: null, opacity: null });
    // A field given as undefined is not a change.
    assert.deepEqual(fieldChanges(["x_pos", "tracker"], { x_pos: undefined, tracker: "HMD" }), { x_pos: null, tracker: "HMD" });
});
