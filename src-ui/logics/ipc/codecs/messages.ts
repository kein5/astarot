import type { BackendMessage, BackendNotice, NewBackendMessage } from "../../common/useMessage.ts";
import { codec, listOf, nullable, object, optional, string } from "./decode.ts";

// The messages of the conversation log (process_message in native/core/src/controller/messages.rs,
// docs/spec/data-and-persistence.md): the original text and each translation, with the readings
// of its words when they are asked for. The log draws each text and maps its readings
// (MessageContainer.tsx), in the main window and in the VR panel.

// One word's readings (native/translation/src/transliteration): the word, and its hiragana and
// romaji when they are asked for.
const reading = object({ orig: optional(string), hira: optional(string), hepburn: optional(string) });

// A text and its readings. A row of the UI's own (a notice, a message being sent) may have no text.
export const messageText = object({ message: optional(nullable(string)), transliteration: listOf(reading) });

// What a row of the log shows: the original and its translations.
export const messageContent = object({ original: messageText, translations: listOf(messageText) });

// A message the core sends for the log: the user's own speech (/run/transcription_send_mic_message)
// and what was heard or read (/run/transcription_receive_speaker_message,
// /run/transcription_ocr_message). It carries its original; its id is absent when it has none.
export const newMessage = codec<NewBackendMessage>(object({
    id: optional(nullable(string)), original: messageText, translations: optional(listOf(messageText)),
}));

// The answer to a typed message (/run/send_message_box): the message with its translations, the
// id as the UI sent it, or null once the core is shutting down.
export const sentMessage = codec<BackendMessage | null>(nullable(object({
    id: optional(nullable(string)), original: optional(messageText), translations: optional(listOf(messageText)),
    messages: optional(messageContent),
})));

// A notice the core sends for the log: a line the word filter took (/run/word_filter,
// word_filter_took in native/core/src/controller/messages.rs), and a recognition that failed
// (/run/transcription_recognition_error, failure_payload in native/core/src/controller/transcription.rs).
// The log says its code's words for the source, or the core's message (logNoticeWords in
// errors/errorText.ts).
export const logNotice = codec<BackendNotice>(object({
    message: optional(string), error_code: optional(string), cause: optional(string), source: optional(string),
}));
