import { useRef, useState } from "react";
import type { ChangeEvent, KeyboardEvent } from "react";
import { useI18n } from "@useI18n";
import type { WriteOptions } from "../../../../../../logics/common/ipcClient.ts";
import { INLINE } from "../../../../../../logics/errors/inlineSave.ts";
import * as styles from "./VocabularyFiles.css.ts";
import { Button, TextField } from "astarot-segal";
import { MAX_IMPORT_BYTES, importVocabulary } from "../../../../../../logics/transcription/vocabularyTerms.ts";
import type { ImportResult, Vocabulary } from "../../../../../../logics/transcription/vocabularyTerms.ts";

type Translate = (key: string, options?: Record<string, unknown>) => string;

// A request to the core, answered with its reply (useRealtimeASR's send); false when it could not
// be sent. The written-out file and the file read from a URL wait for their answer, and the page
// says what came of it, a refusal too (INLINE, #1328).
type Send = (endpoint: string, data?: unknown, write?: WriteOptions) => Promise<unknown>;

// A file the field gives: its size and its text.
type PickedFile = { size: number; text: () => Promise<string> };

type Props = {
    builtin: readonly string[] | null;
    vocabulary: Vocabulary;
    disabled: boolean;
    // The vocabulary after a file was read; the form saves it at once (its `change`).
    onVocabulary: (vocabulary: Vocabulary) => void;
    send: Send;
};

// Where the dictionary was read from: a file the user picked, or a file at a URL (#2049).
type Source = "file" | "url";

// What the core says when it cannot read the file at a URL (/run/fetch_vocabulary), and what the
// page says for each. Any other refusal, or none at all, is a failed fetch.
const URL_REFUSALS: Record<string, UrlProblem> = {
    realtime_vocabulary_url_invalid: "url_invalid",
    realtime_vocabulary_too_large: "url_too_large",
    realtime_vocabulary_unreadable: "url_unreadable",
};
type UrlProblem = "url_invalid" | "url_failed" | "url_too_large" | "url_unreadable";

// What the last import or export did, said under the buttons.
type Outcome =
    | { kind: "imported"; source: Source; result: ImportResult }
    | { kind: "unreadable" | "too_large" | "export_failed" | UrlProblem }
    | { kind: "fetching" }
    | { kind: "exported"; file: string };

const resultOf = (reply: unknown): unknown => reply && typeof reply === "object" ? Reflect.get(reply, "result") : undefined;
const okReply = (reply: unknown): boolean => !!reply && typeof reply === "object" && Reflect.get(reply, "status") === 200;

// The file named in the core's reply to a write-out, or null when it was not written.
const writtenFile = (reply: unknown): string | null => {
    if (!okReply(reply)) return null;
    const result = resultOf(reply);
    const file: unknown = result && typeof result === "object" ? Reflect.get(result, "file") : undefined;
    return typeof file === "string" ? file : null;
};

// The text of the file at a URL in the core's reply, or what kept it from being read.
const fetchedText = (reply: unknown): { text: string } | { problem: UrlProblem } => {
    const result = resultOf(reply);
    if (okReply(reply)) {
        const text: unknown = result && typeof result === "object" ? Reflect.get(result, "text") : undefined;
        return typeof text === "string" ? { text } : { problem: "url_failed" };
    }
    const code: unknown = result && typeof result === "object" ? Reflect.get(result, "error_code") : undefined;
    return { problem: (typeof code === "string" && URL_REFUSALS[code]) || "url_failed" };
};

const importedText = (t: Translate, source: Source, result: ImportResult): string[] => {
    // What was done, then what the dictionary now holds, then the lines left.
    const prefix = source === "url" ? "realtime.vocabulary_url" : "realtime.vocabulary_import";
    const done = result.empty ? [t(`${prefix}_empty`)]
        : result.unchanged ? [t(`${prefix}_nothing`)]
        : [t(`${prefix}_done`), t("realtime.vocabulary_import_counts", { own: result.own, changed: result.changed, removed: result.removed })];
    const skipped = ([["invalid", result.invalid], ["duplicate", result.duplicate], ["over", result.over]] as const)
        .filter(([, count]) => count > 0)
        .map(([reason, count]) => t(`realtime.vocabulary_import_${reason}`, { count }));
    return skipped.length ? [...done, t("realtime.vocabulary_import_skipped", { parts: skipped.join(t("realtime.vocabulary_import_separator")) })] : done;
};

const PROBLEMS: ReadonlySet<Outcome["kind"]> = new Set(["unreadable", "too_large", "export_failed", "url_invalid", "url_failed", "url_too_large", "url_unreadable"]);

// The dictionary in and out of a file (#792): the dictionary in use, written out by the core into
// a folder of its own, and read back from a file the user picks or from a file at a URL the core
// fetches (#2049; the page itself reaches only the core). Reading makes the dictionary the file's
// terms (importVocabulary), the same for both, through the form's `change`, which saves at once
// (useSettingsDraft, #1111). It waits for the built-in terms, which it needs to tell a changed one
// from a new one.
export const VocabularyFiles = ({ builtin, vocabulary, disabled, onVocabulary, send }: Props) => {
    const { t } = useI18n() as { t: Translate };
    const input = useRef<HTMLInputElement>(null);
    const [outcome, setOutcome] = useState<Outcome | null>(null);
    const [exporting, setExporting] = useState(false);
    const [url, setUrl] = useState("");
    const [fetching, setFetching] = useState(false);
    // The draft as it is now: a file or a URL is read while the user may still change the draft
    // (turn the built-in terms off, say), and the text applies to the draft it ends on.
    const latest = useRef({ vocabulary, builtin });
    latest.current = { vocabulary, builtin };

    const take = (source: Source, text: string, started: readonly string[]) => {
        const now = latest.current;
        const result = importVocabulary(now.vocabulary, now.builtin ?? started, text);
        setOutcome({ kind: "imported", source, result });
        if (!result.empty && !result.unchanged) onVocabulary(result.vocabulary);
    };
    const read = async (file: PickedFile, terms: readonly string[]) => {
        if (file.size > MAX_IMPORT_BYTES) { setOutcome({ kind: "too_large" }); return; }
        let text: string;
        try { text = await file.text(); } catch { setOutcome({ kind: "unreadable" }); return; }
        take("file", text, terms);
    };
    // A file is picked only with the built-in terms: the button that opens the picker waits for them.
    const picked = (terms: readonly string[]) => (event: ChangeEvent<HTMLInputElement>) => {
        const file = event.target.files?.[0];
        // The same file can be picked again.
        event.target.value = "";
        if (file) void read(file, terms);
    };
    const canFetch = !disabled && !!builtin && !fetching && !!url.trim();
    const fetchUrl = async () => {
        if (!canFetch || !builtin) return;
        setFetching(true);
        setOutcome({ kind: "fetching" });
        const fetched = fetchedText(await send("/run/fetch_vocabulary", { url: url.trim() }, INLINE));
        setFetching(false);
        if ("problem" in fetched) setOutcome({ kind: fetched.problem });
        else take("url", fetched.text, builtin);
    };
    const onUrlKey = (event: KeyboardEvent<HTMLInputElement>) => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing) { event.preventDefault(); void fetchUrl(); }
    };
    const exportFile = async () => {
        setExporting(true);
        const file = writtenFile(await send("/run/export_vocabulary", vocabulary, INLINE));
        setExporting(false);
        setOutcome(file ? { kind: "exported", file } : { kind: "export_failed" });
    };

    const lines = !outcome ? []
        : outcome.kind === "imported" ? importedText(t, outcome.source, outcome.result)
        : outcome.kind === "exported" ? [t("realtime.vocabulary_export_done", { file: outcome.file })]
        : outcome.kind === "fetching" ? [t("realtime.vocabulary_url_fetching")]
        : outcome.kind === "export_failed" ? [t("realtime.vocabulary_export_failed")]
        : outcome.kind.startsWith("url_") ? [t(`realtime.vocabulary_${outcome.kind}`)]
        : [t(`realtime.vocabulary_import_${outcome.kind}`)];
    const problem = outcome !== null && (PROBLEMS.has(outcome.kind) || (outcome.kind === "imported" && outcome.result.empty));

    return (
        <div className={styles.files}>
            <div className={styles.actions}>
                <Button disabled={disabled || !builtin} onClick={() => input.current?.click()}>{t("realtime.vocabulary_import")}</Button>
                {/* The browser's own file picker, behind the button: text files only. */}
                <input ref={input} type="file" accept=".txt,text/plain" hidden tabIndex={-1} aria-hidden="true" onChange={builtin ? picked(builtin) : undefined} />
                <Button disabled={disabled || exporting} onClick={() => void exportFile()}>{t("realtime.vocabulary_export")}</Button>
                {outcome?.kind === "exported" && <Button tone="quiet"
                    onClick={() => void send("/run/open_filepath_vocabulary_exports")}>{t("realtime.vocabulary_export_open")}</Button>}
            </div>
            {/* A dictionary file shared by its URL: the field's name above it, the button beside it. */}
            <div className={styles.url}>
                <label className={styles.urlField}>{t("realtime.vocabulary_url")}
                    <TextField type="url" inputMode="url" value={url} readOnly={disabled} spellCheck={false} autoComplete="off" maxLength={2048}
                        placeholder="https://example.com/vocabulary.txt"
                        onChange={event => setUrl(event.target.value)} onKeyDown={onUrlKey} /></label>
                <Button disabled={!canFetch} onClick={() => void fetchUrl()}>{t("realtime.vocabulary_url_import")}</Button>
            </div>
            <div role="status" className={problem ? `${styles.status} ${styles.problem}` : styles.status}>{lines.map(line => <p key={line}>{line}</p>)}</div>
        </div>
    );
};
