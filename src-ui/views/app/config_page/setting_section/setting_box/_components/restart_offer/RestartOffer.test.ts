import assert from "node:assert/strict";
import { test } from "vitest";
import { find, findIn, hooks, kitStandIns, loadModule, nodesIn } from "../../../../../../../logics/test/hookHarness.ts";
import { localeAt, readLocale } from "../../../../../../../logics/test/locales.ts";

async function offer(text: string | undefined, answer: string | null) {
    const runtime = hooks(), asked: string[] = [];
    const { RestartOffer } = await loadModule<typeof import("./RestartOffer.tsx")>(new URL("./RestartOffer.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key }) },
        "../../../../../../../logics/common/useRestartNeeded": { restartApp: async () => { asked.push("restart"); return answer; } },
    });
    const draw = () => runtime.render(RestartOffer, { text });
    return { runtime, asked, draw };
}

// #1533: a change that waits for a restart carries the tag, says what waits when the row does not,
// and offers "Restart now"; nothing restarts by itself.
test("the tag, the sentence and Restart now; a refused restart says so and can be asked again", async () => {
    const s = await offer("config_page.translation.translation_compute_device.restart_note", "app_restart_forbidden");
    let tree = s.draw();
    assert.equal(tree.props.role, "status");
    const badge = findIn(tree, node => node.type === kitStandIns.Badge);
    assert.deepEqual([badge.props.tone, badge.props.children], ["warning", "config_page.common.restart_offer.badge"]);
    assert.ok(nodesIn(tree).some(node => node.type === "p" && node.props.children === "config_page.translation.translation_compute_device.restart_note"));
    const button = () => findIn(s.draw(), node => node.type === kitStandIns.Button);
    assert.deepEqual([button().props.children, button().props.disabled], ["config_page.common.restart_offer.restart_now", false]);
    assert.deepEqual(s.asked, [], "nothing restarts before the press");
    await button().props.onClick();
    tree = s.draw();
    assert.deepEqual(s.asked, ["restart"]);
    assert.equal(find(tree, node => node.props?.role === "alert")?.props.children, "config_page.common.restart_offer.failed");
    assert.equal(button().props.disabled, false, "it can be asked again");
    s.runtime.unmount();
    // Without a sentence (the row says what waits): the tag and the button only. A restart asked
    // for waits: the button is off while the app closes.
    const quiet = await offer(undefined, null);
    assert.equal(find(quiet.draw(), node => node.type === "p"), null);
    await findIn(quiet.draw(), node => node.type === kitStandIns.Button).props.onClick();
    assert.equal(findIn(quiet.draw(), node => node.type === kitStandIns.Button).props.disabled, true);
    quiet.runtime.unmount();
});

test("the offer's words are in both languages", () => {
    for (const language of ["en", "ja"] as const) {
        for (const key of ["badge", "restart_now", "failed"])
            assert.equal(typeof localeAt(readLocale(language), `config_page.common.restart_offer.${key}`), "string", `${language} ${key}`);
        assert.equal(typeof localeAt(readLocale(language), "voice_ui.applies_after_restart"), "string", language);
    }
});
