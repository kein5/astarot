import { expect, test } from "./fixtures";
import type { Page } from "@playwright/test";

// The state line under a main switch's name (#1314, M-5) is read as it is shown (#1366): it is in
// the accessibility tree, as a status that names the switch before its words, and the switch is
// described by its words. It was drawn and left out of the tree. The core has no speech model
// here, so the caption sessions' states are played to the page as the core sends them.

/** A line to the page as the core sends it. */
const coreLine = (page: Page, endpoint: string, result: unknown) =>
    page.evaluate(text => window.__coreLine?.(text), JSON.stringify({ status: 200, endpoint, result }));

// A caption session as /get/data/realtime_asr_state reports it; not asked to run, so the page does
// not ask the core for it again.
const session = (state: string, generation = 1) => ({ generation, requested: false, state });

/** Chromium's own accessibility tree, the one WebView2 gives screen readers on Windows. For each
 *  switch: its description, and the statuses in its row (its label), with their words as the
 *  browser reads them (from the layout) and how it tells their changes. Playwright's snapshots are
 *  built from the page's elements instead. */
const blinkRows = async (page: Page) => {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Accessibility.enable");
    const { nodes } = await cdp.send("Accessibility.getFullAXTree");
    type Node = (typeof nodes)[number];
    const byId = new Map(nodes.map(node => [node.nodeId, node]));
    const parentOf = new Map(nodes.flatMap(node => (node.childIds ?? []).map(id => [id, node] as const)));
    const childrenOf = (node: Node) => (node.childIds ?? []).map(id => byId.get(id)).filter(child => child !== undefined);
    const below = (node: Node): Node[] => childrenOf(node).flatMap(child => [child, ...below(child)]);
    const words = (node: Node): string => !node.ignored && node.role?.value === "StaticText" ? String(node.name?.value ?? "")
        : childrenOf(node).map(words).join("");
    const told = (node: Node, name: string) => node.properties?.find(property => property.name === name)?.value.value;
    const rowOf = (node: Node) => {
        for (let at = parentOf.get(node.nodeId); at; at = parentOf.get(at.nodeId)) if (at.role?.value === "LabelText") return at;
        return undefined;
    };
    return Object.fromEntries(nodes.filter(node => !node.ignored && node.role?.value === "switch").map(node => {
        const row = rowOf(node);
        const lines = row ? below(row).filter(part => !part.ignored && part.role?.value === "status") : [];
        return [String(node.name?.value), { description: String(node.description?.value ?? ""),
            lines: lines.map(line => ({ words: words(line).replace(/\s+/g, " "), live: told(line, "live"), atomic: told(line, "atomic") })) }];
    }));
};

test.describe("a main switch's state line", () => {
    // Every switch in sight, as after an update.
    test.use({ settings: { USAGE_PRESETS: ["all"] } });

    for (const rail of ["wide", "icon"] as const) test(`is read as it is shown, in the ${rail} rail`, async ({ app, browserName }) => {
        const page = app.page;
        // In the browser's own tree, a caption switch's row has one line, a polite status told
        // whole, whose words name the switch with a space before its state; the switch is described
        // by the state alone. The tree follows the page a moment later: it is read until it agrees.
        const inBlink = async (said: Record<string, string>) => {
            if (browserName !== "chromium") return;
            await expect(async () => {
                const rows = await blinkRows(page);
                for (const [name, words] of Object.entries(said)) expect(rows[name], name).toEqual({ description: words,
                    lines: [{ words: words && `${name}: ${words}`, live: "polite", atomic: true }] });
            }).toPass();
        };
        if (rail === "icon") {
            await coreLine(page, "/set/enable/main_window_sidebar_compact_mode", true);
            await expect(page.locator("[data-feature-settings]")).toHaveCount(0);
        }
        const mic = page.getByRole("switch", { name: "Mic input", exact: true });
        const listening = page.getByRole("switch", { name: "Listening", exact: true });
        // The row whose label the switch is (D-19), as the accessibility tree has it.
        const row = (control: typeof mic) => control.locator("xpath=ancestor::label[1]");
        // Nothing to say while the captions are off: the line is in the page, empty for screen
        // readers (the words it keeps room for are hidden), so its first words are told.
        const line = (control: typeof mic) => row(control).getByRole("status");
        await expect(line(mic)).toHaveCount(1);
        await expect(line(listening)).toHaveCount(1);
        // The empty line does not describe the switch. An off switch that says nothing of itself is
        // described by what turning it on would add (#1925) once that has come.
        await expect(mic).not.toHaveAttribute("aria-describedby", /_status/);
        expect(await line(mic).ariaSnapshot()).toBe("- status");

        await coreLine(page, "/set/enable/transcription_send", true);
        await coreLine(page, "/set/enable/transcription_receive", true);
        await coreLine(page, "/get/data/realtime_asr_state", { mic: session("starting"), speaker: session("starting") });
        await expect(mic).toHaveAccessibleDescription("Starting captions");
        await expect(listening).toHaveAccessibleDescription("Starting captions");
        await expect(row(mic)).toMatchAriaSnapshot(`
          - status: "Mic input: Starting captions"
          - switch "Mic input"
        `);
        await inBlink({ "Mic input": "Starting captions", Listening: "Starting captions" });

        // Listening stops on an error and its switch goes off; Mic input's captions run.
        await coreLine(page, "/get/data/realtime_asr_state", { mic: session("ready"), speaker: session("failed") });
        await coreLine(page, "/set/disable/transcription_receive", false);
        await expect(listening).toHaveAttribute("aria-checked", "false");
        await expect(listening).toHaveAccessibleDescription("Stopped on an error");
        await expect(row(listening)).toMatchAriaSnapshot(`
          - status: "Listening: Stopped on an error"
          - switch "Listening"
        `);
        // Running: Mic input says that it hears the microphone (#1516), and nothing is left of the
        // starting words.
        await expect(mic).toHaveAccessibleDescription("Hearing the microphone");
        await expect(row(mic)).toMatchAriaSnapshot(`
          - status: "Mic input: Hearing the microphone"
          - switch "Mic input"
        `);
        await inBlink({ "Mic input": "Hearing the microphone", Listening: "Stopped on an error" });
        // The tree holds each state once: only Listening says it stopped.
        expect((await page.locator("body").ariaSnapshot()).match(/Stopped on an error/g)).toHaveLength(1);
    });
});
