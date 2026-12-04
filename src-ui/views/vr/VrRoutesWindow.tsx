import { useMemo } from "react";
import type { ComponentType, SVGProps } from "react";
import clsx from "clsx";
import { useI18n } from "@useI18n";
import { useIsOpenedConfigPage } from "@logics_common";
import { useLanguageSettings } from "@logics_main";
import { useStore_VrRoutes } from "@store";
import { createLanguageNames } from "../../logics/common/languageNames.ts";
import { sendToMain } from "../../logics/common/vrPanelSend.ts";
import { OUTPUT_VOLUME_IDS, OUTPUT_VOLUME_LEVELS, OUTPUT_VOLUMES, ROUTE_PRESETS, ROUTES } from "../../logics/routes/routeSwitches.ts";
import type { OutputVolume, OutputVolumeId, RouteId, RouteInput, RouteOutput, RouteSide, RouteState, VrRouteAction, VrRoutes } from "../../logics/routes/routeSwitches.ts";
import MicSvg from "@images/mic.svg?react";
import KeyboardSvg from "@images/mui_keyboard_alt.svg?react";
import HeadphonesSvg from "@images/headphones.svg?react";
import ChatTranscribeSvg from "@images/chat_transcribe.svg?react";
import VoiceConversionSvg from "@images/voice_conversion.svg?react";
import SendMessageSvg from "@images/send_message.svg?react";
import TtsSpeakerSvg from "@images/tts_speaker.svg?react";
import CopyThinSvg from "@images/copy_thin.svg?react";
import TranslationSvg from "@images/translation.svg?react";
import { RoutesSvg, StopSvg } from "./VrLauncherIcons";
import { VrWindow } from "./VrWindow";
import type { VrPopup } from "./VrPopupWindow";
import * as styles from "./VrRoutesWindow.css.ts";

type Svg = ComponentType<SVGProps<SVGSVGElement>>;

const INPUT_ICONS: Readonly<Record<RouteInput, Svg>> = { voice: MicSvg, chat: KeyboardSvg, others_voice: HeadphonesSvg, others_chat: ChatTranscribeSvg };
const OUTPUT_ICONS: Readonly<Record<RouteOutput, Svg>> = { rvc: VoiceConversionSvg, chatbox: SendMessageSvg, tts: TtsSpeakerSvg, caption: CopyThinSvg };
const VOLUME_ICONS: Readonly<Record<OutputVolumeId, Svg>> = { tts: TtsSpeakerSvg, rvc: VoiceConversionSvg };

// The routes of one side, grouped by their input, in the order of the catalog.
const groupsOf = (side: RouteSide): { input: RouteInput; routes: (typeof ROUTES)[number][] }[] => {
    const groups: { input: RouteInput; routes: (typeof ROUTES)[number][] }[] = [];
    for (const route of ROUTES.filter(candidate => candidate.side === side)) {
        const group = groups.find(candidate => candidate.input === route.input);
        if (group) group.routes.push(route);
        else groups.push({ input: route.input, routes: [route] });
    }
    return groups;
};
const SIDES: readonly RouteSide[] = ["send", "receive"];

const ask = (action: VrRouteAction) => { sendToMain("vr-panel-route", action).catch(console.error); };

// The route window (#1077): every route of Issue #1077 as a switch, grouped by what the user sends
// and what the user receives, and under each by its input. A route is its output's row; the
// translation on the way stands before the output as a small switch of its own. Inside a VR window
// nothing opens a tooltip, so what a control is and acts on is said by where it stands and by its
// mark (DESIGN.md, #614); a line under a name says only a state.
//
// "Stop all" is the window's first and widest control, and is never locked: it has to work whenever
// something runs (PRODUCT.md). The presets follow it on the same row, named for the routes they turn
// (#1077, decision 6 (b)): the usage presets' names (#554) say what is shown, not what is turned.
// Each side's heading is its language pair, and opens the language window. Under what the user
// receives, where the column has room, the volumes of text to speech and of the voice changer (#1837).
export const VrRoutesWindow = ({ onOpen, onClose }: { onOpen: (popup: VrPopup) => void; onClose: () => void }) => {
    const { t, i18n } = useI18n();
    const { currentVrRoutes } = useStore_VrRoutes();
    const { currentIsOpenedConfigPage } = useIsOpenedConfigPage();
    const is_locked = currentIsOpenedConfigPage.data === true;
    const routes = currentVrRoutes.data;
    const { currentSelectedPresetTabNumber: tab, currentSelectedYourLanguages: your, currentSelectedTargetLanguages: target } = useLanguageSettings();
    const names = useMemo(() => createLanguageNames(i18n.language), [i18n.language]);
    const yours = your.data[tab.data]?.["1"];
    const theirs = Object.values(target.data[tab.data] ?? {}).filter(slot => slot.enable);
    const language = (entry: { language?: string; country?: string } | undefined) => entry ? names.name(entry).language : "";
    // Yours to the recipients when sending, the first recipient's to yours when receiving.
    const pairs: Readonly<Record<RouteSide, { from: string; to: string }>> = {
        send: { from: language(yours), to: theirs.map(language).join(" · ") },
        receive: { from: language(theirs[0]), to: language(yours) },
    };

    return <VrWindow Icon={RoutesSvg} title={t("vr_panel.routes.window")} onClose={onClose} is_lockable={false}>
        <div className={styles.body}>
            <div className={styles.top}>
                <button type="button" className={clsx(styles.stop_all, { [styles.is_idle]: !routes.running })}
                    aria-label={t("vr_panel.routes.stop_all")} onClick={() => ask({ stop_all: true })}>
                    <StopSvg className={styles.stop_icon} aria-hidden="true" />
                    <span>{t("vr_panel.routes.stop_all")}</span>
                </button>
                <div className={styles.presets} role="group" aria-label={t("vr_panel.routes.presets")}>
                    {ROUTE_PRESETS.map(preset => (
                        <button key={preset.id} type="button" className={clsx(styles.preset, { [styles.is_on]: routes.preset === preset.id })}
                            aria-pressed={routes.preset === preset.id} aria-disabled={is_locked || undefined}
                            onClick={() => { if (!is_locked) ask({ preset: preset.id }); }}>
                            {t(`vr_panel.routes.preset_names.${preset.id}`)}
                        </button>
                    ))}
                </div>
            </div>
            {is_locked && <p className={styles.locked} role="status">{t("vr_panel.locked_by_config_page")}</p>}
            <div className={styles.sides}>
                {SIDES.map(side => (
                    <div key={side} className={styles.column}>
                        <section className={styles.side} aria-label={t(`vr_panel.routes.${side}`)}>
                            <button type="button" className={styles.pair} onClick={() => onOpen("language")}
                                aria-label={t("vr_panel.routes.pair_name", { side: t(`vr_panel.routes.${side}`), from: pairs[side].from, to: pairs[side].to })}>
                                <span className={styles.pair_side}>{t(`vr_panel.routes.${side}`)}</span>
                                <span className={styles.pair_languages}>{pairs[side].from} → {pairs[side].to}</span>
                            </button>
                            {groupsOf(side).map(group => {
                                const InputIcon = INPUT_ICONS[group.input];
                                return <div key={group.input} className={styles.group} role="group" aria-label={t(`vr_panel.routes.inputs.${group.input}`)}>
                                    <p className={styles.input} aria-hidden="true">
                                        <InputIcon className={styles.input_icon} />
                                        {t(`vr_panel.routes.inputs.${group.input}`)}
                                    </p>
                                    {group.routes.map(route => (
                                        <RouteRow key={route.id} id={route.id} input={route.input} output={route.output} recognized={route.recognized}
                                            state={routes.routes[route.id]} is_locked={is_locked} />
                                    ))}
                                </div>;
                            })}
                        </section>
                        {side === "receive" && <Volumes volumes={routes.volumes} />}
                    </div>
                ))}
            </div>
        </div>
    </VrWindow>;
};

// The output volumes (#1837): text to speech's and the voice changer's, side by side on one row at
// the foot of what the user receives, each its output's mark (the same as on its routes) and small,
// medium and large, the one in use pressed. One row keeps the window in its place also while the
// settings' line is shown, so the outputs are named by their marks and, for screen readers, by their
// groups. A volume starts nothing, so it is never locked: it works while the settings are open too.
// The main window sends it as its own request (#1837, decision 5 (a)).
const Volumes = ({ volumes }: { volumes: VrRoutes["volumes"] }) => {
    const { t } = useI18n();
    return <section className={styles.volumes} aria-label={t("vr_panel.routes.volume.title")}>
        {OUTPUT_VOLUME_IDS.map(id => {
            const Icon = VOLUME_ICONS[id];
            return <div key={id} className={styles.volume} role="group" data-volume={id}
                aria-label={t("vr_panel.routes.volume.name", { output: t(`vr_panel.routes.volume.outputs.${id}`) })}>
                <Icon className={styles.volume_icon} aria-hidden="true" />
                {OUTPUT_VOLUMES.map((value: OutputVolume) => (
                    <button key={value} type="button" className={clsx(styles.level, { [styles.is_on]: volumes[id] === value })}
                        aria-pressed={volumes[id] === value} onClick={() => ask({ volume: id, value })}>
                        {t(`vr_panel.routes.volume.levels.${OUTPUT_VOLUME_LEVELS[value]}`)}
                    </button>
                ))}
            </div>;
        })}
    </section>;
};

interface RouteRowProps {
    id: RouteId;
    input: RouteInput;
    output: RouteOutput;
    recognized: boolean;
    state: RouteState | undefined;
    is_locked: boolean;
}

// One route: the small translation switch, then the output with the route's own switch. A route that
// cannot be turned on says why under its name; one whose switch is changing says so.
const RouteRow = ({ id, input, output, recognized, state, is_locked }: RouteRowProps) => {
    const { t } = useI18n();
    const OutputIcon = OUTPUT_ICONS[output];
    const on = state?.on === true;
    const translate = state?.translate === true;
    const pending = state?.pending === true;
    const block = on ? null : state?.block ?? null;
    const unavailable = block === "unavailable";
    const disabled = is_locked || pending || (!on && block !== null);
    const outputName = t(`vr_panel.routes.outputs.${output}`);
    const inputName = t(`vr_panel.routes.inputs.${input}`);
    const path = recognized
        ? t("vr_panel.routes.path_recognized", { input: inputName, step: t(`vr_panel.routes.steps.${input}`), output: outputName })
        : t("vr_panel.routes.path", { input: inputName, output: outputName });
    const status = unavailable ? t("vr_panel.routes.unavailable") : block ? t("vr_panel.switch_blocked.state")
        : pending ? t("vr_panel.settings.changing_short") : "";
    // The translation waits for its route: it can be chosen while the route is on.
    const translateDisabled = disabled || !on;
    return <div className={styles.route} data-route={id}>
        <button type="button" className={clsx(styles.translate, { [styles.is_on]: translate })}
            aria-label={t("vr_panel.routes.translate_name", { route: path })} aria-pressed={translate} aria-disabled={translateDisabled || undefined}
            onClick={() => { if (!translateDisabled) ask({ route: id, part: "translate", value: !translate }); }}>
            <TranslationSvg className={styles.translate_icon} aria-hidden="true" />
        </button>
        <span className={styles.arrow} aria-hidden="true">→</span>
        <button type="button" className={clsx(styles.output, { [styles.is_on]: on, [styles.is_disabled]: disabled && !on })}
            aria-label={path} aria-pressed={on} aria-disabled={disabled || undefined} aria-busy={pending || undefined}
            aria-description={status || undefined}
            onClick={() => { if (!disabled) ask({ route: id, part: "on", value: !on }); }}>
            <OutputIcon className={styles.output_icon} aria-hidden="true" />
            <span className={styles.output_label}>
                <span>{outputName}</span>
                {status && <span className={styles.status}>{status}</span>}
            </span>
            <span className={clsx(styles.switch_, { [styles.is_on]: on })} aria-hidden="true" />
        </button>
    </div>;
};
