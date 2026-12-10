import assert from "node:assert/strict";
import { test } from "vitest";
import { damagedBody, damagedModels, detectingAsr, firstLanguage, languageSettingId, loadsDownload, recognitionFixOf, retriesServer, stillLoads, withLanguage } from "./recognitionFix.ts";
import type { ModelCatalogRow } from "../voice/useModelDownloads";
import type { SetupCatalog } from "../setup/firstRunSetup.ts";
import { unchecked } from "../test/hookHarness.ts";

const SEND = "/set/enable/transcription_send", RECEIVE = "/set/enable/transcription_receive";

test("missing models are fixed for both speech recognition switches (#1225)", () => {
    for (const reason of ["realtime_asr_model_missing", "realtime_vad_model_missing"]) {
        assert.deepEqual(recognitionFixOf(SEND, { reason }), { endpoint: SEND, source: "mic", kind: "models", reason, languages: [], auto: false });
        assert.deepEqual(recognitionFixOf(RECEIVE, { reason }), { endpoint: RECEIVE, source: "speaker", kind: "models", reason, languages: [], auto: false });
    }
});

test("a language the model does not take offers the model's languages", () => {
    assert.deepEqual(recognitionFixOf(RECEIVE, { reason: "realtime_language_auto_unsupported", languages: ["ja"] }),
        { endpoint: RECEIVE, source: "speaker", kind: "language", reason: "realtime_language_auto_unsupported", languages: ["ja"], auto: true });
    assert.deepEqual(recognitionFixOf(SEND, { reason: "realtime_language_unsupported", languages: ["ja", "en"] }),
        { endpoint: SEND, source: "mic", kind: "language", reason: "realtime_language_unsupported", languages: ["ja", "en"], auto: false });
    // Only codes, once each, and never "auto", which the model cannot do.
    assert.deepEqual(recognitionFixOf(RECEIVE, { reason: "realtime_language_unsupported", languages: ["ja", "ja", "", "auto", 3, null] })?.languages, ["ja"]);
    // Without the list (an older engine), the fix still leads to the setting.
    assert.deepEqual(recognitionFixOf(RECEIVE, { reason: "realtime_language_unsupported" })?.languages, []);
});

test("other refusals and other switches keep their notice", () => {
    for (const reason of ["realtime_model_required", "realtime_endpoint_required", "realtime_capture_failed", "generic"]) {
        assert.equal(recognitionFixOf(RECEIVE, { reason }), null, reason);
    }
    // #1242: Listening's own model that does not fit beside Mic input's is offered one model for both.
    assert.deepEqual(recognitionFixOf(RECEIVE, { reason: "realtime_asr_models_do_not_fit" }),
        { endpoint: RECEIVE, source: "speaker", kind: "share", reason: "realtime_asr_models_do_not_fit", languages: [], auto: false });
    assert.equal(recognitionFixOf("/set/enable/ocr_capture", { reason: "realtime_asr_model_missing" }), null);
    for (const details of [null, undefined, {}, { reason: 1 }, "realtime_asr_model_missing"]) assert.equal(recognitionFixOf(SEND, details), null);
});

test("the model offered to tell the language is the one the catalog marks as telling it, recommended for the most languages", () => {
    // #1242: the catalog's flag decides, not a model's name.
    const row = (id: string, name: string, isDefault: boolean, detects: boolean, reach: string[], target = "asr") =>
        ({ id, target, name: `${name} · ${id}`, total_bytes: 1, speech: { name, label: name, type: "q8_0", default: isDefault, detects }, profile: { recommended_for: reach } });
    const catalog = { models: [row("reazonspeech-v2-q8", "reazonspeech-v2", true, false, ["ja"]), row("qwen3-asr-06b-q6", "qwen3-asr-0.6b", false, true, []),
        row("qwen3-asr-06b-q8", "qwen3-asr-0.6b", true, true, ["en", "zh", "fr"]), row("parakeet-v3", "parakeet-tdt-0.6b-v3", true, true, ["bg"]),
        row("qwen3-tts", "qwen3-tts", true, true, ["en", "zh", "fr", "de"], "japanese")] };
    // Test data: the entries carry only the fields of the catalog the choice reads.
    assert.equal(detectingAsr(unchecked<SetupCatalog>(catalog))?.id, "qwen3-asr-06b-q8");
    assert.equal(detectingAsr(unchecked<SetupCatalog>({ models: [row("reazonspeech-v2-q8", "reazonspeech-v2", true, false, ["ja"])] })), null);
    assert.equal(detectingAsr(null), null);
});

test("the language first offered is the UI's when the model takes it", () => {
    assert.equal(firstLanguage(["en", "ja"], "ja-JP"), "ja");
    assert.equal(firstLanguage(["en", "ko"], "ja"), "en");
    assert.equal(firstLanguage([], "ja"), "");
    assert.equal(firstLanguage(["ja"], undefined), "ja");
});

test("choosing a language changes only that source's", () => {
    const settings = { server: "bundled", mic: { language: "ja", endpoint: null }, speaker: { language: "auto", endpoint: null } };
    assert.deepEqual(withLanguage(settings, "speaker", "ja"), { server: "bundled", mic: { language: "ja", endpoint: null }, speaker: { language: "ja", endpoint: null } });
    assert.equal(settings.speaker.language, "auto", "the saved settings are not changed in place");
    assert.deepEqual([languageSettingId("mic"), languageSettingId("speaker")], ["realtime_mic_language", "realtime_speaker_language"]);
});

// #1308 N-14: a bundled server that did not start, or stopped, is fixed where the switch is, as the
// other refusals are: tried again when it was busy, slow or gone, or in its settings otherwise.
test("a bundled server's failure is offered its fix: another try, or its settings", () => {
    const fix = (reason: string) => recognitionFixOf(SEND, { reason });
    for (const reason of ["speech_server_busy", "speech_server_start_timeout", "speech_server_exited", "speech_server_not_ready"]) {
        const found = fix(reason);
        assert.deepEqual([found?.kind, found?.reason, found && retriesServer(found)], ["server", reason, true], reason);
    }
    for (const reason of ["speech_server_start_failed", "speech_server_device_failed", "speech_server_vulkan_missing", "speech_server_out_of_memory", "speech_server_model_invalid",
        "speech_server_model_unreadable", "speech_server_model_too_new", "speech_server_model_unsupported"]) {
        const found = fix(reason);
        assert.deepEqual([found?.kind, found && retriesServer(found)], ["server", false], reason);
    }
    // A switch always starts its server (#1396, decided on 2026-11-28): no refusal says a switch may
    // not start it, and an old core's reason for that keeps its notice.
    assert.equal(fix("speech_server_autostart_off"), null);
    const models = fix("realtime_asr_model_missing");
    assert.equal(models && retriesServer(models), false, "only a server's failure is tried again");
    // #1314 (M-3): a missing or broken bundle is its own kind; installing again fixes it, not a try.
    const bundle = fix("speech_bundle_missing_or_invalid");
    assert.deepEqual([bundle?.kind, bundle && retriesServer(bundle)], ["bundle", false]);
    assert.equal(recognitionFixOf(RECEIVE, { reason: "speech_bundle_missing_or_invalid" })?.source, "speaker");
});

// #517: a model file the server could not use is offered to download again when the catalog
// downloaded it and the core marked it: the file of the switch's server, at the path the settings
// hold, which the apply expects back.
test("a damaged model the switch's server loads is offered to download again, and nothing else", () => {
    // Test data: damagedModels reads the id, target, destination and the first file's name.
    const row = (id: string, target: string, destination = `/state/downloaded_models/${id}/rev`) =>
        unchecked<ModelCatalogRow>({ id, target, destination, artifacts: [{ filename: `${id}.gguf`, size: 1 }] });
    const catalog = { models: [row("asr-a", "asr"), row("asr-b", "asr"), row("vad-a", "vad"), row("diar-a", "diarization"),
        row("win-a", "asr", "C:\\state\\downloaded_models\\win-a\\rev")] };
    const path = (id: string) => `/state/downloaded_models/${id}/rev/${id}.gguf`;
    const asr = { model: path("asr-a"), vad_model: path("vad-a"), diarization_model: "", listening_model: path("asr-b") };
    const fix = (endpoint: string, reason = "speech_server_model_unreadable") => {
        const found = recognitionFixOf(endpoint, { reason });
        assert.ok(found, reason);
        return found;
    };
    const ids = (found: ReturnType<typeof damagedModels>) => found.map(model => [model.entry.id, model.expected, model.source ?? null]);

    // Mic input's server: its model and the VAD, not Listening's own model.
    assert.deepEqual(ids(damagedModels(fix(SEND), catalog, ["asr-a", "asr-b", "vad-a"], asr)),
        [["asr-a", path("asr-a"), null], ["vad-a", path("vad-a"), null]]);
    // Listening's server: its own model, for the speaker source, and the VAD.
    assert.deepEqual(ids(damagedModels(fix(RECEIVE), catalog, ["asr-a", "asr-b", "vad-a"], asr)),
        [["asr-b", path("asr-b"), "speaker"], ["vad-a", path("vad-a"), null]]);
    assert.deepEqual(damagedModels(fix(RECEIVE), catalog, ["asr-b", "vad-a"], asr).map(model => model.field), ["listening_model", "vad_model"]);
    // Without one of its own, Listening uses Mic input's.
    assert.deepEqual(ids(damagedModels(fix(RECEIVE), catalog, ["asr-a"], { ...asr, listening_model: "" })), [["asr-a", path("asr-a"), null]]);
    // A file not marked, a model of one's own at another path, a row the catalog no longer has: none.
    assert.deepEqual(damagedModels(fix(SEND), catalog, [], asr), []);
    assert.deepEqual(damagedModels(fix(SEND), catalog, ["asr-a"], { ...asr, model: "/mine/asr-a.gguf" }), []);
    assert.deepEqual(damagedModels(fix(SEND), catalog, ["gone"], asr), []);
    // A file refused before the start (gone, or not GGUF) is offered the same way.
    assert.deepEqual(ids(damagedModels(fix(SEND, "speech_server_model_invalid"), catalog, ["asr-a"], asr)), [["asr-a", path("asr-a"), null]]);
    // Other failures, and no catalog or settings yet: none. A file for another speech.cpp (#2006) is
    // not damaged, so even a download marked for an earlier failure is not offered for it.
    assert.deepEqual(damagedModels(fix(SEND, "speech_server_out_of_memory"), catalog, ["asr-a"], asr), []);
    assert.deepEqual(damagedModels(fix(SEND, "speech_server_model_too_new"), catalog, ["asr-a"], asr), []);
    assert.deepEqual(damagedModels(fix(SEND, "speech_server_model_unsupported"), catalog, ["asr-a"], asr), []);
    assert.deepEqual(damagedModels(fix(SEND), null, ["asr-a"], asr), []);
    assert.deepEqual(damagedModels(fix(SEND), catalog, ["asr-a"], null), []);
    // A Windows destination joins its file with a backslash, as the core writes the path; a folder
    // given with "/" mixes both. The apply expects the path as it is saved.
    const windows = "C:\\state\\downloaded_models\\win-a\\rev\\win-a.gguf";
    assert.deepEqual(ids(damagedModels(fix(SEND), catalog, ["win-a"], { ...asr, model: windows })), [["win-a", windows, null]]);
    const mixed = "C:/state\\downloaded_models\\win-a\\rev\\win-a.gguf";
    assert.deepEqual(ids(damagedModels(fix(SEND), catalog, ["win-a"], { ...asr, model: mixed })), [["win-a", mixed, null]]);
});

// #517 (on a real PC, 2026-12-04): with the model's file removed, the offer said the file was on the
// PC, against the reason above it. Whether each file is there is the download state's `downloaded`
// (its files at the catalog's sizes), and the offer's words follow it.
test("the offer to download again says whether the files are on the PC", () => {
    const row = (id: string, target: string) =>
        unchecked<ModelCatalogRow>({ id, target, destination: `/models/${id}`, artifacts: [{ filename: `${id}.gguf`, size: 1 }] });
    const catalog = { models: [row("asr-a", "asr"), row("vad-a", "vad")] };
    const asr = { model: "/models/asr-a/asr-a.gguf", vad_model: "/models/vad-a/vad-a.gguf", listening_model: "" };
    const fix = recognitionFixOf(SEND, { reason: "speech_server_model_invalid" });
    assert.ok(fix);
    const offer = (downloaded: Record<string, unknown> | undefined) => damagedModels(fix, catalog, ["asr-a", "vad-a"], asr, downloaded);
    const both = { "asr-a": { model: asr.model }, "vad-a": { model: asr.vad_model } };
    assert.deepEqual(offer(both).map(model => [model.entry.id, model.onPc]), [["asr-a", true], ["vad-a", true]]);
    assert.equal(damagedBody(offer(both)), "recognition_fix.damaged_body");
    // Removed, or not the size it was downloaded at: the state does not list it.
    assert.deepEqual(offer({ "vad-a": both["vad-a"] }).map(model => [model.entry.id, model.onPc]), [["asr-a", false], ["vad-a", true]]);
    assert.equal(damagedBody(offer({ "vad-a": both["vad-a"] })), "recognition_fix.damaged_body_mixed");
    assert.equal(damagedBody(offer({})), "recognition_fix.damaged_body_missing");
});

// #517: the repair turns the switch on only while its server still loads the file it got again.
test("a repaired file counts while the switch's server still loads it from the same field", () => {
    const asr = { model: "/m/a.gguf", vad_model: "/m/vad.gguf", listening_model: "" };
    assert.equal(stillLoads("mic", "model", "/m/a.gguf", asr), true);
    assert.equal(stillLoads("speaker", "model", "/m/a.gguf", asr), true, "Listening shares Mic input's model");
    assert.equal(stillLoads("speaker", "model", "/m/a.gguf", { ...asr, listening_model: "/m/b.gguf" }), false, "Listening has its own now");
    assert.equal(stillLoads("mic", "model", "/m/a.gguf", { ...asr, model: "/m/c.gguf" }), false, "another model was chosen");
    assert.equal(stillLoads("speaker", "listening_model", "/m/b.gguf", { ...asr, listening_model: "/m/b.gguf" }), true);
    assert.equal(stillLoads("mic", "vad_model", "/m/vad.gguf", asr), true);
    assert.equal(stillLoads("mic", "vad_model", "/m/vad.gguf", null), false);
});

// #517: the model that tells the language is the switch's once its apply wrote the file the job put
// into the field the switch's server loads. An Apply that names no input writes Mic input's.
test("the switch's server loads a download once its field holds the file the job put", () => {
    const file = "/m/detects.gguf";
    const asr = { model: "/m/a.gguf", listening_model: file };
    assert.equal(loadsDownload("speaker", asr, file), true);
    assert.equal(loadsDownload("mic", asr, file), false, "Mic input keeps its model");
    assert.equal(loadsDownload("mic", { ...asr, model: file }, file), true);
    assert.equal(loadsDownload("speaker", { ...asr, model: file, listening_model: "/m/b.gguf" }, file), false, "written into Mic input's field");
    // Before the job put a file, or before the settings came: no.
    assert.equal(loadsDownload("speaker", asr, undefined), false);
    assert.equal(loadsDownload("speaker", { listening_model: "" }, ""), false);
    assert.equal(loadsDownload("speaker", null, file), false);
});
