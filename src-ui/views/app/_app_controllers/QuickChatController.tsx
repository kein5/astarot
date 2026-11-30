import { useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useMessage } from '../../../logics/common/useMessage';
import { useIsBackendReady, useIsOpenedConfigPage, useIsSoftwareUpdating } from '@logics_common';
import type { QuickChatRequest } from '../../../logics/quickChat/bridge';
import type { StdoutResult } from '@useStdoutToPython';
import { useTauriListener } from '../../../logics/common/useTauriListener.ts';

// Sends what Quick Chat hands over, as the main window's own send does. What the Quick Chat page
// shows of the settings (its language, size, font, theme and how it sends) and whether the core is
// ready, the shell reads from the core (src-tauri/src/ui_state.rs, #1352); this window does not
// report them.
export const QuickChatController = () => {
    const { sendMessage } = useMessage();
    const { currentIsBackendReady } = useIsBackendReady();
    const { currentIsSoftwareUpdating } = useIsSoftwareUpdating();
    const { currentIsOpenedConfigPage } = useIsOpenedConfigPage();
    const ready = currentIsBackendReady.data && !currentIsSoftwareUpdating.data && !currentIsOpenedConfigPage.data;
    // Read when the request has been taken, not when it was announced.
    const current = useRef({ ready, sendMessage });
    current.current = { ready, sendMessage };
    const receive = async () => {
        try {
            // Notification payloads are ignored. Only native, label-validated requests can be taken.
            const request = await invoke<QuickChatRequest | null>('quick_chat_take');
            if (!request) return;
            let accepted: StdoutResult = false;
            try { if (current.current.ready) accepted = await current.current.sendMessage(request.message, request.id); }
            finally { await invoke('quick_chat_finish', { id: request.id, accepted: accepted === true }); }
        } catch (error) { console.error('Quick chat handoff failed', error); }
    };
    // A request made before the listener was in place waits to be taken: take it then.
    useTauriListener('quick-chat-requested', receive, {
        onReady: () => { void receive(); },
        onError: error => console.error('Quick chat requests cannot be heard', error),
    });
    return null;
};
