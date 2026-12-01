import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, findIn, draw, componentName } from "../../../../../../logics/test/hookHarness.ts";
import * as realtimeSource from "../../../../../../logics/transcription/realtimeSourceInUse.ts";
import * as cloudTranscription from "../../../../../../logics/configs/cloudTranscription.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import { styleOf } from "../../../../../../logics/test/styleSource.ts";

// 「自動選択」 heads the field column of the microphone row and of the speaker row alike, over the
// lists it chooses for, its switch where the lists start. It was put beside the lists, between the
// label column and the field column, where it lined up with neither.
const MultiDropdownMenuContainer = () => null, DropdownMenu = () => null, SettingSwitch = () => null, PagePointer = () => null;


// What the realtime captions listen to (useRealtimeASR) and the engine in use, as a test sets them.
type Realtime = { settings: unknown; endpoints: unknown; engine: string | null; sent: unknown[][] };
const load = async (realtime: Realtime = { settings: null, endpoints: {}, engine: "SpeechCpp", sent: [] }) => {
    const runtime = hooks();
    const device = await loadModule<typeof import("./Device.tsx")>(new URL("./Device.tsx", import.meta.url), runtime, {
        "./VoiceRouteSettings": { VoiceRouteSettings: () => null },
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key} ${JSON.stringify(values)}` : key }) },
        "@store": { useStore_IsBreakPoint: () => ({ currentIsBreakPoint: { data: false } }) },
        "@ui_configs": { ui_configs: {} },
        "@logics_configs": { useDevice: () => ({
            currentEnableAutoMicSelect: { data: true }, currentEnableAutoSpeakerSelect: { data: true },
            currentMicDeviceOptions: { data: [] }, currentMicHostList: { data: [] }, currentSpeakerDeviceOptions: { data: [] },
            currentSelectedMicHost: { data: "" }, currentSelectedMicDeviceId: { data: "" }, currentSelectedSpeakerDeviceId: { data: "" },
            currentMicVadFilter: { data: false, state: "ok" }, currentSpeakerVadFilter: { data: false, state: "ok" },
            currentEnableAutomaticMicThreshold: { data: true, state: "ok" }, currentEnableAutomaticSpeakerThreshold: { data: true, state: "ok" },
            currentVadAvailable: { data: true },
        }), useTranscription: () => ({ currentSelectedTranscriptionEngine: { data: realtime.engine } }) },
        "../../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({ settings: realtime.settings, endpoints: realtime.endpoints,
            send: (...args: unknown[]) => { realtime.sent.push(args); } }) },
        "../../../../../../logics/transcription/realtimeSourceInUse": realtimeSource,
        "../../../../../../logics/configs/cloudTranscription": cloudTranscription,
        "../_templates/Templates": { MultiDropdownMenuContainer },
        "../_components": { SectionLabelComponent: () => null, LabelComponent: () => null, DropdownMenu,
            ThresholdComponent: () => null, RadioButton: () => null, SettingSwitch },
        "../_components/advanced_section/AdvancedSection": { AdvancedSection: () => null },
        "../_components/page_pointer/PagePointer": { PagePointer },
        "../_components/hint/Hint": { HintDescriptions: "hints" },
    });
    const page = runtime.render(device.Device).props.children;
    // The device rows come first, before 「詳細設定」.
    // Each row is the page's own row component, drawn as React would.
    const [mic, speaker] = page.props.children.slice(0, 2).map((node: TreeNode) => draw(node));
    return { device, mic, speaker, runtime };
};

test("the microphone's 自動選択 is the first part of the column of lists, over the host and the device", async () => {
    const { device, mic } = await load();
    const settings = findIn(mic, node => node.type === MultiDropdownMenuContainer).props.dropdown_settings;
    assert.equal(settings[0].insert_component, device.AutoSelectSwitch);
    assert.equal(settings[0].insert_to, undefined, "not beside the lists, but in their column");
    assert.deepEqual(settings.slice(1).map((row: { dropdown_id?: string }) => row.dropdown_id), ["mic_host", "mic_device"]);

    // The shared lists draw an insert without a side in the column of lists, in its order.
    const runtime = hooks();
    const { MultiDropdownMenu } = await loadModule<typeof import("../_components/dropdown_menu/DropdownMenu.tsx")>(new URL("../_components/dropdown_menu/DropdownMenu.tsx", import.meta.url), runtime);
    const drawn = runtime.render(MultiDropdownMenu, { dropdown_settings: settings });
    const column = findIn(drawn, node => node.props?.className === "wrapper");
    const [first, ...lists] = column.props.children;
    assert.equal(first.type, device.AutoSelectSwitch);
    assert.equal(lists.length, 2);
    // Nothing before or after the column: the inserts beside it are empty.
    const [before, , after] = drawn.props.children.props.children;
    assert.deepEqual([before.length, after.length], [0, 0], "nothing beside the column");
});

test("the speaker's 自動選択 sits over its list in the same way", async () => {
    const { device, speaker } = await load();
    const contents = findIn(speaker, node => node.props?.className === "device_contents");
    const [check, list] = contents.props.children;
    assert.equal(check.type, device.AutoSelectSwitch);
    assert.equal(list.type, DropdownMenu);
    // One over the other, as the microphone's column of lists, with the same space between.
    const css = (await import("node:fs")).readFileSync(new URL("./Device.css.ts", import.meta.url), "utf8");
    const rule = styleOf(css, "device_contents");
    assert.match(rule, /flexDirection: "column",/);
    assert.match(rule, /gap: "1\.2rem",/);
});

test("the switch starts where the lists start: the space around it goes into the gap between the columns", async () => {
    const { device } = await load();
    const runtime = hooks();
    const drawn = runtime.render(device.AutoSelectSwitch, { secondary_label: "Auto select", variable: { data: true }, toggleFunction() {} });
    assert.equal(drawn.props.className, "auto_select");
    const box = drawn.props.children;
    // The settings' switch with its name beside it, and the smaller target of a control among others.
    assert.equal(box.type, SettingSwitch);
    assert.deepEqual([box.props.show_label, box.props.dense, box.props.label], [true, true, "Auto select"]);
    const css = (await import("node:fs")).readFileSync(new URL("./Device.css.ts", import.meta.url), "utf8");
    const rule = styleOf(css, "auto_select");
    assert.match(rule, /marginInlineStart: "-0\.8rem",/, "as wide as the space before the dense switch");
    const target = styleOf((await import("node:fs")).readFileSync(new URL("../_components/setting_switch/SettingSwitch.css.ts", import.meta.url), "utf8"), "target");
    assert.match(target, /\[`&\.\$\{dense\}`\]: \{ padding: "\.8rem 0 \.8rem \.8rem" \},/);
});

// #1510 (★1 (b) of #1634): the speech recognition on this PC listens to this page's microphone and
// speaker, unless "Realtime captions" on the speech recognition page overrides them. Only then a
// row under them says which input it hears and leads there, to the very field.
test("under the microphone and the speaker, a row says what overrides them and leads to the realtime captions' choice", async () => {
    const realtime: Realtime = { settings: null, endpoints: {}, engine: "SpeechCpp", sent: [] };
    const { mic, speaker, runtime } = await load(realtime);
    const pointer = (part: TreeNode) => {
        const row = findIn(part, node => componentName(node) === "RealtimeSourcePointer");
        const drawn = runtime.render(row.type as (props: unknown) => unknown, row.props);
        return drawn === null ? null : findIn(drawn, node => node.type === PagePointer).props;
    };
    // While the captions' settings are not known, no row.
    assert.deepEqual([pointer(mic), pointer(speaker)], [null, null]);
    // It asks for them and for each source's inputs.
    assert.deepEqual(realtime.sent.filter(args => args[0] === "/get/data/realtime_asr_endpoints"), [["/get/data/realtime_asr_endpoints", { source: "mic" }],
        ["/get/data/realtime_asr_endpoints", { source: "speaker" }]]);
    // Following this page, as by default: no row, the page's own choice is what is heard.
    realtime.settings = { mic: { language: "ja", endpoint: null, follow_default: true }, speaker: { language: "en", endpoint: null } };
    assert.deepEqual([pointer(mic), pointer(speaker)], [null, null]);
    // An override: the row says which input the speech recognition on the PC listens to instead.
    const usb = { name: "usb", serial: 1 };
    realtime.settings = { mic: { language: "ja", endpoint: usb, follow_default: false },
        speaker: { language: "en", endpoint: null, follow_default: true, follow_devices: false } };
    realtime.endpoints = { mic: { endpoints: [{ endpoint: usb, label: "USB Microphone" }] } };
    assert.deepEqual(pointer(mic), { label: "config_page.device.realtime_mic_pointer.label",
        status: 'config_page.device.realtime_mic_pointer.in_use {"device":"USB Microphone"}', description: "config_page.device.realtime_mic_pointer.desc",
        tab: "transcription", target: "realtime_mic", action: "config_page.device.realtime_mic_pointer.action" });
    assert.deepEqual(pointer(speaker), { label: "config_page.device.realtime_speaker_pointer.label",
        status: 'config_page.device.realtime_speaker_pointer.in_use {"device":"config_page.device.realtime_speaker_pointer.default"}',
        description: "config_page.device.realtime_speaker_pointer.desc", tab: "transcription", target: "realtime_speaker",
        action: "config_page.device.realtime_speaker_pointer.action" });
    // With an API engine in use, recognition records this page's choice: no row.
    realtime.engine = "Groq_Whisper";
    assert.equal(pointer(mic), null);
});

// #1510: which input the speech recognition on the PC listens to, from the captions' settings.
test("the input in use is this page's, or an override: the system's default, the one chosen, one not connected, or none", () => {
    const usb = { name: "usb", serial: 1 };
    const endpoints = { mic: { endpoints: [{ endpoint: usb, label: "USB Microphone" }] } };
    const settings = (mic: object) => ({ mic: { language: "ja", endpoint: null, ...mic }, speaker: { language: "en", endpoint: null } });
    assert.equal(realtimeSource.realtimeSourceInUse(null, endpoints, "mic"), null);
    // No device pinned follows this page, whatever follow_default says (a file saved before #1510).
    assert.deepEqual(realtimeSource.realtimeSourceInUse(settings({}), endpoints, "mic"), { kind: "devices" });
    assert.deepEqual(realtimeSource.realtimeSourceInUse(settings({ follow_default: false }), endpoints, "mic"), { kind: "devices" });
    assert.deepEqual(realtimeSource.realtimeSourceInUse(settings({ endpoint: usb, follow_devices: true }), endpoints, "mic"), { kind: "devices" });
    // The overrides.
    assert.deepEqual(realtimeSource.realtimeSourceInUse(settings({ follow_default: true, follow_devices: false }), endpoints, "mic"), { kind: "default" });
    assert.deepEqual(realtimeSource.realtimeSourceInUse(settings({ follow_default: false, follow_devices: false }), endpoints, "mic"), { kind: "unset" });
    assert.deepEqual(realtimeSource.realtimeSourceInUse(settings({ endpoint: usb, follow_default: false }), endpoints, "mic"), { kind: "device", label: "USB Microphone" });
    assert.deepEqual(realtimeSource.realtimeSourceInUse(settings({ endpoint: { name: "gone" }, follow_default: false }), endpoints, "mic"), { kind: "missing" });
    assert.deepEqual(realtimeSource.realtimeSourceInUse(settings({ endpoint: usb, follow_default: false }), {}, "mic"), { kind: "missing" }, "the list not read yet");
});
