import { useEffect } from "react";
import { useI18n } from "@useI18n";
import type { WriteOptions } from "../../../../../../logics/common/ipcClient.ts";
import { useHotkeys, useSavedPhrases, useSaveButtonLogic } from "@logics_configs";
import * as styles from "./SavedPhrases.css.ts";
import { SectionLabelComponent } from "../_components";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { HintDescriptions } from "../_components/hint/Hint";
import { Lead } from "../_components/lead/Lead";
import { EntryWithSaveButtonContainer, HotkeysEntryContainer } from "../_templates/Templates";
import { isSettingsWindow, showingHotkeysPage } from "../../../../../../logics/common/settingsWindow.ts";
import { CHATBOX_MAX_LENGTH } from "../../../../../../logics/common/chatboxLength.ts";
import {
    SAVED_PHRASE_IDS, SAVED_PHRASE_MAX_CHARS, savedPhraseNumber, savedPhraseProblem, savedPhraseRequest, savedPhraseText,
    type SavedPhraseId,
} from "../../../../../../logics/savedPhrases/savedPhrases.ts";

// Saved phrases (#445): eight slots, each a phrase and the hotkey that sends it. A phrase goes out
// as text typed in the main window does, so what it does (translation, the chatbox, reading it
// aloud) is said once, in the lead, and is set on those features' own pages.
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
            <Lead text={t("config_page.saved_phrases.lead")} details={t("config_page.saved_phrases.lead_details", { max: CHATBOX_MAX_LENGTH })} />
            <EnvReadout className={styles.paused_notice} live={false}><p>{t("config_page.hotkeys.disabled_notice")}</p></EnvReadout>
            <div>
                <SectionLabelComponent label={t("config_page.saved_phrases.section_label")} />
                {SAVED_PHRASE_IDS.map(id => <SavedPhraseSlot key={id} id={id} />)}
            </div>
        </div>
        </HintDescriptions>
    );
};

const entryValue = (value: unknown) => typeof value === "string" ? value : "";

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
                variable={entryValue(variable)}
                onChangeFunction={onChangeFunction}
                saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
                state={saveState === "saving" ? "pending" : undefined}
            />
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
