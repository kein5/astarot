import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { find, findIn, hooks, loadModule, nodesIn } from "../../../../../../logics/test/hookHarness.ts";
import type { TreeNode } from "../../../../../../logics/test/hookHarness.ts";
import type { IpcReply } from "../../../../../../logics/common/inFlightRequests.ts";

// #1308 ★1 (decided on 2026-11-28): Mic input's and Listening's speech recognition models side by
// side in the speech.cpp part, each chosen among the models on the PC and applied for its input
// alone. ★3: taking a model here selects speech.cpp when no engine is selected.

const row = (id: string, languages: string[] = ["ja"]) => ({ id, target: "asr", name: `${id} name`, speech: { name: id, label: id, type: "q8_0", default: true, languages, detects: false } });
const catalog = { catalog_version: "v7", models: [row("reazon"), row("qwen"), { id: "vad", target: "vad", name: "vad" }] };
const downloaded = { reazon: { model: "/m/reazon.gguf" }, qwen: { model: "/m/qwen.gguf" }, vad: { model: "/m/vad.gguf" } };
// The answers the requests waited for have come: what was queued after them runs.
const settled = () => new Promise(resolve => setTimeout(resolve, 0));

async function fixture(context: TestContext, models: { catalog: unknown; language?: string; presets?: string[] } = { catalog }) {
    const runtime = hooks(), sent: unknown[][] = [], engines: unknown[] = [];
    const state = {
        server: "bundled",
        // The speech servers' settings, before they come (false) and after.
        loaded: true,
        asr: { model: "/m/reazon.gguf", listening_model: "", vad_model: "/m/vad.gguf" } as Record<string, string>,
        servers: {} as Record<string, { state: string }>,
        jobs: {} as Record<string, { job_id: string; phase: string }>,
        // The downloads' state's observation, which counts up as the core answers.
        observation: "1",
        // The jobs the core accepts for the checks, in turn (#1820): its answer names the job, and
        // the field follows it. A check with none left gets the answer given in `checkReply`.
        accepts: [] as string[],
        checkReply: null as IpcReply | null,
        engine: { state: "ok", data: null as string | null },
        catalog: models.catalog as typeof catalog | null,
        downloaded: downloaded as Record<string, { model: string }>,
    };
    const { SourceModels } = await loadModule<typeof import("./SourceModels.tsx")>(new URL("./SourceModels.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string, values?: object) => values ? `${key} ${JSON.stringify(values)}` : key,
            i18n: { language: models.language ?? "en" } }) },
        "@logics_configs": { useTranscription: () => ({ currentSelectedTranscriptionEngine: state.engine,
            setSelectedTranscriptionEngine: (engine: unknown) => engines.push(engine) }),
            useUsagePresets: () => ({ currentUsagePresets: { state: "ok", data: models.presets ?? null } }) },
        "../../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({ settings: { server: state.server } }) },
        "../../../../../../logics/voice/useSpeechServers": { useSpeechServers: () => ({ settings: state.loaded ? { version: 1, profiles: { asr: state.asr } } : null,
            state: state.servers, send: (...args: unknown[]) => sent.push(["speech", ...args]) }) },
        "../../../../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ catalog: state.catalog,
            state: { observation_id: state.observation, jobs: state.jobs, downloaded: state.downloaded },
            send: (endpoint: string, data?: { id?: string }) => {
                sent.push(data === undefined ? [endpoint] : [endpoint, data]);
                const job = endpoint === "/run/check_model_download" ? state.accepts.shift() : undefined;
                const reply: IpcReply | null = job ? { ok: true, endpoint, status: 200, result: { observation_id: "10", jobs: { [String(data?.id)]: { job_id: job, phase: "verifying" } } } }
                    : endpoint === "/run/check_model_download" ? state.checkReply : { ok: true, endpoint, status: 200, result: null };
                return Promise.resolve(reply);
            } }) },
        "../../../../../../logics/transcription/listeningModel": await import("../../../../../../logics/transcription/listeningModel.ts"),
        "../../../../../../logics/voice/modelCatalog": { familyLabel: (entry: { speech?: { label?: string } }) => entry.speech?.label },
        "../advanced_settings/VoiceSettings.css.ts": { container: "container" },
        "../_components/form_row/FormRow": { FormRow: "form-row" },
    });
    context.onTestFinished(() => runtime.unmount());
    const draw = () => runtime.render(SourceModels);
    const select = (tree: TreeNode | null, label: string) => findIn(tree, node => node.type === "select" && node.props["aria-label"] === label);
    const options = (node: TreeNode) => nodesIn(node).filter(child => child.type === "option").map(child => [child.props.value, child.props.children]);
    return { state, sent, engines, draw, select, options };
}

const MIC = "source_models.mic", LISTENING = "realtime.listening_model";

test("the two models sit side by side on the bundled server, each with the models on the PC", async context => {
    const s = await fixture(context);
    const tree = s.draw();
    assert.equal(tree?.props["data-setting-id"], "source_models", "where the settings search leads (N-13)");
    const mic = s.select(tree, MIC), listening = s.select(tree, LISTENING);
    assert.deepEqual([mic.props.value, s.options(mic)], ["reazon", [["reazon", "reazon name"], ["qwen", "qwen name"]]]);
    assert.deepEqual([listening.props.value, s.options(listening)],
        ["", [["", `realtime.listening_same_named {"model":"reazon"}`], ["qwen", "qwen name"]]], "one model for both at first");
    // Each row is where the search and the dialogs lead.
    assert.ok(find(tree, node => node.props?.["data-setting-id"] === "source_model_mic"));
    assert.ok(find(tree, node => node.props?.["data-setting-id"] === "source_model_speaker"));
    // A server of one's own serves its own model: nothing to choose here.
    s.state.server = "external";
    assert.equal(s.draw(), null);
});

test("on the bundled server the page asks for the models on the PC, and for the catalog only when it has none", async context => {
    const s = await fixture(context);
    s.state.server = "external";
    s.draw();
    assert.deepEqual(s.sent, [], "a server of one's own: nothing to ask");
    s.state.server = "bundled";
    s.draw(); s.draw();
    assert.deepEqual(s.sent, [["/get/data/model_download_state"]], "the catalog is there already, and nothing is asked twice");
    const bare = await fixture(context);
    bare.state.catalog = null;
    bare.draw();
    assert.deepEqual(bare.sent, [["/get/data/model_download_catalog"], ["/get/data/model_download_state"]]);
});

test("nothing is drawn before the speech servers' settings come, and a model set in them when they come selects no engine", async context => {
    const s = await fixture(context);
    s.state.loaded = false;
    assert.equal(s.draw(), null);
    s.state.loaded = true;
    s.draw(); s.draw();
    assert.deepEqual(s.engines, []);
    assert.equal(s.select(s.draw(), MIC).props.value, "reazon");
});

test("with no recognition model on the PC, each list offers its fixed choice and the help says where models come from", async context => {
    const s = await fixture(context);
    const help = (tree: TreeNode | null) => findIn(tree, node => node.type === "form-row" && node.props.label === MIC).props.description;
    assert.equal(help(s.draw()), "source_models.help");
    s.state.downloaded = { vad: { model: "/m/vad.gguf" } };
    s.state.asr = { ...s.state.asr, model: "" };
    const tree = s.draw();
    assert.deepEqual(s.options(s.select(tree, MIC)), [["", "source_models.unset"]]);
    assert.deepEqual(s.options(s.select(tree, LISTENING)), [["", "realtime.listening_same"]]);
    assert.equal(help(tree), "source_models.help\nsource_models.none_on_pc");
});

test("a file of one's own is named so, and no model set says so", async context => {
    const s = await fixture(context);
    s.state.asr = { ...s.state.asr, model: "/own/mine.gguf", listening_model: "/own/theirs.gguf" };
    let tree = s.draw();
    assert.deepEqual(s.options(s.select(tree, MIC))[0], ["/own/mine.gguf", "realtime.listening_own_file"]);
    assert.equal(s.select(tree, LISTENING).props.value, "/own/theirs.gguf");
    s.state.asr = { ...s.state.asr, model: "", listening_model: "" };
    tree = s.draw();
    assert.deepEqual([s.select(tree, MIC).props.value, s.options(s.select(tree, MIC))[0]], ["", ["", "source_models.unset"]]);
});

// #1676: until the catalog and the models on the PC have come, a model on the PC cannot be told from
// a file of one's own. The lists do not call it one, and the help says the catalog is being read,
// not that no model is on the PC.
test("while the catalog or the models on the PC are read, a model set is not called a file of one's own", async context => {
    for (const reading of [{ catalog: null }, { downloaded: undefined }]) {
        const s = await fixture(context);
        Object.assign(s.state, reading);
        s.state.asr = { ...s.state.asr, listening_model: "/m/qwen.gguf" };
        const tree = s.draw();
        const mic = s.select(tree, MIC), listening = s.select(tree, LISTENING);
        assert.deepEqual([mic.props.value, s.options(mic)], ["/m/reazon.gguf", [["/m/reazon.gguf", "model_downloads.loading"]]], JSON.stringify(reading));
        assert.deepEqual([listening.props.value, s.options(listening)],
            ["/m/qwen.gguf", [["", "realtime.listening_same"], ["/m/qwen.gguf", "model_downloads.loading"]]], JSON.stringify(reading));
        assert.equal(findIn(tree, node => node.type === "form-row" && node.props.label === MIC).props.description,
            "source_models.help\nmodel_downloads.loading", JSON.stringify(reading));
    }
});

test("a choice is checked, then applied for its input alone", async context => {
    const s = await fixture(context);
    s.state.accepts = ["q1", "q2"];
    s.select(s.draw(), MIC).props.onChange({ target: { value: "qwen" } });
    assert.deepEqual(s.sent.at(-1), ["/run/check_model_download", { id: "qwen", catalog_version: "v7" }]);
    assert.equal(s.select(s.draw(), MIC).props.disabled, true, "waits for its check");
    await settled();
    s.state.jobs = { qwen: { job_id: "q1", phase: "ready" } };
    s.state.observation = "11";
    s.draw(); s.draw();
    assert.deepEqual(s.sent.at(-1), ["/run/apply_model_download", { id: "qwen", job_id: "q1", expected: { model: "/m/reazon.gguf" } }], "Mic input's: no source");
    s.select(s.draw(), LISTENING).props.onChange({ target: { value: "qwen" } });
    await settled();
    s.state.jobs = { qwen: { job_id: "q2", phase: "ready" } };
    s.draw(); s.draw();
    assert.deepEqual(s.sent.at(-1), ["/run/apply_model_download", { id: "qwen", job_id: "q2", expected: { model: "" }, source: "speaker" }]);
    // Back to one model for both: Listening's own model is taken away.
    s.state.asr = { ...s.state.asr, listening_model: "/m/qwen.gguf" };
    s.select(s.draw(), LISTENING).props.onChange({ target: { value: "" } });
    // Only the field it changes: the core keeps the others as saved (AR-07).
    assert.deepEqual(s.sent.at(-1), ["speech", "/set/data/speech_server_settings", { profiles: { asr: { listening_model: "" } } }]);
});

test("while an ASR server runs, the models wait and say why", async context => {
    const s = await fixture(context);
    for (const name of ["asr", "asr_listening"]) {
        s.state.servers = { [name]: { state: "ready" } };
        const tree = s.draw();
        assert.deepEqual([s.select(tree, MIC).props.disabled, s.select(tree, LISTENING).props.disabled], [true, true], name);
        const help = findIn(tree, node => node.type === "form-row" && node.props.label === MIC).props.description;
        assert.ok(String(help).split("\n").includes("source_models.running"), name);
    }
    s.state.servers = { asr: { state: "stopped" } };
    assert.equal(s.select(s.draw(), MIC).props.disabled, false);
});

test("a model that comes to be set selects speech.cpp when no engine is selected (★3)", async context => {
    const s = await fixture(context);
    s.state.asr = { ...s.state.asr, model: "" };
    s.draw();
    assert.deepEqual(s.engines, [], "nothing on opening the page");
    s.state.asr = { ...s.state.asr, model: "/m/qwen.gguf" };
    s.draw(); s.draw();
    assert.deepEqual(s.engines, ["SpeechCpp"]);
    // An engine chosen already is left as it is.
    const chosen = await fixture(context);
    chosen.state.engine = { state: "ok", data: "Groq_Whisper" };
    chosen.state.asr = { ...chosen.state.asr, model: "" };
    chosen.draw();
    chosen.state.asr = { ...chosen.state.asr, model: "/m/qwen.gguf" };
    chosen.draw();
    assert.deepEqual(chosen.engines, []);
    // A model set already when the page opens selects nothing.
    const set = await fixture(context);
    set.draw(); set.draw();
    assert.deepEqual(set.engines, []);
});

// The check's end is shared with the catalog's cards (listeningModel.ts sourceOutcome): a check that
// fails applies nothing and leaves the fields free again, where they waited for good before.
test("a check that fails applies nothing, and the fields can be chosen again", async context => {
    const s = await fixture(context);
    s.state.accepts = ["q1"];
    s.select(s.draw(), MIC).props.onChange({ target: { value: "qwen" } });
    assert.equal(s.select(s.draw(), MIC).props.disabled, true, "waits for its check");
    await settled();
    s.state.jobs = { qwen: { job_id: "q1", phase: "failed" } };
    s.draw(); s.draw();
    assert.deepEqual(s.sent.map(([endpoint]) => endpoint).filter(endpoint => String(endpoint).startsWith("/run/")),
        ["/run/check_model_download"], "nothing applied");
    assert.equal(s.select(s.draw(), MIC).props.disabled, false);
});

// #1820: the field follows the job the core accepted for its check, as the recognition fix's wait
// does (#517, PR #1806), and no other.
test("a check of the model asked for elsewhere is not applied for the field's", async context => {
    const s = await fixture(context);
    s.state.accepts = ["mine"];
    // A check of the same model from the catalog's card, before this one: ready, and not applied by the field.
    s.state.jobs = { qwen: { job_id: "elsewhere", phase: "ready" } };
    s.state.observation = "9";
    s.select(s.draw(), MIC).props.onChange({ target: { value: "qwen" } });
    s.draw(); s.draw();
    await settled();
    s.draw(); s.draw();
    assert.deepEqual(s.sent.filter(([endpoint]) => endpoint === "/run/apply_model_download"), [], "not before its answer, nor after it");
    assert.equal(s.select(s.draw(), MIC).props.disabled, true, "still waits for its own check");
    s.state.jobs = { qwen: { job_id: "mine", phase: "ready" } };
    s.state.observation = "11";
    s.draw(); s.draw();
    assert.deepEqual(s.sent.at(-1), ["/run/apply_model_download", { id: "qwen", job_id: "mine", expected: { model: "/m/reazon.gguf" } }]);
});

test("a check that made no job, or whose answer never came, applies nothing and frees the fields", async context => {
    const refused: IpcReply = { ok: false, reason: "refused", endpoint: "/run/check_model_download", status: 409, result: { error_code: "download_busy" } };
    for (const reply of [refused, null, { ok: false, reason: "unconfirmed" } as const]) {
        const s = await fixture(context);
        s.state.checkReply = reply;
        // Another check of the model runs, asked for elsewhere.
        s.state.jobs = { qwen: { job_id: "elsewhere", phase: "verifying" } };
        s.select(s.draw(), MIC).props.onChange({ target: { value: "qwen" } });
        await settled();
        s.draw();
        assert.equal(s.select(s.draw(), MIC).props.disabled, false, JSON.stringify(reply));
        s.state.jobs = { qwen: { job_id: "elsewhere", phase: "ready" } };
        s.draw(); s.draw();
        assert.deepEqual(s.sent.filter(([endpoint]) => endpoint === "/run/apply_model_download"), [], JSON.stringify(reply));
    }
});

// #1514: the model the setup recommends for each input is marked in its list, and the row says under
// its label whether its input uses it, with why as the mark's reason. With both inputs in a Japanese
// screen, speech.cpp's model for Japanese for Mic input, and Listening's own one that tells the
// language; with Mic input alone, that one for Mic input and nothing for Listening.
test("each input's list marks the model the setup recommends, and its row says whether it is the one set", async context => {
    const profiled = (id: string, recommended: string[], detects: boolean) => ({ ...row(id), name: `${id} name`,
        speech: { name: id, label: id, type: "q8_0", default: true, languages: ["ja", "en"], detects },
        profile: { recommended_for: recommended, languages: ["ja", "en"] } });
    const recommending = { catalog_version: "v7", models: [profiled("reazon", ["ja"], false), profiled("qwen", ["en"], true), { id: "vad", target: "vad", name: "vad" }] };
    const s = await fixture(context, { catalog: recommending, language: "ja" });
    let tree = s.draw();
    assert.deepEqual(s.options(s.select(tree, MIC)), [["reazon", `recommended.option {"name":"reazon name"}`], ["qwen", "qwen name"]]);
    assert.deepEqual(s.options(s.select(tree, LISTENING)).at(-1), ["qwen", `recommended.option {"name":"qwen name"}`]);
    const status = (label: string) => findIn(tree, node => node.type === "form-row" && node.props.label === label).props.status;
    assert.deepEqual([status(MIC).type, status(MIC).props], ["recommended-status",
        { reason: { kind: "language", language: "ja", screen: true }, name: "reazon name", current: true }]);
    assert.deepEqual(status(LISTENING).props, { reason: { kind: "detects", count: 2 }, name: "qwen name", current: false }, "Listening shares Mic input's");
    s.state.asr = { ...s.state.asr, listening_model: "/m/qwen.gguf" };
    tree = s.draw();
    assert.equal(status(LISTENING).props.current, true, "Listening's own is the one recommended");
    // One input alone (Listening, with Silent): the model that tells the language, and no
    // recommendation for Listening's own.
    const alone = await fixture(context, { catalog: recommending, language: "ja", presets: ["nonverbal"] });
    tree = alone.draw();
    assert.deepEqual([status(MIC).props.name, status(MIC).props.current, status(LISTENING)], ["qwen name", false, null]);
    // A catalog without recommendations marks nothing.
    tree = (await fixture(context)).draw();
    assert.deepEqual([status(MIC), status(LISTENING)], [null, null]);
});
