import assert from "node:assert/strict";
import { test } from "vitest";
import { LARGER_TEXT, displayDefaults, setupFocus } from "./setupUses.ts";

// #1572 (3.2 and 3.5 of docs/design/information-architecture/usage-presets-review-2026-11-30.md).

test("the setup looks for what the uses chosen need, and for everything when they are not known", () => {
    const every = setupFocus(null);
    assert.deepEqual(every, setupFocus(["all"]));
    assert.deepEqual(Object.entries(every).filter(([, value]) => !value).map(([key]) => key), ["preselectSpeech"]);
    const on = (presets: string[]) => Object.entries(setupFocus(presets)).filter(([, value]) => value).map(([key]) => key).sort();
    assert.deepEqual(on(["translation"]), ["mic", "recognition", "translation", "vrchat"]);
    assert.deepEqual(on(["nonverbal"]), ["ocr", "preselectSpeech", "recognition", "speech", "virtualMic", "vrchat"]);
    assert.deepEqual(on(["voice_changer"]), ["mic", "rvc", "virtualMic"]);
    assert.deepEqual(on(["accessibility"]), ["ocr", "recognition"]);
    // Several: what any of them needs.
    assert.deepEqual(on(["voice_changer", "translation"]), ["mic", "recognition", "rvc", "translation", "virtualMic", "vrchat"]);
});

test("the display settings offered follow the place and the uses, and only what would change", () => {
    const off = { desktopCaptions: false, vrCaptions: false, uiScaling: 100, desktopSettings: { font_size: 28, opacity: 0.6 } };
    assert.deepEqual(displayDefaults("desktop", ["translation"], off), ["desktop_captions"]);
    assert.deepEqual(displayDefaults("vr", ["translation"], off), ["vr_captions"]);
    assert.deepEqual(displayDefaults("both", ["translation"], off), ["desktop_captions", "vr_captions"]);
    // Captions and reading support: larger text too.
    assert.deepEqual(displayDefaults("desktop", ["accessibility"], off), ["desktop_captions", "larger_text"]);
    assert.deepEqual(displayDefaults("vr", ["accessibility"], off), ["vr_captions", "larger_text"], "the window's size, in VR too");
    // What is on already, or large enough already, is not offered.
    const set = { desktopCaptions: true, vrCaptions: true, uiScaling: LARGER_TEXT.ui_scaling,
        desktopSettings: { font_size: LARGER_TEXT.font_size, opacity: LARGER_TEXT.opacity } };
    assert.deepEqual(displayDefaults("both", ["accessibility"], set), []);
    assert.deepEqual(displayDefaults("vr", ["accessibility"], { ...set, desktopSettings: { font_size: 20, opacity: 0.2 } }), [], "the desktop captions' look only on the desktop");
    // Values not known yet offer no larger text.
    assert.deepEqual(displayDefaults("vr", ["accessibility"], { desktopCaptions: true, vrCaptions: true, uiScaling: null, desktopSettings: null }), []);
});
