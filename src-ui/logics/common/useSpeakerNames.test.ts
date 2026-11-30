import assert from "node:assert/strict";
import { test } from "vitest";
import { loadBridgeStore } from "../test/bridgeHarness.ts";
import { loadModule } from "../test/hookHarness.ts";
import * as speakerNames from "./speakerNames.ts";

// The names of a realtime session's voices (#447): the log names a row's voices, and the names
// change when the core takes them (its answer to /set/data/speaker_names).
const setup = async () => {
    const { runtime, stores } = await loadBridgeStore();
    const sent: [string, unknown][] = [];
    const module = await loadModule<typeof import("./useSpeakerNames.ts")>(new URL("./useSpeakerNames.ts", import.meta.url), runtime, {
        "@store": stores,
        "./speakerNames.ts": speakerNames,
        "@useStdoutToPython": { useStdoutToPython: () => ({ asyncStdoutToPython: async (endpoint: string, data: unknown) => {
            sent.push([endpoint, data]);
            return true;
        } }) },
    });
    return { runtime, module, sent, naming: () => runtime.render(module.useSpeakerNaming) };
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
