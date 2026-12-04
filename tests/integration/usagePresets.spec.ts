import { expect, test } from "./fixtures";
import type { Locator, Page } from "@playwright/test";

// The usage presets with two axes (#1569 to #1572; #1573 checks them in the browser, through the
// real core): the selector at the top of the settings menu, 「ほかのページ」, the parts the pages fold,
// and the first-run setup's first step. In English and Japanese, by the keyboard, and in a narrow
// window: nothing runs past the rail or the window, and each control shows where the focus is.

/** Nothing on the page is wider than the window: no sideways scrolling. */
const noSidewaysScroll = (page: Page) => expect.poll(() => page.evaluate(() => {
    const root = document.scrollingElement ?? document.documentElement;
    return root.scrollWidth - root.clientWidth;
})).toBeLessThanOrEqual(0);

/** Each of the elements ends inside the box: the words wrap or end in an ellipsis inside it. The
 *  rail widens over 0.12 s when the focus reaches it, so this is asked again until it has. */
const inside = (box: Locator, parts: Locator) => expect(async () => {
    const outer = await box.boundingBox();
    expect(outer).toBeTruthy();
    for (const part of await parts.all()) {
        const inner = await part.boundingBox();
        if (!outer || !inner || inner.width === 0) continue;
        expect(inner.x + inner.width, await part.textContent() ?? "").toBeLessThanOrEqual(outer.x + outer.width + 1);
    }
}).toPass({ timeout: 5_000 });

/** Opens a page of Settings from its menu, while Settings are open. */
const page_ = (page: Page, name: string) => page.getByRole("navigation").getByRole("button", { name, exact: true }).click();

/** Tab moves the focus to the control, and the browser marks it as keyboard focus. */
const reachesByTab = async (page: Page, control: Locator, presses = 12) => {
    for (let i = 0; i < presses; i++) {
        if (await control.evaluate(element => element === document.activeElement)) break;
        await page.keyboard.press("Tab");
    }
    await expect(control).toBeFocused();
    expect(await control.evaluate(element => element.matches(":focus-visible"))).toBe(true);
};

test.describe("in English, used on the desktop for translation", () => {
    test.use({ settings: { USAGE_PRESETS: ["translation"], USAGE_ENVIRONMENT: "desktop" } });

    test("the selector names both axes, opens two lists by the keyboard, and saves only what is chosen", async ({ app }) => {
        const page = app.page;
        await app.openSettings("Appearance");
        const selector = page.locator("[data-usage-presets]");
        await expect(selector).toHaveAccessibleName(/^Used for: Desktop · Translation\./);
        await selector.focus();
        await page.keyboard.press("Enter");
        await expect(selector).toHaveAttribute("aria-expanded", "true");
        const where = page.getByRole("group", { name: "Where" });
        const what = page.getByRole("group", { name: "What for" });
        await expect(where.getByRole("radio")).toHaveCount(3);
        await expect(what.getByRole("checkbox")).toHaveCount(5);
        await expect(where.getByRole("radio", { name: "Desktop", exact: true })).toBeChecked();
        // Each choice takes the keyboard focus, and shows it. Translation, the last use picked, cannot
        // be unpicked, so the focus passes it.
        await expect(what.getByRole("checkbox", { name: "Translation" })).toBeDisabled();
        await reachesByTab(page, where.getByRole("radio", { name: "Desktop", exact: true }));
        await page.keyboard.press("Tab");
        await expect(what.getByRole("checkbox", { name: "Silent (text and TTS)" })).toBeFocused();
        expect(await what.getByRole("checkbox", { name: "Silent (text and TTS)" }).evaluate(element => element.matches(":focus-visible"))).toBe(true);
        await page.keyboard.press("Space");
        await expect(selector).toHaveAccessibleName(/^Used for: Desktop · Translation, Silent \(text and TTS\)\./);
        // Each choice is the core's answer: it shows once the core has saved it.
        await where.getByRole("radio", { name: "VR", exact: true }).click();
        await expect(where.getByRole("radio", { name: "VR", exact: true })).toBeChecked();
        await expect(selector).toHaveAccessibleName(/^Used for: VR · /);
        await app.restart();
        const saved = app.settings();
        expect([saved.USAGE_PRESETS, saved.USAGE_ENVIRONMENT]).toEqual([["translation", "nonverbal"], "vr"]);
        // Nothing else was turned on by the choices.
        expect([saved.ENABLE_TRANSLATION, saved.OVERLAY_DESKTOP, saved.OVERLAY_SMALL_LOG]).not.toContain(true);
    });

    test("Advanced and Experimental wait behind More pages, and the search still finds them", async ({ app }) => {
        const page = app.page;
        await app.openSettings("Appearance");
        const menu = page.getByRole("navigation", { name: "Settings pages" });
        await expect(menu.getByRole("button", { name: "Advanced", exact: true })).toHaveCount(0);
        await expect(menu.getByRole("group", { name: "Conversation" }).getByRole("button", { name: "Talk AI", exact: true })).toBeVisible();
        await expect(menu.getByRole("group", { name: "Voice and reading" })).toHaveCount(0);
        const more = menu.getByRole("button", { name: "More pages (2)" });
        await reachesByTab(page, more, 40);
        await page.keyboard.press("Enter");
        await expect(menu.getByRole("button", { name: "Advanced", exact: true })).toBeVisible();
        await expect(menu.getByRole("button", { name: "Hide more pages" })).toHaveAttribute("aria-expanded", "true");
        await menu.getByRole("button", { name: "Hide more pages" }).click();
        await expect(menu.getByRole("button", { name: "Advanced", exact: true })).toHaveCount(0);
        // The search finds a setting on a page behind it, and opens the page.
        const search = page.getByRole("combobox", { name: "Search settings" });
        await search.fill("WebSocket");
        await page.getByRole("listbox", { name: "Matching settings" }).getByRole("option").first().click();
        await expect(menu.getByRole("button", { name: "Advanced", exact: true })).toBeVisible();
    });

    test("the APIs not set up are in one closed fold, and the search opens it on its way to a key", async ({ app }) => {
        const page = app.page;
        await app.openSettings("Translation");
        const fold = page.locator("details").filter({ has: page.locator("summary", { hasText: "Add an API or local LLM" }) });
        await expect(fold).toHaveCount(1);
        await expect(fold).toHaveJSProperty("open", false);
        await expect(fold.locator(":scope > summary")).toContainText("None set up");
        const search = page.getByRole("combobox", { name: "Search settings" });
        await search.fill("DeepL");
        await page.getByRole("listbox", { name: "Matching settings" }).getByRole("option").first().click();
        await expect(fold).toHaveJSProperty("open", true);
    });

    test("on the desktop SteamVR's part is one closed bar, Quick settings leave out the VR overlay, and nothing runs past a narrow window", async ({ app }) => {
        const page = app.page;
        await app.openSettings("Captions and VR");
        const bar = page.locator("[data-out-of-scope] details").filter({ has: page.locator("summary", { hasText: "VR headset (SteamVR)" }) });
        await expect(bar).toHaveJSProperty("open", false);
        // SteamVR's caption switches are inside it, out of sight until it is opened.
        await expect(page.locator("[data-setting-id=overlay_small_log]")).toBeHidden();
        await app.closeSettings();
        await page.getByRole("button", { name: /Quick settings/ }).click();
        const panel = page.getByRole("group", { name: "Quick settings" });
        await expect(panel.getByText("Always on top")).toBeVisible();
        await expect(panel.getByText("Subtitle overlay")).toHaveCount(0);
        await page.keyboard.press("Escape");
        // The narrow window: the icon rail, and the rail's words come back on focus without running past it.
        await page.setViewportSize({ width: 760, height: 640 });
        await app.openSettings("Appearance");
        await noSidewaysScroll(page);
        const selector = page.locator("[data-usage-presets]");
        await selector.focus();
        await page.keyboard.press("Enter");
        await expect(selector).toHaveAttribute("aria-expanded", "true");
        await inside(page.locator("nav[aria-label='Settings pages']").locator(".."), page.locator("fieldset label"));
        await noSidewaysScroll(page);
    });
});

test.describe("in Japanese, for captions and reading support in VR", () => {
    test.use({ settings: { UI_LANGUAGE: "ja", USAGE_PRESETS: ["accessibility", "voice_changer"], USAGE_ENVIRONMENT: "vr" } });

    test("the long Japanese names wrap inside the rail, and the pages bring the captions' look out", async ({ app }) => {
        const page = app.page;
        await app.openSettings("デザイン");
        const selector = page.getByRole("button", { name: /^用途：VR・ボイチェン勢、字幕・読み取り支援。/ });
        await expect(selector).toBeVisible();
        // The closed button keeps its words on one line, ending in an ellipsis rather than running out.
        expect(await selector.evaluate(element => element.scrollWidth <= element.clientWidth + 1)).toBe(true);
        await selector.click();
        await inside(selector.locator("xpath=ancestor::div[1]"), page.locator("fieldset label"));
        await noSidewaysScroll(page);
        // Captions and reading support: the log's size is above 「詳細設定」 on this page.
        const more = page.locator("details[data-advanced]");
        await expect(more).toHaveJSProperty("open", false);
        // (The main window keeps a row of its own for the log's size, out of sight here.)
        const rows = page.locator("[data-setting-id=textbox_ui_size]:visible");
        await expect(rows).toHaveCount(1);
        expect(await rows.evaluate(row => row.closest("details[data-advanced]") === null)).toBe(true);
        // The voice changer and captions: the microphone and the speaker both stay on Device.
        await page_(page, "デバイス");
        await expect(page.locator("[data-setting-id=mic_host_device]").first()).toBeAttached();
        await expect(page.locator("[data-out-of-scope]")).toHaveCount(0);
        // Captions and reading support: who speaks is offered beside Listening's model.
        await page_(page, "音声認識（ASR）");
        await expect(page.getByRole("button", { name: "話者分離のモデルを設定" })).toBeVisible();
    });
});

test.describe("a new install", () => {
    // What a new install has: the first-run setup still opens by itself once (#1572), and the
    // defaults of the uses (#1569). The fixture writes a settings file, which the core would take for
    // an update without them.
    test.use({ settings: { FIRST_RUN_SETUP_AUTO_OPEN: true, FIRST_RUN_SETUP_PENDING: true, USAGE_PRESETS: ["translation"], USAGE_ENVIRONMENT: "both" } });

    test("the setup opens by itself on the language and the uses, in the language chosen, and only once", async ({ app }) => {
        const page = app.page;
        const dialog = page.getByRole("dialog", { name: "First-run setup" });
        await expect(dialog).toBeVisible();
        await expect(dialog.getByRole("heading", { name: "Language and uses" })).toBeVisible();
        const language = dialog.getByRole("group", { name: "UI Language / 言語" });
        // Each choice is a mark beside its words, not a field: its words stay on one line.
        for (const mark of await dialog.locator("input[type=radio], input[type=checkbox]").all()) {
            const box = await mark.boundingBox();
            expect(box && box.width <= 24 && box.height <= 24, await mark.getAttribute("data-setup-use") ?? "").toBeTruthy();
        }
        const english = await language.locator("label").first().boundingBox();
        expect(english && english.height < 48).toBeTruthy();
        await reachesByTab(page, language.getByRole("radio").first(), 20);
        // Japanese applies at once: the rest of the setup is in it.
        await language.getByRole("radio", { name: /日本語/ }).click();
        const ja = page.getByRole("dialog", { name: "初期設定" });
        await expect(ja.getByRole("heading", { name: "言語と使い方" })).toBeVisible();
        // Each choice is saved as it is made: it shows once the core has it.
        await ja.getByRole("radio", { name: "デスクトップ", exact: true }).click();
        await expect(ja.getByRole("radio", { name: "デスクトップ", exact: true })).toBeChecked();
        await ja.getByRole("checkbox", { name: "無言勢", exact: true }).click();
        await expect(ja.getByRole("checkbox", { name: "無言勢", exact: true })).toBeChecked();
        // Silent alone: translation, picked by default, is unpicked now that another use is.
        await ja.getByRole("checkbox", { name: "翻訳", exact: true }).click();
        await expect(ja.getByRole("checkbox", { name: "翻訳", exact: true })).not.toBeChecked();
        await expect(ja.getByRole("checkbox", { name: "無言勢", exact: true })).toBeDisabled();
        // The display settings are offered, never ticked for the user.
        await expect(ja.locator("[data-setup-display-defaults]")).not.toBeChecked();
        await noSidewaysScroll(page);
        await ja.getByRole("button", { name: "次へ" }).click();
        await expect(ja.getByRole("heading", { name: "言語と使い方" })).toHaveCount(0);
        // The silent use: no microphone row in what was found.
        await expect(ja.getByText("マイク", { exact: true })).toHaveCount(0);
        await ja.getByRole("button", { name: "後で" }).click();
        await expect(ja).toHaveCount(0);
        await app.restart();
        // Opened by itself once: not again, and the choices were saved.
        await expect(page.getByRole("dialog")).toHaveCount(0);
        const saved = app.settings();
        expect([saved.FIRST_RUN_SETUP_AUTO_OPEN, saved.UI_LANGUAGE, saved.USAGE_ENVIRONMENT, saved.USAGE_PRESETS])
            .toEqual([false, "ja", "desktop", ["nonverbal"]]);
        expect(saved.OVERLAY_DESKTOP).not.toBe(true);
    });
});
