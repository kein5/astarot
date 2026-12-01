// In-app VOICEVOX (ADR-019) through the core. The core's host ships no VOICEVOX worker unless a
// test puts a file in its place under the app folder (native/core/tests/common/fake_voice.rs); no
// test here starts it, sets up its runtime or downloads a voice pack.
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "./fixtures";
import type { App } from "./fixtures";

const IN_APP = "VOICEVOX (in the app)";

/** The package ships the VOICEVOX worker from the next start of the core. */
function shipWorker(app: App) {
    const build = path.join(app.state, "app", "build");
    mkdirSync(build, { recursive: true });
    writeFileSync(path.join(build, process.platform === "win32" ? "astarot-voicevox-worker.exe" : "astarot-voicevox-worker"), "");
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
