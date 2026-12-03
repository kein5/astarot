import { useEffect, useId, useState } from "react";
import { useI18n } from "@useI18n";
import { Button } from "astarot-segal";
import { requestCommand } from "../../../../../../logics/common/ipcClient.ts";
import type { WriteOptions } from "../../../../../../logics/common/ipcClient.ts";
import { SAYS_REFUSAL, refusalOf, wasSent } from "../../../../../../logics/errors/featureRefusal.ts";
import { useHotkeys, useSavedPhrases, useSaveButtonLogic } from "@logics_configs";
import * as styles from "./SavedPhrases.css.ts";
import { SectionLabelComponent } from "../_components";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { FieldProblem } from "../_components/field_problem/FieldProblem";
import { FormRow } from "../_components/form_row/FormRow";
import { HintDescriptions } from "../_components/hint/Hint";
import { Lead } from "../_components/lead/Lead";
import { PathPickButton } from "../_components/path_field/PathField";
import { EntryWithSaveButtonContainer, HotkeysEntryContainer } from "../_templates/Templates";
import { isSettingsWindow, showingHotkeysPage } from "../../../../../../logics/common/settingsWindow.ts";
import { CHATBOX_MAX_LENGTH } from "../../../../../../logics/common/chatboxLength.ts";
import {
    SAVED_PHRASE_AUDIO_EXTENSIONS, SAVED_PHRASE_AUDIO_MAX_SECONDS, SAVED_PHRASE_IDS, SAVED_PHRASE_MAX_CHARS, savedPhraseAudio,
    savedPhraseAudioError, savedPhraseAudioSeconds, savedPhraseNumber, savedPhraseProblem, savedPhraseRequest, savedPhraseText,
    type SavedPhraseId,
} from "../../../../../../logics/savedPhrases/savedPhrases.ts";

// Saved phrases (#445): eight slots, each a phrase, the audio that may play in place of reading it
// aloud (#1746) and the hotkey that sends it. A phrase goes out as text typed in the main window
// does, so what it does (translation, the chatbox, reading it aloud) is said once, in the lead, and
// is set on those features' own pages.
export const SavedPhrases = () => {
    const { t } = useI18n();
    // The hotkeys wait while this page is shown, as on the Hotkeys page, so a key pressed to record
    // one does not send a phrase. In the main window they wait while the settings are open.
    useEffect(() => {
        if (!isSettingsWindow()) return undefined;
        showingHotkeysPage(true).catch(error => console.error("The hotkeys could not be paused", error));
        return () => { showingHotkeysPage(false).catch(error => console.error("The hotkeys could not be resumed", error)); };
    }, []);
    return (
        <HintDescriptions>
        <div className={styles.container}>
            <Lead text={t("config_page.saved_phrases.lead")}
                details={t("config_page.saved_phrases.lead_details", { max: CHATBOX_MAX_LENGTH, seconds: SAVED_PHRASE_AUDIO_MAX_SECONDS })} />
            <EnvReadout className={styles.paused_notice} live={false}><p>{t("config_page.hotkeys.disabled_notice")}</p></EnvReadout>
            <div>
                <SectionLabelComponent label={t("config_page.saved_phrases.section_label")} />
                {SAVED_PHRASE_IDS.map(id => <SavedPhraseSlot key={id} id={id} />)}
            </div>
        </div>
        </HintDescriptions>
    );
};

// One slot: its phrase, saved by itself (#1111), and its hotkey. Both rows are named by the slot's
// number, so every field of the page has a name of its own.
const SavedPhraseSlot = ({ id }: { id: SavedPhraseId }) => {
    const { t } = useI18n();
    const { currentSavedPhrases, setSavedPhrases } = useSavedPhrases();
    const { currentHotkeys, setHotkeys } = useHotkeys();
    const number = savedPhraseNumber(id);
    // The core answers a set with every slot; this field holds its own. The write the field gives
    // goes on with the set, so the field alone says a refusal (#1328).
    const saveOwn = async (value: unknown, write: WriteOptions) => {
        const response = await setSavedPhrases(savedPhraseRequest(id, typeof value === "string" ? value : ""), write);
        return typeof response === "object" && response !== null && response.status === 200
            ? { ...response, result: savedPhraseText(response.result, id) } : response;
    };
    // Each slot saves on its own, so the field waits only for its own save, not for the others'.
    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error, saveState } = useSaveButtonLogic({
        variable: savedPhraseText(currentSavedPhrases.data, id),
        setFunction: (value: unknown, write: WriteOptions) => saveOwn(value, write),
        validate: value => {
            const problem = savedPhraseProblem(value);
            return problem ? t(`config_page.saved_phrases.errors.${problem}`, { max: SAVED_PHRASE_MAX_CHARS }) : null;
        },
    });
    return (
        <>
            <EntryWithSaveButtonContainer
                setting_id={id}
                label={t("config_page.saved_phrases.slot.label", { number })}
                width="100%"
                variable={variable}
                onChangeFunction={onChangeFunction}
                saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
                state={saveState === "saving" ? "pending" : undefined}
            />
            <SavedPhraseAudioRow id={id} />
            <HotkeysEntryContainer
                label={t("config_page.saved_phrases.hotkey.label", { number })}
                hotkey_id={id}
                value={currentHotkeys.data}
                state={currentHotkeys.state}
                setHotkeys={setHotkeys}
            />
        </>
    );
};

// A slot's audio (#1746): a WAV file that plays in place of reading the phrase aloud. The core keeps
// a copy of the chosen file, so moving or deleting the file later changes nothing; choosing another
// replaces it, and Remove goes back to reading the phrase aloud. The answer to either is every slot,
// which the setting takes (ui_config_setter.ts); a refusal is said under the row.
const SavedPhraseAudioRow = ({ id }: { id: SavedPhraseId }) => {
    const { t } = useI18n();
    const { currentSavedPhrases } = useSavedPhrases();
    const problemId = useId();
    const [busy, setBusy] = useState(false);
    const [problem, setProblem] = useState<string | null>(null);
    const number = savedPhraseNumber(id);
    const audio = savedPhraseAudio(currentSavedPhrases.data, id);
    const label = t("config_page.saved_phrases.audio.label", { number });
    const say = (code: unknown) => setProblem(t(`config_page.saved_phrases.audio.errors.${savedPhraseAudioError(code)}`, { max: SAVED_PHRASE_AUDIO_MAX_SECONDS }));
    const change = async (endpoint: string, body: Readonly<Record<string, unknown>>) => {
        setBusy(true);
        setProblem(null);
        try {
            const reply = await requestCommand(endpoint, body, SAYS_REFUSAL);
            const refusal = refusalOf(reply);
            if (refusal) say(refusal.code);
            else if (!wasSent(reply)) say("failed");
        } finally {
            setBusy(false);
        }
    };
    const status = audio
        ? t("config_page.saved_phrases.audio.chosen", { name: audio.name, seconds: savedPhraseAudioSeconds(audio) })
        : t("config_page.saved_phrases.audio.none");
    return (
        <FormRow label={label} status={status} group
            actions={problem && <FieldProblem id={problemId} text={problem} />}>
            <PathPickButton pick={{ kind: "file", extensions: [...SAVED_PHRASE_AUDIO_EXTENSIONS] }} label={label} current={null}
                disabled={busy} onPicked={path => { void change("/run/import_saved_phrases_audio", { slot: id, path }); }}
                onUnavailable={code => setProblem(t(`path_picker.${code}`))} />
            {audio && <Button disabled={busy} aria-label={t("config_page.saved_phrases.audio.remove_for", { number })}
                onClick={() => { void change("/run/remove_saved_phrases_audio", { slot: id }); }}>
                {t("config_page.saved_phrases.audio.remove")}
            </Button>}
        </FormRow>
    );
};
