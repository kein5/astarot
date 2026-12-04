import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { test } from "vitest";
import { loadRecordedRoutes } from "../test/routeRecorder.ts";

// The UI's routes as the IPC reference names them (docs/spec/reference/ipc-endpoints.md, #1326):
// each endpoint the receive routes take a 200 answer on, and the function that takes it
// ("useVoice.updateStatus"), or null for a route that only takes its answer. tools/spec_catalog.py
// reads this file instead of reading the routes' sources as text (decided on 2026-11-29, ★7 (a)).
// The routes are the running ones, the settings' among them; `mise run spec` writes the file again
// (VRCT_UI_ROUTES_WRITE=1), and this test fails while the committed file differs.
const FILE = new URL("./route_manifest.json", import.meta.url);

test("route_manifest.json lists the routes the UI receives on, each with its receiver", async () => {
    const { routeTable } = await loadRecordedRoutes({ settings: true });
    const routes = Object.fromEntries(routeTable.map(({ endpoint, hook_name, method_name }): [string, string | null] =>
        [endpoint, hook_name === null ? null : `${hook_name}.${method_name}`]).sort(([left], [right]) => left < right ? -1 : 1));
    const text = `${JSON.stringify({ routes }, null, 2)}\n`;
    if (process.env.VRCT_UI_ROUTES_WRITE === "1") writeFileSync(FILE, text);
    assert.equal(readFileSync(FILE, "utf8"), text, "src-ui/logics/ipc/route_manifest.json is not the UI's routes; run `mise run spec`");
    // The settings take most answers; a table that lost them would still be written.
    assert.ok(Object.keys(routes).length > 400, String(Object.keys(routes).length));
});
