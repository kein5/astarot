import * as styles from "./SidebarSection.css.ts";
import { useEffect, useId, useState } from "react";
import type { ReactElement } from "react";
import clsx from "clsx";
import { useI18n } from "@useI18n";
import {
    useStore_SelectedConfigTabId,
    useStore_IsBreakPoint,
} from "@store";
import { useUsagePresets, useSettingValue } from "@logics_configs";

import MicSvg from "@images/mic.svg?react";
import TtsSpeakerSvg from "@images/tts_speaker.svg?react";
import VoiceConversionSvg from "@images/voice_conversion.svg?react";
import AppearanceSvg from "@images/mui_palette.svg?react";
import TranslationSvg from "@images/translation.svg?react";
import GraphicEqSvg from "@images/mui_graphic_eq.svg?react";
import HMDSvg from "@images/mui_head_mounted_device.svg?react";
import KeyboardAltSvg from "@images/mui_keyboard_alt.svg?react";
import CodeBlocksSvg from "@images/mui_code_blocks.svg?react";
import ScienceSvg from "@images/mui_science.svg?react";
import RefreshSvg from "@images/refresh.svg?react";
import ChatTranscribeSvg from "@images/chat_transcribe.svg?react";
import DocumentScannerSvg from "@images/mui_document_scanner.svg?react";
import TalkAiSvg from "@images/talk_ai.svg?react";
import SendMessageSvg from "@images/send_message.svg?react";
import ArrowDownSvg from "@images/narrow_arrow_down.svg?react";

import vrct_vox_icon from "@images/brand/icon-small.svg";

import { VersionLabel } from "../version_label/VersionLabel";
import { splitFeatureLabel } from "../../../../logics/common/featureLabel.ts";
import { isTabAvailable, visibleMenuGroups } from "../../../../logics/configs/settingsMenu.ts";
import { isExperimentalFeatureEnabled } from "../../../../logics/configs/experimentalFeatures.ts";
import { TUCKED_TABS, isTabShown, isTabTucked, pickedPresets } from "../../../../logics/configs/usagePresets.ts";
import { surfacedPages } from "../../../../logics/configs/presetSurfaces.ts";
import { UsagePresetSelector } from "./usage_presets/UsagePresetSelector.tsx";
import type { SettingsMenuGroup } from "../../../../logics/configs/settingsMenu.ts";
import { isSettingsPageId, type SettingsPageId } from "../../../../logics/catalog/index.ts";
import { Tooltip } from "astarot-segal";

// Keyboard focus expands the rail; focus from a click or from opening the page does
// not, or the rail would stay over the page after the pointer left. A focus counts as
// keyboard focus when a key was pressed just before it (:focus-visible is not
// reliable for this in WebKitGTK). Text fields always keep it open for typing.
let lastKeyDownAt = -Infinity;
if (typeof window !== "undefined") {
    window.addEventListener("keydown", () => { lastKeyDownAt = performance.now(); }, true);
}
const isKeyboardFocus = (element: Element) =>
    element.matches?.("input:not([type=checkbox]):not([type=radio]), textarea") === true
    || performance.now() - lastKeyDownAt < 1000;

export const SidebarSection = () => {
    const { t } = useI18n();
    const { currentIsBreakPoint } = useStore_IsBreakPoint();
    const [isPointerOver, setIsPointerOver] = useState(false);
    const [hasKeyboardFocus, setHasKeyboardFocus] = useState(false);
    // Expand for the pointer and for keyboard focus (see isKeyboardFocus).
    const isHovered = isPointerOver || hasKeyboardFocus;

    const container_class_names = clsx(styles.container, {
        [styles.is_small]: currentIsBreakPoint.data,
        [styles.is_expanded]: isHovered,
    });

    const isCompact = currentIsBreakPoint.data && !isHovered;
    // The uses picked at the top choose the pages in the menu (usagePresets.ts). The page open
    // now stays in it, also when the search or a main page button opened it.
    const { currentUsagePresets } = useUsagePresets();
    const { currentSelectedConfigTabId, updateSelectedConfigTabId } = useStore_SelectedConfigTabId();
    const picked = pickedPresets(currentUsagePresets.data);
    // A page of an experimental feature is in the menu only while the feature is on (#969, decision 2;
    // settingsMenu.ts, FEATURE_TABS, none now).
    const { data: features, state: featuresState } = useSettingValue("ExperimentalFeatures");
    const available = (tab: string) => isTabAvailable(tab, id => isExperimentalFeatureEnabled(features, id));
    // Under specific purposes, Advanced and Experimental are behind 「ほかのページ」 at the menu's foot
    // (#1570, ★4); one that holds a setting the user turned on or changed stays in the menu. Shown
    // or not, it is not saved and changes no setting.
    const surfaced = useSurfacedPages();
    const [showMorePages, setShowMorePages] = useState(false);
    const kept = (tab: string) => tab === currentSelectedConfigTabId.data || surfaced.includes(tab);
    const groups = visibleMenuGroups(tab => available(tab)
        && isTabShown(picked, tab, kept(tab) || (showMorePages && isTabTucked(picked, tab))));
    const tuckedCount = TUCKED_TABS.filter(tab => available(tab) && isTabTucked(picked, tab) && !kept(tab)).length;
    // The page open now went away with its feature: the menu opens the page with the feature's switch.
    const gone = featuresState === "ok" && typeof currentSelectedConfigTabId.data === "string" && !available(currentSelectedConfigTabId.data);
    useEffect(() => { if (gone) updateSelectedConfigTabId("experimental_features"); }, [gone]);

    return (
        <div
            className={container_class_names}
            onMouseEnter={() => setIsPointerOver(true)}
            onMouseLeave={() => setIsPointerOver(false)}
            onFocusCapture={event => setHasKeyboardFocus(isKeyboardFocus(event.target))}
            onBlurCapture={event => { if (!event.currentTarget.contains(event.relatedTarget)) setHasKeyboardFocus(false); }}
        >
            <div className={styles.scroll_container}>
                <div className={styles.scroll_content}>
                    <UsagePresetSelector isCompact={isCompact} />
                    {/* Four groups, each under its heading, in the order a conversation uses them (#554). */}
                    <nav className={styles.tabs_wrapper} aria-label={t("config_page.side_menu_label")}>
                        {groups.map(group => (
                            <TabGroup key={group.id} group={group} isSmall={currentIsBreakPoint.data} isHovered={isHovered} />
                        ))}
                        {tuckedCount > 0 && (
                            <MorePagesButton count={tuckedCount} expanded={showMorePages} isCompact={isCompact}
                                onToggle={() => setShowMorePages(value => !value)} />
                        )}
                    </nav>
                </div>
                <VersionLabel isCompact={isCompact} />
            </div>
        </div>
    );
};

// The pages that hold a setting the user turned on or changed (presetSurfaces.ts): those behind
// 「ほかのページ」, and the VR page while the VR UI is on (#1077).
const useSurfacedPages = (): string[] => {
    const websocket = useSettingValue("EnableWebsocket").data;
    const obsBrowserSource = useSettingValue("EnableObsBrowserSource").data;
    const autoExportLogs = useSettingValue("EnableAutoExportMessageLogs").data;
    const oscIpAddress = useSettingValue("OscIpAddress").data;
    const oscPort = useSettingValue("OscPort").data;
    const oscQuery = useSettingValue("EnableOscQuery").data;
    const rvcBlockMs = useSettingValue("RvcBlockMs").data;
    const experimentalFeatures = useSettingValue("ExperimentalFeatures").data;
    const vrPanel = useSettingValue("IsEnabledOverlayVrPanel").data;
    return surfacedPages({ websocket, obsBrowserSource, autoExportLogs, oscIpAddress, oscPort, oscQuery, rvcBlockMs, experimentalFeatures, vrPanel });
};

// Shows or hides the pages the purposes picked leave behind it (Advanced and Experimental, ★4): a
// quiet row at the menu's foot, shaped like a page's row so that the icon rail keeps its column.
// The pages it shows come in their own group, in the menu's order. What it does is its tooltip and
// its accessible description; the icon rail has no tooltip, as for the uses (D-21), since the rail
// widens as soon as the pointer or the focus reaches it.
export const MorePagesButton = ({ count, expanded, isCompact, onToggle }: { count: number; expanded: boolean; isCompact: boolean; onToggle: () => void }) => {
    const { t } = useI18n();
    const label = expanded ? t("config_page.more_pages_hide") : t("config_page.more_pages", { number: count });
    const hint = t("config_page.more_pages_hint");
    const hintId = useId();
    return (
        <Tooltip bare placement="right" title={isCompact ? undefined : hint}>
            <button type="button" className={styles.more_pages} aria-expanded={expanded}
                aria-label={label} aria-describedby={hintId} data-more-pages onClick={onToggle}>
                <span className={styles.tab_icon_wrapper} aria-hidden="true">
                    <ArrowDownSvg className={clsx(styles.more_pages_svg, { [styles.is_open]: expanded })} />
                </span>
                <span className={clsx(styles.tab_text, styles.more_pages_text, { [styles.hide]: isCompact })} aria-hidden="true">{label}</span>
                <span id={hintId} hidden>{hint}</span>
            </button>
        </Tooltip>
    );
};

type TabIconProps = {
    tab_id: string;
    className?: string;
};

// Each page's icon (the catalog's pages, logics/catalog/settingsPages.ts); a page the catalog adds
// does not compile until it has one.
const TAB_ICONS: Readonly<Record<SettingsPageId, (className: string | undefined) => ReactElement>> = {
    tts: className => <TtsSpeakerSvg className={className} />,
    rvc: className => <VoiceConversionSvg className={className} />,
    device: className => <MicSvg className={className} />,
    appearance: className => <AppearanceSvg className={clsx(className, styles.mui_icon)} />,
    translation: className => <TranslationSvg className={className} />,
    transcription: className => <GraphicEqSvg className={clsx(className, styles.mui_icon)} />,
    vrchat: className => <ChatTranscribeSvg className={clsx(className, styles.mui_icon, styles.ocr_icon)} />,
    ocr: className => <DocumentScannerSvg className={clsx(className, styles.mui_icon)} />,
    talk_ai: className => <TalkAiSvg className={clsx(className, styles.mui_icon)} />,
    vr: className => <HMDSvg className={clsx(className, styles.mui_icon)} />,
    hotkeys: className => <KeyboardAltSvg className={clsx(className, styles.mui_icon)} />,
    // The saved phrases (#445) are sent as the main screen's send button sends.
    saved_phrases: className => <SendMessageSvg className={className} />,
    advanced_settings: className => <CodeBlocksSvg className={clsx(className, styles.mui_icon)} />,
    experimental_features: className => <ScienceSvg className={clsx(className, styles.mui_icon)} />,
    updater: className => <RefreshSvg className={clsx(className, styles.updater_icon)} />,
    about_vrct: className => <img alt="" src={vrct_vox_icon} className={clsx(className, styles.about_vrct_icon)} />,
};

export const TabIcon = ({ tab_id, className }: TabIconProps) => isSettingsPageId(tab_id) ? TAB_ICONS[tab_id](className) : null;

// One group of the menu: its heading, then its pages. The icon rail has no room for the
// heading's words; a thin rule stands for it there, and the group keeps its name for
// screen readers.
type TabGroupProps = {
    group: SettingsMenuGroup;
    isSmall: boolean;
    isHovered: boolean;
};

const TabGroup = ({ group, isSmall, isHovered }: TabGroupProps) => {
    const { t } = useI18n();
    const headingId = `settings_menu_group_${group.id}`;
    const isCompact = isSmall && !isHovered;
    return (
        <div role="group" aria-labelledby={headingId} className={styles.tab_group}>
            <p id={headingId} className={clsx(styles.group_label, { [styles.is_compact]: isCompact })}>
                <span className={styles.group_label_text}>{t(`config_page.side_menu_groups.${group.id}`)}</span>
            </p>
            {group.tabs.map(tab_id => <Tab key={tab_id} tab_id={tab_id} isSmall={isSmall} isHovered={isHovered} />)}
        </div>
    );
};

type TabProps = {
    tab_id: string;
    isSmall: boolean;
    isHovered: boolean;
};

const Tab = (props: TabProps) => {
    const { t } = useI18n();
    const { updateSelectedConfigTabId, currentSelectedConfigTabId } = useStore_SelectedConfigTabId();
    const onclickFunction = () => {
        updateSelectedConfigTabId(props.tab_id);
    };

    const is_selected = currentSelectedConfigTabId.data === props.tab_id;

    const tab_container_class_names = clsx(styles["tab_container"], {
        [styles["is_selected"]]: is_selected,
        [styles["is_small"]]: props.isSmall && !props.isHovered
    });
    const switch_indicator_class_names = clsx(styles["switch_indicator"], {
        [styles["is_selected"]]: is_selected
    });

    const getLabel = () => t(`config_page.side_menu_labels.${props.tab_id}`);
    // Every tab is one line, so the tabs are all the same height and the menu does not change
    // its layout with the language or the font. A feature's short name in brackets (「（ASR）」)
    // did not fit beside its name in the 20.8rem rail and took a second line; the menu shows the
    // name, and the full name stays in the app's tooltip (beside the rail, on the pointer and on
    // keyboard focus), in the accessible name and on the page itself.
    const fullLabel = getLabel();
    const label = splitFeatureLabel(fullLabel);

    return (
        <Tooltip bare placement="right" title={label.abbr ? fullLabel : undefined}>
        <button type="button" className={tab_container_class_names} aria-label={fullLabel} aria-current={is_selected ? "page" : undefined}
            onClick={onclickFunction}>
            <div className={styles.tab_icon_wrapper} aria-hidden="true">
                <TabIcon tab_id={props.tab_id} className={styles.tab_icon} />
            </div>
            <p className={clsx(styles.tab_text, {
                [styles.hide]: props.isSmall && !props.isHovered
            })}>{label.name}</p>
            <div className={switch_indicator_class_names}></div>
        </button>
        </Tooltip>
    );
};