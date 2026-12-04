import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { hooks, loadModule, stubGlobals } from "../test/hookHarness.ts";
import { readLocale, textAt } from "../test/locales.ts";
import type { CopyToClipboardOptions } from "./useCopyToClipboard.ts";

// The copy buttons' hook: it writes the text to the clipboard, shows "copied" for a while, and says
// when the clipboard refused the text.
async function setup(context: TestContext, writeText: (text: string) => Promise<void>, options?: CopyToClipboardOptions) {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks();
    context.onTestFinished(() => runtime.unmount());
    const written: string[] = [], notices: string[] = [];
    stubGlobals(context, { navigator: { clipboard: { writeText: (text: string) => { written.push(text); return writeText(text); } } } });
    const { useCopyToClipboard } = await loadModule<typeof import("./useCopyToClipboard.ts")>(new URL("./useCopyToClipboard.ts", import.meta.url), runtime, {
        "./useNotificationStatus": { useNotificationStatus: () => ({ showNotification_Error: (words: string) => { notices.push(words); } }) },
    });
    // No options at all, as most buttons call it, or the caller's.
    const args: [] | [CopyToClipboardOptions] = options === undefined ? [] : [options];
    const render = () => runtime.render(() => useCopyToClipboard(...args));
    return { runtime, render, written, notices };
}

test("a copy shows as copied for a second, and a press while it shows copies nothing", async context => {
    const s = await setup(context, async () => {});
    assert.equal(s.render().is_copied, false);
    await s.render().copyToClipboard("hello");
    assert.deepEqual([s.written, s.render().is_copied], [["hello"], true]);
    await s.render().copyToClipboard("again");
    assert.deepEqual(s.written, ["hello"], "a press while copied is ignored");
    vi.advanceTimersByTime(999);
    assert.equal(s.render().is_copied, true);
    vi.advanceTimersByTime(1);
    assert.equal(s.render().is_copied, false);
    await s.render().copyToClipboard("again");
    assert.deepEqual(s.written, ["hello", "again"]);
});

test("the time it shows copied is the caller's, and the timer goes when the button does", async context => {
    const s = await setup(context, async () => {}, { duration: 300 });
    await s.render().copyToClipboard("hello");
    vi.advanceTimersByTime(299);
    assert.equal(s.render().is_copied, true);
    vi.advanceTimersByTime(1);
    assert.equal(s.render().is_copied, false);
    await s.render().copyToClipboard("hello");
    assert.equal(vi.getTimerCount(), 1);
    s.runtime.unmount();
    assert.equal(vi.getTimerCount(), 0);
});

test("a refused copy says so, unless the caller says not to, and is handed to the caller", async context => {
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const refusal = new Error("denied");
    const handed: unknown[] = [];
    const shown = await setup(context, async () => { throw refusal; }, { onErrorFunction: error => { handed.push(error); } });
    await shown.render().copyToClipboard("hello");
    assert.deepEqual([shown.render().is_copied, shown.notices, handed], [false, ["common_error.copy_to_clipboard_failed"], [refusal]]);
    assert.deepEqual(errors.mock.calls[0], ["[useCopyToClipboard] copy failed", refusal]);
    for (const language of ["en", "ja"]) textAt(readLocale(language), "common_error.copy_to_clipboard_failed");
    // Not shown: the caller says it itself, and still hears of it.
    const quiet = await setup(context, async () => { throw refusal; }, { show_error_notification: false, onErrorFunction: error => { handed.push(error); } });
    await quiet.render().copyToClipboard("hello");
    assert.deepEqual([quiet.notices, handed], [[], [refusal, refusal]]);
    // Without a function of the caller's, the refusal is only said.
    const plain = await setup(context, async () => { throw refusal; });
    await plain.render().copyToClipboard("hello");
    assert.deepEqual(plain.notices, ["common_error.copy_to_clipboard_failed"]);
});
