// #1504: the Talk AI page's text fields, through the real core. A value the field's check refuses is
// said under the field in the field's own words, not in those of the conversation's server
// (ws://), and is never sent; a value that passes is saved. The instructions came first (PR #1785);
// the voice and Gemini Live's model followed (decided on 2026-12-03 in PR #1785).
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

test("a voice or a Gemini Live model that is not a name of the service's is refused under its field in its own words, and a name is saved", async ({ app }) => {
    const page = app.page;
    await app.openSettings("Talk AI");

    const voice = page.getByLabel("Voice", { exact: true });
    await app.unfold(voice);
    await voice.fill("marin 2");
    await voice.press("Tab");
    const voiceRefusal = page.getByRole("alert").filter({ hasText: "Enter the voice's name as the service lists it" });
    await expect(voiceRefusal).toBeVisible();
    await expect(voiceRefusal).not.toContainText("ws://");
    expect(app.settings().TALK_AI_VOICE ?? "").toBe("");
    await voice.fill("marin");
    await voice.press("Tab");
    await expect(voiceRefusal).toHaveCount(0);
    await expect.poll(() => app.settings().TALK_AI_VOICE).toBe("marin");

    const model = page.getByLabel("Gemini Live model", { exact: true });
    await app.unfold(model);
    await model.fill("models/");
    await model.press("Tab");
    const modelRefusal = page.getByRole("alert").filter({ hasText: "Enter the model's name as Google lists it" });
    await expect(modelRefusal).toBeVisible();
    await expect(modelRefusal).not.toContainText("ws://");
    expect(app.settings().TALK_AI_GEMINI_MODEL ?? "").toBe("");
    await model.fill("models/test-live-model");
    await model.press("Tab");
    await expect(modelRefusal).toHaveCount(0);
    await expect.poll(() => app.settings().TALK_AI_GEMINI_MODEL).toBe("models/test-live-model");
});
