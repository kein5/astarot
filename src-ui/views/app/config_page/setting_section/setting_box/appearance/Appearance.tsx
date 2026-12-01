import { createLanguageNames } from "../../../../../../logics/common/languageNames.ts";
import { LOG_FONT_SIZE } from "../../../../../../logics/main/logFontSize.ts";
import { useI18n } from "@useI18n";
import * as styles from "./Appearance.css.ts";
import { ThemeContainer } from "./ThemePicker";
import { SystemTray, TrayCompanion } from "./TrayCompanion";
import { ui_configs } from "@ui_configs";
import { useStore_SelectableFontFamilyList } from "@store";

import {
    useWindow,
} from "@logics_common";

import {
    useAppearance,
} from "@logics_configs";

import {
    SliderContainer,
    DropdownMenuContainer,
    RadioButtonContainer,
    SwitchContainer,
} from "../_templates/Templates";

import {
    SectionLabelComponent,
} from "../_components";
import { AdvancedSection } from "../_components/advanced_section/AdvancedSection";
import { HintDescriptions } from "../_components/hint/Hint";
import { usePresetScope } from "../../../../../../logics/configs/usePresetScope.ts";
import type { DropdownSelection } from "../_components/dropdown_menu/DropdownMenu";

import {
    AutoClearMessageInputBoxContainer,
    ConvertMessageToHiraganaContainer,
    ConvertMessageToRomajiContainer,
} from "../shared_items/SharedItems";

export const Appearance = () => {
    const { t } = useI18n();
    const { currentMessageLogUiScaling, currentTransparency } = useAppearance();

    // The language and the size of the whole window are what a first start may need; the rest
    // is set once to taste, in 「詳細設定」 (#554). The theme (#965) is drawn as its colours, so
    // it stays in sight with them. The system tray, where the app lives in every run, and the
    // hexagram overlay, which has a switch, are two sections of their own outside 「詳細設定」
    // (#355, decided on 2026-11-29).
    // The uses picked (#1571): in VR the hexagram at a screen edge, a desktop interaction, goes into
    // 「詳細設定」 unless it is on (the system tray stays: the app lives there in every run, #1453).
    // Captions and reading support takes the log's text size, the font and the reading aids out of
    // 「詳細設定」. "Everything" shows the page as it was.
    const scope = usePresetScope();
    const legible = scope.accessibility;
    // Reviewed against #614: the rows' descriptions are their labels' hints.
    return (
        <HintDescriptions>
        <div className={styles.container}>
            <div>
                <SectionLabelComponent label={t("config_page.appearance.section_label_display")} />
                <UiLanguageContainer />
                <UiScalingContainer />
                <ThemeContainer />
            </div>
            {legible && <div>
                <SectionLabelComponent sub label={t("config_page.appearance.section_label_display_more")} />
                <MessageLogUiScalingContainer />
                <FontFamilyContainer />
            </div>}
            {legible && <div>
                <SectionLabelComponent sub label={t("config_page.others.section_label_reading_aids")} />
                <ConvertMessageToHiraganaContainer />
                <ConvertMessageToRomajiContainer />
            </div>}
            <SystemTray />
            {scope.hexagram && <TrayCompanion />}
            <AdvancedSection status={t("config_page.advanced_status.appearance", {
                log: currentMessageLogUiScaling.data ?? "-", transparency: currentTransparency.data ?? "-" })}>
                {!scope.hexagram && <TrayCompanion />}
                <div>
                    <SectionLabelComponent sub label={t("config_page.appearance.section_label_display_more")} />
                    {!legible && <MessageLogUiScalingContainer />}
                    {!legible && <FontFamilyContainer />}
                    <TransparencyContainer />
                </div>
                <div>
                    <SectionLabelComponent sub label={t("config_page.appearance.section_label_send_buttons")} />
                    <SendMessageButtonTypeContainer />
                    <ShowResendButtonContainer />
                    <AutoClearMessageInputBoxContainer />
                </div>
                {!legible && <div>
                    <SectionLabelComponent sub label={t("config_page.others.section_label_reading_aids")} />
                    <ConvertMessageToHiraganaContainer />
                    <ConvertMessageToRomajiContainer />
                </div>}
            </AdvancedSection>
        </div>
        </HintDescriptions>
    );
};

const UiLanguageContainer = () => {
    const { t, i18n } = useI18n();
    const { currentUiLanguage, setUiLanguage } = useAppearance();

    const is_not_en_lang = currentUiLanguage.data !== "en" && currentUiLanguage.data !== undefined;
    return (
        <RadioButtonContainer
            setting_id="ui_language"
            // i18n-exempt: in English on purpose, so someone who cannot read the current language finds this setting
            label={is_not_en_lang ? "UI Language" : t("config_page.appearance.ui_language.label")}
            desc={is_not_en_lang ? t("config_page.appearance.ui_language.label") : false}
            // The label in the current language, not an explanation: it stays beside "UI Language".
            keep_desc
            selectFunction={setUiLanguage}
            name="ui_language"
            options={createLanguageNames(i18n.language).uiOptions(ui_configs.selectable_ui_languages)}
            checked_variable={currentUiLanguage}
        />
    );
};

const UiScalingContainer = () => {
    const { t } = useI18n();
    const { currentUiScaling, setUiScaling } = useAppearance();
    const { asyncUpdateBreakPoint } = useWindow();

    return (
        <SliderContainer
            setting_id="ui_size"
            label={t("config_page.appearance.ui_size.label")}
            valueLabelFormat="value %"
            state={currentUiScaling.state}
            variable={currentUiScaling.data}
            setterFunction={setUiScaling}
            postUpdateAction={asyncUpdateBreakPoint}
            min={40}
            max={200}
            step={10}
            show_label_values={[40, 60, 80, 100, 120, 140, 160, 180, 200]}
        />
    );
};


export const MessageLogUiScalingContainer = () => {
    const { t } = useI18n();
    const { currentMessageLogUiScaling, setMessageLogUiScaling } = useAppearance();

    return (
        <SliderContainer
            setting_id="textbox_ui_size"
            label={t("config_page.appearance.textbox_ui_size.label")}
            valueLabelFormat="value %"
            state={currentMessageLogUiScaling.state}
            variable={currentMessageLogUiScaling.data}
            setterFunction={setMessageLogUiScaling}
            // The same range and step as A− and A＋ beside the composer (#1314, M-8).
            min={LOG_FONT_SIZE.min}
            max={LOG_FONT_SIZE.max}
            step={LOG_FONT_SIZE.step}
            show_label_values={[40, 60, 80, 100, 120, 140, 160, 180, 200]}
        />
    );
};

const SendMessageButtonTypeContainer = () => {
    const { t } = useI18n();
    const { currentSendMessageButtonType, setSendMessageButtonType } = useAppearance();

    return (
        <RadioButtonContainer
            setting_id="send_message_button_type"
            label={t("config_page.appearance.send_message_button_type.label")}
            selectFunction={setSendMessageButtonType}
            name="send_message_button_type"
            options={[
                { id: "hide", label: t("config_page.appearance.send_message_button_type.hide") },
                { id: "show", label: t("config_page.appearance.send_message_button_type.show") },
                { id: "show_and_disable_enter_key", label: t("config_page.appearance.send_message_button_type.show_and_disable_enter_key") },
            ]}
            checked_variable={currentSendMessageButtonType}
            column={true}
        />
    );
};

const ShowResendButtonContainer = () => {
    const { t } = useI18n();
    const { currentShowResendButton, toggleShowResendButton } = useAppearance();

    return (
        <SwitchContainer
            setting_id="show_resend_button"
            label={t("config_page.appearance.show_resend_button.label")}
            desc={t("config_page.appearance.show_resend_button.desc")}
            variable={currentShowResendButton}
            toggleFunction={toggleShowResendButton}
        />
    );
};

const FontFamilyContainer = () => {
    const { t } = useI18n();
    const { currentSelectedFontFamily, setSelectedFontFamily } = useAppearance();

    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedFontFamily(selected_data.selected_id);
    };
    const { currentSelectableFontFamilyList } = useStore_SelectableFontFamilyList();
    // A saved font missing from this system (the default is a Windows font)
    // is listed with a note, since the UI is drawn with a fallback instead.
    const fonts = currentSelectableFontFamilyList.data;
    const selected = currentSelectedFontFamily.data;
    const list = selected && Object.keys(fonts).length && !(selected in fonts)
        ? { [selected]: t("config_page.appearance.font_family.not_installed", { name: selected }), ...fonts }
        : fonts;

    return (
        <DropdownMenuContainer
            setting_id="font_family"
            dropdown_id="font_family"
            label={t("config_page.appearance.font_family.label")}
            selected_id={currentSelectedFontFamily.data}
            list={list}
            selectFunction={selectFunction}
            state={currentSelectedFontFamily.state}
        />
    );
};

const TransparencyContainer = () => {
    const { t } = useI18n();
    const { currentTransparency, setTransparency } = useAppearance();

    return (
        <SliderContainer
            setting_id="transparency"
            label={t("config_page.appearance.transparency.label")}
            desc={t("config_page.appearance.transparency.desc")}
            valueLabelFormat="value %"
            state={currentTransparency.state}
            variable={currentTransparency.data}
            setterFunction={setTransparency}
            min={40}
            max={100}
            step={1}
            marks_step={10}
            show_label_values={[40, 50, 60, 70, 80, 90, 100]}
        />
    );
};