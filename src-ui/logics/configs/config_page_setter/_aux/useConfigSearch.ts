import { useState, useMemo, useCallback } from "react";
import { useI18n } from "@useI18n";
import { useStore_SelectedConfigTabId } from "@store";
import { useOcr } from "@logics_configs";
import { useRealtimeASR } from "../../../transcription/useRealtimeASR";
import { createLanguageNames } from "../../../common/languageNames.ts";
import { ui_configs } from "@ui_configs";
import i18n from "@root/locales/config.ts";
import { DECLARED_SETTINGS, settingsPageLabelKey } from "../../../catalog/index.ts";
import type { SettingLanguages } from "../../../catalog/index.ts";
import { revealSetting } from "../../revealSetting.ts";
import type { SettingTarget } from "../../revealSetting.ts";

// The locale texts (en.yml, ja.yml), read as they are: a text or a group of texts.
type Texts = { readonly [key: string]: unknown };
const isTexts = (value: unknown): value is Texts => typeof value === "object" && value !== null;
const textsOf = (value: unknown): Texts => isTexts(value) ? value : {};
const isText = (value: unknown): value is string => typeof value === "string";

// A setting shown only under another one (SettingTarget.prereq).
interface Prerequisite {
    parent_id: string;
    required_label?: string;
}

// One result of the settings search.
export interface ConfigSearchEntry extends SettingTarget {
    tab: string;
    label: string;
    desc: string;
    tab_label: string;
    searchTarget: string[];
    prereq: Prerequisite | null;
}

// Every text of a text or a group of texts, in order.
const collectStrings = (node: unknown): string[] =>
    isText(node) ? [node] : isTexts(node) ? Object.values(node).flatMap(collectStrings) : [];

// A text without its {{variables}}, trimmed.
const cleanTemplateStr = (str: unknown): string => {
    return typeof str === "string" ? str.replace(/\{\{[^}]+\}\}/g, "").trim() : "";
};
// A text as the search compares it.
const searchable = (text: string): string => cleanTemplateStr(text).normalize("NFKC").toLowerCase();

// What one locale has at a dotted key: a text, a group of texts, or nothing. i18next's types ask
// for a key; with none ("") getResource returns the whole namespace, as with no key at all.
const resourceAt = (language: string, key: string): unknown =>
    key.split(".").reduce<unknown>((node, part) => textsOf(node)[part], i18n.getResource(language, "translation", ""));

// The settings search, over the settings the catalog declares (logics/catalog/settings.ts, #1336):
// each is found by the texts of its keys in the language shown and, in another language, in English
// after them, and is listed on its page under the menu's name for the page.
export const useConfigSearch = () => {
    const { t, i18n: i18nHook } = useI18n();
    const { currentSelectedConfigTabId, updateSelectedConfigTabId } = useStore_SelectedConfigTabId();
    const { currentSelectableOcrSourceLanguageList, currentOcrSourceLanguage } = useOcr();
    const { models, settings } = useRealtimeASR();
    const [query, setQuery] = useState("");

    const allEntries = useMemo(() => {
        const language = i18nHook.language;
        const isEn = language === "en";
        const names = createLanguageNames(language);
        const english = createLanguageNames("en");
        // A text in the language shown, else in English.
        const textOf = (key: string): string => {
            const own = resourceAt(language, key);
            if (isText(own)) return own;
            const fallback = resourceAt("en", key);
            return isText(fallback) ? fallback : "";
        };
        // The names of the languages a setting is also found by: chat reading's (the ones it offers
        // and the one chosen), the display languages (each in its own name, the UI's and English),
        // and real-time recognition's (its models' and its inputs').
        const realtimeLanguages = new Set([
            ...(models.models?.flatMap(model => textsOf(model).languages ?? []) ?? []),
            textsOf(settings?.mic).language, textsOf(settings?.speaker).language,
        ]);
        const languageNames = (kind: SettingLanguages | undefined): unknown[] => {
            if (kind === "ocr") {
                const offered = new Set([...Object.keys(currentSelectableOcrSourceLanguageList.data ?? {}), currentOcrSourceLanguage.data]);
                return [...offered].filter(Boolean).map(code => names.searchText({ language: code }));
            }
            if (kind === "ui") return ui_configs.selectable_ui_languages.flatMap(option => [option.label, names.fromCode(option.id), english.fromCode(option.id)]);
            if (kind === "realtime") return [...realtimeLanguages].filter(isText).filter(Boolean).flatMap(code => code === "auto"
                ? [t("realtime.auto_language"), "auto"] : [code, names.fromCode(code), english.fromCode(code)]);
            return [];
        };

        return DECLARED_SETTINGS.map((setting): ConfigSearchEntry => {
            // A label that names other texts is filled as the page fills it, and found by them.
            const values = setting.values && Object.fromEntries(Object.entries(setting.values).map(([name, keys]) => [name, keys.map(key => t(key)).join(" / ")]));
            const label = values ? t(setting.label, values) : textOf(setting.label);
            const texts = setting.texts.flatMap(key => [...collectStrings(resourceAt(language, key)), ...(isEn ? [] : collectStrings(resourceAt("en", key)))]);
            const searchTarget = [...texts, ...(values ? [label] : []), ...(setting.names ?? []), ...languageNames(setting.languages)]
                .filter(isText).map(searchable).filter(Boolean);
            return {
                tab: setting.page,
                setting_id: setting.id,
                label: cleanTemplateStr(label),
                desc: cleanTemplateStr(setting.desc ? textOf(setting.desc) : ""),
                tab_label: t(settingsPageLabelKey(setting.page)),
                searchTarget,
                prereq: setting.under ? { parent_id: setting.under } : null,
            };
        });
    }, [i18nHook.language, t, currentSelectableOcrSourceLanguageList.data, currentOcrSourceLanguage.data, models, settings]);

    const results = useMemo(() => {
        const q = query.normalize("NFKC").trim().toLowerCase();
        if (q.length < 1) return [];

        return allEntries.filter((entry) => {
            return entry.searchTarget.some((text) => text.includes(q));
        });
    }, [query, allEntries]);

    const clearQuery = useCallback(() => setQuery(""), []);

    const navigateToSetting = useCallback((result: ConfigSearchEntry) => {
        clearQuery();
        if (currentSelectedConfigTabId.data !== result.tab) updateSelectedConfigTabId(result.tab);
        revealSetting(result);
    }, [clearQuery, currentSelectedConfigTabId.data, updateSelectedConfigTabId]);

    return { query, setQuery, results, clearQuery, navigateToSetting };
};
