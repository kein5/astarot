import { useId, useState } from "react";
import { useI18n } from "@useI18n";
import { ui_configs } from "@ui_configs";
import { useAppearance, useUsageEnvironment, useUsagePresets, useVr } from "@logics_configs";
import { useWindow } from "@logics_common";
import { createLanguageNames } from "../../../logics/common/languageNames.ts";
import {
    ALL_PRESET_ID, USAGE_ENVIRONMENTS, USAGE_PRESETS, pickedEnvironment, pickedPresets, presetsChange, togglePreset,
    usageEnvironmentDescKey, usageEnvironmentLabelKey, usagePresetDescKey, usagePresetLabelKey,
} from "../../../logics/configs/usagePresets.ts";
import { LARGER_TEXT, displayDefaults } from "../../../logics/setup/setupUses.ts";
import { DESKTOP_CAPTION_FIELDS, fieldChanges } from "../../../logics/configs/config_page_setter/fieldChanges.ts";
import type { DisplayDefault } from "../../../logics/setup/setupUses.ts";
import * as ui from "./FirstRunSetupController.css.ts";
import { Button, DialogFooter } from "astarot-segal";

// The default use before one is chosen, and after "Show everything" is unticked (#1572, ★6 (a)).
const DEFAULT_USES = ["translation"];

// The first step of the first-run setup (#1572; 3.5 of
// docs/design/information-architecture/usage-presets-review-2026-11-30.md): the UI language, where
// ASTAROT is used and what for, before anything is prepared. Each choice is saved as it is made and
// is the same as the one at the top of the settings menu (USAGE_PRESETS, USAGE_ENVIRONMENT); the
// language applies at once, so the rest of the setup is in it. "Later" leaves what is chosen, and
// without a choice the defaults stay (both, translation). Nothing here turns a feature on, opens
// the microphone, downloads or sends.
//
// The display settings the place and the uses suggest (setupUses.ts, ★1 (a)) are offered behind one
// checkbox, not ticked, and applied only by "Next" when it is ticked.
export const FirstRunUsesStep = ({ onLater, onNext }: { onLater: () => void; onNext: () => void }) => {
    const { t, i18n } = useI18n();
    const { currentUiLanguage, setUiLanguage, currentUiScaling, setUiScaling } = useAppearance();
    const { currentUsagePresets, setUsagePresets } = useUsagePresets();
    const { currentUsageEnvironment, setUsageEnvironment } = useUsageEnvironment();
    const vr = useVr();
    const { asyncUpdateBreakPoint } = useWindow();
    const id = useId();
    const [applyDefaults, setApplyDefaults] = useState(false);
    const picked = pickedPresets(currentUsagePresets.data);
    const everything = picked?.includes(ALL_PRESET_ID) === true;
    const environment = pickedEnvironment(currentUsageEnvironment.data);
    const usesPending = currentUsagePresets.state === "pending" || picked === null;
    const offers = displayDefaults(environment, picked, {
        desktopCaptions: vr.currentIsEnabledOverlayDesktop.data, vrCaptions: vr.currentIsEnabledOverlaySmallLog.data,
        uiScaling: currentUiScaling.data, desktopSettings: vr.currentOverlayDesktopSettings.data,
    });
    // Larger captions on the desktop, never smaller than they are. Only the size and the opacity
    // are sent, so the rest stays as saved (AR-07).
    const setOverlayDesktop = (settings: NonNullable<typeof vr.currentOverlayDesktopSettings.data>) =>
        vr.setOverlayDesktopSettings(fieldChanges(DESKTOP_CAPTION_FIELDS,
            { font_size: Math.max(settings.font_size, LARGER_TEXT.font_size), opacity: Math.max(settings.opacity, LARGER_TEXT.opacity) }));
    const apply = (offer: DisplayDefault) => {
        if (offer === "desktop_captions") vr.toggleIsEnabledOverlayDesktop();
        if (offer === "vr_captions") vr.toggleIsEnabledOverlaySmallLog();
        if (offer === "larger_text") {
            const settings = vr.currentOverlayDesktopSettings.data;
            // The answer is the setting's own state, as for every setting.
            if (environment !== "vr" && settings) void setOverlayDesktop(settings);
            if (typeof currentUiScaling.data === "number" && currentUiScaling.data < LARGER_TEXT.ui_scaling) {
                Promise.resolve(setUiScaling(LARGER_TEXT.ui_scaling)).then(() => asyncUpdateBreakPoint()).catch(() => undefined);
            }
        }
    };
    const next = () => {
        if (applyDefaults) offers.forEach(apply);
        onNext();
    };
    const languages = createLanguageNames(i18n?.language).uiOptions(ui_configs.selectable_ui_languages);
    return <>
        <section className={ui.section} aria-labelledby={`${id}-heading`}>
            <h4 id={`${id}-heading`} className={ui.sectionTitle}>{t("first_run_setup.uses.heading")}</h4>
            <p className={ui.text}>{t("first_run_setup.uses.lead")}</p>
            <fieldset className={ui.question}>
                {/* i18n-exempt: in English and Japanese on purpose, so someone who cannot read the current language finds it */}
                <legend className={ui.questionLegend}>UI Language / 言語</legend>
                <div className={ui.choices}>
                    {languages.map(option => <label key={option.id} className={ui.choiceRow}>
                        <input type="radio" className={ui.nativeRadio} name={`${id}-language`} checked={currentUiLanguage.data === option.id}
                            disabled={currentUiLanguage.state === "pending"} data-setup-language={option.id} onChange={() => setUiLanguage(option.id)} />
                        <span>{option.label}</span>
                    </label>)}
                </div>
            </fieldset>
            <fieldset className={ui.question}>
                <legend className={ui.questionLegend}>{t("first_run_setup.uses.environment")}</legend>
                <div className={ui.choices}>
                    {USAGE_ENVIRONMENTS.map(place => <label key={place} className={ui.choiceRow}>
                        <input type="radio" className={ui.nativeRadio} name={`${id}-environment`} checked={environment === place}
                            disabled={currentUsageEnvironment.state === "pending"} aria-describedby={`${id}-${place}`} data-setup-environment={place}
                            onChange={() => setUsageEnvironment(place)} />
                        <span>{t(usageEnvironmentLabelKey(place))}</span>
                        <span id={`${id}-${place}`} hidden>{t(usageEnvironmentDescKey(place))}</span>
                    </label>)}
                </div>
            </fieldset>
            <fieldset className={ui.question}>
                <legend className={ui.questionLegend}>{t("first_run_setup.uses.purposes")}</legend>
                <div className={ui.useCards}>
                    {USAGE_PRESETS.filter(preset => preset.id !== ALL_PRESET_ID).map(({ id: use }) => {
                        const checked = !everything && picked?.includes(use) === true;
                        // The last use picked stays: something is always picked.
                        const last = checked && picked?.length === 1;
                        // The card is the label; the use's name names the box and its line describes it, so
                        // a screen reader says the line once.
                        return <label key={use} className={ui.useCard}>
                            <input type="checkbox" className={ui.nativeCheck} checked={checked} disabled={usesPending || last}
                                aria-labelledby={`${id}-${use}-name`} aria-describedby={`${id}-${use}`} data-setup-use={use}
                                onChange={() => setUsagePresets(presetsChange(togglePreset(picked, use), currentUsagePresets.data))} />
                            <span id={`${id}-${use}-name`} className={ui.useName}>{t(usagePresetLabelKey(use))}</span>
                            <span id={`${id}-${use}`} className={ui.useLine}>{t(usagePresetDescKey(use))}</span>
                        </label>;
                    })}
                </div>
                <label className={ui.everything}>
                    <input type="checkbox" className={ui.nativeCheck} checked={everything} disabled={usesPending} data-setup-use={ALL_PRESET_ID}
                        onChange={() => setUsagePresets(presetsChange(everything ? DEFAULT_USES : [ALL_PRESET_ID], currentUsagePresets.data))} />
                    <span>{t("first_run_setup.uses.everything")}</span>
                </label>
            </fieldset>
            {offers.length > 0 && <label className={ui.everything}>
                <input type="checkbox" className={ui.nativeCheck} checked={applyDefaults} data-setup-display-defaults
                    onChange={event => setApplyDefaults(event.target.checked)} />
                <span>{t("first_run_setup.uses.display_defaults", {
                    items: offers.map(offer => t(`first_run_setup.uses.display_default.${offer}`)).join(t("first_run_setup.uses.list_separator")) })}</span>
            </label>}
        </section>
        {/* At the dialog's foot while the questions scroll under it, as the setup's other step (#1525). */}
        <DialogFooter className={ui.footer}>
            <Button onClick={onLater}>{t("first_run_setup.later")}</Button>
            <Button tone="primary" autoFocus onClick={next}>{t("first_run_setup.uses.next")}</Button>
        </DialogFooter>
    </>;
};
