import { getDefaultStore } from "jotai";
import i18next from "i18next";
import { useStdoutToPython } from "@useStdoutToPython";
import { notices } from "./useNotificationStatus.ts";
import { registerReceivers } from "../state/domainReceivers.ts";

// The core opened a folder the settings asked for: a short notice says so. Registered for the
// folders (domainReceivers.ts, #1326).
const openedFolder = () => {
    notices.success(i18next.t("config_page.notifications.opened_folder"), {
        category_id: "opened_folder",
        hide_duration: 2000,
        to_hide_progress_bar: true,
    });
};
const folders = {
    openedFolder_MessageLogs: () => { openedFolder(); },
    openedFolder_ConfigFile: () => { openedFolder(); },
    // The folder the term dictionary is written out to (#792); the settings page asks for it.
    openedFolder_VocabularyExports: () => { openedFolder(); },
};
registerReceivers(getDefaultStore(), "openFolder", {
    "/run/open_filepath_logs": folders.openedFolder_MessageLogs,
    "/run/open_filepath_vocabulary_exports": folders.openedFolder_VocabularyExports,
    "/run/open_filepath_config_file": folders.openedFolder_ConfigFile,
});

export const useOpenFolder = () => {
    const { asyncStdoutToPython } = useStdoutToPython();

    const openFolder_MessageLogs = () => {
        asyncStdoutToPython("/run/open_filepath_logs");
    };
    const openFolder_ConfigFile = () => {
        asyncStdoutToPython("/run/open_filepath_config_file");
    };

    return {
        openFolder_MessageLogs,
        openFolder_ConfigFile,
        ...folders,
    };
};
