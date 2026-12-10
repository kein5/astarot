import { Fragment, useEffect, useId, useState } from "react";
import clsx from "clsx";
import { useI18n } from "@useI18n";
import { useUsageEnvironment, useUsagePresets } from "@logics_configs";
import TuneSvg from "@images/mui_discover_tune.svg?react";
import ArrowDownSvg from "@images/narrow_arrow_down.svg?react";
import HelpSvg from "@images/help.svg?react";
import { Tooltip } from "astarot-segal";
import * as styles from "./UsagePresetSelector.css.ts";
import {
    USAGE_ENVIRONMENTS,
    USAGE_PRESETS,
    pickedEnvironment,
    pickedPresets,
    presetsChange,
    togglePreset,
    usageEnvironmentDescKey,
    usageEnvironmentLabelKey,
    usagePresetLabelKey,
    usagePresetDescKey,
} from "../../../../../logics/configs/usagePresets.ts";

// The uses at the top of the settings menu (#554, Q-13; two axes since #1570, ★2): where the app is
// used (one of three), and what for (several can be picked, Q-09). They choose which features the
// main page's switches and this menu show. Picking changes what is shown, never a setting
// (usagePresets.ts): no feature turns on or off, and no device, route or model changes. The list
// opens under its button inside the rail; the icon rail closes it, as it has no room for the words.
// Following #614 (#1106), explanations stay in hover/focus tooltips beside the rail rather than
// taking up always-visible space in the list.
export const UsagePresetSelector = ({ isCompact }: { isCompact: boolean }) => {
    const { t } = useI18n();
    const { currentUsagePresets, setUsagePresets } = useUsagePresets();
    const { currentUsageEnvironment, setUsageEnvironment } = useUsageEnvironment();
    const picked = pickedPresets(currentUsagePresets.data);
    const environment = pickedEnvironment(currentUsageEnvironment.data);
    const pending = currentUsagePresets.state === "pending";
    const environmentPending = currentUsageEnvironment.state === "pending";
    const [open, setOpen] = useState(false);
    const listId = useId();
    const helpId = `${listId}-help`;
    useEffect(() => { if (isCompact) setOpen(false); }, [isCompact]);
    const expanded = open && !isCompact && picked !== null;

    // Both axes on one line: 「VR・翻訳」.
    const names = picked
        ? t("config_page.usage_presets.summary", {
            environment: t(usageEnvironmentLabelKey(environment)),
            names: picked.map(id => t(usagePresetLabelKey(id))).join(t("config_page.usage_presets.list_separator")),
        })
        : t("common.loading");
    const name = t("config_page.usage_presets.button_label", { names });
    const help = t("config_page.usage_presets.help");

    return (
        <div className={styles.container}>
            {/* In the full rail the tooltip says what the uses do. The icon rail has no tooltip and no
                title (D-21): the rail widens as soon as the pointer or the keyboard focus reaches it,
                which shows the button's words, so a tooltip of the icon would open on a button still
                widening. The words stay the button's name. */}
            <Tooltip bare placement="right" title={isCompact ? undefined : help}>
                <button type="button" className={styles.toggle} aria-expanded={expanded} aria-controls={listId}
                    aria-label={name} aria-describedby={helpId} disabled={picked === null}
                    data-usage-presets onClick={() => setOpen(value => !value)}>
                    <TuneSvg aria-hidden="true" className={styles.icon} />
                    <span className={clsx(styles.words, { [styles.hidden]: isCompact })} aria-hidden="true">
                        <span className={styles.title}>
                            <span>{t("config_page.usage_presets.title")}</span>
                            <HelpSvg aria-hidden="true" className={styles.titleHintMark} />
                        </span>
                        <span className={styles.names}>{names}</span>
                    </span>
                    {!isCompact && <ArrowDownSvg aria-hidden="true" className={clsx(styles.caret, { [styles.caretOpen]: expanded })} />}
                </button>
            </Tooltip>
            <span id={helpId} className={styles.visuallyHidden}>{help}</span>
            {expanded && picked && (
                <div id={listId} className={styles.lists}>
                    {/* Where the app is used: one of three, above what it is used for. */}
                    <fieldset aria-describedby={helpId} className={styles.list}>
                        <legend className={styles.legend}>{t("config_page.usage_presets.environment_title")}</legend>
                        {USAGE_ENVIRONMENTS.map(id => {
                            const desc = t(usageEnvironmentDescKey(id));
                            const descId = `${listId}-environment-${id}-desc`;
                            return (
                                <Fragment key={id}>
                                    <Tooltip bare placement="right" title={desc}>
                                        <label className={styles.item}>
                                            <input type="radio" className={styles.radio} name={`${listId}-environment`} checked={environment === id}
                                                disabled={environmentPending} aria-describedby={descId} data-usage-environment={id}
                                                onChange={() => setUsageEnvironment(id)} />
                                            <span className={styles.itemLabel}>
                                                <span>{t(usageEnvironmentLabelKey(id))}</span>
                                                <HelpSvg aria-hidden="true" className={styles.hintMark} />
                                            </span>
                                        </label>
                                    </Tooltip>
                                    <span id={descId} className={styles.visuallyHidden}>{desc}</span>
                                </Fragment>
                            );
                        })}
                    </fieldset>
                    <fieldset aria-describedby={helpId} className={styles.list}>
                        <legend className={styles.legend}>{t("config_page.usage_presets.purpose_title")}</legend>
                        {USAGE_PRESETS.map(({ id }) => {
                            const checked = picked.includes(id);
                            // The last use picked stays: something is always picked.
                            const last = checked && picked.length === 1;
                            const desc = t(usagePresetDescKey(id));
                            const descId = `${listId}-${id}-desc`;
                            return (
                                <Fragment key={id}>
                                    <Tooltip bare placement="right" title={desc}>
                                        <label className={styles.item}>
                                            <input type="checkbox" className={styles.checkbox} checked={checked} disabled={pending || last}
                                                aria-describedby={descId} data-usage-preset={id}
                                                onChange={() => setUsagePresets(presetsChange(togglePreset(picked, id), currentUsagePresets.data))} />
                                            <span className={styles.itemLabel}>
                                                <span>{t(usagePresetLabelKey(id))}</span>
                                                <HelpSvg aria-hidden="true" className={styles.hintMark} />
                                            </span>
                                        </label>
                                    </Tooltip>
                                    <span id={descId} className={styles.visuallyHidden}>{desc}</span>
                                </Fragment>
                            );
                        })}
                    </fieldset>
                </div>
            )}
        </div>
    );
};
