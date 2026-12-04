import assert from "node:assert/strict";
import { test } from "vitest";
import { componentName, draw, findIn, hooks, loadModule, nodesIn } from "../../../../../logics/test/hookHarness.ts";
import { mainSwitchesStandIn } from "../../../../../logics/test/mainSwitches.ts";

// The translator list opens as a floating popover beside the rail (#1095) and handles
// outside presses, Escape and focus-out itself, so LanguageSettings does not close it
// when the pointer crosses out of the rail toward the popover.
test("LanguageSettings does not attach a mouseleave handler that would close the translator popover", async () => {
    const runtime = hooks();
    const { LanguageSettings } = await loadModule<typeof import("./LanguageSettings.tsx")>(new URL("./LanguageSettings.tsx", import.meta.url), runtime, {
        "@logics_main": { useMainFunction: () => ({}) },
        "./preset_tab_selector/PresetTabSelector": { PresetTabSelector: "presets" },
        "./language_selector_open_button/LanguageSelectorOpenButton": { LanguageSelectorOpenButton: "language" },
        "./language_swap_button/LanguageSwapButton": { LanguageSwapButton: "swap" },
        "./translator_selector_open_button/TranslatorSelectorOpenButton": { TranslatorSelectorOpenButton: "translator" },
        "./add_remove_target_language_buttons/AddRemoveTargetLanguageButtons": { AddRemoveTargetLanguageButtons: "add-remove" },
    });
    const container = runtime.render(LanguageSettings);
    assert.equal(container.props.onMouseLeave, undefined);
    runtime.unmount();
});

test("your language's button lights with the transcription of what you say, and the three target slots with what you hear", async () => {
    for (const [send, receive] of [[true, false], [false, true]]) {
        const runtime = hooks();
        const { LanguageSettings } = await loadModule<typeof import("./LanguageSettings.tsx")>(new URL("./LanguageSettings.tsx", import.meta.url), runtime, {
            "@logics_main": { useMainFunction: () => ({ switches: mainSwitchesStandIn({ transcription_send: { state: "ok", data: send },
                transcription_receive: { state: "ok", data: receive } }) }) },
            "./preset_tab_selector/PresetTabSelector": { PresetTabSelector: "presets" },
            "./language_selector_open_button/LanguageSelectorOpenButton": { LanguageSelectorOpenButton: "language" },
            "./language_swap_button/LanguageSwapButton": { LanguageSwapButton: "swap" },
            "./translator_selector_open_button/TranslatorSelectorOpenButton": { TranslatorSelectorOpenButton: "translator" },
            "./add_remove_target_language_buttons/AddRemoveTargetLanguageButtons": { AddRemoveTargetLanguageButtons: "add-remove" },
        });
        const presets = draw(findIn(runtime.render(LanguageSettings), node => componentName(node) === "PresetContainer", "preset container"));
        assert.equal(presets.props.className, "preset_container");
        const parts = nodesIn(presets).filter(node => typeof node.type === "string" && node.type !== "div");
        assert.deepEqual(parts.map(node => node.type), ["language", "swap", "language", "language", "language", "add-remove", "translator"]);
        const [yours, , ...rest] = parts;
        const targets = rest.slice(0, 3);
        assert.deepEqual([yours.props.selector_key, yours.props.target_key, yours.props.is_turned_on], ["your_language", "1", send]);
        assert.deepEqual(targets.map(node => [node.props.selector_key, node.props.target_key, node.props.is_turned_on]),
            [["target_language", "1", receive], ["target_language", "2", receive], ["target_language", "3", receive]]);
        // The microphone marks your language and the headphones every target language.
        assert.notEqual(yours.props.TurnedOnSvgComponent, targets[0].props.TurnedOnSvgComponent);
        assert.ok(targets.every(node => node.props.TurnedOnSvgComponent === targets[0].props.TurnedOnSvgComponent));
        runtime.unmount();
    }
});
