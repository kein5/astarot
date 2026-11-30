import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import type { TFunction } from "i18next";
import { unchecked } from "../test/hookHarness.ts";
import { SERVER_STAGES, SERVER_WAIT_SECONDS, nextServerWaitChange, serverStageOf, serverWaitAllWords, serverWaitPhase, serverWaitWords } from "./serverWait.ts";

// #1393: a main switch that waits for a bundled server it started says how far the start has come,
// how long it usually takes, past that how long a first start may take, and after a long wait that
// pressing the switch stops it.

// A t that shows the key and the values it was given.
const t = unchecked<TFunction>((key: string, values?: object) => values ? `${key}:${JSON.stringify(values)}` : key);

test("only the stages the core names are stages", () => {
    assert.deepEqual(SERVER_STAGES, ["launching", "loading", "connecting"]);
    for (const stage of SERVER_STAGES) assert.equal(serverStageOf(stage), stage);
    for (const other of [undefined, null, "", "ready", "warming_up", 1, {}]) assert.equal(serverStageOf(other), null, String(other));
});

test("the words follow the time waited: the usual time, then a first start's, then a long wait", () => {
    // The evidence behind the numbers is in serverWait.ts.
    assert.deepEqual(SERVER_WAIT_SECONDS, { usual: 10, first: 60, firstFrom: 15, long: 90 });
    assert.equal(serverWaitPhase(0), "usual");
    assert.equal(serverWaitPhase(14_999), "usual");
    assert.equal(serverWaitPhase(15_000), "first");
    assert.equal(serverWaitPhase(89_999), "first");
    assert.equal(serverWaitPhase(90_000), "long");
    assert.equal(serverWaitPhase(600_000), "long");
    // The switch is drawn again only when the words change.
    assert.equal(nextServerWaitChange(0), 15_000);
    assert.equal(nextServerWaitChange(14_000), 1_000);
    assert.equal(nextServerWaitChange(15_000), 75_000);
    assert.equal(nextServerWaitChange(89_000), 1_000);
    assert.equal(nextServerWaitChange(90_000), null);
});

test("a wait says what the start does, then the time on a line of its own", () => {
    assert.equal(serverWaitWords("launching", "usual", t), 'main_page.server_wait.launching\nmain_page.server_wait.usual:{"seconds":10}');
    assert.equal(serverWaitWords("loading", "first", t), 'main_page.server_wait.loading\nmain_page.server_wait.first:{"minutes":1}');
    assert.equal(serverWaitWords("connecting", "usual", t), 'main_page.server_wait.connecting\nmain_page.server_wait.usual:{"seconds":10}');
    // A long wait says so instead, whatever the stage, and how to stop it.
    for (const stage of SERVER_STAGES) assert.equal(serverWaitWords(stage, "long", t), "main_page.server_wait.long\nmain_page.server_wait.long_action");
});

test("the room a switch keeps holds every line a wait may show", () => {
    const all = serverWaitAllWords(t);
    for (const stage of SERVER_STAGES) for (const phase of ["usual", "first", "long"] as const) {
        assert.ok(all.includes(serverWaitWords(stage, phase, t)), `${stage} ${phase}`);
    }
    assert.equal(new Set(all).size, all.length, "each once");
});

// Each part is one line of its own under the switch's name: no part breaks it itself, and the
// numbers are the code's, in both languages.
test("the words are in both languages, each a line of its own, with the numbers as values", () => {
    for (const language of ["en", "ja"]) {
        const file = readFileSync(new URL(`../../../locales/${language}.yml`, import.meta.url), "utf8");
        const block = file.slice(file.indexOf("\n    server_wait:\n"));
        for (const key of ["launching", "loading", "connecting", "usual", "first", "long", "long_action"]) {
            const line = new RegExp(`\\n        ${key}: "([^"\\n]+)"`).exec(block);
            assert.ok(line, `${language} ${key}`);
            assert.doesNotMatch(line[1], /\\n/, `${language} ${key}`);
            assert.doesNotMatch(line[1], /\d/, `${language} ${key}: a number belongs to the code`);
        }
        assert.match(block, /\n {8}usual: "[^"]*\{\{seconds\}\}[^"]*"/, language);
        assert.match(block, /\n {8}first: "[^"]*\{\{minutes\}\}[^"]*"/, language);
    }
});
