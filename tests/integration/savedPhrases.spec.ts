// #445: a saved phrase saves through the core when focus leaves its field, as the other fields that
// save by themselves do (#1111). A phrase the core would refuse is said under the field and never
// sent. Each slot's two fields have names of their own. The page is there while the experimental
// feature is on.
import { expect, test } from "./fixtures";

test.use({ settings: { EXPERIMENTAL_FEATURES: { saved_phrases: true } } });

const phrase = (settings: Record<string, unknown>, slot: string): unknown => {
    const phrases = settings.SAVED_PHRASES;
    if (phrases === null || typeof phrases !== "object") return undefined;
    const value = (phrases as Record<string, unknown>)[slot];
    return value !== null && typeof value === "object" ? (value as Record<string, unknown>).text : undefined;
};

test("a saved phrase saves through the core, and one too long is refused under its field", async ({ app }) => {
    const page = app.page;
    await app.openSettings("Saved phrases");
    const first = page.getByLabel("Saved phrase 1", { exact: true });
    await expect(first).toBeVisible();
    await expect(page.getByLabel("Key for saved phrase 8", { exact: true })).toBeVisible();

    await first.fill("I have no mic, I talk in text");
    await first.press("Tab");
    await expect.poll(() => phrase(app.settings(), "saved_phrase_1")).toBe("I have no mic, I talk in text");

    const second = page.getByLabel("Saved phrase 2", { exact: true });
    await second.fill("x".repeat(501));
    await second.press("Tab");
    await expect(page.getByRole("alert").filter({ hasText: "This phrase is too long." })).toBeVisible();
    await expect(second).toHaveAttribute("aria-invalid", "true");
    expect(phrase(app.settings(), "saved_phrase_2") ?? "").toBe("");
    expect(phrase(app.settings(), "saved_phrase_1")).toBe("I have no mic, I talk in text");
});
