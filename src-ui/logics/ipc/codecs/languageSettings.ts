import type { LanguageSelections } from "../../common/initializationFields.ts";
import type { BothSelectedLanguages } from "../../main/useLanguageSettings.ts";
import type { SelectableLanguage } from "../../store.ts";
import { boolean, codec, listOf, object, oneOf, string } from "./decode.ts";
import type { Check } from "./decode.ts";

// The language settings (native/core/src/controller/languages.rs; checked when they are saved by
// languages_check and translation_engines_check in native/core/src/config/schema.rs). The main
// page and the VR panel's language window read each preset's languages and translator by its tab
// and slot ("1" to "3"), and list the languages that can be chosen by name.

// The presets (SELECTABLE_TAB_NO_LIST in schema.rs).
const TABS: readonly string[] = ["1", "2", "3"];
const everyTab = (check: Check): Check => object(Object.fromEntries(TABS.map(tab => [tab, check])));

// A slot: always these three fields.
const slot = object({ language: string, country: string, enable: boolean });
export const tabNo = oneOf(TABS, "a preset");
export const yourLanguages = everyTab(object({ 1: slot }));
export const targetLanguages = everyTab(object({ 1: slot, 2: slot, 3: slot }));
export const translationEngines = everyTab(string);
export const languageList = listOf(object({ language: string, country: string }));

// /get/data/selected_tab_no, and the answer to its write.
export const selectedTabNo = codec<string>(tabNo);
// /get/data/selected_your_languages and selected_target_languages, the answers to their writes and
// what the core sends when it changes them itself.
export const selectedYourLanguages = codec<LanguageSelections>(yourLanguages);
export const selectedTargetLanguages = codec<LanguageSelections>(targetLanguages);
// The answer to /run/swap_your_language_and_target_language: both, swapped.
export const bothSelectedLanguages = codec<BothSelectedLanguages>(object({ your: yourLanguages, target: targetLanguages }));
// /get/data/selected_translation_engines: each preset's translator.
export const selectedTranslationEngines = codec<Record<string, string>>(translationEngines);
// /get/data/selectable_translation_engines and /run/translation_engines: the translators that can
// be used now, by id.
export const translationEngineIds = codec<readonly string[]>(listOf(string));
// /get/data/selectable_language_list: the languages that can be chosen, each with its country.
export const selectableLanguageList = codec<SelectableLanguage[]>(languageList);
