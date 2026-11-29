import {
    uiRefs,
    useStore_MessageLogs,
    useStore_MessageInputValue,
    Atom_MessageLogs,
} from "@store";
import type { AtomState } from "@store";

import { useStore } from "jotai";
import { realtimeStateAtom, realtimeRetiredAtom } from "../transcription/useRealtimeASR";
import { applyRealtimeCaption } from "../transcription/realtimeCaptionState";
import type { CaptionMessage, MessageLogContent, MessageLogRow, RealtimeCaptionPayload } from "../transcription/realtimeCaptionState";
import { keepRecentLogs } from "./messageLogLimit";

import { useStdoutToPython } from "@useStdoutToPython";
import type { StdoutResult } from "@useStdoutToPython";
import { useI18n } from "@useI18n";

// A message of the backend for the log: the user's own (sent) or someone else's (received).
// The texts are declared as the core sends them (docs/spec/data-and-persistence.md,
// 「メッセージ」) and shown as they come; nothing here checks them.
export interface BackendMessage {
    id?: string;
    source?: unknown;
    original?: CaptionMessage;
    translations?: CaptionMessage[];
    delivery_reason?: unknown;
    // A whole row's text at once, which replaces the row's own.
    messages?: MessageLogContent;
}

// A new message carries its original text; an answer to a send can leave it out.
export type NewBackendMessage = BackendMessage & { original: CaptionMessage };

// A notice for the log: a recognition failure or a filtered word. `error_code` and `cause`
// name a locale text; `message` is the sidecar's English text.
export interface BackendNotice {
    cause?: unknown;
    error_code?: unknown;
    source?: unknown;
    message?: string;
}

const COOLDOWN = 2000; // 2 seconds

export const useMessage = () => {
    const { t, i18n } = useI18n();
    const { currentMessageLogs, updateMessageLogs } = useStore_MessageLogs();
    const { currentMessageInputValue, updateMessageInputValue } = useStore_MessageInputValue();
    const { asyncStdoutToPython } = useStdoutToPython();
    const atoms = useStore();

    const addMessageLog = (message_object: MessageLogRow) => {
        updateMessageLogs((current) => keepRecentLogs([...current.data, message_object]));
    };

    const failSentMessageLog = (payload?: { id?: unknown } | null) => {
        // Legacy terminal errors have no request ID. In that case all pending
        // typed sends are uncertain; realtime rows have their own outcomes.
        updateMessageLogs(current => current.data.map(item => item.category === "sent" && item.status === "pending"
            && !item.realtime
            && (payload?.id === undefined || item.id === payload.id) ? { ...item, status: "failed" } : item));
    };

    const sendMessage = async (message: unknown, uuid: string = crypto.randomUUID()): Promise<StdoutResult> => {
        // Reset before validation/transport so empty and failed sends also stop typing.
        stopTyping();
        if (typeof message !== "string" || !message.trim()) return false;
        const send_message_object = {
            id: uuid,
            message: message,
        };
        addMessageLog({
            id: uuid,
            category: "sent",
            status: "pending",
            created_at: generateTimeData(),
            messages: {
                original: { message: message, transliteration: [] },
                translations: [],
            },
        });
        // Add before sending: even an immediate response must find its row.
        try {
            const sent = await asyncStdoutToPython("/run/send_message_box", send_message_object);
            if (sent === false) failSentMessageLog({ id: uuid });
            return sent;
        } catch {
            failSentMessageLog({ id: uuid });
            return false;
        }
    };

    const addSystemMessageLog = (message: string | undefined) => {
        const uuid = crypto.randomUUID();
        const date = generateTimeData();

        addMessageLog({
            id: uuid,
            category: "system",
            status: "system",
            created_at: date,
            messages: {
                original: { message: message, transliteration: [] },
                translations: [],
            },
        });
    };

    // A recognition failure names its code; the sidecar's `message` is English.
    // The context picks the microphone or speaker wording when there is one. When the
    // engine said why it failed (`cause`: a refused key, a rate limit, a timeout, a server
    // error), that text is shown instead of the general one.
    const addSystemMessageLog_FromBackend = (payload: BackendNotice | null | undefined) => {
        const known = (code: unknown): code is string => typeof code === "string" && /^[A-Z0-9_]+$/.test(code) && !!i18n?.exists(`backend_errors.${code}`);
        const code = [payload?.cause, payload?.error_code].find(known);
        addSystemMessageLog(code ? t(`backend_errors.${code}`, { context: payload?.source }) : payload?.message);
    };

    const updateSentMessageLogById = (payload: BackendMessage | null | undefined) => {
        // Once shutting down, the backend answers a send with null: no row to update.
        if (payload?.id === undefined) return;
        updateMessageLogs(updateItemById(payload.id, payload));
    };

    const addSentMessageLog = (payload: NewBackendMessage) => {
        const message_object = generateMessageObject(payload, "sent");
        addMessageLog(message_object);
    };

    const addReceivedMessageLog = (payload: NewBackendMessage) => {
        const message_object = generateMessageObject(payload, "received");
        addMessageLog(message_object);
    };

    const updateRealtimeCaption = (payload: RealtimeCaptionPayload | null | undefined) => {
        let active = atoms.get(realtimeStateAtom);
        const owner = payload ? active[payload.source] : undefined;
        // The first caption can beat the first ready-state poll. It may bind
        // only the already accepted backend generation, never revive a stop.
        if (payload && payload.state !== "outcome" && owner?.requested && owner.generation === payload.generation && !owner.namespace) {
            active = { ...active, [payload.source]: { ...owner, namespace: payload.namespace } };
            atoms.set(realtimeStateAtom, active);
        }
        const logs = atoms.get(Atom_MessageLogs);
        const before = { rows: logs.data, retired: atoms.get(realtimeRetiredAtom) };
        const after = applyRealtimeCaption(before, payload, active);
        if (after !== before) {
            atoms.set(Atom_MessageLogs, { ...logs, state: "ok", data: keepRecentLogs(after.rows) });
            atoms.set(realtimeRetiredAtom, after.retired);
        }
    };

    const startTyping = () => {
        const now = Date.now();
        if (now - uiRefs.last_executed_time_startTyping >= COOLDOWN) {
            uiRefs.last_executed_time_startTyping = now;
            asyncStdoutToPython("/run/typing_message_box");
        }
    };

    const stopTyping = () => {
        // A best-effort indicator reset must not prevent sending or settling a row.
        try {
            Promise.resolve(asyncStdoutToPython("/run/stop_typing_message_box")).catch(() => {});
        } catch { /* The transport can also fail before returning a promise. */ }
    };

    return {
        currentMessageLogs,
        sendMessage,
        addSystemMessageLog,
        addSystemMessageLog_FromBackend,
        updateSentMessageLogById,
        failSentMessageLog,
        addSentMessageLog,
        addReceivedMessageLog,
        updateRealtimeCaption,

        currentMessageInputValue,
        updateMessageInputValue,

        startTyping,
        stopTyping,
    };
};

const generateTimeData = () => {
    return new Date().toLocaleTimeString(
        "ja-JP",
        { hour12: false, hour: "2-digit", minute: "2-digit" }
    );
};

// Why a message of the user's own stayed out of the chatbox although nothing failed
// ("vrchat_off": sending to VRChat is switched off). Absent on every other row.
const deliveryReason = (data: { delivery_reason?: unknown } | null | undefined) =>
    typeof data?.delivery_reason === "string" ? { delivery_reason: data.delivery_reason } : {};

const generateMessageObject = (data: NewBackendMessage, category: "sent" | "received", status = "ok"): MessageLogRow => {
    return {
        id: data.id ?? crypto.randomUUID(),
        created_at: generateTimeData(),
        category: category,
        status: status,
        source: data.source,
        ...deliveryReason(data),
        messages: {
            original: data.original,
            translations: data.translations ?? [],
        },
    };
};

const updateItemById = (id: string, updated_data: BackendMessage) => (current_items: AtomState<MessageLogRow[]>): MessageLogRow[] => {
    return current_items.data.map(item => {
        if (item.id === id) {
            if (updated_data.messages) {
                return { ...item, ...updated_data, created_at: item.created_at };
            }
            return {
                ...item,
                status: "ok",
                ...deliveryReason(updated_data),
                messages: {
                    ...item.messages,
                    original: updated_data.original ?? item.messages?.original,
                    translations: updated_data.translations ?? item.messages?.translations,
                },
            };
        }
        return item;
    });
};
