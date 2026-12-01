import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, findIn, nodesIn, componentName, componentOf } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";

interface SaveOptions {
    variable: unknown;
    setFunction: (value: unknown, write: unknown) => Promise<unknown>;
    validate: (value: string) => string | null;
}

const KEY = "config_page.experimental_features.items.avatar_parameters";

// #382: the avatar link's settings, under its switch on the experimental features page.
async function setup(value: unknown) {
    const runtime = hooks(), sets: unknown[] = [], writes: unknown[] = [], saves: SaveOptions[] = [];
    let answer: unknown = { status: 200, result: { names: { rvc: "Badge/RVC" } } };
    // The field's own save, as the save logic reports it.
    const field = { saveState: "saved" };
    const { AvatarParametersSettings } = await loadModule<typeof import("./AvatarParameters.tsx")>(new URL("./AvatarParameters.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, options?: Record<string, unknown>) => options ? `${key}:${JSON.stringify(options)}` : key }) },
        "@logics_configs": {
            useOthers: () => ({ currentAvatarParameters: { state: "ok", data: value }, setAvatarParameters: async (patch: unknown, write?: unknown) => { sets.push(patch); writes.push(write); return answer; } }),
            useSaveButtonLogic: (options: SaveOptions) => {
                saves.push(options);
                return { variable: options.variable, onChangeFunction() {}, saveFunction() {}, leaveFunction() {}, revert() {}, error: null, saveState: field.saveState };
            },
        },
        "../_templates/Templates": { SwitchContainer: "switch", EntryWithSaveButtonContainer: "entry" },
    });
    const tree = runtime.render(AvatarParametersSettings);
    const names = nodesIn(tree).filter(node => componentName(node) === "AvatarParameterName");
    return { runtime, tree, sets, writes, saves, names, field, answer: (next: unknown) => { answer = next; },
        name: (index: number) => runtime.render(componentOf(names[index]), names[index].props) };
}

const switches = (tree: unknown) => nodesIn(tree).filter((node: TreeNode) => node.type === "switch");

test("each part has its switch and, while it is on, the names of its parameters", async () => {
    const s = await setup({ state: false });
    assert.deepEqual(switches(s.tree).map(node => [node.props.setting_id, node.props.variable.data, node.props.label, node.props.desc]), [
        ["experimental_features.avatar_parameters.state", false, `${KEY}.state.label`, `${KEY}.state.desc`],
        ["experimental_features.avatar_parameters.controls", true, `${KEY}.controls.label`, `${KEY}.controls.desc`],
        // #1566: the proxy conversation's badge, on by default (PR #1649, ★1 (b), ★2 (a)).
        ["experimental_features.avatar_parameters.proxy", true, `${KEY}.proxy.label`, `${KEY}.proxy.desc`]]);
    assert.deepEqual(s.names.map(node => node.props.part),
        ["toggle_translation", "toggle_tts", "toggle_captions", "your_language", "target_language", "proxy"], "a part that is off hides its names");
    switches(s.tree)[0].props.toggleFunction();
    assert.deepEqual(s.sets, [{ state: true }], "a switch names only itself");
    s.runtime.unmount();
    const all = await setup({});
    assert.deepEqual(all.names.map(node => node.props.part), ["speaking", "translating", "rvc",
        "toggle_translation", "toggle_tts", "toggle_captions", "your_language", "target_language", "proxy"], "the state's names, speaking among them");
    switches(all.tree)[2].props.toggleFunction();
    assert.deepEqual(all.sets, [{ proxy: false }], "the badge's switch names only itself");
    all.runtime.unmount();
});

test("a name saves only itself and keeps its own value from the core's answer", async () => {
    const s = await setup({ names: { speaking: "Talking" } });
    const entry = findIn(s.name(0), node => node.type === "entry");
    assert.deepEqual([entry.props.setting_id, entry.props.variable, entry.props.label, entry.props.desc, entry.props.state],
        ["avatar_parameter_speaking", "Talking", `${KEY}.names.speaking.label`, `${KEY}.names.speaking.desc`, undefined]);
    const options = s.saves.at(-1);
    assert.ok(options);
    // The answer of this test names rvc only: the field takes the default name of its part. The
    // write the field gives goes on with the set, so the field alone says a refusal (#1328).
    const write = { errorPolicy: "inline" };
    assert.deepEqual(await options.setFunction("Talking2", write), { status: 200, result: "ASTAROT/Speaking" });
    assert.deepEqual(s.sets, [{ names: { speaking: "Talking2" } }]);
    assert.equal(s.writes.at(-1), write);
    assert.equal(options.validate("ASTAROT/*"), `${KEY}.errors.characters:{"max":64}`);
    assert.equal(options.validate("ASTAROT/Proxy"), `${KEY}.errors.taken:{"max":64}`, "another part's name");
    assert.equal(options.validate(""), null, "empty turns the value off");
    // A value that is not text saves an empty name; a refusal goes back to the field as it came.
    const refused = { status: 400, result: { error_code: "VALIDATION_CONFIG_VALUE_INVALID" } };
    s.answer(refused);
    assert.equal(await options.setFunction(null, write), refused);
    assert.deepEqual(s.sets.at(-1), { names: { speaking: "" } });
    // The field waits only while its own name is being saved.
    s.field.saveState = "saving";
    assert.equal(findIn(s.name(0), node => node.type === "entry").props.state, "pending");
    s.runtime.unmount();
});
