import { useEffect, useId } from "react";
import { useI18n } from "@useI18n";
import { useVoice } from "../../../../../../logics/voice/useVoice";
import { useSpeechServers } from "../../../../../../logics/voice/useSpeechServers";
import type { ModelOptions, TtsModelCapabilities, VoiceModelRole, VoiceSettings } from "../../../../../../logics/voice/useVoice";
import type { SpeechServerRow } from "../../../../../../logics/voice/useSpeechServers";
import { EnvReadout } from "../_components/env_readout/EnvReadout";
import { FormRow } from "../_components/form_row/FormRow";
import * as styles from "../advanced_settings/VoiceSettings.css.ts";
import { Button, Select, SelectOption, TextField, Textarea } from "astarot-segal";

// Control characters other than tab, line feed and carriage return: an instruction with one is not valid.
// biome-ignore lint/suspicious/noControlCharactersInRegex: the control characters are what it looks for.
const CONTROL_CHARACTERS = /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/;
// What a tag's words cannot hold (native/tts/src/settings.rs, valid_style_tag): any control
// character, a square bracket, which would end the tag or open another, or the angle brackets of a
// scoped tag such as <whisper>.
// biome-ignore lint/suspicious/noControlCharactersInRegex: the control characters are what it looks for.
const NOT_IN_A_TAG = /[\x00-\x1f\x7f[\]<>]/;
// The core's bounds of Irodori-TTS v5's voice caption and tag, in characters (#1998).
const VOICE_CAPTION_MAX = 500, STYLE_TAG_MAX = 100;

const invalidCaption = (caption: string) => Array.from(caption).length > VOICE_CAPTION_MAX || CONTROL_CHARACTERS.test(caption);
const invalidTag = (tag: string) => Array.from(tag).length > STYLE_TAG_MAX || NOT_IN_A_TAG.test(tag);

export const validGenerationOptions = (draft: VoiceSettings) => ["japanese", "multilingual"].every(role => {
    const seed = draft[`${role}_seed`] || "", instruction = draft[`${role}_instructions`] || "";
    return (!seed || (/^[0-9]{1,16}$/.test(seed) && BigInt(seed) <= 9007199254740991n)) &&
        Array.from(instruction).length <= 4000 && !CONTROL_CHARACTERS.test(instruction) &&
        !invalidCaption(draft[`${role}_voice_caption`] || "") && !invalidTag(draft[`${role}_style_tag`] || "");
});

// One role's generation fields (seed and instructions) in the TTS draft; `field` writes one field
// of the draft and `errorId` names the page's message about invalid options.
// The model options of a role when they answer for the saved settings and the draft: the same
// server and URL, and for the bundled server the same run. Otherwise none (not known yet).
export const currentModelOptions = ({ role, saved, draft, row, owner }: { role: VoiceModelRole; saved: VoiceSettings | null | undefined;
    draft: VoiceSettings; row: ModelOptions | undefined; owner: SpeechServerRow | undefined }): TtsModelCapabilities | null => {
    const server = saved?.[`${role}_server`], url = saved?.[`${role}_url`];
    const canQuery = server === "bundled" ? owner?.state === "ready" : !!url;
    const matches = canQuery && row !== undefined && row.server === server && row.configured_url === url &&
        (server !== "bundled" || (row.server_generation === owner?.generation && row.base_url === owner?.base_url)) &&
        draft[`${role}_server`] === server && draft[`${role}_url`] === url;
    return matches ? row.options ?? null : null;
};

export interface GenerationOptionsProps {
    role: VoiceModelRole;
    draft: VoiceSettings;
    field: (key: string, value: string) => void;
    errorId: string;
}

export const GenerationOptions = ({ role, draft, field, errorId }: GenerationOptionsProps) => {
    const { t } = useI18n();
    const { settings, modelOptions, send } = useVoice();
    const { state } = useSpeechServers();
    const server = settings?.[`${role}_server`], url = settings?.[`${role}_url`];
    const owner = state[role];
    const reasonId = useId();
    const seedRangeId = useId();
    const countId = useId();
    const captionCountId = useId();
    const captionUnusedId = useId();
    const generation = owner?.generation, phase = owner?.state;
    const canQuery = server === "bundled" ? phase === "ready" : !!url;
    useEffect(() => {
        if (!canQuery) return;
        const query = () => send("/get/data/tts_model_options", { role });
        void query();
        const timer = setInterval(query, 10000);
        return () => clearInterval(timer);
    }, [role, server, url, generation, phase, canQuery, send]);
    const options = currentModelOptions({ role, saved: settings, draft, row: modelOptions[role], owner });
    const seedKey = `${role}_seed`, instructionKey = `${role}_instructions`;
    const captionKey = `${role}_voice_caption`, tagKey = `${role}_style_tag`;
    const seed = draft[seedKey] || "", instructions = draft[instructionKey] || "";
    const caption = draft[captionKey] || "", tag = draft[tagKey] || "";
    const fixed = seed !== "";
    // BigInt reads only a seed of digits: any other is invalid before it.
    const invalidSeed = !/^[0-9]{1,16}$/.test(seed) || BigInt(seed) > 9007199254740991n;
    const invalidInstructions = Array.from(instructions).length > 4000 || CONTROL_CHARACTERS.test(instructions);
    const invalidVoiceCaption = invalidCaption(caption), invalidStyleTag = invalidTag(tag);
    // Irodori-TTS v5's voice caption and tag (#1998) are shown where the model takes them, and where
    // one is saved, so that it can be read and cleared under another model.
    const showCaption = !!options?.voice_caption || caption !== "", showTag = !!options?.tags || tag !== "";
    // The caption describes the voice of "none" alone: with another voice it is kept, and not sent.
    const captionUnused = caption.trim() !== "" && (draft[`${role}_voice`] || "none") !== "none";
    const outsideSeedRange = options?.seed && fixed && /^[0-9]{1,16}$/.test(seed) &&
        (BigInt(seed) < BigInt(options.seed.minimum) || BigInt(seed) > BigInt(options.seed.maximum));
    const support = (value: unknown) => t(`voice_ui.${!options ? "not_confirmed" : value ? "supported" : "not_supported"}`);
    return <>
        <label>{t("voice_ui.seed_mode")}<Select aria-label={t("voice_ui.seed_mode")} value={fixed ? "fixed" : "random"}
            onChange={e => field(seedKey, e.target.value === "fixed" ? "0" : "")}>
            <SelectOption value="random">{t("voice_ui.seed_random")}</SelectOption><SelectOption value="fixed">{t("voice_ui.seed_fixed")}</SelectOption>
        </Select></label>
        {fixed && <label>{t("voice_ui.seed_value")}<TextField inputMode="numeric" value={seed} placeholder={t("voice_ui.example", { value: "12345" })}
            invalid={invalidSeed || !!outsideSeedRange}
            aria-describedby={[invalidSeed ? errorId : null, outsideSeedRange ? seedRangeId : null].filter(Boolean).join(" ") || undefined}
            onChange={e => field(seedKey, e.target.value)} /></label>}
        {/* What the field is for is the label's hint (#614); the count of its characters stays in sight
            under it, as they are typed, and is part of what the field says. */}
        <FormRow label={t("voice_ui.instruction")} description={t("voice_ui.instruction_desc")} fold={false}
            actions={<p id={countId} className={styles.count}>{t("voice_ui.instruction_count", { count: Array.from(instructions).length })}</p>}>
            <Textarea invalid={invalidInstructions} aria-describedby={[countId, invalidInstructions ? errorId : null].filter(Boolean).join(" ")} aria-label={t("voice_ui.instruction")} value={instructions} maxLength={8000} rows={3}
                placeholder={t("voice_ui.example", { value: t("voice_ui.instruction_example") })}
                onChange={e => field(instructionKey, e.target.value)} />
        </FormRow>
        {showCaption && <FormRow label={t("voice_ui.voice_caption")} description={t("voice_ui.voice_caption_desc")} fold={false}
            actions={<p id={captionCountId} className={styles.count}>{t("voice_ui.voice_caption_count", { count: Array.from(caption).length })}</p>}>
            <Textarea invalid={invalidVoiceCaption} aria-label={t("voice_ui.voice_caption")} value={caption} maxLength={1000} rows={2}
                aria-describedby={[captionCountId, captionUnused ? captionUnusedId : null, invalidVoiceCaption ? errorId : null].filter(Boolean).join(" ")}
                placeholder={t("voice_ui.example", { value: t("voice_ui.voice_caption_example") })}
                onChange={e => field(captionKey, e.target.value)} />
        </FormRow>}
        {showCaption && captionUnused && <p id={captionUnusedId}>{t("voice_ui.voice_caption_unused")}</p>}
        {showTag && <FormRow label={t("voice_ui.style_tag")} description={t("voice_ui.style_tag_desc")}>
            {/* English words, as the model's tags are written: in the monospaced font, as an address is (#476). */}
            <TextField mono invalid={invalidStyleTag} aria-label={t("voice_ui.style_tag")} value={tag} maxLength={200}
                aria-describedby={invalidStyleTag ? errorId : undefined}
                placeholder={t("voice_ui.example", { value: t("voice_ui.style_tag_example") })}
                onChange={e => field(tagKey, e.target.value)} />
        </FormRow>}
        {/* A model that takes Irodori-TTS v5's voice description or tags says so too; the others, as before. */}
        <EnvReadout><p>{t("voice_ui.option_support", { seed: support(options?.seed), instruction: support(options?.instructions) }) +
            (options?.voice_caption || options?.tags ? ` · ${t("voice_ui.option_support_v5", { caption: support(options.voice_caption), tags: support(options.tags) })}` : "")}
            {options?.model ? ` · ${options.model}` : ""}</p></EnvReadout>
        {(fixed || instructions.trim() || caption.trim() || tag.trim()) && (!options || (fixed && !options.seed) || (instructions.trim() && !options.instructions)
            || (caption.trim() && !options.voice_caption) || (tag.trim() && !options.tags)) &&
            <p>{t("voice_ui.options_warning")}</p>}
        {outsideSeedRange && <p id={seedRangeId} role="alert">{t("voice_ui.seed_range", options.seed)}</p>}
        {/* In the control column, under the fields it checks (#473). */}
        <div className={`${styles.actions} ${styles.control_column}`}>
            <Button disabled={!canQuery} aria-describedby={canQuery ? undefined : reasonId}
                onClick={() => send("/get/data/tts_model_options", { role })}>{t("voice_ui.check_options")}</Button>
        </div>
        {/* A disabled check says what it waits for: a saved URL, or the bundled server running. */}
        {!canQuery && <p id={reasonId}>{t(server === "bundled" ? "voice_ui.check_needs_server" : "voice_ui.check_needs_url")}</p>}
    </>;
};
