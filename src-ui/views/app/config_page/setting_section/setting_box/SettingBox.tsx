import type { ComponentType, ReactNode } from "react";
import { useStore_SelectedConfigTabId } from "@store";
import { useSettingValue } from "@logics_configs";
import { isExperimentalFeatureEnabled } from "../../../../../logics/configs/experimentalFeatures.ts";
import { FEATURE_TABS } from "../../../../../logics/configs/settingsMenu.ts";
import { isSettingsPageId, type SettingsPageId } from "../../../../../logics/catalog/index.ts";

import {
    Device, Tts, Rvc,
    Appearance,
    Translation,
    Transcription,
    Vrchat,
    Ocr,
    AdvancedSettings,
    Vr,
    Hotkeys,
    AboutVrct,
    Updater,
    ExperimentalFeatures,
    TalkAi,
    SavedPhrases,
} from "@setting_box";

export const SettingBox = () => {
    const { currentSelectedConfigTabId } = useStore_SelectedConfigTabId();
    const tab = currentSelectedConfigTabId.data;
    // A page of an experimental feature (settingsMenu.ts, FEATURE_TABS) is drawn only while it is on.
    const feature = typeof tab === "string" ? FEATURE_TABS[tab] : undefined;
    const page = settingPage(tab);
    return feature === undefined ? page : <FeaturePage feature={feature}>{page}</FeaturePage>;
};

// Each page of the settings (the catalog, logics/catalog/settingsPages.ts) and what draws it; a page
// the catalog adds does not compile until it is drawn here.
const PAGES: Readonly<Record<SettingsPageId, ComponentType>> = {
    translation: Translation,
    transcription: Transcription,
    // The main page has a chat reading switch, so settings have a page of that name. The VRChat page
    // points to it.
    vrchat: Vrchat,
    vr: Vr,
    tts: Tts,
    rvc: Rvc,
    ocr: Ocr,
    // The saved phrases' page (#445) is drawn only while their experimental feature is on: it is in
    // FEATURE_TABS, which SettingBox wraps in FeaturePage.
    saved_phrases: SavedPhrases,
    // Talk AI (#388) needs no switch: its conversations ask for consent each time.
    talk_ai: TalkAi,
    device: Device,
    appearance: Appearance,
    hotkeys: Hotkeys,
    updater: Updater,
    advanced_settings: AdvancedSettings,
    experimental_features: ExperimentalFeatures,
    about_vrct: AboutVrct,
};

const settingPage = (tab: unknown) => {
    // The VRChat page holds the old "others" page.
    const id = tab === "others" ? "vrchat" : tab;
    if (!isSettingsPageId(id)) return null;
    const Page = PAGES[id];
    return <Page />;
};

// A page that exists only while its experimental feature is on (settingsMenu.ts, FEATURE_TABS).
// Turned off, nothing of it is drawn; the menu then opens the experimental features page, where
// its switch is (SidebarSection.tsx).
const FeaturePage = ({ feature, children }: { feature: string; children: ReactNode }) => {
    const { data } = useSettingValue("ExperimentalFeatures");
    return isExperimentalFeatureEnabled(data, feature) ? children : null;
};
