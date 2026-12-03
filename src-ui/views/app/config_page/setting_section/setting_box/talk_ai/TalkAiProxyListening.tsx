import { useI18n } from "@useI18n";
import { useRealtimeASR } from "../../../../../../logics/transcription/useRealtimeASR";
import { useSpeechServers } from "../../../../../../logics/voice/useSpeechServers";
import { useModelDownloads } from "../../../../../../logics/voice/useModelDownloads";
import { listeningChoice, listeningRow } from "../../../../../../logics/transcription/listeningModel";
import { talkAiRecognitionRecommendation } from "../../../../../../logics/voice/recommendedModels";
import { FormRow } from "../_components/form_row/FormRow";
import { PageLinkButton } from "../_components/page_pointer/PagePointer";
import { RecommendedStatus } from "../_components/recommended/Recommended";
import * as styles from "./TalkAi.css.ts";

// The recognition model the app recommends for the proxy conversation (decided on 2026-12-04, PR
// #1800). The proxy hears the people around the user through Listening's recognition, so the row
// says, as the speech recognition page's rows do (#1514), whether Listening's model is the one
// recommended for the screen's language, and points to that page, where it is chosen. It changes
// nothing by itself. No row for a language the catalog recommends none for, nor while the
// recognition runs on a server of one's own, whose models are the server's.
export const TalkAiProxyListening = () => {
    const { t, i18n } = useI18n();
    const { settings: realtime } = useRealtimeASR();
    const { settings: speech } = useSpeechServers();
    const { catalog, state: downloads } = useModelDownloads();
    const recommended = talkAiRecognitionRecommendation(catalog, i18n?.language);
    if (!recommended || realtime?.server !== "bundled") return null;
    // The catalog's entry of the model Listening uses: its own, or Mic input's when it shares it.
    const listening = listeningRow(listeningChoice(catalog, downloads.downloaded, speech?.profiles?.asr));
    const name = catalog?.models.find(row => row.id === recommended.id)?.name ?? recommended.id;
    return <div data-setting-id="talk_ai_proxy_listening" data-settings-group className={styles.group}>
        <FormRow label={t("talk_ai.proxy.listening_model.label")} description={t("talk_ai.proxy.listening_model.desc")}
            status={<RecommendedStatus reason={recommended.reason} name={name} current={listening?.id === recommended.id} />}>
            <PageLinkButton tab="transcription" action={t("talk_ai.proxy.listening_model.action")} target="source_model_speaker" />
        </FormRow>
    </div>;
};
