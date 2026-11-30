import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { TestContext } from "vitest";
import { componentName, draw, find, findIn, hooks, kitStandIns, loadModule, windowState } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import { deferred, flush } from "../../../../../../logics/test/bridgeHarness.ts";
import * as chatboxLength from "../../../../../../logics/common/chatboxLength.ts";

// The composer under the log: what it sends, by Enter or by its button, as the settings say
// (SendMessageButtonType: "show", "hide" or "show_and_disable_enter_key"). useMessage.test.ts and
// buttonFeedback.test.ts check the typing state and the recall of sent messages.
async function composer(context: TestContext, buttonType = "show") {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const runtime = hooks(), sent: string[] = [], scrolled: string[] = [];
    context.onTestFinished(() => runtime.unmount());
    let input = "Hello", answer = deferred<boolean>();
    const actions = { sendMessage: (text: string) => { sent.push(text); return answer.promise; }, startTyping: () => {}, stopTyping: () => {} };
    const { MessageInputBox } = await loadModule<typeof import("./MessageInputBox.tsx")>(new URL("./MessageInputBox.tsx", import.meta.url), runtime, {
        "@store": { ...windowState({}), Atom_MessageLogs: "logs", useStore_MessageInputValue: () => ({
            currentMessageInputValue: { data: input }, updateMessageInputValue: (text: string) => { input = text; } }) },
        jotai: { useStore: () => ({ get: () => ({ data: [] }) }) },
        "@logics_common": { useProvidedMessageActions: () => actions },
        "@logics_configs": { useSettingValue: (name: string) => ({ data: name === "SendMessageButtonType" ? buttonType : false }) },
        "@logics_main": { useMessageLogScroll: () => ({ scrollToBottom: () => { scrolled.push("bottom"); } }) },
        "../../../../../../logics/common/chatboxLength": chatboxLength,
        "./ChatboxLengthWarning": { CHATBOX_LENGTH_WARNING_ID: "length-warning" },
        "../log_font_buttons/LogFontButtons": { LogFontButtons: "log-font-buttons" },
    });
    const render = () => runtime.render(MessageInputBox.type);
    // The send button as its own part draws it, inside its tooltip; null when the settings hide it.
    const sendButton = (tree: TreeNode = render()) => {
        const part = find(tree, node => componentName(node) === "SendMessageButton");
        return part ? draw(part) : null;
    };
    const enter = () => {
        let prevented = false;
        findIn(render(), node => node.type === kitStandIns.Textarea).props.onKeyDown({ key: "Enter", keyCode: 13, nativeEvent: {},
            preventDefault: () => { prevented = true; } });
        return prevented;
    };
    return { render, sendButton, enter, sent, scrolled, answered: async (ok: boolean) => { answer.resolve(ok); answer = deferred(); await flush(); } };
}

test("the send button sends the words, and cannot be pressed again while they are on their way", async context => {
    const s = await composer(context);
    const tip = s.sendButton();
    assert.ok(tip);
    // An icon: its name is its tooltip, above it.
    assert.deepEqual([tip.type, tip.props.title, tip.props.placement, tip.props.bare], ["tooltip", "studio.send_message", "top", true]);
    const button = () => {
        const drawn = s.sendButton();
        assert.ok(drawn);
        return findIn(drawn, node => node.type === "button").props;
    };
    assert.deepEqual([button()["aria-label"], button().disabled, button()["aria-busy"]], ["studio.send_message", false, false]);
    button().onClick({ preventDefault() {} });
    assert.deepEqual(s.sent, ["Hello"]);
    assert.deepEqual([button().disabled, button()["aria-busy"]], [true, true]);
    await s.answered(true);
    assert.deepEqual([button().disabled, button()["aria-busy"]], [false, false]);
});

test("with Enter set to make a new line, Enter in the box sends nothing and the button sends", async context => {
    const s = await composer(context, "show_and_disable_enter_key");
    assert.equal(s.enter(), false, "the box takes Enter as a new line");
    assert.deepEqual(s.sent, []);
    const tip = s.sendButton();
    assert.ok(tip);
    findIn(tip, node => node.type === "button").props.onClick({ preventDefault() {} });
    assert.deepEqual(s.sent, ["Hello"]);
    // Shown, Enter sends; hidden, the button is not drawn and Enter sends.
    const shown = await composer(context, "show");
    assert.equal(shown.enter(), true);
    assert.deepEqual(shown.sent, ["Hello"]);
    const hidden = await composer(context, "hide");
    assert.equal(hidden.sendButton(), null);
    hidden.enter();
    assert.deepEqual(hidden.sent, ["Hello"]);
});

test("a message sent brings the log to its end a moment later, where the new row is", async context => {
    const s = await composer(context);
    s.enter();
    vi.advanceTimersByTime(9);
    assert.deepEqual(s.scrolled, []);
    vi.advanceTimersByTime(1);
    assert.deepEqual(s.scrolled, ["bottom"]);
    // An empty box sends nothing and does not move the log.
    await s.answered(true);
    const empty = await composer(context);
    findIn(empty.render(), node => node.type === kitStandIns.Textarea).props.onChange({ currentTarget: { value: "  " } });
    empty.enter();
    vi.advanceTimersByTime(100);
    assert.deepEqual([empty.sent, empty.scrolled], [[], []]);
});
