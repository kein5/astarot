import { useEffect, useRef } from "react";
import { getDefaultStore } from "jotai";
import { useLanguageSettings, useMainFunction } from "@logics_main";
import { useVr } from "@logics_configs";
import { ttsSwitchAtom, voiceControls } from "../../../logics/voice/useVoiceControls.ts";
import { avatarControlActions, followToggle, runAvatarControl, type AvatarControlActions } from "../../../logics/avatarParameters/avatarParameters.ts";

// The text to speech switch as it is when the toggle comes, set to `on` through the same press as
// the main page's switch and its hotkey (useVoiceControls.ts, with their checks and notices).
const ttsFollower = (): AvatarControlActions["setTts"] => {
    const tts = getDefaultStore().get(ttsSwitchAtom);
    return followToggle({ state: tts.pending ? "pending" : "ok", data: tts.on }, voiceControls.toggleTts);
};

// What the main window does for a toggle of the user's avatar (#382): it sets the translation
// switch, the text to speech switch or the single-line captions to the toggle's value, or chooses
// the language of the user or of the other person in the preset in use. The core hears the toggle
// and says which (/run/avatar_parameter_control); only this window acts on it, with the state of
// the moment it arrives.
export const AvatarParametersController = () => {
    const { switches } = useMainFunction();
    const { currentIsEnabledOverlaySmallLog, toggleIsEnabledOverlaySmallLog } = useVr();
    const { setSelectedYourLanguages, setSelectedTargetLanguages } = useLanguageSettings();
    const actions: AvatarControlActions = {
        setTranslation: followToggle(switches.translation.current, switches.translation.toggle),
        setTts: null,
        setCaptions: followToggle(currentIsEnabledOverlaySmallLog, toggleIsEnabledOverlaySmallLog),
        setYourLanguage: language => setSelectedYourLanguages(language),
        setTargetLanguage: language => setSelectedTargetLanguages({ ...language, target_key: "1" }),
    };
    const latest = useRef(actions);
    latest.current = actions;
    useEffect(() => {
        avatarControlActions.run = payload => runAvatarControl(payload, { ...latest.current, setTts: ttsFollower() });
        return () => { avatarControlActions.run = null; };
    }, []);
    return null;
};
