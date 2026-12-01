import { test } from "vitest";
import assert from "node:assert/strict";
import { cleanPath, registrationRequest, userModelFiles, userModelStatus } from "./modelCatalog.ts";
import type { UserModel } from "./modelCatalog.ts";
import { isRelayAllowed } from "../common/vrPanelWire.ts";
import { featureResyncReads } from "../common/pendingRequestRecovery.ts";
import { CORE_MODEL_KINDS } from "../test/coreAnswers.ts";

const model = (status: UserModel["status"] = "ok", paths: Record<string, string> = { model: "C:\\Models\\mine.gguf" }): UserModel =>
    ({ id: "user-1", target: "japanese", name: "Mine", paths, total_bytes: 4, registered_at: null, status });

test("a registered model is in use only while the saved path is its file", () => {
    assert.equal(userModelStatus(model(), { model: "C:\\Models\\mine.gguf" }), "in_use");
    assert.equal(userModelStatus(model(), { model: "C:\\Models\\other.gguf" }), "registered");
    assert.equal(userModelStatus(model(), undefined), "registered");
    // A file that is gone or changed is said first, even when the settings still name it.
    assert.equal(userModelStatus(model("missing"), { model: "C:\\Models\\mine.gguf" }), "missing");
    assert.equal(userModelStatus(model("changed"), { model: "C:\\Models\\mine.gguf" }), "changed");
});

test("a path copied with Windows' Copy as path loses its quotes", () => {
    assert.equal(cleanPath('  "C:\\My Models\\a.gguf"  '), "C:\\My Models\\a.gguf");
    assert.equal(cleanPath("/home/me/a.gguf"), "/home/me/a.gguf");
    assert.equal(cleanPath('"'), '"');
});

test("the registration request names the target, a trimmed name and the given files only", () => {
    assert.deepEqual(registrationRequest(CORE_MODEL_KINDS, "japanese", "  Mine ", { model: '"C:\\m\\a.GGUF"' }),
        { request: { target: "japanese", name: "Mine", paths: { model: "C:\\m\\a.GGUF" } } });
    assert.deepEqual(registrationRequest(CORE_MODEL_KINDS, "rvc", "Voice", { model: "/v/a.pth", index: " " }),
        { request: { target: "rvc", name: "Voice", paths: { model: "/v/a.pth" } } });
    const withIndex = registrationRequest(CORE_MODEL_KINDS, "rvc", "Voice", { model: "/v/a.pth", index: "/v/a.index" });
    assert.ok("request" in withIndex);
    assert.deepEqual(withIndex.request.paths, { model: "/v/a.pth", index: "/v/a.index" });
});

test("a registration that cannot pass is not sent", () => {
    assert.deepEqual(registrationRequest(CORE_MODEL_KINDS, "ocr", "x", { model: "/a.onnx" }), { problem: "target" });
    assert.deepEqual(registrationRequest(CORE_MODEL_KINDS, "japanese", " ", { model: "/a.gguf" }), { problem: "name_missing" });
    assert.deepEqual(registrationRequest(CORE_MODEL_KINDS, "japanese", "x".repeat(81), { model: "/a.gguf" }), { problem: "name_long" });
    assert.deepEqual(registrationRequest(CORE_MODEL_KINDS, "japanese", "x", {}), { problem: "model_missing" });
    assert.deepEqual(registrationRequest(CORE_MODEL_KINDS, "japanese", "x", { model: "/a.pth" }), { problem: "model_kind" });
    assert.deepEqual(registrationRequest(CORE_MODEL_KINDS, "rvc", "x", { model: "/a.pth", index: "/a.gguf" }), { problem: "index_kind" });
});

test("translation and chat reading take no models of one's own yet", () => {
    const own = CORE_MODEL_KINDS.filter(kind => userModelFiles(CORE_MODEL_KINDS, kind.id).length > 0).map(kind => kind.id);
    assert.deepEqual(own.sort(), ["asr", "diarization", "japanese", "multilingual", "rvc", "vad"]);
    // Before the core said what the kinds are, nothing can be registered.
    assert.deepEqual(registrationRequest([], "japanese", "x", { model: "/a.gguf" }), { problem: "target" });
});

test("the user model routes stay out of the overlay relay and resync after a failure", () => {
    for (const path of ["/get/data/user_models", "/run/register_user_model", "/run/remove_user_model", "/run/apply_user_model"])
        assert.equal(isRelayAllowed(path), false, path);
    for (const path of ["/run/register_user_model", "/run/remove_user_model", "/run/apply_user_model"])
        assert.equal(featureResyncReads[path], "/get/data/user_models");
});
