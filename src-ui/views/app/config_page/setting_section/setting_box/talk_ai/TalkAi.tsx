import { useEffect, useState } from "react";
import type { KeyboardEvent } from "react";
import type { TFunction } from "i18next";
import { isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useI18n } from "@useI18n";
import { useExperimentalFeature, useTalkAi, useSaveButtonLogic } from "@logics_configs";
import { openai_auth_key_url } from "@ui_configs";
import { useVoice } from "../../../../../../logics/voice/useVoice";
import { useTalkAiSession } from "../../../../../../logics/talk_ai/useTalkAiSession.ts";
import type { TalkView } from "../../../../../../logics/talk_ai/useTalkAiSession.ts";
import type { KeySlot } from "../../../../../../logics/talk_ai/talkView.ts";
import {
    DETAIL_CHOICES, INTERVAL_CHOICES_MS, LONG_EDGE_CHOICES, SCREEN_SOURCES, TALK_REFUSALS, choicesWith, errorKeys, geminiModelProblem, instructionsProblem,
    isActive, isProxy, isScreenSource, seconds, virtualMicDevice, voiceProblem,
} from "../../../../../../logics/talk_ai/talkAi.ts";
import type { TalkKey, TalkProvider } from "../../../../../../logics/talk_ai/talkAi.ts";
import { SectionLabelComponent } from "../_components";
import { HintDescriptions } from "../_components/hint/Hint";
import { Lead } from "../_components/lead/Lead";
import { FormRow } from "../_components/form_row/FormRow";
import { PageLinkButton } from "../_components/page_pointer/PagePointer";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import type { EnvReadoutProgress, EnvReadoutTone } from "../_components/env_readout/EnvReadout";
import { SetupSection } from "../_components/setup_section/SetupSection";
import { AdvancedSection } from "../_components/advanced_section/AdvancedSection";
import { EntryWithSaveButtonContainer } from "../_templates/Templates";
import { CatalogFacts, CatalogList, CatalogState, useCatalogLayout } from "../advanced_settings/catalogLayout";
import type { CatalogLayout } from "../advanced_settings/catalogLayout";
import * as catalogStyles from "../advanced_settings/VoiceSettings.css.ts";
import { Badge, Button, Card, CardFooter, CardHeader, CardTitle, Select, SelectOption, Switch, TextField } from "astarot-segal";
import { TalkAiConsentDialog, TalkAiScreenDialog } from "./TalkAiDialogs";
import { TalkAiProxy } from "./TalkAiProxy";
import { TalkAiAvatar } from "./TalkAiAvatar";
import * as styles from "./TalkAi.css.ts";

// The words of a code the core sent, or the general sentence with the code. A server of the user's
// own (local) has words of its own for a few codes: an address that does not answer means the
// server is not running more often than the network is down (#1524).
export const talkErrorText = (t: TFunction, code: string, local = false): string => t(errorKeys(code, local), { code });

// The page of Talk AI (#388, ADR-018). It graduated with no switch. A returning user comes to talk:
// the conversation and the screen come first, in sight, each on a settings group's ground (#1233).
// Whom to talk with, the server's address and the API key are set once: they are in a setup fold
// under them, which stays open while the chosen partner is not set up (decided on 2026-11-29 in PR
// #1497 ★3, #1499). Inside it the catalog keeps the speech recognition page's order (#1266 ★17):
// the local group and its server's address, then the API group and its key. Nothing is sent from
// here until the user starts a conversation and consents to it in the dialog; the screen has a
// consent of its own (talkAi.ts). While a conversation runs, the settings it was started with stay
// as they are: the core ends a conversation when one of them changes. The proxy conversation
// (#1564), an experimental feature, has its section right under the conversation's while it is on.
// The AI's avatar on the screen (#977) is set once too, in a fold of its own at the end.
export const TalkAi = () => {
    const { t } = useI18n();
    const { view, read } = useTalkAiSession();
    const { settings } = useVoice();
    const proxy = useExperimentalFeature("talk_ai_proxy");
    const selected = useSelected(view);
    // The consent for a start, asked from the conversation's Start or from the chosen card's (#1540).
    const [consenting, setConsenting] = useState(false);
    const virtualMic = virtualMicDevice(settings);
    // Asked again when the page opens: the key may have been set, and the local address changed. A
    // refusal is said on the page (read is the same function on every render).
    useEffect(() => {
        for (const endpoint of ["/get/data/talk_ai_catalog", "/get/data/talk_ai_auth_key", "/get/data/talk_ai_screen_sources", "/get/data/talk_ai_status"]) {
            void read(endpoint);
        }
    }, [read]);
    return (
        <HintDescriptions>
            <div className={styles.container} data-setting-id="talk_ai">
                <div>
                    <SectionLabelComponent label={t("talk_ai.section_label")} desc={t("talk_ai.intro")} />
                    {/* What leaves the PC, in a sentence that stays on screen (DESIGN.md "Principles"). */}
                    <Lead text={t("talk_ai.lead")} details={t("talk_ai.lead_details")} />
                </div>
                <Conversation onStart={() => setConsenting(true)} />
                {proxy && <TalkAiProxy />}
                <ScreenSharing />
                <Providers onStart={() => setConsenting(true)} />
                <Behavior />
                <TalkAiAvatar />
                {consenting && selected && <TalkAiConsentDialog provider={selected} output={view.output}
                    device={view.output === "virtual_mic" ? virtualMic : null} onClose={() => setConsenting(false)} />}
            </div>
        </HintDescriptions>
    );
};

// The selected entry of the catalog; none until the saved choice is known.
const useSelected = (view: TalkView): TalkProvider | null => {
    const { currentTalkAiProvider } = useTalkAi();
    const catalog = view.catalog ?? [];
    return catalog.find(item => item.id === currentTalkAiProvider.data) ?? null;
};

// A conversation is open or being opened or closed: what it was started with is not changed then.
const useLocked = (view: TalkView) => isActive(view.status) || (view.pending !== null && view.pending !== "key");

// The key a cloud entry needs: Gemini Live has its own (#1504).
const keyOf = (item: TalkProvider, view: Pick<TalkView, "key" | "geminiKey">): TalkKey | null => item.id === "gemini" ? view.geminiKey : view.key;
// A cloud entry needs its key, and a model when it takes one (Gemini Live, #1504).
const missing = (item: TalkProvider, view: Pick<TalkView, "key" | "geminiKey">): "key" | "model" | null =>
    !item.cloud ? null : keyOf(item, view)?.configured !== true ? "key" : item.model === "" ? "model" : null;
const usable = (item: TalkProvider, view: Pick<TalkView, "key" | "geminiKey">) => missing(item, view) === null;

// Whether a start can be asked for now: a partner that is set up, and no conversation open or on its way.
const useCanStart = (view: TalkView, selected: TalkProvider | null) =>
    selected !== null && usable(selected, view) && !useLocked(view);

// What a card says of its entry (#1524): "Ready" is never said of what was not checked. An API with
// its key says the key is set. A server of one's own says its address is set, not that it answers,
// until the user checks it from its card: then whether it answered at that address. The badge's
// look repeats the words (catalogLayout.tsx).
type CardState = "in_use" | "key_set" | "address_set" | "checking" | "answered" | "no_answer" | "not_set" | "no_model";
const cardState = (item: TalkProvider, selected: boolean, view: Pick<TalkView, "key" | "geminiKey" | "check">): CardState => {
    const lacking = missing(item, view);
    if (lacking) return lacking === "key" ? "not_set" : "no_model";
    if (selected) return "in_use";
    return item.cloud ? "key_set" : checkOf(item, view)?.phase ?? "address_set";
};
const CARD_LOOKS: Readonly<Record<CardState, string>> = {
    in_use: "in_use", key_set: "ready", address_set: "address_set", checking: "checking", answered: "connected", no_answer: "not_connected",
    not_set: "not_set", no_model: "not_set",
};
// The last check of a server of one's own, while it is for the address the card shows (#1524).
const checkOf = (item: TalkProvider, view: Pick<TalkView, "check">) =>
    !item.cloud && view.check?.destination === item.destination ? view.check : null;
// What a disabled Start waits for: the key, or Gemini Live's model (#1504).
const startNeeds = (item: TalkProvider, view: Pick<TalkView, "key" | "geminiKey">): string | null => {
    const lacking = missing(item, view);
    if (lacking === "model") return "talk_ai.start_needs_model";
    if (lacking === "key") return item.id === "gemini" ? "talk_ai.start_needs_gemini_key" : "talk_ai.start_needs_key";
    return null;
};

// Whom to talk with and how to reach it, set once (PR #1497 ★3): a setup fold whose line names the
// partner and what is set, open while the partner chosen is not set up.
const Providers = ({ onStart }: { onStart: () => void }) => {
    const { t } = useI18n();
    const { view } = useTalkAiSession();
    const layout = useCatalogLayout();
    const selected = useSelected(view);
    const catalog = view.catalog;
    const ready = selected !== null && usable(selected, view);
    const status = selected
        ? t("talk_ai.providers.status", { name: selected.name, state: t(`talk_ai.state.${cardState(selected, false, view)}`) })
        : undefined;
    // A refused read of the catalog is said here, where the cards are missing for it (#1328), until
    // the catalog is read; the fold opens for it, as for a partner not set up.
    const refusal = view.catalogError;
    return (
        <SetupSection title={t("talk_ai.providers.title")} desc={t("talk_ai.providers.intro")} status={status}
            needed={(catalog !== null && !ready) || refusal !== null}>
            <section className={catalogStyles.container} aria-label={t("talk_ai.providers.title")} data-setting-id="talk_ai_providers">
                {refusal && <p role="alert" className={styles.problem} data-catalog-refusal>{talkErrorText(t, refusal)}</p>}
                {/* No layout switch here: two or three cards need no other layout (#1540). They
                    follow the layout chosen in the other catalogs. */}
                {catalog === null
                    ? !refusal && <p>{t("talk_ai.providers.loading")}</p>
                    : (["local", "api"] as const).map(group => {
                        const items = catalog.filter(item => item.cloud === (group === "api"));
                        if (items.length === 0) return null;
                        // Each system's setting under its cards, whichever is chosen: the key is set
                        // before an API is used (#1266 ★17). On the settings group's ground, so it
                        // ends on the page's right edge as the other rows do (#1233, #1266 K-2).
                        return <div key={group} data-catalog-group={group}>
                            <SectionLabelComponent sub label={t(`talk_ai.providers.group.${group}`)} desc={t(`talk_ai.providers.group_help.${group}`)} />
                            <CatalogList layout={layout}>
                                {items.map(item => <ProviderCard key={item.id} item={item} selected={selected?.id === item.id} layout={layout} onStart={onStart} />)}
                            </CatalogList>
                            <div data-settings-group>{group === "api"
                                ? <>
                                    {items.some(item => item.id === "openai") && <KeyRow />}
                                    {/* Gemini Live's own key and the model the user names (#1504). */}
                                    {items.some(item => item.id === "gemini") && <><KeyRow slot="gemini" /><GeminiModelRow /></>}
                                </>
                                : <><LocalUrlRow /><LocalVisionRow /></>}</div>
                        </div>;
                    })}
            </section>
        </SetupSection>
    );
};

// A card of the catalog. Choosing it is one press ("Choose this partner"); the chosen card offers
// the conversation's start right there, as the conversation above does (#1540).
const ProviderCard = ({ item, selected, layout, onStart }: { item: TalkProvider; selected: boolean; layout: CatalogLayout; onStart: () => void }) => {
    const { t } = useI18n();
    const { view, checkLocal } = useTalkAiSession();
    const { currentTalkAiProvider, setTalkAiProvider } = useTalkAi();
    const locked = useLocked(view);
    const canStart = useCanStart(view, selected ? item : null);
    const checking = checkOf(item, view)?.phase === "checking";
    const state = cardState(item, selected, view);
    const key = keyOf(item, view);
    const badges = <>
        <Badge>{t(item.cloud ? "talk_ai.badge.cloud" : "talk_ai.badge.local")}</Badge>
        <Badge tone={item.vision ? "active" : undefined}>{t(item.vision ? "talk_ai.badge.vision" : "talk_ai.badge.voice_only")}</Badge>
    </>;
    return <Card as="li" data-catalog-item={item.id} active={selected} data-status={state} role="group" aria-label={item.name}>
        <CardHeader><div className={catalogStyles.card_head}>
            <CardTitle>{item.name}</CardTitle>
            {layout === "list" && badges}
            <CatalogState state={CARD_LOOKS[state]}>{t(`talk_ai.state.${state}`)}</CatalogState>
        </div>
        {layout === "grid" && <div className={catalogStyles.card_badges}>{badges}</div>}
        </CardHeader>
        <CatalogFacts layout={layout}><dl className={catalogStyles.facts}>
            <div><dt>{t("talk_ai.fact.destination")}</dt><dd><code>{item.destination}</code></dd></div>
            <div><dt>{t("talk_ai.fact.input")}</dt><dd>{t(item.vision ? "talk_ai.fact.input_vision" : "talk_ai.fact.input_voice")}</dd></div>
            {item.recommended_model && <div><dt>{t("talk_ai.fact.model")}</dt><dd>{item.recommended_model}</dd></div>}
            {item.minimum_gpu_memory_gib !== null && <div><dt>{t("talk_ai.fact.gpu")}</dt>
                <dd>{t("talk_ai.fact.gpu_value", { minimum: item.minimum_gpu_memory_gib, recommended: item.recommended_gpu_memory_gib ?? item.minimum_gpu_memory_gib })}</dd></div>}
            {/* Where the key is kept, once there is one: a missing key is the card's state (#1266 K-5). */}
            {item.cloud && key?.configured && <div><dt>{t("talk_ai.fact.key")}</dt><dd>{t(keyState(key))}</dd></div>}
            {/* The model the user named (Gemini Live, #1504). */}
            {item.model !== null && <div><dt>{t("talk_ai.fact.model_named")}</dt><dd>{item.model || t("talk_ai.gemini_model.none")}</dd></div>}
            {item.cloud && <div><dt>{t("talk_ai.fact.cost")}</dt><dd>{t("talk_ai.fact.cost_value")}</dd></div>}
            {/* ADR-018, 4: Google means it for a server's connections; the app connects from the PC. */}
            {item.direct_client && <div><dt>{t("talk_ai.fact.connection")}</dt><dd>{t("talk_ai.fact.direct_client")}</dd></div>}
        </dl></CatalogFacts>
        {/* A missing key is said by the card's state and by why Start waits, not again here (#1266 K-5). */}
        <CardFooter>
            <div className={catalogStyles.actions}>
                {selected
                    ? <Button tone="primary" disabled={!canStart} onClick={onStart}>{t("talk_ai.start")}</Button>
                    : <Button tone="primary" disabled={locked || currentTalkAiProvider.state === "pending"}
                        onClick={() => void setTalkAiProvider(item.id)}>{t("talk_ai.use")}</Button>}
                {/* Whether a server of one's own answers at its address (#1524, decided on 2026-11-30 in
                    PR #1555, Decisions needed 1). It connects only when pressed, and not beside an open
                    conversation. */}
                {!item.cloud && <Button disabled={locked || checking || item.destination === ""}
                    onClick={() => void checkLocal(item.destination)}>{t("config_page.common.connection_check.button_label")}</Button>}
            </div>
            {!item.cloud && checkLine(t, item, view)}
        </CardFooter>
    </Card>;
};

// What the last check found, under the card's buttons: that the server answered, or why it did not
// in the words for a server of one's own ("Check that vLLM-Omni is running" first, #1524). A check
// the core refused says so. While it runs, the card's state says "Checking…".
const checkLine = (t: TFunction, item: TalkProvider, view: TalkView) => {
    const check = checkOf(item, view);
    const refusal = view.error?.endpoint === "/run/check_talk_ai_local_server" ? view.error.code : null;
    if (check?.phase === "answered") return <p role="status" className={styles.note} data-check="answered">{t("talk_ai.check_answered", { name: item.name })}</p>;
    const problem = check?.phase === "no_answer" ? talkErrorText(t, check.error ?? "talk_unreachable", true) : refusal ? talkErrorText(t, refusal) : null;
    return problem ? <p role="alert" className={styles.problem} data-check="no_answer">{problem}</p> : null;
};

// Where a kept key is. Both callers ask only for a key the core has.
const keyState = (key: TalkKey): string => key.stored ? "talk_ai.key.stored" : "talk_ai.key.memory";

// An API key: OpenAI's, or Gemini Live's (#1504). It is only written: the core never gives it back,
// so the field starts empty and the line under the label says where a kept one is. It saves by
// itself (#1111, #1266 K-1): Enter, or focus leaving the field, keeps what was typed; Remove forgets
// the kept key. Both end a conversation in progress, so they wait until it ends.
const KeyRow = ({ slot = "openai" }: { slot?: KeySlot }) => {
    const { t } = useI18n();
    const { view, setKey } = useTalkAiSession();
    const [value, setValue] = useState("");
    const locked = useLocked(view);
    const busy = view.pending === "key";
    const gemini = slot === "gemini";
    const kept = gemini ? view.geminiKey : view.key;
    const words = gemini ? "talk_ai.key_gemini" : "talk_ai.key";
    const keyError = view.error?.endpoint === (gemini ? "/set/data/talk_ai_gemini_auth_key" : "/set/data/talk_ai_auth_key") ? view.error.code : null;
    const save = () => {
        const key = value.trim();
        if (!key || busy || locked) return;
        setValue("");
        void setKey(key, slot);
    };
    const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
        if (event.key === "Enter") { event.preventDefault(); save(); }
        if (event.key === "Escape") setValue("");
    };
    const openKeyPage = () => { if (isTauri()) void openUrl(openai_auth_key_url).catch(() => {}); };
    // Where a kept key is; no key is said by the cards' state and by Start (#1266 K-5).
    return <div data-setting-id={gemini ? "talk_ai_gemini_key" : "talk_ai_key"}><FormRow label={t(`${words}.label`)} description={t(`${words}.desc`)}
        status={kept?.configured ? t(keyState(kept)) : undefined}
        actions={<div className={catalogStyles.actions}>
            {kept?.configured && <Button tone="danger" disabled={busy || locked} onClick={() => void setKey(null, slot)}>{t("talk_ai.key.remove")}</Button>}
            {/* Only OpenAI's page is known to the app; Gemini's is not linked (PR #1504, Decisions needed 2). */}
            {!gemini && <Button onClick={openKeyPage}>{t("config_page.common.open_auth_key_webpage")}</Button>}
            {keyError && <p role="alert" className={styles.problem}>{talkErrorText(t, keyError)}</p>}
        </div>}>
        <TextField type="password" mono autoComplete="off" spellCheck={false} value={value} readOnly={busy || locked}
            placeholder={t(kept?.configured ? "talk_ai.key.placeholder_replace" : "talk_ai.key.placeholder")}
            onChange={event => setValue(event.target.value)} onKeyDown={onKeyDown} onBlur={save} />
    </FormRow></div>;
};

// The address of the user's vLLM-Omni server. It saves by itself (#1111); a refused address is
// said under the field. It is read-only while a conversation runs.
const LocalUrlRow = () => {
    const { t } = useI18n();
    const { view } = useTalkAiSession();
    const { currentTalkAiLocalUrl, setTalkAiLocalUrl } = useTalkAi();
    const locked = useLocked(view);
    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentTalkAiLocalUrl.data,
        state: currentTalkAiLocalUrl.state,
        setFunction: setTalkAiLocalUrl,
    });
    return <EntryWithSaveButtonContainer
        setting_id="talk_ai.local_url"
        label={t("talk_ai.local_url.label")}
        desc={t("talk_ai.local_url.desc")}
        variable={variable}
        state={locked ? "pending" : currentTalkAiLocalUrl.state}
        onChangeFunction={onChangeFunction}
        saveFunction={saveFunction}
        leaveFunction={leaveFunction}
        onRevert={revert}
        error={error}
        remove_border_bottom={true}
    />;
};

// Whether the user's own server is shown the screen (#388). vLLM-Omni passes a picture on to the
// model it serves, and only the user knows whether that model takes images, as Qwen3-Omni does: it
// is off until they say so, and the card's badges follow it. Like the address, it waits while a
// conversation runs (the core ends one when it changes). The kit's switch in a form row, as the proxy's
// switches are: the forms' rule for labels (VoiceSettings.css.ts) would lay out a settings switch's
// own label as a row of two columns here.
const LocalVisionRow = () => {
    const { t } = useI18n();
    const { view } = useTalkAiSession();
    const { currentTalkAiLocalVision, toggleTalkAiLocalVision } = useTalkAi();
    const busy = useLocked(view) || currentTalkAiLocalVision.state === "pending";
    return <div data-setting-id="talk_ai_local_vision"><FormRow label={t("talk_ai.local_vision.label")} description={t("talk_ai.local_vision.desc")}>
        <Switch checked={currentTalkAiLocalVision.data === true} disabled={busy} aria-label={t("talk_ai.local_vision.label")}
            onCheckedChange={() => toggleTalkAiLocalVision()} />
    </FormRow></div>;
};

// Gemini Live's model, by Google's name for it (#1504). The app ships none: the user names one from
// Google's list. It saves by itself (#1111) and is read-only while a conversation runs. A name the
// field's check refuses is not sent; what is wrong is said under the field, in the words a refusal
// by the core is said in too.
const GeminiModelRow = () => {
    const { t } = useI18n();
    const { view } = useTalkAiSession();
    const { currentTalkAiGeminiModel, setTalkAiGeminiModel } = useTalkAi();
    const locked = useLocked(view);
    const { variable, onChangeFunction, saveFunction, leaveFunction, revert, error } = useSaveButtonLogic({
        variable: currentTalkAiGeminiModel.data,
        state: currentTalkAiGeminiModel.state,
        setFunction: setTalkAiGeminiModel,
        validate: value => { const key = geminiModelProblem(value); return key ? t(key) : null; },
        refusals: TALK_REFUSALS.gemini_model,
    });
    return <EntryWithSaveButtonContainer setting_id="talk_ai.gemini_model" label={t("talk_ai.gemini_model.label")} desc={t("talk_ai.gemini_model.desc")}
        variable={variable} state={locked ? "pending" : currentTalkAiGeminiModel.state}
        onChangeFunction={onChangeFunction} saveFunction={saveFunction} leaveFunction={leaveFunction} onRevert={revert} error={error}
        remove_border_bottom={true} />;
};

// The answer's voice and short instructions (decided on 2026-11-29 in PR #1497 ★4, #1504): set to
// taste, so folded; the line says what is in use. Empty keeps the service's own voice and gives no
// instructions. A voice is a name of one service's: choosing another partner clears it (the core).
// Both are read-only while a conversation runs, as the other settings it started with. A value the
// field's check refuses is not sent; what is wrong is said under the field, in the words a refusal
// by the core is said in too.
const Behavior = () => {
    const { t } = useI18n();
    const { view } = useTalkAiSession();
    const { currentTalkAiVoice, setTalkAiVoice, currentTalkAiInstructions, setTalkAiInstructions } = useTalkAi();
    const locked = useLocked(view);
    const voice = useSaveButtonLogic({
        variable: currentTalkAiVoice.data,
        state: currentTalkAiVoice.state,
        setFunction: setTalkAiVoice,
        validate: value => { const key = voiceProblem(value); return key ? t(key) : null; },
        refusals: TALK_REFUSALS.voice,
    });
    const instructions = useSaveButtonLogic({
        variable: currentTalkAiInstructions.data,
        state: currentTalkAiInstructions.state,
        setFunction: setTalkAiInstructions,
        validate: value => { const key = instructionsProblem(value); return key ? t(key, { count: [...value].length }) : null; },
        refusals: TALK_REFUSALS.instructions,
    });
    const voiceName = typeof currentTalkAiVoice.data === "string" && currentTalkAiVoice.data !== "" ? currentTalkAiVoice.data : t("talk_ai.voice.default");
    const given = typeof currentTalkAiInstructions.data === "string" && currentTalkAiInstructions.data !== "";
    return <div data-setting-id="talk_ai_behavior">
        <SetupSection title={t("talk_ai.behavior.title")} desc={t("talk_ai.behavior.desc")}
            status={t("talk_ai.behavior.status", { voice: voiceName, instructions: t(given ? "talk_ai.instructions.given" : "talk_ai.instructions.none") })}>
            <EntryWithSaveButtonContainer setting_id="talk_ai.voice" label={t("talk_ai.voice.label")} desc={t("talk_ai.voice.desc")}
                variable={voice.variable} state={locked ? "pending" : currentTalkAiVoice.state}
                onChangeFunction={voice.onChangeFunction} saveFunction={voice.saveFunction} leaveFunction={voice.leaveFunction}
                onRevert={voice.revert} error={voice.error} />
            <EntryWithSaveButtonContainer setting_id="talk_ai.instructions" label={t("talk_ai.instructions.label")} desc={t("talk_ai.instructions.desc")}
                variable={instructions.variable} state={locked ? "pending" : currentTalkAiInstructions.state}
                onChangeFunction={instructions.onChangeFunction} saveFunction={instructions.saveFunction} leaveFunction={instructions.leaveFunction}
                onRevert={instructions.revert} error={instructions.error} remove_border_bottom={true} />
        </SetupSection>
    </div>;
};

// The phase of the conversation, in words, with the reason it stopped; its tone repeats the words
// (DESIGN.md "Environment readout"), and starting and connecting show the working mark.
const statusOf = (t: TFunction, view: TalkView, name: string, local: boolean): { words: string; tone: EnvReadoutTone; progress?: EnvReadoutProgress } => {
    const { status } = view;
    // A proxy session is open (#1564): its section says what it does.
    if (isProxy(status)) return { words: t("talk_ai.proxy.direct_blocked"), tone: "neutral" };
    if (view.pending === "start") return { words: t("talk_ai.status.starting", { name }), tone: "warning", progress: "working" };
    if (view.pending === "stop") return { words: t("talk_ai.status.stopping"), tone: "warning", progress: "working" };
    if (status.phase === "connecting") return { words: t("talk_ai.status.connecting", { name }), tone: "warning", progress: "working" };
    if (status.phase === "ready") return { words: t(status.screen_source ? "talk_ai.status.ready_screen" : "talk_ai.status.ready", { name }), tone: "active" };
    if (status.phase === "failed") return { words: t("talk_ai.status.failed", { reason: status.error ? talkErrorText(t, status.error, local) : t("talk_ai.errors.other", { code: "-" }) }), tone: "failed" };
    return { words: t("talk_ai.status.idle"), tone: "neutral" };
};

// Starting, ending and steering a conversation, and where its answer is played. The partner is
// named here, beside Start, so a start does not need the catalog (#1540); changing it is in the
// fold below.
const Conversation = ({ onStart }: { onStart: () => void }) => {
    const { t } = useI18n();
    const { view, stop, interrupt, endTurn, setOutput } = useTalkAiSession();
    const { settings } = useVoice();
    const selected = useSelected(view);
    // A proxy session is not this conversation: it is ended in its own section.
    const active = isActive(view.status) && !isProxy(view.status);
    const locked = useLocked(view);
    const canStart = useCanStart(view, selected);
    const virtualMic = virtualMicDevice(settings);
    const needs = selected ? startNeeds(selected, view) : null;
    const local = selected !== null && !selected.cloud;
    const name = view.status.provider_name ?? selected?.name ?? "";
    const readout = statusOf(t, view, name, local);
    // A refusal of starting or of the voice is said here; the key's and the screen's at their rows.
    const startError = view.error && ["/set/enable/talk_ai", "/set/enable/talk_ai_audio", "/set/disable/talk_ai"].includes(view.error.endpoint) ? view.error.code : null;
    return (
        <section className={styles.section} aria-label={t("talk_ai.conversation.title")} data-setting-id="talk_ai_conversation">
            <SectionLabelComponent label={t("talk_ai.conversation.title")} />
            <div data-settings-group className={styles.group}>
                <EnvReadout tone={readout.tone} progress={readout.progress} reserveMark>
                    <p className={styles.status} data-phase={view.status.phase}>{readout.words}</p>
                </EnvReadout>
                {/* The core ends a conversation when what it started with changes; those controls wait. */}
                {active && <p className={styles.note}>{t("talk_ai.locked")}</p>}
                <FormRow label={t("talk_ai.partner.label")} description={t("talk_ai.partner.desc")}
                    status={selected ? t(`talk_ai.state.${cardState(selected, false, view)}`) : undefined}>
                    <p className={styles.partner} data-partner={selected?.id ?? ""}>{selected?.name ?? t("talk_ai.partner.none")}</p>
                </FormRow>
                <FormRow label={t("talk_ai.output.label")} description={t("talk_ai.output.desc")}>
                    <Select value={view.output} disabled={locked} onChange={event => setOutput(event.target.value === "virtual_mic" ? "virtual_mic" : "headphones")}>
                        <SelectOption value="headphones">{t("talk_ai.output.headphones")}</SelectOption>
                        <SelectOption value="virtual_mic" disabled={!virtualMic}>{t("talk_ai.output.virtual_mic")}</SelectOption>
                    </Select>
                </FormRow>
                {!virtualMic && <div className={styles.note}>
                    <p>{t("talk_ai.output.virtual_mic_missing")}</p>
                    <PageLinkButton tab="tts" />
                </div>}
                {/* In the control column, aligned to the rows' right end (#473, #1096, #1266 K-3). */}
                <div className={`${catalogStyles.actions} ${catalogStyles.control_column}`}>
                    <Button tone="primary" disabled={!canStart} onClick={onStart}>{t("talk_ai.start")}</Button>
                    <Button tone="quiet" disabled={!active || view.pending === "stop"} onClick={() => void stop()}>{t("talk_ai.stop")}</Button>
                    {active && view.status.phase === "ready" && <Button onClick={() => void interrupt()}>{t("talk_ai.interrupt")}</Button>}
                    {active && view.status.phase === "ready" && view.status.manual_turns &&
                        <Button onClick={() => void endTurn()}>{t("talk_ai.end_turn")}</Button>}
                </div>
                {/* What a disabled Start waits for, under it in the control column (#1096). */}
                {needs && <p className={`${styles.reason} ${catalogStyles.control_column}`}>{t(needs)}</p>}
                {local && <p className={styles.note}>{t("talk_ai.end_turn_help")}</p>}
                {startError && <p role="alert" className={styles.problem}>{talkErrorText(t, startError, local)}</p>}
            </div>
        </section>
    );
};

// The screen settings in use, on one line: "Every 1 s · 1024 px · Auto".
const screenSummary = (t: TFunction, interval: unknown, edge: unknown, detail: typeof DETAIL_CHOICES[number]) => t("talk_ai.screen.summary", {
    seconds: seconds(Number(interval)),
    px: Number(edge),
    detail: t(`talk_ai.screen.detail_short.${detail}`),
});

// Showing the screen: where it is taken from and the consent of its own, in sight. How often, how
// large and how closely it is read are set once to taste: they are in 「詳細設定」, whose line shows
// the values in use (#554, #1499).
const ScreenSharing = () => {
    const { t } = useI18n();
    const { view, stopScreen, setSource } = useTalkAiSession();
    const { currentTalkAiScreenIntervalMs, setTalkAiScreenIntervalMs, currentTalkAiScreenLongEdge, setTalkAiScreenLongEdge,
        currentTalkAiScreenDetail, setTalkAiScreenDetail } = useTalkAi();
    const selected = useSelected(view);
    const [consenting, setConsenting] = useState(false);
    const locked = useLocked(view);
    const vision = selected?.vision === true;
    const sharing = view.status.screen_source !== null || view.screen !== null;
    // A proxy session shares no screen (#1563).
    const canShare = vision && view.status.phase === "ready" && !isProxy(view.status) && view.pending === null && !sharing;
    const sources = view.sources.length > 0 ? view.sources : [...SCREEN_SOURCES];
    const intervals = choicesWith(INTERVAL_CHOICES_MS, currentTalkAiScreenIntervalMs.data, "interval");
    const edges = choicesWith(LONG_EDGE_CHOICES, currentTalkAiScreenLongEdge.data, "edge");
    const detail = DETAIL_CHOICES.find(choice => choice === currentTalkAiScreenDetail.data) ?? "auto";
    const screenError = view.error && ["/set/enable/talk_ai_screen", "/set/disable/talk_ai_screen"].includes(view.error.endpoint) ? view.error.code : null;
    return (
        <section className={styles.section} aria-label={t("talk_ai.screen.title")} data-setting-id="talk_ai_screen">
            <SectionLabelComponent label={t("talk_ai.screen.title")} desc={t("talk_ai.screen.intro")} />
            <div data-settings-group className={styles.group}>
                {selected && !vision && <p className={styles.note}>{t("talk_ai.screen.no_vision", { name: selected.name })}</p>}
                <FormRow label={t("talk_ai.screen.source.label")} description={t("talk_ai.screen.source.desc")}>
                    <Select value={view.source} disabled={!vision || sharing} onChange={event => { if (isScreenSource(event.target.value)) setSource(event.target.value); }}>
                        {sources.map(source => <SelectOption key={source} value={source}>{t(`talk_ai.screen.source.${source}`)}</SelectOption>)}
                    </Select>
                </FormRow>
                <div className={`${catalogStyles.actions} ${catalogStyles.control_column}`}>
                    <Button tone="primary" disabled={!canShare} onClick={() => setConsenting(true)}>{t("talk_ai.screen.start")}</Button>
                    {sharing && <Button tone="quiet" disabled={view.pending === "stop"} onClick={() => void stopScreen()}>{t("talk_ai.screen.stop")}</Button>}
                </div>
                {vision && view.status.phase !== "ready" && <p className={`${styles.reason} ${catalogStyles.control_column}`}>{t("talk_ai.screen.needs_conversation")}</p>}
                {screenError && <p role="alert" className={styles.problem}>{talkErrorText(t, screenError)}</p>}
            </div>
            <AdvancedSection status={screenSummary(t, currentTalkAiScreenIntervalMs.data, currentTalkAiScreenLongEdge.data, detail)}>
                <FormRow label={t("talk_ai.screen.interval.label")} description={t("talk_ai.screen.interval.desc")}>
                    <Select value={String(currentTalkAiScreenIntervalMs.data)} disabled={locked || currentTalkAiScreenIntervalMs.state === "pending"}
                        onChange={event => void setTalkAiScreenIntervalMs(Number(event.target.value))}>
                        {intervals.map(ms => <SelectOption key={ms} value={String(ms)}>
                            {t(ms === 1000 ? "talk_ai.screen.interval.default" : "talk_ai.screen.interval.value", { seconds: seconds(ms) })}</SelectOption>)}
                    </Select>
                </FormRow>
                <FormRow label={t("talk_ai.screen.long_edge.label")} description={t("talk_ai.screen.long_edge.desc")}>
                    <Select value={String(currentTalkAiScreenLongEdge.data)} disabled={locked || currentTalkAiScreenLongEdge.state === "pending"}
                        onChange={event => void setTalkAiScreenLongEdge(Number(event.target.value))}>
                        {edges.map(px => <SelectOption key={px} value={String(px)}>
                            {t(px === 1024 ? "talk_ai.screen.long_edge.default" : "talk_ai.screen.long_edge.value", { px })}</SelectOption>)}
                    </Select>
                </FormRow>
                <FormRow label={t("talk_ai.screen.detail.label")} description={t("talk_ai.screen.detail.desc")}>
                    <Select value={String(currentTalkAiScreenDetail.data)} disabled={locked || currentTalkAiScreenDetail.state === "pending"}
                        onChange={event => void setTalkAiScreenDetail(event.target.value)}>
                        {DETAIL_CHOICES.map(choice => <SelectOption key={choice} value={choice}>{t(`talk_ai.screen.detail.${choice}`)}</SelectOption>)}
                    </Select>
                </FormRow>
            </AdvancedSection>
            {consenting && selected && <TalkAiScreenDialog provider={selected} source={view.source}
                interval={Number(currentTalkAiScreenIntervalMs.data)} edge={Number(currentTalkAiScreenLongEdge.data)} detail={detail}
                onClose={() => setConsenting(false)} />}
        </section>
    );
};
