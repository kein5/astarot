import { expect, test } from "./fixtures";
import type { Page } from "@playwright/test";

// A main switch that waits for the bundled server it started says how far the start has come and how
// long it usually takes, as the screen shows it and as screen readers are given it, and pressing it
// during the wait stops the start (#1393). The core has no speech model here, so a caption switch's
// wait is played to the page as the core reports it (`server_stage`); what the page sends is
// recorded from the socket to the core.

/** A line to the page as the core sends it. */
const coreLine = (page: Page, endpoint: string, result: unknown) =>
    page.evaluate(text => window.__coreLine?.(text), JSON.stringify({ status: 200, endpoint, result }));

/** Records the lines the page sends to the core from now on. */
const recordSent = (page: Page) => page.evaluate(() => {
    const record = window as unknown as { __sent: string[] };
    record.__sent = [];
    const send = WebSocket.prototype.send;
    WebSocket.prototype.send = function (data) {
        const frame = JSON.parse(String(data)) as { op: string; line?: string };
        if (frame.op === "write" && frame.line) record.__sent.push(frame.line);
        return send.call(this, data);
    };
});

/** The requests the page sent since recordSent, with their data. */
const sent = async (page: Page) => (await page.evaluate(() => (window as unknown as { __sent: string[] }).__sent))
    .map(line => JSON.parse(line) as { endpoint: string; data?: string })
    .map(({ endpoint, data }) => ({ endpoint, data: data === undefined ? undefined : JSON.parse(Buffer.from(data, "base64").toString("utf8")) }));

test.describe("a main switch that waits for its server", () => {
    test.use({ settings: { USAGE_PRESETS: ["all"] } });

    test("says how far the start has come, and a press stops the start", async ({ app }) => {
        const page = app.page;
        const mic = page.getByRole("switch", { name: "Mic input", exact: true });
        const row = mic.locator("xpath=ancestor::label[1]");
        const session = (stage: string | null) => ({ generation: 1, requested: false, state: "idle", server_stage: stage });

        await coreLine(page, "/get/data/realtime_asr_state", { mic: session("launching"), speaker: session(null) });
        await expect(mic).toHaveAccessibleDescription("Starting the server… Usually about 10 s");
        await expect(row).toMatchAriaSnapshot(`
          - status: "Mic input: Starting the server… Usually about 10 s"
          - switch "Mic input"
        `);
        await coreLine(page, "/get/data/realtime_asr_state", { mic: session("loading"), speaker: session(null) });
        await expect(mic).toHaveAccessibleDescription("Loading the model… Usually about 10 s");
        // The two parts are on lines of their own: the hint starts below the stage. Their text is
        // measured, not the box, which StableWords stretches to the longest words the switch may
        // show, and how many lines those take depends on the fonts.
        const line = row.getByRole("status");
        const parts = await line.evaluate(element => {
            const shown = [...element.querySelectorAll("[id$=_status] span:not([aria-hidden])")].at(-1);
            const text = shown?.firstChild;
            if (!(shown instanceof HTMLElement) || !(text instanceof Text)) return null;
            // The break is kept as the line shows it (innerText follows white-space), not only in the words.
            const breakAt = shown.innerText.includes("\n") ? text.data.indexOf("\n") : -1;
            const box = (start: number, end: number) => {
                const range = document.createRange();
                range.setStart(text, start);
                range.setEnd(text, end);
                return range.getBoundingClientRect();
            };
            // A glyph's box can be taller than the line, so the tops are compared: on one line they are the same.
            return breakAt < 0 ? { parts: 1, below: false } : { parts: 2, below: box(breakAt + 1, text.data.length).top > box(0, breakAt).top + 1 };
        });
        expect(parts).toEqual({ parts: 2, below: true });

        // A press during the wait sends the source's stop, not the switch's own OFF, which would wait
        // behind the start in the core's queue.
        // These background reads can coincide with the click.
        const statusReads = new Set([
            "/get/data/realtime_asr_state", "/get/data/voice_status",
            "/get/data/voice_route", "/get/data/direct_voice_state",
            "/get/data/resource_usage", "/get/data/resource_forecast",
        ]);
        await recordSent(page);
        await mic.click();
        await expect.poll(async () => (await sent(page)).filter(request => request.data !== undefined || !statusReads.has(request.endpoint)))
            .toEqual([{ endpoint: "/run/stop_realtime_asr", data: { source: "mic" } }]);
        // The core's answer says nothing waits any more: the line is empty again, and describes the
        // switch no more. The off switch is described by what turning it on would add (#1925).
        await expect(mic).not.toHaveAttribute("aria-describedby", /_status/);
        await expect(mic).toHaveAttribute("aria-checked", "false");
    });
});
