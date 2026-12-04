import assert from "node:assert/strict";
import { test } from "vitest";
import i18next from "i18next";
import { componentNamed, find, hooks, loadModule } from "../../../../../../logics/test/hookHarness.ts";
import { readLocale } from "../../../../../../logics/test/locales.ts";
import * as chatboxLength from "../../../../../../logics/common/chatboxLength.ts";

// The line above the input box once the message is longer than VRChat's chatbox shows (144 UTF-16
// units, /chatbox/input). It does not stop the message from being sent. The live region says the
// warning once; the count, which changes with every key, stays outside it.
const drawFor = async (value: unknown, language = "en") => {
    const i18n = i18next.createInstance();
    await i18n.init({ lng: language, resources: { [language]: { translation: readLocale(language) } } });
    const t = i18n.t.bind(i18n);
    const module = await loadModule<typeof import("./ChatboxLengthWarning.tsx")>(new URL("./ChatboxLengthWarning.tsx", import.meta.url), hooks(), {
        "@useI18n": { useI18n: () => ({ t }) },
        "@store": { useStore_MessageInputValue: () => ({ currentMessageInputValue: { data: value } }) },
        "../../../../../../logics/common/chatboxLength": chatboxLength,
    });
    // A memo component: React draws the function it holds.
    return { tree: componentNamed(module.ChatboxLengthWarning, "type")(), id: module.CHATBOX_LENGTH_WARNING_ID, t };
};

test("a message the chatbox shows whole draws no warning", async () => {
    for (const value of ["", "a".repeat(144), null, 145]) assert.equal((await drawFor(value)).tree, null, String(value));
});

for (const language of ["en", "ja"]) test(`${language}: a longer message gets the warning once and the count beside it`, async () => {
    const { tree, id, t } = await drawFor("a".repeat(150), language);
    assert.ok(tree);
    // The input box names the warning by this id (aria-describedby): one word, which it can name.
    assert.equal(tree.props.id, id);
    assert.match(id, /^[a-z_]+$/);
    const status = find(tree, node => node.props?.role === "status");
    assert.equal(status?.props.children, t("studio.chatbox_too_long", { max: 144 }));
    const count = find(tree, node => node.type === "span" && node.props.role === undefined);
    assert.equal(count?.props.children, t("studio.chatbox_length", { length: 150, max: 144 }));
    assert.match(count?.props.children, /150/);
    assert.doesNotMatch(`${status?.props.children}${count?.props.children}`, /studio\./);
});

test("the length is counted in UTF-16 units, as VRChat counts it: an emoji is two", async () => {
    const { tree, t } = await drawFor(`${"a".repeat(143)}😀`);
    const count = find(tree, node => node.type === "span" && node.props.role === undefined);
    assert.equal(count?.props.children, t("studio.chatbox_length", { length: 145, max: 144 }));
});
