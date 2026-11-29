import type { RefObject } from "react";

// The elements and callbacks one part of a window lends another (#1331): the settings' scroll box,
// the conversation's scroll to the bottom, the message box, and when typing was last reported.
// They are not state a component draws from, so they are kept outside the atoms.
export interface UiRefs {
    setting_box_scroll_container: RefObject<HTMLElement | null> | null;
    scroll_log_to_bottom: (() => void) | null;
    text_area_ref: RefObject<HTMLTextAreaElement | null> | null;
    last_executed_time_startTyping: number;
}

export const uiRefs: UiRefs = {
    setting_box_scroll_container: null,
    scroll_log_to_bottom: null,
    text_area_ref: null,
    last_executed_time_startTyping: 0,
};
