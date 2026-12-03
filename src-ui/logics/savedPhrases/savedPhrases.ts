// Saved phrases (#445): eight slots of text the user writes once and sends again with one press.
// A slot's phrase goes out as typed text does (useMessage.sendMessage): translated, to the chatbox
// and read aloud by the switches and settings in force. It is sent from the slot's hotkey (the
// slot's id in HOTKEYS) or from the tray companion's control panel.
//
// A slot may also have audio (#1746, the playback deck): a WAV file the user chose, which the core
// copied for the slot, or the phrase's own speech recorded after the voice changer
// (savedPhraseRecording.ts). It plays in place of reading the phrase aloud, by the same switches,
// and never through the voice conversion again; the phrase's words still go everywhere else. A
// slot with audio and no words only plays it.
//
// The core keeps them as SAVED_PHRASES: { slot id: { text, audio? } } (native/core/src/config/schema.rs,
// SAVED_PHRASE_IDS lists the same ids). A set names the slots it changes; the core keeps the others,
// and every slot's audio, which changes only through its own endpoints.
//
// No hooks here: the settings page, the hotkeys and the control panel read the same helpers.

export const SAVED_PHRASE_IDS = Object.freeze([
    "saved_phrase_1", "saved_phrase_2", "saved_phrase_3", "saved_phrase_4",
    "saved_phrase_5", "saved_phrase_6", "saved_phrase_7", "saved_phrase_8",
] as const);
export type SavedPhraseId = (typeof SAVED_PHRASE_IDS)[number];
// A slot's audio as the core keeps it: its file in the core's folder, where it came from and how
// long it plays, with the name of the file the user chose, or the words it was recorded from and
// whether the voice changer converted it.
export type SavedPhraseAudio =
    | { readonly file: string; readonly source: "file"; readonly name: string; readonly ms: number }
    | { readonly file: string; readonly source: "recording"; readonly text: string; readonly converted: boolean; readonly ms: number };
export type SavedPhrase = { readonly text: string; readonly audio?: SavedPhraseAudio };
export type SavedPhrases = Readonly<Record<SavedPhraseId, SavedPhrase>>;

// The longest phrase the core keeps, in characters (SAVED_PHRASE_MAX_CHARS).
export const SAVED_PHRASE_MAX_CHARS = 500;
// The longest label the control panel takes (MAX_LABEL in src-tauri/src/companion.rs).
export const SAVED_PHRASE_LABEL_MAX_CHARS = 80;
// The kinds of file a slot's audio can be (astarot_tts::Clip reads WAV only), and its longest length
// in seconds (SAVED_PHRASE_AUDIO_MAX_MS in the core).
export const SAVED_PHRASE_AUDIO_EXTENSIONS = Object.freeze(["wav"]);
export const SAVED_PHRASE_AUDIO_MAX_SECONDS = 30;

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

// The slot's audio as saved, or null for a slot without it and before the core has answered.
export const savedPhraseAudio = (phrases: unknown, id: SavedPhraseId): SavedPhraseAudio | null => {
    if (phrases === null || typeof phrases !== "object") return null;
    const slot = (phrases as Record<string, unknown>)[id];
    if (slot === null || typeof slot !== "object") return null;
    const audio = (slot as Record<string, unknown>).audio;
    if (audio === null || typeof audio !== "object") return null;
    const { file, source, name, text, converted, ms } = audio as Record<string, unknown>;
    if (typeof file !== "string" || typeof ms !== "number") return null;
    if (source === "file" && typeof name === "string") return { file, source, name, ms };
    if (source === "recording" && typeof text === "string" && typeof converted === "boolean") return { file, source, text, converted, ms };
    return null;
};

// A recording made from other words than the phrase has now: it says what it said then.
export const savedPhraseRecordingStale = (audio: SavedPhraseAudio | null, text: string): boolean =>
    audio?.source === "recording" && audio.text.trim() !== text.trim();

// The codes the core refuses a slot's audio with (native/core/src/controller/saved_phrases.rs and
// astarot_tts::ClipError), each said in its own words (config_page.saved_phrases.audio.errors);
// anything else is "failed".
export const SAVED_PHRASE_AUDIO_ERRORS = Object.freeze([
    "saved_phrases_off", "saved_phrase_audio_request_invalid", "saved_phrase_audio_unreadable", "saved_phrase_audio_unsupported",
    "saved_phrase_audio_empty", "saved_phrase_audio_too_long", "saved_phrase_audio_too_large", "saved_phrase_audio_write_failed",
    "saved_phrase_audio_missing", "saved_phrase_audio_muted", "saved_phrase_audio_speech_off", "saved_phrase_audio_stopped",
] as const);
export type SavedPhraseAudioError = (typeof SAVED_PHRASE_AUDIO_ERRORS)[number] | "failed";
export const savedPhraseAudioError = (code: unknown): SavedPhraseAudioError =>
    (SAVED_PHRASE_AUDIO_ERRORS as readonly unknown[]).includes(code) ? code as SavedPhraseAudioError : "failed";

// How long a slot's audio plays, in seconds with one decimal, as the settings say it.
export const savedPhraseAudioSeconds = (audio: SavedPhraseAudio): string => (Math.max(audio.ms, 100) / 1000).toFixed(1);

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

// Sends the slot's phrase with `send` (sendMessage), naming the slot when its audio plays in place
// of reading the words aloud (#1746), or plays the audio of a slot without words with `play`: false
// when the slot has neither or sending cannot start now, so nothing went out.
export const sendSavedPhrase = (
    phrases: unknown,
    id: unknown,
    ready: boolean,
    send: (text: string, audioOf: SavedPhraseId | null) => unknown,
    play: (id: SavedPhraseId) => unknown = () => undefined,
): boolean => {
    if (!ready || !isSavedPhraseId(id)) return false;
    const audio = savedPhraseAudio(phrases, id) !== null;
    if (hasSavedPhrase(phrases, id)) {
        send(savedPhraseText(phrases, id), audio ? id : null);
        return true;
    }
    if (!audio) return false;
    play(id);
    return true;
};
