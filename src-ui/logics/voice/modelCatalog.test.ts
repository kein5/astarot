import { test } from "vitest";
import assert from "node:assert/strict";
import { catalogFamilies, downloadStatus, familyLabel, firstVariant, isPrepared, isSpeechKind, kindsOf, modelKind, showsValidation, speechKinds, userModelFiles, variantLabel }
    from "./modelCatalog.ts";
import type { CatalogEntry, CatalogProfile } from "./modelCatalog.ts";
import { unchecked } from "../test/hookHarness.ts";
import { localeAt, readLocale } from "../test/locales.ts";
import { CORE_MODEL_KINDS } from "../test/coreAnswers.ts";

const profile = (summary: string, extra: Partial<CatalogProfile> = {}): CatalogProfile => ({ summary, languages: ["ja"], recommended_for: [], memory_bytes: null,
    memory_measured_on: null, tier: null, cpu: "unverified", gpu: "recommended", ...extra });
const tts = (id: string, name: string, summary: string, extra?: Partial<CatalogProfile>): CatalogEntry =>
    ({ id, target: "japanese", name, total_bytes: 1, profile: profile(summary, extra), speech: null });
const asr = (id: string, type: string, isDefault: boolean): CatalogEntry => ({ id, target: "asr", name: `Haas-ja v1.0 · ${type.toUpperCase()}`, total_bytes: 1,
    profile: profile("haas"), speech: { name: "haas-ja-v1.0", label: "Haas-ja v1.0", type, default: isDefault, languages: ["ja"], detects: false } });

test("rows of one model become one card, in catalog order", () => {
    const rows = [tts("irodori-v41-f16", "Irodori-TTS v4.1 Small MF · F16", "irodori_mf", { recommended_for: ["ja"] }),
        tts("irodori-v41-small-f16", "Irodori-TTS v4.1 Small · F16", "irodori_small"),
        tts("irodori-v41-q8", "Irodori-TTS v4.1 Small MF · Q8_0", "irodori_mf")];
    const families = catalogFamilies(rows);
    assert.deepEqual(families.map(family => [family.key, family.rows.map(row => row.id)]),
        [["irodori_mf", ["irodori-v41-f16", "irodori-v41-q8"]], ["irodori_small", ["irodori-v41-small-f16"]]]);
    assert.equal(familyLabel(rows[2]), "Irodori-TTS v4.1 Small MF");
    assert.equal(variantLabel(rows[2]), "Q8_0");
});

test("recognizers are grouped by speech.cpp's name and labelled by its file type", () => {
    const rows = [asr("haas-ja-q8", "q8_0", true), asr("haas-ja-q4", "q4_k", false)];
    const [family] = catalogFamilies(rows);
    assert.equal(family.key, "haas-ja-v1.0");
    assert.equal(familyLabel(rows[1]), "Haas-ja v1.0");
    assert.equal(variantLabel(rows[1]), "Q4_K");
    // A row without a profile (RVC) is its own card, named as the catalog names it.
    const rvc: CatalogEntry = { id: "rvc-saisho", target: "rvc", name: "Saisho Utane · RVC v2", total_bytes: 1, profile: null, speech: null };
    assert.equal(catalogFamilies([rvc])[0].key, "rvc-saisho");
    assert.equal(variantLabel(rvc), "RVC v2");
});

test("the first file shown is in use, then fits the memory, then is the default", () => {
    const rows = [asr("haas-ja-q4", "q4_k", false), asr("haas-ja-q8", "q8_0", true)];
    assert.equal(firstVariant(rows, null, () => false).id, "haas-ja-q8");
    assert.equal(firstVariant(rows, "haas-ja-q4", () => false).id, "haas-ja-q4");
    assert.equal(firstVariant(rows, null, row => row.id === "haas-ja-q4").id, "haas-ja-q4");
    assert.equal(firstVariant(rows, "haas-ja-q4", row => row.id === "haas-ja-q8").id, "haas-ja-q8");
});

test("download status after a restart comes from the files on disk, in use only when the saved path is the file", () => {
    // Test data: downloadStatus reads only the entry's id.
    const entry = unchecked<CatalogEntry>({ id: "haas-ja-q8" });
    const downloaded = { "haas-ja-q8": { model: "C:/models/haas-ja-q8/rev/model.gguf" } };
    assert.equal(downloadStatus(entry, undefined, {}, { model: "" }), "not_downloaded");
    assert.equal(downloadStatus(entry, undefined, undefined, undefined), "not_downloaded");
    assert.equal(downloadStatus(entry, undefined, downloaded, { model: "" }), "downloaded");
    assert.equal(downloadStatus(entry, undefined, downloaded, { model: "D:/other.gguf" }), "downloaded");
    assert.equal(downloadStatus(entry, undefined, downloaded, { model: "C:/models/haas-ja-q8/rev/model.gguf" }), "in_use");
    assert.equal(downloadStatus(entry, { phase: "downloading" }, downloaded, undefined), "working");
    assert.equal(downloadStatus(entry, { phase: "ready" }, downloaded, undefined), "ready");
    assert.equal(downloadStatus(entry, { phase: "failed" }, {}, undefined), "not_downloaded");
    // An answer from an older backend has no `downloaded`; an applied job still counts.
    assert.equal(downloadStatus(entry, { phase: "applied", paths: { model: "/m.gguf" } }, undefined, { model: "/m.gguf" }), "in_use");
    // #517: a file a server could not use is not "in use", "downloaded" or "ready", whatever the
    // settings say, until a download or a check under way says more.
    const unreadable = ["haas-ja-q8"];
    assert.equal(downloadStatus(entry, undefined, downloaded, { model: "C:/models/haas-ja-q8/rev/model.gguf" }, unreadable), "unreadable");
    assert.equal(downloadStatus(entry, undefined, {}, undefined, unreadable), "unreadable");
    assert.equal(downloadStatus(entry, { phase: "downloading" }, downloaded, undefined, unreadable), "working");
    // A ready check or download takes the id off as it verifies the files: one still listed failed after it.
    assert.equal(downloadStatus(entry, { phase: "ready" }, downloaded, undefined, unreadable), "unreadable");
    assert.equal(downloadStatus(entry, undefined, downloaded, undefined, ["other"]), "downloaded");
    // A verification that passed (#517) leaves nothing to apply: the file reads as it would without it.
    assert.equal(downloadStatus(entry, { phase: "verified" }, downloaded, { model: "" }), "downloaded");
    assert.equal(downloadStatus(entry, { phase: "verified" }, downloaded, { model: "C:/models/haas-ja-q8/rev/model.gguf" }), "in_use");
    assert.equal(downloadStatus(entry, { phase: "verifying" }, downloaded, undefined), "working");
});

// #947: a model ready to use offers no check or preparation. A recognition, speech or voice model
// is ready when the settings point at its file; a translation or chat reading model holds no path,
// so it is ready once it is on the PC and the app can use it (the core checked its files).
test("a model is ready to use when it is in use, or on the PC and usable for a target that holds no path", () => {
    for (const target of ["asr", "vad", "japanese", "rvc", "translation", "ocr"]) {
        assert.equal(isPrepared(CORE_MODEL_KINDS, target, "in_use"), true, target);
        for (const status of ["not_downloaded", "working", "ready"] as const) assert.equal(isPrepared(CORE_MODEL_KINDS, target, status, true), false, `${target} ${status}`);
    }
    for (const target of ["translation", "ocr"]) {
        assert.equal(isPrepared(CORE_MODEL_KINDS, target, "downloaded", true), true, target);
        assert.equal(isPrepared(CORE_MODEL_KINDS, target, "downloaded", false), false, `${target}: on the PC but not usable (a damaged file) still offers its check`);
    }
    for (const target of ["asr", "vad", "japanese", "rvc"]) assert.equal(isPrepared(CORE_MODEL_KINDS, target, "downloaded", true), false, `${target}: its path is still to apply`);
    // Before the core said what the kinds are, only a model in use counts.
    assert.equal(isPrepared([], "translation", "downloaded", true), false);
    assert.equal(isPrepared([], "translation", "in_use"), true);
});

test("a card says where its model was checked when it has a figure, a passed check, or is a speech model (#566)", () => {
    const guided = (target: string, reference_memory_bytes: number | null, state: string) => ({ target, guidance: { reference_memory_bytes, validation: { state } } });
    // Measured: always, beside the figure.
    assert.equal(showsValidation(CORE_MODEL_KINDS, guided("asr", 1024, "pending")), true);
    // No figure: a check that passed (the voice changer's), or a speech model's check still to come.
    assert.equal(showsValidation(CORE_MODEL_KINDS, guided("rvc", null, "passed")), true);
    assert.equal(showsValidation(CORE_MODEL_KINDS, guided("japanese", null, "pending")), true);
    assert.equal(showsValidation(CORE_MODEL_KINDS, guided("multilingual", null, "pending")), true);
    // Nothing to say: a recognizer never checked, or a row without a record.
    assert.equal(showsValidation(CORE_MODEL_KINDS, guided("asr", null, "pending")), false);
    assert.equal(showsValidation(CORE_MODEL_KINDS, { target: "japanese", guidance: null }), false);
    assert.equal(showsValidation(CORE_MODEL_KINDS, { target: "japanese" }), false);
    // A voice is the core's to say: before its kinds came, a speech model's check still to come says nothing.
    assert.equal(showsValidation([], guided("japanese", null, "pending")), false);
});

test("the kinds are the core's: its voices, the files of one's own models, and none before its answer", () => {
    assert.deepEqual(speechKinds(CORE_MODEL_KINDS), ["japanese", "multilingual"]);
    assert.ok(isSpeechKind(CORE_MODEL_KINDS, "multilingual"));
    assert.equal(isSpeechKind(CORE_MODEL_KINDS, "asr"), false);
    assert.deepEqual(userModelFiles(CORE_MODEL_KINDS, "rvc"), [{ role: "model", suffix: ".pth" }, { role: "index", suffix: ".index" }]);
    assert.deepEqual(userModelFiles(CORE_MODEL_KINDS, "asr"), [{ role: "model", suffix: ".gguf" }]);
    assert.deepEqual(userModelFiles(CORE_MODEL_KINDS, "ocr"), []);
    assert.deepEqual(userModelFiles(CORE_MODEL_KINDS, "not-a-target"), []);
    assert.equal(modelKind(CORE_MODEL_KINDS, "translation")?.pathless, true);
    assert.equal(kindsOf({ kinds: CORE_MODEL_KINDS }), CORE_MODEL_KINDS);
    assert.deepEqual([kindsOf(null), kindsOf(undefined), kindsOf({})], [[], [], []]);
    assert.equal(kindsOf(null), kindsOf({}), "the same empty list, so a page draws nothing new");
});

test("every catalog group a settings page shows has its heading and help in en and ja", async () => {
    // SpeechServers (japanese, multilingual, asr, vad, diarization), DirectVoiceSettings (rvc),
    // TranslationModelReviewDialog (translation), and the speech engines group.
    const groups = ["japanese", "multilingual", "asr", "vad", "diarization", "rvc", "translation", "engines"];
    for (const language of ["en", "ja"]) {
        const strings = readLocale(language);
        for (const group of groups) {
            assert.equal(typeof localeAt(strings, `model_catalog.group.${group}`), "string", `${language}: model_catalog.group.${group}`);
            assert.equal(typeof localeAt(strings, `model_catalog.group_help.${group}`), "string", `${language}: model_catalog.group_help.${group}`);
        }
    }
});
