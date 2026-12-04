import * as styles from "./ExperimentalFeatures.css.ts";
import { useI18n } from "@useI18n";
import { useExperimentalFeatures } from "@logics_configs";
import {
    EXPERIMENTAL_FEATURES,
    isExperimentalFeatureEnabled,
    experimentalFeatureLabelKey,
    experimentalFeatureDescKey,
    experimentalFeatureLeadKey,
    experimentalFeatureRequest,
} from "../../../../../../logics/configs/experimentalFeatures.ts";
import type { ExperimentalFeature, ExperimentalFeatureValues } from "../../../../../../logics/configs/experimentalFeatures.ts";
import { SwitchContainer } from "../_templates/Templates";
import { SectionLabelComponent } from "../_components";
import { HintDescriptions } from "../_components/hint/Hint";
import { PagePointer } from "../_components/page_pointer/PagePointer";
import { AvatarParametersSettings } from "./AvatarParameters";

type Current = { state?: string; data?: unknown };

type ListProps = {
    features: readonly ExperimentalFeature[];
    current: Current;
    setValues: (values: ExperimentalFeatureValues) => unknown;
};

// Features that came from the experimental branch after their hands-on checks. Every one is
// off until the user turns it on here (Issue #361). The VR UI, listed here while it was on trial
// (#554, Q-05), is on the VR page again (#1077, decision 9 (a)).
export const ExperimentalFeatures = () => {
    const { currentExperimentalFeatures, setExperimentalFeatures } = useExperimentalFeatures();
    return (
        <ExperimentalFeatureList
            features={EXPERIMENTAL_FEATURES}
            current={currentExperimentalFeatures}
            setValues={setExperimentalFeatures}
        />
    );
};

// The rows' general descriptions and the trial notice are hints here (#614, #1013). A sentence that
// says what turning a feature on changes beyond it stays on screen.
export const ExperimentalFeatureList = ({ features, current, setValues }: ListProps) => {
    const { t } = useI18n();
    return (
        <HintDescriptions>
        <div className={styles.container}>
            {/* Like every other page, it starts with its category heading; the trial notice is
                the heading's hint (#614, #1013). */}
            <SectionLabelComponent label={t("config_page.experimental_features.section_label")}
                desc={t("config_page.experimental_features.notice")} />
            {features.length === 0
                ? <p className={styles.empty}>{t("config_page.experimental_features.empty")}</p>
                : features.map(({ id }) => {
                    const enabled = isExperimentalFeatureEnabled(current.data, id);
                    const lead = experimentalFeatureLeadKey(id);
                    return (
                        <div key={id}>
                            <SwitchContainer
                                setting_id={`experimental_features.${id}`}
                                label={t(experimentalFeatureLabelKey(id))}
                                // What turning it on changes beyond the feature is read before it is turned
                                // on: that sentence stays on screen, and how it is used is the hint.
                                lead={lead ? t(lead) : undefined}
                                desc={t(experimentalFeatureDescKey(id))}
                                variable={{ state: current.state, data: enabled }}
                                toggleFunction={() => setValues(experimentalFeatureRequest(id, !enabled))}
                            />
                            {/* The page it adds is in another group of the menu: a row leads there
                                (DESIGN.md "Roles in settings", #1266 K-4). */}
                            {id === "saved_phrases" && enabled && <PagePointer label={t("config_page.experimental_features.items.saved_phrases.page.label")}
                                description={t("config_page.experimental_features.items.saved_phrases.page.desc")} tab="saved_phrases" />}
                            {/* The avatar link's parts and parameter names (#382), set where it is turned on. */}
                            {id === "avatar_parameters" && enabled && <AvatarParametersSettings />}
                        </div>
                    );
                })}
        </div>
        </HintDescriptions>
    );
};
