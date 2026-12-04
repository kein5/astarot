// The AI's avatar window (#977, app/avatar-overlay.html): a VRM file is drawn under the app's own
// content security policy, which loads nothing but the app's files (no blob: images), and the cues
// move it. The page is the size of the window at 40% of a 1080p screen (avatar_overlay.rs).
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const CONFIG = JSON.parse(readFileSync(path.join(ROOT, "src-tauri/tauri.conf.json"), "utf8"));
const CSP = Object.entries(CONFIG.app.security.csp as Record<string, string | string[]>)
    .map(([directive, sources]) => `${directive} ${Array.isArray(sources) ? sources.join(" ") : sources}`).join("; ");

test("the avatar draws a VRM file under the app's content security policy and moves with the cues", async ({ page }) => {
    const violations: string[] = [];
    await page.exposeFunction("reportViolation", (text: string) => { violations.push(text); });
    await page.addInitScript(() => {
        document.addEventListener("securitypolicyviolation", event => {
            (window as unknown as { reportViolation: (text: string) => void }).reportViolation(`${event.violatedDirective} ${event.blockedURI}`);
        });
    });
    // The app's policy, as the shell serves its pages with it.
    await page.route("**/*", async route => {
        const response = await route.fetch();
        await route.fulfill({ response, headers: { ...response.headers(), "content-security-policy": CSP } });
    });
    await page.setViewportSize({ width: 310, height: 413 });
    await page.goto("/avatar-overlay.html");
    const body = page.locator("body");
    await expect(body).toHaveAttribute("data-avatar", /^(loaded|failed:.*)$/);
    const webgl = await page.evaluate(() => Boolean(document.createElement("canvas").getContext("webgl2") ?? document.createElement("canvas").getContext("webgl")));
    test.skip(!webgl, "This browser has no WebGL here: the avatar reports that it cannot draw, which the unit tests check.");
    await expect(body).toHaveAttribute("data-avatar", "loaded");

    // The model fills a good part of the window, and the rest stays see-through.
    await page.evaluate(() => (window as unknown as { avatarCount: () => void }).avatarCount());
    await expect(body).toHaveAttribute("data-drawn", /^\d+$/);
    const drawn = Number(await body.getAttribute("data-drawn"));
    const all = 310 * 413 * (await page.evaluate(() => window.devicePixelRatio)) ** 2;
    expect(drawn).toBeGreaterThan(all * 0.1);
    expect(drawn).toBeLessThan(all * 0.9);

    // Speaking with a happy answer: the test model's `happy` widens its head and `aa` makes it taller,
    // so the frame paints clearly more than the idle sway alone would change.
    const frames = 50;
    await page.evaluate(frames => (window as unknown as { avatarCue: (cue: unknown) => void }).avatarCue({
        state: "speaking", emotion: "happy", emotion_weight: 1,
        tone: { frame_ms: 40, level: Array(frames).fill(0.9), pitch: Array(frames).fill(220), brightness: Array(frames).fill(0.42) } }), frames);
    await expect.poll(async () => {
        await page.evaluate(() => { document.body.dataset.drawn = ""; (window as unknown as { avatarCount: () => void }).avatarCount(); });
        await expect(body).toHaveAttribute("data-drawn", /^\d+$/);
        return Number(await body.getAttribute("data-drawn")) - drawn;
    }).toBeGreaterThan(all * 0.03);
    expect(violations).toEqual([]);
});
