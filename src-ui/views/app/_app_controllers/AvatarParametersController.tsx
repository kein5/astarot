import { useEffect, useRef } from "react";
import { getDefaultStore } from "jotai";
import type { Atom } from "jotai";
import { Atom_SwitchStates, dynamicStoreAtoms } from "@store";
import { useLanguageSettings, useMainFunction } from "@logics_main";
import { useExperimentalFeature, useOthers, useVr } from "@logics_configs";
import { ttsSwitchAtom, voiceControls } from "../../../logics/voice/useVoiceControls.ts";
import { isExperimentalFeatureEnabled } from "../../../logics/configs/experimentalFeatures.ts";
import { avatarControlActions, avatarParameters, createToggleFollower, runAvatarControl, type AvatarControlActions, type SwitchStatus, type ToggleFollower }
    from "../../../logics/avatarParameters/avatarParameters.ts";

// A switch as the store holds it when a toggle comes, or as the window drew it when the store has
// no such value. A press made since the window last drew it has already made it pending there, so a
// value that comes then waits (createToggleFollower) instead of being taken as reached.
const statusNow = (read: () => unknown, drawn: SwitchStatus): SwitchStatus => {
    const value = read();
    return typeof value === "object" && value !== null && "state" in value && "data" in value && typeof value.state === "string"
        ? { state: value.state, data: value.data } : drawn;
};
const readAtom = (atom: Atom<unknown> | undefined) => atom === undefined ? undefined : getDefaultStore().get(atom);
const dataOf = (value: unknown): { data: unknown } | null => typeof value === "object" && value !== null && "data" in value ? { data: value.data } : null;

// Whether the avatar's toggles work the app now: the link's experimental feature and its controls
// are on, as the store holds the two settings, or as the window drew them when the store has none.
const controlsNow = (drawn: boolean): boolean => {
    const features = dataOf(readAtom(dynamicStoreAtoms.Atom_ExperimentalFeatures)), link = dataOf(readAtom(dynamicStoreAtoms.Atom_AvatarParameters));
    return features && link ? isExperimentalFeatureEnabled(features.data, "avatar_parameters") && avatarParameters(link.data).controls : drawn;
};

// The text to speech switch as it is now, read from the store: the same switch as the main page's
// and its hotkey's, pressed through the same press (useVoiceControls.ts, with their checks and
// notices).
const ttsStatus = (): SwitchStatus => {
    const tts = getDefaultStore().get(ttsSwitchAtom);
    return { state: tts.pending ? "pending" : "ok", data: tts.on };
};

type Followers = Readonly<Record<"translation" | "tts" | "captions", ToggleFollower>>;

// What the main window does for a toggle of the user's avatar (#382): it sets the translation
// switch, the text to speech switch or the single-line captions to the toggle's value, or chooses
// the language of the user or of the other person in the preset in use. The core hears the toggle
// and says which (/run/avatar_parameter_control); only this window acts on it, with the state of
// the moment it arrives. A switch still changing then gets the toggle's last value once it settles,
// unless the avatar changed meanwhile: the core says so on the same route, before the new avatar's
// toggles, and every value that waits is dropped.
export const AvatarParametersController = () => {
    const { switches } = useMainFunction();
    const { currentIsEnabledOverlaySmallLog, toggleIsEnabledOverlaySmallLog } = useVr();
    const { currentAvatarParameters } = useOthers();
    const { setSelectedYourLanguages, setSelectedTargetLanguages } = useLanguageSettings();
    // Whether the avatar's toggles work the app: the link and its controls are on.
    const controls = useExperimentalFeature("avatar_parameters") && avatarParameters(currentAvatarParameters.data).controls;
    const followers = useRef<Followers | null>(null);
    followers.current ??= { translation: createToggleFollower(), tts: createToggleFollower(), captions: createToggleFollower() };
    const { translation, tts, captions } = followers.current;
    const actions: AvatarControlActions = {
        setTranslation: on => translation.follow(statusNow(() => getDefaultStore().get(Atom_SwitchStates).translation, switches.translation.current),
            switches.translation.toggle)(on),
        setTts: null,
        setCaptions: on => captions.follow(statusNow(() => readAtom(dynamicStoreAtoms.Atom_IsEnabledOverlaySmallLog), currentIsEnabledOverlaySmallLog),
            toggleIsEnabledOverlaySmallLog)(on),
        setYourLanguage: language => setSelectedYourLanguages(language),
        setTargetLanguage: language => setSelectedTargetLanguages({ ...language, target_key: "1" }),
        dropWaiting: () => { for (const follower of [translation, tts, captions]) follower.forget(); },
    };
    const latest = useRef(actions);
    latest.current = actions;
    const drawnControls = useRef(controls);
    drawnControls.current = controls;
    // Drawn again when the translation switch or the captions change: one that has settled gets the
    // value that waited. With the toggles off, nothing that waited is applied.
    useEffect(() => {
        if (!controls) {
            for (const follower of [translation, tts, captions]) follower.forget();
            return;
        }
        translation.settle(switches.translation.current, switches.translation.toggle);
        captions.settle(currentIsEnabledOverlaySmallLog, toggleIsEnabledOverlaySmallLog);
    });
    useEffect(() => {
        // A notification the core sent just before the toggles were turned off does nothing: the
        // core read the setting, then sent it.
        avatarControlActions.run = payload => controlsNow(drawnControls.current)
            && runAvatarControl(payload, { ...latest.current, setTts: tts.follow(ttsStatus(), voiceControls.toggleTts) });
        const store = getDefaultStore();
        // The toggles turned off in the store drop every waiting value at once, also when they are
        // turned on again before the window draws either.
        const forgetWhenOff = () => {
            if (!controlsNow(drawnControls.current)) for (const follower of [translation, tts, captions]) follower.forget();
        };
        const settings = [dynamicStoreAtoms.Atom_ExperimentalFeatures, dynamicStoreAtoms.Atom_AvatarParameters]
            .filter((atom): atom is Atom<unknown> => atom !== undefined);
        // The text to speech switch is read from the store, so its settling is heard there, which may
        // be before the window draws the toggles turned off: they are read from the store too.
        const unsubscribe = [
            ...settings.map(atom => store.sub(atom, forgetWhenOff)),
            store.sub(ttsSwitchAtom, () => {
                if (controlsNow(drawnControls.current)) tts.settle(ttsStatus(), voiceControls.toggleTts);
                else tts.forget();
            }),
        ];
        return () => {
            avatarControlActions.run = null;
            for (const stop of unsubscribe) stop();
        };
    }, [translation, tts, captions]);
    return null;
};
