import { useId, useState } from "react";
import type { KeyboardEvent } from "react";
import { useI18n } from "@useI18n";
import * as styles from "./VocabularyList.css.ts";
import * as voiceStyles from "../advanced_settings/VoiceSettings.css.ts";
import { Hint, useHintDescriptions } from "../_components/hint/Hint";
import { Fold } from "../_components/fold/Fold";
import { Button, Item, ItemActions, ItemContent, ItemDescription, ItemGroup, ItemTitle, TextField } from "astarot-segal";
import type { ItemProps } from "astarot-segal";
import { addTerm, changeOwnReadings, changeReadings, deleteOwn, dictionaryRows, readingsText, restoreAllBuiltin, restoreBuiltin, takeOut, writtenKey }
    from "../../../../../../logics/transcription/vocabularyTerms.ts";
import type { AddResult, DictionaryRow, ReadingsChange, Vocabulary } from "../../../../../../logics/transcription/vocabularyTerms.ts";

type Translate = (key: string, options?: Record<string, unknown>) => string;

type Props = {
    // The built-in terms as the app ships them (/get/data/builtin_vocabulary); null until the core
    // answers.
    builtin: readonly string[] | null;
    vocabulary: Vocabulary;
    disabled: boolean;
    // The vocabulary after a change; the form keeps it until the settings are saved.
    onVocabulary: (vocabulary: Vocabulary) => void;
};

// The rows a page of the list shows (#2049).
export const PAGE_SIZE = 100;

// A row's state, read from its place and its look (#792): a term whose readings the user changed
// stands on a tinted ground; one taken out keeps its place, quiet and struck through.
const ROW_LOOK: Record<DictionaryRow["state"], ItemProps["variant"]> = { own: "default", builtin: "default", changed: "muted", removed: "removed" };

// What the last add did, said under the fields: the term it named, or why nothing was added.
type Added = { result: AddResult; term: string };

const addedText = (t: Translate, { result, term }: Added): string => {
    if (result.ok) return t(result.kind === "builtin" ? "realtime.vocabulary_add_builtin" : "realtime.vocabulary_add_done", { term });
    return t(`realtime.vocabulary_add_${result.reason}`, { term });
};

// The dictionary in use, one list (#792): the user's own terms, then the built-in VRChat terms with
// the user's change over each (its readings changed, taken out, or as the app ships it). Terms are
// added at the head of the list. The changes are the user's own dictionary built on the built-in
// one; a built-in term left as it ships follows a newer app's list.
export const VocabularyList = ({ builtin, vocabulary, disabled, onVocabulary }: Props) => {
    const { t } = useI18n() as { t: Translate };
    const hints = useHintDescriptions();
    const id = useId();
    // The row whose readings are being changed, and the readings as typed.
    const [editing, setEditing] = useState<string | null>(null);
    const [typed, setTyped] = useState("");
    // The term being added.
    const [written, setWritten] = useState("");
    const [readings, setReadings] = useState("");
    const [added, setAdded] = useState<Added | null>(null);
    // The page of the list shown (#2049): 2,000 terms drawn at once made each change slow.
    const [page, setPage] = useState(0);

    const rows = dictionaryRows(builtin, vocabulary);
    const pages = Math.max(1, Math.ceil(rows.length / PAGE_SIZE));
    // A page past the end (terms deleted, a smaller file read) shows the last one.
    const shown = Math.min(page, pages - 1);
    const visible = rows.slice(shown * PAGE_SIZE, (shown + 1) * PAGE_SIZE);
    const turn = (to: number) => { setEditing(null); setPage(to); };
    const count = (state: DictionaryRow["state"]) => rows.filter(row => row.state === state).length;
    const changed = count("changed"), removed = count("removed");
    const editedRow = rows.find(row => row.term === editing);
    const trial: ReadingsChange | null = !editedRow ? null
        : editedRow.state === "own" ? changeOwnReadings(vocabulary, editedRow.term, typed) : changeReadings(vocabulary, editedRow.term, typed);

    const startEdit = (row: DictionaryRow) => { setEditing(row.term); setTyped(readingsText(row.readings)); };
    const apply = () => {
        if (!trial?.ok) return;
        onVocabulary(trial.vocabulary);
        setEditing(null);
    };
    const onEditKey = (event: KeyboardEvent<HTMLInputElement>) => {
        if (event.key === "Enter") { event.preventDefault(); apply(); }
        if (event.key === "Escape") { event.preventDefault(); setEditing(null); }
    };
    const add = () => {
        if (disabled || !written.trim()) return;
        const result = addTerm(vocabulary, builtin, written, readings);
        setAdded({ result, term: written.trim() });
        if (!result.ok) return;
        onVocabulary(result.vocabulary);
        // The page that shows the term added, or the built-in term whose readings it changed.
        // The written form as the term keeps it (parseTerm): its spaces made single.
        const key = writtenKey(written.split(/\s+/).filter(Boolean).join(" "));
        const at = dictionaryRows(builtin, result.vocabulary).findIndex(row => writtenKey(row.written) === key);
        if (at >= 0) setPage(Math.floor(at / PAGE_SIZE));
        setWritten("");
        setReadings("");
    };
    const onAddKey = (event: KeyboardEvent<HTMLInputElement>) => {
        if (event.key === "Enter") { event.preventDefault(); add(); }
    };
    // Typing again puts away what the last add said.
    const typing = (set: (value: string) => void) => (value: string) => { set(value); setAdded(null); };

    return (
        // A bar of the app's one fold (Fold.tsx), closed at first: the number of terms in use and
        // nothing more. What the user changed is read in the list (#792).
        <Fold summary={t("realtime.vocabulary_list", { count: rows.length - removed })}>
            {/* How the list is built and follows a newer app: the hint of its line on a page that
                keeps descriptions out of sight (#614), a line elsewhere. */}
            {hints
                ? <span className={voiceStyles.hinted} data-hint-host><span>{t("realtime.vocabulary_list_about")}</span>
                    <Hint text={t("realtime.vocabulary_list_help")} focusable /></span>
                : <p>{t("realtime.vocabulary_list_help")}</p>}
            {/* A new term: its written form and readings, at the head of the list it joins. */}
            <div className={styles.add}>
                <label className={styles.addField}>{t("realtime.vocabulary_new_written")}
                    <TextField value={written} readOnly={disabled} spellCheck={false} maxLength={300}
                        placeholder={t("realtime.vocabulary_new_written_placeholder")}
                        onChange={event => typing(setWritten)(event.target.value)} onKeyDown={onAddKey} /></label>
                <label className={styles.addField}>{t("realtime.vocabulary_new_readings")}
                    <TextField value={readings} readOnly={disabled} spellCheck={false} maxLength={300}
                        placeholder={t("realtime.vocabulary_new_readings_placeholder")}
                        onChange={event => typing(setReadings)(event.target.value)} onKeyDown={onAddKey} /></label>
                <Button disabled={disabled || !written.trim()} onClick={add}>{t("realtime.vocabulary_add")}</Button>
            </div>
            <p role="status" className={added && !added.result.ok ? styles.problem : undefined}>{added ? addedText(t, added) : ""}</p>
            {/* The kit's compact Item rows: the written form, its readings beside it (under it in a
                narrow list), and what can be done at the row's end (H-08). */}
            <ItemGroup size="compact" aria-label={t("realtime.vocabulary_list", { count: rows.length - removed })}>
                {visible.map(row => {
                    const term = row.written;
                    const isEditing = editing === row.term;
                    return <Item key={`${row.state === "own" ? "own" : "builtin"}:${row.term}`} size="compact" variant={ROW_LOOK[row.state]}
                        data-state={row.state}>
                        <ItemContent>
                            <ItemTitle>{term}</ItemTitle>
                            {isEditing
                                ? <span className={styles.edit}>
                                    <span className={styles.editLine}>
                                        <TextField value={typed} readOnly={disabled} spellCheck={false} maxLength={300} autoFocus
                                            aria-label={t("realtime.vocabulary_readings_of", { term })}
                                            aria-describedby={trial && !trial.ok ? `${id}-problem` : undefined}
                                            invalid={!!trial && !trial.ok}
                                            onChange={event => setTyped(event.target.value)} onKeyDown={onEditKey} />
                                        <Button disabled={disabled || !trial?.ok} onClick={apply}>{t("realtime.vocabulary_readings_apply")}</Button>
                                        <Button onClick={() => setEditing(null)}>{t("realtime.vocabulary_readings_cancel")}</Button>
                                    </span>
                                    {trial && !trial.ok && <span id={`${id}-problem`} className={styles.problem} role="status">
                                        {t(trial.reason === "full" ? "realtime.vocabulary_readings_full" : "realtime.vocabulary_readings_invalid")}</span>}
                                </span>
                                : <ItemDescription>
                                    {row.readings.length ? <span>{readingsText(row.readings)}</span>
                                        : <span className={styles.none}>{t("realtime.vocabulary_no_reading")}</span>}
                                </ItemDescription>}
                        </ItemContent>
                        {/* The kit's compact plain buttons (H-09: quiet is never used alone); deleting a
                            term of the user's removes something, so it is the danger one. */}
                        {!isEditing && <ItemActions>
                            {row.state !== "removed" && <Button size="compact" disabled={disabled} onClick={() => startEdit(row)}
                                aria-label={t("realtime.vocabulary_change_readings_of", { term })}>{t("realtime.vocabulary_change_readings")}</Button>}
                            {row.state === "changed" && <Button size="compact" disabled={disabled} onClick={() => onVocabulary(restoreBuiltin(vocabulary, row.term))}
                                aria-label={t("realtime.vocabulary_restore_of", { term })}>{t("realtime.vocabulary_restore")}</Button>}
                            {row.state === "own"
                                ? <Button tone="danger" size="compact" disabled={disabled} onClick={() => onVocabulary(deleteOwn(vocabulary, row.term))}
                                    aria-label={t("realtime.vocabulary_remove", { term })}>{t("realtime.vocabulary_remove_short")}</Button>
                                : row.state === "removed"
                                    ? <Button size="compact" disabled={disabled} onClick={() => onVocabulary(restoreBuiltin(vocabulary, row.term))}
                                        aria-label={t("realtime.vocabulary_put_back_of", { term })}>{t("realtime.vocabulary_put_back")}</Button>
                                    : <Button size="compact" disabled={disabled} onClick={() => onVocabulary(takeOut(vocabulary, row.term))}
                                        aria-label={t("realtime.vocabulary_take_out_of", { term })}>{t("realtime.vocabulary_take_out")}</Button>}
                        </ItemActions>}
                    </Item>;
                })}
            </ItemGroup>
            {/* Under the list, only while it has more than one page: which terms are shown, and the
                way to the pages before and after. */}
            {pages > 1 && <nav className={styles.pages} aria-label={t("realtime.vocabulary_pages")}>
                <Button size="compact" disabled={shown === 0} onClick={() => turn(shown - 1)}>
                    {t("realtime.vocabulary_page_previous", { size: PAGE_SIZE })}</Button>
                <span aria-live="polite">{t("realtime.vocabulary_page", {
                    from: shown * PAGE_SIZE + 1, to: shown * PAGE_SIZE + visible.length, total: rows.length })}</span>
                <Button size="compact" disabled={shown >= pages - 1} onClick={() => turn(shown + 1)}>
                    {t("realtime.vocabulary_page_next", { size: PAGE_SIZE })}</Button>
            </nav>}
            {builtin && vocabulary.builtin !== false && <div><Button disabled={disabled || (!changed && !removed)}
                onClick={() => { setEditing(null); onVocabulary(restoreAllBuiltin(vocabulary, builtin)); }}>{t("realtime.vocabulary_restore_all")}</Button></div>}
        </Fold>
    );
};
