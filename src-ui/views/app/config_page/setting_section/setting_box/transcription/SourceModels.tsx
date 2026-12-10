import { useEffect, useRef, useState } from "react";
import { useI18n } from "@useI18n";
import { useTranscription, useUsagePresets } from "@logics_configs";
import { useRealtimeASR } from "../../../../../../logics/transcription/useRealtimeASR";
import { useSpeechServers } from "../../../../../../logics/voice/useSpeechServers";
import { useModelDownloads } from "../../../../../../logics/voice/useModelDownloads";
import { SAME, answerAsk, listeningChoice, recognitionServerRuns, sourceOutcome } from "../../../../../../logics/transcription/listeningModel";
import type { SourceAsk } from "../../../../../../logics/transcription/listeningModel";
import type { CaptionSource } from "../../../../../../logics/transcription/realtimeCaptionState";
import { familyLabel } from "../../../../../../logics/voice/modelCatalog";
import { listeningRecommendation, recognitionRecommendation } from "../../../../../../logics/voice/recommendedModels";
import * as styles from "../advanced_settings/VoiceSettings.css.ts";
import { FormRow } from "../_components/form_row/FormRow";
import { RecommendedStatus } from "../_components/recommended/Recommended";

// No recognition model set for Mic input.
const UNSET = "";
const ENGINE = "SpeechCpp";

// Which recognition model each input uses on the bundled server (#1308 ★1, decided on 2026-11-28):
// Mic input's and Listening's side by side in the speech.cpp part, each chosen among the recognition
// models on the PC. The catalog under 「モデルとサーバー」 downloads them, shows which input uses each,
// and chooses one for an input from its card with the same check and apply as here. A choice is
// checked (#1263) and applied for its input alone (#1242): Listening's own model never changes Mic
// input's. Only the check asked for here is applied: the wait follows the job the core accepted for
// it, and no other (#1820).
//
// Taking a recognition model here selects speech.cpp as the engine when none is selected yet (#1308
// ★3), as the first-run setup does: the main screen then stops saying speech recognition is not
// ready while the switches already use it.
//
// The model the setup recommends for each input is marked in its list, and each row says under its
// label whether its model is that one (#1514): Mic input's for the screen's language and the uses
// chosen, Listening's own when Mic input's cannot tell the language (recommendedModels.ts).
export const SourceModels = () => {
    const { t, i18n } = useI18n();
    const { currentUsagePresets } = useUsagePresets();
    const { settings: realtime } = useRealtimeASR();
    const { settings: speech, state: servers, send: sendSpeech } = useSpeechServers();
    const { catalog, state: downloads, hardware, send: sendDownload } = useModelDownloads();
    const { currentSelectedTranscriptionEngine, setSelectedTranscriptionEngine } = useTranscription();
    const bundled = realtime?.server === "bundled";
    const asr = speech?.profiles?.asr;
    const choice = listeningChoice(catalog, downloads.downloaded, asr);
    // The catalog and which of its models are on the PC, once both have come (#1676). Until then a
    // model on the PC cannot be told from a file of one's own, and none is known to be on the PC.
    const known = !!catalog && !!downloads.downloaded;
    const [asked, setAsked] = useState<SourceAsk | null>(null);
    // The check's end: its apply once it is ready, or nothing once it failed or was stopped (the
    // catalog's card says why), so the fields do not wait for good.
    const outcome = sourceOutcome(asked, downloads, { mic: asr?.model ?? "", speaker: choice.path });
    useEffect(() => {
        if (!outcome) return;
        setAsked(null);
        if (outcome !== "ended") void sendDownload("/run/apply_model_download", outcome);
    }, [outcome === "ended" ? "ended" : outcome?.job_id]);
    useEffect(() => {
        if (!bundled) return;
        if (!catalog) void sendDownload("/get/data/model_download_catalog");
        void sendDownload("/get/data/model_download_state");
    }, [bundled]);
    // A recognition model that comes to be set, from here or from the catalog's download.
    const set = !!(asr?.model?.trim() || asr?.listening_model?.trim());
    const wasSet = useRef<boolean | null>(null);
    useEffect(() => {
        if (!asr) return;
        const before = wasSet.current;
        wasSet.current = set;
        if (before === false && set && currentSelectedTranscriptionEngine.state === "ok" && !currentSelectedTranscriptionEngine.data) {
            void setSelectedTranscriptionEngine(ENGINE);
        }
    }, [set, !!asr]);
    // `asr` is this profile: once it is there, so are the servers' settings it is in.
    if (!bundled || !speech?.profiles?.asr) return null;
    const profile = speech.profiles.asr;
    // Mic input's server, and Listening's own while it runs (#1290), which the state also lists.
    const running = recognitionServerRuns(servers);
    const busy = running || !!asked;
    const choose = (source: CaptionSource, value: string) => {
        if (source === "speaker" && value === SAME) {
            // Only the field it changes: the core keeps the other saved settings (AR-07).
            void sendSpeech("/set/data/speech_server_settings", { profiles: { asr: { listening_model: "" } } });
            return;
        }
        if (!catalog || !choice.choices.some(row => row.id === value)) return;
        const ask = { id: value, job: null, source };
        setAsked(ask);
        void sendDownload("/run/check_model_download", { id: value, catalog_version: catalog.catalog_version })
            .then(reply => setAsked(answerAsk(ask, reply)));
    };
    const micValue = choice.mic?.id ?? (profile.model.trim() ? profile.model : UNSET);
    const listeningValue = choice.apart ? choice.current?.id ?? choice.path : SAME;
    // The models recommended, marked in the lists and said under the labels. Listening that shares
    // Mic input's model uses the recommended one when Mic input's is it.
    // The strongest this PC runs (#517), as the setup and the catalog recommend: on the engine's device.
    const pc = { hardware, deviceMode: profile.device };
    const micRecommended = recognitionRecommendation(catalog, i18n?.language, currentUsagePresets?.data, pc);
    const listeningRecommended = listeningRecommendation(catalog, i18n?.language, currentUsagePresets?.data, pc);
    const named = (id: string) => catalog?.models.find(row => row.id === id)?.name ?? id;
    const option = (recommended: string | undefined) => (row: { id: string; name: string }) => <option key={row.id} value={row.id}>
        {row.id === recommended ? t("recommended.option", { name: row.name }) : row.name}</option>;
    // What the two fields are, and where more models come from (or that the catalog is still read);
    // while a server runs, why they wait.
    const help = [t("source_models.help"), known ? !choice.choices.length && t("source_models.none_on_pc") : t("model_downloads.loading"),
        running && t("source_models.running")].filter(Boolean).join("\n");
    // The model set that is not one of the catalog's on the PC: a file of one's own, once that is known.
    const unlisted = () => known ? t("realtime.listening_own_file") : t("model_downloads.loading");
    return <section data-setting-id="source_models" data-settings-group className={styles.container} aria-label={t("source_models.title")}>
        <div data-setting-id="source_model_mic">
            <FormRow label={t("source_models.mic")} description={help} status={micRecommended &&
                <RecommendedStatus reason={micRecommended.reason} name={named(micRecommended.id)} current={choice.mic?.id === micRecommended.id} />}>
                <select aria-label={t("source_models.mic")} value={micValue} disabled={busy} onChange={event => choose("mic", event.target.value)}>
                    {!profile.model.trim() && <option value={UNSET}>{t("source_models.unset")}</option>}
                    {profile.model.trim() && !choice.mic && <option value={profile.model}>{unlisted()}</option>}
                    {choice.choices.map(option(micRecommended?.id))}
                </select>
            </FormRow>
        </div>
        <div data-setting-id="source_model_speaker">
            <FormRow label={t("realtime.listening_model")} description={t("realtime.listening_model_help")} status={listeningRecommended &&
                <RecommendedStatus reason={listeningRecommended.reason} name={named(listeningRecommended.id)} current={(choice.apart ? listeningValue : choice.mic?.id) === listeningRecommended.id} />}>
                <select aria-label={t("realtime.listening_model")} value={listeningValue} disabled={busy} onChange={event => choose("speaker", event.target.value)}>
                    <option value={SAME}>{choice.mic ? t("realtime.listening_same_named", { model: familyLabel(choice.mic) }) : t("realtime.listening_same")}</option>
                    {choice.apart && !choice.current && <option value={choice.path}>{unlisted()}</option>}
                    {choice.choices.filter(row => row.id !== choice.mic?.id || choice.apart).map(option(listeningRecommended?.id))}
                </select>
            </FormRow>
        </div>
    </section>;
};
