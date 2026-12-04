import { expect, test } from "./fixtures";

// The first-run setup's foot (#1525): in a window shorter than the setup, the sections scroll and
// the consent, Later and Start setup stay at the dialog's foot, so the step to take is in view from
// the top of the setup to its end. Nothing is downloaded: the consent is not given. The setup is
// still suggested, so the line that ends the suggestion is at the foot too.
test.use({ settings: { FIRST_RUN_SETUP_PENDING: true } });

test("the consent and the setup's buttons stay at the dialog's foot while the sections scroll", async ({ app }) => {
    const page = app.page;
    await page.setViewportSize({ width: 870, height: 654 });
    await page.getByRole("button", { name: "Open First-run setup" }).first().click();
    const dialog = page.getByRole("dialog", { name: "First-run setup" });
    // It opens on the language and the uses (#1572), whose Later and Next are at the foot too.
    const next = dialog.getByRole("button", { name: "Next" });
    await expect(next).toBeInViewport();
    await next.click();
    const consent = dialog.getByRole("checkbox", { name: /I have checked the licenses and sizes/ });
    const later = dialog.getByRole("button", { name: "Later" });
    const start = dialog.getByRole("button", { name: "Start setup" });
    const dontShow = dialog.getByRole("button", { name: /^Stop highlighting "Open First-run setup" on the first screen$/ });
    await expect(start).toBeDisabled();
    // The setup is taller than the window here, or the test would prove nothing.
    expect(await dialog.evaluate(element => element.scrollHeight > element.clientHeight + 100)).toBe(true);
    const inView = async () => {
        const frame = await dialog.boundingBox();
        expect(frame).toBeTruthy();
        if (!frame) return;
        for (const part of [consent, later, start, dontShow]) {
            const box = await part.boundingBox();
            expect(box).toBeTruthy();
            if (!box) return;
            expect(box.y).toBeGreaterThanOrEqual(frame.y);
            expect(box.y + box.height).toBeLessThanOrEqual(frame.y + frame.height);
        }
        // Later and Start setup share one row, Later first.
        const [laterBox, startBox] = [await later.boundingBox(), await start.boundingBox()];
        expect(laterBox && startBox && Math.abs(laterBox.y - startBox.y) < 2 && laterBox.x < startBox.x).toBe(true);
    };
    for (const top of [0, 300, 1e6]) {
        await dialog.evaluate((element, value) => { element.scrollTop = value; }, top);
        await inView();
    }
    // Under the foot, the sections still reach their end: the last section above the foot is not
    // hidden under it once scrolled to the bottom.
    const footTop = (await later.boundingBox())?.y ?? 0;
    const lastText = await dialog.getByText(/^Total /).boundingBox();
    expect(lastText && lastText.y + lastText.height <= footTop).toBe(true);
    await consent.check();
    await expect(start).toBeEnabled();
});
