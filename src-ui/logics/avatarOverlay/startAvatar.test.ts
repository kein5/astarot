import assert from "node:assert/strict";
import { test, vi } from "vitest";
import type { AvatarSnapshot } from "./bridge.ts";
import type { Face } from "./motion.ts";
import { problemOf, startAvatar } from "./startAvatar.ts";
import type { AvatarDrawing, AvatarHost } from "./startAvatar.ts";

const speaking = { state: "speaking", emotion: "happy", emotion_weight: 1, tone: { frame_ms: 40, level: Array(25).fill(0.8), pitch: Array(25).fill(0), brightness: Array(25).fill(0.42) } };

const settle = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };

function setup({ drawingFails = false, model = (): Promise<ArrayBuffer> => Promise.resolve(new ArrayBuffer(16)) } = {}) {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    let clock = 0;
    const frames: (() => void)[] = [];
    const drawn: { face: Face; delta: number }[] = [];
    const events: unknown[][] = [];
    let snapshot: AvatarSnapshot = { model_revision: 1, has_model: true, last_cue: 0, reset: false, cues: [] };
    const asked: number[] = [];
    let changed: (() => void) | null = null;
    const reports: string[] = [];
    const drawing: AvatarDrawing = {
        load: async bytes => { events.push(["load", bytes.byteLength]); },
        unload: () => { events.push(["unload"]); },
        resize: (width, height, ratio) => { events.push(["resize", width, height, ratio]); },
        render: (face, delta) => { drawn.push({ face, delta }); },
        dispose: () => { events.push(["dispose"]); },
    };
    const host: AvatarHost = {
        bridge: {
            snapshot: async after => { asked.push(after); return snapshot; },
            model,
            report: async code => { reports.push(code); },
            onChanged: async callback => { changed = callback; return () => { events.push(["unlisten"]); }; },
        },
        makeDrawing: async () => { if (drawingFails) throw new Error("no WebGL"); return drawing; },
        now: () => clock,
        frame: callback => { frames.push(callback); return frames.length; },
        cancelFrame: handle => { events.push(["cancel", handle]); },
        size: () => ({ width: 300, height: 400, ratio: 1.5 }),
        onResize: () => () => { events.push(["unresize"]); },
        seed: 3,
    };
    const run = startAvatar(host);
    return {
        run, events, drawn, asked, reports,
        set: (next: Partial<AvatarSnapshot>) => { snapshot = { ...snapshot, ...next }; },
        change: async () => { changed?.(); await settle(); },
        // Draws `count` animation frames, `ms` apart.
        play: (count: number, ms = 16) => { for (let i = 0; i < count; i++) { clock += ms; frames.shift()?.(); } },
    };
}

test("the avatar draws the model it was given, sized to its window, and moves with the cues", async () => {
    const s = setup();
    await s.run.started;
    assert.deepEqual(s.events, [["resize", 300, 400, 1.5], ["load", 16]]);
    assert.deepEqual(s.asked, [0]);
    s.play(3);
    assert.equal(s.drawn.length, 3);
    assert.ok(s.drawn.every(({ delta }) => delta > 0 && delta <= 0.1));
    s.set({ last_cue: 1, cues: [speaking] });
    await s.change();
    assert.deepEqual(s.asked, [0, 0]);
    s.play(15);
    const face = s.drawn.at(-1)?.face;
    assert.ok(face && face.expressions.aa > 0.3 && face.expressions.happy > 0.3, JSON.stringify(face?.expressions));
    // The next read asks for the cues after the last one; the same model is not loaded again.
    s.set({ last_cue: 2, cues: [{ state: "listening" }] });
    await s.change();
    assert.deepEqual(s.asked.at(-1), 1);
    assert.equal(s.events.filter(([name]) => name === "load").length, 1);
});

test("a new model replaces the old one, and none shown unloads it", async () => {
    const s = setup();
    await s.run.started;
    s.set({ model_revision: 2 });
    await s.change();
    s.set({ model_revision: 3, has_model: false });
    await s.change();
    assert.deepEqual(s.events.slice(1), [["load", 16], ["load", 16], ["unload"]]);
});

test("cues that were dropped leave only the last, and a cue of another shape is not heard", async () => {
    const s = setup();
    await s.run.started;
    s.set({ last_cue: 90, reset: true, cues: [speaking, { state: "dancing" }, { state: "thinking" }] });
    await s.change();
    s.play(120);
    const face = s.drawn.at(-1)?.face;
    assert.ok(face && face.expressions.lookUp > 0.2 && face.expressions.aa < 0.05, "only the last cue, thinking, is heard");
    s.set({ last_cue: 91, reset: false, cues: [{ state: "dancing" }] });
    await s.change();
    assert.equal(s.asked.at(-1), 90);
});

test("a model that cannot be shown is reported by its code, and the avatar is unloaded", async () => {
    const s = setup({ model: () => Promise.reject("avatar_overlay_model_missing") });
    await s.run.started;
    await settle();
    assert.deepEqual(s.reports, ["avatar_overlay_model_missing"]);
    assert.deepEqual(s.events.at(-1), ["unload"]);
    assert.equal(problemOf(new Error("boom")), "avatar_model_unreadable");
    assert.equal(problemOf({ code: "avatar_model_not_vrm" }), "avatar_model_not_vrm");
});

test("without WebGL nothing is drawn and the main window is told", async () => {
    const s = setup({ drawingFails: true });
    await s.run.started;
    assert.deepEqual([s.reports, s.events, s.asked], [["avatar_model_unreadable"], [], []]);
});

test("stopping lets the listener, the frames, the resize and the drawing go", async () => {
    const s = setup();
    await s.run.started;
    s.run();
    assert.deepEqual(s.events.slice(2), [["unlisten"], ["unresize"], ["cancel", 1], ["dispose"]]);
    // A change after the stop reads nothing.
    await s.change();
    assert.deepEqual(s.asked, [0]);
});

test("after dropped cues, a stop among the kept ones ends the old answer's audio before the next answer", async () => {
    const s = setup();
    await s.run.started;
    s.set({ last_cue: 1, cues: [speaking] });
    await s.change();
    s.play(5);
    // Cues were dropped: the old answer stopped, and the next one is thinking without audio yet.
    s.set({ last_cue: 80, reset: true, cues: [speaking, { state: "listening" }, { ...speaking, tone: null }] });
    await s.change();
    // Long enough for the mouth to close, and far shorter than the old answer's second of audio.
    s.play(30);
    const face = s.drawn.at(-1)?.face;
    assert.ok(face && face.expressions.aa < 0.05, JSON.stringify(face?.expressions));
});
