import assert from "node:assert/strict";
import { test } from "vitest";
import { loadBridgeStore } from "../test/bridgeHarness.ts";
import { loadModule } from "../test/hookHarness.ts";
import * as speakerNames from "./speakerNames.ts";
import { flush } from "../test/bridgeHarness.ts";
import { replyOf } from "../test/featureAnswers.ts";
import type { FeatureAnswer } from "../test/featureAnswers.ts";
import { SAYS_REFUSAL } from "../errors/featureRefusal.ts";

// The names of a realtime session's voices (#447): the log names a row's voices, and the names
// change when the core takes them (its answer to /set/data/speaker_names).
// answer: how the core answers the names, which wait for it and say its refusal (#1328).
const setup = async (answer: FeatureAnswer = true) => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: [string, unknown][] = [], options: unknown[] = [], notices: [string, unknown][] = [];
    const module = await loadModule<typeof import("./useSpeakerNames.ts")>(new URL("./useSpeakerNames.ts", import.meta.url), runtime, {
        "@store": stores,
        "./speakerNames.ts": speakerNames,
        "./ipcClient.ts": { requestCommand: async (endpoint: string, data: unknown, given: unknown) => {
            sent.push([endpoint, data]);
            options.push(given);
            return replyOf(endpoint, answer);
        } },
        i18next: { t: (key: string) => key },
        "./useNotificationStatus.ts": { notices: { error: (message: string, given: unknown) => { notices.push([message, given]); } } },
    });
    return { runtime, module, sent, options, notices, naming: () => runtime.render(module.useSpeakerNaming) };
};

test("naming a row's voices sends the session's whole set, and the names change only when the core takes them", async () => {
    const s = await setup();
    s.module.speakerNameAnswers.updateNames({ namespace: "mic-1", names: { A: "ミカ" } });
    const first = s.naming();
    assert.deepEqual(first.speakerNames, { "mic-1": { A: "ミカ" } });
    first.nameSpeakers("mic-1", { B: "レン" });
    assert.deepEqual(s.sent, [["/set/data/speaker_names", { namespace: "mic-1", names: { A: "ミカ", B: "レン" } }]]);
    assert.deepEqual(s.naming().speakerNames, { "mic-1": { A: "ミカ" } }, "not before the core's answer");
    // A session with no names yet starts from the row's.
    first.nameSpeakers("speaker-2", { A: "Guest" });
    assert.deepEqual(s.sent.at(-1), ["/set/data/speaker_names", { namespace: "speaker-2", names: { A: "Guest" } }]);
});

test("the naming function stays the same between renders, and names over what the session has now", async () => {
    const s = await setup();
    const first = s.naming();
    s.module.speakerNameAnswers.updateNames({ namespace: "mic-1", names: { A: "ミカ", B: "レン" } });
    const second = s.naming();
    assert.equal(second.nameSpeakers, first.nameSpeakers);
    // Called from a row drawn before the answer, it still merges into the names taken since.
    first.nameSpeakers("mic-1", { A: "ミカさん" });
    assert.deepEqual(s.sent, [["/set/data/speaker_names", { namespace: "mic-1", names: { A: "ミカさん", B: "レン" } }]]);
});

// #1328: a name the core refused leaves the names as they were, and the editor is closed: the
// request reads the refusal from its own answer and says it with a notice.
test("a name the core refused is said with a notice, and the names stay as they were", async () => {
    const s = await setup({ status: 400, result: { error_code: "speaker_name_too_long" } });
    s.module.speakerNameAnswers.updateNames({ namespace: "mic-1", names: { A: "ミカ" } });
    s.naming().nameSpeakers("mic-1", { B: "x".repeat(40) });
    await flush();
    assert.deepEqual(s.notices, [["main_page.message_log.speaker_names_failed", { category_id: "speaker_names" }]]);
    assert.deepEqual(s.naming().speakerNames, { "mic-1": { A: "ミカ" } });
    assert.deepEqual(s.options, [SAYS_REFUSAL]);
    // One the core took, or one that could not be sent, says nothing here.
    for (const answer of [true, false]) {
        const other = await setup(answer);
        other.naming().nameSpeakers("mic-1", { A: "ミカ" });
        await flush();
        assert.deepEqual(other.notices, [], String(answer));
    }
});
