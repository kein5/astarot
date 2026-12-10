import { useId, useRef, useState } from "react";
import { useI18n } from "@useI18n";
import { useIsBackendReady } from "@logics_common";
import { useIsMainPageCompactMode } from "@logics_main";
import { Button, Popover, PopoverContent, PopoverTrigger, Tooltip } from "astarot-segal";
import { useResourceUsage } from "../../../../../logics/resources/useResourceUsage.ts";
import { resourceGlance } from "../../../../../logics/resources/resourceUsage.ts";
import { ResourceBreakdown } from "../../../resource_usage/ResourceBreakdown";
import * as styles from "./ResourceReadout.css.ts";

// What the app uses of the PC now (#1924), at the foot of the rail above the settings button: the
// GPU memory, the main memory and the processor, and a stripe in the level's colour. Past the line
// left for VRChat, or with a memory nearly full, it says so in words too. The icon rail has room
// for one figure: the GPU memory, else the main memory. Pressing it opens the breakdown beside the
// rail, the kit's Popover, never modal, as the top bar's quick settings are; it is a group of
// figures, not a dialog. Opened, it takes the focus, as the translator list does: it is portaled
// to the end of the page, where Tab from its button never reaches, and a breakdown taller than the
// window scrolls with the arrow keys and Page Down there. Esc gives the focus back to the button.
// Shown only while the engine runs: nothing else reads it.
export const ResourceReadout = () => {
    const { t } = useI18n();
    const { currentIsBackendReady } = useIsBackendReady();
    const { currentIsMainPageCompactMode } = useIsMainPageCompactMode();
    const { currentResourceUsage } = useResourceUsage();
    const [open, setOpen] = useState(false);
    const panel = useId();
    const breakdown = useRef<HTMLDivElement>(null);
    if (currentIsBackendReady.data !== true) return null;
    const usage = currentResourceUsage.data;
    const glance = resourceGlance(usage, t);
    const compact = currentIsMainPageCompactMode.data === true;
    const figures = compact ? glance.figures.filter(figure => figure.kind === glance.main?.kind) : glance.figures;
    const warned = glance.level === "over_line" || glance.level === "nearly_full";
    return <div className={styles.container}>
        <Popover open={open} onOpenChange={setOpen}>
            <Tooltip bare placement="right" title={t("resource_usage.open")}>
                {/* The breakdown it opens is named by aria-controls; it is not announced as a dialog
                    (Radix's trigger says aria-haspopup="dialog"). */}
                <PopoverTrigger asChild aria-haspopup="false" aria-expanded={open} aria-controls={panel}>
                    <Button className={styles.button} data-usage-level={glance.level ?? undefined} data-compact={compact}
                        aria-label={glance.label}>
                        {figures.length === 0
                            ? <span className={styles.state}>{compact ? "…" : t(`resource_usage.state.${usage?.state ?? "measuring"}`)}</span>
                            : <span className={styles.figures}>
                                {figures.map(figure => <span key={figure.kind} className={styles.figure}>
                                    <span className={styles.label}>{figure.label}</span>
                                    <span className={styles.value}>{figure.value}</span>
                                </span>)}
                            </span>}
                        {warned && !compact && <span className={styles.level}>{t(`resource_usage.level.${glance.level}`)}</span>}
                    </Button>
                </PopoverTrigger>
            </Tooltip>
            {/* Portaled to the body: its mark keeps a press inside it from closing the opened rail
                (SidebarSection.tsx). */}
            <PopoverContent ref={breakdown} side="right" align="end" id={panel} role="group" aria-label={t("resource_usage.title")}
                data-resource-breakdown="" className={styles.popover}
                onOpenAutoFocus={event => { event.preventDefault(); breakdown.current?.focus({ preventScroll: true }); }}>
                <div className={styles.panel}>
                    <p className={styles.title}>{t("resource_usage.title")}</p>
                    <ResourceBreakdown usage={usage} />
                </div>
            </PopoverContent>
        </Popover>
    </div>;
};
