import { DECLARED_SETTINGS } from "../catalog/index.ts";

// The id the settings search leads to for the setting whose label is config_page.<namespace>.<key>
// (logics/catalog/settings.ts): what a page's row for it is marked with (#1336).
export const settingIdOf = (namespace: string, key: string): string => {
    const setting = DECLARED_SETTINGS.find(declared =>
        declared.label === `config_page.${namespace}.${key}` || declared.label.startsWith(`config_page.${namespace}.${key}.`));
    if (!setting) throw new TypeError(`config_page.${namespace}.${key} is not a declared setting`);
    return setting.id;
};
