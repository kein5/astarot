// Saved phrases (#445): eight slots of text the user writes once and sends again with one press.
// A slot's phrase goes out as typed text does (useMessage.sendMessage): translated, to the chatbox
// and read aloud by the switches and settings in force. It is sent from the slot's hotkey (the
// slot's id in HOTKEYS) or from the tray companion's control panel.
//
// The core keeps them as SAVED_PHRASES: { slot id: { text } } (native/core/src/config/schema.rs,
// SAVED_PHRASE_IDS lists the same ids). A set names the slots it changes; the core keeps the others.
//
// No hooks here: the settings page, the hotkeys and the control panel read the same helpers.

export const SAVED_PHRASE_IDS = Object.freeze([
    "saved_phrase_1", "saved_phrase_2", "saved_phrase_3", "saved_phrase_4",
    "saved_phrase_5", "saved_phrase_6", "saved_phrase_7", "saved_phrase_8",
] as const);
export type SavedPhraseId = (typeof SAVED_PHRASE_IDS)[number];
export type SavedPhrase = { readonly text: string };
export type SavedPhrases = Readonly<Record<SavedPhraseId, SavedPhrase>>;

// The longest phrase the core keeps, in characters (SAVED_PHRASE_MAX_CHARS).
export const SAVED_PHRASE_MAX_CHARS = 500;
// The longest label the control panel takes (MAX_LABEL in src-tauri/src/companion.rs).
export const SAVED_PHRASE_LABEL_MAX_CHARS = 80;

export const EMPTY_SAVED_PHRASES: SavedPhrases = Object.freeze(Object.fromEntries(
    SAVED_PHRASE_IDS.map(id => [id, Object.freeze({ text: "" })])) as Record<SavedPhraseId, SavedPhrase>);

export const isSavedPhraseId = (id: unknown): id is SavedPhraseId =>
    typeof id === "string" && (SAVED_PHRASE_IDS as readonly string[]).includes(id);

// The slot's number as the settings and the control panel show it: 1 to 8.
export const savedPhraseNumber = (id: SavedPhraseId): number => SAVED_PHRASE_IDS.indexOf(id) + 1;

// The slot's phrase as saved, or "" for a slot without one and before the core has answered.
export const savedPhraseText = (phrases: unknown, id: SavedPhraseId): string => {
    if (phrases === null || typeof phrases !== "object") return "";
    const slot = (phrases as Record<string, unknown>)[id];
    if (slot === null || typeof slot !== "object") return "";
    const text = (slot as Record<string, unknown>).text;
    return typeof text === "string" ? text : "";
};

// A slot has a phrase to send: not empty once trimmed, as sendMessage takes it.
export const hasSavedPhrase = (phrases: unknown, id: SavedPhraseId): boolean => savedPhraseText(phrases, id).trim() !== "";

// The slots with a phrase to send, in their order.
export const filledSavedPhrases = (phrases: unknown): { id: SavedPhraseId; text: string }[] =>
    SAVED_PHRASE_IDS.filter(id => hasSavedPhrase(phrases, id)).map(id => ({ id, text: savedPhraseText(phrases, id) }));

// What the control panel shows of a phrase: one line, at most SAVED_PHRASE_LABEL_MAX_CHARS
// characters, cut with an ellipsis.
export const savedPhraseLabel = (text: string, max = SAVED_PHRASE_LABEL_MAX_CHARS): string => {
    const line = text.replace(/\s+/gu, " ").trim();
    const characters = [...line];
    return characters.length <= max ? line : `${characters.slice(0, max - 1).join("").trimEnd()}…`;
};

// The request that changes one slot.
export const savedPhraseRequest = (id: SavedPhraseId, text: string): Partial<Record<SavedPhraseId, SavedPhrase>> =>
    ({ [id]: { text } });

// Why the core would refuse a phrase, or null: it keeps one line of at most
// SAVED_PHRASE_MAX_CHARS characters (counted as the core counts them, by code point).
export type SavedPhraseProblem = "too_long" | "line_break";
export const savedPhraseProblem = (text: string): SavedPhraseProblem | null => {
    if (/\p{Cc}/u.test(text)) return "line_break";
    return [...text].length > SAVED_PHRASE_MAX_CHARS ? "too_long" : null;
};

// What sends a phrase: the main window publishes its own on every render (SavedPhrasesController),
// so a hotkey or the control panel sends with the state of the moment it is pressed. null before
// the main window has rendered, and in the other windows.
export type SavedPhraseSender = (id: SavedPhraseId) => boolean;
export const savedPhraseActions: { send: SavedPhraseSender | null } = { send: null };

// Sends the slot's phrase with `send` (sendMessage): false when the slot has none or sending
// cannot start now, so nothing went out.
export const sendSavedPhrase = (
    phrases: unknown,
    id: unknown,
    ready: boolean,
    send: (text: string) => unknown,
): boolean => {
    if (!ready || !isSavedPhraseId(id) || !hasSavedPhrase(phrases, id)) return false;
    send(savedPhraseText(phrases, id));
    return true;
};
