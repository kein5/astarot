import { useEffect, useState } from "react";
import type { MouseEvent } from "react";
import { useI18n } from "@useI18n";
import { isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useVoice } from "../../../../../../logics/voice/useVoice";
import { useModelDownloads } from "../../../../../../logics/voice/useModelDownloads";
import { archivedOn, USE_RESTRICTIONS } from "../../../../../../logics/voice/modelRestrictions";
import { useVcRuntimes } from "../../../../../../logics/voice/useVcRuntimes";
import type { EngineVoices, VoiceSettings } from "../../../../../../logics/voice/useVoice";
import type { VcRuntimeCatalog } from "../../../../../../logics/voice/useVcRuntimes";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { FormRow } from "../_components/form_row/FormRow";
import { Description } from "../_components/description/Description";
import { VcRuntimeSetup } from "../advanced_settings/VcRuntimeSetup";
import { ModelDownloads } from "../advanced_settings/ModelDownloads";
import { Button, Select, SelectOptGroup, SelectOption } from "astarot-segal";
import type { TtsDraftSetter } from "./TtsEngine";

// In-app VOICEVOX (ADR-019): VOICEVOX CORE in ASTAROT's own worker, with a runtime and voice packs
// the user downloads after consent. The voice part sits with the choice of the engine; the setup
// part (the runtime and the voice packs) with the other models of this PC.

// The engine's value in the settings (native/tts/src/settings.rs, VOICEVOX_CORE).
export const VOICEVOX_CORE = "voicevox_core";
// The target of the voice packs in the model catalog (native/model-catalog/src/voicevox.rs).
export const VOICEVOX_TARGET = "voicevox";
// The runtime of in-app VOICEVOX in the runtime setup (native/voice-conversion/src/runtime.rs).
export const VOICEVOX_RUNTIME = "voicevox";

// Whether this package offers in-app VOICEVOX. The core offers its runtime only where the worker
// ships, so a package without the worker, such as the Microsoft Store version until its handling
// is decided, leaves in-app VOICEVOX out and offers only the engines the user installs (decision
// ★5 (a) of 2026-11-29).
export const offersInAppVoicevox = (catalog: VcRuntimeCatalog | null) => !!catalog?.runtimes?.some(entry => entry.id === VOICEVOX_RUNTIME);

// The same, with the runtime catalog asked of the core while the page has none. Until the core
// answers, in-app VOICEVOX is not offered.
export const useInAppVoicevoxOffered = () => {
    const { catalog, send } = useVcRuntimes();
    useEffect(() => { if (!catalog) void send("/get/data/vc_runtime_catalog"); }, [catalog, send]);
    return offersInAppVoicevox(catalog);
};
// The catalog restriction of a character whose terms forbid voice conversion.
export const NO_VOICE_CONVERSION = "no_voice_conversion";
// Characters whose own terms add conditions the voice choice says (decision ★2 (a) of 2026-11-29):
// Amehare Hau has no entry in VOICEVOX's TERMS.txt, and her own terms forbid R18 use and audio
// VOICEVOX did not generate directly. 後鬼's terms forbid voicing another character with the voice,
// and もち子さん's using it as another character's voice without the credit, clauses TERMS.txt does
// not have (decision ★4 (b) of PR #1778, 2026-12-03). ナースロボ＿タイプＴ's and 里石ユカ's own terms
// have clauses of the same kind (Issue #1747). Keyed by VOICEVOX's speaker_uuid.
export const CONDITIONS: Readonly<Record<string, string>> = {
    "3474ee95-c274-47f9-aa1a-8322163d96f1": "amehare_hau",
    "0f56c2f2-644c-49c9-8989-94e11f7129d0": "goki",
    "9f3ee141-26ad-437e-97bd-d22298d02ad2": "mochiko",
    "882a636f-3bac-431a-966d-c5e6bba9f949": "nurse_robo",
    "cc7baa71-6c74-4399-803b-b60576176a08": "satoishi_yuka",
};

// One voice of the downloaded voice packs, as /get/data/tts_engine_voices lists it for in-app VOICEVOX.
export interface InAppVoice {
    readonly id: string;
    readonly speaker: string;
    readonly style: string;
    readonly speaker_uuid?: string;
    readonly credit?: string;
    readonly terms?: string;
    readonly restrictions?: readonly string[];
}

// The worker's state in the answer: stopped, starting, ready (with where and how it reads) or failed.
interface WorkerState {
    readonly state?: string;
    readonly gpu?: boolean | null;
    readonly synthesis?: string | null;
    readonly speed?: number | null;
    readonly error_code?: string | null;
}

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null;
const text = (value: unknown) => typeof value === "string" ? value : undefined;

// The voices of an answer, with what the voice choice reads of each.
export const inAppVoices = (answer: EngineVoices | null): InAppVoice[] => (answer?.voices ?? []).map(voice => {
    const row: Record<string, unknown> = isRecord(voice) ? voice : {};
    const restrictions = Array.isArray(row.restrictions) ? row.restrictions.filter((kind): kind is string => typeof kind === "string") : [];
    return { id: voice.id, speaker: voice.speaker, style: voice.style, speaker_uuid: text(row.speaker_uuid), credit: text(row.credit), terms: text(row.terms), restrictions };
});

// What the readout says: the state of the answer and of the worker, as one translation key and its values.
export const inAppReadout = (answer: EngineVoices | null): { key: string; values?: Record<string, string>; tone: "active" | "warning" | "neutral" | "failed" } => {
    if (!answer || answer.pending) return { key: "voice_ui.voicevox.checking", tone: "neutral" };
    const code = text(answer.error_code);
    if (code) return { key: code.startsWith("voicevox_") && code.endsWith("_missing") ? `voice_ui.voicevox.${code}` : `voice_ui.errors.${code}`, tone: "warning" };
    const worker: WorkerState = isRecord(answer.voicevox) ? answer.voicevox : {};
    if (worker.state === "starting") return { key: "voice_ui.voicevox.starting", tone: "neutral" };
    if (worker.state === "failed" && worker.error_code) return { key: `voice_ui.errors.${worker.error_code}`, tone: "failed" };
    if (worker.state === "ready" && worker.synthesis) {
        const how = `${worker.synthesis === "whole" ? "whole" : "parts"}_${worker.gpu ? "gpu" : "cpu"}`;
        return { key: `voice_ui.voicevox.${how}`, values: { speed: String(worker.speed ?? "") }, tone: worker.synthesis === "whole" ? "warning" : "active" };
    }
    return { key: "voice_ui.voicevox.ready", values: { version: text(answer.version) ?? "" }, tone: "active" };
};

export interface InAppVoicevoxVoiceProps {
    draft: VoiceSettings;
    setDraft: TtsDraftSetter;
}

// The voice part: where it reads, the voice, and what its terms ask (the credit, the VRChat hint,
// the conditions, the uses its terms limit and the voice changer). Checking asks the core for the voices of the downloaded
// packs; nothing is started.
export const InAppVoicevoxVoice = ({ draft, setDraft }: InAppVoicevoxVoiceProps) => {
    const { t } = useI18n();
    const { engineVoices, send } = useVoice();
    const [linkError, setLinkError] = useState<string | null>(null);
    const check = () => send("/get/data/tts_engine_voices", { engine: VOICEVOX_CORE, url: "" });
    // biome-ignore lint/correctness/useExhaustiveDependencies: checked once when the part appears; the button checks again.
    useEffect(() => { void check(); }, []);
    const answer = engineVoices?.engine === VOICEVOX_CORE ? engineVoices : null;
    const voices = inAppVoices(answer);
    const speakers = [...new Set(voices.map(voice => voice.speaker))];
    const chosen = voices.find(voice => voice.id === draft.engine_voice_id);
    const readout = inAppReadout(answer);
    // The GPU route is DirectML, on Windows only; the core says whether this PC has it.
    const gpuRoute = answer?.gpu_route === true;
    const forbidsConversion = !!chosen?.restrictions?.includes(NO_VOICE_CONVERSION);
    const condition = chosen?.speaker_uuid ? CONDITIONS[chosen.speaker_uuid] : undefined;
    // What the character's terms limit, as its pack's review said it (Issue #1747).
    const limits = (chosen?.restrictions ?? []).filter(kind => (USE_RESTRICTIONS as readonly string[]).includes(kind));
    const open = async (event: MouseEvent<HTMLAnchorElement>, link: string) => {
        if (!isTauri()) return;
        event.preventDefault();
        try { await openUrl(link); setLinkError(null); }
        catch { setLinkError(link); }
    };
    return <>
        <EnvReadout tone={readout.tone} progress={readout.key === "voice_ui.voicevox.checking" || readout.key === "voice_ui.voicevox.starting" ? "working" : undefined}>
            <p>{t(readout.key, readout.values)}</p>
        </EnvReadout>
        <div><Button disabled={!!answer?.pending} onClick={() => void check()}>{t("voice_ui.voicevox.recheck")}</Button></div>
        {gpuRoute ? <FormRow label={t("voice_ui.voicevox.device")} description={t("voice_ui.voicevox.device_hint")}>
            <Select aria-label={t("voice_ui.voicevox.device")} value={draft.voicevox_core_device || "gpu"}
                onChange={event => setDraft(current => ({ ...current, voicevox_core_device: event.target.value }))}>
                <SelectOption value="gpu">{t("voice_ui.voicevox.device_gpu")}</SelectOption>
                <SelectOption value="cpu">{t("voice_ui.voicevox.device_cpu")}</SelectOption>
            </Select>
        </FormRow> : answer && !answer.pending && <p>{t("voice_ui.voicevox.cpu_only")}</p>}
        <label>{t("voice_ui.engine.voice")}
            <Select aria-label={t("voice_ui.engine.voice")} value={draft.engine_voice_id || ""}
                onChange={event => {
                    const voice = voices.find(item => item.id === event.target.value);
                    setDraft(current => ({ ...current, engine_voice_id: voice?.id ?? "",
                        engine_voice_speaker: voice?.speaker ?? "", engine_voice_style: voice?.style ?? "" }));
                }}>
                <SelectOption value="">{t("voice_ui.engine.voice_unset")}</SelectOption>
                {/* The saved voice stays visible while its pack is not downloaded. */}
                {draft.engine_voice_id && !chosen && <SelectOption value={draft.engine_voice_id}>
                    {t("voice_ui.engine.voice_saved", { speaker: draft.engine_voice_speaker, style: draft.engine_voice_style })}</SelectOption>}
                {speakers.map(speaker => <SelectOptGroup key={speaker} label={speaker}>
                    {voices.filter(voice => voice.speaker === speaker).map(voice => <SelectOption key={voice.id} value={voice.id}>{voice.style}</SelectOption>)}
                </SelectOptGroup>)}
            </Select>
        </label>
        {/* The chosen character's credit and terms, right under the voice (ADR-019, Decision, item 6). */}
        {chosen?.credit && <div role="group" aria-label={t("voice_ui.voicevox.credit", { credit: chosen.credit })}>
            <p><strong>{t("voice_ui.voicevox.credit", { credit: chosen.credit })}</strong>
                {chosen.terms && <>{" · "}<a href={chosen.terms} target="_blank" rel="noreferrer" onClick={event => open(event, chosen.terms ?? "")}>
                    {archivedOn(chosen.terms) ? t("voice_ui.voicevox.terms_archived", { name: chosen.speaker, date: archivedOn(chosen.terms) ?? "" })
                        : t("voice_ui.voicevox.terms", { name: chosen.speaker })}</a></>}</p>
            {condition && <p role="note">{t(`voice_ui.voicevox.conditions.${condition}`)}</p>}
            {limits.map(kind => <p key={kind} role="note">{t(`model_downloads.restriction.${kind}.note`, { names: chosen.speaker })}</p>)}
            {forbidsConversion && <p role={draft.conversion === "on" ? "status" : undefined}>
                {t(draft.conversion === "on" ? "voice_ui.voicevox.no_conversion_active" : "voice_ui.voicevox.no_conversion")}</p>}
            <Description text={t("voice_ui.voicevox.credit_hint", { credit: chosen.credit })} />
        </div>}
        <Description text={t("voice_ui.voicevox.reading_terms")} />
        {linkError && <p role="alert">{t("model_downloads.link_error")} <code>{linkError}</code></p>}
    </>;
};

// The setup part: the runtime, then the voice packs. A downloaded pack holds no path in the
// settings: in-app VOICEVOX finds it by its catalog id, so every pack on this PC is ready to use.
export const InAppVoicevoxSetup = () => {
    const { t } = useI18n();
    const { catalog } = useModelDownloads();
    const usable = catalog?.models.filter(entry => entry.target === VOICEVOX_TARGET).map(entry => entry.id) ?? [];
    return <section aria-label={t("voice_ui.voicevox.title")} data-setting-id="voicevox_setup">
        <h3>{t("voice_ui.voicevox.title")}</h3>
        <Description text={t("voice_ui.voicevox.help")} />
        <VcRuntimeSetup engine={VOICEVOX_RUNTIME} />
        <ModelDownloads targets={[VOICEVOX_TARGET]} usable={usable} />
    </section>;
};
