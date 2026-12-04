import assert from "node:assert/strict";
import { test } from "vitest";
import { hooks, loadModule, find, findIn, kitStandIns } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import * as shapes from "../../../../../../logics/support/gpuCheck.ts";

const REPORT = {
    devices: [{ device: "cpu", kind: "cpu", name: null }, { device: "Vulkan0", kind: "gpu", name: "AMD Radeon RX 7800 XT" }],
    tts: { runs: [{ device: "Vulkan0", ok: false, error: "out_of_memory" }, { device: "cpu", ok: true, rtfx: 0.1 }] },
    asr: { runs: [{ device: "cpu", ok: true, rtfx: 1, cer_to_cpu: 0 }, { device: "Vulkan0", ok: true, rtfx: 13.9, cer_to_cpu: 0.05 }] },
};

// The node the test reads next: one that is not there fails here, as reading it did.
// Whether the node is the button that shows the key.
const labelled = (key: string) => (node: TreeNode) => node.type === kitStandIns.Button && node.props.children === key;

// #288: the user starts the check, reads all of the report, and opens a GitHub issue with it.
async function setup(check: shapes.GpuCheckView, isCopied = false, platform: { tauri?: boolean; refuse?: boolean } = {}) {
    const runtime = hooks(), calls: string[] = [], copied: string[] = [], opened: string[] = [];
    const { GpuCheck } = await loadModule<typeof import("./GpuCheck.tsx")>(new URL("./GpuCheck.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, options?: object) => options ? `${key}:${JSON.stringify(options)}` : key }) },
        "@tauri-apps/api/core": { isTauri: () => platform.tauri ?? true },
        "@tauri-apps/plugin-opener": { openUrl: async (url: string) => { opened.push(url); if (platform.refuse) throw new Error("no browser"); } },
        "@logics_common": { useCopyToClipboard: () => ({ is_copied: isCopied, copyToClipboard: async (text: string) => { copied.push(text); } }) },
        "../../../../../../logics/support/useGpuCheck.ts": { useGpuCheck: () => ({
            check, start: async () => { calls.push("start"); }, stop: async () => { calls.push("stop"); } }) },
        "../../../../../../logics/support/gpuCheck.ts": shapes,
    });
    const render = () => runtime.render(GpuCheck);
    // The button the test presses or reads next: one that is missing fails the test there.
    const button = (tree: unknown, key: string) => findIn(tree, labelled(key), key);
    return { render, button, calls, copied, opened };
}

const key = (name: string) => `config_page.advanced_settings.gpu_check.${name}`;

test("it runs only on the user's press, and can be stopped while it runs", async () => {
    const idle = await setup(shapes.IDLE_GPU_CHECK);
    let tree = idle.render();
    assert.equal(find(tree, labelled(key("stop"))), null);
    idle.button(tree, key("start")).props.onClick();
    assert.deepEqual(idle.calls, ["start"]);
    // What the check is for, how it measures, what its result holds and what to know before
    // pressing are the hint of the section's heading (AdvancedSettings, #614, #1013), so no
    // paragraph sits over the button while idle.
    const texts: unknown[] = [];
    find(tree, node => { if (node.type === "p") texts.push(node.props.children); return false; });
    assert.deepEqual(texts, []);

    const running = await setup({ ...shapes.IDLE_GPU_CHECK, phase: "running", run: 1, step: "tts" });
    tree = running.render();
    assert.equal(running.button(tree, key("start")).props.disabled, true);
    running.button(tree, key("stop")).props.onClick();
    assert.deepEqual(running.calls, ["stop"]);
    const status = find(tree, node => node.props?.role === "status");
    assert.ok(find(status, node => node.props?.children === key("step_tts")));
    // #912: the status keeps one line of the text while it says nothing, so the page under it does
    // not move when the check starts.
    const idleStatus = find(idle.render(), node => node.props?.role === "status");
    assert.equal(idleStatus?.props.className, "status");
    assert.equal(status?.props.className, "status");
    const { readFileSync } = await import("node:fs");
    const css = readFileSync(new URL("./GpuCheck.css.ts", import.meta.url), "utf8");
    const [, size, line] = /fontSize: "([\d.]+)rem",\s*lineHeight: ([\d.]+),/.exec(css) ?? [];
    assert.match(css, new RegExp(`status = style\\(\\{\\s*minHeight: "calc\\(${size}rem \\* ${line}\\)",`));
});

test("the whole report is shown before it is copied or sent, and the issue carries it", async () => {
    const text = JSON.stringify(REPORT, null, 2);
    const s = await setup({ ...shapes.IDLE_GPU_CHECK, run: 1, outcome: "done", report: REPORT, text });
    const tree = s.render();
    const pre = findIn(tree, node => node.type === "pre");
    assert.equal(pre.props.children, text, "exactly what is sent");
    const cells: unknown[] = [];
    find(find(tree, node => node.type === "tbody"), node => { if (node.type === "td" || node.type === "th") cells.push(node.props.children); return false; });
    assert.deepEqual(cells, [
        key("cpu"), `${key("run_ok")}${key("separator")}${key("run_speed")}:{"rtfx":0.1}`,
        `${key("run_ok")}${key("separator")}${key("run_speed")}:{"rtfx":1}${key("separator")}${key("run_match")}:{"percent":0}`,
        "AMD Radeon RX 7800 XT", `${key("run_failed")}:{"code":"out_of_memory"}`,
        `${key("run_ok")}${key("separator")}${key("run_speed")}:{"rtfx":13.9}${key("separator")}${key("run_match")}:{"percent":5}`,
    ]);
    s.button(tree, key("copy")).props.onClick();
    await s.button(tree, key("open_issue")).props.onClick();
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.deepEqual(s.copied, [text, text]);
    assert.equal(s.opened.length, 1);
    assert.equal(new URL(s.opened[0]).searchParams.get("report"), text);
    // Once copied, the button says so for a moment.
    const copied = await setup({ ...shapes.IDLE_GPU_CHECK, run: 1, outcome: "done", report: REPORT, text }, true);
    assert.ok(find(copied.render(), labelled(key("copied"))));
    assert.equal(find(copied.render(), labelled(key("copy"))), null);
});

test("a check that did not complete says why", async () => {
    for (const [code, expected] of [
        ["gpu_check_no_speech_build", key("error_no_speech_build")],
        ["backend_unavailable", `${key("failed")}:{"code":"backend_unavailable"}`],
    ]) {
        const s = await setup({ ...shapes.IDLE_GPU_CHECK, run: 1, outcome: "failed", error: code });
        const tree = s.render();
        assert.ok(find(tree, node => node.type === "p" && node.props.children === expected), code);
        assert.equal(find(tree, node => node.type === "pre"), null, "no report");
    }
});

// A device that ran one step only has a dash for the other; a failure with no code, a run with no
// speed and a GPU with no name still read as what they are.
test("each cell says what ran, with a dash where a step did not run on that device", async () => {
    const report = {
        devices: [{ device: "cpu", kind: "cpu", name: null }, { device: "Vulkan1", kind: "gpu", name: null }],
        tts: { runs: [{ device: "cpu", ok: true }, { device: "Vulkan1", ok: false }] },
        asr: { runs: [{ device: "cpu", ok: true, rtfx: 2 }] },
    };
    const s = await setup({ ...shapes.IDLE_GPU_CHECK, run: 1, outcome: "done", report, text: JSON.stringify(report) });
    const cells: unknown[] = [];
    find(find(s.render(), node => node.type === "tbody"), node => { if (node.type === "td" || node.type === "th") cells.push(node.props.children); return false; });
    assert.deepEqual(cells, [
        key("cpu"), key("run_ok"), `${key("run_ok")}${key("separator")}${key("run_speed")}:{"rtfx":2}`,
        "Vulkan1", `${key("run_failed")}:{"code":"-"}`, "—",
    ]);
});

// Before the core names its first step, the check says it is looking at the environment; a check
// the user stopped says so once it has stopped.
test("a check says it is reading the environment before its first step, and that it was stopped", async () => {
    const waiting = await setup({ ...shapes.IDLE_GPU_CHECK, phase: "pending" });
    let status = findIn(waiting.render(), node => node.props?.role === "status", "status");
    assert.ok(find(status, node => node.type === "p" && node.props.children === key("step_environment")));
    const stopped = await setup({ ...shapes.IDLE_GPU_CHECK, run: 2, outcome: "cancelled" });
    const tree = stopped.render();
    status = findIn(tree, node => node.props?.role === "status", "status");
    assert.ok(find(status, node => node.type === "p" && node.props.children === key("cancelled")));
    assert.equal(find(tree, node => node.type === "pre"), null, "no report");
});

// In a browser the report goes to the clipboard and the app opens nothing; in the app an address
// the system cannot open is shown, so it can be copied by hand.
test("the issue opens only in the app, and an address the app cannot open is shown", async () => {
    const text = JSON.stringify(REPORT, null, 2);
    const done = { ...shapes.IDLE_GPU_CHECK, run: 1, outcome: "done", report: REPORT, text };
    const browser = await setup(done, false, { tauri: false });
    await browser.button(browser.render(), key("open_issue")).props.onClick();
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.deepEqual([browser.copied, browser.opened], [[text], []]);
    assert.equal(find(browser.render(), node => node.props?.role === "alert"), null);

    const refused = await setup(done, false, { refuse: true });
    await refused.button(refused.render(), key("open_issue")).props.onClick();
    await new Promise(resolve => setTimeout(resolve, 0));
    const alert = findIn(refused.render(), node => node.props?.role === "alert", "alert");
    assert.equal(alert.props.children[0], key("link_failed"));
    assert.equal(findIn(alert, node => node.type === "code").props.children, refused.opened[0]);
});

// A report too long for an address opens the empty form, and the note says to paste it.
test("a report too long for the address opens the form without it and says to paste it", async () => {
    const text = "x".repeat(shapes.ISSUE_URL_LIMIT);
    const s = await setup({ ...shapes.IDLE_GPU_CHECK, run: 1, outcome: "done", report: REPORT, text });
    const tree = s.render();
    assert.ok(find(tree, node => node.type === "p" && node.props.children === key("issue_note_paste")));
    assert.equal(find(tree, node => node.type === "p" && node.props.children === key("issue_note")), null);
    await s.button(tree, key("open_issue")).props.onClick();
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.deepEqual(s.copied, [text]);
    assert.equal(new URL(s.opened[0]).searchParams.get("report"), null);
});
