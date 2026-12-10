import { useEffect, useRef } from "react";
import clsx from "clsx";
import { useI18n } from "@useI18n";
import ArrowLeftSvg from "@images/arrow_left.svg?react";

import * as styles from "./SidebarSection.css.ts";
import { useIsMainPageCompactMode } from "@logics_main";

import { Logo } from "./logo/Logo";
import { MainFunctionSwitch } from "./main_function_switch/MainFunctionSwitch";
import { EngineReadout } from "./engine_readout/EngineReadout";
import { LanguageSettings } from "./language_settings/LanguageSettings";
import { LanguageReadout } from "./language_readout/LanguageReadout";
import { OpenSettings } from "./open_settings/OpenSettings.tsx";
import { ResourceReadout } from "./resource_readout/ResourceReadout";
import { StopActions } from "../../others/stop_actions/StopActions";
import { Button, Tooltip } from "astarot-segal";

// The top bar's toggle (SidebarCompactModeButton) and the portaled translator list carry these.
const TOGGLE = "[data-sidebar-toggle]";
// The popovers the rail opens are portaled to the body: the translator choice and the breakdown of
// what the app uses (#1924).
const RAIL_POPOVERS = "[data-translator-selector], [data-resource-breakdown]";

const isNode = (target: EventTarget | null): target is Node => target !== null && "nodeType" in target;
const isElement = (target: EventTarget | null): target is Element => isNode(target) && "closest" in target;

export const SidebarSection = () => {
    const { t } = useI18n();
    const { currentIsMainPageCompactMode, isAutomaticCompact, toggleIsMainPageCompactMode } = useIsMainPageCompactMode();
    // A narrow window keeps the icon rail; its toggle opens the full rail over the
    // conversation for a moment instead of squeezing the conversation beside it.
    const is_overlay = isAutomaticCompact === true && currentIsMainPageCompactMode.data === false;
    const container_class_name = clsx(styles.container, {
        [styles.isCompactMode]: currentIsMainPageCompactMode.data,
        [styles.isOverlay]: is_overlay,
    });

    const root = useRef<HTMLDivElement>(null);
    const latest = useRef(toggleIsMainPageCompactMode);
    latest.current = toggleIsMainPageCompactMode;
    // Focus goes back to the top bar's toggle: what had it in the rail is gone.
    const close = () => {
        latest.current();
        document.querySelector<HTMLElement>(TOGGLE)?.focus();
    };
    // The opened rail closes like a menu: its own close button, Escape, or a press
    // outside it. The top bar's toggle is under the rail.
    useEffect(() => {
        if (!is_overlay) return;
        const outside = (event: PointerEvent) => {
            if (isNode(event.target) && root.current?.contains(event.target)) return;
            // The toggle handles its own press; closing here as well would reopen the rail.
            if (isElement(event.target) && event.target.closest(TOGGLE)) return;
            // A popover the rail opened is portaled to the body; pressing inside it belongs to the rail.
            if (isElement(event.target) && event.target.closest(RAIL_POPOVERS)) return;
            latest.current();
        };
        const closeOnEscape = (event: KeyboardEvent) => {
            if (event.key !== "Escape" || event.defaultPrevented) return;
            close();
        };
        document.addEventListener("pointerdown", outside);
        document.addEventListener("keydown", closeOnEscape);
        return () => {
            document.removeEventListener("pointerdown", outside);
            document.removeEventListener("keydown", closeOnEscape);
        };
    }, [is_overlay]);

    return (
        <div ref={root} data-sidebar-rail="" className={container_class_name}>
            <Logo />
            {/* The top bar's toggle is under the opened rail; this one is on it. */}
            {is_overlay && <Tooltip bare placement="right" title={t("studio.close_sidebar")}>
                <Button size="icon" className={styles.closeOverlay} aria-label={t("studio.close_sidebar")} onClick={close}>
                    <ArrowLeftSvg className={styles.closeOverlaySvg} preserveAspectRatio="none" aria-hidden="true" />
                </Button>
            </Tooltip>}
            {/* The opened rail covers the top bar's stop and mute: it carries them itself, under its
                logo row, so they stay within reach while it is open (#1523). The top bar's are still
                there under it, and say what a stop did to screen readers; these do not say it again. */}
            {is_overlay && <StopActions classes={styles} size="compact" announce={false} />}
            <div data-sidebar-scroll="" className={styles.scrollContainer}>
                {/* Why every switch is greyed out, once, when the engine is gone. */}
                <EngineReadout />
                <MainFunctionSwitch />
                {currentIsMainPageCompactMode.data ? <LanguageReadout /> : <LanguageSettings />}
            </div>
            {/* What the app uses of the PC now (#1924), above the settings button. */}
            <ResourceReadout />
            <OpenSettings />
        </div>
    );
};
