// The settings menu: its pages in four groups, in the order a conversation uses them
// (#554, docs/design/information-architecture/README.md, decisions Q-02 and Q-03). The pages,
// their groups and the experimental features some of them exist with are declared once in the
// catalog (logics/catalog/settingsPages.ts, #1333); the menu's lists are made from it.
//
// Each id is a page of SettingBox.tsx; its name is config_page.side_menu_labels.<id>, and the
// group's heading is config_page.side_menu_groups.<group id> (in en.yml and ja.yml). The usage
// presets (usagePresets.ts) choose which of these pages the menu shows.
//
// No hooks here: the menu, the usage presets and their tests read the same lists.

import { SETTINGS_PAGES, SETTINGS_PAGE_GROUPS, SETTINGS_PAGE_IDS } from "../catalog/index.ts";

export type SettingsMenuGroup = { readonly id: string; readonly tabs: readonly string[] };

export const SETTINGS_MENU_GROUPS: readonly SettingsMenuGroup[] = Object.freeze(SETTINGS_PAGE_GROUPS.map(group => Object.freeze({
    id: group, tabs: Object.freeze(SETTINGS_PAGES.filter(page => page.group === group).map(page => page.id)),
})));

// Every page of the menu, in the menu's order.
export const SETTINGS_MENU_TABS: readonly string[] = SETTINGS_PAGE_IDS;

// The page settings open on before any other was chosen: the first one in the menu.
export const FIRST_SETTINGS_TAB = SETTINGS_MENU_TABS[0];

// The groups with only the pages `isShown` keeps. A group left without a page is left out,
// so the menu never shows a heading over nothing.
export const visibleMenuGroups = (isShown: (tab: string) => boolean): SettingsMenuGroup[] =>
    SETTINGS_MENU_GROUPS
        .map(group => ({ id: group.id, tabs: group.tabs.filter(isShown) }))
        .filter(group => group.tabs.length > 0);

// Pages that exist only while an experimental feature is on (#969, decision 2): the page, and the
// feature (experimentalFeatures.ts). Off, the page is in neither the menu nor the settings
// (SidebarSection.tsx, SettingBox.tsx). Talk AI's page was one until it graduated with no switch
// (#388).
export const FEATURE_TABS: Readonly<Record<string, string>> = Object.freeze(Object.fromEntries(
    SETTINGS_PAGES.flatMap(page => "feature" in page ? [[page.id, page.feature]] : [])));

// `tabs` is the table above; tests give made-up ones.
export const isTabAvailable = (tab: string, isFeatureOn: (id: string) => boolean,
    tabs: Readonly<Record<string, string>> = FEATURE_TABS): boolean => {
    const feature = tabs[tab];
    return feature === undefined || isFeatureOn(feature);
};
