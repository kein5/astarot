import assert from "node:assert/strict";
import { test } from "vitest";
import { MODEL_MAX_CHARS, avatarProblemKey, avatarWindow, modelProblem } from "./avatarSettings.ts";

test("a model's path is one line that ends in .vrm, as the core keeps it", () => {
    for (const path of ["", "C:\\Users\\a\\アバター.vrm", "/home/a/model.VRM", `${"a".repeat(MODEL_MAX_CHARS - 4)}.vrm`]) {
        assert.equal(modelProblem(path), null, path);
    }
    assert.equal(modelProblem("model.glb"), "talk_ai.avatar.model.not_vrm");
    assert.equal(modelProblem(".vrm"), "talk_ai.avatar.model.not_vrm");
    assert.equal(modelProblem("a\nb.vrm"), "talk_ai.avatar.model.invalid");
    assert.equal(modelProblem("a\u0085b.vrm"), "talk_ai.avatar.model.invalid");
    assert.equal(modelProblem(" model.vrm"), "talk_ai.avatar.model.invalid");
    assert.equal(modelProblem(`${"a".repeat(MODEL_MAX_CHARS)}.vrm`), "talk_ai.avatar.model.too_long");
});

const inputs = { supported: true, ready: true, enabled: true, model: "C:\\a.vrm", corner: "bottom_left", size: 60, conversation: true };

test("the window opens only while the avatar is on, a file is chosen and a conversation is open", () => {
    assert.deepEqual(avatarWindow(inputs), { open: true, model: "C:\\a.vrm", corner: "bottom_left", size: 60 });
    for (const change of [{ supported: false }, { ready: false }, { enabled: false }, { enabled: "true" }, { model: "" }, { model: "a.glb" },
        { model: 3 }, { conversation: false }]) {
        assert.equal(avatarWindow({ ...inputs, ...change }).open, false, JSON.stringify(change));
    }
    // A corner or size the core would not keep falls back to the defaults.
    assert.deepEqual(avatarWindow({ ...inputs, corner: "top", size: 95 }), { open: true, model: "C:\\a.vrm", corner: "bottom_right", size: 40 });
    assert.equal(avatarWindow({ ...inputs, size: 33.5 }).size, 40);
});

test("a problem of the model has its own words, any other the general ones", () => {
    assert.equal(avatarProblemKey("avatar_overlay_model_missing"), "talk_ai.avatar.problem.avatar_overlay_model_missing");
    assert.equal(avatarProblemKey("avatar_model_external_image"), "talk_ai.avatar.problem.avatar_model_external_image");
    for (const code of ["", "anything", null, 3]) assert.equal(avatarProblemKey(code), "talk_ai.avatar.problem.other");
});
