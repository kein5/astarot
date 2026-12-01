import { useId, useRef, useState } from "react";
import clsx from "clsx";
import { useI18n } from "@useI18n";
import * as styles from "./RightSideComponents.css.ts";
import RefreshSvg from "@images/refresh.svg?react";
import HelpSvg from "@images/help.svg?react";
import TuneSvg from "@images/mui_discover_tune.svg?react";
import FlowSvg from "@images/io_flow.svg?react";

import { useStore_OpenedQuickSetting } from "@store";
import {
    useIsOscAvailable,
} from "@logics_common";
import { useAppUpdate } from "../../../../../../logics/common/useAppUpdate";

import {
    useAppearance,
    useOthers,
} from "@logics_configs";
import { useOverlayQuickToggle } from "../../../../../../logics/configs/useOverlayQuickToggle";
import { usePresetScope } from "../../../../../../logics/configs/usePresetScope.ts";
import { useOpenSettings } from "../../../../../../logics/common/useOpenSettings.ts";
import { pageLinkLabel } from "../../../../config_page/setting_section/setting_box/_components/page_pointer/PagePointer";
import { useMainFunction } from "@logics_main";
import { useIoFlow } from "../../../../../../logics/flow/useIoFlow";
import { OpenQuickSettingButton } from "./_buttons/OpenQuickSettingButton";
import { VrchatPresence } from "../../../../others/vrchat_presence/VrchatPresence";
import { Tooltip } from "../../../../../common_components/tooltip/Tooltip";
import { Button, Popover, PopoverContent, PopoverTrigger } from "../../../../../kit/index.ts";

import { generateLocalizedDocumentUrl } from "@ui_configs";

export const RightSideComponents = () => {
    const { t } = useI18n();
    const { currentUiLanguage } = useAppearance();

    return (
        <div className={styles.container}>
            <SoftwareUpdateAvailableButton />
            <IoFlowButton />
            <QuickSettingsMenu />
            <Tooltip bare placement="bottom" title={t("main_page.help_link")}>
                <a
                    className={styles.help_and_info_button}
                    aria-label={t("main_page.help_link")}
                    href={generateLocalizedDocumentUrl(currentUiLanguage.data).vrct_document_ui_guide_url}
                    target="_blank"
                    rel="noreferrer"
                >
                    <HelpSvg className={styles.help_svg} aria-hidden="true" />
                </a>
            </Tooltip>
        </div>
    );
};

// The window and VRChat toggles a conversation rarely needs: always on top,
// VRChat microphone mute sync and the subtitle overlay. One button opens them
// and says how many are on, so the bar keeps its room for stop and mute.
// Each is switched in place (#939): the subtitle overlay too, whose position and
// look are set on the captions and VR page, which a line under it opens.
// The panel is the kit's Popover (D-25, decided on 2026-11-25), never modal: it closes with
// Escape (focus returns to the button), a press outside, or when focus moves elsewhere. Opening it
// leaves the focus on the button, as before; it is a group of toggles, not a dialog, so the button
// says it controls the panel and nothing more. The panel stays in the bar (portal={false}), so it is
// sized by the conversation column it opens in. Its tooltip is its name: drawn where a narrow bar
// hides the words, and left out where they are in sight (Tooltip). The button is the kit's plain
// Button at the compact size, as the bar's other buttons are.
const QuickSettingsMenu = () => {
    const { t } = useI18n();
    const { currentForegroundStatus, toggleForeground } = useMainFunction();
    const { currentIsOscAvailable, oscUnavailableLabelKey } = useIsOscAvailable();
    const { currentEnableVrcMicMuteSync, toggleEnableVrcMicMuteSync } = useOthers();
    const overlay = useOverlayQuickToggle();
    // The subtitle overlay is SteamVR's: on the desktop (#1571) its toggle and the link to its look
    // are left out unless it is on or being switched, so it can always be turned off here.
    const scope = usePresetScope();
    const vrOverlay = scope.vr || overlay.on || overlay.pending;
    const openSettings = useOpenSettings();
    const [open, setOpen] = useState(false);
    // Closed to open the settings: the focus does not come back to this button, which they cover.
    const leaving = useRef(false);
    const panel = useId();

    const on = [currentForegroundStatus.data, currentEnableVrcMicMuteSync.data, overlay.on].filter(value => value === true).length;
    // The overlays' position, look and timing: the captions and VR page, opened on them.
    const openOverlaySettings = () => {
        leaving.current = true;
        setOpen(false);
        openSettings({ page: "vr", target: "vr_overlay" });
    };
    const sync_available = currentIsOscAvailable.data !== false;

    return (
        <Popover open={open} onOpenChange={setOpen}>
            <Tooltip bare placement="bottom" title={t("main_page.quick_settings")}>
                {/* The group it opens is named by aria-controls; it is not announced as a dialog
                    (Radix's trigger says aria-haspopup="dialog"). */}
                <PopoverTrigger asChild aria-haspopup="false" aria-expanded={open} aria-controls={panel}>
                    <Button size="compact" className={clsx({ [styles.has_on]: on > 0 })}>
                        <TuneSvg className={styles.menu_svg} aria-hidden="true" />
                        <span className={styles.menu_text}>
                            <span className={styles.menu_label}>{t("main_page.quick_settings")}</span>
                            <span className={styles.menu_state}>
                                {on > 0 ? t("main_page.quick_settings_on", { count: on }) : t("main_page.quick_settings_all_off")}
                            </span>
                        </span>
                    </Button>
                </PopoverTrigger>
            </Tooltip>
            {/* Not focusable itself (Radix's focus scope would give it tabindex="-1"): only its controls take the focus, as before. */}
            <PopoverContent portal={false} inset="tight" align="end" id={panel} role="group" aria-label={t("main_page.quick_settings")}
                tabIndex={undefined} onOpenAutoFocus={event => event.preventDefault()}
                onCloseAutoFocus={event => { if (leaving.current) event.preventDefault(); leaving.current = false; }}>
                <div className={styles.menu_panel}>
                    <OpenQuickSettingButton
                        label={t("main_page.foreground")}
                        variable={currentForegroundStatus.data}
                        state={currentForegroundStatus.state}
                        onClickFunction={toggleForeground}
                    />
                    <OpenQuickSettingButton
                        label={t("config_page.others.vrc_mic_mute_sync.label")}
                        variable={currentEnableVrcMicMuteSync.data}
                        state={currentEnableVrcMicMuteSync.state}
                        is_available={currentIsOscAvailable.data}
                        note={sync_available ? null : t(oscUnavailableLabelKey)}
                        onClickFunction={() => { if (sync_available) toggleEnableVrcMicMuteSync(); }}
                    />
                    {vrOverlay && <OpenQuickSettingButton
                        label={t("config_page.vr.section_label_overlay")}
                        variable={overlay.on}
                        is_pending={overlay.pending}
                        onClickFunction={overlay.toggle}
                    />}
                    {vrOverlay && <button type="button" className={styles.menu_link} onClick={openOverlaySettings}>
                        {pageLinkLabel(t, "vr", t("main_page.overlay_settings_action"))}</button>}
                    {/* Within reach of the conversation: can a message sent now arrive in VRChat? */}
                    <VrchatPresence className={styles.menu_readout} />
                </div>
            </PopoverContent>
        </Popover>
    );
};

// Opens the panel that shows where the user's voice and chat go, and how long each took.
// What the panel shows is the button's tooltip and its accessible description. It is the kit's
// plain Button at the compact size, which the bar's other buttons are close to.
const IoFlowButton = () => {
    const { t } = useI18n();
    const { isPanelOpen, togglePanel } = useIoFlow();
    const hint = t("io_flow.open_hint");
    const hintId = useId();
    return (
        <Tooltip bare placement="bottom" title={hint}>
            <Button size="compact" className={clsx({ [styles.has_on]: isPanelOpen })}
                aria-expanded={isPanelOpen} aria-controls="io_flow_panel" aria-describedby={hintId} onClick={togglePanel}>
                <FlowSvg className={styles.menu_svg} aria-hidden="true" />
                <span className={styles.menu_text}>
                    <span className={styles.menu_label}>{t("io_flow.open")}</span>
                </span>
                <span id={hintId} hidden>{hint}</span>
            </Button>
        </Tooltip>
    );
};

// Shown once a check (at start or on the update page) found a new version; opens the update page.
// That a version is out is a state, shown by a mark on the update icon and the short word with
// the version (「更新 0.6.1」, #766); the sentence that announces it is the button's tooltip and its
// accessible description. A narrow bar keeps the icon and its mark (RightSideComponents.css.ts).
// It is the kit's plain Button at the compact size, as the inputs and outputs button is.
const SoftwareUpdateAvailableButton = () => {
    const { t } = useI18n();
    const { appUpdate } = useAppUpdate();
    const { updateOpenedQuickSetting } = useStore_OpenedQuickSetting();
    const sentenceId = useId();

    if (!["available", "downloading", "installing"].includes(appUpdate.status)) return null;
    const sentence = t("main_page.update_available");
    // The version the check found; a check that names none leaves the word alone.
    const label = appUpdate.version ? t("main_page.update_button", { version: appUpdate.version }) : t("main_page.update_button_plain");

    return (
        <Tooltip bare placement="bottom" title={sentence}>
            <Button size="compact" className={styles.software_update_button} aria-describedby={sentenceId}
                onClick={()=>updateOpenedQuickSetting("update_software")}>
                <span className={styles.update_icon}>
                    <RefreshSvg className={styles.refresh_svg} aria-hidden="true"/>
                    <span className={styles.update_mark} aria-hidden="true" />
                </span>
                <span className={styles.software_update_label}>{label}</span>
                <span id={sentenceId} hidden>{sentence}</span>
            </Button>
        </Tooltip>
    );
};
