import assert from "node:assert/strict";
import { test } from "vitest";
import { loadBridgeStore } from "../test/bridgeHarness.ts";
import { loadModule } from "../test/hookHarness.ts";
import { withNotices } from "./noticeScope.ts";

// A function outside React (a receive handler, #1326) shows its notices through notices, which
// leaves the notice as the hook's showNotification does, and says nothing while the line it reads
// answers the other window (#1236).
test("a notice from outside React is the notice the hook shows, and a line of the other window shows none", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const subject = await loadModule<typeof import("./useNotificationStatus.ts")>(new URL("./useNotificationStatus.ts", import.meta.url), runtime,
        { "@store": stores, "react-toastify": { toast: {} } });
    const shown = () => runtime.store.get(stores.Atom_NotificationStatus).data;
    for (const status of ["warning", "error", "success"] as const) {
        subject.notices[status](`${status} text`, { category_id: status, hide_duration: 2000 });
        const outside = shown();
        runtime.render(subject.useNotificationStatus)[`showNotification_${status === "warning" ? "Warning" : status === "error" ? "Error" : "Success"}`](
            `${status} text`, { category_id: status, hide_duration: 2000 });
        assert.deepEqual(outside, { status, is_open: true, category_id: status, message: `${status} text`, options: { category_id: status, hide_duration: 2000 } });
        assert.deepEqual(shown(), outside, status);
    }
    subject.notices.error("plain");
    assert.deepEqual(shown(), { status: "error", is_open: true, category_id: null, message: "plain", options: {} });
    const before = shown();
    withNotices(false, () => subject.notices.warning("elsewhere"));
    assert.equal(shown(), before);
});

test("a notice is closed in place, and one that never hides is dismissed by its category", async () => {
    const { runtime, stores } = await loadBridgeStore();
    const dismissed: unknown[] = [];
    const subject = await loadModule<typeof import("./useNotificationStatus.ts")>(new URL("./useNotificationStatus.ts", import.meta.url), runtime,
        { "@store": stores, "react-toastify": { toast: { dismiss: (id: unknown) => dismissed.push(id) } } });
    const hook = runtime.render(subject.useNotificationStatus);
    hook.showNotification_Error("could not save", { category_id: "save_failed" });
    hook.closeNotification();
    assert.deepEqual(runtime.store.get(stores.Atom_NotificationStatus).data,
        { status: "error", is_open: false, category_id: "save_failed", message: "could not save", options: { category_id: "save_failed" } });
    hook.dismissNotification("save_failed");
    assert.deepEqual(dismissed, ["save_failed"]);
});
