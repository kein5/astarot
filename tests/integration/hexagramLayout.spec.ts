// The tray companion's hexagram in a page the size of its window (app/companion-handle.html,
// #1500): at every edge, in English and Japanese, the common settings' card fits without
// scrolling, and every docked label lies inside the window and off the plate. The window's sizes
// are the shell's (src-tauri/src/companion.rs), read from there so that the two cannot drift.
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const SHELL = readFileSync(path.join(ROOT, "src-tauri/src/companion.rs"), "utf8");
const size = (name: string) => {
    const found = SHELL.match(new RegExp(`const ${name}: \\(f64, f64\\) = \\(([\\d.]+), ([\\d.]+)\\);`));
    if (!found) throw new Error(`${name} is not in companion.rs`);
    return { width: Number(found[1]), height: Number(found[2]) };
};
const WINDOWS = { right: size("OUT_BESIDE"), left: size("OUT_BESIDE"), top: size("OUT_ALONG"), bottom: size("OUT_ALONG") };
// The plate's radius: OPEN_RADIUS × PLATE_SCALE (CompanionHandle.tsx, hexagram.ts).
const PLATE = 58 * 1.22;

const open = async (page: Page, edge: keyof typeof WINDOWS, lang: string) => {
    const { width, height } = WINDOWS[edge];
    await page.setViewportSize({ width, height });
    await page.goto(`/companion-handle.html?edge=${edge}&width=${width}&height=${height}&lang=${lang}&blocked=1`);
    await page.locator("svg[aria-label='ASTAROT']").waitFor();
    const centre = { right: [width, height / 2], left: [0, height / 2], top: [width / 2, 0], bottom: [width / 2, height] }[edge];
    return { width, height, cx: centre[0], cy: centre[1] };
};

// The pointer rests on an element's middle long enough for its dock to open (AIM_MS, 180 ms).
const rest = async (page: Page, x: number, y: number) => {
    await page.mouse.move(x, y);
    await page.waitForTimeout(300);
};

for (const lang of ["en", "ja"]) {
    for (const edge of ["right", "left", "top", "bottom"] as const) {
        test(`the hexagram at the ${edge} edge keeps its labels inside its window and off its plate (${lang})`, async ({ page }) => {
            const { width, height, cx, cy } = await open(page, edge, lang);
            // The common settings of the middle.
            await rest(page, cx + (edge === "right" ? -10 : edge === "left" ? 10 : 0), cy + (edge === "top" ? 10 : edge === "bottom" ? -10 : 0));
            const card = page.getByRole("group", { name: lang === "ja" ? "共通の設定" : "Common settings" });
            await card.waitFor();
            await page.waitForTimeout(250);
            const fit = await card.evaluate(element => ({ scroll: element.scrollHeight, client: element.clientHeight, box: element.getBoundingClientRect().toJSON() }));
            expect(fit.scroll, `the card's ${fit.scroll} px fit in its ${fit.client} px`).toBeLessThanOrEqual(fit.client + 1);
            expect(fit.box.top).toBeGreaterThanOrEqual(0);
            expect(fit.box.bottom).toBeLessThanOrEqual(height);
            expect(fit.box.left).toBeGreaterThanOrEqual(0);
            expect(fit.box.right).toBeLessThanOrEqual(width);
            // Each triangle that faces the screen, its label docked out.
            const points = page.locator("polygon[aria-hidden='false']");
            await page.mouse.move(edge === "right" ? 1 : width - 1, edge === "bottom" ? 1 : height - 1);
            await page.waitForTimeout(250);
            for (let index = 0; index < await points.count(); index++) {
                const point = points.nth(index);
                const box = await point.boundingBox();
                if (!box) throw new Error("a triangle without a box");
                // Into the triangle, from outside the star.
                await page.mouse.move(edge === "right" ? 1 : width - 1, edge === "bottom" ? 1 : height - 1);
                await page.waitForTimeout(100);
                await rest(page, box.x + box.width / 2, box.y + box.height / 2);
                const label = page.locator("button[data-side]");
                await label.waitFor();
                await page.waitForTimeout(250);
                const docked = await label.evaluate(element => element.getBoundingClientRect().toJSON());
                const name = `label ${index} at ${JSON.stringify(docked)}`;
                expect(docked.left, name).toBeGreaterThanOrEqual(0);
                expect(docked.top, name).toBeGreaterThanOrEqual(0);
                expect(docked.right, name).toBeLessThanOrEqual(width);
                expect(docked.bottom, name).toBeLessThanOrEqual(height);
                const near = Math.hypot(Math.max(docked.left - cx, 0, cx - docked.right), Math.max(docked.top - cy, 0, cy - docked.bottom));
                expect(near, name).toBeGreaterThanOrEqual(PLATE - 0.5);
            }
        });
    }
}
