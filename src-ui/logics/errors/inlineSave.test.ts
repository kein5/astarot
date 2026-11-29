import assert from "node:assert/strict";
import { test } from "vitest";
import { INLINE, saveInline } from "./inlineSave.ts";

// #1111, #1328: a form's save says its own refusal under the form. It is sent with the inline
// policy, so the notice is skipped for it, and the words come from its code. An accepted save
// takes the words away.
test("a form's save is sent as inline and says its refusal under the form", async () => {
    const said: (string[] | null)[] = [], sent: unknown[] = [];
    const say = (keys: string[] | null) => { said.push(keys); };
    const refusal = { status: 400, result: { error_code: "VALIDATION_INVALID_IP" } };
    assert.equal(await saveInline(write => { sent.push(write); return refusal; }, say), refusal);
    await saveInline(() => ({ status: 200, result: [] }), say);
    await saveInline(() => false, say);
    await assert.rejects(saveInline(() => { throw new Error("gone"); }, say));
    assert.deepEqual(sent, [INLINE]);
    assert.deepEqual(INLINE, { errorPolicy: "inline" });
    assert.deepEqual(said, [["backend_errors.VALIDATION_INVALID_IP", "config_page.auto_save.save_failed"], null,
        ["config_page.auto_save.save_failed"], ["config_page.auto_save.save_failed"]]);
});
