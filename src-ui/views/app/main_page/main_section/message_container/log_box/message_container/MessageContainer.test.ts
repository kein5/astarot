import assert from "node:assert/strict";
import { test } from "vitest";
import { readFile } from "node:fs/promises";
import { hooks, loadModule, find, unchecked, findIn, windowState, nodesIn, treeNode, setRef, draw, componentName } from "../../../../../../../logics/test/hookHarness.ts";
import type { HookRuntime, TreeNode } from "../../../../../../../logics/test/hookHarness.ts";
import { applyRealtimeCaption } from "../../../../../../../logics/transcription/realtimeCaptionState.ts";
import { encodeLogUpdate, decodeLogUpdate } from "../../../../../../../logics/common/vrPanelWire.ts";
import * as speakerNamesLogic from "../../../../../../../logics/common/speakerNames.ts";
import { styleOf } from "../../../../../../../logics/test/styleSource.ts";
import * as speakerLabelsLogic from "../../../../../../../logics/common/speakerLabels.ts";

type RowModule = typeof import("./MessageContainer.tsx");
type RowProps = Parameters<RowModule["MessageContainer"]["type"]>[0];
type Translate = (key: string, options?: { speakers?: string; label?: string }) => string;

// Test data: a log row as the log hands it to the row, with the fields the test sets. The row's other props
// (the actions, the names of the speakers) stay absent, as the log leaves them where it has none.
const rowProps = (row: unknown) => unchecked<RowProps>(row);

// The row with the speakers' part it draws (#447): SpeakerNames.tsx as it is. `t` answers the
// key alone unless a test words it.
const load = async (runtime: HookRuntime, store: { is_vr_panel: boolean }, t: Translate = key => key) => {
    const i18n = { "@useI18n": { useI18n: () => ({ t }) } };
    const speakerNames = await loadModule<typeof import("./SpeakerNames.tsx")>(new URL("./SpeakerNames.tsx", import.meta.url), runtime, {
        "../../../../../../../logics/common/speakerNames.ts": speakerNamesLogic, ...i18n,
        "../../../../../../../logics/common/speakerLabels.ts": speakerLabelsLogic,
        "../../../../../../theme/vars.css.ts": { vars: Object.fromEntries(["a", "b", "c", "d"].map(voice => [`vox_speaker_${voice}`, `var(--vox_speaker_${voice})`])) },
    });
    const row = await loadModule<RowModule>(new URL("./MessageContainer.tsx", import.meta.url), runtime, {
        "@store": windowState(store), "./message_sub_menu_container/MessageSubMenuContainer": { MessageSubMenuContainer: "sub-menu" },
        "./SpeakerNames.tsx": speakerNames, ...i18n,
    });
    return { ...row, speakerNames };
};

// The Japanese words of the speakers' part, enough to read the rows.
const japanese: Translate = (key, options = {}) => ({
    "main_page.message_log.speakers": `話者${options.speakers}`,
    "main_page.message_log.speakers_separator": "・",
    "main_page.message_log.speaker_label": `話者${options.label}`,
    "main_page.message_log.speaker_names_edit": `${options.speakers}に名前を付ける`,
}[key] ?? key);

const heard = (extra: object = {}) => ({ id: "heard", category: "received", status: "ok", created_at: "12:00", source: "realtime_speaker",
    realtime: { source: "speaker", namespace: "session", generation: 4, item_id: "one", revision: 3, state: "translated" },
    speakers: ["A", "B"], messages: { original: { message: "やあ", transliteration: [] }, translations: [] }, ...extra });

test("the voices are written with the names given, and the main window names them from the row", async () => {
    const runtime = hooks(), store = { is_vr_panel: false };
    const { MessageContainer, speakerNames } = await load(runtime, store, japanese);
    const named: unknown[][] = [];
    const nameSpeakers = (namespace: string, names: unknown) => named.push([namespace, names]);
    const who = (tree: TreeNode) => find(tree, node => node.type === "button");
    const whoButton = (tree: TreeNode) => findIn(tree, node => node.type === "button");
    // Without names the label stays as before.
    assert.equal(whoButton(runtime.render(MessageContainer.type, rowProps(heard({ nameSpeakers })))).props.children, "話者A・B");
    const row = rowProps(heard({ speaker_names: { A: "ミカ" }, nameSpeakers }));
    let tree = runtime.render(MessageContainer.type, row);
    assert.equal(whoButton(tree).props.children, "ミカ・話者B");
    assert.equal(whoButton(tree).props["aria-label"], "ミカ・話者Bに名前を付ける");
    assert.equal(whoButton(tree).props["aria-expanded"], false);
    // What naming does is the app's tooltip round the button (bare: the button keeps its place in
    // the row), not a native title, and the button's description, which stays in the page.
    const tip = findIn(tree, node => node.type === "tooltip");
    assert.deepEqual([tip.props.title, tip.props.bare, tip.props.placement], ["main_page.message_log.speaker_names_tooltip", true, undefined]);
    assert.equal(findIn(tip, node => node.type === "button").props["aria-label"], "ミカ・話者Bに名前を付ける");
    assert.equal(whoButton(tree).props.title, undefined);
    const about = findIn(tree, node => node.props?.id !== undefined && node.props.id === whoButton(tree).props["aria-describedby"]);
    assert.deepEqual([about.type, about.props.hidden, about.props.children], ["span", true, "main_page.message_log.speaker_names_tooltip"]);
    assert.equal(find(tree, node => node.type === speakerNames.SpeakerNamesEditor), null);
    whoButton(tree).props.onClick();
    tree = runtime.render(MessageContainer.type, row);
    const editor = findIn(tree, node => node.type === speakerNames.SpeakerNamesEditor);
    assert.deepEqual(editor.props.labels, ["A", "B"]);
    assert.deepEqual(editor.props.names, { A: "ミカ" });
    editor.props.onSave({ A: "ミカ", B: "ユウ" });
    assert.deepEqual(named, [["session", { A: "ミカ", B: "ユウ" }]]);
    // The VR panel and a window that cannot name them show the words only.
    for (const [isVr, props] of [[true, row], [false, rowProps(heard({ speaker_names: { A: "ミカ" } }))]] as const) {
        store.is_vr_panel = isVr;
        tree = runtime.render(MessageContainer.type, props);
        assert.equal(who(tree), null);
        assert.equal(find(tree, node => node.type === "tooltip"), null, "no tooltip without the button");
        assert.ok(find(tree, node => node.type === "p" && node.props.children === "ミカ・話者B"));
    }
});

// #1036: only the label that says who spoke takes the voice's color (A purple, B amber, C green,
// D rose, then over again); the words keep the log's, and several voices take the first one's.
test("the label of who spoke takes its voice's color, and the words keep the log's", async () => {
    const runtime = hooks(), store = { is_vr_panel: false };
    const { MessageContainer } = await load(runtime, store, japanese);
    const label = (tree: TreeNode) => findIn(tree, node => node.type === "button");
    for (const [speakers, voice] of [[["A"], "a"], [["B"], "b"], [["C"], "c"], [["D"], "d"], [["E"], "a"], [["B", "A"], "b"]] as const) {
        const tree = runtime.render(MessageContainer.type, rowProps(heard({ speakers, nameSpeakers() {} })));
        assert.deepEqual(label(tree).props.style, { color: `var(--vox_speaker_${voice})` }, speakers.join("・"));
        // The words, and the state beside the label, are not drawn in the voice's color.
        assert.ok(!JSON.stringify(find(tree, node => node.props?.children === "やあ")?.props ?? {}).includes("vox_speaker"));
        assert.equal(findIn(tree, node => node.props?.children === "main_page.message_log.received").props.style, undefined);
    }
    // The label stays words in the VR panel too, in its voice's color.
    store.is_vr_panel = true;
    const tree = runtime.render(MessageContainer.type, rowProps(heard({ speakers: ["C"] })));
    assert.deepEqual(findIn(tree, node => node.type === "p" && node.props.children === "話者C").props.style, { color: "var(--vox_speaker_c)" });
    // A caption of the user's own words has no speakers and no voice's color.
    store.is_vr_panel = false;
    const own = runtime.render(MessageContainer.type, rowProps(heard({ category: "sent", speakers: ["A"] })));
    assert.ok(!JSON.stringify(own).includes("vox_speaker"));
});

test("a row that goes on with the same voices shows its time and keeps who spoke for screen readers", async () => {
    const runtime = hooks(), store = { is_vr_panel: false };
    const { MessageContainer } = await load(runtime, store, japanese);
    const tree = runtime.render(MessageContainer.type, rowProps(heard({ continues: true, nameSpeakers() {} })));
    assert.ok(find(tree, node => node.props?.children === "12:00"));
    assert.equal(find(tree, node => node.props?.children === "main_page.message_log.received"), null);
    assert.equal(find(tree, node => node.type === "button"), null);
    assert.equal(findIn(tree, node => node.type === "span" && node.props.children === "話者A・B").props.className, "hidden");
    assert.match(findIn(tree, node => typeof node.props?.className === "string" && node.props.className.includes("message_wrapper")).props.className, /continues/);
});

test("the naming form keeps each name within what the core takes and closes on Escape", async () => {
    const runtime = hooks();
    const { speakerNames } = await load(runtime, { is_vr_panel: false });
    const saved: unknown[] = [], closed: boolean[] = [];
    const props = { labels: ["A", "B"], names: { A: "ミカ" }, onSave: (names: unknown) => saved.push(names), onClose: () => closed.push(true) };
    let form = runtime.render(speakerNames.SpeakerNamesEditor, props);
    const inputs = () => {
        const inputNodes: TreeNode[] = [];
        find(form, node => { if (node.type === "input") inputNodes.push(node); return false; });
        return inputNodes;
    };
    assert.deepEqual(inputs().map(input => input.props.value), ["ミカ", ""]);
    assert.equal(inputs()[0].props.maxLength, 32);
    inputs()[1].props.onChange({ target: { value: "  ユウ   さん " } });
    form = runtime.render(speakerNames.SpeakerNamesEditor, props);
    form.props.onSubmit({ preventDefault() {} });
    assert.deepEqual(saved, [{ A: "ミカ", B: "ユウ さん" }]);
    assert.equal(closed.length, 1);
    // A control character cannot be saved.
    inputs()[0].props.onChange({ target: { value: "a\u0007b" } });
    form = runtime.render(speakerNames.SpeakerNamesEditor, props);
    assert.equal(findIn(form, node => node.type === "button" && node.props.type === "submit").props.disabled, true);
    // Enter in a field submits the form even so: nothing is saved and the form stays open.
    let prevented = false;
    form.props.onSubmit({ preventDefault() { prevented = true; } });
    assert.deepEqual([saved.length, closed.length, prevented], [1, 1, true], "the page is not sent anywhere either");
    // Other keys are typed into the names; only Escape closes.
    const typed = { key: "a", prevented: false, preventDefault() { this.prevented = true; }, stopPropagation() {} };
    form.props.onKeyDown(typed);
    assert.deepEqual([closed.length, typed.prevented], [1, false]);
    form.props.onKeyDown({ key: "Escape", preventDefault() {}, stopPropagation() {} });
    assert.equal(closed.length, 2);
    assert.equal(saved.length, 1);
});

test("realtime outcomes render the same row and labels in desktop and VR log mirrors", async () => {
    const runtime = hooks(), store = { is_vr_panel: false };
    const { MessageContainer } = await load(runtime, store);
    for (const source of ["mic", "speaker"] as const) {
        const event = { source, generation: 4, namespace: "session", item_id: "one", revision: 1, state: "final", text: "認識した文" } as const;
        const owner = { [source]: { generation: 4, namespace: "session", requested: true } };
        const pending = applyRealtimeCaption({ rows: [], retired: [] }, event, owner);
        const encoded = encodeLogUpdate(null, { state: "ok", data: pending.rows });
        const mirror = decodeLogUpdate(null, encoded.message);
        assert.ok(mirror);
        for (const isVr of [false, true]) {
            store.is_vr_panel = isVr;
            const node: TreeNode = runtime.render(MessageContainer.type, rowProps((isVr ? mirror.rows : pending.rows)[0]));
            assert.ok(find(node, n => n.props.children === `main_page.message_log.${source === "mic" ? "sending" : "processing"}`));
            assert.equal(Boolean(find(node, n => n.props.className === "loader")), !isVr);
        }
        for (const [outcome, reason, micLabel, speakerLabel] of [
            ["delivered", null, "sent", "received"],
            ["delivered", "vrchat_off", "sent_vrchat_off", "received"],
            ["not_delivered", "expired", "not_sent_expired", "processing_stopped"],
            ["not_delivered", "revoked", "not_sent_revoked", "processing_stopped"],
            ["not_delivered", "superseded", "not_sent_superseded", "processing_stopped"],
            ["not_delivered", "filtered", "not_sent_filtered", "processing_stopped"],
            // #1516: a microphone final too quiet to be speech.
            ["not_delivered", "quiet", "not_sent_quiet", "processing_stopped"],
            // #1622: a microphone final put in the message box for the user to send.
            ["not_delivered", "held", "not_sent_held", "processing_stopped"],
            ["failed", "processing_failed", "send_unconfirmed", "processing_failed"],
        ] as const) {
            const settled = applyRealtimeCaption(pending, { ...event, revision: 3, state: "outcome", outcome, reason }, {});
            const update = encodeLogUpdate(encoded.sent, { state: "ok", data: settled.rows });
            const mirrored = decodeLogUpdate(mirror, update.message);
            assert.ok(mirrored);
            assert.deepEqual(mirrored.rows, settled.rows);
            for (const isVr of [false, true]) {
                store.is_vr_panel = isVr;
                const node: TreeNode = runtime.render(MessageContainer.type, rowProps((isVr ? mirrored.rows : settled.rows)[0]));
                const label = find(node, n => n.props.children === `main_page.message_log.${source === "mic" ? micLabel : speakerLabel}`);
                assert.ok(label);
                assert.equal(find(node, n => n.props.className === "loader"), null);
                if (outcome === "failed") assert.match(label.props.className, /failed/);
                if (outcome === "not_delivered") assert.match(label.props.className, /not_sent/);
                assert.equal(/vrchat_off/.test(label.props.className), reason === "vrchat_off" && source === "mic");
            }
        }
    }
});

test("VR pending label is static; only the desktop renders the animated loader", async () => {
    const runtime = hooks(), store = { is_vr_panel: true };
    const { MessageContainer } = await load(runtime, store);
    const props = { id: "pending", category: "sent", status: "pending", created_at: "12:00",
        messages: { original: { message: "Hello", transliteration: [] }, translations: [] } };
    const vr = runtime.render(MessageContainer.type, rowProps(props));
    assert.equal(find(vr, node => node.props.className === "loader"), null);
    const label = find(vr, node => node.props.children === "main_page.message_log.sending");
    assert.ok(label);
    assert.equal(label.props.className, "category sent_message");
    const css = await readFile(new URL("./MessageContainer.css.ts", import.meta.url), "utf8");
    assert.doesNotMatch(styleOf(css, "category"), /animation:|spinner\(/);
    store.is_vr_panel = false;
    const desktop = runtime.render(MessageContainer.type, rowProps(props));
    assert.ok(find(desktop, node => node.props.className === "loader"));
    assert.match(styleOf(css, "loader"), /style\(spinner\(/);
    for (const isVr of [false, true]) {
        store.is_vr_panel = isVr;
        const failed = runtime.render(MessageContainer.type, rowProps({ ...props, status: "failed" }));
        const failure = findIn(failed, node => node.props.children === "main_page.message_log.send_unconfirmed");
        assert.match(failure.props.className, /failed/);
        assert.equal(find(failed, node => node.props.className === "loader"), null);
        assert.equal(find(failed, node => node.props.children === "main_page.message_log.sent"), null);
    }
});

test("a heard caption names its speakers beside its state, in the desktop log and the VR mirror", async () => {
    const runtime = hooks(), store = { is_vr_panel: false };
    const { MessageContainer } = await load(runtime, store);
    const event = { source: "speaker", generation: 4, namespace: "session", item_id: "one", revision: 1, state: "final",
        text: "こんばんは。こんばんは。", speakers: ["A", "B"] } as const;
    const owner = { speaker: { generation: 4, namespace: "session", requested: true } };
    const state = applyRealtimeCaption({ rows: [], retired: [] }, event, owner);
    const mirror = decodeLogUpdate(null, encodeLogUpdate(null, { state: "ok", data: state.rows }).message);
    assert.ok(mirror);
    const labels = (node: TreeNode) => {
        const texts: string[] = [];
        find(node, n => { if (typeof n.props?.children === "string" && n.props.children.startsWith("main_page.message_log.")) texts.push(n.props.children); return false; });
        return texts;
    };
    for (const isVr of [false, true]) {
        store.is_vr_panel = isVr;
        // The harness's t() answers the key alone.
        const shown = labels(runtime.render(MessageContainer.type, rowProps((isVr ? mirror.rows : state.rows)[0])));
        assert.equal(shown.length, 2);
        assert.equal(shown[0], "main_page.message_log.processing");
        assert.match(shown[1], /^main_page\.message_log\.speakers/);
    }
    store.is_vr_panel = false;
    const plain = applyRealtimeCaption({ rows: [], retired: [] }, { ...event, speakers: [] }, owner).rows[0];
    assert.deepEqual(labels(runtime.render(MessageContainer.type, rowProps(plain))), ["main_page.message_log.processing"]);
    // The user's own row never shows speakers, whatever it carries.
    const own = { id: "typed", category: "sent", status: "ok", created_at: "12:00", speakers: ["A"],
        messages: { original: { message: "Hello", transliteration: [] }, translations: [] } };
    assert.deepEqual(labels(runtime.render(MessageContainer.type, rowProps(own))), ["main_page.message_log.sent"]);
});

test("a typed message kept out of the chatbox by the setting says so, quietly and only once settled", async () => {
    const runtime = hooks();
    const { MessageContainer } = await load(runtime, { is_vr_panel: false });
    const row = { id: "typed", category: "sent", created_at: "12:00",
        messages: { original: { message: "Hello", transliteration: [] }, translations: [] } };
    const label = (props: object) => findIn(runtime.render(MessageContainer.type, rowProps({ ...row, ...props })),
        node => typeof node.props?.children === "string" && node.props.children.startsWith("main_page.message_log."));
    const off = label({ status: "ok", delivery_reason: "vrchat_off" });
    assert.equal(off.props.children, "main_page.message_log.sent_vrchat_off");
    assert.match(off.props.className, /vrchat_off/);
    assert.doesNotMatch(off.props.className, /failed|not_sent/, "the user's own setting is not a fault");
    assert.equal(label({ status: "ok" }).props.children, "main_page.message_log.sent");
    assert.equal(label({ status: "pending", delivery_reason: "vrchat_off" }).props.children, "main_page.message_log.sending");
    assert.equal(label({ status: "failed", delivery_reason: "vrchat_off" }).props.children, "main_page.message_log.send_unconfirmed");
    assert.equal(label({ status: "ok", category: "received", delivery_reason: "vrchat_off" }).props.children, "main_page.message_log.received");
});

test("#1622: the recorder's line put in the message box says it was not sent, as a realtime final does", async () => {
    const runtime = hooks();
    const { MessageContainer } = await load(runtime, { is_vr_panel: false });
    const row = { id: "spoken", category: "sent", created_at: "12:00",
        messages: { original: { message: "Hello", transliteration: [] }, translations: [] } };
    const label = (props: object) => findIn(runtime.render(MessageContainer.type, rowProps({ ...row, ...props })),
        node => typeof node.props?.children === "string" && node.props.children.startsWith("main_page.message_log."));
    const held = label({ status: "not_sent", delivery_reason: "held" });
    assert.equal(held.props.children, "main_page.message_log.not_sent_held");
    assert.match(held.props.className, /not_sent/);
    assert.equal(label({ status: "not_sent" }).props.children, "main_page.message_log.not_sent", "another reason is not named");
    assert.equal(label({ status: "ok", delivery_reason: "held" }).props.children, "main_page.message_log.sent", "only a row not sent says it");
});

test("#1999: a typed or recorder row the chatbox skipped for a newer message says so, as a realtime final does", async () => {
    const runtime = hooks();
    const { MessageContainer } = await load(runtime, { is_vr_panel: false });
    const row = { id: "typed", category: "sent", created_at: "12:00",
        messages: { original: { message: "Hello", transliteration: [] }, translations: [] } };
    const label = (props: object) => findIn(runtime.render(MessageContainer.type, rowProps({ ...row, ...props })),
        node => typeof node.props?.children === "string" && node.props.children.startsWith("main_page.message_log."));
    const skipped = label({ status: "not_sent", delivery_reason: "superseded" });
    assert.equal(skipped.props.children, "main_page.message_log.not_sent_superseded");
    assert.match(skipped.props.className, /not_sent/);
    assert.doesNotMatch(skipped.props.className, /failed/, "a skip by the order is not a fault");
});

// A row's words drawn with the row's own parts (OriginalMessage, WithTranslatedMessages and the
// readings), as React draws them: these parts keep no hooks.
const drawn = (node: unknown): unknown => {
    if (Array.isArray(node)) return node.map(drawn);
    const element = treeNode(node);
    if (!element) return node;
    if (typeof element.type === "function") return drawn(draw(element));
    return { ...element, props: { ...element.props, children: drawn(element.props.children) } };
};
// What a reading draws: its tag, its words, the reading above it and the one shown on hover.
const readings = (tree: unknown) => nodesIn(tree).filter(node => node.type === "ruby" || (node.type === "span" && node.key !== null && node.key !== undefined))
    .map(node => {
        const words = [node.props.children].flat();
        const rt = words.map(treeNode).find(child => child?.type === "rt");
        return [node.type, words.find(child => typeof child === "string"), rt?.props.children ?? null, node.props.title ?? null];
    });

test("the readings go over the words: hiragana as ruby, romaji on hover where both are asked for, none over kana or other scripts", async () => {
    const runtime = hooks();
    const { MessageContainer } = await load(runtime, { is_vr_panel: false });
    const row = (transliteration: unknown[]) => drawn(runtime.render(MessageContainer.type, rowProps({ id: "typed", category: "sent", status: "ok",
        created_at: "12:00", messages: { original: { message: "東京に", transliteration }, translations: [] } })));
    // Both readings asked for (the core's tokens carry hira and hepburn).
    assert.deepEqual(readings(row([{ orig: "東京", hira: "とうきょう", hepburn: "toukyou" }, { orig: "に", hira: "に", hepburn: "ni" },
        { orig: "Hello", hira: "", hepburn: "" }])), [
        ["ruby", "東京", "とうきょう", "toukyou"],
        ["span", "に", null, "ni"],
        ["span", "Hello", null, null],
    ]);
    // Hiragana only: the core leaves hepburn out; kana needs no reading over it.
    assert.deepEqual(readings(row([{ orig: "東京", hira: "とうきょう" }, { orig: "に", hira: "に" }])),
        [["ruby", "東京", "とうきょう", null], ["span", "に", null, null]]);
    // Romaji only: the core leaves hira out; the romaji goes over the words.
    assert.deepEqual(readings(row([{ orig: "東京", hepburn: "toukyou" }])), [["ruby", "東京", "toukyou", null]]);
    // No readings: the words as they are.
    const plain = row([]);
    assert.deepEqual(readings(plain), []);
    assert.equal(findIn(plain, node => node.type === "p" && node.props.className === "message_main").props.children, "東京に");
});

test("a translated row shows the original small above each translation, each with its own readings", async () => {
    const runtime = hooks();
    const { MessageContainer } = await load(runtime, { is_vr_panel: false });
    const tree = drawn(runtime.render(MessageContainer.type, rowProps({ id: "heard", category: "received", status: "ok", created_at: "12:00",
        messages: { original: { message: "Hello", transliteration: [] }, translations: [
            { message: "こんにちは", transliteration: [{ orig: "こんにちは", hira: "こんにちは", hepburn: "konnichiha" }] },
            { message: "안녕하세요", transliteration: [] },
        ] } })));
    assert.equal(findIn(tree, node => node.props?.className === "message_second").props.children, "Hello");
    const translations = nodesIn(tree).filter(node => node.type === "p" && node.props.className === "message_main");
    assert.equal(translations.length, 2);
    assert.deepEqual(readings(translations[0]), [["span", "こんにちは", null, "konnichiha"]]);
    assert.equal(translations[1].props.children, "안녕하세요");
});

test("the user's own row offers resend and edit on hover; after a resend it stays hidden until the pointer comes back", async () => {
    const runtime = hooks(), store = { is_vr_panel: false }, sent: unknown[] = [], edited: unknown[] = [];
    const { MessageContainer } = await load(runtime, store);
    const row = rowProps({ id: "typed", category: "sent", status: "ok", created_at: "12:00", showResendButton: true,
        messages: { original: { message: "Hello", transliteration: [] }, translations: [] },
        sendMessage: (message: string) => { sent.push(message); }, updateMessageInputValue: (message: string) => { edited.push(message); } });
    const menu = (tree: TreeNode) => findIn(tree, node => node.type === "sub-menu").props;
    let tree = runtime.render(MessageContainer.type, row);
    assert.equal(menu(tree).is_shown, false, "drawn, for the keyboard, but not shown");
    tree.props.onMouseEnter();
    tree = runtime.render(MessageContainer.type, row);
    assert.equal(menu(tree).is_shown, true);
    menu(tree).resendFunction();
    menu(tree).editFunction();
    assert.deepEqual([sent, edited], [["Hello"], ["Hello"]], "the same words go out again, or back into the composer");
    // A completed hold hides the buttons; they stay hidden while the pointer is still on the row.
    menu(tree).setIsHovered(false);
    tree = runtime.render(MessageContainer.type, row);
    assert.equal(menu(tree).is_shown, false);
    tree.props.onMouseEnter();
    tree = runtime.render(MessageContainer.type, row);
    assert.equal(menu(tree).is_shown, false);
    tree.props.onMouseLeave();
    tree = runtime.render(MessageContainer.type, row);
    tree.props.onMouseEnter();
    assert.equal(menu(runtime.render(MessageContainer.type, row)).is_shown, true, "back on the row, they show again");
    // Not on the VR panel (a laser could resend by mistake), nor without the actions, nor on a heard row.
    store.is_vr_panel = true;
    assert.equal(find(runtime.render(MessageContainer.type, row), node => node.type === "sub-menu"), null);
    store.is_vr_panel = false;
    assert.equal(find(runtime.render(MessageContainer.type, rowProps({ ...row, showResendButton: false })), node => node.type === "sub-menu"), null);
    assert.equal(find(runtime.render(MessageContainer.type, rowProps({ ...row, category: "received" })), node => node.type === "sub-menu"), null);
});

test("closing the naming form gives the focus back to the speakers' button", async () => {
    const runtime = hooks();
    const { MessageContainer, speakerNames } = await load(runtime, { is_vr_panel: false }, japanese);
    const focused: string[] = [];
    const row = rowProps(heard({ nameSpeakers() {} }));
    const render = () => runtime.render(MessageContainer.type, row, tree => {
        const who = find(tree, node => node.type === "button");
        if (who) setRef(who, { focus: () => { focused.push("who"); } });
    });
    findIn(render(), node => node.type === "button").props.onClick();
    const editor = findIn(render(), node => node.type === speakerNames.SpeakerNamesEditor);
    editor.props.onClose();
    const tree = render();
    assert.equal(find(tree, node => node.type === speakerNames.SpeakerNamesEditor), null);
    assert.equal(findIn(tree, node => node.type === "button").props["aria-expanded"], false);
    assert.deepEqual(focused, ["who"]);
});

test("a system row, a chat read from the screen and a translated row each say what they are and draw their words their own way", async () => {
    const runtime = hooks();
    const { MessageContainer } = await load(runtime, { is_vr_panel: false });
    const original = { original: { message: "こんにちは", transliteration: [] }, translations: [] };
    const translated = { ...original, translations: [{ message: "Hello", transliteration: [] }] };
    const draw = (props: object): TreeNode => runtime.render(MessageContainer.type, rowProps({ id: "row", status: "ok", created_at: "12:00",
        messages: original, ...props }));
    const label = (tree: TreeNode) => findIn(tree, node => typeof node.props?.children === "string" && node.props.children.startsWith("main_page.message_log."));
    const body = (tree: TreeNode): TreeNode => findIn(tree, node => typeof node.props?.className === "string" && node.props.className.startsWith("message_box")).props.children;

    // A message from the app itself: its words as they are, in the system row's look.
    const system = draw({ category: "system", messages: translated });
    assert.equal(system.props.className, "container system_message");
    assert.equal(label(system).props.children, "main_page.message_log.system");
    assert.deepEqual([body(system).type, body(system).props], ["p", { className: "message_main_system", children: "こんにちは" }]);
    // A chat read from the screen (OCR) says where it came from, in a label of its own look.
    const ocr = draw({ category: "received", source: "ocr" });
    assert.equal(ocr.props.className, "container received_message");
    assert.deepEqual([label(ocr).props.children, /ocr_category/.test(label(ocr).props.className)], ["main_page.message_log.received_ocr", true]);
    assert.deepEqual([componentName(body(ocr)), body(ocr).props.messages], ["OriginalMessage", original]);
    const heardRow = draw({ category: "received" });
    assert.deepEqual([label(heardRow).props.children, /ocr_category/.test(label(heardRow).props.className)], ["main_page.message_log.received", false]);
    // A row with a translation shows the original as the second line and the translations under it.
    const withTranslation = draw({ category: "received", messages: translated });
    assert.deepEqual([componentName(body(withTranslation)), body(withTranslation).props.messages], ["WithTranslatedMessages", translated]);
});

// #1515: "Sent" only means that a message left. One that left while no VRChat with OSC on was found
// says so, in the warning color, typed or from the microphone; the rows that did not leave, the
// ones kept back by the setting and what others said keep their words.
test("a message of the user's own that left while VRChat was not found says so instead of Sent", async () => {
    const runtime = hooks();
    const { MessageContainer } = await load(runtime, { is_vr_panel: false });
    const row = { id: "typed", category: "sent", created_at: "12:00",
        messages: { original: { message: "Hello", transliteration: [] }, translations: [] } };
    const label = (props: object) => findIn(runtime.render(MessageContainer.type, rowProps({ ...row, ...props })),
        node => typeof node.props?.children === "string" && node.props.children.startsWith("main_page.message_log."));
    const missing = label({ status: "ok", vrchat_presence: "not_found" });
    assert.equal(missing.props.children, "main_page.message_log.sent_vrchat_not_found");
    assert.match(missing.props.className, /not_sent/);
    assert.equal(label({ status: "ok", source: "realtime_mic", vrchat_presence: "not_found",
        realtime: { source: "mic", namespace: "s", generation: 1, item_id: "one", revision: 3, state: "outcome", outcome: "delivered" } }).props.children,
        "main_page.message_log.sent_vrchat_not_found");
    for (const presence of ["found", "unknown", "checking", undefined]) {
        assert.equal(label({ status: "ok", vrchat_presence: presence }).props.children, "main_page.message_log.sent", String(presence));
    }
    assert.equal(label({ status: "ok", delivery_reason: "vrchat_off", vrchat_presence: "not_found" }).props.children, "main_page.message_log.sent_vrchat_off");
    assert.equal(label({ status: "pending", vrchat_presence: "not_found" }).props.children, "main_page.message_log.sending");
    assert.equal(label({ status: "failed", vrchat_presence: "not_found" }).props.children, "main_page.message_log.send_unconfirmed");
    assert.equal(label({ status: "ok", category: "received", vrchat_presence: "not_found" }).props.children, "main_page.message_log.received");
});
