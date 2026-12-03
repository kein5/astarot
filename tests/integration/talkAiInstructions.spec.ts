// #1504: the Talk AI page's instructions, through the real core. Instructions the field's check
// refuses are said under the field in the field's own words, not in those of the conversation's
// server (ws://), and are never sent; instructions that pass are saved.
import { expect, test } from "./fixtures";

test("instructions over 1,000 characters are refused under the field in its own words, and ones that pass are saved", async ({ app }) => {
    const page = app.page;
    await app.openSettings("Talk AI");
    const field = page.getByLabel("Instructions", { exact: true });
    await app.unfold(field);

    await field.fill("あ".repeat(1001));
    await field.press("Tab");
    const refusal = page.getByRole("alert").filter({ hasText: "Instructions are up to 1,000 characters, and these are 1001." });
    await expect(refusal).toBeVisible();
    await expect(refusal).not.toContainText("ws://");
    expect(app.settings().TALK_AI_INSTRUCTIONS ?? "").toBe("");

    await field.fill("Answer briefly in Japanese.");
    await field.press("Tab");
    await expect(page.getByRole("alert").filter({ hasText: "Instructions are up to" })).toHaveCount(0);
    await expect.poll(() => app.settings().TALK_AI_INSTRUCTIONS).toBe("Answer briefly in Japanese.");
});
