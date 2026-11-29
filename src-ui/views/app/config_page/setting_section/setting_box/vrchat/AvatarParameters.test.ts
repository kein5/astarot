import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, findIn, nodesIn, componentName, componentOf } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";

interface SaveOptions {
    variable: unknown;
    setFunction: (value: unknown) => Promise<unknown>;
    endpoint: string;
    validate: (value: string) => string | null;
}

// #382: the avatar link's part of the VRChat page.
async function setup(value: unknown) {
    const runtime = hooks(), sets: unknown[] = [], saves: SaveOptions[] = [];
    let answer: unknown = { status: 200, result: { enabled: true, names: { rvc: "Badge/RVC" } } };
    // The field's own save, as the save logic reports it.
    const field = { saveState: "saved" };
    const { AvatarParametersContainer } = await loadModule<typeof import("./AvatarParameters.tsx")>(new URL("./AvatarParameters.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, options?: Record<string, unknown>) => options ? `${key}:${JSON.stringify(options)}` : key }) },
        "@logics_configs": {
            useOthers: () => ({ currentAvatarParameters: { state: "ok", data: value }, setAvatarParameters: async (patch: unknown) => { sets.push(patch); return answer; } }),
            useSaveButtonLogic: (options: SaveOptions) => {
                saves.push(options);
                return { variable: options.variable, onChangeFunction() {}, saveFunction() {}, leaveFunction() {}, revert() {}, error: null, saveState: field.saveState };
            },
        },
        "../_components": { SectionLabelComponent: "heading" },
        "../_templates/Templates": { SwitchContainer: "switch", EntryWithSaveButtonContainer: "entry" },
    });
    const tree = runtime.render(AvatarParametersContainer);
    const names = nodesIn(tree).filter(node => componentName(node) === "AvatarParameterName");
    return { runtime, tree, sets, saves, names, field, answer: (next: unknown) => { answer = next; },
        name: (index: number) => runtime.render(componentOf(names[index]), names[index].props) };
}

const switches = (tree: unknown) => nodesIn(tree).filter((node: TreeNode) => node.type === "switch");

test("off, the part shows its switch and what an avatar needs, and nothing else", async () => {
    const s = await setup({ enabled: false });
    assert.equal(findIn(s.tree, node => node.type === "heading").props.label, "config_page.vrchat.avatar_parameters.label");
    const [main] = switches(s.tree);
    assert.deepEqual([switches(s.tree).length, main.props.setting_id, main.props.variable.data, main.props.label, main.props.lead, main.props.desc],
        [1, "avatar_parameters", false, "config_page.vrchat.avatar_parameters.enabled.label",
            "config_page.vrchat.avatar_parameters.enabled.lead", "config_page.vrchat.avatar_parameters.enabled.desc"]);
    main.props.toggleFunction();
    assert.deepEqual(s.sets, [{ enabled: true }], "turning it on names only that switch");
    assert.equal(s.names.length, 0);
    s.runtime.unmount();
});

test("on, each part has its switch and the names of its parameters", async () => {
    const s = await setup({ enabled: true, state: false });
    assert.deepEqual(switches(s.tree).map(node => [node.props.setting_id, node.props.variable.data]), [
        ["avatar_parameters", true], ["avatar_parameters_speech", true], ["avatar_parameters_state", false], ["avatar_parameters_controls", true]]);
    assert.deepEqual(s.names.map(node => node.props.part), ["speaking", "emotion",
        "toggle_translation", "toggle_tts", "toggle_captions", "your_language", "target_language"], "a part that is off hides its names");
    const speech = switches(s.tree)[1];
    assert.deepEqual([speech.props.label, speech.props.desc],
        ["config_page.vrchat.avatar_parameters.speech.label", "config_page.vrchat.avatar_parameters.speech.desc"]);
    switches(s.tree)[2].props.toggleFunction();
    assert.deepEqual(s.sets, [{ state: true }]);
    s.runtime.unmount();
});

test("a name saves only itself and keeps its own value from the core's answer", async () => {
    const s = await setup({ enabled: true, names: { speaking: "Talking" } });
    const entry = findIn(s.name(0), node => node.type === "entry");
    assert.deepEqual([entry.props.setting_id, entry.props.variable, entry.props.label, entry.props.desc, entry.props.state],
        ["avatar_parameter_speaking", "Talking", "config_page.vrchat.avatar_parameters.names.speaking.label",
            "config_page.vrchat.avatar_parameters.names.speaking.desc", undefined]);
    const options = s.saves.at(-1);
    assert.ok(options);
    assert.equal(options.endpoint, "/set/data/avatar_parameters");
    // The answer of this test names rvc only: the field takes the default name of its part.
    assert.deepEqual(await options.setFunction("Talking2"), { status: 200, result: "ASTAROT/Speaking" });
    assert.deepEqual(s.sets, [{ names: { speaking: "Talking2" } }]);
    assert.equal(options.validate("ASTAROT/*"), "config_page.vrchat.avatar_parameters.errors.characters:{\"max\":64}");
    assert.equal(options.validate(""), null, "empty turns the part off");
    // A value that is not text saves an empty name; a refusal goes back to the field as it came.
    const refused = { status: 400, result: { error_code: "VALIDATION_CONFIG_VALUE_INVALID" } };
    s.answer(refused);
    assert.equal(await options.setFunction(null), refused);
    assert.deepEqual(s.sets.at(-1), { names: { speaking: "" } });
    // The field waits only while its own name is being saved.
    s.field.saveState = "saving";
    assert.equal(findIn(s.name(0), node => node.type === "entry").props.state, "pending");
    s.runtime.unmount();
});
