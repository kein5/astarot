import { memo, useState, useEffect, useLayoutEffect, useRef } from "react";
import type { ChangeEvent, KeyboardEvent } from "react";
import { useStore } from "jotai";
import * as styles from "./MessageInputBox.css.ts";
import SendMessageSvg from "@images/send_message.svg?react";
import { useProvidedMessageActions, withHeldLine } from "@logics_common";
import { useSettingValue } from "@logics_configs";
import { useMessageLogScroll } from "@logics_main";
import { useI18n } from "@useI18n";
import { uiRefs, Atom_MessageLogs, useStore_MessageInputValue } from "@store";
import { chatboxOverflowLength } from "../../../../../../logics/common/chatboxLength";
import { CHATBOX_LENGTH_WARNING_ID } from "./ChatboxLengthWarning";
import { LogFontButtons } from "../log_font_buttons/LogFontButtons";
import { Textarea, Tooltip } from "astarot-segal";
import type { MessageLogRow } from "../../../../../../logics/transcription/realtimeCaptionState";

// Enter in the box or a press of the send button. Only a key repeats.
type SubmitEvent = { preventDefault(): void; repeat?: boolean };

// A message the user sent whose words can be recalled into the box.
type RecallableRow = MessageLogRow & { messages: { original: { message: string } } };
const isRecallable = (log: MessageLogRow): log is RecallableRow => log.category === "sent"
    && typeof log.messages?.original?.message === "string";

export const MessageInputBox = memo(function MessageInputBox() {
    const { t } = useI18n();
    // The sent line recalled into the box (Shift+Up), the draft it replaced, and the words the box
    // shows for it.
    const history = useRef<{ id: string; draft: string; shown: string } | null>(null);
    const sending = useRef(false);
    const [pending, setPending] = useState(false);
    const atoms = useStore();
    const { currentMessageInputValue, updateMessageInputValue } = useStore_MessageInputValue();
    // Drawn inside MessageActionsProvider (MessageContainer).
    const { sendMessage, startTyping, stopTyping } = useProvidedMessageActions();

    const currentEnableAutoClearMessageInputBox = useSettingValue("EnableAutoClearMessageInputBox");
    const currentSendMessageButtonType = useSettingValue("SendMessageButtonType");

    const { scrollToBottom } = useMessageLogScroll();

    const log_box_ref = useRef<HTMLTextAreaElement>(null);

    useLayoutEffect(() => {
        uiRefs.text_area_ref = log_box_ref;
    }, []);

    useEffect(() => {
        // Auto-clear and history recall also change the value without onChange.
        if (!currentMessageInputValue.data.trim()) stopTyping();
    }, [currentMessageInputValue.data, stopTyping]);

    useEffect(() => {
        // A line Mic input puts in the box while a sent line is recalled (#1622) waits after the
        // draft too, so that leaving the recall keeps it.
        const selection = history.current, value = currentMessageInputValue.data;
        if (!selection || value === selection.shown) return;
        const shown = selection.shown.trimEnd();
        const added = value.startsWith(shown) ? value.slice(shown.length) : "";
        history.current = { ...selection, shown: value, draft: withHeldLine(selection.draft, added) };
    }, [currentMessageInputValue.data]);

    const onSubmitFunction = async (e: SubmitEvent) => {
        e.preventDefault();
        if (e.repeat || sending.current) return;

        const message = currentMessageInputValue.data;
        if (!message.trim()) {
            stopTyping();
            updateMessageInputValue("");
            return;
        }

        sending.current = true;
        setPending(true);
        history.current = null;
        if (currentEnableAutoClearMessageInputBox.data) updateMessageInputValue("");

        setTimeout(() => {
            scrollToBottom();
        }, 10);

        try {
            await sendMessage(message);
        } finally {
            sending.current = false;
            setPending(false);
        }
    };

    const onChangeFunction = (e: ChangeEvent<HTMLTextAreaElement>) => {
        const value = e.currentTarget.value;
        history.current = null;
        updateMessageInputValue(value);
        value.trim() ? startTyping() : stopTyping();
    };

    const onKeyDownFunction = (e: KeyboardEvent<HTMLTextAreaElement>) => {
        if (e.nativeEvent.isComposing || e.keyCode === 229) return;
        // History is only needed for explicit recall. Incoming captions and
        // translation responses must not subscribe/re-render the composer or
        // rebuild a second copy of the entire sent log after each update.
        if (e.shiftKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
            e.preventDefault();
            const rows = atoms.get(Atom_MessageLogs).data.filter(isRecallable);
            const selection = history.current;
            const index = selection ? rows.findIndex(row => row.id === selection.id) : rows.length;
            // Retention or clearing may remove the selected row between keypresses.
            if (selection && index === -1) {
                updateMessageInputValue(selection.draft);
                history.current = null;
                return;
            }
            const next = index + (e.key === "ArrowUp" ? -1 : 1);
            if (next >= 0 && next < rows.length) {
                const shown = rows[next].messages.original.message;
                history.current = { id: rows[next].id, draft: selection?.draft ?? currentMessageInputValue.data, shown };
                updateMessageInputValue(shown);
            } else if (selection && next >= rows.length) {
                updateMessageInputValue(selection.draft);
                history.current = null;
            }
            return;
        }

        if (currentSendMessageButtonType.data === "show_and_disable_enter_key") return;

        if (e.keyCode === 13 && !e.shiftKey) {
            void onSubmitFunction(e);
        }

    };

    return (
        <div className={styles.container}>
            {/* The log's font size, in sight (#1314, M-8). */}
            <LogFontButtons />
            {/* The composer's frame; the field inside it has none of its own (decided on 2026-11-25). */}
            <div className={styles.message_box_wrapper}>
                <Textarea
                    ref={log_box_ref}
                    inFrame
                    fill
                    className={styles.message_box_input_area}
                    data-message-input=""
                    onChange={onChangeFunction}
                    onBlur={stopTyping}
                    aria-label={t("studio.message_input")}
                    aria-describedby={chatboxOverflowLength(currentMessageInputValue.data) !== null ? CHATBOX_LENGTH_WARNING_ID : undefined}
                    placeholder={t("studio.message_placeholder")}
                    value={currentMessageInputValue.data}
                    onKeyDown={onKeyDownFunction}
                />
            </div>
            {currentSendMessageButtonType.data !== "hide" && (
                <SendMessageButton onSubmitFunction={onSubmitFunction} pending={pending} />
            )}
        </div>
    );
});

const SendMessageButton = ({ onSubmitFunction, pending }: { onSubmitFunction: (e: SubmitEvent) => void; pending: boolean }) => {
    const { t } = useI18n();
    return (
        // An icon: its name is also its tooltip.
        <Tooltip bare placement="top" title={t("studio.send_message")}>
            <button
                className={styles.message_send_button}
                data-message-send=""
                aria-label={t("studio.send_message")}
                type="button"
                disabled={pending}
                aria-busy={pending}
                onClick={onSubmitFunction}
            >
                <SendMessageSvg aria-hidden="true" className={styles.message_send_icon} />
            </button>
        </Tooltip>
    );
};
