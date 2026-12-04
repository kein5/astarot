import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, findIn, draw } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";

// The device page's choices (Device.tsx): the microphone's host and device, the speaker, and the
// sensitivity of each in 「詳細設定」, which is one of three modes made of two switches (a VAD filter
// and the automatic threshold).
const MultiDropdownMenuContainer = () => null, DropdownMenu = () => null, RadioButton = () => null;
// The parts the tests do not read.
const Nothing = () => null;

type Setting = { data: unknown; state?: string };

const load = async (device: Record<string, unknown> = {}) => {
    const runtime = hooks();
    const calls: string[] = [];
    const module = await loadModule<typeof import("./Device.tsx")>(new URL("./Device.tsx", import.meta.url), runtime, {
        "./VoiceRouteSettings": { VoiceRouteSettings: Nothing },
        "@store": { useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: false } }) },
        "@ui_configs": { ui_configs: {} },
        "@logics_configs": { useDevice: () => ({
            currentEnableAutoMicSelect: { data: false, state: "ok" }, currentEnableAutoSpeakerSelect: { data: false, state: "ok" },
            currentMicDeviceOptions: { data: [] }, currentMicHostList: { data: [] }, currentSpeakerDeviceOptions: { data: [] },
            currentSelectedMicHost: { data: "MME" }, currentSelectedMicDeviceId: { data: "" }, currentSelectedSpeakerDeviceId: { data: "" },
            currentMicVadFilter: { data: false, state: "ok" }, currentSpeakerVadFilter: { data: false, state: "ok" },
            currentEnableAutomaticMicThreshold: { data: false, state: "ok" }, currentEnableAutomaticSpeakerThreshold: { data: false, state: "ok" },
            currentVadAvailable: { data: true },
            setSelectedMicHost: (id: string) => calls.push(`mic host ${id}`), setSelectedMicDeviceId: (id: string) => calls.push(`mic device ${id}`),
            setSelectedSpeakerDeviceId: (id: string) => calls.push(`speaker device ${id}`),
            toggleMicVadFilter: () => calls.push("mic vad"), toggleSpeakerVadFilter: () => calls.push("speaker vad"),
            toggleEnableAutomaticMicThreshold: () => calls.push("mic auto"), toggleEnableAutomaticSpeakerThreshold: () => calls.push("speaker auto"),
            ...device,
        }), useTranscription: () => ({ currentSelectedTranscriptionEngine: { data: "SpeechCpp" } }) },
        "../_templates/Templates": { MultiDropdownMenuContainer },
        "../_components": { SectionLabelComponent: Nothing, LabelComponent: Nothing, DropdownMenu,
            ThresholdComponent: Nothing, RadioButton, SettingSwitch: Nothing },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: "advanced" },
        "../_components/page_pointer/PagePointer": { PagePointer: Nothing },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
        // What speech recognition listens to (#1510): not loaded, as the page shows before the settings come.
        "../../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({ settings: null, endpoints: {}, send: () => {} }) },
        "../../../../../../logics/transcription/realtimeSourceInUse": { realtimeSourceInUse: () => null },
        "../../../../../../logics/configs/cloudTranscription": { CLOUD_TRANSCRIPTION_ENGINES: [] },
    });
    const page = runtime.render(module.Device).props.children;
    // The device rows first, then 「詳細設定」 with the sensitivity of each; each a container of the
    // page drawn as React would.
    const [mic, speaker] = page.props.children.slice(0, 2).map((node: TreeNode) => draw(node));
    const advanced = findIn(page, node => node.type === "advanced");
    const [micSensitivity, speakerSensitivity] = [advanced.props.children].flat().slice(0, 2).map((node: TreeNode) => draw(node));
    const radio = (tree: TreeNode) => findIn(tree, node => node.type === RadioButton).props;
    return { calls, mic, speaker, sensitivity: { mic: radio(micSensitivity), speaker: radio(speakerSensitivity) } };
};

test("the microphone's host and device and the speaker are sent as chosen", async () => {
    const s = await load();
    const [, host, device] = findIn(s.mic, node => node.type === MultiDropdownMenuContainer).props.dropdown_settings;
    host.selectFunction({ selected_id: "Windows WASAPI" });
    device.selectFunction({ selected_id: "3" });
    findIn(s.speaker, node => node.type === DropdownMenu).props.selectFunction({ selected_id: "5" });
    assert.deepEqual(s.calls, ["mic host Windows WASAPI", "mic device 3", "speaker device 5"]);
});

test("while 自動選択 is being turned on or off, the lists it chooses for cannot be used", async () => {
    for (const [auto, disabled] of [[{ data: false, state: "ok" }, false], [{ data: false, state: "pending" }, true], [{ data: true, state: "ok" }, true]] as const) {
        const s = await load({ currentEnableAutoMicSelect: auto, currentEnableAutoSpeakerSelect: auto });
        const [, host, device] = findIn(s.mic, node => node.type === MultiDropdownMenuContainer).props.dropdown_settings;
        assert.deepEqual([host.is_disabled, device.is_disabled], [disabled, disabled], JSON.stringify(auto));
        assert.equal(findIn(s.speaker, node => node.type === DropdownMenu).props.is_disabled, disabled, JSON.stringify(auto));
    }
});

test("the microphone's row says what PipeWire lists, on Linux only", async () => {
    const description = async (host: string) => findIn((await load({ currentSelectedMicHost: { data: host } })).mic,
        node => node.type === MultiDropdownMenuContainer).props.desc;
    assert.equal(await description("PipeWire"), "config_page.device.mic_host_device.desc_pipewire");
    assert.equal(await description("ALSA"), "config_page.device.mic_host_device.desc");
});

// Each mode from each of the four states of the two switches: the switches each mode flips.
const MODES: [boolean, boolean, string, string[]][] = [
    // [VAD on, automatic on, chosen, switches turned]
    [false, false, "vad", ["vad"]],
    [true, false, "vad", []],
    [false, true, "auto", []],
    [false, false, "auto", ["auto"]],
    [true, false, "auto", ["vad", "auto"]],
    [true, true, "manual", ["vad", "auto"]],
    [false, true, "manual", ["auto"]],
    [false, false, "manual", []],
];

for (const source of ["mic", "speaker"] as const) {
    const name = source === "mic" ? "Mic" : "Speaker";
    test(`the ${source}'s sensitivity shows its mode and turns only the switches the chosen mode needs`, async () => {
        for (const [vad, automatic, chosen, turned] of MODES) {
            const s = await load({ [`current${name}VadFilter`]: { data: vad, state: "ok" },
                [`currentEnableAutomatic${name}Threshold`]: { data: automatic, state: "ok" } });
            const radio = s.sensitivity[source];
            assert.equal(radio.checked_variable.data, vad ? "vad" : automatic ? "auto" : "manual", `${vad} ${automatic}`);
            assert.equal(radio.checked_variable.state, "ok");
            radio.selectFunction(chosen);
            assert.deepEqual(s.calls, turned.map(part => `${source} ${part}`), `${vad} ${automatic} → ${chosen}`);
        }
    });

    test(`the ${source}'s sensitivity waits while either of its switches is being saved`, async () => {
        for (const [vad, automatic] of [["pending", "ok"], ["ok", "pending"]]) {
            const s = await load({ [`current${name}VadFilter`]: { data: false, state: vad } satisfies Setting,
                [`currentEnableAutomatic${name}Threshold`]: { data: true, state: automatic } satisfies Setting });
            assert.equal(s.sensitivity[source].checked_variable.state, "pending", `${vad} ${automatic}`);
        }
    });
}
