import assert from "node:assert/strict";
import { test, vi } from "vitest";
import i18next from "i18next";
import type { i18n as I18n } from "i18next";
import { asTimerFunction, find, findIn, hooks, isRecord, kitStandIns, loadModule, unchecked } from "../test/hookHarness.ts";
import { loadBridgeRoutes, deferred, flush } from "../test/bridgeHarness.ts";
import { branchAt, readLocale, textAt } from "../test/locales.ts";
import { keepRecentLogs } from "./messageLogLimit.ts";
import * as chatboxLength from "./chatboxLength.ts";
import { decodeLogUpdate, encodeLogUpdate } from "./vrPanelWire.ts";
import type { MessageLogRow } from "../transcription/realtimeCaptionState.ts";

// The endpoint and the value useMessage sends; a message goes with its row: { id, message }.
type Sent = [endpoint: string, data: { id?: unknown }];

async function setup(send: (...args: Sent) => unknown = async () => true, reset: (...args: unknown[]) => unknown = async () => true, i18n: I18n | null = null) {
    // Rendered before loadBridgeRoutes has loaded it, it stops with a TypeError, as rendering undefined did.
    let useMessage: typeof import("./useMessage.ts").useMessage = () => { throw new TypeError("useMessage is not a function"); };
    let withHeldLine: typeof import("./useMessage.ts").withHeldLine | undefined;
    const writes: Sent[] = [], typingWrites: unknown[] = [], endpoints: unknown[] = [];
    const subject = await loadBridgeRoutes(async ({ runtime, stores }) => {
        ({ useMessage, withHeldLine } = await loadModule<typeof import("./useMessage.ts")>(new URL("./useMessage.ts", import.meta.url), runtime, {
            "@store": stores,
            // The log's notices take their words from i18next outside React (#1326).
            i18next: i18n ?? { t: (key: string) => key, exists: () => false },
            "./ipcClient.ts": { sendCommand: (...args: unknown[]) => {
                endpoints.push(args[0]);
                if (args[0] !== "/run/send_message_box") {
                    typingWrites.push(args[0]);
                    return reset(...args);
                }
                // A message is sent with its row.
                const [endpoint, data] = args;
                assert.ok(typeof endpoint === "string" && isRecord(data), "a message goes with its row");
                const sent: Sent = [endpoint, data];
                writes.push(sent);
                return send(...sent);
            } },
            "../transcription/useRealtimeASR": {}, "../transcription/realtimeCaptionState": {},
            "./messageLogLimit": { keepRecentLogs },
        }));
        return { useMessage };
    }, i18n);
    return { ...subject, writes, typingWrites, endpoints, message: subject.runtime.render(useMessage), withHeldLine,
        rows: () => subject.runtime.store.get(subject.stores.Atom_MessageLogs).data,
        receive: (status: number, result: unknown) => subject.receiveRoutes({ endpoint: "/run/send_message_box", status, result }),
    };
}

for (const mode of ["false", "throw", "reject"]) test(`send ${mode} resolves only its row as failed without retry`, async () => {
    const subject = await setup((_, data) => {
        if (data.id === "other") return true;
        if (mode === "throw") throw Error("transport failed");
        return mode === "reject" ? Promise.reject(Error("transport failed")) : false;
    });
    await subject.message.sendMessage("Still waiting", "other");
    assert.equal(await subject.message.sendMessage("Keep this text", "failed"), false);
    assert.deepEqual(subject.rows().map(row => [row.id, row.status]), [["other", "pending"], ["failed", "failed"]]);
    assert.equal(subject.rows()[1].messages.original.message, "Keep this text");
    assert.equal(subject.writes.length, 2);
    assert.deepEqual(subject.typingWrites, ["/run/stop_typing_message_box", "/run/stop_typing_message_box"]);
});

for (const status of [400, 404, 423, 500]) test(`terminal ${status} response clears pending and a late success can settle an uncertain row`, async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup();
    await subject.message.sendMessage("First", "first");
    await subject.message.sendMessage("Second", "second");
    subject.receive(status, { message: "failure", error_code: "unknown" });
    assert.deepEqual(subject.rows().map(row => row.status), ["failed", "failed"]);
    subject.receive(200, { id: "first", translations: [{ message: "translated", transliteration: [] }] });
    assert.deepEqual(subject.rows().map(row => row.status), ["ok", "failed"]);
    assert.equal(subject.rows()[0].messages.translations[0].message, "translated");
    assert.equal(subject.writes.length, 2);
    assert.deepEqual(subject.reads, []);
});

test("a correlated error only settles that pending row", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const subject = await setup();
    await subject.message.sendMessage("First", "first");
    await subject.message.sendMessage("Second", "second");
    // The backends name the row on a lock timeout, a missing endpoint or an internal error.
    subject.receive(423, { message: "Locked endpoint (busy)", data: { id: "second" } });
    assert.deepEqual(subject.rows().map(row => row.status), ["pending", "failed"]);
    subject.receive(500, { message: "Internal error", data: { id: "unknown" } });
    assert.deepEqual(subject.rows().map(row => row.status), ["pending", "failed"], "another row's failure leaves this one waiting");
});

test("a null answer during shutdown changes no row and does not throw", async () => {
    const subject = await setup();
    await subject.message.sendMessage("First", "first");
    assert.doesNotThrow(() => subject.message.updateSentMessageLogById(null));
    subject.receive(200, null);
    assert.deepEqual(subject.rows().map(row => [row.id, row.status]), [["first", "pending"]]);
});

test("successful transport stays pending until a success response, including an immediate response", async () => {
    const subject = await setup();
    await subject.message.sendMessage("Hello", "ok");
    subject.receive(348, {});
    assert.equal(subject.rows()[0].status, "pending");
    subject.receive(200, { id: "ok", translations: [] });
    assert.equal(subject.rows()[0].status, "ok");
    const immediate = await setup((_, data) => {
        immediate.receive(200, { id: data.id, translations: [] });
        return true;
    });
    await immediate.message.sendMessage("Hello", "immediate");
    assert.equal(immediate.rows()[0].status, "ok");
});

test("late transport failure cannot downgrade success; backend stop settles remaining pending sends", async () => {
    const write = deferred();
    const subject = await setup(() => write.promise);
    const sent = subject.message.sendMessage("Hello", "ok");
    subject.receive(200, { id: "ok", translations: [] });
    write.resolve(false);
    await sent;
    assert.equal(subject.rows()[0].status, "ok");
    const waiting = await setup();
    await waiting.message.sendMessage("Hello", "waiting");
    waiting.backendStopped();
    assert.equal(waiting.rows()[0].status, "failed");
    assert.equal(waiting.writes.length, 1);
});

test("submit resets typing before an outstanding send and keeps the two-second start cooldown", async () => {
    let now = 2000;
    vi.spyOn(Date, "now").mockImplementation(() => now);
    const write = deferred(), subject = await setup(() => write.promise);
    subject.message.startTyping();
    const sent = subject.message.sendMessage("Hello", "pending");
    assert.deepEqual(subject.endpoints, ["/run/typing_message_box", "/run/stop_typing_message_box", "/run/send_message_box"]);
    assert.equal(subject.rows()[0].status, "pending");
    now = 3999;
    subject.message.startTyping();
    assert.equal(subject.typingWrites.length, 2);
    now = 4000;
    subject.message.startTyping();
    assert.equal(subject.typingWrites.at(-1), "/run/typing_message_box");
    assert.equal(subject.typingWrites.length, 3);
    write.resolve(true);
    await sent;
});

test("empty submissions reset typing without creating or sending a row", async () => {
    const subject = await setup();
    for (const value of ["", " \n\t", null]) assert.equal(await subject.message.sendMessage(value), false);
    assert.deepEqual(subject.rows(), []);
    assert.deepEqual(subject.writes, []);
    assert.deepEqual(subject.typingWrites, Array(3).fill("/run/stop_typing_message_box"));
});

for (const mode of ["throw", "reject"]) test(`a reset ${mode} does not block message settlement`, async () => {
    const subject = await setup(async () => true, () => {
        if (mode === "throw") throw Error("reset failed");
        return Promise.reject(Error("reset failed"));
    });
    assert.equal(await subject.message.sendMessage("Hello", "ok"), true);
    subject.receive(200, { id: "ok", translations: [] });
    assert.equal(subject.rows()[0].status, "ok");
});

for (const failed of [false, true]) test(`acknowledgement preserves original readings and translations after ${failed ? "unconfirmed" : "pending"} state, including VR mirroring`, async () => {
    const subject = await setup();
    await subject.message.sendMessage("日本語", "readings");
    const before = subject.rows(), pending = before[0];
    if (failed) subject.message.failSentMessageLog({ id: "readings" });
    const original = { message: "日本語", transliteration: [{ orig: "日本語", hira: "にほんご", hepburn: "nihongo" }] };
    const translations = [{ message: "Japanese", transliteration: [] }];
    subject.receive(200, { id: "readings", original, translations });
    assert.deepEqual(subject.rows()[0], { ...pending, status: "ok", messages: { original, translations } });
    const first = encodeLogUpdate(null, { state: "ok", data: before });
    const mirror = decodeLogUpdate(null, first.message);
    const update = encodeLogUpdate(first.sent, { state: "ok", data: subject.rows() });
    assert.deepEqual(decodeLogUpdate(mirror, update.message)?.rows, subject.rows());
    subject.message.failSentMessageLog({ id: "readings" });
    assert.equal(subject.rows()[0].status, "ok");
});

test("translation-off acknowledgements retain original readings and partial replies retain existing content", async () => {
    const subject = await setup();
    await subject.message.sendMessage("日本語", "original");
    const original = { message: "日本語", transliteration: [{ orig: "日本語", hira: "にほんご", hepburn: "nihongo" }] };
    subject.receive(200, { id: "original", original, translations: [] });
    subject.receive(200, { id: "original" });
    assert.deepEqual(subject.rows()[0].messages, { original, translations: [] });
});

type Subject = Awaited<ReturnType<typeof setup>>;

async function composer(subject: Subject, autoClear = false) {
    const runtime = hooks();
    runtime.store = subject.runtime.store;
    const { MessageInputBox } = await loadModule<typeof import("../../views/app/main_page/main_section/message_container/message_input_box/MessageInputBox.tsx")>(new URL("../../views/app/main_page/main_section/message_container/message_input_box/MessageInputBox.tsx", import.meta.url), runtime, {
        "@store": subject.stores,
        "@logics_common": { useProvidedMessageActions: () => subject.message, withHeldLine: subject.withHeldLine },
        "@logics_configs": { useSettingValue: (name: string) => ({ data: name === "SendMessageButtonType" ? "show" : autoClear }) },
        "@logics_main": { useMessageLogScroll: () => ({ scrollToBottom() {} }) },
        "../../../../../../logics/common/chatboxLength": chatboxLength,
        "./ChatboxLengthWarning": { CHATBOX_LENGTH_WARNING_ID: "length-warning" },
        "../log_font_buttons/LogFontButtons": { LogFontButtons: "log-font-buttons" },
    });
    const render = () => runtime.render(MessageInputBox.type);
    const field = () => {
        const textarea = find(render(), node => node.type === kitStandIns.Textarea);
        assert.ok(textarea);
        return textarea;
    };
    return { render, field, input: () => runtime.store.get(subject.stores.Atom_MessageInputValue).data,
        change: (value: string) => { field().props.onChange({ currentTarget: { value } }); render(); },
        enter: (extra = {}) => field().props.onKeyDown({ key: "Enter", keyCode: 13, nativeEvent: {}, preventDefault() {}, ...extra }),
        key: (key: string) => field().props.onKeyDown({ key, shiftKey: true, nativeEvent: {}, preventDefault() {} }),
    };
}

for (const success of [true, false]) for (const autoClear of [true, false]) {
    test(`desktop Enter resets typing with success=${success}, auto-clear=${autoClear}`, async () => {
        // The id the browser gives; the component never reads it.
    vi.spyOn(globalThis, "setTimeout").mockImplementation(asTimerFunction("setTimeout", () => 0));
        const subject = await setup(async () => success), input = await composer(subject, autoClear);
        input.change("Hello");
        input.enter();
        input.render();
        await flush();
        assert.equal(subject.typingWrites.at(-1), "/run/stop_typing_message_box");
        assert.equal(subject.rows()[0].status, success ? "pending" : "failed");
        assert.equal(input.input(), autoClear ? "" : "Hello");
        const sendIndex = subject.endpoints.indexOf("/run/send_message_box");
        assert.equal(subject.endpoints[sendIndex - 1], "/run/stop_typing_message_box");
    });
}

// Decided on 2026-11-25 (#1194): the field is the kit's Textarea without a frame of its own inside
// the composer's frame, filling it; the frame keeps the composer's look and the size of its words.
test("the composer's field is the kit's Textarea inside the composer's frame, named and described as before", async () => {
    const subject = await setup(), input = await composer(subject);
    const field = input.field().props;
    assert.deepEqual([field.inFrame, field.fill, field.className, field["data-message-input"], field["aria-label"], field.placeholder],
        [true, true, "message_box_input_area", "", "studio.message_input", "studio.message_placeholder"]);
    const frame = findIn(input.render(), node => node.props?.className === "message_box_wrapper");
    assert.equal(findIn(frame, node => node.type === kitStandIns.Textarea).props.inFrame, true);
    // Over the chatbox's 144 characters, the warning under the composer describes the field.
    assert.equal(field["aria-describedby"], undefined);
    input.change("a".repeat(145));
    assert.equal(input.field().props["aria-describedby"], "length-warning");
});

test("desktop empty submit, user clear, programmatic clear and blur reset typing", async () => {
    const subject = await setup(), input = await composer(subject);
    input.change("Hello");
    input.change(" ");
    assert.equal(subject.typingWrites.at(-1), "/run/stop_typing_message_box");
    const beforeEmptySubmit = subject.typingWrites.length;
    input.enter();
    assert.equal(subject.typingWrites.length, beforeEmptySubmit + 1);
    assert.equal(subject.rows().length, 0);
    assert.equal(subject.writes.length, 0);
    input.change("Hello again");
    const beforeClear = subject.typingWrites.length;
    subject.message.updateMessageInputValue("");
    input.render();
    assert.equal(subject.typingWrites.length, beforeClear + 1);
    input.change("Retained draft");
    input.field().props.onBlur();
    assert.equal(subject.typingWrites.at(-1), "/run/stop_typing_message_box");
});

for (const success of [true, false]) test(`Quick Chat handoff resets typing and preserves acceptance=${success}`, async () => {
    const subject = await setup(async () => success), runtime = hooks(), finished: unknown[] = [];
    // Called before the controller has listened, it stops with a TypeError, as calling undefined did.
    let receive: () => Promise<unknown> = async () => { throw new TypeError("receive is not a function"); };
    let request: unknown = null;
    const { QuickChatController } = await loadModule<typeof import("../../views/app/_app_controllers/QuickChatController.tsx")>(new URL("../../views/app/_app_controllers/QuickChatController.tsx", import.meta.url), runtime, {
        "@tauri-apps/api/core": { invoke: async (name: string, args: unknown) => {
            if (name === "quick_chat_take") { const next = request; request = null; return next; }
            if (name === "quick_chat_finish") finished.push(args);
        } },
        "@tauri-apps/api/event": { listen: async (_: string, callback: () => Promise<unknown>) => { receive = callback; return () => {}; } },
        "@useI18n": { useI18n: () => ({ i18n: { language: "en" } }) },
        "../../../logics/common/useMessage": { useMessage: () => subject.message },
        "../../../logics/theme/themes.ts": { themeSetting: () => null },
        "@logics_common": {
            useIsBackendReady: () => ({ currentIsBackendReady: { data: true } }),
            useIsSoftwareUpdating: () => ({ currentIsSoftwareUpdating: { data: false } }),
            useIsOpenedConfigPage: () => ({ currentIsOpenedConfigPage: { data: false } }),
        },
        "@logics_configs": {
            useAppearance: () => ({ currentSendMessageButtonType: { data: "show" },
                currentUiScaling: { data: 100 }, currentSelectedFontFamily: { data: "Yu Gothic UI" } }),
            useOthers: () => ({ currentEnableAutoClearMessageInputBox: { data: true } }),
        },
    });
    runtime.render(QuickChatController);
    await flush();
    request = { id: "quick", message: "日本語" };
    await receive();
    assert.deepEqual(subject.endpoints, ["/run/stop_typing_message_box", "/run/send_message_box"]);
    assert.deepEqual(finished, [{ id: "quick", accepted: success }]);
    assert.equal(subject.rows()[0].status, success ? "pending" : "failed");
    if (success) {
        const original = { message: "日本語", transliteration: [{ orig: "日本語", hira: "にほんご", hepburn: "nihongo" }] };
        subject.receive(200, { id: "quick", original, translations: [] });
        assert.deepEqual(subject.rows()[0].messages.original, original);
    }
    runtime.unmount();
});

test("output failure warns without failing or resending a successful message row", async () => {
    const subject = await setup();
    await subject.message.sendMessage("Original", "partial");
    subject.receiveRoutes({ status: 400, endpoint: "/run/message_output_error", result: {
        error_code: "MESSAGE_OUTPUT_FAILED", data: { id: "partial", source: "chat", output: "overlay_large" },
    } });
    assert.equal(subject.rows()[0].status, "pending");
    const original = { message: "Original", transliteration: [{ orig: "Original", hira: "reading" }] };
    subject.receive(200, { id: "partial", original, translations: [], output_failures: [{ output: "overlay_large" }] });
    assert.equal(subject.rows()[0].status, "ok");
    assert.deepEqual(subject.rows()[0].messages.original, original);
    assert.equal(subject.notices[0].type, "warning");
    // A notice's options name its category.
    assert.equal(subject.notices[0].options?.category_id, "MESSAGE_OUTPUT_FAILED.overlay_large");
    assert.equal(subject.writes.length, 1);
    assert.deepEqual(subject.reads, []);
});

// Every code the sidecar puts on /run/transcription_recognition_error.
const RECOGNITION_FAILURES = ["AUDIO_OPEN_ERROR", "AUDIO_READ_ERROR", "VAD_INFERENCE_ERROR",
    "TRANSCRIBER_INIT_ERROR", "ASR_ERROR", "CLEANUP_TIMEOUT"];

for (const language of ["en", "ja"]) test(`${language}: recognition failures are logged in the UI language, naming the Windows question for the microphone`, async () => {
    const translation = readLocale(language);
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation } }, interpolation: { escapeValue: false } });
    const subject = await setup(undefined, undefined, i18n);
    const log = (result: unknown) => subject.receiveRoutes({ status: 200, endpoint: "/run/transcription_recognition_error", result });
    const failure = (error_code: string, source: string) => ({ error_code, stage: "recording", source, message: "English default", recoverable: false });
    log(failure("AUDIO_OPEN_ERROR", "mic"));
    log(failure("AUDIO_OPEN_ERROR", "speaker"));
    log(failure("ASR_ERROR", "mic"));
    log({ message: "Mic speech recognition request failed. Check your network connection.", data: null });
    log(failure("NOT_A_CODE", "mic"));
    // These tests read the backend_errors texts by code.
    const errors = branchAt(translation, "backend_errors");
    assert.deepEqual(subject.rows().map(row => [row.category, row.messages.original.message]), [
        ["system", errors.AUDIO_OPEN_ERROR_mic], ["system", errors.AUDIO_OPEN_ERROR_speaker], ["system", errors.ASR_ERROR],
        ["system", "Mic speech recognition request failed. Check your network connection."], ["system", "English default"],
    ]);
    assert.match(textAt(errors, "AUDIO_OPEN_ERROR_mic"), /Windows/);
    assert.doesNotMatch(textAt(errors, "AUDIO_OPEN_ERROR_speaker"), /Windows/);
    for (const code of RECOGNITION_FAILURES) assert.ok(errors[code], code);
    assert.deepEqual(subject.reads, []);
});

// The core adds `cause` when a cloud engine said why it failed (native/transcription/src/providers.rs, ApiError).
const ENGINE_CAUSES = ["TRANSCRIPTION_API_AUTH_FAILED", "TRANSCRIPTION_API_RATE_LIMITED", "TRANSCRIPTION_API_TIMEOUT",
    "TRANSCRIPTION_API_SERVER_ERROR"];

for (const language of ["en", "ja"]) test(`${language}: a cloud engine's reason for failing is logged instead of the general text`, async () => {
    const translation = readLocale(language);
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation } }, interpolation: { escapeValue: false } });
    const subject = await setup(undefined, undefined, i18n);
    const log = (result: unknown) => subject.receiveRoutes({ status: 200, endpoint: "/run/transcription_recognition_error", result });
    for (const cause of ENGINE_CAUSES) log({ error_code: "ASR_ERROR", stage: "asr", source: "mic", message: "English default", cause });
    // A cause the UI has no text for falls back to the general text.
    log({ error_code: "ASR_ERROR", stage: "asr", source: "mic", message: "English default", cause: "TRANSCRIPTION_API_SOMETHING_NEW" });
    // These tests read the backend_errors texts by code.
    const errors = branchAt(translation, "backend_errors");
    assert.deepEqual(subject.rows().map(row => row.messages.original.message), [...ENGINE_CAUSES.map(code => errors[code]), errors.ASR_ERROR]);
    for (const code of ENGINE_CAUSES) assert.notEqual(errors[code], errors.ASR_ERROR, code);
});

// The core says what the word filter caught in English only (native/core/src/controller/messages.rs).
test("a word the filter caught is logged as the core's message", async () => {
    const translation = readLocale("ja");
    const i18n = i18next.createInstance();
    await i18n.init({ lng: "ja", resources: { ja: { translation } }, interpolation: { escapeValue: false } });
    const subject = await setup(undefined, undefined, i18n);
    subject.receiveRoutes({ status: 200, endpoint: "/run/word_filter", result: { message: "Detected by word filter: hello" } });
    assert.deepEqual(subject.rows().map(row => [row.category, row.messages.original.message]), [["system", "Detected by word filter: hello"]]);
});

for (const accepted of [true, false]) test(`holding Enter and duplicate clicks send once until handoff settles (${accepted})`, async () => {
    // The id the browser gives; the component never reads it.
    vi.spyOn(globalThis, "setTimeout").mockImplementation(asTimerFunction("setTimeout", () => 0));
    const handoff = deferred(), subject = await setup(() => handoff.promise), input = await composer(subject);
    input.change("同じ下書き");
    input.enter();
    input.enter({ repeat: true });
    input.enter({ repeat: true });
    input.enter(); // Another non-repeat keydown before the handoff settles.
    const button = find(input.render(), node => typeof node.props.onSubmitFunction === "function");
    assert.ok(button);
    assert.equal(button.props.pending, true);
    button.props.onSubmitFunction({ preventDefault() {} });
    assert.equal(subject.writes.length, 1);
    handoff.resolve(accepted);
    await flush();
    input.enter({ repeat: true }); // Still held after settlement: never resend.
    assert.equal(subject.writes.length, 1);
    assert.equal(input.input(), "同じ下書き");
    assert.equal(find(input.render(), node => typeof node.props.onSubmitFunction === "function")?.props.pending, false);
    input.enter(); // A deliberate later message, including identical text, is allowed.
    await flush();
    assert.equal(subject.writes.length, 2);
    assert.notEqual(subject.writes[0][1].id, subject.writes[1][1].id);
});

test("main input keeps IME and Shift+Enter guards", async () => {
    const subject = await setup(), input = await composer(subject);
    input.change("変換中");
    input.enter({ nativeEvent: { isComposing: true } });
    input.enter({ keyCode: 229 });
    input.enter({ shiftKey: true });
    assert.equal(subject.writes.length, 0);
});

const sentRow = (id: string, message: unknown) => ({ id, category: "sent", messages: { original: { message } } });
test("history eviction resets to the saved draft and never puts a non-string in the composer", async () => {
    const subject = await setup(), input = await composer(subject);
    // Test data: rows with only what the history reads: received rows have no text, and some rows no id.
    const setRows = (rows: unknown[]) => subject.runtime.store.set(subject.stores.Atom_MessageLogs, { state: "ok", data: unchecked<MessageLogRow[]>(rows) });
    let rows: unknown[] = [sentRow("oldest", "古い文"), sentRow("newer", "新しい文"),
        ...Array.from({ length: 998 }, (_, id) => ({ id: `received-${id}`, category: "received" }))];
    setRows(rows);
    input.change("書きかけの文章");
    input.key("ArrowUp");
    input.key("ArrowUp");
    assert.equal(input.input(), "古い文");
    rows = keepRecentLogs([...rows, { category: "received" }, { category: "received" }]);
    setRows(rows);
    input.key("ArrowDown");
    assert.equal(input.input(), "書きかけの文章");
    input.key("ArrowDown");
    input.key("ArrowUp");
    assert.equal(input.input(), "書きかけの文章");
    input.render(); // Includes the trim/typing effect that used to throw.
    assert.equal(subject.writes.length, 0);
});

test("history follows row identity through appended rows and partial eviction, then restores the draft", async () => {
    const subject = await setup(), input = await composer(subject);
    // Test data: rows with only what the history reads: received rows have no text, and some rows no id.
    const setRows = (rows: unknown[]) => subject.runtime.store.set(subject.stores.Atom_MessageLogs, { state: "ok", data: unchecked<MessageLogRow[]>(rows) });
    setRows([sentRow("a", "same"), sentRow("b", "same")]);
    input.change("draft");
    input.key("ArrowUp");
    setRows([sentRow("b", "same"), sentRow("c", "new"), sentRow("bad", undefined)]);
    input.key("ArrowDown");
    assert.equal(input.input(), "new");
    input.key("ArrowDown");
    assert.equal(input.input(), "draft");
    input.key("ArrowUp");
    input.change("edited history becomes a draft");
    input.key("ArrowUp");
    input.key("ArrowDown");
    assert.equal(input.input(), "edited history becomes a draft");
});

// #1622: a microphone line the user checks before it is sent goes into the message box after what the
// box holds, and nothing typed there is lost.
test("a held line goes into the message box after what it holds", async () => {
    const { withHeldLine } = await setup();
    assert.ok(withHeldLine);
    assert.equal(withHeldLine("", "こんにちは"), "こんにちは");
    assert.equal(withHeldLine("Typed", " hello "), "Typed hello");
    assert.equal(withHeldLine("Typed  \n", "hello"), "Typed hello");
    assert.equal(withHeldLine("Typed", "  "), "Typed", "an empty line adds nothing");
    assert.equal(withHeldLine("   ", "hello"), "hello");
});

test("#1622: the recorder's line that waits for the user is a row not sent, and goes into the message box", async () => {
    const subject = await setup();
    const box = () => subject.runtime.store.get(subject.stores.Atom_MessageInputValue).data;
    const spoken = (message: string, extra: object = {}) => subject.receiveRoutes({ endpoint: "/run/transcription_send_mic_message", status: 200,
        result: { original: { message, transliteration: [] }, translations: [], ...extra } });
    spoken("こんにちは", { delivery_reason: "held" });
    assert.equal(box(), "こんにちは");
    spoken("元気ですか", { delivery_reason: "held" });
    assert.equal(box(), "こんにちは 元気ですか", "a second line waits after the first");
    spoken("Sent at once");
    assert.equal(box(), "こんにちは 元気ですか", "a line that went out is not put in the box");
    assert.deepEqual(subject.rows().map(row => [row.messages.original.message, row.status, row.delivery_reason]), [
        ["こんにちは", "not_sent", "held"], ["元気ですか", "not_sent", "held"], ["Sent at once", "ok", undefined]]);
    assert.deepEqual(subject.writes, [], "nothing is sent");
    const mirrored = decodeLogUpdate(null, encodeLogUpdate(null, { state: "ok", data: subject.rows() }).message);
    assert.deepEqual(mirrored?.rows, subject.rows(), "the VR panel shows the same rows");
});

test("#1622: a line put in the box while a sent line is recalled waits after the draft too", async () => {
    const subject = await setup(), input = await composer(subject);
    // Test data: a row with only what the history reads.
    subject.runtime.store.set(subject.stores.Atom_MessageLogs, { state: "ok", data: unchecked<MessageLogRow[]>([sentRow("old", "前の文")]) });
    input.change("書きかけ");
    input.key("ArrowUp");
    assert.equal(input.input(), "前の文");
    subject.receiveRoutes({ endpoint: "/run/transcription_send_mic_message", status: 200,
        result: { original: { message: "こんにちは", transliteration: [] }, translations: [], delivery_reason: "held" } });
    input.render();
    assert.equal(input.input(), "前の文 こんにちは", "the line is shown after the recalled one");
    // The held line's own row is the newest sent line; past it, the draft comes back with the line.
    input.key("ArrowDown");
    assert.equal(input.input(), "こんにちは");
    input.key("ArrowDown");
    assert.equal(input.input(), "書きかけ こんにちは");
    assert.deepEqual(subject.writes, [], "nothing is sent");
});

test("a message kept out of the chatbox by the setting keeps that reason on its row, typed or spoken", async () => {
    const subject = await setup();
    await subject.message.sendMessage("Typed", "typed");
    subject.receive(200, { id: "typed", original: { message: "Typed", transliteration: [] }, translations: [], delivery_reason: "vrchat_off" });
    await subject.message.sendMessage("Reached VRChat", "sent");
    subject.receive(200, { id: "sent", original: { message: "Reached VRChat", transliteration: [] }, translations: [] });
    subject.receiveRoutes({ endpoint: "/run/transcription_send_mic_message", status: 200,
        result: { original: { message: "Spoken", transliteration: [] }, translations: [], delivery_reason: "vrchat_off" } });
    subject.receiveRoutes({ endpoint: "/run/transcription_receive_speaker_message", status: 200,
        result: { original: { message: "Heard", transliteration: [] }, translations: [] } });
    assert.deepEqual(subject.rows().map(row => [row.messages.original.message, row.status, row.delivery_reason, "delivery_reason" in row]), [
        ["Typed", "ok", "vrchat_off", true], ["Reached VRChat", "ok", undefined, false],
        ["Spoken", "ok", "vrchat_off", true], ["Heard", "ok", undefined, false]]);
    const mirrored = decodeLogUpdate(null, encodeLogUpdate(null, { state: "ok", data: subject.rows() }).message);
    assert.deepEqual(mirrored?.rows, subject.rows(), "the VR panel shows the same reason");
});

test("#1999: a message the chatbox skipped because a newer one went out first is a row not sent, typed or spoken", async () => {
    const subject = await setup();
    const box = () => subject.runtime.store.get(subject.stores.Atom_MessageInputValue).data;
    await subject.message.sendMessage("Typed", "typed");
    subject.receive(200, { id: "typed", original: { message: "Typed", transliteration: [] }, translations: [], delivery_reason: "superseded" });
    subject.receiveRoutes({ endpoint: "/run/transcription_send_mic_message", status: 200,
        result: { original: { message: "Spoken", transliteration: [] }, translations: [], delivery_reason: "superseded" } });
    assert.deepEqual(subject.rows().map(row => [row.messages.original.message, row.status, row.delivery_reason]), [
        ["Typed", "not_sent", "superseded"], ["Spoken", "not_sent", "superseded"]]);
    assert.equal(box(), "", "a skipped line is not put in the message box");
    const mirrored = decodeLogUpdate(null, encodeLogUpdate(null, { state: "ok", data: subject.rows() }).message);
    assert.deepEqual(mirrored?.rows, subject.rows(), "the VR panel shows the same rows");
});
