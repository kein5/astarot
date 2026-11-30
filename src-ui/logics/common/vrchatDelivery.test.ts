import assert from "node:assert/strict";
import { test } from "vitest";
import { noteVrchatPresence, sentWhileVrchatMissing, VRCHAT_PRESENCE_FIELD } from "./vrchatDelivery.ts";
import type { MessageLogRow } from "../transcription/realtimeCaptionState.ts";

const row = (fields: Partial<MessageLogRow>): MessageLogRow => ({ id: "row", messages: { original: { message: "Hi", transliteration: [] }, translations: [] }, ...fields });

// #1515: a message of the user's own is noted once, when it is first seen sent, with the presence
// the main window knows then; nothing else is noted, and a later answer changes nothing.
test("the presence is noted once on each message of the user's own that left", () => {
    const rows = [row({ id: "sent", category: "sent", status: "ok" }), row({ id: "waiting", category: "sent", status: "pending" }),
        row({ id: "failed", category: "sent", status: "failed" }), row({ id: "heard", category: "received", status: "ok" }),
        row({ id: "off", category: "sent", status: "ok", delivery_reason: "vrchat_off" }),
        row({ id: "mic_off", category: "sent", status: "ok", realtime: { source: "mic", namespace: "s", generation: 1, item_id: "i", revision: 3,
            state: "outcome", outcome: "delivered", reason: "vrchat_off" } })];
    const noted = noteVrchatPresence(rows, "not_found");
    assert.deepEqual(noted.map(item => item[VRCHAT_PRESENCE_FIELD] ?? null), ["not_found", null, null, null, null, null]);
    assert.deepEqual(noted.map(sentWhileVrchatMissing), [true, false, false, false, false, false]);
    assert.equal(noteVrchatPresence(noted, "found"), noted, "noted once: a later answer changes nothing");
    // The row that was waiting is sent once VRChat is found: it says Sent.
    const later = noteVrchatPresence(noted.map(item => item.id === "waiting" ? { ...item, status: "ok" } : item), "found");
    assert.deepEqual(later.map(sentWhileVrchatMissing), [true, false, false, false, false, false]);
    assert.equal(later.find(item => item.id === "waiting")?.[VRCHAT_PRESENCE_FIELD], "found");
});

test("nothing to note gives back the same rows", () => {
    const rows = [row({ category: "received", status: "ok" }), row({ category: "sent", status: "ok", [VRCHAT_PRESENCE_FIELD]: "found" })];
    assert.equal(noteVrchatPresence(rows, "not_found"), rows);
    assert.equal(noteVrchatPresence([], "not_found").length, 0);
});
