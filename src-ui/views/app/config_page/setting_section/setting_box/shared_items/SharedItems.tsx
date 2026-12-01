// Settings that more than one page shows. A page renders the same container,
// so the value and its saving stay in one place; only one page is on screen.
import { useI18n } from "@useI18n";

import {
    useIsOscAvailable,
} from "@logics_common";

import {
    useOthers,
} from "@logics_configs";

import {
    SwitchContainer,
    MessageFormatContainer,
} from "../_templates/Templates";

export const AutoClearMessageInputBoxContainer = () => {
    const { t } = useI18n();
    const { currentEnableAutoClearMessageInputBox, toggleEnableAutoClearMessageInputBox } = useOthers();

    return (
        <SwitchContainer
            setting_id="auto_clear_the_message_box"
            label={t("config_page.others.auto_clear_the_message_box.label")}
            variable={currentEnableAutoClearMessageInputBox}
            toggleFunction={toggleEnableAutoClearMessageInputBox}
        />
    );
};
export const SendOnlyTranslatedMessagesContainer = () => {
    const { t } = useI18n();
    const { currentEnableSendOnlyTranslatedMessages, toggleEnableSendOnlyTranslatedMessages } = useOthers();

    return (
        <SwitchContainer
            setting_id="send_only_translated_messages"
            label={t("config_page.others.send_only_translated_messages.label")}
            variable={currentEnableSendOnlyTranslatedMessages}
            toggleFunction={toggleEnableSendOnlyTranslatedMessages}
        />
    );
};
export const AutoExportMessageLogsContainer = () => {
    const { t } = useI18n();
    const { currentEnableAutoExportMessageLogs, toggleEnableAutoExportMessageLogs } = useOthers();

    return (
        <SwitchContainer
            setting_id="auto_export_message_logs"
            label={t("config_page.others.auto_export_message_logs.label")}
            desc={t("config_page.others.auto_export_message_logs.desc")}
            variable={currentEnableAutoExportMessageLogs}
            toggleFunction={toggleEnableAutoExportMessageLogs}
        />
    );
};
export const VrcMicMuteSyncContainer = () => {
    const { t } = useI18n();
    const { currentEnableVrcMicMuteSync, toggleEnableVrcMicMuteSync } = useOthers();
    const { currentIsOscAvailable, oscUnavailableLabelKey } = useIsOscAvailable();

    const add_warnings = [];
    if (currentIsOscAvailable.data === false) {
        add_warnings.push({
            label: t(oscUnavailableLabelKey),
        });
    }

    return (
        <SwitchContainer
            setting_id="vrc_mic_mute_sync"
            label={t("config_page.others.vrc_mic_mute_sync.label")}
            desc={t("config_page.others.vrc_mic_mute_sync.desc")}
            variable={currentEnableVrcMicMuteSync}
            is_available={currentIsOscAvailable.data}
            add_warnings={add_warnings}
            toggleFunction={toggleEnableVrcMicMuteSync}
        />
    );
};
// Whether the app looks for VRChat on this PC (#1662). Off for uses outside VRChat, such as a
// Discord call: the readouts say the check is off, and no message says "VRChat not found".
export const VrchatPresenceCheckContainer = () => {
    const { t } = useI18n();
    const { currentEnableVrchatPresenceCheck, toggleEnableVrchatPresenceCheck } = useOthers();

    return (
        <SwitchContainer
            setting_id="vrchat_presence_check"
            label={t("config_page.others.vrchat_presence_check.label")}
            desc={t("config_page.others.vrchat_presence_check.desc")}
            variable={currentEnableVrchatPresenceCheck}
            toggleFunction={toggleEnableVrchatPresenceCheck}
        />
    );
};
export const SendMessageToVrcContainer = () => {
    const { t } = useI18n();
    const { currentEnableSendMessageToVrc, toggleEnableSendMessageToVrc } = useOthers();

    return (
        <SwitchContainer
            setting_id="send_message_to_vrc"
            label={t("config_page.others.send_message_to_vrc.label")}
            desc={t("config_page.others.send_message_to_vrc.desc")}
            variable={currentEnableSendMessageToVrc}
            toggleFunction={toggleEnableSendMessageToVrc}
        />
    );
};


export const EnableNotificationVrcSfxContainer = () => {
    const { t } = useI18n();
    const { currentEnableNotificationVrcSfx, toggleEnableNotificationVrcSfx } = useOthers();

    return (
        <SwitchContainer
            setting_id="notification_vrc_sfx"
            label={t("config_page.others.notification_vrc_sfx.label")}
            desc={t("config_page.others.notification_vrc_sfx.desc")}
            variable={currentEnableNotificationVrcSfx}
            toggleFunction={toggleEnableNotificationVrcSfx}
        />
    );
};

export const SendReceivedMessageToVrcContainer = () => {
    const { t } = useI18n();
    const { currentEnableSendReceivedMessageToVrc, toggleEnableSendReceivedMessageToVrc } = useOthers();

    return (
        <SwitchContainer
            setting_id="send_received_message_to_vrc"
            label={t("config_page.others.send_received_message_to_vrc.label")}
            desc={t("config_page.others.send_received_message_to_vrc.desc")}
            variable={currentEnableSendReceivedMessageToVrc}
            toggleFunction={toggleEnableSendReceivedMessageToVrc}
        />
    );
};

export const SendMessageFormatPartsContainer = () => {
    const { t } = useI18n();
    const {
        currentSendMessageFormatParts,
        setSendMessageFormatParts,
    } = useOthers();

    return (
        <MessageFormatContainer
            setting_id="send_message_format"
            label={t("config_page.others.send_message_format.label")}
            desc={t("config_page.others.send_message_format.desc")}
            variable={currentSendMessageFormatParts}
            setFunction={setSendMessageFormatParts}
            format_id="send"
        />
    );
};

export const ReceivedMessageFormatPartsContainer = () => {
    const { t } = useI18n();
    const {
        currentReceivedMessageFormatParts,
        setReceivedMessageFormatParts,
    } = useOthers();

    return (
        <MessageFormatContainer
            setting_id="received_message_format"
            label={t("config_page.others.received_message_format.label")}
            desc={t("config_page.others.received_message_format.desc")}
            variable={currentReceivedMessageFormatParts}
            setFunction={setReceivedMessageFormatParts}
            format_id="received"
        />
    );
};

export const ConvertMessageToRomajiContainer = () => {
    const { t } = useI18n();
    const { currentConvertMessageToRomaji, toggleConvertMessageToRomaji } = useOthers();

    const desc_1 = t("config_page.others.common_convert_message_hiragana_romaji.desc_1");
    const desc_2 = t("config_page.others.common_convert_message_hiragana_romaji.desc_2");
    const desc_romaji = t(
        "config_page.others.convert_message_to_romaji.desc",
        { convert_message_to_hiragana: t("config_page.others.convert_message_to_hiragana.label") }
    );
    const desc = [desc_1, desc_2, desc_romaji].join("\n");

    return (
        <SwitchContainer
            setting_id="convert_message_to_romaji"
            label={t("config_page.others.convert_message_to_romaji.label")}
            desc={desc}
            variable={currentConvertMessageToRomaji}
            toggleFunction={toggleConvertMessageToRomaji}
        />
    );
};

export const ConvertMessageToHiraganaContainer = () => {
    const { t } = useI18n();
    const { currentConvertMessageToHiragana, toggleConvertMessageToHiragana } = useOthers();

    const desc_1 = t("config_page.others.common_convert_message_hiragana_romaji.desc_1");
    const desc_2 = t("config_page.others.common_convert_message_hiragana_romaji.desc_2");
    const desc = [desc_1, desc_2].join("\n");

    return (
        <SwitchContainer
            setting_id="convert_message_to_hiragana"
            label={t("config_page.others.convert_message_to_hiragana.label")}
            desc={desc}
            variable={currentConvertMessageToHiragana}
            toggleFunction={toggleConvertMessageToHiragana}
        />
    );
};
