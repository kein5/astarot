// In-app VOICEVOX (ADR-019) through the core. The core's host ships no VOICEVOX worker unless a
// test puts a file in its place under the app folder (native/core/tests/common/fake_voice.rs); no
// test here starts it, sets up its runtime or downloads a voice pack.
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "./fixtures";
import type { App } from "./fixtures";

const IN_APP = "VOICEVOX (in the app)";
// The representative voice pack (native/model-catalog/src/voicevox.rs): its catalog id, the
// release commit its files are kept under, and the pages of its terms.
const PACK = "voicevox-vvm-0", REVISION = "2c47eb0db00acf5a6dbcc3a6e887d726f9b04d5d";
const TERMS = {
    vvm: `https://github.com/VOICEVOX/voicevox_vvm/blob/${REVISION}/TERMS.txt`,
    zunko: "https://zunko.jp/con_ongen_kiyaku.html",
    tsumugi: "https://tsumugi-official.studio.site/rule",
    hau: "https://amehau.com/?page_id=225",
    // The pages TERMS.txt of the release names for the characters of 15.vvm (Issue #1747).
    ryusei: "https://www.virvoxproject.com/voicevoxの利用規約",
    mochiko: "https://vtubermochio.wixsite.com/mochizora/利用規約",
    sayo: "https://316soramegu.wixsite.com/sayo-official/guideline",
};
// A pack with characters whose terms limit their use (Issue #1747): ずんだもん's extra styles, 青山龍星,
// もち子さん and 小夜/SAYO.
const MIXED = "voicevox-vvm-15";

/** The package ships the VOICEVOX worker from the next start of the core. */
function shipWorker(app: App) {
    const build = path.join(app.state, "app", "build");
    mkdirSync(build, { recursive: true });
    writeFileSync(path.join(build, process.platform === "win32" ? "astarot-voicevox-worker.exe" : "astarot-voicevox-worker"), "");
}

/** The voice pack is on the PC, as its download leaves it. The core lists its voices from the
 *  catalog and never reads the file, so a placeholder does. */
function placePack(app: App, id = PACK) {
    const folder = path.join(app.state, "downloaded_models", id, REVISION);
    mkdirSync(folder, { recursive: true });
    writeFileSync(path.join(folder, `${id.replace("voicevox-vvm-", "")}.vvm`), "");
}

/** The TTS page with in-app VOICEVOX chosen in a package that ships the worker. */
async function chooseInApp(app: App) {
    shipWorker(app);
    await app.restart();
    await app.openSettings("Text to speech (TTS)");
    await app.page.getByLabel("Engine that reads Japanese", { exact: true }).selectOption({ label: IN_APP });
    await expect.poll(() => (app.settings().VOICE_SETTINGS as Record<string, unknown> | undefined)?.japanese_engine).toBe("voicevox_core");
}

// Decision ★5 (a) of 2026-11-29: a package without the worker, such as the Microsoft Store version
// until its handling is decided, leaves in-app VOICEVOX out and offers only the engines the user
// installs. The core offers the VOICEVOX runtime only where the worker ships.
test("in-app VOICEVOX is offered only by a package that ships its worker", async ({ app }) => {
    const page = app.page;
    // The runtime setup's catalog has come from the core: the RVC page shows its runtime.
    await app.openSettings("Voice changer (RVC)");
    await app.unfold(page.getByRole("region", { name: "RVC runtime", exact: true }));
    await page.getByRole("button", { name: "Text to speech (TTS)", exact: true }).first().click();
    const engine = page.getByLabel("Engine that reads Japanese", { exact: true });
    await expect(engine.locator("option", { hasText: "AI voice (speech.cpp)" })).toHaveCount(1);
    await expect(engine.locator("option", { hasText: IN_APP })).toHaveCount(0);

    shipWorker(app);
    await app.restart();
    await app.openSettings("Text to speech (TTS)");
    await expect(engine.locator("option", { hasText: IN_APP })).toHaveCount(1);
    await engine.selectOption({ label: IN_APP });
    await expect.poll(() => (app.settings().VOICE_SETTINGS as Record<string, unknown> | undefined)?.japanese_engine).toBe("voicevox_core");
    // Its setup is with the models of this PC: the VOICEVOX runtime, then the voice packs.
    const setup = page.getByRole("region", { name: "VOICEVOX in the app", exact: true });
    await app.unfold(setup.getByRole("region", { name: "VOICEVOX CORE runtime", exact: true }));
});

// ADR-019 (Decision, item 6 (b), and 5, "Consent and credits"); decisions ★3 (a) of 2026-11-29 and
// ★1 (a) of #1643: the review of the voice pack names its characters and the pages of their terms,
// says that it connects to GitHub and that the voice needs a credit, and asks, apart from the
// consent, to accept that one character's speech skips the voice changer. Nothing is downloaded
// before both are ticked, and Back starts nothing.
test("the voice pack's review names each character's terms and the credit, and asks for the voice changer's exception", async ({ app }) => {
    const page = app.page;
    await chooseInApp(app);
    const setup = page.getByRole("region", { name: "VOICEVOX in the app", exact: true });
    // The voice packs' group of the catalog opens by its heading; its cards are drawn then.
    await setup.getByRole("heading", { name: "VOICEVOX voice packs", exact: true }).click();
    const card = setup.getByRole("group", { name: "VOICEVOX 0.vvm", exact: true });
    await app.unfold(card);
    await expect(card).toContainText("Voices: 四国めたん, ずんだもん, 春日部つむぎ, 雨晴はう");
    await card.getByRole("button", { name: /^Review download \(/ }).click();

    const review = page.getByRole("dialog", { name: "Model download and terms" });
    await expect(review).toContainText("VOICEVOX:ずんだもん");
    await expect(review).toContainText("This connects to GitHub");
    await expect(review).toContainText("One voice does not go through the voice changer.");
    await review.locator("summary").filter({ hasText: "Breakdown" }).click();
    const terms = review.getByRole("link");
    // The catalog lists the pack's own terms first, and the review names the first page its usage terms.
    await expect(terms.filter({ hasText: "Model card and usage terms" })).toHaveAttribute("href", TERMS.vvm);
    await expect(terms.filter({ hasText: "四国めたん, ずんだもん: terms" })).toHaveAttribute("href", TERMS.zunko);
    await expect(terms.filter({ hasText: "春日部つむぎ: terms" })).toHaveAttribute("href", TERMS.tsumugi);
    await expect(terms.filter({ hasText: "雨晴はう: terms" })).toHaveAttribute("href", TERMS.hau);

    const start = review.getByRole("button", { name: "Agree and download", exact: true });
    const exception = review.getByRole("checkbox", { name: "I understand that this character's speech does not go through the voice changer." });
    await expect(start).toBeDisabled();
    await review.getByRole("checkbox", { name: "I have checked the license and the size, and I agree to the download." }).check();
    await expect(start).toBeDisabled();
    await exception.check();
    await expect(start).toBeEnabled();
    // Back, not the download: nothing is fetched in these tests.
    await review.getByRole("button", { name: "Back", exact: true }).click();
    await expect(page.locator("dialog[open]")).toHaveCount(0);
    expect(existsSync(path.join(app.state, "downloaded_models", PACK))).toBe(false);
});

// ADR-019 (Decision, item 6 (a)); decisions ★2 (a), ★3 (a) and ★4 (a) of 2026-11-29: under the
// chosen voice, its exact credit and the link to its character's terms, the hint to put the credit
// where people in VRChat can see it, and for Amehare Hau her own terms' conditions and why her
// speech skips the voice changer.
test("the chosen voice shows its credit, its terms, the VRChat hint, and Amehare Hau's conditions", async ({ app }) => {
    const page = app.page;
    placePack(app);
    await chooseInApp(app);
    const voice = page.getByLabel("Voice", { exact: true });
    // The pack's characters, as groups of their styles; names stay in Japanese in the English UI.
    await expect(voice.locator("optgroup")).toHaveCount(4);
    await voice.selectOption("3");
    await expect.poll(() => (app.settings().VOICE_SETTINGS as Record<string, unknown> | undefined)?.engine_voice_id).toBe("3");
    const credit = page.getByRole("group", { name: "Credit: VOICEVOX:ずんだもん", exact: true });
    await expect(credit).toContainText("Credit: VOICEVOX:ずんだもん");
    await expect(credit.getByRole("link", { name: "ずんだもん's terms" })).toHaveAttribute("href", TERMS.zunko);
    await expect(credit).toContainText("put the credit (for example VOICEVOX:ずんだもん) in your VRChat profile");
    await expect(credit.getByRole("note")).toHaveCount(0);

    await voice.selectOption("10");
    const hau = page.getByRole("group", { name: "Credit: VOICEVOX:雨晴はう", exact: true });
    await expect(hau.getByRole("link", { name: "雨晴はう's terms" })).toHaveAttribute("href", TERMS.hau);
    await expect(hau.getByRole("note")).toContainText("forbid R18 use");
    await expect(hau).toContainText("its speech does not go through the voice changer (RVC)");
});

// Issue #1747; ADR-019 (Decision, item 4): a pack that holds characters whose terms limit their
// use names them on its card, and its review says each restriction with the characters it is for,
// with a checkbox of its own. Nothing is downloaded before every one is ticked, and Back starts nothing.
test("a pack with restricted characters names them, and its review asks for each restriction", async ({ app }) => {
    const page = app.page;
    await chooseInApp(app);
    const setup = page.getByRole("region", { name: "VOICEVOX in the app", exact: true });
    await setup.getByRole("heading", { name: "VOICEVOX voice packs", exact: true }).click();
    const card = setup.getByRole("group", { name: "VOICEVOX 15.vvm", exact: true });
    await app.unfold(card);
    await expect(card).toContainText("Voices: ずんだもん, 青山龍星, もち子さん, 小夜/SAYO");
    await expect(card).toContainText("Voices whose terms limit their use: 青山龍星, もち子さん");
    await card.getByRole("button", { name: /^Review download \(/ }).click();

    const review = page.getByRole("dialog", { name: "Model download and terms" });
    await expect(review).toContainText("Use with a company needs the rights holder's confirmation.");
    await expect(review).toContainText("The terms of 青山龍星 and もち子さん need the rights holder's confirmation first when a company takes part in the use.");
    await expect(review).toContainText("The terms of もち子さん leave audio works");
    await expect(review).not.toContainText("does not go through the voice changer");
    await review.locator("summary").filter({ hasText: "Breakdown" }).click();
    const terms = review.getByRole("link");
    await expect(terms.filter({ hasText: "青山龍星: terms" })).toHaveAttribute("href", TERMS.ryusei);
    await expect(terms.filter({ hasText: "もち子さん: terms" })).toHaveAttribute("href", TERMS.mochiko);
    await expect(terms.filter({ hasText: "小夜/SAYO: terms" })).toHaveAttribute("href", TERMS.sayo);

    const start = review.getByRole("button", { name: "Agree and download", exact: true });
    await review.getByRole("checkbox", { name: "I have checked the license and the size, and I agree to the download." }).check();
    await review.getByRole("checkbox", { name: "Before I use the voice of 青山龍星 and もち子さん with a company, I will get the rights holder's confirmation." }).check();
    await expect(start).toBeDisabled();
    await review.getByRole("checkbox", { name: /^I will not use the voice of もち子さん in audio works/ }).check();
    await expect(start).toBeEnabled();
    await review.getByRole("button", { name: "Back", exact: true }).click();
    await expect(page.locator("dialog[open]")).toHaveCount(0);
    expect(existsSync(path.join(app.state, "downloaded_models", MIXED))).toBe(false);
});

// Issue #1747: under a chosen voice whose terms limit its use, the limits, with its exact credit
// and its terms, and the clauses only its own terms have; its voice may go through the voice
// changer, as its terms do not forbid it.
test("the chosen voice of a restricted character says what its terms limit", async ({ app }) => {
    const page = app.page;
    placePack(app);
    placePack(app, MIXED);
    await chooseInApp(app);
    const voice = page.getByLabel("Voice", { exact: true });
    // ずんだもん's styles of both packs are in one group.
    await expect(voice.locator("optgroup")).toHaveCount(7);
    await expect(voice.locator('optgroup[label="ずんだもん"] option')).toHaveCount(6);
    await voice.selectOption("20");
    await expect.poll(() => (app.settings().VOICE_SETTINGS as Record<string, unknown> | undefined)?.engine_voice_id).toBe("20");
    const credit = page.getByRole("group", { name: "Credit: VOICEVOX:もち子(cv 明日葉よもぎ)", exact: true });
    await expect(credit.getByRole("link", { name: "もち子さん's terms" })).toHaveAttribute("href", TERMS.mochiko);
    // The clauses of her own terms (decision ★4 (b) of PR #1778), then the limits of TERMS.txt.
    const notes = credit.getByRole("note");
    await expect(notes).toHaveCount(3);
    await expect(notes.nth(0)).toContainText("もち子さん's own terms forbid using the voice as the voice of another character without the credit");
    await expect(notes.nth(1)).toContainText("when a company takes part in the use. They set conditions on other uses too, commercial use by individuals included.");
    await expect(notes.nth(2)).toContainText("The terms of もち子さん leave audio works");
    await expect(credit).not.toContainText("does not go through the voice changer");
});

// Decision ★1 (a) of PR #1778: the packs under the standard terms are offered too. 11.vvm holds a
// character whose own terms forbid turning its audio into another voice with a voice changer, so its
// review asks, as 0.vvm's does, to accept that this speech skips the voice changer.
test("a pack under the standard terms asks only for the voice changer's exception its terms need", async ({ app }) => {
    const page = app.page;
    await chooseInApp(app);
    const setup = page.getByRole("region", { name: "VOICEVOX in the app", exact: true });
    await setup.getByRole("heading", { name: "VOICEVOX voice packs", exact: true }).click();
    await expect(setup.locator("[data-model-download]")).toHaveCount(26);
    const card = setup.getByRole("group", { name: "VOICEVOX 11.vvm", exact: true });
    await app.unfold(card);
    await expect(card).not.toContainText("Voices whose terms limit their use");
    await card.getByRole("button", { name: /^Review download \(/ }).click();
    const review = page.getByRole("dialog", { name: "Model download and terms" });
    await expect(review).toContainText("One voice does not go through the voice changer.");
    await expect(review).toContainText("do not allow its audio to be turned into another voice by a voice changer");
    await expect(review.getByRole("checkbox")).toHaveCount(2);
    await review.getByRole("button", { name: "Back", exact: true }).click();
    await expect(page.locator("dialog[open]")).toHaveCount(0);
});

// ADR-019 (Decision, item 6 (c)): "About ASTAROT" carries VOICEVOX's attribution, with every
// character's credit, in every package.
test("About ASTAROT carries VOICEVOX's attribution and the characters' credits", async ({ app }) => {
    const page = app.page;
    await app.openSettings("About ASTAROT");
    const about = page.getByText(/^In-app VOICEVOX uses VOICEVOX CORE \(MIT\)/);
    await expect(about).toContainText("VOICEVOX:四国めたん, VOICEVOX:ずんだもん, VOICEVOX:春日部つむぎ, VOICEVOX:雨晴はう");
    await expect(about).toContainText("VOICEVOX:もち子(cv 明日葉よもぎ), VOICEVOX:小夜/SAYO, VOICEVOX:Voidoll(CV:丹下桜)");
    await expect(about).toContainText("VOICEVOX:ユーレイちゃん(CV:神崎零), VOICEVOX:東北ずん子");
    await expect(about).toContainText("VOICEVOX:里石ユカ（つぼみ）, VOICEVOX:ブイブイ・コバコ.");
});
