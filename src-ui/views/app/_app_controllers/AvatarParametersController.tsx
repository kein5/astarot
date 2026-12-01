import { useEffect, useRef } from "react";
import { getDefaultStore } from "jotai";
import { useLanguageSettings, useMainFunction } from "@logics_main";
import { useVr } from "@logics_configs";
import { ttsSwitchAtom, voiceControls } from "../../../logics/voice/useVoiceControls.ts";
import { avatarControlActions, createToggleFollower, runAvatarControl, type AvatarControlActions, type SwitchStatus, type ToggleFollower }
    from "../../../logics/avatarParameters/avatarParameters.ts";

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
// the moment it arrives. A switch still changing then gets the toggle's last value once it settles.
export const AvatarParametersController = () => {
    const { switches } = useMainFunction();
    const { currentIsEnabledOverlaySmallLog, toggleIsEnabledOverlaySmallLog } = useVr();
    const { setSelectedYourLanguages, setSelectedTargetLanguages } = useLanguageSettings();
    const followers = useRef<Followers | null>(null);
    followers.current ??= { translation: createToggleFollower(), tts: createToggleFollower(), captions: createToggleFollower() };
    const { translation, tts, captions } = followers.current;
    const actions: AvatarControlActions = {
        setTranslation: translation.follow(switches.translation.current, switches.translation.toggle),
        setTts: null,
        setCaptions: captions.follow(currentIsEnabledOverlaySmallLog, toggleIsEnabledOverlaySmallLog),
        setYourLanguage: language => setSelectedYourLanguages(language),
        setTargetLanguage: language => setSelectedTargetLanguages({ ...language, target_key: "1" }),
    };
    const latest = useRef(actions);
    latest.current = actions;
    // Drawn again when the translation switch or the captions change: one that has settled gets the
    // value that waited.
    useEffect(() => {
        translation.settle(switches.translation.current, switches.translation.toggle);
        captions.settle(currentIsEnabledOverlaySmallLog, toggleIsEnabledOverlaySmallLog);
    });
    useEffect(() => {
        avatarControlActions.run = payload => runAvatarControl(payload, { ...latest.current, setTts: tts.follow(ttsStatus(), voiceControls.toggleTts) });
        // The text to speech switch is read from the store, so its settling is heard there.
        const unsubscribe = getDefaultStore().sub(ttsSwitchAtom, () => tts.settle(ttsStatus(), voiceControls.toggleTts));
        return () => {
            avatarControlActions.run = null;
            unsubscribe();
        };
    }, [tts]);
    return null;
};
