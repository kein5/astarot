// #382: the avatar link is an experimental feature that starts off; turning it on saves through the
// core and shows its parts under its switch, and a parameter's name saves by itself when focus
// leaves its field.
import { expect, test } from "./fixtures";

const saved = (settings: Record<string, unknown>, key: string): Record<string, unknown> => {
    const value = settings[key];
    return value !== null && typeof value === "object" ? value as Record<string, unknown> : {};
};

test("the avatar link turns on from the experimental features, and a parameter's name saves by itself", async ({ app }) => {
    const page = app.page;
    await app.openSettings("Experimental");
    const linked = page.getByRole("switch", { name: /^Link with your avatar's parameters/ });
    await expect(linked).not.toBeChecked();
    await expect(page.getByRole("switch", { name: "Send the app's state", exact: true })).toHaveCount(0);
    await linked.click();
    await expect(linked).toBeChecked();
    await expect.poll(() => saved(app.settings(), "EXPERIMENTAL_FEATURES").avatar_parameters).toBe(true);
    await expect(page.getByRole("switch", { name: "Send the app's state", exact: true })).toBeChecked();

    const name = page.getByLabel("Speaking", { exact: true });
    await expect(name).toHaveValue("ASTAROT/Speaking");
    await name.fill("Avatar/Talking");
    await name.press("Tab");
    await expect.poll(() => (saved(app.settings(), "AVATAR_PARAMETERS").names as Record<string, unknown> | undefined)?.speaking).toBe("Avatar/Talking");
    await name.fill("bad name");
    await name.press("Tab");
    await expect(page.getByRole("alert").filter({ hasText: "A name may have letters, digits" })).toBeVisible();
    expect((saved(app.settings(), "AVATAR_PARAMETERS").names as Record<string, unknown>).speaking).toBe("Avatar/Talking");
});
