import type { Locator } from "@playwright/test";
import { expect, test } from "./fixtures";

// #1523 (U-25 of a usability walkthrough): in a narrow window the rail opens over the conversation
// and covered the top bar's stop and mute, so the user could not mute while it was open. The
// opened rail carries them now, under its logo row; each stays where a press reaches it, in both
// languages and at the narrowest windows the rail opens in.

// Whether a press at the middle of the control reaches it, not something drawn over it.
const reachable = (control: Locator) => control.evaluate(element => {
    const box = element.getBoundingClientRect();
    const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
    return box.width > 0 && box.right <= innerWidth && !!hit && element.contains(hit);
});

const WINDOWS = [{ width: 700, height: 700 }, { width: 420, height: 600 }];
// Their accessible names: the rail shows mute's short words, and its name stays the full one.
const LANGUAGES = [{ language: "en", stop: "Stop speech", mute: "Mute ASTAROT's audio output" },
    { language: "ja", stop: "読み上げを停止", mute: "ASTAROTの音声出力をミュート" }];

for (const size of WINDOWS) for (const words of LANGUAGES) {
    test.describe(`${words.language}, ${size.width} × ${size.height}`, () => {
        // The window is narrow from the start, as the app's narrow layout is decided when it opens.
        test.use({ settings: { UI_LANGUAGE: words.language }, viewport: size });

        test("the rail opened over the conversation keeps stop and mute within reach", async ({ app }) => {
            const page = app.page;
            const rail = page.locator("[data-sidebar-rail]");
            const stops = (where: Locator) => [where.getByRole("button", { name: words.stop, exact: true }),
                where.getByRole("button", { name: words.mute, exact: true })];
            // The icon rail leaves them to the top bar, which is in sight.
            for (const control of stops(rail)) await expect(control).toHaveCount(0);
            await page.locator("[data-sidebar-toggle]").click();
            await expect(page.getByRole("button", { name: "Close the sidebar" }).or(page.getByRole("button", { name: "サイドバーを閉じる" }))).toBeVisible();
            for (const control of stops(rail)) {
                await expect(control).toBeVisible();
                expect(await reachable(control), "a press reaches it").toBe(true);
            }
            // Pressing them does not close the rail: they are on it.
            await stops(rail)[1].click();
            await expect(page.locator("[data-sidebar-toggle]")).toHaveAttribute("aria-expanded", "true");
        });
    });
}
