import { useResizable } from "react-resizable-layout";
import type { SeparatorProps } from "react-resizable-layout";
import { memo, useRef, useEffect, useState, startTransition, type Ref } from "react";
import * as styles from "./MessageContainer.css.ts";
import { LogBox } from "./log_box/LogBox";
import { MessageLogSettingsContainer } from "./message_log_settings_container/MessageLogSettingsContainer";
import { MessageInputBox } from "./message_input_box/MessageInputBox";
import { ChatboxLengthWarning } from "./message_input_box/ChatboxLengthWarning";
import { useMessageInputBoxRatio } from "@logics_main";
import { MessageActionsProvider } from "@logics_common";
import { VrchatLogLine } from "../../../others/vrchat_presence/VrchatLogLine";

export const MessageContainer = memo(function MessageContainer() {
    const { currentMessageInputBoxRatio, asyncSetMessageInputBoxRatio } = useMessageInputBoxRatio();
    // The input box's height in percent of the column. It starts at the ratio already known (the
    // saved one, or the store's default until it arrives), not at the stylesheet's own height: the
    // log above would otherwise jump once the first frame is drawn (#912).
    const [ui_message_box_ratio, setUiMessageBoxRatio] = useState<number | false>(() => currentMessageInputBoxRatio.data ?? false);
    const [is_hovered, setIsHovered] = useState(false);

    const container_ref = useRef<HTMLDivElement>(null);
    const separator_ref = useRef<HTMLDivElement>(null);
    const log_box_ref = useRef<HTMLDivElement>(null);
    const message_input_box_wrapper_ref = useRef<HTMLDivElement>(null);

    const calculateMessageInputBoxRatio = (position: number) => {
        if (log_box_ref.current && message_input_box_wrapper_ref.current && separator_ref.current && container_ref.current) {
            const container_padding_bottom = parseFloat(
                window.getComputedStyle(container_ref.current).paddingBottom
            );
            const total_height =
                log_box_ref.current.offsetHeight +
                separator_ref.current.offsetHeight * 2 +
                message_input_box_wrapper_ref.current.offsetHeight;
            const adjusted_position = position - container_padding_bottom;
            const message_box_ratio = (adjusted_position / total_height) * 100;
            return message_box_ratio;
        }
        console.warn("References not ready for calculation");
        return 10; // Default initial height percentage
    };

    const asyncSaveRatio = (position: number) => {
        if (position > 0) {
            asyncSetMessageInputBoxRatio(calculateMessageInputBoxRatio(position));
        }
    };

    const { position, separatorProps } = useResizable({
        axis: "y",
        reverse: true,
    });

    useEffect(() => {
        if (position > 0) {
            setUiMessageBoxRatio(calculateMessageInputBoxRatio(position));
            const timeout = setTimeout(() => {
                asyncSaveRatio(position);
            }, 200);
            return () => clearTimeout(timeout);
        }
    }, [position]);

    // The saved height arrives from the core, and it is drawn as a transition. React 19 draws
    // waiting updates along with a flushSync, and virtua flushes synchronously in the
    // ResizeObserver callback where it measures the log: drawn there, the new height resizes the
    // log inside that callback, and the browser reports "ResizeObserver loop completed with
    // undelivered notifications". A flushSync leaves a transition for later.
    useEffect(() => {
        startTransition(() => setUiMessageBoxRatio(currentMessageInputBoxRatio.data));
    }, [currentMessageInputBoxRatio]);

    return (
        <MessageActionsProvider>
        <div className={styles.container} ref={container_ref}>
            {/* While no VRChat with OSC on is found, the step that turns it on stays above the log (#1515). */}
            <VrchatLogLine className={styles.vrchat_line} />
            <div
                className={styles.log_box_resize_wrapper}
                ref={log_box_ref}
                onMouseOver={() => setIsHovered(true)}
                onMouseLeave={() => setIsHovered(false)}
            >
                <LogBox />
                <MessageLogSettingsContainer to_visible_toggle_bar={is_hovered} />
            </div>
            <Separator {...separatorProps} ref={separator_ref} />
            <ChatboxLengthWarning />
            <div
                className={styles.message_box_resize_wrapper}
                ref={message_input_box_wrapper_ref}
                style={{ height: `${ui_message_box_ratio}%` }}
            >
                <MessageInputBox />
            </div>
        </div>
        </MessageActionsProvider>
    );
});

// The ref is one of the props, as React 19 passes it, and goes on to the <div> with the rest.
const Separator = (props: SeparatorProps & { ref?: Ref<HTMLDivElement> }) => (
    <div tabIndex={0} className={styles.separator} {...props}>
        <span className={styles.separator_line}></span>
    </div>
);
