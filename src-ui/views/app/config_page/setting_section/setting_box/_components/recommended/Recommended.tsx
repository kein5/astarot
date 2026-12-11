import { useI18n } from "@useI18n";
import { createLanguageNames } from "../../../../../../../logics/common/languageNames";
import type { RecommendationReason } from "../../../../../../../logics/voice/recommendedModels";
import { Badge } from "astarot-segal";
import { Hint } from "../hint/Hint";
import * as styles from "./Recommended.css.ts";

// The mark of the option the app recommends (#1514), the same wherever a model, an engine, a
// server or a file type is chosen: the setup, the speech recognition and translation pages and the
// catalogs. The names of the options stay as they are; the mark is a badge after them, and why it
// is recommended is the badge's hint (the settings keep their explanations in hints, #614): the
// reason in one sentence, then that it is advice, since how well a model runs depends on the PC
// (logics/voice/recommendedModels.ts says where each recommendation comes from). A choice drawn as
// a list (a <select>) cannot hold a badge: its option says it in its words (recommended.option,
// "Bundled server (recommended)"), and the choice's status line under its label says whether what
// is set is the recommended one.

// The hint's words for a reason.
export const useRecommendationReason = () => {
    const { t, i18n } = useI18n();
    const names = createLanguageNames(i18n?.language || "en");
    return (reason: RecommendationReason): string => {
        const why = reason.kind === "language"
            ? t(reason.screen ? "recommended.reason.language_screen" : "recommended.reason.language",
                { language: names.fromCode(reason.language, reason.language) ?? reason.language })
            : reason.kind === "detects" ? t("recommended.reason.detects", { count: reason.count })
            : reason.kind === "accuracy" ? t(reason.gpu ? "recommended.reason.accuracy_gpu" : "recommended.reason.accuracy", { model: reason.model })
            : reason.kind === "voice_accuracy"
                ? t(reason.gpu ? "recommended.reason.voice_accuracy_gpu" : "recommended.reason.voice_accuracy", { model: reason.model })
            : t(`recommended.reason.${reason.kind}`);
        return `${why}\n${t("recommended.advice")}`;
    };
};

// The badge "Recommended" with its hint, after the name of the option it marks: a card's line of
// badges, an option of a choice drawn as buttons.
export const RecommendedBadge = ({ reason }: { reason: RecommendationReason }) => {
    const { t } = useI18n();
    const words = useRecommendationReason();
    return <span className={styles.mark} data-hint-host data-recommended>
        <Badge tone="accent">{t("recommended.badge")}</Badge>
        <Hint text={words(reason)} focusable />
    </span>;
};

// The status of a choice drawn as a list, under its label: the badge when what is set is the
// recommended option, otherwise which one is ("Recommended: Qwen3-ASR 0.6B · Q8_0"), with the hint.
export interface RecommendedStatusProps {
    reason: RecommendationReason;
    // The recommended option's name as the choice lists it.
    name: string;
    // What is set is the recommended option.
    current: boolean;
}
export const RecommendedStatus = ({ reason, name, current }: RecommendedStatusProps) => {
    const { t } = useI18n();
    const words = useRecommendationReason();
    return <span className={styles.status} data-hint-host data-recommended={current ? "current" : "other"}>
        {current ? <Badge tone="accent">{t("recommended.badge")}</Badge> : <span>{t("recommended.other", { name })}</span>}
        <Hint text={words(reason)} focusable />
    </span>;
};
