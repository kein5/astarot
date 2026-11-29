import { useStore_IsOpenedConfigPage, useStore_IsOpenedSettingsWindow } from "@store";

// Whether the settings are open (#1325): in their own window in the app (IsOpenedSettingsWindow),
// or as this window's page in a browser and in the settings window itself (IsOpenedConfigPage).
// What follows the settings, such as the VR panel's settings, reads this one state, worked out
// here from the two that say where the settings are; the VR panel is sent both. The hotkeys do not
// follow it: in the app they wait only while the Hotkeys page is shown (IsHotkeysPageOpen).
export const useSettingsOpen = () => {
    const { currentIsOpenedConfigPage } = useStore_IsOpenedConfigPage();
    const { currentIsOpenedSettingsWindow } = useStore_IsOpenedSettingsWindow();
    return { settingsOpen: currentIsOpenedConfigPage.data === true || currentIsOpenedSettingsWindow.data === true };
};
