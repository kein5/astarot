// #1564: the proxy conversation's section of the Talk AI page, with its experimental feature on,
// through the real core. A value a field refuses is said under it and never sent, and a refusal by
// the core is said there in the section's own words; Start and End keep their places; and the
// settings search finds a row of its 「詳細設定」 by its label and opens the fold on the way.
import { expect, test } from "./fixtures";

const saved = (settings: Record<string, unknown>, key: string): unknown => settings[key];

test.use({ settings: { EXPERIMENTAL_FEATURES: { talk_ai_proxy: true }, TALK_AI_PROXY_BACKEND: "local" } });

test("the proxy's fields say what is wrong under them, in their own words, and save what passes", async ({ app }) => {
    const page = app.page;
    await app.openSettings("Talk AI");
    const proxy = page.getByRole("region", { name: "Proxy conversation" });
    await expect(proxy).toBeVisible();

    // Nothing is set up yet: Start waits, and End is in its place beside it, waiting for a session.
    await expect(proxy.getByRole("button", { name: "Start proxy conversation" })).toBeDisabled();
    await expect(proxy.getByRole("button", { name: "End proxy conversation" })).toBeDisabled();

    // Six names: refused by the field's check, said under it, and not sent.
    const names = proxy.getByLabel("Call names", { exact: true });
    await names.fill("Mio, みお, mio-chan, M, Mi, Mio2");
    await names.press("Tab");
    await expect(proxy.getByRole("alert").filter({ hasText: "Call names are up to five, and these are 6." })).toBeVisible();
    await names.fill("Mio, みお");
    await names.press("Tab");
    await expect(proxy.getByRole("alert").filter({ hasText: "Call names are up to five" })).toHaveCount(0);
    await expect.poll(() => saved(app.settings(), "TALK_AI_PROXY_NAMES")).toEqual(["Mio", "みお"]);

    // An address the field takes but the core does not (outside the PC and the LAN): the core's
    // refusal is said in the address's words, not in those of the conversation's server (ws://).
    const address = proxy.getByLabel("Local server address", { exact: true });
    await app.unfold(address);
    await address.fill("http://203.0.113.5:11434/v1");
    await address.press("Tab");
    const refusal = proxy.getByRole("alert").filter({ hasText: "Enter the address of a server on your PC or in your LAN" });
    await expect(refusal).toBeVisible();
    await expect(refusal).not.toContainText("ws://");
    expect(saved(app.settings(), "TALK_AI_PROXY_LOCAL_URL") ?? "http://127.0.0.1:11434/v1").toBe("http://127.0.0.1:11434/v1");
});

test("the search finds a row of the proxy's 「詳細設定」 by its label, and opens the fold on the way", async ({ app }) => {
    const page = app.page;
    await app.openSettings("Talk AI");
    const proxy = page.getByRole("region", { name: "Proxy conversation" });
    const fold = proxy.locator("details").filter({ has: page.locator("summary", { hasText: "More settings" }) });
    await expect(fold).toHaveJSProperty("open", false);
    await page.getByRole("combobox", { name: "Search settings" }).fill("Answers in a minute");
    await page.getByRole("listbox", { name: "Matching settings" }).getByRole("option").filter({ hasText: "Answers in a minute" }).first().click();
    await expect(fold).toHaveJSProperty("open", true);
    await expect(page.locator("[data-setting-label='Answers in a minute'] select")).toBeFocused();
});
