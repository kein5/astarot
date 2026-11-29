import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import {
    AVATAR_PARAMETER_DEFAULT_NAMES, AVATAR_PARAMETER_GROUPS, AVATAR_PARAMETER_MAX_CHARS, AVATAR_PARAMETER_PARTS, DEFAULT_AVATAR_PARAMETERS,
    avatarControlActions, avatarControlOf, avatarParameterNameProblem, avatarParameters, languageOfTag, runAvatarControl,
    type AvatarControlActions,
} from "./avatarParameters.ts";
import { useAvatarParameterControl } from "./useAvatarParameterControl.ts";

const schema = readFileSync(new URL("../../../native/core/src/config/schema.rs", import.meta.url), "utf8");

// #382: the UI and the core name the same parts, with the same default names and limits.
test("the parts, their default names and the longest name are the core's", () => {
    const table = schema.split("pub const AVATAR_PARAMETER_NAMES")[1].split("];")[0];
    const core = [...table.matchAll(/\("(\w+)", "([^"]+)"\)/g)].map(([, part, name]) => [part, name]);
    assert.deepEqual(core, AVATAR_PARAMETER_PARTS.map(part => [part, AVATAR_PARAMETER_DEFAULT_NAMES[part]]));
    assert.match(schema, new RegExp(`pub const AVATAR_PARAMETER_MAX_CHARS: usize = ${AVATAR_PARAMETER_MAX_CHARS};`));
    assert.match(schema, /\("enabled", false\), \("speech", true\), \("state", true\), \("controls", true\)/);
    assert.deepEqual(Object.values(AVATAR_PARAMETER_GROUPS).flat().sort(), [...AVATAR_PARAMETER_PARTS].sort(), "every part is under one switch");
});

test("the setting is read with the defaults where the core said nothing", () => {
    assert.deepEqual(avatarParameters(null), DEFAULT_AVATAR_PARAMETERS);
    const read = avatarParameters({ enabled: true, speech: "yes", names: { rvc: "", speaking: 3 } });
    assert.deepEqual([read.enabled, read.speech, read.state, read.controls], [true, true, true, true]);
    assert.equal(read.names.rvc, "");
    assert.equal(read.names.speaking, "ASTAROT/Speaking");
    assert.deepEqual(avatarParameters({ names: null }).names, DEFAULT_AVATAR_PARAMETERS.names);
});

test("a name the core would refuse is said before it is sent", () => {
    for (const fine of ["", "ASTAROT/Speaking", "My_Param-2.x", "a".repeat(AVATAR_PARAMETER_MAX_CHARS)]) {
        assert.equal(avatarParameterNameProblem(fine), null, fine);
    }
    assert.equal(avatarParameterNameProblem("a".repeat(AVATAR_PARAMETER_MAX_CHARS + 1)), "too_long");
    for (const odd of ["with space", "ASTAROT/*", "日本語", "a#b"]) assert.equal(avatarParameterNameProblem(odd), "characters", odd);
    for (const odd of ["/ASTAROT", "ASTAROT/", "A//B"]) assert.equal(avatarParameterNameProblem(odd), "slash", odd);
});

test("a button's request names a switch, or a language by its tag", () => {
    assert.deepEqual(avatarControlOf({ action: "toggle_tts" }), { action: "toggle_tts" });
    assert.deepEqual(avatarControlOf({ action: "your_language", language: "ja-JP" }), { action: "your_language", language: "ja-JP" });
    for (const odd of [null, "toggle_tts", {}, { action: "quit" }, { action: "target_language" }, { action: "target_language", language: "" }]) {
        assert.equal(avatarControlOf(odd), null, JSON.stringify(odd));
    }
    assert.deepEqual(languageOfTag("ja-JP"), { language: "Japanese", country: "Japan" });
    assert.deepEqual(languageOfTag("EN-us"), { language: "English", country: "United States" });
    assert.equal(languageOfTag("xx-YY"), null);
});

const recorder = () => {
    const done: unknown[] = [];
    const actions: AvatarControlActions = {
        toggleTranslation: () => done.push("translation"), toggleTts: () => done.push("tts"), toggleCaptions: () => done.push("captions"),
        setYourLanguage: language => done.push(["yours", language]), setTargetLanguage: language => done.push(["theirs", language]),
    };
    return { done, actions };
};

test("a button works the switch or picks the language it asks for, and nothing else", () => {
    const { done, actions } = recorder();
    for (const action of ["toggle_translation", "toggle_tts", "toggle_captions"]) assert.equal(runAvatarControl({ action }, actions), true);
    assert.equal(runAvatarControl({ action: "your_language", language: "ja-JP" }, actions), true);
    assert.equal(runAvatarControl({ action: "target_language", language: "en-US" }, actions), true);
    assert.equal(runAvatarControl({ action: "target_language", language: "xx-YY" }, actions), false, "a language no choice has");
    assert.equal(runAvatarControl({ action: "unknown" }, actions), false);
    assert.equal(runAvatarControl({ action: "toggle_tts" }, { ...actions, toggleTts: null }), false, "before the main page has its switch");
    assert.deepEqual(done, ["translation", "tts", "captions", ["yours", { language: "Japanese", country: "Japan" }],
        ["theirs", { language: "English", country: "United States" }]]);
});

test("the route runs the main window's handler, and nothing in a window without one", () => {
    const heard: unknown[] = [];
    const { runAvatarParameterControl } = useAvatarParameterControl();
    runAvatarParameterControl({ action: "toggle_tts" });
    avatarControlActions.run = payload => { heard.push(payload); return true; };
    try {
        runAvatarParameterControl({ action: "toggle_tts" });
    } finally {
        avatarControlActions.run = null;
    }
    assert.deepEqual(heard, [{ action: "toggle_tts" }]);
});
