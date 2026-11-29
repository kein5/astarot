import { useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useI18n } from '@useI18n';
import { useMessage } from '../../../logics/common/useMessage';
import { useIsBackendReady, useIsOpenedConfigPage, useIsSoftwareUpdating } from '@logics_common';
import { useAppearance, useOthers } from '@logics_configs';
import type { QuickChatRequest } from '../../../logics/quickChat/bridge';
import { themeSetting } from '../../../logics/theme/themes.ts';
import type { StdoutResult } from '@useStdoutToPython';
import { useTauriListener } from '../../../logics/common/useTauriListener.ts';

export const QuickChatController = () => {
    const { sendMessage } = useMessage();
    const { i18n } = useI18n();
    const { currentIsBackendReady } = useIsBackendReady();
    const { currentIsSoftwareUpdating } = useIsSoftwareUpdating();
    const { currentIsOpenedConfigPage } = useIsOpenedConfigPage();
    const { currentSendMessageButtonType, currentUiScaling, currentSelectedFontFamily, currentTheme } = useAppearance();
    const { currentEnableAutoClearMessageInputBox } = useOthers();
    const ready = currentIsBackendReady.data && !currentIsSoftwareUpdating.data && !currentIsOpenedConfigPage.data;
    const savedTheme = JSON.stringify(currentTheme?.data ?? null);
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
    useEffect(() => {
        invoke('quick_chat_configure', { context: { ready: !!ready, language: i18n.language,
            ui_scaling: currentUiScaling.data, font_family: currentSelectedFontFamily.data,
            theme: themeSetting(JSON.parse(savedTheme)),
            enter_to_send: currentSendMessageButtonType.data !== 'show_and_disable_enter_key',
            clear_on_send: !!currentEnableAutoClearMessageInputBox.data } }).catch(console.error);
    }, [ready, i18n.language, currentSendMessageButtonType.data, currentEnableAutoClearMessageInputBox.data,
        currentUiScaling.data, currentSelectedFontFamily.data, savedTheme]);
    return null;
};
