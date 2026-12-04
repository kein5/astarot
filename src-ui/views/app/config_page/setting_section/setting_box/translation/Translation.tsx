import { CredentialPair } from "../_components/credential_pair/CredentialPair";
import { endpointNotices } from "../../../../../../logics/common/endpointPrivacy";
import { instructionsProblem, papagoClientIdProblem, serverUrlProblem, temperatureProblem } from "../../../../../../logics/configs/fieldChecks.ts";
import { useEffect, useId, useRef, useState } from "react";
import type { MouseEvent, ReactNode, RefObject } from "react";
import { useI18n } from "@useI18n";
import { isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { isNonCommercialWeight, needsLicenseConfirmation, weightRequest } from "../../../../../../logics/configs/ctranslate2License";
import { useConsentDialog } from "../../../../../../logics/common/useConsentDialog";
import { useModelDownloads } from "../../../../../../logics/voice/useModelDownloads";
import { translationDownloadable } from "../../../../../../logics/main/setupNeeds";
import { computeDeviceLabel, needsRestart } from "../_components/compute_device/computeDeviceOptions";
import { RestartOffer } from "../_components/restart_offer/RestartOffer";
import { useTranslationCatalog } from "../../../../../../logics/translation/useTranslationCatalog";
import { ENGINE_FORM_SETTING_ID, isUsersWeight, weightLabel } from "../../../../../../logics/translation/translationCatalog";
import { revealSetting } from "../../../../../../logics/configs/revealSetting.ts";
import { FormRow } from "../_components/form_row/FormRow";
import { localModelList } from "../../../../../../logics/translation/localModelList";
import { TranslationCatalogGroup } from "./TranslationCatalog";
import { LOCAL_TRANSLATION_ENGINE, translatorLabel } from "../../../../../../logics/main/translatorLabel.ts";
import { TranslationGpuRuntimes } from "./TranslationGpuRuntimes";
import type { DropdownSelection } from "../_components/dropdown_menu/DropdownMenu";
import type { WeightTypeStatus } from "../../../../../../logics/configs/config_page_setter/settingTypes";

import {
    useTranslation,

    useSaveButtonLogic,
} from "@logics_configs";

import * as styles from "./Translation.css.ts";

import {
    DownloadModelsContainer,
    ComboboxContainer,
    AuthKeyContainer,
    EntryWithSaveButtonContainer,
    DropdownMenuContainer,
    ConnectionCheckButtonContainer,
} from "../_templates/Templates";

import {
    SectionLabelComponent,
} from "../_components";

import { ComputeDevice } from "../_components/compute_device/ComputeDevice";
import { Description } from "../_components/description/Description";
import { HintDescriptions } from "../_components/hint/Hint";
import { Lead } from "../_components/lead/Lead";
import { CustomModelLink } from "../_components/custom_model_link/CustomModelLink";
import { SetupSection } from "../_components/setup_section/SetupSection";
import { usePresetScope } from "../../../../../../logics/configs/usePresetScope.ts";
import { configuredProviders } from "../../../../../../logics/configs/presetSurfaces.ts";
import { AdvancedSection } from "../_components/advanced_section/AdvancedSection";
import { TranslationModelReviewDialog } from "../_components/download_models/TranslationModelReviewDialog";
import { RecommendedBadge } from "../_components/recommended/Recommended";
import { RECOMMENDED_TRANSLATION } from "../../../../../../logics/voice/recommendedModels";
import { Badge, Button, Dialog, DialogFooter, DialogHeader, DialogTitle } from "astarot-segal";

import {
    deepl_auth_key_url,
    plamo_auth_key_url,
    gemini_auth_key_url,
    openai_auth_key_url,
    groq_auth_key_url,
    openrouter_auth_key_url,
    google_cloud_auth_key_url,
    papago_auth_key_url,
} from "@ui_configs";

import { useLLMConnection } from "@logics_common";
import { useLanguageSettings } from "@logics_main";
import { useStore_TranslationEngines, useStore_SelectedTranslationEngines } from "@store";

// The providers of the API part, by the lists they are drawn in below: the services, then the
// servers the user runs.
export const EXTERNAL_API_PROVIDERS = ["DeepL_API", "Google_Cloud_API", "Papago_API", "Plamo_API", "Gemini_API", "OpenAI_API", "Groq_API", "OpenRouter_API"];
export const LOCAL_LLM_PROVIDERS = ["LMStudio", "Ollama", "OpenAI_Compatible"];

// The page in the speech recognition page's order (decided on 2026-11-27, #1266 ★4, ★17): which
// engine translates comes first, as on the main screen, then the two systems it chooses from,
// each with all it needs. On this PC: the model and its device (what a first start uses), then
// the catalog of models, where models of one's own are added (#413). The APIs: the services and
// the servers of one's own, one fold per provider with its key, then the APIs the user added.
// What every AI engine is asked besides the text is set once, in 「詳細設定」 (#392).
export const Translation = () => {
    const { t } = useI18n();
    const { currentLLMTranslationTemperature, currentLLMTranslationInstructions } = useTranslation();
    const { send } = useTranslationCatalog();
    // Asked once when the page opens, for both of its groups: which entries can be used follows
    // the keys and the downloads set up elsewhere since.
    useEffect(() => { void send("/get/data/translation_catalog"); }, [send]);
    const scope = usePresetScope();
    const temperature = String(currentLLMTranslationTemperature?.data ?? "").trim();
    const instructions = String(currentLLMTranslationInstructions?.data ?? "").trim();
    // Reviewed against #614: the rows' general descriptions are their labels' hints. A license, a
    // warning, what a provider charges and what is sent out stay on screen.
    return (
        <HintDescriptions>
        <div className={styles.container}>
            <TranslationEngine_Container />
            <EngineGroup group="local">
                <AITranslation_Container />
                <TranslationCatalog_Container group="engine" />
            </EngineGroup>
            <EngineGroup group="api">
                {/* What an LLM engine is sent, once for the APIs and the servers below: the sentence
                    stays on screen, and which messages and how long they are kept are its hint. */}
                <Lead text={t("config_page.translation.llm_privacy_lead")} details={t("config_page.translation.llm_privacy_desc")} />
                {/* While specific uses are picked, ScopedApiProviders draws the providers (#1571). */}
                {scope.specific ? <ScopedApiProviders /> : <ExternalTranslationAPI_Container />}
                {!scope.specific && <LocalLLM_Container />}
                {!scope.specific && <TranslationCatalog_Container group="api" />}
            </EngineGroup>
            <AdvancedSection status={t("config_page.advanced_status.translation", {
                temperature: temperature || t("config_page.translation.llm_temperature_default"),
                instructions: t(instructions ? "config_page.translation.llm_instructions_set" : "config_page.translation.llm_instructions_unset") })}>
                <LLMTranslationOptions_Container />
            </AdvancedSection>
        </div>
        </HintDescriptions>
    );
};

// The API part's providers while specific uses are picked (#1571; ★1 (a), ★4 (a)), under what an
// LLM engine is sent. The providers the user set up (a saved key, a server that answers, or one a
// language preset uses) stay in sight, and the others, with the APIs one adds and the guide to
// one's own model, are in one closed fold whose line says how many are set up. The fold is a native <details>, so the settings search still
// opens it on its way to a provider's key. "Everything" draws every provider, one fold each.
const ScopedApiProviders = () => {
    const { t } = useI18n();
    const translation = useTranslation();
    const { currentTranslationEngines } = useStore_TranslationEngines();
    const { currentSelectedTranslationEngines } = useStore_SelectedTranslationEngines();
    const { catalog } = useTranslationCatalog();
    const keys: Record<string, unknown> = {
        DeepL_API: translation.currentDeepLAuthKey.data, Google_Cloud_API: translation.currentGoogleCloudAuthKey.data,
        Papago_API: translation.currentPapagoAuthKey.data, Plamo_API: translation.currentPlamoAuthKey.data,
        Gemini_API: translation.currentGeminiAuthKey.data, OpenAI_API: translation.currentOpenAIAuthKey.data,
        Groq_API: translation.currentGroqAuthKey.data, OpenRouter_API: translation.currentOpenRouterAuthKey.data,
        LMStudio: null, Ollama: null, OpenAI_Compatible: translation.currentOpenAICompatibleAuthKey.data,
    };
    const chosen = [...Object.values(currentSelectedTranslationEngines.data ?? {}),
        ...(currentTranslationEngines.data ?? []).filter(engine => engine.is_available === true).map(engine => engine.id)];
    const setUp = configuredProviders(keys, chosen);
    // An API the user added to the catalog is set up too: its group stays in sight.
    const own = (catalog?.api ?? []).some(item => item.origin !== "builtin");
    const status = setUp.length === 0 ? t("config_page.translation.apis_fold.status_none")
        : t("config_page.translation.apis_fold.status", { count: setUp.length });
    return <>
        {setUp.length > 0 && <ExternalTranslationAPI_Container shown={id => setUp.includes(id)} />}
        {setUp.length > 0 && <LocalLLM_Container shown={id => setUp.includes(id)} guide={false} />}
        {own && <TranslationCatalog_Container group="api" />}
        <SetupSection title={t("config_page.translation.apis_fold.title")} status={status}>
            <ExternalTranslationAPI_Container shown={id => !setUp.includes(id)} />
            <LocalLLM_Container shown={id => !setUp.includes(id)} />
            {!own && <TranslationCatalog_Container group="api" />}
        </SetupSection>
    </>;
};

// The translation engine of the language preset in use, chosen here as on the main screen
// (#1266 ★4): one choice, its options under the two systems' names, in the order the page shows
// them below. An engine the core cannot use now (no key, no server) is greyed; the one in use
// stays chosen. While the language settings are busy, a choice waits, as on the main screen.
// It is a dropdown found by typing (#1369, decided on 2026-11-28), not a list of radios, so the
// model and its device come right after it.
const TranslationEngine_Container = () => {
    const { t } = useI18n();
    const { currentTranslationEngines, currentSelectedTranslationEngines, currentSelectedPresetTabNumber,
        canChangeLanguageSettings, setSelectedTranslationEngines } = useLanguageSettings();
    const engines = currentTranslationEngines.data ?? [];
    const tab = currentSelectedPresetTabNumber.data;
    const selected = currentSelectedTranslationEngines.data?.[tab];
    const option = (id: string) => {
        const engine = engines.find(item => item.id === id);
        return engine ? [{ id, label: translatorLabel(engine, t), disabled: engine.is_available !== true && id !== selected }] : [];
    };
    const noteId = useId();
    const name = engines.find(item => item.id === selected);
    const inUse = name ? translatorLabel(name, t) : selected || t("config_page.translation.select_translation_engine.unselected");
    const choose = (id: string) => {
        if (!canChangeLanguageSettings()) return;
        if (id !== selected) setSelectedTranslationEngines(id);
    };
    return (
        <div>
            <SectionLabelComponent label={t("config_page.translation.section_label_translation_engines")} />
            <ComboboxContainer
                label={t("config_page.translation.select_translation_engine.label")}
                desc={t("config_page.translation.select_translation_engine.desc")}
                // The engine in use is a value, not a description: it stays under the label (#614).
                note={<span role="status">{t("config_page.translation.select_translation_engine.selected", { tab, engine: inUse })}</span>}
                note_id={noteId}
                aria-describedby={noteId}
                selectFunction={choose}
                name="select_translation_engine"
                // An engine the lists below do not hold, or none, is said on the button as in the note.
                placeholder={inUse}
                search_label={t("config_page.translation.select_translation_engine.search_label")}
                search_placeholder={t("config_page.translation.select_translation_engine.search_placeholder")}
                empty_text={t("config_page.translation.select_translation_engine.no_results")}
                groups={[
                    { id: "local", label: t("config_page.translation.local_section.label"), options: option(LOCAL_TRANSLATION_ENGINE) },
                    { id: "api", label: t("config_page.translation.api_section.label"),
                        options: [...EXTERNAL_API_PROVIDERS, ...LOCAL_LLM_PROVIDERS].flatMap(option) },
                ]}
                checked_variable={{ state: currentSelectedTranslationEngines.state, data: selected }}
            />
        </div>
    );
};

// The engines' two systems, each under its subheading with what it is: the subheading's hint on
// this page (#614). The ids are where the settings search leads for config_page.translation.<id>.
const ENGINE_GROUPS = { local: "local_section", api: "api_section" };

const EngineGroup = ({ group, children }: { group: "local" | "api"; children?: ReactNode }) => {
    const { t } = useI18n();
    const id = ENGINE_GROUPS[group];
    return (
        <div className={styles.engine_group} data-engine-group={group}>
            <div data-setting-id={id}>
                <SectionLabelComponent sub label={t(`config_page.translation.${id}.label`)} desc={t(`config_page.translation.${id}.desc`)} />
            </div>
            {children}
        </div>
    );
};

// The local model and its device are set once; the summary says which model,
// whether it is downloaded, and where it runs.
const AITranslation_Container = () => {
    const { t } = useI18n();
    const { currentCTranslate2WeightTypeStatus, currentSelectedCTranslate2WeightType, currentSelectedTranslationComputeDevice } = useTranslation();
    const selected = currentSelectedCTranslate2WeightType.data;
    const weight = (currentCTranslate2WeightTypeStatus.data || []).find(item => item.id === selected);
    const device = computeDeviceLabel(currentSelectedTranslationComputeDevice.data, t);
    const { catalog } = useModelDownloads();
    const { catalog: translationCatalog } = useTranslationCatalog();
    // false only once the catalog says so; until then the downloads are offered as before.
    const unavailable = !isUsersWeight(selected ?? "") && translationDownloadable(catalog, selected) === false;
    const state = weight?.is_downloaded ? "setup_downloaded" : unavailable ? "setup_unavailable" : "setup_not_downloaded";
    const status = [
        selected ? `${weightLabel(selected, translationCatalog)} · ${t(`config_page.translation.${state}`)}` : null,
        device || null,
    ].filter(Boolean).join(" · ");
    // No built-in model can be downloaded and the selected one cannot translate: say so, and
    // point to the engines in 「詳細設定」 below.
    const nothingToGet = localModelList(currentCTranslate2WeightTypeStatus.data, selected, catalog).unavailable;
    // The GPU builds speed up a model on the PC: offered once one is there, not before the model
    // that would use them (#1266 T-5).
    const modelOnPc = (currentCTranslate2WeightTypeStatus.data ?? []).some(item => item.is_downloaded);
    return (
        <div>
            {/* Open while the selected model is missing and a model can be downloaded (it, or another one
                listed below): the download is the first thing to do here. */}
            <SetupSection title={t("config_page.translation.setup_title")} status={status} attention={!!weight && !weight.is_downloaded && !(unavailable && nothingToGet)}>
                {/* Unfolded: the way forward is its second sentence. */}
                {nothingToGet && <Description text={t("config_page.translation.models_unavailable")} fold={false} />}
                {translationCatalog?.retired_folder_used === true && <RetiredModelsFolderNote />}
                <CTranslate2WeightType_Box />
                <TranslationComputeDevice_Box />
                {/* The GPU builds of ONNX Runtime, fetched only when asked for (decision 2 (c)). */}
                {modelOnPc && <TranslationGpuRuntimes />}
            </SetupSection>
        </div>
    );
};

// Earlier versions listed the models placed in the translation-models folder; they are no
// longer listed (#597). While that folder holds something, a row above the model list says so
// and its button leads to the translation catalog's form that adds a model from any folder:
// the folds around it open, it scrolls into view and its first field takes focus.
export const RetiredModelsFolderNote = () => {
    const { t } = useI18n();
    const key = (name: "label" | "desc" | "open_add_form") => `config_page.translation.retired_models_folder.${name}`;
    return <div data-retired-models-folder>
        <FormRow group label={t(key("label"))} description={t(key("desc"))} fold={false} keepDescription>
            <Button onClick={() => revealSetting({ setting_id: ENGINE_FORM_SETTING_ID })}>{t(key("open_add_form"))}</Button>
        </FormRow>
    </div>;
};

// One provider is one line until it is opened: most people use one of them or
// none, and nine open forms made this page nine screens long. The line says
// whether the provider can be used. A provider that a language preset uses
// stays open, so its key and model are in sight.
// A server the user runs is marked as theirs, as the speech recognition page marks the Whisper
// server of one's own and the catalog marks what runs on the user's server (#1266 T-8).
const Provider = ({ id, children }: { id: string; children?: ReactNode }) => {
    const { t } = useI18n();
    const { currentTranslationEngines } = useStore_TranslationEngines();
    const { currentSelectedTranslationEngines } = useStore_SelectedTranslationEngines();
    const engine = (currentTranslationEngines.data ?? []).find(item => item.id === id);
    const in_use = Object.values(currentSelectedTranslationEngines.data ?? {}).includes(id);
    const status = t(`config_page.translation.provider_${in_use ? "in_use" : engine?.is_available === true ? "ready" : "not_set"}`);
    const name = engine?.label ?? id;
    const title = LOCAL_LLM_PROVIDERS.includes(id)
        ? <>{name} <Badge tone="strong" variant="dashed">{t("translation_catalog.kind.local_server")}</Badge></> : name;
    return <SetupSection title={title} status={status} attention={in_use}>{children}</SetupSection>;
};

// `shown`: which providers this list draws (ApiProviders); every one by default.
type ProviderListProps = { shown?: (id: string) => boolean };
const everyProvider = () => true;

const ExternalTranslationAPI_Container = ({ shown = everyProvider }: ProviderListProps) => {
    return (
        <div>
            {shown("DeepL_API") && <Provider id="DeepL_API">
                <DeepLAuthKey_Box />
            </Provider>}
            {shown("Google_Cloud_API") && <Provider id="Google_Cloud_API">
                <GoogleCloudAuthKey_Box />
            </Provider>}
            {shown("Papago_API") && <Provider id="Papago_API">
                <PapagoClientID_Box />
                <PapagoAuthKey_Box />
            </Provider>}
            {shown("Plamo_API") && <Provider id="Plamo_API">
                <PlamoAuthKey_Box />
                <PlamoModelContainer />
            </Provider>}
            {shown("Gemini_API") && <Provider id="Gemini_API">
                <GeminiAuthKey_Box />
                <GeminiModelContainer />
            </Provider>}
            {shown("OpenAI_API") && <Provider id="OpenAI_API">
                <OpenAIAuthKey_Box />
                <OpenAIModelContainer />
            </Provider>}
            {shown("Groq_API") && <Provider id="Groq_API">
                <GroqAuthKey_Box />
                <GroqModelContainer />
            </Provider>}
            {shown("OpenRouter_API") && <Provider id="OpenRouter_API">
                <OpenRouterAuthKey_Box />
                <OpenRouterModelContainer />
            </Provider>}
        </div>
    );
};

// `guide`: the link to translating with one's own model, after the servers.
const LocalLLM_Container = ({ shown = everyProvider, guide = true }: ProviderListProps & { guide?: boolean }) => {
    return (
        <div>
            {/* In the order they are done: where the server is, whether it answers, then its model. */}
            {shown("LMStudio") && <Provider id="LMStudio">
                <LMStudioURL_Box />
                <LMStudioConnectionCheck_Box />
                <LMStudioModelContainer />
            </Provider>}
            {shown("Ollama") && <Provider id="Ollama">
                <OllamaURL_Box />
                <OllamaConnectionCheck_Box />
                <OllamaModelContainer />
            </Provider>}
            {shown("OpenAI_Compatible") && <Provider id="OpenAI_Compatible">
                <OpenAICompatibleCredentials />
                <OpenAICompatibleModelContainer />
            </Provider>}
            {/* A model you load into one of these servers yourself is how to translate with your own model. */}
            {guide && <CustomModelLink section="translation" />}
        </div>
    );
};

// What every AI translation engine above is asked besides the text (#392). Both are empty by
// default, which asks for nothing more than before.
const LLMTranslationOptions_Container = () => {
    const { t } = useI18n();
    return (
        <div>
            <SectionLabelComponent sub label={t("config_page.translation.section_label_llm_options")} />
            <LLMTranslationTemperature_Box />
            <LLMTranslationInstructions_Box />
        </div>
    );
};

const LLMTranslationTemperature_Box = () => {
    const { t } = useI18n();
    const { currentLLMTranslationTemperature, setLLMTranslationTemperature } = useTranslation();
    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentLLMTranslationTemperature.data,
        state: currentLLMTranslationTemperature.state,
        setFunction: setLLMTranslationTemperature,
        validate: value => { const key = temperatureProblem(value.trim()); return key ? t(key) : null; },
    });
    return (
        <EntryWithSaveButtonContainer
            label={t("config_page.translation.llm_translation_temperature.label")}
            desc={t("config_page.translation.llm_translation_temperature.desc")}
            type="number"
            min={0}
            max={2}
            step={0.1}
            width="8rem"
            variable={entryText(variable) ?? ""}
            saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
            onChangeFunction={onChangeFunction}
            state={currentLLMTranslationTemperature.state}
        />
    );
};

const LLMTranslationInstructions_Box = () => {
    const { t } = useI18n();
    const { currentLLMTranslationInstructions, setLLMTranslationInstructions } = useTranslation();
    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentLLMTranslationInstructions.data,
        state: currentLLMTranslationInstructions.state,
        setFunction: setLLMTranslationInstructions,
        validate: value => { const key = instructionsProblem(value); return key ? t(key, { count: [...value].length }) : null; },
    });
    return (
        <EntryWithSaveButtonContainer
            label={t("config_page.translation.llm_translation_instructions.label")}
            desc={t("config_page.translation.llm_translation_instructions.desc")}
            variable={entryText(variable) ?? ""}
            saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
            onChangeFunction={onChangeFunction}
            state={currentLLMTranslationInstructions.state}
            remove_border_bottom={true}
        />
    );
};

// Selection consent lasts for this session. Download consent is always reviewed.
const license_confirmed_weights = new Set<string | undefined>();

// A model the user added has no license field: it is never a non-commercial built-in one.
const isNonCommercialRow = (weight: WeightTypeStatus | undefined) => !!weight && "non_commercial" in weight && isNonCommercialWeight(weight);

// The license dialog's model: a built-in one, whose license and pages it links to.
type LicenseWeight = { id: string; license?: string; license_url?: string; model_card_url?: string };

// Choosing a built-in translation model, from the model list or from its card in the catalog
// (#1228): a model with a license that bars commercial use is confirmed first (once a session),
// and one that is not downloaded opens its download review instead. The dialogs are drawn by the
// part that chose; `fallback` takes focus when the control that opened them is gone.
const useWeightChoice = (fallback: RefObject<HTMLElement | null>) => {
    const {
        currentCTranslate2WeightTypeStatus,
        currentSelectedCTranslate2WeightType,
        setSelectedCTranslate2WeightType,
        currentSelectedTranslationComputeDevice,
    } = useTranslation();
    const [confirming, setConfirming] = useState<{ weight: WeightTypeStatus; action: "select" } | null>(null);
    const [downloadReview, setDownloadReview] = useState<string | null>(null);

    const findWeight = (id: string) => currentCTranslate2WeightTypeStatus.data.find(item => item.id === id);
    const isConfirmed = (weight: WeightTypeStatus | undefined) => license_confirmed_weights.has(weight?.id);
    // Only a weight that is there can need the confirmation.
    const askFirst = (weight: WeightTypeStatus | undefined): weight is WeightTypeStatus =>
        needsLicenseConfirmation(weight, currentSelectedCTranslate2WeightType.data) && !isConfirmed(weight);

    const select = (id: string) => setSelectedCTranslate2WeightType(weightRequest(id, isConfirmed(findWeight(id))));

    const choose = (id: string) => {
        const weight = findWeight(id);
        if (askFirst(weight)) return setConfirming({ weight, action: "select" });
        void select(id);
    };

    const review = (id: string) => setDownloadReview(id);

    // Called from the dialog, which is drawn only while a confirmation waits, with its weight.
    const confirmLicense = (weight: WeightTypeStatus) => {
        license_confirmed_weights.add(weight.id);
        setConfirming(null);
        void select(weight.id);
    };

    const dialogs = <>
        {downloadReview && <TranslationModelReviewDialog weightType={downloadReview}
            computeDevice={currentSelectedTranslationComputeDevice?.data}
            onCancel={() => setDownloadReview(null)} />}
        {confirming && (
            <CTranslate2LicenseDialog
                fallback={fallback}
                weight={confirming.weight}
                action={confirming.action}
                onCancel={() => setConfirming(null)}
                onConfirm={() => confirmLicense(confirming.weight)}
            />
        )}
    </>;
    return { choose, review, dialogs };
};

// A group of the catalog of translation models and APIs, in its system's part of the page. The
// cards of the built-in models choose a model, or open its download review, as the model list
// above does (#1228).
const TranslationCatalog_Container = ({ group }: { group: "engine" | "api" }) => {
    const place = useRef<HTMLDivElement>(null);
    const { choose, review, dialogs } = useWeightChoice(place);
    return (
        <div ref={place} tabIndex={-1}>
            {dialogs}
            <TranslationCatalogGroup group={group} chooseWeight={choose} reviewWeight={review} />
        </div>
    );
};

const CTranslate2WeightType_Box = () => {
    const { t } = useI18n();
    const {
        currentCTranslate2WeightTypeStatus,
        currentSelectedCTranslate2WeightType,
    } = useTranslation();
    const { catalog } = useModelDownloads();
    const { catalog: translationCatalog } = useTranslationCatalog();
    const selection = useRef<HTMLDivElement>(null);
    const { choose, review, dialogs } = useWeightChoice(selection);

    // Only the models the user can use or get (#565): the ones on their PC, the ones the catalog
    // offers, and the selected one, which the line above names. That one carries
    // download_unavailable when it cannot be had: no download button that would only open a dead end.
    const listed = localModelList(currentCTranslate2WeightTypeStatus.data, currentSelectedCTranslate2WeightType.data, catalog).rows;
    const c_translate2_weight_types_object = listed.map(item => {
        const non_commercial = isNonCommercialRow(item);
        // A model the user added: its name is its catalog entry's, and its licence is theirs
        // to check.
        if ("is_custom" in item && item.is_custom) {
            return {
                ...item,
                label: weightLabel(item.id, translationCatalog),
                desc: t("config_page.translation.ctranslate2_weight_type.custom_model"),
                keep_desc: true,
            };
        }
        // A built-in model by the download catalog's name of it (#565), not by the weight's id. The
        // built-in default is marked as recommended (#1514).
        return {
            ...item,
            label: weightLabel(item.id, translationCatalog),
            mark: item.id === RECOMMENDED_TRANSLATION.id && <RecommendedBadge reason={RECOMMENDED_TRANSLATION.reason} />,
            desc: t(
                non_commercial
                    ? "config_page.translation.ctranslate2_weight_type.license_non_commercial"
                    : "config_page.translation.ctranslate2_weight_type.license_commercial",
                { license: "license" in item ? item.license : undefined }
            ),
            desc_tone: non_commercial ? "warning" : undefined,
            // A license is read before the model is chosen or downloaded: it is not a hint.
            keep_desc: true,
        };
    });


    return (
        <div ref={selection} tabIndex={-1} role="group" aria-label={t("config_page.translation.ctranslate2_weight_type.label")}>
            {dialogs}
            <DownloadModelsContainer
                label={t("config_page.translation.ctranslate2_weight_type.label")}
                desc={t("config_page.translation.ctranslate2_weight_type.desc")}
                name="ctranslate2_weight_type"
                options={c_translate2_weight_types_object}
                checked_variable={currentSelectedCTranslate2WeightType}
                selectFunction={choose}
                downloadStartFunction={review}
            />
        </div>
    );
};

type CTranslate2LicenseDialogProps = {
    weight: LicenseWeight;
    action: "select" | "download";
    onCancel: () => void;
    onConfirm: () => void;
    fallback?: RefObject<HTMLElement | null> | null;
};

export const CTranslate2LicenseDialog = ({ weight, action, onCancel, onConfirm, fallback }: CTranslate2LicenseDialogProps) => {
    const { t } = useI18n();
    const { dialog, close } = useConsentDialog(true, fallback);
    const [checked, setChecked] = useState(false);
    const cancel = () => { close(); onCancel(); };
    const confirm = () => { if (!checked) return; close(); onConfirm(); };

    // Without a URL the link has no href, so a click does nothing either way.
    const openLink = async (event: MouseEvent<HTMLAnchorElement>, url: string | undefined) => {
        if (!isTauri() || url === undefined) return;
        event.preventDefault();
        try { await openUrl(url); }
        catch (error) { console.error("Failed to open", url, error); }
    };
    const key = (name: string) => `config_page.translation.ctranslate2_weight_type.${name}`;

    // Named by its title, without a description, as before the kit (D-23, D-43).
    return (
        <Dialog ref={dialog} open onOpenChange={cancel} aria-describedby={undefined}>
            <DialogHeader className={styles.license_text}>
                <DialogTitle>{t(key("confirm_title"))}</DialogTitle>
                <p>{t(key("confirm_body"), { weight_type: weightLabel(weight.id, null), license: weight.license })}</p>
                <p>
                    <a href={weight.license_url} target="_blank" rel="noreferrer" onClick={event => openLink(event, weight.license_url)}>{t(key("license_link"))} ({weight.license})</a>
                    {" · "}
                    <a href={weight.model_card_url} target="_blank" rel="noreferrer" onClick={event => openLink(event, weight.model_card_url)}>{t(key("model_card_link"))}</a>
                </p>
            </DialogHeader>
            <label className={styles.license_check}>
                <input type="checkbox" checked={checked} onChange={event => setChecked(event.target.checked)} />
                {t(key("confirm_check"))}
            </label>
            <DialogFooter className={styles.license_actions}>
                <Button autoFocus onClick={cancel}>{t(key("confirm_cancel"))}</Button>
                <Button tone="primary" disabled={!checked} onClick={confirm}>
                    {t(key(action === "download" ? "confirm_download" : "confirm_select"))}
                </Button>
            </DialogFooter>
        </Dialog>
    );
};

const TranslationComputeDevice_Box = () => {
    const { t } = useI18n();
    const {
        currentSelectableTranslationComputeDeviceList,
        currentSelectedTranslationComputeDevice,
        setSelectedTranslationComputeDevice,
        currentSelectedTranslationComputeType,
        setSelectedTranslationComputeType,
    } = useTranslation();

    return (
        <>
            <ComputeDevice
                label={t("config_page.translation.translation_compute_device.label")}
                dropdownIdPrefix="translation"
                currentDeviceList={currentSelectableTranslationComputeDeviceList}
                currentSelectedDevice={currentSelectedTranslationComputeDevice}
                setSelectedDevice={setSelectedTranslationComputeDevice}
                currentSelectedComputeType={currentSelectedTranslationComputeType}
                setSelectedComputeType={setSelectedTranslationComputeType}
            />
            {/* A GPU whose ONNX Runtime was set up during this run is used from the next start: the
                row says so with the tag of a change that waits for a restart, and offers it (#1533). */}
            {needsRestart(currentSelectedTranslationComputeDevice.data) &&
                <RestartOffer text={t("config_page.translation.translation_compute_device.restart_note")} />}
        </>
    );
};

// A saved field as the entry shows it. The save logic keeps whatever the backend answered with;
// React shows any value other than text, null and undefined as its text, so it is turned into that.
const entryText = (value: unknown): string | null | undefined =>
    value === null || value === undefined || typeof value === "string" ? value : String(value);

const DeepLAuthKey_Box = () => {
    const { t } = useI18n();
    const { currentDeepLAuthKey, setDeepLAuthKey, deleteDeepLAuthKey } = useTranslation();

    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentDeepLAuthKey.data,
        state: currentDeepLAuthKey.state,
        setFunction: setDeepLAuthKey,
        deleteFunction: deleteDeepLAuthKey,
    });

    return (
        <>
            <AuthKeyContainer
                label={t("config_page.translation.deepl_auth_key.label")}
                desc={t(
                    "config_page.translation.deepl_auth_key.desc",
                    {translator: t("main_page.translator")}
                )}
                webpage_url={deepl_auth_key_url}
                variable={entryText(variable)}
                state={currentDeepLAuthKey.state}
                onChangeFunction={onChangeFunction}
                saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
            />
        </>
    );
};

// The official Google and NAVER APIs, called with the user's own keys.
const GoogleCloudAuthKey_Box = () => {
    const { t } = useI18n();
    const { currentGoogleCloudAuthKey, setGoogleCloudAuthKey, deleteGoogleCloudAuthKey } = useTranslation();

    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentGoogleCloudAuthKey.data,
        state: currentGoogleCloudAuthKey.state,
        setFunction: setGoogleCloudAuthKey,
        deleteFunction: deleteGoogleCloudAuthKey,
    });

    return (
        <AuthKeyContainer
            label={t("config_page.translation.google_cloud_auth_key.label")}
            desc={t("config_page.translation.google_cloud_auth_key.desc")}
            // It says who is charged, which is read before a key is entered: it stays on screen.
            keep_desc
            webpage_url={google_cloud_auth_key_url}
            variable={entryText(variable)}
            state={currentGoogleCloudAuthKey.state}
            onChangeFunction={onChangeFunction}
            saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
        />
    );
};

// Papago needs two values. The Client ID is saved first; the secret is checked with it.
const PapagoClientID_Box = () => {
    const { t } = useI18n();
    const { currentPapagoClientID, setPapagoClientID } = useTranslation();

    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentPapagoClientID.data,
        state: currentPapagoClientID.state,
        setFunction: setPapagoClientID,
        validate: value => { const key = papagoClientIdProblem(value); return key ? t(key) : null; },
        // Not a key the core can delete, but a credential all the same (#1111, decided 2).
        credential: true,
    });

    return (
        <EntryWithSaveButtonContainer
            label={t("config_page.translation.papago_client_id.label")}
            desc={t("config_page.translation.papago_client_id.desc")}
            variable={entryText(variable)}
            saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
            onChangeFunction={onChangeFunction}
            state={currentPapagoClientID.state}
            remove_border_bottom={true}
        />
    );
};
const PapagoAuthKey_Box = () => {
    const { t } = useI18n();
    const { currentPapagoAuthKey, setPapagoAuthKey, deletePapagoAuthKey } = useTranslation();

    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentPapagoAuthKey.data,
        state: currentPapagoAuthKey.state,
        setFunction: setPapagoAuthKey,
        deleteFunction: deletePapagoAuthKey,
    });

    return (
        <AuthKeyContainer
            label={t("config_page.translation.papago_auth_key.label")}
            webpage_url={papago_auth_key_url}
            variable={entryText(variable)}
            state={currentPapagoAuthKey.state}
            onChangeFunction={onChangeFunction}
            saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
        />
    );
};

const PlamoAuthKey_Box = () => {
    const { t } = useI18n();
    const { currentPlamoAuthKey, setPlamoAuthKey, deletePlamoAuthKey } = useTranslation();

    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentPlamoAuthKey.data,
        state: currentPlamoAuthKey.state,
        setFunction: setPlamoAuthKey,
        deleteFunction: deletePlamoAuthKey,
    });

    return (
        <>
            <AuthKeyContainer
                label={t("config_page.translation.plamo_auth_key.label")}
                // desc="Plamo Auth Desc"
                webpage_url={plamo_auth_key_url}
                variable={entryText(variable)}
                state={currentPlamoAuthKey.state}
                onChangeFunction={onChangeFunction}
                saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
                remove_border_bottom={true}
            />
        </>
    );
};
const PlamoModelContainer = () => {
    const { t } = useI18n();
    const {
        currentSelectablePlamoModelList,

        currentSelectedPlamoModel,
        setSelectedPlamoModel,

        currentPlamoAuthKey,
    } = useTranslation();


    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedPlamoModel(selected_data.selected_id);
    };


    const selected_label = (!currentPlamoAuthKey.data && !currentSelectedPlamoModel.data) ? t("config_page.common.correct_auth_key_required") : currentSelectedPlamoModel.data;


    return (
        <DropdownMenuContainer
            dropdown_id="select_plamo_model"
            label={t("config_page.translation.select_plamo_model.label")}
            selected_id={selected_label}
            list={currentSelectablePlamoModelList.data}
            selectFunction={selectFunction}
            state={currentSelectedPlamoModel.state}
            is_disabled={!currentPlamoAuthKey.data}
        />
    );
};



const GeminiAuthKey_Box = () => {
    const { t } = useI18n();
    const { currentGeminiAuthKey, setGeminiAuthKey, deleteGeminiAuthKey } = useTranslation();

    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentGeminiAuthKey.data,
        state: currentGeminiAuthKey.state,
        setFunction: setGeminiAuthKey,
        deleteFunction: deleteGeminiAuthKey,
    });

    return (
        <>
            <AuthKeyContainer
                label={t("config_page.translation.gemini_auth_key.label")}
                // desc="Gemini Auth Desc"
                webpage_url={gemini_auth_key_url}
                variable={entryText(variable)}
                state={currentGeminiAuthKey.state}
                onChangeFunction={onChangeFunction}
                saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
                remove_border_bottom={true}
            />
        </>
    );
};
const GeminiModelContainer = () => {
    const { t } = useI18n();
    const {
        currentSelectableGeminiModelList,

        currentSelectedGeminiModel,
        setSelectedGeminiModel,

        currentGeminiAuthKey,
    } = useTranslation();


    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedGeminiModel(selected_data.selected_id);
    };

    const selected_label = (!currentGeminiAuthKey.data && !currentSelectedGeminiModel.data)
        ? t("config_page.common.correct_auth_key_required")
        : currentSelectedGeminiModel.data;

    return (
        <DropdownMenuContainer
            dropdown_id="select_gemini_model"
            label={t("config_page.translation.select_gemini_model.label")}
            selected_id={selected_label}
            list={currentSelectableGeminiModelList.data}
            selectFunction={selectFunction}
            state={currentSelectedGeminiModel.state}
            is_disabled={!currentGeminiAuthKey.data}
        />
    );
};


const OpenAIAuthKey_Box = () => {
    const { t } = useI18n();
    const { currentOpenAIAuthKey, setOpenAIAuthKey, deleteOpenAIAuthKey } = useTranslation();

    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentOpenAIAuthKey.data,
        state: currentOpenAIAuthKey.state,
        setFunction: setOpenAIAuthKey,
        deleteFunction: deleteOpenAIAuthKey,
    });

    return (
        <>
            <AuthKeyContainer
                label={t("config_page.translation.openai_auth_key.label")}
                // desc="OpenAI Auth Desc"
                webpage_url={openai_auth_key_url}
                variable={entryText(variable)}
                state={currentOpenAIAuthKey.state}
                onChangeFunction={onChangeFunction}
                saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
                remove_border_bottom={true}
            />
        </>
    );
};
const OpenAIModelContainer = () => {
    const { t } = useI18n();
    const {
        currentSelectableOpenAIModelList,

        currentSelectedOpenAIModel,
        setSelectedOpenAIModel,

        currentOpenAIAuthKey,
    } = useTranslation();


    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedOpenAIModel(selected_data.selected_id);
    };

    const selected_label = (!currentOpenAIAuthKey.data && !currentSelectedOpenAIModel.data)
        ? t("config_page.common.correct_auth_key_required")
        : currentSelectedOpenAIModel.data;

    return (
        <DropdownMenuContainer
            dropdown_id="select_openai_model"
            label={t("config_page.translation.select_openai_model.label")}
            selected_id={selected_label}
            list={currentSelectableOpenAIModelList.data}
            selectFunction={selectFunction}
            state={currentSelectedOpenAIModel.state}
            is_disabled={!currentOpenAIAuthKey.data}
        />
    );
};


const GroqAuthKey_Box = () => {
    const { t } = useI18n();
    const { currentGroqAuthKey, setGroqAuthKey, deleteGroqAuthKey } = useTranslation();

    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentGroqAuthKey.data,
        state: currentGroqAuthKey.state,
        setFunction: setGroqAuthKey,
        deleteFunction: deleteGroqAuthKey,
    });

    return (
        <>
            <AuthKeyContainer
                label={t("config_page.translation.groq_auth_key.label")}
                // desc="Groq Auth Desc"
                webpage_url={groq_auth_key_url}
                variable={entryText(variable)}
                state={currentGroqAuthKey.state}
                onChangeFunction={onChangeFunction}
                saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
                remove_border_bottom={true}
            />
        </>
    );
};
const GroqModelContainer = () => {
    const { t } = useI18n();
    const {
        currentSelectableGroqModelList,

        currentSelectedGroqModel,
        setSelectedGroqModel,

        currentGroqAuthKey,
    } = useTranslation();


    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedGroqModel(selected_data.selected_id);
    };

    const selected_label = (!currentGroqAuthKey.data && !currentSelectedGroqModel.data)
        ? t("config_page.common.correct_auth_key_required")
        : currentSelectedGroqModel.data;

    return (
        <DropdownMenuContainer
            dropdown_id="select_groq_model"
            label={t("config_page.translation.select_groq_model.label")}
            selected_id={selected_label}
            list={currentSelectableGroqModelList.data}
            selectFunction={selectFunction}
            state={currentSelectedGroqModel.state}
            is_disabled={!currentGroqAuthKey.data}
        />
    );
};


const OpenRouterAuthKey_Box = () => {
    const { t } = useI18n();
    const { currentOpenRouterAuthKey, setOpenRouterAuthKey, deleteOpenRouterAuthKey } = useTranslation();

    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentOpenRouterAuthKey.data,
        state: currentOpenRouterAuthKey.state,
        setFunction: setOpenRouterAuthKey,
        deleteFunction: deleteOpenRouterAuthKey,
    });

    return (
        <>
            <AuthKeyContainer
                label={t("config_page.translation.openrouter_auth_key.label")}
                // desc="OpenRouter Auth Desc"
                webpage_url={openrouter_auth_key_url}
                variable={entryText(variable)}
                state={currentOpenRouterAuthKey.state}
                onChangeFunction={onChangeFunction}
                saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
                remove_border_bottom={true}
            />
        </>
    );
};
const OpenRouterModelContainer = () => {
    const { t } = useI18n();
    const {
        currentSelectableOpenRouterModelList,

        currentSelectedOpenRouterModel,
        setSelectedOpenRouterModel,

        currentOpenRouterAuthKey,
    } = useTranslation();


    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedOpenRouterModel(selected_data.selected_id);
    };

    const selected_label = (!currentOpenRouterAuthKey.data && !currentSelectedOpenRouterModel.data)
        ? t("config_page.common.correct_auth_key_required")
        : currentSelectedOpenRouterModel.data;

    return (
        <DropdownMenuContainer
            dropdown_id="select_openrouter_model"
            label={t("config_page.translation.select_openrouter_model.label")}
            selected_id={selected_label}
            list={currentSelectableOpenRouterModelList.data}
            selectFunction={selectFunction}
            state={currentSelectedOpenRouterModel.state}
            is_disabled={!currentOpenRouterAuthKey.data}
        />
    );
};

const LMStudioConnectionCheck_Box = () => {
    const { t } = useI18n();
    const { currentIsLMStudioConnected, checkConnection_LMStudio } = useLLMConnection();

    return (
        <>
            <ConnectionCheckButtonContainer
                label={t("config_page.translation.lmstudio_connection_check.label")}
                variable={currentIsLMStudioConnected.data}
                state={currentIsLMStudioConnected.state}
                checkFunction={checkConnection_LMStudio}
                remove_border_bottom={true}
                // width="10rem"
            />
        </>
    );
};
const LMStudioURL_Box = () => {
    const { t } = useI18n();
    // The URL has no delete: an empty field is saved as it is.
    const { currentLMStudioURL, setLMStudioURL } = useTranslation();

    const { variable: entered, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentLMStudioURL.data,
        state: currentLMStudioURL.state,
        setFunction: setLMStudioURL,
        validate: value => { const key = serverUrlProblem("config_page.translation.lmstudio_url.errors.invalid")(value); return key ? t(key) : null; },
    });
    // The URL as the entry shows it: an empty field for none.
    const variable = entryText(entered) ?? "";
    // The save notice is the label's hint; the warning about plain HTTP on the LAN stays in sight.
    const notices = endpointNotices(variable, "", t);

    return (
        <>
            <EntryWithSaveButtonContainer
                label="LM Studio URL"
                // label={t("config_page.translation.lmstudio_url.label")}
                desc={notices.description}
                add_warnings={notices.warning ? [{ label: notices.warning }] : undefined}
                variable={variable}
                saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
                onChangeFunction={onChangeFunction}
                state={currentLMStudioURL.state}
                remove_border_bottom={true}
            />
        </>
    );
};
const LMStudioModelContainer = () => {
    const { t } = useI18n();
    const {
        currentSelectableLMStudioModelList,

        currentSelectedLMStudioModel,
        setSelectedLMStudioModel,
    } = useTranslation();

    const { currentIsLMStudioConnected } = useLLMConnection();

    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedLMStudioModel(selected_data.selected_id);
    };

    const selected_label = (!currentIsLMStudioConnected.data && !currentSelectedLMStudioModel.data)
        ? t("config_page.translation.select_lmstudio_model.connection_required")
        : currentSelectedLMStudioModel.data;

    return (
        <DropdownMenuContainer
            dropdown_id="select_lmstudio_model"
            label={t("config_page.translation.select_lmstudio_model.label")}
            selected_id={selected_label}
            list={currentSelectableLMStudioModelList.data}
            selectFunction={selectFunction}
            state={currentSelectedLMStudioModel.state}
            is_disabled={!currentIsLMStudioConnected.data}
        />
    );
};

const OllamaConnectionCheck_Box = () => {
    const { t } = useI18n();
    const { currentIsOllamaConnected, checkConnection_Ollama } = useLLMConnection();

    return (
        <>
            <ConnectionCheckButtonContainer
                label={t("config_page.translation.ollama_connection_check.label")}
                variable={currentIsOllamaConnected.data}
                state={currentIsOllamaConnected.state}
                checkFunction={checkConnection_Ollama}
                remove_border_bottom={true}
                // width="10rem"
            />
        </>
    );
};
// Where Ollama runs: this PC (the default, localhost:11434) or another PC in the LAN.
const OllamaURL_Box = () => {
    const { t } = useI18n();
    const { currentOllamaURL, setOllamaURL } = useTranslation();

    const { variable: entered, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentOllamaURL.data,
        state: currentOllamaURL.state,
        setFunction: setOllamaURL,
        validate: value => { const key = serverUrlProblem("config_page.translation.ollama_url.errors.invalid")(value); return key ? t(key) : null; },
    });
    // The URL as the entry shows it: an empty field for none.
    const variable = entryText(entered) ?? "";
    // What the address may be is the label's hint; the warning about plain HTTP on the LAN stays in sight.
    const notices = endpointNotices(variable, t("config_page.translation.ollama_url.desc"), t);

    return (
        <EntryWithSaveButtonContainer
            label={t("config_page.translation.ollama_url.label")}
            desc={notices.description}
            add_warnings={notices.warning ? [{ label: notices.warning }] : undefined}
            variable={variable}
            saveFunction={saveFunction}
                leaveFunction={leaveFunction}
                onRevert={revert}
                error={error}
            onChangeFunction={onChangeFunction}
            state={currentOllamaURL.state}
            remove_border_bottom={true}
        />
    );
};
const OllamaModelContainer = () => {
    const { t } = useI18n();
    const {
        currentSelectableOllamaModelList,

        currentSelectedOllamaModel,
        setSelectedOllamaModel,
    } = useTranslation();

    const { currentIsOllamaConnected } = useLLMConnection();

    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedOllamaModel(selected_data.selected_id);
    };

    const selected_label = (!currentIsOllamaConnected.data && !currentSelectedOllamaModel.data)
        ? t("config_page.translation.select_ollama_model.connection_required")
        : currentSelectedOllamaModel.data;

    return (
        <DropdownMenuContainer
            dropdown_id="select_ollama_model"
            label={t("config_page.translation.select_ollama_model.label")}
            selected_id={selected_label}
            list={currentSelectableOllamaModelList.data}
            selectFunction={selectFunction}
            state={currentSelectedOllamaModel.state}
            is_disabled={!currentIsOllamaConnected.data}
        />
    );
};

const OpenAICompatibleCredentials = () => {
    const settings = useTranslation();
    // The URL's words say whose charges and risks another endpoint brings: they stay on screen.
    return <CredentialPair settings={settings} base="OpenAICompatible" provider="openai_compatible" section="translation" keepUrlDescription />;
};
const OpenAICompatibleModelContainer = () => {
    const { t } = useI18n();
    const {
        currentSelectableOpenAICompatibleModelList,

        currentSelectedOpenAICompatibleModel,
        setSelectedOpenAICompatibleModel,

        currentOpenAICompatibleAuthKey,
    } = useTranslation();

    const selectFunction = (selected_data: DropdownSelection) => {
        void setSelectedOpenAICompatibleModel(selected_data.selected_id);
    };

    const selected_label = (!currentOpenAICompatibleAuthKey.data && !currentSelectedOpenAICompatibleModel.data)
        ? t("config_page.common.correct_auth_key_required")
        : currentSelectedOpenAICompatibleModel.data;

    return (
        <DropdownMenuContainer
            dropdown_id="select_openai_compatible_model"
            label={t("config_page.translation.select_openai_compatible_model.label")}
            selected_id={selected_label}
            list={currentSelectableOpenAICompatibleModelList.data}
            selectFunction={selectFunction}
            state={currentSelectedOpenAICompatibleModel.state}
            is_disabled={!currentOpenAICompatibleAuthKey.data}
        />
    );
};
