import assert from "node:assert/strict";
import { test } from "vitest";
import type { TestContext } from "vitest";
import { findIn, hooks, loadModule } from "../../../../../../logics/test/hookHarness.ts";

// Decided on 2026-12-04 (PR #1800): the proxy conversation hears through Listening's recognition, so
// its section says whether Listening's model is the one recommended for it, with the badge and why,
// and leads to that model's row. It sends nothing and changes no setting.

const asr = (id: string, talkAi: string[] = [], type = "q8_0") => ({ id, target: "asr", name: `${id} name`, total_bytes: 1,
    profile: { summary: id, languages: ["ja"], recommended_for: [], talk_ai: talkAi, memory_bytes: null, memory_measured_on: null, tier: null, cpu: "", gpu: "" },
    speech: { name: id, label: id, type, default: type === "q8_0", languages: ["ja"], detects: false } });
const catalog = { catalog_version: "v1", models: [asr("parakeet"), asr("dialogue", ["ja"]), asr("qwen")] };
const downloaded = { parakeet: { model: "/m/parakeet.gguf" }, dialogue: { model: "/m/dialogue.gguf" }, qwen: { model: "/m/qwen.gguf" } };

async function fixture(context: TestContext) {
    const runtime = hooks(), sent: unknown[][] = [];
    const state = {
        language: "ja",
        server: "bundled",
        catalog: catalog as typeof catalog | null,
        asr: { model: "/m/parakeet.gguf", listening_model: "", vad_model: "" } as Record<string, string>,
    };
    const { TalkAiProxyListening } = await loadModule<typeof import("./TalkAiProxyListening.tsx")>(new URL("./TalkAiProxyListening.tsx", import.meta.url), runtime, {
        "@useI18n": { useI18n: () => ({ t: (key: string) => key, i18n: { language: state.language } }) },
        "../../../../../../logics/transcription/useRealtimeASR": { useRealtimeASR: () => ({ settings: { server: state.server } }) },
        "../../../../../../logics/voice/useSpeechServers": { useSpeechServers: () => ({ settings: { version: 1, profiles: { asr: state.asr } },
            send: (...args: unknown[]) => sent.push(["speech", ...args]) }) },
        "../../../../../../logics/voice/useModelDownloads": { useModelDownloads: () => ({ catalog: state.catalog, state: { jobs: {}, downloaded },
            send: (...args: unknown[]) => sent.push(args) }) },
        "../../../../../../logics/transcription/listeningModel": await import("../../../../../../logics/transcription/listeningModel.ts"),
        "../../../../../../logics/voice/recommendedModels": await import("../../../../../../logics/voice/recommendedModels.ts"),
        "../_components/form_row/FormRow": { FormRow: "form-row" },
        "../_components/page_pointer/PagePointer": { PageLinkButton: "page-link" },
        "../_components/recommended/Recommended": { RecommendedStatus: "recommended-status" },
        "./TalkAi.css.ts": { group: "group" },
    });
    context.onTestFinished(() => runtime.unmount());
    const draw = () => runtime.render(TalkAiProxyListening);
    const status = () => {
        const row = findIn(draw(), node => node.type === "form-row");
        return findIn(row?.props.status, node => node.type === "recommended-status")?.props;
    };
    return { state, sent, draw, status };
}

test("the row names the model recommended for the proxy, says whether Listening uses it, and leads to Listening's model", async context => {
    const s = await fixture(context);
    const tree = s.draw();
    assert.deepEqual([tree?.props["data-setting-id"], tree?.props["data-settings-group"]], ["talk_ai_proxy_listening", true]);
    const row = findIn(tree, node => node.type === "form-row");
    assert.deepEqual([row.props.label, row.props.description], ["talk_ai.proxy.listening_model.label", "talk_ai.proxy.listening_model.desc"]);
    const link = findIn(tree, node => node.type === "page-link");
    assert.deepEqual([link.props.tab, link.props.action, link.props.target], ["transcription", "talk_ai.proxy.listening_model.action", "source_model_speaker"]);
    // Listening shares Mic input's model, another one: the status names the recommended model.
    assert.deepEqual(s.status(), { reason: { kind: "talk_ai" }, name: "dialogue name", current: false });
    // Listening's own model is the recommended one; then Mic input's being it counts while Listening shares it.
    s.state.asr = { model: "/m/parakeet.gguf", listening_model: "/m/dialogue.gguf", vad_model: "" };
    assert.equal(s.status()?.current, true);
    s.state.asr = { model: "/m/dialogue.gguf", listening_model: "", vad_model: "" };
    assert.equal(s.status()?.current, true, "Listening shares Mic input's model");
    s.state.asr = { model: "/m/dialogue.gguf", listening_model: "/m/qwen.gguf", vad_model: "" };
    assert.equal(s.status()?.current, false, "Listening has a model of its own");
    assert.deepEqual(s.sent, [], "it only reads");
});

test("no row for a language without a recommendation, for a server of one's own, or before the catalog", async context => {
    const s = await fixture(context);
    s.state.language = "en";
    assert.equal(s.draw(), null);
    s.state.language = "ja";
    s.state.server = "external";
    assert.equal(s.draw(), null, "the server's models are its own");
    s.state.server = "bundled";
    s.state.catalog = null;
    assert.equal(s.draw(), null);
});
