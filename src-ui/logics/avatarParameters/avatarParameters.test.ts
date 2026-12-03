import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "vitest";
import {
    AVATAR_PARAMETER_DEFAULT_NAMES, AVATAR_PARAMETER_GROUPS, AVATAR_PARAMETER_MAX_CHARS, AVATAR_PARAMETER_PARTS, DEFAULT_AVATAR_PARAMETERS,
    avatarControlActions, avatarControlOf, avatarParameterNameProblem, avatarParameters, createToggleFollower, languageOfTag, proxyBadgeName, runAvatarControl,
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
    assert.match(schema, /AVATAR_PARAMETER_SWITCHES: \[\(&str, bool\); 3\] = \[\("state", true\), \("controls", true\), \("proxy", true\)\]/);
    assert.ok(!(AVATAR_PARAMETER_PARTS as readonly string[]).includes("emotion"), "no emotion is sent");
    assert.deepEqual(Object.values(AVATAR_PARAMETER_GROUPS).flat().sort(), [...AVATAR_PARAMETER_PARTS].sort(), "every part is under one switch");
});

test("the setting is read with the defaults where the core said nothing", () => {
    assert.deepEqual(avatarParameters(null), DEFAULT_AVATAR_PARAMETERS);
    const read = avatarParameters({ state: false, controls: "yes", proxy: false, names: { rvc: "", speaking: 3 } });
    assert.deepEqual([read.state, read.controls, read.proxy], [false, true, false]);
    assert.equal(avatarParameters({}).proxy, true, "the proxy's badge is on unless turned off (#1566)");
    assert.equal(read.names.rvc, "");
    assert.equal(read.names.speaking, "ASTAROT/Speaking");
    assert.deepEqual(avatarParameters({ names: null }).names, DEFAULT_AVATAR_PARAMETERS.names);
});

// #1566: the proxy's consent names the badge only when the link sends it.
test("the proxy's badge goes under its name only while the link, its switch and its name are there", () => {
    assert.equal(proxyBadgeName(true, null), "ASTAROT/Proxy");
    assert.equal(proxyBadgeName(true, { names: { proxy: "Badge/AI" } }), "Badge/AI");
    assert.equal(proxyBadgeName(false, null), null, "the link off");
    assert.equal(proxyBadgeName(true, { proxy: false }), null, "the badge's switch off");
    assert.equal(proxyBadgeName(true, { names: { proxy: "" } }), null, "no name");
});

test("a name the core would refuse is said before it is sent", () => {
    for (const fine of ["", "ASTAROT/Speaking", "My_Param-2.x", "a".repeat(AVATAR_PARAMETER_MAX_CHARS)]) {
        assert.equal(avatarParameterNameProblem(fine), null, fine);
    }
    assert.equal(avatarParameterNameProblem("a".repeat(AVATAR_PARAMETER_MAX_CHARS + 1)), "too_long");
    for (const odd of ["with space", "ASTAROT/*", "日本語", "a#b"]) assert.equal(avatarParameterNameProblem(odd), "characters", odd);
    for (const odd of ["/ASTAROT", "ASTAROT/", "A//B"]) assert.equal(avatarParameterNameProblem(odd), "slash", odd);
    // Two parts under one name: the link would send it both values in turn. Empty may repeat.
    assert.equal(avatarParameterNameProblem("ASTAROT/Speaking", ["ASTAROT/Speaking", ""]), "taken");
    assert.equal(avatarParameterNameProblem("", ["", "ASTAROT/RVC"]), null);
    assert.equal(avatarParameterNameProblem("Badge/AI", ["ASTAROT/Speaking"]), null);
});

test("a toggle's request names a switch and its value, or a language by its tag", () => {
    assert.deepEqual(avatarControlOf({ action: "toggle_tts", on: false }), { action: "toggle_tts", on: false });
    assert.deepEqual(avatarControlOf({ action: "your_language", language: "ja-JP" }), { action: "your_language", language: "ja-JP" });
    // The avatar changed: the core says it on the same route, with nothing else.
    assert.deepEqual(avatarControlOf({ action: "avatar_changed" }), { action: "avatar_changed" });
    assert.deepEqual(avatarControlOf({ action: "avatar_changed", on: true }), { action: "avatar_changed" }, "other fields are not kept");
    for (const odd of [null, "toggle_tts", {}, { action: "quit" }, { action: "toggle_tts" }, { action: "toggle_tts", on: 1 },
        { action: "target_language" }, { action: "target_language", language: "" }]) {
        assert.equal(avatarControlOf(odd), null, JSON.stringify(odd));
    }
    assert.deepEqual(languageOfTag("ja-JP"), { language: "Japanese", country: "Japan" });
    assert.deepEqual(languageOfTag("EN-us"), { language: "English", country: "United States" });
    assert.equal(languageOfTag("xx-YY"), null);
});

const recorder = () => {
    const done: unknown[] = [];
    const actions: AvatarControlActions = {
        setTranslation: on => done.push(["translation", on]), setTts: on => done.push(["tts", on]), setCaptions: on => done.push(["captions", on]),
        setYourLanguage: language => done.push(["yours", language]), setTargetLanguage: language => done.push(["theirs", language]),
        dropWaiting: () => done.push("drop"),
    };
    return { done, actions };
};

test("a toggle sets the switch to its value or picks the language it asks for, and nothing else", () => {
    const { done, actions } = recorder();
    assert.equal(runAvatarControl({ action: "toggle_translation", on: true }, actions), true);
    assert.equal(runAvatarControl({ action: "toggle_tts", on: false }, actions), true);
    assert.equal(runAvatarControl({ action: "toggle_captions", on: true }, actions), true);
    assert.equal(runAvatarControl({ action: "your_language", language: "ja-JP" }, actions), true);
    assert.equal(runAvatarControl({ action: "target_language", language: "en-US" }, actions), true);
    assert.equal(runAvatarControl({ action: "target_language", language: "xx-YY" }, actions), false, "a language no choice has");
    assert.equal(runAvatarControl({ action: "unknown" }, actions), false);
    assert.equal(runAvatarControl({ action: "toggle_tts", on: true }, { ...actions, setTts: null }), false, "before the main page has its switch");
    assert.equal(runAvatarControl({ action: "avatar_changed" }, { ...actions, setTts: null }), true, "the avatar changed: what waits is dropped");
    assert.deepEqual(done, [["translation", true], ["tts", false], ["captions", true], ["yours", { language: "Japanese", country: "Japan" }],
        ["theirs", { language: "English", country: "United States" }], "drop"]);
});

test("a switch is pressed only when it is not already at the toggle's value and not changing", () => {
    const pressed: string[] = [];
    const press = () => pressed.push("pressed");
    const { follow } = createToggleFollower();
    follow({ state: "ok", data: false }, press)(true);
    follow({ state: "ok", data: true }, press)(true);
    follow({ state: "pending", data: false }, press)(true);
    follow({ state: "error", data: true }, press)(false);
    assert.deepEqual(pressed, ["pressed", "pressed"], "off to on, and on to off after an error; not when it is there or changing");
});

// The core says a toggle's value once (native/core/src/controller/avatar.rs): one that came while the
// switch was changing is applied when it settles, the last one only.
test("a toggle's value that comes while its switch changes is applied once the switch settles", () => {
    const pressed: string[] = [];
    const press = () => pressed.push("pressed");
    const { follow, settle } = createToggleFollower();
    follow({ state: "pending", data: false }, press)(true);
    follow({ state: "pending", data: false }, press)(false);
    settle({ state: "pending", data: true }, press);
    assert.deepEqual(pressed, [], "nothing while it changes");
    settle({ state: "ok", data: true }, press);
    assert.deepEqual(pressed, ["pressed"], "the last value, off, once it is on");
    settle({ state: "ok", data: true }, press);
    assert.deepEqual(pressed, ["pressed"], "applied once");
    // A value that arrives once it has settled replaces the one that waited.
    follow({ state: "pending", data: false }, press)(true);
    follow({ state: "ok", data: false }, press)(false);
    settle({ state: "ok", data: false }, press);
    assert.deepEqual(pressed, ["pressed"], "the switch is already at the newer value");
    // A switch already at the value that waited is not pressed.
    follow({ state: "pending", data: true }, press)(true);
    settle({ state: "ok", data: true }, press);
    assert.deepEqual(pressed, ["pressed"]);
});

// The toggles stopped working, or the avatar changed: the value that waited is not applied, and a
// value that comes after works as before.
test("a toggle's value that waits is not applied once it is forgotten", () => {
    const pressed: string[] = [];
    const press = () => pressed.push("pressed");
    const { follow, settle, forget } = createToggleFollower();
    follow({ state: "pending", data: false }, press)(true);
    forget();
    settle({ state: "ok", data: false }, press);
    assert.deepEqual(pressed, []);
    follow({ state: "pending", data: false }, press)(true);
    settle({ state: "ok", data: false }, press);
    assert.deepEqual(pressed, ["pressed"]);
});

test("the route runs the main window's handler, and nothing in a window without one", () => {
    const heard: unknown[] = [];
    const { runAvatarParameterControl } = useAvatarParameterControl();
    runAvatarParameterControl({ action: "toggle_tts", on: true });
    avatarControlActions.run = payload => { heard.push(payload); return true; };
    try {
        runAvatarParameterControl({ action: "toggle_tts", on: true });
    } finally {
        avatarControlActions.run = null;
    }
    assert.deepEqual(heard, [{ action: "toggle_tts", on: true }]);
});
