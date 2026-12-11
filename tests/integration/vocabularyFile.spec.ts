import { readFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "./fixtures";

// #2134: the term dictionary exported to a file by the core and imported again by the settings
// page is the same dictionary. The file's notes start with "#", so a term whose written form
// starts with "#" is written with a "\" before it and read back without it.
test("a dictionary exported to a file and imported again is the same, with terms that start with #", async ({ app }) => {
    const page = app.page;
    const vocabulary = () => (app.settings().REALTIME_ASR_SETTINGS as { vocabulary?: unknown } | undefined)?.vocabulary;
    await app.openSettings("Speech recognition (ASR)");

    // Terms added as a user adds them; each is saved at once.
    const written = page.getByLabel("Written form", { exact: true });
    await app.unfold(written);
    const readings = page.getByLabel("Readings (separated by \"、\" or commas; optional)", { exact: true });
    const terms: string[] = [];
    for (const [form, reading] of [["#tag", "はっしゅたぐ"], ["\\#odd", "おっど"], ["猫丸", "ねこまる"]]) {
        await written.fill(form);
        await readings.fill(reading);
        await page.getByRole("button", { name: "Add term", exact: true }).click();
        terms.push(`${form}=${reading}`);
        await expect.poll(vocabulary).toEqual({ builtin: true, terms });
    }
    const saved = vocabulary();

    // The core writes the file in the settings folder's exports and names it.
    await page.getByRole("button", { name: "Export to a file", exact: true }).click();
    const exported = page.getByRole("status").filter({ hasText: /^Exported to "/ });
    await expect(exported).toBeVisible();
    const name = /"([^"]+)"/.exec((await exported.textContent()) ?? "")?.[1] ?? "";
    const file = path.join(app.state, "exports", name);
    const lines = readFileSync(file, "utf8").split("\n");
    expect(lines.slice(0, 1)).toEqual(["# ASTAROT term dictionary / 用語辞書"]);
    expect(lines).toEqual(expect.arrayContaining(["\\#tag=はっしゅたぐ", "\\\\#odd=おっど", "猫丸=ねこまる"]));

    // Another dictionary first, so that reading the file back has something to change.
    const input = page.locator('input[type="file"]');
    await input.setInputFiles({ name: "other.txt", mimeType: "text/plain", buffer: Buffer.from("猫丸=ねこ\n") });
    await expect.poll(() => (vocabulary() as { terms?: unknown } | undefined)?.terms).toEqual(["猫丸=ねこ"]);

    // The exported file read back: the dictionary it was written from, every term in its place.
    await input.setInputFiles(file);
    await expect(page.getByRole("status").filter({ hasText: "The dictionary was replaced with the file's terms." })).toBeVisible();
    await expect.poll(vocabulary).toEqual(saved);
});
