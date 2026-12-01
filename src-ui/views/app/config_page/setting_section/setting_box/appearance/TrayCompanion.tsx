import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useI18n } from "@useI18n";
import { useTrayCompanion } from "@logics_configs";
import { SwitchContainer, DropdownMenuContainer, ActionButtonContainer } from "../_templates/Templates";
import { SectionLabelComponent } from "../_components";
import { Lead } from "../_components/lead/Lead";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { EDGES, isEdge } from "../../../../../../logics/companion/hexagram.ts";
import SearchSvg from "@images/search.svg?react";
import CheckMarkSvg from "@images/check_mark.svg?react";

type Current = { state?: string; data?: unknown };

// A connected monitor, as src-tauri/src/companion.rs (companion_monitors) lists it.
export type MonitorInfo = { id: string; number: number; width: number; height: number; primary: boolean };

// While the page is open the list is read again now and then, so a monitor plugged in or out shows.
export const MONITORS_EVERY_MS = 3000;
const PRIMARY_OPTION = "@primary";

type SettingsProps = {
    current: Current;
    toggle: () => unknown;
    edge: { current: Current; set: (edge: string) => unknown };
    monitor: { current: Current; set: (monitor: string) => unknown; list: () => Promise<MonitorInfo[]> };
    // Where along its edge the hexagram is (TRAY_COMPANION_POSITION, #1502).
    position: { current: Current; set: (position: string) => unknown };
    // Brings the hexagram out for a moment where it is set to (companion_peek, #1502).
    peek: () => Promise<unknown>;
    // Whether the hexagram can come out on this desktop (companion_hexagram_supported, #1503); null
    // until the app has said.
    supported: boolean | null;
};

// Where along its edge the hexagram can be (#1502, decision 9): a quarter, half or three quarters of
// the way, from the top of a side edge or the left of a top or bottom edge.
export const POSITIONS = ["start", "center", "end"] as const;

// The system tray and the hexagram overlay are two things (#355, decided on 2026-11-29), shown as
// two sections of their own, never as one feature.

// The system tray: the app lives there in every run, with its control panel. Nothing to set, so the
// section says it in a sentence that stays on screen: closing the main window does not quit.
export const SystemTray = () => {
    const { t } = useI18n();
    return (
        <div>
            <SectionLabelComponent label={t("config_page.appearance.tray_section_label")} />
            <Lead text={t("config_page.appearance.tray_section_desc")} />
        </div>
    );
};

// The hexagram overlay (src-tauri/src/companion.rs): the hexagram hidden at a screen edge, the one
// thing here with a switch (TRAY_COMPANION_HEXAGRAM), off by default.
export const TrayCompanion = () => {
    // Native Wayland lets no app read the pointer outside its windows, so the hexagram cannot come
    // out there (#1503). Asked once; a browser, which has no shell to ask, says nothing.
    const [supported, setSupported] = useState<boolean | null>(null);
    useEffect(() => {
        let live = true;
        invoke<boolean>("companion_hexagram_supported").then(value => { if (live) setSupported(value !== false); }, () => {});
        return () => { live = false; };
    }, []);
    const { currentTrayCompanionHexagram, toggleTrayCompanionHexagram, currentTrayCompanionEdge, setTrayCompanionEdge,
        currentTrayCompanionMonitor, setTrayCompanionMonitor, currentTrayCompanionPosition, setTrayCompanionPosition } = useTrayCompanion();
    return (
        <TrayCompanionSettings
            current={currentTrayCompanionHexagram}
            toggle={toggleTrayCompanionHexagram}
            edge={{ current: currentTrayCompanionEdge, set: setTrayCompanionEdge }}
            monitor={{ current: currentTrayCompanionMonitor, set: setTrayCompanionMonitor,
                list: () => invoke<MonitorInfo[]>("companion_monitors") }}
            position={{ current: currentTrayCompanionPosition, set: setTrayCompanionPosition }}
            peek={() => invoke("companion_peek")}
            supported={supported}
        />
    );
};

// The hexagram overlay's section: its switch, and while it is on, where the hexagram hides, where
// along that edge, on which monitor, and a button that shows where it is. The switch changes
// nothing beyond the hexagram (the captions follow their own setting), so it keeps no sentence on
// screen; how the hexagram is used is the hint (#614). Turning it on, or changing where it is, brings
// it out for a moment by itself; the button does the same whenever asked (#1502, decision 6).
export const TrayCompanionSettings = ({ current, toggle, edge, monitor, position, peek, supported }: SettingsProps) => {
    const { t } = useI18n();
    const key = "config_page.appearance.tray_companion_hexagram";
    const on = current.data === true;
    return (
        <div>
            <SectionLabelComponent label={t("config_page.appearance.hexagram_section_label")} />
            <SwitchContainer
                setting_id="tray_companion_hexagram"
                label={t(`${key}.label`)}
                desc={t(`${key}.desc`)}
                variable={{ state: current.state, data: on }}
                toggleFunction={toggle}
            />
            {/* Where the pointer cannot be read outside the app (native Wayland), a state of the
                desktop said under the switch whether it is on or not, with what still works (#1503). */}
            {supported === false && (
                <EnvReadout tone="warning">
                    <p data-setting-id="tray_companion_hexagram_unsupported">{t("config_page.appearance.tray_companion_hexagram.unsupported")}</p>
                </EnvReadout>
            )}
            {on && <TrayCompanionEdge {...edge} />}
            {on && <TrayCompanionPosition {...position} edge={edge.current.data} />}
            {on && <TrayCompanionMonitor {...monitor} />}
            {on && <TrayCompanionPeek peek={peek} />}
        </div>
    );
};

// Where the hexagram hides: shown under its switch while it is on.
const TrayCompanionEdge = ({ current, set }: SettingsProps["edge"]) => {
    const { t } = useI18n();
    const key = "config_page.appearance.tray_companion_edge";
    const list = Object.fromEntries(EDGES.map(edge => [edge, t(`${key}.${edge}`)]));
    return (
        <DropdownMenuContainer
            setting_id="tray_companion_edge"
            dropdown_id="tray_companion_edge"
            label={t(`${key}.label`)}
            desc={t(`${key}.desc`)}
            selected_id={typeof current.data === "string" ? current.data : "right"}
            list={list}
            selectFunction={(selected: { selected_id: string }) => set(selected.selected_id)}
            state={current.state}
        />
    );
};

// Where along its edge the hexagram is (#1502, decision 9): named after the edge, from the top of a
// side edge or the left of a top or bottom edge; the middle by default.
const TrayCompanionPosition = ({ current, set, edge }: SettingsProps["position"] & { edge: unknown }) => {
    const { t } = useI18n();
    const key = "config_page.appearance.tray_companion_position";
    const across = isEdge(edge) && (edge === "top" || edge === "bottom") ? "along" : "side";
    const list = { start: t(`${key}.start_${across}`), center: t(`${key}.center`), end: t(`${key}.end_${across}`) };
    const selected = typeof current.data === "string" && (POSITIONS as readonly string[]).includes(current.data) ? current.data : "center";
    return (
        <DropdownMenuContainer
            setting_id="tray_companion_position"
            dropdown_id="tray_companion_position"
            label={t(`${key}.label`)}
            desc={t(`${key}.desc`)}
            selected_id={selected}
            list={list}
            selectFunction={(choice: { selected_id: string }) => set(choice.selected_id)}
            state={current.state}
        />
    );
};

// Shows where the hexagram is: it comes out there for a moment (#1502, decision 6).
const TrayCompanionPeek = ({ peek }: Pick<SettingsProps, "peek">) => {
    const { t } = useI18n();
    const key = "config_page.appearance.tray_companion_peek";
    return (
        <ActionButtonContainer
            setting_id="tray_companion_peek"
            label={t(`${key}.label`)}
            desc={t(`${key}.desc`)}
            action_label={t(`${key}.action`)}
            IconComponent={SearchSvg}
            ClickedIconComponent={CheckMarkSvg}
            clicked_duration={2000}
            onclickFunction={peek}
        />
    );
};

// Which monitor the hexagram shows on: the primary one (the default), or one connected now. A
// chosen monitor that is unplugged stays chosen and is listed as not connected; the hexagram uses
// the primary monitor meanwhile and goes back to it when it is plugged in again.
const TrayCompanionMonitor = ({ current, set, list }: SettingsProps["monitor"]) => {
    const { t } = useI18n();
    // null until the first list arrives: the saved monitor is not called unplugged before then.
    const [monitors, setMonitors] = useState<MonitorInfo[] | null>(null);
    // The last read failed. Without a list the saved monitor said "Loading" for as long as the
    // reads kept failing (#563); it now says that the list cannot be read.
    const [failed, setFailed] = useState(false);
    useEffect(() => {
        let live = true;
        const read = () => list().then(next => {
            if (!live) return;
            setMonitors(next);
            setFailed(false);
        }, () => { if (live) setFailed(true); });
        void read();
        const timer = setInterval(read, MONITORS_EVERY_MS);
        return () => { live = false; clearInterval(timer); };
    }, []);
    const key = "config_page.appearance.tray_companion_monitor";
    const selected = typeof current.data === "string" ? current.data : "";
    // The primary monitor is saved as an empty name; the list gives it an id of its own.
    const options: Record<string, string> = { [PRIMARY_OPTION]: t(`${key}.primary`) };
    for (const item of monitors ?? []) {
        const name = t(`${key}.display`, { number: item.number, width: item.width, height: item.height });
        options[item.id] = item.primary ? `${name} ${t(`${key}.is_primary`)}` : name;
    }
    if (selected && !(selected in options)) {
        options[selected] = t(monitors ? `${key}.missing` : failed ? `${key}.unknown` : "common.loading");
    }
    return (
        <DropdownMenuContainer
            setting_id="tray_companion_monitor"
            dropdown_id="tray_companion_monitor"
            label={t(`${key}.label`)}
            desc={t(`${key}.desc`)}
            selected_id={selected || PRIMARY_OPTION}
            list={options}
            selectFunction={(choice: { selected_id: string }) => set(choice.selected_id === PRIMARY_OPTION ? "" : choice.selected_id)}
            state={current.state}
        />
    );
};
