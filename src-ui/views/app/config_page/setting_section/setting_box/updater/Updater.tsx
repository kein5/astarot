import { useEffect } from "react";
import { useI18n } from "@useI18n";
import { useSoftwareVersion, useNotificationStatus } from "@logics_common";
import { useOthers } from "@logics_configs";
import { useAppUpdate } from "../../../../../../logics/common/useAppUpdate";
import { downloadPercent } from "../../../../../../logics/common/appUpdate.ts";
import type { AppUpdateInfo, AppUpdateState, AppUpdateStatus } from "../../../../../../logics/common/appUpdate.ts";
import type { TFunction } from "i18next";
import type { EnvReadoutTone } from "../_components/env_readout/EnvReadout";
import * as styles from "./Updater.css.ts";
import { SectionLabelComponent } from "../_components";
import { HintDescriptions } from "../_components/hint/Hint";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { _OpenWebpageButton } from "../_components/_atoms/_open_webpage_button/_OpenWebpageButton";
import { DropdownMenuContainer, SwitchContainer } from "../_templates/Templates";
import { Button } from "../../../../../kit/index.ts";

const RELEASES_URL = "https://github.com/kein5/astarot/releases";
const BUSY: readonly AppUpdateStatus[] = ["checking", "downloading", "installing"];
const OFFERED: readonly AppUpdateStatus[] = ["available", "downloading", "installing"];

// What this copy can do about updates, from how it was installed (src-tauri/src/app_update.rs):
// the installer and the AppImage update here, the ZIP and the tar.gz are told and link to the
// release page, a deb or rpm is updated by its package manager and never checks.
const policyKey = (info: AppUpdateInfo | null) => {
    if (!info) return null;
    if (info.mode === "install") return "install";
    if (info.mode === "package_manager") return "package_manager";
    if (["windows_portable", "linux_archive", "appimage_read_only"].includes(info.kind)) return info.kind;
    return "disabled";
};

const statusLine = (t: TFunction, state: AppUpdateState) => {
    switch (state.status) {
        case "checking": return t("app_update.status.checking");
        case "up_to_date": return t("app_update.status.up_to_date");
        case "available": return t("app_update.status.available", { version: state.version });
        case "downloading": {
            const percent = downloadPercent(state.progress);
            return percent === null
                ? t("app_update.status.downloading")
                : t("app_update.status.downloading_percent", { percent });
        }
        case "installing": return t("app_update.status.installing");
        default: return null;
    }
};

const toneOf = (state: AppUpdateState): EnvReadoutTone => {
    if (state.error) return "failed";
    if (OFFERED.includes(state.status)) return "active";
    return "neutral";
};

export const Updater = () => {
    const { t } = useI18n();
    const { currentSoftwareVersion } = useSoftwareVersion();
    const { showNotification_Error } = useNotificationStatus();
    // Whether the app asks at start, and which releases it asks for (#466, #1537).
    const { currentEnableCheckSoftwareUpdates, toggleEnableCheckSoftwareUpdates, currentReleaseChannel, setReleaseChannel } = useOthers();
    const { appUpdate, loadAppUpdateInfo, checkAppUpdate, installAppUpdate } = useAppUpdate();

    useEffect(() => { loadAppUpdateInfo(); }, []);

    const info = appUpdate.info;
    const policy = policyKey(info);
    const checks = info?.mode === "install" || info?.mode === "manual";
    const busy = BUSY.includes(appUpdate.status);
    const canInstall = info?.mode === "install" && OFFERED.includes(appUpdate.status);
    const version = info?.current_version ?? currentSoftwareVersion.data;
    const status = statusLine(t, appUpdate);

    const install = async () => {
        const code = await installAppUpdate();
        // The app is still the old one and keeps running; say why in a notice too.
        if (code) showNotification_Error(t(`app_update.errors.${code}`), { category_id: "app_update" });
    };

    // How an update is fetched and installed is the same for every copy that updates here: the
    // heading's hint (#614). Why a copy cannot update here stays on screen, where its button would be.
    const installs = policy === "install";
    return (
        <HintDescriptions>
        <div className={styles.container}>
            <SectionLabelComponent label={t("config_page.side_menu_labels.updater")}
                desc={installs ? t("app_update.policy.install") : undefined} />
            <EnvReadout tone={toneOf(appUpdate)} progress={busy ? "working" : undefined}>
                <p>
                    ASTAROT {version}
                    {info?.channel === "beta" && <span className={styles.channel}> {t("app_update.beta_channel")}</span>}
                </p>
                {status && <p>{status}</p>}
                {appUpdate.error && <p>{t(`app_update.errors.${appUpdate.error}`)}</p>}
            </EnvReadout>
            {policy && !installs && <p className={styles.policy}>{t(`app_update.policy.${policy}`)}</p>}
            {checks &&
                <div className={styles.actions}>
                    {canInstall &&
                        <Button tone="primary" disabled={busy} onClick={install}>
                            {t("app_update.install", { version: appUpdate.version })}
                        </Button>}
                    <Button tone="quiet" disabled={busy} onClick={() => checkAppUpdate({ channel: currentReleaseChannel.data ?? null })}>
                        {t("app_update.check")}
                    </Button>
                </div>}
            <_OpenWebpageButton
                webpage_url={appUpdate.release_url ?? RELEASES_URL}
                open_webpage_label={appUpdate.release_url
                    ? t("app_update.release_page", { version: appUpdate.version })
                    : t("fork_distribution.releases")}
            />
            {checks && <ReleaseChannelItem current={currentReleaseChannel} set={setReleaseChannel} />}
            {checks &&
                <SwitchContainer
                    setting_id="check_software_updates"
                    label={t("app_update.check_at_start")}
                    // That the app asks at each start is read before it is turned on: that sentence
                    // stays on screen. Whom it asks and what the question carries are the label's hint.
                    lead={t("app_update.check_at_start_lead")}
                    desc={t("app_update.check_at_start_desc")}
                    variable={currentEnableCheckSoftwareUpdates}
                    toggleFunction={toggleEnableCheckSoftwareUpdates}
                />}
        </div>
        </HintDescriptions>
    );
};

// Which releases the in-app update offers (#466): Stable (the default) only the stable ones, Beta
// the betas too. A channel set here stays; the app never goes back to an older version, so from
// Beta back to Stable it waits for the next stable release. It sits with the other update settings,
// shown only to a copy that checks here (#1537).
export const RELEASE_CHANNELS = ["stable", "beta"] as const;
type ReleaseChannelProps = { current: { state?: string; data?: unknown }; set: (channel: string) => unknown };
export const ReleaseChannelItem = ({ current, set }: ReleaseChannelProps) => {
    const { t } = useI18n();
    const key = "config_page.updater.release_channel";
    const list = Object.fromEntries(RELEASE_CHANNELS.map(channel => [channel, t(`${key}.${channel}`)]));
    return (
        <DropdownMenuContainer
            setting_id="release_channel"
            dropdown_id="release_channel"
            label={t(`${key}.label`)}
            desc={t(`${key}.desc`)}
            selected_id={current.data === "beta" ? "beta" : "stable"}
            list={list}
            selectFunction={(selected: { selected_id: string }) => set(selected.selected_id)}
            state={current.state}
        />
    );
};
