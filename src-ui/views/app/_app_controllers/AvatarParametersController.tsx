import { useEffect, useRef } from "react";
import { useLanguageSettings, useMainFunction } from "@logics_main";
import { useVr } from "@logics_configs";
import { voiceActions, voiceSwitchStates } from "../../../logics/voice/voiceActions.ts";
import { avatarControlActions, followToggle, runAvatarControl, type AvatarControlActions } from "../../../logics/avatarParameters/avatarParameters.ts";

// The text to speech switch as the main page publishes it when the toggle comes, set to `on`
// through its own handler (with its checks and notices, as its hotkey uses); null before the page
// has one.
const ttsFollower = (): AvatarControlActions["setTts"] => {
    const toggle = voiceActions.toggleTts;
    if (!toggle) return null;
    const tts = voiceSwitchStates.get().tts;
    return followToggle({ state: tts.pending ? "pending" : "ok", data: tts.on }, toggle);
};

// What the main window does for a toggle of the user's avatar (#382): it sets the translation
// switch, the text to speech switch or the single-line captions to the toggle's value, or chooses
// the language of the user or of the other person in the preset in use. The core hears the toggle
// and says which (/run/avatar_parameter_control); only this window acts on it, with the state of
// the moment it arrives.
export const AvatarParametersController = () => {
    const { currentTranslationStatus, toggleTranslation } = useMainFunction();
    const { currentIsEnabledOverlaySmallLog, toggleIsEnabledOverlaySmallLog } = useVr();
    const { setSelectedYourLanguages, setSelectedTargetLanguages } = useLanguageSettings();
    const actions: AvatarControlActions = {
        setTranslation: followToggle(currentTranslationStatus, toggleTranslation),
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
