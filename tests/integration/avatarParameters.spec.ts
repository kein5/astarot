// #382: the avatar link starts off; turning it on saves through the core and shows its parts, and a
// parameter's name saves by itself when focus leaves its field.
import { expect, test } from "./fixtures";

const link = (settings: Record<string, unknown>): Record<string, unknown> => {
    const value = settings.AVATAR_PARAMETERS;
    return value !== null && typeof value === "object" ? value as Record<string, unknown> : {};
};

test("the avatar link turns on through the core, and a parameter's name saves by itself", async ({ app }) => {
    const page = app.page;
    await app.openSettings("VRChat");
    // In 「More settings」, closed at first: found while hidden, then unfolded.
    await app.unfold(page.getByRole("switch", { name: /^Link with your avatar's parameters/, includeHidden: true }));
    const linked = page.getByRole("switch", { name: /^Link with your avatar's parameters/ });
    await expect(linked).not.toBeChecked();
    await expect(page.getByRole("switch", { name: "Send speech", exact: true })).toHaveCount(0);
    await linked.click();
    await expect(linked).toBeChecked();
    await expect.poll(() => link(app.settings()).enabled).toBe(true);

    const name = page.getByLabel("Speaking", { exact: true });
    await expect(name).toHaveValue("ASTAROT/Speaking");
    await name.fill("Avatar/Talking");
    await name.press("Tab");
    await expect.poll(() => (link(app.settings()).names as Record<string, unknown> | undefined)?.speaking).toBe("Avatar/Talking");
    await name.fill("bad name");
    await name.press("Tab");
    await expect(page.getByRole("alert").filter({ hasText: "A name may have letters, digits" })).toBeVisible();
    expect((link(app.settings()).names as Record<string, unknown>).speaking).toBe("Avatar/Talking");
});
