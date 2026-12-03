import { useEffect, useId, useState } from "react";
import type { KeyboardEvent } from "react";
import { useI18n } from "@useI18n";
import { useTalkAi } from "@logics_configs";
import { Select, SelectOption, Switch, TextField } from "astarot-segal";
import { AVATAR_CORNERS, AVATAR_SIZES, modelProblem } from "../../../../../../logics/avatarOverlay/avatarSettings.ts";
import { FormRow } from "../_components/form_row/FormRow";
import { SetupSection } from "../_components/setup_section/SetupSection";
import { PathPickButton } from "../_components/path_field/PathField";
import { FieldProblem } from "../_components/field_problem/FieldProblem";
import * as pathStyles from "../_components/path_field/PathField.css.ts";
import * as problemStyles from "../_components/field_problem/FieldProblem.css.ts";
import * as styles from "./TalkAi.css.ts";

// The file name at the end of a path, for the fold's line: the folders stay out of sight.
const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

// The AI's avatar on the screen (#977): the user's own VRM file, shown in a corner of the screen
// while a conversation with the talk AI is open, its face following the answer's emotion and voice.
// Set once to taste, so folded; its line says whether it is on and which file. None of these ends
// a conversation. The file stays on the PC: only the avatar's window reads it.
export const TalkAiAvatar = () => {
    const { t } = useI18n();
    const { currentTalkAiAvatarOverlay, toggleTalkAiAvatarOverlay, currentTalkAiAvatarModel, setTalkAiAvatarModel,
        currentTalkAiAvatarCorner, setTalkAiAvatarCorner, currentTalkAiAvatarSize, setTalkAiAvatarSize } = useTalkAi();
    const saved = typeof currentTalkAiAvatarModel.data === "string" ? currentTalkAiAvatarModel.data : "";
    const [draft, setDraft] = useState(saved);
    const [unavailable, setUnavailable] = useState<string | null>(null);
    useEffect(() => { setDraft(saved); }, [saved]);
    const problemId = useId();
    const enabled = currentTalkAiAvatarOverlay.data === true;
    const problemKey = modelProblem(draft);
    const problem = problemKey ? t(problemKey) : unavailable;
    // Kept when it is a VRM file's path, at Enter, when focus leaves the field and when one is picked.
    const save = (path: string) => {
        if (path === saved || modelProblem(path) !== null) return;
        void setTalkAiAvatarModel(path);
    };
    const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
        if (event.key === "Enter") { event.preventDefault(); save(draft); }
        if (event.key === "Escape") setDraft(saved);
    };
    const label = t("talk_ai.avatar.model.label");
    const status = t(enabled ? "talk_ai.avatar.status_on" : "talk_ai.avatar.status_off", { file: saved ? fileName(saved) : t("talk_ai.avatar.model.none") });
    const size = Number(currentTalkAiAvatarSize.data);
    const sizes = AVATAR_SIZES.some(choice => choice === size) || !Number.isInteger(size) ? [...AVATAR_SIZES] : [...AVATAR_SIZES, size].sort((a, b) => a - b);
    return <div data-setting-id="talk_ai_avatar">
        <SetupSection title={t("talk_ai.avatar.title")} desc={t("talk_ai.avatar.desc")} status={status}>
            <FormRow label={t("talk_ai.avatar.enable.label")} description={t("talk_ai.avatar.enable.desc")}>
                <Switch checked={enabled} disabled={currentTalkAiAvatarOverlay.state === "pending"} aria-label={t("talk_ai.avatar.enable.label")}
                    onCheckedChange={() => toggleTalkAiAvatarOverlay()} />
            </FormRow>
            <FormRow label={label} description={t("talk_ai.avatar.model.desc")}>
                <div className={`${problemStyles.field} ${pathStyles.path_field}`} data-path-field="file">
                    <div className={pathStyles.line}>
                        <TextField mono value={draft} spellCheck={false} placeholder={t("talk_ai.avatar.model.placeholder")}
                            disabled={currentTalkAiAvatarModel.state === "pending"} aria-invalid={problem ? true : undefined}
                            aria-describedby={problem ? problemId : undefined}
                            onChange={event => { setUnavailable(null); setDraft(event.target.value); }}
                            onKeyDown={onKeyDown} onBlur={() => save(draft)} />
                        <PathPickButton pick={{ kind: "file", extensions: ["vrm"] }} label={label} current={draft}
                            disabled={currentTalkAiAvatarModel.state === "pending"}
                            onPicked={path => { setUnavailable(null); setDraft(path); save(path); }}
                            onUnavailable={code => setUnavailable(t(`path_picker.${code}`))} />
                    </div>
                    {problem && <FieldProblem id={problemId} text={problem} />}
                </div>
            </FormRow>
            <FormRow label={t("talk_ai.avatar.corner.label")} description={t("talk_ai.avatar.corner.desc")}>
                <Select value={String(currentTalkAiAvatarCorner.data)} disabled={currentTalkAiAvatarCorner.state === "pending"}
                    onChange={event => void setTalkAiAvatarCorner(event.target.value)}>
                    {AVATAR_CORNERS.map(corner => <SelectOption key={corner} value={corner}>{t(`talk_ai.avatar.corner.${corner}`)}</SelectOption>)}
                </Select>
            </FormRow>
            <FormRow label={t("talk_ai.avatar.size.label")} description={t("talk_ai.avatar.size.desc")}>
                <Select value={String(size)} disabled={currentTalkAiAvatarSize.state === "pending"}
                    onChange={event => void setTalkAiAvatarSize(Number(event.target.value))}>
                    {sizes.map(choice => <SelectOption key={choice} value={String(choice)}>
                        {t(choice === 40 ? "talk_ai.avatar.size.default" : "talk_ai.avatar.size.value", { percent: choice })}</SelectOption>)}
                </Select>
            </FormRow>
            <p className={styles.note}>{t("talk_ai.avatar.note")}</p>
        </SetupSection>
    </div>;
};
