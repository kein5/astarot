import { useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { generateLocalizedDocumentUrl } from "@ui_configs";
import { useI18n } from "@useI18n";
import { resolveErrorText } from "../../../logics/errors/errorText.ts";
import { useMainFunction } from "@logics_main";
import { useNotificationStatus } from "@logics_common";
import { useRecognitionFix } from "../../../logics/transcription/useRecognitionFix";
import { FILE_REASONS, damagedBody, damagedModels, detectingAsr, firstLanguage, languageSettingId, loadsDownload, retriesServer, stillLoads, withLanguage }
    from "../../../logics/transcription/recognitionFix";
import { followedJob } from "../../../logics/voice/acceptedJob.ts";
import type { RecognitionFix } from "../../../logics/transcription/recognitionFix";
import { useRealtimeASR } from "../../../logics/transcription/useRealtimeASR";
import { useSpeechServers } from "../../../logics/voice/useSpeechServers";
import { useModelDownloads } from "../../../logics/voice/useModelDownloads";
import { familyLabel } from "../../../logics/voice/modelCatalog";
import { useFirstRunSetup } from "../../../logics/setup/useFirstRunSetup";
import { useConsentDialog } from "../../../logics/common/useConsentDialog";
import { createLanguageNames } from "../../../logics/common/languageNames.ts";
import { useOpenSettings } from "../../../logics/common/useOpenSettings";
import { ModelDownloads } from "../config_page/setting_section/setting_box/advanced_settings/ModelDownloads";
import * as styles from "../config_page/setting_section/setting_box/advanced_settings/VoiceSettings.css.ts";
import * as dialogStyles from "../config_page/setting_section/setting_box/_components/app_dialog/AppDialog.css.ts";
import * as fixStyles from "./RecognitionFixController.css.ts";
import { Button, Dialog, DialogFooter, DialogHeader, DialogTitle } from "astarot-segal";

// Where Settings shows the speech.cpp models and servers (Transcription.tsx).
const MODELS_SETTING_ID = "speechcpp_section";
// The switch's name, in the dialog's title and in the notices of its wait.
const SWITCH_NAMES = { mic: "main_page.transcription_send", speaker: "main_page.transcription_receive" } as const;
// How often, and how far apart, a dialog for a model file the server could not use reads the
// downloads' state again while it has nothing to offer yet (#517).
export const FILE_STATE_READS = 10;
export const FILE_STATE_READ_MS = 1000;

// Turning Mic transcription or Listening on without what speech recognition needs used to end in a
// notice that named a settings page (#1225). This says what is missing where the user is and
// carries the actions that fix it (decided A on 2026-11-26):
// - the models: the first-run setup, which shows what it downloads and how large it is, and
//   downloads only after consent;
// - the language: one of the languages the model takes, chosen here, after which the switch is
//   turned on again; or, on the bundled server, a model that tells the language by itself, through
//   the catalog's own review (size, license, consent). Once it is downloaded it is applied as the
//   recognition model, which the bundled server gives the switches, and the switch is turned on.
// - the bundled server (#1308 N-14): its failure in the switch's words, with another try for a
//   server that was busy, slow or gone, and the server's settings for one whose model, device or
//   driver failed. A model file the server could not use that the catalog downloaded (#517) is
//   offered to download again, through the catalog's review; once it is back in place and applied,
//   the switch is turned on.
// A download started here is followed by the job the core accepted for it, and no other (#517,
// decision 5 of PR #1781, decided (a)): it is applied, and the switch turned on, only once that
// job is ready and applied.
// Either way, "Open the setting" leads to the exact setting instead.
export const RecognitionFixController = () => {
    const { t, i18n } = useI18n();
    const { request, setRequest, waiting, setWaiting, follow, apply, confirm } = useRecognitionFix();
    const { settings: realtime, send: sendRealtime } = useRealtimeASR();
    const { settings: speech, send: sendSpeech } = useSpeechServers();
    const { catalog, state: downloads, pending, send: sendDownload } = useModelDownloads();
    const { switches } = useMainFunction();
    const { showNotification_Success, showNotification_Warning, showNotification_Error } = useNotificationStatus();
    const { openSetup } = useFirstRunSetup();
    const openSettings = useOpenSettings();
    const { dialog, close } = useConsentDialog(!!request);
    const [language, setLanguage] = useState("");
    // The user guide's steps to install the app again, for a missing or broken bundle (#1314, M-3);
    // where the browser cannot be opened, the address is shown instead.
    const [linkFailed, setLinkFailed] = useState(false);
    // The language chosen here, until the saved settings come back with it.
    const chosen = useRef<{ fix: RecognitionFix; language: string } | null>(null);
    const turnOn = (fix: RecognitionFix) => switches[fix.source === "mic" ? "transcription_send" : "transcription_receive"].set(true);

    useEffect(() => () => { setRequest(null); }, [setRequest]);
    // A new refusal offers its own first language.
    useEffect(() => { if (request) { setLanguage(firstLanguage(request.languages, i18n.language)); setLinkFailed(false); } }, [request]);
    const offersModel = !!request && request.auto && realtime?.server === "bundled";
    // A model file the server could not use (#517): the catalog, and the download state, which the
    // core marked before it refused the switch.
    const fileFailed = !!request && request.kind === "server" && FILE_REASONS.includes(request.reason);
    useEffect(() => { if ((offersModel || fileFailed) && !catalog) void sendDownload("/get/data/model_download_catalog"); }, [offersModel, fileFailed, !!catalog]);
    useEffect(() => { if (fileFailed) void sendDownload("/get/data/model_download_state"); }, [request]);
    const asr = speech?.profiles?.asr;
    const damaged = request ? damagedModels(request, catalog, downloads.unreadable, asr, downloads.downloaded) : [];
    // That read is all the dialog has: the downloads' state is polled only while a download runs or
    // a request waits for its answer. On a real PC the offer came about a minute late once, after a
    // file was removed, though the core had listed it at once (#517): until something else read the
    // state, nothing brought it. So while the dialog has nothing to offer for such a failure, it reads
    // the state again every second for a while. A file of one's own is never listed: its setting is
    // the fix, and the reads stop.
    const offered = damaged.length > 0;
    useEffect(() => {
        if (!fileFailed || offered) return;
        let left = FILE_STATE_READS;
        const timer = setInterval(() => {
            if (left-- > 0) void sendDownload("/get/data/model_download_state");
            else clearInterval(timer);
        }, FILE_STATE_READ_MS);
        return () => clearInterval(timer);
    }, [request, fileFailed, offered, sendDownload]);

    // The language is saved: the switch is turned on again, as the user asked for it.
    useEffect(() => {
        const asked = chosen.current;
        if (!asked || realtime?.[asked.fix.source]?.language !== asked.language) return;
        chosen.current = null;
        turnOn(asked.fix);
    }, [realtime]);

    // The download of a model that tells the language: applied once it is verified, as the
    // first-run setup applies its downloads; the switch is turned on once that apply has gone
    // through. For Listening it is Listening's own model (#1242): Mic input keeps its model.
    // Only the job the core accepted for the start is this download (#517): another download of
    // the same model, started elsewhere, is neither applied nor taken for it.
    const savedFor = (source: RecognitionFix["source"] | undefined) => (source === "speaker" ? asr?.listening_model : asr?.model) ?? "";
    // The path the dialog's offer expects is its own input's: the wait of an earlier fix keeps its
    // own (waiting.expected), and may still be on while another fix is shown.
    const saved = savedFor(request?.source);
    const followed = followedJob(waiting?.model, waiting, downloads);
    const ours = followed === "gone" ? undefined : followed ?? undefined;
    const ready = ours?.phase === "ready" ? ours.job_id : null;
    // Sent once no other request of the downloads waits for its answer: the sender sends none then.
    // One it did not send all the same is sent again once none waits (useRecognitionFix.ts apply).
    const busy = !!pending?.length;
    useEffect(() => {
        if (!ready || !waiting || waiting.applying === ready || busy) return;
        const source = waiting.again ? waiting.source : waiting.fix.source === "speaker" ? "speaker" : undefined;
        apply(waiting, ready, () => sendDownload("/run/apply_model_download", { id: waiting.model, job_id: ready, expected: { model: waiting.expected },
            ...(source && { source }) }));
    }, [ready, busy, waiting]);
    // The job shows the dialog's own apply went through before its answer came: the wait keeps that,
    // as the answer would, whatever job of the model comes after.
    useEffect(() => {
        if (waiting && !waiting.applied && waiting.applying && ours?.phase === "applied" && ours.job_id === waiting.applying) confirm(waiting);
    }, [waiting, ours, confirm]);
    // Whether the model is there is decided once, when an apply of this job is known to have gone
    // through; nothing waits on the saved settings afterwards, so no later, separate choice of the
    // file turns a switch on. The dialog's own apply names the input, so its answer, or the job's
    // phase for the apply it sent (waiting.applied), says the input has the model: done, whatever job
    // of the model comes after. An apply the dialog did not send, seen in the job's phase, may have
    // named no input (the catalog page's writes Mic input's field): a model that tells the language is
    // done then only when the field the switch's server loads holds the job's file already, and the
    // fix ends otherwise. A model downloaded again keeps its path (#517), so its apply is enough.
    const own = !!waiting?.applied;
    const other = !!waiting && !own && !waiting.applying && ours?.phase === "applied";
    const loads = !!waiting && loadsDownload(waiting.fix.source, asr, ours?.paths?.model);
    const arrived = !!waiting && (own || (other && (!!waiting.again || loads)));
    // Cancelled, failed, or a later download or check of the model took its place: its own card says
    // why. Not once the dialog's own apply went through: the model is there whatever came after.
    const replaced = followed === "gone";
    const lost = !!waiting && !own && (replaced || ours?.phase === "failed" || ours?.phase === "cancelled");
    const abandoned = lost || (other && !arrived);
    // The job was replaced while the apply sent for it had not been seen to go through: whether it
    // did is not known, so the notice says how to go on (decision 1 of PR #1806).
    const unknown = lost && replaced && !!waiting?.applying;
    // The apply was refused: most often the ASR server runs, started from Settings, and keeps the
    // model it loaded until it is stopped (#1149 links the server to the switches). Only this
    // apply's own answer says so: another request's refusal is that request's.
    const refused = waiting?.refused ?? null;
    // The start's answer never came, or the apply's before its job was replaced: nothing is applied
    // or turned on by itself, so the notice says how to go on once the download is done (decision 1
    // of PR #1806, decided (c)).
    const unanswered = !!waiting?.unanswered || unknown;
    useEffect(() => {
        if (!waiting) return;
        const fix = waiting.fix;
        if (unanswered) {
            setWaiting(null);
            showNotification_Warning(t("recognition_fix.start_unanswered", { name: t(SWITCH_NAMES[fix.source]) }), { category_id: "recognition_fix_unanswered" });
        } else if (arrived) {
            setWaiting(null);
            // A model downloaded again turns the switch on only while the captions still use the
            // bundled server and it still loads that file: the input may have been given another
            // model, or another server, meanwhile.
            const used = realtime?.server === "bundled" && !!waiting.field && stillLoads(fix.source, waiting.field, waiting.expected, asr);
            const turns = !waiting.again || used;
            // The fix is done (#517): its dialog goes, so that the notice and the switch show. So does
            // a newer refusal of the same switch, which the switch turned on answers; another
            // switch's stays. A language chosen meanwhile for a switch keeps its turn-on: its dialog
            // closed when it was chosen. The dialog is not closed here: closed, it would say so a task
            // later, and a refusal drawn by then in the same <dialog> would take that for its own
            // dismissal. Taken away, it is closed out of the page (useConsentDialog).
            if (request && (request === fix || (turns && request.source === fix.source))) setRequest(null);
            showNotification_Success(t(waiting.again ? "recognition_fix.model_back" : "recognition_fix.model_ready"), { category_id: "recognition_fix_ready" });
            if (turns) turnOn(fix);
        } else if (abandoned) {
            setWaiting(null);
        } else if (refused) {
            setWaiting(null);
            showNotification_Error(refused === "model_target_busy" ? t("recognition_fix.server_running")
                : resolveErrorText(t, refused, "model_download"), { category_id: "recognition_fix_apply" });
        }
    }, [arrived, abandoned, refused, unanswered]);

    // One model for both (#1242): Listening's own model is taken away, and the switch is turned on
    // again once the saved settings come back without it.
    const sharing = useRef<RecognitionFix | null>(null);
    useEffect(() => {
        const fix = sharing.current;
        if (!fix || asr?.listening_model !== "") return;
        sharing.current = null;
        turnOn(fix);
    }, [asr?.listening_model]);

    if (!request) return null;
    const fix = request;
    // Dismissed: a language chosen for this switch no longer turns it on. One chosen for the other
    // switch still does: that choice's dialog closed when it was made, and this dialog's own close
    // event may come a task after this dialog was closed by its repair (#517).
    const cancel = () => {
        if (chosen.current?.fix.source === fix.source) chosen.current = null;
        close();
        setRequest(null);
    };
    const openSetting = (settingId: string) => {
        cancel();
        openSettings({ page: "transcription", target: settingId });
    };
    const name = t(SWITCH_NAMES[fix.source]);
    const installUrl = generateLocalizedDocumentUrl(i18n.language).vrct_document_install_url;
    const openInstallGuide = async () => {
        if (!isTauri()) { setLinkFailed(true); return; }
        try { await openUrl(installUrl); setLinkFailed(false); } catch { setLinkFailed(true); }
    };
    const names = createLanguageNames(i18n.language);
    // Only with the saved settings and a language; the button is disabled without them.
    const chooseLanguage = realtime && language ? () => {
        chosen.current = { fix, language };
        close();
        setRequest(null);
        void sendRealtime("/set/data/realtime_asr_settings", withLanguage(realtime, fix.source, language));
    } : undefined;
    const detecting = offersModel ? detectingAsr(catalog) : null;
    // The name of Mic input's model, for the offer to share it: its catalog entry's, if it is one.
    const micName = (() => {
        const id = Object.entries(downloads.downloaded ?? {}).find(([, paths]) => !!asr?.model && paths?.model === asr.model)?.[0];
        const entry = id ? catalog?.models.find(model => model.id === id) : undefined;
        return entry ? familyLabel(entry) : t("recognition_fix.mic_model");
    })();
    // Only with the saved settings of the servers; the button is disabled without them.
    const share = speech && asr ? () => {
        sharing.current = fix;
        close();
        setRequest(null);
        // Only the field it changes: the core keeps the other saved settings (AR-07).
        void sendSpeech("/set/data/speech_server_settings", { profiles: { asr: { listening_model: "" } } });
    } : undefined;
    const detectBody = fix.source === "speaker" ? "recognition_fix.detect_body_listening" : "recognition_fix.detect_body";
    // Named by its title, without a description, as the other dialogs of the kit (D-23, D-43).
    return <div className={`${styles.container} ${dialogStyles.host}`}>
        <Dialog ref={dialog} open onOpenChange={cancel} aria-describedby={undefined}>
            <DialogHeader>
                <DialogTitle>{t("recognition_fix.title", { name })}</DialogTitle>
                {fix.kind === "models" ? <p>{t("recognition_fix.models_body")}</p>
                    : fix.kind === "share" ? <p>{t("recognition_fix.share_body")}</p>
                    : fix.kind === "server" ? <p>{t(`realtime_toggle.${fix.reason}`)}</p>
                    : fix.kind === "bundle" ? <p>{t("recognition_fix.bundle_body")}</p>
                    : <p>{t(fix.auto ? "recognition_fix.language_auto_body" : "recognition_fix.language_body")}</p>}
            </DialogHeader>
            {fix.kind === "language" && fix.languages.length > 0 && <div data-recognition-fix-language>
                <label>
                    {t("recognition_fix.language_label")}
                    <select aria-label={t("recognition_fix.language_label")} value={language} onChange={event => setLanguage(event.target.value)}>
                        {fix.languages.map(code => <option key={code} value={code}>{names.fromCode(code)}</option>)}
                    </select>
                </label>
                <div className={fixStyles.languageAction}>
                    <Button tone="primary" disabled={!chooseLanguage} onClick={chooseLanguage}>{t("recognition_fix.use_language")}</Button>
                </div>
            </div>}
            {/* A model that tells the language, through the catalog's review: its size and license
                are shown and agreed to before anything is downloaded. */}
            {detecting && <section data-recognition-fix-model aria-label={t("recognition_fix.detect_heading")}>
                <h3>{t("recognition_fix.detect_heading")}</h3>
                <p>{t(detectBody, { model: familyLabel(detecting), name, count: detecting.speech.languages.length })}</p>
                <ModelDownloads targets={["asr"]} only={[detecting.id]} expected={{ asr: { model: saved } }}
                    applySource={fix.source === "speaker" ? "speaker" : undefined}
                    onStart={(id, started) => follow({ fix, model: id, job: null, expected: saved }, started)} />
            </section>}
            {/* A model the catalog downloaded whose file the server could not use (#517): its review
                shows the size and license before it is downloaded again, in the same place. */}
            {damaged.length > 0 && <section data-recognition-fix-damaged aria-label={t("recognition_fix.damaged_heading")}>
                <h3>{t("recognition_fix.damaged_heading")}</h3>
                <p>{t(damagedBody(damaged), { name })}</p>
                {damaged.map(model => <ModelDownloads key={model.entry.id} targets={[model.entry.target]} only={[model.entry.id]}
                    expected={{ [model.entry.target]: { model: model.expected } }} applySource={model.source}
                    onStart={(id, started) => follow({ fix, model: id, job: null, expected: model.expected, again: true,
                        field: model.field, ...(model.source && { source: model.source }) }, started)} />)}
            </section>}
            {fix.kind === "bundle" && linkFailed && <p role="alert">{t("model_downloads.link_error")} <code>{installUrl}</code></p>}
            <DialogFooter>
                <Button autoFocus onClick={cancel}>{t("recognition_fix.close")}</Button>
                {/* A missing or broken bundle is not fixed in the settings: only installing again fixes it. */}
                {fix.kind === "bundle" && <Button tone="primary" onClick={openInstallGuide}>{t("recognition_fix.open_install_guide")}</Button>}
                {/* For a server whose model, device or driver failed, the setting is the fix itself. */}
                {fix.kind !== "bundle" && <Button tone={fix.kind === "server" && !retriesServer(fix) && damaged.length === 0 ? "primary" : undefined}
                    onClick={() => openSetting(fix.kind === "language" ? languageSettingId(fix.source) : MODELS_SETTING_ID)}>
                    {t("recognition_fix.open_setting")}</Button>}
                {retriesServer(fix) && <Button tone="primary" onClick={() => { cancel(); turnOn(fix); }}>{t("recognition_fix.turn_on_again")}</Button>}
                {fix.kind === "models" && <Button tone="primary" onClick={() => { cancel(); openSetup(); }}>{t("recognition_fix.get_models")}</Button>}
                {fix.kind === "share" && <Button tone="primary" disabled={!share} onClick={share}>{t("recognition_fix.use_shared", { model: micName })}</Button>}
            </DialogFooter>
        </Dialog>
    </div>;
};
